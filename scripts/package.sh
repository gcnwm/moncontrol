#!/usr/bin/env bash
# Native-host release packaging. Never launches the GUI or accesses a monitor.
set -euo pipefail

usage() {
    cat <<'HELP'
Usage: scripts/package.sh <macos|windows|linux> [options]
  -o, --out DIR            Output directory (default: <repo>/dist)
  --format FORMAT         macos: dmg (default), zip, both
                          windows: installer (default, also emits zip), zip
                          linux: appimage (default), tarball
  --icon PATH             Square PNG for macOS/Windows; PNG or SVG for Linux
                          (default: packaging/icon/app-icon-macos.png on macOS,
                          app-icon-square.png elsewhere)
  --channel CHANNEL       Update channel the app follows: stable (default) or dev
  --app-version VERSION   Package version (default: nsh.json's); stable must equal it,
                          dev needs X.Y.Z-dev.N
  --build N               Build number (default: nsh.json's)
  --sign-identity ID       macOS codesign identity / Windows certificate subject
  --notarize              Submit macOS artifact and staple (requires signing)
  --notary-profile NAME   Keychain profile for xcrun notarytool
  --notary-keychain PATH  Keychain that holds the profile (default: the login keychain)
  --dry-run               Print commands; skip builds, tool/host requirements and output writes
  -h, --help              Show this help

Run on the target OS, with cargo and nsh 0.11.0.
Windows: use scripts/package.ps1 natively (PowerShell 5.1 or 7+);
scripts/package.sh windows delegates to it from Git Bash/MSYS2.
macOS defaults to host architecture and ad-hoc signing, not a distributable identity.
macOS and Windows also write the self-update archive NAME-VERSION-OS-ARCH (.tar.gz / .zip)
that nsh update-manifest takes; Linux packages do not update themselves.
Windows needs Inno Setup 6 (iscc.exe) for installer;
signing also needs signtool.exe. Linux AppImage needs appimagetool.
HELP
}

die() { printf 'package: %s\n' "$*" >&2; exit 1; }
ROOT=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
APP_DIR="$ROOT/crates/moncontrol-app"
OUT="$ROOT/dist"
TARGET=
FORMAT=
ICON=
SIGN_IDENTITY=
NOTARIZE=0
NOTARY_PROFILE=
NOTARY_KEYCHAIN=
CHANNEL=stable
APP_VERSION=
BUILD_OVERRIDE=
DRY_RUN=0

if [[ ${1:-} == -h || ${1:-} == --help ]]; then usage; exit 0; fi
[[ $# -gt 0 ]] || { usage >&2; exit 1; }
TARGET=$1
shift
case "$TARGET" in macos|windows|linux) ;; *) die "unknown target: $TARGET" ;; esac
while [[ $# -gt 0 ]]; do
    case "$1" in
        -o|--out|--format|--icon|--channel|--app-version|--build|--sign-identity|--notary-profile|--notary-keychain)
            [[ $# -ge 2 && -n $2 && $2 != --* ]] || die "$1 requires a value"
            case "$1" in
                -o|--out) OUT=$2 ;;
                --format) FORMAT=$2 ;;
                --icon) ICON=$2 ;;
                --channel) CHANNEL=$2 ;;
                --app-version) APP_VERSION=$2 ;;
                --build) BUILD_OVERRIDE=$2 ;;
                --sign-identity) SIGN_IDENTITY=$2 ;;
                --notary-profile) NOTARY_PROFILE=$2 ;;
                --notary-keychain) NOTARY_KEYCHAIN=$2 ;;
            esac
            shift 2 ;;
        --notarize) NOTARIZE=1; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) die "unknown option: $1" ;;
    esac
done
case "$TARGET:${FORMAT:-default}" in
    macos:default) FORMAT=dmg ;;
    windows:default) FORMAT=installer ;;
    linux:default) FORMAT=appimage ;;
    macos:dmg|macos:zip|macos:both|windows:installer|windows:zip|linux:appimage|linux:tarball) ;;
    *) die "unsupported format '$FORMAT' for $TARGET" ;;
