# ISMA Documentation

## Structure

| Directory | Contents |
| --- | --- |
| [legacy/](legacy/README.md) | Converted 2015–2016 documentation: user manual, HSM internal representation, model examples (maintained markdown copies; original `.doc`/`.docx` kept alongside) |
| [isma-ui/](isma-ui/README.md) | JavaFX UI: architecture, domain layer, external services (CLI integration), editors, use cases |
| [isma-solver/](isma-solver/README.md) | Solver: method API contract, all integration methods, event detection, runner CLI and verification |
| [isma-lsp/](isma-lsp/README.md) | LISMA language server: architecture and LSP protocol |
| [grin/](grin/README.md) | Grin — graphical interactive function visualization: architecture and module structure |
| [todo/](todo/README.md) | Code audit findings and task plans |

## Where to look first

| Question | Document |
| --- | --- |
| How the whole environment worked in 2015–2016 | [legacy/user-manual.md](legacy/user-manual.md) |
| LISMA language grammar changes since 2016 | [legacy/README.md](legacy/README.md#what-changed-since-20152016) |
| HSM model representation (compiler internals) | [legacy/hsm-internal-representation.md](legacy/hsm-internal-representation.md) |
| Compile → run → visualize pipeline | [isma-ui/01-architecture.md](isma-ui/01-architecture.md) |
| Integration methods and step control | [isma-solver/03-methods.md](isma-solver/03-methods.md) |
| Model examples (verified against current compiler) | [legacy/model-examples-gs.md](legacy/model-examples-gs.md), [legacy/model-examples-pde.md](legacy/model-examples-pde.md) |