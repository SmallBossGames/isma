# Native Runner (Rust)

## Purpose

`simulation-runner-native` is the native twin of the JVM simulation runner
([`simulation-runner-cli`](05-cli-and-verification.md)): it loads a compiled
model artifact — a Model-ABI-v1 cdylib produced by `lisma-compiler-cli
--target native` (`rust/lisma/crates/lisma-backend-rust`) — runs the
numerical simulation through statically registered methods, and streams the
result to stdout in the ISMA exchange binary format. Its CLI contract is a
mirror of the JVM runner's (same flags, same stdout format, same exit codes);
only `--model` differs — it takes the native artifact instead of a `.class`.
The UI facade can therefore switch tools without changing argument plumbing.

The native chain exists for per-step overhead and process-start cost: one FFI
call per RHS evaluation (vs one virtual call per equation on the JVM side),
runner-owned state buffers, zero steady-state allocation in the loop, no JIT
warmup and no GC pauses for short runs. The JVM runner stays as the second
backend, unchanged.

## Module structure

```text
rust/isma-runner/                      cargo workspace (built from this repo)
└── crates/
    ├── simulation-api/                method traits + Model ABI v1 spec
    │   ├── abi.rs                     ABI v1: the 12 exports + calling conventions
    │   ├── method.rs                  IntegrationMethod / factory traits
    │   ├── model.rs                   SimulationModel contract
    │   ├── params.rs                  IntegrationParams defaults
    │   ├── event_crossing.rs          shared event-crossing search
    │   └── features.rs                MethodFeature
    ├── simulation-methods/            shared RK framework + numeric core
    │   ├── rk/                        RK step framework (stages, accuracy, stability)
    │   ├── numerics/                  Newton/Jacobi/matrix/norms
    │   ├── jvm_math.rs                JVM `Math` parity helpers
    │   └── methods/                   the ten methods + static registry
    └── simulation-runner/             the binary: simulation-runner-native
        ├── main.rs                    CLI entry, --list-methods, fail()
        ├── params.rs                  RunnerParams (JVM-shaped arg parse)
        ├── cancel.rs                  SIGTERM/SIGINT → cancellation flag
        ├── loader.rs                  dlopen loader over the Model ABI v1
        ├── model.rs                   NativeModel (ABI → SimulationModel)
        ├── layout.rs                  ResultColumnLayout (column names)
        ├── writer.rs                  ISMA exchange-format stream
        └── runner.rs                  load → method → drive → stream
```

The producer side lives in the compiler workspace:
`rust/lisma/crates/lisma-backend-rust/` (HSM → Rust source → `rustc` →
cdylib; sibling of `lisma-backend-jvm`).

```mermaid
flowchart LR
    SRC[LISMA source] --> CLI[lisma-compiler-cli<br/>--target native]
    CLI --> EM[lisma-backend-rust<br/>HSM → Rust source]
    EM --> RUSTC[rustc<br/>cdylib, opt-level=2]
    RUSTC --> LIB[model .so/.dylib/.dll]
    LIB --> RUN[simulation-runner-native<br/>dlopen + ABI v1]
    RUN --> OUT[ISMA exchange binary<br/>on stdout]

    classDef tool fill:#e1f5fe,stroke:#0288d1,stroke-width:2px
    classDef artifact fill:#fff3e0,stroke:#f57c00,stroke-width:2px
    class CLI,EM,RUSTC,RUN tool
    class LIB,OUT artifact
```

## Dual-backend selection

The backend is selected at compile time (`--target`) and consumed by
pairing the artifact with its runner:

| | JVM backend (default) | Native backend |
|---|---|---|
| Compiler invocation | `lisma-compiler-cli` (no `--target`, or `--target jvm`) | `lisma-compiler-cli --target native` |
| Backend crate | `rust/lisma/crates/lisma-backend-jvm` | `rust/lisma/crates/lisma-backend-rust` |
| Artifact | `.class` bytes (stdout or `--out`) | Model-ABI-v1 cdylib (stdout or `--out`) |
| Compile-time tool | `javac` (`ISMA_JAVAC` wins, else walk-up default) | `rustc` (`ISMA_RUSTC` wins, else `rustc` on `PATH`) |
| Runner | `simulation-runner-cli` (JVM, `isma-solver:cli`) | `simulation-runner-native` (Rust, `rust/isma-runner`) |
| Runner `--model` | `.class` path | cdylib path |

`--target` is purely additive: the default invocation (no `--target`) is
unchanged and byte-identical to the frozen contract. Both runners ship in the
bundle (`simulation-runner-cli-app`, `simulation-runner-native-app`); both
artifacts are host-platform by design, and bundles are per-OS. The bundle
launcher wires the native runner as `ISMA_RUNNER_NATIVE` (bare name per the
UI tool-resolution convention) and `ISMA_RUNNER_NATIVE_CLI` (the e2e
native-lane locator name); see `AGENTS.md` «Bundle».

## Runner CLI contract (mirror of the JVM runner)

Flags are the same UI contract as
[05-cli-and-verification.md](05-cli-and-verification.md) — do not rename or
remove; `simulation-runner-native` accepts exactly these:

