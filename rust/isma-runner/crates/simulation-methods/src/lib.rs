//! `simulation-methods` — integration methods + shared numeric core.
//!
//! Ports of the isma-solver method libs (lib-rk framework, lib-utils numerics,
//! the ten integration methods, static registry) — see
//! docs/todo/rust-native-runner/task-03 / task-04.
//!
//! Boundary: depends on simulation-api only; pure computation with
//! caller-owned buffers (no allocation inside the step loop).
//!
//! # Module map (Rust ← JVM counterpart)
//!
//! | Module | Counterpart |
//! |---|---|
//! | [`rk`] | `isma-solver/lib-rk` (`RkMethod`, `RkTableau`, `RkStability`) + the Rust-side `RkWorkspace` (caller-owned per-step buffers) |
//! | [`numerics`] | `isma-solver/lib-utils`' `numerics` package (`Matrix2D`, `JacobiMatrixSolver`, `NewtonRaphson`, norms) |
//! | [`methods`] | the ten method libs (`lib/euler` … `lib/radau5`) + the static registry superseding `IntegrationMethodLibraryLoader` |
//!
//! The ten method tableaus, their step-control overrides, and the static
//! registry (Task 04) live in [`methods`].
//!
//! # File-by-file mapping
//!
//! | Kotlin source | Rust module |
//! |---|---|
//! | `lib-rk/.../rk/RkMethod.kt` | [`rk::framework`] |
//! | `lib-rk/.../rk/RkTableau.kt` | [`rk::tableau`] |
//! | `lib-rk/.../rk/RkStability.kt` | [`rk::stability`] |
//! | `lib-utils/.../numerics/Matrix2D.kt` | [`numerics::matrix2d`] |
//! | `lib-utils/.../numerics/JacobiMatrixSolver.kt` | [`numerics::jacobi`] |
//! | `lib-utils/.../numerics/NewtonRaphson.kt` | [`numerics::newton`] |
//! | `lib-utils/.../numerics/Norms.kt` | [`numerics::norms`] |
//!
//! (`lib-utils`' `IntegrationMethodLibraryLoader` / `IntegrationMethodsLibrary`
//! are the ServiceLoader discovery mechanism — superseded by Task 04's static
//! registry, not ported.)

pub mod methods;
pub mod numerics;
pub mod rk;

#[cfg(test)]
mod tests;

pub use methods::{create_method, method_names};
pub use numerics::{
    radau_error_norm, zero_safety_norm, zero_safety_norm_r, JacobiMatrixSolver, Matrix2D,
    NewtonRaphson,
};
pub use rk::{
    compute_stages, error_norm, has_accuracy_control, method_features, min_step, run_step,
    LambdaEstimate, RkStability, RkTableau, RkWorkspace, Stages,
};

mod jvm_math;
