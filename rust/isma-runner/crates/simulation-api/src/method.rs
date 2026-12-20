//! Integration-method contract + the shared main loop.
//!
//! Ports `IntegrationMethod`, `IntegrationMethodFactory`, `StepResult` and
//! `BaseIntegrationMethod` from `isma-solver/api`. The JVM places the loop in
//! the api crate; this crate does too.
//!
//! Deviations from the Kotlin shape (structural only, behavior identical):
//!
//! - Rust has no inheritance: the JVM's `BaseIntegrationMethod : IntegrationMethod`
//!   becomes three pieces — the identity surface (name/features) is the
//!   [`MethodIdentity`] supertrait, the loop is provided by
//!   [`BaseIntegrationMethod`], and the per-method step surface is
//!   [`AttemptStep`]. A concrete method is an `AttemptStep` implementor
//!   wrapped in `BaseIntegrationMethod`, which supplies `integrate` by
//!   delegation. The JVM's `pendingEvents` field lives on the shared base
//!   class; here each method owns a [`PendingEvents`] tracker exposed through
//!   [`AttemptStep::pending_events`], so `attempt_step` keeps its JVM
//!   signature and the provided helpers keep their JVM call shape.
//! - [`IntegrationMethod::integrate`] takes `&mut self`: one method instance
//!   per simulation run, exactly like the factory contract ("creates a fresh
//!   method instance (one per simulation run)").

use std::collections::HashSet;

use crate::event_crossing::{Crossing, EventCrossing};
use crate::features::MethodFeatures;
use crate::model::SimulationModel;
use crate::params::IntegrationParams;

/// Outcome of one [`AttemptStep::attempt_step`] — port of the Kotlin
/// `StepResult`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepResult {
    /// Actual time advance (positive; the step may be truncated, e.g. by an
    /// event or the end of the interval).
    pub advance: f64,
    /// Suggested step size for the next iteration.
    pub next_step: f64,
}

/// The identity surface of an integration method — JVM: `IntegrationMethod.name`
/// / `features`.
pub trait MethodIdentity {
    /// Unique method name (the runner CLI `--method` option value).
    fn name(&self) -> &'static str;

    /// Features this method exposes to the runner (informational — the JVM
    /// runner does not gate on them).
    fn features(&self) -> MethodFeatures;
}

/// An integration method for the simulation runner.
///
/// A method owns its main integration loop: it steps the system, adapts the
/// step size, detects events, and emits result points through the
/// [`SimulationModel`]. The runner only provides the model and the
/// parameters, so methods may be explicit, implicit, or hybrid (switching
/// algorithms dynamically) without any runner-side support.
///
/// Concrete methods are [`BaseIntegrationMethod`] wrapping an [`AttemptStep`]
/// implementor: the base provides `integrate` by delegation, so method
/// libraries implement `MethodIdentity` + `AttemptStep` only.
pub trait IntegrationMethod: MethodIdentity {
    /// Runs the whole integration from `params.t0` to `params.t_end`.
    fn integrate(&mut self, model: &mut dyn SimulationModel, params: &IntegrationParams);
}

/// Service-provider interface — port of `IntegrationMethodFactory`.
///
/// The JVM discovers factories through `java.util.ServiceLoader`; the native
/// runner uses a static registry (Task 04) — same names, same `create()`
/// semantics.
pub trait IntegrationMethodFactory {
    /// The method name the factory creates.
    fn name(&self) -> &'static str;

    /// Creates a fresh method instance (one per simulation run).
    fn create(&self) -> Box<dyn IntegrationMethod>;
}

/// Event indices truncated but not yet transitioned — the JVM
/// `BaseIntegrationMethod.pendingEvents` field, here owned by the method and
/// accessed through [`AttemptStep::pending_events`].
#[derive(Debug, Default)]
pub struct PendingEvents {
    indices: HashSet<usize>,
}

impl PendingEvents {
    /// Whether no events are pending.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Discards all pending events (called when a transition fires).
    pub fn clear(&mut self) {
        self.indices.clear();
    }

    /// Whether [index] is pending.
    pub fn contains(&self, index: usize) -> bool {
        self.indices.contains(&index)
    }

    /// Finds an event crossing inside the step `[t, t + step]`; a found
    /// crossing is marked pending. Pending events are skipped. Returns
    /// `None` when no (non-pending) crossing is found — the JVM
    /// `findEventCrossing`.
    pub fn find_crossing(
        &mut self,
        model: &dyn SimulationModel,
        t: f64,
        y: &[f64],
        step: f64,
        y_next: &[f64],
        low_bound: Option<f64>,
    ) -> Option<Crossing> {
        let crossing = EventCrossing::find(model, t, y, step, y_next, low_bound, |index| {
            self.contains(index)
        });
        if let Some(crossing) = &crossing {
            self.indices.insert(crossing.index);
        }
        crossing
    }

