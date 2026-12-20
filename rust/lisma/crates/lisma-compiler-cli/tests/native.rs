//! The additive native target (task 08): `--target native` runs the shared
//! front end, then `lisma-backend-rust` → the Model-ABI-v1 cdylib on stdout
//! (or `--out`). The frozen default path stays owned by `cli.rs` /
//! `differential.rs` — this suite is purely additive.
//!
//! Matrix: valid single-state and hybrid models → artifact + exit 0; syntax
//! and semantic errors → `row:col:msg` stdout + exit 1 (no artifact);
//! a broken `ISMA_RUSTC` → the internal-error shape + exit 1; an unwritable
//! `--out` → the `fail()` shape + exit 1; unknown `--target` values → usage
//! error; `--validate` target-agnostic; empty stdin → the frozen fail path.

use std::io::{BufReader, Read, Write};
use std::process::{Command, Stdio};

/// The simplest valid model: one ODE with its initial condition.
const VALID_MODEL: &str = "x' = 1;\nx(0) = 0;\n";

/// A hybrid model (two states, a guard transition, a `set` event) — the
/// transition smoke from `lisma-backend-rust`'s ABI suite.
const HYBRID_MODEL: &str = "v' = -9.81;\ny' = v;\n\nstate flip (v > 0){\n  v' = 100.0;\n  y' = v;\n  set v = -v;\n} from init;\n";

/// Parses cleanly but collects a semantic error (an `init_cond` without a
/// matching ODE) — printed `-1:-1:` on stdout.
const SEMANTIC_ERROR_MODEL: &str = "x' = 1;\nx(0) = 0;\ny(0) = 5;\n";

/// The result of one CLI run: exit code plus fully drained stdout/stderr.
struct Run {
    exit_code: i32,
    stdout: Vec<u8>,
    stderr: String,
}

/// Runs `lisma-compiler-cli` with `args`, feeding `stdin` (the environment
/// is inherited — `ISMA_RUSTC` in particular).
fn run_cli(args: &[&str], stdin: &[u8]) -> Run {
    run_cli_with_env(args, stdin, &[])
}

/// As [`run_cli`], with extra environment variables set on the child (the
/// broken-`ISMA_RUSTC` case).
fn run_cli_with_env(args: &[&str], stdin: &[u8], env: &[(&str, &str)]) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lisma-compiler-cli"));
    command.args(args).envs(env.iter().copied());
    let mut child = command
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

/// The artifact bytes carry a platform shared-object magic: ELF, PE/COFF,
/// or Mach-O (any of the load-command / fat magics).
fn is_platform_artifact(bytes: &[u8]) -> bool {
    const ELF: &[u8] = &[0x7F, b'E', b'L', b'F'];
    const PE: &[u8] = b"MZ";
    bytes.starts_with(ELF)
        || bytes.starts_with(PE)
        || bytes.starts_with(&0xFEED_FACFu32.to_le_bytes())
        || bytes.starts_with(&0xFEED_FACFu32.to_be_bytes())
        || bytes.starts_with(&0xFEED_FACEu32.to_le_bytes())
        || bytes.starts_with(&0xFEED_FACEu32.to_be_bytes())
        || bytes.starts_with(&0xCA_FE_BA_BEu32.to_be_bytes())
        || bytes.starts_with(&0xCEFA_EDFEu32.to_le_bytes())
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

/// A unique scratch file path (the `--out` artifact).
fn scratch_path(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "lisma-cli-native-{}-{}-{}",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ))
}

/// A valid single-state model → the cdylib bytes on stdout, exit 0.
#[test]
fn native_target_emits_artifact_on_stdout() {
    let run = run_cli(&["--target", "native"], VALID_MODEL.as_bytes());
    assert_eq!(run.exit_code, 0, "stderr: {}", run.stderr);
    assert!(
        is_platform_artifact(&run.stdout),
        "stdout must carry a platform artifact magic, got {} bytes",
        run.stdout.len()
    );
}

/// `--target native --out <path>` writes the artifact to the file; stdout
/// stays empty.
#[test]
fn native_target_out_flag_writes_the_artifact() {
    let path = scratch_path("out");
    let run = run_cli(
        &[
            "--target",
            "native",
            "--out",
            path.to_str().expect("utf-8 temp path"),
        ],
        VALID_MODEL.as_bytes(),
    );
    assert_eq!(run.exit_code, 0, "stderr: {}", run.stderr);
    assert!(run.stdout.is_empty(), "stdout must stay empty with --out");
    let bytes = std::fs::read(&path).expect("the --out file exists");
    assert!(
        is_platform_artifact(&bytes),
        "the --out file is an artifact"
    );
    let _ = std::fs::remove_file(&path);
}

/// A hybrid model (states, guard, setter event) → the artifact + exit 0:
/// the single-state path is not the only native shape.
#[test]
fn native_target_compiles_a_hybrid_model() {
    let run = run_cli(&["--target", "native"], HYBRID_MODEL.as_bytes());
    assert_eq!(run.exit_code, 0, "stderr: {}", run.stderr);
    assert!(is_platform_artifact(&run.stdout));
}

/// A syntax error → `row:col:msg` on stdout, exit 1 — the front end is
/// shared, so the diagnostics are target-independent, and no artifact is
/// written (every stdout line is a diagnostic).
#[test]
fn native_target_syntax_error_prints_diagnostics_and_exits_one() {
    let run = run_cli(&["--target", "native"], b"x = ;\n");
    assert_eq!(run.exit_code, 1);
    assert_diagnostics(&run.stdout);
    let text = String::from_utf8_lossy(&run.stdout);
    let first = text.lines().next().expect("at least one diagnostic line");
    assert!(
        first.starts_with("1:4:"),
        "the syntax error position must lead the line, got {first:?}"
    );
}

