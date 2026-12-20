//! Explicit RK step framework — port of `isma-solver/lib-rk`:
//!
//! | Rust | Kotlin (`ru.nstu.isma.intg.rk`) |
//! |---|---|
//! | [`tableau`] | `RkTableau.kt` |
//! | [`stability`] | `RkStability.kt` |
//! | [`framework`] | `RkMethod.kt` (template methods as free functions) |
//! | [`workspace`] | — (Rust-side: the JVM allocates these per `attemptStep` call; the native contract requires caller-owned, reused buffers) |

pub mod framework;
pub mod stability;
pub mod tableau;
pub mod workspace;

pub use framework::{
    compute_stages, error_norm, has_accuracy_control, method_features, min_step, run_step,
};
pub use stability::{LambdaEstimate, RkStability};
pub use tableau::RkTableau;
pub use workspace::{RkWorkspace, Stages};
