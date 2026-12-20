//! The compiled-model source builder — the native sibling of
//! `lisma-backend-jvm`'s `ClassBuilder`.
//!
//! Renders an analyzed HSM — single-state or full hybrid — as a std-only
//! Rust file implementing the Model ABI v1 exports
//! (`simulation-api/src/abi.rs`): baked metadata (counts, equation codes in
//! declaration order), the initial conditions, the rhs over the **active**
//! equation set (AE part first, then the DE part with rhs visibility — the
//! `HsmSimulationModel.calculateRhs` order over the flat
//! `[de(n_de) | ae(n_ae)]` buffer), and the hybrid machinery: the state
//! graph (states, guards, transitions, pseudo states), the single-call
//! `check_transition` (rhs recompute → guards → in-place y-setters →
//! equation-set patch → state advance — everything
//! `HsmSimulationModel.checkTransitions` does), and the per-state event
//! functions with their baked `StepChoiceRule`s.
//!
//! The emission semantics mirror `lisma-backend-jvm` and the calcmodel
//! runtime exactly where the two meet:
//!
//! - equation order follows the IR's declaration order (the `y[idx]` /
//!   column layout the JVM backend bakes);
//! - each state's equation table holds only the equations its own variable
//!   table declares (the overrides `HybridSystem.addChanges` patches into
//!   the active system); the active set starts as the global (init state's)
//!   equations and is patched in place by `DaeSystemChangeSet.apply`'s slot
//!   semantics (`mapDeIndexToArrayIndex` for DEs, direct indexing for AEs);
//! - setters apply to `y` in place in the JVM runner's iteration order of
//!   `changeSet.initialValueSetters` — ascending by state index (a
//!   `HashMap<Integer, _>` bucket order);
//! - guards evaluate against the freshly recomputed rhs (`findFirst` on the
//!   current state's guards; every `initPseudo` guard fires), and event
//!   functions read the **current** state's guards, exactly as
//!   `hybridSystem.currentState.guards` does.
//!
//! Single-state models are the trivial automaton case: one state (init), no
//! guards, no events — the same machinery, inert.
//!
//! The rendering is deterministic — stable ordering, no timestamps or
//! run-varying codes (the pseudo states' generated UUID codes never surface:
//! they are addressed by declaration-order index) — so the emitted source is
//! golden-stable.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use lisma_hsm::HmExpression;
use lisma_hsm::HmTransaction;
use lisma_hsm::HmVariable;
use lisma_hsm::HmVariableTable;
use lisma_hsm::Hsm;
use lisma_hsm::{OperatorCode, INIT_STATE, TIME};

/// A shared variable handle (the IR's sharing model).
type VarHandle = Rc<RefCell<HmVariable>>;

use crate::double::rust_literal;
use crate::events;
use crate::expression_builder::build_expression_for;
use crate::index_provider::EquationIndexProvider;

/// `SourceBuilder` — renders the model's Rust source.
pub struct SourceBuilder<'a> {
    hsm: &'a Hsm,
    indices: EquationIndexProvider,
    /// The rendered equation/guard/event function items (accumulated while
    /// the state plans are built, emitted before the tables).
    fn_items: String,
    de_counter: usize,
    ae_counter: usize,
    guard_counter: usize,
    event_counter: usize,
}

/// One state's (or pseudo state's) baked tables — the JVM backend's
/// `HybridSystem.State` lists, as named function items.
struct StatePlan {
    /// `(equation index, function item name)` — the equations the state's
    /// own table declares (the overrides `addChanges` patches in).
    de: Vec<(usize, String)>,
    ae: Vec<(usize, String)>,
    /// `(y index, function item name)` — the state's setters, in the table's
    /// declaration order (the runtime applies them in index order).
    setters: Vec<(usize, String)>,
    /// `(guard function item name, target state index)` — the transitions
    /// leaving the state, in declaration order.
    guards: Vec<(String, usize)>,
    /// `(event function item name, StepChoiceRule)` — the guards' event
    /// functions flattened in guard order (the `events` getter's list).
    events: Vec<(String, i32)>,
}

impl<'a> SourceBuilder<'a> {
    pub fn new(hsm: &'a Hsm) -> Self {
        let indices = EquationIndexProvider::new(hsm);
        Self {
            hsm,
            indices,
            fn_items: String::new(),
            de_counter: 0,
            ae_counter: 0,
            guard_counter: 0,
            event_counter: 0,
        }
    }

    /// The full module source.
    pub fn build_source_code(&self) -> Result<String, String> {
        // Self holds the counter state while the plans are built; the plan
        // construction is pure IR → (names, items), so a cloned builder runs
        // it and the arrays render from the resulting plans.
        let mut builder = SourceBuilder {
            hsm: self.hsm,
            indices: EquationIndexProvider::new(self.hsm),
            fn_items: String::new(),
            de_counter: 0,
            ae_counter: 0,
            guard_counter: 0,
            event_counter: 0,
        };
        builder.build()
    }

