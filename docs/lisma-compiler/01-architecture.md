# Architecture

## Workspace layout

```
rust/lisma/
├── Cargo.toml                  # workspace: 9 members, edition 2024, shared indexmap dep
├── crates/
│   ├── lisma-lexer/            # tokenizer (compiler + LSP shared)
│   ├── lisma-parser/           # AST + parser
│   ├── lisma-hsm/              # HSM IR — the backend-facing interface
│   ├── lisma-translator/       # AST → HSM
│   ├── lisma-fdm/              # PDE → ODE (HSM → HSM)
│   ├── lisma-backend-jvm/      # HSM → Java source → javac → .class
│   ├── lisma-backend-rust/     # HSM → Rust source → rustc → cdylib
│   ├── lisma-compiler-cli/     # bin lisma-compiler-cli
│   └── lisma-lsp/              # bin isma-lsp
```

Workspace-level facts ([`Cargo.toml`](../../rust/lisma/Cargo.toml)):

- `resolver = "2"`, all members `edition = "2024"`, `version = "0.1.0"`.
- The only shared workspace dependency is `indexmap` — insertion-ordered
  maps/sets, because the HSM IR mirrors hsm-core's `LinkedHashMap` /
  `LinkedHashSet` iteration semantics (and replaces the old `HashMap` spots
  deterministically).
- `lisma-lsp` sets `autobins = false` and declares its `[[bin]]` explicitly:
  the binary is named `isma-lsp` (the launcher name the UI and the bundle
  use), while the package/crate is `lisma-lsp`.

## Crate responsibilities

| Crate | Consumes | Produces | Public API surface |
|---|---|---|---|
| `lisma-lexer` | source text | `LexOutput` (tokens with byte spans + line/col, `LexError`s) | `lex(src)`, `TokenKind` (96 kinds, `antlr_type()` mapping), `Span`, `Token`, `LexError` |
| `lisma-parser` | token stream | `Ast` (16 `Statement` variants, 1:1 with `Lisma.g4` productions) or `Vec<ParseError>` | `parse(src)`, `parse_tokens(tokens, src)`, `ParseError::render()` |
| `lisma-hsm` | — (data model) | `Hsm` — variable table, state automaton, linear system, out columns | `Hsm`, `HmVariable`/`HmVariableKind`, `HmVariableTable`, `HmExpression`/`ExpToken`/`ExpOperator`, `HmState`/`HmTransaction`/`HmPseudoState`, `HmLinearSystem`, `HmEventFunctionGroup`, boundary types |
| `lisma-translator` | `Ast` | `Hsm` or `Vec<Diagnostic>` | `translate(ast)`, `dump_hsm(&hsm)`, `Diagnostic` |
| `lisma-fdm` | `Hsm` (PDE-shaped) | `Hsm` (ODE/algebraic system) or `Diagnostic` | `convert(hsm)`, `APX_PREFIX` (`___apx`), `dump` module |
| `lisma-backend-jvm` | `Hsm` + `Config` | `.class` bytes or `Vec<Diagnostic>` | `generate(&hsm, &config)`, `generate_source(&hsm)`, `Config::resolve()`, `GENERATED_PACKAGE_NAME`/`GENERATED_CLASS_NAME` |
| `lisma-backend-rust` | `Hsm` + `Config` | cdylib bytes or `Vec<Diagnostic>` | `generate(&hsm, &config)`, `generate_source(&hsm)`, `Config::resolve()` |
| `lisma-compiler-cli` | stdin + args | artifact bytes / diagnostics / exit code | binary only (`main.rs` + `check.rs`) |
| `lisma-lsp` | stdin (LSP frames) | LSP frames (semantic tokens) | binary only; protocol details in [docs/isma-lsp/](../isma-lsp/README.md) |

### Layering rules (enforced by the dependency graph)

1. **The backends see nothing but the IR.** `lisma-backend-jvm` and
   `lisma-backend-rust` depend on `lisma-hsm` only; the front-end crates
   (`lisma-parser`, `lisma-translator`, `lisma-fdm`) appear in their
   `[dev-dependencies]` *solely* so the end-to-end corpus harnesses
   (`tests/differential.rs`) can run the full chain inside the crate's own
   test binary. Nothing in a backend's `src/` may reference the parser or
   translator.
