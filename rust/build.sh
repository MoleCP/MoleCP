#!/bin/zsh
# Builds the Rust + Tauri app (ADR 0028) into rust/release/ (and the macOS app into rust/dist/).
#   rust/build.sh              full build: every platform this machine can build, plus the user guide PDF and
#                              SHA256SUMS – on a Mac: macOS universal ZIP + Linux amd64 and arm64; on Linux: Linux
#                              amd64 and arm64. A foreign Linux architecture runs emulated in Docker and is skipped
#                              (with a hint) when Docker cannot emulate it.
#   rust/build.sh --macos      macOS only: universal "MoleCP.app" (arm64 + x86_64) → rust/dist/, ZIP → rust/release/
#   rust/build.sh --linux      Linux only: .deb + AppImage per architecture → rust/release/ (via docker/linux.sh)
#                              MOLECP_LINUX_PLATFORM=amd64|arm64 → only that architecture
#   rust/build.sh --windows    reserved – Windows is prepared but not built yet (ADR 0028)
#   rust/build.sh --native     for installing on this machine only (never share it): thin LTO, own target dir.
#                              Mac: this Mac's architecture (≈1 min instead of ≈5 once its cache is warm) →
#                              rust/dist/MoleCP.app, no disk image. Linux: Docker's own architecture (or
#                              MOLECP_LINUX_PLATFORM), AppImage only → rust/dist/MoleCP_<version>_<arch>.AppImage, no .deb.
#                              With --macos / --linux: that platform only (e.g. --native --linux on a Mac).
#   --keep-build               keep rust/ui/node_modules (~100 MB, the project lives in a synced folder) – removed otherwise
#   MOLECP_BUILD_TIME="YYYY-MM-DD HH:MM"   build time in UTC shown in Settings → Version (default: now)
# --macos and --linux can be combined. Unknown options exit with code 2.
# Helpers (molecp-askpass, molecp-cli) are bundled next to the app binary (Contents/MacOS) and signed with it.
# Nothing is installed – see .ai/rules/10-workflow.md (quit the app, replace it, start it in the background).
set -euo pipefail
HERE="${0:A:h}"
cd "$HERE"
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

MACOS=0; LINUX=0; WINDOWS=0; NATIVE=0; KEEP_BUILD=0
for arg in "$@"; do
    case "$arg" in
        --macos) MACOS=1 ;;
        --linux) LINUX=1 ;;
        --windows) WINDOWS=1 ;;
        --native) NATIVE=1 ;;
        --keep-build) KEEP_BUILD=1 ;;
        -h|--help) sed -n '2,20p' "$HERE/build.sh"; exit 0 ;;
        *) echo "Unknown option $arg (see rust/build.sh --help)"; exit 2 ;;
    esac
done
ON_MAC=0; [[ "$(uname)" == Darwin ]] && ON_MAC=1
# --native alone = this machine's own platform (a native build is never a full build).
if (( NATIVE && ! MACOS && ! LINUX && ! WINDOWS )); then
    if (( ON_MAC )); then MACOS=1; else LINUX=1; fi
fi
FULL=0
(( MACOS || LINUX || WINDOWS )) || FULL=1

if (( WINDOWS )); then
    echo "Windows builds are prepared but not available yet (ADR 0028)."
    exit 1
fi
if (( MACOS && ! ON_MAC )); then
    echo "macOS builds need a Mac (Xcode Command Line Tools: codesign, lipo)."
    exit 1
fi
if (( FULL )); then
    (( ON_MAC )) && MACOS=1
    LINUX=1
fi
# Settings → Version – the same for every platform of one run. The release workflow (.github/workflows/release.yml)
# hands in one time for its macOS and Linux jobs, which run on different machines.
# Always UTC, labelled as such (user, 2026-11-28): builds from the Mac, the Docker container (UTC clock) and GitHub's
# runners showed different local times for the same evening before.
BUILD_TIME="${MOLECP_BUILD_TIME:-$(date -u '+%Y-%m-%d %H:%M')}"
[[ "$BUILD_TIME" == [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]\ [0-9][0-9]:[0-9][0-9] ]] \
    || { echo "MOLECP_BUILD_TIME: expected YYYY-MM-DD HH:MM (UTC)"; exit 2; }