    fn build(&mut self) -> Result<String, String> {
        let table_handle = self.hsm.variable_table();
        let table = table_handle.borrow();
        let odes = table.get_odes();
        let algs = table.get_algs();

        // The state emission order: init first (its equations are the global
        // ones — the initial active DaeSystem), then the automaton's states
        // in declaration order (the JVM backend's `renderStates` order).
        let mut state_codes: Vec<String> = vec![INIT_STATE.to_owned()];
        state_codes.extend(
            self.hsm
                .automata()
                .states()
                .values()
                .filter(|state| state.code() != INIT_STATE)
                .map(|state| state.code().to_owned()),
        );
        let state_indices: HashMap<String, usize> = state_codes
            .iter()
            .enumerate()
            .map(|(index, code)| (code.clone(), index))
            .collect();
        drop(table);

        // The global equation functions (EQ_DE_*/EQ_AE_*) — the init state's
        // equations and the initial active set.
        let table_handle = self.hsm.variable_table();
        let table = table_handle.borrow();
        let mut global_de_names: Vec<String> = Vec::with_capacity(odes.len());
        for ode in table.get_odes() {
            global_de_names.push(self.render_de_function(&ode)?);
        }
        let mut global_ae_names: Vec<String> = Vec::with_capacity(algs.len());
        for ae in table.get_algs() {
            global_ae_names.push(self.render_ae_function(&ae)?);
        }
        drop(table);

        // The state plans (equations, setters, guards, events).
        let mut plans: Vec<StatePlan> = Vec::with_capacity(state_codes.len());
        for (index, code) in state_codes.iter().enumerate() {
            let plan = if index == 0 {
                // The init state IS the global table: its equation tables
                // reference the global functions already rendered.
                let table_handle = self.hsm.variable_table();
                let table = table_handle.borrow();
                self.build_plan(
                    &table.get_odes(),
                    &table.get_algs(),
                    code,
                    &state_indices,
                    Some((&global_de_names, &global_ae_names)),
                    &setters_in_declaration_order(&table),
                )?
            } else {
                let state = self
                    .hsm
                    .automata()
                    .get_state(code)
                    .ok_or_else(|| format!("State {code} is not registered"))?;
                let state_table = state.variables().borrow();
                self.build_plan(
                    &state_table.get_odes(),
                    &state_table.get_algs(),
                    code,
                    &state_indices,
                    None,
                    &setters_in_declaration_order(&state_table),
                )?
            };
            plans.push(plan);
        }

        // The pseudo-state plans (declaration order).
        let pseudo_states = self.hsm.automata().get_all_pseudo_states();
        let mut pseudo_plans: Vec<StatePlan> = Vec::with_capacity(pseudo_states.len());
        let mut pseudo_guards: Vec<(String, usize)> = Vec::with_capacity(pseudo_states.len());
        for (index, pseudo_state) in pseudo_states.iter().enumerate() {
            let condition = pseudo_state
                .condition()
                .ok_or_else(|| format!("Pseudo state {} has no condition", pseudo_state.code()))?;
            let guard = self.render_guard_function(&condition)?;
            pseudo_guards.push((guard, index));
            let state_table = pseudo_state.variables().borrow();
            pseudo_plans.push(self.build_plan(
                &state_table.get_odes(),
                &state_table.get_algs(),
                pseudo_state.code(),
                &state_indices,
                None,
                &setters_in_declaration_order(&state_table),
            )?);
        }
        drop(pseudo_states);

        // Assemble the module.
        let state_count = plans.len();
        let pseudo_count = pseudo_plans.len();
        let event_count: usize = plans.iter().map(|plan| plan.events.len()).sum();

        let mut out = String::new();
        out.push_str(&render_header());
        out.push_str(&render_constants(
            odes.len(),
            algs.len(),
            state_count,
            pseudo_count,
            event_count,
        ));
        out.push_str(&self.fn_items);
        out.push_str(&render_global_equation_tables(
            &global_de_names,
            &global_ae_names,
        ));
        out.push_str(&render_codes(&self.global_codes()?));
        out.push_str(&render_state_tables(&plans));
        out.push_str(&render_event_tables(&plans));
        out.push_str(&render_pseudo_tables(
            &pseudo_plans,
            &pseudo_guards,
            pseudo_count,
        ));
        out.push_str(&render_active_set_tables(&self.global_de_indices()?));
        out.push_str(RUNTIME_STATE);
        out.push_str(EXPORTS_PROLOGUE);
        out.push_str(&self.render_initial()?);
        out.push_str(&render_rhs_machinery());
        out.push_str(&render_check_transition());
        out.push_str(&render_event_exports());
        Ok(out)
    }

    /// The global (declaration-order) DE/AE codes.
    fn global_codes(&self) -> Result<(Vec<String>, Vec<String>), String> {
        let table_handle = self.hsm.variable_table();
        let table = table_handle.borrow();
        let de_codes = table
            .get_odes()
            .iter()
            .map(|ode| ode.borrow().code().to_owned())
            .collect();
        let ae_codes = table
            .get_algs()
            .iter()
            .map(|ae| ae.borrow().code().to_owned())
            .collect();
        Ok((de_codes, ae_codes))
    }

    /// The differential-equation index per active-array position (the global
    /// declaration order — the `mapDeIndexToArrayIndex` lookup table).
    fn global_de_indices(&self) -> Result<Vec<usize>, String> {
        let table_handle = self.hsm.variable_table();
        let table = table_handle.borrow();
        let mut indices = Vec::with_capacity(table.get_odes().len());
        for ode in table.get_odes() {
            let code = ode.borrow().code().to_owned();
            let index = self
                .indices
                .get_differential_equation_index(&code)
                .ok_or_else(|| format!("No differential-equation index for {code}"))?;
            indices.push(index);
        }
        Ok(indices)
    }

