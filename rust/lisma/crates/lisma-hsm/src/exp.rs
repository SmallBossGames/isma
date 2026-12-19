//! Expressions — port of hsm-core's `exp/` package.
//!
//! An [`HmExpression`] is a typed token sequence with a representation kind
//! ([`ExpressionKind::Infix`] or [`ExpressionKind::Poliz`] — reverse Polish).
//! hsm-core stores and computes in postfix form and rebuilds infix form for
//! display; the converter services (`Infix2PolizConverter`,
//! `Poliz2InfixConverter`) are *not* part of the data model and live with
//! the consumers that need them (the JVM backend's renderer and the event
//! function evaluator).
//!
//! The hsm-core token class hierarchy (`EXPOperand` ← `EXPFunctionOperand` ←
//! `EXPMathFunction`, `EXPPDEOperand`, `EXPOperator`, `EXPParenthesis`) is
//! modelled as the [`ExpToken`] enum. `EXPMathFunction` — the only thing it
//! adds over `EXPFunctionOperand` is a link to the user-function variable —
//! is merged into [`ExpFunctionOperand::variable`] with the dedicated
//! constructor [`ExpFunctionOperand::math_function`].

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use crate::var::HmVariable;

/// An expression: a typed token sequence in infix or postfix form.
#[derive(Debug, Clone, Default)]
pub struct HmExpression {
    kind: ExpressionKind,
    tokens: Vec<ExpToken>,
}

/// The representation form of an [`HmExpression`] (hsm-core
/// `HMExpression.Type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ExpressionKind {
    /// Infix form — the form expressions are built in.
    #[default]
    Infix,
    /// Reverse-Polish (postfix) form — the form used for storage and
    /// computation.
    Poliz,
}

impl HmExpression {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn kind(&self) -> ExpressionKind {
        self.kind
    }

    pub fn set_kind(&mut self, kind: ExpressionKind) {
        self.kind = kind;
    }

    /// Appends a token (hsm-core `add`).
    pub fn add(&mut self, token: ExpToken) {
        self.tokens.push(token);
    }

    /// Appends a variable operand (hsm-core `addOperand`). The variable is
    /// stored as a shared handle — pass the same handle the variable tables
    /// hold so mutations stay visible.
    pub fn add_operand(&mut self, variable: Rc<RefCell<HmVariable>>) {
        self.tokens
            .push(ExpToken::Operand(ExpOperand::new(Some(variable))));
    }

    /// Appends a numeric literal as an unnamed-constant operand (hsm-core
    /// `addUnnamedConst`).
    pub fn add_unnamed_const(&mut self, value: f64) {
        self.add_operand(Rc::new(RefCell::new(HmVariable::unnamed_const(value))));
    }

    /// Appends an opening parenthesis (hsm-core `openParenthesis`).
    pub fn open_parenthesis(&mut self) {
        self.tokens
            .push(ExpToken::Parenthesis(ParenthesisSide::Open));
    }

    /// Appends a closing parenthesis (hsm-core `closeParenthesis`).
    pub fn close_parenthesis(&mut self) {
        self.tokens
            .push(ExpToken::Parenthesis(ParenthesisSide::Close));
    }

    pub fn tokens(&self) -> &[ExpToken] {
        &self.tokens
    }

    pub fn tokens_mut(&mut self) -> &mut Vec<ExpToken> {
        &mut self.tokens
    }

    /// `HMExpression.getConst(value)` — an expression holding a single
    /// unnamed constant.
    pub fn const_expr(value: f64) -> Self {
        let mut expression = Self::new();
        expression.add_unnamed_const(value);
        expression
    }

    /// `HMExpression.getZero()` — the constant expression `0`.
    pub fn zero() -> Self {
        Self::const_expr(0.0)
    }
}

impl fmt::Display for HmExpression {
    /// Renders the token sequence in stored order. hsm-core's
    /// `toString(sb, toInfix)` converts POLIZ → infix first; those
    /// converters live in the consuming crates, so a POLIZ expression
    /// renders in postfix order here. Each token is followed by a space,
    /// as in hsm-core.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for token in &self.tokens {
            write!(f, "{token} ")?;
        }
        Ok(())
    }
}

