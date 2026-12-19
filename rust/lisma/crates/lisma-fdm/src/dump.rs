//! Canonical structural dump of an HSM variable table — the differential
//! format shared with the Kotlin reference driver.
//!
//! The format is line-based and deliberately order-sensitive so two
//! implementations can be compared byte-for-byte:
//!
//! ```text
//! VAR <code>
//! kind: <kind>
//! rp: <infix|poliz> <tokens…>          # equation kinds (stored right part)
//! value: <float|none>                  # named constants
//! spatial: <code>:<order> …            # partial derivatives
//! params: <code>:<code> …              # partial derivatives
//! bound: side <…> var <…> order <n> type <…> value <expr|none>
//! initial: <kind> <code> value <float|none>
//! initial_rp: <infix|poliz> <tokens…>  # polymorphic right part of the initial
//! apx: <BY_STEP|BY_NUMBER_OF_PIECES|none> <code|none> value <float|none>
//! from: <code|none> value <float|none>
//! to: <code|none> value <float|none>
//! column: <n|none>                     # linear variables
//! ```
//!
//! Expression tokens render as `v:<code>` (named operand), `c:<float>`
//! (unnamed constant), `vnone` (null operand), `op:<symbol>`,
//! `fn:<name>[( <tokens>)( <tokens>)…]`, `pde v:<code> s1:<code|none>
//! s2:<code|none> o:<n|none>`, `(`, `)`.
//!
//! Determinism notes (mirror the crate README):
//! - variables are dumped sorted by code (byte order);
//! - unnamed constants are skipped entirely — their codes are UUIDs, in the
//!   input they are spatial `val_from`/`val_to` components captured inline by
//!   the `from:`/`to:`/`apx:` lines, and after conversion the reference
//!   converter leaves orphaned ones behind;
//! - floats render as shortest round-trip decimal without trailing zeros
//!   (Rust's `f64` `Display`; the Kotlin driver uses
//!   `BigDecimal.valueOf().stripTrailingZeros().toPlainString()` — equal for
//!   every fixture value; `-0.0` is never produced).

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use lisma_hsm::{
    ApproximateType, BoundaryConditionType, BoundarySide, ExpPdeOperand, ExpToken, ExpressionKind,
    HmExpression, HmVariable, HmVariableKind, HmVariableTable, ParenthesisSide,
};

/// Dumps every variable of `table` (except unnamed constants) in code order.
pub fn dump(table: &HmVariableTable) -> String {
    let mut vars: Vec<Rc<RefCell<HmVariable>>> = table.variables();
    vars.sort_by(|a, b| a.borrow().code().cmp(b.borrow().code()));

    let mut out = String::new();
    for variable in &vars {
        if variable.borrow().is_unnamed_const() {
            continue;
        }
        let _ = writeln!(out, "VAR {}", norm(variable.borrow().code()));
        dump_var(&mut out, variable);
    }
    out
}

fn norm(code: &str) -> &str {
    if code.starts_with("unnamed_const") {
        "<unnamed_const>"
    } else {
        code
    }
}

