//! Rust-expression rendering — port of `lisma-backend-jvm`'s
//! `expression_builder` (itself a port of hsm-core's `common/HMExpressionBuilder`).
//!
//! Turns an IR expression into the Rust expression string baked into the
//! emitted `isma_rhs`. Operand variables resolve through the
//! [`EquationIndexProvider`] (DE → `y[index]`, AE → `rhs[DE_COUNT + index]`,
//! constants → literals); algebraic references inside an algebraic equation's
//! right part are *inlined* (the AE expression must be self-contained — the
//! JVM reference has the same rule, its pre-fix `a.getValue(idx)` emission
//! never compiled).
//!
//! The rendering structure is the reference's, token for token, because the
//! emitted string is generated code whose operand order and parenthesization
//! decide the simulation's numerics:
//!
//! - every token is followed by a space;
//! - `and`/`or` render as `&&`/`||`, every other operator as its symbol
//!   (`^` — involution — renders as `^`, which is not Rust's exponentiation;
//!   the front end never produces it, and it fails the rustc compile exactly
//!   as the reference's `^` fails javac);
//! - function calls render ` f64::name(args)` (leading space, trailing
//!   `") "`), with the Java `Math` names mapped to their `f64` counterparts
//!   (`tg` → `tan`, `sign` → an exact `Math.signum` emulation — Rust's
//!   `f64::signum` differs at ±0.0, `pow` → `powf`);
//! - an unknown function name renders the `null` call (` null(...)`) — the
//!   reference appends a null `javaName` and javac fails there; `null` fails
//!   the rustc compile the same way (also unreachable from the front end);
//! - an unresolvable operand kind appends nothing.
//!
//! One deliberate deviation from the reference: an argument equal to the
//! *first* argument is separated by a comma as usual (the reference omits
//! the comma, producing syntactically invalid source — `Math.max(x, x)` →
//! `Math.max(xx)` — which javac rejects; the fix only widens the set of
//! compilable models, every model the reference accepts renders identically).

use std::cell::RefCell;
use std::collections::HashSet;

use lisma_hsm::{ExpToken, ExpressionKind, HmExpression, OperatorCode};

use crate::converters::poliz_to_infix;
use crate::double::rust_literal;
use crate::index_provider::EquationIndexProvider;

/// The expression renderer — bound to one model's index provider.
pub struct ExpressionBuilder<'a> {
    context: &'a EquationIndexProvider,
    /// AE right parts currently being inlined (cycle detection for AE-to-AE
    /// references; keyed by equation code, as in the reference).
    inlining: RefCell<HashSet<String>>,
}

