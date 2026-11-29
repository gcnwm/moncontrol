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
  --sign-identity ID       macOS codesign identity / Windows certificate subject
  --notarize              Submit macOS artifact and staple (requires signing)
  --notary-profile NAME   Keychain profile for xcrun notarytool
  --dry-run               Print commands; skip builds, tool/host requirements and output writes
  -h, --help              Show this help

Run on the target OS (Windows: Git Bash/MSYS2), with cargo and nsh 0.7.2.
macOS defaults to host architecture and ad-hoc signing, not a distributable identity.
Windows needs Inno Setup 6 (iscc.exe) for installer, PowerShell for portable zip;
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
DRY_RUN=0

if [[ ${1:-} == -h || ${1:-} == --help ]]; then usage; exit 0; fi
[[ $# -gt 0 ]] || { usage >&2; exit 1; }
TARGET=$1
shift
case "$TARGET" in macos|windows|linux) ;; *) die "unknown target: $TARGET" ;; esac
while [[ $# -gt 0 ]]; do
    case "$1" in
        -o|--out|--format|--icon|--sign-identity|--notary-profile)
            [[ $# -ge 2 && -n $2 && $2 != --* ]] || die "$1 requires a value"
            case "$1" in
                -o|--out) OUT=$2 ;;
                --format) FORMAT=$2 ;;
                --icon) ICON=$2 ;;
                --sign-identity) SIGN_IDENTITY=$2 ;;
                --notary-profile) NOTARY_PROFILE=$2 ;;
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
[[ $TARGET == macos || ( $NOTARIZE == 0 && -z $NOTARY_PROFILE ) ]] ||
    die "notarization is macOS-only"
[[ $TARGET != linux || -z $SIGN_IDENTITY ]] || die "Linux signing is not supported"
if [[ $NOTARIZE == 1 ]]; then
    [[ -n $SIGN_IDENTITY && $SIGN_IDENTITY != - && -n $NOTARY_PROFILE ]] ||
        die "--notarize requires --sign-identity and --notary-profile"
