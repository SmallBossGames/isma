//! Vector norms — port of `Norms.kt` (isma-solver/lib-utils), itself ported
//! from isma-next-math-engine.

use crate::jvm_math;

/// Max over components of `|vector[i]| / (|y_vector[i]| + r)`.
///
/// The JVM's `zeroSafetyNorm` has a default argument `r = 1.0`; that default
/// is [`zero_safety_norm`], a custom scale is [`zero_safety_norm_r`].
pub fn zero_safety_norm(vector: &[f64], y_vector: &[f64]) -> f64 {
    zero_safety_norm_r(vector, y_vector, 1.0)
}

/// [`zero_safety_norm`] with an explicit scale `r`.
pub fn zero_safety_norm_r(vector: &[f64], y_vector: &[f64], r: f64) -> f64 {
    let mut value = 0.0;
    for i in 0..vector.len() {
        value = jvm_math::max(vector[i].abs() / (y_vector[i].abs() + r), value);
    }
    value
}

/// RMS of `error[i] / (absolute_tolerance + max(|y_current[i]|, |y_next[i]|)
/// * relative_tolerance)` over components — the JVM's `radauErrorNorm`.
///
/// Note the JVM parameter order: relative tolerance first, absolute
/// tolerance second.
pub fn radau_error_norm(
    y_current: &[f64],
    y_next: &[f64],
    error: &[f64],
    relative_tolerance: f64,
    absolute_tolerance: f64,
) -> f64 {
    let mut result = 0.0;
    for i in 0..error.len() {
        let scale = absolute_tolerance
            + jvm_math::max(y_current[i].abs(), y_next[i].abs()) * relative_tolerance;
        let div = error[i] / scale;
        result += div * div;
    }
    (result / error.len() as f64).sqrt()
}
