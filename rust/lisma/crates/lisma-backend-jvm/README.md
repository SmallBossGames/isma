# lisma-backend-jvm

The JVM codegen backend of the Rust LISMA toolchain: it consumes the
[`lisma-hsm`](../lisma-hsm) intermediate representation and emits a
self-contained `.class` file that the **existing** JVM runner
(`LismaModelRuntime` + `simulation-runner-cli`) loads and simulates
unchanged.

There is **no serialized HSM in the artifact.** Equations, transitions, guards
with their event-function groups, the state graph and the initial conditions are
all generated Java code, compiled against the `hsm-jvm-calcmodel` types (and the
JDK) alone. This is the payoff of the strict-layering rewrite: the HSM lives
only at compile time.

## Entry points

| function | purpose |
|----------|---------|
| `generate(&Hsm, &Config) -> Result<Vec<u8>, Vec<Diagnostic>>` | full pipeline: render the class source, invoke `javac` as a subprocess against the calcmodel classpath, return the `.class` bytes. |
| `generate_source(&Hsm) -> Result<String, Vec<Diagnostic>>` | rendering only (no `javac`, no configuration) — the emitted Java source, for golden tests and inspection. |

`Config` carries the `javac` executable and the calcmodel classpath; see
[Configuration](#configuration-javac--calcmodel).

## Module map

| Kotlin reference | module | contents |
|------------------|--------|----------|
| `hsm-jvm/AnalyzedHybridSystemClassBuilder` | `builder` | the class-source renderer |
| `hsm-jvm/EquationIndexProvider` + `hsm-core/common/IndexProvider` | `index_provider` | DE/AE index assignment and array-code rendering |
| `hsm-core/common/HMExpressionBuilder` | `expression_builder` | IR expression → Java expression |
| `hsm-core/service/Infix2PolizConverter`, `Poliz2InfixConverter` | `converters` | expression-form converters |
| `hsm-core/events/HSMEventFunctionGroupEvaluator` | `events` | guard → event-function groups |
| `hsm-jvm/SourceCodeCompiler` (in-process javac) | `javac` | the `javac` subprocess |
| — | `config` | javac/calcmodel resolution (`ISMA_` env vars) |
| — | `double` | Java-compatible `double` literals |

The converter / event-evaluator / expression-builder / index-provider services
were deliberately deferred out of `lisma-hsm` (Task 04) into this crate, because
they are Java-source rendering concerns used only by codegen.

## Emitted-class shape (the CLI contract)

The generated class is

```
ru.nstu.isma.core.simulation.controller.AnalyzedHybridSystem
    extends ru.nstu.isma.compiler.hsm.jvm.calcmodel.HybridSystem
    implements ru.nstu.isma.compiler.hsm.jvm.calcmodel.InitialStateProvider
```

with a no-arg constructor (the name `LismaModelRuntime` defines and
instantiates). Its members:

- `initialState(double startTime)` — every ODE initial condition baked in as a
  literal; the `TIME` variable's initial condition equals `startTime`
  (preserving the `HSM.initTimeEquation` semantics the old runner applied).
- a `DaeSystem` — the differential + algebraic equations, with **names and
  order baked in at compile time**. The runner derives the result-column layout
  from this `DaeSystem`; `Hsm::out()` is deliberately unused (it is empty by
  design), exactly as in the Kotlin pipeline.
- the state graph: one `Map.Entry`-style state per HSM state, each with its
  equations, the transitions out of it (as `Guard`s with `EventFunctionGroup`s),
  and its setters; plus the pseudo-states.

**Imports are calcmodel + `java.util` only.** `javac` is run against a
calcmodel-only classpath, so a successful compilation *is* the proof that the
artifact links against nothing but calcmodel and the JDK — no deleted
compiler-internal module is referenced.

## Configuration (javac + calcmodel)

Resolution follows the repo's `ISMA_`-prefixed env-var pattern (env vars win):

1. **`ISMA_JAVAC`** — the javac executable; default `javac` (via `PATH`).
2. **`ISMA_CALCMODEL_CLASSPATH`** — path-separator-separated classpath entries
   the generated class compiles against. When unset, a default resolver walks up
   from the current directory looking for, in order:
   - `lisma-compiler/hsm-jvm-calcmodel/build/classes/java/main` (the Gradle
     module's compiled classes), then
   - `build/bundle/lisma-compiler-cli-app/lib/` (the bundle's
     `hsm-jvm-calcmodel-*.jar`).

When nothing resolves, `generate` fails with an actionable diagnostic; the
backend never shells out to Gradle and stays headlessly testable
(`generate_source` needs no configuration at all).

**For the Task 08 CLI / bundle wiring:** call `Config::resolve()` (or set
`ISMA_JAVAC` / `ISMA_CALCMODEL_CLASSPATH` before launch); the bundle launcher
wires per-tool env vars the same way it wires `ISMA_COMPILER` / `ISMA_RUNNER`.
Only the calcmodel classes are needed on the classpath.

## Parity

Parity is *observable*, not assumed. `tests/differential.rs` runs the full Rust
chain (parse → translate → FDM for PDE models → this backend → `javac`) over the
corpus and:

1. **loadability** — loads every emitted `.class` through the unchanged
   `LismaModelRuntime` and instantiates it (proving calcmodel/JDK-only links);
2. **stream parity** — for the models whose emitted shape is reproduced
   byte-for-byte, compares the runner's result streams, byte-for-byte, against
   the Kotlin-compiled `.class` (from the pre-built bundle compiler CLI) under
   identical parameters.

`tests/golden_source.rs` freezes the emitted Java source for the matching
models (`LISMA_UPDATE_GOLDEN=1` regenerates). Both differential tests skip
cleanly when the pre-built bundle is absent, keeping the crate headlessly
testable; set `ISMA_COMPILER_CLI` / `ISMA_RUNNER_CLI` to override the bundle
locators (the `e2e-tests` convention).

### Known divergence: ODE/AE iteration order (frozen-crate gap)

Some corpus models diverge from the Kotlin-compiled artifact **only** in the
order of their differential/algebraic equations. The Kotlin
`AnalyzedHybridSystemClassBuilder` renders `hsm.variableTable.odes` / `.algs` /
`.setters` in `HashMap`/`HashSet` iteration order (hash-based, effectively
arbitrary), while the frozen `lisma-hsm` IR stores these tables as
insertion-ordered `indexmap`s. The equations and their values are identical —
only their position (and thus the baked `y[idx]` indices and the runner's result
column order) differs.

This gap lives in the **translator/IR layer (frozen crates), not the backend**,
so it is reported rather than worked around here. Models unaffected by it
(Ex1, ball, sedlo, 2equations) reproduce byte-for-byte and achieve identical
result streams; the rest are covered by the loadability test. Fixing it
(re-ordering the tables to Kotlin's hash order, or making the Kotlin side
insertion-ordered) is an adjudication for the IR/translator owners.

### Reproduced reference quirks

Two behaviors of the Kotlin reference are reproduced deliberately, because the
solver's event detection depends on them:

- **Shared comparison-operator mutation** (`events`): the reference translator
  fills operators from a *static* per-code map, so every comparison operator of
  one code in an HSM is the same Java object; `evaluateAtomic` mutates it in
  place, so same-code atoms of one guard read each other's mutations (`>`/`>=`
  atoms leave it inverted). The value-semantic IR lost the object identity; a
  per-`evaluate` effective-code map reproduces it (see `sedlo`).
- **Java `double` literal formatting** (`double`): emitted literals match
  Java's `Double.toString` so the baked constants are bit-identical.