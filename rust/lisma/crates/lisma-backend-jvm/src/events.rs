//! Guard → event-function-group transformation — port of hsm-core's
//! `events/HSMEventFunctionGroupEvaluator`.
//!
//! The solver detects state transitions as zero crossings of *event
//! functions*: continuous expressions whose sign flips at the transition.
//! The evaluator turns a transition guard into those functions by De Morgan
//! duality:
//!
//! 1. split the guard into atomic expressions at the logical operators
//!    (`&&`/`||`) and at the comparison operator that ends each atom;
//! 2. per atom: invert the comparison, bring everything to the left side so
//!    the atom reads `expr < 0` (or `>`/`>=`/`<=` flipped accordingly), and
//!    convert back to POLIZ;
//! 3. join the atoms with the *inverted* logical operator (De Morgan) — the
//!    group's operator is AND when the guard used OR and vice versa.
//!
//! Supported guard shapes (as in the reference): a single arithmetic
//! comparison (`AV > 0`), or several joined only by `&&` or only by `||`.
//! Mixed operators are *not* an error: the reference logs a warning (the
//! shipped toolchain runs a no-op SLF4J logger, so it is silent) and proceeds
//! with the first logical operator — the port does the same.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use lisma_hsm::HmEventFunctionGroup;
use lisma_hsm::HmVariable;
use lisma_hsm::{
    ExpOperand, ExpOperator, ExpToken, HmExpression, OperatorCode, OperatorKind, ParenthesisSide,
};

use crate::converters::{infix_to_poliz, poliz_to_infix};

/// `HSMEventFunctionGroupEvaluator.evaluate` — the event functions of a
/// transition guard.
pub fn evaluate(transition_condition: &HmExpression) -> Result<HmEventFunctionGroup, String> {
    // The reference clones the condition before mutating (deep copy); the IR
    // port clones the token vector — operands keep sharing their variable
    // handles, which the evaluator never mutates.
    let transition_condition_clone = transition_condition.clone();

    let mut event_functions = Vec::new();

    let logical_operators: Vec<ExpOperator> = transition_condition_clone
        .tokens()
        .iter()
        .filter_map(|token| match token {
            ExpToken::Operator(operator) if operator.kind() == OperatorKind::Logical => {
                Some(*operator)
            }
            _ => None,
        })
        .collect();

    // The reference's translator fills operators from a *static* per-code
    // map (`ExpressionVisitor.binaryOperators`), so every comparison operator
    // of one code in the HSM is the same Java object; `SerializationUtils
    // .clone` preserves that identity inside the cloned condition. `evaluate
    // Atomic` mutates its atom's comparison in place — `>`/`>=` atoms leave it
    // inverted — so same-code atoms of one condition read each other's
    // mutations. The value-semantic IR lost the object identity; the `cmp_state`
    // map reproduces it (one effective code per source code, per evaluate call).
    let mut cmp_state: HashMap<OperatorCode, OperatorCode> = HashMap::new();

    // A simple expression without logical operators.
    if logical_operators.is_empty() {
        let event_function = evaluate_atomic(&transition_condition_clone, &mut cmp_state)?;
        event_functions.push(event_function);
        return Ok(HmEventFunctionGroup::new(event_functions));
    }

    let first_operator = logical_operators[0];

    // The reference checks that all logical operators are the same and logs
    // a warning otherwise, then proceeds with the first one. The bundled
    // CLI runs a no-op logger, so the warning is invisible there; the port
    // stays silent and proceeds identically.

    let atomic_guards = split_by_operands(&transition_condition_clone);
    for atomic_guard in &atomic_guards {
        event_functions.push(evaluate_atomic(atomic_guard, &mut cmp_state)?);
    }

    // Inversion of the joining operator (De Morgan): '&&' => '||' and
    // vice versa.
    let operator_code = if first_operator.code() == OperatorCode::And {
        OperatorCode::Or
    } else {
        OperatorCode::And
    };

    Ok(HmEventFunctionGroup::with_operator(
        event_functions,
        operator_code,
    ))
}

fn is_operator_of_kind(token: &ExpToken, kind: OperatorKind) -> bool {
    matches!(token, ExpToken::Operator(operator) if operator.kind() == kind)
}

/// `splitByOperands` — cuts the token list into atomic expressions. Each
/// atom ends after its comparison operator or before the next logical
/// operator; a fragment without tokens is dropped.
fn split_by_operands(expression: &HmExpression) -> Vec<HmExpression> {
    let mut single_expressions = Vec::new();
    let tokens = expression.tokens();
    let mut position = 0usize;

    while position < tokens.len() {
        let mut single_expression = HmExpression::new();
        single_expression.set_kind(expression.kind());

        // The first token of the fragment is consumed before the inner loop.
        let mut token = tokens[position].clone();
        position += 1;

        loop {
            // `i.hasNext()` — the inner loop inspects only consumed tokens.
            if position >= tokens.len() {
                break;
            }
            if is_operator_of_kind(&token, OperatorKind::Logical) {
                break;
            }
            single_expression.add(token.clone());
            if is_operator_of_kind(&token, OperatorKind::Compare) {
                break;
            }
            if position >= tokens.len() {
                break;
            }
            token = tokens[position].clone();
            position += 1;
        }

        if !single_expression.tokens().is_empty() {
            single_expressions.push(single_expression);
        }
    }

    single_expressions
}

