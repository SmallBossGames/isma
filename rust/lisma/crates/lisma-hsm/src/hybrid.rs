//! State automaton — port of hsm-core's `hybrid/` package (`HMState`,
//! `HMStateAutomata`, `HMTransaction`, `HMPseudoState`).
//!
//! The automaton holds the states (each with its own variable table,
//! parent-chained to the model table so state variables override the global
//! ones), the transitions between them (guards), and the pseudo states —
//! the conditional blocks of the event control. States and transitions are
//! shared through `Rc` handles, mirroring the Java object graph: a
//! transition's source/target *are* the automaton's state objects.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use indexmap::IndexMap;
use indexmap::IndexSet;

use crate::exp::HmExpression;
use crate::unique_id;
use crate::var::HmVariableTable;

/// A state of the hybrid system — hsm-core `HMState`.
///
/// A state owns a variable table that overrides (and falls back to) the
/// model table: variables declared in the state shadow the global ones with
/// the same name, everything else resolves through the parent chain.
/// Equality is by code, as in hsm-core.
#[derive(Debug)]
pub struct HmState {
    code: String,
    variables: Rc<RefCell<HmVariableTable>>,
}

impl HmState {
    pub fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            variables: Rc::new(RefCell::new(HmVariableTable::new())),
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    /// The state's variable table (parent-chained to the model table when
    /// the state is added to an automaton).
    pub fn variables(&self) -> &Rc<RefCell<HmVariableTable>> {
        &self.variables
    }
}

impl PartialEq for HmState {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code
    }
}

impl Eq for HmState {}

impl Hash for HmState {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.code.hash(state);
    }
}

/// A transition (guard) between two states — hsm-core `HMTransaction`.
///
/// Equality is by the `(source, target)` pair — as in hsm-core, which makes
/// the automaton's transition set deduplicate transitions between the same
/// pair of states (the first one added wins).
#[derive(Debug, Clone)]
pub struct HmTransaction {
    source: Rc<HmState>,
    target: Rc<HmState>,
    condition: Option<HmExpression>,
}

impl HmTransaction {
    pub fn new(source: Rc<HmState>, target: Rc<HmState>, condition: Option<HmExpression>) -> Self {
        Self {
            source,
            target,
            condition,
        }
    }

    pub fn source(&self) -> &Rc<HmState> {
        &self.source
    }

    pub fn target(&self) -> &Rc<HmState> {
        &self.target
    }

    /// The guard condition (hsm-core `getCondition`).
    pub fn condition(&self) -> Option<&HmExpression> {
        self.condition.as_ref()
    }
}

impl PartialEq for HmTransaction {
    fn eq(&self, other: &Self) -> bool {
        self.source.code() == other.source.code() && self.target.code() == other.target.code()
    }
}

impl Eq for HmTransaction {}

impl Hash for HmTransaction {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.source.code().hash(state);
        self.target.code().hash(state);
    }
}

/// A conditional block of the event control — hsm-core `HMPseudoState`
/// (an `HMState` with a condition and a generated UUID code).
///
/// The condition is set through interior mutability because the translator
/// registers the pseudo state *before* parsing its condition (see
/// `PseudoStateVisitor`). Equality is by code, as in hsm-core.
#[derive(Debug)]
pub struct HmPseudoState {
    code: String,
    variables: Rc<RefCell<HmVariableTable>>,
    condition: RefCell<Option<HmExpression>>,
}

