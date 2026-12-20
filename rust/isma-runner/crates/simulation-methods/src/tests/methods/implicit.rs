//! Implicit Euler + MK 2-2 — one-step amplification goldens, convergence
//! orders, stiff-linear survival, and event truncation.

use super::*;

#[test]
fn implicit_euler_one_step_amplification() {
    // Backward Euler: R(z) = 1/(1 − z) → R(0.5) = 2. The Newton solve is
    // exact for the linear test problem (the first iteration lands on the
    // root; the step-norm check then converges).
    let r = one_step_amplification(&mut ImplicitEulerMethod::new(), 0.5);
    assert!((r - 2.0).abs() < 1e-12, "Implicit Euler R(0.5) = {r}");
}

#[test]
fn implicit_euler_converges_at_order_one() {
    let order1 = global_error_log2_order(ImplicitEulerMethod::new, 0.2);
    let order2 = global_error_log2_order(ImplicitEulerMethod::new, 0.1);
    assert!(
        (0.75..1.25).contains(&order1),
        "Implicit Euler order at h=0.2: {order1}"
    );
    assert!(
        (0.75..1.25).contains(&order2),
        "Implicit Euler order at h=0.1: {order2}"
    );
}

#[test]
fn implicit_euler_stiff_linear_survives() {
    // y' = −100·y, h = 0.5 over [0, 1]: the implicit solve is unconditionally
    // stable — y(1) = (1/51)² exactly (each step divides by 1 + 100·h).
    // Mirrors the JVM behaviour (stability control off, the method survives
    // where an explicit method would diverge).
    let mut model = TestModel::new(vec![-100.0]);
    let params = IntegrationParams::new(0.0, 1.0, 0.5);
    let mut integration = BaseIntegrationMethod::new(ImplicitEulerMethod::new());
    integration.integrate(&mut model, &params);
    let y1 = model.points().last().expect("a result point").1[0];
    assert!(
        (y1 - 0.00038446751249519417).abs() < 1e-14,
        "Implicit Euler stiff y(1) = {y1}"
    );
}

#[test]
fn mk22_one_step_amplification() {
    // The MK 2-2 stage solves (transcribed from the lib/mk22 constants:
    // A = 0.29289321881, P1 = A, P2 = 0.5/A, ALPHA = −2A).
    let r = one_step_amplification(&mut Mk22Method::new(), 0.5);
    assert!(
        (r - 1.6568542495160965).abs() < 1e-12,
        "MK 2-2 R(0.5) = {r}"
    );
}

#[test]
fn mk22_converges_at_order_two() {
    let order1 = global_error_log2_order(Mk22Method::new, 0.2);
    let order2 = global_error_log2_order(Mk22Method::new, 0.1);
    assert!(
        (1.75..2.25).contains(&order1),
        "MK 2-2 order at h=0.2: {order1}"
    );
    assert!(
        (1.75..2.25).contains(&order2),
        "MK 2-2 order at h=0.1: {order2}"
    );
}

#[test]
fn mk22_stiff_linear_survives() {
    // y' = −100·y, h = 0.5 over [0, 1]: the A-stable two-stage implicit
    // method survives at a step an explicit method could not take — y(1) is
    // the two-step amplification of R(−50).
    let mut model = TestModel::new(vec![-100.0]);
    let params = IntegrationParams::new(0.0, 1.0, 0.5);
    let mut integration = BaseIntegrationMethod::new(Mk22Method::new());
    integration.integrate(&mut model, &params);
    let y1 = model.points().last().expect("a result point").1[0];
    assert!(
        (y1 - 0.0064854263194342315).abs() < 1e-12,
        "MK 2-2 stiff y(1) = {y1}"
    );
}

#[test]
fn implicit_methods_truncate_at_the_event() {
    // y' = −y, y0 = 1, event g(y) = y − 0.55, step h = 2: every implicit
    // method lands below 0.55 (R(−2): Implicit Euler 1/3, MK 2-2 ≈ 0.068)
    // → the crossing block must truncate the step at the interpolated
    // event-surface state.
    let methods: [(&str, super::MethodMaker); 2] = [
        ("Implicit Euler", || Box::new(ImplicitEulerMethod::new())),
        ("MK 2-2", || Box::new(Mk22Method::new())),
    ];
    for (name, make) in methods {
        let mut model = TestModel::new(vec![-1.0]).with_event(0.55);
        let params = IntegrationParams::new(0.0, 4.0, 2.0);
        let mut y = [1.0];
        let result = make().attempt_step(&mut model, &params, 0.0, &mut y, 2.0);
        assert!(
            result.advance > 0.0 && result.advance < 2.0,
            "{name}: expected a truncated step, got advance = {}",
            result.advance
        );
        assert!(
            (y[0] - 0.55).abs() < 1e-9,
            "{name}: expected the state on the event surface, got {}",
            y[0]
        );
    }
}
