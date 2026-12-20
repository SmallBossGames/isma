//! Radau 5 — port of `lib/radau5` (`Radau5Method.kt`).

use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    IntegrationParams, MethodFeatures, MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

use crate::jvm_math;
use crate::numerics::{radau_error_norm, zero_safety_norm_r, JacobiMatrixSolver, Matrix2D};
use crate::rk;

/// JVM `GAMMA` (lib/radau5): the Radau IIA stability-function pole.
const GAMMA: f64 = 3.63783;
/// JVM `UROUND`: the Newton step-norm scale floor and the `faccon` floor.
const UROUND: f64 = 1e-16;
/// JVM `FAC`: the PI-controller safety factor.
const FAC: f64 = 0.9;
/// JVM `ABS_TOLERANCE`: the error-norm absolute scale.
const ABS_TOLERANCE: f64 = 1e-10;
/// JVM `MAX_NEWTON_ITERATIONS`: the inline Newton cap.
const MAX_NEWTON_ITERATIONS: usize = 10;
/// JVM `MAX_RETRIES`: the step-halving cap after Newton divergence.
const MAX_RETRIES: usize = 10;

/// The JVM Radau IIA matrix `A` (lib/radau5): truncated decimal copies of
/// the published 3-stage Radau IIA table — including the last diagonal entry
/// (`0.11111111111` for 1/9), which truncates the order conditions at ~1e-11
/// (the JVM declares the method "order 3"; the controller exponent is 4).
/// Ported verbatim.
const A_MATRIX: [[f64; 3]; 3] = [
    [0.19681547722, -0.06553542585, 0.02377097434],
    [0.39442431473, 0.29207341166, -0.04154875212],
    [0.3764030627, 0.51248582618, 0.11111111111],
];

/// JVM `E1 = GAMMA / 3.0 * (-13.0 - 7.0 * sqrt(6.0))` (computed per step —
/// `sqrt` is not const; the three values are the JVM companion-object vals).
fn e1() -> f64 {
    GAMMA / 3.0 * (-13.0 - 7.0 * 6.0_f64.sqrt())
}

/// JVM `E2 = GAMMA / 3.0 * (-13.0 + 7.0 * sqrt(6.0))`.
fn e2() -> f64 {
    GAMMA / 3.0 * (-13.0 + 7.0 * 6.0_f64.sqrt())
}

/// JVM `E3 = -GAMMA / 3.0`.
const E3: f64 = -GAMMA / 3.0;

/// 3-stage Radau IIA method — JVM `Radau5Method` (lib/radau5).
///
/// Newton iteration on the extended stage system
/// `(I − h·(A ⊗ J)) z = h·(A ⊗ f) − z`, the solution is `y + z3`, the error
/// is the 2-stage/3-stage difference measured with a relative/absolute norm,
/// and the step follows a PI-type controller. Ported from
/// isma-next-math-engine's Radau5Order3Integrator.
///
/// # Failure mode: Newton divergence (Task 07 handoff)
///
/// The JVM throws `IllegalStateException("Radau 5: Newton iteration
/// diverged at t=$t")` when the inline Newton (10-iteration cap, step-norm
/// ratio `theta >= 1.0` divergence signal) exhausts the step-halving retry
/// budget (`MAX_RETRIES = 10`). The frozen [`StepResult`] contract has no
/// error channel, so this port **panics** with the JVM's exact message.
/// Task 07's runner must wrap the integration in `panic::catch_unwind`
/// (with `AssertUnwindSafe`) and report the caught payload as a *failed
/// simulation* — not let it crash the binary. Documented per the task
/// assignment; do not "fix" by adding an error channel (frozen contract).
///
/// Caller-owned buffers: every matrix and vector lives on the instance,
/// sized on the first step (the JVM allocates fresh per `attemptStep`); the
/// steady-state step loop never allocates.
pub struct Radau5Method {
    pending: PendingEvents,
    ws: Option<Workspace>,
    /// PI-controller memory across steps (the JVM instance fields).
    faccon: f64,
    err1_old: f64,
    step_old: f64,
    iterations: usize,
}

/// Per-step buffers, sized once for the simulation's dimension.
struct Workspace {
    n: usize,
    jacobi: JacobiMatrixSolver,
    jacobi_matrix: Matrix2D,
    /// The Radau IIA matrix `A` (3 × 3, constant).
    a_matrix: Matrix2D,
    /// `I − h·(A ⊗ J)` (the Newton system matrix), m × m with m = 3n.
    g_matrix: Matrix2D,
    /// `I − h·GAMMA·J`, n × n.
    w_matrix: Matrix2D,
    /// `inverseLU(wMatrix)` output (n × n) — the JVM's `matrixBuffer`.
    inverse_matrix: Matrix2D,
    /// `A ⊗ I_n` (constant per dimension; hoisted from the JVM's per-call
    /// recompute — behaviorally identical since n is fixed per run).
    a_identity: Matrix2D,
    f_buffer: Vec<f64>,
    vector_buffer1: Vec<f64>,
    z_vector: Vec<f64>,
    ext_buffer1: Vec<f64>,
    ext_buffer2: Vec<f64>,
    y_stage: Vec<f64>,
    y_next: Vec<f64>,
}

