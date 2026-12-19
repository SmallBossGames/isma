# lisma-translator

LISMA AST → HSM lowering (Task 05 of the Rust rewrite). Consumes the
`lisma-parser` AST and produces a complete `lisma-hsm` model: variable
tables (global + per-state + pseudo-state), the state automaton with
transitions/guards/event-function groups, ODE / algebraic / PDE equations,
initial conditions (incl. the `TIME` injection), the linear system,
`for`-cycle expansion, and the semantic diagnostics the Kotlin compiler
emits.

Dependencies: `lisma-parser` + `lisma-hsm` only (acceptance criterion).

## Public API

```rust
pub fn translate(ast: lisma_parser::Ast) -> Result<lisma_hsm::Hsm, Vec<Diagnostic>>;
pub struct Diagnostic { pub row: i32, pub col: i32, pub message: String }
impl Diagnostic { pub fn render(&self) -> String; } // "row:col:message"
pub fn dump_hsm(&hsm: &lisma_hsm::Hsm) -> String;   // canonical structural dump
```

`translate` returns `Err(diagnostics)` when the translation produces
**fatal** errors (uncaught exceptions on the Kotlin side — see below) or
when the model cannot be lowered; semantic errors that Kotlin *collects*
are NOT errors — they are reported through the same `Diagnostic` channel
only insofar as the Kotlin CLI does (see [Diagnostics](#diagnostics)).
`dump_hsm` is the differential-test format (frozen Kotlin goldens in
`tests/golden/` and `tests/golden-synthetic/`); it is intentionally
stable and is reused by the Task 07/10 parity work.

## Module map

| Module | Kotlin reference | Responsibility |
|---|---|---|
| `lib.rs` | — | Public API, `Diagnostic`, module docs |
| `translate.rs` | `ASTTreeTranslator` + the visitor package | The multi-pass lowering: declaration/aggregation pass (`VariableTableAggregatorVisitor`), populate pass (`PopulateExpressionVisitor` / `PopulateStateInfoVisitor`), constant pass (`CalcConstVisitor`), state/pseudo-state construction (`PseudoStateVisitor`, `StateVisitor`), bound info (`BoundInfoVisitor`), macro splicing (`MacroVisitor`), for-cycle expansion, linear system, ODE→PDE conversion |
| `expr.rs` | `ExpressionVisitor` + `VisitorUtil` | AST expression → POLIZ `HmExpression`: infix→postfix, unary ops, function calls, `EXPMathFunction` (user functions), PDE operands, parentheses |
| `const_calc.rs` | `ConstValueCalculator` (hsm-core) | Constant folding with the legacy edge cases (documented in `docs/legacy/user-manual.md`): unary-plus→negation, `NULL`, loops, non-constant operands |
| `context.rs` | parser context + `InternalConstUtil` | Cycle-index bindings (`idx_value`), operator table, built-in constants (`PI`, `E`, `G = 9.80665`), spatial-bound resolution |
| `dump.rs` | `HSM2TextDumpTranslator`-style canonical dump (redefined) | Structural dump used by the differential tests; exact mirror in `tools/HsmDumper.java` |

`tools/LismaHsmDump.java` + `tools/HsmDumper.java` are the Kotlin-side
dumper used to freeze the goldens (regen steps in `tests/differential.rs`
header).

## Tests

- `tests/differential.rs` — all 36 `e2e-tests/models/*.lisma` translated
  and compared, line-by-line, against frozen Kotlin goldens
  (`tests/golden/*.dump`).
- `tests/synthetic.rs` — 7 hand-written models (`tests/synthetic/`)
  covering features the corpus does not exercise (macros incl. nested and
  cycle-indexed, for-cycles incl. points/offsets/re-declaration/cycles in
  state bodies/pseudo-states with setters in cycles, batch `ic`,
  `def const` defaults, `der()`/quote derivatives, linear system, all PDE
  forms, spatial vars plain/apx/step, Dirichlet/Neumann edges on all
  sides, ODE→PDE conversion, state guards and `from` lists, pseudo-state
  `else`, settings), against `tests/golden-synthetic/*.dump`.
- `tests/translate.rs` — 40 per-statement-kind shape tests pinning the IR
  directly (equations, constants, initial conditions, derivative forms,
  states/guards/pseudo-states/setters, spatial vars, boundaries, PDE
  forms, macros, for-cycles, linear system, settings) and the exact
  `-1:-1` diagnostic messages.

## Diagnostics

Verified against the live Kotlin compiler CLI (`lisma-compiler/cli`):

- **Syntax errors** come from `lisma-parser` with real positions
  (`row:col:message`, 1-based row, 0-based col). The translator does not
  re-report them.
- **Semantic errors** (unknown variable, missing cycle index, unknown
  operator, `init_cond` without a matching ODE, edge on unknown PDE,
  constant-calculation failures) carry **`-1:-1`** on the Kotlin side —
  `IsmaError` has no position for them. The translator reproduces the
  exact messages, including the Russian constant-calculation texts and the
  `condtions` typo in
  `error while computing boundary condtions. …`.
- **Ordering**: diagnostics are collected with `addFirst` semantics
  (reverse insertion), and the pass order is: populate pass, then calc
  pass — so for `y(t0) = 1;` the `computing boundary condtions` message
  precedes the `initilizing initial conditions` one (matches the CLI).
- **Fatal errors** — on the Kotlin side these are *uncaught exceptions*
  (stderr stack trace, exit 1, **empty stdout**): `NullPointerException`
  (e.g. `pde 2 * D(u,x) + D(u,y) = 1;` — a parameterised term followed by
  a bare one), `IndexOutOfBoundsException` (linear columns filled out of
  order), `NumberFormatException` (unparseable spatial bound). The Rust
  translator returns `Err(vec![Diagnostic::semantic(msg)])` with the
  exception class name (or `Index {i} out of bounds for length {n}`) as
  the message, so the stdout contract (empty) is preserved.

## Parity notes (preserved Kotlin quirks)

- Variable identity is `Rc::ptr_eq` (hsm-core used Java reference
  equality); collections are insertion-ordered (`IndexMap`/`IndexSet`).
- `TIME' = 1` injection via `Hsm::init_time_equation`: absent TIME gets
  right part `1` + initial `0`; a declared TIME keeps its right part and
  only gets its initial condition reset.
- Table `add` keeps the **first** declaration, but the populate pass sets
  the right part per statement — a re-declared derivative (`z' = 1; z''
  = 2;`) ends with the **last** right part.
- `state` requires a body and a trailing `;`; `from` is optional.
- `on` is a reserved keyword (state names must avoid it).
- `for` bodies exclude nested `for` cycles and `for`-in-`if`; `if`-in-
  `for` and `set` inside a pseudo-state inside a `for` are valid. A
  `set` directly in a `for` body is invalid (no setter in
  `for_cycle_body`).
- Cycle index syntax is `Identifier ((+|-) literal)?` — a single optional
  offset; `x[i+1-1]` and `nested[i, j]` are syntax errors.
- Linear equations fill columns **in order** (`ArrayList.add(index, …)`
  semantics); a gap is fatal.
- PDE operands register only their **first** spatial variable
  (`getFirstSpatialVariable`) — `DD(u, x, y)` registers `x` alone.
- State-body setters key the **raw** `var_ident` text; pseudo-state
  setters key the **resolved** name (`x[i]` → `x1` inside a cycle).
- The else pseudo-state condition is the if condition plus a trailing
  `!` token.
- Macro bodies are spliced parenthesized at use; POLIZ drops the
  parentheses.
- Built-in constants (`PI`, `E`, `G`) shadow user `const`s of the same
  name in expressions (e.g. ozone's `const pi = 3.1416;` is ignored in
  favor of `Math.PI`).
- `start` / `end` / `step` / `out` statements are parsed but **not
  consumed** by the translator (the Kotlin translator ignores them too —
  the golden for a model with all four shows an empty out list). The
  output column list is produced downstream (CLI/backend), not here.
- `HmLinearSystem::add_var` resets the equations list; transactions are
  deduplicated by `(source, target)` keeping the first.

## Known divergences

- **Fatal-error message text** differs from the JVM's: the Rust side
  emits the bare exception class name (`NullPointerException`) instead of
  the JDK's helpful-NPE field path, and `Index {i} out of bounds for
  length {n}` instead of the JVM's `Index: {i}, Size: {n}`. These are
  stderr-only diagnostics — the stdout parity contract (empty stdout +
  non-zero exit on fatal errors) is preserved.
- No structural divergences: 43 models (36 corpus + 7 synthetic) match
  the Kotlin translator's HSM line-for-line in the canonical dump.

## Notes for the backend (Task 07) / parity cutover (Task 10)

- Consume `Hsm` via its accessors; the dump format (`dump_hsm`) is frozen
  for differential purposes — do not change it without regenerating
  goldens on both sides (steps in `tests/differential.rs`).
- `Hsm::out()` is empty by design (see above); if the backend needs the
  out column list, it must come from the AST or a later task.
- Semantic diagnostics are collected, not fatal — the CLI layer decides
  how to render/print them (Kotlin prints them to stdout and continues;
  fatal errors print nothing to stdout).