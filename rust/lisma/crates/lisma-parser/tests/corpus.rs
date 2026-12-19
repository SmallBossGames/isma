//! Differential acceptance: every model in `e2e-tests/models/*.lisma` must
//! parse without error.
//!
//! This is the corpus bar from the task doc. The full structural AST differential
//! against the Kotlin parser is deferred to the Task 05 HSM differential; here we
//! only require that the Rust parser accepts exactly the corpus the Kotlin
//! compiler accepts.

use std::fs;
use std::path::PathBuf;

use lisma_parser::parse;

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../e2e-tests/models")
}

#[test]
fn all_corpus_models_parse_without_error() {
    let dir = corpus_dir();
    assert!(dir.is_dir(), "corpus dir not found: {}", dir.display());

    let mut models: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("corpus dir readable")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "lisma"))
        .collect();
    models.sort();

    assert!(
        !models.is_empty(),
        "no .lisma models found in {}",
        dir.display()
    );

    let mut failures = Vec::new();
    let mut count = 0;
    for path in &models {
        count += 1;
        let src =
            fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {}", path.display(), e));
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if let Err(errors) = parse(&src) {
            let rendered: Vec<String> = errors.iter().map(|e| e.render()).collect();
            failures.push(format!("{}: {}", name, rendered.join(" | ")));
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} models failed to parse:\n{}",
        failures.len(),
        count,
        failures.join("\n")
    );
}

#[test]
fn corpus_has_expected_model_count() {
    // Sanity: the corpus should contain the 36 models referenced by the task.
    let dir = corpus_dir();
    let n = fs::read_dir(&dir)
        .expect("corpus dir readable")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "lisma"))
        .count();
    assert_eq!(n, 36, "expected 36 corpus models, found {}", n);
}
