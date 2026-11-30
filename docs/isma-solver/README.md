# isma-solver

Numerical simulation engine for compiled LISMA models: integration methods as
pluggable libraries, a thin simulation runner CLI, and the HSM model adapter.

The design centers on one decision: **the integration method owns its main
loop** (step control, accuracy retries, stability limiting, event detection).
The runner only provides the model and the parameters. This keeps the API
minimal — one interface, one loop skeleton — while allowing explicit,
implicit, and hybrid methods to coexist.

## Navigation

| Document | Contents |
|---|---|
| [01-overview.md](01-overview.md) | Module structure, dependency graph, loop-placement decision (compared options) |
| [02-api-contract.md](02-api-contract.md) | `IntegrationMethod`, `SimulationModel`, `MethodFeature`, `IntegrationParams`, SPI |
| [03-methods.md](03-methods.md) | Shared RK library, all 10 methods, step-control laws, numerics |
| [04-events.md](04-events.md) | Event detection, pending events, HSM transitions |
| [05-cli-and-verification.md](05-cli-and-verification.md) | CLI contract, result binary format, verification procedure |

## Quick start

```bash
# Build everything (no tests)
./gradlew build -x test

# Install the two CLI distributions
./gradlew :lisma-compiler:cli:installDist :isma-solver:cli:installDist

# Compile a LISMA model
cat model.lisma | lisma-compiler/cli/build/install/lisma-compiler-cli/bin/lisma-compiler-cli --out /tmp/model.class

# Run a simulation (result binary on stdout)
isma-solver/cli/build/install/simulation-runner-cli/bin/simulation-runner-cli \
  --model /tmp/model.class --start 0 --end 1 --step 0.01 \
  --method "Runge-Kutta-Fehlberg" --accuracy 1e-4 --accuracy-enabled

# List available methods
isma-solver/cli/build/install/simulation-runner-cli/bin/simulation-runner-cli --list-methods
```

## Key files

| File | Role |
|---|---|
| `api/src/main/kotlin/ru/nstu/isma/intg/api/IntegrationMethod.kt` | Method contract (name, features, integrate) |
| `api/src/main/kotlin/ru/nstu/isma/intg/api/BaseIntegrationMethod.kt` | Main-loop skeleton + pending-event bookkeeping |
| `api/src/main/kotlin/ru/nstu/isma/intg/api/SimulationModel.kt` | Model contract (rhs, transitions, events, output) |
| `lib-rk/src/main/kotlin/ru/nstu/isma/intg/rk/RkMethod.kt` | Shared explicit RK step (stages, accuracy, stability, events) |
| `lib-utils/src/main/kotlin/ru/nstu/isma/intg/utils/numerics/` | `Matrix2D`, `JacobiMatrixSolver`, `NewtonRaphson`, norms |
| `core/src/main/kotlin/ru/nstu/isma/intg/core/simulation/HsmSimulationModel.kt` | HSM → `SimulationModel` adapter |
| `cli/src/main/kotlin/ru/nstu/isma/runner/SimulationRunner.kt` | Runner driver (load model → load method → integrate) |
| `cli/src/main/kotlin/ru/nstu/isma/runner/ResultWriter.kt` | Binary result stream |
| `tests/legacy_models.py` | Verification against legacy models (criteria C5–C8) |
