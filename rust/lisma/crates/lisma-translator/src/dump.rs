//! The canonical structural dump of an [`Hsm`] — the comparison format of
//! the differential test against the Kotlin translator
//! (`tests/differential.rs` + `tests/golden/`), reusable by the backend
//! (Task 07) and the parity tooling (Task 10).
//!
//! The dump is *structural*: it renders every observable field of the IR
//! (variable tables, kinds, right parts, initial conditions, constant
//! values, automaton states/transitions/guards, pseudo states, linear
//! system, output columns) in a fixed text format, with the normalizations
//! the differential comparison needs:
//!
//! - **opaque codes are normalized** — unnamed constants render by value
//!   (`uconst@<hex>`), pseudo states by declaration index (`pseudo:N`);
//! - **maps are dumped sorted by key** — hsm-core's tables/setters/spatial
//!   maps/linear vars are `HashMap`s with arbitrary iteration order, so the
//!   dump sorts (the Kotlin dumper does the same); lists (states,
//!   transitions, pseudo states, boundaries, linear equations, output) keep
//!   their declaration order, which both sides preserve;
//! - **numbers are exact** — `f64` values render as their 16-digit hex bit
//!   pattern (`NaN` for NaN), the only representation that is identical
//!   across the two implementations for equal values;
//! - **expressions render in POLIZ form** (the form both sides store),
//!   token by token; unnamed-constant operands render by value.
//!
//! The dump does NOT capture insertion order of the variable tables —
//! hsm-core's `HashMap` makes that unobservable there; the IR itself keeps
//! insertion order for the backend.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use lisma_hsm::Hsm;
use lisma_hsm::{ApproximateType, BoundaryConditionType, BoundarySide};
use lisma_hsm::{ArityType, ExpPdeOperand, ExpToken, HmExpression, OperatorCode, ParenthesisSide};
use lisma_hsm::{HmVariable, HmVariableKind, HmVariableTable};

/// Renders an [`Hsm`] as the canonical structural dump (see the module docs
/// for the format and the normalizations).
pub fn dump_hsm(hsm: &Hsm) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "HSM-DUMP v1");
    let _ = writeln!(out, "isPDE: {}", hsm.is_pde());
    let init = hsm.automata().init().map(|state| state.code().to_owned());
    let _ = writeln!(out, "initState: {}", init.as_deref().unwrap_or("-"));
    let _ = writeln!(out);

    // Output column list.
    let _ = writeln!(out, "[out]");
    if hsm.out().is_empty() {
        let _ = writeln!(out, "(none)");
    } else {
        let _ = writeln!(out, "{}", hsm.out().join(", "));
    }
    let _ = writeln!(out);

    // Global variable table.
    dump_table(&mut out, "table global", &hsm.variable_table());

    // States (declaration order — LinkedHashMap/insertion order on both
    // sides).
    for (name, state) in hsm.automata().states() {
        let _ = writeln!(out, "[state {}]", name);
        dump_table(&mut out, "  vars", state.variables());
    }

    // Transitions (LinkedHashSet order — deduplicated by (source, target),
    // first added wins, on both sides).
    let _ = writeln!(out, "[transitions]");
    if hsm.automata().transactions().is_empty() {
        let _ = writeln!(out, "(none)");
    }
    for transaction in hsm.automata().transactions() {
        let guard = match transaction.condition() {
            Some(condition) => render_expression(condition),
            None => "null".to_owned(),
        };
        let _ = writeln!(
            out,
            "{} -> {} guard: {}",
            transaction.source().code(),
            transaction.target().code(),
            guard
        );
    }
    let _ = writeln!(out);

    // Pseudo states (LinkedHashSet order; the opaque generated codes are
    // replaced by the declaration index).
    let pseudo_states = hsm.automata().get_all_pseudo_states();
    let _ = writeln!(out, "[pseudo states]");
    if pseudo_states.is_empty() {
        let _ = writeln!(out, "(none)");
    }
    for (index, pseudo) in pseudo_states.iter().enumerate() {
        let condition = match pseudo.condition() {
            Some(condition) => render_expression(&condition),
            None => "null".to_owned(),
        };
        let _ = writeln!(out, "pseudo:{} condition: {}", index, condition);
        dump_table(&mut out, "  vars", pseudo.variables());
    }
    let _ = writeln!(out);

    // Linear system (vars sorted by name — HashMap on both sides; equations
    // in declaration order).
    let _ = writeln!(out, "[linear]");
    if hsm.linear_system().vars().is_empty() && hsm.linear_system().equations().is_empty() {
        let _ = writeln!(out, "(none)");
    }
    let mut vars: Vec<_> = hsm.linear_system().vars().iter().collect::<Vec<_>>();
    vars.sort_by_key(|(left, _)| *left);
    for (name, variable) in vars {
        let column = variable
            .borrow()
            .column_index()
            .map(|index| index.to_string())
            .unwrap_or_else(|| "-".to_owned());
        let _ = writeln!(out, "var {} col: {}", name, column);
    }
    for (index, equation) in hsm.linear_system().equations().iter().enumerate() {
        let equation = equation.borrow();
        let left: Vec<String> = equation.left_part().iter().map(render_expression).collect();
        let right = equation
            .right_part()
            .map(render_expression)
            .unwrap_or_else(|| "null".to_owned());
        let _ = writeln!(out, "eq {}: lhs [{}] rhs {}", index, left.join(", "), right);
    }

    out
}