impl Workspace {
    fn new(n: usize) -> Self {
        let m = 3 * n;
        let mut a_matrix = Matrix2D::new(3);
        for (i, row) in A_MATRIX.iter().enumerate() {
            for (j, &value) in row.iter().enumerate() {
                a_matrix.set(i, j, value);
            }
        }
        let mut a_identity = Matrix2D::new(m);
        a_matrix.kronecker_multiply(&Matrix2D::create_unit_matrix(n), &mut a_identity);
        Self {
            n,
            jacobi: JacobiMatrixSolver::new(n),
            jacobi_matrix: Matrix2D::new(n),
            a_matrix,
            g_matrix: Matrix2D::new(m),
            w_matrix: Matrix2D::new(n),
            inverse_matrix: Matrix2D::new(n),
            a_identity,
            f_buffer: vec![0.0; n],
            vector_buffer1: vec![0.0; n],
            z_vector: vec![0.0; m],
            ext_buffer1: vec![0.0; m],
            ext_buffer2: vec![0.0; m],
            y_stage: vec![0.0; n],
            y_next: vec![0.0; n],
        }
    }
}

impl Radau5Method {
    /// A fresh method instance (one per simulation run, the factory
    /// contract).
    pub fn new() -> Self {
        Self {
            pending: PendingEvents::default(),
            ws: None,
            faccon: 1.0,
            err1_old: 0.0,
            step_old: 0.0,
            iterations: 0,
        }
    }

    /// The workspace, sized for dimension [n] on first use. Takes the field
    /// reference (not `&mut self`) so the borrow does not cover the method's
    /// other fields (the pending-event tracker, the PI-controller state).
    fn workspace(ws: &mut Option<Workspace>, n: usize) -> &mut Workspace {
        if ws.as_ref().is_none_or(|ws| ws.n != n) {
            *ws = Some(Workspace::new(n));
        }
        ws.as_mut().expect("workspace just created")
    }
}

impl Default for Radau5Method {
    fn default() -> Self {
        Self::new()
    }
}

impl MethodIdentity for Radau5Method {
    fn name(&self) -> &'static str {
        "Radau 5"
    }

    fn features(&self) -> MethodFeatures {
        // The JVM declares the feature set explicitly: accuracy control +
        // events (no stability bound — the method is L-stable).
        MethodFeatures::ACCURACY_CONTROL.union(MethodFeatures::EVENT_DETECTION)
    }
}

