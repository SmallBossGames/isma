# Methods

Ten methods, one library module each, all discovered through the
`IntegrationMethodFactory` SPI. Method names are a UI contract (the runner
CLI `--method` values) and are unchanged from the legacy solver for the six
original methods.

| Method | Name | Module | Kind | Order | Features |
|---|---|---|---|---|---|
| Euler | `Euler` | `lib/euler` | explicit RK | 1 | acc, events |
| Runge-Kutta 2 | `Runge-Kutta 2` | `lib/rk2` | explicit RK | 2 | acc, stability (2.0), events |
| Runge-Kutta 3 | `Runge-Kutta 3` | `lib/rk3` | explicit RK | 3 | acc, stability (2.5), events |
| Runge-Kutta 3-1 | `Runge-Kutta 3-1` | `lib/rk31` | explicit RK | 3 | acc, events |
| Runge-Kutta-Merson | `Runge-Kutta-Merson` | `lib/rkmerson` | explicit RK | 5 | acc, stability (3.5), events |
| Runge-Kutta-Fehlberg | `Runge-Kutta-Fehlberg` | `lib/rkfehlberg` | explicit RK 4(5) | 4 (5th-order solution) | acc, stability (3.6), events |
| Runge-Kutta 2-3 | `Runge-Kutta 2-3` | `lib/rk23` | explicit RK | 3 | acc, stability (2.0), events |
| Implicit Euler | `Implicit Euler` | `lib/implicit-euler` | implicit | 1 | acc, events |
| MK 2-2 | `MK 2-2` | `lib/mk22` | implicit 2-stage | 2 | acc, events |
| Radau 5 | `Radau 5` | `lib/radau5` | implicit Radau IIA | 3 (L-stable) | acc, events |

## Shared RK library (`lib-rk`)

`ru.nstu.isma.intg.rk` — used by all seven explicit methods; neither `api`
nor the runner depends on it.

```kotlin
class RkTableau(
    val c: DoubleArray,          // stage abscissas
    val a: Array<DoubleArray>,   // stage coefficients (j < i)
    val b: DoubleArray,          // solution weights
    val bError: DoubleArray?,    // error weights (b - b*); null = no embedded estimate
    val order: Int,
    val stability: RkStability? = null,
)

class RkStability(
    val interval: Double,        // |h * lambda| <= interval
    val lambdaEstimate: (stages: Array<DoubleArray>, f0: DoubleArray, y: DoubleArray) -> Double,
)
```

`RkMethod` implements the standard step (`runStep`, overridable):

1. `f0 = f(t, y)`; evaluate stages (`stages[i] = step * f_i`, reusing `f0`
   for the stage at `c = 0`).
2. `yNext = y + step * Σ b[i] f_i`.
3. **Accuracy retry loop** (when `accuracyEnabled` and `bError != null`):
   `errNorm = max_i |step * Σ bError[i] f_i| / (|y_i| + 1)`; while
   `errNorm > accuracy` (≤ 10 retries, step > `minStep`):
   `step *= 0.9 * (accuracy / errNorm)^(1/order)`.
4. **Event detection** (`findEventCrossing`); on a crossing the step is
   truncated at the crossing time.
5. **Next step**: `step * clamp(0.9 * (accuracy/errNorm)^(1/order), 0.2, 5)`;
   when `stabilityEnabled`: `min(nextStep, interval * step / lambda)`.

The λ estimates are the legacy heuristic formulas (stage-value ratios, e.g.
RK2: `2 * max |f0_i − k2_i| / |k2_i − k1_i|`; Fehlberg:
`max |32 k3 − 48 k2 + 16 k1| / |k2 − k1| / 9`).

### Fehlberg specifics

The 5th-order solution (`b`) is used for the advance; the embedded 4th-order
solution (`b4`) gives the error estimate `bError = 17/24 * (b − b4)`; the
4th-order error drives the step-size controller (`order = 4`).

## Ported methods (isma-next-math-engine)

| Port | Source | Notes |
|---|---|---|
| `Rk23Method` | `RK23Integrator` | Custom `runStep`: q1 from stage difference, q2 from endpoint difference (`f4 = stages[3]/step`, no extra rhs call); retry `step *= q/1.1` when q < 1; `nextStep = max(step, min(q1,q2)*step)`. |
| `ImplicitEulerMethod` | `ImplicitEulerIntegrator` | Newton-Raphson on `y0 + step*f(y) − y = 0` (finite-diff Jacobian); `errNorm = 0.5*step*‖f(yNew) − f0‖`; retry/next-step `step*sqrt(accuracy/errNorm)/1.1` (no clamp — faithful to source). |
| `Mk22Method` | `MK22Integrator` | Stages `k = (I − a·h·J)⁻¹·h·f` (LU); solution `y + p1·k1 + p2·k2`; control by e1/e2. **Jacobian freezing disabled** (`maxFreezeSteps = 0`): the Jacobian is recomputed every step. |
| `Radau5Method` | `Radau5Order3Integrator` | Radau IIA 3-stage; Newton on the extended stage system `(I − h(A⊗J)) z = h(A⊗f) − z`; PI-type controller `hNew = 0.9·h/err1^0.25` with the (step/stepOld)·(err1Old/err1)^0.25 factor; `absTolerance = 1e-10`. **Deviation:** the source's `yNew` update (`yNext[i%n] += D[i%3]*z[i]`) is only correct for n = 1; the port uses the intended block form `yNew = y + z3`. Newton divergence (θ ≥ 1) halves the step and retries (cap 10, then throws). |

The next-engine's RKM4 (Merson) is the same tableau as the legacy
`Runge-Kutta-Merson` — deduplicated, no separate library. The next-engine
stability variants fold into the `STABILITY_CONTROL` feature; Euler's
stability control was an empty stub in the source, so Euler has none.

### Accuracy controllers that were no-ops

The legacy Merson and Fehlberg accuracy controllers returned `getActualAccuracy
= 0.0` (no control). The ported implementations make them actually work
(standard embedded error + PI step control) — a deliberate improvement.

## Numerics (`lib-utils`)

`ru.nstu.isma.intg.utils.numerics` — ported from `isma-next-math-common` /
`isma-next-math-engine`:

| Class / function | Role |
|---|---|
| `Matrix2D` | Square matrix, column-major; `multiply(vector)`, `kroneckerMultiply`, `makeLU` (partial pivoting), `solveLU`, `inverseLU`, `createUnitMatrix2D` |
| `JacobiMatrixSolver` | Finite-difference Jacobian of `F(y)` or `F(t, y)` (step `max(1e-14, 1e-7·|y_i|)`) |
| `NewtonRaphson` | Newton on `F(y) = 0`; converges when `‖J⁻¹F(y)‖ ≤ accuracy` |
| `zeroSafetyNorm(v, y, r = 1.0)` | `max_i |v_i| / (|y_i| + r)` — the step-control error norm |
| `radauErrorNorm(yCur, yNext, err, relTol, absTol)` | RMS of `err_i / (absTol + max(|yCur_i|, |yNext_i|)·relTol)` |
