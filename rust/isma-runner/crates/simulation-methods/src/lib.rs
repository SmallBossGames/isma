//! `simulation-methods` — integration methods + shared numeric core.
//!
//! Ports of the isma-solver method libs (lib-rk framework, lib-utils numerics,
//! the ten integration methods, static registry) — see
//! docs/todo/rust-native-runner/task-03 / task-04.
//!
//! Boundary: depends on simulation-api only; pure computation with
//! caller-owned buffers (no allocation inside the step loop).
