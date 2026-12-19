//! The conversion pipeline — port of `fdm/FDMConverter`.
//!
//! Phase order (identical to the reference):
//!
//! 1. [`Converter::heal_model_phase`] — re-point expression operands onto the
//!    objects the variable table holds (the reference's identity-based
//!    membership checks rely on it);
//! 2. [`Converter::prepare_phase`] — collect the approximated equations
//!    (PDEs plus the transitive closure of equations referencing them or
//!    sampled spatial variables), the approximated (sampled spatial)
//!    variables, the untouched variables, and build the grid iterator;
//! 3. [`Converter::generate_object_phase`] — per grid point: add the
//!    per-point constant variables and a grid copy of every approximated
//!    equation;
//! 4. [`Converter::correct_right_parts_phase`] — per grid point: rewrite each
//!    grid copy's right part, replacing PDE operands by finite-difference
//!    stencils and mapping remaining operands onto grid variables;
//! 5. `initialConditionPhase`/`boundsPhase` — empty in the reference, skipped;
//! 6. [`Converter::finish_phase`] — drop the original PDE variables and
//!    sampled spatial variables, then evaluate every derivative equation's
//!    initial condition to a number ([`crate::initial_value`]).

use std::cell::RefCell;
use std::rc::Rc;

use lisma_hsm::{
    BoundarySide, ExpFunctionOperand, ExpOperator, ExpPdeOperand, ExpToken, HmBoundaryCondition,
    HmExpression, HmVariable, HmVariableTable, PdeOrder,
};

use crate::Diagnostic;
use crate::grid::IndexIterator;
use crate::initial_value;
use crate::java_hash_order::java_hash_order;

/// hsm-core `FDMStatic.APX_PREFIX` — the generated-name infix.
pub const APX_PREFIX: &str = "___apx";

/// The converter — `FDMConverter`. Holds the model's global variable table and
/// the approximation bookkeeping; [`Converter::run`] executes the phase
/// pipeline.
pub(crate) struct Converter {
    variable_table: Rc<RefCell<HmVariableTable>>,
    /// Sampled spatial variables to approximate, in the reference's Java
    /// `HashMap` key order ([`Converter::prepare_phase`]).
    approximated_variables: Vec<Rc<RefCell<HmVariable>>>,
    /// Equations to replicate over the grid: PDEs first (in the reference's
    /// Java `HashMap` key order), then the passive closure. Membership is
    /// checked by identity (`Rc::ptr_eq`) — hsm-core used Java reference
    /// equality (`LinkedList.contains` on classes without `equals`).
    approximated_equations: Vec<Rc<RefCell<HmVariable>>>,
    /// Everything the previous two lists did not claim.
    not_approximated: Vec<Rc<RefCell<HmVariable>>>,
    /// The grid iterator (built in the prepare phase).
    index_iterator: Option<IndexIterator>,
}

impl Converter {
    pub(crate) fn new(variable_table: Rc<RefCell<HmVariableTable>>) -> Self {
        Self {
            variable_table,
            approximated_variables: Vec::new(),
            approximated_equations: Vec::new(),
            not_approximated: Vec::new(),
            index_iterator: None,
        }
    }

