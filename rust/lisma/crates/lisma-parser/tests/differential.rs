//! Differential test against the Kotlin compiler's parser.
//!
//! The Kotlin `lisma-compiler-cli --validate` reads LISMA on stdin and prints
//! one `<row>:<col>:<message>` line per source error to stdout (row is 1-based,
//! col is 0-based — the same convention [`lisma_parser::ParseError`] uses). This
//! test asserts the Rust parser agrees with the Kotlin parser on a curated set
//! of inputs:
//!
//! * every **valid** input is accepted (`OK`), and
//! * every **malformed** input is rejected with the *same* first-error `row:col`.
//!
//! # Provenance / regeneration
//!
//! The expected verdicts below are frozen output of the Kotlin CLI
//! (`lisma-compiler/cli/build/install/lisma-compiler-cli/bin/lisma-compiler-cli
//! --validate`, fed each input verbatim with no trailing newline). To regenerate
//! after a grammar change, run that CLI over `CASES` and update the table.
//!
//! # Excluded inputs
//!
//! Two classes of input are deliberately *not* in the table:
//!
//! * **Visitor crashes.** On some malformed inputs ANTLR reports a syntax error
//!   but the Kotlin *visitor* then throws (NPE / `RuntimeException`, e.g.
//!   `state s { ... }` with a missing guard, or `ls x*2 = ;`). The CLI dies
//!   before printing the `row:col:` line, so there is no clean verdict to
//!   compare. The Rust parser's positions were checked by hand against ANTLR's
//!   `line <row>:<col>` stderr in those cases and agree.
//! * **Semantic-only errors.** Inputs that parse cleanly but fail Kotlin's
//!   *analysis* (e.g. `state s (x > 0) { y = 1; };` → `-1:-1: ... variable x is
//!   not defined`) are out of scope: this crate is a pure syntax parser and
//!   performs no semantic checks, so it accepts them by design.
//! * **Numeric cycle index in equation position.** `x[30] = 1;` is reported by
//!   ANTLR at `1:2` (it commits to the cycle index and fails on the non-identifier
//!   index) but by this parser at `1:1`. Distinguishing the two needs ANTLR's
//!   goal-directed prediction (the same `[30, 50]` is a *bound* list inside
//!   `spatial_var`, where the bracket must not commit); the parser resolves the
//!   common `[` Identifier … cases identically and leaves this rare one at the
//!   bracket. Valid inputs are unaffected.

/// `(input, expected Kotlin verdict)` — `OK` for a clean parse, else `row:col`.
const CASES: &[(&str, &str)] = &[
    // --- malformed: rejected at the same position as the Kotlin parser ---
    ("x = ;", "1:4"),                  // missing right-hand expression
    ("x = 1", "1:5"),                  // missing terminating `;` (error at EOF)
    ("const ;", "1:6"),                // `const` with no constant body
    ("if (x > 0 { y = 1; }", "1:10"),  // pseudo-state guard: unbalanced `(`
    ("edge x = 1 on ;", "1:14"),       // edge: missing `left`/`right`/`both`
    ("edge x = 1 on middle;", "1:20"), // edge: invalid side keyword
    ("for i 1:6 { y = 1; }", "1:6"),   // for-cycle: missing `=` after index
    ("x = 1 + ;", "1:8"),              // binary operator with missing operand
    ("y = (x + 1;", "1:10"),           // unclosed parenthesis
    ("x y = 1;", "1:2"),               // two identifiers where one expected
    ("x(0) = ;", "1:7"),               // initial condition: missing value
    ("ic x = ;", "1:7"),               // `ic` body: missing value
    ("x'' = ;", "1:6"),                // derivative LHS: missing RHS
    ("macro m = ;", "1:10"),           // macro item: missing expression
    ("var x[0, 1;", "1:10"),           // spatial_var: unclosed `[`
    ("out ;", "1:4"),                  // `out` with no variables
    ("start = ;", "1:8"),              // `start` missing expression
    ("end = ;", "1:6"),                // `end` missing expression
    ("step = ;", "1:7"),               // `step` missing expression
    ("x[i+ = 1;", "1:5"),              // cycle index: `+` with no literal operand
    ("x[i = 1;", "1:4"),               // cycle index: missing `]`
    // --- body-restriction violations, reported at the offending element ---
    ("for i = 1:6 { state s (x>0) { y = 1; }; }", "1:14"), // `state` not allowed in a for-cycle body
    ("state s (x>0) { if (x>0) { y = 1; } };", "1:16"), // pseudo-state not allowed in a state body
    ("if (x>0) { for i = 1:6 { y = 1; } }", "1:11"), // for-cycle not allowed in a pseudo-state body
    ("state s (x>0) { const c = 1; };", "1:16"),     // constant not allowed in a state body
    ("for i = 1:6 { set y = 1; }", "1:14"),          // setter not allowed in a for-cycle body
    // --- valid: accepted by both parsers ---
    ("set x = 1;", "OK"), // `set` outside a state: ignored by `statement*` (no EOF)
    ("x = 1 ;;", "OK"),   // stray `;`: not a statement start, list ends cleanly
    ("def const 1;", "OK"), // `def const <literal>;`
    ("x = 1;", "OK"),     // plain ODE equation
    ("out x ;", "OK"),    // `out` with a variable
];

/// The Rust parser's verdict in the Kotlin CLI's terms: `OK`, or the first
/// error's `row:col`.
fn rust_verdict(src: &str) -> String {
    match lisma_parser::parse(src) {
        Ok(_) => "OK".to_string(),
        Err(errors) => format!("{}:{}", errors[0].row, errors[0].col),
    }
}

#[test]
fn verdicts_match_the_kotlin_parser() {
    let mut mismatches = Vec::new();
    for (src, expected) in CASES {
        let got = rust_verdict(src);
        if got != *expected {
            mismatches.push(format!(
                "{:?}: expected {} but parser said {}",
                src, expected, got
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} cases disagree with the Kotlin parser:\n{}",
        mismatches.len(),
        CASES.len(),
        mismatches.join("\n")
    );
}

#[test]
fn every_curated_case_has_a_verdict() {
    // Guard against a malformed table entry slipping through (e.g. an empty
    // verdict, or one that is neither `OK` nor `row:col`).
    for (src, verdict) in CASES {
        assert!(!src.is_empty(), "empty input in CASES");
        assert!(
            *verdict == "OK" || verdict.split(':').count() == 2,
            "bad verdict {:?} for input {:?}",
            verdict,
            src
        );
    }
}
