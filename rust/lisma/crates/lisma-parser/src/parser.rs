//! Recursive-descent + Pratt parser for LISMA.
//!
//! The grammar in `Lisma.g4` is authoritative: every parser production maps to
//! a method here (see the crate README for the full checklist). Statements are
//! parsed by recursive descent; expressions use precedence climbing (a Pratt
//! parser) over the chain
//! `or → and → equality → relational → additive → multiplicative → unary → not → primary`.
//!
//! The parser is **fail-fast**: the first syntax error short-circuits the whole
//! parse and is returned as the sole element of the error vector, positioned at
//! the offending token (`row` 1-based, `col` 0-based — the Kotlin CLI's
//! convention). Body-restriction sets are enforced structurally: each body loop
//! only accepts its allowed alternatives and otherwise expects the closing
//! brace, so a disallowed element is rejected at its own position.

use lisma_lexer::{Token, TokenKind};

use crate::ast::*;
use crate::error::ParseError;

type PResult<T> = Result<T, ParseError>;

/// Which of `equation` / `init_cond` a variable-led statement turned out to be.
enum EqOrInit {
    Eq(Equation),
    Init(InitCond),
}

pub(crate) struct Parser<'a> {
    /// Trivia-filtered token stream.
    tokens: Vec<Token>,
    /// The original source, for recovering identifier / literal text from spans.
    src: &'a str,
    /// Index of the current token.
    pos: usize,
}

/// Binding powers for the Pratt expression parser. Higher binds tighter.
const BP_OR: u8 = 1;
const BP_AND: u8 = 2;
const BP_EQUALITY: u8 = 3;
const BP_RELATIONAL: u8 = 4;
const BP_ADDITIVE: u8 = 5;
const BP_MULTIPLICATIVE: u8 = 6;

impl<'a> Parser<'a> {
    pub(crate) fn new(tokens: Vec<Token>, src: &'a str) -> Self {
        Self {
            tokens,
            src,
            pos: 0,
        }
    }

    // ------------------------------------------------------------------
    // Token primitives
    // ------------------------------------------------------------------

    /// Kind of the token `offset` tokens ahead (None at / past EOF).
    fn peek_at(&self, offset: usize) -> Option<TokenKind> {
        self.tokens.get(self.pos + offset).map(|t| t.kind)
    }

    fn peek(&self) -> Option<TokenKind> {
        self.peek_at(0)
    }

    fn check(&self, kind: TokenKind) -> bool {
        self.peek() == Some(kind)
    }

    /// Consume the current token if it is `kind`.
    fn eat(&mut self, kind: TokenKind) -> bool {
        if self.check(kind) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// The text of the token at `pos`.
    fn text_at(&self, pos: usize) -> &'a str {
        self.tokens[pos].text(self.src)
    }

    /// Source position (row 1-based, col 0-based) of the token at `pos`, or the
    /// synthetic end-of-input position when `pos` is at / past EOF.
    fn position_at(&self, pos: usize) -> (u32, u32) {
        if let Some(tok) = self.tokens.get(pos) {
            (tok.span.line, tok.span.col)
        } else {
            eof_position(self.src)
        }
    }

    /// Build an error at the current token (or EOF).
    fn error(&self, message: impl Into<String>) -> ParseError {
        let (row, col) = self.position_at(self.pos);
        ParseError::new(row, col, message)
    }

    /// Human-readable description of the current token (for error messages).
    fn describe_current(&self) -> String {
        if self.pos < self.tokens.len() {
            format!("'{}'", self.text_at(self.pos))
        } else {
            "<eof>".to_string()
        }
    }

    /// Consume a token of `kind`, or error describing what was expected.
    fn expect(&mut self, kind: TokenKind, expected: &str) -> PResult<Token> {
        if self.check(kind) {
            let tok = self.tokens[self.pos];
            self.pos += 1;
            Ok(tok)
        } else {
            let found = self.describe_current();
            Err(self.error(format!("expected {}, found {}", expected, found)))
        }
    }

    /// Consume an `Identifier` and return its text.
    fn expect_ident(&mut self) -> PResult<String> {
        if self.check(TokenKind::Identifier) {
            let text = self.text_at(self.pos).to_string();
            self.pos += 1;
            Ok(text)
        } else {
            let found = self.describe_current();
            Err(self.error(format!("expected identifier, found {}", found)))
        }
    }

    /// Consume a literal of either kind.
    fn parse_literal(&mut self) -> PResult<Literal> {
        match self.peek() {
            Some(TokenKind::DecimalLiteral) => {
                let text = self.text_at(self.pos).to_string();
                self.pos += 1;
                Ok(Literal::Decimal(text))
            }
            Some(TokenKind::FloatingPointLiteral) => {
                let text = self.text_at(self.pos).to_string();
                self.pos += 1;
                Ok(Literal::Float(text))
            }
            _ => {
                let found = self.describe_current();
                Err(self.error(format!("expected numeric literal, found {}", found)))
            }
        }
    }

    /// Consume a `DecimalLiteral` specifically.
    fn expect_decimal(&mut self) -> PResult<Literal> {
        if self.check(TokenKind::DecimalLiteral) {
            let text = self.text_at(self.pos).to_string();
            self.pos += 1;
            Ok(Literal::Decimal(text))
        } else {
            let found = self.describe_current();
            Err(self.error(format!("expected integer literal, found {}", found)))
        }
    }

    // ------------------------------------------------------------------
    // Top level: lisma : statement*
    // ------------------------------------------------------------------

    pub(crate) fn parse_lisma(&mut self) -> PResult<Ast> {
        // `lisma : (statement)*` — the grammar has no trailing EOF token, so —
        // exactly like the ANTLR-generated parser — we consume statements for as
        // long as the next token can begin one and then stop. A token that cannot
        // start a statement (e.g. a stray `;`, or a `set` outside a state body)
        // ends the statement list *without* an error; the remaining input is left
        // unconsumed. This reproduces the Kotlin parser's acceptance behaviour.
        let mut statements = Vec::new();
        while starts_statement(self.peek()) {
            statements.push(self.parse_statement()?);
        }
        Ok(Ast { statements })
    }

