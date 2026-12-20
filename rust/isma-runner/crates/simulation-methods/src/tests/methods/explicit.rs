//! The seven explicit-family ports — one-step amplification goldens
//! (transcribed from the Kotlin tableaus), measured convergence orders
//! (quirks pinned), and the rk23 event truncation (its custom `runStep`
//! carries its own crossing block).

use super::*;

// ---------------------------------------------------------------------------
// One-step amplification goldens — y' = y, y0 = 1, h = 0.5: y(0.5) = R(0.5).
// Each golden was computed independently from the lib tableau constants.
// ---------------------------------------------------------------------------

#[test]
fn euler_one_step_amplification() {
    // Forward Euler: R(z) = 1 + z → R(0.5) = 1.5 exactly.
    let r = one_step_amplification(&mut EulerMethod::new(), 0.5);
    assert!((r - 1.5).abs() < 1e-15, "Euler R(0.5) = {r}");
}

#[test]
fn rk2_one_step_amplification() {
    // Midpoint RK2: R(z) = 1 + z + z²/2 → R(0.5) = 1.625 exactly.
    let r = one_step_amplification(&mut Rk2Method::new(), 0.5);
    assert!((r - 1.625).abs() < 1e-15, "RK2 R(0.5) = {r}");
}

#[test]
fn rk3_one_step_amplification() {
    // lib/rk3: R(z) = 1 + z + z²/2 + z³/6 → R(0.5) = 1 + 1/2 + 1/8 + 1/48.
    let r = one_step_amplification(&mut Rk3Method::new(), 0.5);
    assert!((r - 1.6458333333333333).abs() < 1e-12, "RK3 R(0.5) = {r}");
}

#[test]
fn rk31_one_step_amplification() {
    // lib/rk31 tableau (b = [17/84, 27/20, 2/3, −128/105]).
    let r = one_step_amplification(&mut Rk31Method::new(), 0.5);
    assert!((r - 1.6471354166666665).abs() < 1e-12, "RK31 R(0.5) = {r}");
}

#[test]
fn rkfehlberg_one_step_amplification() {
    // lib/rkfehlberg: the truncated-decimal B5 weights (the documented
    // quirk). Cross-checked against Task 03's tableau golden — the same
    // value the framework pins for the JVM tableau.
    let r = one_step_amplification(&mut RkFehlbergMethod::new(), 0.5);
    assert!(
        (r - 1.6487054281572737).abs() < 1e-12,
        "Fehlberg R(0.5) = {r}"
    );
}

#[test]
fn rkmerson_one_step_pins_the_jvm_tableau() {
    // The JVM Merson quirk (lib/rkmerson): rows 4-5 couple one stage left
    // of the published method → R(0.5) = 1.6400462962962963 instead of the
    // published 1.6486545138888888 (both pinned in Task 03's tableau
    // tests). The ported method must reproduce the JVM value.
    let r = one_step_amplification(&mut RkMersonMethod::new(), 0.5);
    assert!(
        (r - 1.6400462962962963).abs() < 1e-12,
        "Merson-JVM R(0.5) = {r}"
    );
}

#[test]
fn rk23_one_step_amplification() {
    // lib/rk23 tableau: b = [1/7, 3/8, 27/56, 0] (stage 4 feeds only the
    // q2 error estimate).
    let r = one_step_amplification(&mut Rk23Method::new(), 0.5);
    assert!((r - 1.6328125).abs() < 1e-12, "RK23 R(0.5) = {r}");
}

// ---------------------------------------------------------------------------
// Convergence orders — y' = y on [0, 1], measured through each method's own
// integrate loop (fixed step: accuracy and stability off). Bands pin the
// measured behaviour; the quirks are called out.
// ---------------------------------------------------------------------------

#[test]
fn euler_converges_at_order_one() {
    let order1 = global_error_log2_order(EulerMethod::new, 0.2);
    let order2 = global_error_log2_order(EulerMethod::new, 0.1);
    assert!(
        (0.75..1.25).contains(&order1),
        "Euler order at h=0.2: {order1}"
    );
    assert!(
        (0.75..1.25).contains(&order2),
        "Euler order at h=0.1: {order2}"
    );
}

