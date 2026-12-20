//! Unit tests for the numeric core — the task doc's test scenarios:
//!
//! | Area | File |
//! |---|---|
//! | Tableau coefficients vs published tables + framework consumption | [`tableau`] |
//! | Step control: shrink/retry loop, growth clamps, event truncation | [`step_control`] |
//! | Stability limiting on a stiff linear test | [`stability`] |
//! | Newton convergence (no cap in the JVM shared solver; Radau's cap is Task 04) | [`newton`] |
//! | Jacobi solver on 2x2/3x3 | [`newton`] |
//! | Norms | [`norms`] |
//! | Matrix2D LU/inverse/Kronecker | [`matrix2d`] |
//! | Task 04: the ten method ports — goldens, orders, stiff survival, Newton cap, registry | [`methods`] |
//!
//! The shared `NewtonRaphson` has no iteration cap in the JVM either — the
//! cap + divergence semantics live in Radau 5's inline loop (Task 04); see
//! [`newton`].
//!
//! Index-based loops mirror the JVM's index-based loops (fidelity to the
//! Kotlin sources is the behavioral bar).
#![allow(
    clippy::needless_range_loop,
    reason = "test goldens compare flat/array-of-rows matrices by index, mirroring the JVM sources"
)]

mod matrix2d;
mod methods;
mod newton;
mod norms;
mod stability;
mod step_control;
mod tableau;

use std::cell::Cell;

// Re-exported for the test submodules (`use super::*`): private `use`
// statements are not re-exported through a glob.
pub(crate) use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationParams, MethodFeatures,
    MethodIdentity, PendingEvents, SimulationModel, StepResult,
};

pub(crate) use crate::numerics::{
    radau_error_norm, zero_safety_norm, zero_safety_norm_r, JacobiMatrixSolver, Matrix2D,
    NewtonRaphson,
};
pub(crate) use crate::rk::{self, RkStability, RkTableau, RkWorkspace, Stages};

/// The JVM's `Rk2Method` tableau (lib/rk2): midpoint RK2 with an embedded
/// error estimate and the stability bound |h·λ| ≤ 2. Shared by the
/// step-control, stability, and wiring tests.
pub(crate) const TB_RK2: RkTableau<'static> = RkTableau {
    c: &[0.0, 1.0],
    a: &[&[0.0], &[1.0, 0.0]],
    b: &[0.5, 0.5],
    b_error: Some(&[-0.5, 0.5]),
    order: 2,
    stability: Some(RkStability {
        interval: 2.0,
        lambda_estimate: rk2_lambda_estimate,
    }),
};

/// The JVM's rk2 stability estimate (lib/rk2): max over components of
/// `2|f0 - k2| / |k2 - k1|`, skipping components with `k2 == k1`.
pub(crate) fn rk2_lambda_estimate(stages: Stages<'_>, f0: &[f64], _y: &[f64]) -> f64 {
    let mut max = 0.0;
    for i in 0..f0.len() {
        let k1 = stages.get(0)[i];
        let k2 = stages.get(1)[i];
        if k2 == k1 {
            continue;
        }
        let value = 2.0 * (f0[i] - k2).abs() / (k2 - k1).abs();
        if value > max {
            max = value;
        }
    }
    max
}

/// A test model implementing the [`SimulationModel`] contract:
///
/// - diagonal linear rhs: `f_i = lambda[i] * y[i]`;
/// - optional single event `g(y) = y[0] - event_target`;
/// - counts rhs evaluations; records result points.
pub(crate) struct TestModel {
    lambda: Vec<f64>,
    initial: Vec<f64>,
    event_target: Option<f64>,
    rhs_calls: Cell<usize>,
    points: Vec<(f64, Vec<f64>)>,
}

impl TestModel {
    /// Model with initial state all ones and the given diagonal rhs.
    pub(crate) fn new(lambda: Vec<f64>) -> Self {
        let initial = vec![1.0; lambda.len()];
        Self {
            lambda,
            initial,
            event_target: None,
            rhs_calls: Cell::new(0),
            points: Vec::new(),
        }
    }

    pub(crate) fn with_event(mut self, target: f64) -> Self {
        self.event_target = Some(target);
        self
    }

    pub(crate) fn rhs_calls(&self) -> usize {
        self.rhs_calls.get()
    }

    pub(crate) fn points(&self) -> &[(f64, Vec<f64>)] {
        &self.points
    }
}

impl SimulationModel for TestModel {
    fn initial_y(&self) -> &[f64] {
        &self.initial
    }

    fn evaluate_rhs(&self, y: &[f64], out: &mut [f64]) {
        self.rhs_calls.set(self.rhs_calls.get() + 1);
        for i in 0..out.len() {
            out[i] = self.lambda[i] * y[i];
        }
    }

    fn check_transitions(&mut self, _y: &mut [f64]) -> bool {
        false
    }

    fn event_count(&self) -> usize {
        usize::from(self.event_target.is_some())
    }

    fn event_value(&self, index: usize, y: &[f64]) -> f64 {
        assert_eq!(index, 0, "TestModel has at most one event");
        y[0] - self.event_target.unwrap()
    }

    fn on_result_point(&mut self, t: f64, y: &[f64]) {
        self.points.push((t, y.to_vec()));
    }

    fn is_cancelled(&self) -> bool {
        false
    }
}

/// A minimal [`AttemptStep`] delegating to [`rk::run_step`] — the shape the
/// Task 04 method libraries take. Used by the full-integration wiring test.
pub(crate) struct TestRk {
    ws: RkWorkspace,
    pending: PendingEvents,
}

impl MethodIdentity for TestRk {
    fn name(&self) -> &'static str {
        "Test RK2"
    }

    fn features(&self) -> MethodFeatures {
        rk::method_features(&TB_RK2, rk::has_accuracy_control(&TB_RK2))
    }
}

impl AttemptStep for TestRk {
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
            &TB_RK2,
            &mut self.ws,
            &mut self.pending,
        )
    }

    fn pending_events(&mut self) -> &mut PendingEvents {
        &mut self.pending
    }
}

pub(crate) fn test_rk_method() -> BaseIntegrationMethod<TestRk> {
    BaseIntegrationMethod::new(TestRk {
        ws: RkWorkspace::new(),
        pending: PendingEvents::default(),
    })
}

/// One [`rk::run_step`] against [tb] with a fresh workspace/pending tracker
/// (test-only convenience; production methods own the workspace).
pub(crate) fn single_step(
    model: &mut dyn SimulationModel,
    params: &IntegrationParams,
    t: f64,
    y: &mut [f64],
    h: f64,
    tb: &RkTableau<'_>,
) -> StepResult {
    let mut ws = RkWorkspace::new();
    let mut pending = PendingEvents::default();
    rk::run_step(model, params, t, y, h, tb, &mut ws, &mut pending)
}
