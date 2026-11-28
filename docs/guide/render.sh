#!/bin/zsh
# Renders the user guide docs/guide/user-guide.html to docs/MoleCP-User-Guide.pdf with a headless Chromium
# (the same browser rust/crates/app/icons/render.sh uses – no extra tools).
#
#   docs/guide/render.sh
#   MOLECP_CHROME=/usr/bin/brave docs/guide/render.sh   another Chromium (default: Google Chrome on macOS; on Linux
#                                                       the first of google-chrome, chromium, brave found in PATH)
# Brave's --print-to-pdf hangs (Linux, 2026-11-28): with Brave the page is printed over the DevTools protocol instead
# (docs/guide/pdf.mjs – Node on the host, else in the Linux build container rust/docker/linux-dev.Dockerfile).
#
# Screenshots in docs/guide/img come from the mock UI (cd rust/ui && npm run dev) – fake data only, never the team's
# hosts. Retake them when the UI changes (see the end of .ai/prompts/release.md): `node docs/guide/shots.mjs docs/guide/img`
# while the mock UI runs.
set -euo pipefail
HERE="${0:A:h}"   # resolve before any cd – $0 may be relative
cd "$HERE"

CHROME="${MOLECP_CHROME:-}"
if [[ -z "$CHROME" ]]; then
    CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    if [[ ! -x "$CHROME" ]]; then
        for candidate in google-chrome google-chrome-stable chromium chromium-browser brave brave-browser; do
            if (( $+commands[$candidate] )); then CHROME="${commands[$candidate]}"; break; fi
        done
    fi
fi
[[ -x "$CHROME" ]] || { echo "No Chromium browser found (Google Chrome, Chromium, Brave) – set MOLECP_CHROME"; exit 1; }
OUT="${HERE:h}/MoleCP-User-Guide.pdf"
PROFILE="$(mktemp -d)"
trap 'rm -rf "$PROFILE"' EXIT

if [[ "${CHROME:t}" == brave* ]]; then
    TMP_PDF="$PROFILE/guide.pdf"
    "$CHROME" --headless=new --disable-gpu --no-first-run --remote-debugging-port=9333 --remote-allow-origins='*' \
        --user-data-dir="$PROFILE/browser" about:blank >/dev/null 2>&1 &
    BROWSER_PID=$!
    trap 'kill "$BROWSER_PID" 2>/dev/null; rm -rf "$PROFILE"' EXIT
    if (( $+commands[node] )); then
        MOLECP_DEVTOOLS=1 node "$HERE/pdf.mjs" "file://$HERE/user-guide.html" "$TMP_PDF" >/dev/null
    else
        docker run --rm --network host --user "$(id -u):$(id -g)" -v "$HERE:/guide:ro" -v "$PROFILE:/out" \
            molecp-linux-dev node /guide/pdf.mjs "file://$HERE/user-guide.html" /out/guide.pdf >/dev/null
    fi
    [[ -s "$TMP_PDF" ]] || { echo "PDF was not written"; exit 1; }
    mv "$TMP_PDF" "$OUT"
else
    "$CHROME" --headless=new --disable-gpu --user-data-dir="$PROFILE" --no-pdf-header-footer \
        --print-to-pdf="$OUT" "file://$HERE/user-guide.html" >/dev/null 2>&1
fi
[[ -s "$OUT" ]] || { echo "PDF was not written"; exit 1; }
echo "Wrote $OUT"
