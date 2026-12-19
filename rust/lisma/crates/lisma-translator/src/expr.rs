//! Expression lowering — port of the Kotlin translator's `ExpressionVisitor`
//! and hsm-core's `Infix2PolizConverter`.
//!
//! An AST expression is walked into a token sequence (hsm-core's
//! `HMExpression`, built in infix form exactly in source order — ANTLR visits
//! children left-to-right, which the [`lisma_parser::Expr`] recursion
//! reproduces), then converted to postfix (POLIZ) form by [`to_poliz`],
//! the form hsm-core stores and computes in.
//!
//! Error handling mirrors the Kotlin two-layer scheme:
//!
//! - [`ExprVisitor::visit_poliz`] / [`ExprVisitor::visit_infix`] are the
//!   `visit(tree)` equivalents: an analysis error anywhere inside pushes the
//!   semantic diagnostic `error during analysis of the right-hand side.
//!   <cause>` and the *partial* token sequence built so far is converted and
//!   returned (Java's `visit` catches and keeps the partially built infix);
//! - [`ExprVisitor::build_partial_operand`] and the direct lookups it uses
//!   are the raw-throw sites (PDE declarations, boundary conditions): they
//!   propagate [`Fatal`] for the caller to surface as a fatal error, exactly
//!   where hsm-core's `RuntimeException` escapes unwrapped.

use std::cell::RefCell;
use std::rc::Rc;

use lisma_hsm::{
    ExpFunctionOperand, ExpOperator, ExpPdeOperand, ExpToken, ExpressionKind, HmExpression,
    ParenthesisSide, PdeOrder,
};
use lisma_hsm::{HmVariable, HmVariableTable};
use lisma_parser::{BinaryOp, Expr, PartialOperand, SpatialFunc, SpatialFuncN};

use crate::context::{self, ParserContext, resolve_name_with_index};
use crate::{Diagnostic, ErrorList};

/// A fatal translation error — the equivalent of an uncaught hsm-core /
/// translator `RuntimeException`. The string is the exception message.
pub(crate) type Fatal = String;

/// The `ExpressionVisitor` — expression resolution against one variable
/// table. `table` is the resolution table (state tables are parent-chained
/// to the model table, so lookup walks the chain); `pc` supplies for-cycle
/// index bindings and macros.
pub(crate) struct ExprVisitor<'t> {
    table: &'t Rc<RefCell<HmVariableTable>>,
    pc: &'t ParserContext,
    errors: &'t mut ErrorList,
}

impl<'t> ExprVisitor<'t> {
    pub fn new(
        table: &'t Rc<RefCell<HmVariableTable>>,
        pc: &'t ParserContext,
        errors: &'t mut ErrorList,
    ) -> Self {
        Self { table, pc, errors }
    }

    /// `visit(tree)` — build the infix sequence and convert to POLIZ.
    /// Analysis errors become a collected semantic diagnostic; the partial
    /// sequence is still converted (hsm-core keeps the partially built
    /// infix on exception).
    pub fn visit_poliz(&mut self, expr: &Expr) -> HmExpression {
        let infix = self.build(expr);
        to_poliz(infix)
    }

    /// `visit(tree, false)` — the infix form (macro bodies are stored
    /// unconverted; they are spliced into expressions later and converted
    /// with the enclosing expression).
    pub fn visit_infix(&mut self, expr: &Expr) -> HmExpression {
        self.build(expr)
    }

    /// The shared `visit(tree)` body: a fresh infix, the traversal, and the
    /// `catch (Exception e)` that turns an analysis error into the
    /// `error during analysis of the right-hand side. …` semantic diagnostic.
    fn build(&mut self, expr: &Expr) -> HmExpression {
        let mut infix = HmExpression::new();
        if let Err(message) = self.visit_node(expr, &mut infix) {
            self.errors.push(Diagnostic::semantic(format!(
                "error during analysis of the right-hand side. {}",
                message
            )));
        }
        infix
    }

