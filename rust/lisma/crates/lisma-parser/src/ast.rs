//! The LISMA abstract syntax tree.
//!
//! Every node mirrors a `Lisma.g4` parser production 1:1 (see the crate README
//! for the full rule → type checklist). The tree is purely structural: it
//! carries no positions (diagnostics live in [`crate::ParseError`]) and no
//! semantic knowledge (names, literals and operands are kept as written; the
//! HSM translator in a later task resolves them).

/// A parsed LISMA model: the top-level `lisma : statement*` production.
#[derive(Debug, Clone, PartialEq)]
pub struct Ast {
    /// Top-level statements, in source order.
    pub statements: Vec<Statement>,
}

/// `statement : constant | init_const | init_cond | equation | state |
/// pseudo_state | spatial_var | edge | macros | start | end | step | out |
/// linear_eq | linear_vars | for_cycle`
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    /// `constant`
    Constant(Constant),
    /// `init_const` (`def const <literal>;`)
    InitConst(InitConst),
    /// `init_cond`
    InitCond(InitCond),
    /// `equation` (ODE / PDE / parameterised PDE)
    Equation(Equation),
    /// `state`
    State(State),
    /// `pseudo_state` (`if (...) { ... } else { ... }`)
    PseudoState(PseudoState),
    /// `spatial_var` (`var x[a, b] ...;`)
    SpatialVar(SpatialVar),
    /// `edge`
    Edge(Edge),
    /// `macros`
    Macros(Macros),
    /// `start`
    Start(Start),
    /// `end`
    End(End),
    /// `step`
    Step(Step),
    /// `out`
    Out(Out),
    /// `linear_eq` (`ls ... = ...;`)
    LinearEq(LinearEq),
    /// `linear_vars` (`var ls ...;`)
    LinearVars(LinearVars),
    /// `for_cycle`
    ForCycle(ForCycle),
}

// ---------------------------------------------------------------------------
// 1.1 Constant
// ---------------------------------------------------------------------------

/// `constant : CONST_KEYWORD constant_body (COMMA constant_body)* SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct Constant {
    /// The comma-separated bodies.
    pub bodies: Vec<ConstantBody>,
}

/// `constant_body : (var_ident ASSIGN)+ expression | var_ident`
#[derive(Debug, Clone, PartialEq)]
pub enum ConstantBody {
    /// `(var_ident ASSIGN)+ expression` — one or more `name =` chains followed
    /// by a single value expression (`const a = b = 5;`).
    Assigned {
        /// The left-hand names of the assignment chain.
        targets: Vec<VarIdent>,
        /// The shared right-hand value.
        value: Expr,
    },
    /// `var_ident` — a bare name with no value.
    Bare(VarIdent),
}

/// `init_const : 'def' CONST_KEYWORD literal SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct InitConst {
    /// The literal value.
    pub value: Literal,
}

// ---------------------------------------------------------------------------
// 1.2 Partial / spatial
// ---------------------------------------------------------------------------

/// `spatial_var : 'var' var_ident LBRACK bound COMMA bound RBRACK (tail)? SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct SpatialVar {
    /// The variable name (with optional cycle index).
    pub name: VarIdent,
    /// Lower bound.
    pub lower: SpatialVarBound,
    /// Upper bound.
    pub upper: SpatialVarBound,
    /// Optional `apx <n>` / `step <n>` tail.
    pub tail: Option<SpatialVarTail>,
}

/// `spatial_var_bound : (SUB)? literal | Identifier`
#[derive(Debug, Clone, PartialEq)]
pub enum SpatialVarBound {
    /// A literal, optionally negated by a leading `-`.
    Number {
        /// `true` when a `SUB` token preceded the literal.
        negated: bool,
        /// The literal value.
        value: Literal,
    },
    /// A bare identifier (e.g. a constant name).
    Ident(String),
}

/// `spatial_var_tail : spatial_var_tail_APX DecimalLiteral | spatial_var_tail_STEP literal`
#[derive(Debug, Clone, PartialEq)]
pub enum SpatialVarTail {
    /// `apx <DecimalLiteral>` — approximation node count.
    Apx(Literal),
    /// `step <literal>` — sampling step.
    Step(Literal),
}

