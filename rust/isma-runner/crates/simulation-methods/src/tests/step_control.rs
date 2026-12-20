//! Test scenario 2: step control — the accuracy-control retry loop, the
//! step-growth clamps, and the retry-loop exits (port of `RkMethod.runStep`'s
//! step-size control).
//!
//! The JVM's shrink rule is the formula `step *= 0.9 * (tol / err)^(1/order)`
//! (not a plain halving); the suggested next step is the same factor clamped
//! to `[MIN_STEP_FACTOR, MAX_STEP_FACTOR]` = `[0.2, 5.0]`. The retry loop
//! also exits at `MAX_ACCURACY_RETRIES = 10` or `step <= min_step`
//! (`initial_step·1e-6`), accepting whatever step results.
//!
//! Note on the retry exits: for any finite rhs the shrink formula is
//! contractive — each retry lands the error near `0.8·tol` — so the cap and
//! the `min_step` floor are safety valves that smooth systems never reach
//! (they bind only for pathological rhs). The tests below pin the reachable
//! behaviour: shrink, retry, growth, and the clamps.

use super::*;

fn params_with_accuracy(accuracy: f64, initial_step: f64) -> IntegrationParams {
    let mut params = IntegrationParams::new(0.0, 1.0, initial_step);
    params.accuracy = accuracy;
    params.accuracy_enabled = true;
    params
}

#[test]
fn disabled_control_passes_the_step_through() {
    // Accuracy and stability control off: advance == h, next_step == h,
    // regardless of how badly the step violates the stability bound
    // (|h·λ| = 50 here). The control branches are gated on the flags.
    let mut model = TestModel::new(vec![100.0]);
    let params = IntegrationParams::new(0.0, 1.0, 0.5);
    let mut y = [1.0];
    let result = single_step(&mut model, &params, 0.0, &mut y, 0.5, &TB_RK2);
    assert_eq!(result.advance, 0.5);
    assert_eq!(result.next_step, 0.5);
    // Heun (the JVM rk2 tableau) on y' = 100y, h = 0.5:
    // stage0 = 0.5·100 = 50; stage1 = 0.5·100·(1+50) = 2550;
    // y1 = 1 + 0.5·50 + 0.5·2550 = 1301.
    assert!((y[0] - 1301.0).abs() < 1e-9, "y = {}", y[0]);
    // One rhs evaluation for f0 + one for the c = 1 stage (the c = 0 stage
    // reuses f0).
    assert_eq!(model.rhs_calls(), 2);

    let mut model = TestModel::new(vec![1.0]);
    let params = IntegrationParams::new(0.0, 1.0, 0.5);
    let mut y = [1.0];
    let result = single_step(&mut model, &params, 0.0, &mut y, 0.5, &TB_RK2);
    assert_eq!(result.advance, 0.5);
    assert_eq!(result.next_step, 0.5);
    // Heun R(0.5) = 1 + 0.5 + 0.125 = 1.625.
    assert!((y[0] - 1.625).abs() < 1e-12, "y = {}", y[0]);
}

#[test]
fn accuracy_control_shrinks_an_oversized_step() {
    // y' = y, h = 0.1, tol = 1e-6: the local error (~5e-3) is far above the
    // target, so the retry loop shrinks the step by the formula factor and
    // retries; the second attempt lands under the target and is accepted.
    let mut model = TestModel::new(vec![1.0]);
    let params = params_with_accuracy(1e-6, 0.1);
    let mut y = [1.0];
    let result = single_step(&mut model, &params, 0.0, &mut y, 0.1, &TB_RK2);
    assert!(
        result.advance > 0.0 && result.advance < 0.1,
        "advance = {}",
        result.advance
    );
    // The predicted landing: err(0.1) ≈ 0.5·(0.11−0.1)/1.001 ≈ 5.0e-3 →
    // factor 0.9·sqrt(1e-6/5e-3) ≈ 0.0127 → step ≈ 1.27e-3.
    assert!(
        (1e-4..1e-2).contains(&result.advance),
        "advance = {} outside the predicted band",
        result.advance
    );
    // f0 + two stage attempts (each shrinks once).
    assert_eq!(model.rhs_calls(), 3, "rhs calls = {}", model.rhs_calls());
    // The next-step suggestion is clamped into [0.2, 5]·advance.
    assert!(result.next_step >= 0.2 * result.advance);
    assert!(result.next_step <= 5.0 * result.advance);
    // The accepted state stays accurate (RK2 on y' = y).
    assert!((y[0] - result.advance.exp()).abs() < 1e-9);
}

