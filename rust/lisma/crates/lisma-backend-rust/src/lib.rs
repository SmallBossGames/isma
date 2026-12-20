//! Native codegen backend — HSM → Rust source → `rustc` → cdylib exporting
//! the Model ABI v1.
//!
//! The native sibling of [`lisma-backend-jvm`](../lisma_backend_jvm/): same
//! IR in, native artifact out. The emitted source is a single std-only Rust
//! module implementing the frozen Model ABI v1
//! (`rust/isma-runner/crates/simulation-api/src/abi.rs`): 12
//! `#[no_mangle] extern "C"` exports over baked data (counts, equation codes
//! in declaration order) and pure functions (initial conditions, rhs). There
//! is **no serialized HSM in the artifact** — metadata is baked into the
//! artifact's data section, exactly as the ABI requires.
//!
//! # Scope
//!
//! Full hybrid models: the state graph (states, guards, transitions, pseudo
//! states), the single-call `check_transition` (rhs recompute → guards →
//! in-place y-setters → equation-set patch → state advance) and the
//! per-state event functions with their baked `StepChoiceRule`s. Single-state
//! models are the trivial automaton case — one state (init), no guards, no
//! events — emitted through the same machinery. PDE models arrive
//! FDM-converted, as in the JVM backend.
//!
//! # Entry points
//!
//! - [`generate`] — the full pipeline: render the module source, invoke
//!   `rustc` as a subprocess, return the cdylib bytes.
//! - [`generate_source`] — rendering only (no `rustc`, no configuration):
//!   the emitted Rust source, for golden/snapshot tests and inspection.
//!
//! # Module map (mirrors lisma-backend-jvm)
//!
//! | lisma-backend-jvm module | module                  | contents                        |
//! |---------------------------|-------------------------|---------------------------------|
//! | `builder`                 | [`builder`]             | the module-source renderer      |
//! | `index_provider`          | [`index_provider`]      | DE/AE index assignment and array-code rendering |
//! | `expression_builder`      | [`expression_builder`]  | IR expression → Rust expression |
//! | `converters`              | [`converters`]          | expression-form converters (POLIZ ↔ infix) |
//! | `events`                  | [`events`]              | guard → event-function-group transformation |
//! | `javac`                   | [`rustc`]               | the `rustc` subprocess          |
//! | `config`                  | [`config`]              | rustc resolution (`ISMA_RUSTC`) |
//! | `double`                  | [`double`]              | shortest-round-trip `double` literals |
//!
//! # Contract & order
//!
//! Equation order follows the IR's declaration order — the same `y[idx]` /
//! `DE_<i>-<code>` / `AE_<i>-<code>` layout `lisma-backend-jvm` bakes (the
//! declaration-order artifact contract). The rhs computation order mirrors
//! `HsmSimulationModel.calculateRhs`: the AE part first, then the DE part
//! with rhs visibility, over the flat `[de(n_de) | ae(n_ae)]` buffer. The
//! rendering is deterministic (stable ordering, no timestamps or run-varying
//! codes), so the emitted source is golden-stable; `tests/golden_source.rs`
//! pins it against renderer drift.

mod builder;
mod config;
mod converters;
mod double;
mod events;
mod expression_builder;
mod index_provider;
mod rustc;

pub use config::Config;
use lisma_hsm::Hsm;

/// A backend diagnostic.
///
/// The backend's failures have no LISMA source position (they are internal
/// codegen/rustc problems), so `row`/`col` are `-1` — the same rendering
/// convention the front-end and `lisma-backend-jvm` use for positionless
/// semantic errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Always `-1` (the backend has no source position).
    pub row: i32,
    /// Always `-1`.
    pub col: i32,
    /// The message (a codegen reason or a `rustc` diagnostic line).
    pub message: String,
}

impl Diagnostic {
    /// A positionless (`-1:-1`) diagnostic.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            row: -1,
            col: -1,
            message: message.into(),
        }
    }

    /// The CLI rendering: `row:col:message`.
    pub fn render(&self) -> String {
        format!("{}:{}:{}", self.row, self.col, self.message)
    }
}

