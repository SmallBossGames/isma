//! Runge-Kutta 2 — port of `lib/rk2` (`Rk2Method.kt`).

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::rk::{self, RkStability, RkTableau, RkWorkspace, Stages};

/// The JVM tableau (lib/rk2 `Rk2Method.kt`): the midpoint/Heun 2-stage
/// method with the embedded error estimate `[-0.5, 0.5]` and the stability
/// bound |h·λ| ≤ 2.
pub const TABLEAU: RkTableau<'static> = RkTableau {
    c: &[0.0, 1.0],
    a: &[&[0.0], &[1.0, 0.0]],
    b: &[0.5, 0.5],
    b_error: Some(&[-0.5, 0.5]),
    order: 2,
    stability: Some(RkStability {
        interval: 2.0,
        lambda_estimate,
    }),
};

/// The JVM rk2 stability estimate (lib/rk2): max over components of
/// `2·|f0 − k2| / |k2 − k1|`, skipping components with `k2 == k1`.
///
/// # Known quirk (ported as-is)
///
/// The estimate is dimensionally inconsistent: `f0` is the *unscaled*
/// derivative while `k1`/`k2` are step-scaled stages (`h·f`), so the ratio
/// mixes `O(1)` with `O(h)` quantities. On `y' = λ·y` it returns ≈ `2/h²`
/// instead of `|λ|`, and the bound `interval·step/lambda` then collapses the
/// step to ≈ `h³` (pinned end-to-end in Task 03's `tests/stability.rs`).
/// The JVM behaviour is the fidelity bar — do not "fix" it.
fn lambda_estimate(stages: Stages<'_>, f0: &[f64], _y: &[f64]) -> f64 {
    let mut max = 0.0;
    for (i, &f_i) in f0.iter().enumerate() {
        let k1 = stages.get(0)[i];
        let k2 = stages.get(1)[i];
        if k2 == k1 {
            continue;
        }
        let value = 2.0 * (f_i - k2).abs() / (k2 - k1).abs();
        if value > max {
            max = value;
        }
    }
    max
}

/// Explicit midpoint Runge-Kutta method (2 stages) — JVM `Rk2Method`
/// (lib/rk2).
#[derive(Default)]
pub struct Rk2Method {
    ws: RkWorkspace,
    pending: PendingEvents,
}

impl Rk2Method {
    /// A fresh method instance (one per simulation run, the factory
    /// contract).
    pub fn new() -> Self {
        Self::default()
    }
}

impl MethodIdentity for Rk2Method {
    fn name(&self) -> &'static str {
        "Runge-Kutta 2"
    }

    fn features(&self) -> MethodFeatures {
        rk::method_features(&TABLEAU, rk::has_accuracy_control(&TABLEAU))
    }
}

impl AttemptStep for Rk2Method {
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

/// JVM `IntegrationMethodFactory` (lib/rk2).
#[derive(Default)]
pub struct Rk2MethodFactory;

impl IntegrationMethodFactory for Rk2MethodFactory {
    fn name(&self) -> &'static str {
        "Runge-Kutta 2"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(Rk2Method::new()))
    }
}
