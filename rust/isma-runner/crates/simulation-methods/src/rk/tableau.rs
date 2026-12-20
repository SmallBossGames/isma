//! Butcher tableau — port of `RkTableau.kt` (isma-solver/lib-rk).

use super::stability::RkStability;

/// A Butcher tableau describing an explicit Runge-Kutta method.
///
/// Field semantics mirror the Kotlin class 1:1; the JVM's `DoubleArray` /
/// `Array<DoubleArray>` become slices and `bError: DoubleArray?` becomes
/// [`Self::b_error`]. Method libraries (Task 04) provide these as `const`
/// tables — the JVM's object-identity tableau metadata has no runtime
/// registry counterpart here.
#[derive(Debug, Clone, Copy)]
pub struct RkTableau<'a> {
    /// Stage abscissas.
    pub c: &'a [f64],
    /// Stage coefficients: `a[i][j]` multiplies stage `j` in stage `i`
    /// (`j < i`); row `i` only reads indices `0..i`, as in the JVM's ragged
    /// rows.
    pub a: &'a [&'a [f64]],
    /// Solution weights: `y(t+h) = y(t) + h * sum(b[i] * f_i)`.
    pub b: &'a [f64],
    /// Error weights (b - b*): the local error estimate is
    /// `h * sum(b_error[i] * f_i)`. `None` when the method has no embedded
    /// estimate — see [`super::framework::has_accuracy_control`].
    pub b_error: Option<&'a [f64]>,
    /// Order of the solution (exponent of the step-size controller).
    pub order: usize,
    /// Optional stability bound.
    pub stability: Option<RkStability>,
}
