//! Euler — port of `lib/euler` (`EulerMethod.kt`).

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::rk::{self, RkTableau, RkWorkspace};

/// The JVM tableau (lib/euler `EulerMethod.kt`): forward Euler with the
/// embedded error estimate `e = 0.5·h·(f(t+h, y+h·f) − f(t, y))` — the
/// second stage (at `c = 1`) feeds only the error weights (`b = [1, 0]`),
/// so the solution is plain forward Euler. No stability bound.
pub const TABLEAU: RkTableau<'static> = RkTableau {
    c: &[0.0, 1.0],
    a: &[&[0.0], &[1.0, 0.0]],
    b: &[1.0, 0.0],
    b_error: Some(&[-0.5, 0.5]),
    order: 1,
    stability: None,
};

/// Forward Euler method — JVM `EulerMethod` (lib/euler).
#[derive(Default)]
pub struct EulerMethod {
    ws: RkWorkspace,
    pending: PendingEvents,
}

impl EulerMethod {
    /// A fresh method instance (one per simulation run, the factory
    /// contract).
    pub fn new() -> Self {
        Self::default()
    }
}

impl MethodIdentity for EulerMethod {
    fn name(&self) -> &'static str {
        "Euler"
    }

    fn features(&self) -> MethodFeatures {
        // The JVM derives the features from the tableau: the embedded error
        // estimate gives accuracy control, no stability bound, events always.
        rk::method_features(&TABLEAU, rk::has_accuracy_control(&TABLEAU))
    }
}

impl AttemptStep for EulerMethod {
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

/// JVM `IntegrationMethodFactory` (lib/euler).
#[derive(Default)]
pub struct EulerMethodFactory;

impl IntegrationMethodFactory for EulerMethodFactory {
    fn name(&self) -> &'static str {
        "Euler"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(EulerMethod::new()))
    }
}
