#!/usr/bin/env bash
# Frame macOS screenshots for the README: rounded corners and a soft
# shadow on a transparent background (BG sets a color instead).
#
#   scripts/frame-screenshot.sh [options] OUT.png IN.png [IN2.png]
#
# IN is a window-only capture (⌘⇧4, Space, Option-click: no system shadow),
# or with --panel a capture around the tray panel. Its corners are cut to
# the window's radius; whatever backdrop shows there is dropped.
#
# With IN2 the two shots go in one picture:
#   --overlap   IN in front at the bottom left, IN2 behind at the top right
#               (default; for light + dark windows)
#   --side      side by side, IN on the left (for light + dark panels)
#   --split     one window cut on a diagonal: IN on the left, IN2 on the
#               right (two captures of the same window, same size)
#
#   --panel        IN is a tray-panel capture: crop to the panel first
#   --canvas WxH   center on a fixed-size background (to match other shots)
#
# Environment: PAD (margin, px), BG (background color, default none),
# RADIUS (corners, px).
# Needs ImageMagick 7 (`magick`).
set -euo pipefail

PAD=${PAD:-80}
BG=${BG:-none}
SHADOW='#000000'

panel=0 layout=overlap canvas=
while [[ $# -gt 0 && $1 == --* ]]; do
    case $1 in
        --panel) panel=1 ;;
        --overlap) layout=overlap ;;
        --side) layout=side ;;
        --split) layout=split ;;
        --canvas) canvas=$2; shift ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done
[[ $# -eq 2 || $# -eq 3 ]] || { echo "usage: $0 [--panel] [--overlap|--side] [--canvas WxH] OUT IN [IN2]" >&2; exit 2; }
command -v magick >/dev/null || { echo "magick (ImageMagick 7) not found" >&2; exit 1; }
out=$1; shift

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

size() { magick "$1" -format '%w %h\n' info:; }

# Crop a panel capture to the panel, border included. A dark capture has a
# black surround; a light one a gray desktop (and menu bar) around the
# brighter panel, whose 1px border sits just outside its fill.
crop_panel() {
    local in=$1 out=$2 dark w h x y
    dark=$(magick "$in" -format '%[fx:p{0,0}.intensity < 0.05 ? 1 : 0]\n' info:)
    if [[ $dark == 1 ]]; then
        magick "$in" -fuzz 4% -trim +repage "$out"
    else
        read -r w h x y < <(magick "$in" -colorspace gray -threshold 88% -trim \
            -format '%w %h %X %Y\n' info: | tr -d '+')
        magick "$in" -crop "$((w + 2))x$((h + 2))+$((x - 1))+$((y - 1))" +repage "$out"
    fi
}

# Cut rounded corners, then add the soft shadow. The result keeps the
# shadow's page offset, so a shot is placed by its own origin.
prepare() {
    local in=$1 out=$2 r=$3 w h
    read -r w h < <(size "$in")
    magick "$in" -alpha set \
        \( +clone -alpha off -fill black -colorize 100 -fill white \
           -draw "roundrectangle 0,0,$((w - 1)),$((h - 1)),$r,$r" \) \
        -alpha off -compose CopyOpacity -composite -compose Over \
        \( +clone -background "$SHADOW" -shadow 30x22+0+16 \) +swap \
        -background none -layers merge "$out"
}

# --split: join the two captures into one window before framing it.
if [[ $layout == split && $# -eq 2 ]]; then
    read -r w h < <(size "$1")
    read -r w2 h2 < <(size "$2")
    [[ $w == "$w2" && $h == "$h2" ]] || { echo "--split needs two captures of the same size" >&2; exit 2; }
    top=$((w * 58 / 100)) bottom=$((w * 42 / 100))
    magick "$2" "$1" \
        \( -size "${w}x${h}" xc:black -fill white \
           -draw "polygon 0,0 $top,0 $bottom,$((h - 1)) 0,$((h - 1))" \) \
        -alpha off -compose Over -composite "$tmp/split.png"
    set -- "$tmp/split.png"
fi

radius=${RADIUS:-30}
shots=()
for i in "$@"; do
    n=${#shots[@]}
    src=$i
    if [[ $panel == 1 ]]; then
        crop_panel "$i" "$tmp/crop$n.png"
        src=$tmp/crop$n.png
        radius=18
    fi
    read -r w h < <(size "$src")
    prepare "$src" "$tmp/shot$n.png" "$radius"
    shots+=("$tmp/shot$n.png:$w:$h")
done

IFS=: read -r a aw ah <<<"${shots[0]}"
if [[ ${#shots[@]} == 1 ]]; then
    magick "$a" -background none -layers merge +repage "$tmp/combo.png"
else
    IFS=: read -r b bw bh <<<"${shots[1]}"
    if [[ $layout == overlap ]]; then
        dx=$((aw * 22 / 100)) dy=$((ah * 16 / 100))
        magick -background none \
            \( "$b" -repage "+${dx}+0!" \) \
            \( "$a" -repage "+0+${dy}!" \) \
            -layers merge +repage "$tmp/combo.png"
    else
        gap=$((PAD / 2))
        magick -background none \
            \( "$a" -repage "+0+0!" \) \
            \( "$b" -repage "+$((aw + gap))+0!" \) \
            -layers merge +repage "$tmp/combo.png"
    fi
fi

read -r cw ch < <(size "$tmp/combo.png")
if [[ -n $canvas ]]; then
    geometry=$canvas
else
    geometry=$((cw + 2 * PAD))x$((ch + 2 * PAD))
fi

magick -size "$geometry" "xc:$BG" \
    "$tmp/combo.png" -gravity center -geometry +0+8 -composite \
    -strip -define png:compression-level=9 "$out"