impl HmPseudoState {
    /// Creates a pseudo state with a generated unique code.
    pub fn new() -> Self {
        Self {
            code: unique_id(),
            variables: Rc::new(RefCell::new(HmVariableTable::new())),
            condition: RefCell::new(None),
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    /// The pseudo state's variable table (parent-chained to the model table
    /// when added to an automaton).
    pub fn variables(&self) -> &Rc<RefCell<HmVariableTable>> {
        &self.variables
    }

    /// The event-control condition (hsm-core `getCondition`).
    pub fn condition(&self) -> Option<HmExpression> {
        self.condition.borrow().clone()
    }

    /// Sets the event-control condition (hsm-core `setCondition`).
    pub fn set_condition(&self, condition: HmExpression) {
        *self.condition.borrow_mut() = Some(condition);
    }
}

impl Default for HmPseudoState {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for HmPseudoState {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code
    }
}

impl Eq for HmPseudoState {}

impl Hash for HmPseudoState {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.code.hash(state);
    }
}

/// The state automaton — hsm-core `HMStateAutomata`.
///
/// Holds the states (declaration-ordered), the transitions and the pseudo
/// states (both declaration-ordered sets, deduplicated by their equality),
/// and the initial state. hsm-core's `parent: HSM` reference existed only
/// to wire state tables onto the model table; the port keeps that model
/// table handle directly.
#[derive(Debug)]
pub struct HmStateAutomata {
    parent: Rc<RefCell<HmVariableTable>>,
    states: IndexMap<String, Rc<HmState>>,
    transactions: IndexSet<HmTransaction>,
    pseudo_states: IndexSet<Rc<HmPseudoState>>,
    init: Option<Rc<HmState>>,
}

impl HmStateAutomata {
    /// `parent` is the model's variable table the state tables are
    /// parent-chained to (hsm-core: `parent.getVariableTable()`).
    pub fn new(parent: Rc<RefCell<HmVariableTable>>) -> Self {
        Self {
            parent,
            states: IndexMap::new(),
            transactions: IndexSet::new(),
            pseudo_states: IndexSet::new(),
            init: None,
        }
    }

    /// The states, in declaration order.
    pub fn states(&self) -> &IndexMap<String, Rc<HmState>> {
        &self.states
    }

    /// The transitions, in declaration order.
    pub fn transactions(&self) -> &IndexSet<HmTransaction> {
        &self.transactions
    }

    /// Creates and adds a transition (hsm-core `addTransaction`). A
    /// transition between an already-covered `(source, target)` pair is
    /// dropped — the set is deduplicated by the pair, as in hsm-core.
    pub fn add_transaction(
        &mut self,
        from: Rc<HmState>,
        to: Rc<HmState>,
        condition: Option<HmExpression>,
    ) {
        self.transactions
            .insert(HmTransaction::new(from, to, condition));
    }

    /// Registers the state and parent-chains its variable table to the
    /// model table. Returns `false` if a state with the same code is
    /// already registered.
    pub fn add_state(&mut self, state: Rc<HmState>) -> bool {
        if self.states.contains_key(state.code()) {
            return false;
        }
        state
            .variables()
            .borrow_mut()
            .set_parent(Some(Rc::clone(&self.parent)));
        self.states.insert(state.code().to_owned(), state);
        true
    }

    pub fn get_state(&self, key: &str) -> Option<Rc<HmState>> {
        self.states.get(key).cloned()
    }

    /// All transitions leaving the state (hsm-core `getAllFrom`).
    pub fn get_all_from(&self, state: &HmState) -> Vec<HmTransaction> {
        self.transactions
            .iter()
            .filter(|tr| tr.source().code() == state.code())
            .cloned()
            .collect()
    }

    /// All transitions entering the state (hsm-core `getAllTo`).
    pub fn get_all_to(&self, state: &HmState) -> Vec<HmTransaction> {
        self.transactions
            .iter()
            .filter(|tr| tr.target().code() == state.code())
            .cloned()
            .collect()
    }

    /// Registers a pseudo state and parent-chains its variable table to the
    /// model table (hsm-core `addPseudoState`).
    pub fn add_pseudo_state(&mut self, pseudo_state: Rc<HmPseudoState>) {
        pseudo_state
            .variables()
            .borrow_mut()
            .set_parent(Some(Rc::clone(&self.parent)));
        self.pseudo_states.insert(pseudo_state);
    }

    /// All pseudo states, in declaration order (hsm-core
    /// `getAllPseudoStates`).
    pub fn get_all_pseudo_states(&self) -> Vec<Rc<HmPseudoState>> {
        self.pseudo_states.iter().cloned().collect()
    }

    pub fn init(&self) -> Option<&Rc<HmState>> {
        self.init.as_ref()
    }

    pub fn set_init(&mut self, init: Option<Rc<HmState>>) {
        self.init = init;
    }

