//! Expression-form converters — ports of hsm-core's
//! `service/Infix2PolizConverter` and `service/Poliz2InfixConverter`
//! (both via `lisma-backend-jvm`'s ports).
//!
//! The IR stores expressions in postfix (POLIZ) form and rebuilds infix form
//! for rendering; the event-function evaluator works in both directions. The
//! two converters are kept byte-faithful to the reference, quirks included —
//! the emitted source (and thereby the simulation) depends on their exact
//! output.

use lisma_hsm::{ArityType, ExpOperator, ExpToken, HmExpression};

/// `Infix2PolizConverter` — infix token sequence → postfix expression.
///
/// Shunting-yard over the token list: operands go straight out; unary
/// operators are pushed and popped as soon as the token after them allows
/// (`try_pop_un_o`); binary operators pop while the stack top binds at least
/// as strongly; parentheses are matched and dropped.
pub fn infix_to_poliz(input: &HmExpression) -> HmExpression {
    let mut poliz = HmExpression::new();
    poliz.set_kind(lisma_hsm::ExpressionKind::Poliz);
    // hsm-core's `Stack<EXPToken>` — operator stack.
    let mut temp: Vec<ExpToken> = Vec::new();

    for token in input.tokens() {
        if matches!(
            token,
            ExpToken::Operand(_) | ExpToken::Function(_) | ExpToken::Pde(_)
        ) {
            // hsm-core's `tk instanceof EXPOperand` — function calls and PDE
            // operands are `EXPOperand` subtypes and behave as operands.
            poliz.add(token.clone());
            try_pop_un_o(&mut poliz, &mut temp);
        } else if is_unary_operand(token) {
            temp.push(token.clone());
        } else if is_binary_operand(token) {
            let operator = as_operator(token).expect("binary token is an operator");
            while let Some(peek) = peek_operator(&temp) {
                if operator.priority() <= peek.priority() {
                    poliz.add(temp.pop().expect("peek guaranteed a pop"));
                } else {
                    break;
                }
            }
            temp.push(token.clone());
        } else if is_open(token) {
            temp.push(token.clone());
        } else if is_close(token) {
            // Pop until the matching open parenthesis; the open one is
            // dropped (parens do not survive into POLIZ).
            let mut pop_token = temp.pop();
            while let Some(token) = pop_token {
                if is_open(&token) {
                    break;
                }
                poliz.add(token);
                pop_token = temp.pop();
            }
            try_pop_un_o(&mut poliz, &mut temp);
        }
    }
    while let Some(token) = temp.pop() {
        poliz.add(token);
    }
    poliz
}

fn is_close(token: &ExpToken) -> bool {
    matches!(
        token,
        ExpToken::Parenthesis(lisma_hsm::ParenthesisSide::Close)
    )
}

fn is_open(token: &ExpToken) -> bool {
    matches!(
        token,
        ExpToken::Parenthesis(lisma_hsm::ParenthesisSide::Open)
    )
}

fn as_operator(token: &ExpToken) -> Option<ExpOperator> {
    match token {
        ExpToken::Operator(operator) => Some(*operator),
        _ => None,
    }
}

fn peek_operator(temp: &[ExpToken]) -> Option<ExpOperator> {
    temp.last().and_then(as_operator)
}

/// `tryPopUnO` — pops the stack top into the output when it is a unary
/// operator (unary operators bind tighter than everything that follows).
fn try_pop_un_o(poliz: &mut HmExpression, temp: &mut Vec<ExpToken>) {
    let is_unary = temp.last().is_some_and(is_unary_operand);
    if is_unary {
        let token = temp.pop().expect("checked by is_some_and");
        poliz.add(token);
    }
}

fn is_unary_operand(token: &ExpToken) -> bool {
    as_operator(token).is_some_and(|o| o.arity() == ArityType::Unary)
}

fn is_binary_operand(token: &ExpToken) -> bool {
    as_operator(token).is_some_and(|o| o.arity() == ArityType::Binary)
}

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

    /// `a + b * c` in infix.
    fn infix_abc() -> HmExpression {
        let mut exp = HmExpression::new();
        exp.add_operand(var("a"));
        exp.add(ExpToken::Operator(ExpOperator::add()));
        exp.add_operand(var("b"));
        exp.add(ExpToken::Operator(ExpOperator::mult()));
        exp.add_operand(var("c"));
        exp
    }

    #[test]
    fn infix_to_poliz_respects_precedence() {
        let poliz = infix_to_poliz(&infix_abc());
        // a b c * +
        let codes: Vec<String> = poliz.tokens().iter().map(ToString::to_string).collect();
        assert_eq!(codes, vec!["a", "b", "c", "*", "+"]);
    }

    fn rendered_tokens(exp: &HmExpression) -> Vec<String> {
        exp.tokens().iter().map(ToString::to_string).collect()
    }

    #[test]
    fn round_trip_through_both_converters() {
        let poliz = infix_to_poliz(&infix_abc());
        let infix = poliz_to_infix(&poliz).unwrap();
        // Re-converting the rebuilt infix form yields the same POLIZ.
        assert_eq!(
            rendered_tokens(&infix_to_poliz(&infix)),
            rendered_tokens(&poliz)
        );
    }

    #[test]
    fn parentheses_survive_the_round_trip() {
        // (a + b) * c
        let mut exp = HmExpression::new();
        exp.open_parenthesis();
        exp.add_operand(var("a"));
        exp.add(ExpToken::Operator(ExpOperator::add()));
        exp.add_operand(var("b"));
        exp.close_parenthesis();
        exp.add(ExpToken::Operator(ExpOperator::mult()));
        exp.add_operand(var("c"));

        let poliz = infix_to_poliz(&exp);
        let infix = poliz_to_infix(&poliz).unwrap();
        let rendered: String = infix.tokens().iter().map(ToString::to_string).collect();
        assert_eq!(rendered, "(a+b)*c");
    }

    #[test]
    fn unary_operator_binds_tightest() {
        // -a * b  ->  (-a) * b in POLIZ: a, un_minus pops right after the operand
        let mut exp = HmExpression::new();
        exp.add(ExpToken::Operator(ExpOperator::un_minus()));
        exp.add_operand(var("a"));
        exp.add(ExpToken::Operator(ExpOperator::mult()));
        exp.add_operand(var("b"));

        let poliz = infix_to_poliz(&exp);
        let rendered: Vec<String> = poliz.tokens().iter().map(ToString::to_string).collect();
        assert_eq!(rendered, vec!["a", "-", "b", "*"]);
    }
}
