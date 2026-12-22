# lisma-compiler

The LISMA compiler and language server: a cargo workspace at
[`rust/lisma/`](../../rust/lisma/) with two binaries — `lisma-compiler-cli`
(LISMA source → compiled artifact) and `isma-lsp` (syntax highlighting for UI
clients). The workspace replaced the Kotlin/ANTLR front end in 2026-12; the
replacement is contract-verified, not assumed (see
[05-testing.md](05-testing.md)).

```bash
(cd rust/lisma && cargo build --release)    # -> target/release/lisma-compiler-cli, target/release/isma-lsp
(cd rust/lisma && cargo test --release)     # full suite; differentials skip cleanly without their references
```

The workspace is **not** a git submodule and is **not** built by the root
Gradle build. The bundle
(`.ci-cd/build-bundle.sh`) copies the binaries to
`build/bundle/lisma-compiler-cli-app/bin/lisma-compiler-cli` and
`build/bundle/isma-lsp-app/bin/isma-lsp`; the UI resolves them through
`ISMA_COMPILER` / `ISMA_LSP`.

## Workspace

| Crate | Role | Depends on |
|---|---|---|
| `lisma-lexer` | Tokenizer, **shared by the compiler and the LSP** (the only shared component); ports the 62 lexer rules of `Lisma.g4` token-for-token | — |
| `lisma-parser` | AST + recursive-descent/Pratt parser | `lisma-lexer` |
| `lisma-hsm` | HSM intermediate representation — the backend-facing interface; pure, compile-time only | `indexmap` |
| `lisma-translator` | AST → HSM lowering | `lisma-parser`, `lisma-hsm` |
| `lisma-fdm` | Finite-difference PDE → ODE conversion (HSM → HSM) | `lisma-hsm` |
| `lisma-backend-jvm` | JVM backend: HSM → Java source → `javac` → `.class` | `lisma-hsm` |
| `lisma-backend-rust` | Native backend: HSM → Rust source → `rustc` → Model-ABI-v1 cdylib | `lisma-hsm` |
| `lisma-compiler-cli` | Binary `lisma-compiler-cli`: the frozen compile/validate/check CLI | front end + both backends |
| `lisma-lsp` | Binary `isma-lsp`: language server (semantic tokens); depends **only** on the lexer | `lisma-lexer` |

Dependency direction is the layering enforcement: the backends see nothing but
the IR (the front-end crates are their *dev*-dependencies, used only by the
end-to-end test harnesses), and the LSP sees nothing but the lexer.

```mermaid
flowchart LR
    CLI["lisma-compiler-cli<br/>(bin: lisma-compiler-cli)"]
    LSP["lisma-lsp<br/>(bin: isma-lsp)"]
    P["lisma-parser"]
    L["lisma-lexer"]
    TR["lisma-translator"]
    IR["lisma-hsm"]
    F["lisma-fdm"]
    BJ["lisma-backend-jvm"]
    BR["lisma-backend-rust"]

    CLI --> P & TR & F & BJ & BR
    TR --> P & IR
    P --> L
    F --> IR
    BJ --> IR
    BR --> IR
    LSP --> L
```

## Pipeline

LISMA source goes through the front end once; `--target` then dispatches to
one of the two backends:

```mermaid
flowchart LR
    SRC["LISMA source<br/>(stdin)"] --> LEX["lisma-lexer"]
    LEX --> PARSE["lisma-parser<br/>(AST)"]
    PARSE --> TRANS["lisma-translator<br/>(HSM)"]
    TRANS --> GATE{"Hsm::is_pde?"}
    GATE -->|yes| FDM["lisma-fdm<br/>(PDE → ODE)"]
    GATE -->|no| DISP
    FDM --> DISP{"--target"}
    DISP -->|"jvm (default)"| JVM["lisma-backend-jvm<br/>Java source → javac"]
    DISP -->|native| RUST["lisma-backend-rust<br/>Rust source → rustc"]
    JVM --> CLS[".class<br/>(HybridSystem subclass)"]
    RUST --> SO["cdylib<br/>(Model ABI v1)"]
    CLS --> JVMRUN["JVM runner<br/>(LismaModelRuntime)"]
    SO --> NATIVERUN["native runner<br/>(simulation-runner-native)"]
```

Diagnostics are `<row>:<col>:<message>` lines on stdout (row 1-based, col
0-based code-point column); internal failures go to stderr prefixed
`lisma-compiler-cli: `; exit codes are `0`/`1`. Full contract:
[04-cli-contract.md](04-cli-contract.md).

