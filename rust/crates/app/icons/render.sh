#!/bin/zsh
# Renders the icons (headless Google Chrome for the SVGs, ImageMagick/sips/iconutil for the rest).
#   rust/crates/app/icons/render.sh          everything (macOS: needs Chrome, sips, iconutil, ImageMagick)
#   rust/crates/app/icons/render.sh --tray   only the tray icons below (ImageMagick with librsvg – Linux too; the
#                                            Linux tray starts from the committed icon.png)
# app-icon.svg → app icons: macOS icon.icns at 824/1024 with transparent margin (Apple's icon grid);
#   PNGs/ICO (Linux, Windows, Tauri window icon): full bleed. The mole is bigger than in logo.svg and has no name –
#   the full artwork was hard to recognize at Dock/taskbar sizes.
# logo.svg → copied to ui/src/assets (shown in Settings → General).
# tray-linux/{idle,active,touch,failed}[-mcp]-{22,32,64}.png: the app icon (with its tile) plus the state badges of
#   tray-linux.svg (colored SNI icons); "-mcp" adds the MCP badge bottom left (an assistant's call runs).
# tray/{outage,locked}.png: own drawings from tray-mac-states.svg (Monitor outages, a tunnel waits for the unlock).
# tray/{idle,active,outage}-mcp.png: the macOS templates tray/{idle,active}.png (from SF Symbols, Apple platforms only – not
#   rendered here) and outage.png with the MCP sparkle of tray-mac-mcp.svg cut into the bottom left corner.
set -euo pipefail
cd "${0:A:h}"
TRAY_ONLY=0
for arg in "$@"; do
    case "$arg" in
        --tray) TRAY_ONLY=1 ;;
        *) echo "Unknown option: $arg (use --tray or nothing)"; exit 2 ;;
    esac
done
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT

render_tray() {
    mkdir -p tray-linux
    magick icon.png -resize 256x256 "$TMP/tray-base.png"
    local state mcp s
    for state in idle active touch failed; do
        for mcp in "" "-mcp"; do
            # a badge is shown by dropping its display="none" (idle without MCP: no badge, the plain app icon)
            local edits=(-e "s/class=\"badge-$state\" display=\"none\"/class=\"badge-$state\"/"
                -e 's/width="100%" height="100%"/width="256" height="256"/')
            [[ -n "$mcp" ]] && edits+=(-e 's/class="badge-mcp" display="none"/class="badge-mcp"/')
            sed "${edits[@]}" tray-linux.svg > "$TMP/tray-$state$mcp.svg"
            magick -background none "$TMP/tray-$state$mcp.svg" "$TMP/tray-$state$mcp.png"
            magick "$TMP/tray-base.png" "$TMP/tray-$state$mcp.png" -composite "$TMP/tray-$state$mcp-full.png"
            for s in 22 32 64; do
                magick "$TMP/tray-$state$mcp-full.png" -resize "${s}x${s}" -strip "PNG32:tray-linux/$state$mcp-$s.png"
            done
        done
    done
    for state in outage locked; do
        sed "s/class=\"$state\" display=\"none\"/class=\"$state\"/" tray-mac-states.svg > "$TMP/mac-$state.svg"
        magick -background none "$TMP/mac-$state.svg" -strip "PNG32:tray/$state.png"
    done
    sed 's/class="cut" display="none"/class="cut"/' tray-mac-mcp.svg > "$TMP/mac-cut.svg"
    sed 's/class="mark" display="none"/class="mark"/' tray-mac-mcp.svg > "$TMP/mac-mark.svg"
    for state in idle active outage; do
        magick "tray/$state.png" \( -background none "$TMP/mac-cut.svg" \) -compose DstOut -composite \
            \( -background none "$TMP/mac-mark.svg" \) -compose Over -composite -strip "PNG32:tray/$state-mcp.png"
    done
}
if (( TRAY_ONLY )); then
    render_tray
    echo "Rendered the tray icons from tray-linux.svg, tray-mac-mcp.svg, tray-mac-states.svg"
    exit 0
fi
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

render_tray
echo "Rendered icons from app-icon.svg, tray-linux.svg, tray-mac-mcp.svg"
