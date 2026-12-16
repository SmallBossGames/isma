#!/bin/bash
# Builds the application bundle for Linux and macOS; see build-bundle.ps1 for Windows.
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

# isma-ui and grin are Rust applications (git submodules under rust/), built with cargo
(cd rust/isma-ui && cargo build --release)
(cd rust/grin && cargo build --release)

# Language server and standalone CLIs are JVM apps built in the main repo
./gradlew :lisma-compiler:lisma-lsp:installDist
./gradlew :lisma-compiler:cli:installDist
./gradlew :isma-solver:cli:installDist

mkdir -p "$BUNDLE_DIR/isma-ui-app/bin" "$BUNDLE_DIR/grin-app/bin"
cp "$PROJECT_ROOT/rust/isma-ui/target/release/isma-ui" "$BUNDLE_DIR/isma-ui-app/bin/isma-ui"
cp "$PROJECT_ROOT/rust/grin/target/release/grin" "$BUNDLE_DIR/grin-app/bin/grin"
cp -r "$PROJECT_ROOT/lisma-compiler/lisma-lsp/build/install/isma-lsp" "$BUNDLE_DIR/isma-lsp-app"
cp -r "$PROJECT_ROOT/lisma-compiler/cli/build/install/lisma-compiler-cli" "$BUNDLE_DIR/lisma-compiler-cli-app"
cp -r "$PROJECT_ROOT/isma-solver/cli/build/install/simulation-runner-cli" "$BUNDLE_DIR/simulation-runner-cli-app"

cat > "$BUNDLE_DIR/run-ui.sh" << 'SCRIPT'
#!/bin/bash
set -e
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"
exec env \
  "ISMA_COMPILER=$SCRIPT_DIR/lisma-compiler-cli-app/bin/lisma-compiler-cli" \
  "ISMA_RUNNER=$SCRIPT_DIR/simulation-runner-cli-app/bin/simulation-runner-cli" \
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