## Documents

| Document | Contents |
|---|---|
| [01-architecture.md](01-architecture.md) | Workspace structure, crate responsibilities, key design decisions (contract-verified rewrite, declaration-order artifact contract, position conventions), relation to the legacy HSM doc and the JVM runtime side |
| [02-front-end.md](02-front-end.md) | Lexer (token kinds, error format, quirks), parser (AST shape, error phrasing), HSM IR (what the backends consume), translator (pass pipeline, diagnostics), FDM (PDE → ODE approximation) |
| [03-backends.md](03-backends.md) | `lisma-backend-jvm` (emitted-class contract, javac invocation, calcmodel classpath resolution) and `lisma-backend-rust` (emitted module, rustc invocation, the 12 Model-ABI-v1 exports) |
| [04-cli-contract.md](04-cli-contract.md) | The frozen CLI contract in full: compile/validate/`--target`/`--check`, streams, exit codes, env vars, known cosmetic divergences from the old Kotlin CLI |
| [05-testing.md](05-testing.md) | The verification gates expanded: corpus loadability, goldens, LSP token parity, UI wire lifecycle, CLI differential, e2e cross-method agreement, native lane — commands, references, skip-cleanly behavior |

## Where the details live

- **LSP architecture and protocol** — [docs/isma-lsp/](../isma-lsp/README.md)
  (architecture, wire format, lifecycle tests). Not duplicated here; the
  workspace docs cover the compiler side only.
- **AGENTS.md «Rust toolchain»** (`AGENTS.md`, section
  [Rust toolchain](../../AGENTS.md#rust-toolchain-rustlisma)) — the
  working agreement: CLI contract summary, JVM/native dependency resolution,
  the verification-gates table, known cosmetic divergences. Secondary to
  these docs; both describe the same code.
- **Legacy HSM representation** —
  [docs/legacy/hsm-internal-representation.md](../legacy/hsm-internal-representation.md)
  documents the *old Kotlin* class model (`hsm-core` and friends, deleted
  2026-12). The Rust IR in `lisma-hsm` carries the same entity names; see
  [02-front-end.md § HSM IR](02-front-end.md#hsm-ir-lisma-hsm).
- **Historical plans** — [docs/todo/rust-compiler-lsp/](../todo/rust-compiler-lsp/)
  (`plan.md` + `task-01…task-10`): the Kotlin → Rust migration plans the
  workspace was built from. History; reference only, never a spec.
- **Per-crate READMEs** — `rust/lisma/crates/lisma-lexer/README.md`,
  `lisma-parser/README.md`, `lisma-translator/README.md`, `lisma-fdm/README.md`,
  `lisma-backend-jvm/README.md` carry crate-level parity notes (reproduced
  reference quirks, golden-regeneration steps).
- **Runner side** — the JVM runner (`lisma-compiler/runtime`,
  `LismaModelRuntime`) and the native runner (`rust/isma-runner`,
  `simulation-runner-native`):
  [docs/isma-solver/05-cli-and-verification.md](../isma-solver/05-cli-and-verification.md),
  [docs/isma-solver/06-native-runner.md](../isma-solver/06-native-runner.md).

## Key files

| File | Purpose |
|---|---|
| `rust/lisma/Cargo.toml` | Workspace manifest (9 members, edition 2024, shared `indexmap`) |
| `rust/lisma/crates/lisma-compiler-cli/src/main.rs` | CLI orchestration: arg handling, validate/compile modes, `--target` dispatch |
| `rust/lisma/crates/lisma-compiler-cli/src/check.rs` | The `--check` self-check (probe model, artifact-kind + ABI verification) |
| `rust/lisma/crates/lisma-hsm/src/lib.rs` | The `Hsm` root: variable table, automata, linear system, `TIME`/`init` conventions |
| `rust/lisma/crates/lisma-backend-jvm/src/builder.rs` | The emitted Java class renderer |
| `rust/lisma/crates/lisma-backend-rust/src/builder.rs` | The emitted Rust module renderer (Model ABI v1 exports) |
| `rust/lisma/crates/lisma-backend-jvm/src/config.rs` | `ISMA_JAVAC` / `ISMA_CALCMODEL_CLASSPATH` resolution + walk-up defaults |
| `rust/lisma/crates/lisma-backend-rust/src/config.rs` | `ISMA_RUSTC` resolution |
| `e2e-tests/models/*.lisma` | The 36-model corpus every differential gate runs over (provenance: `e2e-tests/src/test/kotlin/ru/nstu/isma/e2e/ModelManifest.kt`) |