    /// Releases pending events whose value moved into the guard region
    /// (value > 0), and drops indices that vanished after a transition.
    pub fn release(&mut self, model: &dyn SimulationModel, y: &[f64]) {
        if self.indices.is_empty() {
            return;
        }
        let count = model.event_count();
        self.indices
            .retain(|index| *index < count && model.event_value(*index, y) <= 0.0);
    }
}

/// One step of the integration — the subclass surface of
/// `BaseIntegrationMethod.attemptStep`.
pub trait AttemptStep: MethodIdentity {
    /// Performs one step from (t, y) with size at most [h].
    ///
    /// On return [y] holds the new state (when [`StepResult::advance`] > 0).
    /// May retry internally with a smaller step (accuracy control); must
    /// return a positive advance.
    fn attempt_step(
        &mut self,
        model: &mut dyn SimulationModel,
        params: &IntegrationParams,
        t: f64,
        y: &mut [f64],
        h: f64,
    ) -> StepResult;

    /// Called when a hybrid-system transition was applied; discard cached
    /// state (derivatives, stages). Default: no-op (mirrors the JVM open
    /// `onTransition`).
    fn on_transition(
        &mut self,
        _model: &mut dyn SimulationModel,
        _params: &IntegrationParams,
        _t: f64,
        _y: &[f64],
    ) {
    }

    /// The method's pending-event tracker.
    fn pending_events(&mut self) -> &mut PendingEvents;

    /// Finds an event crossing inside the step `[t, t + step]`; a found
    /// crossing is marked pending (see [`PendingEvents`]). Pending events are
    /// skipped. Returns `None` when no (non-pending) crossing is found.
    fn find_event_crossing(
        &mut self,
        model: &dyn SimulationModel,
        t: f64,
        y: &[f64],
        step: f64,
        y_next: &[f64],
        low_bound: Option<f64>,
    ) -> Option<Crossing> {
        self.pending_events()
            .find_crossing(model, t, y, step, y_next, low_bound)
    }

    /// Below this step (relative to the initial one) accuracy retries stop.
    fn min_step(&self, params: &IntegrationParams) -> f64 {
        params.initial_step * 1e-6
    }
}

/// The standard main loop for an [`IntegrationMethod`] — port of
/// `BaseIntegrationMethod.integrate`.
///
/// The loop: at each iteration it checks for cancellation and hybrid-system
/// transitions, emits the current point, clamps the step to the end of the
/// interval, and performs one step via [`AttemptStep::attempt_step`].
///
/// Event handling: a subclass detects an in-step crossing through
/// [`AttemptStep::find_event_crossing`] and truncates the step at the
/// crossing. The transition itself is applied by
/// [`SimulationModel::check_transitions`] at the top of the next iteration.
/// Because a guard may be a strict inequality that is not yet true exactly at
/// the crossing (e.g. `x > 1` at `x = 1`), the crossed event is marked
/// *pending* and is not re-detected until the transition fires or the event
/// function moves into the guard region (value > 0). This prevents
/// re-triggering the same crossing on every micro-step.
pub struct BaseIntegrationMethod<A: AttemptStep> {
    attempt: A,
}

impl<A: AttemptStep> BaseIntegrationMethod<A> {
    /// Wraps a step implementation into a full integration method.
    pub fn new(attempt: A) -> Self {
        Self { attempt }
    }
}

impl<A: AttemptStep> MethodIdentity for BaseIntegrationMethod<A> {
    fn name(&self) -> &'static str {
        self.attempt.name()
    }

    fn features(&self) -> MethodFeatures {
        self.attempt.features()
    }
}

impl<A: AttemptStep> IntegrationMethod for BaseIntegrationMethod<A> {
    fn integrate(&mut self, model: &mut dyn SimulationModel, params: &IntegrationParams) {
        let mut y = model.initial_y().to_vec();
        let mut t = params.t0;
        let mut h = params.initial_step;

        while t < params.t_end {
            if model.is_cancelled() {
                return;
            }
            if model.check_transitions(&mut y) {
                self.attempt.pending_events().clear();
                self.attempt.on_transition(model, params, t, &y);
            }
            self.attempt.pending_events().release(model, &y);
            model.on_result_point(t, &y);
            h = h.min(params.t_end - t);
            let result = self.attempt.attempt_step(model, params, t, &mut y, h);
            assert!(
                result.advance > 0.0,
                "Integration method made no progress at t={t}"
            );
            t += result.advance;
            h = result.next_step;
        }

        // The terminal point at tEnd (the loop stops before emitting it).
        if t > params.t0 {
            model.on_result_point(t, &y);
        }
    }
}
