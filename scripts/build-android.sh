#!/usr/bin/env bash
# Build Aether-Foundry for Android (arm64) as an APK (macOS / Linux).
#
#   scripts/build-android.sh                 # debug APK
#   scripts/build-android.sh --release       # optimized APK
#   scripts/build-android.sh --install --run # build, adb install, launch
#
# Needs: Android SDK + NDK, a JDK, rustup. cargo-apk is installed if missing.
# Release signing: AETHER_KEYSTORE=/path/key.jks AETHER_KEYSTORE_PASSWORD=...
# Output: target/<debug|release>/apk/AetherFoundry.apk
set -euo pipefail
cd "$(dirname "$0")/.."

RELEASE=0; INSTALL=0; RUN=0
for arg in "$@"; do
    case "$arg" in
        --release) RELEASE=1 ;;
        --install) INSTALL=1 ;;
        --run) INSTALL=1; RUN=1 ;;
        *) echo "unknown option: $arg" >&2; exit 2 ;;
    esac
done

SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [[ -z "$SDK" ]]; then
    for d in "$HOME/Library/Android/sdk" "$HOME/Android/Sdk"; do [[ -d "$d" ]] && SDK="$d" && break; done
fi
[[ -d "$SDK" ]] || { echo "Android SDK not found; set ANDROID_HOME" >&2; exit 1; }
NDK="${ANDROID_NDK_ROOT:-}"
if [[ -z "$NDK" ]]; then
    NDK="$(ls -d "$SDK"/ndk/*/ 2>/dev/null | sort -V | tail -1)"
fi
[[ -d "$NDK" ]] || { echo "No NDK under $SDK/ndk (install 'NDK (Side by side)')" >&2; exit 1; }
export ANDROID_HOME="$SDK" ANDROID_SDK_ROOT="$SDK" ANDROID_NDK_ROOT="${NDK%/}"
echo "SDK: $ANDROID_HOME"; echo "NDK: $ANDROID_NDK_ROOT"

# keytool (from a JDK) signs the APK.
if ! command -v keytool >/dev/null; then
    for j in "${JAVA_HOME:-}" "$(/usr/libexec/java_home 2>/dev/null || true)" \
             "/Applications/Android Studio.app/Contents/jbr/Contents/Home" "$HOME/android-studio/jbr"; do
        [[ -n "$j" && -x "$j/bin/keytool" ]] && export PATH="$j/bin:$PATH" && break
    done
    command -v keytool >/dev/null || { echo "keytool not found: install a JDK 17+ or set JAVA_HOME" >&2; exit 1; }
fi

rustup target add aarch64-linux-android
command -v cargo-apk >/dev/null || cargo install cargo-apk

if [[ $RELEASE == 1 && -n "${AETHER_KEYSTORE:-}" ]]; then
    export CARGO_APK_RELEASE_KEYSTORE="$AETHER_KEYSTORE"
    export CARGO_APK_RELEASE_KEYSTORE_PASSWORD="${AETHER_KEYSTORE_PASSWORD:-}"
elif [[ $RELEASE == 1 ]]; then
    # cargo-apk insists on a release keystore: use the standard debug keystore.
    echo "warning: no AETHER_KEYSTORE - release APK uses the debug keystore" >&2
    KS="$HOME/.android/debug.keystore"
    if [[ ! -f "$KS" ]]; then
        mkdir -p "$(dirname "$KS")"
        keytool -genkeypair -keystore "$KS" -storepass android -keypass android -alias androiddebugkey             -dname "CN=Android Debug,O=Android,C=US" -keyalg RSA -keysize 2048 -validity 10000 >/dev/null
    fi
    export CARGO_APK_RELEASE_KEYSTORE="$KS" CARGO_APK_RELEASE_KEYSTORE_PASSWORD=android
fi

PROFILE=debug; FLAGS=()
[[ $RELEASE == 1 ]] && PROFILE=release && FLAGS=(--release)
cargo apk build -p aether-foundry-mobile --lib "${FLAGS[@]}"

APK="target/$PROFILE/apk/AetherFoundry.apk"
[[ -f "$APK" ]] || { echo "APK not found at $APK" >&2; exit 1; }
echo "APK: $APK"

ADB="$SDK/platform-tools/adb"
if [[ $INSTALL == 1 ]]; then "$ADB" install -r "$APK"; fi
if [[ $RUN == 1 ]]; then
    "$ADB" shell am start -n com.aetherfoundry.game/android.app.NativeActivity
    echo "Logs: $ADB logcat -s RustStdoutStderr bevy"
fi
