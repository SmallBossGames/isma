//! JVM codegen backend — HSM → Java source → `javac` → `.class`.
//!
//! The first pluggable backend of the Rust LISMA toolchain: it consumes the
//! [`lisma_hsm::Hsm`] IR and emits a self-contained class file the existing
//! JVM runner (`LismaModelRuntime` + `simulation-runner-cli`) loads
//! unchanged. There is **no serialized HSM in the artifact** — equations,
//! transitions, guards with their event-function groups, the state graph and
//! the initial conditions are all generated Java code compiled against the
//! `hsm-jvm-calcmodel` types (and the JDK) alone.
//!
//! # Entry points
//!
//! - [`generate`] — the full pipeline: render the class source, invoke
//!   `javac` as a subprocess against the calcmodel classpath, return the
//!   `.class` bytes.
//! - [`generate_source`] — rendering only (no `javac`, no configuration):
//!   the emitted Java source, for golden/snapshot tests and inspection.
//!
//! The emitted class is `ru.nstu.isma.core.simulation.controller.AnalyzedHybridSystem`
//! ([`GENERATED_PACKAGE_NAME`] / [`GENERATED_CLASS_NAME`] — the name
//! `LismaModelRuntime` defines), a `HybridSystem` subclass implementing
//! `InitialStateProvider.initialState(double)`. The runner derives the result
//! column layout from the class's `DaeSystem` (equation names and order
//! baked in at compile time); `Hsm::out()` is deliberately unused — the
//! output columns come from the DAE system, exactly as in the Kotlin
//! pipeline.
//!
//! # Module map (mirrors the Kotlin reference)
//!
//! | Kotlin reference                                  | module                  | contents                     |
//! |---------------------------------------------------|-------------------------|------------------------------|
//! | `hsm-jvm/AnalyzedHybridSystemClassBuilder`        | [`builder`]             | the class-source renderer    |
//! | `hsm-jvm/EquationIndexProvider` + `hsm-core/common/IndexProvider` | [`index_provider`] | DE/AE index assignment and array-code rendering |
//! | `hsm-core/common/HMExpressionBuilder`             | [`expression_builder`]  | IR expression → Java expression |
//! | `hsm-core/service/Infix2PolizConverter`, `Poliz2InfixConverter` | [`converters`] | expression-form converters |
//! | `hsm-core/events/HSMEventFunctionGroupEvaluator`  | [`events`]              | guard → event-function groups |
//! | `hsm-jvm/SourceCodeCompiler` (in-process javac)   | [`javac`]               | the `javac` subprocess       |
//! | —                                                  | [`config`]              | javac/calcmodel resolution (`ISMA_` env vars) |
//! | —                                                  | [`double`]              | Java-compatible `double` literals |
//!
//! # Contract & order
//!
//! The rendering is a faithful port of `AnalyzedHybridSystemClassBuilder`
//! (its expression-rendering quirks, the template's exact whitespace). The
//! equation/`y[idx]`/column order follows the IR's declaration order —
//! byte-parity with the old Kotlin toolchain's `HashMap` order was dropped
//! by decision; the artifact contract is unchanged (result streams are
//! self-describing, old artifacts stay loadable). `tests/differential.rs`
//! verifies every corpus model's emitted `.class` loads through the
//! unchanged `LismaModelRuntime`; `tests/golden_source.rs` pins the emitted
//! source against renderer drift. See the crate `README.md`.

mod builder;
mod config;
mod converters;
mod double;
mod events;
mod expression_builder;
mod index_provider;
mod javac;

pub use config::Config;

/// The package of the emitted class — the name `LismaModelRuntime` defines
/// (Kotlin `LismaCompiler.GENERATED_PACKAGE_NAME`).
pub const GENERATED_PACKAGE_NAME: &str = "ru.nstu.isma.core.simulation.controller";
/// The class name of the emitted model (Kotlin
/// `LismaCompiler.GENERATED_CLASS_NAME`).
pub const GENERATED_CLASS_NAME: &str = "AnalyzedHybridSystem";

/// A backend diagnostic.
///
/// The backend's failures have no LISMA source position (they are internal
/// codegen/javac problems), so `row`/`col` are `-1` — the same rendering
/// convention the front-end uses for positionless semantic errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Always `-1` (the backend has no source position).
    pub row: i32,
    /// Always `-1`.
    pub col: i32,
    /// The message (a codegen reason or a `javac` diagnostic line).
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

/// Renders the analyzed hybrid system as the compiled-model class source.
///
/// Pure IR → source: no `javac`, no configuration, no filesystem access.
pub fn generate_source(hsm: &lisma_hsm::Hsm) -> Result<String, Vec<Diagnostic>> {
    let builder = builder::ClassBuilder::new(hsm, GENERATED_PACKAGE_NAME, GENERATED_CLASS_NAME);
    builder
        .build_source_code()
        .map_err(|message| vec![Diagnostic::new(message)])
}

/// The full pipeline: render the class source, compile it with `javac`
/// (subprocess, calcmodel classpath), return the `.class` bytes.
///
/// The emitted class links against the calcmodel types and the JDK only —
/// the javac run against the calcmodel-only classpath is what proves it.
pub fn generate(hsm: &lisma_hsm::Hsm, config: &Config) -> Result<Vec<u8>, Vec<Diagnostic>> {
    let source = generate_source(hsm)?;
    javac::compile_to_class_bytes(
        config,
        GENERATED_PACKAGE_NAME,
        GENERATED_CLASS_NAME,
        &source,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::Hsm;

    #[test]
    fn empty_model_renders_a_valid_skeleton() {
        // A model with only the TIME injection: the simplest compilable shape.
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        let source = generate_source(&hsm).expect("source");
        assert!(source.contains("public class AnalyzedHybridSystem extends HybridSystem"));
        assert!(source.contains("implements InitialStateProvider"));
        assert!(source.contains("double[] y = new double[1];"));
        assert!(source.contains("y[0] = startTime;"));
        assert!(source.contains("new DifferentialEquation(\"TIME\", 0,"));
    }

    #[test]
    fn diagnostics_render_positionless() {
        let diagnostic = Diagnostic::new("boom");
        assert_eq!(diagnostic.render(), "-1:-1:boom");
        assert_eq!(diagnostic.row, -1);
        assert_eq!(diagnostic.col, -1);
    }
}
