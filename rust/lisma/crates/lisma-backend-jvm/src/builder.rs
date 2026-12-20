//! The compiled-model class builder — port of `hsm-jvm`'s
//! `AnalyzedHybridSystemClassBuilder`, THE emitted-shape reference.
//!
//! Renders the analyzed hybrid system directly to Java source against the
//! `hsm-jvm-calcmodel` types: the differential/algebraic equation methods,
//! the state graph (states, guards with their event-function groups,
//! setters), the pseudo states and the initial conditions
//! ([`InitialStateProvider.initialState`]). Everything the model needs at
//! runtime is generated code — no serialized HSM, no compiler-internal
//! module at runtime.
//!
//! The rendering is byte-faithful to the reference's template (including its
//! idiosyncratic indentation), so the emitted source is golden-stable against
//! renderer drift; parity of behavior, however, only needs the numeric
//! content to agree (the runner reads the `DaeSystem`, not the formatting).
//! Equation order follows the IR's declaration order (byte-parity with the
//! reference's `HashMap` iteration order was dropped by decision).

use std::cell::RefCell;
use std::rc::Rc;

use lisma_hsm::HmExpression;
use lisma_hsm::HmTransaction;
use lisma_hsm::HmVariable;
use lisma_hsm::HmVariableTable;
use lisma_hsm::Hsm;
use lisma_hsm::{INIT_STATE, TIME};

/// A shared variable handle (the IR's sharing model).
type VarHandle = Rc<RefCell<HmVariable>>;

use crate::events;
use crate::index_provider::EquationIndexProvider;

/// hsm-core `HSM.INIT_STATE` — the state every model is created with.
const INIT_STATE_CODE: &str = INIT_STATE;
/// `HybridSystem.INIT_PSEUDO_STATE` — the synthetic pseudo state holding the
/// per-pseudo-state guards.
const INIT_PSEUDO_STATE: &str = "initPseudo";

/// The table's setters in declaration order (the IR's `IndexMap` order) —
/// the order `render_setters` emits a state's setter map in.
fn setters_in_declaration_order(table: &HmVariableTable) -> Vec<(String, HmExpression)> {
    table
        .setters()
        .iter()
        .map(|(key, expression)| (key.clone(), expression.clone()))
        .collect()
}

/// The calcmodel types the emitted class imports, in the reference's order.
const IMPORT_CLASSES: [&str; 12] = [
    "ru.nstu.isma.compiler.hsm.jvm.calcmodel.DifferentialEquation",
    "ru.nstu.isma.compiler.hsm.jvm.calcmodel.AlgebraicEquation",
    "ru.nstu.isma.compiler.hsm.jvm.calcmodel.HybridSystem",
    "ru.nstu.isma.compiler.hsm.jvm.calcmodel.DaeSystem",
    "ru.nstu.isma.compiler.hsm.jvm.calcmodel.Guard",
    "ru.nstu.isma.compiler.hsm.jvm.calcmodel.EventFunctionGroup",
    "ru.nstu.isma.compiler.hsm.jvm.calcmodel.EventFunction",
    "ru.nstu.isma.compiler.hsm.jvm.calcmodel.InitialStateProvider",
    "java.util.Map",
    "java.util.HashMap",
    "java.util.List",
    "java.util.ArrayList",
];

/// `AnalyzedHybridSystemClassBuilder` — renders the model class source.
pub struct ClassBuilder<'a> {
    hsm: &'a Hsm,
    package_name: String,
    class_name: String,
    indices: EquationIndexProvider,
}

impl<'a> ClassBuilder<'a> {
    pub fn new(
        hsm: &'a Hsm,
        package_name: impl Into<String>,
        class_name: impl Into<String>,
    ) -> Self {
        let indices = EquationIndexProvider::new(hsm);
        Self {
            hsm,
            package_name: package_name.into(),
            class_name: class_name.into(),
            indices,
        }
    }

    /// `buildSourceCode()` — the full class source.
    pub fn build_source_code(&self) -> Result<String, String> {
        Ok(render_class_template(
            &self.package_name,
            &self.render_imports(),
            &self.class_name,
            &self.render_initial_state()?,
            &self.render_dae_system()?,
            &self.render_states()?,
            &self.render_pseudo_states()?,
        ))
    }

