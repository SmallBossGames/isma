# Builds the application bundle for Windows; see build-bundle.sh for Linux/macOS.
#
# The LISMA compiler CLI and the language server are Rust binaries from the
# `rust\lisma` cargo workspace; the simulation runner remains a JVM app built
# by Gradle. Bundles are per-OS: the Rust binaries are host-platform-specific
# and the runner needs a JVM, so build each bundle on its target OS.
#
# The Rust compiler invokes `javac` when compiling a model (ISMA_JAVAC wins,
# else the walk-up default from rust\lisma\crates\lisma-backend-jvm), so a
# JDK must be present wherever the bundle's compiler runs.
#
# Usage: powershell -ExecutionPolicy Bypass -File .ci-cd\build-bundle.ps1
#Requires -Version 5.1
$ErrorActionPreference = 'Stop'

$ProjectRoot = Split-Path -Parent $PSScriptRoot
$BundleDir = Join-Path $ProjectRoot 'build\bundle'

if (Test-Path $BundleDir) { Remove-Item -Recurse -Force $BundleDir }
New-Item -ItemType Directory -Path $BundleDir | Out-Null

Set-Location $ProjectRoot

function Invoke-GradleInstallDist {
    param([string]$Dir, [string]$Task)
    Push-Location $Dir
    try {
        & .\gradlew.bat $Task
        if ($LASTEXITCODE -ne 0) { throw "gradlew.bat $Task failed in '$Dir' (exit code $LASTEXITCODE)" }
    }
    finally {
        Pop-Location
    }
}

function Invoke-CargoRelease {
    param([string]$Dir)
    Push-Location $Dir
    try {
        & cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed in '$Dir' (exit code $LASTEXITCODE)" }
    }
    finally {
        Pop-Location
    }
}

# Ensure app submodules are checked out
if (-not (Test-Path 'rust\isma-ui\Cargo.toml') -or -not (Test-Path 'rust\grin\Cargo.toml')) {
    git submodule update --init --recursive
    if ($LASTEXITCODE -ne 0) { throw "git submodule update failed (exit code $LASTEXITCODE)" }
}

# Rust applications, built with cargo:
#   rust\isma-ui — desktop UI (submodule)
#   rust\grin    — GrIn analysis environment (submodule)
#   rust\lisma   — LISMA compiler CLI (lisma-compiler-cli) + language server (isma-lsp)
Invoke-CargoRelease 'rust\isma-ui'
Invoke-CargoRelease 'rust\grin'
Invoke-CargoRelease 'rust\lisma'

# The simulation runner is a JVM app built in the main repo
Invoke-GradleInstallDist '.' ':isma-solver:cli:installDist'

New-Item -ItemType Directory -Path (Join-Path $BundleDir 'isma-ui-app\bin') | Out-Null
New-Item -ItemType Directory -Path (Join-Path $BundleDir 'grin-app\bin') | Out-Null
New-Item -ItemType Directory -Path (Join-Path $BundleDir 'lisma-compiler-cli-app\bin') | Out-Null
New-Item -ItemType Directory -Path (Join-Path $BundleDir 'isma-lsp-app\bin') | Out-Null
Copy-Item 'rust\isma-ui\target\release\isma-ui.exe' (Join-Path $BundleDir 'isma-ui-app\bin\isma-ui.exe')
Copy-Item 'rust\grin\target\release\grin.exe' (Join-Path $BundleDir 'grin-app\bin\grin.exe')
Copy-Item 'rust\lisma\target\release\lisma-compiler-cli.exe' (Join-Path $BundleDir 'lisma-compiler-cli-app\bin\lisma-compiler-cli.exe')
Copy-Item 'rust\lisma\target\release\isma-lsp.exe' (Join-Path $BundleDir 'isma-lsp-app\bin\isma-lsp.exe')
Copy-Item -Recurse 'isma-solver\cli\build\install\simulation-runner-cli' (Join-Path $BundleDir 'simulation-runner-cli-app')

$runUiBat = @'
@echo off
setlocal
set "SCRIPT_DIR=%~dp0"
set "ISMA_COMPILER=%SCRIPT_DIR%lisma-compiler-cli-app\bin\lisma-compiler-cli.exe"
set "ISMA_RUNNER=%SCRIPT_DIR%simulation-runner-cli-app\bin\simulation-runner-cli.bat"
set "ISMA_GRIN=%SCRIPT_DIR%grin-app\bin\grin.exe"
set "ISMA_LSP=%SCRIPT_DIR%isma-lsp-app\bin\isma-lsp.exe"
"%SCRIPT_DIR%isma-ui-app\bin\isma-ui.exe"
'@

# Batch files need CRLF line endings
$runUiBat = ($runUiBat -replace "`r`n", "`n") -replace "`n", "`r`n"
[System.IO.File]::WriteAllText((Join-Path $BundleDir 'run-ui.bat'), $runUiBat)

Write-Host "Bundles created in $BundleDir"
Get-ChildItem $BundleDir