//! Test scenario 1: tableau coefficients against known/published tables and
//! the framework's consumption of the tableau (stage wiring).
//!
//! The JVM method tableaus are the port ground truth (Task 04 ports them
//! verbatim); where they differ from the published literature the difference
//! is documented here and pinned by golden one-step values.

use super::*;

/// Classical RK4 (Runge's method) — the published tableau (e.g. Butcher,
/// *Numerical Analysis of ODEs*, or Hairer–Nørsett–Wanner I.2).
const TB_RK4: RkTableau<'static> = RkTableau {
    c: &[0.0, 0.5, 0.5, 1.0],
    a: &[&[0.0], &[0.5, 0.0], &[0.0, 0.5, 0.0], &[0.0, 0.0, 1.0, 0.0]],
    b: &[1.0 / 6.0, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 6.0],
    b_error: None,
    order: 4,
    stability: None,
};

/// Merson's method exactly as the JVM ports it (lib/rkmerson): the published
/// c/b and the legacy error weights `(2k1 - 9k3 + 8k4 - k5)/30`, but the
/// stage couplings of rows 4-5 sit one stage left of the published method
/// (row 4 couples k1,k2 where published couples k1,k3; row 5 couples
/// k1,k2,k3 where published couples k1,k3,k4). The published Kutta-Merson is
/// 4th order; this tableau integrates at order 2 (see
/// [`merson_jvm_tableau_is_order_two`]). The JVM declares `order = 5`
/// (controller exponent) — ported as-is.
const TB_MERSON_JVM: RkTableau<'static> = RkTableau {
    c: &[0.0, 1.0 / 3.0, 1.0 / 3.0, 0.5, 1.0],
    a: &[
        &[0.0],
        &[1.0 / 3.0, 0.0],
        &[1.0 / 6.0, 1.0 / 6.0, 0.0],
        &[1.0 / 8.0, 3.0 / 8.0, 0.0, 0.0],
        &[0.5, -1.5, 2.0, 0.0, 0.0],
    ],
    b: &[1.0 / 6.0, 0.0, 0.0, 2.0 / 3.0, 1.0 / 6.0],
    b_error: Some(&[1.0 / 15.0, 0.0, -3.0 / 10.0, 4.0 / 15.0, -1.0 / 30.0]),
    order: 5,
    stability: None,
};

/// The published Kutta-Merson stage couplings (k4 uses k1,k3; k5 uses
/// k1,k3,k4) — same c/b as [`TB_MERSON_JVM`]. Kept to pin the published
/// method's behaviour next to the JVM variant's.
const TB_MERSON_PUBLISHED: RkTableau<'static> = RkTableau {
    c: &[0.0, 1.0 / 3.0, 1.0 / 3.0, 0.5, 1.0],
    a: &[
        &[0.0],
        &[1.0 / 3.0, 0.0],
        &[1.0 / 6.0, 1.0 / 6.0, 0.0],
        &[1.0 / 8.0, 0.0, 3.0 / 8.0, 0.0, 0.0],
        &[0.5, 0.0, -1.5, 2.0, 0.0],
    ],
    b: &[1.0 / 6.0, 0.0, 0.0, 2.0 / 3.0, 1.0 / 6.0],
    b_error: Some(&[1.0 / 15.0, 0.0, -3.0 / 10.0, 4.0 / 15.0, -1.0 / 30.0]),
    order: 4,
    stability: None,
};

/// Runge-Kutta-Fehlberg exactly as the JVM ports it (lib/rkfehlberg): the
/// legacy decimal weights — B5 (5th-order solution) drives the step, the
/// embedded estimate is `17/24 * (B5 - B4)`. These decimals are truncated
/// copies of the published RKF45 tables (e.g. `0.1185185185` vs `16/135`),
/// so the truncation degrades the nominal 5th order; they are pinned here as
/// the port's reference data.
const B5: [f64; 6] = [
    0.1185185185,
    0.0,
    0.5189863548,
    0.5061314903,
    -0.18,
    0.0363636363,
];
const B4: [f64; 6] = [25.0 / 216.0, 0.0, 0.5489278752, 0.5353313840, -0.2, 0.0];
const B_ERROR: [f64; 6] = [
    17.0 / 24.0 * (B5[0] - B4[0]),
    17.0 / 24.0 * (B5[1] - B4[1]),
    17.0 / 24.0 * (B5[2] - B4[2]),
    17.0 / 24.0 * (B5[3] - B4[3]),
    17.0 / 24.0 * (B5[4] - B4[4]),
    17.0 / 24.0 * (B5[5] - B4[5]),
];
const TB_FEHLBERG_JVM: RkTableau<'static> = RkTableau {
    c: &[0.0, 0.25, 0.375, 12.0 / 13.0, 1.0, 0.5],
    a: &[
        &[0.0],
        &[0.25, 0.0],
        &[0.09375, 0.28125, 0.0],
        &[0.87938097, -3.2771961766, 3.320892126, 0.0],
        &[2.032407407, -8.0, 7.1734892788, -0.2058966862, 0.0],
        &[-0.2962962962, 2.0, -1.3816764133, 0.4529727096, -0.275, 0.0],
    ],
    b: &B5,
    b_error: Some(&B_ERROR),
    order: 4,
    stability: None,
};

