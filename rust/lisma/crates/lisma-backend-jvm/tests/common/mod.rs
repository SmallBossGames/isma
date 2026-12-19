//! Shared helpers for the backend's integration tests: the full Rust chain
//! (parse → translate → FDM for PDE models → backend) plus the locators for
//! the corpus models and the pre-built bundle CLIs the differential harness
//! drives.
//!
//! Each test binary includes this module via `mod common;` but uses a subset
//! of the helpers, so the unused ones are allowed (the lint is per binary).
#![allow(dead_code)]

use lisma_backend_jvm::{Config, generate, generate_source};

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
/// Java source → `javac` → `.class` bytes.
pub fn compile_to_class(source: &str, config: &Config) -> Result<Vec<u8>, String> {
    let hsm = compile_to_hsm(source)?;
    generate(&hsm, config).map_err(|diagnostics| {
        diagnostics
            .iter()
            .map(|d| d.render())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Renders the emitted Java source for LISMA source (no `javac`).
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

/// Walks up from the current directory looking for a built bundle with both
/// CLIs (`build/bundle/lisma-compiler-cli-app` +
/// `build/bundle/simulation-runner-cli-app`). Returns the `build/bundle`
/// directory.
pub fn bundle_dir() -> Option<std::path::PathBuf> {
    walk_up().find_map(|dir| {
        let bundle = dir.join("build").join("bundle");
        let has_clis = bundle
            .join("lisma-compiler-cli-app")
            .join("bin")
            .join("lisma-compiler-cli")
            .is_file()
            && bundle
                .join("simulation-runner-cli-app")
                .join("bin")
                .join("simulation-runner-cli")
                .is_file();
        has_clis.then_some(bundle)
    })
}

/// The backend config for tests: the bundle's calcmodel jar as the classpath
/// (falls back to [`Config::resolve`] when no bundle is present).
pub fn test_config(bundle: &std::path::Path) -> Config {
    let calcmodel_jar = bundle
        .join("lisma-compiler-cli-app")
        .join("lib")
        .join("hsm-jvm-calcmodel-1.0.0.jar");
    if calcmodel_jar.is_file() {
        Config::new("javac", vec![calcmodel_jar])
    } else {
        Config::resolve()
    }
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
