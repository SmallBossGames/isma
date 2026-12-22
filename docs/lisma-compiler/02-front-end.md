# Front end

The front end turns LISMA source text into the HSM IR:
`lisma-lexer` → `lisma-parser` → `lisma-translator`, then `lisma-fdm` for
PDE-shaped models. This doc covers each phase's contract and the quirks the
Rust code reproduces deliberately.

```mermaid
flowchart LR
    SRC["LISMA source"] --> LEX["lisma-lexer<br/>lex(src)"]
    LEX -->|"tokens + LexError"| PARSE["lisma-parser<br/>parse / parse_tokens"]
    PARSE -->|"Ast, or ParseErrors"| TRANS["lisma-translator<br/>translate(ast)"]
    TRANS -->|"Hsm, or Diagnostics"| GATE{"Hsm::is_pde?"}
    GATE -->|yes| FDM["lisma-fdm<br/>convert(hsm)"]
    GATE -->|no| OUT["Hsm (backends consume)"]
    FDM --> OUT
```

The `is_pde` gate mirrors the Kotlin `LismaCompiler`: the FDM converter runs
only for PDE-shaped models (the CLI and the `--check` probe both apply it).
Running `convert` on a non-PDE model is harmless (it degenerates to computing
constant values), but the caller decides, exactly as the Kotlin front end did.

## Lexer (`lisma-lexer`)

Hand-written maximal-munch scanner; ports the 62 lexer rules of `Lisma.g4`
(including its quirks) and reproduces the generated ANTLR `LismaLexer`
token-for-token. `TokenKind::antlr_type()` returns the exact ANTLR token type
(1..=96; type 0 is an ANTLR placeholder with no counterpart) so the
differential test can compare streams unambiguously. Crate-level detail:
[`rust/lisma/crates/lisma-lexer/README.md`](../../rust/lisma/crates/lisma-lexer/README.md).

### API

| item | contract |
|---|---|
| `lex(src) -> LexOutput` | token stream (trivia **included**, each token carries a byte `Span` + 1-based `line` / 0-based code-point `col`) plus `LexError`s; never panics on malformed input |
| `TokenKind` | 96 variants mirroring the grammar's lexer rules, `#[non_exhaustive]`; `is_trivia()` for the hidden-channel kinds |
| `Span` | `start`/`end` UTF-8 byte offsets (`end` exclusive — text slices out without copying), `line`/`col` for diagnostics and LSP positions |
| `LexError` | one per character no rule matched; carries `line`/`col`/`message` |

### Token categories

| category | kinds (ANTLR types) |
|---|---|
| declaration keywords | `def`(1) `var`(2) `apx`(3) `step`(4) |
| derivative / partial-operand operators | `D`(5) `DD`(6) `dx`(7) `dy`(8) `dz`(9) `dx2`(10) `dy2`(11) `dz2`(12) `dx3`(13) `dy3`(14) `dz3`(15) `dx4`(16) `dy4`(17) `dz4`(18) |
| hybrid keywords | `edge`(19) `on`(20) `left`(21) `right`(22) `both`(23) `ic`(24) `init`(25) `der`(26) |
| logic operators (word + symbol forms) | `\|\|`(27) `or`(28) `OR`(29) `&&`(30) `and`(31) `AND`(32) `!`(33) `not`(34) `NOT`(35) |
| settings keywords | `ls`(36) `start`(37) `end`(38) `out`(39) |
| structural keywords | `const`(40) `pde`(41) `for`(42) `state`(43) `from`(44) `if`(45) `else`(46) `macro`(47) `set`(48) |
| literals / identifiers | `DecimalLiteral`(49) `FloatingPointLiteral`(50) `Identifier`(51) |
| trivia (hidden channel) | `Whitespace`(52) `BlockComment`(53) `LineComment`(54) |
| separators | `( ) { } [ ] ; , .` (55..=63) |
| operators | quotes, comparisons, arithmetic, compound assigns (64..=96) |

### Error format

A character no rule matched becomes:

```
token recognition error at: '<c>'
```

