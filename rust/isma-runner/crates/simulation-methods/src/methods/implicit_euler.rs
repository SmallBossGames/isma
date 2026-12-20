//! Implicit Euler — port of `lib/implicit-euler`
//! (`ImplicitEulerMethod.kt`).

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::numerics::{zero_safety_norm, NewtonRaphson};
use crate::rk;

/// JVM `MAX_RETRIES`.
const MAX_RETRIES: usize = 10;
/// JVM `DEFAULT_NEWTON_TOLERANCE` (accuracy control off).
const DEFAULT_NEWTON_TOLERANCE: f64 = 1e-10;

/// Backward (implicit) Euler method — JVM `ImplicitEulerMethod`
/// (lib/implicit-euler).
///
/// Each step solves `y(t+h) − h·f(t, y(t+h)) = y(t)` with Newton-Raphson
/// and a finite-difference Jacobian. Step-size control uses the estimate
/// `e = 0.5·h·‖f(y_new) − f(y)‖`. Ported from isma-next-math-engine's
/// ImplicitEulerIntegrator.
///
/// Caller-owned buffers: the Newton solver and the step buffers live on the
/// instance and are sized on the first step (the JVM allocates fresh arrays
/// per `attemptStep`); the steady-state step loop never allocates.
pub struct ImplicitEulerMethod {
    pending: PendingEvents,
    ws: Option<Workspace>,
}

/// Per-step buffers, sized once for the simulation's dimension.
struct Workspace {
    n: usize,
    newton: NewtonRaphson,
    f0: Vec<f64>,
    y_next: Vec<f64>,
    f_next: Vec<f64>,
    residual: Vec<f64>,
}

impl Workspace {
    fn new(n: usize) -> Self {
        Self {
            n,
            newton: NewtonRaphson::new(n),
            f0: vec![0.0; n],
            y_next: vec![0.0; n],
            f_next: vec![0.0; n],
            residual: vec![0.0; n],
        }
    }
}

impl ImplicitEulerMethod {
    /// A fresh method instance (one per simulation run, the factory
    /// contract).
    pub fn new() -> Self {
        Self {
            pending: PendingEvents::default(),
            ws: None,
        }
    }

    /// The workspace, sized for dimension [n] on first use. Takes the field
    /// reference (not `&mut self`) so the borrow does not cover the method's
    /// other fields (the pending-event tracker).
    fn workspace(ws: &mut Option<Workspace>, n: usize) -> &mut Workspace {
        if ws.as_ref().is_none_or(|ws| ws.n != n) {
            *ws = Some(Workspace::new(n));
        }
        ws.as_mut().expect("workspace just created")
    }
}

impl Default for ImplicitEulerMethod {
    fn default() -> Self {
        Self::new()
    }
}

impl MethodIdentity for ImplicitEulerMethod {
    fn name(&self) -> &'static str {
        "Implicit Euler"
    }

    fn features(&self) -> MethodFeatures {
        // The JVM declares the feature set explicitly: accuracy control +
        // events (no stability bound — the method is A-stable).
        MethodFeatures::ACCURACY_CONTROL.union(MethodFeatures::EVENT_DETECTION)
    }
}

impl AttemptStep for ImplicitEulerMethod {
    fn attempt_step(
        &mut self,
        model: &mut dyn SimulationModel,
        params: &IntegrationParams,
        t: f64,
        y: &mut [f64],
        h: f64,
    ) -> StepResult {
        let n = y.len();
        let ws = Self::workspace(&mut self.ws, n);
        model.evaluate_rhs(y, &mut ws.f0);

        let newton_tolerance = if params.accuracy_enabled {
            params.accuracy
        } else {
            DEFAULT_NEWTON_TOLERANCE
        };

        let mut step = h;
        let mut err_norm;
        let mut retries = 0;
        loop {
            // Residual F(y_n) = y + step·f(y_n) − y_n; Newton from the
            // previous state (the JVM's `newton.solve(y, yNext, ...)`).
            ws.newton
                .solve(y, &mut ws.y_next, newton_tolerance, |yn, out| {
                    model.evaluate_rhs(yn, &mut ws.f_next);
                    for i in 0..out.len() {
                        out[i] = y[i] + step * ws.f_next[i] - yn[i];
                    }
                });
            model.evaluate_rhs(&ws.y_next, &mut ws.f_next);
            for i in 0..n {
                ws.residual[i] = ws.f_next[i] - ws.f0[i];
            }
            err_norm = 0.5 * step * zero_safety_norm(&ws.residual, y);
            if params.accuracy_enabled
                && err_norm > params.accuracy
                && retries < MAX_RETRIES
                && step > rk::min_step(params)
            {
                step = (params.accuracy / err_norm).sqrt() * step / 1.1;
                retries += 1;
                continue;
            }
            break;
        }

        // `self.pending.find_crossing` directly (not the provided
        // `find_event_crossing`): the y_next borrow must stay disjoint from
        // the `&mut self` the provided method would take. Same behaviour.
        let crossing = if model.event_count() > 0 {
            self.pending
                .find_crossing(model, t, y, step, &ws.y_next, params.event_step_low_bound)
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

        y.copy_from_slice(&ws.y_next);
        let next_step = if params.accuracy_enabled {
            (params.accuracy / err_norm).sqrt() * step / 1.1
        } else {
            step
        };
        StepResult {
            advance: step,
            next_step,
        }
    }

    fn pending_events(&mut self) -> &mut PendingEvents {
        &mut self.pending
    }
}

/// JVM `IntegrationMethodFactory` (lib/implicit-euler).
#[derive(Default)]
pub struct ImplicitEulerMethodFactory;

impl IntegrationMethodFactory for ImplicitEulerMethodFactory {
    fn name(&self) -> &'static str {
        "Implicit Euler"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(ImplicitEulerMethod::new()))
    }
}
