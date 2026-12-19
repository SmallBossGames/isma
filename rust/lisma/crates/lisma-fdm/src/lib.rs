//! Finite-difference PDE -> ODE conversion.
//!
//! An IR-to-IR rewrite: spatial derivatives become finite-difference stencils
//! over a grid. Downstream backends always see a plain ODE/algebraic system.