esac
[[ $TARGET == macos || ( $NOTARIZE == 0 && -z $NOTARY_PROFILE && -z $NOTARY_KEYCHAIN ) ]] ||
    die "notarization is macOS-only"
[[ $TARGET != linux || -z $SIGN_IDENTITY ]] || die "Linux signing is not supported"
if [[ $NOTARIZE == 1 ]]; then
    [[ -n $SIGN_IDENTITY && $SIGN_IDENTITY != - && -n $NOTARY_PROFILE ]] ||
        die "--notarize requires --sign-identity and --notary-profile"
elif [[ -n $NOTARY_PROFILE || -n $NOTARY_KEYCHAIN ]]; then
    die "--notary-profile and --notary-keychain require --notarize"
fi
case "$CHANNEL" in stable|dev) ;; *) die "unknown channel: $CHANNEL (stable or dev)" ;; esac

# Delegate before metadata, host/tool checks or staging: Windows needs no Unix
# packaging tools, and a dry run can print this command on any host.
if [[ $TARGET == windows ]]; then
    POWERSHELL=powershell.exe
    if [[ $DRY_RUN == 0 ]]; then
        if command -v pwsh >/dev/null 2>&1; then
            POWERSHELL=pwsh
        elif ! command -v powershell.exe >/dev/null 2>&1; then
            die "Windows packaging requires pwsh or powershell.exe (scripts/package.ps1)"
        fi
    fi
    DELEGATE_ARGS=(-NoProfile -ExecutionPolicy Bypass -File "$ROOT/scripts/package.ps1"
        -Out "$OUT" -Format "$FORMAT" -Channel "$CHANNEL")
    if [[ -n $ICON ]]; then DELEGATE_ARGS+=(-Icon "$ICON"); fi
    if [[ -n $APP_VERSION ]]; then DELEGATE_ARGS+=(-AppVersion "$APP_VERSION"); fi
    if [[ -n $BUILD_OVERRIDE ]]; then DELEGATE_ARGS+=(-Build "$BUILD_OVERRIDE"); fi
    if [[ -n $SIGN_IDENTITY ]]; then DELEGATE_ARGS+=(-SignIdentity "$SIGN_IDENTITY"); fi
    if [[ $DRY_RUN == 1 ]]; then DELEGATE_ARGS+=(-DryRun); fi
    printf '+'
    printf ' %q' "$POWERSHELL" "${DELEGATE_ARGS[@]}"
    printf '\n'
    if [[ $DRY_RUN == 0 ]]; then exec "$POWERSHELL" "${DELEGATE_ARGS[@]}"; fi
    exit 0
fi

