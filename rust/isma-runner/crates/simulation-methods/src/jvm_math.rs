//! Semantics-compatible primitives for the `kotlin.math` functions used by
//! the ported code.
//!
//! `kotlin.math.min`/`max` delegate to `java.lang.Math.min`/`Math.max`
//! (verified against the kotlin-stdlib 2.5.0 bytecode), which propagate
//! NaN — while Rust's [`f64::min`]/[`f64::max`] return the non-NaN operand.
//! The JVM's NaN propagation is part of the observable semantics (e.g. the
//! Radau 5 Newton divergence detection relies on norms going NaN when stage
//! values overflow), so the ported code uses these helpers instead of the
//! inherent methods.

/// `java.lang.Math.max` semantics: NaN propagates; a `-0.0`/`+0.0` tie
/// normalizes to `+0.0`.
#[inline]
pub(crate) fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b {
        a
    } else if a < b {
        b
    } else if a == 0.0 {
        // Equal zeros: `Math.max(-0.0, 0.0)` is `+0.0`, `Math.max(-0.0, -0.0)`
        // is `-0.0`.
        a + b
    } else {
        a
    }
}

/// `java.lang.Math.min` semantics: NaN propagates; a `-0.0`/`+0.0` tie
/// normalizes to `-0.0`.
#[inline]
pub(crate) fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b {
        a
    } else if a > b {
        b
    } else if a == 0.0 {
        // Equal zeros: `Math.min` of any two zeros is `-0.0`.
        -0.0
    } else {
        a
    }
}

#[cfg(test)]
mod tests {
    use super::{max, min};

    #[test]
    fn nan_propagates_like_java_math() {
        assert!(max(f64::NAN, 1.0).is_nan());
        assert!(max(1.0, f64::NAN).is_nan());
        assert!(min(f64::NAN, 1.0).is_nan());
        assert!(min(1.0, f64::NAN).is_nan());
        // Rust's inherent methods would return the non-NaN operand instead.
        assert!(f64::NAN.max(1.0) == 1.0);
    }

    #[test]
    fn signed_zeros_follow_java_math() {
        assert!(max(-0.0, 0.0).is_sign_positive());
        assert!(max(-0.0, -0.0).is_sign_negative());
        assert!(min(-0.0, 0.0).is_sign_negative());
        assert!(min(-0.0, -0.0).is_sign_negative());
    }

    #[test]
    fn ordinary_values_match() {
        assert_eq!(max(2.0, 3.0), 3.0);
        assert_eq!(min(2.0, 3.0), 2.0);
        assert_eq!(max(-1.0, -2.0), -1.0);
        assert_eq!(min(-1.0, -2.0), -2.0);
    }
}