    /// `renderInitialState()` — every ODE initial condition baked as a
    /// literal; the TIME variable's initial condition is the run's start
    /// time (the `HSM.initTimeEquation` semantics the runner used to apply).
    fn render_initial_state(&self) -> Result<String, String> {
        let table_handle = self.hsm.variable_table();
        let table = table_handle.borrow();
        let odes = table.get_odes();
        let mut assignments = Vec::with_capacity(odes.len());
        for ode in &odes {
            let code = ode.borrow().code().to_owned();
            let index = self
                .indices
                .get_differential_equation_index(&code)
                .ok_or_else(|| format!("No differential-equation index for {code}"))?;
            let value = if code == TIME {
                "startTime".to_owned()
            } else {
                crate::double::render_literal(ode.borrow().initial_value())
            };
            assignments.push(format!("        y[{index}] = {value};"));
        }

        Ok(format!(
            "public double[] initialState(double startTime) {{\n    double[] y = new double[{}];\n{}\n    return y;\n}}",
            odes.len(),
            assignments.join("\n")
        ))
    }

    /// `renderDaeSystem()` — the main DAE system is the init state's (global
    /// table's) equations.
    fn render_dae_system(&self) -> Result<String, String> {
        let table_handle = self.hsm.variable_table();
        let table = table_handle.borrow();
        let des = self.render_differential_equations(&table.get_odes())?;
        let aes = self.render_algebraic_equations(&table.get_algs())?;

        Ok(format!(
            "private static DaeSystem buildDaeSystem() {{\n    return new DaeSystem(\n        new DifferentialEquation[] {{{des}}},\n        new AlgebraicEquation[] {{{aes}}}\n    );\n}}"
        ))
    }

    /// `renderStates()` — the init state plus every other automaton state.
    fn render_states(&self) -> Result<String, String> {
        let table_handle = self.hsm.variable_table();
        let table = table_handle.borrow();
        let mut entries = Vec::new();
        let init_setters = setters_in_declaration_order(&table);
        entries.push(self.render_state_put(
            INIT_STATE_CODE,
            &table.get_odes(),
            &table.get_algs(),
            &self.get_transactions(INIT_STATE_CODE),
            &init_setters,
        )?);
        drop(table);

        let states = self.hsm.automata().states();
        for state in states.values() {
            if INIT_STATE_CODE == state.code() {
                continue;
            }
            let state_table = state.variables().borrow();
            let state_setters = setters_in_declaration_order(&state_table);
            entries.push(self.render_state_put(
                state.code(),
                &state_table.get_odes(),
                &state_table.get_algs(),
                &self.get_transactions(state.code()),
                &state_setters,
            )?);
        }

        Ok(format!(
            "private static Map<String, HybridSystem.State> buildStates() {{\n    Map<String, HybridSystem.State> states = new HashMap<>();\n{}\n    return states;\n}}",
            entries
                .iter()
                .map(|entry| format!("    {entry}"))
                .collect::<Vec<_>>()
                .join("\n")
        ))
    }

    fn render_state_put(
        &self,
        code: &str,
        odes: &[VarHandle],
        algs: &[VarHandle],
        transactions: &[HmTransaction],
        setters: &[(String, HmExpression)],
    ) -> Result<String, String> {
        Ok(format!(
            "states.put(\"{code}\", new HybridSystem.State(\"{code}\",\n    List.of({}),\n    List.of({}),\n    List.of({}),\n    List.of({})));",
            self.render_differential_equations(odes)?,
            self.render_algebraic_equations(algs)?,
            self.render_guards(transactions)?,
            self.render_setters(setters)?,
        ))
    }

    /// `renderPseudoStates()` — the synthetic `initPseudo` state (one guard
    /// per pseudo state, checking its condition) plus every pseudo state
    /// with its local equations.
    fn render_pseudo_states(&self) -> Result<String, String> {
        let mut entries = Vec::new();
        let all_pseudo_states = self.hsm.automata().get_all_pseudo_states();
        if !all_pseudo_states.is_empty() {
            let mut guards = Vec::with_capacity(all_pseudo_states.len());
            for pseudo_state in &all_pseudo_states {
                let condition = pseudo_state.condition().ok_or_else(|| {
                    format!("Pseudo state {} has no condition", pseudo_state.code())
                })?;
                guards.push(self.render_guard(
                    INIT_PSEUDO_STATE,
                    pseudo_state.code(),
                    &condition,
                )?);
            }
            entries.push(format!(
                "pseudoStates.put(\"{INIT_PSEUDO_STATE}\", new HybridSystem.State(\"{INIT_PSEUDO_STATE}\",\n    List.of(),\n    List.of(),\n    List.of({}),\n    List.of()));",
                guards.join(", ")
            ));
        }
        for pseudo_state in &all_pseudo_states {
            entries.push(self.render_pseudo_state_put(pseudo_state)?);
        }

        Ok(format!(
            "private static Map<String, HybridSystem.State> buildPseudoStates() {{\n    Map<String, HybridSystem.State> pseudoStates = new HashMap<>();\n{}\n    return pseudoStates;\n}}",
            entries
                .iter()
                .map(|entry| format!("    {entry}"))
                .collect::<Vec<_>>()
                .join("\n")
        ))
    }

