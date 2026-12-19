//! Java-expression rendering — port of hsm-core's `common/HMExpressionBuilder`.
//!
//! Turns an IR expression into the Java expression string baked into the
//! generated model class. Operand variables resolve through the
//! [`IndexProvider`] (DE → `y[index]`, AE → `a.getValue(index)` /
//! `rhs[1][index]`, constants → literals); algebraic references inside an
//! algebraic equation's right part are *inlined* (the runtime feeds AE
//! functions only the DE state `y`, so the generated lambda must be
//! self-contained — the pre-fix `a.getValue(idx)` emission never compiled).
//!
//! The rendering quirks of the reference are preserved exactly, because the
//! emitted string is both the generated code and the guard/equation
//! description the runner reports:
//!
//! - every token is followed by a space;
//! - `and`/`or` render as `&&`/`||`, every other operator as its symbol;
//! - function calls render ` Math.name(args)` (leading space, trailing
//!   `") "`), with the reference's argument-joining quirk (an argument equal
//!   to the *first* argument is appended without a separating comma);
//! - an unknown function name renders the Java `null` string (` null(...)`)
//!   — the reference appends a null `javaName`;
//! - an unresolvable operand kind appends nothing.

use std::cell::RefCell;
use std::collections::HashSet;

use lisma_hsm::HmVariable;
use lisma_hsm::{ExpToken, ExpressionKind, HmExpression, OperatorCode};

use crate::converters::poliz_to_infix;
use crate::double::java_to_string;
use crate::index_provider::IndexProvider;

/// `HMExpressionBuilder` — renders IR expressions as Java expression source.
pub struct ExpressionBuilder<'a> {
    context: &'a dyn IndexProvider,
    /// AE right parts currently being inlined (cycle detection for AE-to-AE
    /// references; keyed by equation code, as in the reference).
    inlining: RefCell<HashSet<String>>,
}

impl<'a> ExpressionBuilder<'a> {
    pub fn new(context: &'a dyn IndexProvider) -> Self {
        Self {
            context,
            inlining: RefCell::new(HashSet::new()),
        }
    }

    /// `buildExpression(exp, needDeepAlgCalc, forOde)`.
    ///
    /// - `need_deep_alg_calc`: inline referenced algebraic equations' right
    ///   parts (true when rendering an AE's own right part);
    /// - `for_ode`: render inside a DE right part — AE references resolve to
    ///   the `rhs` algebraic fragment instead of the (nonexistent) `a`
    ///   provider.
    pub fn build_expression(
        &self,
        exp: &HmExpression,
        need_deep_alg_calc: bool,
        for_ode: bool,
    ) -> Result<String, String> {
        // hsm-core converts POLIZ input to infix before rendering.
        let owned;
        let exp = if exp.kind() == ExpressionKind::Poliz {
            owned = poliz_to_infix(exp)?;
            &owned
        } else {
            exp
        };

        let mut out = String::new();
        for token in exp.tokens() {
            match token {
                ExpToken::Operator(operator) => self.do_operator(&mut out, *operator),
                ExpToken::Parenthesis(side) => out.push_str(&side.to_string()),
                ExpToken::Function(function) => {
                    self.do_function(&mut out, function, need_deep_alg_calc, for_ode)?
                }
                ExpToken::Operand(operand) => {
                    self.do_operand(&mut out, operand, need_deep_alg_calc, for_ode)?
                }
                ExpToken::Pde(_) => {}
            }
            // Every token is followed by a space — including after the
            // function's trailing ") " (the reference's double spaces).
            out.push(' ');
        }
        Ok(out)
    }

    fn do_operator(&self, out: &mut String, operator: lisma_hsm::ExpOperator) {
        match operator.code() {
            OperatorCode::And => out.push_str("&&"),
            OperatorCode::Or => out.push_str("||"),
            _ => out.push_str(&operator.code().to_string()),
        }
    }

