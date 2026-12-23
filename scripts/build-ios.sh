#!/usr/bin/env bash
# Build Aether-Foundry for iOS (macOS only).
#
#   scripts/build-ios.sh            # device (arm64), release
#   scripts/build-ios.sh --sim      # Apple-silicon simulator, no signing
#   scripts/build-ios.sh --debug    # debug Rust build
#
# Needs: Xcode (+ command line tools), rustup, XcodeGen (`brew install xcodegen`).
# Device builds need a signing team: DEVELOPMENT_TEAM=ABCDE12345 scripts/build-ios.sh
# Install on a simulator afterwards with:
#   xcrun simctl install booted mobile/ios/build/Build/Products/*-iphonesimulator/AetherFoundry.app
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$(pwd)"

if [[ "$(uname)" != "Darwin" ]]; then
    echo "iOS builds need macOS with Xcode." >&2
    exit 1
fi
command -v xcodegen >/dev/null || { echo "Install XcodeGen: brew install xcodegen" >&2; exit 1; }

TARGET=aarch64-apple-ios
SDK=iphoneos
PROFILE=release
CARGO_FLAGS=(--release)
for arg in "$@"; do
    case "$arg" in
        --sim) TARGET=aarch64-apple-ios-sim; SDK=iphonesimulator ;;
        --debug) PROFILE=debug; CARGO_FLAGS=() ;;
        *) echo "unknown option: $arg" >&2; exit 2 ;;
    esac
done

rustup target add "$TARGET"

echo "==> Rust static library ($TARGET, $PROFILE)"
cargo build -p aether-foundry-mobile --lib --target "$TARGET" "${CARGO_FLAGS[@]}"

export RUST_LIB_DIR="$ROOT/target/$TARGET/$PROFILE"
export DEVELOPMENT_TEAM="${DEVELOPMENT_TEAM:-}"

echo "==> Xcode project"
cd mobile/ios
xcodegen generate

echo "==> xcodebuild ($SDK)"
SIGN=()
if [[ "$SDK" == "iphonesimulator" || -z "$DEVELOPMENT_TEAM" ]]; then
    SIGN=(CODE_SIGNING_ALLOWED=NO)
    [[ "$SDK" == "iphoneos" ]] && echo "note: no DEVELOPMENT_TEAM set - building unsigned (won't install on a device)"
fi
xcodebuild \
    -project AetherFoundry.xcodeproj \
    -scheme AetherFoundry \
    -configuration Release \
    -sdk "$SDK" \
    -derivedDataPath build \
    "${SIGN[@]}" \
    build

echo "==> Done: $(ls -d build/Build/Products/*-"$SDK"/AetherFoundry.app)"
