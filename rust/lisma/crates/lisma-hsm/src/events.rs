//! Event functions — port of hsm-core's `events/` package
//! (`HSMEventFunctionGroup`).
//!
//! A group holds the event functions of a transition guard together with
//! the operator (AND/OR) that joins them. The guard → group transformation
//! (`HSMEventFunctionGroupEvaluator`) is *not* part of the data model: it is
//! a codegen-time concern built on the expression converters and lives with
//! the JVM backend.

use crate::exp::{HmExpression, OperatorCode};

/// A group of event functions — hsm-core `HSMEventFunctionGroup`.
///
/// `operator_code` joins the event functions (`AND`/`OR`); it is `None`
/// when the group holds a single event function.
#[derive(Debug, Clone)]
pub struct HmEventFunctionGroup {
    expressions: Vec<HmExpression>,
    operator_code: Option<OperatorCode>,
}

impl HmEventFunctionGroup {
    /// The single-event-function constructor: requires exactly one
    /// expression (panics otherwise — hsm-core throws
    /// `IllegalArgumentException`).
    pub fn new(expressions: Vec<HmExpression>) -> Self {
        assert_eq!(
            expressions.len(),
            1,
            "Illegal size of the expressions: expected 1 but actual was {}. \
             This constructor is only used for 1 event function.",
            expressions.len()
        );
        Self {
            expressions,
            operator_code: None,
        }
    }

    /// The multi-event-function constructor: `operator_code` joins the
    /// functions. hsm-core's validation for this constructor is commented
    /// out, so none is applied here either.
    pub fn with_operator(expressions: Vec<HmExpression>, operator_code: OperatorCode) -> Self {
        Self {
            expressions,
            operator_code: Some(operator_code),
        }
    }

    /// The event function expressions.
    pub fn expressions(&self) -> &[HmExpression] {
        &self.expressions
    }

    /// The operator joining the event functions, if any.
    pub fn operator_code(&self) -> Option<OperatorCode> {
        self.operator_code
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exp::HmExpression;

    #[test]
    fn single_event_function_group() {
        let group = HmEventFunctionGroup::new(vec![HmExpression::const_expr(1.0)]);
        assert_eq!(group.expressions().len(), 1);
        assert!(group.operator_code().is_none());
    }

    #[test]
    fn single_constructor_rejects_other_sizes() {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            HmEventFunctionGroup::new(vec![]);
        }));
        assert!(result.is_err());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            HmEventFunctionGroup::new(vec![HmExpression::zero(), HmExpression::zero()]);
        }));
        assert!(result.is_err());
    }

    #[test]
    fn operator_joined_group() {
        let group = HmEventFunctionGroup::with_operator(
            vec![HmExpression::zero(), HmExpression::const_expr(1.0)],
            OperatorCode::Or,
        );
        assert_eq!(group.expressions().len(), 2);
        assert_eq!(group.operator_code(), Some(OperatorCode::Or));
    }
}
