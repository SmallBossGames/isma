# ISMA Documentation

## Structure

| Directory | Contents |
| --- | --- |
| [legacy/](legacy/README.md) | Converted 2015–2016 documentation: user manual, HSM internal representation, model examples (maintained markdown copies; original `.doc`/`.docx` kept alongside) |
| [isma-ui/](isma-ui/README.md) | Rust UI (GPUI): entry point, tool resolution, build, error handling; plus JavaFX reference docs (architecture, domain layer, external services, editors, use cases) |
| [isma-solver/](isma-solver/README.md) | Solver: method API contract, all integration methods, event detection, runner CLI and verification, native runner (Rust twin + Model ABI v1) |
| [isma-lsp/](isma-lsp/README.md) | LISMA language server (Rust, `rust/lisma/crates/lisma-lsp`): architecture and LSP protocol |
| [grin/](grin/README.md) | Grin — graphical interactive function visualization (Rust): entry point, CLI, build; plus JavaFX reference docs |
| [todo/](todo/README.md) | Code audit findings and task plans |

## Where to look first

| Question | Document |
| --- | --- |
| How the whole environment worked in 2015–2016 | [legacy/user-manual.md](legacy/user-manual.md) |
| LISMA language grammar changes since 2016 | [legacy/README.md](legacy/README.md#what-changed-since-20152016) |
| HSM model representation (compiler internals) | [legacy/hsm-internal-representation.md](legacy/hsm-internal-representation.md) (Kotlin class model; Rust port in `rust/lisma/`) |
| Rust LISMA compiler + LSP workspace: crate layout, CLI contract, parity gates, known diagnostic divergences | [AGENTS.md «Rust toolchain»](../AGENTS.md#rust-toolchain-rustlisma) |
| Compile → run → visualize pipeline | [isma-ui/README.md](isma-ui/README.md#architecture--data-flow) |
| UI / GrIn feature parity vs. the JavaFX original | `rust/isma-ui/docs/parity-checklist.md`, `rust/grin/docs/FEATURES.md` (inside the submodules) |
| Integration methods and step control | [isma-solver/03-methods.md](isma-solver/03-methods.md) |
| Native simulation runner (Rust), Model ABI v1, dual-backend selection | [isma-solver/06-native-runner.md](isma-solver/06-native-runner.md) |
| Model examples (verified against current compiler) | [legacy/model-examples-gs.md](legacy/model-examples-gs.md), [legacy/model-examples-pde.md](legacy/model-examples-pde.md) |