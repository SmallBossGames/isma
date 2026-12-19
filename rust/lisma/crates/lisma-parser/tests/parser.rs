//! Syntax tests for the LISMA parser: one happy-path test per statement kind,
//! an expression-precedence table, derivatives / cycle indices, body-restriction
//! violations, and the asymmetric `state … ;` vs `pseudo_state` terminators.

use lisma_parser::parse;
use lisma_parser::*;

/// Parse a full source, failing the test with the rendered errors on failure.
fn ok(src: &str) -> Ast {
    match parse(src) {
        Ok(ast) => ast,
        Err(errors) => panic!(
            "expected {} to parse, got errors: {}",
            src,
            errors
                .iter()
                .map(|e| e.render())
                .collect::<Vec<_>>()
                .join(" | ")
        ),
    }
}

/// Parse `q = <src>;` and return the right-hand expression.
fn expr_of(src: &str) -> Expr {
    let full = format!("q = {};", src);
    match parse(&full) {
        Ok(ast) => match &ast.statements[0] {
            Statement::Equation(Equation::Ode(o)) => o.value.clone(),
            other => panic!("expected an ODE for `q = {};`, got {:?}", src, other),
        },
        Err(errors) => panic!(
            "expected `q = {};` to parse, got: {}",
            src,
            errors
                .iter()
                .map(|e| e.render())
                .collect::<Vec<_>>()
                .join(" | ")
        ),
    }
}

fn id(name: &str) -> Expr {
    Expr::Ident(PrimaryId {
        name: name.to_string(),
        cycle_index: None,
    })
}

fn vi(name: &str) -> VarIdent {
    VarIdent {
        name: name.to_string(),
        cycle_index: None,
    }
}

fn bin(op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
    Expr::Binary {
        op,
        lhs: Box::new(lhs),
        rhs: Box::new(rhs),
    }
}

fn dec(text: &str) -> Literal {
    Literal::Decimal(text.to_string())
}

fn unary(op: UnaryOp, operand: Expr) -> Expr {
    Expr::Unary {
        op,
        operand: Box::new(operand),
    }
}

fn not(operand: Expr) -> Expr {
    Expr::Not {
        operand: Box::new(operand),
    }
}

// ---------------------------------------------------------------------------
// Statement kinds — happy path
// ---------------------------------------------------------------------------

#[test]
fn constant_simple() {
    let ast = ok("const x = 5;");
    assert_eq!(ast.statements.len(), 1);
    let expected = ConstantBody::Assigned {
        targets: vec![vi("x")],
        value: Expr::Literal(dec("5")),
    };
    match &ast.statements[0] {
        Statement::Constant(c) => assert_eq!(c.bodies, vec![expected]),
        other => panic!("expected Constant, got {:?}", other),
    }
}

#[test]
fn constant_list_and_chain() {
    // list: const a = 1, b = 2;
    let ast = ok("const a = 1, b = 2;");
    match &ast.statements[0] {
        Statement::Constant(c) => assert_eq!(c.bodies.len(), 2),
        other => panic!("{:?}", other),
    }
    // chain: const x1 = x2 = 5;  → targets [x1, x2], value 5
    let ast = ok("const x1 = x2 = 5;");
    let expected = ConstantBody::Assigned {
        targets: vec![vi("x1"), vi("x2")],
        value: Expr::Literal(dec("5")),
    };
    match &ast.statements[0] {
        Statement::Constant(c) => assert_eq!(c.bodies, vec![expected]),
        other => panic!("{:?}", other),
    }
}

#[test]
fn init_const_def_const() {
    let ast = ok("def const 3.14;");
    match &ast.statements[0] {
        Statement::InitConst(ic) => assert_eq!(ic.value, Literal::Float("3.14".into())),
        other => panic!("{:?}", other),
    }
}

