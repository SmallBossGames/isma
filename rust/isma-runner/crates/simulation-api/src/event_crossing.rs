//! Event-function zero-crossing search — port of `EventCrossing`
//! (isma-solver/api). The JVM places it in the api crate; this crate does
//! too (the Task 03 numeric core builds on it).
//!
//! Deviations: the interpolation scratch is allocated once per
//! [`EventCrossing::find`] call instead of per bisection iteration (the JVM
//! allocates a fresh array ~50 times per step), and event access is indexed
//! via [`SimulationModel::event_value`](crate::model::SimulationModel::event_value)
//! instead of a live list (the JVM getter allocates per access).

use crate::model::SimulationModel;

/// A crossing of event [index](Self::index) at [time](Self::time);
/// [y](Self::y) is the interpolated state there.
#[derive(Debug, Clone, PartialEq)]
pub struct Crossing {
    /// Index of the crossed event.
    pub index: usize,
    /// Time of the crossing.
    pub time: f64,
    /// State linearly interpolated at the crossing time.
    pub y: Vec<f64>,
}

const MAX_BISECTIONS: usize = 50;

/// Crossings closer than this to the current time are degenerate: the event
/// function is numerically zero at `t` and flips within the first ulps of the
/// step. Truncating there yields ~zero advance and deadlocks chattering
/// guards (stickSlip2 "Integration method made no progress", 2026-12).
/// Scale-aware: at least a few ulps of `t` so `t + progress > t` always.
fn degenerate_epsilon(t: f64) -> f64 {
    ((next_up(t) - t).abs() * 4.0).max(1e-12)
}

/// The next representable `f64` greater than `t`: one bit toward +infinity
/// (`Math.nextUp` for the non-NaN side). `-0.0` counts as non-negative here;
/// the `1e-12` floor in [`degenerate_epsilon`] makes that edge immaterial.
fn next_up(t: f64) -> f64 {
    if t >= 0.0 {
        f64::from_bits(t.to_bits() + 1)
    } else {
        f64::from_bits(t.to_bits() - 1)
    }
}

/// Namespace for crossing search (mirrors the Kotlin `object EventCrossing`).
pub struct EventCrossing;

impl EventCrossing {
    /// Finds event-function zero crossings inside a step.
    ///
    /// [find] checks every event of [model] for a sign change between
    /// `(t, y)` and `(t + h, y_next)` and refines the earliest crossing by
    /// bisection with linear interpolation of y. Returns `None` when no
    /// crossing is found.
    ///
    /// [low_bound] clamps the crossing time to at least `t + low_bound`
    /// (`None` disables the bound); [is_pending] skips the indices it accepts.
    pub fn find(
        model: &dyn SimulationModel,
        t: f64,
        y: &[f64],
        h: f64,
        y_next: &[f64],
        low_bound: Option<f64>,
        is_pending: impl Fn(usize) -> bool,
    ) -> Option<Crossing> {
        let count = model.event_count();
        if count == 0 || h <= 0.0 {
            return None;
        }

        let mut best: Option<Crossing> = None;
        let mut scratch: Option<Vec<f64>> = None;
        for index in 0..count {
            if is_pending(index) {
                continue;
            }
            let g0 = model.event_value(index, y);
            if g0 == 0.0 {
                continue;
            }
            let g1 = model.event_value(index, y_next);
            if g0 * g1 > 0.0 {
                continue;
            }

            let interp = scratch.get_or_insert_with(|| vec![0.0; y.len()]);
            let mut lo = 0.0;
            let mut hi = h;
            for _ in 0..MAX_BISECTIONS {
                let mid = (lo + hi) / 2.0;
                interpolate(y, y_next, mid / h, interp);
                let g_mid = model.event_value(index, interp);
                if g0 * g_mid <= 0.0 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let mut time = t + (lo + hi) / 2.0;
            if let Some(low_bound) = low_bound && time - t < low_bound {
                time = t + low_bound;
            }
            let progress = time - t;
            if progress < degenerate_epsilon(t) {
                // Degenerate crossing at the current point: do not truncate
                // (zero advance deadlocks); the transition check at the top of
                // the next loop iteration and the pending-event release handle
                // it.
                continue;
            }
            interpolate(y, y_next, progress / h, interp);
            let crossing = Crossing {
                index,
                time,
                y: interp.clone(),
            };
            if best.as_ref().is_none_or(|best| crossing.time < best.time) {
                best = Some(crossing);
            }
        }
        best
    }
}

/// `out[i] = y[i] + (y_next[i] - y[i]) * ratio`.
fn interpolate(y: &[f64], y_next: &[f64], ratio: f64, out: &mut [f64]) {
    for (out, (y, y_next)) in out.iter_mut().zip(y.iter().zip(y_next.iter())) {
        *out = y + (y_next - y) * ratio;
    }
}
