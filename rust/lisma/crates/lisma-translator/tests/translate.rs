//! Per-statement-kind shape tests: each language construct translated to
//! the expected HSM structure (and each semantic diagnostic's exact
//! `-1:-1` message, verified against the live Kotlin compiler CLI).
//!
//! The corpus + synthetic differential tests (`differential.rs`,
//! `synthetic.rs`) cover the same ground against frozen Kotlin goldens;
//! these tests pin the IR shape directly so a regression points at the
//! construct, not at a dump diff.

use std::cell::RefCell;
use std::rc::Rc;

use lisma_hsm::{
    ApproximateType, BoundaryConditionType, BoundarySide, ExpToken, HmExpression, HmVariableKind,
    Hsm, OperatorCode,
};
use lisma_translator::{Diagnostic, translate};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn translate_ok(src: &str) -> Hsm {
    let ast = lisma_parser::parse(src).unwrap_or_else(|errors| {
        panic!(
            "parse failed: {}",
            errors
                .iter()
                .map(|e| format!("{}:{}:{}", e.row, e.col, e.message))
                .collect::<Vec<_>>()
                .join("\n")
        )
    });
    translate(ast).unwrap_or_else(|diagnostics| {
        panic!(
            "translate failed: {}",
            diagnostics
                .iter()
                .map(Diagnostic::render)
                .collect::<Vec<_>>()
                .join("\n")
        )
    })
}

fn translate_diagnostics(src: &str) -> Vec<Diagnostic> {
    let ast =
        lisma_parser::parse(src).unwrap_or_else(|errors| panic!("parse failed: {:?}", errors));
    match translate(ast) {
        Ok(_) => panic!("expected translation diagnostics, got Ok"),
        Err(diagnostics) => diagnostics,
    }
}

fn variable(hsm: &Hsm, code: &str) -> Rc<RefCell<lisma_hsm::HmVariable>> {
    hsm.variable_table()
        .borrow()
        .get(code)
        .unwrap_or_else(|| panic!("variable {} not found", code))
}

fn right_part(hsm: &Hsm, code: &str) -> HmExpression {
    variable(hsm, code)
        .borrow()
        .get_right_part()
        .unwrap_or_else(|| panic!("{} has no right part", code))
}

/// The operand codes / unnamed-constant values / operator symbols of a
/// POLIZ right part, in token order.
fn tokens(hsm: &Hsm, code: &str) -> Vec<String> {
    right_part(hsm, code)
        .tokens()
        .iter()
        .map(|token| match token {
            ExpToken::Operand(operand) => match operand.variable() {
                None => "null".to_owned(),
                Some(variable) => {
                    let borrowed = variable.borrow();
                    match borrowed.kind() {
                        HmVariableKind::UnnamedConstant { value } => value.to_string(),
                        _ => borrowed.code().to_owned(),
                    }
                }
            },
            ExpToken::Operator(operator) => {
                let prefix = if operator.arity() == lisma_hsm::ArityType::Unary {
                    "un"
                } else {
                    ""
                };
                format!("{}{}", prefix, operator.code())
            }
            ExpToken::Function(function) => format!("{}(...)", function.name()),
            ExpToken::Pde(operand) => format!("pde({})", operand.variable().borrow().code()),
            ExpToken::Parenthesis(_) => "paren".to_owned(),
        })
        .collect()
}

fn unnamed_value(variable: &lisma_hsm::HmVariable) -> f64 {
    match variable.kind() {
        HmVariableKind::UnnamedConstant { value } => *value,
        other => panic!("expected an unnamed constant, got {:?}", other),
    }
}

// ---------------------------------------------------------------------------
// TIME injection
// ---------------------------------------------------------------------------

#[test]
fn time_is_injected_when_absent() {
    let hsm = translate_ok("x' = 1;");
    let time_rc = variable(&hsm, lisma_hsm::TIME);
    let borrowed = time_rc.borrow();
    assert!(borrowed.is_derivative());
    let right = borrowed.get_right_part().expect("TIME right part");
    assert_eq!(right.tokens().len(), 1);
    assert!(matches!(&right.tokens()[0], ExpToken::Operand(_)));
    let initial = borrowed.initial().expect("TIME initial").clone();
    assert_eq!(unnamed_value(&initial.borrow()), 0.0);
}

