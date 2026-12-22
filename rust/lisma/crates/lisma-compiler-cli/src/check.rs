//! The `--check` self-check mode (purely additive to the frozen CLI
//! contract): each backend verifies its own health end to end by compiling
//! the embedded probe model and validating the artifact it emits.
//!
//! Contract:
//!
//! * `lisma-compiler-cli --check [--target jvm|native]` — check mode never
//!   reads stdin (the embedded probe is the input).
//! * stdout is human-readable: a header line, one line per step and its
//!   result, and a final `check passed`/`check failed` line. On failure a
//!   `reason: <why>` line goes to stdout.
//! * Exit 0 = healthy; exit 1 = unhealthy. An unknown or valueless
//!   `--target` stays the usage error `run()` owns (stderr, exit 1) — it is
//!   parsed before the mode dispatch. Default target: `jvm`.
//!
//! The jvm check mirrors the frozen compile path: the existing
//! `lisma-backend-jvm` resolution (`ISMA_JAVAC` wins, then the walk-up
//! calcmodel classpath defaults — [`lisma_backend_jvm::Config::resolve`],
//! reused, never reimplemented), the embedded probe through the shared front
//! end, and the `cafebabe` class-file magic on the artifact.
//!
//! The native check compiles the probe through `lisma-backend-rust` (its
//! `ISMA_RUSTC`/`rustc` resolution is internal — reused as-is), requires the
//! artifact to be a platform shared library (ELF/Mach-O/PE magic, never
//! `cafebabe`), then dlopens it and requires the Model-ABI-v1 export
//! `isma_abi_version() == 1`. This is the probe the UI ran before the health
//! check moved into the compiler; the probe model below is copied verbatim
//! from the UI's `native_probe.rs`.

use std::path::{Path, PathBuf};

use crate::Target;

/// The embedded probe model: exponential decay — the smallest model that
/// exercises the full native path (front end, `lisma-backend-rust`, rustc,
/// the ABI exports). Copied verbatim from the UI's `native_probe.rs`.
const PROBE_SOURCE: &str = "const k = 0.5;\nx' = -k * x;\nx(t0) = 1;\n";

/// The Model ABI version the probe expects (the runner's contract —
/// `simulation-api`'s `abi::ABI_VERSION`).
const ABI_VERSION: u32 = 1;

/// Runs the self-check for the given target: prints the human-readable step
/// lines on stdout and returns the exit code (0 healthy, 1 unhealthy).
pub fn run(target: Target) -> i32 {
    let name = target_name(target);
    println!("lisma-compiler-cli: check --target {name}");
    match target {
        Target::Jvm => check_jvm(),
        Target::Native => check_native(),
    }
}

fn target_name(target: Target) -> &'static str {
    match target {
        Target::Jvm => "jvm",
        Target::Native => "native",
    }
}

/// The jvm check (3 steps): resolve javac with the existing
/// `lisma-backend-jvm` resolution, compile the embedded probe, verify the
/// class-file magic.
fn check_jvm() -> i32 {
    const TOTAL: usize = 3;
    // The existing resolution — `ISMA_JAVAC` wins, then the walk-up
    // calcmodel classpath defaults. An empty classpath is the same
    // no-toolchain state the test suites skip on: the check cannot compile
    // without it.
    let config = lisma_backend_jvm::Config::resolve();
    if config.calcmodel_classpath.is_empty() {
        return failed(
            1,
            TOTAL,
            "resolve javac",
            "jvm",
            "no calcmodel classpath resolved (build the calcmodel module or set ISMA_CALCMODEL_CLASSPATH)",
        );
    }
    ok(
        1,
        TOTAL,
        "resolve javac",
        &format!(
            "{}; {} calcmodel classpath entries",
            config.javac.display(),
            config.calcmodel_classpath.len()
        ),
    );

    let bytes = match generate_jvm(&config) {
        Ok(bytes) => bytes,
        Err(reason) => return failed(2, TOTAL, "compile probe model", "jvm", &reason),
    };
    ok(
        2,
        TOTAL,
        "compile probe model",
        &format!("{} bytes", bytes.len()),
    );

    if !bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) {
        return failed(
            3,
            TOTAL,
            "verify class artifact",
            "jvm",
            "the artifact does not start with the class-file magic (cafebabe)",
        );
    }
    ok(
        3,
        TOTAL,
        "verify class artifact",
        "class-file magic cafebabe",
    );

    println!("check passed: jvm backend healthy");
    0
}

