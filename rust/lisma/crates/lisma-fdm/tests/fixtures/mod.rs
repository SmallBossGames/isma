//! PDE fixtures mirroring the Kotlin differential driver
//! (`/tmp/fdm-driver/Fixtures.java`), plus the corpus `ozone` model run
//! through the real front-end chain (parse → translate). The hand-built
//! fixtures construct the IR directly; object-sharing patterns follow the
//! real pipeline:
//!
//! - operands reference the exact table objects (what the heal phase expects);
//! - spatial bounds (`val_from`/`val_to`) are unnamed constants that live in
//!   the table (as `VariableTableAggregatorVisitor.visitSpatial_var` does);
//! - `apx_val` is an unnamed constant NOT in the table;
//! - constants carry both a right part and a computed value where the real
//!   `CalcConstVisitor` would have computed one; constants whose right part
//!   references a spatial variable stay uncalculated (value `None`).
//!
//! Declaration order is irrelevant to the conversion: the reference iterates
//! its `HashMap`-backed variable table, and the converter replays that order
//! ([`lisma_fdm`'s `java_hash_order` replica]). The two-spatial-variable
//! fixture therefore declares its spatial variables in the corpus `ozone`
//! order — `z` before `x` — while the reference driver declares `x` before
//! `z`; the frozen goldens (from the reference) must match either way, which
//! pins the order-independence.

use std::cell::RefCell;
use std::rc::Rc;

use lisma_hsm::{
    ApproximateType, BoundaryConditionType, BoundarySide, ExpFunctionOperand, ExpOperand,
    ExpOperator, ExpPdeOperand, ExpToken, ExpressionKind, HmBoundaryCondition, HmExpression,
    HmVariable, HmVariableTable, Hsm, PdeOrder,
};

pub const FIXTURES: [&str; 6] = [
    "heat_dirichlet",
    "heat_neumann",
    "advection",
    "coupled",
    "ozone2d",
    "ozone",
];

pub fn build(name: &str) -> Hsm {
    match name {
        "heat_dirichlet" => heat_dirichlet(),
        "heat_neumann" => heat_neumann(),
        "advection" => advection(),
        "coupled" => coupled(),
        "ozone2d" => ozone2d(),
        "ozone" => corpus_ozone(),
        other => panic!("unknown fixture: {other}"),
    }
}

/// The corpus `ozone` model (`e2e-tests/models/ozone.lisma` — the only PDE
/// model in the corpus, and the one with two spatial variables) through the
/// real front-end chain: parse → translate. The goldens freeze the Kotlin
/// reference driver's dumps of both stages (`/tmp/t07/driver/OzoneFdmDump.java`
/// builds the same chain), so this fixture pins the corpus model that
/// exposed the two-spatial-variable grid-axis gap.
fn corpus_ozone() -> Hsm {
    let path = models_dir()
        .expect("e2e-tests/models not found above the crate")
        .join("ozone.lisma");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    let ast = lisma_parser::parse(&source).unwrap_or_else(|errors| {
        panic!(
            "parsing ozone.lisma:\n{}",
            errors
                .iter()
                .map(|e| e.render())
                .collect::<Vec<_>>()
                .join("\n")
        )
    });
    lisma_translator::translate(ast).unwrap_or_else(|errors| {
        panic!(
            "translating ozone.lisma:\n{}",
            errors
                .iter()
                .map(|e| e.render())
                .collect::<Vec<_>>()
                .join("\n")
        )
    })
}

/// Whether the corpus models (`e2e-tests/models`) are reachable — the
/// corpus-`ozone` fixture needs them; the differential harness skips it
/// gracefully when they are absent (the backend differential's pattern).
pub fn has_corpus() -> bool {
    models_dir().is_some()
}

