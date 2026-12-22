# Method framework internals

The ten integration methods: the `simulation-api` contract they implement,
the shared main loop, the RK step framework (accuracy and stability
control), the numeric core, the per-method quirks, and the static registry.
The JVM-side method math and event semantics are documented separately
([docs/isma-solver/03-methods.md](../isma-solver/03-methods.md),
[04-events.md](../isma-solver/04-events.md)); this doc is the Rust port's
implementation view — every method is a faithful port, reproduced quirks
included (fidelity to the JVM is the bar).

## The contract (`simulation-api`)

| Type | Role |
|---|---|
| `MethodIdentity` | `name()` + `features()` — the registry's lookup surface |
| `AttemptStep` | One step: `attempt_step(model, params, t, y, h) -> StepResult`, plus `pending_events()` / `on_transition()` |
| `IntegrationMethod` | `integrate(model, params)` — the full run; implemented once by `BaseIntegrationMethod` |
| `IntegrationMethodFactory` | `name()` + `create()` — the static replacement of the JVM's `ServiceLoader` discovery |
| `BaseIntegrationMethod<A: AttemptStep>` | The shared main loop wrapping a step implementation (no inheritance: identity surface + loop + step surface compose) |
| `StepResult` | `{ advance, next_step }` — frozen; **no error channel** (this is why Radau 5 divergence is a panic, not an error) |
| `PendingEvents` | Guard indices crossed inside the last step; `find_crossing` marks, `clear` on transition, `release` re-checks |
| `SimulationModel` | The model surface the loop drives: `evaluate_rhs`, `on_result_point`, `check_transitions`, `event_count`/`event_value`, `is_cancelled`, `initial_y` |
| `IntegrationParams` | `t0`, `t_end`, `initial_step`, `accuracy`, `accuracy_enabled`, `stability_enabled`, `event_step_low_bound` |
| `MethodFeatures` | Bit flags `ACCURACY_CONTROL` / `STABILITY_CONTROL` / `EVENT_DETECTION` |

Deviations from the JVM surface, both documented in the sources: the
`SimulationModel` contract is **time-independent** (the JVM threads
`t + c·step` into `evaluateRhs`, but the JVM implementations ignore `t`);
events carry no `t` parameter for the same reason.

## The shared main loop