impl AttemptStep for Radau5Method {
    fn attempt_step(
        &mut self,
        model: &mut dyn SimulationModel,
        params: &IntegrationParams,
        t: f64,
        y: &mut [f64],
        h: f64,
    ) -> StepResult {
        let n = y.len();
        let m = 3 * n;
        let ws = Self::workspace(&mut self.ws, n);
        let (e1, e2) = (e1(), e2());
        let rel_tol = if params.accuracy_enabled {
            params.accuracy
        } else {
            1.0
        };

        let mut step = h;
        let mut retries = 0;
        let mut new_faccon;
        loop {
            // The JVM's `jacobiSolver.solve(t, y, ...)` — the Rust model is
            // time-independent, so the t-less overload is the exact
            // counterpart.
            ws.jacobi.solve(y, &mut ws.jacobi_matrix, |yn, out| {
                model.evaluate_rhs(yn, out)
            });
            // gMatrix = A ⊗ J, then I − step·gMatrix.
            ws.a_matrix
                .kronecker_multiply(&ws.jacobi_matrix, &mut ws.g_matrix);
            for i in 0..m {
                for j in 0..m {
                    let identity = if i == j { 1.0 } else { 0.0 };
                    ws.g_matrix
                        .set(i, j, identity - step * ws.g_matrix.get(i, j));
                }
            }
            // wMatrix = I − step·GAMMA·J (the y_new correction matrix).
            for i in 0..n {
                for j in 0..n {
                    let identity = if i == j { 1.0 } else { 0.0 };
                    ws.w_matrix
                        .set(i, j, identity - step * GAMMA * ws.jacobi_matrix.get(i, j));
                }
            }
            ws.w_matrix.make_lu();
            ws.g_matrix.make_lu();
            ws.z_vector.fill(0.0);

            // The inline Newton on the extended stage system
            // (I − h·(A ⊗ J)) z = h·(A ⊗ f) − z, with the JVM's divergence
            // signal (step-norm ratio theta ≥ 1) and caps.
            let mut newton_iterations = 0;
            let mut delta_z_norm_old = 0.0;
            new_faccon = jvm_math::max(self.faccon, UROUND).powf(0.8);
            let mut diverged = false;
            loop {
                for i in 0..3 {
                    for j in 0..n {
                        ws.y_stage[j] = y[j] + ws.z_vector[i * n + j];
                    }
                    // The JVM evaluates at (C[i] + t, yStage) with the Radau
                    // IIA abscissae C = [0.15505102572, 0.64494897427, 1.0]
                    // (lib/radau5, truncated decimals); the Rust model is
                    // time-independent — the abscissa is dropped.
                    model.evaluate_rhs(&ws.y_stage, &mut ws.f_buffer);
                    for j in 0..n {
                        ws.ext_buffer1[i * n + j] = step * ws.f_buffer[j];
                    }
                }

                // extBuffer2 = (A ⊗ I)·extBuffer1 − z; then the Newton
                // update z += (I − h·(A ⊗ J))⁻¹ · extBuffer2.
                ws.a_identity.multiply(&ws.ext_buffer1, &mut ws.ext_buffer2);
                for i in 0..m {
                    ws.ext_buffer2[i] -= ws.z_vector[i];
                }
                ws.g_matrix.solve_lu(&ws.ext_buffer2, &mut ws.ext_buffer1);
                for i in 0..m {
                    ws.z_vector[i] += ws.ext_buffer1[i];
                }

                let delta_z_norm = zero_safety_norm_r(&ws.ext_buffer1, &ws.z_vector, UROUND);

                if newton_iterations > 0 {
                    let theta = delta_z_norm / delta_z_norm_old;
                    if theta >= 1.0 {
                        diverged = true;
                        break;
                    }
                    new_faccon = theta / (1.0 - theta);
                }
                newton_iterations += 1;
                if new_faccon * delta_z_norm <= rel_tol * 1e-2 {
                    break;
                }
                if newton_iterations > MAX_NEWTON_ITERATIONS {
                    diverged = true;
                    break;
                }
                delta_z_norm_old = delta_z_norm;
            }

            if diverged {
                step /= 2.0;
                if step > rk::min_step(params) && retries < MAX_RETRIES {
                    retries += 1;
                    continue;
                }
                // The JVM's `IllegalStateException` — see the type-level
                // docs for the Task 07 handoff note.
                panic!("Radau 5: Newton iteration diverged at t={t}");
            }
            break;
        }

        // y_new correction: (I − h·GAMMA·J)⁻¹ applied to the combined stage
        // derivative, then the 2-stage/3-stage error difference.
        ws.w_matrix.inverse_lu(&mut ws.inverse_matrix);
        model.evaluate_rhs(y, &mut ws.f_buffer);
        for i in 0..n {
            ws.f_buffer[i] = GAMMA * step * ws.f_buffer[i]
                + e1 * ws.z_vector[i]
                + e2 * ws.z_vector[n + i]
                + E3 * ws.z_vector[2 * n + i];
        }
        ws.inverse_matrix
            .multiply(&ws.f_buffer, &mut ws.vector_buffer1);
        for i in 0..n {
            ws.vector_buffer1[i] += y[i];
        }
        model.evaluate_rhs(&ws.vector_buffer1, &mut ws.f_buffer);
        for i in 0..n {
            ws.f_buffer[i] = GAMMA * step * ws.f_buffer[i]
                + e1 * ws.z_vector[i]
                + e2 * ws.z_vector[n + i]
                + E3 * ws.z_vector[2 * n + i];
        }
        ws.inverse_matrix
            .multiply(&ws.f_buffer, &mut ws.vector_buffer1);

        // y_new = y + z3 (D = (0, 0, 1) selects the third stage block).
        // Note: the source integrator computes this with `yNext[i % n] +=
        // D[i % 3] * z[i]`, which is only correct for n = 1; the block form
        // below is the intended Radau IIA update (the JVM comment, kept).
        for i in 0..n {
            ws.y_next[i] = y[i] + ws.z_vector[2 * n + i];
        }

        let err1 = radau_error_norm(y, &ws.y_next, &ws.vector_buffer1, rel_tol, ABS_TOLERANCE);
        let h_new1 = FAC * step / err1.powf(1.0 / 4.0);
        let h_new2 = if self.iterations > 0 {
            FAC * step
                * (1.0 / err1).powf(1.0 / 4.0)
                * (step / self.step_old)
                * (self.err1_old / err1).powf(1.0 / 4.0)
        } else {
            h_new1
        };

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
        self.step_old = step;
        self.err1_old = err1;
        self.faccon = new_faccon;
        self.iterations += 1;

        let next_step = if params.accuracy_enabled {
            jvm_math::min(h_new1, h_new2)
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

/// JVM `IntegrationMethodFactory` (lib/radau5).
#[derive(Default)]
pub struct Radau5MethodFactory;

impl IntegrationMethodFactory for Radau5MethodFactory {
    fn name(&self) -> &'static str {
        "Radau 5"
    }

    fn create(&self) -> Box<dyn IntegrationMethod> {
        Box::new(BaseIntegrationMethod::new(Radau5Method::new()))
    }
}
