# ISMA CLI e2e tests

End-to-end tests for the ISMA out-of-process toolchain: `lisma-compiler-cli`
\+ `simulation-runner-cli`, exercised against the legacy model corpus. Part
of the root Gradle build as the `:e2e-tests` module (shared version catalog;
no separate wrapper). Because the tests drive the pre-built bundle CLIs, the
module requires `build/bundle/` (see Prerequisites).

## What is verified

For every model in `models/` and every integration method the runner exposes
via `--list-methods`:

1. the model compiles with the bundle compiler CLI (exit 0, `.class` written);
2. the runner CLI simulates it to completion (exit 0, result stream parses,
   first `TIME` = start, last `TIME` = end, all states finite);
3. **cross-method agreement**: every method's final state agrees with the
   per-column median of all methods within
   `atol + rtol · max(|median|, |value|)` (see `ModelManifest.kt`).

Only successful runs are covered — failure/diagnostic paths are out of scope.

## Prerequisites

A built bundle (or env-var overrides):

```bash
./.ci-cd/build-bundle.sh                          # from the repo root
# or point at pre-built binaries directly:
export ISMA_COMPILER_CLI=/path/to/lisma-compiler-cli
export ISMA_RUNNER_CLI=/path/to/simulation-runner-cli
```

The locators resolve, in order: `ISMA_COMPILER_CLI` / `ISMA_RUNNER_CLI` env
vars, then `build/bundle/...` found by walking up from the test working
directory (repo-root convention, same as `run-ui.sh`).

## Compiler cutover (Rust)

Since 2026-12 the bundled compiler CLI is the **Rust** `lisma-compiler-cli`
(`rust/lisma/crates/lisma-compiler-cli`; `.ci-cd/build-bundle.*` cargo-builds
it into `build/bundle/lisma-compiler-cli-app/bin/`). This suite therefore
passes with the Rust compiler by default — no env vars needed; the runner
stays the Kotlin/Gradle `simulation-runner-cli`. To drive a specific Rust
binary explicitly:

```bash
export ISMA_COMPILER_CLI=$PWD/rust/lisma/target/release/lisma-compiler-cli
```

**Transition-only differential gates** (while the Kotlin compiler CLI still
existed, i.e. before the seven Kotlin modules were deleted): the two-compiler
comparisons in the Rust workspace proved the Rust chain equivalent to the
Kotlin one —

- `rust/lisma/crates/lisma-backend-jvm/tests/differential.rs` — every corpus
  model compiled through the full Rust chain vs the Kotlin-compiled `.class`
  from the pre-cutover bundle, both run through the unchanged
  `simulation-runner-cli`; result streams byte-identical (36/36).
- `rust/lisma/crates/lisma-compiler-cli/tests/differential.rs` — CLI contract
  (stdout bytes, exit codes, diagnostics) vs the Kotlin CLI.

Both are run with
`(cd rust/lisma && cargo test --release -p <crate> --test differential)`
while a Kotlin CLI reference exists (`ISMA_KOTLIN_COMPILER_CLI` or a
pre-cutover bundle / `installDist` walk-up); after the deletion they have no
Kotlin reference left and are retired (the frozen goldens and this e2e suite
carry the parity guarantee going forward).

## Native lane (Rust backend + runner)

`NativeModelsE2eTest` is a second lane over the same corpus and manifest run
parameters, driven through the native toolchain — `lisma-compiler-cli
--target native` (cdylib artifact) + `simulation-runner-native` (dlopen
runner; its CLI contract is mirrored from the JVM runner, so the same
`RunnerCli` adapter drives it). It verifies:

1. **native cross-method agreement** — every model simulated with every
   method on the native runner; the same per-column median rule as above
   (`AgreementRule.kt`, shared by both lanes);
2. **cross-backend agreement** — every model compiled by both backends and
   simulated by both runners; JVM and native finals pooled per column under
   the same rule (labeled `<method> [jvm]` / `<method> [native]`). This is
   the semantic gate for "no behavior loss" — bit-exactness is not promised
   across backends (glibc libm vs JVM `Math` differ at ulp level), the
   manifest tolerances are the bar;
3. **cancellation** — SIGTERM mid-run exits 0 with a valid partial stream
   (header + complete rows, TIME strictly increasing, run cut short).

Hybrid/event cases (sedlo, stickSlip2, 2tanks, ball, 2masses) are covered
like the rest of the corpus: transition timing and event columns fall under
the per-column rule.

Tool resolution for the lane (env var wins, then the local cargo release
build, then the bundle; when the pair cannot be resolved the lane skips
cleanly with a message, leaving the JVM lane unaffected):

```bash
export ISMA_RUNNER_NATIVE_CLI=/path/to/simulation-runner-native
# compiler: ISMA_COMPILER_CLI — same binary as the JVM lane, --target
# selects the backend (default jvm; native is additive)
```

