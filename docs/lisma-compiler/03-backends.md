# Backends

Two codegen backends consume the HSM IR and emit the artifact the runners
load. Both expose the same two entry points and the same diagnostic shape, so
the CLI dispatches between them without special-casing:

| entry point | contract |
|---|---|
| `generate(&hsm, &config) -> Result<Vec<u8>, Vec<Diagnostic>>` | full pipeline: render the source, invoke the toolchain subprocess, return the artifact bytes |
| `generate_source(&hsm) -> Result<String, Vec<Diagnostic>>` | rendering only — no subprocess, no configuration, no filesystem access (golden tests, inspection) |

`Diagnostic` in both backends is positionless (`row = col = -1`, rendered
`-1:-1:message`): backend failures are internal codegen/toolchain problems
with no LISMA source position.

```mermaid
flowchart LR
    IR["Hsm (lisma-hsm)"] --> BJ["lisma-backend-jvm<br/>builder → Java source"]
    IR --> BR["lisma-backend-rust<br/>builder → Rust source"]
    BJ --> JC["javac subprocess<br/>(calcmodel classpath)"]
    BR --> RC["rustc subprocess<br/>(std-only, cdylib)"]
    JC --> CLS[".class bytes"]
    RC --> SO["cdylib bytes"]
```

## lisma-backend-jvm

HSM → Java source → `javac` → `.class`. The first pluggable backend of the
toolchain: the emitted class is self-contained and the **existing** JVM
runner (`LismaModelRuntime` + `simulation-runner-cli`) loads and simulates
it unchanged. Crate detail:
[`rust/lisma/crates/lisma-backend-jvm/README.md`](../../rust/lisma/crates/lisma-backend-jvm/README.md).

### The emitted class contract

The emitted class is
`ru.nstu.isma.core.simulation.controller.AnalyzedHybridSystem`
(`GENERATED_PACKAGE_NAME` / `GENERATED_CLASS_NAME` — the fully-qualified name
`LismaModelRuntime` defines and instantiates), rendered by
`src/builder.rs` (port of `hsm-jvm`'s `AnalyzedHybridSystemClassBuilder`,
byte-faithful to the reference template including its idiosyncratic
indentation — golden-stable):

```java
public class AnalyzedHybridSystem
        extends HybridSystem
        implements InitialStateProvider {
    public AnalyzedHybridSystem() { ... }        // no-arg constructor
    public double[] initialState(double startTime) { ... }
    // + the DaeSystem, state graph, guards/event groups, setters, pseudo states
}
```

- **No serialized HSM in the artifact.** Equations, transitions, guards with
  their event-function groups, the state graph and the initial conditions are
  all generated Java code. (The *old* Kotlin toolchain's generated class also
  carried a static `ismaHsmBytes()` method returning a serialized HSM; the
  current runtime does not read it and the Rust backend does not emit it —
  the class is the final model artifact.)
- `initialState(double startTime)` — every ODE initial condition baked in as
  a literal; the `TIME` variable's initial value equals `startTime`
  (preserving the `HSM.initTimeEquation` semantics the old runner applied).
- A `DaeSystem` — the differential + algebraic equations, **names and order
  baked in at compile time**. The runner derives the result-column layout
  from this `DaeSystem`; `Hsm::out()` is deliberately unused (empty by
  design), exactly as in the Kotlin pipeline. Column names follow the
  `DE_<i>-<code>` / `AE_<i>-<code>` array-code convention
  (`src/index_provider.rs`).
- The state graph: one state per HSM state, each with its own equations (the
  overrides `HybridSystem.addChanges` patches into the active system), the
  transitions out of it (as `Guard`s with `EventFunctionGroup`s) and its
  setters; plus the pseudo states (the synthetic `initPseudo` state holds the
  per-pseudo-state guards, `HybridSystem.INIT_PSEUDO_STATE`).
- **Imports are calcmodel + `java.util` only.** `javac` runs against a
  calcmodel-only classpath, so a successful compilation *is* the proof that
  the artifact links against nothing but calcmodel and the JDK — no deleted
  compiler-internal module is referenced.

The types the class links against
([`lisma-compiler/hsm-jvm-calcmodel/`](../../lisma-compiler/hsm-jvm-calcmodel)):
`HybridSystem`, `DaeSystem`, `DifferentialEquation`, `AlgebraicEquation`,
`DaeSystemChangeSet`, `HybridSystemChangeSet`, `Guard`, `EventFunction`,
`EventFunctionGroup`, `InitialStateProvider`, plus the JDK.

