# ISMA Documentation

## Structure

| Directory | Contents |
| --- | --- |
| [legacy/](legacy/README.md) | Converted 2015–2016 documentation: user manual, HSM internal representation, model examples (maintained markdown copies; original `.doc`/`.docx` kept alongside) |
| [isma-solver/](isma-solver/README.md) | Solver: method API contract, all integration methods, event detection, runner CLI and verification, native runner (Rust twin + Model ABI v1) |
| [isma-runner/]()(isma-runner/README.md) | Native simulation runner (Rust, `rust/isma-runner` cargo workspace): architecture, method framework, testing |
| [isma-lsp/](isma-lsp/README.md) | LISMA language server (Rust, `rust/lisma/crates/lisma-lsp`): architecture and LSP protocol |
| [lisma-compiler/](lisma-compiler/README.md) | LISMA compiler (Rust, `rust/lisma/` cargo workspace): architecture, front end (lexer/parser/HSM IR/translator/FDM), backends (JVM + native), CLI contract, verification gates |
| `rust/isma-ui/docs/` (inside the submodule) | Rust UI (GPUI) docs: hub (`README.md`), parity checklist, and the historical JavaFX reference subtree — moved into the `rust/isma-ui` submodule repo |
| `rust/grin/docs/` (inside the submodule) | GrIn docs: hub (`README.md`), FEATURES, UI-DESIGN, JavaFX reference — moved into the `rust/grin` submodule repo |
| [todo/](todo/README.md) | Code audit findings and task plans |

## Where to look first

| Question | Document |
| --- | --- |
| How the whole environment worked in 2015–2016 | [legacy/user-manual.md](legacy/user-manual.md) |
| LISMA language grammar changes since 2016 | [legacy/README.md](legacy/README.md#what-changed-since-20152016) |
| HSM model representation (compiler internals) | [legacy/hsm-internal-representation.md](legacy/hsm-internal-representation.md) (Kotlin class model; Rust port in `rust/lisma/`) |
| Rust LISMA compiler + LSP workspace: crate layout, pipeline, CLI contract, backends, parity gates, known diagnostic divergences | [lisma-compiler/](lisma-compiler/README.md) (full docs; secondary: [AGENTS.md «Rust toolchain»](../AGENTS.md#rust-toolchain-rustlisma)) |
| How the Rust UI works (hub) | `rust/isma-ui/docs/README.md` (inside the submodule) |
| How GrIn works (hub) | `rust/grin/docs/README.md` (inside the submodule) |
| Compile → run → visualize pipeline | `rust/isma-ui/docs/README.md` (inside the submodule) |
| UI / GrIn feature parity vs. the JavaFX original | `rust/isma-ui/docs/parity-checklist.md`, `rust/grin/docs/FEATURES.md` (inside the submodules) |
| Integration methods and step control | [isma-solver/03-methods.md](isma-solver/03-methods.md) |
| Native simulation runner (Rust) workspace: architecture, method framework, testing; Model ABI v1, dual-backend selection | [isma-runner/]()(isma-runner/README.md) (full docs; contract + Model ABI v1 reference: [isma-solver/06-native-runner.md](isma-solver/06-native-runner.md)) |
| Model examples (verified against current compiler) | [legacy/model-examples-gs.md](legacy/model-examples-gs.md), [legacy/model-examples-pde.md](legacy/model-examples-pde.md) |