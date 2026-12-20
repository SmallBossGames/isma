//! Expression-form converters — port of hsm-core's
//! `service/Poliz2InfixConverter` (via `lisma-backend-jvm`'s port).
//!
//! The IR stores expressions in postfix (POLIZ) form and rebuilds infix form
//! for rendering; the emitted source (and thereby the simulation) depends on
//! the converter's exact output, so it is kept byte-faithful to the
//! reference, quirks included. (`Infix2PolizConverter` lands with the
//! hybrid machinery — the event-function evaluator is its only consumer.)

use lisma_hsm::{ArityType, ExpOperator, ExpToken, HmExpression};

#[derive(Debug, Clone)]
enum Node {
    /// A leaf operand token — a variable reference, a function call or a PDE
    /// operand. hsm-core's operand stack holds `EXPOperand`, and
    /// `EXPFunctionOperand`/`EXPPDEOperand` are its subtypes, so all three
    /// IR variants are operand-like here.
    Operand(ExpToken),
    /// A binary sub-expression (`InfixTreeNode`).
    Binary {
        need_paren: bool,
        operator: ExpOperator,
        left: Box<Node>,
        right: Box<Node>,
    },
    /// A unary sub-expression (`InfixTreeNodeUnary`).
    Unary {
        need_paren: bool,
        operator: ExpOperator,
        left: Box<Node>,
    },
}

impl Node {
    fn set_need_paren(&mut self) {
        match self {
            Node::Operand(_) => {}
            Node::Binary { need_paren, .. } | Node::Unary { need_paren, .. } => {
                *need_paren = true;
            }
        }
    }

    fn make_expression(&self, out: &mut HmExpression) {
        match self {
            Node::Operand(token) => out.add(token.clone()),
            Node::Unary {
                need_paren,
                operator,
                left,
            } => {
                // InfixTreeNodeUnary: operator first, operand parenthesized.
                out.add(ExpToken::Operator(*operator));
                if *need_paren {
                    out.open_parenthesis();
                }
                left.make_expression(out);
                if *need_paren {
                    out.close_parenthesis();
                }
            }
            Node::Binary {
                need_paren,
                operator,
                left,
                right,
            } => {
                if *need_paren {
                    out.open_parenthesis();
                }
                left.make_expression(out);
                out.add(ExpToken::Operator(*operator));
                right.make_expression(out);
                if *need_paren {
                    out.close_parenthesis();
                }
            }
        }
    }
}

/// `Poliz2InfixConverter` — postfix expression → infix token sequence.
///
/// Builds an operator-precedence tree over the operands (each node records
/// whether it needs parentheses: a child whose operator binds no stronger
/// than the parent gets parenthesized), then flattens it back into a token
/// list. Unary nodes render as `op operand`; binary as `left op right`.
pub fn poliz_to_infix(input: &HmExpression) -> Result<HmExpression, String> {
    // hsm-core's `Stack<EXPOperand>`.
    let mut operands: Vec<Node> = Vec::new();
    for token in input.tokens() {
        match token {
            ExpToken::Operand(_) | ExpToken::Function(_) | ExpToken::Pde(_) => {
                operands.push(Node::Operand(token.clone()))
            }
            ExpToken::Operator(operator) => match operator.arity() {
                ArityType::Binary => {
                    let mut right = pop_operand(&mut operands)?;
                    let mut left = pop_operand(&mut operands)?;
                    // Parenthesize children that bind no stronger than this
                    // operator (the reference checks the popped operands
                    // before the move into the node).
                    if child_binds_no_stronger(&left, *operator) {
                        left.set_need_paren();
                    }
                    if child_binds_no_stronger(&right, *operator) {
                        right.set_need_paren();
                    }
                    operands.push(Node::Binary {
                        need_paren: false,
                        operator: *operator,
                        left: Box::new(left),
                        right: Box::new(right),
                    });
                }
                ArityType::Unary => {
                    let mut left = pop_operand(&mut operands)?;
                    if child_binds_no_stronger(&left, *operator) {
                        left.set_need_paren();
                    }
                    operands.push(Node::Unary {
                        need_paren: false,
                        operator: *operator,
                        left: Box::new(left),
                    });
                }
                ArityType::Trinar => {}
            },
            _ => {}
        }
    }
    if operands.len() > 1 {
        return Err("Poliz2InfixConverter: operator size at the end more then 1!".to_owned());
    }

    let mut infix = HmExpression::new();
    if let Some(root) = operands.pop() {
        root.make_expression(&mut infix);
    }
    Ok(infix)
}