2. **The LSP sees nothing but the lexer.** `lisma-lsp` depends on
   `lisma-lexer` alone — no serde, no LSP crates, hand-rolled JSON-RPC
   (`src/json.rs`). The lexer is the only component shared between the
   compiler and the language server.
3. **`lisma-hsm` is backend-agnostic and compile-time only.** No
   Java/calcmodel/codegen references; nothing of the IR is embedded in a
   compiled artifact (both backends bake everything into generated source).

## Key design decisions

### Contract-verified rewrite of the Kotlin front end

The workspace is the Rust rewrite of the Kotlin `lisma-compiler` front end
and `lisma-lsp` module (plans: [docs/todo/rust-compiler-lsp/](../todo/rust-compiler-lsp/);
the Kotlin modules were deleted in the 2026-12 cutover after parity was
proven). The acceptance bar was never "it compiles the same" but
**artifact contract + observable behavior**:

- the emitted `.class` must load through the **unchanged**
  `LismaModelRuntime` and simulate identically (corpus loadability gate,
  [05-testing.md](05-testing.md));
- the CLI process surface (streams, flags, exit codes, diagnostic positions)
  is frozen and differentially tested;
- the LSP's semantic tokens are parity-proven against the frozen Kotlin
  server's output over the whole corpus.

Every parity-sensitive decision below traces to one of those bars.

### Byte-parity dropped by decision (2026-12): declaration order wins

The old Kotlin toolchain collected variables in `java.util.HashMap`
iteration order, so emitted equation/`y[idx]`/result-column order was an
accident of hash ordering. The Rust IR uses insertion-ordered collections
(`indexmap`) everywhere, and the backends emit in the IR's **declaration
order**. The old toolchain's `java_hash_order` replay mode was removed;
byte-parity with the old toolchain's artifacts was **dropped by decision**
(2026-12):

- the artifact contract is unchanged — the generated class keeps its name,
  no-arg constructor and `HybridSystem`/`InitialStateProvider` links, so
  artifacts compiled by either toolchain stay loadable;
- result streams are self-describing (column names travel in the stream
  header), so a different column order is not a contract break;
- equation indices are no longer stable across toolchain versions.

The same decision governs the FDM pass: approximated variables/equations are
collected in declaration order, and the `___apx` name components and grid
enumeration follow it (the corpus's `ozone` model, two spatial variables
declared `z` then `x`, enumerates its grid in that order).

### Diagnostics positions match the old toolchain

- `row` is 1-based; `col` is the **0-based code-point column** (ANTLR's
  `charPositionInLine`), so `row:col` prefixes are directly comparable with
  the old Kotlin CLI's output. The lexer records `line`/`col` per token
  (`Span`), the parser and translator render `row:col:message`.
- Positionless (semantic) errors render `-1:-1:message` — the Kotlin
  `IsmaSemanticError` had no source position and the Kotlin CLI rendered it
  `-1:-1`; the Rust translator matches that exactly.
- The *message wording* of syntax errors diverges from ANTLR (Rust reports
  `expected …, found …` where ANTLR said `mismatched input … expecting {...}`
  etc.) — positions match, text does not. This is a documented cosmetic
  divergence: [04-cli-contract.md § Known cosmetic divergences](04-cli-contract.md#known-cosmetic-divergences-from-the-old-kotlin-cli).

### The IR is a mutable shared graph (ported as-is)

hsm-core is a graph of mutable objects reached through shared references:
equations are mutated through table lookups, expression operands point at
the *same* variable objects the tables hold, and a state's variable table is
parent-chained to the model table for override resolution. `lisma-hsm` keeps
that graph with `Rc<RefCell<HmVariable>>` / `Rc<RefCell<HmVariableTable>>`
(handles stored in tables and in expression operands are the *same*
object; mutations are visible through every handle). Consequences:

- identity comparisons must use `Rc::ptr_eq` — `HmVariable` deliberately has
  no structural equality (the same code in a state table and the model table
  denotes two distinct Java objects in the reference);
- the Java object graph can contain cycles (a PDE equation's right part holds
  an `EXPPDEOperand` pointing back at the equation); `Rc` cannot collect
  cycles, so such groups leak when the model is dropped — harmless for the
  one-shot compile process;
- the FDM converter clones right parts per grid copy instead of sharing the
  reference's shared expression object (equivalent: the reference's
  `correctRightParts` builds a fresh expression, never mutates in place).

### Two backends behind one dispatch point

