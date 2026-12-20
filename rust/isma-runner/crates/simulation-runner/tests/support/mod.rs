//! Test support for the `simulation-runner-native` integration tests:
//! fixture artifacts compiled at test time with `rustc` (the pattern
//! lisma-backend-rust's ABI smoke uses) and the exchange-format stream
//! parser. (The bin crate's unit-test helpers are not importable from here —
//! the small parser is duplicated by necessity.)
//!
//! Shared scaffolding: each test binary uses a subset of the helpers.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The frozen `--list-methods` emission (the registry order — lexicographic,
/// matching the JVM's `IntegrationMethodsLibrary.getIntegrationMethodNames()`).
/// (Not every test binary uses it — hence the allow.)
#[allow(dead_code)]
pub const METHOD_NAMES: [&str; 10] = [
    "Euler",
    "Implicit Euler",
    "MK 2-2",
    "Radau 5",
    "Runge-Kutta 2",
    "Runge-Kutta 2-3",
    "Runge-Kutta 3",
    "Runge-Kutta 3-1",
    "Runge-Kutta-Fehlberg",
    "Runge-Kutta-Merson",
];

/// The runner binary under test.
pub const BIN: &str = env!("CARGO_BIN_EXE_simulation-runner-native");

/// One fixture artifact's shape — the parts that vary between fixtures.
pub struct Fixture {
    pub name: &'static str,
    pub abi_version: u32,
    pub y_len: usize,
    pub de_codes: &'static [&'static str],
    pub ae_codes: &'static [&'static str],
    /// The `isma_initial` body (writes `y`, `y_len` slots; `t_start` in scope).
    pub initial: &'static str,
    /// The `isma_rhs` body (`y`: `y_len` slots, `rhs`: `de + ae` slots).
    pub rhs: &'static str,
    /// The `isma_check_transition` body (`y` mutable, `y_len` slots).
    pub check_transition: &'static str,
    /// The `isma_event_count` expression.
    pub event_count: &'static str,
    /// The `isma_event` expression (`index`, `y` in scope).
    pub event: &'static str,
    /// Omit the `isma_event_rule` export (the missing-symbol fixture).
    pub without_event_rule: bool,
}

impl Fixture {
    /// The trivial single-automaton fixture: `y = [TIME, x]`, `TIME' = 1`,
    /// `x' = 1`, `x(t0) = 0`, no transitions, no events.
    pub fn unit(name: &'static str) -> Self {
        Self {
            name,
            abi_version: 1,
            y_len: 2,
            de_codes: &["TIME", "x"],
            ae_codes: &[],
            initial: "y[0] = t_start;\ny[1] = 0.0;",
            rhs: "rhs[0] = 1.0;\nrhs[1] = 1.0;",
            check_transition: "-1",
            event_count: "0",
            event: "0.0",
            without_event_rule: false,
        }
    }

    pub fn source(&self) -> String {
        let de_count = self.de_codes.len();
        let ae_count = self.ae_codes.len();
        let codes = |codes: &[&'static str]| -> String {
            codes
                .iter()
                .map(|code| format!("b\"{code}\\0\""))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let event_rule = if self.without_event_rule {
            String::new()
        } else {
            "#[no_mangle]\npub extern \"C\" fn isma_event_rule(index: usize) -> i32 {\n    let _ = index;\n    0\n}\n"
                .to_owned()
        };
        format!(
            "// Generated test fixture — Model ABI v1.\n\
             #![allow(unused_variables)]\n\
             \n\
             #[no_mangle]\npub extern \"C\" fn isma_abi_version() -> u32 {{\n    {}\n}}\n\
             #[no_mangle]\npub extern \"C\" fn isma_y_len() -> usize {{\n    {}\n}}\n\
             #[no_mangle]\npub extern \"C\" fn isma_de_count() -> usize {{\n    {}\n}}\n\
             #[no_mangle]\npub extern \"C\" fn isma_ae_count() -> usize {{\n    {}\n}}\n\
             static DE_CODES: [&[u8]; {}] = [{}];\n\
             static AE_CODES: [&[u8]; {}] = [{}];\n\
             #[no_mangle]\npub extern \"C\" fn isma_de_code(index: usize) -> *const std::os::raw::c_char {{\n    DE_CODES[index].as_ptr() as *const std::os::raw::c_char\n}}\n\
             #[no_mangle]\npub extern \"C\" fn isma_ae_code(index: usize) -> *const std::os::raw::c_char {{\n    AE_CODES[index].as_ptr() as *const std::os::raw::c_char\n}}\n\
             #[no_mangle]\npub extern \"C\" fn isma_initial(t_start: f64, out: *mut f64) {{\n    let y = unsafe {{ std::slice::from_raw_parts_mut(out, {}) }};\n    {}\n}}\n\
             #[no_mangle]\npub extern \"C\" fn isma_rhs(y: *const f64, out: *mut f64) {{\n    let y = unsafe {{ std::slice::from_raw_parts(y, {}) }};\n    let rhs = unsafe {{ std::slice::from_raw_parts_mut(out, {} + {}) }};\n    {}\n}}\n\
             #[no_mangle]\npub extern \"C\" fn isma_check_transition(y: *mut f64) -> i32 {{\n    let y = unsafe {{ std::slice::from_raw_parts_mut(y, {}) }};\n    {}\n}}\n\
             #[no_mangle]\npub extern \"C\" fn isma_event_count() -> usize {{\n    {}\n}}\n\
             #[no_mangle]\npub extern \"C\" fn isma_event(index: usize, y: *const f64) -> f64 {{\n    let _ = (index, y);\n    {}\n}}\n\
             {event_rule}",
            self.abi_version,
            self.y_len,
            de_count,
            ae_count,
            de_count,
            codes(self.de_codes),
            ae_count,
            codes(self.ae_codes),
            self.y_len,
            self.initial,
            self.y_len,
            de_count,
            ae_count,
            self.rhs,
            self.y_len,
            self.check_transition,
            self.event_count,
            self.event,
        )
    }

    /// Compiles the fixture with `rustc` (cdylib, optimized) and returns the
    /// artifact path (the caller removes it).
    pub fn compile(&self) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let stem = format!(
            "simulation-runner-fixture-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let source_path = std::env::temp_dir().join(format!("{stem}.rs"));
        let artifact_path = std::env::temp_dir().join(format!("lib{stem}.so"));
        fs::write(&source_path, self.source()).expect("write fixture source");
        let status = Command::new("rustc")
            .args([
                "--edition",
                "2021",
                "--crate-type",
                "cdylib",
                "-O",
                "-o",
                &artifact_path.display().to_string(),
                &source_path.display().to_string(),
            ])
            .status()
            .expect("run rustc");
        fs::remove_file(&source_path).ok();
        assert!(status.success(), "fixture {} failed to compile", self.name);
        artifact_path
    }
}

/// Writes `bytes` to a uniquely-named temp file and returns the path.
pub fn write_temp_file(name: &str, bytes: &[u8]) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "simulation-runner-{}-{}-{name}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, bytes).expect("write temp file");
    path
}

