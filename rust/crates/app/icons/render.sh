#!/bin/zsh
# Renders the icons (headless Google Chrome for the SVGs, ImageMagick/sips/iconutil for the rest).
#   rust/crates/app/icons/render.sh
# app-icon.svg → app icons: macOS icon.icns at 824/1024 with transparent margin (Apple's icon grid);
#   PNGs/ICO (Linux, Windows, Tauri window icon): full bleed. The mole is bigger than in logo.svg and has no name –
#   the full artwork was hard to recognize at Dock/taskbar sizes.
# logo.svg → copied to ui/src/assets (shown in Settings → General).
# tray-linux/{idle,active,touch}-{22,32,64}.png: the app icon (with its tile) plus the state badges of tray-linux.svg
#   (colored SNI icons; the macOS tray/ are template images from SF Symbols, Apple platforms only).
set -euo pipefail
cd "${0:A:h}"
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
cp app-icon.svg "$TMP/"
cp logo.svg ../../../ui/src/assets/logo.svg

render() { # <name> <size of the logo inside the 1024 canvas>
    local off=$(( (1024 - $2) / 2 ))
    print -r -- "<!doctype html><html><body style=\"margin:0;background:transparent\"><img src=\"app-icon.svg\" \
style=\"position:absolute;left:${off}px;top:${off}px;width:$2px;height:$2px\"></body></html>" > "$TMP/$1.html"
    "$CHROME" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
        --default-background-color=00000000 --window-size=1024,1024 --screenshot="$TMP/$1.png" \
        "file://$TMP/$1.html" >/dev/null 2>&1
    [[ -s "$TMP/$1.png" ]] || { echo "rendering $1 failed"; exit 1; }
}
render full 1024
render mac 824

cp "$TMP/full.png" icon.png
for s in 32 64 128; do sips -z $s $s "$TMP/full.png" --out "${s}x${s}.png" >/dev/null; done
sips -z 256 256 "$TMP/full.png" --out 128x128@2x.png >/dev/null
magick "$TMP/full.png" -define icon:auto-resize=256,128,64,48,32,16 icon.ico

ICONSET="$TMP/icon.iconset"; mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
    sips -z $s $s "$TMP/mac.png" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
    sips -z $((s * 2)) $((s * 2)) "$TMP/mac.png" --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o icon.icns

mkdir -p tray-linux
magick "$TMP/full.png" -resize 256x256 "$TMP/tray-base.png"
for state in idle active touch; do
    # the badge of a state is shown by dropping its display="none" (idle: no badge, the plain app icon)
    sed "s/class=\"badge-$state\" display=\"none\"/class=\"badge-$state\"/" tray-linux.svg > "$TMP/tray-$state.svg"
    print -r -- "<!doctype html><html><body style=\"margin:0;background:transparent\"><img src=\"tray-$state.svg\" \
style=\"width:256px;height:256px\"></body></html>" > "$TMP/tray-$state.html"
    "$CHROME" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
        --default-background-color=00000000 --window-size=256,256 --screenshot="$TMP/tray-$state.png" \
        "file://$TMP/tray-$state.html" >/dev/null 2>&1
    [[ -s "$TMP/tray-$state.png" ]] || { echo "rendering tray-$state failed"; exit 1; }
    magick "$TMP/tray-base.png" "$TMP/tray-$state.png" -composite "$TMP/tray-$state-full.png"
    for s in 22 32 64; do magick "$TMP/tray-$state-full.png" -resize "${s}x${s}" -strip "PNG32:tray-linux/$state-$s.png"; done
done
echo "Rendered icons from app-icon.svg, tray-linux.svg"
