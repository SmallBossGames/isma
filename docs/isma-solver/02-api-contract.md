# API Contract

`api` is dependency-free: Kotlin stdlib only. Everything a method needs is in
`ru.nstu.isma.intg.api`.

## IntegrationMethod

```kotlin
// api/src/main/kotlin/ru/nstu/isma/intg/api/IntegrationMethod.kt
interface IntegrationMethod {
    /** Unique method name (the runner CLI `--method` option value). */
    val name: String

    /** Features this method exposes to the runner. */
    val features: Set<MethodFeature>

    /** Runs the whole integration from t0 to tEnd. */
    fun integrate(model: SimulationModel, params: IntegrationParams)
}
```

A method owns its main loop. One instance per simulation run (the factory
creates a fresh one each time), so methods may hold per-run state (e.g. the
Radau 5 PI-controller memory).

## MethodFeature

```kotlin
enum class MethodFeature {
    ACCURACY_CONTROL,    // adapts h to keep the local error under params.accuracy
    STABILITY_CONTROL,   // limits h by the method's stability bound
    EVENT_DETECTION,     // detects event-function zero crossings within a step
}
```

`features` is informational for the runner/UI; the method always honors the
`accuracyEnabled` / `stabilityEnabled` flags in `IntegrationParams`. All 10
methods declare `EVENT_DETECTION`; `ACCURACY_CONTROL` is declared by all
except none (every method has an error estimate); `STABILITY_CONTROL` by the
explicit methods with a stability bound (RK2, RK3, Merson, Fehlberg, RK23).

## SimulationModel

```kotlin
// api/src/main/kotlin/ru/nstu/isma/intg/api/SimulationModel.kt
interface SimulationModel {
    /** The initial state y(t0). The method owns this buffer once integrate starts. */
    val initialY: DoubleArray

    /** Evaluates the differential right-hand side f(t, y) into out. */
    fun evaluateRhs(t: Double, y: DoubleArray, out: DoubleArray)

    /** Checks and applies hybrid-system transitions at (t, y).
     *  Returns true when the system changed — the method must discard cached
     *  derivatives (BaseIntegrationMethod calls onTransition). */
    fun checkTransitions(t: Double, y: DoubleArray): Boolean

    /** Event functions of the current state (live: changes after a transition).
     *  A zero crossing of g between two points marks an event. */
    val events: List<EventFunction>

    /** Emits a result point (t, y) to the output stream. */
    fun onResultPoint(t: Double, y: DoubleArray)

    /** True when the run must stop (cancellation). */
    fun isCancelled(): Boolean
}
```

Event functions are in **canonical form**: the guard atom is true exactly when
`g(t, y) > 0` (the compiler negates the atom so the boundary is a zero
crossing, e.g. guard `x < c` → event `c − x`). The pending-event mechanism
(see [04-events.md](04-events.md)) relies on this convention.

## IntegrationParams

```kotlin
data class IntegrationParams(
    val t0: Double,
    val tEnd: Double,
    val initialStep: Double,
    val accuracy: Double,          // target local error norm
    val accuracyEnabled: Boolean,
    val stabilityEnabled: Boolean,
    val eventGamma: Double?,       // reserved (v1 uses bisection, not linear prediction)
    val eventStepLowBound: Double?,// minimum step near events
)
```

## BaseIntegrationMethod

The loop skeleton (see [01-overview.md](01-overview.md)) plus:

- `attemptStep(model, params, t, y, h): StepResult` — abstract; one step of at
  most h, `y` updated in place, positive `advance` required.
- `findEventCrossing(model, t, y, step, yNext, lowBound): Crossing?` — shared
  in-step event detection with pending-event suppression.
- `onTransition(model, params, t, y)` — open hook, called after a transition
  (methods with cached derivatives override it).
- `BaseIntegrationMethod.minStep(params)` = `initialStep * 1e-6` — below this
  step, accuracy retries stop.

## StepResult

```kotlin
data class StepResult(val advance: Double, val nextStep: Double)
```

`advance` may be smaller than h (event truncation, end-of-interval clamp).

## IntegrationMethodFactory (SPI)

```kotlin
interface IntegrationMethodFactory {
    val name: String
    fun create(): IntegrationMethod
}
```

Each method library provides one factory via JPMS
(`provides ru.nstu.isma.intg.api.IntegrationMethodFactory with …` in
`module-info.java`) **and** a
`META-INF/services/ru.nstu.isma.intg.api.IntegrationMethodFactory` resource
(classpath fallback). The runner discovers methods with
`java.util.ServiceLoader` (`lib-utils` → `IntegrationMethodLibraryLoader`).

## HsmSimulationModel (core)

`core/src/main/kotlin/ru/nstu/isma/intg/core/simulation/HsmSimulationModel.kt`
adapts a compiled `HybridSystem` to `SimulationModel`:

- `evaluateRhs` → `DaeSystem` differential equations
  (`rhs[RHS_DE_PART_IDX]`); the full rhs (DE + AE parts) is built once per
  evaluation.
- `checkTransitions` → `hybridSystem.checkTransitions(y, rhs)`; on a change
  set it applies `changeSet.initialValueSetters` (the target state's `set`
  statements) to `y` and swaps in the new `DaeSystem`.
- `events` → the current state's guards, each guard's
  `eventFunctionGroup.eventFunctions` wrapped as
  `EventFunction { _, y -> ef.apply(y, calculateRhs(y)) }`.
- `onResultPoint` → delivers `(t, y, f, aeRhs)` to the runner's writer.
