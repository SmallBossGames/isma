//! End-to-end differential harness.
//!
//! Two levels of verification, both driving the **unchanged** JVM toolchain:
//!
//! 1. **Loadability** — every corpus model is compiled through the full Rust
//!    chain (parse → translate → FDM-if-PDE → backend → `javac`) and the
//!    emitted `.class` is loaded through `LismaModelRuntime` and instantiated.
//!    This proves the artifact is loadable by the unchanged runtime and links
//!    against calcmodel/JDK only (a stray reference to a deleted module would
//!    fail class definition or instantiation).
//!
//! 2. **Stream parity** — for the models whose emitted shape the backend
//!    reproduces byte-for-byte, the Rust-emitted `.class` and the
//!    Kotlin-compiled `.class` (from the pre-built bundle compiler CLI) are run
//!    through the unchanged `simulation-runner-cli` with identical parameters;
//!    the raw result streams must be byte-identical.
//!
//! # Known divergence: ODE/AE iteration order (frozen-crate gap)
//!
//! Models outside the parity set diverge from the Kotlin-compiled artifact
//! *only* in the order of their differential/algebraic equations (Kotlin
//! `HashMap`/`HashSet` hash-order vs the frozen `lisma-hsm` IR's insertion-order
//! `indexmap`s). Because the runner derives the result-column layout from the
//! model's baked-in `DaeSystem`, a different equation order yields a different
//! column order in the stream — so byte-parity does not hold for those models
//! even though the equations and values are identical. This gap lives in the
//! translator/IR layer (frozen crates), not the backend. Those models are
//! covered by the loadability test, not the parity test. See the crate README.
//!
//! Both tests skip cleanly when the pre-built bundle is absent, keeping the
//! crate headlessly testable. Set `ISMA_COMPILER_CLI` / `ISMA_RUNNER_CLI` to
//! override the bundle locators (the `e2e-tests` convention).

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

/// Per-model simulation parameters (start, end, step) from
/// `e2e-tests/.../ModelManifest.kt`.
const MANIFEST: &[(&str, f64, f64, f64)] = &[
    ("Ex1", 0.0, 1.0, 0.01),
    ("Ex2", 0.0, 1.0, 0.01),
    ("Ex3", 0.0, 1.0, 0.001),
    ("Ex4", 0.0, 50.0, 0.00029),
    ("Ex5", 0.0, 20.0, 1e-5),
    ("Ex6", 0.0, 200.0, 0.017),
    ("Ex7", 0.0, 100.0, 1e-4),
    ("Ex8", 0.0, 500.0, 0.02),
    ("Ex9", 0.0, 20.0, 0.05),
    ("Ex10", 0.0, 20.0, 0.0005),
    ("Ex12", 0.0, 10.0, 0.01),
    ("Ex13", 0.0, 20.0, 0.0002),
    ("Ex14", 0.0, 1.0, 0.0068),
    ("Ex15", 0.0, 0.1, 0.001),
    ("Ex16", 0.0, 20.0, 0.01),
    ("Ex17", 0.0, 20.0, 0.01),
    ("Ex18", 0.0, 20.0, 1e-5),
    ("Ex19", 0.0, 20.0, 0.004),
    ("Ex20", 0.0, 20.0, 0.0001),
    ("Ex21", 0.0, 0.5, 1e-5),
    ("Ex22", 0.0, 1.0, 1e-5),
    ("Ex23", 0.0, 20.0, 0.01),
    ("Ex24", 0.0, 20.0, 0.01),
    ("Ex25", 0.0, 4.0, 0.0005),
    ("2Ex1", 0.0, 1.0, 1e-6),
    ("2Ex2", 0.0, 1.0, 1e-4),
    ("2Ex3", 0.0, 0.2, 1e-7),
    ("2Ex6", 0.0, 1.0, 1e-4),
    ("ball", 0.0, 4.0, 0.002),
    ("2masses", 0.0, 6.0, 0.002),
    ("sedlo", 0.0, 12.0, 0.001),
    ("stickSlip2", 0.0, 10.0, 0.001),
    ("2tanks", 0.0, 100.0, 0.01),
    ("2equations", 0.0, 200.0, 0.0003),
    ("redplot", 0.0, 10.0, 0.001),
    ("ozone", 0.0, 100.0, 0.05),
];

/// Models whose emitted shape the Rust backend reproduces byte-for-byte, so a
/// true stream-parity assertion holds. Others are covered by loadability only
/// (see the module doc).
const PARITY_MODELS: &[&str] = &["Ex1", "ball", "sedlo", "2equations"];

/// An integration method used identically for both artifacts in a parity run.
const METHOD: &str = "Runge-Kutta 2-3";

