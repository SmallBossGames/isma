//! Test scenario 6: vector norms (port of `Norms.kt`).

use super::*;

#[test]
fn zero_safety_norm_takes_the_scaled_max() {
    // max(|3|/(|1|+1), |−4|/(|1|+1)) = max(1.5, 2) = 2.
    assert!((zero_safety_norm(&[3.0, -4.0], &[1.0, 1.0]) - 2.0).abs() < 1e-15);
    // Zero reference vector: the scale r = 1 dominates.
    assert!((zero_safety_norm(&[3.0, -4.0], &[0.0, 0.0]) - 4.0).abs() < 1e-15);
    // The zero vector.
    assert_eq!(zero_safety_norm(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
}

#[test]
fn zero_safety_norm_custom_scale() {
    // r = 2: max(3/3, 4/3) = 4/3.
    let value = zero_safety_norm_r(&[3.0, -4.0], &[1.0, 1.0], 2.0);
    assert!((value - 4.0 / 3.0).abs() < 1e-15);
}

#[test]
fn zero_safety_norm_propagates_nan_like_java_math() {
    // kotlin.math.max / java.lang.Math.max propagate NaN — the Radau 5
    // divergence detection relies on overflowing stage norms going NaN.
    assert!(zero_safety_norm(&[f64::NAN], &[1.0]).is_nan());
    assert!(zero_safety_norm_r(&[1.0], &[f64::NAN], 1.0).is_nan());
}

#[test]
fn radau_error_norm_single_component_is_exact() {
    // scale = abs + max(|yCur|, |yNext|)·rel = 0 + 2·0.5 = 1 → norm = 0.1.
    let value = radau_error_norm(&[2.0], &[2.0], &[0.1], 0.5, 0.0);
    assert!((value - 0.1).abs() < 1e-15);
}

#[test]
fn radau_error_norm_is_homogeneous_in_the_error() {
    let base = radau_error_norm(&[1.0, 2.0], &[1.5, 2.0], &[0.5, 0.1], 0.01, 1e-6);
    let doubled = radau_error_norm(&[1.0, 2.0], &[1.5, 2.0], &[1.0, 0.2], 0.01, 1e-6);
    assert!((doubled - 2.0 * base).abs() < 1e-15);
}

#[test]
fn radau_error_norm_takes_relative_tolerance_first() {
    // The JVM parameter order is (relativeTolerance, absoluteTolerance) —
    // swapping them changes the result (|y| = 2 here):
    //   (rel=0.1, abs=0.05): scale = 0.05 + 2·0.1 = 0.25 → 2/0.25 = 8
    //   (rel=0.05, abs=0.1): scale = 0.1 + 2·0.05 = 0.2 → 2/0.2 = 10
    let value = radau_error_norm(&[2.0], &[2.0], &[2.0], 0.1, 0.05);
    assert!((value - 8.0).abs() < 1e-12);
    let swapped = radau_error_norm(&[2.0], &[2.0], &[2.0], 0.05, 0.1);
    assert!((swapped - 10.0).abs() < 1e-12);
}
