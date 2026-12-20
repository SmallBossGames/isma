//! Equation index generation — port of `lisma-backend-jvm`'s
//! `EquationIndexProvider` (itself a port of hsm-core's
//! `common/IndexProvider` + `hsm-jvm`'s `EquationIndexProvider`).
//!
//! The compiled model addresses equations through fixed slots: a differential
//! equation `code` is the state slot `y[index]`, an algebraic equation's
//! value lives in the rhs buffer's algebraic fragment. Indices are assigned
//! once, at model-compile time, from the global variable table's equation
//! lists — the same assignment the JVM backend's `DaeSystem` bakes (the
//! runner's result columns are `DE_<i>-<code>` / `AE_<i>-<code>` in exactly
//! this order; the Model ABI v1 exports query the same indices).
//!
//! # The native rhs buffer
//!
//! The ABI's `isma_rhs` writes one flat buffer
//! `rhs_out = [de(n_de) | ae(n_ae)]` (`RHS_DE_PART_IDX = 0`,
//! `RHS_AE_PART_IDX = 1` of calcmodel's two-fragment rhs). An algebraic
//! reference inside a differential equation's right part therefore renders as
//! `rhs[DE_COUNT + <ae index>]` — the JVM backend's `rhs[1][<index>]`,
//! flattened. The JVM backend additionally distinguishes an algebraic-context
//! form (`a.getValue(<index>)`, the runtime's algebraic-value provider); the
//! native model has a single place where algebraic values live — the rhs
//! algebraic fragment — so both forms collapse into the one rendering here
//! (and the algebraic-context form is unreachable anyway: algebraic right
//! parts always render with deep inlining).

use std::collections::HashMap;

use lisma_hsm::Hsm;

/// `EquationIndexProvider` — independent DE/AE index sets built from the
/// model's global variable table, in the IR's **declaration order** (the
/// same order the JVM backend's `DaeSystem` and the runner's result columns
/// follow).
#[derive(Debug, Default)]
pub struct EquationIndexProvider {
    de_indices: HashMap<String, usize>,
    ae_indices: HashMap<String, usize>,
}

impl EquationIndexProvider {
    /// Builds the index sets from the model's global ODE and algebraic
    /// equation lists. Insertion is `putIfAbsent`-equivalent: equation codes
    /// are unique within a table, so the first — and only — declaration wins.
    pub fn new(hsm: &Hsm) -> Self {
        let table_handle = hsm.variable_table();
        let table = table_handle.borrow();
        let odes = table.get_odes();
        let algs = table.get_algs();
        let mut de_indices = HashMap::new();
        for (index, ode) in odes.iter().enumerate() {
            let code = ode.borrow().code().to_owned();
            de_indices.entry(code).or_insert(index);
        }
        let mut ae_indices = HashMap::new();
        for (index, ae) in algs.iter().enumerate() {
            let code = ae.borrow().code().to_owned();
            ae_indices.entry(code).or_insert(index);
        }
        Self {
            de_indices,
            ae_indices,
        }
    }

    /// The generated DE index of `code`, if the global table declares one.
    pub fn get_differential_equation_index(&self, code: &str) -> Option<usize> {
        self.de_indices.get(code).copied()
    }

    /// The generated AE index of `code`, if the global table declares one.
    pub fn get_algebraic_equation_index(&self, code: &str) -> Option<usize> {
        self.ae_indices.get(code).copied()
    }

    /// `y[index]` — the state slot of the differential equation `code`.
    ///
    /// The JVM backend interpolates the (possibly null) map lookup and
    /// renders `y[null]`, failing javac there; `null` is not a Rust
    /// expression either, so the same deferred-failure shape carries over
    /// (the case is unreachable from the front end — every referenced
    /// equation is declared in the global table).
    pub fn get_differential_array_code(&self, code: &str) -> String {
        match self.get_differential_equation_index(code) {
            Some(index) => format!("y[{index}]"),
            None => "y[null]".to_owned(),
        }
    }

    /// `rhs[DE_COUNT + index]` — the algebraic fragment slot of the flat rhs
    /// buffer, for algebraic references inside a differential equation's
    /// right part (the rhs visibility of `calculateRhs`).
    ///
    /// Unknown codes render `rhs[null]` — the same deferred-failure shape as
    /// the JVM backend's `rhs[1][null]`.
    pub fn get_algebraic_array_code(&self, code: &str) -> String {
        match self.get_algebraic_equation_index(code) {
            Some(index) => format!("rhs[DE_COUNT + {index}]"),
            None => "rhs[null]".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::HmVariable;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn indices_follow_declaration_order() {
        let hsm = Hsm::new();
        {
            let table_handle = hsm.variable_table();
            let mut table = table_handle.borrow_mut();
            table.add(Rc::new(RefCell::new(HmVariable::derivative("x"))));
            table.add(Rc::new(RefCell::new(HmVariable::algebraic("a"))));
            table.add(Rc::new(RefCell::new(HmVariable::derivative("y"))));
            table.add(Rc::new(RefCell::new(HmVariable::algebraic("b"))));
        }

        let provider = EquationIndexProvider::new(&hsm);
        assert_eq!(provider.get_differential_equation_index("x"), Some(0));
        assert_eq!(provider.get_differential_equation_index("y"), Some(1));
        assert_eq!(provider.get_algebraic_equation_index("a"), Some(0));
        assert_eq!(provider.get_algebraic_equation_index("b"), Some(1));
        assert_eq!(provider.get_differential_equation_index("nope"), None);
    }

    #[test]
    fn array_code_rendering() {
        let hsm = Hsm::new();
        {
            let table_handle = hsm.variable_table();
            let mut table = table_handle.borrow_mut();
            table.add(Rc::new(RefCell::new(HmVariable::derivative("x"))));
            table.add(Rc::new(RefCell::new(HmVariable::algebraic("a"))));
        }
        let provider = EquationIndexProvider::new(&hsm);
        assert_eq!(provider.get_differential_array_code("x"), "y[0]");
        assert_eq!(provider.get_algebraic_array_code("a"), "rhs[DE_COUNT + 0]");
        // Unknown codes render the deferred-failure forms.
        assert_eq!(provider.get_differential_array_code("zzz"), "y[null]");
        assert_eq!(provider.get_algebraic_array_code("zzz"), "rhs[null]");
    }
}
