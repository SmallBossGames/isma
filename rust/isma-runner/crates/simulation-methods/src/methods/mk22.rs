//! MK 2-2 — port of `lib/mk22` (`Mk22Method.kt`).

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::jvm_math;
use crate::numerics::{zero_safety_norm, JacobiMatrixSolver, Matrix2D};
use crate::rk;

/// JVM `A` / `P1` / `BETA` (lib/mk22): `0.29289321881`.
const A: f64 = 0.29289321881;
/// JVM `P2 = 0.5 / A`.
const P2: f64 = 0.5 / A;
/// JVM `ALPHA = -2.0 * A`.
const ALPHA: f64 = -2.0 * A;
/// JVM `MAX_RETRIES`.
const MAX_RETRIES: usize = 10;

/// Two-stage implicit Runge-Kutta method (MK 2-2) — JVM `Mk22Method`
/// (lib/mk22).
///
/// The stages solve `k = (I − a·h·J)⁻¹·h·f` with a finite-difference
/// Jacobian, the solution is `y + P1·k1 + P2·k2`, and the step is controlled
/// by the embedded error estimates e1/e2. Ported from isma-next-math-engine's
/// MK22Integrator with Jacobian freezing disabled (the Jacobian is
/// recomputed on every step — the JVM's `needJacobi` flag is per-`attemptStep`
/// and reset every call, so each step's first retry iteration recomputes it).
///
/// Caller-owned buffers: the Jacobi solver, the three matrices and the
/// vectors live on the instance, sized on the first step (the JVM allocates
/// fresh per `attemptStep`); the steady-state step loop never allocates.
pub struct Mk22Method {
    pending: PendingEvents,
    ws: Option<Workspace>,
}

/// Per-step buffers, sized once for the simulation's dimension.
struct Workspace {
    n: usize,
    jacobi: JacobiMatrixSolver,
    jacobi_matrix: Matrix2D,
    d_matrix: Matrix2D,
    /// `inverseLU(dMatrix)` output — the JVM's `matrixBuffer`.
    inverse_matrix: Matrix2D,
    k1: Vec<f64>,
    k2: Vec<f64>,
    f_buffer: Vec<f64>,
    y_stage: Vec<f64>,
    vector_buffer1: Vec<f64>,
    vector_buffer2: Vec<f64>,
    y_next: Vec<f64>,
}

impl Workspace {
    fn new(n: usize) -> Self {
        Self {
            n,
            jacobi: JacobiMatrixSolver::new(n),
            jacobi_matrix: Matrix2D::new(n),
            d_matrix: Matrix2D::new(n),
            inverse_matrix: Matrix2D::new(n),
            k1: vec![0.0; n],
            k2: vec![0.0; n],
            f_buffer: vec![0.0; n],
            y_stage: vec![0.0; n],
            vector_buffer1: vec![0.0; n],
            vector_buffer2: vec![0.0; n],
            y_next: vec![0.0; n],
        }
    }
}

impl Mk22Method {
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

impl Default for Mk22Method {
    fn default() -> Self {
        Self::new()
    }
}

impl MethodIdentity for Mk22Method {
    fn name(&self) -> &'static str {
        "MK 2-2"
    }

    fn features(&self) -> MethodFeatures {
        // The JVM declares the feature set explicitly: accuracy control +
        // events (no stability bound — the method is A-stable).
        MethodFeatures::ACCURACY_CONTROL.union(MethodFeatures::EVENT_DETECTION)
    }
}

impl AttemptStep for Mk22Method {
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
        // The JVM's `accuracy(params)`: the target accuracy when control is
        // on, 1.0 otherwise (the e1/e2 estimates are computed either way;
        // only the retry is gated on the flag).
        let accuracy = if params.accuracy_enabled {
            params.accuracy
        } else {
            1.0
        };

        let mut step = h;
        let mut need_jacobi = true;
        let mut q1;
        let mut q2;
        let mut retries = 0;
        loop {
            if need_jacobi {
                ws.jacobi.solve(y, &mut ws.jacobi_matrix, |yn, out| {
                    model.evaluate_rhs(yn, out)
                });
                need_jacobi = false;
            }
            // D = I − A·step·J, factored once per retry iteration and
            // reused for both stage solves (the JVM reuses the LU).
            for i in 0..n {
                for j in 0..n {
                    ws.d_matrix.set(
                        i,
                        j,
                        if i == j { 1.0 } else { 0.0 } - A * step * ws.jacobi_matrix.get(i, j),
                    );
                }
            }
            ws.d_matrix.make_lu();

            model.evaluate_rhs(y, &mut ws.f_buffer);
            for v in ws.f_buffer.iter_mut() {
                *v *= step;
            }
            ws.d_matrix.solve_lu(&ws.f_buffer, &mut ws.k1);

            for i in 0..n {
                ws.y_stage[i] = y[i] + A * ws.k1[i];
            }
            model.evaluate_rhs(&ws.y_stage, &mut ws.f_buffer);
            for i in 0..n {
                ws.f_buffer[i] = step * ws.f_buffer[i] + ALPHA * ws.k1[i];
            }
            ws.d_matrix.solve_lu(&ws.f_buffer, &mut ws.k2);

            for i in 0..n {
                ws.vector_buffer1[i] = ws.k2[i] + (2.0 * A - 1.0) * ws.k1[i];
            }
            let e1 = zero_safety_norm(&ws.vector_buffer1, y);
            q1 = (accuracy / e1).sqrt();

            if q1 < 1.0 {
                ws.d_matrix.inverse_lu(&mut ws.inverse_matrix);
                ws.inverse_matrix
                    .multiply(&ws.vector_buffer1, &mut ws.vector_buffer2);
                let e2 = zero_safety_norm(&ws.vector_buffer2, y);
                q2 = (accuracy / e2).sqrt();
            } else {
                q2 = q1;
            }

            if q2 < 1.0
                && params.accuracy_enabled
                && retries < MAX_RETRIES
                && step > rk::min_step(params)
            {
                step *= q2;
                retries += 1;
                continue;
            }
            break;
        }

        for i in 0..n {
            ws.y_next[i] = y[i] + A * ws.k1[i] + P2 * ws.k2[i];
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
            jvm_math::min(q1, q2) * step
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

/// JVM `IntegrationMethodFactory` (lib/mk22).
#[derive(Default)]
pub struct Mk22MethodFactory;

impl IntegrationMethodFactory for Mk22MethodFactory {
    fn name(&self) -> &'static str {
        "MK 2-2"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(Mk22Method::new()))
    }
}
