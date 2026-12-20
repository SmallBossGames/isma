# ISMA (Инструментальное моделирование)

Mathematical modeling and symbolic computation environment for educational and analytical purposes. The LISMA compiler and the language server, the desktop UI, and GrIn are Rust applications under `rust/`; the simulation runner, the model runtime, and calcmodel remain Kotlin/JVM. The desktop UI and GrIn are kept as git submodules under `rust/`; the LISMA compiler/LSP workspace `rust/lisma/` lives in this repo.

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
- **rust/lisma/** - LISMA compiler + language server, Rust cargo workspace (replaced the Kotlin front end; contract-verified — see "Rust toolchain" below)
  - `crates/lisma-lexer/` - tokenizer, shared by the compiler and the LSP (the only shared component)
  - `crates/lisma-parser/` - AST + parser
  - `crates/lisma-hsm/` - HSM intermediate representation (backend-facing interface)
  - `crates/lisma-translator/` - AST → HSM
  - `crates/lisma-fdm/` - PDE → ODE approximation (finite differences)
  - `crates/lisma-backend-jvm/` - JVM backend: HSM → Java source → `javac` → `.class`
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

### Language Server (LSP)
- **rust/lisma/crates/lisma-lsp/** - Standalone LISMA language server (Rust, binary `isma-lsp`): LSP over stdio (JSON-RPC 2.0, Content-Length framing), semantic tokens via the `lisma-lexer` crate; `tests/lifecycle.rs` replays the UI's exact wire exchange, `tests/differential.rs` pins token parity vs the frozen Kotlin-server golden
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

The Rust UI (`rust/isma-ui`) launches the two standalone CLIs as separate processes, and the `rust/lisma/crates/lisma-lsp` language server as a separate process communicating via LSP over stdio (syntax highlighting): the LISMA compiler CLI (`lisma-compiler-cli`, Rust, `rust/lisma/crates/lisma-compiler-cli`) to compile LISMA sources to a compiled `.class` file (LISMA on stdin, `.class` on stdout), and the simulation runner CLI (`isma-solver:cli`, batteries-included, JVM) to run each simulation, streaming the result on stdout in the ISMA exchange binary format.

- **rust/isma-ui/crates/domain/src/external/** - Tool-process layer (Rust port of the Kotlin `external-services`):
  - `launcher.rs` - CLI process layer: path resolution + launch (`CliLauncher`), per-tool env vars
  - `compiler.rs` / `runner.rs` - `LismaCompilerCli` (compile/validate via stdin), `SimulationRunnerCli` (run + `--list-methods`)
  - `lsp.rs`, `lsp_manager.rs`, `lsp_transport.rs` - LSP client layer driving `isma-lsp`
  - `active.rs` - `ActiveSimulation` (streams the runner's binary stdout into a result file, exposes TIME values for progress)
  - `facade.rs` + `dtos.rs` - `SimulationServerFacade`: compile (model ID = local `.class` path), validate, run/monitor/cancel (local simulation IDs), result download, method listing; and its DTOs
- **Tool resolution** — the UI resolves each tool through config layers (`isma.toml`, `isma.local.toml`, `<config dir>/isma-ui-rs/`); every key also has an `ISMA_`-prefixed env var that wins over the files: `ISMA_COMPILER` (compiler CLI), `ISMA_RUNNER` (simulation runner), `ISMA_GRIN` (GrIn executable), `ISMA_LSP` (language server)
- **Bundle** — `.ci-cd/build-bundle.sh` (Linux/macOS) or `.ci-cd/build-bundle.ps1` (Windows) creates `build/bundle/` with all apps: the Rust UI + GrIn binaries (submodules, cargo-built), the Rust compiler CLI (`lisma-compiler-cli-app/bin/lisma-compiler-cli`) and LSP (`isma-lsp-app/bin/isma-lsp`, both from `rust/lisma`, cargo-built), plus the standalone `simulation-runner-cli-app` Gradle distribution — and a launcher (`run-ui.sh`, `run-ui.command` for double-click on macOS, `run-ui.bat` on Windows) that wires all tool paths via env vars (`ISMA_COMPILER`, `ISMA_RUNNER`, `ISMA_GRIN`, `ISMA_LSP`). Bundles are per-OS: the Rust binaries are host-platform-specific and the runner needs a JVM, so build each bundle on its target OS. The Rust compiler invokes `javac` at compile time (`ISMA_JAVAC` wins, else the walk-up default), so a JDK must be present wherever the bundle's compiler runs

---

## Rust toolchain (`rust/lisma/`)

The LISMA compiler and language server are a cargo workspace at `rust/lisma/`
(not a git submodule; built from this repo, not by the root Gradle build):

```bash
(cd rust/lisma && cargo build --release)   # binaries: target/release/lisma-compiler-cli, target/release/isma-lsp
(cd rust/lisma && cargo test --release)    # full test suite (differentials skip cleanly without their references)
```

**CLI contract (frozen — the UI and the e2e harness depend on it):** `lisma-compiler-cli`
reads LISMA source on stdin and writes the compiled `.class` to stdout (or
`--out <path>`); `--validate` mode checks without emitting; diagnostics are
`<row>:<col>:<message>` lines on stdout; exit codes `0` (success) / `1` (failure).

**JVM dependency:** the backend generates Java source and invokes `javac`
(the runner needs a JVM anyway, and the bundle still ships one). Resolution:
`ISMA_JAVAC` / `ISMA_CALCMODEL_CLASSPATH` win, else walk-up defaults
(`lisma-compiler/hsm-jvm-calcmodel/build/classes/java/main`, then the bundle's
calcmodel jars). The calcmodel module is part of the kept JVM runtime side.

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
./.ci-cd/build-bundle.sh # Build application distribution bundle (UI + CLIs)
(cd rust/lisma && cargo build --release) # Build the Rust compiler CLI + LSP
```

## Architecture Rules

### Keep CLI Process Details Out of Business Logic

**Never launch or inspect CLI tool processes outside `rust/isma-ui/crates/domain/src/external/`.** The UI's business logic talks to the tools only through the `SimulationServerFacade` (`facade.rs`) and its DTOs (`dtos.rs`).

- **`crates/domain/src/external/`** — owns process launching, stdin/stdout/stderr plumbing, exit-code handling, and the CLI protocols (compiler: source on stdin, `.class` bytes or `row:col:message` diagnostics on stdout; runner: binary exchange format on stdout).
- **`crates/domain/` (outside `external/`)** — pure domain models (project, preferences, simulation state) and the facade's DTOs (`CompileResult`, `ValidationResult`, `RunSimulationParams`, `CachedSimulationResult`). No process handles leak into `crates/app/` UI components.

This keeps the CLI protocols (arguments, streams, exit codes) confined to the integration layer, so the tools can evolve or be rewritten independently.
