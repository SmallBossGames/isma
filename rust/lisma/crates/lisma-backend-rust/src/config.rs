//! Backend configuration: the `rustc` executable, resolved through the
//! repo's `ISMA_`-prefixed env-var pattern (mirrors `lisma-backend-jvm`'s
//! javac config).
//!
//! Resolution order (the repo tool-resolution convention — env vars win):
//!
//! 1. **`ISMA_RUSTC`** — the rustc executable; default `rustc` (resolved via
//!    `PATH` by the subprocess launch).
//!
//! Unlike the javac config there is no second resource to resolve: the
//! emitted source is std-only, so a successful rustc run is itself the proof
//! that the artifact has no external dependency. Absent rustc fails the
//! compile with the same config-error shape as absent javac (the subprocess
//! launch error: `failed to run rustc (<path>): <os error>`).
//!
//! # Notes for the Task 08 CLI / bundle wiring
//!
//! - The CLI should call [`Config::resolve`] (or set `ISMA_RUSTC` before
//!   launch); the bundle launcher wires per-tool env vars the same way it
//!   wires `ISMA_COMPILER`/`ISMA_RUNNER`.
//! - A native compile needs a Rust toolchain at compile time, exactly as a
//!   JVM compile needs a JDK today.

use std::env;
use std::path::PathBuf;

/// Environment variable overriding the rustc executable.
pub const RUSTC_ENV: &str = "ISMA_RUSTC";

/// The backend's compile configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The rustc executable (a path or a `PATH`-resolved name).
    pub rustc: PathBuf,
}

impl Config {
    /// An explicit configuration (tests, embedders that resolve the path
    /// themselves).
    pub fn new(rustc: impl Into<PathBuf>) -> Self {
        Self {
            rustc: rustc.into(),
        }
    }

    /// Resolves the configuration: `ISMA_RUSTC` wins, else `rustc` on
    /// `PATH`.
    pub fn resolve() -> Self {
        let rustc = env::var_os(RUSTC_ENV)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("rustc"));
        Self { rustc }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_plain_rustc() {
        // Without the env var the default is the PATH-resolved `rustc`.
        // (The var is process-global; this test only runs meaningfully
        // without `ISMA_RUSTC` set — CI and local runs leave it unset.)
        if std::env::var_os(RUSTC_ENV).is_none() {
            let config = Config::resolve();
            assert_eq!(config.rustc, PathBuf::from("rustc"));
        }
        let config = Config::new("/opt/rust/bin/rustc");
        assert_eq!(config.rustc, PathBuf::from("/opt/rust/bin/rustc"));
    }
}