| Option | Required | Meaning |
|---|---|---|
| `--model <file>` | yes | compiled model artifact (native cdylib, not `.class`) |
| `--start <t>` | yes | initial time |
| `--end <t>` | yes | final time |
| `--step <h>` | yes | initial step (must be > 0) |
| `--method <name>` | yes | method name (the ten registry names below) |
| `--accuracy <a>` | no | target local error norm (default 0) |
| `--accuracy-enabled` | no | flag: accuracy control on |
| `--stability-enabled` | no | flag: stability control on |
| `--gamma <g>` | no | reserved (event-detection tuning; accepted, unused) |
| `--low-border <b>` | no | minimum step near events |
| `--list-methods` | — | print method names, one per line, and exit 0 |

Exit codes: `0` on success **and on clean cancellation**, `1` on failure
(error message on stderr: `simulation-runner: <message>`). The result binary
goes to stdout. Parse order and error messages mirror the JVM exactly
(`Missing required option --<name>`, `Option --step must be positive`,
`Unknown option: <arg>`, `For input string: "<value>"`); `--list-methods` is
checked before parsing and wins over every other argument.

Method names (static registry, `simulation-methods/src/methods/registry.rs`;
the emission order is the JVM `--list-methods` order, lexicographic):

```text
Euler
Implicit Euler
MK 2-2
Radau 5
Runge-Kutta 2
Runge-Kutta 2-3
Runge-Kutta 3
Runge-Kutta 3-1
Runge-Kutta-Fehlberg
Runge-Kutta-Merson
```

Contract notes:

- The JVM's slf4j "Running simulation: …" info log is **not** mirrored — it
  is not part of the frozen stdout/stderr contract.
- Deviation (exotic inputs only): the Rust `f64` parser accepts `inf`/`NaN`
  forms and underscore digit separators; Java's `Double.parseDouble` accepts
  `f`/`d` suffixes and surrounding whitespace. Ordinary decimal inputs parse
  identically (`simulation-runner/src/params.rs` module docs).

## Result stream

