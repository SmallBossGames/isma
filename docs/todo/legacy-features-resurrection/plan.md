# Legacy Features Resurrection Assessment

> **Status: assessment / proposal — not a commitment.** Nothing here is scheduled;
> `legacy/` and all code are untouched (this document is the only change).
> Produced 2026-12-23 on `feature/rust-ui` by a read-only survey of `legacy/`
> against the current stack.

**Scope:** every module under `legacy/`, mapped to feature families, gap-assessed
against the current stack (Rust UI `rust/isma-ui`, Rust compiler/LSP `rust/lisma`,
native runner `rust/isma-runner`, JVM runner `isma-solver`, GrIn `rust/grin`,
Kotlin runtime `lisma-compiler/{runtime,hsm-jvm-calcmodel}`), with a resurrection
path, effort, risks and a recommendation per family.
**Effort:** n/a (assessment). If adopted, see the suggested sequencing in §6.
**Risk:** n/a. **Dependencies:** none — this is a decision document.

---

## 1. Provenance: what `legacy/` is, and when each piece is from

`legacy/` is not one project; it is a graveyard of **three generations** plus a
parallel-computation stack, consolidated by two build-exclusion events:

| When | Event | Evidence |
| --- | --- | --- |
| 2013–2016 | Original ISMA development (НГТУ): Swing UI generations, HSM core, in-memory compilation, graph editor, distribution | `@since`/`Created by` tags in sources (2013-12-04 → 2016-07); `legacy/isma-distrib` references `jdk1.8.0_05` + `mpj-v0_43`; conflicting-copy resource named `…Sknictik-PC 2015-04-16….xml` |
| 2021-02-06 | **"Exclude legacy from build"** — the old modules are dropped from `settings.gradle` and moved under `legacy/` | commits `765b8a0e`, `69afd8ad` (2021-02-06); `origin/isma-legacy` branch is a snapshot of the complete pre-exclusion project (2021-02-06, `git ls-tree` shows `isma-hsm`, `isma-lisma`, `isma-intg-*`, `isma-next-*`, `state-chart`, `models`) |
| 2021–2022 | **"The 2022 version"** — the *ISMA 22* rework on `master`: `isma-next-*` modules, JPMS, version catalog, JavaFX UI branded "ISMA 22". The old modules fell out of scope here; the parallel-integration stack (`isma-intg-server`, `-parallel-ignite`, `-core-solvers-parallel`, `-demo-problems`) **stayed in the build** | product name: `README.md` line 1 (`# ISMA 22 — …`), `rust/isma-ui/docs/javafx-reference/05-ux-reference.md:44` (title bar "ISMA 22"), `docs/legacy/user-manual.md` §5 («окно "ISMA 22"»); `settings.gradle.kts` at `9ccbd2a2` (2022-12-17) still `include`s all `isma-intg-*` modules |
| 2025-02-22 | **"Remove legacy code / dependencies"** — the remaining parallel-integration stack is dropped from the build and moved into `legacy/` | commits `04a8bf24` (R100 moves `isma-intg-server/*` → `legacy/isma-intg-server/*`), `0a28a8f4` (removes `isma-intg-core-solvers-parallel`, `isma-intg-parallel-ignite` from `settings.gradle.kts`) |
| 2026-12 | Current stack: Rust UI/GrIn submodules replace the JavaFX apps; `rust/lisma` replaces the Kotlin front end; dual JVM/native runners | `9b9468f6` (2026-12-17), `919d701e`/`0d96d7e5` (2026-12-19); `AGENTS.md` |

So "fell out of scope during the 2022 version implementation" maps onto: the
**ISMA 22 rework (2021–2022)** excluded the 2013–2016 Swing/HSM generation from
the build immediately, and the parallel-integration stack survived in the build
until 2025 before it too was parked in `legacy/`.

### The three generations inside `legacy/`

1. **2013–2016 Swing generation** — `legacy/isma-ui` ("beditor", RSyntaxTextArea +
   JFlex highlighting, 2013–2016) and `legacy/isma-app` (2016, WebLaF + Spring DI,
   projects/workbench/simulation windows), plus `legacy/isma-core`,
   `legacy/isma-tools`, `legacy/isma-distrib`, `legacy/item.elmt`, `legacy/libs/`.
   This is the generation documented (as history) by `docs/legacy/`.
2. **2012–2016 graphical scheme editor** — `legacy/isma-ui-graph` (JGraphX-based,
   power-engineering element libraries, scheme→equation codegen).
