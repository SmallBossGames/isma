//! Numeric utilities — port of `isma-solver/lib-utils`' `numerics` package:
//! [`matrix2d::Matrix2D`], [`jacobi::JacobiMatrixSolver`],
//! [`newton::NewtonRaphson`] and the [`norms`] vector norms.
//!
//! File-by-file mapping:
//!
//! | Rust | Kotlin (`ru.nstu.isma.intg.utils.numerics`) |
//! |---|---|
//! | [`matrix2d`] | `Matrix2D.kt` |
//! | [`jacobi`] | `JacobiMatrixSolver.kt` |
//! | [`newton`] | `NewtonRaphson.kt` |
//! | [`norms`] | `Norms.kt` |

pub mod jacobi;
pub mod matrix2d;
pub mod newton;
pub mod norms;

pub use jacobi::JacobiMatrixSolver;
pub use matrix2d::Matrix2D;
pub use newton::NewtonRaphson;
pub use norms::{radau_error_norm, zero_safety_norm, zero_safety_norm_r};
