//! Linear system — port of hsm-core's `linear/` package (`HMLinearSystem`,
//! `HMLinearEquation`; the linear variables themselves are
//! [`HmVariableKind::Linear`]).
//!
//! The linear system is a system of linear algebraic equations over the
//! linear variables: each equation has a left part (one expression per
//! column) and a right part. Linear variables are injected into the model
//! variable table when added, so expressions can reference them.
//!
//! hsm-core's `HMLinearAlg`, `LinearSystemMatrix` and `LinearEquationsSolver`
//! (legacy numeric-solver machinery with no consumers in the current
//! pipeline) are intentionally not ported.

use std::cell::RefCell;
use std::rc::Rc;

use indexmap::IndexMap;

use crate::exp::HmExpression;
use crate::var::{HmVariable, HmVariableTable};

/// The system of linear algebraic equations — hsm-core `HMLinearSystem`.
///
/// hsm-core's `parent: HSM` reference existed only to inject the linear
/// variables into the model variable table; the port keeps that table handle
/// directly.
#[derive(Debug)]
pub struct HmLinearSystem {
    variable_table: Rc<RefCell<HmVariableTable>>,
    vars: IndexMap<String, Rc<RefCell<HmVariable>>>,
    equations: Vec<Rc<RefCell<HmLinearEquation>>>,
}

impl HmLinearSystem {
    /// `variable_table` is the model table the linear variables are injected
    /// into (hsm-core: `hms.getVariableTable()`).
    pub fn new(variable_table: Rc<RefCell<HmVariableTable>>) -> Self {
        Self {
            variable_table,
            vars: IndexMap::new(),
            equations: Vec::new(),
        }
    }

    /// `addVar(String name)` — declares a linear variable by name.
    pub fn add_var_named(&mut self, name: impl Into<String>) {
        self.add_var(Rc::new(RefCell::new(HmVariable::linear(name))));
    }

    /// Declares a linear variable: assigns its column index (when unset),
    /// records it and injects it into the model variable table.
    ///
    /// Mirrors hsm-core's `addVar` + `init()`: the equation list is
    /// (re)created on *every* `addVar` — equations added before a later
    /// `addVar` are discarded. The translator declares all linear variables
    /// before creating any equation, so the reset is unobservable there;
    /// it is preserved for fidelity.
    pub fn add_var(&mut self, var: Rc<RefCell<HmVariable>>) {
        {
            let mut var = var.borrow_mut();
            if var.column_index().is_none() {
                var.set_column_index(self.vars.len());
            }
        }
        let code = var.borrow().code().to_owned();
        self.vars.insert(code, Rc::clone(&var));
        self.equations = Vec::new();
        self.variable_table.borrow_mut().add(var);
    }

    /// Looks a linear variable up by code.
    pub fn get_linear_variable(&self, code: &str) -> Option<Rc<RefCell<HmVariable>>> {
        self.vars.get(code).cloned()
    }

    /// Looks a linear variable up by column index.
    pub fn get_linear_variable_by_index(&self, index: usize) -> Option<Rc<RefCell<HmVariable>>> {
        self.vars
            .values()
            .find(|var| var.borrow().column_index() == Some(index))
            .cloned()
    }

    /// Creates and appends an equation sized for the current column count.
    /// Panics when no linear variable is declared — hsm-core throws
    /// `RuntimeException("Empty variable list")`.
    pub fn create_equation(&mut self) -> Rc<RefCell<HmLinearEquation>> {
        assert!(!self.vars.is_empty(), "Empty variable list");
        let equation = Rc::new(RefCell::new(HmLinearEquation::new(self.vars.len())));
        self.equations.push(Rc::clone(&equation));
        equation
    }

    /// Whether no linear variable is declared (hsm-core `isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.vars.is_empty()
    }

    /// The linear variables, keyed by code.
    pub fn vars(&self) -> &IndexMap<String, Rc<RefCell<HmVariable>>> {
        &self.vars
    }

    /// The equations, in creation order.
    pub fn equations(&self) -> &[Rc<RefCell<HmLinearEquation>>] {
        &self.equations
    }

    /// The model variable table the linear variables are injected into.
    pub fn variable_table(&self) -> &Rc<RefCell<HmVariableTable>> {
        &self.variable_table
    }
}

/// One equation of the linear system — hsm-core `HMLinearEquation`: the
/// left part holds one expression per column (inserted at the variable's
/// column index), plus the right part.
#[derive(Debug, Clone)]
pub struct HmLinearEquation {
    left_part: Vec<HmExpression>,
    right_part: Option<HmExpression>,
}