#[test]
fn declared_time_keeps_its_right_part() {
    // The explicit `TIME' = 2` survives; only the initial condition is
    // reset by the injection (hsm-core `initTimeEquation`'s `contain`
    // branch).
    let hsm = translate_ok("TIME' = 2;");
    assert_eq!(tokens(&hsm, lisma_hsm::TIME), ["2"]);
    let initial = variable(&hsm, lisma_hsm::TIME)
        .borrow()
        .initial()
        .expect("TIME initial")
        .clone();
    assert_eq!(unnamed_value(&initial.borrow()), 0.0);
}

// ---------------------------------------------------------------------------
// Equations
// ---------------------------------------------------------------------------

#[test]
fn ode_shape() {
    let hsm = translate_ok("x' = y + 1; y' = 2;");
    assert!(variable(&hsm, "x").borrow().is_derivative());
    assert_eq!(tokens(&hsm, "x"), ["y", "1", "+"]);
    // The default initial condition is an unnamed constant 0.
    let initial = variable(&hsm, "x")
        .borrow()
        .initial()
        .cloned()
        .expect("initial");
    assert_eq!(unnamed_value(&initial.borrow()), 0.0);
    assert!(variable(&hsm, "y").borrow().is_derivative());
}

#[test]
fn algebraic_shape() {
    let hsm = translate_ok("x' = 1; y = x * 2;");
    assert!(variable(&hsm, "y").borrow().is_algebraic());
    assert_eq!(tokens(&hsm, "y"), ["x", "2", "*"]);
}

#[test]
fn expression_precedence_associativity_and_parentheses() {
    // `1 + 2 * 3` → POLIZ `1 2 3 * +`; parentheses are consumed by the
    // infix→postfix conversion and never stored.
    let hsm = translate_ok(
        "x' = 1; a = 0; b = 0; c = 0;
         y = 1 + 2 * 3; z = (1 + 2) * 3; w = -x; v = a - b - c;",
    );
    // POLIZ token order: `1 2 3 * +` (parentheses are never stored).
    assert_eq!(tokens(&hsm, "y"), ["1", "2", "3", "*", "+"]);

    // Unary minus is stored as a unary operator.
    assert!(tokens(&hsm, "w").contains(&"un-".to_owned()));
    // Left-associative subtraction: `a - b - c` → `a b - c -`.
    assert_eq!(tokens(&hsm, "v"), ["a", "b", "-", "c", "-"]);
}

