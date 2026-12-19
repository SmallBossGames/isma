//! Finite-difference PDE → ODE conversion over the HSM IR — port of the
//! Kotlin/Java `lisma-compiler/hsm-fdm` module (`FDMConverter` and helpers)
//! plus hsm-core's `PDEInitialValueCalculator` service.
//!
//! # What it does
//!
//! [`convert`] rewrites a model's global variable table in place: every
//! partial-derivative equation (PDE) is replicated over the spatial grid as a
//! system of ODE/algebraic equations with finite-difference stencils, sampled
//! spatial variables become per-grid-point constant variables, boundary
//! conditions are substituted at the grid edges, and the initial conditions of
//! the new ODEs are evaluated to numbers. Everything downstream (the JVM
//! backend, Task 07) then sees a plain ODE/algebraic system — the converter
//! has no backend/parser references and is the only pass that changes the
//! model's equation set.
//!
//! The pipeline gate mirrors the Kotlin one: `LismaCompiler` runs the
//! converter only when `model.isPDE` ([`lisma_hsm::Hsm::is_pde`]). Running
//! [`convert`] on a non-PDE model is harmless (no PDEs/sampled spatial
//! variables are found; the pass degenerates to computing constant values),
//! but the caller decides, exactly as the Kotlin front-end does.
//!
//! # Module map (mirrors the Kotlin sources)
//!
//! | Kotlin source                          | module            | contents                       |
//! |----------------------------------------|-------------------|--------------------------------|
//! | `fdm/FDMConverter`                     | [`converter`]     | the phase pipeline + stencils  |
//! | `fdm/FDMIndexIterator`,                | [`grid`]          | grid-point enumeration and     |
//! | `fdm/FDMIndexedApxVar`                 |                   | per-point constant variables   |
//! | `core/service/PDEInitialValueCalculator` | [`initial_value`] | compile-time constant/initial evaluation |
//! | `fdm/FDMStatic` (`APX_PREFIX`)         | [`converter`]     | the `___apx` name prefix       |
//! | — (Java `HashMap` key-set order)       | [`java_hash_order`] | the reference's iteration-order emulation |
//! | (differential tooling)                 | [`dump`]          | canonical structural dump of   |
//! |                                        |                   | a variable table (parity test) |
//!
//! `fdm/FDMContext` is deliberately NOT ported: it is legacy scaffolding with
//! no consumers (`FDMConverter` carries its own approximation lists and name
//! mapping).
//!
//! # Parity notes (vs the Kotlin `FDMConverter`)
//!
//! - **Error policy.** Kotlin's `convert()` wraps every phase in a
//!   `try/catch` that prints the stack trace and returns the (possibly
//!   half-converted) model. This port surfaces failures as [`Diagnostic`]
//!   instead — the converter aborts on the first malformed input (missing
//!   boundary, uncalculable constant, …). All reference messages are kept
//!   verbatim, including their typos (`Calculator don't undastand …`,
//!   `Cant find mapped variable`).
//! - **Iteration order.** hsm-core's `HMVariableTable` is a `HashMap`, so its
//!   `keySet()` order is hash-based, not declaration-based; the IR port's
//!   table is insertion-ordered (see `lisma-hsm`). The converter therefore
//!   replays the key sequence through a faithful model of Java's `HashMap`
//!   ([`java_hash_order`], a replica of the backend's canonical copy) and
//!   collects the approximated variables/equations in that order — the
//!   `___apx` name components and the grid enumeration then match the Kotlin
//!   reference for any spatial-variable declaration order.
//! - **Shared right parts.** Java shares the original right-part expression
//!   object between the source equation and all its grid copies; the port
//!   clones per copy. `correctRightParts` never mutates the old expression in
//!   place (it builds a fresh one), so the two are equivalent.
//! - **Reference quirks preserved on purpose:** the postfix token order the
//!   stencils are built in (while the expression keeps its original
//!   `type`), the `Math.pow(step, 2.0)` stencil denominator, the degree-based
//!   `sin`/`cos` in [`initial_value`], and the unary-plus switch fall-through
//!   in [`initial_value`] (a reference bug, ported as-is).
//! - **`initialConditionPhase`/`boundsPhase`** are empty in the reference and
//!   stay empty here; boundary encoding happens inside the stencil
//!   substitution ([`converter`]).
//! - The optional `pde` keyword of `pde_equation` never reaches the IR — the
//!   translator produces the same `HmVariableKind::PartialDerivative` entry
//!   with or without it — so the converter is keyword-agnostic by construction.
//!
//! # Diagnostic-free IR access
//!
//! [`lisma_hsm::HmVariable::get_bound`] panics on a wrong boundary count (the
//! Java reference throws); this crate re-implements the same matching
//! ([`converter`]'s `find_bound`) so the failure becomes a [`Diagnostic`].

mod converter;
pub mod dump;
mod grid;
mod initial_value;
mod java_hash_order;

use std::error;
use std::fmt;

pub use converter::APX_PREFIX;

/// A conversion failure: the message of the Kotlin `RuntimeException` the
/// reference would have thrown (kept verbatim, typos included) where one
/// exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub message: String,
}