/// One token of an [`HmExpression`] (hsm-core `EXPToken` hierarchy).
#[derive(Debug, Clone)]
pub enum ExpToken {
    /// A reference to a model variable (hsm-core `EXPOperand`). The
    /// variable is optional in hsm-core (default constructor leaves it
    /// `null`).
    Operand(ExpOperand),
    /// An operator (hsm-core `EXPOperator`).
    Operator(ExpOperator),
    /// A call of a named function (hsm-core `EXPFunctionOperand`, including
    /// `EXPMathFunction` — see [`ExpFunctionOperand::variable`]).
    Function(ExpFunctionOperand),
    /// A partial derivative (hsm-core `EXPPDEOperand`).
    Pde(ExpPdeOperand),
    /// A parenthesis (hsm-core `EXPParenthesis`).
    Parenthesis(ParenthesisSide),
}

impl fmt::Display for ExpToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExpToken::Operand(operand) => write!(f, "{operand}"),
            ExpToken::Operator(operator) => write!(f, "{operator}"),
            ExpToken::Function(function) => write!(f, "{function}"),
            ExpToken::Pde(operand) => write!(f, "{operand}"),
            ExpToken::Parenthesis(side) => write!(f, "{side}"),
        }
    }
}

/// A variable operand — hsm-core `EXPOperand`.
#[derive(Debug, Clone)]
pub struct ExpOperand {
    variable: Option<Rc<RefCell<HmVariable>>>,
}

impl ExpOperand {
    pub fn new(variable: Option<Rc<RefCell<HmVariable>>>) -> Self {
        Self { variable }
    }

    /// The referenced variable (hsm-core `getVariable`).
    pub fn variable(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        self.variable.as_ref()
    }

    /// Re-points the operand at another variable (hsm-core `setVariable`) —
    /// the FDM transform uses this to rewire operands onto table objects.
    pub fn set_variable(&mut self, variable: Option<Rc<RefCell<HmVariable>>>) {
        self.variable = variable;
    }
}

impl fmt::Display for ExpOperand {
    /// An unnamed constant renders as its value, any other variable as its
    /// code (hsm-core `HMExpression.toString` operand branch).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.variable {
            None => Ok(()),
            Some(variable) => {
                let variable = variable.borrow();
                if variable.is_unnamed_const() {
                    write!(f, "{}", variable.value().expect("unnamed const value"))
                } else {
                    write!(f, "{}", variable.code())
                }
            }
        }
    }
}

/// An operator — hsm-core `EXPOperator`.
#[derive(Debug, Clone, Copy)]
pub struct ExpOperator {
    code: OperatorCode,
    kind: OperatorKind,
    arity: ArityType,
    priority: i32,
}

impl ExpOperator {
    fn new(code: OperatorCode, kind: OperatorKind, arity: ArityType, priority: i32) -> Self {
        Self {
            code,
            kind,
            arity,
            priority,
        }
    }

    pub fn code(&self) -> OperatorCode {
        self.code
    }

    pub fn set_code(&mut self, code: OperatorCode) {
        self.code = code;
    }

    /// The operator's class (hsm-core `EXPOperator.Type`): algebraic,
    /// comparison or logical.
    pub fn kind(&self) -> OperatorKind {
        self.kind
    }

    pub fn set_kind(&mut self, kind: OperatorKind) {
        self.kind = kind;
    }

    pub fn arity(&self) -> ArityType {
        self.arity
    }

    pub fn set_arity(&mut self, arity: ArityType) {
        self.arity = arity;
    }

    /// Binding priority — the larger, the stronger the operator binds.
    pub fn priority(&self) -> i32 {
        self.priority
    }

    pub fn set_priority(&mut self, priority: i32) {
        self.priority = priority;
    }

    // The operator factories of hsm-core `EXPOperator`, with the same
    // priorities: unary `+`/`-` (92/91), `not` (90), `*` `/` (80),
    // `+` `-` (70), `<` `<=` (60), `>` `>=` (50), `==` (40), `!=` (30),
    // `and` (20), `or` (10).

