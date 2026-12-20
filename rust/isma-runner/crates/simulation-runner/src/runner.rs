//! The run driver — port of `SimulationRunner` (isma-solver/cli
//! `SimulationRunner.kt`).
//!
//! A thin driver: load the artifact, create the method, hand the run over to
//! the method (which owns the integration loop), stream the result through
//! the writer. The order of operations mirrors `doRun` exactly, because it
//! decides what reaches stdout on failure:
//!
//! 1. load the artifact (a load failure prints no header — the writer does
//!    not exist yet);
//! 2. create the method (`Unknown integration method: <name>` — again before
//!    any bytes);
//! 3. build the column layout + writer (the header flushes here);
//! 4. inside the panic guard: `isma_initial` (the JVM evaluates
//!    `initialState(params.start)` inside the `try`) and `method.integrate`;
//! 5. `finally { writer.close() }` — the JVM's close-exception wins over the
//!    body's, mirrored by reporting the flush error first.
//!
//! A cancelled run is not an error: the method loop returns and the run
//! succeeds (the JVM's null-result path, `SimulationRunner.kt:24,33-34`).
//! A Radau 5 Newton divergence panics inside the method (the frozen
//! `StepResult` has no error channel — simulation-methods `radau5.rs`); the
//! `catch_unwind` here reports the payload as a failed simulation.

use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use crate::layout;
use crate::loader::{self, ArtifactInfo};
use crate::model::{panic_message, NativeModel};
use crate::params::RunnerParams;

/// Runs the simulation of `params.model`, streaming the result to `out` in
/// the ISMA exchange format. Returns the failure message (the JVM `run()`'s
/// error string — the caller prints `simulation-runner: <message>` + exit 1),
/// or `None` on success and on clean cancellation.
pub fn run(params: &RunnerParams, out: impl Write) -> Option<String> {
    let artifact = match loader::load(Path::new(&params.model)) {
        Ok(artifact) => artifact,
        Err(message) => return Some(message),
    };
    run_with_artifact(&artifact.info, params, out)
}

/// The driver over already-loaded artifact metadata — the seam the unit
/// tests drive with mock exports (no dlopen).
pub fn run_with_artifact(
    info: &ArtifactInfo,
    params: &RunnerParams,
    out: impl Write,
) -> Option<String> {
    let mut method = match simulation_methods::create_method(&params.method) {
        Some(method) => method,
        None => return Some(format!("Unknown integration method: {}", params.method)),
    };
    let names = layout::column_names(&info.de_codes, &info.ae_codes);
    // The writer header flushes here (the JVM ResultWriter constructor).
    let mut model = NativeModel::new(info, out, names);
    let integration_params = params.integration_params();
    // The Task 07 handoff: Radau 5 panics on Newton divergence (and any
    // artifact misbehavior panics through `boundary`) — the payload is
    // reported as a failed simulation, never a runner crash.
    let integrated = catch_unwind(AssertUnwindSafe(|| {
        model.initialize(params.start);
        method.integrate(&mut model, &integration_params);
    }));
    // The JVM `finally { writer.close() }`: the close's exception wins.
    if let Err(error) = model.finish() {
        return Some(error.to_string());
    }
    integrated.err().map(panic_message)
}

#[cfg(test)]
mod tests {
    use super::run_with_artifact;
    use crate::loader::ArtifactInfo;
    use crate::mocks::{self, SharedSink};
    use crate::params::RunnerParams;

    fn params(method: &str, start: &str, end: &str, step: &str) -> RunnerParams {
        RunnerParams::parse(&[
            "--model".to_owned(),
            "mock".to_owned(),
            "--start".to_owned(),
            start.to_owned(),
            "--end".to_owned(),
            end.to_owned(),
            "--step".to_owned(),
            step.to_owned(),
            "--method".to_owned(),
            method.to_owned(),
        ])
        .expect("test params parse")
    }

    fn info(exports: crate::loader::Exports) -> ArtifactInfo {
        ArtifactInfo {
            exports,
            de_count: 2,
            ae_count: 1,
            de_codes: vec!["TIME".to_owned(), "x".to_owned()],
            ae_codes: vec!["a".to_owned()],
        }
    }

    #[test]
    fn euler_run_streams_the_exact_rows() {
        // Mock model: y = [TIME, x], y(t0) = [0, 0.5], rhs = [100, 200 | 300].
        // Euler [0, 0.2] step 0.1: rows at t = 0, 0.1, 0.2 (terminal),
        // y = [0, 0.5] → [10, 20.5] → [20, 40.5].
        let sink = SharedSink::new();
        let error = run_with_artifact(
            &info(mocks::exports()),
            &params("Euler", "0", "0.2", "0.1"),
            sink.clone(),
        );
        assert_eq!(error, None);
        let (names, rows) = mocks::parse_stream(&sink.bytes()).expect("parse");
        assert_eq!(names, ["TIME", "DE_0-TIME", "DE_1-x", "AE_0-a", "f0", "f1"]);
        assert_eq!(
            rows,
            vec![
                vec![0.0, 0.0, 0.5, 300.0, 100.0, 200.0],
                vec![0.1, 10.0, 20.5, 300.0, 100.0, 200.0],
                vec![0.2, 20.0, 40.5, 300.0, 100.0, 200.0],
            ]
        );
    }

    #[test]
    fn unknown_method_fails_before_any_stream_bytes() {
        let sink = SharedSink::new();
        let error = run_with_artifact(
            &info(mocks::exports()),
            &params("Bogus", "0", "1", "0.1"),
            sink.clone(),
        );
        assert_eq!(error.as_deref(), Some("Unknown integration method: Bogus"));
        // The JVM creates the method before the writer: no header on stdout.
        assert!(sink.bytes().is_empty());
    }

    #[test]
    fn nonexistent_model_fails_with_the_dlopen_message() {
        let params = RunnerParams::parse(&[
            "--model".to_owned(),
            "/nonexistent/model.so".to_owned(),
            "--start".to_owned(),
            "0".to_owned(),
            "--end".to_owned(),
            "1".to_owned(),
            "--step".to_owned(),
            "0.1".to_owned(),
            "--method".to_owned(),
            "Euler".to_owned(),
        ])
        .expect("parse");
        let sink = SharedSink::new();
        let error = super::run(&params, sink.clone());
        let message = error.expect("load fails");
        assert!(
            message.starts_with("dlopen /nonexistent/model.so"),
            "{message}"
        );
        assert!(sink.bytes().is_empty());
    }
}
