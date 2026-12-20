//! Runge-Kutta-Fehlberg — port of `lib/rkfehlberg`
//! (`RkFehlbergMethod.kt`).

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::rk::{self, RkStability, RkTableau, RkWorkspace, Stages};

/// The JVM's 5th-order solution weights (`B5`, lib/rkfehlberg): truncated
/// decimal copies of the published RKF45 table (e.g. `0.1185185185` for
/// `16/135`). The truncation makes `Σb = 0.9999999999` — the published pair
/// sums to 1 exactly.
const B5: [f64; 6] = [
    0.1185185185,
    0.0,
    0.5189863548,
    0.5061314903,
    -0.18,
    0.0363636363,
];

/// The JVM's embedded 4th-order solution weights (`B4`, lib/rkfehlberg).
/// The JVM source itself documents the legacy digit-drop here: the legacy
/// library had `1.5625 = 25/16` in the first slot — a digit-drop of `25/216`
/// that broke the embedded pair, since `sum(B4)` must be 1. Ported as the
/// current JVM source has it (`25/216`).
const B4: [f64; 6] = [25.0 / 216.0, 0.0, 0.5489278752, 0.5353313840, -0.2, 0.0];

/// Error weights: `17/24 · (B5 − B4)` (lib/rkfehlberg `B_ERROR`).
const B_ERROR: [f64; 6] = [
    17.0 / 24.0 * (B5[0] - B4[0]),
    17.0 / 24.0 * (B5[1] - B4[1]),
    17.0 / 24.0 * (B5[2] - B4[2]),
    17.0 / 24.0 * (B5[3] - B4[3]),
    17.0 / 24.0 * (B5[4] - B4[4]),
    17.0 / 24.0 * (B5[5] - B4[5]),
];

/// The JVM tableau (lib/rkfehlberg `RkFehlbergMethod.kt`): the RKF 4(5)
/// method — the 5th-order solution (`B5`) drives the step, the embedded
/// estimate `17/24·(B5 − B4)` drives accuracy control, and the stability
/// bound is |h·λ| ≤ 3.6. The JVM declares `order = 4` (the controller
/// exponent).
///
/// # Known quirk (ported as-is)
///
/// The `a` rows and the `B5`/`B4` weights are truncated decimal copies of
/// the published RKF45 table (10–11 significant digits), so `Σb ≈ 1` only to
/// ~1e-10. The truncation perturbs the published order conditions at that
/// scale; at moderate steps the method still measures ~order 4–5 (the
/// tableau's declared controller order is 4). Pinned as the JVM's reference
/// data in Task 03's `tests/tableau.rs` (one-step golden
/// `R(0.5) = 1.6487054281572737`).
pub const TABLEAU: RkTableau<'static> = RkTableau {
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
    stability: Some(RkStability {
        interval: 3.6,
        lambda_estimate,
    }),
};

/// The JVM Fehlberg stability estimate (lib/rkfehlberg): max over components
/// of `|32·k3 − 48·k2 + 16·k1| / |k2 − k1|` (skipping components with
/// `k2 == k1`), divided by 9.
fn lambda_estimate(stages: Stages<'_>, _f0: &[f64], _y: &[f64]) -> f64 {
    let mut max = 0.0;
    for i in 0..stages.get(0).len() {
        let k1 = stages.get(0)[i];
        let k2 = stages.get(1)[i];
        let k3 = stages.get(2)[i];
        if k2 == k1 {
            continue;
        }
        let value = (32.0 * k3 - 48.0 * k2 + 16.0 * k1).abs() / (k2 - k1).abs();
        if value > max {
            max = value;
        }
    }
    max / 9.0
}

/// Runge-Kutta-Fehlberg 4(5) method — JVM `RkFehlbergMethod` (lib/rkfehlberg).
#[derive(Default)]
pub struct RkFehlbergMethod {
    ws: RkWorkspace,
    pending: PendingEvents,
}

impl RkFehlbergMethod {
    /// A fresh method instance (one per simulation run, the factory
    /// contract).
    pub fn new() -> Self {
        Self::default()
    }
}

impl MethodIdentity for RkFehlbergMethod {
    fn name(&self) -> &'static str {
        "Runge-Kutta-Fehlberg"
    }

    fn features(&self) -> MethodFeatures {
        rk::method_features(&TABLEAU, rk::has_accuracy_control(&TABLEAU))
    }
}

impl AttemptStep for RkFehlbergMethod {
    fn attempt_step(
        &mut self,
        model: &mut dyn SimulationModel,
        params: &IntegrationParams,
        t: f64,
        y: &mut [f64],
        h: f64,
    ) -> StepResult {
        rk::run_step(
            model,
            params,
            t,
            y,
            h,
            &TABLEAU,
            &mut self.ws,
            &mut self.pending,
        )
    }

    fn pending_events(&mut self) -> &mut PendingEvents {
        &mut self.pending
    }
}

/// JVM `IntegrationMethodFactory` (lib/rkfehlberg).
#[derive(Default)]
pub struct RkFehlbergMethodFactory;

impl IntegrationMethodFactory for RkFehlbergMethodFactory {
    fn name(&self) -> &'static str {
        "Runge-Kutta-Fehlberg"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(RkFehlbergMethod::new()))
    }
}