    /// One state's plan: equation overrides, setters, guards and their event
    /// functions. `global_names` — the init state's equations already
    /// rendered as the global functions (reuse instead of re-render).
    fn build_plan(
        &mut self,
        odes: &[VarHandle],
        algs: &[VarHandle],
        code: &str,
        state_indices: &HashMap<String, usize>,
        global_names: Option<(&[String], &[String])>,
        setters: &[(String, HmExpression)],
    ) -> Result<StatePlan, String> {
        let mut plan = StatePlan {
            de: Vec::with_capacity(odes.len()),
            ae: Vec::with_capacity(algs.len()),
            setters: Vec::with_capacity(setters.len()),
            guards: Vec::new(),
            events: Vec::new(),
        };

        // The DE overrides (the state table's own differential equations).
        for (position, ode) in odes.iter().enumerate() {
            let ode_code = ode.borrow().code().to_owned();
            let name = match global_names {
                Some((de_names, _)) => de_names.get(position).cloned().ok_or_else(|| {
                    format!("Missing global differential-equation function for {ode_code}")
                })?,
                None => self.render_de_function(ode)?,
            };
            let index = self
                .indices
                .get_differential_equation_index(&ode_code)
                .ok_or_else(|| format!("No differential-equation index for {ode_code}"))?;
            plan.de.push((index, name));
        }

        // The AE overrides (the state table's own algebraic equations).
        for (position, ae) in algs.iter().enumerate() {
            let ae_code = ae.borrow().code().to_owned();
            let name = match global_names {
                Some((_, ae_names)) => ae_names.get(position).cloned().ok_or_else(|| {
                    format!("Missing global algebraic-equation function for {ae_code}")
                })?,
                None => self.render_ae_function(ae)?,
            };
            let index = self
                .indices
                .get_algebraic_equation_index(&ae_code)
                .ok_or_else(|| format!("No algebraic-equation index for {ae_code}"))?;
            plan.ae.push((index, name));
        }

        // The setters (DifferentialEquations keyed by their y index).
        for (setter_code, expression) in setters {
            let name = self.render_expression_function(expression)?;
            let index = self
                .indices
                .get_differential_equation_index(setter_code)
                .ok_or_else(|| format!("No differential-equation index for {setter_code}"))?;
            plan.setters.push((index, name));
        }

        // The guards (transitions leaving the state, declaration order) and
        // their event-function groups.
        let transactions = self.get_transactions(code);
        for transaction in &transactions {
            let condition = transaction.condition().ok_or_else(|| {
                format!(
                    "Transition {} -> {} has no condition",
                    transaction.source().code(),
                    transaction.target().code()
                )
            })?;
            let target = *state_indices
                .get(transaction.target().code())
                .ok_or_else(|| {
                    format!(
                        "Transition {} -> {} has no target state",
                        transaction.source().code(),
                        transaction.target().code()
                    )
                })?;
            let guard = self.render_guard_function(condition)?;
            plan.guards.push((guard, target));
            let group = events::evaluate(condition)?;
            let rule = step_choice_rule_value(group.operator_code())?;
            for expression in group.expressions() {
                let name = self.render_event_function(expression)?;
                plan.events.push((name, rule));
            }
        }

        Ok(plan)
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

    /// A differential-equation function item: `(y, rhs) -> f64` with rhs
    /// visibility (the `renderWithRhs` shape — AE references read the rhs
    /// algebraic fragment).
    fn render_de_function(&mut self, ode: &VarHandle) -> Result<String, String> {
        let code = ode.borrow().code().to_owned();
        let right_part = ode
            .borrow()
            .right_part()
            .cloned()
            .ok_or_else(|| format!("Differential equation {code} has no right part"))?;
        self.render_expression_function(&right_part)
    }

    /// An algebraic-equation function item: `(y) -> f64`, self-contained
    /// (the referenced algebraic equations are inlined — deep algebraic
    /// calc).
    fn render_ae_function(&mut self, ae: &VarHandle) -> Result<String, String> {
        let code = ae.borrow().code().to_owned();
        let right_part = ae
            .borrow()
            .right_part()
            .cloned()
            .ok_or_else(|| format!("Algebraic equation {code} has no right part"))?;
        let name = format!("EQ_AE_{}", self.ae_counter);
        self.ae_counter += 1;
        let expression = build_expression_for(&self.indices, &right_part, true, false)?;
        self.fn_items.push_str(&format!(
            "fn {name}(y: &[f64]) -> f64 {{\n    {expression}\n}}\n\n"
        ));
        Ok(name)
    }

    /// A DE-shaped function item from an already-resolved right part (the
    /// setters and the global/init differential equations share this form).
    fn render_expression_function(&mut self, right_part: &HmExpression) -> Result<String, String> {
        let name = format!("EQ_DE_{}", self.de_counter);
        self.de_counter += 1;
        let expression = build_expression_for(&self.indices, right_part, false, true)?;
        self.fn_items.push_str(&format!(
            "fn {name}(y: &[f64], rhs: &[f64]) -> f64 {{\n    {expression}\n}}\n\n"
        ));
        Ok(name)
    }

    /// A guard predicate function item: `(y, rhs) -> bool`.
    fn render_guard_function(&mut self, condition: &HmExpression) -> Result<String, String> {
        let name = format!("GRD_{}", self.guard_counter);
        self.guard_counter += 1;
        let expression = build_expression_for(&self.indices, condition, false, true)?;
        self.fn_items.push_str(&format!(
            "fn {name}(y: &[f64], rhs: &[f64]) -> bool {{\n    {expression}\n}}\n\n"
        ));
        Ok(name)
    }

    /// An event-function function item: `(y, rhs) -> f64`.
    fn render_event_function(&mut self, expression: &HmExpression) -> Result<String, String> {
        let name = format!("EVN_{}", self.event_counter);
        self.event_counter += 1;
        let expression = build_expression_for(&self.indices, expression, false, true)?;
        self.fn_items.push_str(&format!(
            "fn {name}(y: &[f64], rhs: &[f64]) -> f64 {{\n    {expression}\n}}\n\n"
        ));
        Ok(name)
    }

    /// `renderInitialState()` — every ODE initial condition baked as a
    /// literal; the TIME variable's initial condition is the run's start
    /// time (the `HSM.initTimeEquation` semantics the runner used to apply).
    fn render_initial(&self) -> Result<String, String> {
        let table_handle = self.hsm.variable_table();
        let table = table_handle.borrow();
        let odes = table.get_odes();
        let mut assignments = Vec::with_capacity(odes.len());
        for ode in odes {
            let code = ode.borrow().code().to_owned();
            let index = self
                .indices
                .get_differential_equation_index(&code)
                .ok_or_else(|| format!("No differential-equation index for {code}"))?;
            let value = if code == TIME {
                "t_start".to_owned()
            } else {
                rust_literal(ode.borrow().initial_value())
            };
            assignments.push(format!("    y[{index}] = {value};"));
        }

        Ok(format!(
            "#[no_mangle]\npub extern \"C\" fn isma_initial(t_start: f64, out: *mut f64) {{\n    let y = unsafe {{ std::slice::from_raw_parts_mut(out, Y_LEN) }};\n    // TIME is the run's start time (the InitialStateProvider semantics).\n{}\n}}\n\n",
            assignments.join("\n")
        ))
    }
}

/// The table's setters in declaration order (the IR's `IndexMap` order) —
/// the order the JVM backend emits a state's setter map in.
fn setters_in_declaration_order(table: &HmVariableTable) -> Vec<(String, HmExpression)> {
    table
        .setters()
        .iter()
        .map(|(key, expression)| (key.clone(), expression.clone()))
        .collect()
}

/// The guard's event-function group → the ABI's `StepChoiceRule` encoding
/// (calcmodel's enum: `NONE`/`MIN`/`MAX`; the group's operator is the De
/// Morgan inversion of the guard's first logical operator — `OR` when the
/// guard used `&&`, `AND` when it used `||`).
fn step_choice_rule_value(operator_code: Option<OperatorCode>) -> Result<i32, String> {
    Ok(match operator_code {
        None => 0,
        Some(OperatorCode::Or) => 1,
        Some(OperatorCode::And) => 2,
        Some(other) => return Err(format!("Unknown operator code \"{other}\"")),
    })
}

/// The file header — deterministic content only (no timestamps, no model
/// name: the source is a pure function of the IR).
fn render_header() -> String {
    "// Generated by ISMA — lisma-backend-rust.\n//\n// Hybrid model implementing Model ABI v1: baked metadata, the state\n// graph (states, guards, transitions, pseudo states) and the\n// transition/event machinery. DO NOT EDIT — the emitted source is a\n// deterministic function of the model IR (golden tests pin it).\n\n".to_owned()
}

/// The baked shape constants: state dimension, equation counts, rhs buffer
/// length, state/pseudo-state/event counts, and the equation-function type
/// aliases.
fn render_constants(
    ode_count: usize,
    ae_count: usize,
    state_count: usize,
    pseudo_count: usize,
    event_count: usize,
) -> String {
    format!(
        "const ABI_VERSION: u32 = 1;\nconst Y_LEN: usize = {ode_count};\nconst DE_COUNT: usize = {ode_count};\nconst AE_COUNT: usize = {ae_count};\nconst RHS_LEN: usize = DE_COUNT + AE_COUNT;\nconst STATE_COUNT: usize = {state_count};\nconst PSEUDO_COUNT: usize = {pseudo_count};\nconst EVENT_COUNT: usize = {event_count};\n\ntype DeFn = fn(&[f64], &[f64]) -> f64;\ntype AeFn = fn(&[f64]) -> f64;\ntype GuardFn = fn(&[f64], &[f64]) -> bool;\n\n"
    )
}

/// The global equation function tables (the initial active equation set —
/// the init state's equations; `HybridSystem`'s `buildDaeSystem`). The
/// entries are in the global declaration order (position == index under the
/// declaration-order contract).
fn render_global_equation_tables(de_names: &[String], ae_names: &[String]) -> String {
    let de_entries: Vec<String> = de_names.iter().map(|name| format!("    {name},")).collect();
    let ae_entries: Vec<String> = ae_names.iter().map(|name| format!("    {name},")).collect();
    format!(
        "const DE_FNS: [DeFn; DE_COUNT] = {};\n\nconst AE_FNS: [AeFn; AE_COUNT] = {};\n\n",
        render_plain_array(&de_entries),
        render_plain_array(&ae_entries),
    )
}

/// The baked equation codes — NUL-terminated byte strings, in the IR's
/// declaration order (the `DE_<i>-<code>` / `AE_<i>-<code>` column order the
/// JVM backend's `DaeSystem` bakes).
fn render_codes(codes: &(Vec<String>, Vec<String>)) -> String {
    let de_codes: Vec<String> = codes
        .0
        .iter()
        .map(|code| render_byte_string(code))
        .collect();
    let ae_codes: Vec<String> = codes
        .1
        .iter()
        .map(|code| render_byte_string(code))
        .collect();
    format!(
        "static DE_CODES: [&[u8]; DE_COUNT] = {};\n\nstatic AE_CODES: [&[u8]; AE_COUNT] = {};\n\n",
        render_byte_array(&de_codes),
        render_byte_array(&ae_codes),
    )
}

/// The per-state equation tables — the JVM backend's
/// `states.put(code, new HybridSystem.State(code, DEs, AEs, guards, setters))`
/// lists, as static arrays (init state first, then declaration order).
fn render_state_tables(plans: &[StatePlan]) -> String {
    let mut out = String::new();
    let mut de_refs = Vec::with_capacity(plans.len());
    let mut ae_refs = Vec::with_capacity(plans.len());
    let mut setter_refs = Vec::with_capacity(plans.len());
    let mut guard_refs = Vec::with_capacity(plans.len());
    for (index, plan) in plans.iter().enumerate() {
        out.push_str(&format!(
            "static STATE_{index}_DE: [(usize, DeFn); {}] = {};\n\n",
            plan.de.len(),
            render_index_fn_array(&plan.de)
        ));
        out.push_str(&format!(
            "static STATE_{index}_AE: [(usize, AeFn); {}] = {};\n\n",
            plan.ae.len(),
            render_index_fn_array(&plan.ae)
        ));
        out.push_str(&format!(
            "static STATE_{index}_SETTERS: [(usize, DeFn); {}] = {};\n\n",
            plan.setters.len(),
            render_index_fn_array(&plan.setters)
        ));
        out.push_str(&format!(
            "static STATE_{index}_GUARDS: [(GuardFn, usize); {}] = {};\n\n",
            plan.guards.len(),
            render_guard_array(&plan.guards)
        ));
        de_refs.push(format!("    &STATE_{index}_DE,"));
        ae_refs.push(format!("    &STATE_{index}_AE,"));
        setter_refs.push(format!("    &STATE_{index}_SETTERS,"));
        guard_refs.push(format!("    &STATE_{index}_GUARDS,"));
    }
    out.push_str(&format!(
        "static STATE_DE_TABLE: [&[(usize, DeFn)]; STATE_COUNT] = {};\n\nstatic STATE_AE_TABLE: [&[(usize, AeFn)]; STATE_COUNT] = {};\n\nstatic STATE_SETTER_TABLE: [&[(usize, DeFn)]; STATE_COUNT] = {};\n\nstatic STATE_GUARD_TABLE: [&[(GuardFn, usize)]; STATE_COUNT] = {};\n\n",
        render_reference_array(&de_refs),
        render_reference_array(&ae_refs),
        render_reference_array(&setter_refs),
        render_reference_array(&guard_refs),
    ));
    out
}

/// The event tables — the current state's guards' event functions flattened
/// in guard order (`hybridSystem.currentState.guards.flatMap { ... }`), with
/// each function's owning guard's `StepChoiceRule` (NONE = 0, MIN = 1,
/// MAX = 2 — the ABI's encoding).
fn render_event_tables(plans: &[StatePlan]) -> String {
    let mut entries = Vec::new();
    let mut rules = Vec::new();
    let mut starts = vec![0usize];
    for plan in plans {
        for (name, rule) in &plan.events {
            entries.push(format!("    {name},"));
            rules.push(format!("    {rule},"));
        }
        starts.push(starts.last().copied().unwrap_or(0) + plan.events.len());
    }
    format!(
        "static EVENT_FNS: [DeFn; EVENT_COUNT] = {};\n\nstatic EVENT_RULES: [i32; EVENT_COUNT] = {};\n\nstatic EVENT_START: [usize; STATE_COUNT + 1] = {};\n\n",
        render_plain_array(&entries),
        render_plain_array(&rules),
        render_reference_array(
            &starts
                .iter()
                .map(|start| format!("    {start},"))
                .collect::<Vec<_>>()
        ),
    )
}

/// The pseudo-state tables — the `initPseudo` guards (one per pseudo state,
/// checking its condition; `HybridSystem`'s `INIT_PSEUDO_STATE`) and each
/// pseudo state's equation overrides.
fn render_pseudo_tables(
    plans: &[StatePlan],
    pseudo_guards: &[(String, usize)],
    pseudo_count: usize,
) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "static PSEUDO_GUARD: [(GuardFn, usize); PSEUDO_COUNT] = {};\n\n",
        render_guard_array(pseudo_guards)
    ));
    let mut de_refs = Vec::with_capacity(pseudo_count);
    let mut ae_refs = Vec::with_capacity(pseudo_count);
    let mut setter_refs = Vec::with_capacity(pseudo_count);
    for (index, plan) in plans.iter().enumerate() {
        out.push_str(&format!(
            "static PSEUDO_{index}_DE: [(usize, DeFn); {}] = {};\n\n",
            plan.de.len(),
            render_index_fn_array(&plan.de)
        ));
        out.push_str(&format!(
            "static PSEUDO_{index}_AE: [(usize, AeFn); {}] = {};\n\n",
            plan.ae.len(),
            render_index_fn_array(&plan.ae)
        ));
        out.push_str(&format!(
            "static PSEUDO_{index}_SETTERS: [(usize, DeFn); {}] = {};\n\n",
            plan.setters.len(),
            render_index_fn_array(&plan.setters)
        ));
        de_refs.push(format!("    &PSEUDO_{index}_DE,"));
        ae_refs.push(format!("    &PSEUDO_{index}_AE,"));
        setter_refs.push(format!("    &PSEUDO_{index}_SETTERS,"));
    }
    out.push_str(&format!(
        "static PSEUDO_DE_TABLE: [&[(usize, DeFn)]; PSEUDO_COUNT] = {};\n\nstatic PSEUDO_AE_TABLE: [&[(usize, AeFn)]; PSEUDO_COUNT] = {};\n\nstatic PSEUDO_SETTER_TABLE: [&[(usize, DeFn)]; PSEUDO_COUNT] = {};\n\n",
        render_reference_array(&de_refs),
        render_reference_array(&ae_refs),
        render_reference_array(&setter_refs),
    ));
    out
}

