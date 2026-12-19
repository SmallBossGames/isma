//! Golden/snapshot tests for the emitted Java source.
//!
//! The emitted source is a deterministic function of the analyzed HSM, so it is
//! frozen as a golden file and compared byte-for-byte. These goldens are
//! emitter-regression snapshots: [`MATCHING_MODELS`] were verified to match the
//! Kotlin-compiled source byte-for-byte and guard the renderer against drift.
//!
//! The backend replays the Kotlin artifact's `HashMap` iteration order (the
//! `java_hash_order` module), so the equation/`y[idx]`/column ordering matches
//! the Kotlin-compiled source for every corpus model - there is no ordering
//! divergence. Whole-corpus behavioural parity (byte-identical result streams
//! for all 36 corpus models) is asserted in `differential.rs`. See the crate
//! README.
//!
//! To regenerate a golden: set `LISMA_UPDATE_GOLDEN=1` and run this test.

mod common;

/// Models whose emitted source the Rust backend reproduces byte-for-byte.
/// `ozone` (the PDE model with two spatial variables) joined once the
/// `lisma-fdm` grid-axis fix made its converted HSM — and with it the emitted
/// source — byte-identical to the Kotlin-compiled one; it has no pseudo-states,
/// so its source carries no run-varying generated codes.
const MATCHING_MODELS: &[&str] = &["Ex1", "ball", "sedlo", "2equations", "ozone"];

fn golden_path(model: &str) -> String {
    format!(
        "{}/tests/golden/{model}.golden.java",
        env!("CARGO_MANIFEST_DIR")
    )
}

#[test]
fn matching_models_reproduce_the_golden_source() {
    let models = match common::models_dir() {
        Some(m) => m,
        None => {
            eprintln!("corpus models not found; skipping golden test");
            return;
        }
    };

    let mut checked = 0;
    for model in MATCHING_MODELS {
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
    assert!(checked > 0, "no matching models found to check");
}

/// Every corpus model must compile cleanly through the full Rust chain
/// (parse -> translate -> FDM-if-PDE -> backend). The byte-for-byte golden
/// comparison is limited to [`MATCHING_MODELS`] (emitter-regression snapshots);
/// whole-corpus parity is asserted at the result-stream level in
/// `differential.rs`, so here every model is covered by a successful-compile
/// assertion.
#[test]
fn all_corpus_models_compile_cleanly() {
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

    let mut count = 0;
    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let source = common::compile_to_source(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{name}: full chain failed: {e}"));
        // The emitted class extends the calcmodel HybridSystem and implements
        // InitialStateProvider (short names — the calcmodel types are imported).
        assert!(
            source.contains("extends HybridSystem implements InitialStateProvider"),
            "{name}: emitted class does not extend the calcmodel contract"
        );
        assert!(
            source.contains("import ru.nstu.isma.compiler.hsm.jvm.calcmodel.HybridSystem;"),
            "{name}: emitted class does not import the calcmodel types"
        );
        count += 1;
    }
    eprintln!("compiled {count} corpus models cleanly");
}
