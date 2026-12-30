#!/bin/bash
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

[[ "$(uname -s)" == Darwin ]] || { echo 'Forge release builds require macOS.' >&2; exit 1; }
[[ "$(uname -m)" == arm64 ]] || { echo 'Forge release builds require Apple Silicon (arm64).' >&2; exit 1; }

# shellcheck disable=SC1091
source "$ROOT/release.env"
# shellcheck disable=SC1091
source "$ROOT/scripts/release-signing.sh"
forge_has_certificate || {
  printf 'A release needs the "Forge Release Signing" certificate and its private key in your keychain (SHA-1 %s).\nRestore it from its backup, then run this again.\n' \
    "$RELEASE_CERTIFICATE_SHA1" >&2
  exit 1
}
forge_sign_with "$RELEASE_CERTIFICATE_SHA1"
# The only place that makes a release; every other build is a developer build.
export FORGE_BUILD_KIND=release
export MACOSX_DEPLOYMENT_TARGET="$MINIMUM_MACOS_VERSION"
export PATH="$HOME/.cargo/bin:$PATH"

LOG_DIR="$ROOT/target/release-evidence"
mkdir -p "$LOG_DIR"
BUILD_LOG="$LOG_DIR/build.log"
SETUP_LOG="$LOG_DIR/setup.log"
VERIFY_LOG="$LOG_DIR/verify.log"
: > "$BUILD_LOG"
: > "$SETUP_LOG"
: > "$VERIFY_LOG"

CONFIG="$ROOT/target/release-tauri-config.json"
printf '{"productName":"Forge","identifier":"dev.danieljosef.forge","bundle":{"macOS":{"bundleVersion":"%s","minimumSystemVersion":"%s"}}}\n' \
  "$BUILD_ID" "$MINIMUM_MACOS_VERSION" > "$CONFIG"

{
  cargo build --locked --release --target "$RELEASE_TARGET" -p forge-cli
  forge_sign_cli
  npm exec tauri -- build --target "$RELEASE_TARGET" --bundles app,dmg --config "$CONFIG"
} 2>&1 | tee "$BUILD_LOG"

npm run test:setup 2>&1 | tee "$SETUP_LOG"

APP="$ROOT/target/$RELEASE_TARGET/release/bundle/macos/Forge.app"
VERSION=$(awk -F'"' '/^version = / { print $2; exit }' "$ROOT/Cargo.toml")
DMG="$ROOT/target/$RELEASE_TARGET/release/bundle/dmg/Forge_${VERSION}_aarch64.dmg"
"$ROOT/scripts/verify-release.sh" "$APP" "$DMG" 2>&1 | tee "$VERIFY_LOG"

printf 'Raw release logs retained in %s\n' "$LOG_DIR"