    // ------------------------------------------------------------------
    // statement
    // ------------------------------------------------------------------

    fn parse_statement(&mut self) -> PResult<Statement> {
        // Token kinds that may begin an `equation` (ode via Identifier/Der,
        // pde via Pde/D/DD/dx…/…).
        if starts_equation(self.peek()) {
            return match self.parse_equation_or_init()? {
                EqOrInit::Eq(e) => Ok(Statement::Equation(e)),
                EqOrInit::Init(i) => Ok(Statement::InitCond(i)),
            };
        }
        match self.peek() {
            Some(TokenKind::Const) => Ok(Statement::Constant(self.parse_constant()?)),
            Some(TokenKind::Def) => Ok(Statement::InitConst(self.parse_init_const()?)),
            Some(TokenKind::For) => Ok(Statement::ForCycle(self.parse_for_cycle()?)),
            Some(TokenKind::State) => Ok(Statement::State(self.parse_state()?)),
            Some(TokenKind::If) => Ok(Statement::PseudoState(self.parse_pseudo_state()?)),
            Some(TokenKind::Var) => self.parse_var_statement(),
            Some(TokenKind::Edge) => Ok(Statement::Edge(self.parse_edge()?)),
            Some(TokenKind::Macro) => Ok(Statement::Macros(self.parse_macros()?)),
            Some(TokenKind::Start) => Ok(Statement::Start(self.parse_start()?)),
            Some(TokenKind::End) => Ok(Statement::End(self.parse_end()?)),
            Some(TokenKind::Step) => Ok(Statement::Step(self.parse_step()?)),
            Some(TokenKind::Out) => Ok(Statement::Out(self.parse_out()?)),
            Some(TokenKind::Ls) => Ok(Statement::LinearEq(self.parse_linear_eq()?)),
            // `ic` begins the batch initial-condition form.
            Some(TokenKind::Ic) => Ok(Statement::InitCond(self.parse_init_cond_batch()?)),
            other => {
                let found = match other {
                    None => "<eof>".to_string(),
                    Some(_) => self.describe_current(),
                };
                Err(self.error(format!("expected statement, found {}", found)))
            }
        }
    }

    // ------------------------------------------------------------------
    // 1.1 Constant
    // ------------------------------------------------------------------

    /// `constant : CONST_KEYWORD constant_body (COMMA constant_body)* SEMI`
    fn parse_constant(&mut self) -> PResult<Constant> {
        self.expect(TokenKind::Const, "'const'")?;
        let mut bodies = Vec::new();
        loop {
            bodies.push(self.parse_constant_body()?);
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::Semi, "';' after constant")?;
        Ok(Constant { bodies })
    }

    /// `constant_body : (var_ident ASSIGN)+ expression | var_ident`
    fn parse_constant_body(&mut self) -> PResult<ConstantBody> {
        let first = self.parse_var_ident()?;
        if !self.check(TokenKind::Assign) {
            return Ok(ConstantBody::Bare(first));
        }
        // Assignment-chain form: `(var_ident ASSIGN)+ expression`.
        let mut targets = vec![first];
        self.expect(TokenKind::Assign, "'=' in constant")?;
        loop {
            let save = self.pos;
            match self.try_var_ident_assign() {
                Some(vi) => targets.push(vi),
                None => {
                    self.pos = save;
                    break;
                }
            }
        }
        let value = self.parse_expression()?;
        Ok(ConstantBody::Assigned { targets, value })
    }

    /// Try to consume a `var_ident '='` pair; rewind (via the caller) if the
    /// next token is not an identifier or is not followed by `=`.
    fn try_var_ident_assign(&mut self) -> Option<VarIdent> {
        if !self.check(TokenKind::Identifier) {
            return None;
        }
        let vi = self.parse_var_ident().ok()?;
        if !self.check(TokenKind::Assign) {
            return None;
        }
        self.pos += 1;
        Some(vi)
    }

    /// `init_const : 'def' CONST_KEYWORD literal SEMI`
    fn parse_init_const(&mut self) -> PResult<InitConst> {
        self.expect(TokenKind::Def, "'def'")?;
        self.expect(TokenKind::Const, "'const' after 'def'")?;
        let value = self.parse_literal()?;
        self.expect(TokenKind::Semi, "';' after def const")?;
        Ok(InitConst { value })
    }

    // ------------------------------------------------------------------
    // Equations and initial conditions (shared dispatch)
    // ------------------------------------------------------------------

    /// Parse a statement / body element that may be an `equation` or an
    /// `init_cond`. Used at top level and inside `for_cycle` bodies.
    fn parse_equation_or_init(&mut self) -> PResult<EqOrInit> {
        if self.check(TokenKind::Ic) {
            return Ok(EqOrInit::Init(self.parse_init_cond_batch()?));
        }
        if starts_pde(self.peek()) {
            return Ok(EqOrInit::Eq(self.parse_pde_equation()?));
        }
        // Identifier | Der → an ODE or a single initial condition.
        let variable = self.parse_variable()?;
        match self.peek() {
            Some(TokenKind::Assign) => {
                self.pos += 1;
                let value = self.parse_expression()?;
                self.expect(TokenKind::Semi, "';' after equation")?;
                Ok(EqOrInit::Eq(Equation::Ode(OdeEquation { variable, value })))
            }
            Some(TokenKind::LParen) => {
                self.pos += 1;
                let arg = self.parse_expression()?;
                self.expect(TokenKind::RParen, "')' in initial condition")?;
                self.expect(TokenKind::Assign, "'=' in initial condition")?;
                let value = self.parse_expression()?;
                self.expect(TokenKind::Semi, "';' after initial condition")?;
                Ok(EqOrInit::Init(InitCond::Single {
                    variable,
                    arg,
                    value,
                }))
            }
            _ => {
                let found = self.describe_current();
                Err(self.error(format!(
                    "expected '=' or '(' after variable, found {}",
                    found
                )))
            }
        }
    }

