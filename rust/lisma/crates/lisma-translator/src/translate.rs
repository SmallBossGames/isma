//! The translation pipeline — port of `ASTTreeTranslator.parse` and the
//! `analysis/parser/visitor` package of `lisma-compiler/lisma-translator-hsm`.
//!
//! The Kotlin translator runs a sequence of whole-tree visitor passes over
//! the ANTLR parse tree; [`Translator::run`] runs the same sequence over the
//! typed [`Ast`]. Each Kotlin visitor becomes a group of methods here; the
//! pass order, table scoping (global → state → pseudo-state), for-cycle
//! expansion and error handling (collected semantic errors vs. fatal
//! exceptions) are preserved 1:1. See the crate README for the pass-by-pass
//! mapping and the parity notes.

use std::cell::RefCell;
use std::rc::Rc;

use lisma_hsm::Hsm;
use lisma_hsm::{ApproximateType, BoundaryConditionType, BoundarySide, HmBoundaryCondition};
use lisma_hsm::{ExpOperator, ExpToken, HmExpression};
use lisma_hsm::{HmPseudoState, HmState};
use lisma_hsm::{HmVariable, HmVariableTable};
use lisma_parser::*;

use crate::const_calc::ConstValueCalculator;
use crate::context::{self, CycleIndex, ParserContext, state_name_text, var_ident_raw_text};
use crate::expr::{ExprVisitor, Fatal};
use crate::{Diagnostic, ErrorList};

/// Translates a parsed LISMA model into the HSM IR.
///
/// Returns `Ok` with the complete model when no diagnostics were collected;
/// otherwise `Err` with the collected semantic diagnostics (each `-1:-1`,
/// matching the Kotlin CLI) or, for a fatal error (an uncaught
/// `RuntimeException` in the Kotlin visitors), a single `-1:-1` diagnostic
/// with the exception message.
pub fn translate(ast: Ast) -> Result<Hsm, Vec<Diagnostic>> {
    let mut translator = Translator::new();
    match translator.run(&ast) {
        Ok(()) => {
            if translator.errors.is_empty() {
                Ok(translator.hsm)
            } else {
                Err(translator.errors.into_vec())
            }
        }
        Err(fatal) => Err(vec![Diagnostic::semantic(fatal)]),
    }
}

/// The translation state: the model under construction, the parser context
/// (for-cycle bindings, macros) and the collected diagnostics
/// (`IsmaErrorList`).
struct Translator {
    hsm: Hsm,
    pc: ParserContext,
    errors: ErrorList,
}

impl Translator {
    fn new() -> Self {
        Self {
            hsm: Hsm::new(),
            pc: ParserContext::new(),
            errors: ErrorList::new(),
        }
    }

    fn base_table(&self) -> Rc<RefCell<HmVariableTable>> {
        self.hsm.variable_table()
    }

    /// `ASTTreeTranslator.parse` — the pass sequence.
    fn run(&mut self, ast: &Ast) -> Result<(), Fatal> {
        // 1 Парсим все состояния (StateVisitor)
        self.pass_states(ast)?;
        // 2 Парсим все имена переменных (VariableTableAggregatorVisitor)
        let base = self.base_table();
        self.aggregate_statements(&ast.statements, &base)?;
        // 3 макросы (MacroVisitor) — after initTimeEquation in hsm-core
        self.hsm.init_time_equation(0.0);
        self.pass_macros(ast)?;
        // 4 правые части / начальные условия (PopulateExpressionVisitor)
        self.populate_statements(&ast.statements, &base)?;
        // 5 ОДУ -> ДУЧП (the conversion loop in ASTTreeTranslator.parse)
        self.pass_ode_to_pde();
        // 6 переходы состояний (PopulateStateInfoVisitor)
        self.pass_state_info(ast)?;
        // 7 края (BoundInfoVisitor)
        self.pass_bounds(ast)?;
        // 8 значения констант (CalcConstVisitor)
        self.pass_calc_consts(ast)?;
        // 9 событийное управление (PseudoStateVisitor)
        self.pass_pseudo_states(ast)?;
        // 10 остаточное слияние таблиц (VisitorUtil.parseNotInitEquations)
        self.pass_final_merge();
        Ok(())
    }

    // ------------------------------------------------------------------
    // Shared helpers
    // ------------------------------------------------------------------

    /// `VisitorUtil.getVariableNameWithIndex` for a `var_ident`.
    fn resolve_var_ident(&mut self, var: &VarIdent) -> Result<String, Fatal> {
        context::resolve_var_ident(var, &self.pc, &mut self.errors)
    }

    /// `VariableVisitor` — the equation a `variable` declares (algebraic for
    /// a plain ident, derivative for any derivative form; the quote marks and
    /// the `der(x, n)` order do not enter the code).
    fn declare_variable(&mut self, variable: &Variable) -> Result<Rc<RefCell<HmVariable>>, Fatal> {
        let (name, derivative) = match variable {
            Variable::Ident(var) => (self.resolve_var_ident(var)?, false),
            Variable::Derivative(deriv) => {
                let base = match deriv {
                    DerivativeIdent::Quoted { base, .. } => base,
                    DerivativeIdent::DerFunc { base, .. } => base,
                };
                (self.resolve_var_ident(base)?, true)
            }
        };
        Ok(Rc::new(RefCell::new(if derivative {
            HmVariable::derivative(name)
        } else {
            HmVariable::algebraic(name)
        })))
    }

    /// The for-cycle's iteration values (interval endpoints inclusive).
    fn cycle_values(cycle: &ForCycle) -> Result<Vec<i32>, Fatal> {
        let mut indexes = CycleIndex::new();
        for interval in &cycle.intervals {
            let from = context::parse_int(context::literal_text(&interval.start))?;
            match &interval.end {
                Some(end) => {
                    let to = context::parse_int(context::literal_text(end))?;
                    indexes.add_interval(from, to);
                }
                None => indexes.add_point(from),
            }
        }
        Ok(indexes.iter().collect())
    }