/// One-step amplification factor of the framework on `y' = y` (y0 = 1,
/// step h): the result is `y(h) = R(h)`, the method's stability function at
/// `z = h`. Any miswired stage (wrong c, a, or b) changes R at O(z²) or
/// more, so this pins the framework's tableau consumption.
fn one_step_amplification(tb: &RkTableau<'static>, h: f64) -> f64 {
    let mut model = TestModel::new(vec![1.0]);
    let params = IntegrationParams::new(0.0, 1.0, h);
    let mut y = [1.0];
    let result = single_step(&mut model, &params, 0.0, &mut y, h, tb);
    assert!(
        (result.advance - h).abs() < 1e-15,
        "expected an untruncated step, got advance = {}",
        result.advance
    );
    y[0]
}

#[test]
fn rk4_one_step_matches_published_amplification() {
    // R(z) = 1 + z + z²/2 + z³/6 + z⁴/24 (the 4th truncation of e^z) at
    // z = 0.5: 211/128 = 1.6484375.
    let r = one_step_amplification(&TB_RK4, 0.5);
    assert!((r - 1.6484375).abs() < 1e-12, "RK4 R(0.5) = {r}");
    // ...and it tracks e^0.5 to the 4th-order local error.
    assert!((r - 0.5f64.exp()).abs() < 4e-4);
}

#[test]
fn merson_jvm_one_step_pins_the_jvm_tableau() {
    // Golden value of the JVM tableau (computed from the lib/rkmerson
    // coefficients): the published Kutta-Merson gives 1.6486545138888888 at
    // the same point — the JVM's shifted stage couplings land elsewhere.
    let r = one_step_amplification(&TB_MERSON_JVM, 0.5);
    assert!(
        (r - 1.640046296296296).abs() < 1e-12,
        "Merson-JVM R(0.5) = {r}"
    );
}

#[test]
fn published_merson_is_fourth_order_accurate() {
    // Sanity anchor for the harness: the published couplings reproduce the
    // published method (4th order — see the order test below).
    let r = one_step_amplification(&TB_MERSON_PUBLISHED, 0.5);
    assert!(
        (r - 1.6486545138888888).abs() < 1e-12,
        "published Merson R(0.5) = {r}"
    );
}

#[test]
fn fehlberg_jvm_one_step_pins_the_jvm_tableau() {
    let r = one_step_amplification(&TB_FEHLBERG_JVM, 0.5);
    assert!(
        (r - 1.6487054281572737).abs() < 1e-12,
        "Fehlberg-JVM R(0.5) = {r}"
    );
    // Consistency: the solution weights must sum to 1 — the JVM source
    // documents a legacy digit-drop here (25/16 vs 25/216) that broke the
    // embedded pair; this guards the transcription.
    assert!((TB_FEHLBERG_JVM.b.iter().sum::<f64>() - 1.0).abs() < 1e-9);
}

#[test]
fn tableau_shapes_are_consistent() {
    // b (and the error weights) index the stages: they must span c.
    for tb in [
        &TB_RK2,
        &TB_RK4,
        &TB_MERSON_JVM,
        &TB_MERSON_PUBLISHED,
        &TB_FEHLBERG_JVM,
    ] {
        assert_eq!(tb.b.len(), tb.c.len());
        if let Some(b_error) = tb.b_error {
            assert_eq!(b_error.len(), tb.c.len());
        }
        assert_eq!(tb.a.len(), tb.c.len());
        for (s, row) in tb.a.iter().enumerate() {
            assert!(row.len() > s, "row {s} must reach index {}", s - 1);
        }
    }
}

/// Fixed-step integration of `y' = y` from 0 to 1 (accuracy and stability
/// off → the step never changes), returning y(1).
fn integrate_fixed(tb: &RkTableau<'static>, h: f64) -> f64 {
    let mut model = TestModel::new(vec![1.0]);
    let params = IntegrationParams::new(0.0, 1.0, h);
    let mut y = [1.0];
    let mut t = 0.0;
    let mut ws = RkWorkspace::new();
    let mut pending = PendingEvents::default();
    while t < 1.0 {
        let step = h.min(1.0 - t);
        let result = rk::run_step(
            &mut model,
            &params,
            t,
            &mut y,
            step,
            tb,
            &mut ws,
            &mut pending,
        );
        assert!(result.advance > 0.0);
        t += result.advance;
    }
    y[0]
}

fn global_error_log2_order(tb: &RkTableau<'static>, h: f64) -> f64 {
    let e1 = (integrate_fixed(tb, h) - std::f64::consts::E).abs();
    let e2 = (integrate_fixed(tb, h / 2.0) - std::f64::consts::E).abs();
    (e1 / e2).log2()
}

#[test]
fn rk4_converges_at_order_four() {
    let order1 = global_error_log2_order(&TB_RK4, 0.2);
    let order2 = global_error_log2_order(&TB_RK4, 0.1);
    assert!((3.5..4.5).contains(&order1), "RK4 order at h=0.2: {order1}");
    assert!((3.5..4.5).contains(&order2), "RK4 order at h=0.1: {order2}");
}

#[test]
fn merson_jvm_tableau_is_order_two() {
    // The JVM's shifted stage couplings (see [`TB_MERSON_JVM`]) drop the
    // published 4th order to 2 — measured, and pinned as the faithful
    // porting behaviour (fidelity to the JVM is the bar; the e2e agreement
    // gate sees the same numbers).
    let order1 = global_error_log2_order(&TB_MERSON_JVM, 0.2);
    let order2 = global_error_log2_order(&TB_MERSON_JVM, 0.1);
    assert!(
        (1.5..2.5).contains(&order1),
        "Merson-JVM order at h=0.2: {order1}"
    );
    assert!(
        (1.5..2.5).contains(&order2),
        "Merson-JVM order at h=0.1: {order2}"
    );
}
