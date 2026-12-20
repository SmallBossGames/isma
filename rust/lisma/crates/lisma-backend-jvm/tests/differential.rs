//! End-to-end loadability harness.
//!
//! Every corpus model is compiled through the full Rust chain
//! (parse → translate → FDM-if-PDE → backend → `javac`) and the emitted
//! `.class` is loaded through the **unchanged** `LismaModelRuntime` and
//! instantiated. This proves the artifact contract: the class is loadable by
//! the runtime the simulation runner uses, and links against calcmodel/JDK
//! only (a stray reference to a deleted module would fail class definition or
//! instantiation).
//!
//! This test used to also compare result streams byte-for-byte against the
//! Kotlin-compiled artifact. That parity check is retired: byte-parity with
//! the old toolchain was dropped by decision (equation/column order follows
//! the IR's declaration order), and the bundle compiler CLI is the Rust
//! compiler itself, so no Kotlin reference exists anymore. The contract is
//! unchanged either way — streams are self-describing and artifacts from
//! either toolchain stay loadable. Whole-corpus behavioural verification is
//! the `e2e-tests` gradle suite (cross-method agreement).
//!
//! The test skips cleanly when the pre-built bundle is absent, keeping the
//! crate headlessly testable. Set `ISMA_RUNNER_CLI` to override the runner
//! locator (its `../lib` jars provide the runtime/calcmodel classpath; the
//! `e2e-tests` convention).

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
    /// Classpath of the runner's lib jars (runtime + calcmodel + kotlin-stdlib),
    /// used to compile and run the load driver.
    runner_lib_cp: String,
    /// The `build/bundle` root (for `test_config`'s calcmodel jar lookup).
    bundle_root: PathBuf,
}

fn resolve_bundle() -> Option<Bundle> {
    // The env-var override wins (the e2e-tests locator convention); the
    // runner's lib jars provide the classpath.
    let lib_dir = match std::env::var("ISMA_RUNNER_CLI").ok().map(PathBuf::from) {
        Some(runner) => runner
            .parent()
            .map(|p| p.join("../lib"))
            .unwrap_or_else(|| PathBuf::from(".")),
        None => {
            let bundle = common::bundle_dir()?;
            let lib = bundle.join("simulation-runner-cli-app/lib");
            if !lib.exists() {
                return None;
            }
            lib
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
        runner_lib_cp: cp_parts.join(":"),
        bundle_root,
    })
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
