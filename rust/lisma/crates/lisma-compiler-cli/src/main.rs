//! LISMA compiler CLI.
//!
//! Frozen contract (mirrors the Kotlin `lisma-compiler/cli`
//! `LismaCompilerCli.kt`): LISMA on stdin, `.class` on stdout (or
//! `--out <path>`), `--validate`, `row:col:msg` diagnostics, exit 0/1.
//! Orchestration lives here.
//!
//! * **Compile mode (default):** lex/parse → translate → FDM conversion for
//!   PDE-shaped models (`Hsm::is_pde`, the Kotlin `isPDE` gate) → JVM
//!   backend `generate` → the `.class` bytes to stdout (binary-safe) or to
//!   the `--out` file. Source errors print as `<row>:<col>:<message>` lines
//!   on stdout; internal failures (FDM, javac, config) go to stderr with the
//!   `lisma-compiler-cli: ` prefix (the Kotlin `fail()` stream).
//! * **Validate mode (`--validate`):** translate-only — no FDM, no class
//!   build. Exit 0 with no output on success; error lines on stdout and
//!   exit 1 on failure.
//!
//! Exit codes: `0` success, `1` any error.

use std::io::{Read, Write};
use std::process::exit;

fn main() {
    exit(run());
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
        compile_mode(&source, out_path)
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
/// PDE models, build the class, write it to `--out` or stdout.
fn compile_mode(source: &str, out_path: Option<&String>) -> i32 {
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
    // `ISMA_JAVAC` / `ISMA_CALCMODEL_CLASSPATH` win; the default resolver
    // walks up for the calcmodel classes / bundle jar.
    let config = lisma_backend_jvm::Config::resolve();
    match lisma_backend_jvm::generate(&hsm, &config) {
        Ok(class_bytes) => write_output(&class_bytes, out_path),
        // Kotlin: an IllegalStateException from the javac step → `fail(...)`
        // on stderr, nothing on stdout.
        Err(diagnostics) => {
            for diagnostic in &diagnostics {
                eprintln!("lisma-compiler-cli: {}", diagnostic.message);
            }
            1
        }
    }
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