BUILD_TIME+=" UTC"   # the text the app shows
mkdir -p release
# A full build starts from an empty release folder: a skipped platform must not leave an old package next to new ones.
(( FULL )) && find release -mindepth 1 -maxdepth 1 -exec rm -rf {} +
SKIPPED=()

# MARK: macOS

build_macos() {
    if (( NATIVE )); then
        # Full LTO with one codegen unit is ~2 min per architecture. Thin LTO on 16 units is much faster and only a
        # little bigger. Own target dir: other profile settings would rebuild all dependencies of the release cache.
        export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/molecp-cargo-native}"
        export CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
        [[ "$(uname -m)" == "arm64" ]] && TARGETS=(aarch64-apple-darwin) || TARGETS=(x86_64-apple-darwin)
        BUNDLE_TARGET="${TARGETS[1]}"
    else
        export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/molecp-cargo}"
        TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
        BUNDLE_TARGET=universal-apple-darwin
    fi
    export MACOSX_DEPLOYMENT_TARGET=14.0
    export MOLECP_BUILD_TIME="$BUILD_TIME"

    # 1. Frontend (npm replaces a symlinked node_modules with a real folder, so it lives in ui/ during the build only)
    (cd ui && npm ci --no-audit --no-fund && npm run build)

    # 2. Helper binaries, universal (Tauri's externalBin expects <name>-universal-apple-darwin)
    for target in "${TARGETS[@]}"; do
        cargo build --release --locked -p molecp-askpass -p molecp-cli --target "$target"
    done
    mkdir -p crates/app/binaries
    for bin in molecp-askpass molecp-cli; do
        # tauri-build checks the per-architecture names while compiling each slice, the bundler uses the universal one
        for target in "${TARGETS[@]}"; do
            cp "$CARGO_TARGET_DIR/$target/release/$bin" "crates/app/binaries/$bin-$target"
        done
        (( NATIVE )) || lipo -create -output "crates/app/binaries/$bin-universal-apple-darwin" \
            "$CARGO_TARGET_DIR/aarch64-apple-darwin/release/$bin" "$CARGO_TARGET_DIR/x86_64-apple-darwin/release/$bin"
    done

    # 3. App bundle (ad-hoc signed with hardened runtime by Tauri; helpers are signed inside-out by the bundler)
    (cd crates/app && ../../ui/node_modules/.bin/tauri build --target "$BUNDLE_TARGET" --bundles app \
        --config '{"bundle":{"externalBin":["binaries/molecp-askpass","binaries/molecp-cli"],"macOS":{"signingIdentity":"-","hardenedRuntime":true}}}')

    local app_src="$CARGO_TARGET_DIR/$BUNDLE_TARGET/release/bundle/macos/MoleCP.app"
    rm -rf "dist/MoleCP.app"
    mkdir -p dist
    ditto "$app_src" "dist/MoleCP.app"

    # 4. Checks: signature, architectures, helpers present
    local app="dist/MoleCP.app"
    codesign --verify --strict --deep "$app"
    for bin in MoleCP molecp-askpass molecp-cli; do  # app executable: tauri.macos.conf.json (mainBinaryName)
        [[ -x "$app/Contents/MacOS/$bin" ]] || { echo "missing $bin in the bundle"; exit 1; }
        echo "$bin: $(lipo -archs "$app/Contents/MacOS/$bin")"
    done
    codesign -dv "$app" 2>&1 | grep -E "flags=" || true

    # 5. Disk image for sharing (ADR 0057: one file, drag onto Applications – no ZIP any more) – not for a native
    #    build (one architecture, other optimization). Plain hdiutil, no Finder window layout: Tauri's DMG bundler
    #    scripts the Finder with AppleScript, which hangs on headless CI runners. ditto keeps the signature.
    (( KEEP_BUILD )) || rm -rf ui/node_modules
    if (( NATIVE )); then
        echo "Built $app (native ${TARGETS[1]}, not for sharing – no disk image)"
        return
    fi
    local stage
    stage="$(mktemp -d)"
    trap "rm -rf ${(q)stage}" EXIT   # expanded now: the local is gone when the trap runs
    ditto "$app" "$stage/MoleCP.app"
    ln -s /Applications "$stage/Applications"
    if [[ -n "$(find "$stage" \( -name servers.yaml -o -name connections.yaml \) -print)" ]]; then
        echo "connections file in the app bundle"; exit 1
    fi
    rm -f release/MoleCP.dmg release/MoleCP.zip
    hdiutil create -volname MoleCP -srcfolder "$stage" -fs HFS+ -format UDZO -ov release/MoleCP.dmg
    hdiutil verify release/MoleCP.dmg
    rm -rf "$stage"
    echo "Built $app and release/MoleCP.dmg"
}

