//! `simulation-api` — method traits + model ABI v1.
//!
//! The contract crate both tracks compile against (docs/todo/rust-native-runner/):
//! the runner drives integration methods through the traits defined here, and
//! native artifacts (lisma-backend-rust cdylibs) export the ABI v1 surface
//! described here.
//!
//! Boundary: std-only. No numeric code (simulation-methods), no loader code
//! (simulation-runner).
