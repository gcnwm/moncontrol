#!/usr/bin/env bash
# CI only: puts the Developer ID certificate and the notary key in a temporary keychain, and
# prints package.sh's signing arguments, one per line. Prints nothing when no secret is set: the
# package is then ad-hoc signed, which a stable release refuses.
# Usage: scripts/macos-signing-keychain.sh <stable|dev>
#        scripts/macos-signing-keychain.sh --delete
# Secrets, from the environment (all of them, or none):
#   MACOS_CERTIFICATE_P12        "Developer ID Application" certificate with its key, .p12, base64
#   MACOS_CERTIFICATE_PASSWORD   the .p12's password
#   MACOS_NOTARY_KEY             App Store Connect team API key, the .p8 file's text
#   MACOS_NOTARY_KEY_ID          its key ID
#   MACOS_NOTARY_ISSUER_ID       its issuer ID
set -euo pipefail
die() { printf 'macos-signing-keychain: %s\n' "$*" >&2; exit 1; }

# It changes the user's keychain search list, which is only fine on a throwaway machine.
[[ ${GITHUB_ACTIONS:-} == true && -n ${RUNNER_TEMP:-} ]] || die "runs only in GitHub Actions"
KEYCHAIN="$RUNNER_TEMP/moncontrol-signing.keychain-db"
PROFILE=moncontrol-notary

if [[ ${1:-} == --delete ]]; then
    [[ ! -e $KEYCHAIN ]] || security delete-keychain "$KEYCHAIN"
    exit 0
fi
CHANNEL=${1:-}
case "$CHANNEL" in stable|dev) ;; *) die "expected a channel: stable or dev" ;; esac

missing=()
total=0
for name in MACOS_CERTIFICATE_P12 MACOS_CERTIFICATE_PASSWORD MACOS_NOTARY_KEY MACOS_NOTARY_KEY_ID MACOS_NOTARY_ISSUER_ID; do
    total=$((total + 1))
    [[ -n ${!name:-} ]] || missing+=("$name")
done
if [[ ${#missing[@]} -eq $total ]]; then
    [[ $CHANNEL == dev ]] || die "a stable release must be signed and notarized: set ${missing[*]}"
    echo "::notice::No signing secrets: the macOS package is ad-hoc signed and not notarized" >&2
    exit 0
fi
[[ ${#missing[@]} -eq 0 ]] || die "some signing secrets are not set: ${missing[*]}"

umask 077
FILES=$(mktemp -d "$RUNNER_TEMP/moncontrol-signing.XXXXXX")
trap 'rm -rf -- "$FILES"' EXIT
printf '%s' "$MACOS_CERTIFICATE_P12" | base64 -D > "$FILES/certificate.p12" ||
    die "MACOS_CERTIFICATE_P12 is not base64"
printf '%s\n' "$MACOS_NOTARY_KEY" > "$FILES/notary.p8"

# stdout is for the arguments only.
{
    password=$(openssl rand -hex 24)
    security create-keychain -p "$password" "$KEYCHAIN"
    security set-keychain-settings -lut 21600 "$KEYCHAIN"
    security unlock-keychain -p "$password" "$KEYCHAIN"
    security import "$FILES/certificate.p12" -k "$KEYCHAIN" -f pkcs12 \
        -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign
    # Without this codesign waits for a permission dialog nobody can answer.
    security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$KEYCHAIN" > /dev/null
    others=()
    while IFS= read -r keychain; do others+=("$keychain"); done \
        < <(security list-keychains -d user | sed 's/^[[:space:]]*"//; s/"$//')
    security list-keychains -d user -s "$KEYCHAIN" ${others[@]+"${others[@]}"}
} >&2

# Not `-v`: it hides a certificate whose chain is incomplete, and codesign says why it failed.
identities=$(security find-identity -p codesigning "$KEYCHAIN" |
    sed -n 's/^.*) \([0-9A-F]\{40\}\) "Developer ID Application: .*$/\1/p' | sort -u)
[[ -n $identities ]] || die "the .p12 holds no \"Developer ID Application\" certificate with its private key"
[[ $(wc -l <<< "$identities") -eq 1 ]] || die "the .p12 holds several Developer ID Application certificates: export only one"

# Checks the key with Apple, so a wrong one fails before the build.
xcrun notarytool store-credentials "$PROFILE" --key "$FILES/notary.p8" --key-id "$MACOS_NOTARY_KEY_ID" \
    --issuer "$MACOS_NOTARY_ISSUER_ID" --keychain "$KEYCHAIN" >&2

printf '%s\n' --sign-identity "$identities" --notarize --notary-profile "$PROFILE" --notary-keychain "$KEYCHAIN"
