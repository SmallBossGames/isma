//! Golden/snapshot tests for the emitted Rust source.
//!
//! The emitted source is a deterministic function of the analyzed HSM, so it
//! is frozen as a golden file and compared byte-for-byte: emitter-regression
//! snapshots that guard the renderer against drift. Equation/`y[idx]`/column
//! order follows the IR's declaration order — the same layout
//! `lisma-backend-jvm` bakes (the declaration-order artifact contract).
//!
//! The golden set is `lisma-backend-jvm`'s minus the hybrid models
//! (ball, sedlo, ozone carry `state` declarations — their emission lands
//! with task 06), plus the single-state representatives that cover the
//! corpus's syntax space: constants (folded), algebraic equations with
//! inlining, the math functions, and a literal round-trip fixture pinning
//! the Java-exotic literal forms.
//!
//! Scope gate: every corpus model is run through the chain here — the
//! single-state ones must render, the hybrid ones must be rejected with the
//! scope diagnostic. The `rustc` compile-clean + ABI smoke over the
//! single-state corpus is `abi_smoke.rs`.
//!
//! To regenerate a golden: set `LISMA_UPDATE_GOLDEN=1` and run this test.

mod common;

/// Models whose emitted source is frozen as a golden (the task doc's
/// single-state representatives).
const GOLDEN_MODELS: &[&str] = &["Ex1", "2equations", "redplot", "Ex14", "Ex18", "Ex21"];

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

/// Every corpus model runs through the chain: the single-state models must
/// render, the hybrid ones (states/transitions/pseudo states beyond the
/// initial state — task 06 scope) must be rejected with the scope diagnostic.
#[test]
fn all_corpus_models_respect_the_emission_scope() {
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
    let mut rejected = 0;
    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let hsm = common::compile_to_hsm(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{name}: full chain failed: {e}"));
        if lisma_backend_rust::is_single_state(&hsm) {
            lisma_backend_rust::generate_source(&hsm).unwrap_or_else(|diagnostics| {
                panic!(
                    "{name}: single-state model failed to render: {}",
                    diagnostics[0].render()
                )
            });
            rendered += 1;
        } else {
            let diagnostics = lisma_backend_rust::generate_source(&hsm)
                .expect_err("hybrid model must be rejected");
            assert!(
                diagnostics[0].message.contains("hybrid model"),
                "{name}: out-of-scope model rejected with the wrong diagnostic: {}",
                diagnostics[0].render()
            );
            rejected += 1;
        }
    }
    assert!(rendered > 0, "no single-state corpus models found");
    eprintln!("rendered {rendered} single-state models, rejected {rejected} hybrid models");
}
