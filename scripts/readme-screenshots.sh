#!/usr/bin/env bash
# Retake the README's pictures (docs/screenshots/) in one go: macOS only.
#
#   scripts/readme-screenshots.sh [SNAPSHOT]
#
# The app runs on the in-memory demo monitor, which starts from SNAPSHOT: a state read from a real
# monitor (default: research/snapshots/x24-presence-all-restored). No monitor is read or written.
# Needs nsh, ImageMagick 7 (`magick`) and research/.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
snapshot=${1:-$root/research/snapshots/x24-presence-all-restored}
# Without these files the app would have no demo monitor to show.
for part in values status; do
    [[ -f $snapshot-$part.txt ]] || { echo "no $snapshot-$part.txt" >&2; exit 1; }
done
shots=$root/crates/moncontrol-app/.nsh/out/readme
out=$root/docs/screenshots
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

rm -rf "$shots"
mkdir -p "$shots"
(cd "$root/crates/moncontrol-app" &&
    MONCONTROL_DEMO_SNAPSHOT=$snapshot nsh test --target macos --filter "readme ") 2>&1 | tee "$tmp/log"

# Cut a little inside the window's own corners, whose edge is dark in these captures.
frame() { RADIUS=${RADIUS:-36} "$root/scripts/frame-screenshot.sh" "$@"; }
for locale in en-US zh-CN; do
    suffix=
    [[ $locale == zh-CN ]] && suffix=-zh
    frame --split "$out/overview$suffix.png" "$shots/$locale-light-dashboard.png" "$shots/$locale-dark-dashboard.png"
    frame "$out/ai-navigator$suffix.png" "$shots/$locale-light-ai.png"
    frame "$out/gaming$suffix.png" "$shots/$locale-light-gaming.png"
    frame "$out/modes$suffix.png" "$shots/$locale-light-modes.png"
    # The gallery draws the tray panel at its real size; cut it out (points to 2x pixels).
    crop=$(awk -v name="$locale-light" '{ for (i = 1; i < NF; i++) if ($i == "readme-tray" && $(i + 1) == name)
        printf "%dx%d+%d+%d", $(i + 4) * 2, $(i + 5) * 2, $(i + 2) * 2, $(i + 3) * 2 }' "$tmp/log")
    [[ -n $crop ]] || { echo "no tray panel position for $locale" >&2; exit 1; }
    magick "$shots/$locale-light-gallery.png" -crop "$crop" +repage "$tmp/tray.png"
    RADIUS=20 frame "$out/tray$suffix.png" "$tmp/tray.png"
done