/// `partial_operand : common | mixed | spatial_common | spatial_N`
#[derive(Debug, Clone, PartialEq)]
pub enum PartialOperand {
    /// `D(u, x [, n])` — first partial derivative in `x`.
    D {
        /// The unknown code (`partial_operand_unknown_code`).
        unknown: String,
        /// The spatial variable code (`partial_operand_spatial_var_code`).
        spatial: String,
        /// Optional derivative order (a `DecimalLiteral`).
        order: Option<Literal>,
    },
    /// `DD(u, x, y [, n])` — mixed second partial derivative.
    Dd {
        /// The unknown code.
        unknown: String,
        /// First spatial variable code.
        spatial_x: String,
        /// Second spatial variable code.
        spatial_y: String,
        /// Optional derivative order (a `DecimalLiteral`).
        order: Option<Literal>,
    },
    /// `dx(u [, n])` / `dy(u [, n])` / `dz(u [, n])` — shorthand first partial.
    SpatialCommon {
        /// Which shorthand function (`dx` / `dy` / `dz`).
        func: SpatialFunc,
        /// The unknown code.
        unknown: String,
        /// Optional derivative order (a `DecimalLiteral`).
        order: Option<Literal>,
    },
    /// `dx2(u)` / `dy3(u)` / … — shorthand higher-order partial (no order arg).
    SpatialN {
        /// Which shorthand function (`dx2` … `dz4`).
        func: SpatialFuncN,
        /// The unknown code.
        unknown: String,
    },
}

/// `partial_operand_func_spatial_common : 'dx' | 'dy' | 'dz'`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpatialFunc {
    /// `dx`
    Dx,
    /// `dy`
    Dy,
    /// `dz`
    Dz,
}

/// `partial_operand_func_spatial : _2 | _3 | _4` (the `dx2`…`dz4` shorthands)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpatialFuncN {
    /// `dx2`
    Dx2,
    /// `dy2`
    Dy2,
    /// `dz2`
    Dz2,
    /// `dx3`
    Dx3,
    /// `dy3`
    Dy3,
    /// `dz3`
    Dz3,
    /// `dx4`
    Dx4,
    /// `dy4`
    Dy4,
    /// `dz4`
    Dz4,
}

/// `edge : 'edge' edge_eq 'on' Identifier edge_side SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    /// The left-hand side of the boundary equation.
    pub lhs: EdgeLhs,
    /// The right-hand value expression.
    pub value: Expr,
    /// The spatial variable the condition applies to (`on <Identifier>`).
    pub spatial_var: String,
    /// Which side (`left` / `right` / `both`).
    pub side: EdgeSide,
}

/// `edge_eq : (Identifier | partial_operand) ASSIGN expression`
#[derive(Debug, Clone, PartialEq)]
pub enum EdgeLhs {
    /// A plain identifier.
    Ident(String),
    /// A partial-operand expression (Neumann-style conditions).
    Operand(PartialOperand),
}

/// `edge_side : 'left' | 'right' | 'both'`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeSide {
    /// `left`
    Left,
    /// `right`
    Right,
    /// `both`
    Both,
}

// ---------------------------------------------------------------------------
// 1.3 Initial condition
// ---------------------------------------------------------------------------

/// `init_cond : variable LPAREN expression RPAREN ASSIGN expression ';'
///           | 'ic' init_cond_body (COMMA init_cond_body)* ';'`
//
// `Single` (a variable plus two expressions) is inherently much larger than
// `Batch` (a `Vec`). The AST is a transient structure — built once per parse,
// consumed by the HSM translator, then dropped — so the layout is not a hot
// path, and boxing `Single`'s fields would add indirection and asymmetry
// (`OdeEquation::variable` / `InitCondBody::variable` stay unboxed) for no real
// gain. The size difference is intentional.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum InitCond {
    /// `variable ( expression ) = expression ;`
    Single {
        /// The variable being initialised.
        variable: Variable,
        /// The argument inside the parentheses (e.g. `t0`).
        arg: Expr,
        /// The initial value.
        value: Expr,
    },
    /// `ic body (, body)* ;` — batch form.
    Batch(Vec<InitCondBody>),
}

/// `init_cond_body : variable ASSIGN expression`
#[derive(Debug, Clone, PartialEq)]
pub struct InitCondBody {
    /// The variable being initialised.
    pub variable: Variable,
    /// The initial value.
    pub value: Expr,
}

// ---------------------------------------------------------------------------
// 1.4 Equations (ODE / PDE)
// ---------------------------------------------------------------------------