### The javac invocation

`src/javac.rs` — **`javac` as a subprocess**, not the Kotlin reference's
in-process compile:

1. write the source to a one-shot scratch directory as `AnalyzedHybridSystem.java`
   (javac requires the source file to be named after the public class);
2. run `javac -classpath <calcmodel entries> -d <scratch>/out <source>`
   (stdin closed);
3. read back `<scratch>/out/ru/nstu/isma/core/simulation/controller/AnalyzedHybridSystem.class`
   binary-safe; remove the scratch directory (best effort).

On failure, javac's output lines (stderr errors + stdout notes, blanks
dropped) become one `Diagnostic` each (`javac: <line>`). An empty calcmodel
classpath fails early with an actionable diagnostic (set
`ISMA_CALCMODEL_CLASSPATH`, or build the calcmodel module / bundle).

> The Kotlin reference compiled in-process via the system Java compiler and
> an in-memory file manager (`MemoryFileManager`). The Rust backend
> deliberately invokes `javac` as a subprocess instead: the CLI is already a
> separate process, and the contract keeps the backend dependency-free (no
> `java_tools` embedder, no JVM in the compiler).

### Configuration: javac and calcmodel

`src/config.rs` — `Config::resolve()`, the repo's `ISMA_`-prefixed env-var
pattern (env vars win):

| order | source | value |
|---|---|---|
| 1 | `ISMA_JAVAC` | the javac executable; default `javac` (resolved via `PATH` by the subprocess launch) |
| 2 | `ISMA_CALCMODEL_CLASSPATH` | path-separator-separated classpath entries (`env::split_paths`) |
| 3 | walk-up default (when 2 is unset) | from the current directory upward: `lisma-compiler/hsm-jvm-calcmodel/build/classes/java/main` (the Gradle module's compiled classes), then `build/bundle/lisma-compiler-cli-app/lib/` (the bundle's `hsm-jvm-calcmodel-*.jar` entries, sorted) |

When nothing resolves, the classpath stays empty and `generate` fails with
the actionable diagnostic above — the backend never shells out to Gradle and
stays headlessly testable (`generate_source` needs no configuration at all).
The bundle relies on these defaults: its launcher (`run-ui.sh`) runs from the
bundle directory, where the walk-up reaches the repo root and finds the
bundle's calcmodel jars at `build/bundle/lisma-compiler-cli-app/lib/` (or the
Gradle module's classes, if built); `javac` itself comes from `PATH`. The
bundle does **not** ship a JDK — a JDK must be present wherever the bundle's
compiler runs (`.ci-cd/build-bundle.sh` header). `ISMA_JAVAC` /
`ISMA_CALCMODEL_CLASSPATH` are the overrides for non-standard setups.

### Module map