/// The active-set lookup tables: the differential-equation index per active
/// array position (the `mapDeIndexToArrayIndex` data — positions never
/// change; a patch replaces an equation's function in place, keeping its
/// index).
fn render_active_set_tables(de_indices: &[usize]) -> String {
    format!(
        "const ACTIVE_DE_INDEX: [usize; DE_COUNT] = {};\n\n",
        render_reference_array(
            &de_indices
                .iter()
                .map(|index| format!("    {index},"))
                .collect::<Vec<_>>()
        )
    )
}

/// The library's private mutable runtime state — the JVM runtime's
/// equivalents (`HybridSystem.currentState`, the active `DaeSystem`'s
/// equation arrays, the reused rhs buffer).
const RUNTIME_STATE: &str = "// --- hybrid runtime state -------------------------------------------------\n//\n// The library's private mutable state: the current state, the active equation\n// set and the reused rhs scratch. The ABI contract is one model per process\n// and single-threaded integration, so these statics are touched from one\n// thread only (the exports are the sole entry points) — the single-threaded\n// assumption the ABI documents (\"the library may keep the active equation\n// set, the current state and rhs scratch internally\").\nstatic mut CURRENT_STATE: usize = 0;\nstatic mut ACTIVE_DE: [DeFn; DE_COUNT] = DE_FNS;\nstatic mut ACTIVE_AE: [AeFn; AE_COUNT] = AE_FNS;\nstatic mut RHS_SCRATCH: [f64; RHS_LEN] = [0.0; RHS_LEN];\n\n";

