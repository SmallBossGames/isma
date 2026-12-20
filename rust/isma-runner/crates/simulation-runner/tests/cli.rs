//! End-to-end tests of the `simulation-runner-native` binary: the CLI
//! contract (flags, `--list-methods`, `fail()` shape, exit codes), the
//! exchange stream over a fixture artifact, cancellation, and the Radau 5
//! Newton-divergence handoff.

mod support;

use std::fs;
use std::io::Read;
use std::process::{Command, Stdio};

use support::{
    parse_stream, run_binary, send_signal, try_parse_header, Fixture, BIN, METHOD_NAMES,
};

/// The required-option arguments with the model at [model].
fn model_args(model: &str, start: &str, end: &str, step: &str, method: &str) -> Vec<String> {
    [
        "--model", model, "--start", start, "--end", end, "--step", step, "--method", method,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect()
}

#[test]
fn list_methods_prints_the_frozen_ten_names() {
    let out = run_binary(&["--list-methods"]);
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    let stdout = String::from_utf8(out.stdout).expect("UTF-8 stdout");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines, METHOD_NAMES);
}

#[test]
fn list_methods_wins_over_every_other_argument() {
    // The JVM checks `args.contains("--list-methods")` before parsing
    // (SimulationRunnerCli.kt:33): the run exits 0 without validating the rest.
    let out = run_binary(&["--list-methods", "--bogus", "junk"]);
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).expect("UTF-8 stdout");
    assert_eq!(stdout.lines().collect::<Vec<_>>(), METHOD_NAMES);
}

#[test]
fn euler_fixture_streams_the_hand_computed_run() {
    // y = [TIME, x], TIME' = 1, x' = 1, x(t0) = 0 — Euler [0, 1] step 0.1.
    // The TIME column is the loop's float accumulation (0.1 added repeatedly
    // is not exact); x accumulates the identical sequence (x' = 1, same
    // steps), so every row is [t, t, t, 1, 1] with t the accumulated time,
    // and the run ends exactly at t_end.
    let fixture = Fixture::unit("euler");
    let artifact = fixture.compile();
    let out = run_binary(&model_args(
        artifact.to_str().expect("UTF-8 path"),
        "0",
        "1",
        "0.1",
        "Euler",
    ));
    fs::remove_file(&artifact).ok();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let (names, rows) = parse_stream(&out.stdout).expect("parse stream");
    assert_eq!(names, ["TIME", "DE_0-TIME", "DE_1-x", "f0", "f1"]);

    // The runner's exact float sequence for the loop's t.
    let mut times = vec![0.0];
    let mut t = 0.0;
    while t < 1.0 {
        let h = 0.1f64.min(1.0 - t);
        t += h;
        times.push(t);
    }
    assert_eq!(rows.len(), times.len(), "one row per result point");
    for (row, &time) in rows.iter().zip(&times) {
        assert_eq!(row, &[time, time, time, 1.0, 1.0], "row at t={time}");
    }
    // TIME monotone; the terminal point lands exactly on t_end.
    for pair in rows.windows(2) {
        assert!(pair[1][0] > pair[0][0], "TIME must increase");
    }
    assert_eq!(rows.last().expect("rows")[0], 1.0);
    assert_eq!(rows.first().expect("rows")[0], 0.0);
}

#[test]
fn unknown_method_fails_with_the_jvm_message_and_no_stream() {
    // The JVM loads the model first, then the method (SimulationRunner.kt:41-43):
    // a loadable artifact + an unknown method name reaches the method lookup.
    let fixture = Fixture::unit("unknown-method");
    let artifact = fixture.compile();
    let out = run_binary(&model_args(
        artifact.to_str().expect("UTF-8 path"),
        "0",
        "1",
        "0.1",
        "Bogus",
    ));
    fs::remove_file(&artifact).ok();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stderr).expect("UTF-8 stderr"),
        "simulation-runner: Unknown integration method: Bogus\n"
    );
    // The method is created before the writer: no header bytes on stdout.
    assert!(out.stdout.is_empty());
}