    /// The traversal itself — appends tokens to `infix` in source order.
    fn visit_node(&mut self, expr: &Expr, infix: &mut HmExpression) -> Result<(), Fatal> {
        match expr {
            Expr::Literal(literal) => {
                let text = context::literal_text(literal);
                let value = context::parse_double(text)
                    .ok_or_else(|| format!("For input string: \"{}\"", text))?;
                infix.add_unnamed_const(value);
            }
            Expr::Ident(id) => {
                let name = resolve_name_with_index(
                    &id.name,
                    id.cycle_index.as_ref(),
                    self.pc,
                    self.errors,
                )?;
                self.visit_primary_id(&name, infix)?;
            }
            Expr::Paren(inner) => {
                infix.open_parenthesis();
                self.visit_node(inner, infix)?;
                infix.close_parenthesis();
            }
            Expr::FuncCall { name, args } => {
                // `visitFunc_and_math_mapping`: the function token is built
                // here (children are NOT traversed); each argument is a
                // separate POLIZ expression with its own error wrapping.
                let variable = {
                    let table = self.table.borrow();
                    // `table.contain` checks the declaring table only —
                    // a user function variable shadows as a math function.
                    if table.contain(name) {
                        table.get(name)
                    } else {
                        None
                    }
                };
                let mut func = match variable {
                    Some(variable) => ExpFunctionOperand::math_function(&variable),
                    None => ExpFunctionOperand::new(name.clone()),
                };
                for arg in args {
                    let arg_expr = self.visit_poliz(arg);
                    func.add_arg_expression(arg_expr);
                }
                infix.add(ExpToken::Function(func));
            }
            Expr::PartialOperand(operand) => {
                let built = self.build_partial_operand(operand, false)?;
                infix.add(ExpToken::Pde(built));
            }
            Expr::Unary { op, operand } => {
                infix.add(ExpToken::Operator(match op {
                    lisma_parser::UnaryOp::Add => ExpOperator::un_plus(),
                    lisma_parser::UnaryOp::Sub => ExpOperator::un_minus(),
                }));
                self.visit_node(operand, infix)?;
            }
            Expr::Not { operand } => {
                infix.add(ExpToken::Operator(ExpOperator::not()));
                self.visit_node(operand, infix)?;
            }
            Expr::Binary { op, lhs, rhs } => {
                self.visit_node(lhs, infix)?;
                infix.add(ExpToken::Operator(binary_operator(*op)?));
                self.visit_node(rhs, infix)?;
            }
        }
        Ok(())
    }

    /// `visitPrimary_id` — built-in constant first (case-insensitive
    /// `pi` / `e` / `g`), then a macro (spliced with its wrapping
    /// parentheses), then a table variable.
    fn visit_primary_id(&mut self, name: &str, infix: &mut HmExpression) -> Result<(), Fatal> {
        if let Some(value) = context::get_const(&name.to_uppercase()) {
            infix.add_unnamed_const(value);
            return Ok(());
        }
        if self.pc.contain_macro(name) {
            // The macro body is stored wrapped in `(` … `)` so its precedence
            // survives the splice.
            if let Some(macro_expression) = self.pc.get_macro(name) {
                for token in macro_expression.tokens() {
                    infix.add(token.clone());
                }
            }
            return Ok(());
        }
        let variable = self
            .table
            .borrow()
            .get(name)
            .ok_or_else(|| format!("The variable {} is not defined.", name))?;
        infix.add_operand(variable);
        Ok(())
    }

