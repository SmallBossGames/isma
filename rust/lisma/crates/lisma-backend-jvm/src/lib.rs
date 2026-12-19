//! JVM codegen backend.
//!
//! Consumes the HSM IR and emits a self-contained `.class` against the existing
//! `hsm-jvm-calcmodel` types (no serialized HSM blob). The first pluggable
//! backend; a native backend can be added without touching the front end.