/// Dumps one variable table, variables sorted by their normalized key
/// (code; unnamed constants normalize to `uconst@<hex-value>` so the sort
/// is deterministic despite the random generated codes).
fn dump_table(out: &mut String, header: &str, table: &Rc<RefCell<HmVariableTable>>) {
    let _ = writeln!(out, "[{}]", header);
    let borrowed = table.borrow();
    let mut variables: Vec<_> = borrowed.variables();
    variables.sort_by(|left, right| {
        normalized_key(left)
            .cmp(&normalized_key(right))
            .then_with(|| {
                // Equal keys (two unnamed constants with the same value) render
                // identical lines, so the tie order is unobservable.
                render_variable(left).cmp(&render_variable(right))
            })
    });
    if variables.is_empty() {
        let _ = writeln!(out, "  (none)");
    }
    for variable in variables {
        let _ = writeln!(
            out,
            "  var {} {}",
            normalized_key(&variable),
            render_variable(&variable)
        );
    }
    // Setters (sorted by key — HashMap on both sides).
    let mut setters: Vec<_> = borrowed.setters().iter().collect::<Vec<_>>();
    setters.sort_by_key(|(left, _)| *left);
    for (key, expression) in setters {
        let _ = writeln!(out, "  setter {} = {}", key, render_expression(expression));
    }
}

/// The dump key of a variable: its code, or `uconst@<hex>` for unnamed
/// constants (whose generated codes are random per run).
fn normalized_key(variable: &Rc<RefCell<HmVariable>>) -> String {
    let borrowed = variable.borrow();
    match borrowed.kind() {
        HmVariableKind::UnnamedConstant { value } => format!("uconst@{}", fmt_f64(*value)),
        _ => borrowed.code().to_owned(),
    }
}