    /// `visitPartial_operand*` — builds the `EXPPDEOperand` for one
    /// partial-derivative term without touching the current infix.
    ///
    /// `ignore_if_var_not_exist` mirrors the visitor flag: the declaration
    /// passes build with `true` (an unknown unknown becomes a stub PDE),
    /// the boundary-condition pass with `false` (unknown unknowns are
    /// fatal). Errors are [`Fatal`] — hsm-core throws here unwrapped when
    /// the operand is built directly (PDE declarations, `edge` Neumann
    /// left-hand sides).
    pub fn build_partial_operand(
        &mut self,
        operand: &PartialOperand,
        ignore_if_var_not_exist: bool,
    ) -> Result<ExpPdeOperand, Fatal> {
        match operand {
            // partial_operand_common: D(u, x [, n])
            PartialOperand::D {
                unknown,
                spatial,
                order,
            } => {
                let equation = self.get_unknown_equation(unknown, ignore_if_var_not_exist)?;
                let spatial_variable = self.get_spatial_variable(spatial)?;
                let mut built = ExpPdeOperand::new(equation);
                built.set_first_spatial_variable(Some(spatial_variable));
                built.set_order(pde_order(order)?);
                Ok(built)
            }
            // partial_operand_mixed: DD(u, x, y [, n])
            PartialOperand::Dd {
                unknown,
                spatial_x,
                spatial_y,
                order,
            } => {
                let equation = self.get_unknown_equation(unknown, ignore_if_var_not_exist)?;
                let first = self.get_spatial_variable(spatial_x)?;
                let second = self.get_spatial_variable(spatial_y)?;
                let mut built = ExpPdeOperand::new(equation);
                built.set_first_spatial_variable(Some(first));
                built.set_second_spatial_variable(Some(second));
                built.set_order(pde_order(order)?);
                Ok(built)
            }
            // partial_operand_spatial_common: dx(u [, n]) / dy / dz
            PartialOperand::SpatialCommon {
                func,
                unknown,
                order,
            } => {
                let equation = self.get_unknown_equation(unknown, ignore_if_var_not_exist)?;
                let code = spatial_code(*func);
                let spatial_variable = self.get_spatial_variable(&code)?;
                let mut built = ExpPdeOperand::new(equation);
                built.set_first_spatial_variable(Some(spatial_variable));
                built.set_order(pde_order(order)?);
                Ok(built)
            }
            // partial_operand_spatial_N: dx2(u) / dy3(u) / … (no order arg)
            PartialOperand::SpatialN { func, unknown } => {
                let equation = self.get_unknown_equation(unknown, ignore_if_var_not_exist)?;
                let (code, order_code) = spatial_n_code(*func);
                let spatial_variable = self
                    .table
                    .borrow()
                    .get(&code)
                    .ok_or_else(|| format!("The variable {} is not defined", code))?;
                if !spatial_variable.borrow().is_spatial() {
                    // hsm-core's typo here says "is not defined" (the
                    // spatial_common variant says "is not spatial").
                    return Err(format!("The variable {} is not defined", code));
                }
                let mut built = ExpPdeOperand::new(equation);
                built.set_first_spatial_variable(Some(spatial_variable));
                built.set_order(PdeOrder::from_code(order_code));
                Ok(built)
            }
        }
    }

    /// `getUnknownEquation` (the `ignoreIfVarNotExist = false` path): the
    /// unknown must be a declared equation.
    fn get_unknown_equation(
        &mut self,
        code: &str,
        ignore_if_var_not_exist: bool,
    ) -> Result<Rc<RefCell<HmVariable>>, Fatal> {
        let variable = self.table.borrow().get(code);
        let Some(variable) = variable else {
            if ignore_if_var_not_exist {
                // The declaration passes stub an unknown unknown instead of
                // throwing; the stub is registered by the caller
                // (hsm-core `prepearePde`).
                return Ok(Rc::new(RefCell::new(
                    lisma_hsm::HmVariable::partial_derivative(code),
                )));
            }
            return Err(format!("The variable {} is not defined.", code));
        };
        if !variable.borrow().is_equation() {
            return Err(format!(
                "There is no corresponding equation for the variable {}",
                code
            ));
        }
        Ok(variable)
    }

    /// `getSpatialVariable` — the code must resolve to a spatial variable.
    fn get_spatial_variable(
        &self,
        code: &str,
    ) -> Result<Rc<RefCell<lisma_hsm::HmVariable>>, Fatal> {
        let variable = self
            .table
            .borrow()
            .get(code)
            .ok_or_else(|| format!("The variable {} is not defined", code))?;
        if !variable.borrow().is_spatial() {
            return Err(format!("The variable {} is not spatial", code));
        }
        Ok(variable)
    }
}

/// The binary operator table — `initOperators`. `%` (MOD) is in the grammar's
/// multiplicative level but has no `EXPOperator`: hsm-core throws
/// `unknown operator %`, which the `visit(tree)` wrapper turns into the
/// `error during analysis of the right-hand side. unknown operator %`
/// semantic diagnostic.
fn binary_operator(op: BinaryOp) -> Result<ExpOperator, Fatal> {
    let operator = match op {
        BinaryOp::Or => ExpOperator::or(),
        BinaryOp::And => ExpOperator::and(),
        BinaryOp::Equal => ExpOperator::equal(),
        BinaryOp::NotEqual => ExpOperator::not_equal(),
        BinaryOp::Less => ExpOperator::less(),
        BinaryOp::LessEqual => ExpOperator::less_equal(),
        BinaryOp::Greater => ExpOperator::greater(),
        BinaryOp::GreaterEqual => ExpOperator::greater_equal(),
        BinaryOp::Add => ExpOperator::add(),
        BinaryOp::Sub => ExpOperator::sub(),
        BinaryOp::Mul => ExpOperator::mult(),
        BinaryOp::Div => ExpOperator::div(),
        BinaryOp::Mod => return Err("unknown operator %".to_owned()),
    };
    Ok(operator)
}