/// A semantic error → `-1:-1:msg` lines on stdout, exit 1 — identical to
/// the jvm target's rendering.
#[test]
fn native_target_semantic_error_prints_diagnostics_and_exits_one() {
    let run = run_cli(&["--target", "native"], SEMANTIC_ERROR_MODEL.as_bytes());
    assert_eq!(run.exit_code, 1);
    assert_diagnostics(&run.stdout);
    let text = String::from_utf8_lossy(&run.stdout);
    assert!(
        text.lines().all(|line| line.starts_with("-1:-1:")),
        "semantic diagnostics carry no position, got {text:?}"
    );
}

/// A broken `ISMA_RUSTC` (a missing executable) → the internal-error shape:
/// `lisma-compiler-cli: <message>` lines on stderr naming the tool, nothing
/// on stdout, exit 1.
#[test]
fn native_target_broken_rustc_takes_the_stderr_fail_path() {
    let run = run_cli_with_env(
        &["--target", "native"],
        VALID_MODEL.as_bytes(),
        &[("ISMA_RUSTC", "/nonexistent/lisma-t08-not-a-rustc")],
    );
    assert_eq!(run.exit_code, 1);
    assert!(
        run.stdout.is_empty(),
        "backend failures write nothing to stdout, got {:?}",
        String::from_utf8_lossy(&run.stdout)
    );
    assert!(
        run.stderr.contains("lisma-compiler-cli:"),
        "the fail prefix must lead, got {:?}",
        run.stderr
    );
    assert!(
        run.stderr.contains("rustc"),
        "the diagnostic must name the tool, got {:?}",
        run.stderr
    );
}

/// `--out` to an unwritable path (a missing parent directory) → the `fail()`
/// shape: nothing on stdout, `lisma-compiler-cli: <message>` on stderr,
/// exit 1.
#[test]
fn native_target_unwritable_out_takes_the_stderr_fail_path() {
    let path = std::path::Path::new("/nonexistent-lisma-t08-dir")
        .join("artifact.so")
        .to_str()
        .expect("utf-8 path")
        .to_owned();
    let run = run_cli(
        &["--target", "native", "--out", &path],
        VALID_MODEL.as_bytes(),
    );
    assert_eq!(run.exit_code, 1);
    assert!(
        run.stdout.is_empty(),
        "the fail path writes nothing to stdout, got {:?}",
        String::from_utf8_lossy(&run.stdout)
    );
    assert!(
        run.stderr.starts_with("lisma-compiler-cli: "),
        "the fail prefix must lead, got {:?}",
        run.stderr
    );
}

/// An unknown `--target` value → the usage-error shape: exit 1, nothing on
/// stdout, `lisma-compiler-cli: <message>` on stderr. A dangling `--target`
/// (no value) fails the same way.
#[test]
fn unknown_target_value_is_a_usage_error() {
    for args in [
        vec!["--target", "wasm"],
        vec!["--target", "NATIVE"],
        vec!["--target"],
    ] {
        let run = run_cli(&args, VALID_MODEL.as_bytes());
        assert_eq!(run.exit_code, 1, "args {args:?}");
        assert!(run.stdout.is_empty(), "args {args:?}");
        assert!(
            run.stderr.starts_with("lisma-compiler-cli: "),
            "args {args:?}, got {:?}",
            run.stderr
        );
    }
}

/// `--validate` is target-agnostic: with `--target native` it stays
/// translate-only (exit 0, no output on a valid model; diagnostics + exit 1
/// on a failing model — no backend runs either way).
#[test]
fn validate_is_target_agnostic() {
    let run = run_cli(
        &["--validate", "--target", "native"],
        VALID_MODEL.as_bytes(),
    );
    assert_eq!(run.exit_code, 0, "stderr: {}", run.stderr);
    assert!(run.stdout.is_empty());

    let run = run_cli(
        &["--validate", "--target", "native"],
        SEMANTIC_ERROR_MODEL.as_bytes(),
    );
    assert_eq!(run.exit_code, 1);
    assert_diagnostics(&run.stdout);

    let run = run_cli(&["--validate", "--target", "native"], b"x = ;\n");
    assert_eq!(run.exit_code, 1);
    assert_diagnostics(&run.stdout);
}

/// Empty (or blank) input keeps the frozen fail path even with
/// `--target native`: nothing on stdout, the `fail()` line on stderr,
/// exit 1.
#[test]
fn blank_input_keeps_the_frozen_fail_path_under_native() {
    for input in ["", " ", "\n\t  \r\n"] {
        let run = run_cli(&["--target", "native"], input.as_bytes());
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

/// The compile-mode tests on the jvm side need the JVM backend: `javac`
/// plus the calcmodel classpath. Skip cleanly when the environment cannot
/// provide them (the headless-testability convention of `lisma-backend-jvm`).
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

/// The explicit `--target jvm` is the frozen default: the same `.class`
/// bytes (the `PK`-vs-`CAFEBABE` note — `.class` files carry the
/// `CAFEBABE` magic, which is what the frozen differential suite pins).
#[test]
fn explicit_jvm_target_matches_the_frozen_default() {
    if !require_backend() {
        return;
    }
    let default = run_cli(&[], VALID_MODEL.as_bytes());
    let explicit = run_cli(&["--target", "jvm"], VALID_MODEL.as_bytes());
    assert_eq!(default.exit_code, 0, "stderr: {}", default.stderr);
    assert_eq!(explicit.exit_code, 0, "stderr: {}", explicit.stderr);
    assert!(
        default.stdout.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]),
        "the default output must carry the class-file magic"
    );
    assert_eq!(
        explicit.stdout, default.stdout,
        "the explicit jvm target must match the frozen default"
    );
}