#[test]
fn function_call_shape() {
    let hsm = translate_ok("x' = 1; z' = 1; y = pow(x, 2) + sqrt(z);");
    let right = right_part(&hsm, "y");
    let functions: Vec<String> = right
        .tokens()
        .iter()
        .filter_map(|t| match t {
            ExpToken::Function(f) => Some(f.name().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(functions, ["pow", "sqrt"]);
    // Arguments are independent POLIZ expressions.
    for token in right.tokens() {
        if let ExpToken::Function(f) = token {
            assert!(!f.args().is_empty(), "{} has no args", f.name());
        }
    }
}

#[test]
fn user_function_becomes_math_function() {
    // A table variable called as a function links the variable (hsm-core
    // `EXPMathFunction`).
    let hsm = translate_ok("x' = 1; f = 0; y = f(x);");
    let right = right_part(&hsm, "y");
    let function = right
        .tokens()
        .iter()
        .find_map(|t| match t {
            ExpToken::Function(f) => Some(f),
            _ => None,
        })
        .expect("function token");
    assert_eq!(function.name(), "f");
    assert!(function.variable().is_some());
}

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

#[test]
fn constant_forms() {
    let hsm = translate_ok("const a = 5; const b = c = 6; def const 7; const d; const e = a + 1;");
    // Assigned: value folded from the right part.
    assert_eq!(variable(&hsm, "a").borrow().value(), Some(5.0));
    // Chain: both targets share the right part and value.
    assert_eq!(variable(&hsm, "b").borrow().value(), Some(6.0));
    assert_eq!(variable(&hsm, "c").borrow().value(), Some(6.0));
    assert_eq!(tokens(&hsm, "b"), tokens(&hsm, "c"));
    // Bare: the `def const` default.
    assert_eq!(variable(&hsm, "d").borrow().value(), Some(7.0));
    // A bare constant's right part is replaced by the default value.
    assert_eq!(right_part(&hsm, "d").tokens().len(), 1);
    // Expression right part is folded.
    assert_eq!(variable(&hsm, "e").borrow().value(), Some(6.0));
}

#[test]
fn default_const_initial_value_is_zero_without_def() {
    let hsm = translate_ok("const d;");
    assert_eq!(variable(&hsm, "d").borrow().value(), Some(0.0));
}

// ---------------------------------------------------------------------------
// Initial conditions
// ---------------------------------------------------------------------------

#[test]
fn init_cond_single() {
    let hsm = translate_ok("x' = 1; x(t0) = 2;");
    let initial = variable(&hsm, "x")
        .borrow()
        .initial()
        .cloned()
        .expect("initial");
    assert_eq!(initial.borrow().code(), "x@init_cond");
    assert_eq!(initial.borrow().value(), Some(2.0));
}

#[test]
fn init_cond_batch() {
    let hsm = translate_ok("x' = 0; y' = 0; ic x' = 1, y' = 2;");
    assert_eq!(
        variable(&hsm, "x")
            .borrow()
            .initial()
            .cloned()
            .expect("i")
            .borrow()
            .value(),
        Some(1.0)
    );
    assert_eq!(
        variable(&hsm, "y")
            .borrow()
            .initial()
            .cloned()
            .expect("i")
            .borrow()
            .value(),
        Some(2.0)
    );
}

#[test]
fn init_cond_of_unknown_or_algebraic_is_collected() {
    // Unknown variable: two diagnostics — the calc pass ("computing
    // boundary condtions") and the populate pass ("initilizing initial
    // conditions"), in that order (exact CLI messages).
    let diagnostics = translate_diagnostics("y(t0) = 1;");
    assert_eq!(diagnostics.len(), 2);
    for diagnostic in &diagnostics {
        assert_eq!(diagnostic.row, -1);
        assert_eq!(diagnostic.col, -1);
    }
    assert_eq!(
        diagnostics[0].message,
        "error while computing boundary condtions. There is no corresponding ODE for the variable y"
    );
    assert_eq!(
        diagnostics[1].message,
        "error during initilizing initial conditions. There is no corresponding ODE for the variable y"
    );

    // Algebraic (non-derivative) variable: same messages.
    let diagnostics = translate_diagnostics("x = 1; x(t0) = 2;");
    assert_eq!(diagnostics.len(), 2);
    assert!(diagnostics[0].message.contains("variable x"));
    assert!(diagnostics[1].message.contains("variable x"));
}

// ---------------------------------------------------------------------------
// Derivative forms
// ---------------------------------------------------------------------------

#[test]
fn derivative_forms_share_the_base_code() {
    // `x''`, `der(x, 2)` and `x'` all declare the code `x`; the first
    // declaration wins (table `add` keeps the first).
    let hsm = translate_ok("x'' = x;");
    assert!(variable(&hsm, "x").borrow().is_derivative());
    let hsm = translate_ok("der(y, 2) = y;");
    assert!(variable(&hsm, "y").borrow().is_derivative());
    let hsm = translate_ok("z' = 1; z'' = 2;");
    // The declaration pass keeps the first declaration, but the populate
    // pass sets the right part of the (single) table entry per statement —
    // the last statement wins (mirrors hsm-core's populate).
    assert_eq!(tokens(&hsm, "z"), ["2"]);
}

// ---------------------------------------------------------------------------
// States, guards, pseudo states
// ---------------------------------------------------------------------------

#[test]
fn state_transitions_and_guards() {
    let hsm = translate_ok(
        "x' = 1;
         state idle (x < 5) { x' = 0; } from init;
         state hot (x > 10) { x' = 2; } from idle;",
    );
    let automata = hsm.automata();
    assert!(automata.get_state("idle").is_some());
    assert!(automata.get_state("hot").is_some());
    let transactions: Vec<_> = automata.transactions().iter().collect();
    assert_eq!(transactions.len(), 2);
    // The guard is the lowered predicate.
    let guard = transactions
        .iter()
        .find(|t| t.target().code() == "hot")
        .and_then(|t| t.condition())
        .expect("guard");
    assert!(!guard.tokens().is_empty());
    // State-body equations land in the STATE table (shadowing the global
    // one of the same code).
    let idle = automata.get_state("idle").expect("idle");
    let state_x = idle.variables().borrow().get("x").expect("state x");
    assert!(state_x.borrow().is_derivative());
    assert_eq!(
        state_x
            .borrow()
            .get_right_part()
            .expect("state x right")
            .tokens()
            .len(),
        1
    );
}

#[test]
fn state_without_from_has_no_transitions() {
    let hsm = translate_ok("x' = 1; state lone (x > 0) { };");
    assert!(hsm.automata().transactions().is_empty());
    assert!(hsm.automata().get_state("lone").is_some());
}

#[test]
fn setter_in_state_body_uses_the_raw_key() {
    // The state-body setter keys the raw `var_ident` text (no index
    // resolution) — hsm-core `visitSetter`.
    let hsm = translate_ok("x' = 1; state s (TIME > 0) { set x = 5; } from init;");
    let state = hsm.automata().get_state("s").expect("s");
    let state_vars = state.variables().borrow();
    let setters = state_vars.setters();
    assert!(setters.contains_key("x"), "setters: {:?}", setters.keys());
}

#[test]
fn pseudo_state_if_else() {
    let hsm = translate_ok("x' = 1; if (x > 5) { set x = 10; } else { set x = 0; }");
    let pseudo_states = hsm.automata().get_all_pseudo_states();
    assert_eq!(pseudo_states.len(), 2);
    let if_condition = pseudo_states[0].condition().expect("if condition");
    let else_condition = pseudo_states[1].condition().expect("else condition");
    assert!(!if_condition.tokens().is_empty());
    // The else condition is the if condition plus a trailing negation.
    assert_eq!(
        else_condition.tokens().len(),
        if_condition.tokens().len() + 1
    );
    assert!(matches!(
        else_condition.tokens().last(),
        Some(ExpToken::Operator(o)) if o.code() == OperatorCode::Not
    ));
    // The setter landed in the pseudo-state table under the resolved name.
    assert!(
        pseudo_states[0]
            .variables()
            .borrow()
            .setters()
            .contains_key("x")
    );
}

#[test]
fn pseudo_state_body_equation_shadows() {
    // A pseudo-state body equation is declared (aggregator) and populated
    // (populate pass) in the pseudo-state's own table.
    let hsm = translate_ok("x' = 1; if (x > 0) { x' = 0; }");
    let pseudo = hsm.automata().get_all_pseudo_states();
    assert_eq!(pseudo.len(), 1);
    let inner = pseudo[0].variables().borrow().get("x").expect("x");
    assert!(inner.borrow().is_derivative());
    assert_eq!(
        inner
            .borrow()
            .get_right_part()
            .expect("right")
            .tokens()
            .len(),
        1
    );
}

// ---------------------------------------------------------------------------
// Spatial variables and boundaries
// ---------------------------------------------------------------------------

#[test]
fn spatial_var_forms() {
    let hsm = translate_ok("var p[0, 10]; var q[0, 5] apx 3; var r[-1, 2] step 0.5;");
    let table_rc = hsm.variable_table();
    let table = table_rc.borrow();

    let p = table.get("p").expect("p");
    assert!(p.borrow().is_spatial());
    assert_eq!(
        unnamed_value(&p.borrow().val_from().expect("from").borrow()),
        0.0
    );
    assert_eq!(
        unnamed_value(&p.borrow().val_to().expect("to").borrow()),
        10.0
    );

    let q = table.get("q").expect("q");
    assert!(q.borrow().is_sampled_spatial());
    assert_eq!(
        q.borrow().apx_type(),
        Some(ApproximateType::ByNumberOfPieces)
    );
    assert_eq!(
        unnamed_value(&q.borrow().apx_val().expect("apx val").borrow()),
        3.0
    );

    let r = table.get("r").expect("r");
    assert!(r.borrow().is_sampled_spatial());
    assert_eq!(r.borrow().apx_type(), Some(ApproximateType::ByStep));
    assert_eq!(
        unnamed_value(&r.borrow().val_from().expect("from").borrow()),
        -1.0
    );
    assert_eq!(
        unnamed_value(&r.borrow().val_to().expect("to").borrow()),
        2.0
    );
}

#[test]
fn edge_dirichlet_and_neumann() {
    let hsm = translate_ok(
        "var x[0, 1];
         pde D(u, x) = u;
         edge u = 0 on x left;
         edge D(u, x) = 1 on x right;",
    );
    let u_rc = variable(&hsm, "u");
    let borrowed = u_rc.borrow();
    let boundaries = borrowed.boundaries().expect("boundaries");
    assert_eq!(boundaries.len(), 2);
    assert_eq!(
        boundaries[0].condition_type(),
        Some(BoundaryConditionType::Dirichlet)
    );
    assert_eq!(boundaries[0].side(), Some(BoundarySide::Left));
    assert_eq!(
        boundaries[1].condition_type(),
        Some(BoundaryConditionType::Neumann)
    );
    assert_eq!(boundaries[1].side(), Some(BoundarySide::Right));
    assert_eq!(boundaries[1].der_order(), 1);
    assert!(boundaries[1].equation().is_some());
    assert!(boundaries[1].spatial_var().is_some());
}

#[test]
fn edge_unknown_pde_is_collected() {
    let diagnostics = translate_diagnostics("edge u = 0 on x left;");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "error in the definition of boundary conditions. Unknown PDE null"
    );
    assert_eq!(diagnostics[0].row, -1);
}

// ---------------------------------------------------------------------------
// PDE forms
// ---------------------------------------------------------------------------

#[test]
fn pde_keyword_form() {
    let hsm = translate_ok("var x[0, 1]; pde D(u, x) = u;");
    let u = variable(&hsm, "u");
    assert!(u.borrow().is_partial_derivative());
    assert_eq!(u.borrow().spatial_vars().len(), 1);
    assert_eq!(u.borrow().variable_order(&variable(&hsm, "x")), Some(1));
}

#[test]
fn pde_parameter_forms() {
    let hsm = translate_ok(
        "var x[0, 1]; var y[0, 1]; var z[0, 1];
         const k = 4;
         pde 3 * D(u, x) + k * D(u, y) + [2 + 1] * D(u, z) = u;",
    );
    let params = variable(&hsm, "u")
        .borrow()
        .params()
        .expect("params")
        .clone();
    assert_eq!(params.len(), 3);
    // The literal / identifier / bracketed atoms all become `p` constants
    // with the atom expression as the right part.
    for (_, param) in params.iter() {
        assert!(param.borrow().is_const());
        assert!(param.borrow().get_right_part().is_some());
    }
    // The bracketed atom folds: `[2 + 1]` → value 3.
    assert_eq!(
        params.get("z").expect("z param").borrow().value(),
        Some(3.0)
    );
}

#[test]
fn pde_mixed_and_spatial_functions() {
    // Several operands: each contributes its FIRST spatial variable
    // (hsm-core `getFirstSpatialVariable`), so both x and y are registered.
    let hsm = translate_ok("var x[0, 1]; var y[0, 1]; pde D(u, x) + D(u, y) = u;");
    let u = variable(&hsm, "u");
    assert!(u.borrow().is_partial_derivative());
    assert_eq!(u.borrow().spatial_vars().len(), 2);
    // A mixed DD operand registers only its first spatial variable — the
    // same `getFirstSpatialVariable` quirk.
    let hsm = translate_ok("var x[0, 1]; var y[0, 1]; pde DD(u, x, y) = u;");
    assert_eq!(variable(&hsm, "u").borrow().spatial_vars().len(), 1);
}

#[test]
fn ode_with_pde_operand_converts() {
    // The ODE → PDE conversion (ASTTreeTranslator.parse's loop): an ODE
    // whose right part references a PDE operand becomes a PDE equation.
    let hsm = translate_ok("var z[-2, 2]; v' = D(v, z, 3);");
    let v = variable(&hsm, "v");
    assert!(v.borrow().is_partial_derivative());
    // The right part carries the PDE operand token.
    assert!(
        right_part(&hsm, "v")
            .tokens()
            .iter()
            .any(|t| matches!(t, ExpToken::Pde(_)))
    );
    // The initial condition survives the conversion.
    assert!(v.borrow().initial().is_some());
    assert!(hsm.is_pde());
}

// ---------------------------------------------------------------------------
// Macros
// ---------------------------------------------------------------------------

#[test]
fn macro_expansion() {
    let hsm = translate_ok("const c = 2; macro m = c * 3; x' = m + 1;");
    // The macro body is spliced (parenthesized) at use; POLIZ drops the
    // parentheses: `((c * 3) + 1)` → `c 3 * 1 +`.
    assert_eq!(tokens(&hsm, "x"), ["c", "3", "*", "1", "+"]);
}

// ---------------------------------------------------------------------------
// For cycles
// ---------------------------------------------------------------------------

#[test]
fn for_cycle_expansion() {
    let hsm = translate_ok("for i = 1:3 { x[i]' = 1; }");
    let table_rc = hsm.variable_table();
    let table = table_rc.borrow();
    for code in ["x1", "x2", "x3"] {
        let variable = table
            .get(code)
            .unwrap_or_else(|| panic!("missing {}", code));
        assert!(variable.borrow().is_derivative());
    }
}

#[test]
fn for_cycle_intervals_and_points() {
    let hsm = translate_ok("for i = 2:3, 7 { x[i]' = 1; }");
    let table_rc = hsm.variable_table();
    let table = table_rc.borrow();
    assert!(table.get("x2").is_some());
    assert!(table.get("x3").is_some());
    assert!(table.get("x7").is_some());
    assert!(table.get("x1").is_none());
}

#[test]
fn for_cycle_index_unbound_after_loop() {
    // The index binding is removed after the cycle — a later `x[i]` is the
    // missing-index semantic error (pushed twice: aggregator + populate).
    let diagnostics = translate_diagnostics("for i = 1:2 { a[i]' = 1; } b[i]' = 1;");
    assert_eq!(diagnostics.len(), 2);
    for diagnostic in &diagnostics {
        assert_eq!(
            diagnostic.message,
            "The index i does not have the for part."
        );
        assert_eq!(diagnostic.row, -1);
    }
}

#[test]
fn for_cycle_offset_resolution() {
    // `x[i+1]` resolves against the cycle value: y_i references x_{i+1}.
    let hsm = translate_ok(
        "for j = 1:3 { x[j]' = 1; }
         for i = 1:2 { y[i]' = x[i+1]; }",
    );
    // y1 references x2, y2 references x3 (operand codes).
    let operand: String = right_part(&hsm, "y1")
        .tokens()
        .iter()
        .filter_map(|t| match t {
            ExpToken::Operand(o) => o.variable().map(|v| v.borrow().code().to_owned()),
            _ => None,
        })
        .next()
        .expect("operand");
    assert_eq!(operand, "x2");
    let operand: String = right_part(&hsm, "y2")
        .tokens()
        .iter()
        .filter_map(|t| match t {
            ExpToken::Operand(o) => o.variable().map(|v| v.borrow().code().to_owned()),
            _ => None,
        })
        .next()
        .expect("operand");
    assert_eq!(operand, "x3");
}

// ---------------------------------------------------------------------------
// Linear system
// ---------------------------------------------------------------------------

#[test]
fn linear_system_shape() {
    let hsm = translate_ok("var ls a, b; ls a*2 + b*3 = 10;");
    let linear = hsm.linear_system();
    assert_eq!(linear.vars().len(), 2);
    assert_eq!(
        linear
            .get_linear_variable("a")
            .expect("a")
            .borrow()
            .column_index(),
        Some(0)
    );
    assert_eq!(
        linear
            .get_linear_variable("b")
            .expect("b")
            .borrow()
            .column_index(),
        Some(1)
    );
    assert_eq!(linear.equations().len(), 1);
    let equation = linear.equations()[0].borrow();
    assert_eq!(equation.left_part().len(), 2);
    assert!(equation.right_part().is_some());
    // Linear variables also live in the model table (hsm-core `addVar`).
    let table_rc = hsm.variable_table();
    assert!(table_rc.borrow().contain("a"));
}

#[test]
fn linear_equation_without_variables_is_fatal() {
    let diagnostics = translate_diagnostics("ls a*2 = 10;");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].message, "Empty variable list");
}

#[test]
fn linear_columns_must_be_filled_in_order() {
    // hsm-core inserts at the column index — a gap is an
    // IndexOutOfBoundsException (fatal).
    let diagnostics = translate_diagnostics("var ls a, b; ls b*1 + a*2 = 1;");
    assert_eq!(diagnostics.len(), 1);
    assert!(
        diagnostics[0].message.starts_with("Index "),
        "{}",
        diagnostics[0].message
    );
}

// ---------------------------------------------------------------------------
// Settings (parsed, not consumed — parity with the Kotlin translator)
// ---------------------------------------------------------------------------

#[test]
fn settings_change_nothing() {
    let with_settings = translate_ok("start = 0; end = 100; step = 0.1; out a b; a' = 1;");
    let without = translate_ok("a' = 1;");
    assert_eq!(with_settings.out(), without.out());
    assert!(with_settings.out().is_empty());
}

// ---------------------------------------------------------------------------
// Constant-calculation diagnostics (exact CLI messages)
// ---------------------------------------------------------------------------

#[test]
fn const_loop_diagnostic() {
    let diagnostics = translate_diagnostics("const a = a + 1;");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "ошибка при рассчете константы: a  в выражении содержится петля из-за переменной a"
    );
}

#[test]
fn const_non_constant_diagnostic() {
    let diagnostics = translate_diagnostics("const b = x; x' = 1;");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "ошибка при рассчете константы: b  в выражении содержится не константное значение: x"
    );
}

#[test]
fn const_unknown_function_diagnostic() {
    let diagnostics = translate_diagnostics("const a = foo(1);");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "ошибка при рассчете константы: a  I understand function foo"
    );
}

#[test]
fn unknown_operator_diagnostic() {
    let diagnostics = translate_diagnostics("x' = 1 % 2;");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "error during analysis of the right-hand side. unknown operator %"
    );
}

// ---------------------------------------------------------------------------
// Fatal errors (uncaught Kotlin exceptions)
// ---------------------------------------------------------------------------

#[test]
fn undeclared_spatial_variable_is_fatal() {
    let diagnostics = translate_diagnostics("pde D(u, nosuch) = 1;");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].message, "The variable nosuch is not defined");
}

#[test]
fn pde_param_without_coefficient_is_fatal() {
    // `pde 2 * D(u,x) + D(u,y) = 1;` — the second term has no parameter;
    // hsm-core dereferences the absent `pde_param` (NPE, verified against
    // the CLI).
    let diagnostics = translate_diagnostics("var x[0,1]; var y[0,1]; pde 2 * D(u,x) + D(u,y) = 1;");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].message, "NullPointerException");
}
