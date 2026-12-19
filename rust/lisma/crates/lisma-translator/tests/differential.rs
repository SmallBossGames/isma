//! Differential test: the Rust translator's HSM must equal the Kotlin
//! translator's HSM (structurally, in the canonical dump format) over the
//! whole `e2e-tests/models/*.lisma` corpus.
//!
//! The goldens in `tests/golden/*.dump` are frozen output of the Kotlin
//! translator (`lisma-compiler/lisma-translator-hsm`), dumped in the same
//! canonical format the Rust side produces (`src/dump.rs`): map-backed
//! collections sorted by key, lists in declaration order, opaque codes
//! normalized (unnamed constants by value, pseudo states by index), numbers
//! as 16-digit hex bit patterns, expressions in POLIZ form.
//!
//! # Regenerating the goldens
//!
//! The Kotlin-side dumper lives in `tools/` (`LismaHsmDump.java` +
//! `HsmDumper.java`, the exact mirror of `src/dump.rs`). From the repo root:
//!
//! ```sh
//! # 1. Build the Kotlin modules (produces build/classes/{java,kotlin}/main).
//! ./gradlew :lisma-compiler:lisma-translator-hsm:classes :lisma-compiler:hsm-core:classes
//!
//! # 2. Assemble the classpath (module classes + antlr4-runtime + kotlin-stdlib).
//! R=$PWD
//! CP="$R/lisma-compiler/lisma-translator-hsm/build/classes/java/main:\
//! $R/lisma-compiler/lisma-translator-hsm/build/classes/kotlin/main:\
//! $R/lisma-compiler/hsm-core/build/classes/java/main:\
//! $R/lisma-compiler/hsm-core/build/classes/kotlin/main:\
//! $HOME/.gradle/caches/modules-2/files-2.1/org.antlr/antlr4-runtime/4.13.2/\
//! fc3db6d844df652a3d5db31c87fa12757f13691d/antlr4-runtime-4.13.2.jar:\
//! $(find $HOME/.gradle/caches/modules-2/files-2.1/org.jetbrains.kotlin/kotlin-stdlib \
//!     -name 'kotlin-stdlib-2.*.jar' | grep -v sources | sort -V | tail -1)"
//!
//! # 3. Compile the dumper.
//! javac -cp "$CP" -d /tmp/lisma-dump \
//!     $R/rust/lisma/crates/lisma-translator/tools/LismaHsmDump.java \
//!     $R/rust/lisma/crates/lisma-translator/tools/HsmDumper.java
//!
//! # 4. Freeze one golden per corpus model (exits 2 with the diagnostics on
//! #    stderr if a model has translation errors — the corpus must be clean).
//! for model in $R/e2e-tests/models/*.lisma; do
//!     java -cp "$CP:/tmp/lisma-dump" LismaHsmDump "$model" \
//!         > "$R/rust/lisma/crates/lisma-translator/tests/golden/$(basename "${model%.lisma}").dump"
//! done
//! ```
//!
//! The goldens are the parity reference until the end-to-end simulation
//! parity (Tasks 07/10) supersedes them.

use std::fs;
use std::path::PathBuf;

use lisma_translator::{dump_hsm, translate};

#[test]
fn hsm_structure_matches_kotlin_translator_over_corpus() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let golden_dir = manifest.join("tests/golden");
    let corpus_dir = manifest.join("../../../../e2e-tests/models");

    assert!(
        corpus_dir.is_dir(),
        "corpus dir not found: {}",
        corpus_dir.display()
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
        let cpath = corpus_dir.join(format!("{}.lisma", name));
        assert!(
            cpath.exists(),
            "corpus file missing for golden '{}': {}",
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

    // Every corpus model must have a golden — the full corpus is the bar.
    let corpus_count = fs::read_dir(&corpus_dir)
        .expect("corpus dir readable")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "lisma"))
        .count();
    assert_eq!(
        checked, corpus_count,
        "checked {} goldens but the corpus has {} models",
        checked, corpus_count
    );
    assert!(
        checked >= 30,
        "expected the full corpus, only checked {}",
        checked
    );
    eprintln!("differential HSM parity verified on {} models", checked);
}
