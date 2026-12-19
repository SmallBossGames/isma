# isma-lsp

Standalone LISMA language server. A CLI process speaking the [Language Server Protocol](https://microsoft.github.io/language-server-protocol/) (JSON-RPC 2.0, `Content-Length` framing) over stdio, providing syntax highlighting for LISMA source code to UI clients.

**Implementation: Rust** — `rust/lisma/crates/lisma-lsp` in the `rust/lisma` cargo workspace (the Kotlin `lisma-compiler/lisma-lsp` module was replaced by it; token output is parity-proven against the frozen Kotlin-server golden over the whole `e2e-tests/models/` corpus).

## Quick Navigation

| Document | Contents |
|----------|----------|
| [01-overview.md](01-overview.md) | Architecture, crate structure, token model, dependency graph |
| [02-protocol.md](02-protocol.md) | LSP protocol details: handshake, document sync, semantic token wire format, lifecycle tests |

## Quick Start

```bash
(cd rust/lisma && cargo build --release)          # -> rust/lisma/target/release/isma-lsp
(cd rust/lisma && cargo test --release -p lisma-lsp)  # ported tests + lifecycle + corpus differential
```

The binary is `isma-lsp` (launcher name; `serverInfo.name` is `lisma-lsp`). The bundle places it at `build/bundle/isma-lsp-app/bin/isma-lsp`, wired via `ISMA_LSP`.

## Key Files

| File | Purpose |
|------|---------|
| `rust/lisma/crates/lisma-lsp/src/main.rs` | Entry point — `LspServer::new(stdin, stdout).run()` |
| `rust/lisma/crates/lisma-lsp/src/server.rs` | JSON-RPC dispatch loop, document store, request handlers |
| `rust/lisma/crates/lisma-lsp/src/framing.rs` | `Content-Length` framing: read/write LSP messages |
| `rust/lisma/crates/lisma-lsp/src/service.rs` | LISMA language service — semantic tokens via the shared `lisma-lexer` |
| `rust/lisma/crates/lisma-lsp/src/tokens.rs` | Token types, legend, LSP relative-format encoder/decoder |
| `rust/lisma/crates/lisma-lsp/src/json.rs` | Minimal JSON value model (hand-rolled; no serde/LSP crates) |
| `rust/lisma/crates/lisma-lsp/tests/lifecycle.rs` | End-to-end stdio tests driving the real binary with the UI's exact wire exchange |
| `rust/lisma/crates/lisma-lsp/tests/differential.rs` + `tests/golden/corpus.semtokens.json` | Corpus token parity vs the frozen Kotlin-server output |

## Who Uses It

The Rust UI (`rust/isma-ui`) launches `isma-lsp` as a background process and talks to it over stdio:

- `crates/domain/src/external/lsp.rs`, `lsp_manager.rs`, `lsp_transport.rs` — LSP client layer
- The server path resolves through the config layers with the `ISMA_LSP` environment variable winning (see `crates/domain/src/external/launcher.rs`)

The wire exchange is replayed frame-for-frame by `tests/lifecycle.rs` (initialize → didOpen → semanticTokens → shutdown → exit), byte-identical to what the UI client sends.