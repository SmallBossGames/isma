//! Backend configuration: the `javac` executable and the calcmodel
//! classpath, resolved through the repo's `ISMA_`-prefixed env-var pattern.
//!
//! Resolution order (the repo tool-resolution convention — env vars win):
//!
//! 1. **`ISMA_JAVAC`** — the javac executable; default `javac` (resolved via
//!    `PATH` by the subprocess launch).
//! 2. **`ISMA_CALCMODEL_CLASSPATH`** — path-separator-separated classpath
//!    entries the generated class compiles against. When unset, the default
//!    resolver walks up from the current directory looking for, in order:
//!    - `lisma-compiler/hsm-jvm-calcmodel/build/classes/java/main`
//!      (the Gradle module's compiled classes), then
//!    - `build/bundle/lisma-compiler-cli-app/lib/` (the bundle's
//!      `hsm-jvm-calcmodel-*.jar`).
//!
//! When nothing resolves, the classpath stays empty and [`crate::generate`]
//! fails with an actionable diagnostic — the backend library itself never
//! shells out to Gradle and stays headlessly testable (`generate_source`
//! needs no configuration at all).
//!
//! # Notes for the Task 08 CLI / bundle wiring
//!
//! - The CLI should call [`Config::resolve`] (or set `ISMA_JAVAC` /
//!   `ISMA_CALCMODEL_CLASSPATH` before launch); the bundle launcher wires
//!   per-tool env vars the same way it wires `ISMA_COMPILER`/`ISMA_RUNNER`.
//! - Only the calcmodel classes are needed on the classpath — the emitted
//!   class links against calcmodel and the JDK alone (that closure is what
//!   the successful javac run proves).

use std::env;
use std::path::{Path, PathBuf};

/// Environment variable overriding the javac executable.
pub const JAVAC_ENV: &str = "ISMA_JAVAC";
/// Environment variable overriding the calcmodel classpath.
pub const CALCMODEL_CLASSPATH_ENV: &str = "ISMA_CALCMODEL_CLASSPATH";

/// Repo-relative default locations, walked up from the current directory
/// (the `e2e-tests` locator convention).
const GRADLE_CALCMODEL_CLASSES: &str = "lisma-compiler/hsm-jvm-calcmodel/build/classes/java/main";
const BUNDLE_LIB_DIR: &str = "build/bundle/lisma-compiler-cli-app/lib";
const BUNDLE_CALCMODEL_JAR_PREFIX: &str = "hsm-jvm-calcmodel-";

/// The backend's compile configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The javac executable (a path or a `PATH`-resolved name).
    pub javac: PathBuf,
    /// Classpath entries for the calcmodel types the emitted class compiles
    /// against.
    pub calcmodel_classpath: Vec<PathBuf>,
}

impl Config {
    /// An explicit configuration (tests, embedders that resolve paths
    /// themselves).
    pub fn new(javac: impl Into<PathBuf>, calcmodel_classpath: Vec<PathBuf>) -> Self {
        Self {
            javac: javac.into(),
            calcmodel_classpath,
        }
    }

    /// Resolves the configuration: `ISMA_`-prefixed env vars win, then the
    /// repo-default walk-up, then the empty fallback (see the module doc).
    pub fn resolve() -> Self {
        let javac = env::var_os(JAVAC_ENV)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("javac"));
        let calcmodel_classpath = match env::var_os(CALCMODEL_CLASSPATH_ENV) {
            Some(value) => env::split_paths(&value).collect(),
            None => default_calcmodel_classpath().unwrap_or_default(),
        };
        Self {
            javac,
            calcmodel_classpath,
        }
    }
}

/// The repo-default calcmodel classpath: the Gradle module's classes or the
/// bundle's jar, found by walking up from the current directory.
fn default_calcmodel_classpath() -> Option<Vec<PathBuf>> {
    let mut dir = env::current_dir().ok()?;
    loop {
        let gradle_classes = dir.join(GRADLE_CALCMODEL_CLASSES);
        if gradle_classes.is_dir() {
            return Some(vec![gradle_classes]);
        }
        let bundle_lib = dir.join(BUNDLE_LIB_DIR);
        // `calcmodel_jars_in` returns `None` when the directory is missing or
        // holds no calcmodel jars, so the existence check is redundant.
        if let Some(jars) = calcmodel_jars_in(&bundle_lib) {
            return Some(jars);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// The `hsm-jvm-calcmodel-*.jar` entries of a bundle lib directory.
fn calcmodel_jars_in(dir: &Path) -> Option<Vec<PathBuf>> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut jars: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with(BUNDLE_CALCMODEL_JAR_PREFIX) && name.ends_with(".jar")
                })
        })
        .collect();
    if jars.is_empty() {
        return None;
    }
    jars.sort();
    Some(jars)
}