/// `evaluateAtomic` — one atomic guard → one event function.
///
/// The comparison is inverted (its reference mutation happens on the
/// fragment, which the evaluator owns), the atom is rebuilt in infix form,
/// the comparison's position splits left from right, `>`/`>=` atoms get both
/// sides multiplied by -1 (and the comparison inverted back), the right side
/// is multiplied by -1 to move it to the left (`ЛЧ < ПЧ` → `ЛЧ - ПЧ < 0`),
/// and the result is converted back to POLIZ. The comparison operator itself
/// does not appear in the result — the event function is the value whose
/// sign the solver tracks.
fn evaluate_atomic(
    atomic_guard: &HmExpression,
    cmp_state: &mut HashMap<OperatorCode, OperatorCode>,
) -> Result<HmExpression, String> {
    // The comparison operator must be the atom's last token (POLIZ form);
    // the reference's cast to EXPOperator fails otherwise (ClassCastException
    // → the compile fails there too).
    let mut guard = atomic_guard.clone();
    let last = guard
        .tokens_mut()
        .last_mut()
        .and_then(|token| match token {
            ExpToken::Operator(operator) => Some(operator),
            _ => None,
        })
        .ok_or_else(|| {
            "HSMEventFunctionGroupEvaluator: atomic guard has no comparison operator".to_owned()
        })?;
    if last.kind() != OperatorKind::Compare {
        return Err(
            "HSMEventFunctionGroupEvaluator: atomic guard's last token is not a comparison operator"
                .to_owned(),
        );
    }
    // The shared operator object of this atom's code may have been left
    // inverted by an earlier same-code atom (see `evaluate`); the mutation
    // starts from its *current* code, not the source one.
    let source_code = last.code();
    let effective_code = cmp_state.get(&source_code).copied().unwrap_or(source_code);
    last.set_code(inverse_operator_code(effective_code));
    let cmp_code = last.code();

    let infix_expression = poliz_to_infix(&guard)?;
    let infix_tokens = infix_expression.tokens();

    // The atom contains exactly one comparison operator (the split cuts at
    // comparison operators); locate it in the rebuilt infix form.
    let cmp_operator_index = infix_tokens
        .iter()
        .position(|token| is_operator_of_kind(token, OperatorKind::Compare))
        .ok_or_else(|| {
            "HSMEventFunctionGroupEvaluator: no comparison operator in the infix form".to_owned()
        })?;

    let mut left_side: Vec<ExpToken> = infix_tokens[..cmp_operator_index].to_vec();
    let mut right_side: Vec<ExpToken> = infix_tokens[cmp_operator_index + 1..].to_vec();

    // If the (inverted) comparison is > or >=, multiply both sides by -1 and
    // invert the comparison back — which also restores the shared operator
    // object to its pre-atom code. Otherwise the object stays inverted for the
    // next same-code atom.
    if cmp_code == OperatorCode::GreaterThan || cmp_code == OperatorCode::GreaterOrEqual {
        left_side = mult_to_minus_one(&left_side, true);
        right_side = mult_to_minus_one(&right_side, true);
        cmp_state.insert(source_code, effective_code);
    } else {
        cmp_state.insert(source_code, cmp_code);
    }

    // Move everything to the left: ЛЧ < ПЧ  =>  ЛЧ - ПЧ < 0.
    let mut all_in_left = HmExpression::new();
    for token in left_side {
        all_in_left.add(token);
    }
    let right_side = mult_to_minus_one(&right_side, false);
    for token in right_side {
        all_in_left.add(token);
    }

    Ok(infix_to_poliz(&all_in_left))
}

/// `multToMinusOne` — wraps the tokens as `[-] 1.0 * ( tokens )`.
///
/// `unary` prefixes the unary minus (used for both sides of a `>`/`>=`
/// inversion); otherwise the binary minus (used to move the right side to
/// the left).
fn mult_to_minus_one(tokens: &[ExpToken], unary: bool) -> Vec<ExpToken> {
    let mut multiplied = Vec::with_capacity(tokens.len() + 6);
    multiplied.push(ExpToken::Operator(if unary {
        ExpOperator::un_minus()
    } else {
        ExpOperator::sub()
    }));
    multiplied.push(ExpToken::Operand(ExpOperand::new(Some(Rc::new(
        RefCell::new(HmVariable::unnamed_const(1.0)),
    )))));
    multiplied.push(ExpToken::Operator(ExpOperator::mult()));
    multiplied.push(ExpToken::Parenthesis(ParenthesisSide::Open));
    multiplied.extend(tokens.iter().cloned());
    multiplied.push(ExpToken::Parenthesis(ParenthesisSide::Close));
    multiplied
}

