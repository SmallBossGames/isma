//! Constant-value calculation — port of hsm-core's `ConstValueCalculator`
//! (the semantic-analysis pass the translation mirrors; its legacy edge
//! cases are noted in `docs/legacy/user-manual.md`).
//!
//! Folds a constant's POLIZ right part to a number: validates that every
//! operand is a constant, rejects reference loops, then evaluates the stack
//! machine (the built-in functions `cos`, `sin`, `exp`, `pow`, `abs`,
//! `sqrt`). Every failure becomes the semantic diagnostic
//! `ошибка при рассчете константы: <code>  <cause>` (appended, as hsm-core
//! uses `List.add`) and the constant falls back to `0.0` — hsm-core's
//! `e.printStackTrace()` to stderr is not reproduced.
//!
//! Legacy quirks preserved:
//!
//! - the unary `+` case of the operator switch has no `break` and falls
//!   through to unary `-`: **unary plus computes `-v1`**;
//! - unknown functions throw `I understand function <name>` (the message
//!   says "understand", not "don't understand");
//! - the unknown-operator message has two spaces (`неизвестный  оператор`);
//! - a blind `(HMConst)` cast inside the loop check and the evaluator turns
//!   a non-constant operand into a `ClassCastException` — the message is the
//!   JVM's, pinned to the classpath-launch form the compiler CLI produces
//!   (the module/loader suffix varies with the launch mode).

use std::cell::RefCell;
use std::rc::Rc;

use lisma_hsm::{ExpOperator, ExpToken, HmExpression, OperatorCode, OperatorKind};
use lisma_hsm::{HmVariable, HmVariableKind};

use crate::{Diagnostic, ErrorList};

pub(crate) struct ConstValueCalculator;

impl ConstValueCalculator {
    /// `calculateConst(HMConst)` — the calculated value; `0.0` on failure
    /// (with the semantic diagnostic appended to `errors`).
    pub fn calculate(c: &Rc<RefCell<HmVariable>>, errors: &mut ErrorList) -> f64 {
        // `isCalculated` — unnamed constants always carry their value.
        if let Some(value) = c.borrow().value() {
            return value;
        }
        let code = c.borrow().code().to_owned();
        match Self::compute(c, errors) {
            Ok(value) => {
                c.borrow_mut().set_value(value);
                value
            }
            Err(message) => {
                // hsm-core: `errors.add(...)` — appended at the end (not the
                // front most sites use), then `value = 0d`.
                errors.add(Diagnostic::semantic(format!(
                    "ошибка при рассчете константы: {}  {}",
                    code, message
                )));
                0.0
            }
        }
    }

    fn compute(c: &Rc<RefCell<HmVariable>>, errors: &mut ErrorList) -> Result<f64, String> {
        // hsm-core dereferences `c.getRightPart()` unguarded — a missing
        // right part is an NPE (unreachable for well-formed models).
        let right = c
            .borrow()
            .right_part()
            .cloned()
            .ok_or_else(|| "NullPointerException".to_owned())?;
        Self::validate_expression(&right)?;
        Self::avoid_loop_check(c, None)?;
        // The nested constants inside the expression share this error list
        // (hsm-core's `errors` is one instance field for the whole walk).
        Self::run_calculator(&right, errors)
    }

    /// `validateExpression` — every operand-like token must be a constant;
    /// function arguments are checked recursively.
    fn validate_expression(expression: &HmExpression) -> Result<(), String> {
        for token in expression.tokens() {
            match token {
                ExpToken::Function(func) => {
                    for arg in func.args() {
                        Self::validate_expression(arg)?;
                    }
                }
                ExpToken::Operand(operand) => match operand.variable() {
                    None => {
                        return Err(
                            "в выражении содержится не константное значение: NULL".to_owned()
                        );
                    }
                    Some(variable) if variable.borrow().is_const() => {}
                    Some(variable) => {
                        return Err(format!(
                            "в выражении содержится не константное значение: {}",
                            variable.borrow().code()
                        ));
                    }
                },
                // `EXPPDEOperand` is an `EXPOperand` whose variable is the
                // PDE equation — never a constant.
                ExpToken::Pde(operand) => {
                    return Err(format!(
                        "в выражении содержится не константное значение: {}",
                        operand.variable().borrow().code()
                    ));
                }
                ExpToken::Operator(_) | ExpToken::Parenthesis(_) => {}
            }
        }
        Ok(())
    }

