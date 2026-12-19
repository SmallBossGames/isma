//! Differential test: this lexer's token stream must equal the ANTLR `LismaLexer`'s
//! over the whole `e2e-tests/models/*.lisma` corpus.
//!
//! The goldens in `tests/golden/*.tokens` are frozen output of the generated
//! ANTLR lexer (one token per line: `type<TAB>line<TAB>col<TAB>escaped-text`,
//! EOF skipped). Regenerate them from `Lisma.g4`'s generated lexer if the grammar
//! or the corpus changes; until then they are the parity reference.

use std::fs;
use std::path::PathBuf;

use lisma_lexer::lex;

/// Escape token text the same way the reference dumper does, so each token
/// occupies exactly one line.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

/// Render the lexed token stream in the golden format.
fn dump(src: &str) -> String {
    let out = lex(src);
    let mut s = String::new();
    for t in &out.tokens {
        s.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            t.kind.antlr_type(),
            t.span.line,
            t.span.col,
            escape(t.text(src))
        ));
    }
    s
}

#[test]
fn token_stream_matches_antlr_over_corpus() {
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
        .filter(|p| p.extension().is_some_and(|x| x == "tokens"))
        .collect();
    golden_paths.sort();
    assert!(!golden_paths.is_empty(), "no golden fixtures found");

    let mut checked = 0usize;
    for gpath in golden_paths {
        let fname = gpath.file_name().unwrap().to_str().unwrap().to_string();
        let name = fname.strip_suffix(".tokens").unwrap();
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

        let mine_dump = dump(&src);
        let mine: Vec<&str> = mine_dump.lines().collect();
        let want: Vec<&str> = golden.lines().collect();

        assert_eq!(
            mine.len(),
            want.len(),
            "{}: token count mismatch (mine={}, antlr={})",
            name,
            mine.len(),
            want.len()
        );
        for (i, (m, w)) in mine.iter().zip(want.iter()).enumerate() {
            assert_eq!(
                m,
                w,
                "{}: token #{} differs\n  antlr: {}\n  mine : {}",
                name,
                i + 1,
                w,
                m
            );
        }
        checked += 1;
    }

    assert!(
        checked >= 30,
        "expected the full corpus, only checked {} models",
        checked
    );
    eprintln!("differential parity verified on {} models", checked);
}