`BaseIntegrationMethod::integrate` owns the loop (the JVM
`AbstractIntegrationMethod` counterpart) — per-iteration order:
cancel check → guard transitions (clear pending + `on_transition` on a state
change) → release pending events → result point → clamp `h` to the end →
`attempt_step` → `assert!(advance > 0)` → advance. After the loop, the
terminal point at `t_end` is emitted. The loop placement decision (method,
not runner) is explained in
[01-overview.md](../isma-solver/01-overview.md#loop-placement-method-vs-runner).

## Event crossing (`EventCrossing::find`)

Bisection with linear interpolation of `y` — the JVM's event search,
`--gamma` unused (it is accepted but reserved; see
[06#known-gaps-ported-from-the-jvm-runner](../isma-solver/06-native-runner.md#known-gaps-ported-from-the-jvm-runner)):

- scan the step for a sign change of the event function;
- bisect up to `MAX_BISECTIONS = 50` iterations, interpolating `y` at the
  midpoint (`y + (y_next − y) · mid/h`) and evaluating the event there;
- clamp the crossing time to `event_step_low_bound` (`--low-border`);
- **degenerate crossing skip**: a crossing whose interpolated state does not
  actually change the sign within `epsilon` is skipped — this breaks the
  `stickSlip2` no-progress deadlock (a guard that flips sign at the crossing
  point itself);
- on success the crossing marks the event **pending**; the transition
  clears it, `release` re-checks it against the post-transition state.

## The RK step framework (explicit methods)

`simulation-methods/src/rk/` — the port of `RkMethod.runStep`. Every
explicit method is a const `RkTableau` (`c`, `a`, `b`, `b_error`, `order`,
optional `RkStability`) driven through one `run_step`:

1. `evaluate_rhs(y) → f0`; the first stage at `c = 0` reuses `f0` (no extra
   rhs call, as in the JVM).
2. **Stage loop** — `compute_stages` (`stages[s] = step · f_s`) →
   `y_next = y + Σ b[s]·stages[s]`.
3. **Accuracy control** — when `accuracy_enabled` and the tableau carries
   `b_error`: `err_norm = error_norm(y, b_error, stages)`; while
   `err_norm > accuracy` and under `MAX_ACCURACY_RETRIES = 10` and above
   `min_step` (initial step · 1e-6): `step *= 0.9 · (accuracy/err_norm)^(1/order)`
   and retry.
4. **Event truncation** — if any events exist, `PendingEvents::find_crossing`
   over `[t, t+step]`; a crossing truncates the step to it (state = the
   interpolated crossing state).
5. **Step growth** — accuracy factor `0.9·(accuracy/err_norm)^(1/order)`,
   clamped to `[MIN_STEP_FACTOR, MAX_STEP_FACTOR] = [0.2, 5.0]` (Kotlin
   `coerceIn`; `f64::clamp` matches it, NaN passes through).
6. **Stability control** — when `stability_enabled` and the tableau carries
   a stability bound: `lambda = lambda_estimate(stages, f0, y)`; if
   `lambda > 0`: `next_step = min(next_step, interval · step / lambda)` —
   the `|h·λ| ≤ interval` bound.

`error_norm` is the JVM's: `max(|b_error·stages| / (zero_safety_norm(y) +
radau_error_norm(y)))`-style scale floor (see
`numerics/norms.rs`). `method_features` derives the feature set from the
tableau: `b_error` + `accuracy_enabled` → accuracy control; stability bound
→ stability control; events always.

## The numeric core (`numerics/`)

| Module | Role |
|---|---|
| `matrix2d.rs` | Dense 2-D matrices: LU factorization + solve, inverse, Kronecker product (Radau 5's `I − h·(A ⊗ J)`) |
| `jacobi.rs` | Finite-difference Jacobian solver (MK 2-2, Radau 5, implicit Euler) |
| `newton.rs` | `NewtonRaphson` — **no iteration cap of its own**; the cap lives where the JVM puts it (Radau 5's inline loop) |
| `norms.rs` | `zero_safety_norm`, `radau_error_norm` — the JVM's error-norm scale floors |

`jvm_math.rs` provides JVM `Math` parity helpers: NaN-propagating
`min`/`max` (Kotlin `kotlin.math.min`/`java.lang.Math` semantics — unlike
Rust's `f64::min`, which ignores NaN) and `±0.0` normalization. Radau 5's
divergence detection depends on NaN norms propagating, so this parity is
load-bearing, not cosmetic.

## The ten methods

Registry order (= JVM `--list-methods` order, lexicographic):

| # | Name | Module | JVM lib | Family | Declared order | Stability bound | Notes |
|---|---|---|---|---|---|---|---|
| 1 | `Euler` | `euler.rs` | `lib/euler` | explicit | 1 | none | Embedded estimate `[-0.5, 0.5]` feeds the error only; solution is plain forward Euler |
| 2 | `Implicit Euler` | `implicit_euler.rs` | `lib/implicit_euler` | implicit (Newton) | 1 | A-stable | Declares `ACCURACY_CONTROL + EVENT_DETECTION` explicitly (no tableau); `MAX_RETRIES = 10` |
| 3 | `MK 2-2` | `mk22.rs` | `lib/mk22` | implicit (Newton) | 2 | A-stable | FD Jacobian **recomputed every step** (the JVM's `needJacobi` resets per attempt); `MAX_RETRIES = 10` |
| 4 | `Radau 5` | `radau5.rs` | `lib/radau5` (next-engine) | implicit (Newton) | 3 (source comment) / 4 (controller) | L-stable | 3-stage Radau IIA; PI-type controller; the only method that can **fail** (see below) |
| 5 | `Runge-Kutta 2` | `rk2.rs` | `lib/rk2` | explicit | 2 | \|h·λ\| ≤ 2.0 | Known quirk: dimensionally inconsistent λ estimate (see below) |
| 6 | `Runge-Kutta 2-3` | `rk23.rs` | `lib/rk23` | explicit | 3 | \|h·λ\| ≤ 2.0 | Custom q1/q2 step control; measures order 2 (see below) |
| 7 | `Runge-Kutta 3` | `rk3.rs` | `lib/rk3` | explicit | 3 | \|h·λ\| ≤ 2.5 | Bogacki-style 3-stage |
| 8 | `Runge-Kutta 3-1` | `rk31.rs` | `lib/rk31` | explicit | 3 | none | 4-stage, embedded estimate |
| 9 | `Runge-Kutta-Fehlberg` | `rkfehlberg.rs` | `lib/rkfehlberg` | explicit | 4 (controller) | \|h·λ\| ≤ 3.6 | RKF45: `B5` solution weights drive the step, `B4` the error; truncated decimals |
| 10 | `Runge-Kutta-Merson` | `rkmerson.rs` | `lib/rkmerson` | explicit | 5 (controller) | \|h·λ\| ≤ 3.5 | Stage-coupling shift; integrates at order 2 (see below) |

### Radau 5 — the failure mode

Ported from isma-next-math-engine's `Radau5Order3Integrator`. Constants
verbatim from the JVM: `GAMMA = 3.63783` (the Radau IIA stability-function
pole), `E1/E2/E3` (computed per step), `ABS_TOLERANCE = 1e-10`,
`MAX_NEWTON_ITERATIONS = 10`, `MAX_RETRIES = 10`. The inline Newton watches
the step-norm ratio `theta`; `theta >= 1.0` is the divergence signal. On
divergence the step halves, up to `MAX_RETRIES = 10` times; exhaustion
**panics** with the JVM's exact message (`Radau 5: Newton iteration diverged
at t=<t>`) — the frozen `StepResult` has no error channel, so the panic is
the designed handoff: the runner's `catch_unwind` reports it as a failed
simulation (`simulation-runner: Radau 5: Newton iteration diverged at t=…`,
exit 1). This is the only method that can fail; the e2e lane covers the
handoff ([03-testing.md](03-testing.md)).

All matrices and vectors live on the instance, sized on the first step (the
JVM allocates fresh per `attemptStep`); the steady-state step loop never
allocates.

### Reproduced quirks (fidelity bar — do not "fix")

- **`rk2` stability estimate is dimensionally inconsistent**: it mixes the
  unscaled derivative `f0` with step-scaled stages (`h·f`), returning
  ≈ `2/h²` on `y' = λ·y` instead of `|λ|` — the bound then collapses the
  step to ≈ `h³`. Pinned end-to-end in `tests/stability.rs`.
- **`rk23` measures order 2 despite declared order 3**: the solution weights
  satisfy `Σ b·A·c = 1/16`, not the 3rd-order condition `1/6`. Step control
  is custom: the step is accepted when both the stage-based estimate (`q1`)
  and the endpoint-difference estimate (`q2`) are under target; the JVM's
  `hasAccuracyControl = true` override is kept (`b_error: None`).
- **`rkmerson` stage couplings sit one stage left of the published
  Kutta-Merson** (row 4 couples k1,k2 where published couples k1,k3; row 5
  couples k1,k2,k3 where published couples k1,k3,k4). The published method
  is 4th order; this tableau integrates at order 2 — measured and pinned
  (one-step golden on `y' = y`: R(0.5) = `1.640046296296296` vs the
  published `1.6486545138888888`). The JVM declares `order = 5` (the
  controller exponent) — kept.
- **`rkfehlberg` weights are truncated decimal copies** (e.g. `0.11111111111`
  for 1/9), truncating the published order conditions at ~1e-10
  (`Σb = 0.9999999999`); at moderate steps the method still measures ~order
  4–5. Declared `order = 4` (the controller exponent) — kept.
- **Radau 5's truncated tableau** (`0.11111111111` for 1/9 in the Radau IIA
  matrix) truncates the order conditions at ~1e-11; the JVM declares the
  method "order 3" in its source comment while the controller exponent is 4
  — both kept; measured order ~5 at h = 0.2/0.1 (pinned in the method test).

## The static registry

`methods/registry.rs` — the native replacement of the JVM's
`ServiceLoader` discovery. A `static` array of the ten factories, declared
in exactly the JVM `--list-methods` emission order (lexicographic —
`IntegrationMethodsLibrary.getIntegrationMethodNames()` returns
`methods.keys.sorted()`), so the native `--list-methods` output is
byte-identical to the JVM's. `create_method(name)` → `Option` (the JVM
throws `IllegalArgumentException("Unknown integration method: $name")`; the
caller formats the message). Case-sensitive, exact match.