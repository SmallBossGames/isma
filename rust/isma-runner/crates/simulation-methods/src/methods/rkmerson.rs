//! Runge-Kutta-Merson — port of `lib/rkmerson` (`RkMersonMethod.kt`).

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::rk::{self, RkStability, RkTableau, RkWorkspace, Stages};

/// The JVM tableau (lib/rkmerson `RkMersonMethod.kt`): Merson's 5-stage
/// method with the legacy error estimate `(2·k1 − 9·k3 + 8·k4 − k5)/30`
/// (the weights of the legacy Runge-Kutta-Merson and next-engine RKM4
/// integrators) and the stability bound |h·λ| ≤ 3.5.
///
/// # Known quirk (ported as-is)
///
/// The stage couplings of rows 4-5 sit one stage left of the published
/// Kutta-Merson method (row 4 couples k1,k2 where published couples k1,k3;
/// row 5 couples k1,k2,k3 where published couples k1,k3,k4). The published
/// method is 4th order; this tableau integrates at order 2 — measured, and
/// pinned as the faithful porting behaviour (fidelity to the JVM is the bar;
/// the e2e agreement gate sees the same numbers). The JVM declares
/// `order = 5` (the controller exponent) — kept as-is.
///
/// One-step golden on `y' = y` (R(0.5)): the JVM tableau gives
/// `1.640046296296296`, the published method `1.6486545138888888` — both
/// pinned in Task 03's `tests/tableau.rs`.
pub const TABLEAU: RkTableau<'static> = RkTableau {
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
    stability: Some(RkStability {
        interval: 3.5,
        lambda_estimate,
    }),
};

/// The JVM Merson stability estimate (lib/rkmerson): max over components of
/// `6·|k3 − k2| / |k2 − k1|`, skipping components with `k2 == k1`.
fn lambda_estimate(stages: Stages<'_>, _f0: &[f64], _y: &[f64]) -> f64 {
    let mut max = 0.0;
    for i in 0..stages.get(0).len() {
        let k1 = stages.get(0)[i];
        let k2 = stages.get(1)[i];
        let k3 = stages.get(2)[i];
        if k2 == k1 {
            continue;
        }
        let value = 6.0 * (k3 - k2).abs() / (k2 - k1).abs();
        if value > max {
            max = value;
        }
    }
    max
}

/// Merson's 5-stage Runge-Kutta method — JVM `RkMersonMethod` (lib/rkmerson).
#[derive(Default)]
pub struct RkMersonMethod {
    ws: RkWorkspace,
    pending: PendingEvents,
}

impl RkMersonMethod {
    /// A fresh method instance (one per simulation run, the factory
    /// contract).
    pub fn new() -> Self {
        Self::default()
    }
}

impl MethodIdentity for RkMersonMethod {
    fn name(&self) -> &'static str {
        "Runge-Kutta-Merson"
    }

    fn features(&self) -> MethodFeatures {
        rk::method_features(&TABLEAU, rk::has_accuracy_control(&TABLEAU))
    }
}

impl AttemptStep for RkMersonMethod {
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

/// JVM `IntegrationMethodFactory` (lib/rkmerson).
#[derive(Default)]
pub struct RkMersonMethodFactory;

impl IntegrationMethodFactory for RkMersonMethodFactory {
    fn name(&self) -> &'static str {
        "Runge-Kutta-Merson"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(RkMersonMethod::new()))
    }
}
