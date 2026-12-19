//! HSM intermediate representation — the backend-facing interface of the
//! Rust LISMA toolchain.
//!
//! This crate is a faithful port of the data model of the Kotlin/Java
//! `lisma-compiler/hsm-core` module (package `ru.nstu.isma.compiler.hsm.core`).
//! The translator builds an [`Hsm`], FDM transforms its PDE parts into ODE
//! parts, and a backend consumes it to emit the calculation model. It is a
//! pure, backend-agnostic data model: no Java/calcmodel/codegen references,
//! and it lives only at compile time — nothing of it is embedded in the
//! compiled artifact.
//!
//! # Module map (mirrors the hsm-core packages)
//!
//! | hsm-core package        | module      | contents                                        |
//! |-------------------------|-------------|-------------------------------------------------|
//! | `core`                  | [`crate`]   | [`Hsm`], [`INIT_STATE`], [`TIME`]               |
//! | `core.var`              | [`var`]     | [`HmVariable`], [`HmVariableKind`], [`HmVariableTable`] |
//! | `core.var.pde`          | [`var::pde`]| [`HmBoundaryCondition`], [`ApproximateType`], [`BoundarySide`], [`BoundaryConditionType`] |
//! | `core.exp`              | [`exp`]     | [`HmExpression`], tokens, [`ExpOperator`] + factories |
//! | `core.exp.cond`         | —           | `HMCondition`/`HMAtom` are dead legacy code (see below) |
//! | `core.hybrid`           | [`hybrid`]  | [`HmState`], [`HmStateAutomata`], [`HmTransaction`], [`HmPseudoState`] |
//! | `core.linear`           | [`linear`]  | [`HmLinearSystem`], [`HmLinearEquation`]        |
//! | `core.events`           | [`events`]  | [`HmEventFunctionGroup`]                        |
//!
//! # Sharing model
//!
//! hsm-core is a graph of mutable objects reached through shared references:
//! equations are mutated through table lookups, expression operands point at
//! the *same* variable objects the tables hold, and a state's variable table
//! is parent-chained to the model table for override resolution. The Rust
//! port keeps that graph with `Rc<RefCell<HmVariable>>` for variables and
//! `Rc<RefCell<HmVariableTable>>` for tables: a table stores a handle, an
//! expression operand stores the *same* handle, and mutations are visible
//! through every handle. Identity comparisons (Java's reference `equals`)
//! must use [`Rc::ptr_eq`] — [`HmVariable`] deliberately has no structural
//! equality, because the same code in a state table and the model table
//! denotes two distinct Java objects.
//!
//! Collections are insertion-ordered ([`indexmap::IndexMap`]/[`indexmap::IndexSet`])
//! to mirror hsm-core's `LinkedHashMap`/`LinkedHashSet` iteration order
//! (states, transactions, pseudo states) and to keep the plain `HashMap`
//! spots deterministic.
//!
//! The Java object graph can contain cycles (a PDE equation's right part
//! holds an `EXPPDEOperand` pointing back at the equation). `Rc` cannot
//! collect cycles, so such groups leak when the model is dropped — harmless
//! for the one-shot compile process, but worth knowing.
//!
//! # The TIME convention
//!
//! The compiler injects the integration-time ODE `TIME' = 1` into every model
//! via [`Hsm::init_time_equation`]; [`TIME`] is the reserved variable code and
//! [`INIT_STATE`] (`"init"`) is the initial state created by [`Hsm::new`].
//!
//! # Intentionally not ported
//!
//! One-off utilities/helpers from hsm-core that are not part of the data
//! model (they belong to the crates that consume the IR):
//!
//! - `service/Infix2PolizConverter`, `service/Poliz2InfixConverter` —
//!   expression-form converters; needed by the JVM backend's renderer and
//!   event-function evaluation (port into `lisma-backend-jvm`).
//! - `events/HSMEventFunctionGroupEvaluator` — guard → [`HmEventFunctionGroup`]
//!   transformation built on the converters above (JVM backend concern).
//! - `common/HMExpressionBuilder`, `common/IndexProvider` — Java-source
//!   rendering for codegen (JVM backend concern).
//! - `service/ConstValueCalculator`, `service/PDEInitialValueCalculator` —
//!   semantic-analysis computation passes (translator/FDM concern).
//! - `service/HSM2TextDumpTranslator` — debug dump helper.
//! - `linear/HMLinearAlg`, `linear/LinearSystemMatrix`,
//!   `linear/LinearEquationsSolver`, `linear/utils/MatrixPrint` — legacy
//!   numeric solver machinery with no consumers in the current pipeline.
//! - `exp/cond/HMCondition` — an empty marker subclass of `HMExpression`
//!   (zero added state/behaviour) with no consumers; guards are plain
//!   [`HmExpression`]s.
//! - `exp/cond/HMAtom` — dead legacy atom type with no consumers.
//! - `models/IsmaError*` — error reporting belongs to the front-end
//!   diagnostic layers, not the IR.
//! - `IHSM` marker interface and `java.io.Serializable` plumbing — the IR is
//!   never serialized in the current pipeline.
//! - Dead fields/methods: `HMLinearSystem.readyForCalc` (never read or
//!   written), `HMLinearSystem.size` / `HMLinearEquation.size` (derivable
//!   from the variable count), `HMPartialDerivativeEquation.getParam` (a
//!   void method), `EXPPDEOperand.Order.setI` (never called).
//!
//! [`Rc::ptr_eq`]: std::rc::Rc::ptr_eq

