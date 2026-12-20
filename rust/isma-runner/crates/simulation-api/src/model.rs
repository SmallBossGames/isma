//! The simulation-model contract — port of `SimulationModel`
//! (isma-solver/api), bridged to the native ABI v1 (see [`crate::abi`]).
//!
//! Deviations from the Kotlin interface (all dead-weight removal, behavior
//! identical):
//!
//! - The `t` parameter is dropped from `evaluate_rhs`, `check_transitions`
//!   and event access: the JVM implementations ignore it (`HsmSimulationModel`
//!   computes `calculateRhs(y)`), and calcmodel's equation/event/guard
//!   functions are time-independent (`apply(yForDe, rhs)`).
//! - Events are indexed (`event_count` / `event_value`) instead of a live
//!   `List<EventFunction>`: the JVM getter allocates a fresh list + lambdas
//!   per access, while indexed access is allocation-free and matches the
//!   ABI's `isma_event_count` / `isma_event` exports directly.
//! - `initial_y` returns a slice; the integration loop copies it once at
//!   start (mirroring `initialY.copyOf()`).

/// The simulation as seen by an integration method: the equations to
/// integrate, the hybrid-system transitions, the event functions, and the
/// output channel.
///
/// The method owns the state buffer once [`IntegrationMethod::integrate`](crate::method::IntegrationMethod::integrate)
/// starts: it may mutate it in place and must pass it to
/// [`SimulationModel::on_result_point`].
pub trait SimulationModel {
    /// The initial state y(t0).
    fn initial_y(&self) -> &[f64];

    /// Evaluates the differential-equation right-hand side f(y) into [out]
    /// (DE part only).
    ///
    /// Mirrors `evaluateRhs`: the full right-hand side is computed internally
    /// (algebraic part first, then the differential part with rhs visibility)
    /// and only the DE part is exposed.
    fn evaluate_rhs(&self, y: &[f64], out: &mut [f64]);

    /// Checks and applies hybrid-system transitions at [y].
    ///
    /// Returns true when the system changed: the right-hand side and the
    /// event functions may differ now, so the method must discard any cached
    /// derivatives (see [`AttemptStep::on_transition`](crate::method::AttemptStep::on_transition)).
    ///
    /// The state buffer is updated in place by the transitions' initial-value
    /// setters — mirroring `HsmSimulationModel.checkTransitions`, which
    /// recomputes the rhs, evaluates the guards, applies the setters and
    /// patches the equation set in one call.
    fn check_transitions(&mut self, y: &mut [f64]) -> bool;

    /// Number of event functions of the current hybrid-system state. The
    /// count is live: it changes after a transition. Empty when the model
    /// has no events.
    fn event_count(&self) -> usize;

    /// Value of event function [index] at state [y]; a zero crossing of g
    /// between two points marks an event.
    ///
    /// # Panics
    ///
    /// If `index >= event_count()`.
    fn event_value(&self, index: usize, y: &[f64]) -> f64;

    /// Emits a result point (t, y) to the output stream.
    fn on_result_point(&mut self, t: f64, y: &[f64]);

    /// True when the run must stop (cancellation).
    fn is_cancelled(&self) -> bool;
}