fn dump_var(out: &mut String, variable: &Rc<RefCell<HmVariable>>) {
    let variable = variable.borrow();
    let _ = writeln!(out, "kind: {}", kind(&variable));

    // Stored right part of equation kinds (unnamed constants are skipped
    // above; their value goes through the `value:` line).
    if matches!(
        variable.kind(),
        HmVariableKind::Equation { .. }
            | HmVariableKind::Derivative { .. }
            | HmVariableKind::PartialDerivative { .. }
            | HmVariableKind::Algebraic { .. }
            | HmVariableKind::Constant { .. }
    ) {
        expr_line(out, "rp", variable.right_part());
    }

    if let HmVariableKind::Constant { value, .. } = variable.kind() {
        let _ = writeln!(out, "value: {}", value.map_or("none".to_owned(), f));
    }

    if let HmVariableKind::PartialDerivative { .. } = variable.kind() {
        let mut spatial = String::new();
        for handle in variable.spatial_vars() {
            if !spatial.is_empty() {
                spatial.push(' ');
            }
            // Java's `StringBuilder.append(Integer)` renders a missing order
            // as "null"; `add_spatial_var` always sets one in practice.
            let order = match variable.variable_order(&handle) {
                Some(order) => order.to_string(),
                None => "null".to_owned(),
            };
            let _ = write!(spatial, "{}:{order}", handle.borrow().code());
        }
        let _ = writeln!(out, "spatial: {spatial}");

        let mut params = String::new();
        if let Some(map) = variable.params() {
            for (code, handle) in map {
                if !params.is_empty() {
                    params.push(' ');
                }
                let _ = write!(params, "{code}:{}", handle.borrow().code());
            }
        }
        let _ = writeln!(out, "params: {params}");

        for bound in variable.boundaries().unwrap_or(&[]) {
            let side = match bound.side() {
                Some(BoundarySide::Left) => "LEFT",
                Some(BoundarySide::Right) => "RIGHT",
                Some(BoundarySide::Both) => "BOTH",
                None => "none",
            };
            let var = match bound.spatial_var() {
                Some(handle) => norm(handle.borrow().code()).to_owned(),
                None => "none".to_owned(),
            };
            let cond_type = match bound.condition_type() {
                Some(BoundaryConditionType::Dirichlet) => "DIRICHLET",
                Some(BoundaryConditionType::Neumann) => "NEUMANN",
                None => "none",
            };
            let _ = write!(
                out,
                "bound: side {side} var {var} order {} type {cond_type} value ",
                bound.der_order()
            );
            match bound.value() {
                Some(value) => {
                    let _ = writeln!(out, "{}", expr_inline(value));
                }
                None => {
                    let _ = writeln!(out, "none");
                }
            }
        }
    }

    if matches!(
        variable.kind(),
        HmVariableKind::Derivative { .. } | HmVariableKind::PartialDerivative { .. }
    ) {
        dump_initial(out, variable.initial());
    }

    if let HmVariableKind::SampledSpatial {
        apx_type, apx_val, ..
    } = variable.kind()
    {
        match apx_type {
            None => {
                let _ = writeln!(out, "apx: none");
            }
            Some(apx_type) => {
                let type_name = match apx_type {
                    ApproximateType::ByStep => "BY_STEP",
                    ApproximateType::ByNumberOfPieces => "BY_NUMBER_OF_PIECES",
                };
                match apx_val {
                    None => {
                        let _ = writeln!(out, "apx: {type_name} none");
                    }
                    Some(handle) => {
                        let handle = handle.borrow();
                        let _ = writeln!(
                            out,
                            "apx: {type_name} {} value {}",
                            norm(handle.code()),
                            handle.value().map_or("none".to_owned(), f)
                        );
                    }
                }
            }
        }
    }

    if matches!(
        variable.kind(),
        HmVariableKind::Spatial { .. } | HmVariableKind::SampledSpatial { .. }
    ) {
        let _ = writeln!(out, "from: {}", const_ref(variable.val_from()));
        let _ = writeln!(out, "to: {}", const_ref(variable.val_to()));
    }

    if let HmVariableKind::Linear { column_index } = variable.kind() {
        let _ = writeln!(
            out,
            "column: {}",
            column_index.map_or("none".to_owned(), |c| c.to_string())
        );
    }
}

fn dump_initial(out: &mut String, initial: Option<&Rc<RefCell<HmVariable>>>) {
    let Some(initial) = initial else {
        let _ = writeln!(out, "initial: none");
        let _ = writeln!(out, "initial_rp: none");
        return;
    };
    let initial = initial.borrow();
    let value = match initial.kind() {
        HmVariableKind::UnnamedConstant { value } => f(*value),
        HmVariableKind::Constant {
            value: Some(value), ..
        } => f(*value),
        _ => "none".to_owned(),
    };
    let _ = writeln!(
        out,
        "initial: {} {} value {value}",
        kind(&initial),
        norm(initial.code())
    );
    // Polymorphic right part: unnamed constants synthesise their value.
    let right_part = initial.get_right_part();
    expr_line(out, "initial_rp", right_part.as_ref());
}