    /// The operand branch: constants, algebraic equations (inline or array
    /// code), derivative equations (state slot), linear variables.
    fn do_operand(
        &self,
        out: &mut String,
        operand: &lisma_hsm::ExpOperand,
        need_deep_alg_calc: bool,
        for_ode: bool,
    ) -> Result<(), String> {
        // hsm-core's default EXPOperand may carry no variable; every
        // instanceof then fails and nothing is appended.
        let Some(variable) = operand.variable() else {
            return Ok(());
        };
        // Shared borrows are fine here: the renderer only reads, and the
        // reference's object graph has the same sharing.
        let variable = variable.borrow();

        if variable.is_const() {
            // HMConst — the literal value; an uncalculated named constant
            // appends the Java `null` string (StringBuilder.append(null)).
            match variable.value() {
                Some(value) => out.push_str(&java_to_string(value)),
                None => out.push_str("null"),
            }
        } else if variable.is_algebraic() && need_deep_alg_calc {
            self.inline_algebraic(out, &variable, for_ode)?;
        } else if variable.is_derivative() {
            out.push_str(&self.context.get_differential_array_code(variable.code()));
        } else if variable.is_linear() || variable.is_algebraic() {
            let code = if for_ode {
                self.context
                    .get_algebraic_array_code_for_differential_equation(variable.code())
            } else {
                self.context.get_algebraic_array_code(variable.code())
            };
            out.push_str(&code);
        }
        // Any other kind (plain, spatial, …) appends nothing — the
        // reference's if-chain falls through.
        Ok(())
    }

    /// Deep algebraic calc: inline the referenced AE's right part so the
    /// generated AE lambda is self-contained (cycle-safe).
    fn inline_algebraic(
        &self,
        out: &mut String,
        variable: &HmVariable,
        for_ode: bool,
    ) -> Result<(), String> {
        let code = variable.code().to_owned();
        if !self.inlining.borrow_mut().insert(code.clone()) {
            return Err(format!(
                "Cyclic algebraic equation reference while inlining: {code}"
            ));
        }
        // The reference's `finally` removes the code even on failure.
        let result = (|| {
            let right_part = variable
                .right_part()
                .ok_or_else(|| format!("Algebraic equation has no right-hand side: {code}"))?;
            let inner = self.build_expression(right_part, true, for_ode)?;
            out.push('(');
            out.push_str(&inner);
            out.push(')');
            Ok(())
        })();
        self.inlining.borrow_mut().remove(&code);
        result
    }