#[test]
fn init_cond_single_and_batch() {
    // single: x(t0) = 5;
    let ast = ok("x(t0) = 5;");
    match &ast.statements[0] {
        Statement::InitCond(InitCond::Single {
            variable,
            arg,
            value,
        }) => {
            assert!(matches!(variable, Variable::Ident(v) if v.name == "x"));
            assert_eq!(*arg, id("t0"));
            assert_eq!(*value, Expr::Literal(dec("5")));
        }
        other => panic!("{:?}", other),
    }
    // batch: ic x = 1, y = 2;
    let ast = ok("ic x = 1, y = 2;");
    match &ast.statements[0] {
        Statement::InitCond(InitCond::Batch(bodies)) => {
            assert_eq!(bodies.len(), 2);
            assert_eq!(bodies[0].value, Expr::Literal(dec("1")));
            assert_eq!(bodies[1].value, Expr::Literal(dec("2")));
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn equation_ode_kinds() {
    // derivative LHS: x' = 5;
    let ast = ok("x' = 5;");
    match &ast.statements[0] {
        Statement::Equation(Equation::Ode(o)) => {
            assert!(matches!(
                &o.variable,
                Variable::Derivative(DerivativeIdent::Quoted { base, quotes })
                if base.name == "x" && *quotes == 1
            ));
        }
        other => panic!("{:?}", other),
    }
    // algebraic LHS
    ok("y = 2*x + 1;");
    // functional derivative form: der(w, 1) = 1;
    let ast = ok("der(w, 1) = 1;");
    match &ast.statements[0] {
        Statement::Equation(Equation::Ode(o)) => {
            assert!(matches!(
                &o.variable,
                Variable::Derivative(DerivativeIdent::DerFunc { base, order })
                if base.name == "w" && matches!(order, Literal::Decimal(d) if d == "1")
            ));
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn equation_pde_kinds() {
    // explicit pde prefix, bare operand
    let ast = ok("pde D(u, x) = 1;");
    match &ast.statements[0] {
        Statement::Equation(Equation::Pde(p)) => {
            assert!(p.pde);
            assert_eq!(p.operands.len(), 1);
            assert!(matches!(
                &p.operands[0],
                PartialOperand::D { unknown, spatial, .. } if unknown == "u" && spatial == "x"
            ));
        }
        other => panic!("{:?}", other),
    }
    // no pde prefix (auto-detected PDE)
    let ast = ok("D(u, x) = 1;");
    match &ast.statements[0] {
        Statement::Equation(Equation::Pde(p)) => {
            assert!(!p.pde);
            assert_eq!(p.operands.len(), 1);
        }
        other => panic!("{:?}", other),
    }
    // parameterised: pde [a]*D(v, x) + 2*D(v, x, 2) = 1;
    let ast = ok("pde [a]*D(v, x) + 2*D(v, x, 2) = 1;");
    match &ast.statements[0] {
        Statement::Equation(Equation::PdeParam(p)) => {
            assert_eq!(p.operands.len(), 2);
            assert!(p.operands[0].param.is_some());
            assert!(p.operands[1].param.is_some());
            assert!(matches!(
                &p.operands[0].param.as_ref().unwrap().atom,
                PdeParamAtom::Bracketed(_)
            ));
        }
        other => panic!("{:?}", other),
    }
    // shorthand partial operands
    ok("dx(u) = 1;");
    ok("DD(u, x, y) = 1;");
    ok("dx2(u) = 1;");
}

#[test]
fn state_full() {
    let src = "state vzlet (y < 0) { v' = -g; set v = -v; } from init, padenie;";
    let ast = ok(src);
    match &ast.statements[0] {
        Statement::State(s) => {
            assert_eq!(s.name, StateName::Ident("vzlet".into()));
            assert!(matches!(
                s.predicate,
                Expr::Binary {
                    op: BinaryOp::Less,
                    ..
                }
            ));
            assert_eq!(s.body.len(), 2);
            assert!(matches!(s.body[0], StateBodyItem::Equation(_)));
            assert!(matches!(s.body[1], StateBodyItem::Setter(_)));
            let from = s.from.as_ref().expect("from clause");
            // `init` is a keyword state name; `padenie` is an identifier.
            assert_eq!(
                from.names,
                vec![StateName::Init, StateName::Ident("padenie".into())]
            );
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn state_init_keyword_name() {
    let ast = ok("state init (x > 0) { y = 1; } from init;");
    match &ast.statements[0] {
        Statement::State(s) => assert_eq!(s.name, StateName::Init),
        other => panic!("{:?}", other),
    }
}

#[test]
fn pseudo_state_if_else() {
    let ast = ok("if (h2 > H) { B = 1; } else { B = 0; }");
    match &ast.statements[0] {
        Statement::PseudoState(p) => {
            assert!(matches!(
                p.predicate,
                Expr::Binary {
                    op: BinaryOp::Greater,
                    ..
                }
            ));
            assert_eq!(p.body.len(), 1);
            assert!(p.else_body.is_some());
            assert_eq!(p.else_body.as_ref().unwrap().len(), 1);
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn spatial_var_apx_and_step() {
    let ast = ok("var x[0, 0.2] apx 21;");
    match &ast.statements[0] {
        Statement::SpatialVar(sv) => {
            assert_eq!(sv.name.name, "x");
            assert_eq!(sv.tail, Some(SpatialVarTail::Apx(dec("21"))));
            assert!(matches!(
                &sv.lower,
                SpatialVarBound::Number { negated: false, value } if matches!(value, Literal::Decimal(d) if d == "0")
            ));
        }
        other => panic!("{:?}", other),
    }
    let ast = ok("var z[30, 50] step 5;");
    match &ast.statements[0] {
        Statement::SpatialVar(sv) => {
            assert!(matches!(sv.tail, Some(SpatialVarTail::Step(_))));
        }
        other => panic!("{:?}", other),
    }
    // identifier bounds and a negative bound
    let ast = ok("var x[lo, -1] apx 10;");
    match &ast.statements[0] {
        Statement::SpatialVar(sv) => {
            assert!(matches!(&sv.lower, SpatialVarBound::Ident(s) if s == "lo"));
            assert!(matches!(
                &sv.upper,
                SpatialVarBound::Number { negated: true, .. }
            ));
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn edge_dirichlet_and_neumann() {
    let ast = ok("edge T = 323 on x both;");
    match &ast.statements[0] {
        Statement::Edge(e) => {
            assert!(matches!(&e.lhs, EdgeLhs::Ident(s) if s == "T"));
            assert_eq!(e.spatial_var, "x");
            assert_eq!(e.side, EdgeSide::Both);
        }
        other => panic!("{:?}", other),
    }
    let ast = ok("edge D(u, x) = 0 on x left;");
    match &ast.statements[0] {
        Statement::Edge(e) => {
            assert!(matches!(e.lhs, EdgeLhs::Operand(_)));
            assert_eq!(e.side, EdgeSide::Left);
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn macros_statement() {
    let ast = ok("macro S1 = pi*d1*d1/4, K1 = 2;");
    match &ast.statements[0] {
        Statement::Macros(m) => {
            assert_eq!(m.items.len(), 2);
            assert_eq!(m.items[0].name.name, "S1");
            assert_eq!(m.items[1].name.name, "K1");
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn modelling_settings_start_end_step_out() {
    ok("start = 0;");
    ok("end = 10;");
    ok("step = 0.1;");
    let ast = ok("out x y;");
    match &ast.statements[0] {
        Statement::Out(o) => {
            assert_eq!(o.vars, vec![vi("x"), vi("y")]);
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn linear_system() {
    let ast = ok("var ls EQ1, EQ2;");
    match &ast.statements[0] {
        Statement::LinearVars(lv) => {
            assert_eq!(lv.vars, vec![vi("EQ1"), vi("EQ2")]);
        }
        other => panic!("{:?}", other),
    }
    let ast = ok("ls EQ1*0.73 + EQ2*2.14 = Eq1;");
    match &ast.statements[0] {
        Statement::LinearEq(le) => {
            assert_eq!(le.lhs.elems.len(), 2);
            assert_eq!(le.lhs.elems[0].var.name, "EQ1");
            assert_eq!(le.rhs, id("Eq1"));
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn for_cycle_with_body() {
    let src = "for i = 1:6 { Fsx[i]' = 1.0 - Rs1*Fsx[i]; Fsy[i](t0) = 0; const c = 2; macro m = 1; if (x>0) { y = 1; } }";
    let ast = ok(src);
    match &ast.statements[0] {
        Statement::ForCycle(fc) => {
            assert_eq!(fc.var, "i");
            assert_eq!(fc.intervals.len(), 1);
            assert!(fc.intervals[0].end.is_some());
            // equation, init_cond, constant, macro, pseudo_state
            assert_eq!(fc.body.len(), 5);
            assert!(matches!(fc.body[0], ForCycleBodyItem::Equation(_)));
            assert!(matches!(fc.body[1], ForCycleBodyItem::InitCond(_)));
            assert!(matches!(fc.body[2], ForCycleBodyItem::Constant(_)));
            assert!(matches!(fc.body[3], ForCycleBodyItem::Macros(_)));
            assert!(matches!(fc.body[4], ForCycleBodyItem::PseudoState(_)));
        }
        other => panic!("{:?}", other),
    }
}

// ---------------------------------------------------------------------------
// Expression precedence
// ---------------------------------------------------------------------------

#[test]
fn precedence_multiplicative_binds_tighter_than_additive() {
    // a + b * c  →  a + (b * c)
    let expected = bin(BinaryOp::Add, id("a"), bin(BinaryOp::Mul, id("b"), id("c")));
    assert_eq!(expr_of("a + b * c"), expected);
    // (a + b) * c  →  Mul with a Paren lhs
    let e = expr_of("(a + b) * c");
    match &e {
        Expr::Binary {
            op: BinaryOp::Mul,
            lhs,
            ..
        } => assert!(matches!(&**lhs, Expr::Paren(_))),
        other => panic!("expected Mul, got {:?}", other),
    }
}

#[test]
fn precedence_left_associativity() {
    // a - b - c  →  (a - b) - c
    let expected = bin(BinaryOp::Sub, bin(BinaryOp::Sub, id("a"), id("b")), id("c"));
    assert_eq!(expr_of("a - b - c"), expected);
    // a / b / c
    let expected = bin(BinaryOp::Div, bin(BinaryOp::Div, id("a"), id("b")), id("c"));
    assert_eq!(expr_of("a / b / c"), expected);
}

#[test]
fn precedence_unary_and_not() {
    assert_eq!(expr_of("-a"), unary(UnaryOp::Sub, id("a")));
    assert_eq!(expr_of("+a"), unary(UnaryOp::Add, id("a")));
    // -a * b → (-a) * b  (unary binds tighter than *)
    let expected = bin(BinaryOp::Mul, unary(UnaryOp::Sub, id("a")), id("b"));
    assert_eq!(expr_of("-a * b"), expected);
    // !a, not a, NOT a
    assert_eq!(expr_of("!a"), not(id("a")));
    assert_eq!(expr_of("not a"), not(id("a")));
    assert_eq!(expr_of("NOT a"), not(id("a")));
    // not a + b → (not a) + b
    let expected = bin(BinaryOp::Add, not(id("a")), id("b"));
    assert_eq!(expr_of("not a + b"), expected);
    // nested: - -a
    let expected = unary(UnaryOp::Sub, unary(UnaryOp::Sub, id("a")));
    assert_eq!(expr_of("- -a"), expected);
}

#[test]
fn precedence_comparisons() {
    assert!(matches!(
        expr_of("a < b"),
        Expr::Binary {
            op: BinaryOp::Less,
            ..
        }
    ));
    assert!(matches!(
        expr_of("a <= b"),
        Expr::Binary {
            op: BinaryOp::LessEqual,
            ..
        }
    ));
    assert!(matches!(
        expr_of("a > b"),
        Expr::Binary {
            op: BinaryOp::Greater,
            ..
        }
    ));
    assert!(matches!(
        expr_of("a >= b"),
        Expr::Binary {
            op: BinaryOp::GreaterEqual,
            ..
        }
    ));
    assert!(matches!(
        expr_of("a == b"),
        Expr::Binary {
            op: BinaryOp::Equal,
            ..
        }
    ));
    assert!(matches!(
        expr_of("a != b"),
        Expr::Binary {
            op: BinaryOp::NotEqual,
            ..
        }
    ));
    // relational binds tighter than equality: a < b == c → (a < b) == c
    let e = expr_of("a < b == c");
    match &e {
        Expr::Binary {
            op: BinaryOp::Equal,
            lhs,
            ..
        } => {
            assert!(matches!(
                &**lhs,
                Expr::Binary {
                    op: BinaryOp::Less,
                    ..
                }
            ));
        }
        other => panic!("expected Equal, got {:?}", other),
    }
}

#[test]
fn precedence_logical_words_and_symbols() {
    // and binds tighter than or: a || b && c → a || (b && c)
    let e = expr_of("a || b && c");
    match &e {
        Expr::Binary {
            op: BinaryOp::Or,
            rhs,
            ..
        } => {
            assert!(matches!(
                &**rhs,
                Expr::Binary {
                    op: BinaryOp::And,
                    ..
                }
            ));
        }
        other => panic!("expected Or, got {:?}", other),
    }
    // word forms
    assert!(matches!(
        expr_of("a and b"),
        Expr::Binary {
            op: BinaryOp::And,
            ..
        }
    ));
    assert!(matches!(
        expr_of("a AND b"),
        Expr::Binary {
            op: BinaryOp::And,
            ..
        }
    ));
    assert!(matches!(
        expr_of("a or b"),
        Expr::Binary {
            op: BinaryOp::Or,
            ..
        }
    ));
    assert!(matches!(
        expr_of("a OR b"),
        Expr::Binary {
            op: BinaryOp::Or,
            ..
        }
    ));
    assert!(matches!(
        expr_of("a && b"),
        Expr::Binary {
            op: BinaryOp::And,
            ..
        }
    ));
}

#[test]
fn expression_literals_and_calls() {
    assert_eq!(expr_of("42"), Expr::Literal(dec("42")));
    assert_eq!(expr_of("3.5"), Expr::Literal(Literal::Float("3.5".into())));
    // function call
    match expr_of("pow(10, -16)") {
        Expr::FuncCall { name, args } => {
            assert_eq!(name, "pow");
            assert_eq!(args.len(), 2);
        }
        other => panic!("{:?}", other),
    }
    // partial operand in an expression
    assert!(matches!(expr_of("D(u, x, 2)"), Expr::PartialOperand(_)));
}

// ---------------------------------------------------------------------------
// Derivatives and cycle indices
// ---------------------------------------------------------------------------

#[test]
fn derivative_forms() {
    // x''
    let ast = ok("x'' = 1;");
    match &ast.statements[0] {
        Statement::Equation(Equation::Ode(o)) => {
            assert!(matches!(
                &o.variable,
                Variable::Derivative(DerivativeIdent::Quoted { quotes, .. }) if *quotes == 2
            ));
        }
        other => panic!("{:?}", other),
    }
    // der(x, 2)
    let ast = ok("der(x, 2) = 1;");
    match &ast.statements[0] {
        Statement::Equation(Equation::Ode(o)) => {
            assert!(matches!(
                &o.variable,
                Variable::Derivative(DerivativeIdent::DerFunc { order, .. })
                if matches!(order, Literal::Decimal(d) if d == "2")
            ));
        }
        other => panic!("{:?}", other),
    }
    // derivative of a cycle-indexed variable: x[i]'
    let ast = ok("x[i]' = 1;");
    match &ast.statements[0] {
        Statement::Equation(Equation::Ode(o)) => {
            assert!(matches!(
                &o.variable,
                Variable::Derivative(DerivativeIdent::Quoted { base, .. }) if base.cycle_index.is_some()
            ));
        }
        other => panic!("{:?}", other),
    }
}

#[test]
fn cycle_index_forms() {
    // x[i]
    assert!(matches!(expr_of("x[i]"), Expr::Ident(p) if p.cycle_index.is_some()));
    // x[i+1]
    match expr_of("x[i+1]") {
        Expr::Ident(p) => {
            let ci = p.cycle_index.expect("cycle index");
            let off = ci.idx.offset.expect("offset");
            assert!(off.positive);
            assert_eq!(off.value, dec("1"));
            assert!(ci.postfix.is_none());
        }
        other => panic!("{:?}", other),
    }
    // x[i]tail  (postfix identifier)
    match expr_of("x[i]tail") {
        Expr::Ident(p) => {
            let ci = p.cycle_index.expect("cycle index");
            assert!(matches!(ci.postfix, Some(CycleIndexPostfix::Ident(s)) if s == "tail"));
        }
        other => panic!("{:?}", other),
    }
    // x[i-1]
    match expr_of("x[i-1]") {
        Expr::Ident(p) => {
            let off = p.cycle_index.unwrap().idx.offset.unwrap();
            assert!(!off.positive);
        }
        other => panic!("{:?}", other),
    }
}

// ---------------------------------------------------------------------------
// Body restrictions (rejected with a position)
// ---------------------------------------------------------------------------

#[test]
fn state_inside_for_cycle_rejected() {
    let src = "for i = 1:6 { state s (x > 0) { y = 1; } }";
    let errors = parse(src).expect_err("state in for-cycle must be rejected");
    assert!(!errors.is_empty());
    // The error is reported at the offending `state` token. `for i = 1:6 { ` is
    // 14 characters, so `state` starts at 0-based column 14.
    assert_eq!(errors[0].row, 1);
    assert_eq!(
        errors[0].col,
        14,
        "error should point at the `state` keyword: {}",
        errors[0].render()
    );
}

#[test]
fn pseudo_state_inside_state_rejected() {
    let src = "state s (x > 0) { if (y > 0) { z = 1; } }";
    let errors = parse(src).expect_err("pseudo-state in state body must be rejected");
    assert!(!errors.is_empty());
    assert_eq!(errors[0].row, 1);
}

#[test]
fn for_cycle_inside_pseudo_state_rejected() {
    let src = "if (x > 0) { for i = 1:6 { y = 1; } }";
    let errors = parse(src).expect_err("for-cycle in pseudo-state body must be rejected");
    assert!(!errors.is_empty());
    assert_eq!(errors[0].row, 1);
}

#[test]
fn constant_inside_state_rejected() {
    let src = "state s (x > 0) { const c = 1; }";
    let errors = parse(src).expect_err("constant in state body must be rejected");
    assert!(!errors.is_empty());
    assert_eq!(errors[0].row, 1);
}

// ---------------------------------------------------------------------------
// Asymmetric terminators
// ---------------------------------------------------------------------------

#[test]
fn state_requires_trailing_semicolon() {
    // `state … from … ;` is fine …
    ok("state s (x > 0) { y = 1; } from init;");
    // … and a state without `from` still needs the `;`.
    ok("state s (x > 0) { y = 1; };");
    // Missing the `;` is an error.
    let errors = parse("state s (x > 0) { y = 1; } from init").expect_err("missing ; after state");
    assert!(!errors.is_empty());
}

#[test]
fn pseudo_state_has_no_trailing_semicolon() {
    // A pseudo-state is NOT terminated by `;` …
    ok("if (x > 0) { y = 1; }");
    // … unlike a `state`, which requires a trailing `;` (see
    // `state_requires_trailing_semicolon`). A stray `;` left over after a
    // pseudo-state at the top level is not reported: the grammar's `lisma :
    // (statement)*` rule has no EOF token, so — exactly like the ANTLR parser —
    // a token that cannot begin a statement simply ends the statement list.
    ok("if (x > 0) { y = 1; };");
}

// ---------------------------------------------------------------------------
// Error positions
// ---------------------------------------------------------------------------

#[test]
fn error_position_row_col() {
    // `x = ;` — the missing expression is at 0-based column 4, row 1.
    let errors = parse("x = ;").expect_err("incomplete equation");
    assert_eq!(errors[0].row, 1);
    assert_eq!(errors[0].col, 4);
}

#[test]
fn error_position_multiline() {
    let src = "a = 1;\nx = ;\n";
    let errors = parse(src).expect_err("error on line 2");
    assert_eq!(errors[0].row, 2);
    // `x = ;` → the `;` is at 0-based column 4.
    assert_eq!(errors[0].col, 4);
}

#[test]
fn lexer_error_wired_into_parse_error() {
    // `@` matches no lexer rule: it becomes a diagnostic, is skipped, and the
    // remaining source (`x = 1;`) parses cleanly. The diagnostic must still
    // surface — the source was not clean — rather than be silently dropped.
    let errors = parse("x = 1; @").expect_err("invalid character reported");
    assert!(!errors.is_empty());
    assert_eq!(errors[0].row, 1);
    assert!(errors[0].message.contains('@'));
}
