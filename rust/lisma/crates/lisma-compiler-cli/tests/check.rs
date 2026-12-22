//! The additive `--check` self-check mode: each backend verifies its own
//! health end to end (jvm: javac resolution + probe compile + class magic;
//! native: rustc + platform magic + the Model-ABI-v1 dlopen). The frozen
//! contract suites own the compile/validate paths — this suite is purely
//! additive.
//!
//! Matrix: `--check` (jvm default) passes, names jvm in its header, prints
//! one line per step, and never reads stdin (empty/junk stdin still passes —
//! the frozen compile path would fail on blank input); `--check --target
//! native` passes (skips cleanly without rustc); the jvm check skips cleanly
//! without the calcmodel classpath (the differential-suite convention); an
//! unknown/valueless `--target` stays a usage error.

use std::io::{BufReader, Read, Write};
use std::process::{Command, Stdio};

/// The result of one CLI run: exit code plus fully drained stdout/stderr.
struct Run {
    exit_code: i32,
    stdout: Vec<u8>,
    stderr: String,
}

/// Runs `lisma-compiler-cli` with `args`, feeding `stdin`. Check mode never
/// reads stdin — the tests feed empty or junk stdin on purpose, so a stdin
/// read would flip the exit code or corrupt the output.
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

/// stdout decoded (the check output is human-readable text).
fn stdout_str(run: &Run) -> String {
    String::from_utf8_lossy(&run.stdout).into_owned()
}

/// The jvm check needs the JVM backend: `javac` plus the calcmodel
/// classpath. Skip cleanly when the environment cannot provide them (the
/// differential-suite skip convention).
fn require_jvm_backend() -> bool {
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

/// Whether a rustc is resolvable the way `lisma-backend-rust` resolves it:
/// `ISMA_RUSTC` wins, else `rustc` on PATH. Skip cleanly when neither
/// provides it.
fn require_rustc() -> bool {
    if std::env::var_os("ISMA_RUSTC").is_some_and(|value| !value.is_empty()) {
        return true;
    }
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    let found = std::env::split_paths(&paths)
        .any(|dir| dir.join("rustc").is_file() || dir.join("rustc.exe").is_file());
    if !found {
        eprintln!("skipping: no rustc resolved (ISMA_RUSTC unset and rustc not on PATH)");
    }
    found
}

/// `--check` with no `--target` is the jvm check (the frozen default): exit
/// 0, the header names jvm, one line per step, and the final line passes.
/// Empty stdin proves check mode never reads it (the frozen compile path
/// would take the blank-input fail path).
#[test]
fn check_default_target_is_jvm_and_passes() {
    if !require_jvm_backend() {
        return;
    }
    let run = run_cli(&["--check"], &[]);
    assert_eq!(
        run.exit_code,
        0,
        "stdout:\n{}\nstderr: {}",
        stdout_str(&run),
        run.stderr
    );
    let out = stdout_str(&run);
    assert!(out.contains("check --target jvm"), "{out}");
    assert!(out.contains("[1/3] resolve javac: ok"), "{out}");
    assert!(out.contains("[2/3] compile probe model: ok"), "{out}");
    assert!(out.contains("[3/3] verify class artifact: ok"), "{out}");
    assert!(out.contains("check passed: jvm backend healthy"), "{out}");
}

/// `--check` ignores stdin content: junk on stdin (which the compile path
/// would try to parse) does not affect the check — it compiles the embedded
/// probe, not stdin.
#[test]
fn check_mode_ignores_stdin_content() {
    if !require_jvm_backend() {
        return;
    }
    let run = run_cli(&["--check"], b"this is not LISMA\n");
    assert_eq!(
        run.exit_code,
        0,
        "stdout:\n{}\nstderr: {}",
        stdout_str(&run),
        run.stderr
    );
    assert!(
        stdout_str(&run).contains("check passed"),
        "{}",
        stdout_str(&run)
    );
}

/// `--check --target native` passes: the probe compiles through rustc, the
/// artifact carries the platform shared-library magic (not cafebabe), and
/// the Model-ABI-v1 export loads with `isma_abi_version() == 1`.
#[test]
fn check_native_target_passes() {
    if !require_rustc() {
        return;
    }
    let run = run_cli(&["--check", "--target", "native"], &[]);
    assert_eq!(
        run.exit_code,
        0,
        "stdout:\n{}\nstderr: {}",
        stdout_str(&run),
        run.stderr
    );
    let out = stdout_str(&run);
    assert!(out.contains("check --target native"), "{out}");
    assert!(out.contains("[1/4] resolve rustc: ok"), "{out}");
    assert!(
        out.contains("[3/4] verify shared-library artifact: ok"),
        "{out}"
    );
    assert!(out.contains("dlopen ok; isma_abi_version() == 1"), "{out}");
    assert!(
        out.contains("check passed: native backend healthy"),
        "{out}"
    );
}

/// An unknown `--target` value in check mode stays the usage error: exit 1,
/// nothing on stdout, the `lisma-compiler-cli:` line on stderr. A dangling
/// `--target` (no value) fails the same way.
#[test]
fn check_bad_target_value_is_a_usage_error() {
    let run = run_cli(&["--check", "--target", "bogus"], &[]);
    assert_eq!(run.exit_code, 1);
    assert!(run.stdout.is_empty(), "stdout: {:?}", run.stdout);
    assert!(
        run.stderr.contains("unknown --target value: bogus"),
        "{}",
        run.stderr
    );

    let run = run_cli(&["--check", "--target"], &[]);
    assert_eq!(run.exit_code, 1);
    assert!(run.stdout.is_empty(), "stdout: {:?}", run.stdout);
    assert!(
        run.stderr.contains("--target requires a value"),
        "{}",
        run.stderr
    );
}