    /// `avoidLoopCheck` — rejects reference cycles (`const a = a + 1;`).
    /// `prev` is the chain of codes being checked.
    fn avoid_loop_check(
        c: &Rc<RefCell<HmVariable>>,
        prev: Option<&Vec<String>>,
    ) -> Result<(), String> {
        if c.borrow().is_unnamed_const() {
            return Ok(());
        }
        let mut current: Vec<String> = vec![c.borrow().code().to_owned()];
        if let Some(prev) = prev {
            current.extend(prev.iter().cloned());
        }
        let right = c
            .borrow()
            .right_part()
            .cloned()
            .ok_or_else(|| "NullPointerException".to_owned())?;
        for token in right.tokens() {
            // hsm-core: `EXPOperand && !EXPFunctionOperand` — function tokens
            // are skipped (their arguments are not loop-checked).
            let ExpToken::Operand(operand) = token else {
                continue;
            };
            let variable = operand
                .variable()
                .cloned()
                .ok_or_else(|| "NullPointerException".to_owned())?;
            // The blind `(HMConst)` cast — a non-constant operand is a
            // ClassCastException, checked before the loop test.
            if !variable.borrow().is_const() {
                return Err(cast_message(&variable.borrow(), "HMConst"));
            }
            let variable_code = variable.borrow().code().to_owned();
            if current.contains(&variable_code) {
                // hsm-core replaces unnamed-const variables with `c` here —
                // a dead branch (unnamed codes never enter `current`), kept
                // for fidelity.
                let throw_code = if variable.borrow().is_unnamed_const() {
                    c.borrow().code().to_owned()
                } else {
                    variable_code
                };
                return Err(format!(
                    "в выражении содержится петля из-за переменной {}",
                    throw_code
                ));
            }
            Self::avoid_loop_check(&variable, Some(&current))?;
        }
        Ok(())
    }

    /// `runCaltulator` — the POLIZ stack machine. Nested constants are
    /// calculated through [`Self::calculate`], which swallows its own errors
    /// (appends a diagnostic, returns `0.0`) exactly as hsm-core's
    /// memoizing `calculateConst` does.
    fn run_calculator(expression: &HmExpression, errors: &mut ErrorList) -> Result<f64, String> {
        let mut stack: Vec<f64> = Vec::new();
        for token in expression.tokens() {
            match token {
                ExpToken::Function(func) => stack.push(Self::calculate_function(func, errors)?),
                ExpToken::Operand(operand) => {
                    let variable = operand
                        .variable()
                        .cloned()
                        .ok_or_else(|| "NullPointerException".to_owned())?;
                    if !variable.borrow().is_const() {
                        return Err(cast_message(&variable.borrow(), "HMConst"));
                    }
                    stack.push(Self::calculate(&variable, errors));
                }
                ExpToken::Operator(operator) => Self::do_operation(&mut stack, *operator)?,
                ExpToken::Pde(_) | ExpToken::Parenthesis(_) => {
                    // hsm-core has no branch for these here (a PDE operand
                    // would have failed validation first).
                }
            }
        }
        stack.pop().ok_or_else(|| "Stack empty".to_owned())
    }

