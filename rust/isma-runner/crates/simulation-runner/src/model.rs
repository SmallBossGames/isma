//! `NativeModel` — the `SimulationModel` contract over the Model ABI v1,
//! the native twin of the JVM `HsmSimulationModel`
//! (isma-solver/core `HsmSimulationModel.kt`).
//!
//! One artifact per process (the ABI's calling convention): the model wraps
//! the resolved [`Exports`], drives the simulation through the runner-owned
//! buffers, and streams result rows to the [`ResultWriter`].
//!
//! # Performance invariants (the task's structural contract)
//!
//! - `evaluate_rhs` performs **exactly one `isma_rhs` call** into the
//!   runner-owned `[de(n_de) | ae(n_ae)]` scratch (the layout mirrors
//!   `DaeSystem`: `RHS_DE_PART_IDX = 0`, `RHS_AE_PART_IDX = 1`) and copies
//!   only the DE part into the caller's `out` — the JVM
//!   `evaluateRhs` → `calculateRhs(y)` → `rhs[DE].copyInto(out)`.
//! - `on_result_point` performs exactly one `isma_rhs` call (the JVM
//!   recomputes the full rhs at the result point) and writes the row
//!   `[t | y | ae | f]` — `ResultColumnLayout.row(t, y, f, aeRhs)`.
//! - `check_transitions` is a single `isma_check_transition(y)` call: the
//!   library recomputes the rhs, applies the y-setters in place, patches its
//!   equation set and advances its state (the single-call JVM semantics the
//!   ABI documents); the returned state index maps `-1` → `false`.
//! - Events go through `isma_event_count` / `isma_event` (the library
//!   recomputes the rhs inside `isma_event`, as the JVM does via
//!   `calculateRhs(y)` in the event lambda).
//! - All buffers are pre-sized at construction: the steady-state loop never
//!   allocates.
//!
//! # Panic safety
//!
//! The catchable failure mode is a *method* panic — Radau 5 diverges with
//! the JVM's exact message when Newton exhausts its retry budget (the frozen
//! `StepResult` has no error channel, simulation-methods `radau5.rs`); the
//! runner wraps the integration in `panic::catch_unwind` and reports the
//! payload as a failed simulation (`simulation-runner: <message>`, exit 1),
//! never a crash (the Task 07 handoff).
//!
//! Every cross-boundary call additionally goes through [`boundary`], which
//! converts an unwinding panic into a runner-side panic naming the export —
//! best-effort defense in depth: `extern "C"` is *nounwind*, so an artifact
//! that panics across the boundary aborts the process before any handler
//! runs. The ABI's "artifacts must not panic across it" is the real
//! guarantee there.

use std::cell::RefCell;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};

use simulation_api::SimulationModel;

use crate::cancel;
use crate::loader::{ArtifactInfo, Exports};
use crate::writer::ResultWriter;

/// The method-facing model over a loaded artifact — the
/// `SimulationModel` implementation the runner drives.
pub struct NativeModel<W: Write> {
    exports: Exports,
    de_count: usize,
    ae_count: usize,
    /// `y(t0)` — filled by [`NativeModel::initialize`] (`isma_initial`).
    initial: Vec<f64>,
    /// The runner-owned rhs scratch `[de(n_de) | ae(n_ae)]` — the JVM
    /// `rhs: Array<DoubleArray>` reuse. `RefCell` because `evaluate_rhs`
    /// takes `&self` (the trait's shape); single-threaded integration (the
    /// ABI's convention), so the borrow is uncontended.
    rhs_scratch: RefCell<Vec<f64>>,
    /// The row buffer `[t | y | ae | f]` (the JVM `row` allocation, reused).
    row_buf: Vec<f64>,
    writer: ResultWriter<W>,
}

impl<W: Write> NativeModel<W> {
    /// Builds the model: the writer header is flushed here (the JVM
    /// `ResultWriter` constructor, before the first row) and the buffers are
    /// sized once.
    pub fn new(info: &ArtifactInfo, out: W, column_names: Vec<String>) -> Self {
        let de_count = info.de_count;
        let ae_count = info.ae_count;
        Self {
            exports: info.exports,
            de_count,
            ae_count,
            initial: vec![0.0; de_count],
            rhs_scratch: RefCell::new(vec![0.0; de_count + ae_count]),
            row_buf: vec![0.0; 1 + de_count + ae_count + de_count],
            writer: ResultWriter::new(out, &column_names),
        }
    }

