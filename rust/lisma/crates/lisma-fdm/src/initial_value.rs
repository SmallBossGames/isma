//! Compile-time evaluation of constant values — port of hsm-core's
//! `service/PDEInitialValueCalculator`.
//!
//! hsm-core assigns this service to the FDM crate (Task 04's design notes):
//! the converter calls it on every derivative equation's initial condition in
//! its finish phase, so a PDE model's grid ODEs carry numeric initial values
//! even when they were written as expressions over spatial variables.
//!
//! The evaluation is a postfix stack machine over the stored token sequence
//! (expressions are stored in POLIZ form by the translator). Quirks of the
//! reference, preserved on purpose:
//!
//! - `sin`/`cos` take **degrees** (`Math.toRadians` first);
//! - the unary-plus operator falls through to the unary-minus case in the
//!   reference's switch — a unary `+` evaluates to `-v1` (ported as-is);
//! - unknown binary/unary operator codes evaluate to `0`;
//! - a `TRINAR`-arity operator evaluates to `0` (no branch handles it);
//! - error messages keep the reference's typos (`don't undastand`,
//!   `I undastand function`).
//!
//! Note on bit-exactness: `sin`/`cos`/`exp`/`pow` go through the platform
//! libm, which may differ from the JVM's `Math.*` by an ulp for some inputs
//! (`sqrt` is IEEE-exact on both). The differential fixtures avoid trig in
//! compile-time-computed values; see the crate README.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use lisma_hsm::{ExpFunctionOperand, ExpOperator, ExpToken, HmExpression, HmVariable};

use crate::Diagnostic;

/// `PDEInitialValueCalculator.availableFunctions` — the function names the
/// calculator knows.
const AVAILABLE_FUNCTIONS: [&str; 5] = ["cos", "sin", "pow", "exp", "sqrt"];

/// `PDEInitialValueCalculator.calculate(HMConst)` — calculates the constant's
/// value from its right part when it is not calculated yet, and stores it.
///
/// Returns early (unchanged) for constants that already carry a value —
/// unnamed constants always do.
pub(crate) fn calculate(handle: &Rc<RefCell<HmVariable>>) -> Result<(), Diagnostic> {
    let calculated = {
        let var = handle.borrow();
        var.is_calculated() || var.is_unnamed_const()
    };
    if calculated {
        return Ok(());
    }
    // Java: `c.getRightPart()` — the polymorphic getter; a named constant
    // without a right part would NPE in `validateExpression`.
    let const_exp = {
        let var = handle.borrow();
        var.get_right_part()
    };
    let const_exp = match const_exp {
        Some(exp) => exp,
        None => {
            return Err(Diagnostic::new(format!(
                "constant `{}` has no right part",
                handle.borrow().code()
            )));
        }
    };
    // Work on the owned clone: the reference mutates nothing here, and it
    // keeps borrow discipline when a constant references itself.
    validate_expression(&const_exp)?;
    avoid_loop_check(&const_exp, &HashSet::new())?;
    let value = calc_expression(&const_exp)?;
    handle.borrow_mut().set_value(value);
    Ok(())
}

/// `validateExpression` — every operand must be a constant and every function
/// must be one the calculator knows.
fn validate_expression(exp: &HmExpression) -> Result<(), Diagnostic> {
    for token in exp.tokens() {
        match token {
            ExpToken::Function(function) => {
                if !AVAILABLE_FUNCTIONS.contains(&function.name()) {
                    return Err(Diagnostic::new(format!(
                        "Calculator don't undastand function {}",
                        function.name()
                    )));
                }
                for arg in function.args() {
                    validate_expression(arg)?;
                }
            }
            // Java checks `t instanceof EXPOperand` — `EXPPDEOperand` extends
            // `EXPOperand`, so PDE operands reach this branch too (their
            // variable is a PDE, not a constant → error).
            ExpToken::Operand(operand) => {
                let variable = operand.variable().cloned().ok_or_else(|| {
                    Diagnostic::new("Calculator don't undastand variable <null>".to_owned())
                })?;
                if !variable.borrow().is_const() {
                    return Err(Diagnostic::new(format!(
                        "Calculator don't undastand variable {}",
                        variable.borrow().code()
                    )));
                }
            }
            ExpToken::Pde(pde) => {
                return Err(Diagnostic::new(format!(
                    "Calculator don't undastand variable {}",
                    pde.variable().borrow().code()
                )));
            }
            ExpToken::Operator(_) | ExpToken::Parenthesis(_) => {}
        }
    }
    Ok(())
}