    /// `doFunction` — the `Math.*` mapping with the reference's argument
    /// joining. Unknown names leave `java_name` null and render ` null(...)`.
    fn do_function(
        &self,
        out: &mut String,
        function: &lisma_hsm::ExpFunctionOperand,
        need_deep_alg_calc: bool,
        for_ode: bool,
    ) -> Result<(), String> {
        let name = function.name();
        let java_name: Option<&str>;
        let mut args: Vec<String> = Vec::new();

        match name {
            "abs" => {
                java_name = Some("Math.abs");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "sin" => {
                java_name = Some("Math.sin");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "cos" => {
                java_name = Some("Math.cos");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "tg" => {
                java_name = Some("Math.tan");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "exp" => {
                java_name = Some("Math.exp");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "sqrt" => {
                java_name = Some("Math.sqrt");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "sign" => {
                java_name = Some("Math.signum");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "pow" => {
                java_name = Some("Math.pow");
                self.two_args(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "max" => {
                java_name = Some("Math.max");
                self.two_args(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "min" => {
                java_name = Some("Math.min");
                self.two_args(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            _ => {
                // The reference's switch has no case: javaName stays null and
                // no arguments are built.
                java_name = None;
            }
        }

        out.push(' ');
        match java_name {
            Some(java_name) => out.push_str(java_name),
            None => out.push_str("null"),
        }
        out.push('(');
        // The reference's argument quirk: an argument equal to the first is
        // appended without a separating comma.
        let first = args.first();
        for arg in &args {
            if first != Some(arg) {
                out.push_str(", ");
            }
            out.push_str(arg);
        }
        out.push_str(") ");
        Ok(())
    }

    fn one_arg(
        &self,
        function: &lisma_hsm::ExpFunctionOperand,
        args: &mut Vec<String>,
        need_deep_alg_calc: bool,
        for_ode: bool,
    ) -> Result<(), String> {
        self.assert_arg_count(function, 1)?;
        args.push(self.build_expression(&function.args()[0], need_deep_alg_calc, for_ode)?);
        Ok(())
    }

    fn two_args(
        &self,
        function: &lisma_hsm::ExpFunctionOperand,
        args: &mut Vec<String>,
        need_deep_alg_calc: bool,
        for_ode: bool,
    ) -> Result<(), String> {
        self.assert_arg_count(function, 2)?;
        args.push(self.build_expression(&function.args()[0], need_deep_alg_calc, for_ode)?);
        args.push(self.build_expression(&function.args()[1], need_deep_alg_calc, for_ode)?);
        Ok(())
    }

    fn assert_arg_count(
        &self,
        function: &lisma_hsm::ExpFunctionOperand,
        expected: usize,
    ) -> Result<(), String> {
        if function.args().len() != expected {
            return Err(format!(
                "Incorrect arg count for function: {}",
                function.name()
            ));
        }
        Ok(())
    }
}

/// Convenience: build an expression with a fresh builder (the reference keeps
/// one builder per model class; the inlining set only lives within a single
/// top-level `buildExpression` call, so a per-call builder is equivalent).
pub(crate) fn build_expression_for(
    context: &dyn IndexProvider,
    exp: &HmExpression,
    need_deep_alg_calc: bool,
    for_ode: bool,
) -> Result<String, String> {
    let builder = ExpressionBuilder::new(context);
    builder.build_expression(exp, need_deep_alg_calc, for_ode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::converters::infix_to_poliz;
    use crate::index_provider::EquationIndexProvider;
    use lisma_hsm::{ExpFunctionOperand, ExpOperand, ExpOperator, HmVariable, Hsm};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn handle(var: HmVariable) -> Rc<RefCell<HmVariable>> {
        Rc::new(RefCell::new(var))
    }

    /// Model: `x' = f(x)`, `a` algebraic — indices x→0, a→0.
    fn model() -> Hsm {
        let hsm = Hsm::new();
        {
            let table_handle = hsm.variable_table();
            let mut table = table_handle.borrow_mut();
            table.add(handle(HmVariable::derivative("x")));
            table.add(handle(HmVariable::algebraic("a")));
        }
        hsm
    }

    #[test]
    fn derivative_renders_state_slot() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let x = hsm.variable_table().borrow().get("x").unwrap();
        let mut exp = HmExpression::new();
        exp.add_operand(Rc::clone(&x));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, "y[0] ");
    }

    #[test]
    fn const_renders_java_literal() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let exp = HmExpression::const_expr(60.0);
        let rendered = build_expression_for(&provider, &exp, false, false).unwrap();
        assert_eq!(rendered, "60.0 ");
    }

    #[test]
    fn algebraic_reference_renders_per_context() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let a = hsm.variable_table().borrow().get("a").unwrap();
        let mut exp = HmExpression::new();
        exp.add_operand(Rc::clone(&a));

        // Inside a DE right part: the rhs algebraic fragment.
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, "rhs[1][0] ");
        // Algebraic context, shallow: the (uncompilable, reference-faithful)
        // `a.getValue` form.
        let rendered = build_expression_for(&provider, &exp, false, false).unwrap();
        assert_eq!(rendered, "a.getValue(0) ");
    }

    #[test]
    fn algebraic_reference_inlines_in_deep_context() {
        let hsm = model();
        let a_handle = {
            let table_handle = hsm.variable_table();
            let table = table_handle.borrow_mut();
            let a = table.get("a").unwrap();
            let mut right = HmExpression::new();
            right.add_unnamed_const(3.0);
            a.borrow_mut().set_right_part(right);
            Rc::clone(&a)
        };
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let mut exp = HmExpression::new();
        exp.add_operand(Rc::clone(&a_handle));
        // Deep context: the AE's right part is inlined parenthesized.
        let rendered = build_expression_for(&provider, &exp, true, false).unwrap();
        assert_eq!(rendered, "(3.0 ) ");
    }

    #[test]
    fn cyclic_algebraic_reference_is_rejected() {
        let hsm = model();
        {
            // `a` references itself.
            let table_handle = hsm.variable_table();
            let table = table_handle.borrow_mut();
            let a = table.get("a").unwrap();
            let mut right = HmExpression::new();
            right.add_operand(Rc::clone(&a));
            a.borrow_mut().set_right_part(right);
        }
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let a = hsm.variable_table().borrow().get("a").unwrap();
        let result = build_expression_for(
            &provider,
            &a.borrow().right_part().unwrap().clone(),
            true,
            false,
        );
        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .contains("Cyclic algebraic equation reference")
        );
    }

    #[test]
    fn logical_operators_render_as_java() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let x = hsm.variable_table().borrow().get("x").unwrap();
        let mut exp = HmExpression::new();
        exp.add_operand(Rc::clone(&x));
        exp.add(ExpToken::Operator(ExpOperator::less()));
        exp.add_unnamed_const(0.0);
        exp.add(ExpToken::Operator(ExpOperator::and()));
        exp.add_operand(Rc::clone(&x));
        exp.add(ExpToken::Operator(ExpOperator::greater()));
        exp.add_unnamed_const(1.0);
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, "y[0] < 0.0 && y[0] > 1.0 ");
    }

    #[test]
    fn function_mapping_and_quirk() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let x = hsm.variable_table().borrow().get("x").unwrap();

        // sin(x)
        let mut arg = HmExpression::new();
        arg.add_operand(Rc::clone(&x));
        let mut function = ExpFunctionOperand::new("sin");
        function.add_arg_expression(arg);
        let mut exp = HmExpression::new();
        exp.tokens_mut().push(ExpToken::Function(function));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, " Math.sin(y[0] )  ");

        // pow(x, x) — the equal-argument quirk: no separating comma.
        let mut arg1 = HmExpression::new();
        arg1.add_operand(Rc::clone(&x));
        let mut function = ExpFunctionOperand::new("pow");
        function.add_arg_expression(arg1);
        let mut arg2 = HmExpression::new();
        arg2.add_operand(Rc::clone(&x));
        function.add_arg_expression(arg2);
        let mut exp = HmExpression::new();
        exp.tokens_mut().push(ExpToken::Function(function));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, " Math.pow(y[0] y[0] )  ");

        // Wrong arg count is rejected.
        let mut function = ExpFunctionOperand::new("pow");
        let mut arg = HmExpression::new();
        arg.add_operand(Rc::clone(&x));
        function.add_arg_expression(arg);
        let mut exp = HmExpression::new();
        exp.tokens_mut().push(ExpToken::Function(function));
        let result = build_expression_for(&provider, &exp, false, true);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Incorrect arg count"));
    }

    #[test]
    fn unknown_function_renders_null_call() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let function = ExpFunctionOperand::new("myfun");
        let mut exp = HmExpression::new();
        exp.tokens_mut().push(ExpToken::Function(function));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, " null()  ");
    }

    #[test]
    fn poliz_input_is_converted_first() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let x = hsm.variable_table().borrow().get("x").unwrap();
        // Infix x * 2, stored as POLIZ.
        let mut infix = HmExpression::new();
        infix.add_operand(Rc::clone(&x));
        infix.add(ExpToken::Operator(ExpOperator::mult()));
        infix.add_unnamed_const(2.0);
        let poliz = infix_to_poliz(&infix);
        assert_eq!(poliz.kind(), ExpressionKind::Poliz);
        let rendered = build_expression_for(&provider, &poliz, false, true).unwrap();
        assert_eq!(rendered, "y[0] * 2.0 ");
    }

    #[test]
    fn operand_without_variable_appends_nothing() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        let mut exp = HmExpression::new();
        exp.add(ExpToken::Operand(ExpOperand::new(None)));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, " ");
    }
}