    /// Parse an `equation` (ODE / PDE / parameterised PDE) — no `init_cond`.
    /// Used inside `state` and `pseudo_state` bodies.
    fn parse_equation(&mut self) -> PResult<Equation> {
        if starts_pde(self.peek()) {
            return self.parse_pde_equation();
        }
        let variable = self.parse_variable()?;
        self.expect(TokenKind::Assign, "'=' in equation")?;
        let value = self.parse_expression()?;
        self.expect(TokenKind::Semi, "';' after equation")?;
        Ok(Equation::Ode(OdeEquation { variable, value }))
    }

    /// `init_cond : 'ic' init_cond_body (COMMA init_cond_body)* ';'`
    fn parse_init_cond_batch(&mut self) -> PResult<InitCond> {
        self.expect(TokenKind::Ic, "'ic'")?;
        let mut bodies = Vec::new();
        loop {
            let variable = self.parse_variable()?;
            self.expect(TokenKind::Assign, "'=' in initial condition")?;
            let value = self.parse_expression()?;
            bodies.push(InitCondBody { variable, value });
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::Semi, "';' after ic")?;
        Ok(InitCond::Batch(bodies))
    }

    // ------------------------------------------------------------------
    // 1.4 PDE equations
    // ------------------------------------------------------------------

    /// `pde_equation : (PDE)? partial_operand (ADD partial_operand)* ASSIGN expression SEMI`
    /// `pde_equation_param : PDE partial_operand_with_param (ADD partial_operand_with_param)* ASSIGN expression SEMI`
    ///
    /// The two are distinguished by whether any operand carries a coefficient
    /// (`pde_param`): a coefficient is only legal under the `pde` keyword.
    fn parse_pde_equation(&mut self) -> PResult<Equation> {
        let pde_present = self.eat(TokenKind::Pde);
        let mut terms: Vec<PartialOperandWithParam> = Vec::new();
        let mut has_param = false;
        loop {
            let param = if self.starts_pde_param() {
                if !pde_present {
                    return Err(
                        self.error("coefficient in PDE equation requires the 'pde' keyword")
                    );
                }
                has_param = true;
                Some(self.parse_pde_param()?)
            } else {
                None
            };
            let operand = self.parse_partial_operand()?;
            terms.push(PartialOperandWithParam { param, operand });
            if !self.check(TokenKind::Add) {
                break;
            }
            self.pos += 1;
        }
        self.expect(TokenKind::Assign, "'=' in PDE equation")?;
        let value = self.parse_expression()?;
        self.expect(TokenKind::Semi, "';' after PDE equation")?;
        if has_param {
            Ok(Equation::PdeParam(PdeEquationParam {
                operands: terms,
                value,
            }))
        } else {
            Ok(Equation::Pde(PdeEquation {
                pde: pde_present,
                operands: terms.into_iter().map(|t| t.operand).collect(),
                value,
            }))
        }
    }

    /// `true` when the current token can begin a `pde_param`
    /// (`pde_param_atom : LBRACK expression RBRACK | Identifier | literal`).
    fn starts_pde_param(&self) -> bool {
        matches!(
            self.peek(),
            Some(TokenKind::LBrack)
                | Some(TokenKind::Identifier)
                | Some(TokenKind::DecimalLiteral)
                | Some(TokenKind::FloatingPointLiteral)
        )
    }

    /// `pde_param : pde_param_atom MUL`
    fn parse_pde_param(&mut self) -> PResult<PdeParam> {
        let atom = match self.peek() {
            Some(TokenKind::LBrack) => {
                self.pos += 1;
                let expr = self.parse_expression()?;
                self.expect(TokenKind::RBrack, "']' in PDE parameter")?;
                PdeParamAtom::Bracketed(expr)
            }
            Some(TokenKind::Identifier) => PdeParamAtom::Ident(self.expect_ident()?),
            _ => PdeParamAtom::Literal(self.parse_literal()?),
        };
        self.expect(TokenKind::Mul, "'*' after PDE parameter")?;
        Ok(PdeParam { atom })
    }

    /// `partial_operand : partial_operand_common | partial_operand_mixed
    ///                  | partial_operand_spatial_common | partial_operand_spatial_N`
    fn parse_partial_operand(&mut self) -> PResult<PartialOperand> {
        match self.peek() {
            Some(TokenKind::D) => {
                self.pos += 1;
                self.expect(TokenKind::LParen, "'(' after 'D'")?;
                let unknown = self.expect_ident()?;
                self.expect(TokenKind::Comma, "',' in D(...)")?;
                let spatial = self.expect_ident()?;
                let order = if self.eat(TokenKind::Comma) {
                    Some(self.expect_decimal()?)
                } else {
                    None
                };
                self.expect(TokenKind::RParen, "')' in D(...)")?;
                Ok(PartialOperand::D {
                    unknown,
                    spatial,
                    order,
                })
            }
            Some(TokenKind::Dd) => {
                self.pos += 1;
                self.expect(TokenKind::LParen, "'(' after 'DD'")?;
                let unknown = self.expect_ident()?;
                self.expect(TokenKind::Comma, "',' in DD(...)")?;
                let spatial_x = self.expect_ident()?;
                self.expect(TokenKind::Comma, "',' in DD(...)")?;
                let spatial_y = self.expect_ident()?;
                let order = if self.eat(TokenKind::Comma) {
                    Some(self.expect_decimal()?)
                } else {
                    None
                };
                self.expect(TokenKind::RParen, "')' in DD(...)")?;
                Ok(PartialOperand::Dd {
                    unknown,
                    spatial_x,
                    spatial_y,
                    order,
                })
            }
            Some(k) if spatial_common_func(k).is_some() => {
                let func = spatial_common_func(k).unwrap();
                self.pos += 1;
                self.expect(TokenKind::LParen, "'(' after dx/dy/dz")?;
                let unknown = self.expect_ident()?;
                let order = if self.eat(TokenKind::Comma) {
                    Some(self.expect_decimal()?)
                } else {
                    None
                };
                self.expect(TokenKind::RParen, "')' in dx/dy/dz(...)")?;
                Ok(PartialOperand::SpatialCommon {
                    func,
                    unknown,
                    order,
                })
            }
            Some(k) if spatial_func_n(k).is_some() => {
                let func = spatial_func_n(k).unwrap();
                self.pos += 1;
                self.expect(TokenKind::LParen, "'(' after dx2…dz4")?;
                let unknown = self.expect_ident()?;
                self.expect(TokenKind::RParen, "')' in dx2…dz4(...)")?;
                Ok(PartialOperand::SpatialN { func, unknown })
            }
            _ => {
                let found = self.describe_current();
                Err(self.error(format!(
                    "expected partial operand (D/DD/dx…), found {}",
                    found
                )))
            }
        }
    }

