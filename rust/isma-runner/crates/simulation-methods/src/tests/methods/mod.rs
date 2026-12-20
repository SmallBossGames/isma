//! Task 04 method tests — the ten ports exercised end to end:
//!
//! | File | Coverage |
//! |---|---|
//! | [`explicit`] | the seven explicit-family ports: one-step amplification goldens (transcribed from the Kotlin tableaus), measured convergence orders (quirks pinned), rk23 event truncation |
//! | [`implicit`] | Implicit Euler + MK 2-2: goldens, orders, stiff survival, event truncation |
//! | [`radau5`] | Radau 5: golden, order, stiff survival (fixed + adaptive), event truncation, Newton-cap exhaustion |
//! | [`registry`] | the static registry: the ten names in the JVM `--list-methods` order, every factory produces a working method, feature sets match the JVM declarations |
//!
//! The one-step goldens were transcribed independently from the Kotlin
//! tableau constants (Task 04 report); the convergence-order bands pin the
//! measured behaviour — including the documented quirks (Merson measures
//! order 2, rk23 measures order 2 despite the declared 3, Radau 5 measures
//! ~5 at h = 0.2/0.1 despite the "order 3" source comment).
//!
//! Index-based loops mirror the JVM's index-based loops (fidelity to the
//! Kotlin sources is the behavioral bar).
#![allow(
    clippy::needless_range_loop,
    reason = "test loops mirror the JVM index-based loops"
)]

use std::cell::Cell;

pub(crate) use super::TestModel;
pub(crate) use crate::methods::{
    create_method, method_names, EulerMethod, ImplicitEulerMethod, Mk22Method, Radau5Method,
    Rk23Method, Rk2Method, Rk31Method, Rk3Method, RkFehlbergMethod, RkMersonMethod,
};
pub(crate) use simulation_api::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationParams, MethodFeatures,
    SimulationModel,
};

mod explicit;
mod implicit;
mod radau5;
mod registry;

/// A factory returning a boxed method - the shape the registry hands out
/// (and the JVM's `IntegrationMethodFactory.create`).
type MethodMaker = fn() -> Box<dyn AttemptStep>;

/// One-step amplification of [method] on `y' = y` (y0 = 1, step h): the
/// result is `y(h) = R(h)`, the method's stability function at `z = h` —
/// the golden the method's own stage wiring must reproduce.
pub(crate) fn one_step_amplification(method: &mut dyn AttemptStep, h: f64) -> f64 {
    let mut model = TestModel::new(vec![1.0]);
    let params = IntegrationParams::new(0.0, 1.0, h);
    let mut y = [1.0];
    let result = method.attempt_step(&mut model, &params, 0.0, &mut y, h);
    assert!(
        (result.advance - h).abs() < 1e-15,
        "expected an untruncated step, got advance = {}",
        result.advance
    );
    y[0]
}

/// Fixed-step integration of `y' = y` from 0 to 1 through the method's own
/// [`IntegrationMethod::integrate`] loop (accuracy and stability off → the
/// step never changes), returning y(1).
pub(crate) fn integrate_fixed_step<A: AttemptStep>(method: A, h: f64) -> f64 {
    let mut model = TestModel::new(vec![1.0]);
    let params = IntegrationParams::new(0.0, 1.0, h);
    let mut integration = BaseIntegrationMethod::new(method);
    integration.integrate(&mut model, &params);
    model.points().last().expect("a result point").1[0]
}

/// The measured global convergence order on `y' = y` over [0, 1]:
/// `log2(e(h) / e(h/2))` against the exact y(1) = e.
pub(crate) fn global_error_log2_order<A: AttemptStep>(make: impl Fn() -> A, h: f64) -> f64 {
    let e1 = (integrate_fixed_step(make(), h) - std::f64::consts::E).abs();
    let e2 = (integrate_fixed_step(make(), h / 2.0) - std::f64::consts::E).abs();
    (e1 / e2).log2()
}

/// y' = c·y³ with y0 = 1 — the Radau 5 Newton-cap test system: the
/// frozen-Jacobian Newton iteration diverges (hits the 10-iteration cap) at
/// every step size from h down to h/2¹⁰, exhausting MAX_RETRIES.
pub(crate) struct CubicModel {
    c: f64,
    initial: [f64; 1],
    rhs_calls: Cell<usize>,
}

impl CubicModel {
    pub(crate) fn new(c: f64) -> Self {
        Self {
            c,
            initial: [1.0],
            rhs_calls: Cell::new(0),
        }
    }

    pub(crate) fn rhs_calls(&self) -> usize {
        self.rhs_calls.get()
    }
}

impl SimulationModel for CubicModel {
    fn initial_y(&self) -> &[f64] {
        &self.initial
    }

    fn evaluate_rhs(&self, y: &[f64], out: &mut [f64]) {
        self.rhs_calls.set(self.rhs_calls.get() + 1);
        out[0] = self.c * y[0] * y[0] * y[0];
    }

    fn check_transitions(&mut self, _y: &mut [f64]) -> bool {
        false
    }

    fn event_count(&self) -> usize {
        0
    }

    fn event_value(&self, index: usize, _y: &[f64]) -> f64 {
        unreachable!("CubicModel has no events (index {index})")
    }

    fn on_result_point(&mut self, _t: f64, _y: &[f64]) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}