3. **2014–2022 parallel-integration stack** — `legacy/isma-intg-server`
   (remote compute engine, KryoNet + MPJ), `legacy/isma-intg-core-solvers-parallel`
   (MPI parallel ODE integration), `legacy/isma-intg-parallel-ignite` (Apache Ignite
   grid compute), `legacy/isma-intg-demo` + `-demo-problems` (benchmark demo app),
   `legacy/isma-intg-tests` (performance/correctness harness).

It is **distinct from** the JavaFX "ISMA 22" reference UI: that generation lives
on as `rust/isma-ui/docs/javafx-reference/` (historical spec) and the `isma-ui`
git submodule's own history — not under `legacy/`.

## 2. Buildability today: nothing in `legacy/` builds as-is

- **Excluded from the root build.** `settings.gradle.kts` has the old modules
  commented out (`//include("isma-app")`, `//include("isma-ui")`, …) and none of
  the `isma-intg-*` modules at all.
- **Missing siblings.** The legacy build files reference Gradle projects that no
  longer exist anywhere in the tree: `:isma-hsm`, `:isma-lisma`, `:isma-intg-api`,
  `:isma-intg-core`, `:isma-intg-lib:*`, and the *old-API* `:isma-solver:api|core`
  (e.g. `legacy/isma-core/build.gradle`, `legacy/isma-intg-demo/build.gradle`).
  Those modules exist only in git history (`origin/isma-legacy`, `master` ≤ 2025-02).
- **Missing classes even within their own snapshot.** `legacy/isma-app` references
  `ru.nstu.isma.app.env.IsmaEnvironment`, `LismaPdeTranslator`, `error.IsmaError`
  (not present under `legacy/`); `legacy/isma-ui-graph/NewModel.java` uses the
  pre-rename `com.ismaplus.*` packages; `legacy/isma-intg-tests` references
  `ru.nstu.isma.in.lisma.LismaTranslator` (from the missing `isma-lisma`).
- **API-generation mismatch.** Legacy solver-facing code targets the 2015 API
  (`ru.nstu.isma.intg.api.{calcmodel,methods,solvers}`: `IntgMethod`,
  `DaeSystemStepSolver`, `DaeSystem`, `HybridSystem`). The current
  `isma-solver/api` keeps the package root but is a different surface
  (`IntegrationMethod`, `SimulationModel`, `MethodFeature`, `IntegrationParams`,
  `StepResult`, SPI factories). Legacy code would have to be **re-targeted**, not
  recompiled.
- **Locally-installed, unmaintained dependencies.** `legacy/libs/` holds
  `install:install-file` artifacts (their POMs say so): `mpj-0.43.jar` (MPI for
  Java, 2014 — also needs the native MPJ runtime, `mpjrun.bat`),
  `simja-0.1.jar` (actually a shaded **Redberry CAS**, `cc.redberry.*`, 2016),
  `commons-math4-0.1.jar` (Apache Commons Math 4 snapshot, 2015).
- **JDK 1.8 era.** `legacy/isma-distrib/assembly-distributive.xml` bundles
  `jdk1.8.0_05`; several modules use `javax.annotation`/`javax.xml.bind` removed
  from modern JDKs.

The only tree where `legacy/` ever compiled is `master` ≤ 2025-02 (and even there
MPJ/Ignite need external runtimes). **Every resurrection below is therefore a
port of logic/ideas onto current components, never a rebuild of legacy modules.**

## 3. Module inventory

