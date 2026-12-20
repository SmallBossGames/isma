//! Runge-Kutta 3-1 — port of `lib/rk31` (`Rk31Method.kt`).

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::rk::{self, RkTableau, RkWorkspace};

/// The JVM tableau (lib/rk31 `Rk31Method.kt`): 4-stage 3rd-order method
/// with the embedded error estimate. No stability bound.
pub const TABLEAU: RkTableau<'static> = RkTableau {
    c: &[0.0, 2.0 / 3.0, 1.0, 7.0 / 8.0],
    a: &[
        &[0.0],
        &[2.0 / 3.0, 0.0],
        &[11.0 / 8.0, -3.0 / 8.0, 0.0],
        &[1351.0 / 1024.0, -525.0 / 1024.0, 35.0 / 512.0, 0.0],
    ],
    b: &[17.0 / 84.0, 27.0 / 20.0, 2.0 / 3.0, -128.0 / 105.0],
    b_error: Some(&[-1.0 / 21.0, 3.0 / 5.0, 2.0 / 3.0, -128.0 / 105.0]),
    order: 3,
    stability: None,
};

/// 4-stage 3rd-order Runge-Kutta method — JVM `Rk31Method` (lib/rk31).
#[derive(Default)]
pub struct Rk31Method {
    ws: RkWorkspace,
    pending: PendingEvents,
}

impl Rk31Method {
    /// A fresh method instance (one per simulation run, the factory
    /// contract).
    pub fn new() -> Self {
        Self::default()
    }
}

impl MethodIdentity for Rk31Method {
    fn name(&self) -> &'static str {
        "Runge-Kutta 3-1"
    }

    fn features(&self) -> MethodFeatures {
        rk::method_features(&TABLEAU, rk::has_accuracy_control(&TABLEAU))
    }
}

impl AttemptStep for Rk31Method {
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

/// JVM `IntegrationMethodFactory` (lib/rk31).
#[derive(Default)]
pub struct Rk31MethodFactory;

impl IntegrationMethodFactory for Rk31MethodFactory {
    fn name(&self) -> &'static str {
        "Runge-Kutta 3-1"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(Rk31Method::new()))
    }
}