mod events;
mod exp;
mod hybrid;
mod linear;
mod var;

pub use events::HmEventFunctionGroup;
pub use exp::{
    ArityType, ExpFunctionOperand, ExpOperand, ExpOperator, ExpPdeOperand, ExpToken,
    ExpressionKind, HmExpression, OperatorCode, OperatorKind, ParenthesisSide, PdeOrder,
};
pub use hybrid::{HmPseudoState, HmState, HmStateAutomata, HmTransaction};
pub use linear::{HmLinearEquation, HmLinearSystem};
pub use var::pde::{ApproximateType, BoundaryConditionType, BoundarySide, HmBoundaryCondition};
pub use var::{HmVariable, HmVariableKind, HmVariableTable};

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Code of the initial state every model is created with (hsm-core
/// `HSM.INIT_STATE`).
pub const INIT_STATE: &str = "init";

/// Code of the integration-time variable injected into every model
/// (hsm-core `HSM.TIME`). The compiler injects the ODE `TIME' = 1` through
/// [`Hsm::init_time_equation`].
pub const TIME: &str = "TIME";

/// Process-unique identifier suffix for generated codes (unnamed constants,
/// pseudo states). hsm-core uses `UUID.randomUUID()`; the code is an opaque
/// compile-time identifier whose shape nothing parses, so a nanosecond
/// timestamp plus an atomic counter is used instead of pulling in a UUID
/// dependency.
pub(crate) fn unique_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}-{}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// The universal internal representation (УВП) of a hybrid system model.
///
/// Ports hsm-core `HSM`: the variable table (global model state), the state
/// automaton (created with the [`INIT_STATE`] state), the linear system and
/// the output column list.
#[derive(Debug)]
pub struct Hsm {
    variables: Rc<RefCell<HmVariableTable>>,
    automata: HmStateAutomata,
    linear_system: HmLinearSystem,
    out: Vec<String>,
}

impl Hsm {
    /// Creates a model with an empty variable table and the [`INIT_STATE`]
    /// state registered as the automaton's initial state.
    pub fn new() -> Self {
        let variables = Rc::new(RefCell::new(HmVariableTable::new()));
        let automata = HmStateAutomata::new(Rc::clone(&variables));
        let linear_system = HmLinearSystem::new(Rc::clone(&variables));
        let mut hsm = Self {
            variables,
            automata,
            linear_system,
            out: Vec::new(),
        };
        let init = Rc::new(HmState::new(INIT_STATE));
        hsm.automata.set_init(Some(Rc::clone(&init)));
        hsm.automata.add_state(Rc::clone(&init));
        hsm
    }