/// The partial-operand order literal → `EXPPDEOperand.Order` (no literal →
/// `Order.ONE`; an out-of-range literal → `null`, as `Order.getByCode`
/// returns nothing). An unparseable order literal is a `NumberFormatException`
/// — fatal.
fn pde_order(order: &Option<lisma_parser::Literal>) -> Result<Option<PdeOrder>, Fatal> {
    let Some(literal) = order else {
        return Ok(Some(PdeOrder::One));
    };
    let text = context::literal_text(literal);
    let code: i32 = text
        .parse()
        .map_err(|_| format!("NumberFormatException: For input string: \"{}\"", text))?;
    Ok(PdeOrder::from_code(code))
}

/// `dx` / `dy` / `dz` → the spatial variable code (`funcName.contains("dx")`
/// and friends in hsm-core).
fn spatial_code(func: SpatialFunc) -> String {
    match func {
        SpatialFunc::Dx => "x".to_owned(),
        SpatialFunc::Dy => "y".to_owned(),
        SpatialFunc::Dz => "z".to_owned(),
    }
}

/// `dx2` … `dz4` → (spatial code, order code).
fn spatial_n_code(func: SpatialFuncN) -> (String, i32) {
    let code = match func {
        SpatialFuncN::Dx2 | SpatialFuncN::Dx3 | SpatialFuncN::Dx4 => "x",
        SpatialFuncN::Dy2 | SpatialFuncN::Dy3 | SpatialFuncN::Dy4 => "y",
        SpatialFuncN::Dz2 | SpatialFuncN::Dz3 | SpatialFuncN::Dz4 => "z",
    };
    let order = match func {
        SpatialFuncN::Dx2 | SpatialFuncN::Dy2 | SpatialFuncN::Dz2 => 2,
        SpatialFuncN::Dx3 | SpatialFuncN::Dy3 | SpatialFuncN::Dz3 => 3,
        SpatialFuncN::Dx4 | SpatialFuncN::Dy4 | SpatialFuncN::Dz4 => 4,
    };
    (code.to_owned(), order)
}

// ---------------------------------------------------------------------------
// Infix2PolizConverter
// ---------------------------------------------------------------------------

/// hsm-core `Infix2PolizConverter.convert` — the shunting-yard conversion of
/// an infix token sequence to POLIZ form.
///
/// Operand-like tokens (variables, function calls, PDE operands — all
/// `EXPOperand` subclasses in hsm-core) go straight to the output, popping a
/// pending unary operator first; unary operators are pushed and popped by the
/// next operand; binary operators pop while the stack top binds at least as
/// strongly; parentheses are matched explicitly.
///
/// hsm-core's `Trinar` arity operators match no branch and are dropped; the
/// port does the same. The converter is infallible here: hsm-core throws
/// `EmptyStackException` on a close parenthesis with an empty stack, which the
/// grammar's balanced parentheses make unreachable; the port treats an empty
/// stack as "nothing left to pop".
pub fn to_poliz(input: HmExpression) -> HmExpression {
    let mut poliz = HmExpression::new();
    poliz.set_kind(ExpressionKind::Poliz);
    let mut stack: Vec<ExpToken> = Vec::new();

    for token in input.tokens() {
        match token {
            // `tk instanceof EXPOperand` — operands, function calls and PDE
            // operands (all EXPOperand subclasses) — straight to output.
            ExpToken::Operand(_) | ExpToken::Function(_) | ExpToken::Pde(_) => {
                poliz.add(token.clone());
                try_pop_unary(&mut stack, &mut poliz);
            }
            ExpToken::Operator(operator) => match operator.arity() {
                lisma_hsm::ArityType::Unary => stack.push(token.clone()),
                lisma_hsm::ArityType::Binary => {
                    while let Some(top) = peek_operator(&stack) {
                        if operator.priority() <= top.priority() {
                            poliz.add(stack.pop().expect("non-empty"));
                        } else {
                            break;
                        }
                    }
                    stack.push(token.clone());
                }
                // hsm-core has no branch for Trinar — the token is dropped.
                lisma_hsm::ArityType::Trinar => {}
            },
            ExpToken::Parenthesis(ParenthesisSide::Open) => stack.push(token.clone()),
            ExpToken::Parenthesis(ParenthesisSide::Close) => {
                let mut popped = stack.pop();
                while let Some(token) = popped {
                    if is_open(&token) {
                        break;
                    }
                    poliz.add(token);
                    popped = stack.pop();
                }
                try_pop_unary(&mut stack, &mut poliz);
            }
        }
    }
    while let Some(token) = stack.pop() {
        poliz.add(token);
    }
    poliz
}

