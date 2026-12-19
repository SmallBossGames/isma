//! Grid-point enumeration — port of `fdm/FDMIndexIterator` and
//! `fdm/FDMIndexedApxVar`.
//!
//! The iterator walks the Cartesian product of the grid-point ranges of all
//! approximated (sampled spatial) variables, odometer-style: the first
//! variable is the least significant (fastest-changing), the last the most
//! significant (slowest-changing) — `FDMIndexIterator.next()` increments the
//! first entry and carries into the next on overflow. Each step pairs every
//! spatial variable with a concrete index in `[1; points_count]`.
//!
//! `FDMIndexedApxVar` in Java extends `HMSampledSpatialVariable` and copies
//! the spatial variable's fields into itself; the port keeps the shared
//! handle instead and derives everything (step size, point count, value) from
//! the IR.

use std::cell::RefCell;
use std::rc::Rc;

use lisma_hsm::HmVariable;

use crate::Diagnostic;
use crate::converter::APX_PREFIX;

/// One approximated spatial variable bound to its current grid index —
/// `FDMIndexedApxVar`.
#[derive(Debug)]
pub(crate) struct GridIndex {
    /// The sampled spatial variable (shared handle).
    apx: Rc<RefCell<HmVariable>>,
    /// Current index, 1-based, in `[1; points_count]` — `FDMIndexedApxVar.index`.
    index: i64,
}

impl GridIndex {
    fn new(apx: Rc<RefCell<HmVariable>>) -> Self {
        Self { apx, index: 0 }
    }

    /// The spatial variable's code.
    pub(crate) fn apx_code(&self) -> String {
        self.apx.borrow().code().to_owned()
    }

    /// `getIndex()` value — the current 1-based index.
    pub(crate) fn index(&self) -> i64 {
        self.index
    }

    /// `FDMIndexedApxVar.isMax` — index == points_count.
    pub(crate) fn is_max(&self) -> Result<bool, Diagnostic> {
        Ok(self.index == self.points_count()?)
    }

    /// `FDMIndexedApxVar.pointsCount` — `None` approximation data is an error
    /// here (Java would throw on unboxing `null`).
    pub(crate) fn points_count(&self) -> Result<i64, Diagnostic> {
        let apx = self.apx.borrow();
        apx.points_count().ok_or_else(|| {
            Diagnostic::new(format!(
                "spatial variable `{}`: cannot compute points count",
                apx.code()
            ))
        })
    }

    /// `FDMIndexedApxVar.value` — `valFrom + (index - 1) * stepSize`.
    fn value(&self) -> Result<f64, Diagnostic> {
        let apx = self.apx.borrow();
        let code = apx.code().to_owned();
        let step = apx.step_size().ok_or_else(|| {
            Diagnostic::new(format!(
                "spatial variable `{code}`: cannot compute step size"
            ))
        })?;
        let from = apx
            .val_from()
            .and_then(|h| h.borrow().value())
            .ok_or_else(|| {
                Diagnostic::new(format!(
                    "spatial variable `{code}`: val_from is missing or uncalculated"
                ))
            })?;
        Ok(from + (self.index as f64 - 1.0) * step)
    }

    /// `FDMIndexedApxVar.constCode` — `<apxCode>___apx_<index>`.
    pub(crate) fn const_code(&self) -> String {
        format!("{}{}_{}", self.apx_code(), APX_PREFIX, self.index)
    }

    /// `FDMIndexedApxVar.toConst()` — a constant variable with the code above
    /// and the grid-point value.
    pub(crate) fn to_const(&self) -> Result<Rc<RefCell<HmVariable>>, Diagnostic> {
        let mut constant = HmVariable::constant(self.const_code());
        constant.set_value(self.value()?);
        Ok(Rc::new(RefCell::new(constant)))
    }

    fn set_index(&mut self, index: i64) -> Result<(), Diagnostic> {
        // `FDMIndexedApxVar.setIndex` validates the range (Java throws when
        // the index leaves `[1; pointsCount]`).
        let points = self.points_count()?;
        if index <= 0 || index > points {
            return Err(Diagnostic::new(format!(
                "index is not valid! index ={} but range = [1; {}].",
                index, points
            )));
        }
        self.index = index;
        Ok(())
    }
}

/// The index iterator — `FDMIndexIterator`.
#[derive(Debug)]
pub(crate) struct IndexIterator {
    /// One entry per approximated spatial variable, in approximation order
    /// (the order fixes the `___apx` name components and the enumeration).
    indexes: Vec<GridIndex>,
}

impl IndexIterator {
    /// `FDMConverter.newIterator` — one entry per approximated variable.
    pub(crate) fn new(approximated_variables: &[Rc<RefCell<HmVariable>>]) -> Self {
        Self {
            indexes: approximated_variables
                .iter()
                .map(|apx| GridIndex::new(Rc::clone(apx)))
                .collect(),
        }
    }

    /// `start()` — reset every index to 1.
    pub(crate) fn start(&mut self) -> Result<(), Diagnostic> {
        for index in &mut self.indexes {
            index.set_index(1)?;
        }
        Ok(())
    }

    /// `next()` — odometer increment (first variable fastest, carrying into
    /// the next on overflow). The caller must check [`at_end`](Self::at_end)
    /// first, exactly as the Kotlin phases do; the guard mirrors the
    /// reference's "Iterator at the end!" throw.
    pub(crate) fn next(&mut self) -> Result<(), Diagnostic> {
        if self.at_end()? {
            return Err(Diagnostic::new("Iterator at the end!".to_owned()));
        }
        let mut cur_idx = 0usize;
        loop {
            let points = self.indexes[cur_idx].points_count()?;
            {
                let cur = &mut self.indexes[cur_idx];
                cur.index += 1;
                if cur.index > points {
                    // Overflow: reset and carry into the next variable.
                    cur.index = 1;
                    cur_idx += 1;
                } else {
                    break;
                }
            }
        }
        Ok(())
    }

    /// `atEnd()` — every index sits at its maximum.
    pub(crate) fn at_end(&self) -> Result<bool, Diagnostic> {
        for index in &self.indexes {
            if !index.is_max()? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `get()` — the current index assignment.
    pub(crate) fn get(&self) -> &[GridIndex] {
        &self.indexes
    }

    /// `getIndex(code)` — the current index of the spatial variable with the
    /// given code.
    pub(crate) fn index_of(&self, apx_code: &str) -> Option<i64> {
        self.indexes
            .iter()
            .find(|index| index.apx_code() == apx_code)
            .map(GridIndex::index)
    }
}
