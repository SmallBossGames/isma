//! Contract tests for `simulation-api`: parameter defaults, feature flags,
//! ABI constants, the shared main loop (emission, clamping, cancellation,
//! transitions), event-crossing bisection (precision, degeneracy, pending
//! lifecycle), and object-safety / factory smoke.
//!
//! The fakes mirror the JVM contract: `FakeModel` integrates y' = 1 with
//! optional one-shot transition and threshold events g_i(y) = y[0] - t_i;
//! `UnitStep` advances y by exactly h.

use std::cell::RefCell;
use std::rc::Rc;

use simulation_api::abi::{self, StepChoiceRule};
use simulation_api::event_crossing::EventCrossing;
use simulation_api::features::MethodFeatures;
use simulation_api::method::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    MethodIdentity, PendingEvents, StepResult,
};
use simulation_api::model::SimulationModel;
use simulation_api::params::IntegrationParams;

/// Fake model: y' = 1, optional one-shot transition (setter y[0] = 99),
/// threshold events g_i(y) = y[0] - thresholds[i], optional cancellation
/// after N emitted points.
struct FakeModel {
    initial: Vec<f64>,
    points: Vec<(f64, Vec<f64>)>,
    cancel_after_points: Option<usize>,
    transition_pending: bool,
    transitions_applied: usize,
    thresholds: Vec<f64>,
}

impl FakeModel {
    fn new(initial: Vec<f64>) -> Self {
        Self {
            initial,
            points: Vec::new(),
            cancel_after_points: None,
            transition_pending: false,
            transitions_applied: 0,
            thresholds: Vec::new(),
        }
    }
}

impl SimulationModel for FakeModel {
    fn initial_y(&self) -> &[f64] {
        &self.initial
    }

    fn evaluate_rhs(&self, _y: &[f64], out: &mut [f64]) {
        out[0] = 1.0;
    }

    fn check_transitions(&mut self, y: &mut [f64]) -> bool {
        if !self.transition_pending {
            return false;
        }
        self.transition_pending = false;
        self.transitions_applied += 1;
        y[0] = 99.0; // setter effect, applied in-call like the JVM
        true
    }

    fn event_count(&self) -> usize {
        self.thresholds.len()
    }

    fn event_value(&self, index: usize, y: &[f64]) -> f64 {
        y[0] - self.thresholds[index]
    }

    fn on_result_point(&mut self, t: f64, y: &[f64]) {
        self.points.push((t, y.to_vec()));
    }

    fn is_cancelled(&self) -> bool {
        match self.cancel_after_points {
            Some(n) => self.points.len() >= n,
            None => false,
        }
    }
}

/// Fake attempt step: advances y by exactly h (consistent with y' = 1) and
/// records (t, y[0]) of every transition notification.
struct UnitStep {
    pending: PendingEvents,
    seen: Rc<RefCell<Vec<(f64, f64)>>>,
}

impl UnitStep {
    fn new() -> Self {
        Self {
            pending: PendingEvents::default(),
            seen: Rc::new(RefCell::new(Vec::new())),
        }
    }
}

impl MethodIdentity for UnitStep {
    fn name(&self) -> &'static str {
        "UnitStep"
    }

    fn features(&self) -> MethodFeatures {
        MethodFeatures::EVENT_DETECTION
    }
}

impl AttemptStep for UnitStep {
    fn attempt_step(
        &mut self,
        _model: &mut dyn SimulationModel,
        _params: &IntegrationParams,
        _t: f64,
        y: &mut [f64],
        h: f64,
    ) -> StepResult {
        y[0] += h;
        StepResult {
            advance: h,
            next_step: h,
        }
    }

    fn on_transition(
        &mut self,
        _model: &mut dyn SimulationModel,
        _params: &IntegrationParams,
        t: f64,
        y: &[f64],
    ) {
        self.seen.borrow_mut().push((t, y[0]));
    }

