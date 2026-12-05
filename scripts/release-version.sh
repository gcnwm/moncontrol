#!/usr/bin/env bash
# Prints the update channel, version, build and release tag for a git ref, as
# GitHub Actions outputs (key=value lines). Needs the full history and tags.
set -euo pipefail

usage() {
    cat <<'HELP'
Usage: scripts/release-version.sh <ref>
  refs/tags/vX.Y.Z   stable: X.Y.Z, which must be nsh.json's version; tag vX.Y.Z
  refs/heads/main    dev: BASE-dev.N on the rolling "dev" prerelease, where N is the
                     commit count and BASE is nsh.json's version, or its next patch
                     once vVERSION is tagged (a dev build then sorts above it)
The build number is the commit count on both channels.
HELP
}

die() { printf 'release-version: %s\n' "$*" >&2; exit 1; }
if [[ ${1:-} == -h || ${1:-} == --help ]]; then usage; exit 0; fi
[[ $# -eq 1 ]] || { usage >&2; exit 1; }
REF=$1
ROOT=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
VERSION=$(sed -n 's/^[[:space:]]*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)"[[:space:]]*,\{0,1\}[[:space:]]*$/\1/p' \
    "$ROOT/crates/moncontrol-app/nsh.json")
[[ $VERSION =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]] || die "nsh.json needs a numeric x.y.z version"
MAJOR=${BASH_REMATCH[1]} MINOR=${BASH_REMATCH[2]} PATCH=${BASH_REMATCH[3]}
BUILD=$(git -C "$ROOT" rev-list --count HEAD)

case "$REF" in
    refs/tags/v*)
        TAG=${REF#refs/tags/}
        [[ $TAG == "v$VERSION" ]] || die "tag $TAG does not match nsh.json's version ($VERSION)"
        CHANNEL=stable ;;
    refs/heads/main)
        if git -C "$ROOT" rev-parse -q --verify "refs/tags/v$VERSION" >/dev/null; then
            PATCH=$((PATCH + 1))
        fi
        VERSION="$MAJOR.$MINOR.$PATCH-dev.$BUILD"
        TAG=dev
        CHANNEL=dev ;;
    *) die "no release channel for $REF (refs/tags/vX.Y.Z or refs/heads/main)" ;;
esac
printf 'channel=%s\nversion=%s\nbuild=%s\ntag=%s\n' "$CHANNEL" "$VERSION" "$BUILD" "$TAG"
