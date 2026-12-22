//! LISMA compiler CLI.
//!
//! Frozen contract (mirrors the Kotlin `lisma-compiler/cli`
//! `LismaCompilerCli.kt`): LISMA on stdin, `.class` on stdout (or
//! `--out <path>`), `--validate`, `row:col:msg` diagnostics, exit 0/1.
//! Orchestration lives here.
//!
//! * **Compile mode (default):** lex/parse → translate → FDM conversion for
//!   PDE-shaped models (`Hsm::is_pde`, the Kotlin `isPDE` gate) → backend
//!   `generate` → the artifact bytes to stdout (binary-safe) or to the
//!   `--out` file. Source errors print as `<row>:<col>:<message>` lines on
//!   stdout; internal failures (FDM, backend, config) go to stderr with the
//!   `lisma-compiler-cli: ` prefix (the Kotlin `fail()` stream).
//! * **Validate mode (`--validate`):** translate-only — no FDM, no backend.
//!   Exit 0 with no output on success; error lines on stdout and exit 1 on
//!   failure. Target-agnostic.
//! * **`--target <jvm|native>`** (task 08, additive; default `jvm`):
//!   selects the backend that renders the artifact after the shared front
//!   end — `jvm` emits the frozen `.class` bytes, `native` emits the
//!   Model-ABI-v1 cdylib via `lisma-backend-rust` (`ISMA_RUSTC` overrides
//!   the `rustc` executable). An unknown or valueless `--target` is a usage
//!   error (`fail()` on stderr, exit 1).
//! * **Check mode (`--check`)** (purely additive; no stdin read): each
//!   backend self-checks its own health by compiling the embedded probe
//!   model — jvm: the existing `ISMA_JAVAC`/walk-up resolution, the probe
//!   compile, the `cafebabe` class magic; native: the probe via
//!   `lisma-backend-rust`, the platform shared-library magic, then the
//!   Model-ABI-v1 export (`dlopen` + `isma_abi_version() == 1`). stdout is
//!   human-readable (one line per step/result, a `reason:` line on
//!   failure); exit 0 healthy, exit 1 unhealthy. The default target stays
//!   `jvm`; an unknown/valueless `--target` stays the usage error above.
//!
//! Exit codes: `0` success, `1` any error.

mod check;

use std::io::{Read, Write};
use std::process::exit;

fn main() {
    exit(run());
}

/// The backend that renders the compiled artifact (`--target`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// The frozen default: JVM `.class` bytes via `lisma-backend-jvm`.
    Jvm,
    /// The Model-ABI-v1 cdylib via `lisma-backend-rust`.
    Native,
}

/// The Kotlin `main`: argument handling, the blank-input fail path, then
/// validate or compile mode. Returns the exit code.
fn run() -> i32 {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    // Kotlin: `argList.contains("--validate")`.
    let validate = args.iter().any(|arg| arg == "--validate");
    // Kotlin: `argList.indexOf("--out")` — the following argument, if any.
    let out_path = args
        .iter()
        .position(|arg| arg == "--out")
        .and_then(|index| args.get(index + 1));
    // Task 08: `--target <jvm|native>` — the backend dispatch point. A
    // usage error fails before stdin is touched (the frozen blank-input
    // path still owns the empty-stdin case).
    let target = match parse_target(&args) {
        Ok(target) => target,
        Err(message) => return fail(&message),
    };

    // `--check`: the additive self-check mode — dispatched before stdin is
    // touched (check mode never reads stdin; the usage error above still
    // owns the bad `--target` case).
    if args.iter().any(|arg| arg == "--check") {
        return check::run(target);
    }

    // Kotlin: `System.`in`.bufferedReader().readText()` — the whole stream,
    // UTF-8 decoded (malformed bytes become U+FFFD, as the JEP 400 default
    // charset does).
    let mut input = Vec::new();
    if let Err(error) = std::io::stdin().read_to_end(&mut input) {
        return fail(&format!("{error}"));
    }
    let source = String::from_utf8_lossy(&input).into_owned();

    // Kotlin: `source.isBlank()` → `fail(...)`.
    if source.trim().is_empty() {
        return fail("empty input: expected LISMA source on stdin");
    }

    if validate {
        validate_mode(&source)
    } else {
        compile_mode(&source, out_path, target)
    }
}

/// Parses `--target <jvm|native>` — the argument following the flag, the
/// same scan `--out` uses. The default is `jvm` (the frozen contract); an
/// unknown or missing value is a usage error.
fn parse_target(args: &[String]) -> Result<Target, String> {
    let Some(index) = args.iter().position(|arg| arg == "--target") else {
        return Ok(Target::Jvm);
    };
    match args.get(index + 1).map(String::as_str) {
        Some("jvm") => Ok(Target::Jvm),
        Some("native") => Ok(Target::Native),
        Some(other) => Err(format!(
            "unknown --target value: {other} (expected: jvm, native)"
        )),
        None => Err("--target requires a value (expected: jvm, native)".to_owned()),
    }
}