#[test]
fn rk2_converges_at_order_two() {
    let order1 = global_error_log2_order(Rk2Method::new, 0.2);
    let order2 = global_error_log2_order(Rk2Method::new, 0.1);
    assert!(
        (1.75..2.25).contains(&order1),
        "RK2 order at h=0.2: {order1}"
    );
    assert!(
        (1.75..2.25).contains(&order2),
        "RK2 order at h=0.1: {order2}"
    );
}

#[test]
fn rk3_converges_at_order_three() {
    let order1 = global_error_log2_order(Rk3Method::new, 0.2);
    let order2 = global_error_log2_order(Rk3Method::new, 0.1);
    assert!(
        (2.75..3.25).contains(&order1),
        "RK3 order at h=0.2: {order1}"
    );
    assert!(
        (2.75..3.25).contains(&order2),
        "RK3 order at h=0.1: {order2}"
    );
}

#[test]
fn rk31_converges_at_order_three() {
    let order1 = global_error_log2_order(Rk31Method::new, 0.2);
    let order2 = global_error_log2_order(Rk31Method::new, 0.1);
    assert!(
        (2.75..3.25).contains(&order1),
        "RK31 order at h=0.2: {order1}"
    );
    assert!(
        (2.75..3.25).contains(&order2),
        "RK31 order at h=0.1: {order2}"
    );
}

#[test]
fn rkfehlberg_converges_at_order_four_to_five() {
    // The JVM declares order 4 (the controller exponent); the truncated
    // 5th-order solution weights measure ~4.2-4.8 at h = 0.2/0.1 — the
    // task doc's "RKF order 4-5". The truncated decimals cap the asymptotic
    // order at smaller steps.
    let order1 = global_error_log2_order(RkFehlbergMethod::new, 0.2);
    let order2 = global_error_log2_order(RkFehlbergMethod::new, 0.1);
    assert!(
        (3.75..5.25).contains(&order1),
        "Fehlberg order at h=0.2: {order1}"
    );
    assert!(
        (3.75..5.25).contains(&order2),
        "Fehlberg order at h=0.1: {order2}"
    );
}

#[test]
fn rkmerson_is_order_two_not_five() {
    // The quirk, pinned: the JVM tableau declares order 5 and the published
    // Kutta-Merson is 4th order, but the shifted stage couplings measure
    // order 2 (Task 03's tableau test measures the same on the bare
    // tableau).
    let order1 = global_error_log2_order(RkMersonMethod::new, 0.2);
    let order2 = global_error_log2_order(RkMersonMethod::new, 0.1);
    assert!(
        (1.5..2.5).contains(&order1),
        "Merson-JVM order at h=0.2: {order1}"
    );
    assert!(
        (1.5..2.5).contains(&order2),
        "Merson-JVM order at h=0.1: {order2}"
    );
}

#[test]
fn rk23_measures_order_two_despite_declared_three() {
    // The lib/rk23 tableau declares order 3, but its weights satisfy the
    // 2nd-order conditions only (Σ b·A·c = 1/16, not the 3rd-order 1/6 —
    // see the module doc) — measured order 2, pinned as the faithful port.
    let order1 = global_error_log2_order(Rk23Method::new, 0.2);
    let order2 = global_error_log2_order(Rk23Method::new, 0.1);
    assert!(
        (1.5..2.5).contains(&order1),
        "RK23 order at h=0.2: {order1}"
    );
    assert!(
        (1.5..2.5).contains(&order2),
        "RK23 order at h=0.1: {order2}"
    );
}

// ---------------------------------------------------------------------------
// Event truncation — rk23's custom runStep carries its own crossing block.
// ---------------------------------------------------------------------------

#[test]
fn rk23_truncates_at_the_event() {
    // y' = −y, y0 = 1, event g(y) = y − 0.55, step h = 2: the stage update
    // lands at R(−2) = 0.5 < 0.55 → a crossing inside the step; the custom
    // runStep must truncate at it (interpolated state on the event surface).
    let mut model = TestModel::new(vec![-1.0]).with_event(0.55);
    let params = IntegrationParams::new(0.0, 4.0, 2.0);
    let mut y = [1.0];
    let mut method = Rk23Method::new();
    let result = method.attempt_step(&mut model, &params, 0.0, &mut y, 2.0);
    assert!(
        result.advance > 0.0 && result.advance < 2.0,
        "rk23: expected a truncated step, got advance = {}",
        result.advance
    );
    assert!(
        (y[0] - 0.55).abs() < 1e-9,
        "rk23: expected the state on the event surface, got {}",
        y[0]
    );
}