# MARK: Linux

# Docker's name of this machine's architecture (amd64 / arm64).
docker_arch() {
    case "$(docker info --format '{{.Architecture}}' 2>/dev/null)" in
        x86_64|amd64) echo amd64 ;;
        aarch64|arm64) echo arm64 ;;
        *) echo unknown ;;
    esac
}

# One architecture in the build container. The host's own architecture uses the plain image and volumes (warm
# cache); a foreign one gets MOLECP_LINUX_PLATFORM (own image/volumes `…-<arch>`, emulated – slow).
build_linux_arch() {
    local arch="$1" host="$2"
    local -a platform_env=()
    [[ "$arch" == "$host" ]] || platform_env=(MOLECP_LINUX_PLATFORM="$arch")
    local appimage_arch=amd64; [[ "$arch" == amd64 ]] || appimage_arch=aarch64
    # Old packages of this architecture would sit next to the new ones (file names carry the version only).
    # A native build goes to dist/ instead (not for sharing) and leaves release/ alone.
    if (( NATIVE )); then rm -f dist/*_${appimage_arch}.AppImage(N)
    elif [[ "$arch" == amd64 ]]; then rm -f release/*_amd64.deb(N) release/*_amd64.AppImage(N)
    else rm -f release/*_arm64.deb(N) release/*_aarch64.AppImage(N); fi
    # The frontend is built from a copy inside the container: ui/node_modules may be a symlink to the Mac's cache and
    # must not be replaced by Linux packages in the synced project folder.
    # The build time is handed in as $1 – one value for every platform of the run; $4 = 1 for a native build.
    env "${platform_env[@]}" docker/linux.sh sh -c '
        set -e
        bundles=deb,appimage out=/src/rust/release
        if [ "$4" = 1 ]; then
            # Like the native macOS build: thin LTO on 16 units instead of fat LTO on one (much faster, a little
            # bigger), own target dir inside the volume – other profile settings would rebuild every dependency of
            # the release cache. AppImage only: the dev machine runs ~/Applications/MoleCP.AppImage.
            export CARGO_TARGET_DIR=/target/native CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
            bundles=appimage out=/src/rust/dist
        fi
        rm -rf /tmp/ui && mkdir -p /tmp/ui && tar -C ui --exclude node_modules --exclude dist -cf - . | tar -C /tmp/ui -xf -
        (cd /tmp/ui && npm ci --no-audit --no-fund && npm run build)
        export MOLECP_BUILD_TIME="${1:?build time}"
        triple="$(rustc -vV | sed -n "s/^host: //p")"
        cargo build --release --locked -p molecp-askpass -p molecp-cli
        mkdir -p crates/app/binaries
        cp "$CARGO_TARGET_DIR/release/molecp-askpass" "crates/app/binaries/molecp-askpass-$triple"
        cp "$CARGO_TARGET_DIR/release/molecp-cli" "crates/app/binaries/molecp-cli-$triple"
        rm -rf "$CARGO_TARGET_DIR/release/bundle"   # only the packages of this run are copied out
        cd crates/app && APPIMAGE_EXTRACT_AND_RUN=1 /tmp/ui/node_modules/.bin/tauri build --bundles "$bundles" \
            --config "{\"build\":{\"frontendDist\":\"/tmp/ui/dist\"},\"bundle\":{\"externalBin\":[\"binaries/molecp-askpass\",\"binaries/molecp-cli\"]}}"
        # the container runs as root: hand the files to the calling user (on Linux hosts they were root-owned)
        mkdir -p "$out" && chown "$2:$3" "$out" /src/rust/crates/app/binaries/*
        for f in "$CARGO_TARGET_DIR"/release/bundle/deb/*.deb "$CARGO_TARGET_DIR"/release/bundle/appimage/*.AppImage; do
            [ -e "$f" ] || continue
            cp "$f" "$out/" && chown "$2:$3" "$out/${f##*/}"
        done
    ' sh "$BUILD_TIME" "$(id -u)" "$(id -g)" "$NATIVE"
    if (( NATIVE )); then
        echo "Built Linux $arch AppImage in rust/dist/ (native, not for sharing – no .deb):"
        ls -1 dist/*_${appimage_arch}.AppImage
    else
        echo "Built Linux $arch packages in rust/release/"
    fi
}

build_linux() {
    local host; host="$(docker_arch)"
    [[ "$host" != unknown ]] || { echo "Docker is not running (Linux packages are built in a container)."; exit 1; }
    local -a arches
    if [[ -n "${MOLECP_LINUX_PLATFORM:-}" ]]; then
        [[ "$MOLECP_LINUX_PLATFORM" == (amd64|arm64) ]] || { echo "MOLECP_LINUX_PLATFORM: amd64 or arm64"; exit 2; }
        arches=("$MOLECP_LINUX_PLATFORM")
    elif (( NATIVE )); then
        arches=("$host")   # a native build never emulates the other architecture
    else
        local other=amd64
        [[ "$host" == amd64 ]] && other=arm64
        arches=("$host" "$other")
    fi
    for arch in "${arches[@]}"; do
        if [[ "$arch" != "$host" ]] && ! docker run --rm --platform "linux/$arch" ubuntu:24.04 true >/dev/null 2>&1; then
            local hint="Docker cannot run linux/$arch containers here"
            (( ON_MAC )) || hint+=" – install QEMU user emulation (Arch: qemu-user-static qemu-user-static-binfmt, Debian/Ubuntu: qemu-user-static), then restart Docker"
            if [[ -n "${MOLECP_LINUX_PLATFORM:-}" ]]; then echo "$hint"; exit 1; fi
            echo "Skipping Linux $arch: $hint"
            SKIPPED+=("Linux $arch")
            continue
        fi
        build_linux_arch "$arch" "$host"
    done
}

# MARK: Run

(( MACOS )) && build_macos
(( LINUX )) && build_linux
(( FULL && ! ON_MAC )) && SKIPPED+=("macOS (needs a Mac)")

if (( FULL )); then
    # The user guide ships with every release (rendered separately: docs/guide/render.sh).
    cp ../docs/MoleCP-User-Guide.pdf release/
fi
# Checksums of everything in rust/release/ (also after a partial build – the file lists what is there now).
(
    cd release
    files=(*(N.))
    files=(${files:#SHA256SUMS})
    if (( ${#files} )); then
        if (( $+commands[sha256sum] )); then sha256sum "${files[@]}" > SHA256SUMS
        else shasum -a 256 "${files[@]}" > SHA256SUMS; fi
    fi
)
echo
echo "rust/release/:"
ls -1 release
(( ${#SKIPPED} )) && echo "Skipped: ${(j:, :)SKIPPED}"
exit 0
