//! LISMA AST -> HSM lowering.
//!
//! Owns the language semantics (what a `state`, guard, setter, or initial
//! condition mean) and produces an HSM ready for FDM and the backend.