/// `avoidLoopCheck` — walks constant references looking for cycles (a
/// constant whose (uncalculated) right part eventually references itself).
///
/// `prev` mirrors the reference's `prevCheck` parameter: the set of codes on
/// the current reference path.
///
/// Divergence (documented): the reference's check is dead code — it never
/// inserts codes into the set, so `current.contains(...)` is always false and
/// a cyclic constant recurses until the JVM stack dies. The port inserts the
/// code into the path set before recursing, which is the check's evident
/// intent (its message exists for exactly this) and turns the reference's
/// stack overflow into a [`Diagnostic`]. Path-based (not visited-based)
/// insertion keeps repeated references to the same constant in sibling
/// positions — a valid shape — false-positive-free.
fn avoid_loop_check(exp: &HmExpression, prev: &HashSet<String>) -> Result<(), Diagnostic> {
    for token in exp.tokens() {
        match token {
            ExpToken::Function(function) => {
                for arg in function.args() {
                    avoid_loop_check(arg, prev)?;
                }
            }
            ExpToken::Operand(operand) => {
                let variable = operand.variable().cloned().ok_or_else(|| {
                    Diagnostic::new("Const contain loop: operand has no variable".to_owned())
                })?;
                let code = variable.borrow().code().to_owned();
                if prev.contains(&code) {
                    return Err(Diagnostic::new("Const contain loop!".to_owned()));
                }
                // Java: `if (!(var instanceof HMUnnamedConst) && var.getValue()==null)`
                // → recurse into the (uncalculated, named) constant's right part.
                let recurse = {
                    let var = variable.borrow();
                    !var.is_unnamed_const() && var.value().is_none()
                };
                if recurse {
                    let right_part = variable.borrow().get_right_part().ok_or_else(|| {
                        Diagnostic::new(format!("constant `{code}` has no right part"))
                    })?;
                    let mut next = prev.clone();
                    next.insert(code);
                    avoid_loop_check(&right_part, &next)?;
                }
            }
            // Java casts to `HMConst` here (ClassCastException for a PDE);
            // `validate_expression` rejects PDE operands first, so this is
            // unreachable for validated expressions.
            ExpToken::Pde(_) => {
                return Err(Diagnostic::new(
                    "Const contain loop: PDE operand in constant expression".to_owned(),
                ));
            }
            ExpToken::Operator(_) | ExpToken::Parenthesis(_) => {}
        }
    }
    Ok(())
}

/// `calcExpression` — evaluates a constant expression with a postfix stack
/// machine.
fn calc_expression(exp: &HmExpression) -> Result<f64, Diagnostic> {
    let mut values: Vec<f64> = Vec::new();
    for token in exp.tokens() {
        match token {
            ExpToken::Function(function) => values.push(calc_function(function)?),
            // Java: `t instanceof EXPOperand` — PDE operands are operands too
            // (the cast to `HMConst` would fail; validate rejects them first).
            ExpToken::Operand(operand) => {
                let variable = operand.variable().cloned().ok_or_else(|| {
                    Diagnostic::new("Calculator: operand has no variable".to_owned())
                })?;
                // Java: `calculate(c)` — the operand constant is calculated
                // recursively when needed.
                calculate(&variable)?;
                values.push(variable.borrow().value().ok_or_else(|| {
                    Diagnostic::new("Calculator: constant has no value".to_owned())
                })?);
            }
            ExpToken::Pde(_) => {
                return Err(Diagnostic::new(
                    "Calculator: PDE operand in constant expression".to_owned(),
                ));
            }
            ExpToken::Operator(operator) => do_operation(&mut values, operator)?,
            ExpToken::Parenthesis(_) => {}
        }
    }
    values
        .pop()
        .ok_or_else(|| Diagnostic::new("constant expression stack underflow".to_owned()))
}