    /// The global (model) variable table. State tables are parent-chained to
    /// it; the handle is shared, so mutations are visible everywhere.
    pub fn variable_table(&self) -> Rc<RefCell<HmVariableTable>> {
        Rc::clone(&self.variables)
    }

    /// All variables declared in the global table (hsm-core `HSM.getVariables`).
    pub fn variables(&self) -> Vec<Rc<RefCell<HmVariable>>> {
        self.variables.borrow().variables()
    }

    pub fn automata(&self) -> &HmStateAutomata {
        &self.automata
    }

    pub fn automata_mut(&mut self) -> &mut HmStateAutomata {
        &mut self.automata
    }

    pub fn linear_system(&self) -> &HmLinearSystem {
        &self.linear_system
    }

    pub fn linear_system_mut(&mut self) -> &mut HmLinearSystem {
        &mut self.linear_system
    }

    /// Names of the variables to output (hsm-core `HSM.out`).
    pub fn out(&self) -> &[String] {
        &self.out
    }

    pub fn out_mut(&mut self) -> &mut Vec<String> {
        &mut self.out
    }

    /// Whether the global table declares any partial derivative equation
    /// (hsm-core `HSM.isPDE`).
    pub fn is_pde(&self) -> bool {
        !self.variables.borrow().get_pdes().is_empty()
    }

    /// Injects the integration-time ODE `TIME' = 1` (hsm-core
    /// `HSM.initTimeEquation`), preserving the TIME convention:
    ///
    /// - if [`TIME`] is not yet declared, a derivative equation with right
    ///   part `1` and initial value `start` is added to the global table;
    /// - if it is already declared, only its initial condition is reset to
    ///   `start` (panics if the existing `TIME` is not a derivative
    ///   equation — mirrors the Java cast).
    pub fn init_time_equation(&mut self, start: f64) {
        let table = Rc::clone(&self.variables);
        // hsm-core branches on `contain` (the table's own declarations): an
        // existing TIME only gets its initial condition reset.
        if table.borrow().contain(TIME) {
            let handle = table.borrow().get(TIME).expect("TIME declared locally");
            let mut var = handle.borrow_mut();
            match &mut var.kind_mut() {
                HmVariableKind::Derivative { initial, .. }
                | HmVariableKind::PartialDerivative { initial, .. } => {
                    *initial = Some(Rc::new(RefCell::new(HmVariable::unnamed_const(start))));
                }
                _ => panic!("init_time_equation: TIME is not a derivative equation"),
            }
            return;
        }
        let mut time = HmVariable::derivative(TIME);
        time.set_right_part(HmExpression::const_expr(1.0));
        time.set_initial_value(start);
        table.borrow_mut().add(Rc::new(RefCell::new(time)));
    }
}

impl Default for Hsm {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exp::{ExpToken, ExpressionKind};

    #[test]
    fn new_model_has_init_state_registered() {
        let hsm = Hsm::new();
        let automata = hsm.automata();
        let init = automata.init().expect("init state");
        assert_eq!(init.code(), INIT_STATE);
        assert!(automata.get_state(INIT_STATE).is_some());
        // The init state's variable table is parent-chained to the model table.
        assert!(init.variables().borrow().parent().is_some());
    }