/// `equation : ode_equation | pde_equation | pde_equation_param`
#[derive(Debug, Clone, PartialEq)]
pub enum Equation {
    /// `variable ASSIGN expression SEMI`
    Ode(OdeEquation),
    /// `(PDE)? partial_operand (ADD partial_operand)* ASSIGN expression SEMI`
    Pde(PdeEquation),
    /// `PDE partial_operand_with_param (ADD partial_operand_with_param)* ASSIGN expression SEMI`
    PdeParam(PdeEquationParam),
}

/// `ode_equation : variable ASSIGN expression SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct OdeEquation {
    /// The left-hand variable (may be a derivative).
    pub variable: Variable,
    /// The right-hand value.
    pub value: Expr,
}

/// `pde_equation : (PDE)? partial_operand (ADD partial_operand)* ASSIGN expression SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct PdeEquation {
    /// Whether the explicit `pde` keyword was present.
    pub pde: bool,
    /// The left-hand partial-operand terms, summed with `+`.
    pub operands: Vec<PartialOperand>,
    /// The right-hand value.
    pub value: Expr,
}

/// `pde_equation_param : PDE partial_operand_with_param (ADD partial_operand_with_param)* ASSIGN expression SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct PdeEquationParam {
    /// The left-hand parameterised partial-operand terms, summed with `+`.
    pub operands: Vec<PartialOperandWithParam>,
    /// The right-hand value.
    pub value: Expr,
}

/// `partial_operand_with_param : pde_param? partial_operand`
#[derive(Debug, Clone, PartialEq)]
pub struct PartialOperandWithParam {
    /// Optional leading coefficient (`[expr] *`, `name *`, or `literal *`).
    pub param: Option<PdeParam>,
    /// The partial-operand term.
    pub operand: PartialOperand,
}

/// `pde_param : pde_param_atom MUL` — a coefficient followed by `*`.
#[derive(Debug, Clone, PartialEq)]
pub struct PdeParam {
    /// The coefficient atom.
    pub atom: PdeParamAtom,
}

/// `pde_param_atom : LBRACK expression RBRACK | Identifier | literal`
#[derive(Debug, Clone, PartialEq)]
pub enum PdeParamAtom {
    /// `[ expression ]`
    Bracketed(Expr),
    /// A bare identifier.
    Ident(String),
    /// A literal.
    Literal(Literal),
}

// ---------------------------------------------------------------------------
// 1.5 State / pseudo-state
// ---------------------------------------------------------------------------

/// `state : STATE_KEYWORD state_name LPAREN expression RPAREN state_body
///        (state_from)? SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// The state name (or the reserved `init`).
    pub name: StateName,
    /// The entry predicate (inside the parentheses).
    pub predicate: Expr,
    /// The state body.
    pub body: Vec<StateBodyItem>,
    /// Optional `from s1, s2, …` source list.
    pub from: Option<StateFrom>,
}

/// `state_name : Identifier | 'init'`
#[derive(Debug, Clone, PartialEq)]
pub enum StateName {
    /// An identifier name.
    Ident(String),
    /// The reserved `init` state.
    Init,
}

/// One element of a `state_body : LBRACE (equation | setter | for_cycle)* RBRACE`.
#[derive(Debug, Clone, PartialEq)]
pub enum StateBodyItem {
    /// An equation.
    Equation(Equation),
    /// A `set` statement.
    Setter(Setter),
    /// A `for` cycle.
    ForCycle(ForCycle),
}

/// `state_from : FROM_KEYWORD state_name (COMMA state_name)*`
#[derive(Debug, Clone, PartialEq)]
pub struct StateFrom {
    /// The source state names.
    pub names: Vec<StateName>,
}

/// `pseudo_state : IF_KEYWORD LPAREN expression RPAREN pseudo_state_body
///               pseudo_state_else?`
#[derive(Debug, Clone, PartialEq)]
pub struct PseudoState {
    /// The condition.
    pub predicate: Expr,
    /// The `if` body.
    pub body: Vec<PseudoStateElem>,
    /// Optional `else` body.
    pub else_body: Option<Vec<PseudoStateElem>>,
}

/// One element of a `pseudo_state_body : LBRACE pseudo_state_elem* RBRACE` where
/// `pseudo_state_elem : equation | setter`.
#[derive(Debug, Clone, PartialEq)]
pub enum PseudoStateElem {
    /// An equation.
    Equation(Equation),
    /// A `set` statement.
    Setter(Setter),
}

// ---------------------------------------------------------------------------
// 1.6 Function / math mapping, 1.7 derivative, 1.8 variable
// ---------------------------------------------------------------------------