/// `calculateFunction` — `cos`/`sin` in degrees, `exp`, `pow`, `sqrt`.
fn calc_function(function: &ExpFunctionOperand) -> Result<f64, Diagnostic> {
    let mut args: Vec<f64> = Vec::with_capacity(function.args().len());
    for arg in function.args() {
        args.push(calc_expression(arg)?);
    }
    let arg = |i: usize| {
        args.get(i).copied().ok_or_else(|| {
            Diagnostic::new(format!("function `{}`: missing argument", function.name()))
        })
    };
    match function.name() {
        "cos" => Ok(arg(0)?.to_radians().cos()),
        "sin" => Ok(arg(0)?.to_radians().sin()),
        "exp" => Ok(arg(0)?.exp()),
        "pow" => Ok(arg(0)?.powf(arg(1)?)),
        "sqrt" => Ok(arg(0)?.sqrt()),
        _ => Err(Diagnostic::new(format!(
            "I undastand function {}",
            function.name()
        ))),
    }
}

/// `doOperation` — applies a binary/unary operator to the stack.
fn do_operation(values: &mut Vec<f64>, operator: &ExpOperator) -> Result<(), Diagnostic> {
    // Java: non-algebraic operators are a TODO no-op (the value stays 0).
    let result = if operator.arity() == lisma_hsm::ArityType::Binary {
        let v1 = pop(values)?;
        let v2 = pop(values)?;
        match operator.code() {
            lisma_hsm::OperatorCode::Addition => v1 + v2,
            lisma_hsm::OperatorCode::Division => v2 / v1,
            lisma_hsm::OperatorCode::Subtraction => v2 - v1,
            lisma_hsm::OperatorCode::Multiplication => v1 * v2,
            // Java: unknown code — the result stays 0.
            _ => 0.0,
        }
    } else if operator.arity() == lisma_hsm::ArityType::Unary {
        let v1 = pop(values)?;
        match operator.code() {
            // Reference bug, preserved: the reference's switch has no `break`
            // after `result = +v1`, so unary plus falls through to unary minus
            // and evaluates to `-v1`.
            lisma_hsm::OperatorCode::Addition | lisma_hsm::OperatorCode::Subtraction => -v1,
            _ => 0.0,
        }
    } else {
        // Java: TRINAR (or unset arity) hits neither branch — the result
        // stays 0.
        0.0
    };
    values.push(result);
    Ok(())
}