/// Walks up from the crate directory looking for `e2e-tests/models`.
fn models_dir() -> Option<std::path::PathBuf> {
    let mut dir = Some(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    while let Some(current) = dir {
        let models = current.join("e2e-tests").join("models");
        if models.is_dir() {
            return Some(models);
        }
        dir = current.parent().map(|parent| parent.to_path_buf());
    }
    None
}

// ----------------------------------------------------------------------
// helpers
// ----------------------------------------------------------------------

type Handle = Rc<RefCell<HmVariable>>;

fn poliz(tokens: Vec<ExpToken>) -> HmExpression {
    let mut expression = HmExpression::new();
    expression.set_kind(ExpressionKind::Poliz);
    for token in tokens {
        expression.add(token);
    }
    expression
}

fn operand(variable: &Handle) -> ExpToken {
    ExpToken::Operand(ExpOperand::new(Some(Rc::clone(variable))))
}

/// Token-level `HmExpression::add_unnamed_const`: an operand wrapping a
/// fresh unnamed constant (the same shape the Kotlin fixtures build with
/// `addUnnamedConst`).
fn operand_const(value: f64) -> ExpToken {
    ExpToken::Operand(ExpOperand::new(Some(Rc::new(RefCell::new(
        HmVariable::unnamed_const(value),
    )))))
}

fn const_var(table: &Rc<RefCell<HmVariableTable>>, code: &str, value: f64) -> Handle {
    let mut constant = HmVariable::constant(code);
    constant.set_right_part(HmExpression::const_expr(value));
    constant.set_value(value);
    let handle = Rc::new(RefCell::new(constant));
    table.borrow_mut().add(Rc::clone(&handle));
    handle
}

/// Mirrors `VariableTableAggregatorVisitor.visitSpatial_var`: the bounds are
/// unnamed constants added to the table, `apx_val` is not.
fn sampled(
    table: &Rc<RefCell<HmVariableTable>>,
    code: &str,
    apx_type: ApproximateType,
    from: f64,
    to: f64,
    apx_val: f64,
) -> Handle {
    let val_from = Rc::new(RefCell::new(HmVariable::unnamed_const(from)));
    let val_to = Rc::new(RefCell::new(HmVariable::unnamed_const(to)));
    table.borrow_mut().add(Rc::clone(&val_from));
    table.borrow_mut().add(Rc::clone(&val_to));
    let mut variable = HmVariable::sampled_spatial();
    variable.set_code(code);
    variable.set_apx_type(apx_type);
    variable.set_apx_val(Some(Rc::new(RefCell::new(HmVariable::unnamed_const(
        apx_val,
    )))));
    variable.set_val_from(Some(Rc::clone(&val_from)));
    variable.set_val_to(Some(Rc::clone(&val_to)));
    let handle = Rc::new(RefCell::new(variable));
    table.borrow_mut().add(Rc::clone(&handle));
    handle
}

fn pde_op(pde: &Handle, x: &Handle, order: PdeOrder) -> ExpToken {
    let mut operand = ExpPdeOperand::new(Rc::clone(pde));
    operand.set_first_spatial_variable(Some(Rc::clone(x)));
    operand.set_order(Some(order));
    ExpToken::Pde(operand)
}

fn bound(
    side: BoundarySide,
    x: &Handle,
    der_order: usize,
    condition_type: BoundaryConditionType,
    value: HmExpression,
) -> HmBoundaryCondition {
    let mut boundary = HmBoundaryCondition::new();
    boundary.set_side(side);
    boundary.set_spatial_var(Some(Rc::clone(x)));
    boundary.set_der_order(der_order);
    boundary.set_condition_type(condition_type);
    boundary.set_value(value);
    boundary
}

fn unnamed_value(value: f64) -> HmExpression {
    let mut expression = HmExpression::new();
    expression.set_kind(ExpressionKind::Poliz);
    expression.add_unnamed_const(value);
    expression
}

/// Builds `prefix * fn(name)(args)` (or just `fn(name)(args)` when
/// `prefix` is `None`) as a poliz expression — mirrors the Kotlin
/// `Fixtures.coupled` construction of `Kv` / `C1(t0)`.
fn function_expression(name: &str, args: Vec<HmExpression>, prefix: Option<f64>) -> HmExpression {
    let mut expression = HmExpression::new();
    expression.set_kind(ExpressionKind::Poliz);
    if let Some(value) = prefix {
        expression.add_unnamed_const(value);
    }
    let mut function = ExpFunctionOperand::new(name);
    for argument in args {
        function.add_arg_expression(argument);
    }
    expression.add(ExpToken::Function(function));
    if prefix.is_some() {
        expression.add(ExpToken::Operator(ExpOperator::mult()));
    }
    expression
}

// ----------------------------------------------------------------------
// fixtures
// ----------------------------------------------------------------------

/// 1-D heat equation with Dirichlet BC on both sides:
/// `T' = (a * D(T, x, 2)) / pxc`, `x[0,1] ByNumberOfPieces 5`,
/// `T(t0) = 323`, `T = 323` on both sides.
fn heat_dirichlet() -> Hsm {
    let mut model = Hsm::new();
    let table = model.variable_table();

    let x = sampled(
        &table,
        "x",
        ApproximateType::ByNumberOfPieces,
        0.0,
        1.0,
        5.0,
    );
    let pxc = const_var(&table, "pxc", 1.0);
    let a = const_var(&table, "a", 1.0);
    let three_twenty_three = const_var(&table, "three_twenty_three", 323.0);

    let mut temperature = HmVariable::partial_derivative("T");
    temperature.add_spatial_var(&x, 2);
    let t = Rc::new(RefCell::new(temperature));
    table.borrow_mut().add(Rc::clone(&t));

    // T' = (a * D(T, x, 2)) / pxc
    t.borrow_mut().set_right_part(poliz(vec![
        operand(&a),
        pde_op(&t, &x, PdeOrder::Two),
        ExpToken::Operator(ExpOperator::mult()),
        operand(&pxc),
        ExpToken::Operator(ExpOperator::div()),
    ]));

    // T(t0) = 323
    let mut initial = HmVariable::constant("T@init_cond");
    initial.set_right_part(poliz(vec![operand(&three_twenty_three)]));
    initial.set_value(323.0);
    t.borrow_mut()
        .set_initial(Some(Rc::new(RefCell::new(initial))));

    // T = 323 on both sides
    t.borrow_mut().add_bound(bound(
        BoundarySide::Both,
        &x,
        0,
        BoundaryConditionType::Dirichlet,
        poliz(vec![operand(&three_twenty_three)]),
    ));

    model.init_time_equation(0.0);
    model
}

/// 1-D heat equation, mixed BCs:
/// `T' = (a * D(T, x, 2)) / pxc`, `x[0,1] ByStep 0.25`, `T(t0) = 323`,
/// LEFT: `T = 323` (Dirichlet), RIGHT: `D(T, x) = 5` (Neumann).
fn heat_neumann() -> Hsm {
    let mut model = Hsm::new();
    let table = model.variable_table();

    let x = sampled(&table, "x", ApproximateType::ByStep, 0.0, 1.0, 0.25);
    let pxc = const_var(&table, "pxc", 1.0);
    let a = const_var(&table, "a", 1.0);
    let three_twenty_three = const_var(&table, "three_twenty_three", 323.0);

    let mut temperature = HmVariable::partial_derivative("T");
    temperature.add_spatial_var(&x, 2);
    let t = Rc::new(RefCell::new(temperature));
    table.borrow_mut().add(Rc::clone(&t));

    t.borrow_mut().set_right_part(poliz(vec![
        operand(&a),
        pde_op(&t, &x, PdeOrder::Two),
        ExpToken::Operator(ExpOperator::mult()),
        operand(&pxc),
        ExpToken::Operator(ExpOperator::div()),
    ]));

    let mut initial = HmVariable::constant("T@init_cond");
    initial.set_right_part(poliz(vec![operand(&three_twenty_three)]));
    initial.set_value(323.0);
    t.borrow_mut()
        .set_initial(Some(Rc::new(RefCell::new(initial))));

    t.borrow_mut().add_bound(bound(
        BoundarySide::Left,
        &x,
        0,
        BoundaryConditionType::Dirichlet,
        poliz(vec![operand(&three_twenty_three)]),
    ));
    t.borrow_mut().add_bound(bound(
        BoundarySide::Right,
        &x,
        1,
        BoundaryConditionType::Neumann,
        unnamed_value(5.0),
    ));

    model.init_time_equation(0.0);
    model
}

/// 1-D advection, first-order stencil:
/// `u' = c * D(u, x)`, `x[0,1] ByStep 0.25`,
/// `u(t0) = 10 + x` (spatial reference -> uncalculated), `u = 0` on both sides.
fn advection() -> Hsm {
    let mut model = Hsm::new();
    let table = model.variable_table();

    let x = sampled(&table, "x", ApproximateType::ByStep, 0.0, 1.0, 0.25);
    let c = const_var(&table, "c", 1.5);
    let ten = const_var(&table, "ten", 10.0);

    let mut u_var = HmVariable::partial_derivative("u");
    u_var.add_spatial_var(&x, 1);
    let u = Rc::new(RefCell::new(u_var));
    table.borrow_mut().add(Rc::clone(&u));

    u.borrow_mut().set_right_part(poliz(vec![
        operand(&c),
        pde_op(&u, &x, PdeOrder::One),
        ExpToken::Operator(ExpOperator::mult()),
    ]));

    // u(t0) = 10 + x — value stays `None`: the real CalcConstVisitor cannot
    // compute a value while the right part references a spatial variable.
    let mut initial = HmVariable::constant("u@init_cond");
    initial.set_right_part(poliz(vec![
        operand(&ten),
        operand(&x),
        ExpToken::Operator(ExpOperator::add()),
    ]));
    u.borrow_mut()
        .set_initial(Some(Rc::new(RefCell::new(initial))));

    u.borrow_mut().add_bound(bound(
        BoundarySide::Both,
        &x,
        0,
        BoundaryConditionType::Dirichlet,
        unnamed_value(0.0),
    ));

    model.init_time_equation(0.0);
    model
}

/// Coupled system with passive closure and a function operand:
/// `C1' = Kh * D(C1, x, 2) + R1`, `R1 = 2 - k1 * C1`,
/// `Kv = 1e-8 * exp(x / 5)` (algebraic referencing the spatial var ->
/// passive approximation), `x[0,20] ByStep 5`, `C1(t0) = sqrt(1 + x*x)`,
/// `C1 = 0` on both sides.
fn coupled() -> Hsm {
    let mut model = Hsm::new();
    let table = model.variable_table();

    let x = sampled(&table, "x", ApproximateType::ByStep, 0.0, 20.0, 5.0);
    let kh = const_var(&table, "Kh", 4e-6);
    let k1 = const_var(&table, "k1", 0.5);

    let r1 = Rc::new(RefCell::new(HmVariable::algebraic("R1")));
    table.borrow_mut().add(Rc::clone(&r1));
    let kv = Rc::new(RefCell::new(HmVariable::algebraic("Kv")));
    table.borrow_mut().add(Rc::clone(&kv));

    let mut c1_var = HmVariable::partial_derivative("C1");
    c1_var.add_spatial_var(&x, 2);
    let c1 = Rc::new(RefCell::new(c1_var));
    table.borrow_mut().add(Rc::clone(&c1));

    // C1' = Kh * D(C1, x, 2) + R1
    c1.borrow_mut().set_right_part(poliz(vec![
        operand(&kh),
        pde_op(&c1, &x, PdeOrder::Two),
        ExpToken::Operator(ExpOperator::mult()),
        operand(&r1),
        ExpToken::Operator(ExpOperator::add()),
    ]));

    // R1 = 2 - k1 * C1
    r1.borrow_mut().set_right_part(poliz(vec![
        operand_const(2.0),
        operand(&k1),
        operand(&c1),
        ExpToken::Operator(ExpOperator::mult()),
        ExpToken::Operator(ExpOperator::sub()),
    ]));

    // Kv = 1e-8 * exp(x / 5)
    let x_div_five = poliz(vec![
        operand(&x),
        operand_const(5.0),
        ExpToken::Operator(ExpOperator::div()),
    ]);
    kv.borrow_mut()
        .set_right_part(function_expression("exp", vec![x_div_five], Some(1e-8)));

    // C1(t0) = sqrt(1 + x * x)
    let one_plus_x_x = poliz(vec![
        operand_const(1.0),
        operand(&x),
        operand(&x),
        ExpToken::Operator(ExpOperator::mult()),
        ExpToken::Operator(ExpOperator::add()),
    ]);
    let mut initial = HmVariable::constant("C1@init_cond");
    initial.set_right_part(function_expression("sqrt", vec![one_plus_x_x], None));
    c1.borrow_mut()
        .set_initial(Some(Rc::new(RefCell::new(initial))));

    c1.borrow_mut().add_bound(bound(
        BoundarySide::Both,
        &x,
        0,
        BoundaryConditionType::Dirichlet,
        unnamed_value(0.0),
    ));

    model.init_time_equation(0.0);
    model
}

/// Two sampled spatial variables (the real ozone shape): C1 and C2 are
/// differentiated over x only, but z is sampled too, so the grid is replicated
/// over both. `x[0,20] ByStep 5`, `z[30,50] ByStep 5`,
/// `C1(t0) = 1`, `C2(t0) = 2`, `C1 = 0` / `C2 = 0` on x both sides.
///
/// The spatial variables are declared in the corpus `ozone` order (`z` before
/// `x`) — opposite to the reference driver's declaration — pinning that the
/// `___apx` name components follow the reference's `HashMap` key order, not
/// the declaration order.
fn ozone2d() -> Hsm {
    let mut model = Hsm::new();
    let table = model.variable_table();

    // Corpus ozone declares `z` first; the reference driver declares `x`
    // first. The converter replays the reference's `HashMap` key order, so
    // the frozen goldens match regardless (see the module doc).
    // Sampled but not differentiated (the real ozone shape) — still replicated.
    let _z = sampled(&table, "z", ApproximateType::ByStep, 30.0, 50.0, 5.0);
    let x = sampled(&table, "x", ApproximateType::ByStep, 0.0, 20.0, 5.0);
    let kh = const_var(&table, "Kh", 4e-6);
    let k1 = const_var(&table, "k1", 0.5);
    let k2 = const_var(&table, "k2", 0.25);

    let r1 = Rc::new(RefCell::new(HmVariable::algebraic("R1")));
    table.borrow_mut().add(Rc::clone(&r1));
    let r2 = Rc::new(RefCell::new(HmVariable::algebraic("R2")));
    table.borrow_mut().add(Rc::clone(&r2));

    let mut c1_var = HmVariable::partial_derivative("C1");
    c1_var.add_spatial_var(&x, 2);
    let c1 = Rc::new(RefCell::new(c1_var));
    table.borrow_mut().add(Rc::clone(&c1));
    let mut c2_var = HmVariable::partial_derivative("C2");
    c2_var.add_spatial_var(&x, 2);
    let c2 = Rc::new(RefCell::new(c2_var));
    table.borrow_mut().add(Rc::clone(&c2));

    c1.borrow_mut().set_right_part(poliz(vec![
        operand(&kh),
        pde_op(&c1, &x, PdeOrder::Two),
        ExpToken::Operator(ExpOperator::mult()),
        operand(&r1),
        ExpToken::Operator(ExpOperator::add()),
    ]));
    c2.borrow_mut().set_right_part(poliz(vec![
        operand(&kh),
        pde_op(&c2, &x, PdeOrder::Two),
        ExpToken::Operator(ExpOperator::mult()),
        operand(&r2),
        ExpToken::Operator(ExpOperator::add()),
    ]));

    r1.borrow_mut().set_right_part(poliz(vec![
        operand_const(2.0),
        operand(&k1),
        operand(&c1),
        ExpToken::Operator(ExpOperator::mult()),
        ExpToken::Operator(ExpOperator::sub()),
    ]));
    r2.borrow_mut().set_right_part(poliz(vec![
        operand_const(3.0),
        operand(&k2),
        operand(&c2),
        ExpToken::Operator(ExpOperator::mult()),
        ExpToken::Operator(ExpOperator::sub()),
    ]));

    let mut c1_initial = HmVariable::constant("C1@init_cond");
    c1_initial.set_right_part(HmExpression::const_expr(1.0));
    c1_initial.set_value(1.0);
    c1.borrow_mut()
        .set_initial(Some(Rc::new(RefCell::new(c1_initial))));
    let mut c2_initial = HmVariable::constant("C2@init_cond");
    c2_initial.set_right_part(HmExpression::const_expr(2.0));
    c2_initial.set_value(2.0);
    c2.borrow_mut()
        .set_initial(Some(Rc::new(RefCell::new(c2_initial))));

    c1.borrow_mut().add_bound(bound(
        BoundarySide::Both,
        &x,
        0,
        BoundaryConditionType::Dirichlet,
        unnamed_value(0.0),
    ));
    c2.borrow_mut().add_bound(bound(
        BoundarySide::Both,
        &x,
        0,
        BoundaryConditionType::Dirichlet,
        unnamed_value(0.0),
    ));

    model.init_time_equation(0.0);
    model
}