    // ------------------------------------------------------------------
    // 1.2 Spatial variables and linear-system declarations
    // ------------------------------------------------------------------

    /// `var`-led statement: `spatial_var` or `linear_vars` (distinguished by a
    /// following `ls`).
    fn parse_var_statement(&mut self) -> PResult<Statement> {
        self.expect(TokenKind::Var, "'var'")?;
        if self.check(TokenKind::Ls) {
            return self.parse_linear_vars_body();
        }
        // spatial_var : 'var' var_ident LBRACK bound COMMA bound RBRACK (tail)? SEMI
        let name = self.parse_var_ident()?;
        self.expect(TokenKind::LBrack, "'[' in spatial variable")?;
        let lower = self.parse_spatial_var_bound()?;
        self.expect(TokenKind::Comma, "',' in spatial variable bounds")?;
        let upper = self.parse_spatial_var_bound()?;
        self.expect(TokenKind::RBrack, "']' in spatial variable")?;
        let tail = self.parse_spatial_var_tail()?;
        self.expect(TokenKind::Semi, "';' after spatial variable")?;
        Ok(Statement::SpatialVar(SpatialVar {
            name,
            lower,
            upper,
            tail,
        }))
    }

    /// `linear_vars : 'var' 'ls' var_ident (COMMA var_ident)* SEMI` (the leading
    /// `var` is already consumed).
    fn parse_linear_vars_body(&mut self) -> PResult<Statement> {
        self.expect(TokenKind::Ls, "'ls' after 'var'")?;
        let mut vars = Vec::new();
        loop {
            vars.push(self.parse_var_ident()?);
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::Semi, "';' after var ls")?;
        Ok(Statement::LinearVars(LinearVars { vars }))
    }

    /// `spatial_var_bound : (SUB)? literal | Identifier`
    fn parse_spatial_var_bound(&mut self) -> PResult<SpatialVarBound> {
        if self.eat(TokenKind::Sub) {
            let value = self.parse_literal()?;
            Ok(SpatialVarBound::Number {
                negated: true,
                value,
            })
        } else if matches!(
            self.peek(),
            Some(TokenKind::DecimalLiteral) | Some(TokenKind::FloatingPointLiteral)
        ) {
            let value = self.parse_literal()?;
            Ok(SpatialVarBound::Number {
                negated: false,
                value,
            })
        } else if self.check(TokenKind::Identifier) {
            Ok(SpatialVarBound::Ident(self.expect_ident()?))
        } else {
            let found = self.describe_current();
            Err(self.error(format!("expected spatial variable bound, found {}", found)))
        }
    }

    /// `spatial_var_tail : spatial_var_tail_APX DecimalLiteral | spatial_var_tail_STEP literal`
    fn parse_spatial_var_tail(&mut self) -> PResult<Option<SpatialVarTail>> {
        if self.eat(TokenKind::Apx) {
            let nodes = self.expect_decimal()?;
            Ok(Some(SpatialVarTail::Apx(nodes)))
        } else if self.eat(TokenKind::Step) {
            let value = self.parse_literal()?;
            Ok(Some(SpatialVarTail::Step(value)))
        } else {
            Ok(None)
        }
    }

    // ------------------------------------------------------------------
    // 1.2 Edge (boundary condition)
    // ------------------------------------------------------------------

    /// `edge : 'edge' edge_eq 'on' Identifier edge_side SEMI`
    fn parse_edge(&mut self) -> PResult<Edge> {
        self.expect(TokenKind::Edge, "'edge'")?;
        // edge_eq : (Identifier | partial_operand) ASSIGN expression
        let lhs = if starts_pde(self.peek()) {
            EdgeLhs::Operand(self.parse_partial_operand()?)
        } else {
            EdgeLhs::Ident(self.expect_ident()?)
        };
        self.expect(TokenKind::Assign, "'=' in edge equation")?;
        let value = self.parse_expression()?;
        self.expect(TokenKind::On, "'on' in edge")?;
        let spatial_var = self.expect_ident()?;
        let side = match self.peek() {
            Some(TokenKind::Left) => {
                self.pos += 1;
                EdgeSide::Left
            }
            Some(TokenKind::Right) => {
                self.pos += 1;
                EdgeSide::Right
            }
            Some(TokenKind::Both) => {
                self.pos += 1;
                EdgeSide::Both
            }
            _ => {
                let found = self.describe_current();
                return Err(self.error(format!(
                    "expected 'left', 'right' or 'both', found {}",
                    found
                )));
            }
        };
        self.expect(TokenKind::Semi, "';' after edge")?;
        Ok(Edge {
            lhs,
            value,
            spatial_var,
            side,
        })
    }

    // ------------------------------------------------------------------
    // 1.5 State / pseudo-state
    // ------------------------------------------------------------------

    /// `state : STATE_KEYWORD state_name LPAREN expression RPAREN state_body
    ///        (state_from)? SEMI`
    fn parse_state(&mut self) -> PResult<State> {
        self.expect(TokenKind::State, "'state'")?;
        let name = self.parse_state_name()?;
        self.expect(TokenKind::LParen, "'(' after state name")?;
        let predicate = self.parse_expression()?;
        self.expect(TokenKind::RParen, "')' after state predicate")?;
        let body = self.parse_state_body()?;
        let from = self.parse_state_from()?;
        self.expect(TokenKind::Semi, "';' after state")?;
        Ok(State {
            name,
            predicate,
            body,
            from,
        })
    }

    /// `state_name : Identifier | 'init'`
    fn parse_state_name(&mut self) -> PResult<StateName> {
        if self.eat(TokenKind::Init) {
            Ok(StateName::Init)
        } else {
            Ok(StateName::Ident(self.expect_ident()?))
        }
    }