Byte-identical semantics to the JVM runner's
[result binary format](05-cli-and-verification.md#result-binary-format) —
the UI's frozen parse contract:

```text
header:  big-endian i16 columnCount
         per column: big-endian i16 nameLen + nameLen UTF-8 bytes
rows:    columnCount big-endian f64 per row
```

Column layout (`simulation-runner/src/layout.rs` mirrors
`ResultColumnLayout`): `TIME`, then `DE_<i>[-<code>]` per differential
equation, then `AE_<i>[-<code>]` per algebraic equation, then `f<i>` per
differential equation (differential RHS). The header is flushed before the
first row; rows are buffered (`std::io::BufWriter`, 8 KiB default — matching
the JVM `BufferedOutputStream`), so readers consume rows incrementally and
derive progress from the TIME column.

## Model ABI v1

The artifact contract between `lisma-backend-rust` (producer) and the native
runner (consumer). Spec: `rust/isma-runner/crates/simulation-api/src/abi.rs`;
loader: `simulation-runner/src/loader.rs`. Twelve exports, flat C only —
fixed-width integers, `usize` sizes/indices, NUL-terminated strings; **no
structs or Rust types cross the boundary**:

| Export | Signature | Role |
|---|---|---|
| `isma_abi_version` | `() → u32` | returns `ABI_VERSION` (1); the runner rejects mismatches at load |
| `isma_y_len` | `() → usize` | state dimension (TIME slot included); must equal `de_count` |
| `isma_de_count` | `() → usize` | differential equation count |
| `isma_ae_count` | `() → usize` | algebraic equation count |
| `isma_de_code` | `(i) → const char*` | baked NUL-terminated DE name (pointer into the data section) |
| `isma_ae_code` | `(i) → const char*` | baked NUL-terminated AE name |
| `isma_initial` | `(t_start, *mut f64 out)` | initial state; `TIME = t_start` |
| `isma_rhs` | `(*const f64 y, *mut f64 rhs_out)` | `rhs_out = [de(n_de) \| ae(n_ae)]`, active equation set; AE part first, then DE part with rhs visibility (calcmodel `calculateRhs` order) |
| `isma_check_transition` | `(*mut f64 y) → i32` | single-call JVM semantics: recompute rhs → guards → initial-value setters on `y` → patch the active equation set → advance state; returns the new state index, or -1 |
| `isma_event_count` | `() → usize` | current state's guards × event functions |
| `isma_event` | `(i, *const f64 y) → f64` | event value; the library recomputes rhs internally |
| `isma_event_rule` | `(i) → i32` | `StepChoiceRule` of the owning guard: NONE=0, MIN=1, MAX=2 |

Invariants (each forced by the JVM sources):

- **No serialized-HSM blob**: column names, counts and equation codes are
  baked into the cdylib's data section and queried through exports.
- **Runner-owned buffers**: `y`/`out`/`rhs_out` point into runner-allocated
  memory; nothing is allocated across the boundary.
- **rhs recomputed inside** `isma_check_transition` and `isma_event` (the JVM
  does `calculateRhs(y)` at both points; the runner-side rhs is stale by then).
- **One model per process**; integration single-threaded (the library may keep
  the active equation set and current state internally).
- Index preconditions (`i` below the corresponding count); the runner never
  violates them.

## Cancellation

`simulation-runner/src/cancel.rs` intercepts SIGTERM/SIGINT and flips a
cancellation flag (the JVM shutdown hook's counterpart); the integration loop
polls it per step, stops cleanly, and the run **exits 0 with a valid partial
stream** (header + complete rows, TIME monotone, run cut short). The e2e lane
gates this (`NativeModelsE2eTest.sigtermMidRunExitsZeroWithValidPartialStream`).

## Error mapping

Every failure prints `simulation-runner: <message>` on stderr and exits 1; a
load failure prints **no header** (the writer starts at the first row-buffer
write). Clean cancellation exits 0.

| Failure | stderr message | Exit |
|---|---|---|
| Artifact missing / not loadable | `dlopen <path>: <os error>` | 1 |
| Export missing | `dlsym <name> from <path>: <os error>` | 1 |
| ABI version mismatch | `ABI version mismatch: artifact reports <v>, expected 1` | 1 |
| `y_len`/`de_count` inconsistency | `artifact y_len <n> does not match de_count <m>` | 1 |
| Unknown method name | `Unknown integration method: <name>` | 1 |
| Usage errors (missing/unknown/negative) | JVM-shaped text (see CLI contract above) | 1 |
| Clean cancellation (SIGTERM/SIGINT) | none — valid partial stream on stdout | 0 |

A panicking artifact never crashes the runner: every export call is wrapped
(`catch_unwind`), and the caught payload is reported as a failed simulation
with the same stderr shape.

## Build, bundle, toolchain

```bash
(cd rust/isma-runner && cargo build --release)   # target/release/simulation-runner-native
(cd rust/isma-runner && cargo test --release)    # contract + numeric + method tests
```

The bundle (`.ci-cd/build-bundle.sh` / `.ps1`) cargo-builds the workspace and
stages `build/bundle/simulation-runner-native-app/bin/simulation-runner-native`;
the launchers wire `ISMA_RUNNER_NATIVE` + `ISMA_RUNNER_NATIVE_CLI` to it.

**Native compiles need a Rust toolchain at compile time** — the same class of
requirement as the JDK for JVM compiles. `lisma-backend-rust` emits a single
std-only Rust source and invokes `rustc --edition 2021 -C opt-level=2
--crate-type cdylib`; resolution: `ISMA_RUSTC` wins, else `rustc` on `PATH`.
Absent rustc fails the compile with a `lisma-compiler-cli:`-prefixed stderr
error. The cdylib's extension is platform-specific (`.so`/`.dylib`/`.dll`) —
native artifacts are host-platform by design, like every binary in the
per-OS bundle.

## Verification

The e2e native lane (`e2e-tests`, class `NativeModelsE2eTest`) runs the same
36-model corpus and manifest parameters as the JVM lane through the native
chain (`--target native` compile + `simulation-runner-native`):

1. **Native cross-method agreement** — the JVM lane's per-column median rule
   (`atol + rtol·max(|median|, |value|)`) applied to native streams
   (36 models × 10 methods).
2. **Cross-backend agreement** — every model compiled by both backends and
   simulated by both runners; JVM and native finals pooled per column under
   the same rule. This is the semantic gate for "no behavior loss";
   bit-exactness is **not** promised across backends (glibc libm vs JVM
   `Math` differ at ulp level for `pow`/`exp`/`log`) — the manifest
   tolerances are the bar.
3. **Cancellation** — SIGTERM mid-run exits 0 with a valid partial stream.

```bash
./gradlew :e2e-tests:test --tests "*NativeModelsE2eTest*"
# or the full suite (both lanes): ./gradlew :e2e-tests:test
```

Tool resolution for the lane (`e2e-tests` `CliLocator`): `ISMA_RUNNER_NATIVE_CLI`
/ `ISMA_COMPILER_CLI` env vars win, then the local cargo release builds, then
the bundle paths (`build/bundle/simulation-runner-native-app/bin/…`,
`build/bundle/lisma-compiler-cli-app/bin/…`); a miss yields a clean lane skip
(the JVM lane keeps its hard requirement). The local build deliberately
precedes the bundle: a bundle snapshot can predate `--target native` — such a
compiler ignores the flag and silently emits a `.class`.

## Known gaps (ported from the JVM runner)

Ported faithfully, quirks included (same list as
[05-cli-and-verification.md](05-cli-and-verification.md#known-gaps)):

- `--gamma` (`eventGamma`) is accepted but unused — event search is bisection,
  not linear prediction.
- `||`-guarded transitions (event group rule `MAX`) are approximated by the
  earliest atomic crossing (`stickSlip2` uses them; covered by e2e).
- Radau 5 Newton divergence is capped at 10 step-halving retries instead of
  running forever.

Plus the native-side deviations documented above: the exotic-`f64` parse
surface and the dropped slf4j info log.