impl Diagnostic {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl error::Error for Diagnostic {}

/// Converts every PDE of the model into a finite-difference ODE system.
///
/// Ports `FDMConverter(model).convert()`: the model's global variable table
/// is mutated in place (the returned [`Hsm`] shares the same table handle, so
/// state tables see the converted variables through their parent chain), and
/// the model is returned. On malformed input the conversion aborts with a
/// [`Diagnostic`] — unlike the reference, which would print a stack trace and
/// return the half-converted model.
pub fn convert(hsm: lisma_hsm::Hsm) -> Result<lisma_hsm::Hsm, Diagnostic> {
    let table = hsm.variable_table();
    let mut converter = converter::Converter::new(table);
    converter.run()?;
    Ok(hsm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lisma_hsm::{
        ApproximateType, ExpOperand, ExpOperator, ExpPdeOperand, ExpToken, ExpressionKind,
        HmExpression, HmVariable, Hsm, PdeOrder,
    };
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn diagnostic_display() {
        let d = Diagnostic::new("FDM converter doesn't contain u");
        assert_eq!(d.to_string(), "FDM converter doesn't contain u");
        assert_eq!(d.message, "FDM converter doesn't contain u");
    }

    /// A PDE whose stencil needs a boundary that does not exist fails with
    /// the reference's message (`HMPartialDerivativeEquation.getBound` throws
    /// the same `RuntimeException`).
    #[test]
    fn missing_boundary_is_a_diagnostic() {
        let model = Hsm::new();
        let table = model.variable_table();

        let mut x_var = HmVariable::sampled_spatial();
        x_var.set_code("x");
        x_var.set_apx_type(ApproximateType::ByStep);
        x_var.set_apx_val(Some(Rc::new(RefCell::new(HmVariable::unnamed_const(0.5)))));
        x_var.set_val_from(Some(Rc::new(RefCell::new(HmVariable::unnamed_const(0.0)))));
        x_var.set_val_to(Some(Rc::new(RefCell::new(HmVariable::unnamed_const(1.0)))));
        let x = Rc::new(RefCell::new(x_var));
        table.borrow_mut().add(Rc::clone(&x));

        let mut pde_var = HmVariable::partial_derivative("T");
        pde_var.add_spatial_var(&x, 2);
        let t = Rc::new(RefCell::new(pde_var));
        table.borrow_mut().add(Rc::clone(&t));

        let mut right_part = HmExpression::new();
        right_part.set_kind(ExpressionKind::Poliz);
        let mut operand = ExpPdeOperand::new(Rc::clone(&t));
        operand.set_first_spatial_variable(Some(Rc::clone(&x)));
        operand.set_order(Some(PdeOrder::Two));
        right_part.add(ExpToken::Pde(operand));
        t.borrow_mut().set_right_part(right_part);

        let err = convert(model).expect_err("a PDE without boundaries must fail");
        assert_eq!(
            err.message,
            "Incorrect count of boundaries for LEFT side(s) of T: 0"
        );
    }

    /// A self-referencing constant (reachable from an initial condition) is
    /// reported as the reference's loop error. Documented divergence: the
    /// reference's `avoidLoopCheck` never inserts codes into its path set
    /// (dead check), so the Java side recurses until the stack dies; the port
    /// detects the cycle and returns a [`Diagnostic`] instead (see
    /// [`initial_value`]).
    #[test]
    fn self_referencing_constant_is_a_loop_diagnostic() {
        let model = Hsm::new();
        let table = model.variable_table();

        // c = c + 1
        let c = Rc::new(RefCell::new(HmVariable::constant("c")));
        table.borrow_mut().add(Rc::clone(&c));
        let mut c_right = HmExpression::new();
        c_right.set_kind(ExpressionKind::Poliz);
        c_right.add(ExpToken::Operand(ExpOperand::new(Some(Rc::clone(&c)))));
        c_right.add(ExpToken::Operand(ExpOperand::new(Some(Rc::new(
            RefCell::new(HmVariable::unnamed_const(1.0)),
        )))));
        c_right.add(ExpToken::Operator(ExpOperator::add()));
        c.borrow_mut().set_right_part(c_right);

        // y' = 0, y(t0) = c (the reference requires a right part on every
        // equation — `checkExpression(null)` would NPE — so set one)
        let mut y_var = HmVariable::derivative("y");
        y_var.set_right_part({
            let mut expression = HmExpression::new();
            expression.set_kind(ExpressionKind::Poliz);
            expression.add_unnamed_const(0.0);
            expression
        });
        let y = Rc::new(RefCell::new(y_var));
        let mut y_initial = HmVariable::constant("y@init_cond");
        y_initial.set_right_part({
            let mut expression = HmExpression::new();
            expression.set_kind(ExpressionKind::Poliz);
            expression.add(ExpToken::Operand(ExpOperand::new(Some(Rc::clone(&c)))));
            expression
        });
        y.borrow_mut()
            .set_initial(Some(Rc::new(RefCell::new(y_initial))));
        table.borrow_mut().add(y);

        let err = convert(model).expect_err("a cyclic constant must fail");
        assert_eq!(err.message, "Const contain loop!");
    }
}