| Kotlin reference | module | contents |
|---|---|---|
| `hsm-jvm/AnalyzedHybridSystemClassBuilder` | `builder` | the class-source renderer |
| `hsm-jvm/EquationIndexProvider` + `hsm-core/common/IndexProvider` | `index_provider` | DE/AE index assignment, array-code rendering |
| `hsm-core/common/HMExpressionBuilder` | `expression_builder` | IR expression → Java expression |
| `hsm-core/service/Infix2PolizConverter`, `Poliz2InfixConverter` | `converters` | expression-form converters |
| `hsm-core/events/HSMEventFunctionGroupEvaluator` | `events` | guard → event-function groups (De Morgan duality; the reference's silent no-op SLF4J warning on mixed logical operators is reproduced) |
| `hsm-jvm/SourceCodeCompiler` (in-process javac) | `javac` | the `javac` subprocess |
| — | `config` | javac/calcmodel resolution |
| — | `double` | Java-`Double.toString`-compatible `double` literals (shortest round-trip, `.0` on integral values, `E` notation outside `[1e-3, 1e7)`) |

### Reproduced reference quirks

Two behaviors of the Kotlin reference are reproduced deliberately because
the solver's event detection depends on them:

- **Shared comparison-operator mutation** (`events`): the reference
  translator filled comparison operators from a *static* per-code map, so
  every comparison operator of one code in an HSM was the same Java object;
  `evaluateAtomic` mutated it in place, so same-code atoms of one guard read
  each other's mutations. The value-semantic IR lost the object identity; a
  per-`evaluate` effective-code map reproduces it (pinned by the `sedlo`
  model).
- **Java `double` literal formatting** (`double`): emitted literals match
  Java's `Double.toString` output — byte-stable goldens and
  self-documenting source; both formats parse back to the same `f64`.

### Contract & order

Equation/`y[idx]`/column order follows the IR's **declaration order**.
Byte-parity with the old toolchain's `HashMap` order was dropped by decision
(2026-12): the class keeps its name, constructor and calcmodel links, so
artifacts from either toolchain stay loadable, and result streams are
self-describing. See
[01-architecture.md](01-architecture.md#byte-parity-dropped-by-decision-2026-12-declaration-order-wins).

### Tests

- `tests/differential.rs` — **corpus loadability**: all 36
  `e2e-tests/models/*.lisma` compiled through the full Rust chain
  (parse → translate → FDM-if-PDE → backend → `javac`) and each emitted
  `.class` loaded through the **unchanged** `LismaModelRuntime` and
  instantiated (proves the calcmodel/JDK-only link closure). Skips cleanly
  without the pre-built bundle; `ISMA_RUNNER_CLI` overrides the runner
  locator. See [05-testing.md](05-testing.md).
- `tests/golden_source.rs` — the emitted Java source pinned byte-for-byte
  for representative models (`Ex1`, `ball`, `sedlo`, `2equations`, `ozone`;
  `LISMA_UPDATE_GOLDEN=1` regenerates).

## lisma-backend-rust

HSM → Rust source → `rustc` → cdylib exporting the **Model ABI v1**. The
native sibling of `lisma-backend-jvm`: same IR in, native artifact out; same
module map (`builder`, `index_provider`, `expression_builder`, `converters`,
`events`, `rustc`↔`javac`, `config`, `double`).

### Scope

Full hybrid models: the state graph (states, guards, transitions, pseudo
states), the single-call `check_transition` and the per-state event functions
with their baked `StepChoiceRule`s. Single-state models are the trivial
automaton case — one state (`init`), no guards, no events — emitted through
the same machinery, inert. PDE models arrive FDM-converted, as in the JVM
backend.

### The emitted module & the ABI exports

The emitted source is a **single std-only Rust module** implementing the
frozen Model ABI v1
([`rust/isma-runner/crates/simulation-api/src/abi.rs`](../../rust/isma-runner/crates/simulation-api/src/abi.rs)).
There is no serialized HSM in the artifact — metadata (counts, equation codes
in declaration order) is baked into the data section, exactly as the ABI
requires. The cdylib carries **12 `#[no_mangle] extern "C"` exports**:

| export | signature | role |
|---|---|---|
| `isma_abi_version` | `() -> u32` | returns `ABI_VERSION` (1); the runner rejects mismatches at load |
| `isma_y_len` | `() -> usize` | state dimension (TIME slot included) |
| `isma_de_count` | `() -> usize` | differential-equation count |
| `isma_ae_count` | `() -> usize` | algebraic-equation count |
| `isma_de_code` | `(usize) -> *const c_char` | baked NUL-terminated DE name (`DE_<i>-<code>`), declaration order |
| `isma_ae_code` | `(usize) -> *const c_char` | baked NUL-terminated AE name (`AE_<i>-<code>`), declaration order |
| `isma_initial` | `(f64 t_start, *mut f64 out)` | `InitialStateProvider.initialState` semantics; TIME = `t_start` |
| `isma_rhs` | `(*const f64 y, *mut f64 rhs_out)` | `rhs_out = [de(n_de) \| ae(n_ae)]`; AE part first, then DE part with rhs visibility (the `HsmSimulationModel.calculateRhs` order) |
| `isma_check_transition` | `(*mut f64 y) -> i32` | the single-call JVM semantics: rhs recompute → guards → in-place y-setters → equation-set patch → state advance; returns the new state index, or `-1` when none fired |
| `isma_event_count` | `() -> usize` | the current state's guards × event functions |
| `isma_event` | `(usize, *const f64 y) -> f64` | event value; the library recomputes rhs internally (the runner-side rhs is stale by then) |
| `isma_event_rule` | `(usize) -> i32` | the `StepChoiceRule` of the owning guard |

Calling conventions (ABI spec): flat C only (fixed-width integers, `usize`
sizes/indices, NUL-terminated strings — no structs, nothing allocated across
the boundary); runner-owned buffers; the rhs is recomputed inside
`check_transition`/`event` because the JVM does the same at both points; one
model per process, single-threaded; index preconditions are the runner's
responsibility.

### Emission semantics (mirror of the JVM backend + calcmodel runtime)

- equation order follows the IR's declaration order — the same `y[idx]` /
  `DE_<i>-<code>` / `AE_<i>-<code>` layout `lisma-backend-jvm` bakes;
- each state's equation table holds only the equations its own variable table
  declares (the overrides `HybridSystem.addChanges` patches into the active
  system); the active set starts as the global (init state's) equations and
  is patched in place by `DaeSystemChangeSet.apply`'s slot semantics;
- setters apply to `y` in place in the JVM runner's iteration order of
  `changeSet.initialValueSetters` (ascending by state index);
- guards evaluate against the freshly recomputed rhs (`findFirst` on the
  current state's guards; every `initPseudo` guard fires); event functions
  read the **current** state's guards, exactly as
  `hybridSystem.currentState.guards` does;
- the rendering is deterministic — stable ordering, no timestamps or
  run-varying codes (pseudo states' generated UUID codes never surface; they
  are addressed by declaration-order index) — so the emitted source is
  golden-stable.

### The rustc invocation

`src/rustc.rs` — mirrors the `javac` module's shape: source written to a
one-shot scratch directory as `model.rs`, the tool runs against it, the
artifact is read back binary-safe, the scratch directory is removed.

```
rustc --edition 2021 -C opt-level=2 --crate-type cdylib -o model.<DLL_EXTENSION> model.rs
```

- the flags are pinned (`RUSTC_EDITION = "2021"`, `RUSTC_OPT_LEVEL = "2"`);
  the emitted source is std-only and uses no edition-specific features;
- the cdylib's file extension is platform-specific (`env::consts::DLL_EXTENSION`)
  — the artifact is **host-platform by design**;
- rustc diagnostics on failure (stderr errors + stdout notes, blanks dropped)
  become one `Diagnostic` each;
- the `--crate-type cdylib` run against the std-only source is the proof of
  the artifact's self-containment — the same proof the calcmodel-only javac
  run gives on the JVM side.

### Configuration: rustc

`src/config.rs` — `Config::resolve()`:

| order | source | value |
|---|---|---|
| 1 | `ISMA_RUSTC` | the rustc executable |
| 2 | default | `rustc` (resolved via `PATH` by the subprocess launch) |

Unlike the javac config there is no second resource to resolve: the emitted
source is std-only, so a successful rustc run is itself the proof that the
artifact has no external dependency. A native compile needs a Rust toolchain
at compile time — the same class of requirement as the JDK for JVM compiles.

### `double` literals

The JVM backend's `Java Double.toString` format is ported unchanged (it is
also valid Rust float-literal syntax — `60.0`, `1.0E-4`, `6.103515625E11`
all parse as `f64` in Rust, and both languages' renderings are the uniquely
round-tripping decimal of the same `f64`, so the values are bit-identical
across the two backends). Only the special values need Rust-specific
spellings (`f64::NAN`, `f64::INFINITY`, `f64::NEG_INFINITY`).

### Tests

- `tests/abi_smoke.rs` — the native artifact contract end to end: all 36
  corpus models compiled through the full chain and `dlopen`ed
  (`libloading` — the test-only loader boundary; the native runner owns the
  production one). Each artifact must satisfy the ABI: version 1, all 12
  symbols resolve, counts/codes match the IR (declaration order),
  `isma_initial(t0)` matches the IR's initial conditions, `TIME' = 1` baked
  into the rhs, single-state models inert (`check_transition` → −1, zero
  events). Dedicated hand-driven hybrid smokes pin transition timing, event
  counts/rules/values and setter-application order with hand-computed
  numerics.
- `tests/golden_source.rs` — the emitted Rust source pinned byte-for-byte
  for 11 corpus models + a `literal_roundtrip` fixture
  (`LISMA_UPDATE_GOLDEN=1` regenerates).

## Runner consumption (pointer)

- JVM: `LismaModelRuntime.load` defines the class in a fresh classloader
  (every model produces the same fully-qualified name) and instantiates it —
  [`lisma-compiler/runtime/`](../../lisma-compiler/runtime); the simulation
  runner CLI drives it:
  [docs/isma-solver/05-cli-and-verification.md](../isma-solver/05-cli-and-verification.md).
- Native: `simulation-runner-native` dlopens the cdylib, checks
  `isma_abi_version() == 1` at load and drives the 12 exports:
  [docs/isma-solver/06-native-runner.md](../isma-solver/06-native-runner.md).