(`lexer.rs`; the offending character is skipped and lexing continues —
exactly like ANTLR's default error recovery, so the lexer never panics on
malformed input). `lisma-parser` converts these into `ParseError`s at the
same position, so an invalid character is reported **even if the remaining
token stream parses cleanly**.

### Reproduced quirks (parity, not cleanup)

- **Keywords beat identifiers.** A word is matched to its full
  `Letter (Letter|IDDigit)*` extent, then looked up in a case-sensitive
  keyword table: `var`/`start`/`set`/… are keywords; `varx`/`Data`/`startup`/
  `Or` (mixed case) are identifiers. Cyrillic is a `Letter` (U+0400..U+04FF),
  so Russian identifiers lex.
- **Numbers.** `DecimalLiteral` is `('0' | [1-9][0-9]*)`;
  `FloatingPointLiteral` has five alternatives including `[0-9]+` and the
  hex-float form. Longest match wins, ties go to `DecimalLiteral` (defined
  first): `5`/`123`/`0` → `DecimalLiteral`; leading-zero `0123`/`08` →
  `FloatingPointLiteral`; `0x1p3` is one hex float, while `0x1F` splits into
  `DecimalLiteral("0")` + `Identifier("x1F")` (no hex exponent); `1e` splits.
- **No plain shift tokens.** Only `<<=`, `>>=`, `>>>=` exist, so `<<` lexes
  as `<` `<` and `<<<=` as `<` `<<=`.
- **Trivia.** Whitespace/comments are emitted and marked hidden; a line
  comment includes its trailing `\n`; an unterminated `/*` falls back to
  `/` `*` …
- **`QUOTE2` (U+FFFD) kept.** The grammar's `QUOTE2` literal is a corrupted
  character (the source file holds U+FFFD); the generated lexer emits a
  `QUOTE2` token (type 65) for it. Kept for token-stream equality; almost
  certainly a grammar bug, out of scope for a parity-preserving port.
- **Dead tokens kept.** `~`, `?`, `++`, `--`, `&`, `|`, `^`, every
  `*_ASSIGN` compound operator and `.` are never referenced by any parser
  rule, but the ANTLR lexer still emits them, so the differential test
  compares them. Marked `parser-dead` in the kind docs; the parser never
  matches them.

### Tests

Unit tests pin each quirk above; `tests/differential.rs` compares the token
stream against frozen ANTLR goldens (`tests/golden/*.tokens`, one token per
line: `type<TAB>line<TAB>col<TAB>escaped-text`) over the whole
`e2e-tests/models/*.lisma` corpus (36 goldens). Regenerate from the
generated `LismaLexer` if the grammar or corpus changes.

## Parser (`lisma-parser`)

Recursive descent for statements + Pratt (precedence-climbing) for
expressions. Pure: tokens in, AST / positioned errors out — no HSM or
codegen knowledge. Full rule → code checklist:
[`rust/lisma/crates/lisma-parser/README.md`](../../rust/lisma/crates/lisma-parser/README.md).

### API

