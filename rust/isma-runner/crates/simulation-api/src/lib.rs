//! `simulation-api` — method traits + model ABI v1.
//!
//! The contract crate both tracks compile against
//! (docs/todo/rust-native-runner/): the runner drives integration methods
//! through the traits defined here, and native artifacts (lisma-backend-rust
//! cdylibs) export the ABI v1 surface described in [`abi`].
//!
//! Ports of `isma-solver/api` (`IntegrationMethod`, `IntegrationMethodFactory`,
//! `IntegrationParams`, `MethodFeature`, `SimulationModel`, `EventCrossing`,
//! `StepResult`, `BaseIntegrationMethod`) with structural Rust deviations
//! documented per module — all behavior-identical.
//!
//! Boundary: std-only. No numeric code (simulation-methods), no loader code
//! (simulation-runner).
//!
//! # Module map (Rust ← JVM counterpart)
//!
//! | Module | Counterpart |
//! |---|---|
//! | [`abi`] | — (new: the ABI v1 spec, finalized from the plan's sketch) |
//! | [`params`] | `IntegrationParams` |
//! | [`features`] | `MethodFeature` |
//! | [`model`] | `SimulationModel` (+ the `HsmSimulationModel` contract) |
//! | [`method`] | `IntegrationMethod`, `IntegrationMethodFactory`, `StepResult`, `BaseIntegrationMethod` |
//! | [`event_crossing`] | `EventCrossing`, `EventFunction` (indexed here) |

pub mod abi;
pub mod event_crossing;
pub mod features;
pub mod method;
pub mod model;
pub mod params;

pub use abi::StepChoiceRule;
pub use event_crossing::{Crossing, EventCrossing};
pub use features::MethodFeatures;
pub use method::{
    AttemptStep, BaseIntegrationMethod, IntegrationMethod, IntegrationMethodFactory,
    MethodIdentity, PendingEvents, StepResult,
};
pub use model::SimulationModel;
pub use params::IntegrationParams;
