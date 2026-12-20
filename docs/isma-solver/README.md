# isma-solver

Numerical simulation engine for compiled LISMA models: integration methods as
pluggable libraries, a thin simulation runner CLI, and the HSM model adapter.
Two runners ship: the JVM `simulation-runner-cli` (this module tree) and its
Rust twin `simulation-runner-native` (`rust/isma-runner`, [06-native-runner.md](06-native-runner.md)) —
same CLI contract, same result stream, Model-ABI-v1 artifacts.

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
| [06-native-runner.md](06-native-runner.md) | Native runner (`simulation-runner-native`, Rust): CLI mirror, Model ABI v1, dual-backend selection, cancellation |

## Quick start

```bash
# Build everything (no tests)
./gradlew build -x test

# Build the Rust compiler CLI + install the runner CLI distribution
(cd rust/lisma && cargo build --release)
./gradlew :isma-solver:cli:installDist

# Compile a LISMA model (Rust compiler CLI)
cat model.lisma | rust/lisma/target/release/lisma-compiler-cli --out /tmp/model.class

# Run a simulation (result binary on stdout)
isma-solver/cli/build/install/simulation-runner-cli/bin/simulation-runner-cli \
  --model /tmp/model.class --start 0 --end 1 --step 0.01 \
  --method "Runge-Kutta-Fehlberg" --accuracy 1e-4 --accuracy-enabled

# List available methods
isma-solver/cli/build/install/simulation-runner-cli/bin/simulation-runner-cli --list-methods

# Native chain (Rust twin): compile to a Model-ABI-v1 cdylib, run with the native runner
(cd rust/isma-runner && cargo build --release)
cat model.lisma | rust/lisma/target/release/lisma-compiler-cli --target native --out /tmp/model.so
rust/isma-runner/target/release/simulation-runner-native \
  --model /tmp/model.so --start 0 --end 1 --step 0.01 --method Euler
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