/// The ABI exports whose bodies do not depend on the model's equations:
/// the version/counts and the code accessors.
const EXPORTS_PROLOGUE: &str = "#[no_mangle]\npub extern \"C\" fn isma_abi_version() -> u32 {\n    ABI_VERSION\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_y_len() -> usize {\n    Y_LEN\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_de_count() -> usize {\n    DE_COUNT\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_ae_count() -> usize {\n    AE_COUNT\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_de_code(index: usize) -> *const std::os::raw::c_char {\n    DE_CODES[index].as_ptr() as *const std::os::raw::c_char\n}\n\n#[no_mangle]\npub extern \"C\" fn isma_ae_code(index: usize) -> *const std::os::raw::c_char {\n    AE_CODES[index].as_ptr() as *const std::os::raw::c_char\n}\n\n";

/// The rhs machinery (the active-set evaluation) and the transition/event
/// exports.
fn render_rhs_machinery() -> String {
    r#"#[no_mangle]
pub extern "C" fn isma_rhs(y: *const f64, rhs_out: *mut f64) {
    // SAFETY: the runner-owned buffers (the ABI's calling convention); the
    // library's mutable state (the active equation set) is private to this
    // single-threaded model.
    let y = unsafe { std::slice::from_raw_parts(y, Y_LEN) };
    let rhs_out = unsafe { std::slice::from_raw_parts_mut(rhs_out, RHS_LEN) };
    compute_rhs(y, rhs_out);
}

fn compute_rhs(y: &[f64], rhs: &mut [f64]) {
    // AE part first, then the DE part with rhs visibility — the
    // calculateRhs order, over the ACTIVE equation set. rhs layout:
    // [de(n_de) | ae(n_ae)].
    //
    // SAFETY: the ABI's single-threaded contract — ACTIVE_DE/ACTIVE_AE are
    // this library's private mutable state.
    unsafe {
        for index in 0..AE_COUNT {
            rhs[DE_COUNT + index] = (ACTIVE_AE[index])(y);
        }
        for index in 0..DE_COUNT {
            rhs[index] = (ACTIVE_DE[index])(y, rhs);
        }
    }
}

/// DaeSystem.mapDeIndexToArrayIndex — the active-array position holding the
/// differential equation with the given index, or -1 when the active set
/// does not contain it. Positions never change: a patch replaces an
/// equation's function in place, keeping its index.
fn map_de_index_to_array_index(de_index: usize) -> isize {
    // SAFETY: the ABI's single-threaded contract.
    unsafe {
        for (position, index) in ACTIVE_DE_INDEX.iter().enumerate() {
            if *index == de_index {
                return position as isize;
            }
        }
    }
    -1
}

/// HybridSystem.addChanges — the target state's equations and setters join
/// the change set, keyed by equation/state index (a later call overwrites
/// an earlier entry on the same index — HashMap.put semantics). Returns
/// whether the target contributed any change (the change-set emptiness the
/// JVM runner checks).
fn add_changes(
    de: &[(usize, DeFn)],
    ae: &[(usize, AeFn)],
    setters: &[(usize, DeFn)],
    de_changes: &mut [Option<(usize, DeFn)>; DE_COUNT],
    ae_changes: &mut [Option<(usize, AeFn)>; AE_COUNT],
    setter_changes: &mut [Option<(usize, DeFn)>; DE_COUNT],
) -> bool {
    let mut changed = false;
    for &(index, function) in de {
        de_changes[index] = Some((index, function));
        changed = true;
    }
    for &(index, function) in ae {
        ae_changes[index] = Some((index, function));
        changed = true;
    }
    for &(index, function) in setters {
        setter_changes[index] = Some((index, function));
        changed = true;
    }
    changed
}
"#
    .to_owned()
}