/// The kind line of a variable — kind name plus every observable field.
fn render_variable(variable: &Rc<RefCell<HmVariable>>) -> String {
    let borrowed = variable.borrow();
    match borrowed.kind() {
        HmVariableKind::Plain => "plain".to_owned(),
        HmVariableKind::Equation { right_part } => {
            format!("alg right={}", render_right_part(right_part))
        }
        HmVariableKind::Derivative {
            right_part,
            initial,
        } => format!(
            "ode right={} initial={}",
            render_right_part(right_part),
            render_initial(initial)
        ),
        HmVariableKind::PartialDerivative {
            right_part,
            initial,
            boundaries,
            spatial_vars,
            params,
        } => {
            // spatial_vars / params are HashMap-keyed in hsm-core — sorted.
            let mut spatial: Vec<_> = spatial_vars.iter().collect::<Vec<_>>();
            spatial.sort_by_key(|(left, _)| *left);
            let spatial: Vec<String> = spatial
                .iter()
                .map(|(code, (_, order))| format!("{}:{}", code, order))
                .collect();
            let mut params: Vec<_> = params.iter().collect::<Vec<_>>();
            params.sort_by_key(|(left, _)| *left);
            let params: Vec<String> = params
                .iter()
                .map(|(code, param)| {
                    let param = param.borrow();
                    let right = param
                        .right_part()
                        .map(render_expression)
                        .unwrap_or_else(|| "-".to_owned());
                    let value = param.value().map(fmt_f64).unwrap_or_else(|| "-".to_owned());
                    format!("{}[right={},value={}]", code, right, value)
                })
                .collect();
            let boundaries: Vec<String> = boundaries.iter().map(render_boundary).collect();
            format!(
                "pde right={} initial={} spatial=[{}] params=[{}] bounds=[{}]",
                render_right_part(right_part),
                render_initial(initial),
                spatial.join(","),
                params.join(","),
                boundaries.join(",")
            )
        }
        HmVariableKind::Algebraic { right_part } => {
            format!("alg right={}", render_right_part(right_part))
        }
        HmVariableKind::Constant { .. } => {
            let value = borrowed
                .value()
                .map(fmt_f64)
                .unwrap_or_else(|| "-".to_owned());
            let right = borrowed
                .right_part()
                .map(render_expression)
                .unwrap_or_else(|| "-".to_owned());
            format!("const value={} right={}", value, right)
        }
        HmVariableKind::UnnamedConstant { value } => format!("uconst value={}", fmt_f64(*value)),
        HmVariableKind::Spatial { val_from, val_to } => format!(
            "spatial from={} to={}",
            render_bound_const(val_from.as_ref()),
            render_bound_const(val_to.as_ref())
        ),
        HmVariableKind::SampledSpatial {
            val_from,
            val_to,
            apx_type,
            apx_val,
        } => format!(
            "sspatial from={} to={} apxType={} apxVal={}",
            render_bound_const(val_from.as_ref()),
            render_bound_const(val_to.as_ref()),
            match apx_type {
                Some(ApproximateType::ByStep) => "byStep".to_owned(),
                Some(ApproximateType::ByNumberOfPieces) => "byPieces".to_owned(),
                None => "-".to_owned(),
            },
            render_bound_const(apx_val.as_ref())
        ),
        HmVariableKind::Linear { column_index } => format!(
            "linear col={}",
            column_index
                .map(|index| index.to_string())
                .unwrap_or_else(|| "-".to_owned())
        ),
    }
}

fn render_right_part(right_part: &Option<Box<HmExpression>>) -> String {
    match right_part {
        Some(right) => render_expression(right),
        None => "null".to_owned(),
    }
}

/// The initial condition of a derivative equation: an `HMConst` handle
/// (unnamed constants render by value; named ones by code with their
/// right part and calculated value).
fn render_initial(initial: &Option<Rc<RefCell<HmVariable>>>) -> String {
    match initial {
        None => "null".to_owned(),
        Some(initial) => {
            let borrowed = initial.borrow();
            if borrowed.is_unnamed_const() {
                let value = borrowed
                    .value()
                    .map(fmt_f64)
                    .unwrap_or_else(|| "-".to_owned());
                format!("value={}", value)
            } else {
                let right = borrowed
                    .right_part()
                    .map(render_expression)
                    .unwrap_or_else(|| "-".to_owned());
                let value = borrowed
                    .value()
                    .map(fmt_f64)
                    .unwrap_or_else(|| "-".to_owned());
                format!("code={} right={} value={}", borrowed.code(), right, value)
            }
        }
    }
}

fn render_bound_const(variable: Option<&Rc<RefCell<HmVariable>>>) -> String {
    match variable {
        None => "-".to_owned(),
        Some(variable) => match variable.borrow().value() {
            Some(value) => fmt_f64(value),
            None => "-".to_owned(),
        },
    }
}

fn render_boundary(boundary: &lisma_hsm::HmBoundaryCondition) -> String {
    let condition_type = match boundary.condition_type() {
        Some(BoundaryConditionType::Dirichlet) => "DIRICHLET",
        Some(BoundaryConditionType::Neumann) => "NEUMANN",
        None => "-",
    };
    let side = match boundary.side() {
        Some(BoundarySide::Left) => "left",
        Some(BoundarySide::Right) => "right",
        Some(BoundarySide::Both) => "both",
        None => "-",
    };
    let value = boundary
        .value()
        .map(render_expression)
        .unwrap_or_else(|| "-".to_owned());
    let spatial = boundary
        .spatial_var()
        .map(|variable| variable.borrow().code().to_owned())
        .unwrap_or_else(|| "-".to_owned());
    let equation = boundary
        .equation()
        .map(|variable| variable.borrow().code().to_owned())
        .unwrap_or_else(|| "-".to_owned());
    format!(
        "[type={} der={} side={} spatial={} eq={} value={}]",
        condition_type,
        boundary.der_order(),
        side,
        spatial,
        equation,
        value
    )
}

/// Renders one expression (POLIZ tokens, space-separated).
fn render_expression(expression: &HmExpression) -> String {
    let mut out = String::new();
    for (index, token) in expression.tokens().iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        render_token(&mut out, token);
    }
    out
}

