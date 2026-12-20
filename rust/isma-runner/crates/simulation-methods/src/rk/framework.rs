//! Explicit RK step framework — port of `RkMethod.kt`
//! (isma-solver/lib-rk).
//!
//! The JVM's `RkMethod` is an abstract base class supplying the standard
//! step — stage evaluation, embedded error estimation with step retry
//! (accuracy control), stability-bound limiting of the next step, and event
//! detection — exposed to subclasses through template methods. Rust has no
//! inheritance: the step is a free function ([`run_step`]) here, and the
//! method libraries (Task 04) call it directly, or compose [`compute_stages`]
//! / [`error_norm`] for non-standard step control the way the JVM's
//! `Rk23Method` overrides `runStep`.
//!
//! Caller-owned buffers: [`RkWorkspace`] lives on the method instance and is
//! reused across steps — the step loop never allocates (the JVM allocates
//! fresh arrays per `attemptStep` call).
//!
//! [`SimulationModel::evaluate_rhs`](simulation_api::SimulationModel::evaluate_rhs)
//! is time-independent in the Rust contract (the JVM implementations ignore
//! `t` too), so the stage abscissa `t + c[s] * h` is not threaded to the
//! model — only the stage state is, exactly like the JVM's effective
//! behaviour.

use simulation_api::{
    IntegrationParams, MethodFeatures, PendingEvents, SimulationModel, StepResult,
};

use super::tableau::RkTableau;
use super::workspace::{RkWorkspace, Stages};
use crate::jvm_math;

/// Maximum accuracy retries before the step is accepted regardless of error
/// (JVM `MAX_ACCURACY_RETRIES`).
const MAX_ACCURACY_RETRIES: usize = 10;
/// Lower bound of the step-growth factor (JVM `MIN_STEP_FACTOR`).
const MIN_STEP_FACTOR: f64 = 0.2;
/// Upper bound of the step-growth factor (JVM `MAX_STEP_FACTOR`).
const MAX_STEP_FACTOR: f64 = 5.0;
/// Zero-safety scale of the error norm (JVM `R`).
const R: f64 = 1.0;

/// Below this step (relative to the initial one) accuracy retries stop —
/// mirrors `AttemptStep::min_step` / the JVM's `BaseIntegrationMethod.minStep`.
/// A free function because [`run_step`] is not a method.
pub fn min_step(params: &IntegrationParams) -> f64 {
    params.initial_step * 1e-6
}

/// Whether the method performs accuracy control — default: it has an embedded
/// error estimate (the JVM's open `hasAccuracyControl` property). Methods
/// whose error estimate is not the embedded pair (the JVM's `Rk23Method`)
/// override the JVM property; Task 04 passes the override here.
pub const fn has_accuracy_control(tableau: &RkTableau<'_>) -> bool {
    tableau.b_error.is_some()
}

/// The feature set the JVM `RkMethod` derives from the tableau: accuracy
/// control (when [`has_accuracy_control`]), stability control (when a
/// stability bound exists), and event detection (always).
pub const fn method_features(
    tableau: &RkTableau<'_>,
    has_accuracy_control: bool,
) -> MethodFeatures {
    let mut features = MethodFeatures::empty();
    if has_accuracy_control {
        features = features.union(MethodFeatures::ACCURACY_CONTROL);
    }
    if tableau.stability.is_some() {
        features = features.union(MethodFeatures::STABILITY_CONTROL);
    }
    features.union(MethodFeatures::EVENT_DETECTION)
}

