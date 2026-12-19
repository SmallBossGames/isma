# lisma-parser

Recursive-descent + Pratt parser for LISMA. It turns a token stream (from
[`lisma-lexer`](../lisma-lexer)) into a typed [`Ast`] covering every statement
kind, or a list of [`ParseError`]s with 1-based `row` / 0-based `col` positions
that match the Kotlin compiler's `row:col:message` output.

The parser is **pure**: tokens in, AST / errors out. It has no HSM, codegen, or
semantic-analysis knowledge — those live in later crates (Task 05+).

## Public API

```rust
use lisma_parser::parse;

// Lex + parse in one step; lexer diagnostics are wired into the error list.
let ast = parse("x = 1;")?;            // Result<Ast, Vec<ParseError>>

// Or parse an already-lexed token stream (no lexer diagnostics available).
let ast = lisma_parser::parse_tokens(&tokens, src)?;
```

* `parse(src) -> Result<Ast, Vec<ParseError>>` — the primary entry point.
* `parse_tokens(tokens, src) -> Result<Ast, Vec<ParseError>>` — for callers that
  already lexed (e.g. the LSP). Trivia is skipped internally.
* `ParseError { row, col, message }` — `row` is 1-based, `col` is the 0-based
  code-point column (ANTLR's `charPositionInLine`), so `ParseError::render()`
  produces the exact `row:col:message` string the Kotlin CLI prints.
* Lexer diagnostics (`LexError`) are converted to `ParseError`s. A source with
  an invalid character is reported as an error **even if the remaining token
  stream parses cleanly** — the input was not clean.

## Design

* **Pratt (precedence-climbing) expression parser.** The whole
  `or → and → equality → relational → additive → multiplicative → unary → not →
  primary` chain collapses into one `parse_expr_prec` loop with binding powers
  `BP_OR=1 … BP_MULTIPLICATIVE=6`; every operator is left-associative
  (`rhs = parse_expr_prec(lbp + 1)`). Unary `+`/`-` and `!`/`not`/`NOT` are
  handled in `parse_unary` (right-recursive, so `!-x` and `-x'` nest correctly).
* **Recursive descent for statements.** `parse_statement` dispatches on the
  leading token; overloaded keywords are resolved by context (see below).
* **Context dispatch for overloaded keywords.**
  * `var` → `spatial_var` vs `linear_vars` (`var ls …`), decided in
    `parse_var_statement` by a following `ls`.
  * `step` → the `step = …;` modelling setting at top level, vs the `step` tail
    of a `spatial_var` (`… step 0.5;`), decided in `parse_spatial_var_tail`.
  * `D` / `DD` / `dx…dz4` → partial-operand operators in `edge_eq`,
    `pde_equation`, and expression `primary`; the optional `pde` keyword and the
    `pde_param` coefficient are handled in `parse_pde_equation`.
  * A leading variable that is an `equation` (ODE) vs an `init_cond`
    (`x(0) = …`) is decided in `parse_equation_or_init` by lookahead.
* **Body restrictions.** The three statement-body grammars allow different
  element sets, validated at parse time by `body_item_starts` / `BodyKind`:
  * `state_body`: `equation | setter | for_cycle`
  * `pseudo_state_body`: `equation | setter`
  * `for_cycle_body`: `equation | init_cond | constant | pseudo_state | macros`

  A disallowed element is reported **at its own position** (the body loop stops
  and the closing brace is expected), matching ANTLR's star-loop behaviour.
* **Asymmetric terminators.** `state … from … ;` requires a trailing `;` (after
  the optional `from` clause); `pseudo_state` (`if … { … } else …`) does **not**.
* **Cycle indices & derivatives.** `primary_id` / `var_ident` carry an optional
  `cycle_index` (`x[i]`, `x[i+1]`, `x[i]tail`). Derivatives are `x'`, `x''`
  (a run of quotes) and `der(x, n)`; see `parse_variable` / `DerivativeIdent`.
* **Lenient top level.** The grammar's `lisma : (statement)*` has **no EOF
  token**, so — exactly like the ANTLR-generated parser — `parse_lisma` consumes
  statements while the next token *can* begin one and then stops. A token that
  cannot start a statement (a stray `;`, a top-level `set`) ends the list
  without an error. This reproduces the Kotlin parser's acceptance behaviour.

## Rule checklist

Every parser production of `Lisma.g4` (the authoritative grammar) maps to a
parser function and an AST type. Single-token wrapper rules collapse into the
function that consumes them (noted *collapsed*); lexer-only rules are listed for
completeness.

### Top level

| Grammar rule | Parser fn | AST |
|---|---|---|
| `lisma` | `Parser::parse_lisma` | `Ast` |
| `statement` | `Parser::parse_statement` (dispatch) | `Statement` |

### 1.1 Constant

| Grammar rule | Parser fn | AST |
|---|---|---|
| `constant` | `parse_constant` | `Statement::Constant(Constant)` |
| `constant_body` | `parse_constant_body` | `ConstantBody` |
| `init_const` | `parse_init_const` | `Statement::InitConst(InitConst)` |
| `CONST_KEYWORD` | *collapsed* → `TokenKind::Const` | — |

### 1.2 Partial (spatial variables, edges)

| Grammar rule | Parser fn | AST |
|---|---|---|
| `spatial_var` | `parse_var_statement` | `Statement::SpatialVar(SpatialVar)` |
| `spatial_var_bound` | `parse_spatial_var_bound` | `SpatialVarBound` |
| `spatial_var_tail` | `parse_spatial_var_tail` | `Option<SpatialVarTail>` |
| `spatial_var_tail_APX` | *collapsed* → `TokenKind::Apx` in `parse_spatial_var_tail` | `SpatialVarTail::Apx` |
| `spatial_var_tail_STEP` | *collapsed* → `TokenKind::Step` in `parse_spatial_var_tail` | `SpatialVarTail::Step` |
| `partial_operand` | `parse_partial_operand` (dispatch) | `PartialOperand` |
| `partial_operand_common` | `parse_partial_operand` (`D` branch) | `PartialOperand::D` |
| `partial_operand_mixed` | `parse_partial_operand` (`DD` branch) | `PartialOperand::Dd` |
| `partial_operand_spatial_common` | `parse_partial_operand` (`dx`/`dy`/`dz`) | `PartialOperand::SpatialCommon` |
| `partial_operand_spatial_N` | `parse_partial_operand` (`dx2`…`dz4`) | `PartialOperand::SpatialN` |
| `partial_operand_func_spatial` | `spatial_func_n` helper | `SpatialFuncN` |
| `partial_operand_D` | *collapsed* → `TokenKind::D` | — |
| `partial_operand_mixed_D` | *collapsed* → `TokenKind::Dd` | — |
| `partial_operand_func_spatial_common` | `spatial_common_func` helper | `SpatialFunc` |
| `partial_operand_func_spatial_2` | *collapsed* → `TokenKind::Dx2`… via `spatial_func_n` | `SpatialFuncN` |
| `partial_operand_func_spatial_3` | *collapsed* → `TokenKind::Dx3`… via `spatial_func_n` | `SpatialFuncN` |
| `partial_operand_func_spatial_4` | *collapsed* → `TokenKind::Dx4`… via `spatial_func_n` | `SpatialFuncN` |
| `partial_operand_unknown_code` | *collapsed* → `expect_ident` | `String` |
| `partial_operand_spatial_var_code` | *collapsed* → `expect_ident` | `String` |
| `edge` | `parse_edge` | `Statement::Edge(Edge)` |
| `edge_eq` | *collapsed* into `parse_edge` | `Edge` / `EdgeLhs` |
| `edge_side` | *collapsed* into `parse_edge` | `EdgeSide` |

### 1.3 Initial condition

| Grammar rule | Parser fn | AST |
|---|---|---|
| `init_cond` | `parse_equation_or_init` / `parse_init_cond_batch` | `Statement::InitCond(InitCond)` |
| `init_cond_body` | *collapsed* into `parse_init_cond_batch` | `InitCondBody` |

### 1.4 Equations (ODE / PDE) and for-cycles

| Grammar rule | Parser fn | AST |
|---|---|---|
| `equation` | `parse_equation_or_init` (dispatch) | `Equation` |
| `ode_equation` | `parse_equation` | `Equation::Ode(OdeEquation)` |
| `pde_equation` | `parse_pde_equation` | `Equation::Pde(PdeEquation)` |
| `pde_equation_param` | `parse_pde_equation` (param branch) | `Equation::PdeParam(PdeEquationParam)` |
| `PDE` | *collapsed* → `TokenKind::Pde` | `PdeEquation::pde` |
| `partial_operand_with_param` | *collapsed* into `parse_pde_equation` | `PartialOperandWithParam` |
| `pde_param` | `parse_pde_param` | `PdeParam` |
| `pde_param_atom` | *collapsed* into `parse_pde_param` | `PdeParamAtom` |
| `for_cycle` | `parse_for_cycle` | `Statement::ForCycle(ForCycle)` |
| `FOR_KEYWORD` | *collapsed* → `TokenKind::For` | — |
| `for_cycle_interval` | `parse_for_cycle_interval` | `ForCycleInterval` |
| `for_cycle_body` | `parse_for_cycle_body` | `Vec<ForCycleBodyItem>` |

### 1.5 State and pseudo-state

| Grammar rule | Parser fn | AST |
|---|---|---|
| `state` | `parse_state` | `Statement::State(State)` |
| `STATE_KEYWORD` | *collapsed* → `TokenKind::State` | — |
| `state_body` | `parse_state_body` | `Vec<StateBodyItem>` |
| `state_from` | `parse_state_from` | `Option<StateFrom>` |
| `FROM_KEYWORD` | *collapsed* → `TokenKind::From` | — |
| `state_name` | `parse_state_name` | `StateName` |
| `pseudo_state` | `parse_pseudo_state` | `Statement::PseudoState(PseudoState)` |
| `IF_KEYWORD` | *collapsed* → `TokenKind::If` | — |
| `pseudo_state_body` | `parse_pseudo_state_body` | `Vec<PseudoStateElem>` |
| `pseudo_state_elem` | *collapsed* into `parse_pseudo_state_body` | `PseudoStateElem` |
| `pseudo_state_else` | *collapsed* into `parse_pseudo_state` | `PseudoState` (else field) |
| `ELSE_KEYWORD` | *collapsed* → `TokenKind::Else` | — |

### 1.6 Function and math mapping

| Grammar rule | Parser fn | AST |
|---|---|---|
| `func_and_math_mapping` | *collapsed* into `parse_primary` | `Expr::FuncCall` |
| `arg_list` | *collapsed* into `parse_primary` | `Expr::FuncCall::args` |

### 1.7 Derivative identifiers

| Grammar rule | Parser fn | AST |
|---|---|---|
| `derivative_ident` | `parse_variable` | `DerivativeIdent` |
| `derivative_quote_operant` | *collapsed* into `parse_variable` (quote run) | `DerivativeIdent::Quoted::quotes` |

### 1.8 Variable

| Grammar rule | Parser fn | AST |
|---|---|---|
| `variable` | `parse_variable` | `Variable` |
| `var_ident` | `parse_var_ident` | `VarIdent` |
| `cycle_index` | `try_cycle_index` / `parse_cycle_index` | `Option<CycleIndex>` |
| `cycle_index_idx` | `parse_cycle_index_idx` | `CycleIndexIdx` |
| `cycle_index_posfix` | `parse_cycle_index_postfix` | `CycleIndexPostfix` |

### 1.9 Expression

The whole precedence chain is one Pratt loop (`parse_expr_prec`); each level
below is the binding-power tier it corresponds to.

| Grammar rule | Parser fn | AST |
|---|---|---|
| `parExpression` | *collapsed* into `parse_primary` | `Expr::Paren` |
| `parExpressionLeftPar` / `parExpressionRightPar` | *collapsed* → `TokenKind::LParen` / `RParen` | — |
| `expression` | `parse_expression` | `Expr` |
| `conditionalExpression` | *collapsed* (alias of `expression`) | `Expr` |
| `conditionalOrExpression` | `parse_expr_prec(BP_OR)` | `BinaryOp::Or` |
| `conditionalAndExpression` | `parse_expr_prec(BP_AND)` | `BinaryOp::And` |
| `equalityExpression` | `parse_expr_prec(BP_EQUALITY)` | `BinaryOp::Equal` / `NotEqual` |
| `equalityExpressionOperator` | *collapsed* → `TokenKind::Equal` / `NotEqual` | `BinaryOp` |
| `relationalExpression` | `parse_expr_prec(BP_RELATIONAL)` | `BinaryOp::Less…GreaterEqual` |
| `relationalOp` | *collapsed* → `TokenKind::Le` / `Ge` / `Lt` / `Gt` | `BinaryOp` |
| `additiveExpression` | `parse_expr_prec(BP_ADDITIVE)` | `BinaryOp::Add` / `Sub` |
| `additiveExpressionOperator` | *collapsed* → `TokenKind::Add` / `Sub` | `BinaryOp` |
| `multiplicativeExpression` | `parse_expr_prec(BP_MULTIPLICATIVE)` | `BinaryOp::Mul` / `Div` / `Mod` |
| `multiplicativeExpressionOperator` | *collapsed* → `TokenKind::Mul` / `Div` / `Mod` | `BinaryOp` |
| `unaryExpression` | `parse_unary` | `Expr::Unary` |
| `unaryExpressionOperator` | *collapsed* → `TokenKind::Add` / `Sub` | `UnaryOp` |
| `unaryExpressionNotPlusMinus` | `parse_unary` / `parse_primary` | `Expr::Not` |
| `primary` | `parse_primary` | `Expr` |
| `primary_id` | `parse_primary_id` | `PrimaryId` / `Expr::Ident` |
| `literal` | `parse_literal` | `Literal` |
| `or_operator` | *collapsed* → `TokenKind::OrSymbol` / `Or` / `OrUpper` | `BinaryOp::Or` |
| `and_operator` | *collapsed* → `TokenKind::AndSymbol` / `And` / `AndUpper` | `BinaryOp::And` |
| `not_operator` | *collapsed* → `TokenKind::NotSymbol` / `Not` / `NotUpper` | `Expr::Not` |

### 1.10 Macros, 1.11 setter

| Grammar rule | Parser fn | AST |
|---|---|---|
| `macros` | `parse_macros` | `Statement::Macros(Macros)` |
| `macro_item` | *collapsed* into `parse_macros` | `MacroItem` |
| `MACRO_KEYWORD` | *collapsed* → `TokenKind::Macro` | — |
| `setter` | `parse_setter` | `Setter` / `StateBodyItem::Setter` |
| `SET_KEYWORD` | *collapsed* → `TokenKind::Set` | — |

### 1.12 Linear system

| Grammar rule | Parser fn | AST |
|---|---|---|
| `linear_vars` | `parse_var_statement` / `parse_linear_vars_body` | `Statement::LinearVars(LinearVars)` |
| `linear_eq` | `parse_linear_eq` | `Statement::LinearEq(LinearEq)` |
| `linear_eq_b` | *collapsed* into `parse_linear_eq` | `LinearEq::rhs` |
| `linear_eq_A` | *collapsed* into `parse_linear_eq` | `LinearEqA` |
| `linear_eq_A_elem` | *collapsed* into `parse_linear_eq` | `LinearEqAElem` |
| `linear_eq_A_elem_expr` | `parse_expr_prec(BP_MULTIPLICATIVE)` | coefficient `Expr` |

### Modelling settings

| Grammar rule | Parser fn | AST |
|---|---|---|
| `start` | `parse_start` | `Statement::Start(Start)` |
| `end` | `parse_end` | `Statement::End(End)` |
| `step` | `parse_step` | `Statement::Step(Step)` |
| `out` | `parse_out` | `Statement::Out(Out)` |

## Parity & tests

`cargo test -p lisma-parser` runs three suites:

* **`tests/parser.rs`** — unit tests: one happy path per statement kind, the
  expression-precedence table (unary, `!`/`not`, comparisons, logical words
  `or`/`OR`/`&&`/`||`), derivative + cycle-index forms, the three body-restriction
  violations (rejected **with position**), the asymmetric `state` / `pseudo_state`
  terminators, error `row:col`, and lexer-diagnostic wiring.
* **`tests/corpus.rs`** — every model in `e2e-tests/models/*.lisma` (36) parses
  without error. The Kotlin compiler validates the same corpus with exit 0.
* **`tests/differential.rs`** — a curated set of malformed inputs whose first
  error `row:col` (and accept/reject verdict) is asserted to match the Kotlin
  `lisma-compiler-cli --validate` output. The expected verdicts are frozen Kotlin
  CLI output; see the test's *Provenance* / *Excluded inputs* notes for what is
  deliberately left out (Kotlin visitor crashes, semantic-only errors) and why.

### Known divergence

A numeric cycle index in equation position (`x[30] = 1;`) is reported by ANTLR
at `1:2` (it commits to the cycle index, then fails on the non-identifier index)
but by this parser at `1:1`. Matching it would require ANTLR's goal-directed
prediction — the same `[30, 50]` is a *bound* list inside `spatial_var`, where
the bracket must not commit. The parser resolves all common `[` Identifier …
cases identically to ANTLR; valid inputs are unaffected.