#[test]
fn accuracy_control_grows_the_step_when_accurate() {
    // Loose tolerance, small step: the error is under target on the first
    // attempt, so the step is accepted and the controller suggests growth.
    let mut model = TestModel::new(vec![1.0]);
    let params = params_with_accuracy(1e-3, 0.01);
    let mut y = [1.0];
    let result = single_step(&mut model, &params, 0.0, &mut y, 0.01, &TB_RK2);
    assert!(
        (result.advance - 0.01).abs() < 1e-15,
        "advance = {}",
        result.advance
    );
    assert_eq!(model.rhs_calls(), 2);
    // err ≈ 5e-5 << 1e-3: factor ≈ 0.9·sqrt(20) ≈ 4.02 → growth, still
    // within the [0.2, 5] clamp.
    assert!(
        result.next_step > result.advance,
        "next = {}",
        result.next_step
    );
    assert!(result.next_step <= 5.0 * result.advance);
}

#[test]
fn growth_is_clamped_at_the_max_step_factor() {
    // Absurd tolerance: the raw factor 0.9·sqrt(tol/err) is ~10^4, clamped to
    // MAX_STEP_FACTOR = 5.
    let mut model = TestModel::new(vec![1.0]);
    let params = params_with_accuracy(1e6, 0.1);
    let mut y = [1.0];
    let result = single_step(&mut model, &params, 0.0, &mut y, 0.1, &TB_RK2);
    assert!((result.next_step - 5.0 * result.advance).abs() < 1e-12);
}

#[test]
fn features_reflect_the_tableau() {
    // rk2: embedded estimate + stability bound + events.
    let features = test_rk_method().features();
    assert!(features.contains(MethodFeatures::ACCURACY_CONTROL));
    assert!(features.contains(MethodFeatures::STABILITY_CONTROL));
    assert!(features.contains(MethodFeatures::EVENT_DETECTION));

    // A tableau without an embedded estimate: no accuracy control (the JVM's
    // `hasAccuracyControl` default), events always.
    let none = rk::method_features(&TB_RK4_PLAIN, false);
    assert!(!none.contains(MethodFeatures::ACCURACY_CONTROL));
    assert!(!none.contains(MethodFeatures::STABILITY_CONTROL));
    assert!(none.contains(MethodFeatures::EVENT_DETECTION));

    // ...but an overridden accuracy flag (the JVM's `Rk23Method` pattern:
    // `bError = null` yet `hasAccuracyControl = true`) adds it back.
    let overridden = rk::method_features(&TB_RK4_PLAIN, true);
    assert!(overridden.contains(MethodFeatures::ACCURACY_CONTROL));
    assert!(overridden.contains(MethodFeatures::EVENT_DETECTION));
}

/// Plain 4th-order tableau (no error estimate, no stability bound) — stands
/// in for the JVM's `Rk4Method`-shaped methods in the features test.
const TB_RK4_PLAIN: RkTableau<'static> = RkTableau {
    c: &[0.0, 0.5, 0.5, 1.0],
    a: &[&[0.0], &[0.5, 0.0], &[0.0, 0.5, 0.0], &[0.0, 0.0, 1.0, 0.0]],
    b: &[1.0 / 6.0, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 6.0],
    b_error: None,
    order: 4,
    stability: None,
};