    fn render_pseudo_state_put(
        &self,
        pseudo_state: &lisma_hsm::HmPseudoState,
    ) -> Result<String, String> {
        let code = pseudo_state.code().to_owned();
        let state_table = pseudo_state.variables().borrow();
        let pseudo_setters = setters_in_declaration_order(&state_table);
        Ok(format!(
            "pseudoStates.put(\"{code}\", new HybridSystem.State(\"{code}\",\n    List.of({}),\n    List.of({}),\n    List.of(),\n    List.of({})));",
            self.render_differential_equations(&state_table.get_odes())?,
            self.render_algebraic_equations(&state_table.get_algs())?,
            self.render_setters(&pseudo_setters)?,
        ))
    }

    /// `getTransactions(fromStateCode)` — the transitions leaving a state,
    /// in declaration order (the reference's `filter().toSet()`).
    fn get_transactions(&self, from_state_code: &str) -> Vec<HmTransaction> {
        self.hsm
            .automata()
            .transactions()
            .iter()
            .filter(|tr| tr.source().code() == from_state_code)
            .cloned()
            .collect()
    }

    fn render_differential_equations(&self, odes: &[VarHandle]) -> Result<String, String> {
        let mut rendered = Vec::with_capacity(odes.len());
        for ode in odes {
            let code = ode.borrow().code().to_owned();
            let right_part = ode
                .borrow()
                .right_part()
                .cloned()
                .ok_or_else(|| format!("Differential equation {code} has no right part"))?;
            rendered.push(self.render_differential_equation(&code, &right_part)?);
        }
        Ok(rendered.join(", "))
    }

    fn render_differential_equation(
        &self,
        code: &str,
        right_part: &HmExpression,
    ) -> Result<String, String> {
        let index = self
            .indices
            .get_differential_equation_index(code)
            .ok_or_else(|| format!("No differential-equation index for {code}"))?;
        let de = self.render_with_rhs(right_part)?;
        Ok(format!(
            "new DifferentialEquation(\"{code}\", {index}, {de})"
        ))
    }

    /// `renderWithRhs` — the DE lambda plus its description string.
    fn render_with_rhs(&self, right_part: &HmExpression) -> Result<String, String> {
        let expression = self.build_expression(right_part, false, true)?;
        Ok(format!("(y, rhs) -> ({expression}), \"{expression}\""))
    }

    fn render_algebraic_equations(&self, algs: &[VarHandle]) -> Result<String, String> {
        let mut rendered = Vec::with_capacity(algs.len());
        for ae in algs {
            rendered.push(self.render_algebraic_equation(ae)?);
        }
        Ok(rendered.join(", "))
    }

    fn render_algebraic_equation(&self, ae: &VarHandle) -> Result<String, String> {
        let code = ae.borrow().code().to_owned();
        let right_part = ae
            .borrow()
            .right_part()
            .cloned()
            .ok_or_else(|| format!("Algebraic equation {code} has no right part"))?;
        let expression = self.build_expression(&right_part, true, false)?;
        let index = self
            .indices
            .get_algebraic_equation_index(&code)
            .ok_or_else(|| format!("No algebraic-equation index for {code}"))?;
        Ok(format!(
            "new AlgebraicEquation(\"{code}\", {index}, (y) -> ({expression}), \"{expression}\")"
        ))
    }

    fn render_guards(&self, transactions: &[HmTransaction]) -> Result<String, String> {
        let mut rendered = Vec::with_capacity(transactions.len());
        for transaction in transactions {
            let condition = transaction.condition();
            let condition = condition.as_ref().ok_or_else(|| {
                format!(
                    "Transition {} -> {} has no condition",
                    transaction.source().code(),
                    transaction.target().code()
                )
            })?;
            rendered.push(self.render_guard(
                transaction.source().code(),
                transaction.target().code(),
                condition,
            )?);
        }
        Ok(rendered.join(", "))
    }

