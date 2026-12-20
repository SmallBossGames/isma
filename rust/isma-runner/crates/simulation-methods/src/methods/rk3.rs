//! Runge-Kutta 3 — port of `lib/rk3` (`Rk3Method.kt`).

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::rk::{self, RkStability, RkTableau, RkWorkspace, Stages};

/// The JVM tableau (lib/rk3 `Rk3Method.kt`): 3-stage 3rd-order method with
/// the embedded error estimate `[1/6, −2/3, 1/6]` and the stability bound
/// |h·λ| ≤ 2.5.
pub const TABLEAU: RkTableau<'static> = RkTableau {
    c: &[0.0, 0.5, 1.0],
    a: &[&[0.0], &[0.5, 0.0], &[-1.0, 2.0, 0.0]],
    b: &[1.0 / 6.0, 2.0 / 3.0, 1.0 / 6.0],
    b_error: Some(&[1.0 / 6.0, -2.0 / 3.0, 1.0 / 6.0]),
    order: 3,
    stability: Some(RkStability {
        interval: 2.5,
        lambda_estimate,
    }),
};

/// The JVM rk3 stability estimate (lib/rk3): max over components of
/// `0.5·|k1 − 2·k2 + k3| / |k2 − k1|`, skipping components with `k2 == k1`.
/// Unlike the rk2 estimate this one is dimensionally consistent (all terms
/// are step-scaled stages); on `y' = λ·y` it returns ≈ `|h·λ|`.
fn lambda_estimate(stages: Stages<'_>, _f0: &[f64], _y: &[f64]) -> f64 {
    let mut max = 0.0;
    for i in 0..stages.get(0).len() {
        let k1 = stages.get(0)[i];
        let k2 = stages.get(1)[i];
        let k3 = stages.get(2)[i];
        if k2 == k1 {
            continue;
        }
        let value = 0.5 * (k1 - 2.0 * k2 + k3).abs() / (k2 - k1).abs();
        if value > max {
            max = value;
        }
    }
    max
}

/// 3-stage Runge-Kutta method — JVM `Rk3Method` (lib/rk3).
#[derive(Default)]
pub struct Rk3Method {
    ws: RkWorkspace,
    pending: PendingEvents,
}

impl Rk3Method {
    /// A fresh method instance (one per simulation run, the factory
    /// contract).
    pub fn new() -> Self {
        Self::default()
    }
}

impl MethodIdentity for Rk3Method {
    fn name(&self) -> &'static str {
        "Runge-Kutta 3"
    }

    fn features(&self) -> MethodFeatures {
        rk::method_features(&TABLEAU, rk::has_accuracy_control(&TABLEAU))
    }
}

impl AttemptStep for Rk3Method {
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

/// JVM `IntegrationMethodFactory` (lib/rk3).
#[derive(Default)]
pub struct Rk3MethodFactory;

impl IntegrationMethodFactory for Rk3MethodFactory {
    fn name(&self) -> &'static str {
        "Runge-Kutta 3"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(Rk3Method::new()))
    }
}