fn try_pop_unary(stack: &mut Vec<ExpToken>, poliz: &mut HmExpression) {
    let is_unary = stack
        .last()
        .and_then(|token| match token {
            ExpToken::Operator(operator) if operator.arity() == lisma_hsm::ArityType::Unary => {
                Some(())
            }
            _ => None,
        })
        .is_some();
    if is_unary {
        poliz.add(stack.pop().expect("non-empty"));
    }
}

fn peek_operator(stack: &[ExpToken]) -> Option<&ExpOperator> {
    match stack.last() {
        Some(ExpToken::Operator(operator)) => Some(operator),
        _ => None,
    }
}

fn is_open(token: &ExpToken) -> bool {
    matches!(token, ExpToken::Parenthesis(ParenthesisSide::Open))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::HmVariable;

    fn operand_codes(expression: &HmExpression) -> Vec<String> {
        expression
            .tokens()
            .iter()
            .map(|token| match token {
                ExpToken::Operand(operand) => match operand.variable() {
                    Some(variable) => {
                        let variable = variable.borrow();
                        if variable.is_unnamed_const() {
                            format!("@{}", variable.value().unwrap())
                        } else {
                            variable.code().to_owned()
                        }
                    }
                    None => "null".to_owned(),
                },
                ExpToken::Operator(operator) => operator.to_string(),
                ExpToken::Function(func) => format!("fn:{}", func.name()),
                ExpToken::Pde(operand) => format!("pde:{}", operand.variable().borrow().code()),
                ExpToken::Parenthesis(side) => side.to_string(),
            })
            .collect()
    }

    #[test]
    fn poliz_conversion_precedence() {
        // x + y * z  →  x y z * +
        let mut infix = HmExpression::new();
        let x = Rc::new(RefCell::new(HmVariable::algebraic("x")));
        let y = Rc::new(RefCell::new(HmVariable::algebraic("y")));
        let z = Rc::new(RefCell::new(HmVariable::algebraic("z")));
        infix.add_operand(Rc::clone(&x));
        infix.add(ExpToken::Operator(ExpOperator::add()));
        infix.add_operand(Rc::clone(&y));
        infix.add(ExpToken::Operator(ExpOperator::mult()));
        infix.add_operand(Rc::clone(&z));
        assert_eq!(operand_codes(&to_poliz(infix)), ["x", "y", "z", "*", "+"]);

        // (x + y) * z  →  x y + z *
        let mut infix = HmExpression::new();
        infix.open_parenthesis();
        infix.add_operand(Rc::clone(&x));
        infix.add(ExpToken::Operator(ExpOperator::add()));
        infix.add_operand(Rc::clone(&y));
        infix.close_parenthesis();
        infix.add(ExpToken::Operator(ExpOperator::mult()));
        infix.add_operand(Rc::clone(&z));
        assert_eq!(operand_codes(&to_poliz(infix)), ["x", "y", "+", "z", "*"]);

        // -x + y  →  x unary- y +   (unary pops after the operand)
        let mut infix = HmExpression::new();
        infix.add(ExpToken::Operator(ExpOperator::un_minus()));
        infix.add_operand(Rc::clone(&x));
        infix.add(ExpToken::Operator(ExpOperator::add()));
        infix.add_operand(Rc::clone(&y));
        assert_eq!(operand_codes(&to_poliz(infix)), ["x", "-", "y", "+"]);

        // a * -b  →  a b unary- *
        let mut infix = HmExpression::new();
        infix.add_operand(Rc::clone(&x));
        infix.add(ExpToken::Operator(ExpOperator::mult()));
        infix.add(ExpToken::Operator(ExpOperator::un_minus()));
        infix.add_operand(Rc::clone(&y));
        assert_eq!(operand_codes(&to_poliz(infix)), ["x", "y", "-", "*"]);
    }

    #[test]
    fn poliz_kind_is_postfix() {
        let expression = to_poliz(HmExpression::new());
        assert_eq!(expression.kind(), ExpressionKind::Poliz);
    }
}