    /// `doOperation` — algebraic operators only; comparison/logical
    /// operators are semantic errors.
    fn do_operation(stack: &mut Vec<f64>, operator: ExpOperator) -> Result<(), String> {
        if operator.kind() != OperatorKind::Algebraic {
            return Err(format!(
                "в выражении содержится не алгебраический оператор {}",
                operator
            ));
        }
        let result = match operator.arity() {
            lisma_hsm::ArityType::Binary => {
                let v1 = stack.pop().ok_or_else(|| "Stack empty".to_owned())?;
                let v2 = stack.pop().ok_or_else(|| "Stack empty".to_owned())?;
                match operator.code() {
                    OperatorCode::Addition => v1 + v2,
                    OperatorCode::Division => v2 / v1,
                    OperatorCode::Subtraction => v2 - v1,
                    OperatorCode::Multiplication => v1 * v2,
                    _ => {
                        return Err(format!(
                            "в выражении содержится неизвестный  оператор {}",
                            operator
                        ));
                    }
                }
            }
            lisma_hsm::ArityType::Unary => {
                let v1 = stack.pop().ok_or_else(|| "Stack empty".to_owned())?;
                match operator.code() {
                    // hsm-core's switch has no `break` after ADDITION: the
                    // unary `+` case falls through to SUBTRACTION, so unary
                    // plus computes `-v1` (legacy quirk — preserved).
                    OperatorCode::Addition | OperatorCode::Subtraction => -v1,
                    _ => 0.0,
                }
            }
            // hsm-core leaves `result` at 0 for other arities.
            lisma_hsm::ArityType::Trinar => 0.0,
        };
        stack.push(result);
        Ok(())
    }

    /// `calculateFunction` — the constant-foldable built-ins.
    fn calculate_function(
        func: &lisma_hsm::ExpFunctionOperand,
        errors: &mut ErrorList,
    ) -> Result<f64, String> {
        let mut args: Vec<f64> = Vec::new();
        for arg in func.args() {
            args.push(Self::run_calculator(arg, errors)?);
        }
        let arg = |index: usize, len: usize| -> Result<f64, String> {
            args.get(index)
                .copied()
                .ok_or_else(|| format!("Index {} out of bounds for length {}", index, len))
        };
        let result = match func.name() {
            "cos" => arg(0, args.len())?.cos(),
            "sin" => arg(0, args.len())?.sin(),
            "exp" => arg(0, args.len())?.exp(),
            "pow" => {
                let base = arg(0, args.len())?;
                let exponent = arg(1, args.len())?;
                base.powf(exponent)
            }
            "abs" => arg(0, args.len())?.abs(),
            "sqrt" => arg(0, args.len())?.sqrt(),
            // hsm-core's message says "I understand" — preserved verbatim.
            name => return Err(format!("I understand function {}", name)),
        };
        Ok(result)
    }
}

/// The JVM `ClassCastException` message for a failed cast, pinned to the
/// classpath-launch form `lisma-compiler-cli` produces (the module/loader
/// suffix varies with the launch mode — the only divergence). `target` is
/// the short hsm-core class name the Kotlin code casts to (`HMConst`,
/// `HMEquation`, `HMPartialDerivativeEquation`).
pub(crate) fn cast_message(variable: &HmVariable, target: &str) -> String {
    let source = java_class_name(variable);
    let target = java_target_name(target);
    format!(
        "class {} cannot be cast to class {} \
         ({} and {} are in unnamed module of loader 'app')",
        source, target, source, target
    )
}

/// The hsm-core fully-qualified class name behind a short cast target.
fn java_target_name(target: &str) -> &'static str {
    match target {
        "HMConst" => "ru.nstu.isma.compiler.hsm.core.var.HMConst",
        "HMEquation" => "ru.nstu.isma.compiler.hsm.core.var.HMEquation",
        "HMPartialDerivativeEquation" => {
            "ru.nstu.isma.compiler.hsm.core.var.pde.HMPartialDerivativeEquation"
        }
        _ => unreachable!("known cast target"),
    }
}