    fn pending_events(&mut self) -> &mut PendingEvents {
        &mut self.pending
    }
}

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn params_defaults_mirror_runner_params() {
    let p = IntegrationParams::new(0.0, 1.0, 0.01);
    assert_eq!((p.t0, p.t_end, p.initial_step), (0.0, 1.0, 0.01));
    assert_eq!(p.accuracy, 0.0);
    assert!(!p.accuracy_enabled);
    assert!(!p.stability_enabled);
    assert_eq!(p.event_gamma, None);
    assert_eq!(p.event_step_low_bound, None);
}

#[test]
fn method_feature_flags_behave_like_sets() {
    let f = MethodFeatures::ACCURACY_CONTROL.union(MethodFeatures::EVENT_DETECTION);
    assert!(f.contains(MethodFeatures::ACCURACY_CONTROL));
    assert!(f.contains(MethodFeatures::EVENT_DETECTION));
    assert!(!f.contains(MethodFeatures::STABILITY_CONTROL));
    assert_eq!(MethodFeatures::empty().bits(), 0);
    assert_eq!(MethodFeatures::default(), MethodFeatures::empty());
}

#[test]
fn abi_constants_are_pinned() {
    assert_eq!(abi::ABI_VERSION, 1);
    assert_eq!(abi::rhs::PART_COUNT, 2);
    assert_eq!(abi::rhs::DE_PART_IDX, 0);
    assert_eq!(abi::rhs::AE_PART_IDX, 1);
    assert_eq!(StepChoiceRule::None as i32, 0);
    assert_eq!(StepChoiceRule::Min as i32, 1);
    assert_eq!(StepChoiceRule::Max as i32, 2);
}

#[test]
fn loop_emits_points_with_terminal_and_clamps_to_end() {
    let mut model = FakeModel::new(vec![0.0]);
    let mut base = BaseIntegrationMethod::new(UnitStep::new());
    let params = IntegrationParams::new(0.0, 0.25, 0.1);

    // evaluate_rhs exposes the DE part only.
    let mut rhs_out = [0.0; 1];
    model.evaluate_rhs(&[0.0], &mut rhs_out);
    assert_eq!(rhs_out[0], 1.0);

    base.integrate(&mut model, &params);

    // (0, 0), (0.1, 0.1), (0.2, 0.2), then the clamped terminal (0.25, 0.25).
    assert_eq!(model.points.len(), 4);
    let expected = [(0.0, 0.0), (0.1, 0.1), (0.2, 0.2), (0.25, 0.25)];
    for (point, (t, y)) in model.points.iter().zip(expected) {
        assert!(approx(point.0, t), "t: {} != {}", point.0, t);
        assert!(approx(point.1[0], y), "y: {} != {}", point.1[0], y);
    }
}

#[test]
fn cancellation_stops_without_terminal_point() {
    let mut model = FakeModel::new(vec![0.0]);
    model.cancel_after_points = Some(2);
    let mut base = BaseIntegrationMethod::new(UnitStep::new());
    let params = IntegrationParams::new(0.0, 1.0, 0.1);

    base.integrate(&mut model, &params);

    // Points (0, 0) and (0.1, 0.1); cancellation hits at the top of the
    // third iteration — no third point, no terminal point.
    assert_eq!(model.points.len(), 2);
    assert!(approx(model.points[1].0, 0.1));
}

#[test]
fn transition_applies_setters_before_first_point_and_notifies_once() {
    let mut model = FakeModel::new(vec![0.0]);
    model.transition_pending = true;
    let step = UnitStep::new();
    let seen = step.seen.clone();
    let mut base = BaseIntegrationMethod::new(step);
    let params = IntegrationParams::new(0.0, 0.1, 0.1);

    base.integrate(&mut model, &params);

    // The setter (y[0] = 99) is visible in the first emitted point.
    assert_eq!(model.transitions_applied, 1);
    assert!(approx(model.points[0].1[0], 99.0));
    // on_transition fired exactly once, after the setters, with (t, y).
    let seen = seen.borrow();
    assert_eq!(seen.len(), 1);
    assert!(approx(seen[0].0, 0.0));
    assert!(approx(seen[0].1, 99.0));
}

