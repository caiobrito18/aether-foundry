<#
.SYNOPSIS
    Builds a distributable Windows x64 package of Aether-Foundry.

.DESCRIPTION
    1. Runs the test suite (skip with -SkipTests).
    2. Builds the optimized `dist` profile (fat LTO, stripped, static CRT, no console).
    3. Stages AetherFoundry.exe + README into dist\AetherFoundry-<version>-windows-x64\
    4. Zips it to dist\AetherFoundry-<version>-windows-x64.zip (skip with -NoZip).

    The result runs on any 64-bit Windows 10/11 machine with a Vulkan- or
    DX12-capable GPU. No installer or Visual C++ redistributable needed.

.EXAMPLE
    .\scripts\build-windows.ps1
.EXAMPLE
    .\scripts\build-windows.ps1 -SkipTests -NoZip
#>
[CmdletBinding()]
param(
    [switch]$SkipTests,
    [switch]$NoZip,
    [string]$OutDir = "dist"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# Native tools write progress to stderr; under "Stop" Windows PowerShell 5.1
# can treat that as an error, so relax it around native calls and rely on
# exit codes instead.
function Invoke-Native {
    param([string]$Exe, [string[]]$Arguments)
    Write-Host "> $Exe $($Arguments -join ' ')" -ForegroundColor DarkGray
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        & $Exe @Arguments
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prev
    }
    if ($code -ne 0) { throw "'$Exe $($Arguments -join ' ')' failed with exit code $code" }
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo not found. Install Rust from https://rustup.rs (MSVC toolchain)."
}

$versionLine = Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $versionLine) { throw "Could not read version from Cargo.toml" }
$version = $versionLine.Matches[0].Groups[1].Value
$name = "AetherFoundry-$version-windows-x64"
Write-Host "Building $name" -ForegroundColor Cyan

$sw = [Diagnostics.Stopwatch]::StartNew()

if (-not $SkipTests) {
    Write-Host "`n[1/3] Tests" -ForegroundColor Cyan
    Write-Host "> cargo test --workspace --locked" -ForegroundColor DarkGray
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $log = & cargo test --workspace --locked 2>&1 | ForEach-Object { "$_" } | Tee-Object -Variable captured
        $log | Write-Host
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prev
    }
    if ($code -ne 0) {
        if (($captured -join "`n") -match "os error 5") {
            # Endpoint-security tools (e.g. Bitdefender) sometimes block freshly
            # linked, unsigned test executables. That's not a test failure; run
            # what we can and say clearly what was skipped.
            Write-Warning "A test executable was blocked from running ('Access denied', os error 5), most likely by antivirus/endpoint security."
            Write-Warning "Running the core rule tests only. Game-crate tests were NOT run; whitelist target\ in your AV to run them."
            Invoke-Native cargo @("test", "-p", "aether_core", "--locked")
        } else {
            throw "Tests failed (exit code $code)"
        }
    }
} else {
    Write-Host "`n[1/3] Tests skipped" -ForegroundColor Yellow
}

Write-Host "`n[2/3] Optimized build (profile 'dist'; the first run takes a while)" -ForegroundColor Cyan
Invoke-Native cargo @("build", "--profile", "dist", "--locked", "--bin", "aether-foundry")

$exe = Join-Path $root "target\dist\aether-foundry.exe"
if (-not (Test-Path $exe)) {
    throw "Build succeeded but $exe is missing. If antivirus/endpoint security is installed, check its quarantine."
}
try {
    [System.IO.File]::OpenRead($exe).Close()
} catch {
    throw @"
Build succeeded, but $exe can't be read: access denied.
Antivirus/endpoint security (e.g. Bitdefender) is blocking the new, unsigned executable. This is a false positive.
Fix: exclude this project's target\ folder in your antivirus (on a managed PC, ask IT), or report the file
to the vendor as a false positive. The GitHub Actions workflow builds the same zip on a clean runner.
"@
}

Write-Host "`n[3/3] Packaging" -ForegroundColor Cyan
$outRoot = Join-Path $root $OutDir
$stage = Join-Path $outRoot $name
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null

Copy-Item $exe (Join-Path $stage "AetherFoundry.exe")
Copy-Item (Join-Path $root "README.md") $stage

$exeSize = (Get-Item (Join-Path $stage "AetherFoundry.exe")).Length / 1MB
Write-Host ("  staged  {0}  (exe {1:N1} MB)" -f $stage, $exeSize)

if (-not $NoZip) {
    $zip = Join-Path $outRoot "$name.zip"
    if (Test-Path $zip) { Remove-Item -Force $zip }
    Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
    $zipSize = (Get-Item $zip).Length / 1MB
    Write-Host ("  zipped  {0}  ({1:N1} MB)" -f $zip, $zipSize)
}

$sw.Stop()
Write-Host ("`nDone in {0:mm\:ss}. Run: {1}" -f $sw.Elapsed, (Join-Path $stage "AetherFoundry.exe")) -ForegroundColor Green
