//! The `javac` subprocess — compiles the emitted source against the
//! calcmodel classpath and captures the `.class` bytes.
//!
//! The Kotlin reference compiles in-process via the system Java compiler and
//! an in-memory file manager; the Rust backend instead invokes `javac` as a
//! subprocess (the CLI is already a separate process, and the task contract
//! keeps the backend dependency-free). The classpath points at the calcmodel
//! classes only — the emitted class must link against calcmodel and the JDK
//! alone, so a successful compilation *is* the proof that the artifact has no
//! dependency on any deleted compiler-internal module.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Diagnostic;
use crate::config::Config;

/// Compiles `source` (a `HybridSystem` subclass in `package`) with `javac`
/// and returns the bytes of the resulting `.class` file.
///
/// javac diagnostics on failure become [`Diagnostic`]s (one per output
/// line); the classpath the compile resolves against is `config`'s calcmodel
/// classpath.
pub fn compile_to_class_bytes(
    config: &Config,
    package: &str,
    class: &str,
    source: &str,
) -> Result<Vec<u8>, Vec<Diagnostic>> {
    let work_dir = unique_temp_dir();
    fs::create_dir_all(&work_dir).map_err(|e| {
        vec![Diagnostic::new(format!(
            "failed to create the compile work directory {}: {e}",
            work_dir.display()
        ))]
    })?;

    let result = compile_in(config, package, class, source, &work_dir);

    // Best-effort cleanup — the work directory is scratch.
    let _ = fs::remove_dir_all(&work_dir);
    result
}

fn compile_in(
    config: &Config,
    package: &str,
    class: &str,
    source: &str,
    work_dir: &Path,
) -> Result<Vec<u8>, Vec<Diagnostic>> {
    if config.calcmodel_classpath.is_empty() {
        return Err(vec![Diagnostic::new(
            "calcmodel classpath is not resolved: set ISMA_CALCMODEL_CLASSPATH (or build the \
             calcmodel module / bundle) so the generated class has something to compile against",
        )]);
    }

    // javac requires the source file to be named after the public class.
    let source_path = work_dir.join(format!("{class}.java"));
    fs::write(&source_path, source).map_err(|e| {
        vec![Diagnostic::new(format!(
            "failed to write the generated source: {e}"
        ))]
    })?;

    let out_dir = work_dir.join("out");
    let classpath = match std::env::join_paths(config.calcmodel_classpath.iter().cloned()) {
        Ok(path) => path.to_string_lossy().into_owned(),
        Err(e) => {
            return Err(vec![Diagnostic::new(format!(
                "failed to build the javac classpath: {e}"
            ))]);
        }
    };

    let output = Command::new(&config.javac)
        .arg("-classpath")
        .arg(&classpath)
        .arg("-d")
        .arg(&out_dir)
        .arg(&source_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            vec![Diagnostic::new(format!(
                "failed to run javac ({}): {e}",
                config.javac.display()
            ))]
        })?;

    if !output.status.success() {
        return Err(javac_diagnostics(&output));
    }

    let class_path = out_dir
        .join(package.replace('.', "/"))
        .join(format!("{class}.class"));
    fs::read(&class_path).map_err(|e| {
        vec![Diagnostic::new(format!(
            "javac succeeded but produced no class file {}: {e}",
            class_path.display()
        ))]
    })
}

/// Collects the javac output lines as diagnostics (stdout carries notes,
/// stderr the errors; both are kept, blank lines dropped).
fn javac_diagnostics(output: &std::process::Output) -> Vec<Diagnostic> {
    let text = String::from_utf8_lossy(&output.stderr);
    let notes = String::from_utf8_lossy(&output.stdout);
    let mut diagnostics: Vec<Diagnostic> = text
        .lines()
        .chain(notes.lines())
        .map(|line| line.trim_end())
        .filter(|line| !line.is_empty())
        .map(|line| Diagnostic::new(format!("javac: {line}")))
        .collect();
    if diagnostics.is_empty() {
        diagnostics.push(Diagnostic::new(
            "javac failed without producing diagnostics".to_owned(),
        ));
    }
    diagnostics
}

/// A process-unique scratch directory name (nanosecond timestamp + counter;
/// the compile is one-shot, so collisions are the only concern).
fn unique_temp_dir() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "lisma-backend-jvm-{}-{nanos:x}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}
