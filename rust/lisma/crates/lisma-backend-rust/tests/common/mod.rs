//! Shared helpers for the backend's integration tests: the full Rust chain
//! (parse → translate → FDM for PDE models → backend) plus the locator for
//! the corpus models (mirrors `lisma-backend-jvm`'s `common` module).
//!
//! Each test binary includes this module via `mod common;` but uses a subset
//! of the helpers, so the unused ones are allowed (the lint is per binary).
#![allow(dead_code)]

use lisma_backend_rust::{generate, generate_source, Config};

/// Runs the front-end chain over LISMA source: parse → translate → FDM
/// conversion when the model is a PDE system (the `LismaCompiler` gate).
pub fn compile_to_hsm(source: &str) -> Result<lisma_hsm::Hsm, String> {
    let ast = lisma_parser::parse(source).map_err(|errors| {
        errors
            .iter()
            .map(|e| e.render())
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    let mut hsm = lisma_translator::translate(ast).map_err(|errors| {
        errors
            .iter()
            .map(|e| e.render())
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    if hsm.is_pde() {
        hsm = lisma_fdm::convert(hsm).map_err(|diagnostic| diagnostic.message)?;
    }
    Ok(hsm)
}

/// The full backend pipeline for LISMA source: front-end chain → emitted
/// Rust source → `rustc` → cdylib bytes.
pub fn compile_to_cdylib(source: &str, config: &Config) -> Result<Vec<u8>, String> {
    let hsm = compile_to_hsm(source)?;
    generate(&hsm, config).map_err(|diagnostics| {
        diagnostics
            .iter()
            .map(|d| d.render())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Renders the emitted Rust source for LISMA source (no `rustc`).
pub fn compile_to_source(source: &str) -> Result<String, String> {
    let hsm = compile_to_hsm(source)?;
    generate_source(&hsm).map_err(|diagnostics| {
        diagnostics
            .iter()
            .map(|d| d.render())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Walks up from the current directory looking for `e2e-tests/models`.
pub fn models_dir() -> Option<std::path::PathBuf> {
    walk_up().find_map(|dir| {
        let models = dir.join("e2e-tests").join("models");
        models.is_dir().then_some(models)
    })
}

/// A process-unique scratch file path under the temp dir (the compiled
/// artifacts are read back through `dlopen` by path).
pub fn temp_artifact_path(name: &str) -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "lisma-backend-rust-test-{}-{nanos:x}-{}-{name}",
        std::process::id(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    ))
}

fn walk_up() -> impl Iterator<Item = std::path::PathBuf> {
    let mut dir = std::env::current_dir().ok();
    std::iter::from_fn(move || {
        let current = dir.take()?;
        let next = current.clone();
        dir = current.parent().map(std::path::Path::to_path_buf);
        Some(next)
    })
}
