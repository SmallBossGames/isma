//! Variable table and the variable hierarchy — port of hsm-core's `var/`
//! package (`HMVariable`, `HMEquation`, `HMDerivativeEquation`,
//! `HMAlgebraicEquation`, `HMConst`, `HMUnnamedConst`, `HMVariableTable`).
//!
//! hsm-core models the hierarchy with subclasses; the port models it with a
//! [`HmVariableKind`] enum on [`HmVariable`]: every Java class corresponds to
//! one variant, and the `instanceof` checks become the predicate methods
//! ([`HmVariable::is_equation`], [`HmVariable::is_derivative`], …), which
//! reproduce Java's subclass matching (e.g. a PDE *is* a derivative
//! equation, an unnamed constant *is* a constant).

pub mod pde;

use std::cell::RefCell;
use std::rc::Rc;

use indexmap::IndexMap;

use crate::exp::HmExpression;
use crate::unique_id;
use crate::var::pde::{ApproximateType, BoundarySide, HmBoundaryCondition};

/// A model variable: the common base of every hsm-core `var/` class.
///
/// Variables are shared through `Rc<RefCell<HmVariable>>` handles: tables,
/// expression operands and PDE metadata all point at the *same* object, so
/// mutations (calculated constant values, right parts, initial conditions)
/// are visible everywhere — exactly the Java object-graph semantics.
#[derive(Debug, Clone)]
pub struct HmVariable {
    code: String,
    kind: HmVariableKind,
}

/// The hsm-core `var/` class hierarchy as a kind enum.
#[derive(Debug, Clone)]
pub enum HmVariableKind {
    /// Bare variable — `HMVariable`.
    Plain,

    /// Equation: variable + right-hand side — `HMEquation`.
    Equation {
        right_part: Option<Box<HmExpression>>,
    },

    /// Ordinary differential equation: right part + initial condition
    /// (an `HMConst`) — `HMDerivativeEquation`. The initial condition
    /// defaults to an unnamed constant `0`.
    Derivative {
        right_part: Option<Box<HmExpression>>,
        initial: Option<Rc<RefCell<HmVariable>>>,
    },

    /// Partial derivative equation — `HMPartialDerivativeEquation`: a
    /// derivative equation plus boundary conditions, the spatial variables
    /// differentiated over (with derivative orders) and parameters.
    ///
    /// `spatial_vars` maps a spatial variable's code to `(handle, order)`;
    /// hsm-core keys that map by the spatial variable object, which is
    /// equivalent because spatial variables are unique per code in a table.
    /// `params` maps a spatial variable's code to its parameter constant.
    PartialDerivative {
        right_part: Option<Box<HmExpression>>,
        initial: Option<Rc<RefCell<HmVariable>>>,
        boundaries: Vec<HmBoundaryCondition>,
        spatial_vars: IndexMap<String, (Rc<RefCell<HmVariable>>, usize)>,
        params: IndexMap<String, Rc<RefCell<HmVariable>>>,
    },

    /// Algebraic equation (no initial condition) — `HMAlgebraicEquation`.
    Algebraic {
        right_part: Option<Box<HmExpression>>,
    },

    /// Constant — `HMConst`. `value` is `None` until a semantic-analysis
    /// pass calculates it from the right part ([`HmVariable::is_calculated`]).
    Constant {
        right_part: Option<Box<HmExpression>>,
        value: Option<f64>,
    },

    /// Unnamed constant — `HMUnnamedConst`: a wrapper around a numeric
    /// literal with a generated code (`unnamed_const@<id>`). Its right part
    /// is derived from the value (see [`HmVariable::get_right_part`]).
    UnnamedConstant { value: f64 },

    /// Spatial variable with domain bounds (`val_from`/`val_to`, constants)
    /// — `HMSpatialVariable`.
    Spatial {
        val_from: Option<Rc<RefCell<HmVariable>>>,
        val_to: Option<Rc<RefCell<HmVariable>>>,
    },

    /// Discretized spatial variable — `HMSampledSpatialVariable`: a spatial
    /// variable plus the approximation type and value (step or number of
    /// pieces).
    SampledSpatial {
        val_from: Option<Rc<RefCell<HmVariable>>>,
        val_to: Option<Rc<RefCell<HmVariable>>>,
        apx_type: Option<ApproximateType>,
        apx_val: Option<Rc<RefCell<HmVariable>>>,
    },

    /// Linear-system variable — `HMLinearVar`: the column index in the
    /// linear system's equations.
    Linear { column_index: Option<usize> },
}