| item | contract |
|---|---|
| `parse(src) -> Result<Ast, Vec<ParseError>>` | lex + parse in one step; lexer diagnostics are wired into the error list; `Ok` only when the whole source parsed with **no** errors at all |
| `parse_tokens(tokens, src) -> Result<Ast, Vec<ParseError>>` | parse an already-lexed stream (trivia skipped internally); no lexer diagnostics available (the caller already lexed) |
| `ParseError { row, col, message }` | `row` 1-based, `col` 0-based code-point column (ANTLR's `charPositionInLine`); `render()` → `row:col:message` — the exact line format the Kotlin CLI printed |

Fail-fast: the first syntax error aborts the parse; errors come back as a
`Vec<ParseError>` (lex diagnostics first, then the syntax error) so callers
always get a list.

### AST shape

`Ast { statements: Vec<Statement> }` — the top-level `lisma : statement*`
production. Every node mirrors a `Lisma.g4` parser production 1:1; the tree
is purely structural (no positions, no semantics — names/literals/operands
are kept as written; the translator resolves them). The 16 `Statement`
variants:

| variant | grammar production |
|---|---|
| `Constant`, `InitConst` | `const …;` / `def const <literal>;` |
| `InitCond` | `x(t0) = e;` initial conditions |
| `Equation` | ODE / PDE / parameterised-PDE equations (`OdeEquation`, `PdeEquation`, `PdeEquationParam`) |
| `State` | `state Name (guard) { … } from …;` |
| `PseudoState` | `if (…) { … } else { … }` |
| `SpatialVar` | `var x[a, b] …;` (plain / apx / step forms) |
| `Edge` | `edge on left … ;` boundary conditions |
| `Macros` | `macro S1 = …;` |
| `Start`, `End`, `Step`, `Out` | modelling settings (parsed; the translator does not lower them — params come from UI/runner CLI) |
| `LinearEq`, `LinearVars` | `ls … = …;` / `var ls …;` |
| `ForCycle` | `for`-cycle expansion |

Expression parsing collapses the
`or → and → equality → relational → additive → multiplicative → unary → not →
primary` chain into one `parse_expr_prec` loop with binding powers
`BP_OR=1 … BP_MULTIPLICATIVE=6` (every operator left-associative); unary
`+`/`-` and `!`/`not`/`NOT` are right-recursive so `!-x` and `-x'` nest
correctly. Overloaded keywords are resolved by context (`var` → spatial var
vs `var ls`; `step` → setting vs spatial-var tail; `D`/`dx…` → partial
operands in edge/PDE/expression positions).

### Error phrasing

```
expected <what>, found <what>        (e.g. "expected ';', found '}'",
                                      "expected expression, found 'var'")
```

The `row:col` positions match the old Kotlin CLI; the wording does not —
ANTLR reported `mismatched input … expecting {...}` / `no viable alternative
at input …` / `missing ';' at '<EOF>'`. Documented cosmetic divergence
([04-cli-contract.md](04-cli-contract.md#known-cosmetic-divergences-from-the-old-kotlin-cli)).

### Tests

- `tests/corpus.rs` — all 36 `e2e-tests/models/*.lisma` models parse without
  error (the corpus bar).
- `tests/differential.rs` — curated malformed inputs vs frozen Kotlin CLI
  verdicts: every valid input accepted, every malformed input rejected with
  the **same first-error `row:col`** (wording excluded — see above; three
  documented exclusion classes: Kotlin visitor crashes, semantic-only
  errors, and the numeric-cycle-index position gap).
- `tests/parser.rs` — per-production unit tests.

## HSM IR (`lisma-hsm`)

The backend-facing interface: a faithful port of the Kotlin `hsm-core` data
model (`ru.nstu.isma.compiler.hsm.core`, deleted 2026-12). Pure,
backend-agnostic; no Java/calcmodel/codegen references; lives only at compile
time. The legacy class model this mirrors is documented in
[docs/legacy/hsm-internal-representation.md](../legacy/hsm-internal-representation.md)
— the Rust equivalents carry the same entity names (mapping table in
[01-architecture.md](01-architecture.md#relation-to-the-legacy-hsm-doc)).

### Root object

`Hsm` (ports hsm-core `HSM`):

| member | meaning |
|---|---|
| `variables: Rc<RefCell<HmVariableTable>>` | the global model variable table; state tables are parent-chained to it; the handle is shared so mutations are visible everywhere |
| `automata: HmStateAutomata` | states, transitions (guards), pseudo states; created with the `init` state registered as the initial state |
| `linear_system: HmLinearSystem` | the `ls` system |
| `out: Vec<String>` | output column names (`HSM.out`); **deliberately unused by the backends** — result columns come from the DAE system (see [03-backends.md](03-backends.md#the-emitted-class-contract)) |
| `is_pde()` | whether the global table declares any partial-derivative equation (hsm-core `HSM.isPDE`) — the FDM gate |
| `init_time_equation(start)` | injects the integration-time ODE `TIME' = 1` (hsm-core `HSM.initTimeEquation`); `TIME` is the reserved variable code, `INIT_STATE` (`"init"`) the initial state |

### Variables

`HmVariable { code, kind }` where `HmVariableKind` is the tagged-enum port of
hsm-core's `HMVariable` subclass family:

| kind | hsm-core class | notes |
|---|---|---|
| `Plain` | `HMVariable` | bare variable |
| `Equation { right_part }` | `HMEquation` | equation without initial condition |
| `Derivative { right_part, initial }` | `HMDerivativeEquation` | ODE; initial defaults to unnamed constant `0` |
| `PartialDerivative { right_part, initial, boundaries, spatial_vars, params }` | `HMPartialDerivativeEquation` | PDE: boundary conditions, spatial variables with derivative orders, parameters |
| `Algebraic { right_part }` | `HMAlgebraicEquation` | AE |
| `Constant { right_part, value }` | `HMConst` | `value` is `None` until the constant pass calculates it |
| `UnnamedConstant { value }` | `HMUnnamedConst` | generated code `unnamed_const@<id>` |
| `Spatial { val_from, val_to }` | `HMSpatialVariable` | domain bounds |
| `SampledSpatial { val_from, val_to, apx_type, apx_val }` | `HMSampledSpatialVariable` | + approximation (step or pieces) |
| `Linear { column_index }` | `HMLinearVar` | column index in the linear system |

Boundary/PDE types live in `var::pde`: `HmBoundaryCondition`,
`ApproximateType` (`ByStep` / by-pieces), `BoundarySide`
(`Left`/`Right`/…), `BoundaryConditionType` (Dirichlet/Neumann/…).

### Expressions

`HmExpression { kind, tokens }` with `ExpressionKind::Infix` (build form,
the default) / `Poliz` (storage/computation form, reverse-Polish). One
`ExpToken` per grammar token:

| `ExpToken` | hsm-core | payload |
|---|---|---|
| `Operand(ExpOperand)` | `EXPOperand` | a variable reference (the *same* handle the table holds) |
| `Operator(ExpOperator)` | `EXPOperator` | operator by `OperatorCode`/`OperatorKind`/`ArityType` |
| `Function(ExpFunctionOperand)` | `EXPFunctionOperand` (incl. `EXPMathFunction`) | named call (`sin`, `pow`, user `der()`…) |
| `Pde(ExpPdeOperand)` | `EXPPDEOperand` | partial derivative + spatial variable(s) + `PdeOrder` |
| `Parenthesis(ParenthesisSide)` | `EXPParenthesis` | parens |

Factories (`HmExpression::zero`, `const_expr`, `add_unnamed_const`, …) and
the operator constructors mirror the hsm-core statics.

### Hybrid graph

`HmState` (name + parent-chained variable table + equation/event data),
`HmTransaction` (from → to + guard condition + setters), `HmPseudoState`
(conditional equation patching), `HmStateAutomata` (insertion-ordered
collections: states, transactions, pseudo states; the `init` state). Guards
become `HmEventFunctionGroup`s (guard × event functions with
`StepChoiceRule`s) during translation.

### Sharing model & conventions

- `Rc<RefCell<…>>` handles; identity via `Rc::ptr_eq`; no structural
  equality on `HmVariable` (see
  [01-architecture.md](01-architecture.md#the-ir-is-a-mutable-shared-graph-ported-as-is)).
- Insertion-ordered collections (`indexmap`) mirror hsm-core's
  `LinkedHashMap`/`LinkedHashSet` order and make the former `HashMap` spots
  deterministic.
- Cycles in the object graph (PDE operand → equation) leak on drop —
  harmless for the one-shot compile.
- Deliberately **not** ported: `Infix2PolizConverter`/`Poliz2InfixConverter`
  and `HSMEventFunctionGroupEvaluator` (they belong to the crates that
  consume the IR — the backends and the translator carry their ports);
  `HMCondition`/`HMAtom` (dead legacy code in hsm-core).

## Translator (`lisma-translator`)

AST → HSM lowering: a faithful port of the Kotlin `lisma-translator-hsm`
module (`ASTTreeTranslator` + the visitor package) plus the two hsm-core
services translation needs (`Infix2PolizConverter` → `expr::to_poliz`,
`ConstValueCalculator` → `const_calc`). Crate detail:
[`rust/lisma/crates/lisma-translator/README.md`](../../rust/lisma/crates/lisma-translator/README.md).

### API

| item | contract |
|---|---|
| `translate(ast) -> Result<Hsm, Vec<Diagnostic>>` | the lowering; `Err` on fatal errors or when collected semantic errors are non-empty |
| `Diagnostic { row, col, message }` | `row:col:message` rendering; semantic errors carry `row = col = -1` |
| `dump_hsm(&hsm) -> String` | canonical structural dump — the differential-test format (frozen Kotlin goldens) |

### Pass pipeline

`translate` runs the `ASTTreeTranslator.parse` sequence
(`translate.rs::Translator::run`), ten passes:

| # | pass | Kotlin reference |
|---|---|---|
| 1 | `pass_states` — parse all state declarations | `StateVisitor` |
| 2 | `aggregate_statements` — collect all variable names into the tables (global + per-state, parent-chained; `for`-cycles expanded by binding the cycle index) | `VariableTableAggregatorVisitor` |
| 3 | `init_time_equation(0.0)` + `pass_macros` — TIME injection, then macro splicing | hsm-core `initTimeEquation` + `MacroVisitor` |
| 4 | `populate_statements` — right parts, initial conditions, expressions → POLIZ | `PopulateExpressionVisitor` |
| 5 | `pass_ode_to_pde` — promote ODEs whose right part holds PDE operands to `PartialDerivative` variables | the conversion loop in `ASTTreeTranslator.parse` |
| 6 | `pass_state_info` — transitions/guards/setters | `PopulateStateInfoVisitor` |
| 7 | `pass_bounds` — boundary conditions | `BoundInfoVisitor` |
| 8 | `pass_calc_consts` — constant folding (`const_calc`, legacy quirks preserved) | `CalcConstVisitor` |
| 9 | `pass_pseudo_states` — event-driven control (pseudo states → event function groups) | `PseudoStateVisitor` |
| 10 | `pass_final_merge` — residual table merge into the model table | `VisitorUtil.parseNotInitEquations` |

Settings statements (`start`/`end`/`step`/`out`) are parsed but not lowered
(no declarations; params come from the UI/runner CLI), matching the Kotlin
behavior. Built-in constants: `pi`, `e`, `g = 9.80665` (case-insensitive,
hsm-core `InternalConstUtil`).

### Diagnostics: collected vs fatal

Two error mechanisms, mirroring the Kotlin code:

- **collected** semantic errors — translation continues; the errors are
  returned together at the end (`Err` when the list is non-empty). The list
  mirrors hsm-core's `IsmaErrorList` (a `LinkedList`): most sites use
  `push` (`addFirst`, LIFO at the front), `ConstValueCalculator` uses `add`
  (append) — both preserved so diagnostic *ordering* matches the Kotlin
  compiler.
- **fatal** errors — the Kotlin visitors threw uncaught `RuntimeException`s
  (e.g. a PDE referencing an undeclared spatial variable) that aborted the
  whole compilation with a stack trace and exit code 1. The port surfaces
  those as an immediate `Err` with a single `-1:-1` diagnostic carrying the
  exception message. (The Kotlin stack trace on stderr is not part of the
  stdout contract; `ConstValueCalculator`'s `printStackTrace()` is likewise
  not reproduced — its semantic error and `0.0` fallback value are.)

Semantic diagnostics carry `row = col = -1` because every semantic error in
the Kotlin compiler was an `IsmaSemanticError` without a source position, and
the Kotlin CLI rendered those `-1:-1` (verified against the live CLI). The
parser owns positioned (syntax) diagnostics; no per-node AST spans are
needed.

### Tests

- `tests/differential.rs` — all 36 corpus models translated and compared,
  line-by-line, against frozen Kotlin goldens (`tests/golden/*.dump`; the
  Kotlin-side dumper lives in `tools/` — `LismaHsmDump.java` +
  `HsmDumper.java`, the exact mirror of `src/dump.rs`; regen steps in the
  test header).
- `tests/synthetic.rs` — 7 hand-written models covering features the corpus
  does not exercise (nested macros, for-cycles in state bodies, batch `ic`,
  `def const` defaults, `der()` derivatives, linear system, all PDE forms,
  edges on all sides, pseudo-state `else`, settings), against
  `tests/golden-synthetic/*.dump`.
- `tests/translate.rs` — 40 per-statement-kind shape tests pinning the IR
  directly.

## FDM (`lisma-fdm`)

Finite-difference PDE → ODE conversion over the IR: a faithful port of the
Kotlin `hsm-fdm` module (`FDMConverter`, `FDMIndexIterator`,
`FDMIndexedApxVar`, `FDMStatic`) plus hsm-core's
`PDEInitialValueCalculator`. Crate detail:
[`rust/lisma/crates/lisma-fdm/README.md`](../../rust/lisma/crates/lisma-fdm/README.md).

### What it does

`convert(hsm) -> Result<Hsm, Diagnostic>` rewrites the model's global
variable table **in place**:

1. every partial-derivative equation is replicated over the spatial grid as
   ODE/algebraic equations with finite-difference stencils;
2. sampled spatial variables become per-grid-point constant variables named
   `<code>___apx_<i>…` (`APX_PREFIX` = `___apx`);
3. boundary conditions are substituted at the grid edges;
4. the initial conditions of the new ODEs are evaluated to numbers
   (`initial_value`, compile-time constant/initial evaluation).

Everything downstream (both backends) then sees a plain ODE/algebraic
system. The crate is IR-only — its only dependency is `lisma-hsm`; no
parser/translator/backend references. Phase order (identical to the
reference): heal → prepare → generate object (per grid point) → correct
right parts → initial-condition phase (empty in the reference) → bounds phase
(empty in the reference) → finish (remove source PDEs/spatial variables,
evaluate new initial values).

### Parity notes (vs the Kotlin `FDMConverter`)

- **Error policy.** Kotlin's `convert()` wrapped every phase in a
  `try/catch` that printed the stack trace and returned the (possibly
  half-converted) model. The port surfaces failures as `Diagnostic`
  instead — it aborts on the first malformed input (missing boundary,
  uncalculable constant, …). All reference messages are kept verbatim,
  including their typos (`Calculator don't undastand …`, `Cant find mapped
  variable`, `Incorrect count of boundaries for LEFT side(s) of T: 0`).
  One documented improvement: the reference's `avoidLoopCheck` was a dead
  check (Java recursed until the stack died on a self-referencing
  constant); the port detects the cycle and returns `Const contain loop!`.
- **Iteration order.** hsm-core's `HMVariableTable` was a `HashMap`, so its
  `keySet()` order was hash-based. The IR table is insertion-ordered and the
  converter consumes it directly: approximated variables/equations are
  collected in declaration order, and the `___apx` name components and grid
  enumeration follow it. Byte-parity with the old toolchain's hash order was
  dropped by decision (see
  [01-architecture.md](01-architecture.md#byte-parity-dropped-by-decision-2026-12-declaration-order-wins)).
- **Shared right parts.** Java shared the original right-part expression
  object between the source equation and all its grid copies; the port
  clones per copy (equivalent — `correctRightParts` never mutates the old
  expression in place).
- **Reference quirks preserved on purpose:** the postfix token order the
  stencils are built in, the `Math.pow(step, 2.0)` stencil denominator, the
  degree-based `sin`/`cos` in `initial_value`, and the unary-plus switch
  fall-through in `initial_value` (a reference bug, ported as-is).
- The optional `pde` keyword of `pde_equation` never reaches the IR (the
  translator produces the same `PartialDerivative` entry with or without
  it), so the converter is keyword-agnostic by construction.
- `fdm/FDMContext` is deliberately **not** ported: legacy scaffolding with
  no consumers.

### Tests

`tests/differential.rs` — golden conversion dumps (`tests/golden/*.in.txt` /
`*.out.txt`, canonical `lisma_fdm::dump` format) for five hand-built
fixtures (mirroring the reference driver's `Fixtures.java`: advection,
coupled, heat with Dirichlet/Neumann edges, two-spatial-variable) plus the
corpus `ozone` model run through the real front-end chain. The goldens
originally froze the Kotlin reference converter's output; the reference
modules were deleted in the cutover, so they are now regression pins.
`LISMA_UPDATE_GOLDEN=1` regenerates.