    #[test]
    fn init_time_equation_injects_time_ode() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);

        let table = hsm.variable_table();
        assert!(table.borrow().contain(TIME));
        let time = table.borrow().get(TIME).expect("TIME");
        let time = time.borrow();
        assert!(time.is_derivative());
        assert_eq!(time.initial_value(), 0.0);

        // Right part is the constant expression `1`.
        let right = time.right_part().expect("right part");
        assert_eq!(right.kind(), ExpressionKind::Infix);
        assert_eq!(right.tokens().len(), 1);
        let ExpToken::Operand(operand) = &right.tokens()[0] else {
            panic!("expected operand token");
        };
        let operand_var = operand.variable().expect("operand variable");
        assert!(operand_var.borrow().is_unnamed_const());
        assert_eq!(operand_var.borrow().value(), Some(1.0));
    }

    #[test]
    fn init_time_equation_is_idempotent_and_resets_initial() {
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        hsm.init_time_equation(5.5);

        let table = hsm.variable_table();
        // Still exactly one TIME variable.
        assert_eq!(
            table
                .borrow()
                .variables()
                .iter()
                .filter(|v| v.borrow().code() == TIME)
                .count(),
            1
        );
        assert_eq!(
            table
                .borrow()
                .get(TIME)
                .expect("TIME")
                .borrow()
                .initial_value(),
            5.5
        );
    }

    #[test]
    fn init_time_equation_keeps_existing_right_part() {
        let mut hsm = Hsm::new();
        // A model that declares TIME itself.
        let mut time = HmVariable::derivative(TIME);
        time.set_right_part(HmExpression::zero());
        hsm.variable_table()
            .borrow_mut()
            .add(Rc::new(RefCell::new(time)));

        hsm.init_time_equation(2.0);
        let time_var = hsm.variable_table().borrow().get(TIME).expect("TIME");
        let time_var = time_var.borrow();
        assert_eq!(time_var.initial_value(), 2.0);
        assert_eq!(time_var.right_part().expect("right part").tokens().len(), 1);
    }

    #[test]
    fn init_time_equation_panics_on_non_derivative_time() {
        let mut hsm = Hsm::new();
        hsm.variable_table()
            .borrow_mut()
            .add(Rc::new(RefCell::new(HmVariable::algebraic(TIME))));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            hsm.init_time_equation(0.0);
        }));
        assert!(result.is_err());
    }

    /// Test scenario 3: the IR can represent a hybrid model (states +
    /// transitions + guards + pseudo states) and a PDE model (spatial vars +
    /// partial derivatives + boundary conditions).
    #[test]
    fn can_represent_hybrid_and_pde_models() {
        // ---- Hybrid model: two states, guarded transitions, a pseudo state.
        let mut hsm = Hsm::new();
        hsm.init_time_equation(0.0);
        let model = hsm.variable_table();
        let x = Rc::new(RefCell::new(HmVariable::algebraic("x")));
        model.borrow_mut().add(Rc::clone(&x));

        let s1 = Rc::new(HmState::new("s1"));
        let s2 = Rc::new(HmState::new("s2"));
        hsm.automata_mut().add_state(Rc::clone(&s1));
        hsm.automata_mut().add_state(Rc::clone(&s2));

        // Guard: `x > 0`.
        let mut guard = HmExpression::new();
        guard.add_operand(Rc::clone(&x));
        guard.add(ExpToken::Operator(ExpOperator::greater()));
        guard.add_unnamed_const(0.0);

        let init = hsm.automata().get_state(INIT_STATE).expect("init");
        hsm.automata_mut()
            .add_transaction(Rc::clone(&init), Rc::clone(&s1), Some(guard.clone()));
        hsm.automata_mut()
            .add_transaction(Rc::clone(&s1), Rc::clone(&s2), Some(guard.clone()));
        assert_eq!(hsm.automata().get_all_from(&init).len(), 1);
        assert_eq!(hsm.automata().get_all_to(&s2).len(), 1);

        // A state-local variable overrides the global one; everything else
        // resolves through the parent chain.
        s1.variables()
            .borrow_mut()
            .add(Rc::new(RefCell::new(HmVariable::derivative("x"))));
        assert!(
            s1.variables()
                .borrow()
                .get("x")
                .expect("x")
                .borrow()
                .is_derivative()
        );
        assert!(s1.variables().borrow().get(TIME).is_some());
        assert!(
            model
                .borrow()
                .get("x")
                .expect("model x")
                .borrow()
                .is_algebraic()
        );

        // Pseudo state with a condition, registered before the condition is set.
        let pseudo = Rc::new(HmPseudoState::new());
        hsm.automata_mut().add_pseudo_state(Rc::clone(&pseudo));
        pseudo.set_condition(guard.clone());
        assert_eq!(hsm.automata().get_all_pseudo_states().len(), 1);
        assert!(pseudo.variables().borrow().parent().is_some());

        // ---- PDE model: a PDE over a sampled spatial variable with bounds.
        let hsm = Hsm::new();
        let model = hsm.variable_table();

        let x_var = Rc::new(RefCell::new(HmVariable::sampled_spatial()));
        x_var.borrow_mut().set_code("x");
        x_var
            .borrow_mut()
            .set_val_from(Some(Rc::new(RefCell::new(HmVariable::unnamed_const(0.0)))));
        x_var
            .borrow_mut()
            .set_val_to(Some(Rc::new(RefCell::new(HmVariable::unnamed_const(1.0)))));
        x_var.borrow_mut().set_apx_type(ApproximateType::ByStep);
        x_var
            .borrow_mut()
            .set_apx_val(Some(Rc::new(RefCell::new(HmVariable::unnamed_const(0.25)))));
        model.borrow_mut().add(Rc::clone(&x_var));
        assert_eq!(x_var.borrow().step_size(), Some(0.25));

        let u = Rc::new(RefCell::new(HmVariable::partial_derivative("u")));
        model.borrow_mut().add(Rc::clone(&u));

        // Right part holds a second-order partial derivative operand
        // pointing at the table's `u` and the sampled spatial variable.
        let mut rhs = HmExpression::new();
        let mut pde_operand = ExpPdeOperand::new(Rc::clone(&u));
        pde_operand.set_first_spatial_variable(Some(Rc::clone(&x_var)));
        pde_operand.set_order(Some(PdeOrder::Two));
        rhs.add(ExpToken::Pde(pde_operand));
        u.borrow_mut().set_right_part(rhs);

        u.borrow_mut().add_spatial_var(&x_var, 2);
        assert!(u.borrow().is_contains(&x_var));
        assert_eq!(u.borrow().variable_order(&x_var), Some(2));

        // Dirichlet on the left, Neumann (first derivative) on the right.
        let mut left = HmBoundaryCondition::new();
        left.set_spatial_var(Some(Rc::clone(&x_var)));
        left.set_side(BoundarySide::Left);
        left.set_condition_type(BoundaryConditionType::Dirichlet);
        left.set_value(HmExpression::zero());
        u.borrow_mut().add_bound(left);

        let mut right = HmBoundaryCondition::new();
        right.set_spatial_var(Some(Rc::clone(&x_var)));
        right.set_side(BoundarySide::Right);
        right.set_condition_type(BoundaryConditionType::Neumann);
        right.set_der_order(1);
        right.set_value(HmExpression::const_expr(1.0));
        u.borrow_mut().add_bound(right);

        assert!(hsm.is_pde());
        assert_eq!(model.borrow().get_pdes().len(), 1);

        assert_eq!(
            u.borrow().get_bound(BoundarySide::Left, &x_var).der_order(),
            0
        );
        assert_eq!(
            u.borrow()
                .get_bound(BoundarySide::Right, &x_var)
                .der_order(),
            1
        );
    }

    #[test]
    fn out_columns_and_is_pde() {
        let mut hsm = Hsm::new();
        assert!(!hsm.is_pde());
        hsm.out_mut().push("x".to_owned());
        hsm.out_mut().push("y".to_owned());
        assert_eq!(hsm.out(), ["x", "y"]);
    }
}
