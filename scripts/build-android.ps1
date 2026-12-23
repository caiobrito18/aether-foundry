<#
.SYNOPSIS
  Build Aether-Foundry for Android (arm64) as an APK, optionally install and run it.

.EXAMPLE
  scripts\build-android.ps1                 # debug APK
  scripts\build-android.ps1 -Release        # optimized APK
  scripts\build-android.ps1 -Install -Run   # build, adb install, launch on the connected device

.NOTES
  Needs: Android SDK + NDK (Android Studio > SDK Manager > "NDK (Side by side)"),
  a JDK on PATH (for the debug keystore), rustup. cargo-apk is installed if missing.
  Release signing: set AETHER_KEYSTORE (path to .jks/.keystore) and
  AETHER_KEYSTORE_PASSWORD; otherwise cargo-apk signs with the debug keystore.
  Output: target\<debug|release>\apk\AetherFoundry.apk
#>
param(
    [switch]$Release,
    [switch]$Install,
    [switch]$Run
)
# 'Continue': rustup/cargo write progress to stderr, which Windows PowerShell
# would otherwise turn into terminating errors. Failures are caught through
# $LASTEXITCODE checks after each native command instead.
$ErrorActionPreference = 'Continue'
Set-Location (Split-Path $PSScriptRoot -Parent)

# --- SDK / NDK ---------------------------------------------------------------
$sdk = @($env:ANDROID_HOME, $env:ANDROID_SDK_ROOT, (Join-Path $env:LOCALAPPDATA 'Android\Sdk')) |
    Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $sdk) { throw 'Android SDK not found. Install Android Studio, or set ANDROID_HOME.' }
$ndk = $env:ANDROID_NDK_ROOT
if (-not ($ndk -and (Test-Path $ndk))) {
    $ndkDir = Join-Path $sdk 'ndk'
    if (-not (Test-Path $ndkDir)) { throw "No NDK under $ndkDir. Install 'NDK (Side by side)' in the SDK Manager." }
    $ndk = (Get-ChildItem $ndkDir -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName
}
$env:ANDROID_HOME = $sdk
$env:ANDROID_SDK_ROOT = $sdk
$env:ANDROID_NDK_ROOT = $ndk
Write-Host "SDK: $sdk"
Write-Host "NDK: $ndk"

# --- JDK (keytool signs the APK) -----------------------------------------------
if (-not (Get-Command keytool -ErrorAction SilentlyContinue)) {
    $jdkBins = @()
    if ($env:JAVA_HOME) { $jdkBins += (Join-Path $env:JAVA_HOME 'bin') }
    $jdkBins += Get-ChildItem 'C:\Program Files\Java', 'C:\Program Files\Eclipse Adoptium', 'C:\Program Files\Microsoft' -Directory -Filter 'jdk*' -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending | ForEach-Object { Join-Path $_.FullName 'bin' }
    $jdkBins += 'C:\Program Files\Android\Android Studio\jbr\bin'
    $bin = $jdkBins | Where-Object { Test-Path (Join-Path $_ 'keytool.exe') } | Select-Object -First 1
    if (-not $bin) { throw 'keytool not found: install a JDK (17+) or set JAVA_HOME.' }
    $env:PATH = "$bin;$env:PATH"
    Write-Host "JDK: $bin"
}

# --- Toolchain ---------------------------------------------------------------
rustup target add aarch64-linux-android
if ($LASTEXITCODE -ne 0) { throw 'rustup target add failed' }
if (-not (Get-Command cargo-apk -ErrorAction SilentlyContinue)) {
    Write-Host 'Installing cargo-apk...'
    cargo install cargo-apk
    if ($LASTEXITCODE -ne 0) { throw 'cargo install cargo-apk failed' }
}

# --- Signing -----------------------------------------------------------------
if ($Release -and $env:AETHER_KEYSTORE) {
    $env:CARGO_APK_RELEASE_KEYSTORE = $env:AETHER_KEYSTORE
    $env:CARGO_APK_RELEASE_KEYSTORE_PASSWORD = $env:AETHER_KEYSTORE_PASSWORD
} elseif ($Release) {
    # cargo-apk insists on a release keystore: fall back to the standard
    # Android debug keystore (created on first use, password "android").
    Write-Warning 'No AETHER_KEYSTORE set: the release APK is signed with the debug keystore (fine for sideloading, not for the Play Store).'
    $debugKs = Join-Path $env:USERPROFILE '.android\debug.keystore'
    if (-not (Test-Path $debugKs)) {
        New-Item -ItemType Directory -Force (Split-Path $debugKs) | Out-Null
        keytool -genkeypair -keystore $debugKs -storepass android -keypass android -alias androiddebugkey `
            -dname 'CN=Android Debug,O=Android,C=US' -keyalg RSA -keysize 2048 -validity 10000 | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'keytool failed to create the debug keystore' }
    }
    $env:CARGO_APK_RELEASE_KEYSTORE = $debugKs
    $env:CARGO_APK_RELEASE_KEYSTORE_PASSWORD = 'android'
}

# --- Build -------------------------------------------------------------------
$buildProfile = if ($Release) { 'release' } else { 'debug' }
$cargoArgs = @('apk', 'build', '-p', 'aether-foundry-mobile', '--lib')
if ($Release) { $cargoArgs += '--release' }
Write-Host "Building ($buildProfile)..."
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw 'cargo apk build failed' }

$apk = Join-Path (Get-Location) "target\$buildProfile\apk\AetherFoundry.apk"
if (-not (Test-Path $apk)) { throw "APK not found at $apk" }
Write-Host "APK: $apk"

# --- Deploy ------------------------------------------------------------------
$adb = Join-Path $sdk 'platform-tools\adb.exe'
if ($Install -or $Run) {
    if (-not (Test-Path $adb)) { throw "adb not found at $adb (install SDK Platform-Tools)" }
    & $adb install -r $apk
    if ($LASTEXITCODE -ne 0) { throw 'adb install failed (is a device connected with USB debugging on?)' }
}
if ($Run) {
    & $adb shell am start -n 'com.aetherfoundry.game/android.app.NativeActivity'
    Write-Host "Logs: & '$adb' logcat -s RustStdoutStderr bevy"
}