/// Performs one step from (t, y) with size at most [h] — port of
/// `RkMethod.runStep`. Updates [y] in place and returns the advance and the
/// next step size.
///
/// [tableau] is the method's tableau, [ws] the per-step buffers (sized here —
/// callers need not pre-size), and [pending] the method's pending-event
/// tracker (the JVM inherits this from `BaseIntegrationMethod`).
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors the JVM runStep parameter list (model, params, t, y, h) plus the structural additions (tableau, workspace, pending-events tracker); bundling them into a context type would obscure the port"
)]
pub fn run_step(
    model: &mut dyn SimulationModel,
    params: &IntegrationParams,
    t: f64,
    y: &mut [f64],
    h: f64,
    tableau: &RkTableau<'_>,
    ws: &mut RkWorkspace,
    pending: &mut PendingEvents,
) -> StepResult {
    let n = y.len();
    ws.ensure(n, tableau.c.len());

    model.evaluate_rhs(y, &mut ws.f0);

    let mut step = h;
    let mut err_norm = 0.0;
    let mut retries = 0;
    loop {
        compute_stages(model, y, step, tableau, ws);
        // yNext[i] = y[i] + sum_s b[s] * stages[s][i]
        let b = tableau.b;
        for i in 0..n {
            let mut v = y[i];
            for s in 0..b.len() {
                v += b[s] * ws.stages[s * n + i];
            }
            ws.y_next[i] = v;
        }
        // The JVM resets `errNorm = 0.0` at the top of each iteration; that
        // store is dead (the accuracy condition is loop-invariant and the
        // value is only read after the loop under the same condition), so it
        // is omitted here.
        if params.accuracy_enabled && let Some(b_error) = tableau.b_error {
            err_norm = error_norm(y, b_error, ws.stages());
            if err_norm > params.accuracy
                && retries < MAX_ACCURACY_RETRIES
                && step > min_step(params)
            {
                step *= 0.9 * (params.accuracy / err_norm).powf(1.0 / tableau.order as f64);
                retries += 1;
                continue;
            }
        }
        break;
    }

    let crossing = if model.event_count() > 0 {
        pending.find_crossing(model, t, y, step, &ws.y_next, params.event_step_low_bound)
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

    let mut next_step = step;
    if params.accuracy_enabled && tableau.b_error.is_some() {
        let q = 0.9 * (params.accuracy / err_norm).powf(1.0 / tableau.order as f64);
        // Kotlin `coerceIn`; `f64::clamp` matches it (a NaN factor passes
        // through, unlike a NaN-mapping max/min chain).
        next_step = step * q.clamp(MIN_STEP_FACTOR, MAX_STEP_FACTOR);
    }
    if params.stability_enabled && let Some(stability) = &tableau.stability {
        let lambda = (stability.lambda_estimate)(ws.stages(), ws.f0(), y);
        if lambda > 0.0 {
            next_step = jvm_math::min(next_step, stability.interval * step / lambda);
        }
    }

    y.copy_from_slice(&ws.y_next);
    StepResult {
        advance: step,
        next_step,
    }
}

/// Evaluates all stages for the step [step]: `stages[s] = step * f_s` — port
/// of `RkMethod.computeStages`. The first stage at `c = 0` reuses f0 (no
/// extra rhs evaluation), as in the JVM.
///
/// Deviation: the JVM threads the stage abscissa `t + c[s] * step` into
/// `evaluateRhs`; the Rust [`SimulationModel`] contract is time-independent
/// (the JVM implementations ignore `t` too), so only the stage state is
/// passed — the `t` parameter has no counterpart here.
///
/// The workspace is sized here (a no-op once sized); custom step control
/// composing this function gets that for free.
pub fn compute_stages(
    model: &mut dyn SimulationModel,
    y: &[f64],
    step: f64,
    tableau: &RkTableau<'_>,
    ws: &mut RkWorkspace,
) {
    let n = y.len();
    ws.ensure(n, tableau.c.len());
    for s in 0..tableau.c.len() {
        // yStage = y + sum_{j<s} a[s][j] * stages[j]
        ws.y_stage.copy_from_slice(y);
        for j in 0..s {
            let a = tableau.a[s][j];
            if a != 0.0 {
                for i in 0..n {
                    ws.y_stage[i] += a * ws.stages[j * n + i];
                }
            }
        }
        // The first stage at c = 0 reuses f0.
        if s == 0 && tableau.c[0] == 0.0 {
            for i in 0..n {
                ws.stages[i] = step * ws.f0[i];
            }
        } else {
            model.evaluate_rhs(&ws.y_stage, &mut ws.stage_f);
            for i in 0..n {
                ws.stages[s * n + i] = step * ws.stage_f[i];
            }
        }
    }
}

/// The local error norm: max over components of
/// `|sum(bError[s] * stages[s][i])| / (|y[i]| + R)` — port of
/// `RkMethod.errorNorm`. The stages already carry the step factor, so the
/// sum is `h * sum(bError * f)` as in the JVM doc comment.
pub fn error_norm(y: &[f64], b_error: &[f64], stages: Stages<'_>) -> f64 {
    let mut norm = 0.0;
    for (i, y_i) in y.iter().enumerate() {
        let mut e = 0.0;
        for (s, b_error_s) in b_error.iter().enumerate() {
            e += b_error_s * stages.get(s)[i];
        }
        let value = e.abs() / (y_i.abs() + R);
        if value > norm {
            norm = value;
        }
    }
    norm
}
