#!/bin/bash
# Signs stand-in apps with temporary certificates. A temporary home keeps its keychain apart from
# the operator's, and a copy of the scripts pins the temporary certificate instead of the real one.
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
OPERATOR_KEYCHAINS=$(security list-keychains -d user)
WORK=$(mktemp -d "${TMPDIR:-/tmp}/forge-signing-test.XXXXXX")
cleanup() {
  security delete-keychain "$WORK/signing.keychain-db" >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap cleanup EXIT HUP INT TERM
export HOME="$WORK/home"
mkdir -p "$HOME/Library/Preferences" "$WORK/bin" "$WORK/empty-home/Library/Preferences"

fail() {
  printf 'FAIL: %s\n' "$1" >&2
  [[ ! -f "$WORK/output" ]] || cat "$WORK/output" >&2
  exit 1
}

# --- Two certificates with the same name, in a keychain only this home can see.
PASSWORD=$(uuidgen)
security create-keychain -p "$PASSWORD" "$WORK/signing.keychain-db"
security unlock-keychain -p "$PASSWORD" "$WORK/signing.keychain-db"
security list-keychains -d user -s "$WORK/signing.keychain-db"
make_certificate() {
  local name=$1
  cat > "$WORK/$name.cnf" <<'CNF'
[req]
distinguished_name = subject
x509_extensions = signing
prompt = no
[subject]
CN = Forge Release Signing
[signing]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF
  /usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 2 -config "$WORK/$name.cnf" \
    -keyout "$WORK/$name.key" -out "$WORK/$name.crt" 2>/dev/null
  /usr/bin/openssl pkcs12 -export -inkey "$WORK/$name.key" -in "$WORK/$name.crt" \
    -passout "pass:$PASSWORD" -out "$WORK/$name.p12"
  security import "$WORK/$name.p12" -k "$WORK/signing.keychain-db" -P "$PASSWORD" -T /usr/bin/codesign >/dev/null
  /usr/bin/openssl x509 -in "$WORK/$name.crt" -noout -fingerprint -sha1 | sed 's/.*=//; s/://g'
}
FORGE_CERTIFICATE=$(make_certificate forge)
OTHER_CERTIFICATE=$(make_certificate other)
security set-key-partition-list -S apple-tool:,apple: -s -k "$PASSWORD" "$WORK/signing.keychain-db" >/dev/null

# --- A copy of the scripts that expects the temporary certificate.
REPO="$WORK/repo"
mkdir -p "$REPO"
cp -R "$ROOT/scripts" "$ROOT/Cargo.toml" "$ROOT/LICENSE" "$REPO"
sed "s/^RELEASE_CERTIFICATE_SHA1=.*/RELEASE_CERTIFICATE_SHA1=$FORGE_CERTIFICATE/" "$ROOT/release.env" > "$REPO/release.env"
# shellcheck disable=SC1091
source "$REPO/release.env"
VERSION=$(awk -F'"' '/^version = / { print $2; exit }' "$REPO/Cargo.toml")

# Stand-ins for the build tools record that they ran and which signer the app build was given.
for tool in cargo npm; do
  cat > "$WORK/bin/$tool" <<'TOOL'
#!/bin/bash
printf '%s signer=%s\n' "${0##*/} $*" "${APPLE_SIGNING_IDENTITY:-unset}" >> "$BUILD_CALLS"
cli="target/$RELEASE_TARGET/release/forge"
case "${0##*/} $*" in
  cargo*forge-cli*) mkdir -p "${cli%/*}" && printf 'int main(void) { return 0; }\n' | cc -arch arm64 -x c - -o "$cli" ;;
  *tauri*) cp "$cli" "$BUILD_CALLS.cli" ;; # What the app would bundle.
esac
TOOL
  chmod +x "$WORK/bin/$tool"
done
export BUILD_CALLS="$WORK/build-calls" RELEASE_TARGET
expect_signed_cli() { # which build
  codesign --verify --strict -R="certificate leaf = H\"$FORGE_CERTIFICATE\"" "$BUILD_CALLS.cli" 2>/dev/null \
    || fail "the $1 bundles a CLI that is not signed with the certificate"
}
run_build() { # home, script
  : > "$BUILD_CALLS"
  HOME=$1 PATH="$WORK/bin:$PATH" "$REPO/scripts/$2" > "$WORK/output" 2>&1
}

# --- Release build
if run_build "$WORK/empty-home" build-release.sh; then fail 'a release was built without the certificate'; fi
grep -Fq "$FORGE_CERTIFICATE" "$WORK/output" || fail 'the missing certificate is not named'
[[ ! -s "$BUILD_CALLS" ]] || fail 'the release build started without the certificate'

# The stand-ins build no app, so this one stops at verification.
run_build "$HOME" build-release.sh || true
grep -q "tauri.*signer=$FORGE_CERTIFICATE\$" "$BUILD_CALLS" || fail 'the release app is not signed with the certificate'
expect_signed_cli release

# --- Developer build
run_build "$HOME" build-developer.sh || fail 'the developer build failed with the certificate'
grep -q "tauri.*signer=$FORGE_CERTIFICATE\$" "$BUILD_CALLS" || fail 'the developer build ignored the certificate'
expect_signed_cli 'developer build'
grep -Fq "Signed with Forge's certificate" "$WORK/output" || fail 'the developer build does not say it used the certificate'

