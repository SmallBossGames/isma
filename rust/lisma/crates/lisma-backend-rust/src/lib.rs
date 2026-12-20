//! `lisma-backend-rust` — native codegen backend (skeleton; Tasks 05/06).
//!
//! HSM -> Rust source -> rustc -> cdylib exporting the model ABI v1
//! (docs/todo/rust-native-runner/task-05 / task-06). Sibling of
//! `lisma-backend-jvm`: same IR in, native artifact out, no serialized-HSM
//! blob — metadata is baked into the artifact's data section.
//!
//! Boundary: depends on lisma-hsm only; the front end (parser/translator/FDM)
//! is a dev-dependency for corpus tests, mirroring lisma-backend-jvm.
