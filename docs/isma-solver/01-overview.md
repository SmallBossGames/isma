# Overview

## Purpose

`isma-solver` integrates hybrid differential-algebraic systems compiled by
`lisma-compiler`. A compiled model is a self-contained `.class` file — the
final model artifact with equations, transitions, guards, event functions,
DAE right-hand side and initial conditions all generated as Java code; it
links against the calcmodel runtime types and the JDK only. The solver loads
it, steps it forward in time, applies state transitions, and streams result
points in the ISMA exchange binary format.

## Module structure

```
isma-solver/
├── api/            # Minimal method contract + main-loop skeleton (no dependencies)
├── lib-rk/         # Shared explicit Runge-Kutta machinery (depends on api)
├── lib-utils/      # Numerics (matrix LU, Jacobian, Newton) + method loader (depends on api)
├── core/           # HsmSimulationModel: HybridSystem → SimulationModel adapter
├── lib-meta/       # Aggregator: depends on all method libs (classpath convenience)
├── lib/            # One module per method
│   ├── euler/  rk2/  rk3/  rk31/  rkmerson/  rkfehlberg/   (explicit RK)
│   ├── rk23/   implicit-euler/  mk22/  radau5/              (ported from isma-next-math-engine)
└── cli/            # simulation-runner-cli: thin driver over the API
```

## Dependency graph

```mermaid
flowchart LR
    subgraph api["📦 api (no deps)"]
        IM["IntegrationMethod"]
        BM["BaseIntegrationMethod"]
        SM["SimulationModel"]
    end
    subgraph librk["📦 lib-rk"]
        RK["RkMethod"]
        TB["RkTableau / RkStability"]
    end
    subgraph utils["📦 lib-utils"]
        NUM["numerics: Matrix2D, JacobiMatrixSolver, NewtonRaphson, Norms"]
        LOAD["IntegrationMethodLibraryLoader"]
    end
    subgraph core["📦 core"]
        HSM["HsmSimulationModel"]
    end
    subgraph libs["📦 lib:* (10 methods)"]
        E["euler, rk2, rk3, rk31, rkmerson, rkfehlberg, rk23"]
        I["implicit-euler, mk22, radau5"]
    end
    CLI["📦 cli (runner)"]
    META["📦 lib-meta"]

    RK --> api
    NUM --> api
    LOAD --> api
    HSM --> api
    HSM --> RT["lisma-compiler:runtime"]
    E --> librk
    E --> api
    I --> utils
    I --> api
    CLI --> core
    CLI --> utils
    META --> libs
```

`api` and the runner (`cli`) never depend on `lib-rk` — the shared RK library
is a method-side concern only (verifiable in the `build.gradle.kts` files).

## Loop placement: method vs runner

The main integration loop (advance t, adapt h, emit points) can live in the
runner or in the method. **Decision: the method owns the loop**
(`IntegrationMethod.integrate(model, params)` runs to completion).

| Option | Loop in runner | Loop in method (chosen) |
|---|---|---|
| Per-step contract | `method.step(state): StepResult` — runner advances t, clamps to tEnd, emits | `method.integrate(model, params)` — method does all of it |
| Accuracy retry (step rejection) | Needs a retry protocol in the contract (rejected step, new h, re-emit?) | Natural: the method shrinks h internally, no contract surface |
| Implicit methods (Newton inner loop) | Newton iterations leak into the runner contract | Hidden inside `attemptStep` |
| Hybrid methods (dynamic algorithm switch) | Runner must understand method-internal state | Method switches freely (the original motivation) |
| In-step event detection | Runner must special-case truncated steps | Method truncates its own step |
| Faithfulness to isma-next-math-engine | Those integrators own their loop — a port must restructure them | Direct port: `integrate` ↔ `integrate` |
| Runner size | Runner owns loop + emission + clamping + cancellation | Runner: load model → load method → call integrate |

The shared skeleton lives in `api` (`BaseIntegrationMethod.integrate`) so all
methods get identical loop semantics (emission cadence, clamping, cancellation,
terminal point) without duplicating the loop. Method-specific step logic is
`attemptStep` (explicit: `RkMethod.runStep`; implicit: the method's own
`attemptStep`).

### Loop skeleton

```kotlin
// api/src/main/kotlin/ru/nstu/isma/intg/api/BaseIntegrationMethod.kt
final override fun integrate(model: SimulationModel, params: IntegrationParams) {
    val y = model.initialY.copyOf()
    var t = params.t0
    var h = params.initialStep
    while (t < params.tEnd) {
        if (model.isCancelled()) return
        if (model.checkTransitions(t, y)) {
            pendingEvents.clear()
            onTransition(model, params, t, y)
        }
        releasePendingEvents(model, t, y)
        model.onResultPoint(t, y)
        h = min(h, params.tEnd - t)
        val result = attemptStep(model, params, t, y, h)
        require(result.advance > 0.0) { "Integration method made no progress at t=$t" }
        t += result.advance
        h = result.nextStep
    }
    if (t > params.t0) model.onResultPoint(t, y)   // terminal point at tEnd
}
```

Emission cadence (matches the legacy runner): a point at the top of each
iteration — after the transition check, so a transition's setters are visible
in the emitted point — plus the terminal point at `tEnd`.

## Runner flow

```mermaid
sequenceDiagram
    participant CLI as SimulationRunnerCli (main)
    participant R as SimulationRunner
    participant RT as LismaModelRuntime
    participant L as MethodLoader (ServiceLoader)
    participant M as IntegrationMethod
    participant S as HsmSimulationModel
    participant W as ResultWriter

    CLI->>R: run(modelFile, out)
    R->>RT: load(modelFile) → CompiledLismaModel
    R->>R: y0 = model.initialState(start)
    R->>L: load().getIntegrationMethod(name).create()
    L-->>R: method
    R->>S: HsmSimulationModel(hybridSystem, y0, onPoint, cancel)
    R->>W: ResultWriter(out, column names) — header flushed
    R->>M: integrate(model, params)
    loop each iteration
        M->>S: checkTransitions / onResultPoint / attemptStep
        S->>W: row(t, y, f, aeRhs)
    end
    M-->>R: done
    R->>W: close (flush)
```

Errors surface as a single message string on stderr with exit code 1; a
cancelled run (SIGTERM/SIGINT) exits 0.