impl HmVariable {
    /// `HMVariable(code)` — a bare variable.
    pub fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            kind: HmVariableKind::Plain,
        }
    }

    /// `HMDerivativeEquation(code)` — an ODE whose initial condition is the
    /// unnamed constant `0` (hsm-core's default).
    pub fn derivative(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            kind: HmVariableKind::Derivative {
                right_part: None,
                initial: Some(Rc::new(RefCell::new(Self::unnamed_const(0.0)))),
            },
        }
    }

    /// `HMAlgebraicEquation(code)`.
    pub fn algebraic(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            kind: HmVariableKind::Algebraic { right_part: None },
        }
    }

    /// `HMPartialDerivativeEquation(code)`.
    pub fn partial_derivative(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            kind: HmVariableKind::PartialDerivative {
                right_part: None,
                initial: Some(Rc::new(RefCell::new(Self::unnamed_const(0.0)))),
                boundaries: Vec::new(),
                spatial_vars: IndexMap::new(),
                params: IndexMap::new(),
            },
        }
    }

    /// `HMPartialDerivativeEquation(HMDerivativeEquation)` — copy
    /// constructor: carries over the code, the initial condition (shared
    /// handle) and the right part.
    ///
    /// hsm-core shares the right-part expression object between the ODE and
    /// the new PDE; the port clones it. That is equivalent for the pipeline:
    /// codegen resolves operands by code, and the translator replaces the
    /// ODE entry with the PDE before any further mutation.
    pub fn from_derivative(eq: &HmVariable) -> Self {
        let (right_part, initial) = match &eq.kind {
            HmVariableKind::Derivative {
                right_part,
                initial,
                ..
            }
            | HmVariableKind::PartialDerivative {
                right_part,
                initial,
                ..
            } => (right_part.clone(), initial.clone()),
            _ => panic!(
                "from_derivative: `{}` is not a derivative equation",
                eq.code
            ),
        };
        Self {
            code: eq.code.clone(),
            kind: HmVariableKind::PartialDerivative {
                right_part,
                initial,
                boundaries: Vec::new(),
                spatial_vars: IndexMap::new(),
                params: IndexMap::new(),
            },
        }
    }

    /// `HMConst(code)` — a named constant; the value stays unset
    /// ([`HmVariable::is_calculated`] is `false`) until a semantic-analysis
    /// pass calculates it from the right part.
    pub fn constant(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            kind: HmVariableKind::Constant {
                right_part: None,
                value: None,
            },
        }
    }

    /// `HMUnnamedConst(value)` — wraps a numeric literal; the code is
    /// generated (`unnamed_const@<id>`).
    pub fn unnamed_const(value: f64) -> Self {
        Self {
            code: format!("unnamed_const@{}", unique_id()),
            kind: HmVariableKind::UnnamedConstant { value },
        }
    }

    /// `HMSpatialVariable()` — a spatial variable without a code yet; the
    /// translator assigns it via [`HmVariable::set_code`] before adding it
    /// to a table.
    pub fn spatial() -> Self {
        Self {
            code: String::new(),
            kind: HmVariableKind::Spatial {
                val_from: None,
                val_to: None,
            },
        }
    }

    /// `HMSampledSpatialVariable()` — a discretized spatial variable
    /// without a code yet.
    pub fn sampled_spatial() -> Self {
        Self {
            code: String::new(),
            kind: HmVariableKind::SampledSpatial {
                val_from: None,
                val_to: None,
                apx_type: None,
                apx_val: None,
            },
        }
    }

    /// `HMLinearVar(code)`.
    pub fn linear(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            kind: HmVariableKind::Linear { column_index: None },
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn set_code(&mut self, code: impl Into<String>) {
        self.code = code.into();
    }

    pub fn kind(&self) -> &HmVariableKind {
        &self.kind
    }

    pub fn kind_mut(&mut self) -> &mut HmVariableKind {
        &mut self.kind
    }

    // ------------------------------------------------------------------
    // Type predicates (Java `instanceof` checks)
    // ------------------------------------------------------------------

    /// `instanceof HMEquation` — anything with a right part, constants
    /// included (`HMConst extends HMEquation`).
    pub fn is_equation(&self) -> bool {
        matches!(
            self.kind,
            HmVariableKind::Equation { .. }
                | HmVariableKind::Derivative { .. }
                | HmVariableKind::PartialDerivative { .. }
                | HmVariableKind::Algebraic { .. }
                | HmVariableKind::Constant { .. }
                | HmVariableKind::UnnamedConstant { .. }
        )
    }

    /// `instanceof HMConst` — named or unnamed constant.
    pub fn is_const(&self) -> bool {
        matches!(
            self.kind,
            HmVariableKind::Constant { .. } | HmVariableKind::UnnamedConstant { .. }
        )
    }

    /// `instanceof HMDerivativeEquation` — ODEs and PDEs (a PDE extends the
    /// derivative equation, so it matches too).
    pub fn is_derivative(&self) -> bool {
        matches!(
            self.kind,
            HmVariableKind::Derivative { .. } | HmVariableKind::PartialDerivative { .. }
        )
    }

    /// `instanceof HMAlgebraicEquation`.
    pub fn is_algebraic(&self) -> bool {
        matches!(self.kind, HmVariableKind::Algebraic { .. })
    }

    /// `instanceof HMPartialDerivativeEquation`.
    pub fn is_partial_derivative(&self) -> bool {
        matches!(self.kind, HmVariableKind::PartialDerivative { .. })
    }

    /// `instanceof HMSpatialVariable` — plain or sampled spatial variable
    /// (the sampled one extends the plain one).
    pub fn is_spatial(&self) -> bool {
        matches!(
            self.kind,
            HmVariableKind::Spatial { .. } | HmVariableKind::SampledSpatial { .. }
        )
    }

    /// `instanceof HMSampledSpatialVariable`.
    pub fn is_sampled_spatial(&self) -> bool {
        matches!(self.kind, HmVariableKind::SampledSpatial { .. })
    }

    /// `instanceof HMLinearVar`.
    pub fn is_linear(&self) -> bool {
        matches!(self.kind, HmVariableKind::Linear { .. })
    }

    /// `instanceof HMUnnamedConst`.
    pub fn is_unnamed_const(&self) -> bool {
        matches!(self.kind, HmVariableKind::UnnamedConstant { .. })
    }

    // ------------------------------------------------------------------
    // Right part (HMEquation and subclasses)
    // ------------------------------------------------------------------

    /// The stored right-hand side of an equation kind. `None` for unnamed
    /// constants (their right part is derived from the value — see
    /// [`HmVariable::get_right_part`]) and for non-equation kinds.
    pub fn right_part(&self) -> Option<&HmExpression> {
        match &self.kind {
            HmVariableKind::Equation { right_part }
            | HmVariableKind::Derivative { right_part, .. }
            | HmVariableKind::PartialDerivative { right_part, .. }
            | HmVariableKind::Algebraic { right_part }
            | HmVariableKind::Constant { right_part, .. } => right_part.as_deref(),
            _ => None,
        }
    }

    /// Mutable access to the stored right-hand side (equation kinds).
    pub fn right_part_mut(&mut self) -> Option<&mut HmExpression> {
        match &mut self.kind {
            HmVariableKind::Equation { right_part }
            | HmVariableKind::Derivative { right_part, .. }
            | HmVariableKind::PartialDerivative { right_part, .. }
            | HmVariableKind::Algebraic { right_part }
            | HmVariableKind::Constant { right_part, .. } => right_part.as_deref_mut(),
            _ => None,
        }
    }

    /// hsm-core's polymorphic `getRightPart()`: like [`HmVariable::right_part`],
    /// except an unnamed constant yields a fresh constant expression of its
    /// value (`HMExpression.getConst(value)`).
    pub fn get_right_part(&self) -> Option<HmExpression> {
        match &self.kind {
            HmVariableKind::UnnamedConstant { value } => Some(HmExpression::const_expr(*value)),
            _ => self.right_part().cloned(),
        }
    }

    /// Sets the right-hand side (equation kinds, named constants included).
    /// Panics for kinds without a right part: an unnamed constant derives
    /// its right part from the value, and plain/spatial/linear variables
    /// have none.
    pub fn set_right_part(&mut self, right_part: HmExpression) {
        match &mut self.kind {
            HmVariableKind::Equation { right_part: slot }
            | HmVariableKind::Derivative {
                right_part: slot, ..
            }
            | HmVariableKind::PartialDerivative {
                right_part: slot, ..
            }
            | HmVariableKind::Algebraic { right_part: slot }
            | HmVariableKind::Constant {
                right_part: slot, ..
            } => *slot = Some(Box::new(right_part)),
            _ => panic!("set_right_part: `{}` has no right part", self.code),
        }
    }

    // ------------------------------------------------------------------
    // Initial condition (HMDerivativeEquation and subclasses)
    // ------------------------------------------------------------------

    /// The initial condition (derivative kinds) — an `HMConst` in hsm-core,
    /// held here as a shared variable handle.
    pub fn initial(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        match &self.kind {
            HmVariableKind::Derivative { initial, .. }
            | HmVariableKind::PartialDerivative { initial, .. } => initial.as_ref(),
            _ => None,
        }
    }

    /// `setInitial(HMConst)` — replaces the initial-condition variable.
    /// The caller supplies a constant (hsm-core's type system enforces it).
    pub fn set_initial(&mut self, initial: Option<Rc<RefCell<HmVariable>>>) {
        match &mut self.kind {
            HmVariableKind::Derivative { initial: slot, .. }
            | HmVariableKind::PartialDerivative { initial: slot, .. } => *slot = initial,
            _ => panic!("set_initial: `{}` is not a derivative equation", self.code),
        }
    }

    /// `setInitial(double)` — wraps the value in a fresh unnamed constant.
    pub fn set_initial_value(&mut self, value: f64) {
        self.set_initial(Some(Rc::new(RefCell::new(Self::unnamed_const(value)))));
    }

    /// `getInitialValue()`: `0.0` when there is no initial condition or its
    /// constant value is not calculated yet; otherwise the constant's value.
    pub fn initial_value(&self) -> f64 {
        match self.initial() {
            None => 0.0,
            Some(handle) => match handle.borrow().kind() {
                HmVariableKind::Constant { value, .. } => value.unwrap_or(0.0),
                HmVariableKind::UnnamedConstant { value } => *value,
                _ => 0.0,
            },
        }
    }

    // ------------------------------------------------------------------
    // Constant value (HMConst / HMUnnamedConst)
    // ------------------------------------------------------------------

    /// `HMConst.getValue()`: the constant's value — `Some` once calculated
    /// or set. Unnamed constants always carry their value.
    pub fn value(&self) -> Option<f64> {
        match &self.kind {
            HmVariableKind::Constant { value, .. } => *value,
            HmVariableKind::UnnamedConstant { value } => Some(*value),
            _ => None,
        }
    }

    /// `HMConst.isCalulated()` (spelling as in hsm-core) — the constant's
    /// value has been calculated by a semantic-analysis pass. Unnamed
    /// constants always are.
    pub fn is_calculated(&self) -> bool {
        match &self.kind {
            HmVariableKind::Constant { value, .. } => value.is_some(),
            HmVariableKind::UnnamedConstant { .. } => true,
            _ => false,
        }
    }

    /// `HMConst.setValue(double)`.
    pub fn set_value(&mut self, value: f64) {
        match &mut self.kind {
            HmVariableKind::Constant { value: slot, .. } => *slot = Some(value),
            HmVariableKind::UnnamedConstant { value: slot } => *slot = value,
            _ => panic!("set_value: `{}` is not a constant", self.code),
        }
    }

    // ------------------------------------------------------------------
    // Spatial variables (HMSpatialVariable / HMSampledSpatialVariable)
    // ------------------------------------------------------------------

    /// `HMSpatialVariable.getValFrom()` — the start of the spatial domain.
    pub fn val_from(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        match &self.kind {
            HmVariableKind::Spatial { val_from, .. }
            | HmVariableKind::SampledSpatial { val_from, .. } => val_from.as_ref(),
            _ => None,
        }
    }

    pub fn set_val_from(&mut self, val_from: Option<Rc<RefCell<HmVariable>>>) {
        match &mut self.kind {
            HmVariableKind::Spatial { val_from: slot, .. }
            | HmVariableKind::SampledSpatial { val_from: slot, .. } => *slot = val_from,
            _ => panic!("set_val_from: `{}` is not a spatial variable", self.code),
        }
    }

    /// `HMSpatialVariable.getValTo()` — the end of the spatial domain.
    pub fn val_to(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        match &self.kind {
            HmVariableKind::Spatial { val_to, .. }
            | HmVariableKind::SampledSpatial { val_to, .. } => val_to.as_ref(),
            _ => None,
        }
    }

    pub fn set_val_to(&mut self, val_to: Option<Rc<RefCell<HmVariable>>>) {
        match &mut self.kind {
            HmVariableKind::Spatial { val_to: slot, .. }
            | HmVariableKind::SampledSpatial { val_to: slot, .. } => *slot = val_to,
            _ => panic!("set_val_to: `{}` is not a spatial variable", self.code),
        }
    }

    /// `HMSampledSpatialVariable.getType()`.
    pub fn apx_type(&self) -> Option<ApproximateType> {
        match &self.kind {
            HmVariableKind::SampledSpatial { apx_type, .. } => *apx_type,
            _ => None,
        }
    }

    pub fn set_apx_type(&mut self, apx_type: ApproximateType) {
        match &mut self.kind {
            HmVariableKind::SampledSpatial { apx_type: slot, .. } => *slot = Some(apx_type),
            _ => panic!(
                "set_apx_type: `{}` is not a sampled spatial variable",
                self.code
            ),
        }
    }

    /// `HMSampledSpatialVariable.getApxVal()`.
    pub fn apx_val(&self) -> Option<&Rc<RefCell<HmVariable>>> {
        match &self.kind {
            HmVariableKind::SampledSpatial { apx_val, .. } => apx_val.as_ref(),
            _ => None,
        }
    }

    pub fn set_apx_val(&mut self, apx_val: Option<Rc<RefCell<HmVariable>>>) {
        match &mut self.kind {
            HmVariableKind::SampledSpatial { apx_val: slot, .. } => *slot = apx_val,
            _ => panic!(
                "set_apx_val: `{}` is not a sampled spatial variable",
                self.code
            ),
        }
    }

    /// `HMSampledSpatialVariable.getStepSize()` — the grid step: either the
    /// given step (`BY_STEP`) or the domain length divided by the number of
    /// pieces (`BY_NUMBER_OF_PIECES`). `None` when the approximation type or
    /// one of the constant operands is missing (hsm-core would throw on
    /// unboxing `null`).
    pub fn step_size(&self) -> Option<f64> {
        let (apx_type, from, to, apx) = sampled_parts(self)?;
        match apx_type {
            ApproximateType::ByStep => Some(apx),
            ApproximateType::ByNumberOfPieces => Some((to - from) / apx),
        }
    }

    /// `HMSampledSpatialVariable.getPointsCount()` — the number of grid
    /// points: the domain length divided by the step, rounded up. `None`
    /// when the approximation type or one of the constant operands is
    /// missing.
    pub fn points_count(&self) -> Option<i64> {
        let (apx_type, from, to, apx) = sampled_parts(self)?;
        let raw = match apx_type {
            ApproximateType::ByNumberOfPieces => apx,
            ApproximateType::ByStep => (to - from) / apx,
        };
        Some(raw.ceil() as i64)
    }

    // ------------------------------------------------------------------
    // Linear variables (HMLinearVar)
    // ------------------------------------------------------------------

    /// `HMLinearVar.getColumnIndex()`.
    pub fn column_index(&self) -> Option<usize> {
        match &self.kind {
            HmVariableKind::Linear { column_index } => *column_index,
            _ => None,
        }
    }

    /// `HMLinearVar.setColumnIndex(int)`.
    pub fn set_column_index(&mut self, column_index: usize) {
        match &mut self.kind {
            HmVariableKind::Linear { column_index: slot } => *slot = Some(column_index),
            _ => panic!("set_column_index: `{}` is not a linear variable", self.code),
        }
    }

    // ------------------------------------------------------------------
    // PDE metadata (HMPartialDerivativeEquation)
    // ------------------------------------------------------------------

    /// `HMPartialDerivativeEquation.addBound`.
    pub fn add_bound(&mut self, boundary: HmBoundaryCondition) {
        match &mut self.kind {
            HmVariableKind::PartialDerivative { boundaries, .. } => boundaries.push(boundary),
            _ => panic!("add_bound: `{}` is not a PDE", self.code),
        }
    }

    /// `HMPartialDerivativeEquation.getBoundaries()`.
    pub fn boundaries(&self) -> Option<&[HmBoundaryCondition]> {
        match &self.kind {
            HmVariableKind::PartialDerivative { boundaries, .. } => Some(boundaries),
            _ => None,
        }
    }

    /// `HMPartialDerivativeEquation.getBound(side, apx)` — the boundary
    /// condition on the given side of the spatial variable (a `BOTH`
    /// boundary matches either side). Panics unless exactly one boundary
    /// matches — hsm-core throws `RuntimeException` in that case too.
    pub fn get_bound(
        &self,
        side: BoundarySide,
        apx: &Rc<RefCell<HmVariable>>,
    ) -> &HmBoundaryCondition {
        let boundaries = match &self.kind {
            HmVariableKind::PartialDerivative { boundaries, .. } => boundaries,
            _ => panic!("get_bound: `{}` is not a PDE", self.code),
        };
        let apx_code = apx.borrow().code().to_owned();
        let matched: Vec<&HmBoundaryCondition> = boundaries
            .iter()
            .filter(|b| b.side() == Some(side) || b.side() == Some(BoundarySide::Both))
            .filter(|b| {
                b.spatial_var()
                    .is_some_and(|v| v.borrow().code() == apx_code)
            })
            .collect();
        assert_eq!(
            matched.len(),
            1,
            "Incorrect count of boundaries for {side:?} side(s) of {}: {}",
            self.code,
            matched.len()
        );
        matched[0]
    }

    /// `HMPartialDerivativeEquation.addSpatialVar(var, order)` — records
    /// the spatial variable the PDE differentiates over and the derivative
    /// order. Keyed by the variable's code (see [`HmVariableKind::PartialDerivative`]).
    pub fn add_spatial_var(&mut self, var: &Rc<RefCell<HmVariable>>, order: usize) {
        let code = var.borrow().code().to_owned();
        match &mut self.kind {
            HmVariableKind::PartialDerivative { spatial_vars, .. } => {
                spatial_vars.insert(code, (Rc::clone(var), order));
            }
            _ => panic!("add_spatial_var: `{}` is not a PDE", self.code),
        }
    }

    /// `HMPartialDerivativeEquation.getVariables()` — the spatial variables
    /// the PDE differentiates over, in declaration order.
    pub fn spatial_vars(&self) -> Vec<Rc<RefCell<HmVariable>>> {
        match &self.kind {
            HmVariableKind::PartialDerivative { spatial_vars, .. } => spatial_vars
                .values()
                .map(|(var, _)| Rc::clone(var))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// `HMPartialDerivativeEquation.getVariableOrder(var)`.
    pub fn variable_order(&self, var: &Rc<RefCell<HmVariable>>) -> Option<usize> {
        let code = var.borrow().code().to_owned();
        match &self.kind {
            HmVariableKind::PartialDerivative { spatial_vars, .. } => {
                spatial_vars.get(&code).map(|(_, order)| *order)
            }
            _ => None,
        }
    }

    /// `HMPartialDerivativeEquation.isContains(var)` — compared by code,
    /// as in hsm-core.
    pub fn is_contains(&self, var: &Rc<RefCell<HmVariable>>) -> bool {
        let code = var.borrow().code().to_owned();
        match &self.kind {
            HmVariableKind::PartialDerivative { spatial_vars, .. } => {
                spatial_vars.contains_key(&code)
            }
            _ => false,
        }
    }

    /// `HMPartialDerivativeEquation.getParams()` — parameter constants,
    /// keyed by the spatial variable's code.
    pub fn params(&self) -> Option<&IndexMap<String, Rc<RefCell<HmVariable>>>> {
        match &self.kind {
            HmVariableKind::PartialDerivative { params, .. } => Some(params),
            _ => None,
        }
    }

    /// `HMPartialDerivativeEquation.addParam(sv, c)`.
    pub fn add_param(&mut self, var: &Rc<RefCell<HmVariable>>, param: Rc<RefCell<HmVariable>>) {
        let code = var.borrow().code().to_owned();
        match &mut self.kind {
            HmVariableKind::PartialDerivative { params, .. } => {
                params.insert(code, param);
            }
            _ => panic!("add_param: `{}` is not a PDE", self.code),
        }
    }
}

/// Destructures a sampled spatial variable into its approximation type and
/// the (calculated) values of `val_from`, `val_to` and `apx_val`.
fn sampled_parts(var: &HmVariable) -> Option<(ApproximateType, f64, f64, f64)> {
    let HmVariableKind::SampledSpatial {
        val_from,
        val_to,
        apx_type,
        apx_val,
    } = &var.kind
    else {
        return None;
    };
    let apx_type = (*apx_type)?;
    let from = const_value(val_from.as_ref())?;
    let to = const_value(val_to.as_ref())?;
    let apx = const_value(apx_val.as_ref())?;
    Some((apx_type, from, to, apx))
}

fn const_value(handle: Option<&Rc<RefCell<HmVariable>>>) -> Option<f64> {
    handle.and_then(|h| h.borrow().value())
}

/// The variable table — hsm-core `HMVariableTable`.
///
/// A table declares variables keyed by code and holds *setters*: the
/// instantaneous-action expressions keyed by variable code. Tables are
/// parent-chained: a state's table references the model table, and a
/// variable declared in the state overrides the global one with the same
/// name within that state (see [`HmVariableTable::get`]).
#[derive(Debug, Clone, Default)]
pub struct HmVariableTable {
    parent: Option<Rc<RefCell<HmVariableTable>>>,
    variables: IndexMap<String, Rc<RefCell<HmVariable>>>,
    setters: IndexMap<String, HmExpression>,
}

impl HmVariableTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parent-chained lookup: the table's own variable wins; otherwise the
    /// parent chain is consulted. This is the override mechanism — a
    /// variable declared in a state shadows the global one of the same name.
    pub fn get(&self, key: &str) -> Option<Rc<RefCell<HmVariable>>> {
        if let Some(var) = self.variables.get(key) {
            return Some(Rc::clone(var));
        }
        self.parent
            .as_ref()
            .and_then(|parent| parent.borrow().get(key))
    }

    /// Whether the key is declared in *this* table. The parent chain is not
    /// consulted — mirrors hsm-core's `contain` (note: `get` *does* walk
    /// the chain).
    pub fn contain(&self, key: &str) -> bool {
        self.variables.contains_key(key)
    }

    /// Whether this table declares no variables of its own.
    pub fn empty(&self) -> bool {
        self.variables.is_empty()
    }

    /// Removes all declared variables (setters are kept — mirrors hsm-core's
    /// `clear`).
    pub fn clear(&mut self) {
        self.variables.clear();
    }

    /// Declares the variable under its current code. Returns `false` if the
    /// code is already declared here — the existing entry wins (mirrors
    /// hsm-core's `add`).
    pub fn add(&mut self, item: Rc<RefCell<HmVariable>>) -> bool {
        let code = item.borrow().code().to_owned();
        if self.contain(&code) {
            return false;
        }
        self.variables.insert(code, item);
        true
    }

    /// Removes a variable declared in this table. Returns `false` if it is
    /// not declared here.
    pub fn remove(&mut self, key: &str) -> bool {
        self.variables.shift_remove(key).is_some()
    }

    /// The declared variable codes, in declaration order.
    pub fn key_set(&self) -> Vec<String> {
        self.variables.keys().cloned().collect()
    }

    /// All variables declared in this table, in declaration order.
    pub fn variables(&self) -> Vec<Rc<RefCell<HmVariable>>> {
        self.variables.values().cloned().collect()
    }

    /// `instanceof HMDerivativeEquation` — the ODEs and PDEs of this table
    /// (a PDE is a derivative equation, so PDEs are included — mirrors
    /// hsm-core's `getOdes`).
    pub fn get_odes(&self) -> Vec<Rc<RefCell<HmVariable>>> {
        self.variables
            .values()
            .filter(|v| v.borrow().is_derivative())
            .cloned()
            .collect()
    }

    /// `instanceof HMAlgebraicEquation` — the algebraic equations of this table.
    pub fn get_algs(&self) -> Vec<Rc<RefCell<HmVariable>>> {
        self.variables
            .values()
            .filter(|v| v.borrow().is_algebraic())
            .cloned()
            .collect()
    }

    /// `instanceof HMPartialDerivativeEquation` — the PDEs of this table.
    pub fn get_pdes(&self) -> Vec<Rc<RefCell<HmVariable>>> {
        self.variables
            .values()
            .filter(|v| v.borrow().is_partial_derivative())
            .cloned()
            .collect()
    }

    pub fn parent(&self) -> Option<&Rc<RefCell<HmVariableTable>>> {
        self.parent.as_ref()
    }

    pub fn set_parent(&mut self, parent: Option<Rc<RefCell<HmVariableTable>>>) {
        self.parent = parent;
    }

    /// The instantaneous-action expressions, keyed by variable code.
    pub fn setters(&self) -> &IndexMap<String, HmExpression> {
        &self.setters
    }

    pub fn setters_mut(&mut self) -> &mut IndexMap<String, HmExpression> {
        &mut self.setters
    }

    /// Replaces the whole setters map (hsm-core `setSetters`).
    pub fn set_setters(&mut self, setters: IndexMap<String, HmExpression>) {
        self.setters = setters;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exp::HmExpression;

    fn handle(var: HmVariable) -> Rc<RefCell<HmVariable>> {
        Rc::new(RefCell::new(var))
    }

    #[test]
    fn add_contain_remove() {
        let mut table = HmVariableTable::new();
        assert!(table.empty());
        assert!(table.add(handle(HmVariable::algebraic("x"))));
        assert!(table.contain("x"));
        // Duplicate declaration is rejected; the existing entry wins.
        assert!(!table.add(handle(HmVariable::algebraic("x"))));
        assert_eq!(table.variables().len(), 1);
        assert!(table.remove("x"));
        assert!(!table.remove("x"));
        assert!(!table.contain("x"));
        assert!(table.empty());
    }

    #[test]
    fn parent_chained_lookup_resolves_overrides() {
        let model = Rc::new(RefCell::new(HmVariableTable::new()));
        model.borrow_mut().add(handle(HmVariable::algebraic("x")));
        model.borrow_mut().add(handle(HmVariable::algebraic("y")));

        let state = Rc::new(RefCell::new(HmVariableTable::new()));
        state.borrow_mut().set_parent(Some(Rc::clone(&model)));
        // The state redeclares `x` (an ODE overriding the global algebraic one).
        state.borrow_mut().add(handle(HmVariable::derivative("x")));

        // `x` resolves to the state's own variable ...
        let state_x = state.borrow().get("x").expect("state x");
        assert!(Rc::ptr_eq(&state_x, &state.borrow().get("x").unwrap()));
        assert!(state_x.borrow().is_derivative());
        // ... while `y` falls through to the model table ...
        let state_y = state.borrow().get("y").expect("model y via state");
        assert!(Rc::ptr_eq(&state_y, &model.borrow().get("y").unwrap()));
        assert!(state_y.borrow().is_algebraic());
        // Unknown codes resolve to nothing.
        assert!(state.borrow().get("z").is_none());
        // `contain` checks the declaring table only (no parent walk) ...
        assert!(state.borrow().contain("x"));
        assert!(!state.borrow().contain("y"));
        assert!(model.borrow().contain("x"));
        // ... and the model table never sees the state's override.
        let model_x = model.borrow().get("x").expect("model x");
        assert!(model_x.borrow().is_algebraic());
    }

    #[test]
    fn odes_algs_pdes_filtering() {
        let mut table = HmVariableTable::new();
        table.add(handle(HmVariable::derivative("v")));
        table.add(handle(HmVariable::algebraic("a")));
        table.add(handle(HmVariable::partial_derivative("u")));
        table.add(handle(HmVariable::constant("c")));
        table.add(handle(HmVariable::unnamed_const(1.0)));
        table.add(handle(HmVariable::linear("L")));

        // A PDE extends the derivative equation, so get_odes includes it.
        let odes = table.get_odes();
        assert_eq!(odes.len(), 2);
        assert!(odes.iter().any(|v| v.borrow().code() == "v"));
        assert!(odes.iter().any(|v| v.borrow().code() == "u"));

        let algs = table.get_algs();
        assert_eq!(algs.len(), 1);
        assert_eq!(algs[0].borrow().code(), "a");

        let pdes = table.get_pdes();
        assert_eq!(pdes.len(), 1);
        assert_eq!(pdes[0].borrow().code(), "u");
    }

    #[test]
    fn derivative_defaults_and_initial_conditions() {
        let mut ode = HmVariable::derivative("x");
        // Default initial condition: unnamed constant 0.
        assert_eq!(ode.initial_value(), 0.0);
        let initial = ode.initial().expect("initial");
        assert!(initial.borrow().is_unnamed_const());

        ode.set_initial_value(2.5);
        assert_eq!(ode.initial_value(), 2.5);

        // A named constant whose value is not calculated yet reads as 0.
        let mut uncalculated = HmVariable::constant("c");
        uncalculated.set_right_part(HmExpression::const_expr(7.0));
        assert!(!uncalculated.is_calculated());
        assert_eq!(uncalculated.value(), None);
        let mut ode2 = HmVariable::derivative("y");
        ode2.set_initial(Some(handle(uncalculated)));
        assert_eq!(ode2.initial_value(), 0.0);
        // Once calculated, the value is used.
        ode2.initial().expect("initial").borrow_mut().set_value(3.0);
        assert_eq!(ode2.initial_value(), 3.0);
    }

    #[test]
    fn constants_and_unnamed_constants() {
        let mut c = HmVariable::constant("pi");
        assert!(!c.is_calculated());
        assert!(c.is_const());
        assert!(c.is_equation());
        c.set_value(std::f64::consts::PI);
        assert!(c.is_calculated());
        assert_eq!(c.value(), Some(std::f64::consts::PI));

        let u = HmVariable::unnamed_const(42.0);
        assert!(u.is_unnamed_const());
        assert!(u.is_const());
        assert!(u.is_equation());
        assert!(u.code().starts_with("unnamed_const@"));
        assert_eq!(u.value(), Some(42.0));
        assert!(u.is_calculated());

        // The unnamed constant's right part is derived from its value.
        let right = u.get_right_part().expect("derived right part");
        assert_eq!(right.tokens().len(), 1);
        assert!(u.right_part().is_none());
    }

    #[test]
    fn spatial_variable_grid_math() {
        let mut s = HmVariable::sampled_spatial();
        s.set_code("x");
        s.set_val_from(Some(handle(HmVariable::unnamed_const(0.0))));
        s.set_val_to(Some(handle(HmVariable::unnamed_const(1.0))));

        // No approximation type yet.
        assert_eq!(s.step_size(), None);
        assert_eq!(s.points_count(), None);

        s.set_apx_type(ApproximateType::ByStep);
        s.set_apx_val(Some(handle(HmVariable::unnamed_const(0.25))));
        assert_eq!(s.step_size(), Some(0.25));
        assert_eq!(s.points_count(), Some(4));

        s.set_apx_type(ApproximateType::ByNumberOfPieces);
        s.set_apx_val(Some(handle(HmVariable::unnamed_const(3.0))));
        assert_eq!(s.step_size(), Some(1.0 / 3.0));
        assert_eq!(s.points_count(), Some(3));

        // Bounds as unnamed consts: getStepSize unboxes them.
        let plain = HmVariable::spatial();
        assert_eq!(plain.step_size(), None);
        assert!(plain.is_spatial());
        assert!(s.is_spatial());
        assert!(s.is_sampled_spatial());
    }

    #[test]
    fn partial_derivative_from_derivative_copies_metadata() {
        let mut ode = HmVariable::derivative("u");
        ode.set_right_part(HmExpression::const_expr(1.0));
        ode.set_initial_value(2.0);

        let pde = HmVariable::from_derivative(&ode);
        assert!(pde.is_partial_derivative());
        assert!(pde.is_derivative());
        assert_eq!(pde.code(), "u");
        assert_eq!(pde.initial_value(), 2.0);
        assert_eq!(pde.right_part().expect("right part").tokens().len(), 1);
        // The initial condition handle is shared (mirrors setInitial(eq.getInitial())).
        assert!(Rc::ptr_eq(
            ode.initial().expect("ode initial"),
            pde.initial().expect("pde initial")
        ));
    }

    #[test]
    fn setters_map() {
        let mut table = HmVariableTable::new();
        table
            .setters_mut()
            .insert("x".to_owned(), HmExpression::zero());
        assert_eq!(table.setters().len(), 1);
        assert!(table.setters().contains_key("x"));

        let mut table2 = HmVariableTable::new();
        table2.set_setters(table.setters().clone());
        assert_eq!(table2.setters().len(), 1);
    }
}
