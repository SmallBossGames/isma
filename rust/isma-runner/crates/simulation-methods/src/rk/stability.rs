//! Stability bound — port of `RkStability.kt` (isma-solver/lib-rk).

use super::workspace::Stages;

/// Estimated maximal eigenvalue of the system Jacobian from the stage values
/// (`stages[i]` = h * f_i, `f0` = f(t, y)); returns 0.0 when the estimate is
/// not applicable.
///
/// The JVM stores this as a lambda on [`RkStability`]; a non-capturing
/// function pointer is the Rust equivalent (every method-library estimate is
/// non-capturing).
pub type LambdaEstimate = fn(stages: Stages<'_>, f0: &[f64], y: &[f64]) -> f64;

/// A stability bound for an explicit Runge-Kutta method.
///
/// The step is limited by `|h * lambda| <= [Self::interval]`, where
/// [`Self::lambda_estimate`] approximates the maximal eigenvalue of the
/// system Jacobian from the stage values. A 0.0 estimate is not applicable
/// and leaves the step unlimited.
#[derive(Debug, Clone, Copy)]
pub struct RkStability {
    /// The method's absolute stability interval.
    pub interval: f64,
    /// Estimated maximal eigenvalue of the system Jacobian.
    pub lambda_estimate: LambdaEstimate,
}
