//! The compiler CLI's frozen process contract (task 08, scenarios 1–5):
//! stdin → stdout `.class`, `--out`, `--validate`, `row:col:msg` diagnostics,
//! exit 0/1, and the blank-input fail path.
//!
//! Scenario 6 — the contract differential against the Kotlin CLI — lives in
//! [`differential`](./differential.rs).

use std::io::{BufReader, Read, Write};
use std::process::{Command, Stdio};

/// The simplest valid model: one ODE with its initial condition.
const VALID_MODEL: &str = "x' = 1;\nx(0) = 0;\n";

/// Parses cleanly but collects a semantic error (an `init_cond` without a
/// matching ODE) — the Kotlin CLI prints it `-1:-1:` on stdout.
const SEMANTIC_ERROR_MODEL: &str = "x' = 1;\nx(0) = 0;\ny(0) = 5;\n";

/// The result of one CLI run: exit code plus fully drained stdout/stderr.
struct Run {
    exit_code: i32,
    stdout: Vec<u8>,
    stderr: String,
}

/// Runs `lisma-compiler-cli` with `args`, feeding `stdin`.
///
/// stdout/stderr are drained on threads before the child is waited on, so a
/// chatty tool cannot deadlock the pipes (the UI consumer's drain pattern).
fn run_cli(args: &[&str], stdin: &[u8]) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_lisma-compiler-cli"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lisma-compiler-cli");
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let stdout_handle = std::thread::spawn(move || drain(stdout));
    let stderr_handle = std::thread::spawn(move || drain(stderr));
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(stdin)
        .expect("write stdin"); // dropped here: EOF for the child
    let status = child.wait().expect("wait for the CLI");
    Run {
        exit_code: status.code().expect("the CLI exited with a code"),
        stdout: stdout_handle.join().expect("stdout drain"),
        stderr: String::from_utf8_lossy(&stderr_handle.join().expect("stderr drain")).into_owned(),
    }
}

fn drain(pipe: impl Read) -> Vec<u8> {
    let mut buf = Vec::new();
    BufReader::new(pipe)
        .read_to_end(&mut buf)
        .expect("drain the pipe");
    buf
}

/// The compile-mode tests need the JVM backend: `javac` plus the calcmodel
/// classpath. Skip cleanly when the environment cannot provide them (the
/// headless-testability convention of `lisma-backend-jvm`).
fn require_backend() -> bool {
    if lisma_backend_jvm::Config::resolve()
        .calcmodel_classpath
        .is_empty()
    {
        eprintln!(
            "skipping: no calcmodel classpath resolved (build the calcmodel module or set \
             ISMA_CALCMODEL_CLASSPATH)"
        );
        return false;
    }
    true
}

/// Scenario 1: a valid model on stdin → `.class` bytes on stdout.
#[test]
fn valid_model_compiles_to_class_bytes_on_stdout() {
    if !require_backend() {
        return;
    }
    let run = run_cli(&[], VALID_MODEL.as_bytes());
    assert_eq!(run.exit_code, 0, "stderr: {}", run.stderr);
    assert!(
        run.stdout.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]),
        "stdout must carry the class-file magic, got {} bytes",
        run.stdout.len()
    );
}

/// Scenario 2: `--out <path>` writes the class to the file; stdout stays empty.
#[test]
fn out_flag_writes_the_class_to_the_file() {
    if !require_backend() {
        return;
    }
    let path = std::env::temp_dir().join(format!(
        "lisma-cli-out-{}-{}.class",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let run = run_cli(
        &["--out", path.to_str().expect("utf-8 temp path")],
        VALID_MODEL.as_bytes(),
    );
    assert_eq!(run.exit_code, 0, "stderr: {}", run.stderr);
    assert!(run.stdout.is_empty(), "stdout must stay empty with --out");
    let bytes = std::fs::read(&path).expect("the --out file exists");
    assert!(bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]));
    let _ = std::fs::remove_file(&path);
}

/// Scenario 3 (valid side): `--validate` on a valid model exits 0 with no
/// output — validate is translate-only, so no class is built.
#[test]
fn validate_exits_zero_with_no_output_on_a_valid_model() {
    let run = run_cli(&["--validate"], VALID_MODEL.as_bytes());
    assert_eq!(run.exit_code, 0, "stderr: {}", run.stderr);
    assert!(run.stdout.is_empty());
}

/// Scenario 3 (failing side): `--validate` on a failing model prints
/// `row:col:msg` lines on stdout and exits 1.
#[test]
fn validate_prints_diagnostics_and_exits_one_on_a_failing_model() {
    let run = run_cli(&["--validate"], SEMANTIC_ERROR_MODEL.as_bytes());
    assert_eq!(run.exit_code, 1);
    assert_diagnostics(&run.stdout);
}

/// Scenario 4: a syntax error → `row:col:msg` on stdout, exit 1.
#[test]
fn syntax_error_prints_a_positioned_diagnostic_and_exits_one() {
    let run = run_cli(&[], b"x = ;\n");
    assert_eq!(run.exit_code, 1);
    assert_diagnostics(&run.stdout);
    let text = String::from_utf8_lossy(&run.stdout);
    let first = text.lines().next().expect("at least one diagnostic line");
    assert!(
        first.starts_with("1:4:"),
        "the syntax error position must lead the line, got {first:?}"
    );
}

/// Scenario 4: a semantic error → `-1:-1:msg` lines on stdout, exit 1.
#[test]
fn semantic_error_prints_diagnostics_and_exits_one() {
    let run = run_cli(&[], SEMANTIC_ERROR_MODEL.as_bytes());
    assert_eq!(run.exit_code, 1);
    assert_diagnostics(&run.stdout);
    let text = String::from_utf8_lossy(&run.stdout);
    assert!(
        text.lines().all(|line| line.starts_with("-1:-1:")),
        "semantic diagnostics carry no position, got {text:?}"
    );
}

/// Scenario 5: empty (or blank) input → the Kotlin `fail()` path: nothing on
/// stdout, `lisma-compiler-cli: <message>` on stderr, exit 1.
#[test]
fn blank_input_takes_the_stderr_fail_path() {
    for input in ["", " ", "\n\t  \r\n"] {
        let run = run_cli(&[], input.as_bytes());
        assert_eq!(run.exit_code, 1, "input {input:?}");
        assert!(
            run.stdout.is_empty(),
            "the fail path writes nothing to stdout (input {input:?})"
        );
        assert_eq!(
            run.stderr, "lisma-compiler-cli: empty input: expected LISMA source on stdin\n",
            "input {input:?}"
        );
    }
}

/// Asserts every non-empty stdout line is a `<row>:<col>:<message>`
/// diagnostic (both positions integers) and that there is at least one.
fn assert_diagnostics(stdout: &[u8]) {
    let text = String::from_utf8_lossy(stdout);
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    assert!(
        !lines.is_empty(),
        "stdout must carry diagnostics, got {text:?}"
    );
    for line in lines {
        let (row, rest) = line.split_once(':').expect("row:col:msg shape");
        let (col, message) = rest.split_once(':').expect("row:col:msg shape");
        assert!(
            row.parse::<i32>().is_ok() && col.parse::<i32>().is_ok(),
            "positions must be integers, got {line:?}"
        );
        assert!(
            !message.is_empty(),
            "the message must not be empty, got {line:?}"
        );
    }
}
