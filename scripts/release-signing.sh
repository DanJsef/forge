#!/bin/bash
# Which signature Forge's builds carry. Source release.env first: it pins the certificate.

# The certificate is self-signed, so `security` lists it as untrusted; `-v` would leave it out.
forge_has_certificate() {
  security find-identity -p codesigning | grep -F " $RELEASE_CERTIFICATE_SHA1 " >/dev/null
}

# Tauri reads the signer from the environment. Its other variables would import another
# certificate or send the app to Apple.
forge_sign_with() {
  unset APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_ID APPLE_API_KEY
  export APPLE_SIGNING_IDENTITY=$1
}

# Tauri signs the app and its main executable, but not the CLI it copies in. Run this before Tauri.
forge_sign_cli() {
  codesign --force --sign "$APPLE_SIGNING_IDENTITY" "target/$RELEASE_TARGET/release/forge"
}

# Compares the exact certificate, as macOS does, so another one with the same name fails.
forge_verify_signer() {
  local path=$1
  codesign --verify --strict --verbose=2 -R="certificate leaf = H\"$RELEASE_CERTIFICATE_SHA1\"" "$path" || {
    printf "%s is not signed with Forge's certificate (SHA-1 %s).\n" "$path" "$RELEASE_CERTIFICATE_SHA1" >&2
    return 1
  }
}