const LOAD_MODEL_DRIVER: &str = r#"
import ru.nstu.isma.lisma.runtime.LismaModelRuntime;
import ru.nstu.isma.lisma.runtime.CompiledLismaModel;

public class LoadModel {
    public static void main(String[] args) throws Exception {
        CompiledLismaModel model = LismaModelRuntime.INSTANCE.load(new java.io.File(args[0]));
        double[] y = model.initialState(Double.parseDouble(args[1]));
        System.out.println("LOADED");
        for (int i = 0; i < y.length; i++) {
            System.out.println("y[" + i + "]=" + y[i]);
        }
        System.out.println("HYBRIDSYSTEM=" + model.getHybridSystem().getClass().getName());
    }
}
"#;

struct Bundle {
    compiler_cli: PathBuf,
    runner_cli: PathBuf,
    /// Classpath of the runner's lib jars (runtime + calcmodel + kotlin-stdlib),
    /// used to compile and run the load driver.
    runner_lib_cp: String,
    /// The `build/bundle` root (for `test_config`'s calcmodel jar lookup).
    bundle_root: PathBuf,
}

fn resolve_bundle() -> Option<Bundle> {
    // Env-var overrides win (the e2e-tests locator convention).
    let compiler = std::env::var("ISMA_COMPILER_CLI").ok().map(PathBuf::from);
    let runner = std::env::var("ISMA_RUNNER_CLI").ok().map(PathBuf::from);
    let (compiler_cli, runner_cli, lib_dir) = match (compiler, runner) {
        (Some(c), Some(r)) => {
            let lib = r
                .parent()
                .map(|p| p.join("../lib"))
                .unwrap_or_else(|| PathBuf::from("."));
            (c, r, lib)
        }
        _ => {
            let bundle = common::bundle_dir()?;
            let c = bundle.join("lisma-compiler-cli-app/bin/lisma-compiler-cli");
            let r = bundle.join("simulation-runner-cli-app/bin/simulation-runner-cli");
            let lib = bundle.join("simulation-runner-cli-app/lib");
            if !c.exists() || !r.exists() {
                return None;
            }
            (c, r, lib)
        }
    };

    let mut cp_parts: Vec<String> = Vec::new();
    let mut jars: Vec<_> = std::fs::read_dir(&lib_dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jar"))
        .collect();
    jars.sort();
    for jar in jars {
        cp_parts.push(jar.to_string_lossy().into_owned());
    }
    if cp_parts.is_empty() {
        return None;
    }

    let bundle_root = common::bundle_dir().unwrap_or_else(|| PathBuf::from("."));
    Some(Bundle {
        compiler_cli,
        runner_cli,
        runner_lib_cp: cp_parts.join(":"),
        bundle_root,
    })
}

/// Compiles LISMA source into `out` via the bundle's Kotlin compiler CLI
/// (source on stdin, `--out <path>`, exit 0).
fn compile_kotlin(bundle: &Bundle, source: &str, out: &Path) -> Result<(), String> {
    let mut child = Command::new(&bundle.compiler_cli)
        .arg("--out")
        .arg(out)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn compiler CLI: {e}"))?;
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .map_err(|e| format!("write source: {e}"))?;
    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait compiler CLI: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "compiler CLI exit {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout)
        ));
    }
    Ok(())
}

/// Compiles the load driver against the runner's lib jars; returns its class
/// directory.
fn compile_driver(bundle: &Bundle, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let src = dir.join("LoadModel.java");
    std::fs::write(&src, LOAD_MODEL_DRIVER).map_err(|e| e.to_string())?;
    let status = Command::new("javac")
        .arg("-cp")
        .arg(&bundle.runner_lib_cp)
        .arg(&src)
        .status()
        .map_err(|e| format!("spawn javac for driver: {e}"))?;
    if !status.success() {
        return Err("driver compilation failed".into());
    }
    Ok(())
}