/// Whether a popped child operand binds no stronger than its new parent
/// operator (then the child gets parenthesized on rendering).
fn child_binds_no_stronger(child: &Node, parent: ExpOperator) -> bool {
    match child {
        Node::Operand(_) => false,
        Node::Binary { operator, .. } | Node::Unary { operator, .. } => {
            operator.priority() <= parent.priority()
        }
    }
}

fn pop_operand(operands: &mut Vec<Node>) -> Result<Node, String> {
    operands
        .pop()
        .ok_or_else(|| "Poliz2InfixConverter: operand stack underflow".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::{ExpOperator, HmVariable, ParenthesisSide};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn var(code: &str) -> Rc<RefCell<HmVariable>> {
        Rc::new(RefCell::new(HmVariable::algebraic(code)))
    }

    /// `a + b * c` in POLIZ (postfix).
    fn poliz_abc() -> HmExpression {
        let mut exp = HmExpression::new();
        exp.add_operand(var("a"));
        exp.add_operand(var("b"));
        exp.add_operand(var("c"));
        exp.add(ExpToken::Operator(ExpOperator::mult()));
        exp.add(ExpToken::Operator(ExpOperator::add()));
        exp.set_kind(lisma_hsm::ExpressionKind::Poliz);
        exp
    }

    #[test]
    fn poliz_rebuilds_infix_with_precedence_parens() {
        // a + b * c — the multiplication binds tighter: no parens needed.
        let infix = poliz_to_infix(&poliz_abc()).unwrap();
        let tokens: Vec<_> = infix
            .tokens()
            .iter()
            .map(|t| match t {
                ExpToken::Operand(o) => o.variable().unwrap().borrow().code().to_owned(),
                ExpToken::Operator(o) => o.code().to_string(),
                ExpToken::Parenthesis(ParenthesisSide::Open) => "(".to_owned(),
                ExpToken::Parenthesis(ParenthesisSide::Close) => ")".to_owned(),
                _ => "?".to_owned(),
            })
            .collect();
        assert_eq!(tokens, ["a", "+", "b", "*", "c"]);

        // (a + b) * c — the addition binds weaker: parenthesized.
        // As POLIZ: a b + c *
        let mut poliz = HmExpression::new();
        poliz.add_operand(var("a"));
        poliz.add_operand(var("b"));
        poliz.add(ExpToken::Operator(ExpOperator::add()));
        poliz.add_operand(var("c"));
        poliz.add(ExpToken::Operator(ExpOperator::mult()));
        let infix = poliz_to_infix(&poliz).unwrap();
        let rendered: Vec<_> = infix
            .tokens()
            .iter()
            .map(|t| match t {
                ExpToken::Operand(o) => o.variable().unwrap().borrow().code().to_owned(),
                ExpToken::Operator(o) => o.code().to_string(),
                ExpToken::Parenthesis(ParenthesisSide::Open) => "(".to_owned(),
                ExpToken::Parenthesis(ParenthesisSide::Close) => ")".to_owned(),
                _ => "?".to_owned(),
            })
            .collect();
        assert_eq!(rendered, ["(", "a", "+", "b", ")", "*", "c"]);
    }

    #[test]
    fn unary_renders_prefix() {
        // -a (unary minus over an operand).
        let mut poliz = HmExpression::new();
        poliz.add_operand(var("a"));
        poliz.add(ExpToken::Operator(ExpOperator::un_minus()));
        poliz.set_kind(lisma_hsm::ExpressionKind::Poliz);
        let infix = poliz_to_infix(&poliz).unwrap();
        assert_eq!(infix.tokens().len(), 2);
    }

    #[test]
    fn operand_underflow_is_rejected() {
        let mut poliz = HmExpression::new();
        poliz.add(ExpToken::Operator(ExpOperator::add()));
        poliz.set_kind(lisma_hsm::ExpressionKind::Poliz);
        let result = poliz_to_infix(&poliz);
        assert!(result.is_err());
    }

    #[test]
    fn empty_expression_renders_empty() {
        let poliz = HmExpression::new();
        let infix = poliz_to_infix(&poliz).unwrap();
        assert!(infix.tokens().is_empty());
    }
}