/// The single-call transition export — everything
/// `HsmSimulationModel.checkTransitions` does, in one call (no change-set
/// struct crosses the boundary; nothing but the state buffer does).
fn render_check_transition() -> String {
    r#"#[no_mangle]
pub extern "C" fn isma_check_transition(y: *mut f64) -> i32 {
    // SAFETY: the runner-owned state buffer (the ABI's calling convention);
    // the library's mutable state is private to this single-threaded model.
    let y = unsafe { std::slice::from_raw_parts_mut(y, Y_LEN) };
    if check_transition(y) {
        // SAFETY: single-threaded contract.
        unsafe { CURRENT_STATE as i32 }
    } else {
        -1
    }
}

fn check_transition(y: &mut [f64]) -> bool {
    // SAFETY: the ABI's single-threaded contract — CURRENT_STATE/ACTIVE_*/
    // RHS_SCRATCH are this library's private mutable state, and y is the
    // runner-owned buffer.
    unsafe {
        // HsmSimulationModel.checkTransitions: recompute the rhs first — the
        // runner-side rhs is stale (y has advanced since the last isma_rhs).
        compute_rhs(
            y,
            std::slice::from_raw_parts_mut(
                std::ptr::addr_of_mut!(RHS_SCRATCH) as *mut f64,
                RHS_LEN,
            ),
        );
        let scratch = std::slice::from_raw_parts(
            std::ptr::addr_of!(RHS_SCRATCH) as *const f64,
            RHS_LEN,
        );

        // The change set (HybridSystemChangeSet): equation swaps and
        // initial-value setters, keyed by index. Later entries overwrite
        // earlier ones on the same index (HashMap.put semantics).
        let mut de_changes: [Option<(usize, DeFn)>; DE_COUNT] = [None; DE_COUNT];
        let mut ae_changes: [Option<(usize, AeFn)>; AE_COUNT] = [None; AE_COUNT];
        let mut setter_changes: [Option<(usize, DeFn)>; DE_COUNT] = [None; DE_COUNT];
        let mut changed = false;
        let mut state_fired = false;

        // The initPseudo guards (HybridSystem.checkTransitions): every pseudo
        // guard that holds contributes its target pseudo state's changes; the
        // current state does not change.
        for p in 0..PSEUDO_COUNT {
            let (predicate, target) = PSEUDO_GUARD[p];
            if predicate(y, scratch) {
                changed |= add_changes(
                    PSEUDO_DE_TABLE[target],
                    PSEUDO_AE_TABLE[target],
                    PSEUDO_SETTER_TABLE[target],
                    &mut de_changes,
                    &mut ae_changes,
                    &mut setter_changes,
                );
            }
        }

        // The current state's guards: the FIRST matching one fires
        // (findFirst), contributes its target state's changes and advances
        // the state.
        let current = CURRENT_STATE;
        for &(predicate, target) in STATE_GUARD_TABLE[current] {
            if predicate(y, scratch) {
                changed |= add_changes(
                    STATE_DE_TABLE[target],
                    STATE_AE_TABLE[target],
                    STATE_SETTER_TABLE[target],
                    &mut de_changes,
                    &mut ae_changes,
                    &mut setter_changes,
                );
                CURRENT_STATE = target;
                state_fired = true;
                break;
            }
        }

        if !changed && !state_fired {
            // Nothing fired: no equation/setter change and no state advance
            // (the JVM's changeSet.isEmpty with no matched guard).
            return false;
        }

        // The initial-value setters, applied to y in place — in the JVM
        // runner's iteration order of changeSet.initialValueSetters: a
        // HashMap<Integer, _>, i.e. ascending by state index (exact for
        // indices below the table capacity; the arrays are keyed by index,
        // so index order IS that order). Each setter sees the live y (the
        // earlier setters already applied).
        for index in 0..DE_COUNT {
            if let Some((_, setter)) = setter_changes[index] {
                let value = setter(y, scratch);
                y[index] = value;
            }
        }

        // Patch the active equation set — DaeSystemChangeSet.apply: DE
        // changes resolve index -> array position via
        // mapDeIndexToArrayIndex (position == index under the
        // declaration-order contract, but the lookup mirrors the reference);
        // AE changes index the active array directly.
        for index in 0..DE_COUNT {
            if let Some((de_index, function)) = de_changes[index] {
                let position = map_de_index_to_array_index(de_index);
                if position >= 0 {
                    ACTIVE_DE[position as usize] = function;
                }
            }
        }
        for index in 0..AE_COUNT {
            if let Some((_, function)) = ae_changes[index] {
                ACTIVE_AE[index] = function;
            }
        }
        state_fired
    }
}
"#
    .to_owned()
}

/// The event exports — the CURRENT state's guards' event functions (they
/// change after a transition, exactly as `hybridSystem.currentState.guards`
/// does); `isma_event` recomputes the rhs internally, as the JVM's events
/// getter does.
fn render_event_exports() -> String {
    r#"#[no_mangle]
pub extern "C" fn isma_event_count() -> usize {
    // The CURRENT state's guards x event functions.
    // SAFETY: single-threaded contract.
    let current = unsafe { CURRENT_STATE };
    EVENT_START[current + 1] - EVENT_START[current]
}

#[no_mangle]
pub extern "C" fn isma_event(index: usize, y: *const f64) -> f64 {
    // SAFETY: the runner-owned state buffer (the ABI's calling convention);
    // the library's mutable state is private to this single-threaded model.
    let y = unsafe { std::slice::from_raw_parts(y, Y_LEN) };
    // The JVM's events getter recomputes the rhs per event call
    // (eventFunction.apply(y, calculateRhs(y))) — mirror it.
    // SAFETY: single-threaded contract.
    unsafe {
        compute_rhs(
            y,
            std::slice::from_raw_parts_mut(
                std::ptr::addr_of_mut!(RHS_SCRATCH) as *mut f64,
                RHS_LEN,
            ),
        );
        let scratch = std::slice::from_raw_parts(
            std::ptr::addr_of!(RHS_SCRATCH) as *const f64,
            RHS_LEN,
        );
        let current = CURRENT_STATE;
        let function = EVENT_FNS[EVENT_START[current] + index];
        function(y, scratch)
    }
}

#[no_mangle]
pub extern "C" fn isma_event_rule(index: usize) -> i32 {
    // The owning guard's StepChoiceRule: NONE = 0, MIN = 1, MAX = 2 (the
    // ABI's encoding of calcmodel's enum).
    // SAFETY: single-threaded contract.
    let current = unsafe { CURRENT_STATE };
    EVENT_RULES[EVENT_START[current] + index]
}
"#
    .to_owned()
}