#[test]
fn argument_errors_mirror_the_jvm_fail_shape() {
    let step_args = model_args("m.so", "0", "1", "0", "Euler");
    let step_refs: Vec<&str> = step_args.iter().map(String::as_str).collect();
    let cases: [(&[&str], &str); 3] = [
        (&["--bogus"], "simulation-runner: Unknown option: --bogus\n"),
        (
            &["--start", "0"],
            "simulation-runner: Missing required option --model\n",
        ),
        (
            &step_refs,
            "simulation-runner: Option --step must be positive\n",
        ),
    ];
    for (args, expected) in cases {
        let out = run_binary(args);
        assert_eq!(out.status.code(), Some(1), "args: {args:?}");
        assert_eq!(
            String::from_utf8(out.stderr).expect("UTF-8 stderr"),
            *expected
        );
        assert!(out.stdout.is_empty(), "no stream bytes on parse failure");
    }
}

#[test]
fn radau_newton_divergence_is_a_failed_simulation_not_a_crash() {
    // The Radau 5 Newton-cap test system (the methods' CubicModel, with the
    // TIME slot): y' = 1e6·y³, y(t0) = 1. The method panics with the JVM's
    // exact message; the runner reports it as a failed simulation — stderr
    // message, exit 1, valid partial stream (the header + the first result
    // point, emitted before the first step).
    let fixture = Fixture {
        name: "cubic",
        initial: "y[0] = t_start;\ny[1] = 1.0;",
        rhs: "rhs[0] = 1.0;\nrhs[1] = 1e6 * y[1] * y[1] * y[1];",
        ..Fixture::unit("cubic")
    };
    let artifact = fixture.compile();
    let out = run_binary(&model_args(
        artifact.to_str().expect("UTF-8 path"),
        "0",
        "1",
        "0.5",
        "Radau 5",
    ));
    fs::remove_file(&artifact).ok();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8(out.stderr).expect("UTF-8 stderr");
    assert!(
        stderr.starts_with("simulation-runner: Radau 5: Newton iteration diverged at t="),
        "unexpected stderr: {stderr}"
    );
    let (names, rows) = parse_stream(&out.stdout).expect("valid partial stream");
    assert_eq!(names, ["TIME", "DE_0-TIME", "DE_1-x", "f0", "f1"]);
    assert!(!rows.is_empty(), "the result point before the first step");
}

#[test]
fn sigterm_mid_run_exits_zero_with_a_valid_partial_stream() {
    cancel_mids_run_are_clean(libc::SIGTERM);
}

#[test]
fn sigint_mid_run_exits_zero_with_a_valid_partial_stream() {
    cancel_mids_run_are_clean(libc::SIGINT);
}

/// The cancellation contract (the JVM shutdown-hook path): a signal mid-run
/// stops the loop cleanly — exit 0, the header flushed, every emitted row
/// complete, TIME monotone, and the run cut short well before the end.
fn cancel_mids_run_are_clean(signal: i32) {
    let fixture = Fixture::unit("long");
    let artifact = fixture.compile();
    let mut child = Command::new(BIN)
        .args(model_args(
            artifact.to_str().expect("UTF-8 path"),
            "0",
            "1e15",
            "1",
            "Euler",
        ))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let mut stdout = child.stdout.take().expect("stdout");

    // Wait until the header and at least one complete row are observable:
    // the header flushes first, rows flush as the 8 KiB buffer fills (a
    // reader sees progress). Incremental — the child is still writing, so
    // the buffer grows past any whole-stream parse.
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let header = loop {
        let read = stdout.read(&mut chunk).expect("read stdout");
        assert!(read > 0, "stdout closed before the header arrived");
        buf.extend_from_slice(&chunk[..read]);
        if let Some(header) = try_parse_header(&buf).expect("malformed header") {
            break header;
        }
    };
    let (header_len, column_count) = header;
    let row_bytes = column_count * 8;
    while buf.len() < header_len + row_bytes {
        let read = stdout.read(&mut chunk).expect("read stdout");
        assert!(read > 0, "stdout closed before any row arrived");
        buf.extend_from_slice(&chunk[..read]);
    }

    send_signal(&mut child, signal);
    let mut rest = Vec::new();
    stdout.read_to_end(&mut rest).expect("read to EOF");
    let status = child.wait().expect("wait");
    fs::remove_file(&artifact).ok();
    buf.extend_from_slice(&rest);

    assert!(status.success(), "clean cancellation must exit 0");
    let (names, rows) = parse_stream(&buf).expect("valid partial stream");
    assert_eq!(names.len(), 5);
    assert!(!rows.is_empty());
    let mut previous = f64::NEG_INFINITY;
    for row in &rows {
        assert!(row[0] > previous, "TIME must increase");
        previous = row[0];
    }
    assert!(previous < 1e15, "the run was cut short, not completed");
}
