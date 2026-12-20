//! Loader error paths — the artifact's contract violations as the binary
//! reports them (temp fixture files: bad magic, ABI mismatch, missing symbol,
//! `y_len` inconsistency).

mod support;

use std::fs;

use support::{run_binary, write_temp_file, Fixture};

/// The required-option arguments pointing at `model`.
fn model_args(model: &str) -> Vec<String> {
    [
        "--model".to_owned(),
        model.to_owned(),
        "--start".to_owned(),
        "0".to_owned(),
        "--end".to_owned(),
        "1".to_owned(),
        "--step".to_owned(),
        "0.1".to_owned(),
        "--method".to_owned(),
        "Euler".to_owned(),
    ]
    .to_vec()
}

fn stderr_of(args: &[String]) -> (Option<i32>, String, Vec<u8>) {
    let out = run_binary(&args.iter().map(String::as_str).collect::<Vec<_>>());
    (
        out.status.code(),
        String::from_utf8(out.stderr).expect("UTF-8 stderr"),
        out.stdout,
    )
}

#[test]
fn garbage_file_is_a_dlopen_failure() {
    let path = write_temp_file("garbage.bin", b"not an elf");
    let (code, stderr, stdout) = stderr_of(&model_args(path.to_str().expect("UTF-8 path")));
    fs::remove_file(&path).ok();
    assert_eq!(code, Some(1));
    assert!(
        stderr.starts_with("simulation-runner: dlopen "),
        "unexpected stderr: {stderr}"
    );
    assert!(stdout.is_empty());
}

#[test]
fn abi_version_mismatch_is_a_clear_error() {
    let fixture = Fixture {
        name: "abi2",
        abi_version: 2,
        ..Fixture::unit("abi2")
    };
    let artifact = fixture.compile();
    let (code, stderr, stdout) = stderr_of(&model_args(artifact.to_str().expect("UTF-8 path")));
    fs::remove_file(&artifact).ok();
    assert_eq!(code, Some(1));
    assert_eq!(
        stderr,
        "simulation-runner: ABI version mismatch: artifact reports 2, expected 1\n"
    );
    assert!(stdout.is_empty());
}

#[test]
fn missing_export_is_a_dlsym_error() {
    let fixture = Fixture {
        name: "missing-rule",
        without_event_rule: true,
        ..Fixture::unit("missing-rule")
    };
    let artifact = fixture.compile();
    let (code, stderr, stdout) = stderr_of(&model_args(artifact.to_str().expect("UTF-8 path")));
    fs::remove_file(&artifact).ok();
    assert_eq!(code, Some(1));
    assert!(
        stderr.starts_with("simulation-runner: dlsym isma_event_rule from "),
        "unexpected stderr: {stderr}"
    );
    assert!(stdout.is_empty());
}

#[test]
fn y_len_de_count_mismatch_is_rejected() {
    // The state vector is indexed by the differential equations (the TIME
    // slot included): y_len must equal de_count.
    let fixture = Fixture {
        name: "bad-yle",
        y_len: 3,
        initial: "y[0] = t_start;\ny[1] = 0.0;\ny[2] = 0.0;",
        ..Fixture::unit("bad-yle")
    };
    let artifact = fixture.compile();
    let (code, stderr, stdout) = stderr_of(&model_args(artifact.to_str().expect("UTF-8 path")));
    fs::remove_file(&artifact).ok();
    assert_eq!(code, Some(1));
    assert_eq!(
        stderr,
        "simulation-runner: artifact y_len 3 does not match de_count 2\n"
    );
    assert!(stdout.is_empty());
}