    /// `VisitorUtil.parseNotInitEquationsWithState` — the equations declared
    /// in `source` that the base table does not know become zero-right-part
    /// stubs there (algebraic stubs; derivative stubs with initial 0 — a PDE
    /// stub loses its PDE-ness, as hsm-core constructs a plain
    /// `HMDerivativeEquation`).
    fn merge_not_init(base: &Rc<RefCell<HmVariableTable>>, source: &Rc<RefCell<HmVariableTable>>) {
        for algebraic in source.borrow().get_algs() {
            let code = algebraic.borrow().code().to_owned();
            if !base.borrow().contain(&code) {
                let mut stub = HmVariable::algebraic(code);
                stub.set_right_part(HmExpression::zero());
                base.borrow_mut().add(Rc::new(RefCell::new(stub)));
            }
        }
        for ode in source.borrow().get_odes() {
            let code = ode.borrow().code().to_owned();
            if !base.borrow().contain(&code) {
                let mut stub = HmVariable::derivative(code);
                stub.set_right_part(HmExpression::zero());
                base.borrow_mut().add(Rc::new(RefCell::new(stub)));
            }
        }
    }

    fn push_semantic(&mut self, message: impl Into<String>) {
        self.errors.push(Diagnostic::semantic(message));
    }

    // ------------------------------------------------------------------
    // Pass 1 — StateVisitor
    // ------------------------------------------------------------------

