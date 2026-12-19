//! Equation index generation — port of hsm-core's `common/IndexProvider`
//! interface and `hsm-jvm`'s `EquationIndexProvider`.
//!
//! The compiled model addresses equations through fixed array slots: a
//! differential equation `code` is the state slot `y[index]`, an algebraic
//! equation's value is `a.getValue(index)` (or, inside a differential
//! equation's right part, the runtime-provided `rhs[1][index]`). Indices are
//! assigned once, at model-compile time, from the global variable table's
//! equation lists — the same assignment the Kotlin
//! `ResultColumnLayout` later observes through the `DaeSystem` (the runner's
//! result columns are `DE_<i>-<code>` / `AE_<i>-<code>` in exactly this
//! order).

use std::collections::HashMap;

use lisma_hsm::Hsm;

use crate::java_hash_order;

/// hsm-core `common/IndexProvider` — the array-code rendering context of the
/// expression builder.
pub trait IndexProvider {
    /// `y[index]` — the state slot of the differential equation `code`.
    fn get_differential_array_code(&self, code: &str) -> String;

    /// `a.getValue(index)` — the algebraic-value provider slot of the
    /// algebraic equation `code` (algebraic context, not inside a DE right
    /// part).
    fn get_algebraic_array_code(&self, code: &str) -> String;

    /// `rhs[1][index]` — the algebraic part of the right-hand-side matrix,
    /// for algebraic references inside a differential equation's right part
    /// (the runtime feeds DE functions only `y` and `rhs`).
    fn get_algebraic_array_code_for_differential_equation(&self, ae_code: &str) -> String;
}

/// `DaeSystem.RHS_AE_PART_IDX` — the algebraic fragment of the `rhs` matrix.
const RHS_AE_PART_IDX: usize = 1;

/// `EquationIndexProvider` — independent DE/AE index sets built from the
/// model's global variable table.
///
/// hsm-core uses a `HashBiMap` per kind; the port keeps two plain maps
/// (code → index). Insertion is `putIfAbsent`-equivalent: equation codes are
/// unique within a table, so the first — and only — declaration wins.
#[derive(Debug, Default)]
pub struct EquationIndexProvider {
    de_indices: HashMap<String, usize>,
    ae_indices: HashMap<String, usize>,
}

impl EquationIndexProvider {
    /// Builds the index sets from the model's global ODE and algebraic
    /// equation lists, in **`java.util.HashMap` iteration order** — the order
    /// the Kotlin `EquationIndexProvider` assigns indices in (it streams
    /// `variableTable.odes`/`.algs`, filtered views of a `HashMap`). The baked
    /// `y[idx]` indices and the runner's result columns follow this order.
    ///
    /// Fails only if a variable table's key set collides densely enough to
    /// treeify a `HashMap` bin (see [`java_hash_order`]) — unreachable for
    /// real identifier sets, surfaced as a hard diagnostic rather than guessed.
    pub fn new(hsm: &Hsm) -> Result<Self, String> {
        let table_handle = hsm.variable_table();
        let table = table_handle.borrow();
        let odes = java_hash_order::ordered_odes(&table)?;
        let algs = java_hash_order::ordered_algs(&table)?;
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
        Ok(Self {
            de_indices,
            ae_indices,
        })
    }

    /// The generated DE index of `code`, if the global table declares one.
    pub fn get_differential_equation_index(&self, code: &str) -> Option<usize> {
        self.de_indices.get(code).copied()
    }

    /// The generated AE index of `code`, if the global table declares one.
    pub fn get_algebraic_equation_index(&self, code: &str) -> Option<usize> {
        self.ae_indices.get(code).copied()
    }
}

impl IndexProvider for EquationIndexProvider {
    fn get_differential_array_code(&self, code: &str) -> String {
        // hsm-core interpolates the (possibly null) map lookup into the
        // template; a missing code renders "y[null]" and fails javac there,
        // exactly as in the Kotlin pipeline.
        match self.get_differential_equation_index(code) {
            Some(index) => format!("y[{index}]"),
            None => "y[null]".to_owned(),
        }
    }

    fn get_algebraic_array_code(&self, code: &str) -> String {
        match self.get_algebraic_equation_index(code) {
            Some(index) => format!("a.getValue({index})"),
            None => "a.getValue(null)".to_owned(),
        }
    }

    fn get_algebraic_array_code_for_differential_equation(&self, ae_code: &str) -> String {
        match self.get_algebraic_equation_index(ae_code) {
            Some(index) => format!("rhs[{RHS_AE_PART_IDX}][{index}]"),
            None => format!("rhs[{RHS_AE_PART_IDX}][null]"),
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

        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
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
        let provider = EquationIndexProvider::new(&hsm).expect("java hash order");
        assert_eq!(provider.get_differential_array_code("x"), "y[0]");
        assert_eq!(provider.get_algebraic_array_code("a"), "a.getValue(0)");
        assert_eq!(
            provider.get_algebraic_array_code_for_differential_equation("a"),
            "rhs[1][0]"
        );
        // Unknown codes render the Kotlin null interpolation.
        assert_eq!(provider.get_differential_array_code("zzz"), "y[null]");
        assert_eq!(provider.get_algebraic_array_code("zzz"), "a.getValue(null)");
    }
}
