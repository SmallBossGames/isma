//! The `rustc` subprocess — compiles the emitted source to a cdylib and
//! captures the artifact bytes.
//!
//! Mirrors `lisma-backend-jvm`'s `javac` module: the source is written to a
//! one-shot scratch directory, the tool runs against it, the output artifact
//! is read back binary-safe, and the scratch directory is removed. The
//! emitted source is std-only and needs no classpath or dependency flags —
//! the `--crate-type cdylib` run against it is what proves the artifact's
//! self-containment (the same proof the javac run gives on the JVM side).
//!
//! The compile flags are pinned here and by the initiative spec:
//! `--edition 2021 -C opt-level=2 --crate-type cdylib`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::Diagnostic;

/// The rustc edition the emitted source is written for (pinned by the
/// initiative spec; the emitted source uses no edition-specific features).
pub const RUSTC_EDITION: &str = "2021";

/// The optimization level (pinned by the initiative spec).
pub const RUSTC_OPT_LEVEL: &str = "2";

/// Compiles `source` (a single std-only module) with `rustc` and returns the
/// bytes of the resulting cdylib.
///
/// rustc diagnostics on failure become [`Diagnostic`]s (one per output
/// line — the same shape the javac module produces for javac output).
pub fn compile_to_cdylib(config: &Config, source: &str) -> Result<Vec<u8>, Vec<Diagnostic>> {
    let work_dir = unique_temp_dir();
    fs::create_dir_all(&work_dir).map_err(|e| {
        vec![Diagnostic::new(format!(
            "failed to create the compile work directory {}: {e}",
            work_dir.display()
        ))]
    })?;

    let result = compile_in(config, source, &work_dir);

    // Best-effort cleanup — the work directory is scratch.
    let _ = fs::remove_dir_all(&work_dir);
    result
}

fn compile_in(config: &Config, source: &str, work_dir: &Path) -> Result<Vec<u8>, Vec<Diagnostic>> {
    let source_path = work_dir.join("model.rs");
    fs::write(&source_path, source).map_err(|e| {
        vec![Diagnostic::new(format!(
            "failed to write the generated source: {e}"
        ))]
    })?;

    // The cdylib's file extension is platform-specific (the artifact is
    // host-platform by design); `-o` pins the exact output path.
    let out_path = work_dir.join(format!("model.{}", env::consts::DLL_EXTENSION));

    let output = Command::new(&config.rustc)
        .arg("--edition")
        .arg(RUSTC_EDITION)
        .arg("-C")
        .arg(format!("opt-level={}", RUSTC_OPT_LEVEL))
        .arg("--crate-type")
        .arg("cdylib")
        .arg("-o")
        .arg(&out_path)
        .arg(&source_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            vec![Diagnostic::new(format!(
                "failed to run rustc ({}): {e}",
                config.rustc.display()
            ))]
        })?;

    if !output.status.success() {
        return Err(rustc_diagnostics(&output));
    }

    fs::read(&out_path).map_err(|e| {
        vec![Diagnostic::new(format!(
            "rustc succeeded but produced no artifact {}: {e}",
            out_path.display()
        ))]
    })
}

/// Collects the rustc output lines as diagnostics (stderr carries the errors,
/// stdout the notes; both are kept, blank lines dropped — the same shape the
/// javac module produces for javac output, so the CLI's `row:col:message`
/// rendering stays consistent across backends).
fn rustc_diagnostics(output: &std::process::Output) -> Vec<Diagnostic> {
    let text = String::from_utf8_lossy(&output.stderr);
    let notes = String::from_utf8_lossy(&output.stdout);
    let mut diagnostics: Vec<Diagnostic> = text
        .lines()
        .chain(notes.lines())
        .map(|line| line.trim_end())
        .filter(|line| !line.is_empty())
        .map(|line| Diagnostic::new(format!("rustc: {line}")))
        .collect();
    if diagnostics.is_empty() {
        diagnostics.push(Diagnostic::new(
            "rustc failed without producing diagnostics".to_owned(),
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
        "lisma-backend-rust-{}-{nanos:x}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_render_positionless_like_javac_module() {
        // The shape the CLI contract expects: `<row>:<col>:<message>`.
        let diagnostic = Diagnostic::new("rustc: boom");
        assert_eq!(diagnostic.render(), "-1:-1:rustc: boom");
    }

    #[test]
    fn empty_output_still_yields_a_diagnostic() {
        let output = std::process::Output {
            status: std::process::ExitStatus::default(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        // ExitStatus::default() is not a success status — but rustc_diagnostics
        // itself only reads the output streams; the empty-output fallback is
        // what matters here.
        let diagnostics = rustc_diagnostics(&output);
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0]
            .message
            .contains("failed without producing diagnostics"));
    }
}