fn kind(variable: &HmVariable) -> &'static str {
    match variable.kind() {
        HmVariableKind::UnnamedConstant { .. } => "unnamed_const",
        HmVariableKind::Constant { .. } => "const",
        HmVariableKind::PartialDerivative { .. } => "partial_derivative",
        HmVariableKind::Derivative { .. } => "derivative",
        HmVariableKind::Algebraic { .. } => "algebraic",
        HmVariableKind::Linear { .. } => "linear",
        HmVariableKind::SampledSpatial { .. } => "sampled_spatial",
        HmVariableKind::Spatial { .. } => "spatial",
        HmVariableKind::Plain | HmVariableKind::Equation { .. } => "plain",
    }
}

fn const_ref(constant: Option<&Rc<RefCell<HmVariable>>>) -> String {
    let Some(constant) = constant else {
        return "none value none".to_owned();
    };
    let constant = constant.borrow();
    format!(
        "{} value {}",
        norm(constant.code()),
        constant.value().map_or("none".to_owned(), f)
    )
}

fn expr_line(out: &mut String, prefix: &str, expression: Option<&HmExpression>) {
    match expression {
        Some(expression) => {
            let _ = writeln!(out, "{prefix}: {}", expr_inline(expression));
        }
        None => {
            let _ = writeln!(out, "{prefix}: none");
        }
    }
}

fn expr_inline(expression: &HmExpression) -> String {
    let mut out = String::new();
    out.push_str(match expression.kind() {
        ExpressionKind::Poliz => "poliz",
        ExpressionKind::Infix => "infix",
    });
    for token in expression.tokens() {
        out.push(' ');
        out.push_str(&token_inline(token));
    }
    out
}

fn token_inline(token: &ExpToken) -> String {
    match token {
        ExpToken::Pde(operand) => pde_inline(operand),
        ExpToken::Function(function) => {
            let mut out = format!("fn:{}[", function.name());
            for argument in function.args() {
                out.push('(');
                for argument_token in argument.tokens() {
                    out.push(' ');
                    out.push_str(&token_inline(argument_token));
                }
                out.push(')');
            }
            out.push(']');
            out
        }
        ExpToken::Operand(operand) => match operand.variable() {
            None => "vnone".to_owned(),
            Some(variable) => {
                let variable = variable.borrow();
                match variable.kind() {
                    HmVariableKind::UnnamedConstant { value } => format!("c:{}", f(*value)),
                    _ => format!("v:{}", norm(variable.code())),
                }
            }
        },
        ExpToken::Operator(operator) => format!("op:{}", operator.code()),
        ExpToken::Parenthesis(ParenthesisSide::Open) => "(".to_owned(),
        ExpToken::Parenthesis(ParenthesisSide::Close) => ")".to_owned(),
    }
}

fn pde_inline(operand: &ExpPdeOperand) -> String {
    let variable = operand.variable().borrow();
    let mut out = format!("pde v:{}", norm(variable.code()));
    drop(variable);
    let first = match operand.first_spatial_variable() {
        Some(spatial) => format!(" s1:{}", spatial.borrow().code()),
        None => " s1:none".to_owned(),
    };
    let second = match operand.second_spatial_variable() {
        Some(spatial) => format!(" s2:{}", spatial.borrow().code()),
        None => " s2:none".to_owned(),
    };
    let order = match operand.order() {
        Some(order) => format!(" o:{}", order.value()),
        None => " o:none".to_owned(),
    };
    out.push_str(&first);
    out.push_str(&second);
    out.push_str(&order);
    out
}

fn f(value: f64) -> String {
    value.to_string()
}