    /// The model variable table the state tables are chained to.
    pub fn parent(&self) -> &Rc<RefCell<HmVariableTable>> {
        &self.parent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exp::{ExpOperator, ExpToken, HmExpression};
    use crate::var::HmVariable;
    use std::collections::HashSet;

    /// A guard condition: `x > 0`.
    fn guard() -> HmExpression {
        let x = Rc::new(RefCell::new(HmVariable::algebraic("x")));
        let mut condition = HmExpression::new();
        condition.add_operand(Rc::clone(&x));
        condition.add(ExpToken::Operator(ExpOperator::greater()));
        condition.add_unnamed_const(0.0);
        condition
    }

    #[test]
    fn state_equality_by_code() {
        let a = HmState::new("s");
        let b = HmState::new("s");
        let c = HmState::new("t");
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn add_state_registers_and_wires_parent() {
        let model = Rc::new(RefCell::new(HmVariableTable::new()));
        model
            .borrow_mut()
            .add(Rc::new(RefCell::new(HmVariable::algebraic("g"))));
        let mut automata = HmStateAutomata::new(Rc::clone(&model));

        let s1 = Rc::new(HmState::new("s1"));
        assert!(automata.add_state(Rc::clone(&s1)));
        // Duplicate state is rejected.
        assert!(!automata.add_state(Rc::new(HmState::new("s1"))));
        assert_eq!(automata.states().len(), 1);
        assert!(Rc::ptr_eq(automata.get_state("s1").as_ref().unwrap(), &s1));

        // The state table sees the model variable through the parent chain,
        // and can override it with its own declaration.
        assert!(s1.variables().borrow().get("g").is_some());
        s1.variables()
            .borrow_mut()
            .add(Rc::new(RefCell::new(HmVariable::algebraic("g"))));
        assert!(s1.variables().borrow().contain("g"));
        // The state's override does not disturb the model table.
        assert!(model.borrow().contain("g"));
    }

    #[test]
    fn transactions_deduplicate_by_state_pair() {
        let model = Rc::new(RefCell::new(HmVariableTable::new()));
        let mut automata = HmStateAutomata::new(model);
        let init = Rc::new(HmState::new("init"));
        let s1 = Rc::new(HmState::new("s1"));
        automata.add_state(Rc::clone(&init));
        automata.add_state(Rc::clone(&s1));

        automata.add_transaction(Rc::clone(&init), Rc::clone(&s1), Some(guard()));
        // Same (source, target) pair — dropped, the first condition wins.
        automata.add_transaction(Rc::clone(&init), Rc::clone(&s1), Some(guard()));
        assert_eq!(automata.transactions().len(), 1);

        // A different target is kept.
        let s2 = Rc::new(HmState::new("s2"));
        automata.add_state(Rc::clone(&s2));
        automata.add_transaction(Rc::clone(&init), Rc::clone(&s2), None);
        assert_eq!(automata.transactions().len(), 2);

        let from_init: HashSet<String> = automata
            .get_all_from(&init)
            .iter()
            .map(|tr| tr.target().code().to_owned())
            .collect();
        assert_eq!(from_init, HashSet::from(["s1".to_owned(), "s2".to_owned()]));
        assert_eq!(automata.get_all_to(&s1).len(), 1);
        assert!(automata.get_all_to(&s2)[0].condition().is_none());
    }

    #[test]
    fn pseudo_states_have_unique_codes_and_get_parent() {
        let model = Rc::new(RefCell::new(HmVariableTable::new()));
        let mut automata = HmStateAutomata::new(model);

        let p1 = Rc::new(HmPseudoState::new());
        let p2 = Rc::new(HmPseudoState::new());
        assert_ne!(p1.code(), p2.code());
        assert!(!p1.code().is_empty());

        automata.add_pseudo_state(Rc::clone(&p1));
        automata.add_pseudo_state(Rc::clone(&p2));
        assert_eq!(automata.get_all_pseudo_states().len(), 2);
        assert!(p1.variables().borrow().parent().is_some());

        // The condition can be set after registration (the translator's order).
        p1.set_condition(guard());
        assert!(automata.get_all_pseudo_states()[0].condition().is_some());
    }
}