fn render_token(out: &mut String, token: &ExpToken) {
    match token {
        ExpToken::Operand(operand) => match operand.variable() {
            None => out.push_str("null"),
            Some(variable) => {
                let borrowed = variable.borrow();
                if let HmVariableKind::UnnamedConstant { value } = borrowed.kind() {
                    let _ = write!(out, "{}", fmt_f64(*value));
                } else {
                    out.push_str(borrowed.code());
                }
            }
        },
        ExpToken::Operator(operator) => {
            let symbol = match operator.code() {
                OperatorCode::Addition => "+",
                OperatorCode::Subtraction => "-",
                OperatorCode::Multiplication => "*",
                OperatorCode::Division => "/",
                OperatorCode::Involution => "^",
                OperatorCode::GreaterThan => ">",
                OperatorCode::LessThan => "<",
                OperatorCode::GreaterOrEqual => ">=",
                OperatorCode::LessOrEqual => "<=",
                OperatorCode::Equal => "==",
                OperatorCode::NotEqual => "!=",
                OperatorCode::And => "and",
                OperatorCode::Or => "or",
                OperatorCode::Not => "!",
            };
            if operator.arity() == ArityType::Unary {
                let _ = write!(out, "un{}", symbol);
            } else {
                out.push_str(symbol);
            }
        }
        ExpToken::Function(function) => {
            let _ = write!(out, "{}(", function.name());
            for (index, arg) in function.args().iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&render_expression(arg));
            }
            out.push(')');
        }
        ExpToken::Pde(operand) => {
            out.push_str(&render_pde_operand(operand));
        }
        ExpToken::Parenthesis(ParenthesisSide::Open) => out.push('('),
        ExpToken::Parenthesis(ParenthesisSide::Close) => out.push(')'),
    }
}

/// Renders a PDE operand in its `D(u, x [, n])` / `DD(u, x, y [, n])` form;
/// sampled spatial variables (FDM-stage data, absent after translation)
/// render as `s(code)`.
fn render_pde_operand(operand: &ExpPdeOperand) -> String {
    let unknown = operand.variable().borrow().code().to_owned();
    let first = operand.first_spatial_variable();
    let second = operand.second_spatial_variable();
    let order = operand.order().map(|order| order.value()).unwrap_or(1);
    let mut out = String::new();
    match (first, second) {
        (Some(first), Some(second)) => {
            let _ = write!(
                out,
                "DD({},{},{})",
                unknown,
                render_spatial(first),
                render_spatial(second)
            );
        }
        (Some(first), None) => {
            let _ = write!(out, "D({},{})", unknown, render_spatial(first));
        }
        (None, _) => out.push_str(&unknown),
    }
    if order != 1 {
        let _ = write!(out, ",{}", order);
    }
    if let Some(sampled) = operand.sampled_first_spatial_var() {
        let _ = write!(out, ",s({})", sampled.borrow().code());
    }
    if let Some(sampled) = operand.sampled_second_spatial_var() {
        let _ = write!(out, ",s({})", sampled.borrow().code());
    }
    out
}

fn render_spatial(variable: &Rc<RefCell<HmVariable>>) -> String {
    variable.borrow().code().to_owned()
}

/// The exact, implementation-independent rendering of an `f64`: the 16-digit
/// hex bit pattern (or `NaN`). The Kotlin dumper mirrors this with
/// `Double.doubleToLongBits`, so equal values render identically and
/// differing values (including `-0.0` vs `0.0`) never collapse.
fn fmt_f64(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_owned()
    } else {
        format!("{:016x}", value.to_bits())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_model_dump_shape() {
        let hsm = Hsm::new();
        let dump = dump_hsm(&hsm);
        assert!(dump.starts_with("HSM-DUMP v1\nisPDE: false\ninitState: init\n"));
        assert!(dump.contains("[out]\n(none)"));
        // The TIME' = 1 injection is not part of Hsm::new; a translated
        // model gets it (see translate.rs).
    }

    #[test]
    fn unnamed_constants_render_by_value() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        let dump = dump_hsm(&hsm);
        // TIME' = 1 with initial 0: the hex bits of 1.0 and 0.0.
        assert!(dump.contains("ode right=3ff0000000000000 initial=value=0000000000000000"));
        // The dump is deterministic across two calls.
        assert_eq!(dump, dump_hsm(&hsm));
    }
}