    pub fn un_plus() -> Self {
        Self::new(
            OperatorCode::Addition,
            OperatorKind::Algebraic,
            ArityType::Unary,
            92,
        )
    }

    pub fn un_minus() -> Self {
        Self::new(
            OperatorCode::Subtraction,
            OperatorKind::Algebraic,
            ArityType::Unary,
            91,
        )
    }

    pub fn not() -> Self {
        Self::new(
            OperatorCode::Not,
            OperatorKind::Logical,
            ArityType::Unary,
            90,
        )
    }

    pub fn mult() -> Self {
        Self::new(
            OperatorCode::Multiplication,
            OperatorKind::Algebraic,
            ArityType::Binary,
            80,
        )
    }

    pub fn div() -> Self {
        Self::new(
            OperatorCode::Division,
            OperatorKind::Algebraic,
            ArityType::Binary,
            80,
        )
    }

    pub fn add() -> Self {
        Self::new(
            OperatorCode::Addition,
            OperatorKind::Algebraic,
            ArityType::Binary,
            70,
        )
    }

    pub fn sub() -> Self {
        Self::new(
            OperatorCode::Subtraction,
            OperatorKind::Algebraic,
            ArityType::Binary,
            70,
        )
    }

    pub fn less() -> Self {
        Self::new(
            OperatorCode::LessThan,
            OperatorKind::Compare,
            ArityType::Binary,
            60,
        )
    }

    pub fn less_equal() -> Self {
        Self::new(
            OperatorCode::LessOrEqual,
            OperatorKind::Compare,
            ArityType::Binary,
            60,
        )
    }

    pub fn greater() -> Self {
        Self::new(
            OperatorCode::GreaterThan,
            OperatorKind::Compare,
            ArityType::Binary,
            50,
        )
    }

    pub fn greater_equal() -> Self {
        Self::new(
            OperatorCode::GreaterOrEqual,
            OperatorKind::Compare,
            ArityType::Binary,
            50,
        )
    }

    pub fn equal() -> Self {
        Self::new(
            OperatorCode::Equal,
            OperatorKind::Compare,
            ArityType::Binary,
            40,
        )
    }

    pub fn not_equal() -> Self {
        Self::new(
            OperatorCode::NotEqual,
            OperatorKind::Compare,
            ArityType::Binary,
            30,
        )
    }

    pub fn and() -> Self {
        Self::new(
            OperatorCode::And,
            OperatorKind::Logical,
            ArityType::Binary,
            20,
        )
    }

    pub fn or() -> Self {
        Self::new(
            OperatorCode::Or,
            OperatorKind::Logical,
            ArityType::Binary,
            10,
        )
    }
}

impl fmt::Display for ExpOperator {
    /// The operator's symbol (hsm-core `EXPOperator.toString`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code)
    }
}

/// The operator's symbolic code — hsm-core `EXPOperator.Code`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperatorCode {
    Addition,
    Subtraction,
    Multiplication,
    Division,
    Involution,
    GreaterThan,
    LessThan,
    GreaterOrEqual,
    LessOrEqual,
    Equal,
    NotEqual,
    And,
    Or,
    Not,
}

impl fmt::Display for OperatorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let symbol = match self {
            OperatorCode::Addition => "+",
            OperatorCode::Subtraction => "-",
            OperatorCode::Multiplication => "*",
            OperatorCode::Division => "/",
            OperatorCode::Involution => "^",
            OperatorCode::GreaterThan => ">",
            OperatorCode::LessThan => "<",
            OperatorCode::GreaterOrEqual => ">=",
            OperatorCode::LessOrEqual => "<=",
            OperatorCode::Equal => "==",
            OperatorCode::NotEqual => "!=",
            OperatorCode::And => "and",
            OperatorCode::Or => "or",
            OperatorCode::Not => "!",
        };
        write!(f, "{symbol}")
    }
}

/// The operator's class — hsm-core `EXPOperator.Type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperatorKind {
    Algebraic,
    Compare,
    Logical,
}

/// The operator's arity — hsm-core `EXPOperator.ArityType` (spelling as in
/// hsm-core).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArityType {
    Unary,
    Binary,
    Trinar,
}

