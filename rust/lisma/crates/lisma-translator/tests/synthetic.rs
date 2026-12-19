//! Synthetic parity test: the same canonical-dump comparison as
//! `differential.rs`, over hand-written models in `tests/synthetic/` that
//! cover the language features the corpus does not exercise: macros
//! (nested / indexed / user-function link), for cycles (intervals, points,
//! offsets, re-declaration, cycles in state bodies, pseudo states with
//! setters in cycles), batch initial conditions, `def const` defaults,
//! bare / chained constants, `der(x, n)` and quote derivative forms, the
//! linear system, PDE keyword / parameterised / mixed / `dx`-family forms,
//! plain / `apx` / `step` spatial variables, Neumann / Dirichlet edges,
//! the ODE → PDE conversion, state guards and `from` lists, pseudo-state
//! `else`, and the (unconsumed) `start` / `end` / `step` / `out` settings.
//!
//! The goldens in `tests/golden-synthetic/*.dump` are frozen output of the
//! Kotlin translator, regenerated exactly like the corpus goldens (see the
//! `differential.rs` header — the `tools/` dumper, the same classpath, with
//! `tests/synthetic/*.lisma` as input).

use std::fs;
use std::path::PathBuf;

use lisma_translator::{dump_hsm, translate};

#[test]
fn hsm_structure_matches_kotlin_translator_on_synthetic_models() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let golden_dir = manifest.join("tests/golden-synthetic");
    let model_dir = manifest.join("tests/synthetic");

    assert!(
        model_dir.is_dir(),
        "model dir not found: {}",
        model_dir.display()
    );

    let mut golden_paths: Vec<PathBuf> = fs::read_dir(&golden_dir)
        .expect("golden dir readable")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "dump"))
        .collect();
    golden_paths.sort();
    assert!(!golden_paths.is_empty(), "no golden fixtures found");

    let mut checked = 0usize;
    for gpath in golden_paths {
        let fname = gpath.file_name().unwrap().to_str().unwrap().to_string();
        let name = fname.strip_suffix(".dump").unwrap();
        let cpath = model_dir.join(format!("{}.lisma", name));
        assert!(
            cpath.exists(),
            "model missing for golden '{}': {}",
            name,
            cpath.display()
        );

        let src = fs::read_to_string(&cpath)
            .unwrap_or_else(|e| panic!("read {}: {}", cpath.display(), e));
        let golden = fs::read_to_string(&gpath).unwrap();

        let ast = lisma_parser::parse(&src)
            .unwrap_or_else(|errors| panic!("parse {} failed: {:?}", name, errors));
        let hsm = translate(ast).unwrap_or_else(|diagnostics| {
            panic!("translate {} failed: {}", name, {
                let mut message = String::new();
                for diagnostic in &diagnostics {
                    message.push_str(&diagnostic.render());
                    message.push('\n');
                }
                message
            })
        });
        let mine = dump_hsm(&hsm);

        let mine_lines: Vec<&str> = mine.lines().collect();
        let want_lines: Vec<&str> = golden.lines().collect();
        assert_eq!(
            mine_lines.len(),
            want_lines.len(),
            "{}: dump line count mismatch (mine={}, kotlin={})",
            name,
            mine_lines.len(),
            want_lines.len()
        );
        for (i, (m, w)) in mine_lines.iter().zip(want_lines.iter()).enumerate() {
            assert_eq!(
                m,
                w,
                "{}: dump line #{} differs\n  kotlin: {}\n  mine  : {}",
                name,
                i + 1,
                w,
                m
            );
        }
        checked += 1;
    }

    let model_count = fs::read_dir(&model_dir)
        .expect("model dir readable")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "lisma"))
        .count();
    assert_eq!(
        checked, model_count,
        "checked {} goldens but there are {} models",
        checked, model_count
    );
    eprintln!("synthetic HSM parity verified on {} models", checked);
}