#[test]
fn workspace_reuse_does_not_reallocate() {
    // The steady-state contract: a workspace sized once keeps its buffers
    // across `ensure` calls (the JVM allocates fresh arrays per step; the
    // native step loop must not).
    let mut ws = RkWorkspace::new();
    ws.ensure(2, 2);
    assert_eq!(ws.dimension(), 2);
    assert_eq!(ws.stages().count(), 2);
    assert_eq!(ws.stages().get(0).len(), 2);
    assert_eq!(ws.stages().get(1).len(), 2);
    let ptr = ws.stages().get(0).as_ptr();
    ws.ensure(2, 2); // no-op: same shape
    assert_eq!(ws.stages().get(0).as_ptr(), ptr);
    ws.ensure(3, 2); // dimension change: reallocate once
    assert_eq!(ws.dimension(), 3);
    assert_eq!(ws.stages().count(), 2);
}

#[test]
fn full_integration_runs_to_the_end_and_emits_points() {
    // End-to-end wiring through the frozen api loop: BaseIntegrationMethod +
    // TestRk on y' = y over [0, 1] with accuracy control. (Stability control
    // is deliberately off: the JVM rk2 stability estimate is dimensionally
    // inconsistent — see tests/stability.rs — and would collapse the step.)
    let mut model = TestModel::new(vec![1.0]);
    let params = params_with_accuracy(1e-4, 0.1);
    let mut method = test_rk_method();
    method.integrate(&mut model, &params);

    let points = model.points();
    assert!(points.len() >= 10, "points = {}", points.len());
    assert_eq!(points.first().unwrap().0, 0.0);
    // The loop clamps the last step to the interval end.
    assert_eq!(points.last().unwrap().0, 1.0);
    // rk2 at tol 1e-4 lands within ~1e-5 of e; 1e-3 is a safe band.
    let final_y = points.last().unwrap().1[0];
    assert!(
        (final_y - std::f64::consts::E).abs() < 1e-3,
        "final y = {final_y}"
    );
    assert!(model.rhs_calls() > points.len());
}

#[test]
fn full_integration_truncates_at_an_event_crossing() {
    // Event g(y) = y0 − 2 crosses at t = ln 2 inside the step [0.6, 0.7]:
    // the step truncates there, the state is the interpolated crossing state,
    // and the integration continues to t_end.
    let mut model = TestModel::new(vec![1.0]).with_event(2.0);
    let params = IntegrationParams::new(0.0, 1.0, 0.1);
    let mut method = test_rk_method();
    method.integrate(&mut model, &params);

    let points = model.points();
    // Points at 0, 0.1, ..., 0.6 (indices 0..=6), then the truncated step
    // lands at ln 2 ≈ 0.6931 (index 7), then 0.793, 0.893, 0.993, and the
    // terminal point at 1.0.
    assert_eq!(
        points.len(),
        12,
        "points = {:?}",
        points.iter().map(|p| p.0).collect::<Vec<_>>()
    );
    let crossing = &points[7];
    // The crossing is of the *discrete* RK2 orbit's linear interpolation,
    // not of e^t: the Heun orbit (y_{k+1} = 1.105·y_k) sits slightly below
    // e^t, so it crosses g = 0 slightly after ln 2 ≈ 0.6931472 — at
    // t ≈ 0.693945 (orbit: 1.820428 at 0.6, 2.011573 at 0.7).
    assert!(
        (0.693..0.695).contains(&crossing.0),
        "crossing t = {}",
        crossing.0
    );
    // The bisection refines the crossing to machine precision on the linear
    // interpolation: the state there is 2.
    assert!(
        (crossing.1[0] - 2.0).abs() < 1e-9,
        "crossing y = {}",
        crossing.1[0]
    );
    assert_eq!(points.last().unwrap().0, 1.0);
}