/// The native check (4 steps): resolve rustc (the backend's internal
/// resolution), compile the embedded probe, verify the platform
/// shared-library magic, then verify the Model-ABI-v1 export by dlopen.
fn check_native() -> i32 {
    const TOTAL: usize = 4;
    // The backend's own resolution — `ISMA_RUSTC` wins, else `rustc` on
    // PATH (resolved by the subprocess launch). Reported as resolved; a
    // missing toolchain surfaces as the compile step's reason.
    let config = lisma_backend_rust::Config::resolve();
    ok(
        1,
        TOTAL,
        "resolve rustc",
        &config.rustc.display().to_string(),
    );

    let bytes = match generate_native(&config) {
        Ok(bytes) => bytes,
        Err(reason) => return failed(2, TOTAL, "compile probe model", "native", &reason),
    };
    ok(
        2,
        TOTAL,
        "compile probe model",
        &format!("{} bytes", bytes.len()),
    );

    if !is_shared_library_magic(&bytes) {
        return failed(
            3,
            TOTAL,
            "verify shared-library artifact",
            "native",
            "the artifact is not a platform shared library (ELF/Mach-O/PE) — a cafebabe artifact means the JVM path answered the native request (stale backend?)",
        );
    }
    ok(
        3,
        TOTAL,
        "verify shared-library artifact",
        "platform shared-library magic (not cafebabe)",
    );

    match verify_abi_export(&bytes) {
        Ok(version) => ok(
            4,
            TOTAL,
            "verify Model-ABI-v1 export",
            &format!("dlopen ok; isma_abi_version() == {version}"),
        ),
        Err(reason) => {
            return failed(4, TOTAL, "verify Model-ABI-v1 export", "native", &reason);
        }
    }

    println!("check passed: native backend healthy");
    0
}

/// The embedded probe through the shared front end (parse → translate →
/// FDM-if-PDE — mirroring the compile mode's pipeline) and the jvm backend.
/// `Err` carries the rendered reason lines.
fn generate_jvm(config: &lisma_backend_jvm::Config) -> Result<Vec<u8>, String> {
    let ast = lisma_parser::parse(PROBE_SOURCE)
        .map_err(|errors| render(errors.iter().map(lisma_parser::ParseError::render)))?;
    let mut hsm = lisma_translator::translate(ast)
        .map_err(|errors| render(errors.iter().map(lisma_translator::Diagnostic::render)))?;
    if hsm.is_pde() {
        hsm = lisma_fdm::convert(hsm)
            .map_err(|diagnostic| format!("FDM conversion failed: {}", diagnostic.message))?;
    }
    lisma_backend_jvm::generate(&hsm, config)
        .map_err(|diagnostics| render(diagnostics.into_iter().map(|diagnostic| diagnostic.message)))
}

/// The embedded probe through the shared front end and the native backend
/// (the `ISMA_RUSTC`/`rustc` resolution is internal to the config). `Err`
/// carries the rendered reason lines.
fn generate_native(config: &lisma_backend_rust::Config) -> Result<Vec<u8>, String> {
    let ast = lisma_parser::parse(PROBE_SOURCE)
        .map_err(|errors| render(errors.iter().map(lisma_parser::ParseError::render)))?;
    let mut hsm = lisma_translator::translate(ast)
        .map_err(|errors| render(errors.iter().map(lisma_translator::Diagnostic::render)))?;
    if hsm.is_pde() {
        hsm = lisma_fdm::convert(hsm)
            .map_err(|diagnostic| format!("FDM conversion failed: {}", diagnostic.message))?;
    }
    lisma_backend_rust::generate(&hsm, config)
        .map_err(|diagnostics| render(diagnostics.into_iter().map(|diagnostic| diagnostic.message)))
}

