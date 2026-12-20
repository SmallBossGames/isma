# CLI and Verification

## Runner CLI contract

`simulation-runner-cli` (module `isma-solver:cli`). Flags are a UI contract —
do not rename or remove:

| Option | Required | Meaning |
|---|---|---|
| `--model <file>` | yes | compiled `.class` model |
| `--start <t>` | yes | initial time |
| `--end <t>` | yes | final time |
| `--step <h>` | yes | initial step (must be > 0) |
| `--method <name>` | yes | method name (see [03-methods.md](03-methods.md)) |
| `--accuracy <a>` | no | target local error norm (default 0) |
| `--accuracy-enabled` | no | flag: accuracy control on |
| `--stability-enabled` | no | flag: stability control on |
| `--gamma <g>` | no | reserved (event-detection tuning) |
| `--low-border <b>` | no | minimum step near events |
| `--list-methods` | — | print method names, one per line, and exit |

Exit codes: `0` on success (and on a clean cancellation), `1` on failure
(error message on stderr: `simulation-runner: <message>`). The result binary
goes to stdout.

> The Rust native runner `simulation-runner-native` (`rust/isma-runner`)
> mirrors this contract exactly — same flags, same stdout format, same exit
> codes; only `--model` differs (a Model-ABI-v1 cdylib produced by
> `lisma-compiler-cli --target native`, not a `.class`). Contract reference:
> [06-native-runner.md](06-native-runner.md).

## Result binary format

ISMA exchange format (a UI contract):

```
header:  short columnCount
         per column: short nameLen + nameLen UTF-8 bytes
rows:    columnCount big-endian doubles per row
```

Column layout (`ResultColumnLayout`, derived from the compiled model's
`DaeSystem` — equation names and order baked in at compile time):

1. `TIME`
2. `DE_<i>[-<code>]` — one per differential equation (state values). Note: the
   compiler adds a `TIME` differential equation to the system, so the DE
   count is one more than the model's variables.
3. `AE_<i>[-<code>]` — one per algebraic equation
4. `f<i>` — one per differential equation (differential RHS)

The header is flushed before the first row; rows are buffered and flushed as
the buffer fills, so a reader consumes rows incrementally and derives
progress from the TIME column.

## Build

```bash
./gradlew build -x test                                        # JVM modules (runner etc.)
(cd rust/lisma && cargo build --release)                       # Rust compiler CLI (--target native needs rustc: ISMA_RUSTC wins)
(cd rust/isma-runner && cargo build --release)                 # native runner
./gradlew :isma-solver:cli:installDist                         # runner CLI distribution
```

Binaries:
- Rust compiler CLI: `rust/lisma/target/release/lisma-compiler-cli`
  (bundled at `build/bundle/lisma-compiler-cli-app/bin/lisma-compiler-cli`)
- `isma-solver/cli/build/install/simulation-runner-cli/`
- Native runner: `rust/isma-runner/target/release/simulation-runner-native`
  (bundled at `build/bundle/simulation-runner-native-app/bin/simulation-runner-native`)

## Verification: `e2e-tests`

End-to-end suite over the converted legacy model corpus (36 models × every
method the runner exposes, part of the root Gradle build): each model is
compiled with the compiler CLI, simulated to completion with every method,
and each method's final state is checked against the per-column median of
all methods within `atol + rtol · max(|median|, |value|)`. Per-model run
parameters, tolerances, excluded models and their rationale:
`e2e-tests/src/test/kotlin/ru/nstu/isma/e2e/ModelManifest.kt`; harness
details (corpus provenance, calibration, how to run):
[e2e-tests/README.md](../../e2e-tests/README.md).

```bash
./.ci-cd/build-bundle.sh   # or export ISMA_COMPILER_CLI / ISMA_RUNNER_CLI
./gradlew :e2e-tests:test
```

The suite carries a native lane as well (`NativeModelsE2eTest`): the same
corpus driven through `--target native` + `simulation-runner-native`, gated
on native cross-method agreement, cross-backend agreement within the manifest
tolerances, and SIGTERM cancellation. Tool resolution:
`ISMA_RUNNER_NATIVE_CLI` / `ISMA_COMPILER_CLI`, then local cargo builds, then
the bundle. Details: [06-native-runner.md](06-native-runner.md#verification).

## Known gaps

- `eventGamma` is accepted but unused (bisection instead of linear
  prediction).
- `||`-guarded transitions (event group rule `MAX`) are approximated by the
  earliest atomic crossing (`stickSlip2` uses them and is covered by e2e).
- Radau 5 Newton divergence throws after 10 step-halving retries instead of
  running forever (the source had no cap).