#[test]
fn crossing_is_refined_by_bisection() {
    let mut model = FakeModel::new(vec![0.4]);
    model.thresholds = vec![0.5];

    let crossing = EventCrossing::find(&model, 0.4, &[0.4], 0.2, &[0.6], None, |_| false)
        .expect("crossing at 0.5");
    assert_eq!(crossing.index, 0);
    assert!(approx(crossing.time, 0.5), "time = {}", crossing.time);
    assert!(approx(crossing.y[0], 0.5), "y = {}", crossing.y[0]);
}

#[test]
fn degenerate_crossing_is_not_reported() {
    // The root sits ~1e-13 into a step of 1.0 at t = 1.0 — below the
    // degenerate epsilon (max(1e-12, 4 ulps)); truncating there would yield
    // ~zero advance (the stickSlip2 deadlock), so find must skip it.
    let mut model = FakeModel::new(vec![0.0]);
    model.thresholds = vec![1e-13];

    let crossing = EventCrossing::find(&model, 1.0, &[0.0], 1.0, &[1.0], None, |_| false);
    assert!(crossing.is_none());
}

#[test]
fn pending_events_are_marked_skipped_and_released() {
    let mut model = FakeModel::new(vec![0.4]);
    model.thresholds = vec![0.5, 0.6];
    let mut pending = PendingEvents::default();

    // Step 0.4 -> 0.7 crosses event 0 (at 0.5, earliest) and event 1 (at 0.6).
    let first = pending
        .find_crossing(&model, 0.4, &[0.4], 0.3, &[0.7], None)
        .expect("crossing");
    assert_eq!(first.index, 0);
    assert!(approx(first.time, 0.5));

    // Event 0 is pending now; the next find skips it and reports event 1.
    let second = pending
        .find_crossing(&model, 0.4, &[0.4], 0.3, &[0.7], None)
        .expect("crossing");
    assert_eq!(second.index, 1);
    assert!(approx(second.time, 0.6));

    // Both pending: nothing left to find.
    assert!(pending
        .find_crossing(&model, 0.4, &[0.4], 0.3, &[0.7], None)
        .is_none());

    // Values still in the guard region (<= 0) keep the events pending.
    let mut kept = PendingEvents::default();
    kept.find_crossing(&model, 0.4, &[0.4], 0.3, &[0.7], None)
        .expect("crossing");
    kept.release(&model, &[0.45]); // g_0(0.45) = -0.05 <= 0
    assert!(!kept.is_empty());

    // Values in the guard region (> 0) release them.
    kept.release(&model, &[0.55]); // g_0(0.55) = +0.05 > 0
    assert!(kept.is_empty());
}

#[test]
fn min_step_scales_with_initial_step() {
    let step = UnitStep::new();
    let params = IntegrationParams::new(0.0, 1.0, 0.01);
    assert!(approx(step.min_step(&params), 0.01 * 1e-6));
}

#[test]
fn factory_smoke_and_object_safety() {
    // Compile-time object-safety proofs: these signatures only type-check
    // when the traits are object-safe.
    fn takes_dyn_method(_: &mut dyn IntegrationMethod) {}
    fn takes_dyn_model(_: &dyn SimulationModel) {}

    struct Factory;
    impl IntegrationMethodFactory for Factory {
        fn name(&self) -> &'static str {
            "UnitStep"
        }
        fn create(&self) -> Box<dyn IntegrationMethod> {
            Box::new(BaseIntegrationMethod::new(UnitStep::new()))
        }
    }

    let mut method = Factory.create();
    assert_eq!(method.name(), "UnitStep");
    assert!(method.features().contains(MethodFeatures::EVENT_DETECTION));
    takes_dyn_method(method.as_mut());
    takes_dyn_model(&FakeModel::new(vec![0.0]));
}