/// Writes the artifact to a scratch file, dlopens it and requires the
/// Model-ABI-v1 export `isma_abi_version() == 1` (the UI probe's check,
/// moved into the compiler). The scratch file is removed afterwards.
fn verify_abi_export(bytes: &[u8]) -> Result<u32, String> {
    let path = probe_artifact_path();
    std::fs::write(&path, bytes).map_err(|error| {
        format!(
            "cannot write the probe artifact ({}): {error}",
            path.display()
        )
    })?;
    let outcome = load_abi_version(&path);
    let _ = std::fs::remove_file(&path);
    outcome
}

/// A unique scratch path for the probe artifact (pid + clock nonce, the
/// platform's shared-object extension).
fn probe_artifact_path() -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_nanos())
        .unwrap_or_default();
    std::env::temp_dir().join(format!(
        "lisma-abi-probe-{}-{nonce}.{}",
        std::process::id(),
        std::env::consts::DLL_EXTENSION
    ))
}

/// Loads the artifact and reads the ABI export.
fn load_abi_version(path: &Path) -> Result<u32, String> {
    // SAFETY: the artifact was just compiled from the embedded probe source
    // by the configured toolchain; loading it is the point of the check.
    let library = unsafe {
        libloading::Library::new(path)
            .map_err(|error| format!("the compiled artifact is not a loadable library: {error}"))?
    };
    let version = unsafe {
        let symbol: libloading::Symbol<unsafe extern "C" fn() -> u32> = library
            .get(b"isma_abi_version\0")
            .map_err(|_| "the artifact does not export isma_abi_version".to_string())?;
        symbol()
    };
    if version != ABI_VERSION {
        return Err(format!(
            "the artifact reports ABI version {version} (expected {ABI_VERSION})"
        ));
    }
    Ok(version)
}

/// The platform shared-object magics: ELF, PE/COFF (`MZ`), and the thin
/// Mach-O magics (both endiannesses of the 32/64-bit magics). `cafebabe` is
/// deliberately NOT among them: it is the JVM class-file magic (and the
/// fat-Mach-O magic that collides with it), so a `cafebabe` artifact means
/// the JVM path answered the native request.
fn is_shared_library_magic(bytes: &[u8]) -> bool {
    const ELF: &[u8] = &[0x7F, b'E', b'L', b'F'];
    bytes.starts_with(ELF)
        || bytes.starts_with(b"MZ")
        || bytes.starts_with(&0xFEED_FACEu32.to_le_bytes())
        || bytes.starts_with(&0xFEED_FACEu32.to_be_bytes())
        || bytes.starts_with(&0xFEED_FACFu32.to_le_bytes())
        || bytes.starts_with(&0xFEED_FACFu32.to_be_bytes())
}

/// Joins the reason lines into one (the check prints one line per reason).
fn render(reasons: impl Iterator<Item = String>) -> String {
    reasons.collect::<Vec<_>>().join("; ")
}

/// Prints one step's ok line: `[i/N] <step>: ok (<detail>)`.
fn ok(index: usize, total: usize, step: &str, detail: &str) {
    println!("[{index}/{total}] {step}: ok ({detail})");
}

/// Prints the failure triple — the FAILED step line, the `reason:` line and
/// the final unhealthy line — and returns exit code 1.
fn failed(index: usize, total: usize, step: &str, target: &str, reason: &str) -> i32 {
    println!("[{index}/{total}] {step}: FAILED");
    println!("reason: {reason}");
    println!("check failed: {target} backend unhealthy");
    1
}