/// A `[(usize, Fn); n]` array literal — one entry per line, or `[]` when
/// empty.
fn render_index_fn_array(entries: &[(usize, String)]) -> String {
    if entries.is_empty() {
        return "[]".to_owned();
    }
    format!(
        "[\n{}\n]",
        entries
            .iter()
            .map(|(index, name)| format!("    ({index}, {name}),"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

/// A `[(GuardFn, usize); n]` array literal.
fn render_guard_array(entries: &[(String, usize)]) -> String {
    if entries.is_empty() {
        return "[]".to_owned();
    }
    format!(
        "[\n{}\n]",
        entries
            .iter()
            .map(|(name, target)| format!("    ({name}, {target}),"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

/// A plain `[T; n]` array literal with one entry per line, or `[]` when
/// empty.
fn render_plain_array(entries: &[String]) -> String {
    if entries.is_empty() {
        return "[]".to_owned();
    }
    format!("[\n{}\n]", entries.join("\n"))
}

/// A one-entry-per-line array literal (reference tables, index tables) —
/// `[]` when empty.
fn render_reference_array(entries: &[String]) -> String {
    if entries.is_empty() {
        return "[]".to_owned();
    }
    format!("[\n{}\n]", entries.join("\n"))
}

/// A `[&[u8]; n]` array literal — one entry per line, or `[]` when empty.
fn render_byte_array(entries: &[String]) -> String {
    if entries.is_empty() {
        return "[]".to_owned();
    }
    format!(
        "[\n{}\n]",
        entries
            .iter()
            .map(|entry| format!("    {entry},"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

/// A baked equation code as a NUL-terminated Rust byte-string literal:
/// printable ASCII verbatim (quotes and backslashes escaped), everything
/// else (control characters, non-ASCII) as `\xNN`.
fn render_byte_string(code: &str) -> String {
    let mut out = String::with_capacity(code.len() + 3);
    out.push_str("b\"");
    for byte in code.as_bytes() {
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(*byte as char),
            other => out.push_str(&format!("\\x{other:02x}")),
        }
    }
    out.push_str("\\0\"");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::{ExpOperator, ExpToken, HmExpression, HmPseudoState, HmState};

    /// A model with only the TIME injection: the simplest shape.
    #[test]
    fn empty_model_renders_a_valid_skeleton() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        let source = SourceBuilder::new(&hsm).build_source_code().unwrap();
        // The TIME-only model: one DE (TIME' = 1.0), no AEs.
        assert!(source.contains("const Y_LEN: usize = 1;"));
        assert!(source.contains("const DE_COUNT: usize = 1;"));
        assert!(source.contains("const AE_COUNT: usize = 0;"));
        assert!(source.contains("b\"TIME\\0\""));
        assert!(source.contains("y[0] = t_start;"));
        assert!(source.contains("fn EQ_DE_0(y: &[f64], rhs: &[f64]) -> f64 {\n    1.0 \n}"));
        assert!(source.contains("const STATE_COUNT: usize = 1;"));
        assert!(source.contains("const PSEUDO_COUNT: usize = 0;"));
        assert!(source.contains("const EVENT_COUNT: usize = 0;"));
        assert!(source.contains("fn isma_check_transition"));
        assert!(source.contains("static AE_CODES: [&[u8]; AE_COUNT] = [];"));
    }

    #[test]
    fn byte_string_escaping() {
        assert_eq!(render_byte_string("TIME"), "b\"TIME\\0\"");
        assert_eq!(render_byte_string("a\"b"), "b\"a\\\"b\\0\"");
        assert_eq!(render_byte_string("a\\b"), "b\"a\\\\b\\0\"");
        assert_eq!(render_byte_string("t "), "b\"t \\0\"");
        // Non-ASCII and control bytes escape as \xNN (Ж = U+0436 = UTF-8
        // D0 B6).
        assert_eq!(render_byte_string("\u{436}"), "b\"\\xd0\\xb6\\0\"");
        assert_eq!(render_byte_string("\n"), "b\"\\n\\0\"");
    }

    #[test]
    fn initial_conditions_and_rhs_render_in_declaration_order() {
        // TIME' = 1 (injected); x' = -2*x + a; a = 3.
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        {
            let table_handle = hsm.variable_table();
            let mut table = table_handle.borrow_mut();
            // x' = -2*x + a — POLIZ: -2.0 x * a +
            let mut right = HmExpression::new();
            right.add_unnamed_const(-2.0);
            right.add_operand(Rc::new(RefCell::new(HmVariable::derivative("x"))));
            right.add(ExpToken::Operator(ExpOperator::mult()));
            right.add_operand(Rc::new(RefCell::new(HmVariable::algebraic("a"))));
            right.add(ExpToken::Operator(ExpOperator::add()));
            // The IR stores right parts in POLIZ form.
            right.set_kind(lisma_hsm::ExpressionKind::Poliz);
            let mut x = HmVariable::derivative("x");
            x.set_right_part(right);
            table.add(Rc::new(RefCell::new(x)));
            let mut a = HmVariable::algebraic("a");
            a.set_right_part(HmExpression::const_expr(3.0));
            table.add(Rc::new(RefCell::new(a)));
        }
        let source = SourceBuilder::new(&hsm).build_source_code().unwrap();
        // Declaration order: TIME (injected first), x, then the AE a.
        let time_pos = source.find("b\"TIME\\0\"").expect("TIME baked");
        let x_pos = source.find("b\"x\\0\"").expect("x baked");
        let a_pos = source.find("b\"a\\0\"").expect("a baked");
        assert!(time_pos < x_pos && x_pos < a_pos);
        // Initial conditions: TIME takes t_start, x the default 0.0.
        assert!(source.contains("y[0] = t_start;"));
        assert!(source.contains("y[1] = 0.0;"));
        // The AE function is self-contained …
        assert!(source.contains("fn EQ_AE_0(y: &[f64]) -> f64 {\n    3.0 \n}"));
        // … and the DE function (EQ_DE_1 — x, after TIME's EQ_DE_0) reads
        // it through rhs visibility.
        assert!(source.contains("fn EQ_DE_1(y: &[f64], rhs: &[f64]) -> f64"));
        assert!(source.contains("-2.0"));
        assert!(source.contains("+ rhs[DE_COUNT + 0]"));
    }

    /// Builds a two-state model: init -> s1 on `x > 1.0`; s1 overrides
    /// `x' = 7.0` and carries the setter `set x = 10.0`. Layout: DEs
    /// [TIME, x] (TIME injected first), indices TIME=0, x=1.
    fn two_state_model() -> Hsm {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        {
            let table_handle = hsm.variable_table();
            let mut table = table_handle.borrow_mut();
            let mut x = HmVariable::derivative("x");
            let mut right = HmExpression::new();
            right.add_unnamed_const(1.0);
            right.set_kind(lisma_hsm::ExpressionKind::Poliz);
            x.set_right_part(right);
            table.add(Rc::new(RefCell::new(x)));
        }
        {
            let automata = hsm.automata_mut();
            let init = automata.init().unwrap().clone();
            let s1 = Rc::new(HmState::new("s1"));
            assert!(automata.add_state(Rc::clone(&s1)));
            // The guard condition: x > 1.0 (POLIZ: x 1.0 >).
            let mut condition = HmExpression::new();
            condition.add_operand(Rc::new(RefCell::new(HmVariable::derivative("x"))));
            condition.add_unnamed_const(1.0);
            condition.add(ExpToken::Operator(ExpOperator::greater()));
            condition.set_kind(lisma_hsm::ExpressionKind::Poliz);
            automata.add_transaction(Rc::clone(&init), Rc::clone(&s1), Some(condition));
        }
        // The state's equation override: x' = 7.0 (the state table's own ODE).
        {
            let s1 = hsm.automata().get_state("s1").unwrap();
            let mut table = s1.variables().borrow_mut();
            let mut x = HmVariable::derivative("x");
            let mut right = HmExpression::new();
            right.add_unnamed_const(7.0);
            right.set_kind(lisma_hsm::ExpressionKind::Poliz);
            x.set_right_part(right);
            table.add(Rc::new(RefCell::new(x)));
            // The setter: set x = 10.0.
            let mut setter_value = HmExpression::new();
            setter_value.add_unnamed_const(10.0);
            setter_value.set_kind(lisma_hsm::ExpressionKind::Poliz);
            table.setters_mut().insert("x".to_owned(), setter_value);
        }
        hsm
    }

    #[test]
    fn two_state_model_emits_the_state_graph() {
        let hsm = two_state_model();
        let source = SourceBuilder::new(&hsm).build_source_code().unwrap();
        // Two states: init (0) and s1 (1).
        assert!(source.contains("const STATE_COUNT: usize = 2;"));
        // The init state's DE table references the global functions
        // (TIME -> EQ_DE_0, x -> EQ_DE_1).
        assert!(source.contains(
            "static STATE_0_DE: [(usize, DeFn); 2] = [\n    (0, EQ_DE_0),\n    (1, EQ_DE_1),\n];"
        ));
        // s1 overrides x' (index 1 -> the fresh EQ_DE_2) and has the setter
        // (index 1 -> EQ_DE_3).
        assert!(source.contains("static STATE_1_DE: [(usize, DeFn); 1] = [\n    (1, EQ_DE_2),\n];"));
        assert!(source
            .contains("static STATE_1_SETTERS: [(usize, DeFn); 1] = [\n    (1, EQ_DE_3),\n];"));
        // The init state carries the transition's guard (target state 1);
        // s1 has none.
        assert!(source
            .contains("static STATE_0_GUARDS: [(GuardFn, usize); 1] = [\n    (GRD_0, 1),\n];"));
        assert!(source.contains("static STATE_1_GUARDS: [(GuardFn, usize); 0] = [];"));
        // The guard's event function (x > 1.0 -> x - 1.0, single atom ->
        // the NONE rule = 0); the init state owns it, s1 none.
        assert!(source.contains("static EVENT_FNS: [DeFn; EVENT_COUNT] = [\n    EVN_0,\n];"));
        assert!(source.contains("static EVENT_RULES: [i32; EVENT_COUNT] = [\n    0,\n];"));
        assert!(source.contains(
            "static EVENT_START: [usize; STATE_COUNT + 1] = [\n    0,\n    1,\n    1,\n];"
        ));
        // The runtime state and the active-set initialization.
        assert!(source.contains("static mut CURRENT_STATE: usize = 0;"));
        assert!(source.contains("static mut ACTIVE_DE: [DeFn; DE_COUNT] = DE_FNS;"));
        assert!(source.contains("static mut RHS_SCRATCH: [f64; RHS_LEN] = [0.0; RHS_LEN];"));
    }

    #[test]
    fn pseudo_state_emits_the_init_pseudo_guard() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        {
            let table_handle = hsm.variable_table();
            let mut table = table_handle.borrow_mut();
            let mut b = HmVariable::algebraic("B");
            b.set_right_part(HmExpression::const_expr(0.0));
            table.add(Rc::new(RefCell::new(b)));
        }
        {
            let pseudo = HmPseudoState::new();
            // The condition: 1.0 > 0.0 (always true; POLIZ).
            let mut condition = HmExpression::new();
            condition.add_unnamed_const(1.0);
            condition.add_unnamed_const(0.0);
            condition.add(ExpToken::Operator(ExpOperator::greater()));
            condition.set_kind(lisma_hsm::ExpressionKind::Poliz);
            pseudo.set_condition(condition);
            // The pseudo state's AE override: B = 1.0.
            let mut pseudo_b = HmVariable::algebraic("B");
            pseudo_b.set_right_part(HmExpression::const_expr(1.0));
            pseudo
                .variables()
                .borrow_mut()
                .add(Rc::new(RefCell::new(pseudo_b)));
            hsm.automata_mut().add_pseudo_state(Rc::new(pseudo));
        }
        let source = SourceBuilder::new(&hsm).build_source_code().unwrap();
        assert!(source.contains("const PSEUDO_COUNT: usize = 1;"));
        // The initPseudo guard addresses the pseudo state by index.
        assert!(source.contains(
            "static PSEUDO_GUARD: [(GuardFn, usize); PSEUDO_COUNT] = [\n    (GRD_0, 0),\n];"
        ));
        // The pseudo state's AE override table.
        assert!(
            source.contains("static PSEUDO_0_AE: [(usize, AeFn); 1] = [\n    (0, EQ_AE_1),\n];")
        );
    }

    #[test]
    fn step_choice_rule_encoding() {
        use lisma_hsm::OperatorCode;
        assert_eq!(step_choice_rule_value(None).unwrap(), 0);
        assert_eq!(step_choice_rule_value(Some(OperatorCode::Or)).unwrap(), 1);
        assert_eq!(step_choice_rule_value(Some(OperatorCode::And)).unwrap(), 2);
        assert!(step_choice_rule_value(Some(OperatorCode::Not)).is_err());
    }

    #[test]
    fn transition_without_condition_is_rejected() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        {
            let automata = hsm.automata_mut();
            let init = automata.init().unwrap().clone();
            let other = Rc::new(HmState::new("other"));
            assert!(automata.add_state(Rc::clone(&other)));
            automata.add_transaction(Rc::clone(&init), Rc::clone(&other), None);
        }
        let error = SourceBuilder::new(&hsm).build_source_code().unwrap_err();
        assert!(error.contains("has no condition"), "{error}");
    }
}