fn pop(values: &mut Vec<f64>) -> Result<f64, Diagnostic> {
    values
        .pop()
        .ok_or_else(|| Diagnostic::new("constant expression stack underflow".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::{ExpOperator, HmVariable};
    use std::rc::Rc;

    fn const_handle(value: f64) -> Rc<RefCell<HmVariable>> {
        Rc::new(RefCell::new(HmVariable::unnamed_const(value)))
    }

    #[test]
    fn unnamed_constants_are_returned_unchanged() {
        let handle = const_handle(2.5);
        calculate(&handle).unwrap();
        assert_eq!(handle.borrow().value(), Some(2.5));
    }

    #[test]
    fn calculated_named_constants_are_skipped() {
        let mut var = HmVariable::constant("c");
        var.set_right_part(HmExpression::const_expr(7.0));
        var.set_value(1.0);
        let handle = Rc::new(RefCell::new(var));
        calculate(&handle).unwrap();
        // The existing value wins — no recalculation.
        assert_eq!(handle.borrow().value(), Some(1.0));
    }

    #[test]
    fn named_constant_calculated_from_right_part() {
        // c = 2 + 3 * 4  (postfix: 2 3 4 * +)
        let mut var = HmVariable::constant("c");
        let mut exp = HmExpression::new();
        exp.add_unnamed_const(2.0);
        exp.add_unnamed_const(3.0);
        exp.add_unnamed_const(4.0);
        exp.add(ExpToken::Operator(ExpOperator::mult()));
        exp.add(ExpToken::Operator(ExpOperator::add()));
        var.set_right_part(exp);
        let handle = Rc::new(RefCell::new(var));
        calculate(&handle).unwrap();
        assert_eq!(handle.borrow().value(), Some(14.0));
    }

    #[test]
    fn unary_plus_fallthrough_is_preserved() {
        // The reference's switch fall-through: unary + evaluates to -v1.
        let mut var = HmVariable::constant("c");
        let mut exp = HmExpression::new();
        exp.add_unnamed_const(5.0);
        exp.add(ExpToken::Operator(ExpOperator::un_plus()));
        var.set_right_part(exp);
        let handle = Rc::new(RefCell::new(var));
        calculate(&handle).unwrap();
        assert_eq!(handle.borrow().value(), Some(-5.0));
    }

    #[test]
    fn sin_and_cos_take_degrees() {
        // sin(90°) = 1, cos(0°) = 1 — exact for both libms.
        let mut var = HmVariable::constant("s");
        let mut arg = HmExpression::new();
        arg.add_unnamed_const(90.0);
        let mut function = ExpFunctionOperand::new("sin");
        function.add_arg_expression(arg);
        let mut exp = HmExpression::new();
        exp.add(ExpToken::Function(function));
        var.set_right_part(exp);
        let handle = Rc::new(RefCell::new(var));
        calculate(&handle).unwrap();
        assert_eq!(handle.borrow().value(), Some(1.0));
    }

    #[test]
    fn unknown_function_is_rejected() {
        let mut var = HmVariable::constant("c");
        let mut function = ExpFunctionOperand::new("tan");
        function.add_arg_expression(HmExpression::const_expr(1.0));
        let mut exp = HmExpression::new();
        exp.add(ExpToken::Function(function));
        var.set_right_part(exp);
        let handle = Rc::new(RefCell::new(var));
        let err = calculate(&handle).unwrap_err();
        assert_eq!(err.message, "Calculator don't undastand function tan");
    }

    #[test]
    fn non_constant_operand_is_rejected() {
        let mut var = HmVariable::constant("c");
        let x = Rc::new(RefCell::new(HmVariable::algebraic("x")));
        let mut exp = HmExpression::new();
        exp.add_operand(Rc::clone(&x));
        var.set_right_part(exp);
        let handle = Rc::new(RefCell::new(var));
        let err = calculate(&handle).unwrap_err();
        assert_eq!(err.message, "Calculator don't undastand variable x");
    }

    #[test]
    fn self_reference_is_a_loop_error() {
        // c = c + 1 — the right part references c itself.
        let handle = Rc::new(RefCell::new(HmVariable::constant("c")));
        let mut exp = HmExpression::new();
        exp.add_operand(Rc::clone(&handle));
        exp.add_unnamed_const(1.0);
        exp.add(ExpToken::Operator(ExpOperator::add()));
        handle.borrow_mut().set_right_part(exp);
        let err = calculate(&handle).unwrap_err();
        assert_eq!(err.message, "Const contain loop!");
    }

    #[test]
    fn division_is_second_over_first() {
        // (10 4 /) -> v2 / v1 = 10 / 4 = 2.5 (postfix: push 10, push 4, div)
        let mut var = HmVariable::constant("c");
        let mut exp = HmExpression::new();
        exp.add_unnamed_const(10.0);
        exp.add_unnamed_const(4.0);
        exp.add(ExpToken::Operator(ExpOperator::div()));
        var.set_right_part(exp);
        let handle = Rc::new(RefCell::new(var));
        calculate(&handle).unwrap();
        assert_eq!(handle.borrow().value(), Some(2.5));
    }
}