    fn render_guard(
        &self,
        from_state: &str,
        to_state: &str,
        right_part: &HmExpression,
    ) -> Result<String, String> {
        Ok(format!(
            "guard(\"{from_state}\", \"{to_state}\", {}, {})",
            self.render_with_rhs(right_part)?,
            self.render_event_function_group(right_part)?
        ))
    }

    fn render_setters(&self, setters: &[(String, HmExpression)]) -> Result<String, String> {
        let mut rendered = Vec::with_capacity(setters.len());
        for (code, expression) in setters {
            rendered.push(self.render_differential_equation(code, expression)?);
        }
        Ok(rendered.join(", "))
    }

    fn render_event_function_group(&self, guard: &HmExpression) -> Result<String, String> {
        let event_function_group = events::evaluate(guard)?;
        Ok(format!(
            "new EventFunctionGroup({}, new ArrayList<>(List.of({})))",
            self.render_step_choice_rule(&event_function_group)?,
            self.render_event_functions(&event_function_group)?
        ))
    }

    fn render_step_choice_rule(
        &self,
        event_function_group: &lisma_hsm::HmEventFunctionGroup,
    ) -> Result<String, String> {
        use lisma_hsm::OperatorCode;
        let rule_value = match event_function_group.operator_code() {
            None => "NONE",
            Some(OperatorCode::And) => "MAX",
            Some(OperatorCode::Or) => "MIN",
            Some(other) => {
                return Err(format!("Unknown operator code \"{other}\""));
            }
        };
        Ok(format!("EventFunctionGroup.StepChoiceRule.{rule_value}"))
    }

    fn render_event_functions(
        &self,
        event_function_group: &lisma_hsm::HmEventFunctionGroup,
    ) -> Result<String, String> {
        let mut rendered = Vec::with_capacity(event_function_group.expressions().len());
        for expression in event_function_group.expressions() {
            rendered.push(self.render_event_function(expression)?);
        }
        Ok(rendered.join(", "))
    }

    fn render_event_function(&self, expression: &HmExpression) -> Result<String, String> {
        Ok(format!(
            "new EventFunction({})",
            self.render_with_rhs(expression)?
        ))
    }

    fn render_imports(&self) -> String {
        IMPORT_CLASSES
            .iter()
            .map(|class| format!("import {class};"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A fresh expression builder bound to this builder's index provider.
    ///
    /// The reference keeps one builder per model class; the inlining set only
    /// lives within a single top-level `buildExpression` call (balanced
    /// add/remove), so a per-call builder is equivalent.
    fn build_expression(
        &self,
        exp: &HmExpression,
        need_deep_alg_calc: bool,
        for_ode: bool,
    ) -> Result<String, String> {
        crate::expression_builder::build_expression_for(
            &self.indices,
            exp,
            need_deep_alg_calc,
            for_ode,
        )
    }
}

/// `renderClassTemplate` — byte-faithful to the reference's raw-string
/// template, idiosyncratic indentation included (the first `package`/import
/// line carries the template's 12-space indent; the file ends with the
/// template's closing indent and no trailing newline).
fn render_class_template(
    package_name: &str,
    import_statements: &str,
    class_name: &str,
    initial_state: &str,
    dae_system: &str,
    states: &str,
    pseudo_states: &str,
) -> String {
    format!(
        "\n            package {package_name};\n            {import_statements}\n\n            /**\n             * Generated by ISMA\n            */\n\n            public class {class_name} extends HybridSystem implements InitialStateProvider {{\n                public {class_name}() {{\n                    super(buildDaeSystem(), buildStates(), buildPseudoStates());\n                }}\n\n            {initial_state}\n\n            {dae_system}\n\n            {states}\n\n            {pseudo_states}\n\n                private static Guard guard(String fromStateName, String toStateName, Guard.GuardPredicate predicate, String description, EventFunctionGroup eventFunctionGroup) {{\n                    Guard guard = new Guard(fromStateName, toStateName, predicate, description);\n                    guard.setEventFunctionGroup(eventFunctionGroup);\n                    return guard;\n                }}\n            }}\n\n            "
    )
}