/// A named function call — hsm-core `EXPFunctionOperand` (and
/// `EXPMathFunction`: a function call linked to the user-function variable,
/// built with [`ExpFunctionOperand::math_function`]).
#[derive(Debug, Clone)]
pub struct ExpFunctionOperand {
    name: String,
    args: Vec<HmExpression>,
    /// The user-function variable — set only for math functions
    /// (`EXPMathFunction`); `None` for plain named calls.
    variable: Option<Rc<RefCell<HmVariable>>>,
}

impl ExpFunctionOperand {
    /// `EXPFunctionOperand(name)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            args: Vec::new(),
            variable: None,
        }
    }

    /// `EXPMathFunction(var)` — a call of the user function bound to
    /// `var`; the function's name is the variable's code.
    pub fn math_function(var: &Rc<RefCell<HmVariable>>) -> Self {
        Self {
            name: var.borrow().code().to_owned(),
            args: Vec::new(),
            variable: Some(Rc::clone(var)),
        }
    }

    /// `addArgExpression`.
    pub fn add_arg_expression(&mut self, arg: HmExpression) {
        self.args.push(arg);
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn args(&self) -> &[HmExpression] {
        &self.args
    }

    /// The user-function variable (math functions only).
    pub fn variable(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        self.variable.as_ref()
    }
}

impl fmt::Display for ExpFunctionOperand {
    /// `name(arg1,arg2)` — arguments rendered recursively, as in hsm-core
    /// `HMExpression.toString`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}(", self.name)?;
        for (index, arg) in self.args.iter().enumerate() {
            if index > 0 {
                write!(f, ",")?;
            }
            write!(f, "{arg}")?;
        }
        write!(f, ")")
    }
}

/// A partial derivative operand — hsm-core `EXPPDEOperand`: a derivative of
/// a variable over one spatial variable (or two, for mixed derivatives),
/// with a differentiation order.
#[derive(Debug, Clone)]
pub struct ExpPdeOperand {
    variable: Rc<RefCell<HmVariable>>,
    first_spatial: Option<Rc<RefCell<HmVariable>>>,
    second_spatial: Option<Rc<RefCell<HmVariable>>>,
    order: Option<PdeOrder>,
}

impl ExpPdeOperand {
    /// `EXPPDEOperand(variable)` — the default order is [`PdeOrder::One`].
    pub fn new(variable: Rc<RefCell<HmVariable>>) -> Self {
        Self {
            variable,
            first_spatial: None,
            second_spatial: None,
            order: Some(PdeOrder::One),
        }
    }

    /// The differentiated variable — the PDE equation (hsm-core
    /// `getVariable`).
    pub fn variable(&self) -> &Rc<RefCell<HmVariable>> {
        &self.variable
    }

    /// `getFirstSpatialVariable()`.
    pub fn first_spatial_variable(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        self.first_spatial.as_ref()
    }

    pub fn set_first_spatial_variable(&mut self, variable: Option<Rc<RefCell<HmVariable>>>) {
        self.first_spatial = variable;
    }

    /// `getSecondSpatialVariable()` — set for mixed derivatives.
    pub fn second_spatial_variable(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        self.second_spatial.as_ref()
    }

    pub fn set_second_spatial_variable(&mut self, variable: Option<Rc<RefCell<HmVariable>>>) {
        self.second_spatial = variable;
    }

    /// `isMixedPDEOperand()` — differentiated over two spatial variables.
    pub fn is_mixed_pde_operand(&self) -> bool {
        self.first_spatial.is_some() && self.second_spatial.is_some()
    }

    /// `getOrder()`. hsm-core's `setOrder(Order.getByCode(...))` can store
    /// `null` for an out-of-range order literal, hence the option.
    pub fn order(&self) -> Option<PdeOrder> {
        self.order
    }

    pub fn set_order(&mut self, order: Option<PdeOrder>) {
        self.order = order;
    }

    /// `getSampledFirstSpatialVar()` — the first spatial variable, expected
    /// to be a sampled (discretized) one. hsm-core throws when it is not
    /// sampled; the port returns `None` instead and leaves the failure
    /// policy to the caller (the FDM transform).
    pub fn sampled_first_spatial_var(&self) -> Option<Rc<RefCell<HmVariable>>> {
        sampled_spatial_var(self.first_spatial.as_ref())
    }

