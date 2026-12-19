# isma-lsp — Architecture Overview

## Purpose

`isma-lsp` provides LISMA language features to UI clients over the Language Server Protocol. It replaces the previous gRPC `Highlight` RPC: instead of the UI asking the simulation server to tokenize source, each UI now launches a dedicated language server process and pulls semantic tokens over stdio.

The first cut covers **syntax highlighting only** (keywords, comments, numbers). The architecture is built for extension: new pull features are added as `LspServer::handle` branches backed by `crate::service` capabilities; push features (e.g. `textDocument/publishDiagnostics`) go through `LspServer::send_notification`.

**Implementation: Rust**, `rust/lisma/crates/lisma-lsp` — a port of the Kotlin `lisma-compiler/lisma-lsp` module (deleted 2026-12 after parity was proven). The protocol contract is frozen: byte-identical wire frames for the UI's exchange (`tests/lifecycle.rs`) and token-identical output over the whole corpus (`tests/differential.rs` vs the frozen Kotlin-server golden).

## Crate Structure

```
rust/lisma/crates/lisma-lsp/
├── Cargo.toml                 # binary `isma-lsp`; depends only on lisma-lexer
├── src/
│   ├── main.rs                # entry point
│   ├── framing.rs             # Content-Length framing (ports LspMessages.kt)
│   ├── server.rs              # JSON-RPC dispatch, document store (ports LspServer.kt)
│   ├── service.rs             # semantic tokens via lisma-lexer (ports LismaLanguageService.kt)
│   ├── tokens.rs              # legend, relative-format encoder/decoder (ports SemanticTokens.kt)
│   └── json.rs                # minimal hand-rolled JSON value model
└── tests/
    ├── lifecycle.rs           # drives the real binary over stdio (the UI's exact exchange)
    ├── differential.rs        # corpus token parity vs the frozen golden
    └── golden/corpus.semtokens.json
```

The crate is deliberately dependency-light: no serde, no LSP crates — hand-rolled JSON-RPC over the shared `lisma-lexer` crate (the only shared component between the compiler and the LSP; the lexer boundary is enforced by the cargo dependency graph).

## Dependency Graph

```mermaid
flowchart LR
    subgraph isma-lsp["📦 lisma-lsp (bin: isma-lsp)"]
        Main["📄 main.rs"]
        Server["📄 server.rs"]
        Framing["📄 framing.rs"]
        Service["📄 service.rs"]
        Codec["📄 tokens.rs"]
        Json["📄 json.rs"]
    end

    subgraph deps["workspace"]
        Lexer["lisma-lexer<br/>(rust/lisma/crates/lisma-lexer)"]
    end

    Main --> Server
    Server --> Framing
    Server --> Service
    Server --> Codec
    Framing --> Json
    Service --> Lexer
    Service --> Codec

    classDef grpc fill:#e1f5fe,stroke:#0288d1,stroke-width:2px
    classDef handler fill:#f3e5f5,stroke:#7b1fa2,stroke-width:2px
    classDef external fill:#e8f5e9,stroke:#388e3c,stroke-width:2px
    class Server,Framing grpc
    class Service,Codec handler
    class Lexer external
```

The lexer is **shared, not duplicated**: `service.rs` calls `lisma_lexer::lex` — the same Rust port of the ANTLR4 grammar that the compiler CLI uses.

## Communication Flow

```mermaid
sequenceDiagram
    participant UI as UI client<br/>(lsp_transport.rs)
    participant Proc as isma-lsp process
    participant Svc as service.rs

    UI->>Proc: initialize (capabilities)
    Proc-->>UI: capabilities (semanticTokensProvider, legend)
    UI->>Proc: initialized
    UI->>Proc: textDocument/didOpen (full text)
    UI->>Proc: textDocument/didChange (full text, version N)
    UI->>Proc: textDocument/semanticTokens/full
    Proc->>Svc: semantic_tokens(text)
    Svc-->>Proc: Vec<SemanticTokenData>
    Proc-->>UI: data (5 ints per token, relative format)
    UI->>Proc: textDocument/didClose
    UI->>Proc: shutdown
    Proc-->>UI: null
    UI->>Proc: exit
    Note over Proc: exit(0)
```

- **Transport:** stdio. stdout carries the protocol only; diagnostics go to stderr.
- **Framing:** `Content-Length: N\r\n\r\n` + N UTF-8 bytes of JSON-RPC 2.0.
- **Document sync:** full document (LSP `textDocumentSync` kind 1) — the server keeps the latest full text per URI in a `HashMap`.
- **Pull model:** the UI requests `semanticTokens/full` after every edit; the server recomputes from the stored text.

## Token Model

`service::semantic_tokens` lexes the full text with `lisma-lexer` and maps token kinds to three LSP token types:

| LSP type | Legend index | Lexer token kinds |
|----------|--------------|--------------|
| `keyword` | 0 | `Const`, `State`, `For`, `If`, `Else`, `From`, `Macro`, `Set` (8 keywords) |
| `comment` | 1 | `BlockComment`, `LineComment` |
| `number` | 2 | `FloatingPointLiteral`, `DecimalLiteral` |

All other lexer tokens are filtered out. The mapping mirrors the Kotlin `typeFor`, so UI token parity is preserved (positions are UTF-16 code units, matching the Kotlin server's `String` offsets).

### Multi-line tokens

Lexer tokens can span lines (block comments, line comments include the trailing newline). `semantic_tokens` splits every token at line boundaries into per-line `(line, startChar, length, type)` segments, so the client never has to handle cross-line spans.

### Wire format

Tokens are encoded in the LSP **relative** format — 5 integers per token `[deltaLine, deltaStart, length, tokenType, tokenModifiers]` (see [02-protocol.md](02-protocol.md)). `tokens.rs` implements the format; its decoder is the reference for UI client implementations.

## Extension Model

- **New pull feature** (e.g. completion): add a method to `service`, a branch in `server::handle`, and the capability in `buildInitializeResult`.
- **New token type:** add an entry to `LismaTokenType` and to the `token_type` mapping — the legend is derived from the enum's discriminants, so the wire format and client legend stay in sync.
- **Push feature** (e.g. diagnostics): send a server-to-client notification from the dispatch loop; clients already have a reader loop for such messages.

## Build

```bash
(cd rust/lisma && cargo build --release)              # -> rust/lisma/target/release/isma-lsp
(cd rust/lisma && cargo test --release -p lisma-lsp)  # bin tests + lifecycle + corpus differential
```

- Binary name `isma-lsp` (the launcher name the UI resolves via `ISMA_LSP`); `serverInfo` reports `name: "lisma-lsp"`, `version: "1.0.0"`.
- The bundle copies the binary to `build/bundle/isma-lsp-app/bin/isma-lsp` (`.ci-cd/build-bundle.sh` / `.ps1`).