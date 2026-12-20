//! Golden/snapshot tests for the emitted Rust source.
//!
//! The emitted source is a deterministic function of the analyzed HSM, so it
//! is frozen as a golden file and compared byte-for-byte: emitter-regression
//! snapshots that guard the renderer against drift. Equation/`y[idx]`/column
//! order follows the IR's declaration order — the same layout
//! `lisma-backend-jvm` bakes (the declaration-order artifact contract).
//!
//! The golden set spans the whole corpus's syntax space: the single-state
//! representatives (constants folded, algebraic equations with inlining, the
//! math functions, a literal round-trip fixture pinning the Java-exotic
//! literal forms) and the five hybrid representatives (sedlo, stickSlip2,
//! 2tanks, ball, 2masses) that exercise the state graph, guards, transitions,
//! setters and pseudo states. `ozone` is a PDE model (FDM-converted) and stays
//! out of the golden set, but every corpus model is run through the chain.
//!
//! Scope: every corpus model must render (single-state models are the trivial
//! automaton case). The `rustc` compile-clean + ABI smoke over the full
//! corpus is `abi_smoke.rs`.
//!
//! To regenerate a golden: set `LISMA_UPDATE_GOLDEN=1` and run this test.

mod common;

/// Models whose emitted source is frozen as a golden: the single-state
/// representatives and the five hybrid representatives (the task doc's list).
const GOLDEN_MODELS: &[&str] = &[
    "Ex1",
    "2equations",
    "redplot",
    "Ex14",
    "Ex18",
    "Ex21",
    "sedlo",
    "stickSlip2",
    "2tanks",
    "ball",
    "2masses",
];

fn golden_path(model: &str) -> String {
    format!(
        "{}/tests/golden/{model}.golden.rs",
        env!("CARGO_MANIFEST_DIR")
    )
}

#[test]
fn golden_models_reproduce_the_golden_source() {
    let models = match common::models_dir() {
        Some(m) => m,
        None => {
            eprintln!("corpus models not found; skipping golden test");
            return;
        }
    };

    let mut checked = 0;
    for model in GOLDEN_MODELS {
        let path = models.join(format!("{model}.lisma"));
        if !path.exists() {
            continue;
        }
        let source = common::compile_to_source(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{model}: chain failed: {e}"));
        let golden = golden_path(model);
        if std::env::var("LISMA_UPDATE_GOLDEN").is_ok() {
            std::fs::write(&golden, &source).unwrap();
            checked += 1;
            continue;
        }
        let expected = std::fs::read_to_string(&golden).unwrap_or_else(|_| {
            panic!("missing golden {golden}; regenerate with LISMA_UPDATE_GOLDEN=1")
        });
        assert_eq!(
            source, expected,
            "{model}: emitted source diverges from the frozen golden"
        );
        checked += 1;
    }
    assert!(checked > 0, "no golden models found to check");
}

/// The literal round-trip fixture: a model whose constants include the
/// Java-exotic forms (`6.103515625E11`, `1.11111E-4`) must render them
/// bit-identically — pinned byte-for-byte like the corpus goldens.
#[test]
fn fixture_literal_roundtrip_reproduces_its_golden() {
    let fixture = format!(
        "{}/tests/fixtures/literal_roundtrip.lisma",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = common::compile_to_source(&std::fs::read_to_string(&fixture).unwrap())
        .expect("fixture chain");
    let golden = golden_path("literal_roundtrip");
    if std::env::var("LISMA_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&golden, &source).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&golden).unwrap_or_else(|_| {
        panic!("missing golden {golden}; regenerate with LISMA_UPDATE_GOLDEN=1")
    });
    assert_eq!(
        source, expected,
        "literal_roundtrip: emitted source diverges from the frozen golden"
    );
}

/// Every corpus model runs through the chain and renders: single-state
/// models are the trivial automaton case, hybrid models the full state graph.
/// All 36 corpus models must render (the `rustc` compile-clean over the full
/// corpus is `abi_smoke.rs`).
#[test]
fn all_corpus_models_compile_clean() {
    let models = match common::models_dir() {
        Some(m) => m,
        None => {
            eprintln!("corpus models not found; skipping");
            return;
        }
    };

    let mut paths: Vec<_> = std::fs::read_dir(&models)
        .expect("read models dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "lisma"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no corpus models found");

    let mut rendered = 0;
    for path in &paths {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let hsm = common::compile_to_hsm(&std::fs::read_to_string(path).unwrap())
            .unwrap_or_else(|e| panic!("{name}: full chain failed: {e}"));
        lisma_backend_rust::generate_source(&hsm).unwrap_or_else(|diagnostics| {
            panic!(
                "{name}: model failed to render: {}",
                diagnostics[0].render()
            )
        });
        rendered += 1;
    }
    assert_eq!(rendered, paths.len(), "not every corpus model rendered");
    eprintln!("rendered all {rendered} corpus models");
}