| Module | Era | What it is (evidence) | Buildable today |
| --- | --- | --- | --- |
| `legacy/isma-core` | 2013–2016 | In-process simulation core: `SimulationCoreController` (codegen→compile→run, with `parallel` flag + integration-server host/port → `RemoteDaeSystemStepSolver`), `HybridSystemSimulator` (2015, integration loop with change-set listeners + event detection), `gen/` Java-codegen builders (`AnalyzedHybridSystemClassBuilder` 2015 — ancestor of `lisma-backend-jvm`), `fdm/` PDE→ODE converters (`FDMConverter` 2013 — ancestor of `lisma-fdm`), `engine0/` 2014 interpreter-style `E0Simulator`. Needs missing `:isma-hsm` | No |
| `legacy/isma-app` | 2016 | Swing/WebLaF + Spring app: JAXB projects (`IsmaProject`, `ProjectManager`, named `RunConfiguration`s, `IsmaProjectType` = `LISMA_PDE`/`LISMA_EPS`), `LismaPdeEditor` (error table + FDM preview), simulation window with named configurations and a **`parallel` checkbox + `intgServer` host field** (`ConfigurationFields`), settings, i18n (en), editor color schemas (default/eclipse/vs), CSV `ExportService`, JFlex `LismaTokenMaker` for the old LISMA_PDE grammar; `ozon.xml` = example JAXB project (two named simulation configurations) | No (missing env classes, `:isma-hsm`, `:isma-lisma`, `:isma-ui-graph`) |
| `legacy/isma-ui` | 2013–2016 | Earlier Swing generation ("beditor"): `MainWindow` (2013) with RSyntaxTextArea + JFlex LISMA token maker, error table, `MethodLibraryPanel` (2016 — runtime loading of user integration-method JARs via `IntgMethodLibraryLoader`), `SimulationForm` (2015), `PrintResultService` (2015, TODO stub), color schemas (dark/default/eclipse/idea/vs), i18n (en/ru). `major/IsmaApplication` is an empty class (2016-07-06) — the generation was abandoned mid-rewrite into `isma-app` | No |
| `legacy/isma-ui-graph` | 2012–2016 | JGraphX graphical **scheme editor** (forked from the JGraph demo editor, `$Id … 2012`): `EditorPalette`, `.elmt` element libraries (format spec in `elem/elem/XML format.xml`: name/style/base64 `img`/size/`type`/`ports`/`schemes` with per-scheme initial conditions + params), power-system element set (`elem/elem/energetics.elmt`: lines, ЛЭП, generators, transformers, autotransformer, diodes, reactors, switches, induction/synchronous motors, loads), hierarchical semantic graphs (`semantic/g1..g3`, `GraphG1.statesList`), scheme→ODE/LISMA codegen (`generator/GeneratorModel`, `ConvertVariables`, `ParseToString/ParseToValues`, `ODE.java`), 10-language editor resources, `XMLElementsCreator/` (Maven tool that builds `.elmt` entries from PNG icons, 2014), `NewModel.java` (pre-rename `com.ismaplus` era) | No |
| `legacy/isma-tools` | 2021 (code 2015) | In-memory Java compilation infra (`MemoryFileManager`, `MemoryJavaFileObject`, `MemoryJavaClassObject` — used by `isma-core`'s `SourceCodeCompiler`) + `MatrixPrint` debug util | Standalone-compilable but nothing consumes it |
| `legacy/isma-distrib` | 2015–2016 | Maven assembly distribution: bundles JDK 1.8 + MPJ runtime + `isma.jar` + `isma-intg-server.jar` + model examples; `script/isma2015.bat`, `script/isma2015-intg-server.bat` (`mpjrun.bat -np 2`) | Superseded — see `docs/legacy/distribution-build.md` (rewritten for `.ci-cd/build-bundle.sh`) |
| `legacy/isma-intg-server` | 2015 code, 2021–22 JPMS rework | **Remote compute engine**: KryoNet TCP server + RMI `ObjectSpace` (`ComputeEngineServer`), MPJ multi-node (`MpiService`; master rank 0 hosts the server, every rank runs a `ComputeNode` with a `ParallelDaeSystemStepSolver`), remote class loading (`ClassDataProvider`, `BinaryObjectDeserializer`, `RemoteClassLoader`), client-side `RemoteDaeSystemStepSolver` (implements the old `DaeSystemStepSolver` over the network — a drop-in for local solving), `MessageService` broadcasts, per-client contexts, 20 MB buffers; `ComputeEngine` API = `loadIntgMethod`/`loadDaeSystem`/`step`/`calculateRhs`/`apply`; integration tests expect a server on `localhost:7890` | No (missing `:isma-intg-api`, `:isma-intg-core`, old `:isma-solver`) |
| `legacy/isma-intg-core-solvers-parallel` | 2014 code, 2021–22 build | **MPI parallel ODE integration** (MPJ): `ParallelDaeSystemStepSolver` partitions the DE equations across ranks (`DataBalanceUtils`), each rank computes its own equations' rhs/stages, results exchanged via `MPIUtils.allGather` with index/value packing (`SendBuffBuilder`) | No (missing `:isma-solver`, MPJ runtime) |
| `legacy/isma-intg-parallel-ignite` | 2016 code, Ignite 2.15 (2022) | **Apache Ignite grid compute** for the same per-equation work: `IgniteDaeSystemAction` (`apply`/`call`/`withAsync` closures over `DifferentialEquation`s), two solver variants (`DaeSystemIgniteApplyStepSolver`, `…CallStepSolver`), `IgniteServer`/`IgniteClient` (multicast discovery). Code carries unfinished TODOs (async result race, threading) | No (missing `:isma-solver:core`; Ignite grid needed) |
| `legacy/isma-intg-demo` | 2014 code | Swing **benchmark/demo app** (IntelliJ forms): problem picker (`ProblemType`: 2D/4D Cauchy, reaction-diffusion, Lorenz, Van der Pol), method picker with accuracy, **local vs. remote execution** (`MethodModel.isParallel` + server host/port → `RemoteDaeSystemStepSolver`), JFreeChart charts with `simplify` point-reduction, `@Ignore`d `PerformanceTest` (reaction-diffusion 16×16; comments record a ~200 978-equation run and solver size limits at 318×318) | No |
| `legacy/isma-intg-demo-problems` | 2015 code | **Benchmark problem suite**: `LorenzSystem` (2015), `VanDerPolOscillator`, `TwoDimensionalCauchyProblem`, `FourDimensionalCauchyProblem`, `ReactionDiffusionCauchyProblem` (N×N grid), `lotkaVolterra/*` (spatial habitat model, J×K grid, `LVOdeGenerator`/`LVOdeIndexGenerator` producing large ODE systems) | Only needs old `:isma-solver:api` |
| `legacy/isma-intg-tests` | 2016 code | Harness: `DaeSystemStepSolversPerformanceTest` (default vs `DaeSystemThreadPool2StepSolver` vs Ignite on reaction-diffusion), `RhsCalculationTest`/`RhsCalculationIgniteTest`, `FileResultStoreTest`, `HSMEventFunctionGroupEvaluatorTest` (needs missing `isma-lisma`), JMH `BenchmarkTest` skeleton, `SimjaTest` (actually **matheclipse** symbolic differentiation: `D((sin(y(t))), t)`) | No |
| `legacy/libs/` | 2014–2016 | Locally-installed artifacts: `mpj-0.43.jar` (MPI for Java), `simja-0.1.jar` (shaded **Redberry CAS**, `cc.redberry.*`), `commons-math4-0.1.jar` (Commons Math 4 snapshot) | n/a (jars; all unmaintained/local-only) |
| `legacy/item.elmt` | 2014–2016 | One `.elmt` palette entry (Диод / `ismaReversedDiode`, base64 PNG, vertex) — fragment of the `isma-ui-graph` element-library format | n/a (data) |

## 4. Feature-family gap analysis — summary

| # | Feature family | Legacy modules | Current status | Resurrection lands in | Effort | Recommendation |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Benchmark problem suite + perf harness | `isma-intg-demo-problems`, `isma-intg-demo` (tests), `isma-intg-tests` | **Partial** — `e2e-tests/models/` (36 LISMA models) + `isma-solver/tests/models/` + `docs/legacy/model-examples-*` cover *correctness*; no large-scale programmatic benchmarks, no cross-backend perf harness | `e2e-tests/` + `rust/isma-runner` benches + `isma-solver/tests` | **S–M** | **Resurrect** (problems + harness, not the Swing app) |
| 2 | Parallel equation-level integration (shared memory) | `isma-intg-core-solvers-parallel` (design), `DaeSystemThreadPool2StepSolver` (in history), perf tests | **Absent** — both runners are single-threaded by design (`docs/todo/rust-native-runner/plan.md`: "integration single-threaded") | `rust/isma-runner` (+ ABI extension) and/or `isma-solver` JVM runner | **M** | **Adapt differently** (rayon first; MPI only on real demand) |
| 3 | Remote / cluster simulation server | `isma-intg-server` (api/client/common/tests), `ConfigurationFields` parallel wiring, demo `isParallel` | **Absent** — current architecture is strictly local CLI processes (`AGENTS.md` «Out-of-Process Architecture») | New runner backend tool (fits `[[backend]]` registry) + a new compute service | **L** | **Adapt differently** (new protocol; do not revive KryoNet/MPJ) — only with real cluster demand |
| 4 | MPI multi-node execution | `isma-intg-core-solvers-parallel` + `libs/mpj-0.43.jar` + `MpiService` + `isma2015-intg-server.bat` | **Absent** | Same as #2/#3; needs a system MPI runtime | **L** | **Skip for now** (MPJ is dead; fold into #2/#3 if ever needed) |
| 5 | Ignite grid compute | `isma-intg-parallel-ignite`, `RhsCalculationIgniteTest` | **Absent** | — (no sensible modern landing without a full rewrite) | L | **Skip** (superseded in spirit by #2/#3; 2016-era experimental code with open TODOs) |
| 6 | Graphical scheme editor + domain element libraries + scheme→equation codegen | `isma-ui-graph`, `XMLElementsCreator`, `item.elmt`, `elem/*.elmt` | **Partial** — `blueprint_canvas.rs`/`blueprint.rs` cover *statechart* editing (states/transitions → LISMA codegen via `CodeRegion`); **no** domain element libraries, ports, per-element schemes, or scheme→equation generation | `rust/isma-ui` (new canvas type + `.elmt` serde + codegen in `crates/domain`) | **L** | **Adapt differently** — the richest gap; build on the blueprint-canvas groundwork, port concepts not JGraphX code |
| 7 | Named simulation configurations (several per project) | `isma-app` (`RunConfiguration`, `ozon.xml`), `SimulationConfigurationPanel` | **Partial** — `*.params.json` store/load is a *single* set (`parity-checklist.md`: "Store/Load settings") | `rust/isma-ui` settings panel | **S** | **Adapt differently** (the feature, not the XML format) |
| 8 | Old Swing UI generations (highlighting, error table, method library, color schemas, i18n, print) | `isma-ui`, `isma-app` | **Superseded** by the Rust UI (LSP highlighting, error list, settings, CSV export, GrIn). Not carried over: i18n (none found in `rust/isma-ui`), editor color-schema choice (current UI uses gpui-kit dark/light `Theme`), printing (none) | Cherry-picks into `rust/isma-ui` | S–M each | **Skip the generations**; cherry-pick i18n/print only if users ask |
| 9 | In-memory compilation + dynamic method-JAR libraries | `isma-tools`, `SourceCodeCompiler`, `MethodLibraryPanel`/`IntgMethodLibraryLoader` | **Superseded** — method registry is static and frozen (`--list-methods` byte-identical across runners); extensibility moved to the declarative `[[backend]]` registry (`crates/domain/src/external/backends.rs`, history in `docs/todo/ui-backend-plugins/plan.md`) | — | — | **Skip** (a new backend = a new compiler+runner pair is the modern equivalent of "install a method") |
| 10 | XML project/model interchange (JAXB `IsmaProject`, `ozon.xml`, `.elmt`) | `isma-app`, `isma-ui-graph`, `item.elmt` | **Superseded** — `.im2`/`.iscm2` text formats + `*.params.json` (`parity-checklist.md`: "Project extensions") | — | — | **Skip** (format replaced; see #7 for the one surviving idea) |
| 11 | Distribution assembly | `isma-distrib` | **Superseded** — `.ci-cd/build-bundle.sh`/`.ps1` + `run-ui.*` + `isma.toml` (`docs/legacy/distribution-build.md` documents the rewrite) | — | — | **Skip** |
| 12 | `engine0` interpreter simulator | `isma-core/sim/engine0` | **Superseded** — compiled-model runners (JVM + native) | — | — | **Skip** (historical reference only) |
| 13 | `isma-core` FDM converters + HSM codegen builders | `isma-core/sim/fdm`, `sim/controller/gen` | **Superseded** — `rust/lisma/crates/lisma-fdm`, `lisma-backend-jvm`/`lisma-backend-rust` | — | — | **Skip** (already re-implemented twice) |
| 14 | CAS / symbolic-math experiments | `libs/simja` (Redberry), `libs/commons-math4`, `SimjaTest` (matheclipse) | **Absent** — experimental only (one test printing a symbolic derivative; never integrated) | Possible future: symbolic Jacobians for the implicit methods (today: Newton + finite-difference Jacobian, `docs/legacy/user-manual.md` §8) | L (new feature) | **Skip** the legacy artifacts; note the Jacobian idea as a *future compiler feature*, not a resurrection |
| 15 | Debug utilities (`MatrixPrint`) | `isma-tools/print` | n/a | — | — | **Skip** (trivial) |

## 5. Family details

### 5.1 Benchmark problem suite + performance harness — **RESURRECT**

**What it does.** A programmatic suite of classic large-scale ODE benchmark
problems (`legacy/isma-intg-demo-problems/`: Lorenz `LorenzSystem.java`, Van der
Pol, 2D/4D Cauchy problems, N×N reaction-diffusion grid, J×K Lotka-Volterra
habitat model with an ODE generator) plus a harness that compares step solvers
(`legacy/isma-intg-tests/…/DaeSystemStepSolversPerformanceTest.java` — default vs
thread-pool vs Ignite; `PerformanceTest` in `legacy/isma-intg-demo` records a
~200 978-equation reaction-diffusion run and solver capacity limits at 318×318)
and a JMH skeleton (`BenchmarkTest.java`).

**Current status.** Partial. Correctness is well covered (`e2e-tests/models/`
36 models, `isma-solver/tests/models/`, compiler-verified examples in
`docs/legacy/model-examples-{gs,pde}.md`), and the native-runner plan made
cross-method agreement the semantic gate. But there are **no programmatic
large-scale benchmarks** and **no cross-backend (JVM vs native) performance
harness** — exactly the measurements needed before/after any parallelism or
backend work.

**Resurrection path.** Port the problems to LISMA models (Lorenz / Van der Pol /
2D / 4D Cauchy are trivial; reaction-diffusion maps onto existing PDE/FDM
support — note the ozone PDE compile failure recorded in
`docs/legacy/model-examples-pde.md` should be fixed or the problem adapted;
Lotka-Volterra needs a generator loop — check what the current grammar's
`for`/`ls` support actually executes, since `docs/legacy/README.md` says
`start/end/step/out` are parsed but ignored). Add a criterion bench in
`rust/isma-runner` and a JMH/criterion comparison lane in `e2e-tests` measuring
JVM runner vs native runner on the same models.

**Effort S–M** — the problems are small and the harness pattern already exists in
the e2e lane; the only design work is the perf-measurement plumbing.
**Risks/dependencies:** none external; the Lotka-Volterra generator may need a
compiler feature if loop constructs don't execute.
**User value:** medium-high — a permanent performance baseline and regression
detector for both runners; prerequisite evidence for families 5.2/5.3.

### 5.2 Parallel equation-level integration (shared memory) — **ADAPT DIFFERENTLY**

**What it does.** `ParallelDaeSystemStepSolver`
(`legacy/isma-intg-core-solvers-parallel/…/ParallelDaeSystemStepSolver.java`,
2014) partitions the differential equations across workers, computes each
worker's equations from the full state vector, and reassembles via
`MPIUtils.allGather` with an index/value packed buffer (`SendBuffBuilder`).
The same idea existed thread-locally (`DaeSystemThreadPool2StepSolver`, in git
history) and was benchmarked against Ignite/MPJ variants.

**Current status.** Absent. Both runners are deliberately single-threaded: the
native runner's model does **one FFI call per RHS evaluation** for the whole
active equation set (Model ABI v1, `rust/isma-runner/crates/simulation-api/src/abi.rs`,
`docs/todo/rust-native-runner/plan.md` invariant 5); the JVM runner does one
virtual call per equation inside `HsmSimulationModel.calculateRhs`.

**Resurrection path.** Two landing spots, in order of increasing cost:
1. **JVM runner first (experiment):** the calcmodel already exposes
   per-equation `DifferentialEquation.apply` — a parallel step-solver variant
   there needs no ABI change and reuses the old partition design directly.
2. **Native runner (production):** requires an ABI extension (a per-equation or
   subset RHS export, or parallelism inside the emitted model code), then a
   rayon-based partitioned evaluator. Keep the method loop single-threaded;
   parallelize only the rhs/stage evaluation fan-out, and keep event/transition
   handling on the sequential path (the old code partitioned only the DE part —
   guards/events stayed coherent because transitions are checked on the gathered
   state; any port must preserve that invariant).

**Effort M** — the partition+gather algorithm is ~100 lines of logic; the cost is
the ABI extension and the correctness discipline around events/transitions.
**Risks/dependencies:** speedup only for large systems (the benchmarks from
5.1 tell us where the crossover is); rayon adds a dependency to a currently
dependency-light workspace; per-equation rhs exports grow the ABI surface.
**User value:** medium — turns the 200k-equation PDE-discretized models from
"minutes" toward "seconds" on ordinary desktops; no external runtime needed.

### 5.3 Remote / cluster simulation server — **ADAPT DIFFERENTLY (conditional)**

**What it does.** A two-tier remote execution system: the client drives the
integration loop locally while `RemoteDaeSystemStepSolver`
(`legacy/isma-intg-server/isma-intg-server-client/…/RemoteDaeSystemStepSolver.java`,
2015) ships `calculateRhs`/`step`/`apply` over KryoNet to a `ComputeEngineServer`
(RMI `ObjectSpace`, 20 MB buffers, remote class loading via `ClassDataProvider`);
the server side fans the work out over MPJ ranks (`ComputeNode` +
`ParallelDaeSystemStepSolver`, master rank hosts the server —
`legacy/isma-distrib/script/isma2015-intg-server.bat`: `mpjrun.bat -np 2`). The
2016 UI even had the wiring: a `parallel` checkbox + `intgServer` host field
(`legacy/isma-app/…/ConfigurationFields.java`), and the demo app could run any
benchmark problem remotely (`SimulationService.solve`).

**Current status.** Absent. The current architecture is strictly local
subprocesses (UI → compiler/runner CLIs, `AGENTS.md`); there is no server, no
network protocol, no cluster story.

**Resurrection path.** The clean landing spot already exists: the declarative
`[[backend]]` registry (`rust/isma-ui/crates/domain/src/external/backends.rs`)
plugs in *any* runner tool. A "remote backend" would be a runner-shaped tool
that proxies the simulation to a compute service instead of computing locally.
The service itself should be **new code with a small explicit protocol** (e.g.
gRPC over the existing Model-ABI-v1 surface: send model artifact + params,
stream result rows back) rather than a KryoNet/MPJ revival — Kryo/Java
serialization is a security liability and both libraries are effectively
unmaintained.

**Effort L** — new service + protocol + client + backend declaration + UI
settings (host/port/auth); the old design's per-step RPC chattiness (rhs/step/
apply per step) would have to become a streaming session or be replaced by
"upload model, stream results" semantics.
**Risks/dependencies:** real cluster infrastructure to test against; the old
API shape (`DaeSystemStepSolver`) is gone, so the client/server contract must be
re-derived from the current runner contract; security (remote class loading is
inherently dangerous — the new design should ship compiled artifacts, not
bytecode to load).
**User value:** medium — only matters if someone actually needs cluster runs;
the educational desktop use case is served by 5.2. **Do not schedule until
5.1's benchmarks show a desktop-scale limit worth crossing.**

### 5.4 Graphical scheme editor + domain element libraries — **ADAPT DIFFERENTLY (richest gap)**

**What it does.** `legacy/isma-ui-graph` (2012–2016, JGraphX fork) is a
graphical model builder for **domain engineers** (the icon set is power
engineering: generators, transformers, autotransformers, three-winding
transformers, diodes, reactors, switches, induction/synchronous motors,
transmission lines, loads — `elem/elem/energetics.elmt`, `XMLElementsCreator/src/img/isma.ew.*`):
- **Element libraries** in the `.elmt` XML format (spec: `elem/elem/XML format.xml`):
  name/style/base64 image/size/type (vertex|edge)/**ports**/**schemes** — an
  element can carry multiple schemes, each with its own initial conditions and
  parameters. `legacy/item.elmt` is a one-entry example (Диод).
- **`XMLElementsCreator`** — a tool that mints `.elmt` entries from PNG icons.
- **Hierarchical semantics** — `semantic/g1..g3` (`GraphG1` with `statesList`,
  `VertexG1/G2/G3`, `Edge`, `LibG2`, `TreeG3`): graphs-within-graphs, i.e.
  nested/aggregate elements.
- **Scheme → equations** — `generator/` (`GeneratorModel` generates a
  `CauchyProblem` Java class from a scheme; `ConvertVariables` maps the HSM
  variable table to ODEs; `ParseToString`/`ParseToValues` extract parameters
  and conditions; `ODE.java` carries initial/right-part/hsm/gen code).
- 10-language editor resources (de/es/fr/it/ja/nl/pt/ru/zh-CN + base).

**Current status.** Partial. The Rust UI's blueprint canvas
(`rust/isma-ui/crates/app/src/blueprint_canvas.rs` + `crates/domain/src/blueprint.rs`)
is a **statechart** editor: states/transitions/loops → LISMA codegen via
`CodeRegion` line ranges. It has no element palette, no ports, no per-element
schemes/conditions/parameters, no hierarchical aggregation, and no
scheme→equation generation. The blueprint machinery (canvas entities, JSON
format, codegen into text regions) is nonetheless the right foundation.

**Resurrection path.** In `rust/isma-ui`: a new editor/canvas type ("scheme
canvas") beside the blueprint; port the `.elmt` format to serde JSON (the format
is small and well-specified); palette + ports + drag-and-drop; per-element
scheme dialogs (conditions/params). Scheme→LISMA codegen lands in
`crates/domain` next to `blueprint.rs` (emit LISMA text with `CodeRegion`s the
text editor can show/edit — the blueprint pattern already proves this works),
or, if structured output is preferred later, as a new front-end feeding
`lisma-hsm` directly. The G1/G2/G3 aggregation semantics would need redesign
against `lisma-hsm` (the old code targets the missing `isma-hsm` module).

**Effort L** — it is a full editor (canvas, palette, libraries, dialogs,
codegen) plus a codegen design; nothing can be compiled as-is (JGraphX → GPUI
is a rewrite, and the old codegen references missing modules).
**Risks/dependencies:** the old scheme→ODE logic is half-gutted
(`GeneratorModel.buildModelClass` is commented out) — treat it as a spec, not a
source; domain element libraries are niche (power systems) — value depends on
the actual user base; hierarchical aggregation is the hardest part and could be
deferred.
**User value:** high *if* the environment's users model physical/engineering
systems graphically (the 2015–2016 user base demonstrably did — the element
libraries and docs exist for it); low otherwise. **Worth scoping only with a
concrete user request in hand.**

### 5.5 Named simulation configurations — **ADAPT DIFFERENTLY (small)**

**What it does.** `legacy/isma-app` projects carry **several named simulation
configurations** (`RunConfiguration`, marshalled in `ozon.xml`: `testConf1` and
`testConf2` each with start/end/step), selectable in the simulation window
(`SimulationConfigurationPanel`, `ConfigurationFieldVerifie`).

**Current status.** Partial — the Rust UI stores/loads a *single* `*.params.json`
set (`parity-checklist.md` "Store/Load settings via `*.params.json`"), and
`*.im2`/`.iscm2` replaced the JAXB project format entirely.

**Resurrection path.** A small `rust/isma-ui` feature: a configuration list in
the settings panel, each entry a `*.params.json` (or an embedded section), with
select/delete. **Effort S** — UI plumbing only, no new formats.
**User value:** low-medium (convenience for A/B runs; pairs naturally with the
5.1 benchmark workflow).

### 5.6 Old UI generations — **SKIP (cherry-picks only)**

**What it does.** `legacy/isma-ui` (2013–2016 "beditor": JFlex/RSyntaxTextArea
LISMA highlighting, error table, `MethodLibraryPanel` dynamic method JARs,
color schemas dark/default/eclipse/idea/vs, en/ru i18n, `PrintResultService` —
itself a TODO stub in 2015) and `legacy/isma-app` (2016: WebLaF/Spring
workbench, projects, settings, LismaPdeEditor, simulation windows, CSV export).

**Current status.** Superseded by the Rust UI on every substantive feature
(LSP-driven highlighting replaces JFlex token makers; error list, settings
panel, process bar, CSV export, GrIn handoff all exist — `parity-checklist.md`).
The empty `major/IsmaApplication` (2016-07-06) shows the generation was already
abandoned in its own time.

**Resurrection path.** None for the generations. Three niche carry-overs exist
if users ask: **i18n** (no locale machinery found in `rust/isma-ui`; the old
bundles are en/ru only), **editor color-schema choice** (current UI has gpui-kit
dark/light `Theme` only), **printing** (none today). Each is S–M in
`rust/isma-ui` and independent of everything else.

### 5.7 Everything else — **SKIP**

- **MPI multi-node (#4) / Ignite (#5):** MPJ (2014, dead) and Ignite-as-compute-grid
  are the wrong tools today; the *ideas* survive in 5.2/5.3. The Ignite code is
  2016-era with open TODOs (async result race in `IgniteDaeSystemAction.applyAsync`,
  unfinished threading) and was never production-hardened.
- **In-memory compilation + method JARs (#9):** superseded by the static method
  registry + declarative `[[backend]]` registry — a cleaner extension mechanism
  (history: `docs/todo/ui-backend-plugins/plan.md`). "Install a new method" is
  now "declare a new backend".
- **XML formats (#10), distribution (#11), `engine0` (#12), `isma-core` FDM/codegen
  (#13), CAS jars (#14), `MatrixPrint` (#15):** each replaced by a current,
  better mechanism (`.im2`/`.iscm2` + `*.params.json`; `.ci-cd/build-bundle.sh`;
  compiled runners; `lisma-fdm` + `lisma-backend-{jvm,rust}`; nothing; a debug
  util). The one idea worth *recording* from #14: symbolic Jacobian generation
  for the implicit methods (today finite-difference, `docs/legacy/user-manual.md`
  §8) — a future compiler feature, not a resurrection of Redberry/matheclipse.

## 6. If we do this — suggested sequencing

1. **5.1 Benchmark suite + perf harness (S–M).** Cheap, immediate, and it
   produces the evidence every other decision needs (where single-threaded
   runners actually hurt, and a regression gate for backend work).
2. **5.5 Named configurations (S) + i18n/printing cherry-picks (S–M each,
   optional).** Small user-visible wins, fully independent.
3. **5.2 Parallel rhs, JVM-runner experiment → native with ABI extension (M).**
   The highest-value feasible performance feature; do the cheap JVM-side
   experiment first to validate the speedup before touching the ABI.
4. **5.6 Graphical scheme editor + `.elmt` libraries (L).** Only with a concrete
   user request; build on the blueprint-canvas groundwork; defer hierarchical
   aggregation (G1/G2/G3) to a later phase.
5. **5.3 Remote/cluster backend (L).** Only after step 1's benchmarks justify
   crossing the desktop boundary; new minimal protocol, no KryoNet/MPJ/Ignite.

Skip list stands regardless of sequencing: Ignite, MPJ-as-such, the Swing UI
generations, XML project formats, `isma-distrib`, `engine0`, the `isma-core`
FDM/codegen ancestors, the CAS jars, and dynamic method-JAR loading.

## 7. Notes for whoever picks this up

- `legacy/` stays **read-only**; any port re-implements logic against current
  components (`lisma-hsm`, Model ABI v1, `[[backend]]` registry, GPUI canvas).
- The 2021–2022 tree (`origin/isma-legacy`, `master` ≤ `04a8bf24`) is the
  reference for anything that once compiled — useful for reading semantics, not
  for building.
- Historical context for the 2015–2016 generation: `docs/legacy/` (user manual,
  HSM representation, model examples, distribution build) — already converted
  and actualized; this assessment deliberately does not re-document it.