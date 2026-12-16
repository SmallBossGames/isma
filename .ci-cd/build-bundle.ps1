# Builds the application bundle for Windows; see build-bundle.sh for Linux/macOS.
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

# isma-ui and grin are Rust applications (git submodules under rust\), built with cargo
Invoke-CargoRelease 'rust\isma-ui'
Invoke-CargoRelease 'rust\grin'

# Language server and standalone CLIs are JVM apps built in the main repo
Invoke-GradleInstallDist '.' ':lisma-compiler:lisma-lsp:installDist'
Invoke-GradleInstallDist '.' ':lisma-compiler:cli:installDist'
Invoke-GradleInstallDist '.' ':isma-solver:cli:installDist'

New-Item -ItemType Directory -Path (Join-Path $BundleDir 'isma-ui-app\bin') | Out-Null
New-Item -ItemType Directory -Path (Join-Path $BundleDir 'grin-app\bin') | Out-Null
Copy-Item 'rust\isma-ui\target\release\isma-ui.exe' (Join-Path $BundleDir 'isma-ui-app\bin\isma-ui.exe')
Copy-Item 'rust\grin\target\release\grin.exe' (Join-Path $BundleDir 'grin-app\bin\grin.exe')
Copy-Item -Recurse 'lisma-compiler\lisma-lsp\build\install\isma-lsp' (Join-Path $BundleDir 'isma-lsp-app')
Copy-Item -Recurse 'lisma-compiler\cli\build\install\lisma-compiler-cli' (Join-Path $BundleDir 'lisma-compiler-cli-app')
Copy-Item -Recurse 'isma-solver\cli\build\install\simulation-runner-cli' (Join-Path $BundleDir 'simulation-runner-cli-app')

$runUiBat = @'
@echo off
setlocal
set "SCRIPT_DIR=%~dp0"
set "ISMA_COMPILER=%SCRIPT_DIR%lisma-compiler-cli-app\bin\lisma-compiler-cli.bat"
set "ISMA_RUNNER=%SCRIPT_DIR%simulation-runner-cli-app\bin\simulation-runner-cli.bat"
set "ISMA_GRIN=%SCRIPT_DIR%grin-app\bin\grin.exe"
set "ISMA_LSP=%SCRIPT_DIR%isma-lsp-app\bin\isma-lsp.bat"
"%SCRIPT_DIR%isma-ui-app\bin\isma-ui.exe"
'@

# Batch files need CRLF line endings
$runUiBat = ($runUiBat -replace "`r`n", "`n") -replace "`n", "`r`n"
[System.IO.File]::WriteAllText((Join-Path $BundleDir 'run-ui.bat'), $runUiBat)

Write-Host "Bundles created in $BundleDir"
Get-ChildItem $BundleDir