    /// `getSampledSecondSpatialVar()` — see
    /// [`ExpPdeOperand::sampled_first_spatial_var`].
    pub fn sampled_second_spatial_var(&self) -> Option<Rc<RefCell<HmVariable>>> {
        sampled_spatial_var(self.second_spatial.as_ref())
    }
}

fn sampled_spatial_var(var: Option<&Rc<RefCell<HmVariable>>>) -> Option<Rc<RefCell<HmVariable>>> {
    let var = var.as_ref()?;
    let borrowed = var.borrow();
    if borrowed.is_sampled_spatial() {
        Some(Rc::clone(var))
    } else {
        None
    }
}

impl fmt::Display for ExpPdeOperand {
    /// The `D(var, spatial)` form used when rendering expressions in
    /// hsm-core.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "D({}, {})",
            self.variable.borrow().code(),
            self.first_spatial
                .as_ref()
                .map(|v| v.borrow().code().to_owned())
                .unwrap_or_default()
        )
    }
}

/// The differentiation order — hsm-core `EXPPDEOperand.Order`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PdeOrder {
    One,
    Two,
    Three,
    Four,
    Five,
}

impl PdeOrder {
    /// The order as a number (`Order.getI`).
    pub fn value(self) -> i32 {
        match self {
            PdeOrder::One => 1,
            PdeOrder::Two => 2,
            PdeOrder::Three => 3,
            PdeOrder::Four => 4,
            PdeOrder::Five => 5,
        }
    }

    /// `Order.getByCode` — `None` for codes outside 1..=5.
    pub fn from_code(code: i32) -> Option<PdeOrder> {
        match code {
            1 => Some(PdeOrder::One),
            2 => Some(PdeOrder::Two),
            3 => Some(PdeOrder::Three),
            4 => Some(PdeOrder::Four),
            5 => Some(PdeOrder::Five),
            _ => None,
        }
    }
}

/// A parenthesis side — hsm-core `EXPParenthesis.Type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParenthesisSide {
    Open,
    Close,
}