`--target <jvm|native>` is the only backend-selection knob; the front end
(lex → parse → translate → FDM-if-PDE) is shared and target-agnostic. Both
backends expose the same two entry points (`generate`, `generate_source`)
and the same diagnostic shape (positionless `-1:-1`), so the CLI treats
them identically. The native backend is a sibling, not a fork: same module
map (`builder`, `index_provider`, `expression_builder`, `converters`,
`events`, `rustc`↔`javac`, `config`, `double`), same declaration-order
column layout (`DE_<i>-<code>` / `AE_<i>-<code>`).

## Relation to the legacy HSM doc

[docs/legacy/hsm-internal-representation.md](../legacy/hsm-internal-representation.md)
describes the **old Kotlin class model** (`HSM`, `HMVariable` and the
`HMEquation` subclass family, `HSMStateAutomata`, …) — the `hsm-core` module
that was deleted in 2026-12. It remains the reference for what the entities
*mean*; the Rust equivalents carry the same names:

| legacy Kotlin (hsm-core) | Rust (`lisma-hsm`) |
|---|---|
| `HSM` | `Hsm` |
| `HMVariable` + `HMEquation`/`HMDerivativeEquation`/`HMAlgebraicEquation`/`HMPartialDerivativeEquation`/`HMConst`/… subclass family | `HmVariable` + `HmVariableKind` enum (`Plain`, `Equation`, `Derivative`, `PartialDerivative`, `Algebraic`, `Constant`, `UnnamedConstant`, `Spatial`, `SampledSpatial`, `Linear`) |
| `HMVariableTable` | `HmVariableTable` (insertion-ordered) |
| expression `EXPToken` hierarchy (`EXPOperand`, `EXPOperator`, `EXPFunctionOperand`, `EXPPDEOperand`, `EXPParenthesis`) | `ExpToken` enum (`Operand`, `Operator`, `Function`, `Pde`, `Parenthesis`) |
| `HSMStateAutomata`, states/transactions/pseudo-states | `HmStateAutomata`, `HmState`, `HmTransaction`, `HmPseudoState` |
| linear system | `HmLinearSystem`, `HmLinearEquation` |
| event function groups | `HmEventFunctionGroup` |

The enum-vs-class-family change is the one structural divergence: the
subclass hierarchy became a tagged enum, but the entity set, the sharing
model and the conventions (`TIME` injection, `init` initial state,
`row:col` diagnostics) are preserved. Per-module mapping: see
[02-front-end.md § HSM IR](02-front-end.md#hsm-ir-lisma-hsm).

## The JVM side the compiler emits against

The compiler front end moved to Rust; the JVM runtime side stayed
([`lisma-compiler/`](../../lisma-compiler/), kept):

- [`lisma-compiler/runtime/`](../../lisma-compiler/runtime) —
  `LismaModelRuntime.load(classBytes)`: defines the emitted class in a fresh
  classloader (every model produces the same fully-qualified name) and
  instantiates it; exposes `initialState(startTime)`.
- [`lisma-compiler/hsm-jvm-calcmodel/`](../../lisma-compiler/hsm-jvm-calcmodel)
  — the runtime types the emitted `.class` links against: `HybridSystem`,
  `DaeSystem`, `DifferentialEquation`, `AlgebraicEquation`, `DaeSystemChangeSet`,
  `HybridSystemChangeSet`, `Guard`, `EventFunction`, `EventFunctionGroup`,
  `InitialStateProvider`.

The emitted-class contract (what `lisma-backend-jvm` generates, what the
runner consumes) is detailed in [03-backends.md](03-backends.md#lisma-backend-jvm).

## Build & run

```bash
cd rust/lisma
cargo build --release          # target/release/lisma-compiler-cli, target/release/isma-lsp
cargo test --release           # full suite (differentials skip cleanly without their references)

# compile a model (frozen contract)
cat model.lisma | ./target/release/lisma-compiler-cli --out /tmp/model.class
./target/release/lisma-compiler-cli --validate < model.lisma
./target/release/lisma-compiler-cli --check                 # JVM backend self-check
./target/release/lisma-compiler-cli --check --target native # native backend self-check
```

A JVM compile needs a JDK (`javac`) and the calcmodel classpath at compile
time; a native compile needs a Rust toolchain (`rustc`). Resolution:
[03-backends.md § Configuration](03-backends.md#configuration-javac-and-calcmodel).