# These intentionally parse only simple, top-level release metadata; tests guard parity.
json_string() {
    sed -n 's/^[[:space:]]*"'"$1"'"[[:space:]]*:[[:space:]]*"\([^"]*\)"[[:space:]]*,\{0,1\}[[:space:]]*$/\1/p' "$APP_DIR/nsh.json"
}
manifest_version() {
    awk '/^\[package\]/{package=1; next} /^\[/{package=0}
        package && /^version[[:space:]]*=/ {
            sub(/^[^"]*"/, ""); sub(/".*$/, ""); print; exit
        }' "$1"
}
NAME=$(json_string name)
APP_ID=$(json_string id)
VERSION=$(json_string version)
BUILD=$(sed -n 's/^[[:space:]]*"build"[[:space:]]*:[[:space:]]*\([0-9][0-9]*\)[[:space:]]*,\{0,1\}[[:space:]]*$/\1/p' "$APP_DIR/nsh.json")
case "$NAME" in ""|*[!a-zA-Z0-9_-]*) die "invalid nsh name" ;; esac
case "$APP_ID" in ""|*[!a-zA-Z0-9.-]*) die "invalid nsh id" ;; esac
[[ $VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "expected a numeric x.y.z version"
[[ $BUILD =~ ^[0-9]+$ ]] || die "invalid nsh build"
for manifest in "$APP_DIR/Cargo.toml" "$ROOT/crates/moncontrol-cli/Cargo.toml"; do
    [[ $(manifest_version "$manifest") == "$VERSION" ]] ||
        die "version in $manifest does not match nsh.json ($VERSION)"
done
if [[ $CHANNEL == dev ]]; then
    [[ $APP_VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+-dev\.[0-9]+$ ]] ||
        die "the dev channel needs --app-version X.Y.Z-dev.N"
    VERSION=$APP_VERSION
elif [[ -n $APP_VERSION && $APP_VERSION != "$VERSION" ]]; then
    die "a stable package's version must be nsh.json's ($VERSION), not $APP_VERSION"
fi
if [[ -n $BUILD_OVERRIDE ]]; then
    [[ $BUILD_OVERRIDE =~ ^[1-9][0-9]*$ ]] || die "invalid --build: $BUILD_OVERRIDE"
    BUILD=$BUILD_OVERRIDE
fi
case "$OUT" in /*|[a-zA-Z]:*) ;; *) OUT="$PWD/$OUT" ;; esac
if [[ -z $ICON ]]; then
    # macOS keeps Apple's margin around the tile; the others use it full bleed.
    case "$TARGET" in
        macos) ICON="$ROOT/packaging/icon/app-icon-macos.png" ;;
        *) ICON="$ROOT/packaging/icon/app-icon-square.png" ;;
    esac
fi
if [[ -n $ICON ]]; then
    [[ -f $ICON ]] || die "icon does not exist: $ICON"
    case "$ICON" in /*|[a-zA-Z]:*) ;; *) ICON="$PWD/$ICON" ;; esac
    case "$TARGET:$ICON" in
        *:*.png|linux:*.svg) ;;
        *) die "icon must be PNG (Linux also accepts SVG)" ;;
    esac
fi

HOST=$(uname -s)
case "$HOST" in
    Darwin) HOST_TARGET=macos ;;
    MINGW*|MSYS*|CYGWIN*) HOST_TARGET=windows ;;
    Linux) HOST_TARGET=linux ;;
    *) HOST_TARGET=unknown ;;
esac
[[ $DRY_RUN == 1 || $HOST_TARGET == "$TARGET" ]] ||
    die "$TARGET packaging requires a $TARGET host (found $HOST)"
ARCH=$(uname -m)
case "$ARCH" in
    arm64|aarch64) ARCH=arm64; RUST_ARCH=aarch64 ;;
    x86_64|amd64|AMD64) ARCH=x86_64; RUST_ARCH=x86_64 ;;
    *) die "unsupported host architecture: $ARCH" ;;
esac
# Both builds must use the native host architecture, including on Apple Silicon.
[[ -z ${CARGO_BUILD_TARGET:-} ]] || die "unset CARGO_BUILD_TARGET for native packaging"
need() {
    if [[ $DRY_RUN == 0 ]]; then
        command -v "$1" >/dev/null 2>&1 || die "required tool not found: $1"
    fi
}
for tool in cargo nsh install; do need "$tool"; done
case "$TARGET" in
    macos)
        need codesign; need ditto; need shasum; need tar
        [[ $FORMAT == zip ]] || need hdiutil
        [[ $NOTARIZE == 0 ]] || { need xcrun; need plutil; need spctl; } ;;
    linux)
        need tar; need sha256sum
        [[ $FORMAT == tarball ]] || need appimagetool ;;
esac

STAGE=$(mktemp -d "${TMPDIR:-/tmp}/moncontrol-package.XXXXXX")
cleanup() { rm -rf -- "$STAGE"; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
run() {
    printf '+'
    printf ' %q' "$@"
    printf '\n'
    if [[ $DRY_RUN == 0 ]]; then "$@"; fi
}
run_in() {
    local dir=$1
    shift
    printf '(in %q) ' "$dir"
    if [[ $DRY_RUN == 1 ]]; then run "$@"; else (cd -- "$dir"; run "$@"); fi
}
smoke_cli() {
    printf '+ %q settings --json >/dev/null (offline catalog only)\n' "$STAGED_CLI"
    if [[ $DRY_RUN == 0 ]]; then "$STAGED_CLI" settings --json >/dev/null; fi
}
ARTIFACTS=()
BASE="$NAME-$VERSION-$BUILD-$TARGET-$ARCH"
run mkdir -p "$OUT"
run_in "$ROOT" cargo build --release --locked -p moncontrol-cli
CLI_TARGET_DIR=${CARGO_TARGET_DIR:-"$ROOT/target"}
case "$CLI_TARGET_DIR" in /*|[a-zA-Z]:*) ;; *) CLI_TARGET_DIR="$ROOT/$CLI_TARGET_DIR" ;; esac
CLI="$CLI_TARGET_DIR/release/moncontrol"
NSH_ARGS=(package --target "$TARGET" --app-version "$VERSION" --build "$BUILD" -o "$STAGE/nsh")
if [[ -n $ICON && $ICON == *.png ]]; then NSH_ARGS+=(--icon "$ICON"); fi
# NSH leaves bundled code unsigned unless we explicitly request signing.
# We still re-seal the outer app after adding the helper.
if [[ $TARGET == macos ]]; then
    NSH_ARGS+=(--sign "${SIGN_IDENTITY:--}")
fi
UPDATE_CHANNEL=
if [[ $CHANNEL == dev ]]; then UPDATE_CHANNEL=dev; fi
run_in "$APP_DIR" env MONCONTROL_UPDATE_CHANNEL="$UPDATE_CHANNEL" nsh "${NSH_ARGS[@]}"

sign_macos() {
    if [[ -z $SIGN_IDENTITY || $SIGN_IDENTITY == - ]]; then
        run codesign --force --sign - --timestamp=none "$1"
    else
        run codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$1"
    fi
}

# notarytool's exit status doesn't say whether Apple accepted the upload, so read its answer, and
# print Apple's log when it didn't.
notarize() {
    local credentials=(--keychain-profile "$NOTARY_PROFILE") answer="$STAGE/notary.json" id status
    if [[ -n $NOTARY_KEYCHAIN ]]; then credentials+=(--keychain "$NOTARY_KEYCHAIN"); fi
    local submit=(xcrun notarytool submit "$1" "${credentials[@]}" --wait --timeout 1h --output-format json)
    if [[ $DRY_RUN == 1 ]]; then run "${submit[@]}"; return; fi
    printf '+'
    printf ' %q' "${submit[@]}"
    printf '\n'
    "${submit[@]}" > "$answer" || true
    cat "$answer"
    printf '\n'
    id=$(plutil -extract id raw -o - "$answer" 2>/dev/null) || die "notarytool did not submit $1"
    status=$(plutil -extract status raw -o - "$answer" 2>/dev/null) || status=unknown
    [[ $status != Accepted ]] || return 0
    xcrun notarytool log "$id" "${credentials[@]}" >&2 || true
    die "notarization of $1 ended as $status (submission $id)"
}

case "$TARGET" in
    macos)
        BUNDLE="$STAGE/nsh/$NAME.app"
        STAGED_CLI="$BUNDLE/Contents/Helpers/moncontrol"
        run mkdir -p "$BUNDLE/Contents/Helpers"
        run install -m 755 "$CLI" "$STAGED_CLI"
        smoke_cli
        sign_macos "$STAGED_CLI"
        sign_macos "$BUNDLE"
        run codesign --verify --deep --strict --verbose=2 "$BUNDLE"
        DMG="$OUT/$BASE.dmg"
        ZIP="$OUT/$BASE.zip"
        if [[ $FORMAT != zip ]]; then
            run mkdir -p "$STAGE/dmg"
            run ditto "$BUNDLE" "$STAGE/dmg/$NAME.app"
            run ln -s /Applications "$STAGE/dmg/Applications"
            run hdiutil create -volname "$NAME" -srcfolder "$STAGE/dmg" -ov -format UDZO "$DMG"
            if [[ -n $SIGN_IDENTITY && $SIGN_IDENTITY != - ]]; then
                run codesign --force --timestamp --sign "$SIGN_IDENTITY" "$DMG"
            fi
            if [[ $NOTARIZE == 1 ]]; then
                notarize "$DMG"
                run xcrun stapler staple "$DMG"
                # Staple the source app too, before producing the companion ZIP.
                run xcrun stapler staple "$BUNDLE"
            fi
            ARTIFACTS+=("$BASE.dmg")
        fi
        if [[ $FORMAT != dmg ]]; then
            run ditto -c -k --keepParent "$BUNDLE" "$ZIP"
            if [[ $NOTARIZE == 1 && $FORMAT == zip ]]; then
                notarize "$ZIP"
                run xcrun stapler staple "$BUNDLE"
                run rm -f "$ZIP"
                run ditto -c -k --keepParent "$BUNDLE" "$ZIP"
            fi
            ARTIFACTS+=("$BASE.zip")
        fi
        # What Gatekeeper decides on a user's Mac.
        if [[ $NOTARIZE == 1 ]]; then
            run xcrun stapler validate "$BUNDLE"
            run spctl --assess --type execute --verbose=2 "$BUNDLE"
        fi
        UPDATE_ARCHIVE="$NAME-$VERSION-macos-$RUST_ARCH.tar.gz"
        run env COPYFILE_DISABLE=1 tar -C "$STAGE/nsh" -czf "$OUT/$UPDATE_ARCHIVE" "$NAME.app"
        ARTIFACTS+=("$UPDATE_ARCHIVE") ;;
    linux)
        APPDIR="$STAGE/$NAME.AppDir"
        STAGED_CLI="$APPDIR/usr/bin/moncontrol"
        run mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/moncontrol"
        run install -m 755 "$STAGE/nsh/$NAME/$NAME" "$APPDIR/usr/bin/$NAME"
        run cp -R "$STAGE/nsh/$NAME/nsh" "$APPDIR/usr/bin/nsh"
        run install -m 755 "$CLI" "$STAGED_CLI"
        smoke_cli
        run install -m 755 "$ROOT/packaging/linux/AppRun" "$APPDIR/AppRun"
        run install -m 644 "$ROOT/packaging/linux/$APP_ID.desktop" "$APPDIR/$APP_ID.desktop"
        for sidecar in 70-moncontrol.rules README-udev.txt; do
            run install -m 644 "$ROOT/packaging/linux/$sidecar" "$APPDIR/usr/share/moncontrol/$sidecar"
            run install -m 644 "$ROOT/packaging/linux/$sidecar" "$OUT/$sidecar"
            ARTIFACTS+=("$sidecar")
        done
        ICON_EXT=${ICON##*.}
        run install -m 644 "$ICON" "$APPDIR/$APP_ID.$ICON_EXT"
        run ln -s "$APP_ID.$ICON_EXT" "$APPDIR/.DirIcon"
        if [[ $FORMAT == appimage ]]; then
            run env ARCH="$RUST_ARCH" appimagetool "$APPDIR" "$OUT/$BASE.AppImage"
            ARTIFACTS+=("$BASE.AppImage")
        else
            run tar -C "$STAGE" -czf "$OUT/$BASE.tar.gz" "$NAME.AppDir"
            ARTIFACTS+=("$BASE.tar.gz")
        fi ;;
esac

printf '+ SHA-256 checksums -> %q\n' "$OUT/SHA256SUMS"
if [[ $DRY_RUN == 0 ]]; then
    (
        cd -- "$OUT"
        for artifact in "${ARTIFACTS[@]}"; do
            if [[ $TARGET == macos ]]; then shasum -a 256 "$artifact"; else sha256sum "$artifact"; fi
        done
    ) >"$OUT/SHA256SUMS"
fi
printf 'package: %s %s (%s), %s/%s, %s channel -> %s\n' "$NAME" "$VERSION" "$BUILD" "$TARGET" "$FORMAT" "$CHANNEL" "$OUT"
