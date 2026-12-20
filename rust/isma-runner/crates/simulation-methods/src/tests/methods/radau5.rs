//! Radau 5 — one-step amplification golden, convergence order, stiff-linear
//! survival (fixed + adaptive), event truncation, and the Newton-cap
//! exhaustion failure mode.

use super::*;

#[test]
fn radau5_one_step_amplification() {
    // The extended-stage Newton solve (transcribed from the lib/radau5
    // constants: the truncated A table, GAMMA = 3.63783, E1/E2/E3). For the
    // linear test problem the Newton iteration converges in two iterations
    // and the stage solution is exact to LU precision.
    let r = one_step_amplification(&mut Radau5Method::new(), 0.5);
    assert!(
        (r - 1.6487252124536504).abs() < 1e-12,
        "Radau 5 R(0.5) = {r}"
    );
}

#[test]
fn radau5_converges_at_order_five() {
    // The JVM source comment calls the method "order 3" (its upstream is
    // Radau5Order3Integrator) and the controller exponent is 4, but the
    // published 3-stage Radau IIA construction measures ~5th order at
    // h = 0.2/0.1. The truncated A table (0.11111111111 for 1/9) caps the
    // asymptotic order at smaller steps — the band pins the measured
    // behaviour at the test steps.
    let order1 = global_error_log2_order(Radau5Method::new, 0.2);
    let order2 = global_error_log2_order(Radau5Method::new, 0.1);
    assert!(
        (4.5..6.0).contains(&order1),
        "Radau 5 order at h=0.2: {order1}"
    );
    assert!(
        (4.5..6.0).contains(&order2),
        "Radau 5 order at h=0.1: {order2}"
    );
}

#[test]
fn radau5_stiff_linear_survives() {
    // y' = −100·y, h = 0.5 over [0, 1]: the L-stable method survives at a
    // step an explicit method could not take — y(1) is the two-step
    // amplification of R(−50) (the golden transcribed from the lib/radau5
    // constants).
    //
    // The tolerance is 1e-9, not the 1e-12 of the other goldens: the second
    // step's finite-difference Jacobian suffers catastrophic cancellation
    // (r = 1e-7·|y| ≈ 4e-9 at the shrunken state → J = −99.99999996 instead
    // of −100), the Newton fixed point becomes J-dependent, and the
    // iteration-2 residual amplifies implementation-dependent rounding of
    // the stage solve to ~1e-11. The JVM has the same sensitivity (its own
    // elimination order lands elsewhere); the golden pins the physics —
    // L-stable decay to ≈ R(−50)² — not the bits.
    let mut model = TestModel::new(vec![-100.0]);
    let params = IntegrationParams::new(0.0, 1.0, 0.5);
    let mut integration = BaseIntegrationMethod::new(Radau5Method::new());
    integration.integrate(&mut model, &params);
    let y1 = model.points().last().expect("a result point").1[0];
    assert!(
        (y1 - 0.0018131996285285848).abs() < 1e-9,
        "Radau 5 stiff y(1) = {y1}"
    );
}

#[test]
fn radau5_stiff_adaptive_run_converges() {
    // The stiff 2D system diag(−1000, −0.1) with accuracy control on: the
    // L-stable component annihilates the fast mode while the PI controller
    // keeps the slow mode accurate — mirrors the JVM's stiff-scenario
    // behaviour (the stability-disabled diverges; here accuracy control
    // drives the step).
    let mut model = TestModel::new(vec![-1000.0, -0.1]);
    let mut params = IntegrationParams::new(0.0, 0.5, 0.05);
    params.accuracy = 1e-8;
    params.accuracy_enabled = true;
    let mut integration = BaseIntegrationMethod::new(Radau5Method::new());
    integration.integrate(&mut model, &params);
    let y = &model.points().last().expect("a result point").1;
    assert!(
        y[0].abs() < 1e-9,
        "Radau 5 adaptive: fast mode not annihilated, y[0] = {}",
        y[0]
    );
    assert!(
        (y[1] - (-0.05_f64).exp()).abs() < 1e-6,
        "Radau 5 adaptive: slow mode y[1] = {}, expected {}",
        y[1],
        (-0.05_f64).exp()
    );
}

#[test]
fn radau5_truncates_at_the_event() {
    // y' = −y, y0 = 1, event g(y) = y − 0.55, step h = 2: R(−2) ≈ 0.136 <
    // 0.55 → the crossing block truncates the step at the interpolated
    // event-surface state.
    let mut model = TestModel::new(vec![-1.0]).with_event(0.55);
    let params = IntegrationParams::new(0.0, 4.0, 2.0);
    let mut y = [1.0];
    let mut method = Radau5Method::new();
    let result = method.attempt_step(&mut model, &params, 0.0, &mut y, 2.0);
    assert!(
        result.advance > 0.0 && result.advance < 2.0,
        "Radau 5: expected a truncated step, got advance = {}",
        result.advance
    );
    assert!(
        (y[0] - 0.55).abs() < 1e-9,
        "Radau 5: expected the state on the event surface, got {}",
        y[0]
    );
}

#[test]
fn radau5_newton_cap_exhaustion_panics() {
    // The failure mode, mirrored from the JVM: y' = 1e6·y³ makes the
    // frozen-Jacobian Newton iteration diverge at every step from h = 0.5
    // down to h/2¹⁰ — the step-halving retry budget (MAX_RETRIES = 10) is
    // exhausted and the method panics with the JVM's exact message (the
    // frozen StepResult contract has no error channel — see the type-level
    // docs; Task 07 must catch this as a failed simulation).
    //
    // Exactly the capped retries: 11 attempts (initial + 10 halvings) × 35
    // rhs calls (2 Jacobian + 11 Newton iterations × 3 stages) = 385.
    let mut model = CubicModel::new(1e6);
    let mut method = Radau5Method::new();
    let params = IntegrationParams::new(0.0, 1.0, 0.5);
    let mut y = [1.0];
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        method.attempt_step(&mut model, &params, 0.0, &mut y, 0.5)
    }));
    let Err(payload) = result else {
        panic!("expected the Newton-cap panic")
    };
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .expect("panic payload is a string");
    assert!(
        message.contains("Radau 5: Newton iteration diverged at t=0"),
        "unexpected panic message: {message}"
    );
    assert_eq!(
        model.rhs_calls(),
        385,
        "expected exactly the capped retries (11 attempts × 35 rhs calls)"
    );
}