elif [[ -n $NOTARY_PROFILE ]]; then
    die "--notary-profile requires --notarize"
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
case "$OUT" in /*|[a-zA-Z]:*) ;; *) OUT="$PWD/$OUT" ;; esac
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
    arm64|aarch64) ARCH=arm64; APPIMAGE_ARCH=aarch64 ;;
    x86_64|amd64|AMD64) ARCH=x86_64; APPIMAGE_ARCH=x86_64 ;;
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
        need codesign; need ditto; need shasum
        [[ $FORMAT == zip ]] || need hdiutil
        [[ $NOTARIZE == 0 ]] || need xcrun ;;
    windows)
        need powershell.exe; need cygpath; need sha256sum
        [[ $FORMAT == zip ]] || need iscc.exe
        [[ -z $SIGN_IDENTITY ]] || need signtool.exe ;;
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
windows_path() {
    if [[ $DRY_RUN == 1 ]]; then printf '%s' "$1"; else cygpath -w "$1"; fi
}
ARTIFACTS=()
BASE="$NAME-$VERSION-$BUILD-$TARGET-$ARCH"
run mkdir -p "$OUT"
run_in "$ROOT" cargo build --release --locked -p moncontrol-cli
CLI_TARGET_DIR=${CARGO_TARGET_DIR:-"$ROOT/target"}
case "$CLI_TARGET_DIR" in /*|[a-zA-Z]:*) ;; *) CLI_TARGET_DIR="$ROOT/$CLI_TARGET_DIR" ;; esac
CLI="$CLI_TARGET_DIR/release/moncontrol"
[[ $TARGET != windows ]] || CLI="$CLI.exe"
NSH_ARGS=(package --target "$TARGET" -o "$STAGE/nsh")
if [[ -n $ICON && $ICON == *.png ]]; then NSH_ARGS+=(--icon "$ICON"); fi
# Let NSH sign its own bundled code with the distribution identity too, before we
# add the helper and re-seal the outer app with hardened runtime.
if [[ $TARGET == macos && -n $SIGN_IDENTITY && $SIGN_IDENTITY != - ]]; then
    NSH_ARGS+=(--sign "$SIGN_IDENTITY")
fi
run_in "$APP_DIR" nsh "${NSH_ARGS[@]}"

sign_macos() {
    if [[ -z $SIGN_IDENTITY || $SIGN_IDENTITY == - ]]; then
        run codesign --force --sign - --timestamp=none "$1"
    else
        run codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$1"
    fi
}
sign_windows() {
    if [[ -n $SIGN_IDENTITY ]]; then
        # Git Bash otherwise rewrites signtool's /switches as filesystem paths.
        run env MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' signtool.exe sign /a /fd SHA256 /td SHA256 \
            /tr "${MONCONTROL_TIMESTAMP_URL:-http://timestamp.digicert.com}" \
            /n "$SIGN_IDENTITY" "$(windows_path "$1")"
    fi
}
render_installer() {
    printf '+ render packaging/windows/moncontrol.iss.in -> %q\n' "$STAGE/moncontrol.iss"
    if [[ $DRY_RUN == 1 ]]; then return; fi
    # ENVIRON + literal replacement preserves Windows backslashes and '&' in paths.
    PKG_NAME="$NAME" PKG_ID="$APP_ID" PKG_VERSION="$VERSION" PKG_BUILD="$BUILD" \
    PKG_SOURCE="$(windows_path "$STAGE/nsh/$NAME")" PKG_OUT="$(windows_path "$OUT")" \
    PKG_BASE="$BASE-setup" awk '
        function replace(s, token, value,    i, result) {
            result = ""
            while ((i = index(s, token)) != 0) {
                result = result substr(s, 1, i - 1) value
                s = substr(s, i + length(token))
            }
            return result s
        }
        BEGIN { split("NAME ID VERSION BUILD SOURCE OUT BASE", keys, " ") }
        { line = $0
          for (i in keys) line = replace(line, "@" keys[i] "@", ENVIRON["PKG_" keys[i]])
          print line
        }' "$ROOT/packaging/windows/moncontrol.iss.in" >"$STAGE/moncontrol.iss"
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
                run xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" --wait
                run xcrun stapler staple "$DMG"
                # Staple the source app too, before producing the companion ZIP.
                run xcrun stapler staple "$BUNDLE"
            fi
            ARTIFACTS+=("$BASE.dmg")
        fi
        if [[ $FORMAT != dmg ]]; then
            run ditto -c -k --keepParent "$BUNDLE" "$ZIP"
            if [[ $NOTARIZE == 1 && $FORMAT == zip ]]; then
                run xcrun notarytool submit "$ZIP" --keychain-profile "$NOTARY_PROFILE" --wait
                run xcrun stapler staple "$BUNDLE"
                run rm -f "$ZIP"
                run ditto -c -k --keepParent "$BUNDLE" "$ZIP"
            fi
            ARTIFACTS+=("$BASE.zip")
        fi ;;
    windows)
        STAGED_CLI="$STAGE/nsh/$NAME/bin/moncontrol.exe"
        run mkdir -p "$STAGE/nsh/$NAME/bin"
        run install -m 755 "$CLI" "$STAGED_CLI"
        smoke_cli
        sign_windows "$STAGED_CLI"
        sign_windows "$STAGE/nsh/$NAME/$NAME.exe"
        run env MONCONTROL_ZIP_SOURCE="$(windows_path "$STAGE/nsh/$NAME")" \
            MONCONTROL_ZIP_DEST="$(windows_path "$OUT/$BASE-portable.zip")" \
            powershell.exe -NoProfile -NonInteractive -Command \
            '$ErrorActionPreference = "Stop"; Compress-Archive -LiteralPath $env:MONCONTROL_ZIP_SOURCE -DestinationPath $env:MONCONTROL_ZIP_DEST -Force'
        ARTIFACTS+=("$BASE-portable.zip")
        if [[ $FORMAT == installer ]]; then
            render_installer
            run iscc.exe "$(windows_path "$STAGE/moncontrol.iss")"
            sign_windows "$OUT/$BASE-setup.exe"
            ARTIFACTS+=("$BASE-setup.exe")
        fi ;;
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
        ICON_EXT=svg
        if [[ -n $ICON ]]; then
            ICON_EXT=${ICON##*.}
            run install -m 644 "$ICON" "$APPDIR/$APP_ID.$ICON_EXT"
        else
            printf '+ stage monitor-clean.svg with visible placeholder stroke -> %q\n' "$APPDIR/$APP_ID.svg"
            if [[ $DRY_RUN == 0 ]]; then
                sed 's/stroke="currentColor"/stroke="#18181b"/g' \
                    "$APP_DIR/assets/monitor-clean.svg" >"$APPDIR/$APP_ID.svg"
            fi
        fi
        run ln -s "$APP_ID.$ICON_EXT" "$APPDIR/.DirIcon"
        if [[ $FORMAT == appimage ]]; then
            run env ARCH="$APPIMAGE_ARCH" appimagetool "$APPDIR" "$OUT/$BASE.AppImage"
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
printf 'package: %s %s (%s), %s/%s -> %s\n' "$NAME" "$VERSION" "$BUILD" "$TARGET" "$FORMAT" "$OUT"