    /// Fills the initial state — `isma_initial(t_start, out)`, the JVM
    /// `model.initialState(params.start)` (TIME slot = `t_start`, the ABI).
    pub fn initialize(&mut self, t_start: f64) {
        boundary("isma_initial", || unsafe {
            (self.exports.initial)(t_start, self.initial.as_mut_ptr())
        });
    }

    /// Flushes the writer (the JVM `finally { writer.close() }`). Does not
    /// close the underlying stream.
    pub fn finish(&mut self) -> std::io::Result<()> {
        self.writer.close()
    }
}

impl<W: Write> SimulationModel for NativeModel<W> {
    fn initial_y(&self) -> &[f64] {
        &self.initial
    }

    fn evaluate_rhs(&self, y: &[f64], out: &mut [f64]) {
        // Exactly one isma_rhs into the runner-owned [de | ae] scratch, then
        // the DE part into the caller's out (the JVM evaluateRhs).
        let mut scratch = self.rhs_scratch.borrow_mut();
        boundary("isma_rhs", || unsafe {
            (self.exports.rhs)(y.as_ptr(), scratch.as_mut_ptr())
        });
        out[..self.de_count].copy_from_slice(&scratch[..self.de_count]);
    }

    fn check_transitions(&mut self, y: &mut [f64]) -> bool {
        // One call: the library recomputes the rhs, applies the setters in
        // place, patches its equation set and advances its state (the ABI's
        // single-call JVM semantics); -1 → no transition.
        let new_state = boundary("isma_check_transition", || unsafe {
            (self.exports.check_transition)(y.as_mut_ptr())
        });
        new_state >= 0
    }

    fn event_count(&self) -> usize {
        boundary("isma_event_count", || unsafe {
            (self.exports.event_count)()
        })
    }

    fn event_value(&self, index: usize, y: &[f64]) -> f64 {
        // The library recomputes the rhs inside isma_event (the JVM event
        // lambda's calculateRhs).
        boundary("isma_event", || unsafe {
            (self.exports.event)(index, y.as_ptr())
        })
    }

    fn on_result_point(&mut self, t: f64, y: &[f64]) {
        // The JVM onResultPoint: fullRhs = calculateRhs(y); onPoint(t, y,
        // f = DE part, aeRhs = AE part) → row [t | y | aeRhs | f].
        let de_count = self.de_count;
        let ae_count = self.ae_count;
        let mut row = std::mem::take(&mut self.row_buf);
        {
            let mut scratch = self.rhs_scratch.borrow_mut();
            boundary("isma_rhs", || unsafe {
                (self.exports.rhs)(y.as_ptr(), scratch.as_mut_ptr())
            });
            row[0] = t;
            row[1..1 + de_count].copy_from_slice(y);
            // The AE part sits at [de_count, de_count + ae_count), the DE
            // (differential) part at [0, de_count) — DaeSystem's slot order.
            row[1 + de_count..1 + de_count + ae_count]
                .copy_from_slice(&scratch[de_count..de_count + ae_count]);
            row[1 + de_count + ae_count..].copy_from_slice(&scratch[..de_count]);
        }
        self.row_buf = row;
        self.writer.write_row(&self.row_buf);
    }

    fn is_cancelled(&self) -> bool {
        cancel::is_cancelled()
    }
}

/// Runs one cross-boundary call with panic safety: an artifact panic is
/// re-raised as a runner-side panic naming the export and carrying the
/// payload text, which the runner's outer `catch_unwind` turns into a failed
/// simulation. (The JVM has no artifact-panic case — compiled classes throw
/// catchable exceptions; this is the native guard for ABI misbehavior.)
pub fn boundary<T>(export: &str, call: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(call)) {
        Ok(value) => value,
        Err(payload) => panic!("artifact panicked in {export}: {}", panic_message(payload)),
    }
}

/// The text of a caught panic payload — the JVM `messageOf(e)`
/// (`error.message ?: error::class.java.name`), over the payload side.
///
/// Takes the [`Box`](std::boxed::Box) by value and uses its `downcast_ref`:
/// a `&Box<dyn Any>` coerced to `&dyn Any` would dispatch over the *box*
/// (which has its own `Any` impl), never reaching the payload.
pub fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
        })
        .unwrap_or_else(|| "panic without a message payload".to_owned())
}

