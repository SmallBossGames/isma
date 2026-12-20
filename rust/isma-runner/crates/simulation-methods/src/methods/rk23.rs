//! Runge-Kutta 2-3 — port of `lib/rk23` (`Rk23Method.kt`).
//!
//! The JVM method overrides `RkMethod.runStep` with its own step control:
//! the step is accepted when both the stage-based estimate (`q1`) and the
//! endpoint-difference estimate (`q2`) are under the target accuracy;
//! otherwise the step is shrunk by the factor and retried. This module
//! composes [`crate::rk::compute_stages`] with that control exactly as the
//! JVM does.

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::jvm_math;
use crate::numerics::zero_safety_norm;
use crate::rk::{self, RkStability, RkTableau, RkWorkspace, Stages};

/// The JVM tableau (lib/rk23 `Rk23Method.kt`): 4 stages, `bError = null`
/// (the error control is the custom q1/q2 pair, not an embedded estimate),
/// declared `order = 3`, stability bound |h·λ| ≤ 2.
///
/// # Declared vs measured order
///
/// The tableau declares `order = 3` (and the JVM doc comment calls the
/// method 3rd-order), but the solution weights satisfy `Σ b·A·c = 1/16`,
/// not the 3rd-order condition `1/6` — the effective method is 2nd order
/// (the stability test `tests/methods/explicit.rs` measures it). The JVM
/// behaviour is the fidelity bar — the tableau is ported as-is.
pub const TABLEAU: RkTableau<'static> = RkTableau {
    c: &[0.0, 1.0 / 3.0, 7.0 / 9.0, 1.0],
    a: &[
        &[0.0],
        &[1.0 / 3.0, 0.0],
        &[7.0 / 18.0, 7.0 / 18.0, 0.0],
        &[1.0 / 7.0, 3.0 / 8.0, 27.0 / 56.0, 0.0],
    ],
    b: &[1.0 / 7.0, 3.0 / 8.0, 27.0 / 56.0, 0.0],
    b_error: None,
    order: 3,
    stability: Some(RkStability {
        interval: 2.0,
        lambda_estimate,
    }),
};

/// The JVM rk23 stability estimate (lib/rk23): max over components of
/// `|(k3 − k2 + ε) / (k2 − k1 + ε)|` with `ε = 1e-7` (stage indices 0..2).
const EPS: f64 = 1e-7;

fn lambda_estimate(stages: Stages<'_>, _f0: &[f64], _y: &[f64]) -> f64 {
    let mut max = 0.0;
    for i in 0..stages.get(0).len() {
        let value = ((stages.get(2)[i] - stages.get(1)[i] + EPS)
            / (stages.get(1)[i] - stages.get(0)[i] + EPS))
            .abs();
        if value > max {
            max = value;
        }
    }
    max
}

/// `6 · |α2| / |1 − 6 · g|` with α2 = 1/3, g = 1/16 (lib/rk23 `Q1_COEF`).
const Q1_COEF: f64 = 3.2;
/// `6 / |1 − 6 · g|` (lib/rk23 `Q2_COEF`).
const Q2_COEF: f64 = 9.6;
/// JVM `MAX_RETRIES`.
const MAX_RETRIES: usize = 10;

/// 3rd-order Runge-Kutta method with custom step control — JVM
/// `Rk23Method` (lib/rk23).
#[derive(Default)]
pub struct Rk23Method {
    ws: RkWorkspace,
    pending: PendingEvents,
}

impl Rk23Method {
    /// A fresh method instance (one per simulation run, the factory
    /// contract).
    pub fn new() -> Self {
        Self::default()
    }
}

impl MethodIdentity for Rk23Method {
    fn name(&self) -> &'static str {
        "Runge-Kutta 2-3"
    }

    fn features(&self) -> MethodFeatures {
        // The JVM overrides `hasAccuracyControl = true` (the custom q1/q2
        // control replaces the embedded estimate: `bError = null`).
        rk::method_features(&TABLEAU, true)
    }
}