/// `derivative_ident : var_ident derivative_quote_operant
///                  | 'der' LPAREN var_ident COMMA DecimalLiteral RPAREN`
#[derive(Debug, Clone, PartialEq)]
pub enum DerivativeIdent {
    /// `x'`, `x''`, … — a variable followed by one or more quote marks.
    Quoted {
        /// The base variable.
        base: VarIdent,
        /// How many quote marks (`QUOTE1` or `QUOTE2`) followed.
        quotes: usize,
    },
    /// `der(x, n)` — functional derivative form.
    DerFunc {
        /// The base variable.
        base: VarIdent,
        /// The derivative order (a `DecimalLiteral`).
        order: Literal,
    },
}

/// `variable : var_ident | derivative_ident`
#[derive(Debug, Clone, PartialEq)]
pub enum Variable {
    /// A plain variable (optionally cycle-indexed).
    Ident(VarIdent),
    /// A derivative.
    Derivative(DerivativeIdent),
}

/// `var_ident : Identifier (cycle_index)?`
#[derive(Debug, Clone, PartialEq)]
pub struct VarIdent {
    /// The identifier name.
    pub name: String,
    /// Optional cycle index (`[i]`, `[i+1]`, `[i]tail`, …).
    pub cycle_index: Option<CycleIndex>,
}

/// `cycle_index : LBRACK cycle_index_idx RBRACK cycle_index_posfix?`
#[derive(Debug, Clone, PartialEq)]
pub struct CycleIndex {
    /// The index expression.
    pub idx: CycleIndexIdx,
    /// Optional trailing suffix (identifier or literal).
    pub postfix: Option<CycleIndexPostfix>,
}

/// `cycle_index_idx : Identifier ((ADD|SUB) literal)?`
#[derive(Debug, Clone, PartialEq)]
pub struct CycleIndexIdx {
    /// The index variable name.
    pub name: String,
    /// Optional `+ n` / `- n` offset.
    pub offset: Option<Offset>,
}

/// A signed literal offset (`+ n` or `- n`).
#[derive(Debug, Clone, PartialEq)]
pub struct Offset {
    /// `true` for `+`, `false` for `-`.
    pub positive: bool,
    /// The offset magnitude.
    pub value: Literal,
}

/// `cycle_index_posfix : Identifier | literal`
#[derive(Debug, Clone, PartialEq)]
pub enum CycleIndexPostfix {
    /// A trailing identifier.
    Ident(String),
    /// A trailing literal.
    Literal(Literal),
}

/// `primary_id : Identifier (cycle_index)?`
#[derive(Debug, Clone, PartialEq)]
pub struct PrimaryId {
    /// The identifier name.
    pub name: String,
    /// Optional cycle index.
    pub cycle_index: Option<CycleIndex>,
}

// ---------------------------------------------------------------------------
// 1.9 Expression
// ---------------------------------------------------------------------------

/// An expression. The precedence chain is
/// `or → and → equality → relational → additive → multiplicative → unary → not → primary`.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// `literal` — a numeric literal.
    Literal(Literal),
    /// `primary_id` — an identifier with optional cycle index.
    Ident(PrimaryId),
    /// `parExpression` — a parenthesised expression.
    Paren(Box<Expr>),
    /// `func_and_math_mapping` — `name(arg, arg, …)`.
    FuncCall {
        /// The function name.
        name: String,
        /// The argument list.
        args: Vec<Expr>,
    },
    /// `partial_operand` — `D(...)`, `DD(...)`, `dx(...)`, …
    PartialOperand(PartialOperand),
    /// `unaryExpression` with a `+` / `-` operator.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// The operand.
        operand: Box<Expr>,
    },
    /// `unaryExpressionNotPlusMinus` with a `!` / `not` / `NOT` operator.
    Not {
        /// The operand.
        operand: Box<Expr>,
    },
    /// A binary operation.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// Left operand.
        lhs: Box<Expr>,
        /// Right operand.
        rhs: Box<Expr>,
    },
}

/// `unaryExpressionOperator : ADD | SUB`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// Unary `+`
    Add,
    /// Unary `-`
    Sub,
}

/// A binary operator, spanning the `or` / `and` / equality / relational /
/// additive / multiplicative levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    /// `||` / `or` / `OR`
    Or,
    /// `&&` / `and` / `AND`
    And,
    /// `==`
    Equal,
    /// `!=`
    NotEqual,
    /// `<`
    Less,
    /// `<=`
    LessEqual,
    /// `>`
    Greater,
    /// `>=`
    GreaterEqual,
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Mod,
}