#[cfg(test)]
mod tests {
    use std::panic;

    use simulation_api::SimulationModel;

    use super::{panic_message, NativeModel};
    use crate::loader::ArtifactInfo;
    use crate::mocks;

    fn info(exports: crate::loader::Exports) -> ArtifactInfo {
        ArtifactInfo {
            exports,
            de_count: 2,
            ae_count: 1,
            de_codes: vec!["TIME".to_owned(), "x".to_owned()],
            ae_codes: vec!["a".to_owned()],
        }
    }

    fn model(exports: crate::loader::Exports) -> NativeModel<Vec<u8>> {
        let names = crate::layout::column_names(&info(exports).de_codes, &info(exports).ae_codes);
        NativeModel::new(&info(exports), Vec::new(), names)
    }

    #[test]
    fn initialize_fills_the_initial_state() {
        let _lock = mocks::lock();
        let mut model = model(mocks::exports());
        mocks::reset();
        model.initialize(2.5);
        assert_eq!(model.initial_y(), &[2.5, 0.5]);
    }

    #[test]
    fn evaluate_rhs_is_one_isma_rhs_call_copying_only_the_de_part() {
        let _lock = mocks::lock();
        let model = model(mocks::exports());
        mocks::reset();
        let mut out = [f64::NAN; 2];
        model.evaluate_rhs(&[1.0, 2.0], &mut out);
        // The mock rhs is [de: 100, 200 | ae: 300]: the DE part only, and
        // exactly one call.
        assert_eq!(out, [100.0, 200.0]);
        assert_eq!(mocks::rhs_calls(), 1);
    }

    #[test]
    fn check_transitions_maps_the_returned_index() {
        let _lock = mocks::lock();
        let mut model = model(mocks::exports());
        let mut y = [1.0, 2.0];
        mocks::set_check_transition_result(-1);
        assert!(!model.check_transitions(&mut y));
        mocks::set_check_transition_result(0);
        assert!(model.check_transitions(&mut y));
        mocks::set_check_transition_result(3);
        assert!(model.check_transitions(&mut y));
    }

    #[test]
    fn events_pass_through() {
        let _lock = mocks::lock();
        let model = model(mocks::exports());
        assert_eq!(model.event_count(), 1);
        mocks::set_event_value(7.5);
        assert_eq!(model.event_value(0, &[1.0, 2.0]), 7.5);
    }

    #[test]
    fn result_point_writes_the_frozen_row_layout() {
        // Row = [t | y | aeRhs | f] — ResultColumnLayout.row(t, y, f, aeRhs)
        // with one isma_rhs call for the full rhs.
        let _lock = mocks::lock();
        let sink = mocks::SharedSink::new();
        let exports = mocks::exports();
        let names = crate::layout::column_names(&info(exports).de_codes, &info(exports).ae_codes);
        let mut model = NativeModel::new(&info(exports), sink.clone(), names);
        mocks::reset();
        model.initialize(0.0);
        model.on_result_point(3.0, &[3.0, 7.0]);
        assert_eq!(mocks::rhs_calls(), 1);
        model.finish().expect("flush");

        let (parsed_names, rows) = mocks::parse_stream(&sink.bytes()).expect("parse stream");
        assert_eq!(parsed_names.len(), 6);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0],
            [3.0, 3.0, 7.0, 300.0, 100.0, 200.0],
            "[t | y | ae | f]"
        );
    }

    #[test]
    fn boundary_converts_a_panicking_cross_boundary_call() {
        // The panic path the runner's outer catch_unwind reports as a failed
        // simulation. (A real artifact panic aborts first — `extern "C"` is
        // nounwind — so the in-process stand-in is the closure itself; the
        // Radau 5 Newton-divergence panic unwinds for real and is covered
        // end-to-end by the integration tests.)
        let result = panic::catch_unwind(panic::AssertUnwindSafe(|| {
            // `::<()>` keeps the result refutable — an inferred `!` return
            // would make the `Ok` variant uninhabited and the let-else
            // irrefutable.
            super::boundary::<()>("test_export", || panic!("artifact exploded"))
        }));
        let Err(payload) = result else {
            panic!("expected the boundary to re-panic");
        };
        let message = panic_message(payload);
        assert!(
            message.contains("artifact panicked in test_export")
                && message.contains("artifact exploded"),
            "unexpected message: {message}"
        );
    }
}
