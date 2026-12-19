//! PDE support types — port of hsm-core's `var/pde/` package.
//!
//! The spatial variables themselves are [`HmVariableKind::Spatial`] /
//! [`HmVariableKind::SampledSpatial`] variants (they are table variables);
//! this module holds the boundary-condition type and the supporting enums.
//! All of this data is consumed by the FDM transform, which approximates the
//! boundary problem into a system of ODEs.

use std::cell::RefCell;
use std::rc::Rc;

use crate::exp::HmExpression;
use crate::var::HmVariable;

/// `HMSampledSpatialVariable.ApproximateType` — how the spatial domain is
/// discretized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApproximateType {
    /// Approximate by a fixed step.
    ByStep,
    /// Approximate by a number of pieces.
    ByNumberOfPieces,
}

/// `HMBoundaryCondition.SideType` — which side of the domain a boundary
/// condition applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoundarySide {
    Left,
    Right,
    Both,
}

/// `HMBoundaryCondition.Type` — the kind of boundary condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoundaryConditionType {
    Dirichlet,
    Neumann,
}

/// A boundary condition of a partial derivative equation — hsm-core
/// `HMBoundaryCondition`.
///
/// `equation` points back at the PDE this condition belongs to; `value` is
/// the boundary expression (a constant or an expression over the boundary
/// data); `condition_type` is DIRICHLET (value of the unknown) or NEUMANN
/// (value of the derivative, `der_order` of which is given).
#[derive(Debug, Clone)]
pub struct HmBoundaryCondition {
    equation: Option<Rc<RefCell<HmVariable>>>,
    der_order: usize,
    spatial_var: Option<Rc<RefCell<HmVariable>>>,
    side: Option<BoundarySide>,
    value: Option<HmExpression>,
    condition_type: Option<BoundaryConditionType>,
}

impl HmBoundaryCondition {
    /// Creates an empty boundary condition; the translator fills every
    /// field (hsm-core's `new HMBoundaryCondition()` + setters).
    ///
    /// `der_order` defaults to `0` as in hsm-core. hsm-core defaults the
    /// spatial variable to an empty `HMSpatialVariable`; the port defaults
    /// it to `None` — the only observable difference is the failure mode of
    /// an unset boundary (a clean "no match" instead of a null-pointer
    /// crash), which only arises for malformed models.
    pub fn new() -> Self {
        Self {
            equation: None,
            der_order: 0,
            spatial_var: None,
            side: None,
            value: None,
            condition_type: None,
        }
    }

    /// `setEquation` — the PDE this boundary belongs to.
    pub fn set_equation(&mut self, equation: Option<Rc<RefCell<HmVariable>>>) {
        self.equation = equation;
    }

    pub fn equation(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        self.equation.as_ref()
    }

    /// `getDerOrder()` — the derivative order the condition prescribes
    /// (0 for Dirichlet).
    pub fn der_order(&self) -> usize {
        self.der_order
    }

    /// `setDerOrder`.
    pub fn set_der_order(&mut self, der_order: usize) {
        self.der_order = der_order;
    }

    /// `getSpatialVar()` — the spatial variable the boundary sits on.
    pub fn spatial_var(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        self.spatial_var.as_ref()
    }

    /// `setSpatialVar`.
    pub fn set_spatial_var(&mut self, spatial_var: Option<Rc<RefCell<HmVariable>>>) {
        self.spatial_var = spatial_var;
    }

    /// `getSide()`.
    pub fn side(&self) -> Option<BoundarySide> {
        self.side
    }

    /// `setSide`.
    pub fn set_side(&mut self, side: BoundarySide) {
        self.side = Some(side);
    }

    /// `getValue()` — the boundary expression.
    pub fn value(&self) -> Option<&HmExpression> {
        self.value.as_ref()
    }

    /// `setValue`.
    pub fn set_value(&mut self, value: HmExpression) {
        self.value = Some(value);
    }

    /// `getType()` — DIRICHLET or NEUMANN.
    pub fn condition_type(&self) -> Option<BoundaryConditionType> {
        self.condition_type
    }

    /// `setType`.
    pub fn set_condition_type(&mut self, condition_type: BoundaryConditionType) {
        self.condition_type = Some(condition_type);
    }
}

impl Default for HmBoundaryCondition {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exp::HmExpression;
    use crate::var::HmVariable;

    fn handle(var: HmVariable) -> Rc<RefCell<HmVariable>> {
        Rc::new(RefCell::new(var))
    }

    #[test]
    fn boundary_condition_fields() {
        let pde = handle(HmVariable::partial_derivative("u"));
        let x = handle(HmVariable::spatial());
        x.borrow_mut().set_code("x");

        let mut bound = HmBoundaryCondition::new();
        assert_eq!(bound.der_order(), 0);
        assert!(bound.equation().is_none());
        assert!(bound.spatial_var().is_none());
        assert!(bound.side().is_none());
        assert!(bound.value().is_none());
        assert!(bound.condition_type().is_none());

        bound.set_equation(Some(Rc::clone(&pde)));
        bound.set_spatial_var(Some(Rc::clone(&x)));
        bound.set_side(BoundarySide::Left);
        bound.set_condition_type(BoundaryConditionType::Neumann);
        bound.set_der_order(1);
        bound.set_value(HmExpression::zero());

        assert!(bound.equation().is_some());
        assert_eq!(bound.der_order(), 1);
        assert_eq!(bound.side(), Some(BoundarySide::Left));
        assert_eq!(bound.condition_type(), Some(BoundaryConditionType::Neumann));
        assert!(bound.value().is_some());
    }
}