/// Kotlin's validate mode: `LismaCompiler.validate` — translation only.
/// On success nothing is written and the exit code is 0; on failure the
/// diagnostic error lines go to stdout and the exit code is 1.
fn validate_mode(source: &str) -> i32 {
    let ast = match lisma_parser::parse(source) {
        Ok(ast) => ast,
        Err(errors) => {
            print_error_lines(errors.iter().map(lisma_parser::ParseError::render));
            return 1;
        }
    };
    match lisma_translator::translate(ast) {
        Ok(_model) => 0,
        Err(errors) => {
            print_error_lines(errors.iter().map(lisma_translator::Diagnostic::render));
            1
        }
    }
}

/// Kotlin's compile mode: `LismaCompiler.compile` — translate, FDM-convert
/// PDE models, render the artifact with the selected backend, write it to
/// `--out` or stdout. The front end (parse → translate → FDM) is shared;
/// `--target` is the dispatch point between the two backends.
fn compile_mode(source: &str, out_path: Option<&String>, target: Target) -> i32 {
    let ast = match lisma_parser::parse(source) {
        Ok(ast) => ast,
        Err(errors) => {
            print_error_lines(errors.iter().map(lisma_parser::ParseError::render));
            return 1;
        }
    };
    let mut hsm = match lisma_translator::translate(ast) {
        Ok(hsm) => hsm,
        Err(errors) => {
            print_error_lines(errors.iter().map(lisma_translator::Diagnostic::render));
            return 1;
        }
    };
    // The Kotlin `isPDE` gate: only PDE-shaped models go through the FDM
    // converter.
    if hsm.is_pde() {
        hsm = match lisma_fdm::convert(hsm) {
            Ok(hsm) => hsm,
            // Kotlin: `error("FDM conversion failed")` → IllegalStateException
            // → `fail(...)` on stderr. The port's diagnostic carries the
            // reason (stderr is not part of the frozen stdout contract).
            Err(diagnostic) => {
                return fail(&format!("FDM conversion failed: {}", diagnostic.message));
            }
        };
    }
    match target {
        Target::Jvm => {
            // `ISMA_JAVAC` / `ISMA_CALCMODEL_CLASSPATH` win; the default
            // resolver walks up for the calcmodel classes / bundle jar.
            let config = lisma_backend_jvm::Config::resolve();
            match lisma_backend_jvm::generate(&hsm, &config) {
                Ok(class_bytes) => write_output(&class_bytes, out_path),
                // Kotlin: an IllegalStateException from the javac step →
                // `fail(...)` on stderr, nothing on stdout.
                Err(diagnostics) => {
                    backend_failures(diagnostics.into_iter().map(|diagnostic| diagnostic.message))
                }
            }
        }
        Target::Native => {
            // `ISMA_RUSTC` wins; the default is `rustc` on PATH.
            let config = lisma_backend_rust::Config::resolve();
            match lisma_backend_rust::generate(&hsm, &config) {
                Ok(artifact) => write_output(&artifact, out_path),
                // Backend-rust failures (codegen, rustc, config) surface
                // through the same internal-error path as the javac step:
                // `lisma-compiler-cli: <message>` on stderr, nothing on
                // stdout.
                Err(diagnostics) => {
                    backend_failures(diagnostics.into_iter().map(|diagnostic| diagnostic.message))
                }
            }
        }
    }
}

/// The backend-failure path (both backends): one `lisma-compiler-cli:
/// <message>` line per diagnostic on **stderr**, exit code 1 — the Kotlin
/// `fail()` stream, nothing on stdout.
fn backend_failures(messages: impl Iterator<Item = String>) -> i32 {
    for message in messages {
        eprintln!("lisma-compiler-cli: {message}");
    }
    1
}

/// Kotlin's Success branch: `--out <path>` writes the file, otherwise the
/// raw class bytes go to stdout — binary-safe (no encoding layer) and
/// flushed.
fn write_output(class_bytes: &[u8], out_path: Option<&String>) -> i32 {
    if let Some(path) = out_path {
        return match std::fs::write(path, class_bytes) {
            Ok(()) => 0,
            Err(error) => fail(&format!("{error}")),
        };
    }
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    match out.write_all(class_bytes).and_then(|()| out.flush()) {
        Ok(()) => 0,
        Err(error) => fail(&format!("{error}")),
    }
}

/// Kotlin's `printlnErrorLines`: one `<row>:<col>:<message>` line per error
/// on stdout, flushed.
fn print_error_lines(lines: impl Iterator<Item = String>) {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in lines {
        if writeln!(out, "{line}").is_err() {
            break;
        }
    }
    let _ = out.flush();
}

/// Kotlin's `fail`: a `lisma-compiler-cli: <message>` line on **stderr**,
/// exit code 1.
fn fail(message: &str) -> i32 {
    eprintln!("lisma-compiler-cli: {message}");
    1
}