/// The hsm-core runtime class of a variable kind (for the cast message).
fn java_class_name(variable: &HmVariable) -> &'static str {
    match variable.kind() {
        HmVariableKind::Plain => "ru.nstu.isma.compiler.hsm.core.var.HMVariable",
        HmVariableKind::Equation { .. } => "ru.nstu.isma.compiler.hsm.core.var.HMEquation",
        HmVariableKind::Derivative { .. } => {
            "ru.nstu.isma.compiler.hsm.core.var.HMDerivativeEquation"
        }
        HmVariableKind::PartialDerivative { .. } => {
            "ru.nstu.isma.compiler.hsm.core.var.pde.HMPartialDerivativeEquation"
        }
        HmVariableKind::Algebraic { .. } => {
            "ru.nstu.isma.compiler.hsm.core.var.HMAlgebraicEquation"
        }
        HmVariableKind::Constant { .. } => "ru.nstu.isma.compiler.hsm.core.var.HMConst",
        HmVariableKind::UnnamedConstant { .. } => {
            "ru.nstu.isma.compiler.hsm.core.var.HMUnnamedConst"
        }
        HmVariableKind::Spatial { .. } => {
            "ru.nstu.isma.compiler.hsm.core.var.pde.HMSpatialVariable"
        }
        HmVariableKind::SampledSpatial { .. } => {
            "ru.nstu.isma.compiler.hsm.core.var.pde.HMSampledSpatialVariable"
        }
        HmVariableKind::Linear { .. } => "ru.nstu.isma.compiler.hsm.core.linear.HMLinearVar",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::ExpToken;

    fn const_var(code: &str, right: HmExpression) -> Rc<RefCell<HmVariable>> {
        let mut variable = HmVariable::constant(code);
        variable.set_right_part(right);
        Rc::new(RefCell::new(variable))
    }

    fn errors_of(list: &ErrorList) -> Vec<String> {
        list.messages()
    }

    #[test]
    fn folds_arithmetic() {
        // 1 + 2 * 3 → poliz: 1 2 3 * +
        let mut right = HmExpression::new();
        right.add_unnamed_const(1.0);
        right.add_unnamed_const(2.0);
        right.add_unnamed_const(3.0);
        right.add(ExpToken::Operator(ExpOperator::mult()));
        right.add(ExpToken::Operator(ExpOperator::add()));
        let variable = const_var("a", right);
        let mut errors = ErrorList::new();
        assert_eq!(ConstValueCalculator::calculate(&variable, &mut errors), 7.0);
        assert!(errors_of(&errors).is_empty());
    }

    #[test]
    fn unary_plus_computes_negation() {
        // Legacy fall-through: unary + yields -v1.
        let mut right = HmExpression::new();
        right.add_unnamed_const(5.0);
        right.add(ExpToken::Operator(ExpOperator::un_plus()));
        let variable = const_var("a", right);
        let mut errors = ErrorList::new();
        assert_eq!(
            ConstValueCalculator::calculate(&variable, &mut errors),
            -5.0
        );
    }

    #[test]
    fn rejects_loop_and_non_constants() {
        // const a = a + 1
        let a = Rc::new(RefCell::new(HmVariable::constant("a")));
        let mut right = HmExpression::new();
        right.add_operand(Rc::clone(&a));
        right.add_unnamed_const(1.0);
        right.add(ExpToken::Operator(ExpOperator::add()));
        a.borrow_mut().set_right_part(right);
        let mut errors = ErrorList::new();
        assert_eq!(ConstValueCalculator::calculate(&a, &mut errors), 0.0);
        let messages = errors_of(&errors);
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("петля из-за переменной a"));

        // const b = <algebraic operand>
        let algebraic = Rc::new(RefCell::new(HmVariable::algebraic("x")));
        let mut b_right = HmExpression::new();
        b_right.add_operand(Rc::clone(&algebraic));
        let b = const_var("b", b_right);
        let mut errors = ErrorList::new();
        assert_eq!(ConstValueCalculator::calculate(&b, &mut errors), 0.0);
        let messages = errors_of(&errors);
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("в выражении содержится не константное значение: x"));
    }

    #[test]
    fn unknown_function_message() {
        let mut right = HmExpression::new();
        let mut func = lisma_hsm::ExpFunctionOperand::new("f");
        func.add_arg_expression(HmExpression::const_expr(1.0));
        right.add(ExpToken::Function(func));
        let variable = const_var("a", right);
        let mut errors = ErrorList::new();
        assert_eq!(ConstValueCalculator::calculate(&variable, &mut errors), 0.0);
        let messages = errors_of(&errors);
        assert_eq!(messages.len(), 1);
        assert_eq!(
            messages[0],
            "ошибка при рассчете константы: a  I understand function f"
        );
    }
}
