# ISMA (Инструментальное моделирование)

Mathematical modeling and symbolic computation environment for educational and analytical purposes. The LISMA compiler, the language server, the desktop UI, GrIn, and the native simulation runner are Rust applications under `rust/`; the JVM simulation runner, the model runtime, and calcmodel remain Kotlin/JVM (both runners ship — the native runner mirrors the JVM runner's CLI contract). The desktop UI and GrIn are kept as git submodules under `rust/`; the `rust/lisma/` (compiler/LSP) and `rust/isma-runner/` (native runner) cargo workspaces live in this repo.

---

## Technology Stack

- **Language:** Rust (LISMA compiler + LSP, UI, GrIn) and Kotlin (simulation runner, model runtime, calcmodel)
- **UI Language:** Rust (GPUI/gpui-kit) — `rust/isma-ui`, `rust/grin`
- **JVM Runtime:** Java Virtual Machine
- **Build System:** Gradle with Kotlin DSL (`build.gradle.kts`)
- **IDE:** IntelliJ IDEA

---

## Working Order — Read Docs Before Code

**Always read `docs/` before reading any source code.** When investigating or modifying a component:

1. Check if `docs/<module>/` exists (e.g. `docs/isma-solver/`)
2. Read the documentation first — it provides context, architecture, and API contracts
3. Only then read the source code files

---

## Project Modules

### Core Math & Analysis
- **rust/grin/** - Rust-based interactive function visualization and analysis environment *(git submodule → [grin-rs](https://github.com/SmallBossGames/grin-rs), standalone cargo project)*
  - `crates/domain/` - All logic, zero UI dependencies: expression engine, math, transforms, wavelets, file readers (CSV/XLSX), ISMA exchange format, canvas model + services, project persistence, CLI parsing
  - `crates/app/` - GPUI UI: window shell, menus, toolbar, side panel, canvas painting + gestures, modal dialogs

### Compiler Infrastructure
- **rust/lisma/** - LISMA compiler + language server, Rust cargo workspace (replaced the Kotlin front end; contract-verified — see "Rust toolchain" below)
  - `crates/lisma-lexer/` - tokenizer, shared by the compiler and the LSP (the only shared component)
  - `crates/lisma-parser/` - AST + parser
  - `crates/lisma-hsm/` - HSM intermediate representation (backend-facing interface)
  - `crates/lisma-translator/` - AST → HSM
  - `crates/lisma-fdm/` - PDE → ODE approximation (finite differences)
  - `crates/lisma-backend-jvm/` - JVM backend: HSM → Java source → `javac` → `.class`
  - `crates/lisma-backend-rust/` - Native backend: HSM → Rust source → `rustc` → Model-ABI-v1 cdylib (`--target native`; sibling of `lisma-backend-jvm`)
  - `crates/lisma-compiler-cli/` - compiler CLI binary `lisma-compiler-cli` (frozen CLI contract, see "Rust toolchain" below)
  - `crates/lisma-lsp/` - language-server binary `isma-lsp` (depends only on the lexer)
- **lisma-compiler/** - JVM runtime side (kept; the compiler front end moved to `rust/lisma/`)
  - `runtime/` - Minimal public API (`LismaModelRuntime.load`) to launch a model from a compiled `.class` file (fresh classloader per model; the class is the final artifact — equations, transitions and initial conditions as generated Java code)
  - `hsm-jvm-calcmodel/` - Runtime types (`HybridSystem`, `DaeSystem`, `InitialStateProvider`, …) the emitted `.class` links against

### User Interface
- **rust/isma-ui/** - Rust-based desktop UI *(git submodule → [isma-ui-rs](https://github.com/SmallBossGames/isma-ui-rs), standalone cargo project; see `rust/isma-ui/AGENTS.md` for details)*
  - `crates/domain/` - Domain models and business logic + tool-process layer (compiler CLI, simulation runner, LSP, GrIn launchers)
  - `crates/app/` - Windows, menus, tabs, text editor, blueprint canvas, simulation process bar, settings panel (binary: `isma-ui`)

### Solver Library
- **isma-solver/** - Numerical integration methods
  - `api/`, `core/` - Core solver API and implementation
  - `lib-meta/` - SPI interface for integration method factories
  - `lib-utils/` - Utilities
  - `lib-rk/` - Shared explicit RK step library (stages, accuracy control, stability limiting)
  - `lib:euler/`, `lib:rk2/`, `lib:rk3/`, `lib:rk31/`, `lib:rkmerson/`, `lib:rkfehlberg/`, `lib:rk23/`, `lib:implicit-euler/`, `lib:mk22/`, `lib:radau5/` - Integration methods (10)
  - `cli/` - Batteries-included simulation runner CLI. Accepts a compiled `.class` file + simulation parameters, loads the model via `lisma-compiler:runtime`, runs the simulation (equation index provider, initials), and streams the result on stdout in the binary exchange format. Ships the integration-method libs itself; launched by the UI as a separate process per simulation.
  - The Rust native runner (`rust/isma-runner`, binary `simulation-runner-native`) mirrors this CLI contract exactly for Model-ABI-v1 artifacts — see the «Native Simulation Runner» section below and `docs/isma-solver/06-native-runner.md`

### Native Simulation Runner
- **rust/isma-runner/** - Rust cargo workspace: the native twin of the JVM simulation runner (contract-mirrored — same flags, same stdout exchange format, same exit codes; `--model` takes a native cdylib instead of a `.class`)
  - `crates/simulation-api/` - Method traits + shared main loop + event-crossing search + the Model ABI v1 spec (`src/abi.rs`)
  - `crates/simulation-methods/` - Shared RK framework + numeric core + the ten integration methods + static registry (`--list-methods` output byte-identical to the JVM runner's)
  - `crates/simulation-runner/` - Binary `simulation-runner-native`: dlopen loader over the model cdylib, `NativeModel`, ISMA exchange writer, CLI, SIGTERM/SIGINT cancellation

### Language Server (LSP)
- **rust/lisma/crates/lisma-lsp/** - Standalone LISMA language server (Rust, binary `isma-lsp`): LSP over stdio (JSON-RPC 2.0, Content-Length framing), semantic tokens via the `lisma-lexer` crate; `tests/lifecycle.rs` replays the UI's exact wire exchange, `tests/differential.rs` pins token parity vs the frozen Kotlin-server golden
  - *See `docs/isma-lsp/` for details*

### Documentation
- **docs/** - Index: [`docs/README.md`](docs/README.md)
- **docs/legacy/** - Converted 2015–2016 documentation (user manual, HSM representation, verified model examples)
- **docs/isma-solver/** - Solver documentation (methods, events, CLI, verification, native runner)
- **docs/isma-lsp/** - Language server documentation
- **docs/lisma-compiler/** - LISMA compiler documentation (Rust `rust/lisma/` workspace: architecture, front end, backends, CLI contract, verification gates)
- **docs/isma-runner/** - Native simulation runner documentation (Rust `rust/isma-runner/` workspace: architecture, method framework, testing; CLI contract + Model ABI v1 reference: docs/isma-solver/06-native-runner.md)
- Rust UI docs: moved into the `rust/isma-ui` submodule → `rust/isma-ui/docs/` (hub README, parity checklist, JavaFX reference subtree)
- GrIn docs: moved into the `rust/grin` submodule → `rust/grin/docs/` (hub README, FEATURES, UI-DESIGN, JavaFX reference)
- **docs/todo/** - Code audit findings and task plans

### Out-of-Process Architecture (UI + CLIs)

The Rust UI (`rust/isma-ui`) launches the two standalone CLIs as separate processes, and the `rust/lisma/crates/lisma-lsp` language server as a separate process communicating via LSP over stdio (syntax highlighting): the LISMA compiler CLI (`lisma-compiler-cli`, Rust, `rust/lisma/crates/lisma-compiler-cli`) to compile LISMA sources to a compiled `.class` file (LISMA on stdin, `.class` on stdout), and the simulation runner CLI (`isma-solver:cli`, batteries-included, JVM) to run each simulation, streaming the result on stdout in the ISMA exchange binary format.

- **rust/isma-ui/crates/domain/src/external/** - Tool-process layer (Rust port of the Kotlin `external-services`):
  - `backends.rs` - `BackendSpec`/`BackendRegistry`: declarative simulation backend declarations (config `[[backend]]` entries merged by id — replace or append; each names its compiler tool + extra args and runner tool, and may opt in to the `--check-config` health check with `check = true`; the first declaration is the default backend; the UI ships none — the bundle build writes `build/bundle/isma.toml`)
  - `launcher.rs` - CLI process layer: path resolution + launch (`CliLauncher`), generic `ISMA_`-prefixed env resolution (`tool_env_var`)
  - `compiler.rs` / `runner.rs` - `LismaCompilerCli` (compile/validate via stdin), `SimulationRunnerCli` (run + `--list-methods`)
  - `lsp.rs`, `lsp_manager.rs`, `lsp_transport.rs` - LSP client layer driving `isma-lsp`
  - `active.rs` - `ActiveSimulation` (streams the runner's binary stdout into a result file, exposes TIME values for progress)
  - `facade.rs` + `dtos.rs` - `SimulationServerFacade`: compile (model ID = local artifact path, per backend), validate, run/monitor/cancel (local simulation IDs), result download, method listing; built from a `BackendRegistry` via `from_registry`; and its DTOs
- **Tool resolution** — the UI resolves each tool through config layers (`isma.toml`, `isma.local.toml`, `<config dir>/isma-ui-rs/`); every key also has an `ISMA_`-prefixed env var that wins over the files: `ISMA_COMPILER` (compiler CLI), `ISMA_RUNNER` (simulation runner), `ISMA_GRIN` (GrIn executable), `ISMA_LSP` (language server). Backends are declarative and the UI core ships no declarations at all: backends come from `[[backend]]` config entries alone, merged by id (replace or append) across layers — the first declaration is the default backend. Each declares its compiler tool (plus extra compiler arguments) and runner tool as ordinary tool keys (`compiler_mylang` → `ISMA_COMPILER_MYLING`), so any compiler+runner combination plugs in without UI code changes. A declaration can opt in to the pre-flight health check with `check = true`: `--check-config` then runs that backend's compiler tool with `--check` prepended to its compiler args, and the compiler self-reports its toolchain health — the UI holds no backend-specific check knowledge. The bundle build writes the `jvm`/`native` pair to `build/bundle/isma.toml` (the base config layer — the launcher runs from the bundle directory); a bare dev checkout needs its own declarations. The bundle launcher additionally exports `ISMA_RUNNER_NATIVE` (the staged native simulation runner — bare name per this convention) and `ISMA_RUNNER_NATIVE_CLI` (the same binary under the e2e native-lane locator name)
- **Bundle** — `.ci-cd/build-bundle.sh` (Linux/macOS) or `.ci-cd/build-bundle.ps1` (Windows) creates `build/bundle/` with all apps: the Rust UI + GrIn binaries (submodules, cargo-built), the Rust compiler CLI (`lisma-compiler-cli-app/bin/lisma-compiler-cli`) and LSP (`isma-lsp-app/bin/isma-lsp`, both from `rust/lisma`, cargo-built), the native simulation runner (`simulation-runner-native-app/bin/simulation-runner-native`, from `rust/isma-runner`, cargo-built), plus the standalone `simulation-runner-cli-app` Gradle distribution (JVM runner) — and a launcher (`run-ui.sh`, `run-ui.command` for double-click on macOS, `run-ui.bat` on Windows) that wires all tool paths via env vars (`ISMA_COMPILER`, `ISMA_RUNNER`, `ISMA_RUNNER_NATIVE` + `ISMA_RUNNER_NATIVE_CLI` for the native runner, `ISMA_GRIN`, `ISMA_LSP`) — and a base `isma.toml` declaring the `jvm`/`native` backends (the UI core ships no backends; the native entry carries `check = true` for the `--check-config` health check — declarations can opt in). Bundles are per-OS: the Rust binaries are host-platform-specific, the JVM runner needs a JVM, and native model artifacts are host-platform too, so build each bundle on its target OS. The Rust compiler invokes `javac` at compile time (`ISMA_JAVAC` wins, else the walk-up default), so a JDK must be present wherever the bundle's compiler runs; `--target native` compiles invoke `rustc` (`ISMA_RUSTC` wins, else `rustc` on `PATH`), so a Rust toolchain must be present for native compiles

---

## Rust toolchain (`rust/lisma/`)

The LISMA compiler and language server are a cargo workspace at `rust/lisma/`
(not a git submodule; built from this repo, not by the root Gradle build).
Full documentation: [`docs/lisma-compiler/`](docs/lisma-compiler/README.md)
(workspace architecture, front end, backends, CLI contract, verification
gates); this section is the working agreement:

```bash
(cd rust/lisma && cargo build --release)   # binaries: target/release/lisma-compiler-cli, target/release/isma-lsp
(cd rust/lisma && cargo test --release)    # full test suite (differentials skip cleanly without their references)
```

**CLI contract (frozen — the UI and the e2e harness depend on it):** `lisma-compiler-cli`
reads LISMA source on stdin and writes the compiled `.class` to stdout (or
`--out <path>`); `--validate` mode checks without emitting; diagnostics are
`<row>:<col>:<message>` lines on stdout; exit codes `0` (success) / `1` (failure).
`--target <jvm|native>` is purely additive (default `jvm` — the default
invocation is unchanged): `native` dispatches to `lisma-backend-rust` and
emits a Model-ABI-v1 cdylib instead of `.class` bytes; an unknown or
valueless `--target` is a usage error (exit 1). `--check` is additive
too: it compiles the backend's embedded probe model for the `--target`,
verifies the artifact kind (and, for `native`, the `isma_abi_version` ABI
export), prints a human-readable verdict on stdout and exits `0`
(healthy) / `1` (unhealthy, with a reason line). Backends self-report
their toolchain health through it; the UI's `--check-config` only runs it
and shows the result.

**JVM dependency:** the backend generates Java source and invokes `javac`
(the runner needs a JVM anyway, and the bundle still ships one). Resolution:
`ISMA_JAVAC` / `ISMA_CALCMODEL_CLASSPATH` win, else walk-up defaults
(`lisma-compiler/hsm-jvm-calcmodel/build/classes/java/main`, then the bundle's
calcmodel jars). The calcmodel module is part of the kept JVM runtime side.

**Native dependency:** `--target native` generates a single std-only Rust
source and invokes `rustc` (`--edition 2021 -C opt-level=2
--crate-type cdylib`; the artifact is host-platform by design). Resolution:
`ISMA_RUSTC` wins, else `rustc` on `PATH`. A native compile needs a Rust
toolchain at compile time — the same class of requirement as the JDK for JVM
compiles.

**Verification gates** (the acceptance bar is the artifact contract — every
emitted `.class` loads through the unchanged runtime — plus behavioural
verification; run from the repo root). Byte-parity with the old Kotlin
toolchain was dropped by decision (2026-12): equation/`y[idx]`/column order
follows the IR's declaration order, so recompiled models emit columns in a
different order than the old toolchain's artifacts — the contract is
unchanged (streams are self-describing; old artifacts stay loadable).

| Gate | Command | Reference side |
|---|---|---|
| Corpus loadability — all 36 `e2e-tests/models/*.lisma` compiled through the full Rust chain, loaded + instantiated through the unchanged `LismaModelRuntime` | `(cd rust/lisma && cargo test --release -p lisma-backend-jvm --test differential)` | needs `build/bundle/` (skips cleanly without it) |
| Emitted-source goldens — the generated Java source matches the frozen golden (declaration order) for representative models | `(cd rust/lisma && cargo test --release -p lisma-backend-jvm --test golden_source)` | frozen goldens (no Kotlin needed) |
| LSP token parity — `semanticTokens/full` over the whole corpus | `(cd rust/lisma && cargo test --release -p lisma-lsp --test differential)` | frozen Kotlin-server golden `tests/golden/corpus.semtokens.json` (no Kotlin needed) |
| UI wire exchange — the UI client's exact initialize→didOpen→semanticTokens→shutdown→exit frames, byte-identical to the Kotlin server | `(cd rust/lisma && cargo test --release -p lisma-lsp --test lifecycle)` | frozen frames (no Kotlin needed) |
| CLI contract — stdout bytes + exit codes vs the Kotlin CLI (valid model, `--validate`, diagnostics, empty input, syntax-error positions) | `(cd rust/lisma && cargo test --release -p lisma-compiler-cli --test differential)` | `ISMA_KOTLIN_COMPILER_CLI` or walk-up `lisma-compiler/cli/build/install/...` then `build/bundle/lisma-compiler-cli-app` — **transition-only**: after the Kotlin CLI is deleted the walk-up finds the Rust CLI itself (degenerate Rust-vs-Rust compare); point `ISMA_KOTLIN_COMPILER_CLI` at a real Kotlin CLI to keep it meaningful |
| End-to-end — every corpus model compiled with the bundled (Rust) compiler and simulated to cross-method agreement | `./gradlew :e2e-tests:test` | the bundle itself (`ISMA_COMPILER_CLI`/`ISMA_RUNNER_CLI` override the bundle locators) |
| Native lane — native cross-method agreement + cross-backend agreement (both backends, 36-model corpus) + SIGTERM cancellation (exit 0 + valid partial stream) | `./gradlew :e2e-tests:test --tests "*NativeModelsE2eTest*"` | both backends within the manifest tolerances (`atol + rtol·max`), not bit-exact (libm vs JVM `Math` differ at ulp level); locators `ISMA_RUNNER_NATIVE_CLI`/`ISMA_COMPILER_CLI` → local cargo builds → bundle, skips cleanly without them |

**Known cosmetic divergences from the old Kotlin toolchain** (exit-code
compatible; user-visible diagnostic differences):

1. **Syntax-error wording:** the Rust parser reports `expected …, found …`
   phrasing where ANTLR reported `mismatched input … expecting {...}` /
   `no viable alternative at input …` / `missing ';' at '<EOF>'`. The
   `row:col` positions match; only the message text differs.
2. **Fatal translation errors:** the Rust CLI emits `-1:-1:<message>` on
   stdout; the Kotlin CLI exited 1 with empty stdout and a stack trace on
   stderr. Same exit code, different diagnostic channel/shape.

---

## Native simulation runner (`rust/isma-runner/`)

The native twin of the JVM simulation runner is a cargo workspace at
`rust/isma-runner/` (built from this repo, not by the root Gradle build).
Full documentation: [`docs/isma-runner/`](docs/isma-runner/README.md)
(workspace architecture, method framework, testing); this section is the
working agreement:

```bash
(cd rust/isma-runner && cargo build --release)   # binary: target/release/simulation-runner-native
(cd rust/isma-runner && cargo test --release)    # contract + numeric + method tests
```

| Crate | Role |
|---|---|
| `crates/simulation-api/` | Method traits, the shared main loop + event-crossing search, and the Model ABI v1 spec (`src/abi.rs`) |
| `crates/simulation-methods/` | Shared RK framework + numeric core + the ten integration methods + static registry — `--list-methods` output is byte-identical to the JVM runner's |
| `crates/simulation-runner/` | Binary `simulation-runner-native`: dlopen loader over the model cdylib, `NativeModel`, ISMA exchange writer, CLI, SIGTERM/SIGINT cancellation |

**Contract:** the runner mirrors the JVM runner's CLI contract exactly — same
flags (`--model --start --end --step --method`, `--accuracy
--accuracy-enabled --stability-enabled --gamma --low-border`,
`--list-methods`), same stdout binary exchange format, same exit codes (`0`
on success and on clean cancellation, `1` on failure with
`simulation-runner: <message>` on stderr); only `--model` differs — it takes
the native cdylib instead of a `.class`. Full contract + ABI reference:
[`docs/isma-solver/06-native-runner.md`](docs/isma-solver/06-native-runner.md).

**Model ABI v1:** `lisma-backend-rust` bakes column names, counts and
equation codes into the cdylib's data section; the artifact exports 12
flat-C functions (`isma_abi_version` … `isma_event_rule` — no structs cross
the boundary, runner-owned buffers, nothing allocated across it). The runner
rejects an artifact whose `isma_abi_version()` ≠ 1. Spec:
`rust/isma-runner/crates/simulation-api/src/abi.rs`.

---

## Gradle Configuration

- **Centralized versions:** `gradle/libs.versions.toml`
- **All dependency/plugin versions** must be defined in `libs.versions.toml` with aliases
- Use `{ version.ref = "..." }` for version references
- No duplicate `group`, `version`, or `repositories` declarations
- `java.sourceCompatibility` and `java.targetCompatibility` must match

## Java Modules

All applications in this repository should use `module-info.java` for proper module system configuration.


## Git Submodules

- `rust/isma-ui` → https://github.com/SmallBossGames/isma-ui-rs
- `rust/grin` → https://github.com/SmallBossGames/grin-rs

Fresh clones need `git submodule update --init --recursive` before building.
They are standalone Rust (cargo) projects, kept under `rust/` to make explicit that they are not part of the root Gradle build — build them with `cargo build --release` (as `.ci-cd/build-bundle.*` does), not the root wrapper.

## Build

```bash
./gradlew build          # Build all JVM modules (runner, runtime, calcmodel, solver, e2e-tests)
./gradlew :module:build  # Build specific module
./.ci-cd/build-bundle.sh # Build application distribution bundle (UI + CLIs + both runners)
(cd rust/lisma && cargo build --release) # Build the Rust compiler CLI + LSP
(cd rust/isma-runner && cargo build --release) # Build the native simulation runner
```

## Architecture Rules

### Keep CLI Process Details Out of Business Logic

**Never launch or inspect CLI tool processes outside `rust/isma-ui/crates/domain/src/external/`.** The UI's business logic talks to the tools only through the `SimulationServerFacade` (`facade.rs`) and its DTOs (`dtos.rs`).

- **`crates/domain/src/external/`** — owns process launching, stdin/stdout/stderr plumbing, exit-code handling, and the CLI protocols (compiler: source on stdin, `.class` bytes or `row:col:message` diagnostics on stdout; runner: binary exchange format on stdout).
- **`crates/domain/` (outside `external/`)** — pure domain models (project, preferences, simulation state) and the facade's DTOs (`CompileResult`, `ValidationResult`, `RunSimulationParams`, `CachedSimulationResult`). No process handles leak into `crates/app/` UI components.

This keeps the CLI protocols (arguments, streams, exit codes) confined to the integration layer, so the tools can evolve or be rewritten independently.
