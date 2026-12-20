//! Simulation parameters — port of `IntegrationParams` (isma-solver/api).

/// Parameters passed to [`IntegrationMethod::integrate`](crate::method::IntegrationMethod::integrate).
///
/// Field semantics mirror the Kotlin data class 1:1; the defaults for the
/// optional fields mirror `RunnerParams` (accuracy 0.0, both control flags
/// off, gamma/low-bound absent).
#[derive(Debug, Clone, PartialEq)]
pub struct IntegrationParams {
    /// Integration start time (CLI `--start`).
    pub t0: f64,
    /// Integration end time (CLI `--end`).
    pub t_end: f64,
    /// Initial integration step (CLI `--step`).
    pub initial_step: f64,
    /// Target local error norm; used by methods with
    /// [`MethodFeatures::ACCURACY_CONTROL`](crate::features::MethodFeatures::ACCURACY_CONTROL).
    pub accuracy: f64,
    /// Whether accuracy control is active.
    pub accuracy_enabled: bool,
    /// Whether stability control is active.
    pub stability_enabled: bool,
    /// Reserved for event-detection tuning (linear-prediction gamma).
    /// Currently unused by the methods (event search is bisection) — a
    /// documented gap ported from the JVM runner.
    pub event_gamma: Option<f64>,
    /// Minimum step size near events; `None` disables the bound.
    pub event_step_low_bound: Option<f64>,
}

impl IntegrationParams {
    /// Builds params with the `RunnerParams` defaults for the optional
    /// fields: accuracy `0.0`, both control flags off, gamma and low-bound
    /// absent. `t0`/`t_end`/`initial_step` are required CLI values.
    pub fn new(t0: f64, t_end: f64, initial_step: f64) -> Self {
        Self {
            t0,
            t_end,
            initial_step,
            accuracy: 0.0,
            accuracy_enabled: false,
            stability_enabled: false,
            event_gamma: None,
            event_step_low_bound: None,
        }
    }
}