/// Loads `class_file` through the unchanged runtime via the driver; returns the
/// driver's stdout.
fn load_model(
    bundle: &Bundle,
    driver_dir: &Path,
    class_file: &Path,
    start: f64,
) -> Result<String, String> {
    let cp = format!(
        "{}:{}{}",
        bundle.runner_lib_cp,
        std::path::MAIN_SEPARATOR,
        driver_dir.display()
    );
    let output = Command::new("java")
        .arg("-cp")
        .arg(cp)
        .arg("LoadModel")
        .arg(class_file)
        .arg(start.to_string())
        .output()
        .map_err(|e| format!("spawn java driver: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() || !stdout.contains("LOADED") {
        return Err(format!(
            "driver failed (exit {:?}): {}{}",
            output.status.code(),
            stdout,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(stdout)
}

/// Runs the unchanged runner CLI on `class_file`; returns the raw result stream.
fn run_runner(
    bundle: &Bundle,
    class_file: &Path,
    start: f64,
    end: f64,
    step: f64,
) -> Result<Vec<u8>, String> {
    let output = Command::new(&bundle.runner_cli)
        .args([
            "--model",
            &class_file.to_string_lossy(),
            "--start",
            &start.to_string(),
            "--end",
            &end.to_string(),
            "--step",
            &step.to_string(),
            "--method",
            METHOD,
        ])
        .output()
        .map_err(|e| format!("spawn runner: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "runner exit {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(output.stdout)
}

fn corpus_models() -> Vec<(String, String, f64, f64, f64)> {
    let models = match common::models_dir() {
        Some(m) => m,
        None => return Vec::new(),
    };
    MANIFEST
        .iter()
        .filter_map(|(name, start, end, step)| {
            let path = models.join(format!("{name}.lisma"));
            std::fs::read_to_string(path)
                .ok()
                .map(|src| ((*name).to_string(), src, *start, *end, *step))
        })
        .collect()
}

/// Every corpus model's Rust-emitted `.class` loads through the unchanged
/// `LismaModelRuntime` and instantiates (links against calcmodel/JDK only).
#[test]
fn all_corpus_models_load_via_runtime() {
    let Some(bundle) = resolve_bundle() else {
        eprintln!("bundle not found; skipping loadability test");
        return;
    };
    let models = corpus_models();
    assert!(!models.is_empty(), "no corpus models found");

    let tmp = std::env::temp_dir().join("lisma-t07-load");
    std::fs::create_dir_all(&tmp).unwrap();
    let driver_dir = tmp.join("driver");
    compile_driver(&bundle, &driver_dir).expect("compile load driver");

    let mut loaded = 0;
    for (name, source, start, _end, _step) in &models {
        let class_path = tmp.join(format!("{name}.class"));
        let bytes = common::compile_to_class(source, &common::test_config(&bundle.bundle_root))
            .unwrap_or_else(|e| panic!("{name}: Rust chain failed: {e}"));
        std::fs::write(&class_path, &bytes).unwrap();
        let out = load_model(&bundle, &driver_dir, &class_path, *start)
            .unwrap_or_else(|e| panic!("{name}: load failed: {e}"));
        assert!(
            out.contains("LOADED"),
            "{name}: driver did not report LOADED"
        );
        loaded += 1;
    }
    eprintln!("loaded {loaded} corpus models via LismaModelRuntime");
}

/// The Rust-emitted and Kotlin-compiled `.class` produce byte-identical result
/// streams for the models whose emitted shape the backend reproduces exactly.
#[test]
fn differential_stream_parity_on_matching_models() {
    let Some(bundle) = resolve_bundle() else {
        eprintln!("bundle not found; skipping differential test");
        return;
    };
    let models = corpus_models();
    let tmp = std::env::temp_dir().join("lisma-t07-diff");
    std::fs::create_dir_all(&tmp).unwrap();
    let driver_dir = tmp.join("driver");
    compile_driver(&bundle, &driver_dir).expect("compile load driver");

    let mut compared = 0;
    for (name, source, start, end, step) in &models {
        if !PARITY_MODELS.contains(&name.as_str()) {
            continue;
        }
        let rust_class = tmp.join(format!("{name}.rust.class"));
        let kotlin_class = tmp.join(format!("{name}.kotlin.class"));

        // Rust chain -> .class.
        let bytes = common::compile_to_class(source, &common::test_config(&bundle.bundle_root))
            .unwrap_or_else(|e| panic!("{name}: Rust chain failed: {e}"));
        std::fs::write(&rust_class, &bytes).unwrap();

        // Kotlin bundle compiler CLI -> .class.
        compile_kotlin(&bundle, source, &kotlin_class)
            .unwrap_or_else(|e| panic!("{name}: Kotlin compile failed: {e}"));

        // Both load through the unchanged runtime.
        load_model(&bundle, &driver_dir, &rust_class, *start)
            .unwrap_or_else(|e| panic!("{name}: Rust class load failed: {e}"));
        load_model(&bundle, &driver_dir, &kotlin_class, *start)
            .unwrap_or_else(|e| panic!("{name}: Kotlin class load failed: {e}"));

        // Identical parameters -> byte-identical streams.
        let rust_stream = run_runner(&bundle, &rust_class, *start, *end, *step)
            .unwrap_or_else(|e| panic!("{name}: Rust run failed: {e}"));
        let kotlin_stream = run_runner(&bundle, &kotlin_class, *start, *end, *step)
            .unwrap_or_else(|e| panic!("{name}: Kotlin run failed: {e}"));

        assert_eq!(
            rust_stream, kotlin_stream,
            "{name}: result streams diverge from the Kotlin-compiled artifact"
        );
        compared += 1;
    }
    assert!(compared > 0, "no parity models found");
    eprintln!("stream parity verified on {compared} models");
}