The local build deliberately precedes the bundle: a bundle snapshot can
predate `--target native` — such a compiler CLI ignores the flag and
silently emits a `.class`, which `CompilerCli` rejects by PK magic — and the
lane needs a compiler/runner pair consistent with the current artifact ABI.

**Runtime**: the lane roughly doubles runner-side work — 36 models × 10
methods native runs plus 36 × 10 JVM runs for cross-backend — and adds 72
compiles (rustc + javac per model, cached per suite run). Measured
sequential wall time: ~6.5 min for the native lane alone; the full suite
(both lanes) grows from ~5 min to ~11 min.

## Running

```bash
./gradlew :e2e-tests:test         # from the repo root
```

The test matrix size is printed in the test output
(`e2e matrix: N models x M methods = N*M simulation runs`).

## Model corpus

Provenance: `docs/legacy/examples/models-isma-2016/` (legacy ISMA
2015–2016 `.txt` model sources). Files were copied verbatim with one
mechanical rewrite:

```
<var> (0) = <value>   →   <var>(t0) = <value>
```

(required by the pre-fix compiler grammar; the current grammar accepts both
forms — the rewrite is kept for corpus uniformity).

No semantic edits. `ModelManifest.ALL` is the authoritative list; the test
suite fails if the directory and the manifest disagree in either direction.

### Excluded legacy models

Pre-existing toolchain defects or mathematical impossibilities — evidence
collected 2026-12 by scanning every converted legacy model against the
bundle CLIs (see `ModelManifest.kt` for the same table):

| Model | Reason |
|---|---|
| `Ex11` | Robertson-type chemistry, \|λ\|≈1e8: explicit methods need h ≲ 1e-8 (~1e8 steps/run, GB-scale result streams); only 3/10 methods complete at any feasible step |
| `2Ex4` | y4/y5 block has a positive real eigenvalue ≈ +1e7 → growth e^(10^7·t), overflows IEEE double at t ≈ 7e-5; unsimulatable at any meaningful horizon |
| `2Ex5` | y4/y5 block has a growing oscillatory mode e^(1000·t) → overflows IEEE double at t ≈ 0.7 (legacy t_k=1.0 unsimulatable in double); Radau 5's Newton iteration reports divergence near the overflow horizon. Same class as `2Ex4` |
| `shassi` | model defect, not a toolchain defect: stroke s passes the pressure singularity s = Ω₀₁/F ≈ 0.0605 → p = p01/pow(1 − s·F/Ω₀₁, 1.2) = pow(negative, 1.2) = NaN at t ≈ 0.169; no state guard fires to prevent the over-compression. Its original exclusion reason (compiler AE codegen) is fixed — it compiles and integrates correctly up to the model's own singularity, whose ~7× phase amplification defeats cross-method agreement even before the NaN |

## Runge-Kutta 2-3 — fixed-step defect (fixed 2026-12)

RK2-3 used to emit **all-zero states in fixed-step mode** on every model
with a nonzero solution: `Rk23Method.runStep` computed the next state `yNext`
only inside the `if (params.accuracyEnabled)` branch. Fixed in
`isma-solver/lib/rk23`: the third-order update is now computed unconditionally
after the retry loop. All ten methods run fixed-step; no special mode remains.
Other production defects found by this suite and fixed the same way: compiler
AE codegen (`a.getValue(..)` — 2tanks/shassi/redplot), grammar `(0)` initial
conditions (ozone), FDM boundary NPE + shared-expression mutation (ozone),
65535-byte string-constant limit in generated classes (ozone), solver event
deadlock on chattering guards (stickSlip2), Radau 5 Newton matrix diagonal
(2Ex5-class stiff models).

## Methodology

- **Fixed step, accuracy control off on purpose**. With
  step adaptation, methods whose steps grow (clamped ×5/step) can jump over
  short-lived event horizons — observed with `Radau 5` and `Runge-Kutta 3-1`
  missing the ball bounce — which would compare different trajectories, not
  different truncation errors. A fixed identical grid puts every method on
  the same footing; remaining deviations are pure discretization error.
- **Run parameters**: horizons from each model's legacy header comments
  (`// t_k = ..`); models without comments use the horizons of the legacy
  verification suite (the former `isma-solver/tests/legacy_models.py` Python
  harness, since removed; its horizons are preserved in the manifest). Exception:
  `2Ex3` uses t=0.2 instead of its legacy t_k=1 (its growth mode e^(1000·t)
  overflows IEEE double at t≈0.3; at t=0.2 all ten methods complete).
  Models added after the 2026-12 fixes (2tanks, redplot, stickSlip2, ozone)
  have no legacy hints; their horizons were chosen to cover the models' own
  event/transition structure and calibrated empirically (table below).
