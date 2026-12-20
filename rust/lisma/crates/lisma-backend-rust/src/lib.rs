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
//! Single-state (non-hybrid) models: the automaton is the initial state
//! alone (no other states, no transitions, no pseudo states —
//! [`is_single_state`]). The hybrid exports are stubbed to the ABI's trivial
//! cases (`check_transition` → −1, zero events); the hybrid machinery (states,
//! guards, transitions, change sets, event groups) lands with task 06.
//! PDE models arrive FDM-converted, as in the JVM backend.
//!
//! # Entry points
//!
//! - [`generate`] — the full pipeline: render the module source, invoke
//!   `rustc` as a subprocess, return the cdylib bytes.
//! - [`generate_source`] — rendering only (no `rustc`, no configuration):
//!   the emitted Rust source, for golden/snapshot tests and inspection.
//! - [`is_single_state`] — the scope predicate (the corpus tests filter with
//!   it; [`generate`] rejects out-of-scope models with a diagnostic).
//!
//! # Module map (mirrors lisma-backend-jvm)
//!
//! | lisma-backend-jvm module | module                  | contents                        |
//! |---------------------------|-------------------------|---------------------------------|
//! | `builder`                 | [`builder`]             | the module-source renderer      |
//! | `index_provider`          | [`index_provider`]      | DE/AE index assignment and array-code rendering |
//! | `expression_builder`      | [`expression_builder`]  | IR expression → Rust expression |
//! | `converters`              | [`converters`]          | expression-form converters (POLIZ → infix) |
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
mod expression_builder;
mod index_provider;
mod rustc;

pub use config::Config;
use lisma_hsm::{Hsm, INIT_STATE};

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

/// Whether the model is within the single-state (non-hybrid) emission scope:
/// the automaton declares the initial state alone — no other states, no
/// transitions, no pseudo states.
///
/// Pseudo states count: the JVM runtime evaluates the `initPseudo` guards in
/// `checkTransitions` and patches the active equation set when one fires, so
/// a model carrying them needs the hybrid machinery (task 06), not the
/// single-state stubs.
pub fn is_single_state(hsm: &Hsm) -> bool {
    let automata = hsm.automata();
    automata
        .states()
        .values()
        .all(|state| state.code() == INIT_STATE)
        && automata.transactions().is_empty()
        && automata.get_all_pseudo_states().is_empty()
}

/// Renders the analyzed hybrid system as the compiled-model Rust module
/// source.
///
/// Pure IR → source: no `rustc`, no configuration, no filesystem access.
/// Models outside the single-state scope are rejected with a diagnostic (the
/// hybrid machinery lands with task 06).
pub fn generate_source(hsm: &Hsm) -> Result<String, Vec<Diagnostic>> {
    if !is_single_state(hsm) {
        return Err(vec![Diagnostic::new(
            "hybrid model (states, transitions or pseudo states beyond the initial \
             state): the native backend currently emits single-state models only",
        )]);
    }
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
    fn empty_model_is_single_state_and_renders() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        assert!(is_single_state(&hsm));
        let source = generate_source(&hsm).expect("source");
        assert!(source.contains("pub extern \"C\" fn isma_abi_version() -> u32"));
    }

    #[test]
    fn hybrid_models_are_rejected() {
        // An extra state (with a transition and a pseudo state) is out of
        // scope — the rejection names the reason.
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        {
            let other = Rc::new(HmState::new("other"));
            assert!(hsm.automata_mut().add_state(Rc::clone(&other)));
            let init = hsm.automata().init().unwrap().clone();
            hsm.automata_mut()
                .add_transaction(Rc::clone(&init), Rc::clone(&other), None);
        }
        assert!(!is_single_state(&hsm));
        let diagnostics = generate_source(&hsm).unwrap_err();
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].message.contains("hybrid model"));
        assert!(diagnostics[0].render().starts_with("-1:-1:"));
    }

    #[test]
    fn pseudo_states_alone_leave_the_scope() {
        // A model with only the initial state but a pseudo state needs the
        // check_transition machinery (initPseudo guards patch the equation
        // set at runtime) — not the single-state stubs.
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        {
            let pseudo = HmPseudoState::new();
            pseudo.set_condition(HmExpression::const_expr(1.0));
            hsm.automata_mut().add_pseudo_state(Rc::new(pseudo));
        }
        assert!(!is_single_state(&hsm));
        assert!(generate_source(&hsm).is_err());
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