    /// `convert()` — the phase pipeline. The reference wraps everything in a
    /// `try/catch` that prints and returns the half-converted model; this port
    /// aborts with a [`Diagnostic`] instead.
    pub(crate) fn run(&mut self) -> Result<(), Diagnostic> {
        self.heal_model_phase();
        self.prepare_phase()?;
        self.generate_object_phase()?;
        self.correct_right_parts_phase()?;
        // initialConditionPhase() / boundsPhase() — empty in the reference.
        self.finish_phase()?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Phase 1: heal
    // ------------------------------------------------------------------

    /// `healModelPhase` — for every equation with a right part, re-point
    /// operands onto the table's objects.
    ///
    /// The reference heals in place; the IR offers no mutable access to a
    /// function operand's args (nor a variable setter on [`ExpPdeOperand`]),
    /// so the port heals a clone and swaps it in. That is equivalent: every
    /// equation with a right part is healed here, and healing only re-points
    /// operand handles.
    fn heal_model_phase(&self) {
        for code in self.variable_table.borrow().key_set() {
            let variable = self
                .variable_table
                .borrow()
                .get(&code)
                .expect("code from key_set");
            // Java: `vv is HMEquation` (constants included) and the `rightPart`
            // field non-null — unnamed constants have no stored right part.
            let needs_heal = {
                let var = variable.borrow();
                var.is_equation() && var.right_part().is_some()
            };
            if !needs_heal {
                continue;
            }
            let healed = {
                let var = variable.borrow();
                let right_part = var.right_part().expect("checked above");
                let mut clone = right_part.clone();
                self.heal_expression(&mut clone);
                clone
            };
            variable.borrow_mut().set_right_part(healed);
        }
    }

    /// `healModelEquation` — re-point operands, recurse into function args.
    fn heal_expression(&self, expr: &mut HmExpression) {
        for token in expr.tokens_mut() {
            let replacement: Option<ExpToken> = match token {
                // Java: `tt is EXPOperand` — `o.variable = variable_table.get(o.variable.code)`
                // when the table contains the code.
                ExpToken::Operand(operand) => {
                    let fresh = operand.variable().and_then(|variable| {
                        let code = variable.borrow().code().to_owned();
                        let table = self.variable_table.borrow();
                        if table.contain(&code) {
                            table.get(&code)
                        } else {
                            None
                        }
                    });
                    if let Some(fresh) = fresh {
                        let stale = operand
                            .variable()
                            .map(|variable| !Rc::ptr_eq(variable, &fresh))
                            .unwrap_or(false);
                        if stale {
                            operand.set_variable(Some(fresh));
                        }
                    }
                    None
                }
                // Java: `EXPPDEOperand` extends `EXPOperand`, so PDE operands
                // hit the same rewire branch (`o.variable` is the PDE equation).
                // `ExpPdeOperand` has no variable setter — rebuild the token.
                ExpToken::Pde(pde) => {
                    let fresh = {
                        let code = pde.variable().borrow().code().to_owned();
                        let table = self.variable_table.borrow();
                        if table.contain(&code) {
                            table.get(&code)
                        } else {
                            None
                        }
                    };
                    match fresh {
                        Some(fresh) if !Rc::ptr_eq(pde.variable(), &fresh) => {
                            let mut rebuilt = ExpPdeOperand::new(Rc::clone(&fresh));
                            rebuilt
                                .set_first_spatial_variable(pde.first_spatial_variable().cloned());
                            rebuilt.set_second_spatial_variable(
                                pde.second_spatial_variable().cloned(),
                            );
                            rebuilt.set_order(pde.order());
                            Some(ExpToken::Pde(rebuilt))
                        }
                        _ => None,
                    }
                }
                // Java heals function args in place; rebuild the token with
                // healed clones instead (the IR exposes no mutable args).
                // The reference's heal never drops the math-function link, so
                // the rebuild keeps it.
                ExpToken::Function(function) => {
                    let mut healed_args = Vec::with_capacity(function.args().len());
                    for arg in function.args() {
                        let mut healed = arg.clone();
                        self.heal_expression(&mut healed);
                        healed_args.push(healed);
                    }
                    let mut rebuilt = match function.variable() {
                        Some(variable) => ExpFunctionOperand::math_function(variable),
                        None => ExpFunctionOperand::new(function.name()),
                    };
                    for arg in healed_args {
                        rebuilt.add_arg_expression(arg);
                    }
                    Some(ExpToken::Function(rebuilt))
                }
                ExpToken::Operator(_) | ExpToken::Parenthesis(_) => None,
            };
            if let Some(replacement) = replacement {
                *token = replacement;
            }
        }
    }

    // ------------------------------------------------------------------
    // Phase 2: prepare
    // ------------------------------------------------------------------

    /// `preparePhase` — classify variables and build the grid iterator.
    fn prepare_phase(&mut self) -> Result<(), Diagnostic> {
        // hsm-core's `preparePhase` iterates `vT.keySet()` — a Java `HashMap`
        // view, so the collection order is hash-based, not declaration-based.
        // The IR table is insertion-ordered; replay the keys through a model
        // of the reference's `HashMap` ([`crate::java_hash_order`]) so the
        // approximated-variable order — which fixes the `___apx` name
        // components and the fastest grid axis — matches the reference for
        // any spatial-variable declaration order.
        let ordered: Vec<Rc<RefCell<HmVariable>>> = {
            let table = self.variable_table.borrow();
            let keys = table.key_set();
            let variables = table.variables();
            java_hash_order(&keys)
                .map_err(|error| Diagnostic::new(error.to_string()))?
                .into_iter()
                .map(|index| Rc::clone(&variables[index]))
                .collect()
        };

        // Remember all approximated variables and PDEs.
        for variable in &ordered {
            if variable.borrow().is_partial_derivative() {
                self.approximated_equations.push(Rc::clone(variable));
            } else if variable.borrow().is_sampled_spatial() {
                self.approximated_variables.push(Rc::clone(variable));
            }
        }

        // Detect the passive approximated elements (equations whose right part
        // references an approximated equation or variable), to a fixed point.
        let mut is_ready = false;
        while !is_ready {
            is_ready = true;
            for variable in &ordered {
                if self.is_need_to_add_into_approximate_eq(variable)? {
                    self.approximated_equations.push(Rc::clone(variable));
                    is_ready = false;
                }
            }
        }

        // Remember everything that is not approximated.
        for variable in &ordered {
            if !self.contains_approximated_equation(variable)
                && !self.contains_approximated_variable(variable)
            {
                self.not_approximated.push(Rc::clone(variable));
            }
        }

        self.index_iterator = Some(IndexIterator::new(&self.approximated_variables));
        Ok(())
    }

    /// `isNeedToAddIntoApproximateEq` — a non-constant equation not yet
    /// approximated whose right part references approximated elements.
    fn is_need_to_add_into_approximate_eq(
        &self,
        variable: &Rc<RefCell<HmVariable>>,
    ) -> Result<bool, Diagnostic> {
        let var = variable.borrow();
        if var.is_equation() && !var.is_const() && !self.contains_approximated_equation(variable) {
            // Java: `checkExpression(var.rightPart)` — a null right part would
            // NPE in the reference.
            let right_part = var.right_part().ok_or_else(|| {
                Diagnostic::new(format!("equation `{}` has no right part", var.code()))
            })?;
            Ok(self.check_expression(right_part))
        } else {
            Ok(false)
        }
    }

    /// `checkExpression` — does the expression reference approximated
    /// elements? PDE operands always do; function args and operands are
    /// checked transitively (identity — `Rc::ptr_eq`).
    fn check_expression(&self, right: &HmExpression) -> bool {
        let mut eq_need_apx = false;
        for token in right.tokens() {
            // Java's branch order matters: PDE operands first (they extend
            // `EXPOperand`), then functions, then plain operands — each
            // gated on "not found yet".
            match token {
                ExpToken::Pde(_) => {
                    eq_need_apx = true;
                }
                ExpToken::Function(function) => {
                    if !eq_need_apx {
                        for arg in function.args() {
                            if self.check_expression(arg) {
                                eq_need_apx = true;
                            }
                        }
                    }
                }
                ExpToken::Operand(operand) => {
                    if !eq_need_apx
                        && operand.variable().is_some_and(|variable| {
                            self.contains_approximated_equation(variable)
                                || self.contains_approximated_variable(variable)
                        })
                    {
                        eq_need_apx = true;
                    }
                }
                ExpToken::Operator(_) | ExpToken::Parenthesis(_) => {}
            }
        }
        eq_need_apx
    }

    fn contains_approximated_equation(&self, variable: &Rc<RefCell<HmVariable>>) -> bool {
        self.approximated_equations
            .iter()
            .any(|known| Rc::ptr_eq(known, variable))
    }

    fn contains_approximated_variable(&self, variable: &Rc<RefCell<HmVariable>>) -> bool {
        self.approximated_variables
            .iter()
            .any(|known| Rc::ptr_eq(known, variable))
    }

    // ------------------------------------------------------------------
    // Phase 3: generate grid objects
    // ------------------------------------------------------------------

    /// `generateObjectPhase` — walk the grid from the first to the last point.
    fn generate_object_phase(&mut self) -> Result<(), Diagnostic> {
        self.iter_start()?;
        self.do_generate_object_phase()?;
        while !self.iter_at_end()? {
            self.iter_next()?;
            self.do_generate_object_phase()?;
        }
        Ok(())
    }

    /// `doGenerateObjectPhase` — per grid point: the per-point constants and
    /// a grid copy of every approximated equation.
    fn do_generate_object_phase(&self) -> Result<(), Diagnostic> {
        // Register all approximated variables as constants at this grid point.
        for grid_index in self.iterator().get() {
            let constant = grid_index.to_const()?;
            self.variable_table.borrow_mut().add(constant);
        }
        // Generate the grid analogue of every approximated equation.
        for equation in &self.approximated_equations {
            let new_name = self.equation_name_mapping(equation)?;
            if self.variable_table.borrow().contain(&new_name) {
                continue;
            }
            let mut new_eq = if equation.borrow().is_derivative() {
                // PDEs are derivative equations too — the grid copy is a plain
                // ODE (the PDE metadata is dropped on purpose).
                let mut grid_eq = HmVariable::derivative(new_name.clone());
                // The reference shares the initial-condition handle between
                // the source and the grid copies; the port shares the `Rc`.
                grid_eq.set_initial(equation.borrow().initial().cloned());
                grid_eq
            } else if equation.borrow().is_algebraic() {
                HmVariable::algebraic(new_name.clone())
            } else {
                return Err(Diagnostic::new(
                    "FDMConverter -> processEquation error!".to_owned(),
                ));
            };
            // The reference assigns the (possibly null) right part directly;
            // the port clones it into the copy.
            if let Some(right_part) = equation.borrow().right_part() {
                new_eq.set_right_part(right_part.clone());
            }
            self.variable_table
                .borrow_mut()
                .add(Rc::new(RefCell::new(new_eq)));
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Phase 4: correct right parts
    // ------------------------------------------------------------------

    /// `correctRightPartsPhase` — walk the grid again.
    fn correct_right_parts_phase(&mut self) -> Result<(), Diagnostic> {
        self.iter_start()?;
        self.do_correct_right_parts_phase()?;
        while !self.iter_at_end()? {
            self.iter_next()?;
            self.do_correct_right_parts_phase()?;
        }
        Ok(())
    }

    /// `doCorrectRightPartsPhase` — per grid point: rewrite each grid copy's
    /// right part (and initial condition) for the current index.
    fn do_correct_right_parts_phase(&self) -> Result<(), Diagnostic> {
        for equation in &self.approximated_equations {
            // Java casts the mapped variable to `HMEquation`; grid copies are
            // derivative/algebraic equations by construction.
            let app_eq = self.get_mapped_var(equation)?;
            let old_right_part = app_eq.borrow().right_part().cloned();
            let old_right_part = old_right_part.ok_or_else(|| {
                Diagnostic::new(format!(
                    "equation `{}` has no right part",
                    app_eq.borrow().code()
                ))
            })?;
            let new_right_part = self.correct_right_parts(&old_right_part)?;
            app_eq.borrow_mut().set_right_part(new_right_part);

            if app_eq.borrow().is_derivative() {
                // Java: `HMConst(der.initial.code)` — a fresh named constant
                // carrying the original initial's code, its right part mapped
                // to this grid point, and its value left unset (the finish
                // phase calculates it).
                let initial = app_eq.borrow().initial().cloned().ok_or_else(|| {
                    Diagnostic::new(format!(
                        "equation `{}` has no initial condition",
                        app_eq.borrow().code()
                    ))
                })?;
                let initial_code = initial.borrow().code().to_owned();
                let old_initial_right = initial.borrow().get_right_part().ok_or_else(|| {
                    Diagnostic::new(format!(
                        "initial condition `{initial_code}` has no right part"
                    ))
                })?;
                let new_initial_right = self.correct_right_parts(&old_initial_right)?;
                let mut new_initial = HmVariable::constant(initial_code);
                new_initial.set_right_part(new_initial_right);
                app_eq
                    .borrow_mut()
                    .set_initial(Some(Rc::new(RefCell::new(new_initial))));
            }
        }
        Ok(())
    }

    /// `correctRightParts` — rebuild an expression for the current grid point:
    /// PDE operands become stencils, other operands map onto grid variables,
    /// function args recurse, everything else is copied.
    fn correct_right_parts(&self, old_rp: &HmExpression) -> Result<HmExpression, Diagnostic> {
        let mut new_rp = HmExpression::new();
        new_rp.set_kind(old_rp.kind());
        for token in old_rp.tokens() {
            match token {
                ExpToken::Pde(operand) => {
                    let pde_code = operand.variable().borrow().code().to_owned();
                    let pde = self.variable_table.borrow().get(&pde_code).ok_or_else(|| {
                        Diagnostic::new(format!("FDM: variable `{pde_code}` is missing"))
                    })?;
                    if !pde.borrow().is_partial_derivative() {
                        return Err(Diagnostic::new(format!(
                            "FDM: variable `{pde_code}` is not a partial derivative equation"
                        )));
                    }
                    // Java's `getSampledFirstSpatialVar()` throws when the
                    // first spatial variable is not sampled; the IR returns
                    // `None` and the failure policy lives here.
                    let av = operand.sampled_first_spatial_var().ok_or_else(|| {
                        match operand.first_spatial_variable() {
                            Some(first) => Diagnostic::new(format!(
                                "Variable {} can't be sampled!",
                                first.borrow().code()
                            )),
                            None => Diagnostic::new(
                                "PDE operand has no first spatial variable".to_owned(),
                            ),
                        }
                    })?;
                    let av_code = av.borrow().code().to_owned();
                    let idx = self.iterator().index_of(&av_code).ok_or_else(|| {
                        Diagnostic::new(format!(
                            "FDM: spatial variable `{av_code}` has no grid index"
                        ))
                    })?;
                    self.add_subst(&pde, &av, idx, operand, &mut new_rp)?;
                }
                ExpToken::Function(function) => {
                    // Java builds a plain `EXPFunctionOperand(tt.name)` — the
                    // math-function variable link is dropped; ported as-is.
                    let mut func = ExpFunctionOperand::new(function.name());
                    for arg in function.args() {
                        func.add_arg_expression(self.correct_right_parts(arg)?);
                    }
                    new_rp.add(ExpToken::Function(func));
                }
                ExpToken::Operand(operand) => {
                    let variable = operand.variable().cloned().ok_or_else(|| {
                        Diagnostic::new(
                            "Cant find mapped variable: operand has no variable".to_owned(),
                        )
                    })?;
                    let mapped = self.get_mapped_var(&variable)?;
                    new_rp.add_operand(mapped);
                }
                // Operators and parentheses are copied verbatim.
                ExpToken::Operator(_) | ExpToken::Parenthesis(_) => new_rp.add(token.clone()),
            }
        }
        Ok(new_rp)
    }

    /// `addSubst` — replace a PDE operand with its finite-difference stencil
    /// at the current grid point.
    fn add_subst(
        &self,
        pde: &Rc<RefCell<HmVariable>>,
        av: &Rc<RefCell<HmVariable>>,
        idx: i64,
        operand: &ExpPdeOperand,
        new_rp: &mut HmExpression,
    ) -> Result<(), Diagnostic> {
        let av_code = av.borrow().code().to_owned();
        // `FDMIndexedApxVar.isMax` / `isFirst` for the current point.
        let is_max = idx
            == av.borrow().points_count().ok_or_else(|| {
                Diagnostic::new(format!(
                    "spatial variable `{av_code}`: cannot compute points count"
                ))
            })?;
        let is_first = idx == 1;

        // Stencil equations at idx±1 do not exist at grid boundaries — the
        // boundary branches substitute boundary-condition values there, so the
        // lookups stay optional (the reference kept them nullable after an
        // NPE fix at idx=0).
        let eq_idx_plus_1 = self
            .equation_name_mapping_spec_index(pde, &av_code, idx + 1)
            .ok()
            .and_then(|name| self.variable_table.borrow().get(&name))
            .filter(|v| v.borrow().is_equation());
        let eq_idx_minus_1 = self
            .equation_name_mapping_spec_index(pde, &av_code, idx - 1)
            .ok()
            .and_then(|name| self.variable_table.borrow().get(&name))
            .filter(|v| v.borrow().is_equation());
        // Java casts to `HMEquation` without a null check — a missing grid
        // equation would NPE at first use; the error surfaces where it is used
        // (the order-TWO branch only — order-ONE never touches `eq_cur`, as in
        // the reference).
        let eq_cur = self
            .equation_name_mapping(pde)
            .ok()
            .and_then(|name| self.variable_table.borrow().get(&name))
            .filter(|v| v.borrow().is_equation());

        // Boundary conditions with a prescribed derivative (derOrder > 0,
        // Neumann) replace the whole derivative term at the grid edge;
        // Dirichlet conditions (derOrder == 0) only supply the missing
        // neighbour value inside the stencil below.
        if is_max
            && self
                .find_bound(&pde.borrow(), BoundarySide::Right, &av_code)?
                .der_order()
                > 0
        {
            self.add_bound_tokens(new_rp, pde, BoundarySide::Right, &av_code)?;
        } else if is_first
            && self
                .find_bound(&pde.borrow(), BoundarySide::Left, &av_code)?
                .der_order()
                > 0
        {
            self.add_bound_tokens(new_rp, pde, BoundarySide::Left, &av_code)?;
        } else if operand.order() == Some(PdeOrder::One) {
            // Central difference: (u[i+1] - u[i-1]) / (2h), built in postfix
            // token order (the reference's quirk — the expression keeps its
            // original `type`).
            let step = self.step_size(av)?;
            let uc = Rc::new(RefCell::new(HmVariable::unnamed_const(step)));
            if is_max {
                self.add_bound_tokens(new_rp, pde, BoundarySide::Right, &av_code)?;
            } else {
                new_rp.add_operand(self.stencil_eq(eq_idx_plus_1, pde, idx + 1)?);
            }
            if is_first {
                self.add_bound_tokens(new_rp, pde, BoundarySide::Left, &av_code)?;
            } else {
                new_rp.add_operand(self.stencil_eq(eq_idx_minus_1, pde, idx - 1)?);
            }
            new_rp.add(ExpToken::Operator(ExpOperator::sub()));
            new_rp.add_operand(Rc::new(RefCell::new(HmVariable::unnamed_const(2.0))));
            new_rp.add_operand(uc);
            new_rp.add(ExpToken::Operator(ExpOperator::mult()));
            new_rp.add(ExpToken::Operator(ExpOperator::div()));
        } else if operand.order() == Some(PdeOrder::Two) {
            // Second difference: (u[i-1] - 2u[i] + u[i+1]) / h² — note the
            // reference's term order (minus neighbour first).
            let step = self.step_size(av)?;
            let uc = Rc::new(RefCell::new(HmVariable::unnamed_const(step.powf(2.0))));
            if is_first {
                self.add_bound_tokens(new_rp, pde, BoundarySide::Left, &av_code)?;
            } else {
                new_rp.add_operand(self.stencil_eq(eq_idx_minus_1, pde, idx - 1)?);
            }
            let eq_cur = eq_cur.clone().ok_or_else(|| {
                Diagnostic::new(format!(
                    "FDM: grid equation `{}` is missing",
                    pde.borrow().code()
                ))
            })?;
            new_rp.add_operand(Rc::new(RefCell::new(HmVariable::unnamed_const(2.0))));
            new_rp.add_operand(eq_cur);
            new_rp.add(ExpToken::Operator(ExpOperator::mult()));
            new_rp.add(ExpToken::Operator(ExpOperator::sub()));
            if is_max {
                self.add_bound_tokens(new_rp, pde, BoundarySide::Right, &av_code)?;
            } else {
                new_rp.add_operand(self.stencil_eq(eq_idx_plus_1, pde, idx + 1)?);
            }
            new_rp.add(ExpToken::Operator(ExpOperator::add()));
            new_rp.add_operand(uc);
            new_rp.add(ExpToken::Operator(ExpOperator::div()));
        }
        // Orders three/four/five (and a missing order): the reference adds
        // nothing.
        Ok(())
    }

    /// The stencil-neighbour equation operand — `EXPOperand(eq_idx_±_1!!)` in
    /// the reference (NPE when the grid copy is missing).
    fn stencil_eq(
        &self,
        found: Option<Rc<RefCell<HmVariable>>>,
        pde: &Rc<RefCell<HmVariable>>,
        idx: i64,
    ) -> Result<Rc<RefCell<HmVariable>>, Diagnostic> {
        found.ok_or_else(|| {
            Diagnostic::new(format!(
                "FDM: grid equation `{}` at index {} is missing",
                pde.borrow().code(),
                idx
            ))
        })
    }

    fn step_size(&self, av: &Rc<RefCell<HmVariable>>) -> Result<f64, Diagnostic> {
        av.borrow().step_size().ok_or_else(|| {
            Diagnostic::new(format!(
                "spatial variable `{}`: cannot compute step size",
                av.borrow().code()
            ))
        })
    }

    /// Append the boundary condition's value expression tokens verbatim (the
    /// reference shares the tokens; the port clones them — the operand handles
    /// inside stay shared).
    fn add_bound_tokens(
        &self,
        new_rp: &mut HmExpression,
        pde: &Rc<RefCell<HmVariable>>,
        side: BoundarySide,
        av_code: &str,
    ) -> Result<(), Diagnostic> {
        let value = {
            let pde_var = pde.borrow();
            let bound = self.find_bound(&pde_var, side, av_code)?;
            bound.value().cloned().ok_or_else(|| {
                Diagnostic::new(format!(
                    "boundary of `{}` on `{}` {} side has no value",
                    pde_var.code(),
                    av_code,
                    side_name(side)
                ))
            })?
        };
        for token in value.tokens() {
            new_rp.add(token.clone());
        }
        Ok(())
    }

    /// `HMPartialDerivativeEquation.getBound` — the unique boundary condition
    /// on the given side (a `BOTH` boundary matches either side) for the given
    /// spatial variable. The IR's `get_bound` panics on a wrong count (the
    /// Java reference throws); this version returns a [`Diagnostic`] with the
    /// reference's message.
    fn find_bound<'a>(
        &self,
        pde: &'a HmVariable,
        side: BoundarySide,
        apx_code: &str,
    ) -> Result<&'a HmBoundaryCondition, Diagnostic> {
        let matched: Vec<&HmBoundaryCondition> = pde
            .boundaries()
            .unwrap_or(&[])
            .iter()
            .filter(|bound| bound.side() == Some(side) || bound.side() == Some(BoundarySide::Both))
            .filter(|bound| {
                bound
                    .spatial_var()
                    .is_some_and(|var| var.borrow().code() == apx_code)
            })
            .collect();
        if matched.len() != 1 {
            return Err(Diagnostic::new(format!(
                "Incorrect count of boundaries for {} side(s) of {}: {}",
                side_name(side),
                pde.code(),
                matched.len()
            )));
        }
        Ok(matched[0])
    }

    // ------------------------------------------------------------------
    // Phase 6: finish
    // ------------------------------------------------------------------

    /// `finishPhase` — drop the approximated originals and evaluate every
    /// derivative equation's initial condition.
    fn finish_phase(&mut self) -> Result<(), Diagnostic> {
        for variable in &self.approximated_variables {
            let code = variable.borrow().code().to_owned();
            self.variable_table.borrow_mut().remove(&code);
        }
        for equation in &self.approximated_equations {
            let code = equation.borrow().code().to_owned();
            self.variable_table.borrow_mut().remove(&code);
        }

        // Calculate the initial values for the ODEs.
        for code in self.variable_table.borrow().key_set() {
            let variable = self
                .variable_table
                .borrow()
                .get(&code)
                .expect("code from key_set");
            if variable.borrow().is_derivative() {
                let initial = variable.borrow().initial().cloned().ok_or_else(|| {
                    Diagnostic::new(format!(
                        "derivative equation `{code}` has no initial condition"
                    ))
                })?;
                initial_value::calculate(&initial)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Name mapping & helpers
    // ------------------------------------------------------------------

    /// `equationNameMapping` — `<code>___apx_<idx1>_<idx2>...` over the
    /// approximated variables in approximation order.
    fn equation_name_mapping(
        &self,
        equation: &Rc<RefCell<HmVariable>>,
    ) -> Result<String, Diagnostic> {
        if !self.contains_approximated_equation(equation) {
            return Err(Diagnostic::new(format!(
                "FDM converter doesn't contain {}",
                equation.borrow().code()
            )));
        }
        let mut name = String::from(equation.borrow().code());
        name.push_str(APX_PREFIX);
        for variable in &self.approximated_variables {
            let code = variable.borrow().code().to_owned();
            let idx = self.iterator().index_of(&code).ok_or_else(|| {
                Diagnostic::new(format!("FDM: spatial variable `{code}` has no grid index"))
            })?;
            name.push('_');
            name.push_str(&idx.to_string());
        }
        Ok(name)
    }

    /// `equationNameMappingSpecIndex` — as [`Converter::equation_name_mapping`],
    /// but with the given spatial variable's component replaced by
    /// `spec_value` (used for the idx±1 stencil neighbours).
    fn equation_name_mapping_spec_index(
        &self,
        equation: &Rc<RefCell<HmVariable>>,
        av_code: &str,
        spec_value: i64,
    ) -> Result<String, Diagnostic> {
        if !self.contains_approximated_equation(equation) {
            return Err(Diagnostic::new(format!(
                "FDM converter doesn't contain {}",
                equation.borrow().code()
            )));
        }
        let mut name = String::from(equation.borrow().code());
        name.push_str(APX_PREFIX);
        for variable in &self.approximated_variables {
            let code = variable.borrow().code().to_owned();
            name.push('_');
            if code == av_code {
                name.push_str(&spec_value.to_string());
            } else {
                let idx = self.iterator().index_of(&code).ok_or_else(|| {
                    Diagnostic::new(format!("FDM: spatial variable `{code}` has no grid index"))
                })?;
                name.push_str(&idx.to_string());
            }
        }
        Ok(name)
    }

    /// `apxVarNameMapping` — the per-grid-point constant variable's code for a
    /// spatial variable (`<code>___apx_<index>`).
    fn apx_var_name_mapping(
        &self,
        variable: &Rc<RefCell<HmVariable>>,
    ) -> Result<String, Diagnostic> {
        let code = variable.borrow().code().to_owned();
        let idx = self.iterator().index_of(&code).ok_or_else(|| {
            Diagnostic::new(format!("FDM: spatial variable `{code}` has no grid index"))
        })?;
        Ok(format!("{}{}_{}", code, APX_PREFIX, idx))
    }

    /// `getMappedVar` — map a variable onto its grid counterpart: untouched
    /// variables and unnamed constants stay; sampled spatial variables become
    /// per-point constants; approximated equations become their grid copies.
    fn get_mapped_var(
        &self,
        variable: &Rc<RefCell<HmVariable>>,
    ) -> Result<Rc<RefCell<HmVariable>>, Diagnostic> {
        // Java's `when` order matters: the not-approximated/unnamed branch
        // first (identity — `Rc::ptr_eq`).
        if self
            .not_approximated
            .iter()
            .any(|known| Rc::ptr_eq(known, variable))
            || variable.borrow().is_unnamed_const()
        {
            return Ok(Rc::clone(variable));
        }
        if variable.borrow().is_sampled_spatial() {
            let const_code = self.apx_var_name_mapping(variable)?;
            return self
                .variable_table
                .borrow()
                .get(&const_code)
                .ok_or_else(|| {
                    Diagnostic::new(format!("FDM: mapped constant `{const_code}` is missing"))
                });
        }
        if variable.borrow().is_equation() {
            let name = self.equation_name_mapping(variable)?;
            return self.variable_table.borrow().get(&name).ok_or_else(|| {
                Diagnostic::new(format!("FDM: mapped equation `{name}` is missing"))
            });
        }
        Err(Diagnostic::new(format!(
            "Cant find mapped variable: {}",
            variable.borrow().code()
        )))
    }

    // Iterator accessors (keep borrows short).

    fn iterator(&self) -> &IndexIterator {
        self.index_iterator
            .as_ref()
            .expect("iterator built in the prepare phase")
    }

    fn iter_start(&mut self) -> Result<(), Diagnostic> {
        self.index_iterator
            .as_mut()
            .expect("iterator built in the prepare phase")
            .start()
    }

    fn iter_next(&mut self) -> Result<(), Diagnostic> {
        self.index_iterator
            .as_mut()
            .expect("iterator built in the prepare phase")
            .next()
    }

    fn iter_at_end(&self) -> Result<bool, Diagnostic> {
        self.index_iterator
            .as_ref()
            .expect("iterator built in the prepare phase")
            .at_end()
    }
}

/// `HMBoundaryCondition.SideType.name()` — the Java enum name, used in the
/// reference's error messages.
fn side_name(side: BoundarySide) -> &'static str {
    match side {
        BoundarySide::Left => "LEFT",
        BoundarySide::Right => "RIGHT",
        BoundarySide::Both => "BOTH",
    }
}