/// `literal : DecimalLiteral | FloatingPointLiteral`
///
/// The raw source text is kept verbatim; interpretation (decimal, float, hex)
/// is a downstream concern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal {
    /// A `DecimalLiteral` (integer-shaped).
    Decimal(String),
    /// A `FloatingPointLiteral` (float / hex-float / leading-zero integer).
    Float(String),
}

// ---------------------------------------------------------------------------
// 1.10 macros, 1.11 setter
// ---------------------------------------------------------------------------

/// `macros : MACRO_KEYWORD macro_item (COMMA macro_item)* SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct Macros {
    /// The comma-separated macro definitions.
    pub items: Vec<MacroItem>,
}

/// `macro_item : primary_id ASSIGN expression`
#[derive(Debug, Clone, PartialEq)]
pub struct MacroItem {
    /// The macro name (a `primary_id`, so it may carry a cycle index).
    pub name: PrimaryId,
    /// The macro body.
    pub value: Expr,
}

/// `setter : SET_KEYWORD var_ident ASSIGN expression SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct Setter {
    /// The variable being assigned.
    pub target: VarIdent,
    /// The new value.
    pub value: Expr,
}

// ---------------------------------------------------------------------------
// 1.12 Linear system
// ---------------------------------------------------------------------------

/// `linear_vars : 'var' 'ls' var_ident (COMMA var_ident)* SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct LinearVars {
    /// The declared linear-system variables.
    pub vars: Vec<VarIdent>,
}

/// `linear_eq : 'ls' linear_eq_A ASSIGN linear_eq_b SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct LinearEq {
    /// The left-hand side (a sum of `var * coeff` terms).
    pub lhs: LinearEqA,
    /// The right-hand side expression.
    pub rhs: Expr,
}

/// `linear_eq_A : linear_eq_A_elem (ADD linear_eq_A_elem)*`
#[derive(Debug, Clone, PartialEq)]
pub struct LinearEqA {
    /// The summands.
    pub elems: Vec<LinearEqAElem>,
}

/// `linear_eq_A_elem : var_ident MUL linear_eq_A_elem_expr`
#[derive(Debug, Clone, PartialEq)]
pub struct LinearEqAElem {
    /// The variable.
    pub var: VarIdent,
    /// The coefficient (a `linear_eq_A_elem_expr`, parsed as a multiplicative
    /// expression so it never swallows the `+` separating summands).
    pub coeff: Expr,
}

// ---------------------------------------------------------------------------
// 1.xx Modelling settings
// ---------------------------------------------------------------------------

/// `start : 'start' ASSIGN expression SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// The start value.
    pub value: Expr,
}

/// `end : 'end' ASSIGN expression SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct End {
    /// The end value.
    pub value: Expr,
}

/// `step : 'step' ASSIGN expression SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The step value.
    pub value: Expr,
}

/// `out : 'out' var_ident+ SEMI`
#[derive(Debug, Clone, PartialEq)]
pub struct Out {
    /// The output variables.
    pub vars: Vec<VarIdent>,
}

// ---------------------------------------------------------------------------
// for cycle
// ---------------------------------------------------------------------------

/// `for_cycle : FOR_KEYWORD Identifier ASSIGN for_cycle_interval
///            (COMMA for_cycle_interval)* for_cycle_body`
#[derive(Debug, Clone, PartialEq)]
pub struct ForCycle {
    /// The loop variable (a bare identifier).
    pub var: String,
    /// One or more comma-separated iteration intervals.
    pub intervals: Vec<ForCycleInterval>,
    /// The loop body.
    pub body: Vec<ForCycleBodyItem>,
}

/// `for_cycle_interval : literal (COLON literal)?`
#[derive(Debug, Clone, PartialEq)]
pub struct ForCycleInterval {
    /// The interval start.
    pub start: Literal,
    /// The interval end (present when a `:` separated a second literal).
    pub end: Option<Literal>,
}

/// One element of a `for_cycle_body : LBRACE (equation | init_cond | constant |
/// pseudo_state | macros)* RBRACE`.
#[derive(Debug, Clone, PartialEq)]
pub enum ForCycleBodyItem {
    /// An equation.
    Equation(Equation),
    /// An initial condition.
    InitCond(InitCond),
    /// A constant.
    Constant(Constant),
    /// A pseudo-state.
    PseudoState(PseudoState),
    /// A macro definition.
    Macros(Macros),
}