impl AttemptStep for Rk23Method {
    fn attempt_step(
        &mut self,
        model: &mut dyn SimulationModel,
        params: &IntegrationParams,
        t: f64,
        y: &mut [f64],
        h: f64,
    ) -> StepResult {
        let n = y.len();
        self.ws.ensure(n, TABLEAU.c.len());
        model.evaluate_rhs(y, &mut self.ws.f0);

        let mut step = h;
        let mut q1 = 1.0;
        let mut q2 = 1.0;
        let mut retries = 0;
        loop {
            rk::compute_stages(model, y, step, &TABLEAU, &mut self.ws);

            if params.accuracy_enabled {
                // Field borrows: the flat stage buffer (stage s at
                // [s·n, (s+1)·n)), f0, and the scratch `y_stage` reused as
                // the JVM's `vectorBuffer` — all disjoint, no allocation.
                let stages = &self.ws.stages;
                let f0 = &self.ws.f0;
                for i in 0..n {
                    self.ws.y_stage[i] = stages[n + i] - stages[i];
                }
                q1 = (Q1_COEF * params.accuracy / zero_safety_norm(&self.ws.y_stage, y))
                    .powf(1.0 / 3.0);
                if q1 < 1.0 && can_shrink(params, step, retries) {
                    step = q1 * step / 1.1;
                    retries += 1;
                    continue;
                }

                // Stage 4 sits at c = 1: f(t + step, yNext) = stages[3] / step.
                for i in 0..n {
                    self.ws.y_stage[i] = stages[3 * n + i] / step - f0[i];
                }
                q2 = (Q2_COEF / (step * zero_safety_norm(&self.ws.y_stage, y))).powf(1.0 / 3.0);
                if q2 < 1.0 && can_shrink(params, step, retries) {
                    step = q2 * step / 1.1;
                    retries += 1;
                    continue;
                }
            }
            break;
        }

        // Third-order update from stages 0..2 (stage 4 sits at c = 1 and
        // feeds only the q2 error estimate; b[3] = 0). Computed
        // unconditionally after the retry loop: both the event crossing
        // below and the state copy need it, and in fixed-step mode the
        // accuracy branch is skipped entirely — leaving yNext zero there
        // produced all-zero states (e2e defect, 2026-12; JVM comment kept).
        let stages = &self.ws.stages;
        for i in 0..n {
            let mut v = y[i];
            for s in 0..3 {
                v += TABLEAU.b[s] * stages[s * n + i];
            }
            self.ws.y_next[i] = v;
        }

        // `self.pending.find_crossing` directly (not the provided
        // `find_event_crossing`): the y_next borrow must stay disjoint from
        // the `&mut self` the provided method would take. Same behaviour —
        // the provided method delegates to exactly this call.
        let crossing = if model.event_count() > 0 {
            self.pending.find_crossing(
                model,
                t,
                y,
                step,
                &self.ws.y_next,
                params.event_step_low_bound,
            )
        } else {
            None
        };
        if let Some(crossing) = crossing {
            y.copy_from_slice(&crossing.y);
            return StepResult {
                advance: crossing.time - t,
                next_step: step,
            };
        }

        y.copy_from_slice(&self.ws.y_next);
        let mut next_step = step;
        if params.accuracy_enabled {
            next_step = jvm_math::max(step, jvm_math::min(q1, q2) * step);
        }
        if params.stability_enabled && let Some(stability) = &TABLEAU.stability {
            let lambda = (stability.lambda_estimate)(self.ws.stages(), &self.ws.f0, y);
            if lambda > 0.0 {
                next_step = jvm_math::min(next_step, stability.interval * step / lambda);
            }
        }
        StepResult {
            advance: step,
            next_step,
        }
    }

    fn pending_events(&mut self) -> &mut PendingEvents {
        &mut self.pending
    }
}

/// JVM `canShrink`: below the retry cap and above `minStep`.
fn can_shrink(params: &IntegrationParams, step: f64, retries: usize) -> bool {
    retries < MAX_RETRIES && step > rk::min_step(params)
}

/// JVM `IntegrationMethodFactory` (lib/rk23).
#[derive(Default)]
pub struct Rk23MethodFactory;

impl IntegrationMethodFactory for Rk23MethodFactory {
    fn name(&self) -> &'static str {
        "Runge-Kutta 2-3"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(Rk23Method::new()))
    }
}
