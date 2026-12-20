//! Test scenario 3: stability limiting — the `RkStability` mechanism
//! (`|h·λ| ≤ interval` bound on the suggested next step) on a stiff linear
//! test, plus the JVM rk2 estimate's own formula (golden-pinned, including
//! its dimensional quirk).

use super::*;

/// Estimate returning a constant λ = 10 — stands in for "the true dominant
/// eigenvalue of a stiff system" so the bound mechanics are testable in
/// isolation from any particular estimate formula.
fn constant_lambda(stages: Stages<'_>, f0: &[f64], y: &[f64]) -> f64 {
    let _ = (stages, f0, y);
    10.0
}

fn zero_lambda(stages: Stages<'_>, f0: &[f64], y: &[f64]) -> f64 {
    let _ = (stages, f0, y);
    0.0
}

/// One-stage (Euler) tableaus with controlled stability bounds — the bound
/// mechanics don't depend on the stage structure.
const TB_EULER_STABLE_10: RkTableau<'static> = RkTableau {
    c: &[0.0],
    a: &[&[0.0]],
    b: &[1.0],
    b_error: None,
    order: 1,
    stability: Some(RkStability {
        interval: 2.0,
        lambda_estimate: constant_lambda,
    }),
};

const TB_EULER_STABLE_ZERO: RkTableau<'static> = RkTableau {
    c: &[0.0],
    a: &[&[0.0]],
    b: &[1.0],
    b_error: None,
    order: 1,
    stability: Some(RkStability {
        interval: 2.0,
        lambda_estimate: zero_lambda,
    }),
};

#[test]
fn stability_bound_limits_the_next_step() {
    // Stiff linear test: the estimate reports λ = 10, the method's interval
    // is 2 → the bound caps the suggested step at interval·step/λ = step/5.
    // The bound is *relative* to the current step: the raw step (1.0,
    // |h·λ| = 10) is where an explicit method would diverge, and the limiter
    // pulls the step back into the stable region — each further suggestion
    // stays a fifth of the step it came from.
    let mut model = TestModel::new(vec![1.0]);
    let mut params = IntegrationParams::new(0.0, 10.0, 1.0);
    params.stability_enabled = true;
    let mut y = [1.0];
    // First step taken at the requested size...
    let result = single_step(&mut model, &params, 0.0, &mut y, 1.0, &TB_EULER_STABLE_10);
    assert!((result.advance - 1.0).abs() < 1e-15);
    // ...and the suggestion is capped at interval/λ = 0.2.
    assert!(
        (result.next_step - 0.2).abs() < 1e-15,
        "next_step = {}",
        result.next_step
    );

    // Sustained limiting: every suggestion is interval·step/λ = step/5.
    let mut t = result.advance;
    let mut h = result.next_step;
    for _ in 0..4 {
        let result = single_step(&mut model, &params, t, &mut y, h, &TB_EULER_STABLE_10);
        assert!(
            (result.next_step - h / 5.0).abs() < 1e-15,
            "next_step = {} at step {h}",
            result.next_step
        );
        t += result.advance;
        h = result.next_step;
    }
    assert!((t - 1.2496).abs() < 1e-12, "t = {t}");
}

#[test]
fn zero_estimate_leaves_the_step_unlimited() {
    // An estimate of 0.0 means "not applicable": the bound is skipped.
    let mut model = TestModel::new(vec![1.0]);
    let mut params = IntegrationParams::new(0.0, 10.0, 1.0);
    params.stability_enabled = true;
    let mut y = [1.0];
    let result = single_step(&mut model, &params, 0.0, &mut y, 1.0, &TB_EULER_STABLE_ZERO);
    assert!((result.next_step - 1.0).abs() < 1e-15);
}

#[test]
fn stability_flag_gates_the_bound() {
    // The bound applies only with stability control enabled.
    let mut model = TestModel::new(vec![1.0]);
    let params = IntegrationParams::new(0.0, 10.0, 1.0); // stability off
    let mut y = [1.0];
    let result = single_step(&mut model, &params, 0.0, &mut y, 1.0, &TB_EULER_STABLE_10);
    assert!((result.next_step - 1.0).abs() < 1e-15);
}

#[test]
fn rk2_estimate_formula_matches_the_jvm() {
    // The JVM rk2 estimate: 2|f0 − k2| / |k2 − k1| per component, skipping
    // components with k2 == k1, max over components.
    // f0 = 1, k1 = 0.1, k2 = 0.11 → 2·0.89/0.01 = 178.
    let stages = Stages::new(&[0.1, 0.11], 1);
    let f0 = [1.0];
    let lambda = rk2_lambda_estimate(stages, &f0, &[1.0]);
    assert!((lambda - 178.0).abs() < 1e-9, "lambda = {lambda}");

    // k2 == k1 components are skipped; the max is over the rest.
    let stages = Stages::new(&[0.2, 0.3, 0.2, 0.3], 2);
    // stage0 = [0.2, 0.3], stage1 = [0.2, 0.3] → all skipped → 0.0
    let f0 = [1.0, 1.0];
    assert_eq!(rk2_lambda_estimate(stages, &f0, &[1.0, 1.0]), 0.0);

    // Mixed: component 0 contributes, component 1 is skipped.
    let stages = Stages::new(&[0.1, 0.5, 0.11, 0.5], 2);
    // stage0 = [0.1, 0.5], stage1 = [0.11, 0.5]: component 1 has k2 == k1.
    let f0 = [1.0, 2.0];
    let lambda = rk2_lambda_estimate(stages, &f0, &[1.0, 1.0]);
    assert!((lambda - 178.0).abs() < 1e-9, "lambda = {lambda}");
}

#[test]
fn rk2_estimate_crushes_the_step_end_to_end() {
    // The rk2 estimate mixes the *unscaled* f0 with the step-scaled stages,
    // so for y' = y it returns ≈ 2/h² (here: 178 at h = 0.1) instead of λ —
    // and the bound `interval·step/lambda` collapses the step to ≈ h³. This
    // is the JVM's behaviour (the estimate is dimensionally inconsistent);
    // pinned here as a single step — iterating it would drive h to 0.
    let mut model = TestModel::new(vec![1.0]);
    let mut params = IntegrationParams::new(0.0, 1.0, 0.1);
    params.stability_enabled = true;
    let mut y = [1.0];
    let result = single_step(&mut model, &params, 0.0, &mut y, 0.1, &TB_RK2);
    // 2·0.1/177.99999999999997 = 0.0011235955056179772
    assert!(
        (result.next_step - 0.0011235955056179772).abs() < 1e-15,
        "next_step = {}",
        result.next_step
    );
    // ...and the step itself is still taken at the requested size.
    assert!((result.advance - 0.1).abs() < 1e-15);
}
