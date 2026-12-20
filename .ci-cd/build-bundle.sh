#!/bin/bash
# Builds the application bundle for Linux and macOS; see build-bundle.ps1 for Windows.
#
# The LISMA compiler CLI, the language server, and the native simulation
# runner are Rust binaries (cargo workspaces `rust/lisma` and
# `rust/isma-runner`); the JVM simulation runner remains a JVM app built by
# Gradle — both runners ship. Bundles are per-OS: the Rust binaries are
# host-platform-specific, the JVM runner needs a JVM, and native model
# artifacts are host-platform too, so build each bundle on its target OS.
#
# The Rust compiler invokes `javac` when compiling a model (ISMA_JAVAC wins,
# else the walk-up default from rust/lisma/crates/lisma-backend-jvm), so a
# JDK must be present wherever the bundle's compiler runs. `--target native`
# compiles invoke `rustc` (ISMA_RUSTC wins, else `rustc` on PATH) — a Rust
# toolchain must be present for native compiles, the same class of
# requirement as the JDK for JVM compiles.
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
BUNDLE_DIR="$PROJECT_ROOT/build/bundle"

rm -rf "$BUNDLE_DIR"
mkdir -p "$BUNDLE_DIR"

cd "$PROJECT_ROOT"

# Ensure app submodules are checked out
if [ ! -f rust/isma-ui/Cargo.toml ] || [ ! -f rust/grin/Cargo.toml ]; then
    git submodule update --init --recursive
fi

# Rust applications, built with cargo:
#   rust/isma-ui      — desktop UI (submodule)
#   rust/grin         — GrIn analysis environment (submodule)
#   rust/lisma        — LISMA compiler CLI (lisma-compiler-cli) + language server (isma-lsp)
#   rust/isma-runner  — native simulation runner (simulation-runner-native)
(cd rust/isma-ui && cargo build --release)
(cd rust/grin && cargo build --release)
(cd rust/lisma && cargo build --release)
(cd rust/isma-runner && cargo build --release)

# The simulation runner is a JVM app built in the main repo
./gradlew :isma-solver:cli:installDist

mkdir -p "$BUNDLE_DIR/isma-ui-app/bin" "$BUNDLE_DIR/grin-app/bin" \
         "$BUNDLE_DIR/lisma-compiler-cli-app/bin" "$BUNDLE_DIR/isma-lsp-app/bin" \
         "$BUNDLE_DIR/simulation-runner-native-app/bin"
cp "$PROJECT_ROOT/rust/isma-ui/target/release/isma-ui" "$BUNDLE_DIR/isma-ui-app/bin/isma-ui"
cp "$PROJECT_ROOT/rust/grin/target/release/grin" "$BUNDLE_DIR/grin-app/bin/grin"
cp "$PROJECT_ROOT/rust/lisma/target/release/lisma-compiler-cli" "$BUNDLE_DIR/lisma-compiler-cli-app/bin/lisma-compiler-cli"
cp "$PROJECT_ROOT/rust/lisma/target/release/isma-lsp" "$BUNDLE_DIR/isma-lsp-app/bin/isma-lsp"
cp -r "$PROJECT_ROOT/isma-solver/cli/build/install/simulation-runner-cli" "$BUNDLE_DIR/simulation-runner-cli-app"
cp "$PROJECT_ROOT/rust/isma-runner/target/release/simulation-runner-native" "$BUNDLE_DIR/simulation-runner-native-app/bin/simulation-runner-native"

cat > "$BUNDLE_DIR/run-ui.sh" << 'SCRIPT'
#!/bin/bash
set -e
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"
exec env \
  "ISMA_COMPILER=$SCRIPT_DIR/lisma-compiler-cli-app/bin/lisma-compiler-cli" \
  "ISMA_RUNNER=$SCRIPT_DIR/simulation-runner-cli-app/bin/simulation-runner-cli" \
  "ISMA_RUNNER_NATIVE=$SCRIPT_DIR/simulation-runner-native-app/bin/simulation-runner-native" \
  "ISMA_RUNNER_NATIVE_CLI=$SCRIPT_DIR/simulation-runner-native-app/bin/simulation-runner-native" \
  "ISMA_GRIN=$SCRIPT_DIR/grin-app/bin/grin" \
  "ISMA_LSP=$SCRIPT_DIR/isma-lsp-app/bin/isma-lsp" \
  "$SCRIPT_DIR/isma-ui-app/bin/isma-ui"
SCRIPT
chmod +x "$BUNDLE_DIR/run-ui.sh"

if [ "$(uname -s)" = "Darwin" ]; then
    # Double-clickable launcher for macOS Finder
    cp "$BUNDLE_DIR/run-ui.sh" "$BUNDLE_DIR/run-ui.command"
    chmod +x "$BUNDLE_DIR/run-ui.command"
fi

echo "Bundles created in $BUNDLE_DIR"
ls -la "$BUNDLE_DIR"