impl HmLinearEquation {
    /// `HMLinearEquation(size)` — `size` is the column count the equation is
    /// built for.
    pub fn new(size: usize) -> Self {
        Self {
            left_part: Vec::with_capacity(size),
            right_part: None,
        }
    }

    /// The right-hand side (hsm-core `getRightPart`).
    pub fn right_part(&self) -> Option<&HmExpression> {
        self.right_part.as_ref()
    }

    pub fn set_right_part(&mut self, right_part: HmExpression) {
        self.right_part = Some(right_part);
    }

    /// `setEquationElem(var, expression)` — inserts the expression at the
    /// variable's column index. Like hsm-core's `ArrayList.add(index, ...)`,
    /// the index must not exceed the current length, so columns have to be
    /// filled in order; panics otherwise.
    pub fn set_equation_elem(&mut self, var: &Rc<RefCell<HmVariable>>, expression: HmExpression) {
        let index = var
            .borrow()
            .column_index()
            .expect("linear variable without a column index");
        self.left_part.insert(index, expression);
    }

    /// The left part, one expression per column (hsm-core `getLeftPart`).
    pub fn left_part(&self) -> &[HmExpression] {
        &self.left_part
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handle(var: HmVariable) -> Rc<RefCell<HmVariable>> {
        Rc::new(RefCell::new(var))
    }

    #[test]
    fn add_var_assigns_column_indices_and_injects_into_table() {
        let table = Rc::new(RefCell::new(HmVariableTable::new()));
        let mut system = HmLinearSystem::new(Rc::clone(&table));
        assert!(system.is_empty());

        let x1 = handle(HmVariable::linear("x1"));
        let x2 = handle(HmVariable::linear("x2"));
        system.add_var(Rc::clone(&x1));
        system.add_var(Rc::clone(&x2));

        assert_eq!(x1.borrow().column_index(), Some(0));
        assert_eq!(x2.borrow().column_index(), Some(1));
        // Injected into the model table — the same objects.
        assert!(Rc::ptr_eq(&table.borrow().get("x1").expect("x1"), &x1));
        assert!(table.borrow().get("x2").expect("x2").borrow().is_linear());
        assert!(!system.is_empty());

        assert!(Rc::ptr_eq(
            &system.get_linear_variable("x2").expect("by code"),
            &x2
        ));
        assert!(Rc::ptr_eq(
            &system.get_linear_variable_by_index(0).expect("by index"),
            &x1
        ));
        // An explicit column index is kept.
        let preset = handle(HmVariable::linear("x3"));
        preset.borrow_mut().set_column_index(7);
        system.add_var(Rc::clone(&preset));
        assert_eq!(preset.borrow().column_index(), Some(7));
    }

    #[test]
    fn equations_are_created_and_filled_by_column() {
        let table = Rc::new(RefCell::new(HmVariableTable::new()));
        let mut system = HmLinearSystem::new(Rc::clone(&table));
        // No variables yet: creating an equation fails like hsm-core.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            system.create_equation();
        }));
        assert!(result.is_err());

        system.add_var(handle(HmVariable::linear("a")));
        system.add_var(handle(HmVariable::linear("b")));
        let equation = system.create_equation();
        equation.borrow_mut().set_equation_elem(
            &system.get_linear_variable("a").unwrap(),
            HmExpression::const_expr(1.0),
        );
        equation.borrow_mut().set_equation_elem(
            &system.get_linear_variable("b").unwrap(),
            HmExpression::zero(),
        );
        equation
            .borrow_mut()
            .set_right_part(HmExpression::const_expr(2.0));

        assert_eq!(equation.borrow().left_part().len(), 2);
        assert!(equation.borrow().right_part().is_some());
        assert_eq!(system.equations().len(), 1);
    }

    #[test]
    fn add_var_named_creates_the_variable() {
        let table = Rc::new(RefCell::new(HmVariableTable::new()));
        let mut system = HmLinearSystem::new(Rc::clone(&table));
        system.add_var_named("z");
        let z = system.get_linear_variable("z").expect("z");
        assert_eq!(z.borrow().code(), "z");
        assert_eq!(z.borrow().column_index(), Some(0));
        assert!(table.borrow().contain("z"));
    }

    #[test]
    fn add_var_after_create_equation_resets_equations() {
        // Fidelity quirk: hsm-core's init() recreates the equation list on
        // every addVar, discarding equations added earlier.
        let table = Rc::new(RefCell::new(HmVariableTable::new()));
        let mut system = HmLinearSystem::new(table);
        system.add_var(handle(HmVariable::linear("a")));
        let _equation = system.create_equation();
        assert_eq!(system.equations().len(), 1);
        system.add_var(handle(HmVariable::linear("b")));
        assert_eq!(system.equations().len(), 0);
    }
}