impl fmt::Display for ParenthesisSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParenthesisSide::Open => write!(f, "("),
            ParenthesisSide::Close => write!(f, ")"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::var::HmVariable;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn const_and_zero_expressions() {
        let one = HmExpression::const_expr(1.0);
        assert_eq!(one.kind(), ExpressionKind::Infix);
        assert_eq!(one.tokens().len(), 1);
        let ExpToken::Operand(operand) = &one.tokens()[0] else {
            panic!("expected operand");
        };
        let var = operand.variable().expect("variable");
        assert!(var.borrow().is_unnamed_const());
        assert_eq!(var.borrow().value(), Some(1.0));

        let zero = HmExpression::zero();
        let ExpToken::Operand(operand) = &zero.tokens()[0] else {
            panic!("expected operand");
        };
        assert_eq!(
            operand.variable().expect("variable").borrow().value(),
            Some(0.0)
        );
    }

    #[test]
    fn token_construction_and_display() {
        let x = Rc::new(RefCell::new(HmVariable::algebraic("x")));
        let y = Rc::new(RefCell::new(HmVariable::algebraic("y")));

        let mut expression = HmExpression::new();
        expression.add_operand(Rc::clone(&x));
        expression.add(ExpToken::Operator(ExpOperator::add()));
        expression.add_operand(Rc::clone(&y));
        assert_eq!(expression.to_string(), "x + y ");

        // Parentheses and function calls render as in hsm-core.
        let mut call = HmExpression::new();
        let mut function = ExpFunctionOperand::new("max");
        function.add_arg_expression(HmExpression::const_expr(1.0));
        function.add_arg_expression(HmExpression::zero());
        call.add(ExpToken::Function(function));
        assert_eq!(call.to_string(), "max(1 ,0 ) ");
        // (unnamed consts render as their values — Rust's `f64` formatting;
        // the argument expressions render with their own trailing spaces)

        // Operators render with their symbols.
        let mut expr = HmExpression::new();
        expr.add(ExpToken::Operator(ExpOperator::not_equal()));
        expr.open_parenthesis();
        expr.add(ExpToken::Operator(ExpOperator::and()));
        expr.close_parenthesis();
        assert_eq!(expr.to_string(), "!= ( and ) ");
    }

    #[test]
    fn operator_factories_carry_priority_and_kind() {
        assert_eq!(ExpOperator::un_plus().priority(), 92);
        assert_eq!(ExpOperator::un_plus().arity(), ArityType::Unary);
        assert_eq!(ExpOperator::un_plus().kind(), OperatorKind::Algebraic);
        assert_eq!(ExpOperator::un_minus().priority(), 91);
        assert_eq!(ExpOperator::not().priority(), 90);
        assert_eq!(ExpOperator::not().kind(), OperatorKind::Logical);
        assert_eq!(ExpOperator::mult().priority(), 80);
        assert_eq!(ExpOperator::div().priority(), 80);
        assert_eq!(ExpOperator::add().priority(), 70);
        assert_eq!(ExpOperator::sub().priority(), 70);
        assert_eq!(ExpOperator::less().priority(), 60);
        assert_eq!(ExpOperator::less().kind(), OperatorKind::Compare);
        assert_eq!(ExpOperator::less_equal().priority(), 60);
        assert_eq!(ExpOperator::greater().priority(), 50);
        assert_eq!(ExpOperator::greater_equal().priority(), 50);
        assert_eq!(ExpOperator::equal().priority(), 40);
        assert_eq!(ExpOperator::not_equal().priority(), 30);
        assert_eq!(ExpOperator::and().priority(), 20);
        assert_eq!(ExpOperator::and().kind(), OperatorKind::Logical);
        assert_eq!(ExpOperator::or().priority(), 10);

        // Operators are mutable (the event evaluator inverts comparison codes).
        let mut op = ExpOperator::less();
        assert_eq!(op.code(), OperatorCode::LessThan);
        op.set_code(OperatorCode::GreaterOrEqual);
        assert_eq!(op.code(), OperatorCode::GreaterOrEqual);
        assert_eq!(op.to_string(), ">=");
    }

    #[test]
    fn pde_operand_orders_and_mixed() {
        let u = Rc::new(RefCell::new(HmVariable::partial_derivative("u")));
        let x = Rc::new(RefCell::new(HmVariable::spatial()));
        x.borrow_mut().set_code("x");

        let mut operand = ExpPdeOperand::new(Rc::clone(&u));
        assert_eq!(operand.order(), Some(PdeOrder::One));
        operand.set_first_spatial_variable(Some(Rc::clone(&x)));
        assert!(!operand.is_mixed_pde_operand());
        assert_eq!(operand.to_string(), "D(u, x)");

        operand.set_order(PdeOrder::from_code(2));
        assert_eq!(operand.order(), Some(PdeOrder::Two));
        assert_eq!(PdeOrder::Two.value(), 2);
        assert_eq!(PdeOrder::from_code(9), None);

        let y = Rc::new(RefCell::new(HmVariable::spatial()));
        y.borrow_mut().set_code("y");
        operand.set_second_spatial_variable(Some(Rc::clone(&y)));
        assert!(operand.is_mixed_pde_operand());
    }

    #[test]
    fn math_function_links_variable() {
        let f = Rc::new(RefCell::new(HmVariable::new("myfun")));
        let call = ExpFunctionOperand::math_function(&f);
        assert_eq!(call.name(), "myfun");
        assert!(Rc::ptr_eq(call.variable().expect("variable"), &f));

        let plain = ExpFunctionOperand::new("sin");
        assert!(plain.variable().is_none());
    }

    #[test]
    fn operand_rewiring() {
        let old = Rc::new(RefCell::new(HmVariable::algebraic("old")));
        let new = Rc::new(RefCell::new(HmVariable::algebraic("new")));
        let mut operand = ExpOperand::new(Some(Rc::clone(&old)));
        operand.set_variable(Some(Rc::clone(&new)));
        assert!(Rc::ptr_eq(operand.variable().expect("variable"), &new));
    }
}
