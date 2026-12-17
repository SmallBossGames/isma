# ISMA (Инструментальное моделирование)

Kotlin-based mathematical modeling and symbolic computation environment for educational and analytical purposes; desktop UI and GrIn are Rust (GPUI) applications kept as git submodules under `rust/`.

---

## Technology Stack

- **Language:** Kotlin (compiler, solver, CLIs)
- **UI Language:** Rust (GPUI/gpui-kit) — `rust/isma-ui`, `rust/grin`
- **JVM Runtime:** Java Virtual Machine
- **Build System:** Gradle with Kotlin DSL (`build.gradle.kts`)
- **IDE:** IntelliJ IDEA

---

## Working Order — Read Docs Before Code

**Always read `docs/` before reading any source code.** When investigating or modifying a component:

1. Check if `docs/<module>/` exists (e.g. `docs/isma-ui/`)
2. Read the documentation first — it provides context, architecture, and API contracts
3. Only then read the source code files

---

## Project Modules

### Core Math & Analysis
- **rust/grin/** - Rust-based interactive function visualization and analysis environment *(git submodule → [grin-rs](https://github.com/SmallBossGames/grin-rs), standalone cargo project)*
  - `crates/domain/` - All logic, zero UI dependencies: expression engine, math, transforms, wavelets, file readers (CSV/XLSX), ISMA exchange format, canvas model + services, project persistence, CLI parsing
  - `crates/app/` - GPUI UI: window shell, menus, toolbar, side panel, canvas painting + gestures, modal dialogs

### Compiler Infrastructure
- **lisma-compiler/** - LISMA compiler
  - `lib/` - Minimal public compiler API (`LismaCompiler`: compile LISMA source to a self-contained `.class`, validate) for embedding into other JVM projects
  - `runtime/` - Minimal public API (`LismaModelRuntime.load`) to launch a model from a compiled `.class` file (fresh classloader per model; the class is the final artifact — equations, transitions and initial conditions as generated Java code)
  - `hsm-core/` - Core compiler
  - `hsm-fdm/` - Finite difference method backend
  - `hsm-jvm/`, `hsm-jvm-calcmodel/` - JVM implementation
  - `lisma-translator-hsm/` - LISMA → HSM translator (ANTLR4 grammar)
  - `cli/` - Standalone LISMA compiler CLI: thin wrapper over `lib`; reads LISMA from stdin, writes the compiled `.class` file (self-contained analyzed hybrid-system class: equations, transitions and initial conditions as generated Java code) to stdout (`lisma-compiler-cli`); also supports `--validate`; launched by the UI as a separate process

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

### Language Server (LSP)
- **lisma-compiler/lisma-lsp/** - Standalone LISMA language server: LSP over stdio (JSON-RPC 2.0, Content-Length framing), semantic tokens via ANTLR4 lexer
  - `protocol/` - LSP framing + request dispatch
  - `lsp/` - LISMA language service (semantic tokens) + token codec
  - `smoke.py` - stdio smoke test
  - *See `docs/isma-lsp/` for details*

### Documentation
- **docs/** - Index: [`docs/README.md`](docs/README.md)
- **docs/legacy/** - Converted 2015–2016 documentation (user manual, HSM representation, verified model examples)
- **docs/isma-ui/** - Rust UI entry-point doc (tool resolution, build, error handling) + JavaFX reference docs (behavioral/UX parity spec)
- **docs/isma-solver/** - Solver documentation (methods, events, CLI, verification)
- **docs/isma-lsp/** - Language server documentation
- **docs/grin/** - GrIn entry-point doc (Rust) + JavaFX reference docs
- **docs/todo/** - Code audit findings and task plans

### Out-of-Process Architecture (UI + CLIs)

The Rust UI (`rust/isma-ui`) launches the two standalone CLIs as separate processes, and the `lisma-compiler/lisma-lsp` language server as a separate process communicating via LSP over stdio (syntax highlighting): the LISMA compiler CLI (`lisma-compiler:cli`, a thin wrapper over the `lisma-compiler:lib` public API) to compile LISMA sources to a compiled `.class` file (LISMA on stdin, `.class` on stdout), and the simulation runner CLI (`isma-solver:cli`, batteries-included) to run each simulation, streaming the result on stdout in the ISMA exchange binary format.

- **rust/isma-ui/crates/domain/src/external/** - Tool-process layer (Rust port of the Kotlin `external-services`):
  - `launcher.rs` - CLI process layer: path resolution + launch (`CliLauncher`), per-tool env vars
  - `compiler.rs` / `runner.rs` - `LismaCompilerCli` (compile/validate via stdin), `SimulationRunnerCli` (run + `--list-methods`)
  - `lsp.rs`, `lsp_manager.rs`, `lsp_transport.rs` - LSP client layer driving `isma-lsp`
  - `active.rs` - `ActiveSimulation` (streams the runner's binary stdout into a result file, exposes TIME values for progress)
  - `facade.rs` + `dtos.rs` - `SimulationServerFacade`: compile (model ID = local `.class` path), validate, run/monitor/cancel (local simulation IDs), result download, method listing; and its DTOs
- **Tool resolution** — the UI resolves each tool through config layers (`isma.toml`, `isma.local.toml`, `<config dir>/isma-ui-rs/`); every key also has an `ISMA_`-prefixed env var that wins over the files: `ISMA_COMPILER` (compiler CLI), `ISMA_RUNNER` (simulation runner), `ISMA_GRIN` (GrIn executable), `ISMA_LSP` (language server)
- **Bundle** — `.ci-cd/build-bundle.sh` (Linux/macOS) or `.ci-cd/build-bundle.ps1` (Windows) creates `build/bundle/` with all apps (Rust UI + GrIn binaries built by cargo, LSP, plus standalone `lisma-compiler-cli-app` and `simulation-runner-cli-app` distributions) + a launcher (`run-ui.sh`, `run-ui.command` for double-click on macOS, `run-ui.bat` on Windows) that wires all tool paths via env vars. Bundles are per-OS: the Rust binaries are host-platform-specific and the CLI apps need a JVM, so build each bundle on its target OS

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
./gradlew build          # Build all modules
./gradlew :module:build  # Build specific module
./.ci-cd/build-bundle.sh # Build application distribution bundle (UI + CLIs)
```

## Architecture Rules

### Keep CLI Process Details Out of Business Logic

**Never launch or inspect CLI tool processes outside `rust/isma-ui/crates/domain/src/external/`.** The UI's business logic talks to the tools only through the `SimulationServerFacade` (`facade.rs`) and its DTOs (`dtos.rs`).

- **`crates/domain/src/external/`** — owns process launching, stdin/stdout/stderr plumbing, exit-code handling, and the CLI protocols (compiler: source on stdin, `.class` bytes or `row:col:message` diagnostics on stdout; runner: binary exchange format on stdout).
- **`crates/domain/` (outside `external/`)** — pure domain models (project, preferences, simulation state) and the facade's DTOs (`CompileResult`, `ValidationResult`, `RunSimulationParams`, `CachedSimulationResult`). No process handles leak into `crates/app/` UI components.

This keeps the CLI protocols (arguments, streams, exit codes) confined to the integration layer, so the tools can evolve or be rewritten independently.