/// `getInverseOperatorCode` — the comparison inversion (De Morgan); equality
/// comparisons have no inverse and pass through unchanged (the reference's
/// default branch).
fn inverse_operator_code(code: OperatorCode) -> OperatorCode {
    match code {
        OperatorCode::LessThan => OperatorCode::GreaterOrEqual,
        OperatorCode::LessOrEqual => OperatorCode::GreaterThan,
        OperatorCode::GreaterThan => OperatorCode::LessOrEqual,
        OperatorCode::GreaterOrEqual => OperatorCode::LessThan,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::converters::infix_to_poliz;
    use crate::index_provider::EquationIndexProvider;
    use lisma_hsm::{ExpressionKind, Hsm};

    /// Model where every code is an ODE, in declaration order. Returns the
    /// HSM plus the variable handles (the guard's operands point at these).
    fn ode_model(codes: &[&str]) -> (Hsm, Vec<Rc<RefCell<HmVariable>>>) {
        let hsm = Hsm::new();
        let mut handles = Vec::with_capacity(codes.len());
        {
            let table_handle = hsm.variable_table();
            let mut table = table_handle.borrow_mut();
            for code in codes {
                let handle = Rc::new(RefCell::new(HmVariable::derivative(*code)));
                handles.push(Rc::clone(&handle));
                table.add(handle);
            }
        }
        (hsm, handles)
    }

    /// Builds a POLIZ guard from an infix expression (the translator stores
    /// guards in POLIZ form) and renders its event functions the way
    /// `renderGuards` does.
    fn render_guard(hsm: &Hsm, infix: &HmExpression) -> String {
        let poliz = infix_to_poliz(infix);
        let group = evaluate(&poliz).unwrap();
        let provider = EquationIndexProvider::new(hsm).expect("java hash order");
        crate::expression_builder::build_expression_for(
            &provider,
            &group.expressions()[0],
            false,
            true,
        )
        .unwrap()
    }

    #[test]
    fn single_comparison_renders_event_function() {
        // y < 0  ->  -1.0 * y[0] - 1.0 * (-1.0 * 0.0)
        let (hsm, handles) = ode_model(&["y"]);
        let mut infix = HmExpression::new();
        infix.add_operand(Rc::clone(&handles[0]));
        infix.add(ExpToken::Operator(ExpOperator::less()));
        infix.add_unnamed_const(0.0);
        assert_eq!(
            render_guard(&hsm, &infix),
            "- 1.0 * y[0] - 1.0 * ( - 1.0 * 0.0 ) "
        );
    }

    #[test]
    fn single_comparison_greater_and_equals() {
        // y > 1  ->  y[0] - 1.0 * 1.0
        let (hsm, handles) = ode_model(&["y"]);
        let mut infix = HmExpression::new();
        infix.add_operand(Rc::clone(&handles[0]));
        infix.add(ExpToken::Operator(ExpOperator::greater()));
        infix.add_unnamed_const(1.0);
        assert_eq!(render_guard(&hsm, &infix), "y[0] - 1.0 * 1.0 ");

        // y <= 1  ->  -1.0 * y[0] - 1.0 * (-1.0 * 1.0)
        let mut infix = HmExpression::new();
        infix.add_operand(Rc::clone(&handles[0]));
        infix.add(ExpToken::Operator(ExpOperator::less_equal()));
        infix.add_unnamed_const(1.0);
        assert_eq!(
            render_guard(&hsm, &infix),
            "- 1.0 * y[0] - 1.0 * ( - 1.0 * 1.0 ) "
        );
    }

    #[test]
    fn single_comparison_equality() {
        // y == 1  ->  y[0] - 1.0 * 1.0
        let (hsm, handles) = ode_model(&["y"]);
        let mut infix = HmExpression::new();
        infix.add_operand(Rc::clone(&handles[0]));
        infix.add(ExpToken::Operator(ExpOperator::equal()));
        infix.add_unnamed_const(1.0);
        assert_eq!(render_guard(&hsm, &infix), "y[0] - 1.0 * 1.0 ");
    }

    #[test]
    fn logical_and_splits_into_two_groups() {
        // (y > 0) && (z < 0) — distinct comparison codes, so the shared-operator
        // mutation does not interfere between the atoms.
        let (hsm, handles) = ode_model(&["y", "z"]);
        let mut infix = HmExpression::new();
        infix.add_operand(Rc::clone(&handles[0]));
        infix.add(ExpToken::Operator(ExpOperator::greater()));
        infix.add_unnamed_const(0.0);
        infix.add(ExpToken::Operator(ExpOperator::and()));
        infix.add_operand(Rc::clone(&handles[1]));
        infix.add(ExpToken::Operator(ExpOperator::less()));
        infix.add_unnamed_const(0.0);

        let poliz = infix_to_poliz(&infix);
        let group = evaluate(&poliz).unwrap();
        // De Morgan inversion: the '&&' guard joins its event functions
        // with '||' (the reference inverts the combining operator).
        assert_eq!(group.operator_code(), Some(OperatorCode::Or));
        assert_eq!(group.expressions().len(), 2);
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        assert_eq!(
            crate::expression_builder::build_expression_for(
                &provider,
                &group.expressions()[0],
                false,
                true
            )
            .unwrap(),
            "y[0] - 1.0 * 0.0 "
        );
        assert_eq!(
            crate::expression_builder::build_expression_for(
                &provider,
                &group.expressions()[1],
                false,
                true
            )
            .unwrap(),
            // DE operands render with the state-vector prefix `y[idx]`; the
            // '<' atom brings everything to the left negated.
            "- 1.0 * y[1] - 1.0 * ( - 1.0 * 0.0 ) "
        );
    }

    #[test]
    fn same_code_comparisons_share_the_mutated_operator() {
        // (y > 0) && (z > 0) — the reference's translator shares one operator
        // object per code (static map); the first '>' atom leaves it inverted,
        // so the second '>' atom reads '<=' and renders the flipped form.
        let (hsm, handles) = ode_model(&["y", "z"]);
        let mut infix = HmExpression::new();
        infix.add_operand(Rc::clone(&handles[0]));
        infix.add(ExpToken::Operator(ExpOperator::greater()));
        infix.add_unnamed_const(0.0);
        infix.add(ExpToken::Operator(ExpOperator::and()));
        infix.add_operand(Rc::clone(&handles[1]));
        infix.add(ExpToken::Operator(ExpOperator::greater()));
        infix.add_unnamed_const(0.0);

        let poliz = infix_to_poliz(&infix);
        let group = evaluate(&poliz).unwrap();
        assert_eq!(group.expressions().len(), 2);
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        assert_eq!(
            crate::expression_builder::build_expression_for(
                &provider,
                &group.expressions()[0],
                false,
                true
            )
            .unwrap(),
            "y[0] - 1.0 * 0.0 "
        );
        assert_eq!(
            crate::expression_builder::build_expression_for(
                &provider,
                &group.expressions()[1],
                false,
                true
            )
            .unwrap(),
            "- 1.0 * y[1] - 1.0 * ( - 1.0 * 0.0 ) "
        );
    }

    #[test]
    fn logical_or_splits_into_two_groups() {
        // (y > 0) || (z > 0)
        let (_hsm, handles) = ode_model(&["y", "z"]);
        let mut infix = HmExpression::new();
        infix.add_operand(Rc::clone(&handles[0]));
        infix.add(ExpToken::Operator(ExpOperator::greater()));
        infix.add_unnamed_const(0.0);
        infix.add(ExpToken::Operator(ExpOperator::or()));
        infix.add_operand(Rc::clone(&handles[1]));
        infix.add(ExpToken::Operator(ExpOperator::greater()));
        infix.add_unnamed_const(0.0);

        let poliz = infix_to_poliz(&infix);
        let group = evaluate(&poliz).unwrap();
        // De Morgan inversion: the '||' guard joins with '&&'.
        assert_eq!(group.operator_code(), Some(OperatorCode::And));
        assert_eq!(group.expressions().len(), 2);
    }

    #[test]
    fn kind_is_preserved_through_the_split() {
        // (y < 0) && (z > 1) — well-formed infix with operands.
        let (_hsm, handles) = ode_model(&["y", "z"]);
        let poliz = infix_to_poliz(&{
            let mut infix = HmExpression::new();
            infix.open_parenthesis();
            infix.add_operand(Rc::clone(&handles[0]));
            infix.add(ExpToken::Operator(ExpOperator::less()));
            infix.add_unnamed_const(0.0);
            infix.close_parenthesis();
            infix.add(ExpToken::Operator(ExpOperator::and()));
            infix.open_parenthesis();
            infix.add_operand(Rc::clone(&handles[1]));
            infix.add(ExpToken::Operator(ExpOperator::greater()));
            infix.add_unnamed_const(1.0);
            infix.close_parenthesis();
            infix
        });
        assert_eq!(poliz.kind(), ExpressionKind::Poliz);
        let group = evaluate(&poliz).unwrap();
        // De Morgan inversion of '&&'.
        assert_eq!(group.operator_code(), Some(OperatorCode::Or));
        assert_eq!(group.expressions().len(), 2);
    }
}