run_build "$WORK/empty-home" build-developer.sh || fail 'the developer build needs the certificate'
grep -q 'tauri.*signer=-$' "$BUILD_CALLS" || fail 'the developer build without the certificate is not ad-hoc signed'
grep -Fq 'Signed ad hoc' "$WORK/output" || fail 'the developer build does not say it is ad-hoc signed'

# --- Release verification
make_app() { # path, exit code that makes its programs differ, CLI signer, app signer
  local app=$1 plist="$1/Contents/Info.plist"
  mkdir -p "$app/Contents/MacOS"
  plutil -create xml1 "$plist"
  plutil -insert CFBundleName -string Forge "$plist"
  plutil -insert CFBundleDisplayName -string Forge "$plist"
  plutil -insert CFBundlePackageType -string APPL "$plist"
  plutil -insert CFBundleExecutable -string forge-desktop "$plist"
  plutil -insert CFBundleIdentifier -string dev.danieljosef.forge "$plist"
  plutil -insert CFBundleShortVersionString -string "$VERSION" "$plist"
  plutil -insert CFBundleVersion -string "$BUILD_ID" "$plist"
  plutil -insert LSMinimumSystemVersion -string "$MINIMUM_MACOS_VERSION" "$plist"
  printf 'int main(void) { return %s; }\n' "$2" | cc -arch arm64 -x c - -o "$app/Contents/MacOS/forge"
  cp "$app/Contents/MacOS/forge" "$app/Contents/MacOS/forge-desktop"
  codesign --force -s "$3" "$app/Contents/MacOS/forge" 2>/dev/null
  codesign --force -s "$4" "$app" 2>/dev/null
}
make_dmg() { # app, dmg
  hdiutil create -quiet -srcfolder "$1" -volname Forge -format UDZO "$2"
}
verify() { # app, dmg
  if "$REPO/scripts/verify-release.sh" "$1" "$2" > "$WORK/output" 2>&1; then
    fail 'verification accepted a stand-in app'
  fi
}
REFUSAL="not signed with Forge's certificate"
expect_refused() { # what, path named in the refusal
  grep -F "$REFUSAL" "$WORK/output" | grep -Fq "$2" || fail "verification accepted $1"
}

make_app "$WORK/good/Forge.app" 1 "$FORGE_CERTIFICATE" "$FORGE_CERTIFICATE"
make_app "$WORK/adhoc/Forge.app" 1 - -
make_app "$WORK/other/Forge.app" 1 "$OTHER_CERTIFICATE" "$OTHER_CERTIFICATE"
make_app "$WORK/adhoc-cli/Forge.app" 1 - "$FORGE_CERTIFICATE"
make_app "$WORK/adhoc-app/Forge.app" 1 "$FORGE_CERTIFICATE" -
make_dmg "$WORK/good/Forge.app" "$WORK/good.dmg"
make_dmg "$WORK/other/Forge.app" "$WORK/other.dmg"

# The stand-in gets past every signature check and stops at the first check of the DMG's contents.
verify "$WORK/good/Forge.app" "$WORK/good.dmg"
if grep -Fq "$REFUSAL" "$WORK/output"; then fail "verification refused Forge's certificate"; fi
grep -Fq 'Contents/Resources/LICENSE' "$WORK/output" || fail 'verification stopped before the DMG was checked'

verify "$WORK/adhoc/Forge.app" "$WORK/good.dmg"
expect_refused 'an ad-hoc signature' MacOS/forge
verify "$WORK/other/Forge.app" "$WORK/good.dmg"
expect_refused 'another certificate with the same name' MacOS/forge
verify "$WORK/adhoc-cli/Forge.app" "$WORK/good.dmg"
expect_refused 'an ad-hoc CLI in a signed app' MacOS/forge
verify "$WORK/adhoc-app/Forge.app" "$WORK/good.dmg"
expect_refused 'an ad-hoc app around a signed CLI' MacOS/forge-desktop
verify "$WORK/good/Forge.app" "$WORK/other.dmg"
expect_refused 'a DMG whose app has another signer' forge-release-mount

# Everything else about the app is checked as well, not only its signer.
VERSION=0.0.1 make_app "$WORK/old/Forge.app" 1 "$FORGE_CERTIFICATE" "$FORGE_CERTIFICATE"
verify "$WORK/old/Forge.app" "$WORK/good.dmg"
grep -Fq 'release verification failed: [[ "$(plutil -extract CFBundleShortVersionString' "$WORK/output" \
  || fail 'verification accepted an app with another version'

# --- An upgrade has the same signer: it meets the requirement macOS recorded for the first build.
make_app "$WORK/next/Forge.app" 2 "$FORGE_CERTIFICATE" "$FORGE_CERTIFICATE"
for part in '' /Contents/MacOS/forge; do
  requirement=$(codesign -d -r- "$WORK/good/Forge.app$part" 2>/dev/null | sed 's/^designated => //')
  codesign --verify --strict -R="$requirement" "$WORK/next/Forge.app$part" || fail 'a second build counts as another signer'
  if codesign --verify --strict -R="$requirement" "$WORK/other/Forge.app$part" 2>/dev/null; then
    fail 'another certificate counts as the same signer'
  fi
done

# --- Nothing here reached the operator's keychain settings.
unset HOME
[[ "$(HOME=$(eval echo "~$(id -un)") security list-keychains -d user)" == "$OPERATOR_KEYCHAINS" ]] \
  || fail "the operator's keychain list changed"

printf 'Release signing checks passed\n'