impl<'a> ExpressionBuilder<'a> {
    pub fn new(context: &'a EquationIndexProvider) -> Self {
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
    ///   the rhs algebraic fragment (the DE's rhs visibility). The flag is
    ///   kept for reference parity; in the native model both algebraic
    ///   contexts read the same rhs fragment.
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

    /// The operand branch: constants, algebraic equations (inline or rhs
    /// fragment slot), derivative equations (state slot), linear variables.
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
            // renders the `null` string, which fails the rustc compile
            // exactly as the reference's `null` fails javac (unreachable
            // from the front end — the constant pass computes every value).
            match variable.value() {
                Some(value) => out.push_str(&rust_literal(value)),
                None => out.push_str("null"),
            }
        } else if variable.is_algebraic() && need_deep_alg_calc {
            self.inline_algebraic(out, &variable, for_ode)?;
        } else if variable.is_derivative() {
            out.push_str(&self.context.get_differential_array_code(variable.code()));
        } else if variable.is_linear() || variable.is_algebraic() {
            // `for_ode` selects the JVM backend's two algebraic-context
            // forms; the native model has one (the rhs fragment), so both
            // resolve through the same provider method.
            out.push_str(&self.context.get_algebraic_array_code(variable.code()));
        }
        // Any other kind (plain, spatial, …) appends nothing — the
        // reference's if-chain falls through.
        Ok(())
    }

    /// Deep algebraic calc: inline the referenced AE's right part so the
    /// generated AE expression is self-contained (cycle-safe).
    fn inline_algebraic(
        &self,
        out: &mut String,
        variable: &lisma_hsm::HmVariable,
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

    /// `doFunction` — the `Math.*` → `f64` mapping with the reference's
    /// call shape. Unknown names leave the target null and render
    /// ` null(...)`.
    fn do_function(
        &self,
        out: &mut String,
        function: &lisma_hsm::ExpFunctionOperand,
        need_deep_alg_calc: bool,
        for_ode: bool,
    ) -> Result<(), String> {
        let name = function.name();
        let rust_name: Option<&str>;
        let mut args: Vec<String> = Vec::new();

        match name {
            "abs" => {
                rust_name = Some("f64::abs");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "sin" => {
                rust_name = Some("f64::sin");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "cos" => {
                rust_name = Some("f64::cos");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "tg" => {
                rust_name = Some("f64::tan");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "exp" => {
                rust_name = Some("f64::exp");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "sqrt" => {
                rust_name = Some("f64::sqrt");
                self.one_arg(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            // `Math.signum` is emulated, not mapped: Rust's `f64::signum`
            // returns ±1.0 at ±0.0 where Java returns the zero itself (and
            // NaN for NaN). The if-chain reproduces Java's table exactly:
            // x > 0 → 1.0, x < 0 → -1.0, otherwise x (±0.0 and NaN pass
            // through). The argument is side-effect-free, so rendering it
            // twice is safe.
            "sign" => {
                self.sign_call(function, out, need_deep_alg_calc, for_ode)?;
                return Ok(());
            }
            "pow" => {
                rust_name = Some("f64::powf");
                self.two_args(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "max" => {
                rust_name = Some("f64::max");
                self.two_args(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            "min" => {
                rust_name = Some("f64::min");
                self.two_args(function, &mut args, need_deep_alg_calc, for_ode)?;
            }
            _ => {
                // The reference's switch has no case: javaName stays null and
                // no arguments are built.
                rust_name = None;
            }
        }

        out.push(' ');
        match rust_name {
            Some(rust_name) => out.push_str(rust_name),
            None => out.push_str("null"),
        }
        out.push('(');
        // Arguments are joined with ", " throughout (see the module doc —
        // the reference's equal-argument comma omission is the one place
        // this port deviates, and only for source the reference rejects).
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            out.push_str(arg);
        }
        out.push_str(") ");
        Ok(())
    }

    /// The `sign` call — the exact `Math.signum` emulation (see
    /// [`do_function`](Self::do_function)).
    fn sign_call(
        &self,
        function: &lisma_hsm::ExpFunctionOperand,
        out: &mut String,
        need_deep_alg_calc: bool,
        for_ode: bool,
    ) -> Result<(), String> {
        self.assert_arg_count(function, 1)?;
        let arg = self.build_expression(&function.args()[0], need_deep_alg_calc, for_ode)?;
        out.push_str(&format!(
            " (if ({arg}) > 0.0 {{ 1.0 }} else {{ if ({arg}) < 0.0 {{ -1.0 }} else {{ {arg} }} }}) "
        ));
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
    context: &EquationIndexProvider,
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
        let provider = EquationIndexProvider::new(&hsm);
        let x = hsm.variable_table().borrow().get("x").unwrap();
        let mut exp = HmExpression::new();
        exp.add_operand(Rc::clone(&x));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, "y[0] ");
    }

    #[test]
    fn const_renders_rust_literal() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm);
        let exp = HmExpression::const_expr(60.0);
        let rendered = build_expression_for(&provider, &exp, false, false).unwrap();
        assert_eq!(rendered, "60.0 ");
        // The Java-exotic form round-trips through the same rendering.
        let exp = HmExpression::const_expr(6.103515625e11);
        let rendered = build_expression_for(&provider, &exp, false, false).unwrap();
        assert_eq!(rendered, "6.103515625E11 ");
    }

    #[test]
    fn algebraic_reference_renders_rhs_fragment() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm);
        let a = hsm.variable_table().borrow().get("a").unwrap();
        let mut exp = HmExpression::new();
        exp.add_operand(Rc::clone(&a));

        // Inside a DE right part: the rhs algebraic fragment (DE_COUNT
        // offsets past the DE part of the flat rhs buffer).
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, "rhs[DE_COUNT + 0] ");
        // The algebraic-context form collapses to the same slot (the native
        // model has one place where algebraic values live).
        let rendered = build_expression_for(&provider, &exp, false, false).unwrap();
        assert_eq!(rendered, "rhs[DE_COUNT + 0] ");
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
        let provider = EquationIndexProvider::new(&hsm);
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
        let provider = EquationIndexProvider::new(&hsm);
        let a = hsm.variable_table().borrow().get("a").unwrap();
        let result = build_expression_for(
            &provider,
            &a.borrow().right_part().unwrap().clone(),
            true,
            false,
        );
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .contains("Cyclic algebraic equation reference"));
    }

    #[test]
    fn logical_operators_render_as_rust() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm);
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
    fn function_mapping_and_arg_joins() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm);
        let x = hsm.variable_table().borrow().get("x").unwrap();

        // sin(x)
        let mut arg = HmExpression::new();
        arg.add_operand(Rc::clone(&x));
        let mut function = ExpFunctionOperand::new("sin");
        function.add_arg_expression(arg);
        let mut exp = HmExpression::new();
        exp.tokens_mut().push(ExpToken::Function(function));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, " f64::sin(y[0] )  ");

        // pow(x, x) — equal arguments still get their comma (the reference's
        // comma-omission quirk produces invalid source; see module doc).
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
        assert_eq!(rendered, " f64::powf(y[0] , y[0] )  ");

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
    fn sign_emulates_java_signum() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm);
        let x = hsm.variable_table().borrow().get("x").unwrap();
        let mut arg = HmExpression::new();
        arg.add_operand(Rc::clone(&x));
        let mut function = ExpFunctionOperand::new("sign");
        function.add_arg_expression(arg);
        let mut exp = HmExpression::new();
        exp.tokens_mut().push(ExpToken::Function(function));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(
            rendered,
            " (if (y[0] ) > 0.0 { 1.0 } else { if (y[0] ) < 0.0 { -1.0 } else { y[0]  } })  "
        );
    }

    #[test]
    fn unknown_function_renders_null_call() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm);
        let function = ExpFunctionOperand::new("myfun");
        let mut exp = HmExpression::new();
        exp.tokens_mut().push(ExpToken::Function(function));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, " null()  ");
    }

    #[test]
    fn poliz_input_is_converted_first() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm);
        let x = hsm.variable_table().borrow().get("x").unwrap();
        // x * 2 stored as POLIZ: x 2 *.
        let mut poliz = HmExpression::new();
        poliz.add_operand(Rc::clone(&x));
        poliz.add_unnamed_const(2.0);
        poliz.add(ExpToken::Operator(ExpOperator::mult()));
        poliz.set_kind(ExpressionKind::Poliz);
        let rendered = build_expression_for(&provider, &poliz, false, true).unwrap();
        assert_eq!(rendered, "y[0] * 2.0 ");
    }

    #[test]
    fn operand_without_variable_appends_nothing() {
        let hsm = model();
        let provider = EquationIndexProvider::new(&hsm);
        let mut exp = HmExpression::new();
        exp.add(ExpToken::Operand(ExpOperand::new(None)));
        let rendered = build_expression_for(&provider, &exp, false, true).unwrap();
        assert_eq!(rendered, " ");
    }
}