    /// `state_body : LBRACE (equation | setter | for_cycle)* RBRACE`
    fn parse_state_body(&mut self) -> PResult<Vec<StateBodyItem>> {
        self.expect(TokenKind::LBrace, "'{' in state body")?;
        let mut items = Vec::new();
        while body_item_starts(self.peek(), BodyKind::State) {
            items.push(match self.peek() {
                Some(TokenKind::Set) => StateBodyItem::Setter(self.parse_setter()?),
                Some(TokenKind::For) => StateBodyItem::ForCycle(self.parse_for_cycle()?),
                _ => StateBodyItem::Equation(self.parse_equation()?),
            });
        }
        self.expect(TokenKind::RBrace, "'}' to close state body")?;
        Ok(items)
    }

    /// `state_from : FROM_KEYWORD state_name (COMMA state_name)*`
    fn parse_state_from(&mut self) -> PResult<Option<StateFrom>> {
        if !self.eat(TokenKind::From) {
            return Ok(None);
        }
        let mut names = Vec::new();
        loop {
            names.push(self.parse_state_name()?);
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        Ok(Some(StateFrom { names }))
    }

    /// `pseudo_state : IF_KEYWORD LPAREN expression RPAREN pseudo_state_body
    ///               pseudo_state_else?`
    ///
    /// Note the asymmetric terminator: a pseudo-state is **not** followed by a
    /// semicolon (unlike `state … from … ;`).
    fn parse_pseudo_state(&mut self) -> PResult<PseudoState> {
        self.expect(TokenKind::If, "'if'")?;
        self.expect(TokenKind::LParen, "'(' after 'if'")?;
        let predicate = self.parse_expression()?;
        self.expect(TokenKind::RParen, "')' after if predicate")?;
        let body = self.parse_pseudo_state_body()?;
        let else_body = if self.eat(TokenKind::Else) {
            Some(self.parse_pseudo_state_body()?)
        } else {
            None
        };
        Ok(PseudoState {
            predicate,
            body,
            else_body,
        })
    }

    /// `pseudo_state_body : LBRACE pseudo_state_elem* RBRACE` where
    /// `pseudo_state_elem : equation | setter`.
    fn parse_pseudo_state_body(&mut self) -> PResult<Vec<PseudoStateElem>> {
        self.expect(TokenKind::LBrace, "'{' in pseudo-state body")?;
        let mut items = Vec::new();
        while body_item_starts(self.peek(), BodyKind::PseudoState) {
            items.push(match self.peek() {
                Some(TokenKind::Set) => PseudoStateElem::Setter(self.parse_setter()?),
                _ => PseudoStateElem::Equation(self.parse_equation()?),
            });
        }
        self.expect(TokenKind::RBrace, "'}' to close pseudo-state body")?;
        Ok(items)
    }

    /// `setter : SET_KEYWORD var_ident ASSIGN expression SEMI`
    fn parse_setter(&mut self) -> PResult<Setter> {
        self.expect(TokenKind::Set, "'set'")?;
        let target = self.parse_var_ident()?;
        self.expect(TokenKind::Assign, "'=' in set")?;
        let value = self.parse_expression()?;
        self.expect(TokenKind::Semi, "';' after set")?;
        Ok(Setter { target, value })
    }

    // ------------------------------------------------------------------
    // for cycle
    // ------------------------------------------------------------------

    /// `for_cycle : FOR_KEYWORD Identifier ASSIGN for_cycle_interval
    ///            (COMMA for_cycle_interval)* for_cycle_body`
    fn parse_for_cycle(&mut self) -> PResult<ForCycle> {
        self.expect(TokenKind::For, "'for'")?;
        let var = self.expect_ident()?;
        self.expect(TokenKind::Assign, "'=' in for cycle")?;
        let mut intervals = Vec::new();
        loop {
            intervals.push(self.parse_for_cycle_interval()?);
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        let body = self.parse_for_cycle_body()?;
        Ok(ForCycle {
            var,
            intervals,
            body,
        })
    }

    /// `for_cycle_interval : literal (COLON literal)?`
    fn parse_for_cycle_interval(&mut self) -> PResult<ForCycleInterval> {
        let start = self.parse_literal()?;
        let end = if self.eat(TokenKind::Colon) {
            Some(self.parse_literal()?)
        } else {
            None
        };
        Ok(ForCycleInterval { start, end })
    }

    /// `for_cycle_body : LBRACE (equation | init_cond | constant | pseudo_state | macros)* RBRACE`
    fn parse_for_cycle_body(&mut self) -> PResult<Vec<ForCycleBodyItem>> {
        self.expect(TokenKind::LBrace, "'{' in for-cycle body")?;
        let mut items = Vec::new();
        while body_item_starts(self.peek(), BodyKind::ForCycle) {
            items.push(match self.peek() {
                Some(TokenKind::Const) => ForCycleBodyItem::Constant(self.parse_constant()?),
                Some(TokenKind::Macro) => ForCycleBodyItem::Macros(self.parse_macros()?),
                Some(TokenKind::If) => ForCycleBodyItem::PseudoState(self.parse_pseudo_state()?),
                _ => match self.parse_equation_or_init()? {
                    EqOrInit::Eq(e) => ForCycleBodyItem::Equation(e),
                    EqOrInit::Init(i) => ForCycleBodyItem::InitCond(i),
                },
            });
        }
        self.expect(TokenKind::RBrace, "'}' to close for-cycle body")?;
        Ok(items)
    }

    // ------------------------------------------------------------------
    // 1.10 macros, 1.12 linear system, 1.xx modelling settings
    // ------------------------------------------------------------------

    /// `macros : MACRO_KEYWORD macro_item (COMMA macro_item)* SEMI`
    fn parse_macros(&mut self) -> PResult<Macros> {
        self.expect(TokenKind::Macro, "'macro'")?;
        let mut items = Vec::new();
        loop {
            let name = self.parse_primary_id()?;
            self.expect(TokenKind::Assign, "'=' in macro")?;
            let value = self.parse_expression()?;
            items.push(MacroItem { name, value });
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::Semi, "';' after macro")?;
        Ok(Macros { items })
    }

    /// `linear_eq : 'ls' linear_eq_A ASSIGN linear_eq_b SEMI`
    fn parse_linear_eq(&mut self) -> PResult<LinearEq> {
        self.expect(TokenKind::Ls, "'ls'")?;
        // linear_eq_A : linear_eq_A_elem (ADD linear_eq_A_elem)*
        let mut elems = Vec::new();
        loop {
            // linear_eq_A_elem : var_ident MUL linear_eq_A_elem_expr
            let var = self.parse_var_ident()?;
            self.expect(TokenKind::Mul, "'*' in linear equation")?;
            // linear_eq_A_elem_expr collapses to a multiplicative expression so
            // it never swallows the `+` separating summands.
            let coeff = self.parse_expr_prec(BP_MULTIPLICATIVE)?;
            elems.push(LinearEqAElem { var, coeff });
            if !self.check(TokenKind::Add) {
                break;
            }
            self.pos += 1;
        }
        self.expect(TokenKind::Assign, "'=' in linear equation")?;
        let rhs = self.parse_expression()?;
        self.expect(TokenKind::Semi, "';' after linear equation")?;
        Ok(LinearEq {
            lhs: LinearEqA { elems },
            rhs,
        })
    }

    /// `start : 'start' ASSIGN expression SEMI`
    fn parse_start(&mut self) -> PResult<Start> {
        self.expect(TokenKind::Start, "'start'")?;
        self.expect(TokenKind::Assign, "'=' after start")?;
        let value = self.parse_expression()?;
        self.expect(TokenKind::Semi, "';' after start")?;
        Ok(Start { value })
    }

    /// `end : 'end' ASSIGN expression SEMI`
    fn parse_end(&mut self) -> PResult<End> {
        self.expect(TokenKind::End, "'end'")?;
        self.expect(TokenKind::Assign, "'=' after end")?;
        let value = self.parse_expression()?;
        self.expect(TokenKind::Semi, "';' after end")?;
        Ok(End { value })
    }

    /// `step : 'step' ASSIGN expression SEMI`
    fn parse_step(&mut self) -> PResult<Step> {
        self.expect(TokenKind::Step, "'step'")?;
        self.expect(TokenKind::Assign, "'=' after step")?;
        let value = self.parse_expression()?;
        self.expect(TokenKind::Semi, "';' after step")?;
        Ok(Step { value })
    }

    /// `out : 'out' var_ident+ SEMI`
    fn parse_out(&mut self) -> PResult<Out> {
        self.expect(TokenKind::Out, "'out'")?;
        let mut vars = Vec::new();
        while self.check(TokenKind::Identifier) {
            vars.push(self.parse_var_ident()?);
        }
        if vars.is_empty() {
            let found = self.describe_current();
            return Err(self.error(format!("expected variable after 'out', found {}", found)));
        }
        self.expect(TokenKind::Semi, "';' after out")?;
        Ok(Out { vars })
    }

    // ------------------------------------------------------------------
    // 1.7 / 1.8 Variables and identifiers
    // ------------------------------------------------------------------

    /// `variable : var_ident | derivative_ident`
    fn parse_variable(&mut self) -> PResult<Variable> {
        if self.eat(TokenKind::Der) {
            // der LPAREN var_ident COMMA DecimalLiteral RPAREN
            self.expect(TokenKind::LParen, "'(' after 'der'")?;
            let base = self.parse_var_ident()?;
            self.expect(TokenKind::Comma, "',' in der(...)")?;
            let order = self.expect_decimal()?;
            self.expect(TokenKind::RParen, "')' in der(...)")?;
            return Ok(Variable::Derivative(DerivativeIdent::DerFunc {
                base,
                order,
            }));
        }
        if !self.check(TokenKind::Identifier) {
            let found = self.describe_current();
            return Err(self.error(format!("expected variable, found {}", found)));
        }
        let base = self.parse_var_ident()?;
        // A run of quote marks makes it a derivative.
        if self.check(TokenKind::Quote1) || self.check(TokenKind::Quote2) {
            let mut quotes = 0;
            while self.check(TokenKind::Quote1) || self.check(TokenKind::Quote2) {
                self.pos += 1;
                quotes += 1;
            }
            return Ok(Variable::Derivative(DerivativeIdent::Quoted {
                base,
                quotes,
            }));
        }
        Ok(Variable::Ident(base))
    }

    /// `var_ident : Identifier (cycle_index)?`
    fn parse_var_ident(&mut self) -> PResult<VarIdent> {
        let name = self.expect_ident()?;
        let cycle_index = self.try_cycle_index()?;
        Ok(VarIdent { name, cycle_index })
    }

    /// `primary_id : Identifier (cycle_index)?`
    fn parse_primary_id(&mut self) -> PResult<PrimaryId> {
        let name = self.expect_ident()?;
        let cycle_index = self.try_cycle_index()?;
        Ok(PrimaryId { name, cycle_index })
    }

    /// Parse the optional `cycle_index` of a `var_ident` / `primary_id`.
    ///
    /// The optional `(cycle_index)?` is decided by a two-token lookahead, exactly
    /// as ANTLR's adaptive prediction does. A `[` begins a cycle index only when
    /// it is `[` Identifier … and is *not* a `spatial_var` bound list `[ bound ,
    /// bound ]` — a `cycle_index` never contains a top-level comma, while bounds
    /// always do. So:
    ///
    /// * `[` not followed by an `Identifier` (e.g. a numeric bound `[30, 50]`) →
    ///   not a cycle index (`Ok(None)`); the bracket belongs to the bounds.
    /// * `[` `Identifier` `,` → a `spatial_var` bound list, not a cycle index
    ///   (`Ok(None)`).
    /// * otherwise (`[` `Identifier` not followed by `,`) → **commit** to a cycle
    ///   index. A malformed bracket then errors *inside* the index, at the same
    ///   position ANTLR reports (it commits here too) — this is why we do not
    ///   backtrack.
    fn try_cycle_index(&mut self) -> PResult<Option<CycleIndex>> {
        if !self.check(TokenKind::LBrack) {
            return Ok(None);
        }
        let starts_cycle_index = matches!(self.peek_at(1), Some(TokenKind::Identifier))
            && !matches!(self.peek_at(2), Some(TokenKind::Comma));
        if !starts_cycle_index {
            return Ok(None);
        }
        // Committed: `[` Identifier <non-comma> can only be a cycle index.
        self.parse_cycle_index().map(Some)
    }

    /// `cycle_index : LBRACK cycle_index_idx RBRACK cycle_index_posfix?`
    fn parse_cycle_index(&mut self) -> PResult<CycleIndex> {
        self.expect(TokenKind::LBrack, "'[' in cycle index")?;
        let idx = self.parse_cycle_index_idx()?;
        self.expect(TokenKind::RBrack, "']' in cycle index")?;
        let postfix = if matches!(
            self.peek(),
            Some(TokenKind::Identifier)
                | Some(TokenKind::DecimalLiteral)
                | Some(TokenKind::FloatingPointLiteral)
        ) {
            Some(self.parse_cycle_index_postfix()?)
        } else {
            None
        };
        Ok(CycleIndex { idx, postfix })
    }

    /// `cycle_index_idx : Identifier ((ADD|SUB) literal)?`
    fn parse_cycle_index_idx(&mut self) -> PResult<CycleIndexIdx> {
        let name = self.expect_ident()?;
        let offset = if self.check(TokenKind::Add) || self.check(TokenKind::Sub) {
            let positive = self.check(TokenKind::Add);
            self.pos += 1; // consume the `+` / `-`
            let value = self.parse_literal()?;
            Some(Offset { positive, value })
        } else {
            None
        };
        Ok(CycleIndexIdx { name, offset })
    }

    /// `cycle_index_posfix : Identifier | literal`
    fn parse_cycle_index_postfix(&mut self) -> PResult<CycleIndexPostfix> {
        if self.check(TokenKind::Identifier) {
            Ok(CycleIndexPostfix::Ident(self.expect_ident()?))
        } else {
            Ok(CycleIndexPostfix::Literal(self.parse_literal()?))
        }
    }

    // ------------------------------------------------------------------
    // 1.9 Expression (Pratt / precedence climbing)
    // ------------------------------------------------------------------

    fn parse_expression(&mut self) -> PResult<Expr> {
        self.parse_expr_prec(BP_OR)
    }

    /// Precedence-climbing loop. `min_bp` is the lowest binding power that may
    /// still be consumed here; all grammar operators are left-associative.
    fn parse_expr_prec(&mut self, min_bp: u8) -> PResult<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            let (op, lbp) = match self.peek() {
                Some(TokenKind::OrSymbol) | Some(TokenKind::Or) | Some(TokenKind::OrUpper) => {
                    (BinaryOp::Or, BP_OR)
                }
                Some(TokenKind::AndSymbol) | Some(TokenKind::And) | Some(TokenKind::AndUpper) => {
                    (BinaryOp::And, BP_AND)
                }
                Some(TokenKind::Equal) => (BinaryOp::Equal, BP_EQUALITY),
                Some(TokenKind::NotEqual) => (BinaryOp::NotEqual, BP_EQUALITY),
                Some(TokenKind::Lt) => (BinaryOp::Less, BP_RELATIONAL),
                Some(TokenKind::Le) => (BinaryOp::LessEqual, BP_RELATIONAL),
                Some(TokenKind::Gt) => (BinaryOp::Greater, BP_RELATIONAL),
                Some(TokenKind::Ge) => (BinaryOp::GreaterEqual, BP_RELATIONAL),
                Some(TokenKind::Add) => (BinaryOp::Add, BP_ADDITIVE),
                Some(TokenKind::Sub) => (BinaryOp::Sub, BP_ADDITIVE),
                Some(TokenKind::Mul) => (BinaryOp::Mul, BP_MULTIPLICATIVE),
                Some(TokenKind::Div) => (BinaryOp::Div, BP_MULTIPLICATIVE),
                Some(TokenKind::Mod) => (BinaryOp::Mod, BP_MULTIPLICATIVE),
                _ => break,
            };
            if lbp < min_bp {
                break;
            }
            self.pos += 1;
            let rhs = self.parse_expr_prec(lbp + 1)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    /// `unaryExpression : unaryExpressionOperator unaryExpression
    ///                 | unaryExpressionNotPlusMinus`
    /// `unaryExpressionNotPlusMinus : not_operator unaryExpression | primary`
    fn parse_unary(&mut self) -> PResult<Expr> {
        match self.peek() {
            Some(TokenKind::Add) => {
                self.pos += 1;
                Ok(Expr::Unary {
                    op: UnaryOp::Add,
                    operand: Box::new(self.parse_unary()?),
                })
            }
            Some(TokenKind::Sub) => {
                self.pos += 1;
                Ok(Expr::Unary {
                    op: UnaryOp::Sub,
                    operand: Box::new(self.parse_unary()?),
                })
            }
            Some(TokenKind::NotSymbol) | Some(TokenKind::Not) | Some(TokenKind::NotUpper) => {
                self.pos += 1;
                Ok(Expr::Not {
                    operand: Box::new(self.parse_unary()?),
                })
            }
            _ => self.parse_primary(),
        }
    }

    /// `primary : parExpression | primary_id | literal | partial_operand
    ///         | func_and_math_mapping`
    fn parse_primary(&mut self) -> PResult<Expr> {
        match self.peek() {
            Some(TokenKind::LParen) => {
                self.pos += 1;
                let inner = self.parse_expression()?;
                self.expect(TokenKind::RParen, "')' in parenthesized expression")?;
                Ok(Expr::Paren(Box::new(inner)))
            }
            Some(TokenKind::DecimalLiteral) | Some(TokenKind::FloatingPointLiteral) => {
                let lit = self.parse_literal()?;
                Ok(Expr::Literal(lit))
            }
            Some(k) if starts_pde(Some(k)) => {
                let po = self.parse_partial_operand()?;
                Ok(Expr::PartialOperand(po))
            }
            Some(TokenKind::Identifier) => {
                if self.peek_at(1) == Some(TokenKind::LParen) {
                    // func_and_math_mapping : Identifier LPAREN arg_list RPAREN
                    let name = self.text_at(self.pos).to_string();
                    self.pos += 2; // Identifier + LParen
                    let mut args = Vec::new();
                    args.push(self.parse_expression()?);
                    while self.eat(TokenKind::Comma) {
                        args.push(self.parse_expression()?);
                    }
                    self.expect(TokenKind::RParen, "')' in function call")?;
                    Ok(Expr::FuncCall { name, args })
                } else {
                    let pid = self.parse_primary_id()?;
                    Ok(Expr::Ident(pid))
                }
            }
            _ => {
                let found = self.describe_current();
                Err(self.error(format!("expected expression, found {}", found)))
            }
        }
    }
}

/// `true` when `kind` can begin a top-level `statement` — the union of the
/// FIRST sets of all `statement` alternatives. Used by the lenient top-level
/// loop (see [`Parser::parse_lisma`]).
fn starts_statement(kind: Option<TokenKind>) -> bool {
    starts_equation(kind)
        || matches!(
            kind,
            Some(TokenKind::Const)
                | Some(TokenKind::Def)
                | Some(TokenKind::Ic)
                | Some(TokenKind::State)
                | Some(TokenKind::If)
                | Some(TokenKind::Var)
                | Some(TokenKind::Edge)
                | Some(TokenKind::Macro)
                | Some(TokenKind::Start)
                | Some(TokenKind::End)
                | Some(TokenKind::Step)
                | Some(TokenKind::Out)
                | Some(TokenKind::Ls)
                | Some(TokenKind::For)
        )
}

/// `true` when `kind` can begin an `equation` (an ODE variable, the `pde`
/// keyword, or a partial-operand derivative operator).
fn starts_equation(kind: Option<TokenKind>) -> bool {
    matches!(
        kind,
        Some(TokenKind::Identifier)
            | Some(TokenKind::Der)
            | Some(TokenKind::Pde)
            | Some(TokenKind::D)
            | Some(TokenKind::Dd)
            | Some(TokenKind::Dx)
            | Some(TokenKind::Dy)
            | Some(TokenKind::Dz)
            | Some(TokenKind::Dx2)
            | Some(TokenKind::Dy2)
            | Some(TokenKind::Dz2)
            | Some(TokenKind::Dx3)
            | Some(TokenKind::Dy3)
            | Some(TokenKind::Dz3)
            | Some(TokenKind::Dx4)
            | Some(TokenKind::Dy4)
            | Some(TokenKind::Dz4)
    )
}

/// `true` when `kind` can begin a PDE equation (the `pde` keyword or a
/// partial-operand derivative operator) — i.e. an equation that is definitely
/// not an ODE / initial condition.
fn starts_pde(kind: Option<TokenKind>) -> bool {
    matches!(
        kind,
        Some(TokenKind::Pde)
            | Some(TokenKind::D)
            | Some(TokenKind::Dd)
            | Some(TokenKind::Dx)
            | Some(TokenKind::Dy)
            | Some(TokenKind::Dz)
            | Some(TokenKind::Dx2)
            | Some(TokenKind::Dy2)
            | Some(TokenKind::Dz2)
            | Some(TokenKind::Dx3)
            | Some(TokenKind::Dy3)
            | Some(TokenKind::Dz3)
            | Some(TokenKind::Dx4)
            | Some(TokenKind::Dy4)
            | Some(TokenKind::Dz4)
    )
}

/// The `dx` / `dy` / `dz` shorthand functions.
fn spatial_common_func(kind: TokenKind) -> Option<SpatialFunc> {
    match kind {
        TokenKind::Dx => Some(SpatialFunc::Dx),
        TokenKind::Dy => Some(SpatialFunc::Dy),
        TokenKind::Dz => Some(SpatialFunc::Dz),
        _ => None,
    }
}

/// The `dx2` … `dz4` shorthand functions.
fn spatial_func_n(kind: TokenKind) -> Option<SpatialFuncN> {
    match kind {
        TokenKind::Dx2 => Some(SpatialFuncN::Dx2),
        TokenKind::Dy2 => Some(SpatialFuncN::Dy2),
        TokenKind::Dz2 => Some(SpatialFuncN::Dz2),
        TokenKind::Dx3 => Some(SpatialFuncN::Dx3),
        TokenKind::Dy3 => Some(SpatialFuncN::Dy3),
        TokenKind::Dz3 => Some(SpatialFuncN::Dz3),
        TokenKind::Dx4 => Some(SpatialFuncN::Dx4),
        TokenKind::Dy4 => Some(SpatialFuncN::Dy4),
        TokenKind::Dz4 => Some(SpatialFuncN::Dz4),
        _ => None,
    }
}

/// Which body a [`body_item_starts`] call is disambiguating.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BodyKind {
    /// `state_body : (equation | setter | for_cycle)*`
    State,
    /// `pseudo_state_body : (equation | setter)*`
    PseudoState,
    /// `for_cycle_body : (equation | init_cond | constant | pseudo_state | macros)*`
    ForCycle,
}

/// `true` when the current token can begin one of the elements allowed in the
/// given body. When it returns `false` the body loop stops and the closing brace
/// is expected, so a disallowed element is reported at its own position (matching
/// ANTLR's star-loop behaviour).
fn body_item_starts(kind: Option<TokenKind>, body: BodyKind) -> bool {
    match body {
        BodyKind::State => {
            matches!(kind, Some(TokenKind::Set) | Some(TokenKind::For)) || starts_equation(kind)
        }
        BodyKind::PseudoState => matches!(kind, Some(TokenKind::Set)) || starts_equation(kind),
        BodyKind::ForCycle => {
            matches!(
                kind,
                Some(TokenKind::Const)
                    | Some(TokenKind::Macro)
                    | Some(TokenKind::If)
                    | Some(TokenKind::Ic)
            ) || starts_equation(kind)
        }
    }
}

/// Compute the synthetic end-of-input position (row 1-based, col 0-based code
/// points), matching where ANTLR's EOF token sits after the last character.
fn eof_position(src: &str) -> (u32, u32) {
    let mut line = 1u32;
    let mut col = 0u32;
    for c in src.chars() {
        if c == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    (line, col)
}
