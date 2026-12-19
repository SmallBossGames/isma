# Events and Transitions

## Model side

A compiled `HybridSystem` has states, each with **guards** — the conditions
that exit the state. The compiler (`rust/lisma/crates/lisma-backend-jvm`) places a guard
`g: S → T` in state S, and attaches to it an **event function group**: the
guard split into atomic comparisons, each negated into canonical form so the
atom is true exactly when `g_i(t, y) > 0` (e.g. guard `x < c` → event
`c − x`). For a conjunction guard (`a && b`) the group carries the rule
`MIN` (De Morgan: the transition is armed when the *earliest* atomic
crossing happens).

`HsmSimulationModel.events` exposes the current state's guards' event
functions; the list is live — it changes after every transition.

## Detection: in-step bisection

`EventCrossing.find` (api) checks every non-pending event for a sign change
between (t, y) and (t + h, yNext) and refines the earliest crossing by
bisection (50 iterations) with linear interpolation of y:

```kotlin
var lo = 0.0; var hi = h
repeat(50) {
    val mid = (lo + hi) / 2.0
    if (g0 * g(mid) <= 0.0) hi = mid else lo = mid
}
```

The method truncates the step at the crossing (`StepResult.advance =
crossing.time − t`, `y` set to the interpolated state). The next loop
iteration emits the event point and then `checkTransitions` evaluates the
guards — when a guard is true, the transition (equation swap + `set`
statements) is applied.

The legacy solver did not truncate: it predicted the next step with linear
gamma prediction and let the step overshoot, applying the transition at the
next boundary. In-step bisection is strictly more accurate (event points land
at the crossing to machine precision; the linear-interpolation error of the
crossing *time* is O(h²)·|y″|/|y′|).

## Pending events

A guard may be a **strict inequality** that is not yet true exactly at the
crossing: e.g. sedlo's guard `x1 > 1 && x2 < 0.001` — at the crossing
`x1 = 1`, the guard is false. Without special handling the event re-fires on
every following micro-step (the crossing keeps happening at a shrinking
distance until `advance` underflows to 0 and the run dies with "made no
progress").

`BaseIntegrationMethod` marks a crossed event **pending** (`findEventCrossing`
adds the index) and suppresses it until:

1. a transition fires (`pendingEvents.clear()` in the loop), or
2. the event value is in the guard region (`g(t, y) > 0`) —
   `releasePendingEvents` at the top of each iteration.

For the strict-inequality case: the step is not truncated again for that
event, the full step runs, the boundary lands past the crossing, the guard
becomes true, the transition fires, and the pending set clears.

## Parameters

| Parameter | Role |
|---|---|
| `eventGamma` | Reserved. v1 uses bisection, not linear prediction; the flag is kept for UI compatibility. |
| `eventStepLowBound` | `--low-border`; clamps the detected crossing time to no closer than this distance from the step start. |

## Verified behavior

Event-timing measurements from the former `legacy_models.py` suite (since
removed; the event models are now covered by the
[e2e-tests](../../e2e-tests/README.md) corpus):

| Model | Event | Expected t | Detected t |
|---|---|---|---|
| `ball` | ground contact (y crosses 0) | 1.427843 | 1.428087 |
| `2masses` | collision (x1 = x2) | 1.769496 | 1.769497 |
| `sedlo` | first transition (x2 crosses 0.0011) | 3.949244 | 3.949245 |

After each event the state change is visible in a later row (ball: v flips
sign; 2masses: v1 = v2; sedlo: x1 = 0.001, x2 = 1 reset).