/// The exchange-format stream parser (mirror of the writer): i16 BE column
/// count, per column i16 BE name length + UTF-8 name, rows of BE f64.
pub fn parse_stream(bytes: &[u8]) -> Result<(Vec<String>, Vec<Vec<f64>>), String> {
    let mut offset = 0;
    let count = read_u16(bytes, &mut offset)? as usize;
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        let len = read_u16(bytes, &mut offset)? as usize;
        let end = offset + len;
        let name = std::str::from_utf8(
            bytes
                .get(offset..end)
                .ok_or_else(|| format!("truncated name at offset {offset}"))?,
        )
        .map_err(|e| format!("invalid UTF-8 name: {e}"))?;
        names.push(name.to_owned());
        offset = end;
    }
    let mut rows = Vec::new();
    while offset < bytes.len() {
        let mut row = Vec::with_capacity(count);
        for column in 0..count {
            let end = offset + 8;
            let value = f64::from_be_bytes(
                bytes
                    .get(offset..end)
                    .ok_or_else(|| {
                        format!("truncated row value at offset {offset} (column {column})")
                    })?
                    .try_into()
                    .expect("8 bytes"),
            );
            row.push(value);
            offset = end;
        }
        rows.push(row);
    }
    Ok((names, rows))
}

/// Parses the header prefix of a live stream — the cancellation tests need
/// it while the child is still writing (a full [`parse_stream`] only
/// succeeds on a complete stream, and re-parsing a growing buffer is
/// quadratic).
///
/// `Ok(None)` — more bytes needed; `Err` — malformed; `Ok(Some((header_len,
/// column_count)))` — the header is complete.
pub fn try_parse_header(bytes: &[u8]) -> Result<Option<(usize, usize)>, String> {
    if bytes.len() < 2 {
        return Ok(None);
    }
    let count = u16::from_be_bytes(bytes[..2].try_into().expect("2 bytes")) as usize;
    let mut offset = 2;
    for _ in 0..count {
        if bytes.len() < offset + 2 {
            return Ok(None);
        }
        let len =
            u16::from_be_bytes(bytes[offset..offset + 2].try_into().expect("2 bytes")) as usize;
        offset += 2;
        if bytes.len() < offset + len {
            return Ok(None);
        }
        offset += len;
    }
    Ok(Some((offset, count)))
}

fn read_u16(bytes: &[u8], offset: &mut usize) -> Result<u16, String> {
    let end = *offset + 2;
    let value = u16::from_be_bytes(
        bytes
            .get(*offset..end)
            .ok_or_else(|| format!("truncated u16 at offset {offset}"))?
            .try_into()
            .expect("2 bytes"),
    );
    *offset = end;
    Ok(value)
}

/// Sends `signal` to the child (the cancellation tests).
pub fn send_signal(child: &mut std::process::Child, signal: i32) {
    // Safety: the pid is the live child's.
    unsafe {
        libc::kill(child.id() as libc::pid_t, signal);
    }
}

/// Runs the binary with `args` (stdout/stderr captured).
pub fn run_binary<S: AsRef<OsStr>>(args: &[S]) -> std::process::Output {
    Command::new(BIN)
        .args(args)
        .output()
        .expect("spawn simulation-runner-native")
}