- **Tolerances**: cross-method agreement against the per-column median,
  `|v - median| <= atol + rtol · max(|median|, |value|)`, defaults
  `atol = 1e-3`, `rtol = 5e-2`. The median is robust to a single outlier;
  the mixed absolute/relative bound covers decaying solutions (values → ~0,
  where relative error is meaningless) and oscillatory phase drift.

## Tolerance calibration

Per-model steps were calibrated empirically (2026-12 probe runs over all
methods): at the step below, the worst
cross-method deviation of every corpus model fits the default tolerance
(`atol=1e-3`, `rtol=5e-2`) — no per-model tolerance overrides were needed.
Steps deviating from the legacy `h_0` hints are marked ⚙ (calibrated).

| Model | horizon | step | note |
|---|---|---|---|
| Ex1 | [0, 1] | 0.01 | stiff decay; values → ~0, atol governs |
| Ex2, Ex3* | [0, 1] | 0.01 / 0.001⚙ | |
| Ex4 | [0, 50] | 0.00029 | legacy hint |
| Ex5 | [0, 20] | 1e-5⚙ | stiff; explicit methods unstable above |
| Ex6 | [0, 200] | 0.017 | legacy hint |
| Ex7 | [0, 100] | 1e-4⚙ | |
| Ex8 | [0, 500] | 0.02 | |
| Ex9 | [0, 20] | 0.05 | values near 0, atol governs |
| Ex10 | [0, 20] | 0.0005 | legacy hint (5·10⁻⁴) |
| Ex12 | [0, 10] | 0.01 | |
| Ex13 | [0, 20] | 0.0002⚙ | Lotka oscillator; phase drift at legacy-scale steps |
| Ex14 | [0, 1] | 0.0068 | legacy hint (6.8·10⁻³); atol governs |
| Ex15 | [0, 0.1] | 0.001 | |
| Ex16, Ex17, Ex23, Ex24 | [0, 20] | 0.01 | |
| Ex18 | [0, 20] | 1e-5⚙ | Kepler orbit (e=0.1), ~3.2 revolutions; first-order phase error |
| Ex19 | [0, 20] | 0.004⚙ | |
| Ex20 | [0, 20] | 0.0001⚙ | van der Pol μ=1 |
| Ex21 | [0, 0.5] | 1e-5⚙ | growth modes e^(60t); Implicit Euler amplitude error |
| Ex22 | [0, 1] | 1e-5⚙ | |
| Ex25 | [0, 4] | 0.0005⚙ | |
| 2Ex1 | [0, 1] | 1e-6⚙ | growing oscillatory modes e^(100t) (~1e43); phase agreement |
| 2Ex2, 2Ex6 | [0, 1] | 1e-4 | |
| 2Ex3 | [0, 0.2] | 1e-7⚙ | shortened horizon (overflow); y4/y5 phase agreement |
| ball | [0, 4] | 0.002⚙ | bounce event timing |
| 2masses | [0, 6] | 0.002⚙ | collision event timing |
| sedlo | [0, 12] | 0.001⚙ | at legacy h=0.01 Euler misses the first transition |
| 2equations | [0, 200] | 0.0003⚙ | van der Pol μ=100 relaxation oscillation |
| 2tanks | [0, 100] | 0.01⚙ | valve switches at TIME=60/85; horizon covers both |
| stickSlip2 | [0, 10] | 0.001⚙ | stick-slip chattering guard; h=0.01 deviates ~0.15 |
| redplot | [0, 10] | 0.001⚙ | no initial conditions (all default 0); h=0.01 deviates ~0.13 |
| ozone | [0, 100] | 0.05⚙ | PDE (FDM 5×5, 120 cols); explicit stability limit h≲0.25; full 12h horizon exceeds per-run timeout |

\* Ex3 legacy hint h_0=0.01; calibrated down to 0.001 for Euler-phase agreement.

## Layout

```
e2e-tests/
├── build.gradle.kts             # module build (root catalog; Kotlin JVM + JUnit 5)
├── models/*.lisma                           # converted legacy corpus (36 models)
└── src/test/kotlin/ru/nstu/isma/e2e/
    ├── CliLocator.kt            # env-var / bundle / local-build script resolution
    ├── CompilerCli.kt           # compiler CLI adapter (stdin source, --out artifact, --target)
    ├── RunnerCli.kt             # runner CLI adapter (--list-methods, flags, stdout binary)
    ├── ResultBinary.kt          # ISMA exchange binary format parser (streaming)
    ├── AgreementRule.kt         # per-column median agreement rule (both lanes)
    ├── ModelManifest.kt         # corpus + run parameters + tolerances (with rationale)
    ├── LegacyModelsE2eTest.kt   # the JVM-lane e2e suite
    └── NativeModelsE2eTest.kt   # the native lane (cross-method + cross-backend + cancellation)
```