    fn pass_states(&mut self, ast: &Ast) -> Result<(), Fatal> {
        for statement in &ast.statements {
            if let Statement::State(state) = statement {
                let name = state_name_text(&state.name);
                let state = Rc::new(HmState::new(name));
                self.hsm.automata_mut().add_state(Rc::clone(&state));
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Pass 2 — VariableTableAggregatorVisitor
    // ------------------------------------------------------------------

    fn aggregate_statements(
        &mut self,
        statements: &[Statement],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for statement in statements {
            match statement {
                Statement::Constant(constant) => self.aggregate_constant(constant, table)?,
                Statement::InitConst(init_const) => {
                    let value = context::parse_double(context::literal_text(&init_const.value))
                        .ok_or_else(|| {
                            format!(
                                "For input string: \"{}\"",
                                context::literal_text(&init_const.value)
                            )
                        })?;
                    self.pc.set_default_const_initial_value(value);
                }
                Statement::Equation(equation) => self.aggregate_equation(equation, table)?,
                Statement::State(state) => {
                    let name = state_name_text(&state.name);
                    let Some(ir_state) = self.hsm.automata().get_state(&name) else {
                        return Err("NullPointerException".to_owned());
                    };
                    let state_table = ir_state.variables();
                    self.aggregate_state_body(&state.body, state_table)?;
                    Self::merge_not_init(table, state_table);
                }
                Statement::PseudoState(pseudo) => {
                    self.aggregate_pseudo_scan(pseudo, table)?;
                }
                Statement::SpatialVar(spatial) => self.aggregate_spatial_var(spatial, table)?,
                Statement::LinearVars(linear) => {
                    for var in &linear.vars {
                        self.hsm
                            .linear_system_mut()
                            .add_var_named(var_ident_raw_text(var));
                    }
                }
                Statement::ForCycle(cycle) => {
                    for value in Self::cycle_values(cycle)? {
                        self.pc.set_idx_value(&cycle.var, value);
                        self.aggregate_for_body(&cycle.body, table)?;
                    }
                    self.pc.remove_idx_value(&cycle.var);
                }
                // init_cond, edge, macros, start/end/step/out, linear_eq:
                // not overridden — default traversal, no declarations.
                _ => {}
            }
        }
        Ok(())
    }

    fn aggregate_state_body(
        &mut self,
        body: &[StateBodyItem],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for item in body {
            match item {
                StateBodyItem::Equation(equation) => self.aggregate_equation(equation, table)?,
                StateBodyItem::ForCycle(cycle) => {
                    for value in Self::cycle_values(cycle)? {
                        self.pc.set_idx_value(&cycle.var, value);
                        self.aggregate_state_body_items_for(cycle, table)?;
                    }
                    self.pc.remove_idx_value(&cycle.var);
                }
                // setter — not overridden.
                StateBodyItem::Setter(_) => {}
            }
        }
        Ok(())
    }

    /// The for-cycle inside a state body — its items are the state-body item
    /// kinds minus the cycle itself.
    fn aggregate_state_body_items_for(
        &mut self,
        cycle: &ForCycle,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for item in &cycle.body {
            if let ForCycleBodyItem::Equation(equation) = item {
                self.aggregate_equation(equation, table)?;
            }
        }
        Ok(())
    }

    fn aggregate_for_body(
        &mut self,
        body: &[ForCycleBodyItem],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for item in body {
            match item {
                ForCycleBodyItem::Equation(equation) => self.aggregate_equation(equation, table)?,
                ForCycleBodyItem::Constant(constant) => self.aggregate_constant(constant, table)?,
                ForCycleBodyItem::PseudoState(pseudo) => {
                    self.aggregate_pseudo_scan(pseudo, table)?
                }
                // init_cond, macros — not overridden.
                _ => {}
            }
        }
        Ok(())
    }

    /// `visitPseudo_state` — the declaration scan: the bodies are aggregated
    /// into throw-away tables ("temp" / "temp_else") and merged into the
    /// current table as zero stubs.
    fn aggregate_pseudo_scan(
        &mut self,
        pseudo: &PseudoState,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        let temp = Rc::new(RefCell::new(HmVariableTable::new()));
        self.aggregate_pseudo_body(&pseudo.body, &temp)?;
        Self::merge_not_init(table, &temp);
        if let Some(else_body) = &pseudo.else_body {
            let temp_else = Rc::new(RefCell::new(HmVariableTable::new()));
            self.aggregate_pseudo_body(else_body, &temp_else)?;
            Self::merge_not_init(table, &temp_else);
        }
        Ok(())
    }

    fn aggregate_pseudo_body(
        &mut self,
        body: &[PseudoStateElem],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for elem in body {
            match elem {
                PseudoStateElem::Equation(equation) => self.aggregate_equation(equation, table)?,
                // setter — not overridden.
                PseudoStateElem::Setter(_) => {}
            }
        }
        Ok(())
    }

    fn aggregate_constant(
        &mut self,
        constant: &Constant,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for body in &constant.bodies {
            let targets: &[VarIdent] = match body {
                ConstantBody::Assigned { targets, .. } => targets,
                ConstantBody::Bare(var) => std::slice::from_ref(var),
            };
            for target in targets {
                let code = self.resolve_var_ident(target)?;
                table
                    .borrow_mut()
                    .add(Rc::new(RefCell::new(HmVariable::constant(code))));
            }
        }
        Ok(())
    }

    /// The equation declaration: `visitOde_equation` / `visitPde_equation` /
    /// `visitPde_equation_param` of the aggregator.
    fn aggregate_equation(
        &mut self,
        equation: &Equation,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        match equation {
            Equation::Ode(ode) => {
                let variable = self.declare_variable(&ode.variable)?;
                table.borrow_mut().add(variable);
            }
            Equation::Pde(pde) => {
                let refs: Vec<&PartialOperand> = pde.operands.iter().collect();
                let operands = self.build_operands(&refs, table, true)?;
                Self::prepare_pde(operands, table)?;
            }
            Equation::PdeParam(pde) => {
                let operands: Vec<&PartialOperand> = pde
                    .operands
                    .iter()
                    .map(|with_param| &with_param.operand)
                    .collect();
                let operands = self.build_operands(&operands, table, true)?;
                Self::prepare_pde(operands, table)?;
            }
        }
        Ok(())
    }

    fn build_operands(
        &mut self,
        operands: &[&PartialOperand],
        table: &Rc<RefCell<HmVariableTable>>,
        ignore_if_var_not_exist: bool,
    ) -> Result<Vec<lisma_hsm::ExpPdeOperand>, Fatal> {
        let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
        let mut built = Vec::with_capacity(operands.len());
        for operand in operands {
            built.push(visitor.build_partial_operand(operand, ignore_if_var_not_exist)?);
        }
        Ok(built)
    }

    /// `prepearePde` — the left-hand operands must all differentiate the
    /// same unknown; the PDE equation is declared with its spatial variables.
    fn prepare_pde(
        operands: Vec<lisma_hsm::ExpPdeOperand>,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        if operands.is_empty() {
            // Unreachable: the grammar requires at least one operand. The
            // hsm-core message carries the ANTLR statement text (see README).
            return Err("left part empty: <pde statement>".to_owned());
        }
        let code = operands[0].variable().borrow().code().to_owned();
        for operand in &operands {
            if operand.variable().borrow().code() != code {
                return Err(format!(
                    "Not supported type of PDE: {}",
                    render_operands(&operands)
                ));
            }
        }
        let mut pde = HmVariable::partial_derivative(&code);
        for operand in &operands {
            // `p.getOrder().getI()` — an out-of-range order literal stores
            // `null` and the dereference is an NPE.
            let order = operand
                .order()
                .ok_or_else(|| "NullPointerException".to_owned())?;
            let spatial = operand
                .first_spatial_variable()
                .cloned()
                .ok_or_else(|| "NullPointerException".to_owned())?;
            pde.add_spatial_var(&spatial, order.value() as usize);
        }
        table.borrow_mut().add(Rc::new(RefCell::new(pde)));
        Ok(())
    }

    fn aggregate_spatial_var(
        &mut self,
        spatial: &SpatialVar,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        // hsm-core uses the raw `var_ident` text (no index resolution).
        let code = var_ident_raw_text(&spatial.name);
        let from = Self::spatial_bound(&spatial.lower)?;
        let to = Self::spatial_bound(&spatial.upper)?;
        let from_const = Rc::new(RefCell::new(HmVariable::unnamed_const(from)));
        let to_const = Rc::new(RefCell::new(HmVariable::unnamed_const(to)));
        table.borrow_mut().add(Rc::clone(&from_const));
        table.borrow_mut().add(Rc::clone(&to_const));

        let mut variable = match &spatial.tail {
            Some(tail) => {
                let mut sampled = HmVariable::sampled_spatial();
                let (apx_type, apx_value) = match tail {
                    SpatialVarTail::Apx(literal) => (
                        ApproximateType::ByNumberOfPieces,
                        context::parse_double(context::literal_text(literal)).ok_or_else(|| {
                            format!("For input string: \"{}\"", context::literal_text(literal))
                        })?,
                    ),
                    SpatialVarTail::Step(literal) => (
                        ApproximateType::ByStep,
                        context::parse_double(context::literal_text(literal)).ok_or_else(|| {
                            format!("For input string: \"{}\"", context::literal_text(literal))
                        })?,
                    ),
                };
                sampled.set_apx_type(apx_type);
                sampled.set_apx_val(Some(Rc::new(RefCell::new(HmVariable::unnamed_const(
                    apx_value,
                )))));
                sampled
            }
            None => HmVariable::spatial(),
        };
        variable.set_code(code);
        variable.set_val_from(Some(from_const));
        variable.set_val_to(Some(to_const));
        table.borrow_mut().add(Rc::new(RefCell::new(variable)));
        Ok(())
    }

    /// `InternalConstUtil.getSpatialBound` — the bound's raw text (sign
    /// included) is a built-in constant name or a number.
    fn spatial_bound(bound: &SpatialVarBound) -> Result<f64, Fatal> {
        let text = match bound {
            SpatialVarBound::Number { negated, value } => {
                if *negated {
                    format!("-{}", context::literal_text(value))
                } else {
                    context::literal_text(value).to_owned()
                }
            }
            SpatialVarBound::Ident(name) => name.clone(),
        };
        context::get_spatial_bound(&text)
    }

    // ------------------------------------------------------------------
    // Pass 3 — MacroVisitor
    // ------------------------------------------------------------------

    fn pass_macros(&mut self, ast: &Ast) -> Result<(), Fatal> {
        let base = self.base_table();
        self.macro_statements(&ast.statements, &base)
    }

    fn macro_statements(
        &mut self,
        statements: &[Statement],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for statement in statements {
            match statement {
                Statement::Macros(macros) => {
                    for item in &macros.items {
                        self.macro_item(item, table)?;
                    }
                }
                Statement::ForCycle(cycle) => {
                    for value in Self::cycle_values(cycle)? {
                        self.pc.set_idx_value(&cycle.var, value);
                        for item in &cycle.body {
                            if let ForCycleBodyItem::Macros(macros) = item {
                                for macro_item in &macros.items {
                                    self.macro_item(macro_item, table)?;
                                }
                            }
                        }
                    }
                    self.pc.remove_idx_value(&cycle.var);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn macro_item(
        &mut self,
        item: &MacroItem,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        let name = context::resolve_primary_id(&item.name, &self.pc, &mut self.errors)?;
        // The body is stored as INFIX (visit(tree, false)); the parentheses
        // are added by ParserContext::add_macro.
        let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
        let body = visitor.visit_infix(&item.value);
        self.pc.add_macro(&name, body);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Pass 4 — PopulateExpressionVisitor
    // ------------------------------------------------------------------

    fn populate_statements(
        &mut self,
        statements: &[Statement],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for statement in statements {
            match statement {
                Statement::Constant(constant) => self.populate_constant(constant, table)?,
                Statement::InitCond(init_cond) => self.populate_init_cond_stmt(init_cond, table)?,
                Statement::Equation(equation) => self.populate_equation(equation, table)?,
                Statement::State(state) => {
                    let name = state_name_text(&state.name);
                    let Some(ir_state) = self.hsm.automata().get_state(&name) else {
                        return Err("NullPointerException".to_owned());
                    };
                    let state_table = ir_state.variables();
                    self.populate_state_body(&state.body, state_table)?;
                }
                // visitPseudo_state returns null — pseudo-state bodies are
                // populated by PseudoStateVisitor (pass 9).
                Statement::PseudoState(_) => {}
                Statement::LinearEq(linear) => self.populate_linear_eq(linear, table)?,
                Statement::ForCycle(cycle) => {
                    for value in Self::cycle_values(cycle)? {
                        self.pc.set_idx_value(&cycle.var, value);
                        self.populate_for_body(&cycle.body, table)?;
                    }
                    self.pc.remove_idx_value(&cycle.var);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn populate_state_body(
        &mut self,
        body: &[StateBodyItem],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for item in body {
            match item {
                StateBodyItem::Equation(equation) => self.populate_equation(equation, table)?,
                StateBodyItem::Setter(setter) => self.populate_setter(setter, table)?,
                StateBodyItem::ForCycle(cycle) => {
                    for value in Self::cycle_values(cycle)? {
                        self.pc.set_idx_value(&cycle.var, value);
                        for item in &cycle.body {
                            if let ForCycleBodyItem::Equation(equation) = item {
                                self.populate_equation(equation, table)?;
                            }
                        }
                    }
                    self.pc.remove_idx_value(&cycle.var);
                }
            }
        }
        Ok(())
    }

    fn populate_for_body(
        &mut self,
        body: &[ForCycleBodyItem],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for item in body {
            match item {
                ForCycleBodyItem::Equation(equation) => self.populate_equation(equation, table)?,
                ForCycleBodyItem::InitCond(init_cond) => {
                    self.populate_init_cond_stmt(init_cond, table)?
                }
                ForCycleBodyItem::Constant(constant) => self.populate_constant(constant, table)?,
                // pseudo_state, macros — skipped here.
                _ => {}
            }
        }
        Ok(())
    }

    fn populate_constant(
        &mut self,
        constant: &Constant,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for body in &constant.bodies {
            match body {
                ConstantBody::Assigned { targets, value } => {
                    let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
                    let expression = visitor.visit_poliz(value);
                    for target in targets {
                        let code = self.resolve_var_ident(target)?;
                        self.set_const_right_part(table, &code, Some(&expression))?;
                    }
                }
                ConstantBody::Bare(target) => {
                    let code = self.resolve_var_ident(target)?;
                    // hsm-core visits a null expression here → the default
                    // initial value path below.
                    self.set_const_right_part(table, &code, None)?;
                }
            }
        }
        Ok(())
    }

    /// `visitConstant_body`'s per-target update: the shared right part, then
    /// the `def const` default for an empty (or absent) expression.
    fn set_const_right_part(
        &mut self,
        table: &Rc<RefCell<HmVariableTable>>,
        code: &str,
        expression: Option<&HmExpression>,
    ) -> Result<(), Fatal> {
        let variable = table
            .borrow()
            .get(code)
            .ok_or_else(|| "NullPointerException".to_owned())?;
        if !variable.borrow().is_const() {
            return Err(crate::const_calc::cast_message(
                &variable.borrow(),
                "HMConst",
            ));
        }
        if let Some(expression) = expression {
            variable.borrow_mut().set_right_part(expression.clone());
        }
        let empty = match expression {
            None => true,
            Some(expression) => expression.tokens().is_empty(),
        };
        if empty {
            let value = self.pc.default_const_initial_value();
            variable.borrow_mut().set_value(value);
            let mut replacement = HmExpression::new();
            replacement.add_operand(Rc::new(RefCell::new(HmVariable::unnamed_const(value))));
            variable.borrow_mut().set_right_part(replacement);
        }
        Ok(())
    }

    fn populate_init_cond_stmt(
        &mut self,
        init_cond: &InitCond,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        match init_cond {
            // The parenthesized marker expression is ignored — hsm-core takes
            // the last expression of the statement.
            InitCond::Single {
                variable, value, ..
            } => self.populate_init_cond(variable, value, table)?,
            InitCond::Batch(bodies) => {
                for body in bodies {
                    self.populate_init_cond(&body.variable, &body.value, table)?;
                }
            }
        }
        Ok(())
    }

    fn populate_init_cond(
        &mut self,
        variable: &Variable,
        value: &Expr,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        let code = self.declare_variable(variable)?.borrow().code().to_owned();
        let equation = table.borrow().get(&code);
        let Some(equation) = equation else {
            self.push_semantic(format!(
                "error during initilizing initial conditions. There is no corresponding ODE for the variable {}",
                code
            ));
            return Ok(());
        };
        if !equation.borrow().is_derivative() {
            self.push_semantic(format!(
                "error during initilizing initial conditions. There is no corresponding ODE for the variable {}",
                code
            ));
            return Ok(());
        }
        let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
        let expression = visitor.visit_poliz(value);
        let init_const = Rc::new(RefCell::new(HmVariable::constant(format!(
            "{}@init_cond",
            code
        ))));
        init_const.borrow_mut().set_right_part(expression);
        equation.borrow_mut().set_initial(Some(init_const));
        Ok(())
    }

    /// `visitOde_equation` / `visitPde_equation` / `visitPde_equation_param`
    /// of the populate pass — the right parts.
    fn populate_equation(
        &mut self,
        equation: &Equation,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        match equation {
            Equation::Ode(ode) => {
                let code = self
                    .declare_variable(&ode.variable)?
                    .borrow()
                    .code()
                    .to_owned();
                let variable = table
                    .borrow()
                    .get(&code)
                    .ok_or_else(|| "NullPointerException".to_owned())?;
                if !variable.borrow().is_equation() {
                    return Err(crate::const_calc::cast_message(
                        &variable.borrow(),
                        "HMEquation",
                    ));
                }
                let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
                let expression = visitor.visit_poliz(&ode.value);
                variable.borrow_mut().set_right_part(expression);
            }
            Equation::Pde(pde) => {
                let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
                let mut operands = Vec::with_capacity(pde.operands.len());
                for operand in &pde.operands {
                    operands.push(visitor.build_partial_operand(operand, false)?);
                }
                if operands.is_empty() {
                    return Err("left part empty: <pde statement>".to_owned());
                }
                let code = operands[0].variable().borrow().code().to_owned();
                for operand in &operands {
                    if operand.variable().borrow().code() != code {
                        return Err(format!(
                            "Not supported type of PDE: {}",
                            render_operands(&operands)
                        ));
                    }
                }
                let pde_variable = table
                    .borrow()
                    .get(&code)
                    .ok_or_else(|| "NullPointerException".to_owned())?;
                if !pde_variable.borrow().is_partial_derivative() {
                    return Err(crate::const_calc::cast_message(
                        &pde_variable.borrow(),
                        "HMPartialDerivativeEquation",
                    ));
                }
                let expression = visitor.visit_poliz(&pde.value);
                pde_variable.borrow_mut().set_right_part(expression);
            }
            Equation::PdeParam(pde) => {
                let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
                let mut code = String::new();
                for with_param in &pde.operands {
                    let operand = visitor.build_partial_operand(&with_param.operand, true)?;
                    code = operand.variable().borrow().code().to_owned();
                    let reference = table.borrow().get(&code);
                    let Some(reference) = reference else {
                        return Err("Incorrect variable".to_owned());
                    };
                    if !reference.borrow().is_partial_derivative() {
                        return Err("Incorrect variable".to_owned());
                    }
                    // `getExpressiontFromPde_param_atom` — the same visitor
                    // resolves the parameter coefficient (hsm-core passes the
                    // statement's visitor in).
                    let param_expression = Self::pde_param_atom_expression(
                        with_param.param.as_ref(),
                        table,
                        &mut visitor,
                    )?;
                    let param_const = Rc::new(RefCell::new(HmVariable::constant("p")));
                    param_const.borrow_mut().set_right_part(param_expression);
                    let spatial = operand
                        .first_spatial_variable()
                        .cloned()
                        .ok_or_else(|| "NullPointerException".to_owned())?;
                    reference.borrow_mut().add_param(&spatial, param_const);
                }
                let pde_variable = table
                    .borrow()
                    .get(&code)
                    .ok_or_else(|| "NullPointerException".to_owned())?;
                if !pde_variable.borrow().is_partial_derivative() {
                    return Err(crate::const_calc::cast_message(
                        &pde_variable.borrow(),
                        "HMPartialDerivativeEquation",
                    ));
                }
                let expression = visitor.visit_poliz(&pde.value);
                pde_variable.borrow_mut().set_right_part(expression);
            }
        }
        Ok(())
    }

    /// `getExpressiontFromPde_param_atom` — the parameter coefficient of a
    /// `pde <atom> * D(...)` term, resolved with the statement's visitor.
    fn pde_param_atom_expression(
        param: Option<&PdeParam>,
        table: &Rc<RefCell<HmVariableTable>>,
        visitor: &mut ExprVisitor,
    ) -> Result<HmExpression, Fatal> {
        // hsm-core calls `pop.pde_param().pde_param_atom()` unconditionally —
        // a term without a parameter is an NPE.
        let Some(param) = param else {
            return Err("NullPointerException".to_owned());
        };
        match &param.atom {
            PdeParamAtom::Bracketed(expression) => Ok(visitor.visit_poliz(expression)),
            PdeParamAtom::Ident(name) => {
                let variable = table.borrow().get(name);
                let Some(variable) = variable else {
                    return Err(format!("Incorrect variable:{}", name));
                };
                if !variable.borrow().is_const() {
                    return Err(format!("Incorrect variable:{}", name));
                }
                let mut expression = HmExpression::new();
                expression.add_operand(variable);
                Ok(expression)
            }
            PdeParamAtom::Literal(literal) => {
                let text = context::literal_text(literal);
                let value = context::parse_double(text)
                    .ok_or_else(|| format!("For input string: \"{}\"", text))?;
                let mut expression = HmExpression::new();
                expression.add_unnamed_const(value);
                Ok(expression)
            }
        }
    }

    /// `visitSetter` — the raw `var_ident` text keys the setter (no index
    /// resolution; the pseudo-state path resolves instead — see pass 9).
    fn populate_setter(
        &mut self,
        setter: &Setter,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        let name = var_ident_raw_text(&setter.target);
        let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
        let expression = visitor.visit_poliz(&setter.value);
        table.borrow_mut().setters_mut().insert(name, expression);
        Ok(())
    }

    /// `visitLinear_eq` (+ `visitLinear_eq_A` / `visitLinear_eq_A_elem`).
    fn populate_linear_eq(
        &mut self,
        linear: &LinearEq,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        if self.hsm.linear_system().is_empty() {
            return Err("Empty variable list".to_owned());
        }
        let equation = self.hsm.linear_system_mut().create_equation();
        {
            let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
            let right = visitor.visit_poliz(&linear.rhs);
            equation.borrow_mut().set_right_part(right);
        }
        for elem in &linear.lhs.elems {
            let raw = var_ident_raw_text(&elem.var);
            let Some(variable) = self.hsm.linear_system().get_linear_variable(&raw) else {
                // hsm-core: `setEquationElem(null, …)` — NPE.
                return Err("NullPointerException".to_owned());
            };
            let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
            let coeff = visitor.visit_poliz(&elem.coeff);
            // `ArrayList.add(index, element)`: the index must not exceed the
            // current length (columns filled in order).
            let index = variable
                .borrow()
                .column_index()
                .expect("linear column index");
            if index > equation.borrow().left_part().len() {
                return Err(format!(
                    "Index {} out of bounds for length {}",
                    index,
                    equation.borrow().left_part().len()
                ));
            }
            equation.borrow_mut().set_equation_elem(&variable, coeff);
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Pass 5 — ODE → PDE conversion (ASTTreeTranslator.parse)
    // ------------------------------------------------------------------

    fn pass_ode_to_pde(&mut self) {
        let base = self.base_table();
        let mut updated: Vec<Rc<RefCell<HmVariable>>> = Vec::new();
        for variable in base.borrow().variables() {
            if !variable.borrow().is_derivative() {
                continue;
            }
            // hsm-core dereferences the right part unguarded (NPE when null —
            // unreachable: the populate pass sets it); a null right part is
            // treated as "no PDE operands" here.
            let has_pde_operand = variable
                .borrow()
                .right_part()
                .map(|right| {
                    right
                        .tokens()
                        .iter()
                        .any(|token| matches!(token, ExpToken::Pde(_)))
                })
                .unwrap_or(false);
            if has_pde_operand {
                let pde = HmVariable::from_derivative(&variable.borrow());
                updated.push(Rc::new(RefCell::new(pde)));
            }
        }
        // hsm-core re-adds through a HashSet (arbitrary order); the port
        // re-adds in scan order — the dump sorts tables by code, so the
        // difference is unobservable.
        for pde in updated {
            let code = pde.borrow().code().to_owned();
            base.borrow_mut().remove(&code);
            base.borrow_mut().add(pde);
        }
    }

    // ------------------------------------------------------------------
    // Pass 6 — PopulateStateInfoVisitor
    // ------------------------------------------------------------------

    fn pass_state_info(&mut self, ast: &Ast) -> Result<(), Fatal> {
        let base = self.base_table();
        for statement in &ast.statements {
            if let Statement::State(state) = statement {
                let name = state_name_text(&state.name);
                let Some(target) = self.hsm.automata().get_state(&name) else {
                    return Err("NullPointerException".to_owned());
                };
                let mut visitor = ExprVisitor::new(&base, &self.pc, &mut self.errors);
                let condition = visitor.visit_poliz(&state.predicate);
                let mut states_from: Vec<Rc<HmState>> = Vec::new();
                if let Some(from) = &state.from {
                    for from_name in &from.names {
                        let text = state_name_text(from_name);
                        if let Some(source) = self.hsm.automata().get_state(&text) {
                            states_from.push(source);
                        }
                    }
                }
                // statesFrom empty — hsm-core leaves a TODO (dangling state).
                for source in states_from {
                    self.hsm.automata_mut().add_transaction(
                        source,
                        Rc::clone(&target),
                        Some(condition.clone()),
                    );
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Pass 7 — BoundInfoVisitor
    // ------------------------------------------------------------------

    fn pass_bounds(&mut self, ast: &Ast) -> Result<(), Fatal> {
        let base = self.base_table();
        for statement in &ast.statements {
            if let Statement::Edge(edge) = statement {
                self.visit_edge(edge, &base)?;
            }
        }
        Ok(())
    }

    fn visit_edge(
        &mut self,
        edge: &Edge,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        let mut bound = HmBoundaryCondition::new();
        let pde_variable: Option<Rc<RefCell<HmVariable>>> = match &edge.lhs {
            EdgeLhs::Ident(code) => {
                bound.set_condition_type(BoundaryConditionType::Dirichlet);
                table.borrow().get(code)
            }
            EdgeLhs::Operand(operand) => {
                bound.set_condition_type(BoundaryConditionType::Neumann);
                let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
                let built = visitor.build_partial_operand(operand, false)?;
                // `o.getOrder().getI()` — a null order is an NPE.
                let order = built
                    .order()
                    .ok_or_else(|| "NullPointerException".to_owned())?;
                bound.set_der_order(order.value() as usize);
                Some(Rc::clone(built.variable()))
            }
        };
        let Some(pde_variable) = pde_variable else {
            self.push_semantic("error in the definition of boundary conditions. Unknown PDE null");
            return Ok(());
        };
        if !pde_variable.borrow().is_partial_derivative() {
            let code = pde_variable.borrow().code().to_owned();
            self.push_semantic(format!(
                "error in the definition of boundary conditions. Unknown PDE {}",
                code
            ));
            return Ok(());
        }
        bound.set_equation(Some(Rc::clone(&pde_variable)));

        let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
        let value = visitor.visit_poliz(&edge.value);
        bound.set_value(value);

        let av_code = edge.spatial_var.clone();
        let spatial = table.borrow().get(&av_code);
        let Some(spatial) = spatial else {
            self.push_semantic(format!(
                "error in the definition of boundary conditions. Unknown variable {}",
                av_code
            ));
            return Ok(());
        };
        if !spatial.borrow().is_spatial() {
            self.push_semantic(format!(
                "error in the definition of boundary conditions. Unknown variable {}",
                av_code
            ));
            return Ok(());
        }
        bound.set_spatial_var(Some(spatial));
        bound.set_side(match edge.side {
            EdgeSide::Left => BoundarySide::Left,
            EdgeSide::Right => BoundarySide::Right,
            EdgeSide::Both => BoundarySide::Both,
        });
        pde_variable.borrow_mut().add_bound(bound);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Pass 8 — CalcConstVisitor
    // ------------------------------------------------------------------

    fn pass_calc_consts(&mut self, ast: &Ast) -> Result<(), Fatal> {
        // The visitor constructor first calculates the PDE parameter
        // constants of the base table.
        let base = self.base_table();
        let pdes = base.borrow().get_pdes();
        for pde in pdes {
            let params: Vec<Rc<RefCell<HmVariable>>> = {
                let borrowed = pde.borrow();
                borrowed
                    .params()
                    .map(|params| params.values().cloned().collect())
                    .unwrap_or_default()
            };
            for param in params {
                let value = ConstValueCalculator::calculate(&param, &mut self.errors);
                param.borrow_mut().set_value(value);
            }
        }
        self.calc_consts_statements(&ast.statements, &base)
    }

    fn calc_consts_statements(
        &mut self,
        statements: &[Statement],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for statement in statements {
            match statement {
                Statement::Constant(constant) => self.calc_constant(constant, table)?,
                Statement::InitCond(init_cond) => match init_cond {
                    InitCond::Single { variable, .. } => {
                        let code = self.declare_variable(variable)?.borrow().code().to_owned();
                        self.calc_init_cond(&code, table)?;
                    }
                    InitCond::Batch(bodies) => {
                        for body in bodies {
                            let code = self
                                .declare_variable(&body.variable)?
                                .borrow()
                                .code()
                                .to_owned();
                            self.calc_init_cond(&code, table)?;
                        }
                    }
                },
                Statement::ForCycle(cycle) => {
                    for value in Self::cycle_values(cycle)? {
                        self.pc.set_idx_value(&cycle.var, value);
                        for item in &cycle.body {
                            match item {
                                ForCycleBodyItem::Constant(constant) => {
                                    self.calc_constant(constant, table)?
                                }
                                ForCycleBodyItem::InitCond(init_cond) => match init_cond {
                                    InitCond::Single { variable, .. } => {
                                        let code = self
                                            .declare_variable(variable)?
                                            .borrow()
                                            .code()
                                            .to_owned();
                                        self.calc_init_cond(&code, table)?;
                                    }
                                    InitCond::Batch(bodies) => {
                                        for body in bodies {
                                            let code = self
                                                .declare_variable(&body.variable)?
                                                .borrow()
                                                .code()
                                                .to_owned();
                                            self.calc_init_cond(&code, table)?;
                                        }
                                    }
                                },
                                _ => {}
                            }
                        }
                    }
                    self.pc.remove_idx_value(&cycle.var);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn calc_constant(
        &mut self,
        constant: &Constant,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for body in &constant.bodies {
            let targets: &[VarIdent] = match body {
                ConstantBody::Assigned { targets, .. } => targets,
                ConstantBody::Bare(var) => std::slice::from_ref(var),
            };
            for target in targets {
                let code = self.resolve_var_ident(target)?;
                let variable = table
                    .borrow()
                    .get(&code)
                    .ok_or_else(|| "NullPointerException".to_owned())?;
                if !variable.borrow().is_const() {
                    return Err(crate::const_calc::cast_message(
                        &variable.borrow(),
                        "HMConst",
                    ));
                }
                let value = ConstValueCalculator::calculate(&variable, &mut self.errors);
                variable.borrow_mut().set_value(value);
            }
        }
        Ok(())
    }

    fn calc_init_cond(
        &mut self,
        code: &str,
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        let variable = table.borrow().get(code);
        let Some(variable) = variable else {
            self.push_semantic(format!(
                "error while computing boundary condtions. There is no corresponding ODE for the variable {}",
                code
            ));
            return Ok(());
        };
        if !variable.borrow().is_derivative() {
            self.push_semantic(format!(
                "error while computing boundary condtions. There is no corresponding ODE for the variable {}",
                code
            ));
            return Ok(());
        }
        // PDE variables are skipped here by design: their initial values are
        // computed by the FDM conversion stage (`lisma-fdm`), not from the
        // IR's const expressions. The Kotlin original (`CalcConstVisitor`)
        // carried the same skip under a "temporary crutch" TODO — the
        // behavior is preserved verbatim.
        if variable.borrow().is_partial_derivative() {
            return Ok(());
        }
        let initial = variable
            .borrow()
            .initial()
            .cloned()
            .ok_or_else(|| "NullPointerException".to_owned())?;
        let value = ConstValueCalculator::calculate(&initial, &mut self.errors);
        initial.borrow_mut().set_value(value);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Pass 9 — PseudoStateVisitor
    // ------------------------------------------------------------------

    fn pass_pseudo_states(&mut self, ast: &Ast) -> Result<(), Fatal> {
        let base = self.base_table();
        self.pseudo_statements(&ast.statements, &base)
    }

    fn pseudo_statements(
        &mut self,
        statements: &[Statement],
        base: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for statement in statements {
            match statement {
                Statement::PseudoState(pseudo) => self.visit_pseudo_state(pseudo, base)?,
                Statement::ForCycle(cycle) => {
                    for value in Self::cycle_values(cycle)? {
                        self.pc.set_idx_value(&cycle.var, value);
                        for item in &cycle.body {
                            if let ForCycleBodyItem::PseudoState(pseudo) = item {
                                self.visit_pseudo_state(pseudo, base)?;
                            }
                        }
                    }
                    self.pc.remove_idx_value(&cycle.var);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn visit_pseudo_state(
        &mut self,
        pseudo: &PseudoState,
        base: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        // The bodies are parsed first (a body may declare the first
        // occurrence of a variable), then the conditions.
        let current = Rc::new(HmPseudoState::new());
        self.hsm
            .automata_mut()
            .add_pseudo_state(Rc::clone(&current));
        let table = current.variables();
        self.pseudo_body(&pseudo.body, table)?;
        Self::merge_not_init(base, table);

        let else_state = if let Some(else_body) = &pseudo.else_body {
            let else_pseudo = Rc::new(HmPseudoState::new());
            self.hsm
                .automata_mut()
                .add_pseudo_state(Rc::clone(&else_pseudo));
            let else_table = else_pseudo.variables();
            self.pseudo_body(else_body, else_table)?;
            Self::merge_not_init(base, else_table);
            Some(else_pseudo)
        } else {
            None
        };

        let mut visitor = ExprVisitor::new(base, &self.pc, &mut self.errors);
        let condition = visitor.visit_poliz(&pseudo.predicate);
        current.set_condition(condition);
        if let Some(else_pseudo) = else_state {
            let mut condition_else = visitor.visit_poliz(&pseudo.predicate);
            // The else condition is the negation of the if condition.
            condition_else.add(ExpToken::Operator(ExpOperator::not()));
            else_pseudo.set_condition(condition_else);
        }
        Ok(())
    }

    fn pseudo_body(
        &mut self,
        body: &[PseudoStateElem],
        table: &Rc<RefCell<HmVariableTable>>,
    ) -> Result<(), Fatal> {
        for elem in body {
            match elem {
                PseudoStateElem::Setter(setter) => {
                    // The pseudo-state path resolves the name (unlike the
                    // state-body setter, which keys the raw text).
                    let name = self.resolve_var_ident(&setter.target)?;
                    let mut visitor = ExprVisitor::new(table, &self.pc, &mut self.errors);
                    let expression = visitor.visit_poliz(&setter.value);
                    table.borrow_mut().setters_mut().insert(name, expression);
                }
                PseudoStateElem::Equation(equation) => {
                    // Per element: declare (aggregator visitor), then
                    // populate the right part (populate visitor).
                    self.aggregate_equation(equation, table)?;
                    self.populate_equation(equation, table)?;
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Pass 10 — VisitorUtil.parseNotInitEquations
    // ------------------------------------------------------------------

    fn pass_final_merge(&self) {
        let base = self.base_table();
        let state_tables: Vec<Rc<RefCell<HmVariableTable>>> = self
            .hsm
            .automata()
            .states()
            .values()
            .map(|state| state.variables())
            .cloned()
            .collect();
        for table in state_tables {
            Self::merge_not_init(&base, &table);
        }
        for pseudo in self.hsm.automata().get_all_pseudo_states() {
            Self::merge_not_init(&base, pseudo.variables());
        }
    }
}

/// A best-effort rendering of the PDE left-hand operands for the fatal
/// "Not supported type of PDE" message. hsm-core uses the ANTLR
/// `ctx.getText()` (the whole statement, spaces stripped); the AST drops raw
/// token text, so only the operands are rendered (the message is a crash
/// diagnostic in Kotlin — not part of the stdout contract).
fn render_operands(operands: &[lisma_hsm::ExpPdeOperand]) -> String {
    operands
        .iter()
        .map(|operand| {
            let unknown = operand.variable().borrow().code().to_owned();
            match (
                operand
                    .first_spatial_variable()
                    .map(|v| v.borrow().code().to_owned()),
                operand
                    .second_spatial_variable()
                    .map(|v| v.borrow().code().to_owned()),
            ) {
                (Some(first), Some(second)) => {
                    format!("DD({},{},{})", unknown, first, second)
                }
                (Some(first), None) => {
                    let order = operand
                        .order()
                        .map(|order| order.value().to_string())
                        .unwrap_or_default();
                    if order == "1" || order.is_empty() {
                        format!("D({},{})", unknown, first)
                    } else {
                        format!("D({},{},{})", unknown, first, order)
                    }
                }
                (None, _) => unknown,
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_model_translates() {
        let ast = lisma_parser::parse("").unwrap();
        let hsm = translate(ast).expect("empty model translates");
        // TIME' = 1 injected, init state present.
        assert!(hsm.variable_table().borrow().contain(lisma_hsm::TIME));
        assert!(hsm.automata().get_state(lisma_hsm::INIT_STATE).is_some());
    }
}