/// Renders the analyzed hybrid system as the compiled-model Rust module
/// source.
///
/// Pure IR → source: no `rustc`, no configuration, no filesystem access.
/// Every model is in scope — single-state models are the trivial automaton
/// case (one state, no guards, no events) emitted through the same hybrid
/// machinery.
pub fn generate_source(hsm: &Hsm) -> Result<String, Vec<Diagnostic>> {
    builder::SourceBuilder::new(hsm)
        .build_source_code()
        .map_err(|message| vec![Diagnostic::new(message)])
}

/// The full pipeline: render the module source, compile it with `rustc`
/// (subprocess, std-only), return the cdylib bytes.
///
/// The emitted source links against nothing but `std` — the `--crate-type
/// cdylib` run against it is what proves the artifact's self-containment
/// (the same proof the javac run gives on the JVM side).
pub fn generate(hsm: &Hsm, config: &Config) -> Result<Vec<u8>, Vec<Diagnostic>> {
    let source = generate_source(hsm)?;
    rustc::compile_to_cdylib(config, &source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::{HmExpression, HmPseudoState, HmState, HmVariable};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn diagnostics_render_positionless() {
        let diagnostic = Diagnostic::new("boom");
        assert_eq!(diagnostic.render(), "-1:-1:boom");
        assert_eq!(diagnostic.row, -1);
        assert_eq!(diagnostic.col, -1);
    }

    #[test]
    fn empty_model_renders() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        let source = generate_source(&hsm).expect("source");
        assert!(source.contains("pub extern \"C\" fn isma_abi_version() -> u32"));
    }

    #[test]
    fn hybrid_models_render_the_state_graph() {
        // A model with an extra state and a guarded transition renders the
        // full state-graph machinery (single-state models are the trivial
        // automaton case; hybrid models are no longer rejected).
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
            let other = Rc::new(HmState::new("other"));
            assert!(hsm.automata_mut().add_state(Rc::clone(&other)));
            let init = hsm.automata().init().unwrap().clone();
            // The guard: x > 0.0 (POLIZ: x 0.0 >).
            let mut condition = HmExpression::new();
            condition.add_operand(Rc::new(RefCell::new(HmVariable::derivative("x"))));
            condition.add_unnamed_const(0.0);
            condition.add(lisma_hsm::ExpToken::Operator(
                lisma_hsm::ExpOperator::greater(),
            ));
            condition.set_kind(lisma_hsm::ExpressionKind::Poliz);
            hsm.automata_mut().add_transaction(
                Rc::clone(&init),
                Rc::clone(&other),
                Some(condition),
            );
        }
        let source = generate_source(&hsm).expect("source");
        assert!(source.contains("const STATE_COUNT: usize = 2;"));
        assert!(source.contains("static STATE_0_GUARDS: [(GuardFn, usize); 1]"));
        assert!(source.contains("static STATE_1_GUARDS: [(GuardFn, usize); 0]"));
    }

    #[test]
    fn pseudo_states_alone_render() {
        // A model with only the initial state but a pseudo state emits the
        // initPseudo machinery (its guards patch the equation set at
        // runtime — the check_transition path).
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        {
            let pseudo = HmPseudoState::new();
            pseudo.set_condition(HmExpression::const_expr(1.0));
            hsm.automata_mut().add_pseudo_state(Rc::new(pseudo));
        }
        let source = generate_source(&hsm).expect("source");
        assert!(source.contains("const PSEUDO_COUNT: usize = 1;"));
        assert!(source.contains("static PSEUDO_GUARD: [(GuardFn, usize); PSEUDO_COUNT]"));
    }

    #[test]
    fn missing_right_part_is_reported() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        {
            let table_handle = hsm.variable_table();
            let mut table = table_handle.borrow_mut();
            // An equation without a right part.
            table.add(Rc::new(RefCell::new(HmVariable::derivative("x"))));
        }
        let diagnostics = generate_source(&hsm).unwrap_err();
        assert!(diagnostics[0]
            .message
            .contains("Differential equation x has no right part"));
    }
}
