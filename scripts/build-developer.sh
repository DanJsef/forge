#!/bin/bash
# Builds Forge Dev from the current source, with or without Forge's certificate.
# Arguments go to `tauri build`.
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
# shellcheck disable=SC1091
source "$ROOT/release.env"
# shellcheck disable=SC1091
source "$ROOT/scripts/release-signing.sh"

if forge_has_certificate; then
  forge_sign_with "$RELEASE_CERTIFICATE_SHA1"
  SIGNED="Signed with Forge's certificate."
else
  forge_sign_with -
  SIGNED="Signed ad hoc, because Forge's certificate is not in the keychain."
fi

# The app bundles whichever CLI was built last.
cargo build --locked --release --target "$RELEASE_TARGET" -p forge-cli
forge_sign_cli
npm exec tauri -- build --target "$RELEASE_TARGET" "$@"
printf '%s\n' "$SIGNED"
