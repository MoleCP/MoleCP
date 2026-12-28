#!/bin/zsh
# Builds the Rust + Tauri app (ADR 0028) into rust/release/ (and the macOS app into rust/dist/).
#   rust/build.sh              full build: every platform this machine can build, plus SHA256SUMS –
#                              on a Mac: macOS universal ZIP + Linux amd64 and arm64; on Linux: Linux
#                              amd64 and arm64. A foreign Linux architecture runs emulated in Docker and is skipped
#                              (with a hint) when Docker cannot emulate it.
#   rust/build.sh --macos      macOS only: universal "MoleCP.app" (arm64 + x86_64) → rust/dist/, ZIP → rust/release/
#   rust/build.sh --linux      Linux only: .deb + AppImage per architecture → rust/release/ (via docker/linux.sh)
#                              MOLECP_LINUX_PLATFORM=amd64|arm64 → only that architecture
#   rust/build.sh --windows    Windows x64 (ADR 0064): per-user NSIS installer → rust/release/, cross-built in the Linux
#                              build container (MinGW + NSIS; Docker on the Mac or Linux) – not part of a full build yet
#   rust/build.sh --native     macOS, for installing on this Mac only: this Mac's architecture, thin LTO, own target
#                              dir (≈1 min instead of ≈5 once its cache is warm) → rust/dist/, no ZIP (never share it)
#   --keep-build               keep rust/ui/node_modules (~100 MB, the project lives in a synced folder) – removed otherwise
#   --clean                    macOS: empty the build cache first (cargo clean of this variant) – everything is compiled again
#   MOLECP_BUILD_TIME="YYYY-MM-DD HH:MM"   build time in UTC shown in Settings → Version (default: now)
#   MOLECP_UPDATE_CHECK=off   app without the check for new versions, for organizations that hand out their own builds
#                             (default: on – ADR 0057 addendum)
# --macos, --linux and --windows can be combined. Unknown options exit with code 2.
# Helpers (molecp-askpass, molecp-cli) are bundled next to the app binary (Contents/MacOS) and signed with it.
# Nothing is installed – see .ai/rules/10-workflow.md (quit the app, replace it, start it in the background).
set -euo pipefail
HERE="${0:A:h}"
cd "$HERE"
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

MACOS=0; LINUX=0; WINDOWS=0; NATIVE=0; KEEP_BUILD=0; CLEAN=0
for arg in "$@"; do
    case "$arg" in
        --macos) MACOS=1 ;;
        --linux) LINUX=1 ;;
        --windows) WINDOWS=1 ;;
        --native) NATIVE=1; MACOS=1 ;;
        --keep-build) KEEP_BUILD=1 ;;
        --clean) CLEAN=1 ;;
        -h|--help) sed -n '2,21p' "$HERE/build.sh"; exit 0 ;;
        *) echo "Unknown option $arg (see rust/build.sh --help)"; exit 2 ;;
    esac
done
FULL=0
(( MACOS || LINUX || WINDOWS )) || FULL=1
ON_MAC=0; [[ "$(uname)" == Darwin ]] && ON_MAC=1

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
# Checked here as well as in crates/app/build.rs: a typo stops before anything is built.
UPDATE_CHECK="${MOLECP_UPDATE_CHECK:-on}"
[[ "$UPDATE_CHECK" == (on|off) ]] || { echo "MOLECP_UPDATE_CHECK: on or off"; exit 2; }
[[ "$UPDATE_CHECK" == on ]] || echo "Building without the update check (MOLECP_UPDATE_CHECK=off)"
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
    export MOLECP_BUILD_TIME="$BUILD_TIME" MOLECP_UPDATE_CHECK="$UPDATE_CHECK"
    if (( CLEAN )); then cargo clean; fi   # only the build cache of this variant (CARGO_TARGET_DIR)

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
    # Old packages of this architecture would sit next to the new ones (file names carry the version only).
    if [[ "$arch" == amd64 ]]; then rm -f release/*_amd64.deb(N) release/*_amd64.AppImage(N)
    else rm -f release/*_arm64.deb(N) release/*_aarch64.AppImage(N); fi
    # The frontend is built from a copy inside the container: ui/node_modules may be a symlink to the Mac's cache and
    # must not be replaced by Linux packages in the synced project folder.
    # The build time ($1) and the update check switch ($4) are handed in – one value for every platform of the run.
    env "${platform_env[@]}" docker/linux.sh sh -c '
        set -e
        rm -rf /tmp/ui && mkdir -p /tmp/ui && tar -C ui --exclude node_modules --exclude dist -cf - . | tar -C /tmp/ui -xf -
        (cd /tmp/ui && npm ci --no-audit --no-fund && npm run build)
        export MOLECP_BUILD_TIME="${1:?build time}" MOLECP_UPDATE_CHECK="${4:?update check}"
        triple="$(rustc -vV | sed -n "s/^host: //p")"
        cargo build --release --locked -p molecp-askpass -p molecp-cli
        mkdir -p crates/app/binaries
        cp /target/release/molecp-askpass "crates/app/binaries/molecp-askpass-$triple"
        cp /target/release/molecp-cli "crates/app/binaries/molecp-cli-$triple"
        cd crates/app && APPIMAGE_EXTRACT_AND_RUN=1 /tmp/ui/node_modules/.bin/tauri build --bundles deb,appimage \
            --config "{\"build\":{\"frontendDist\":\"/tmp/ui/dist\"},\"bundle\":{\"externalBin\":[\"binaries/molecp-askpass\",\"binaries/molecp-cli\"]}}"
        mkdir -p /src/rust/release && cp /target/release/bundle/deb/*.deb /target/release/bundle/appimage/*.AppImage /src/rust/release/
        # the container runs as root: hand the files to the calling user (on Linux hosts they were root-owned)
        chown "$2:$3" /src/rust/release/*.deb /src/rust/release/*.AppImage /src/rust/crates/app/binaries/*
    ' sh "$BUILD_TIME" "$(id -u)" "$(id -g)" "$UPDATE_CHECK"
    echo "Built Linux $arch packages in rust/release/"
}

build_linux() {
    local host; host="$(docker_arch)"
    [[ "$host" != unknown ]] || { echo "Docker is not running (Linux packages are built in a container)."; exit 1; }
    local -a arches
    if [[ -n "${MOLECP_LINUX_PLATFORM:-}" ]]; then
        [[ "$MOLECP_LINUX_PLATFORM" == (amd64|arm64) ]] || { echo "MOLECP_LINUX_PLATFORM: amd64 or arm64"; exit 2; }
        arches=("$MOLECP_LINUX_PLATFORM")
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

# MARK: Windows

# x64 in the Linux build container (ADR 0064): the GNU target (MinGW links it; MSVC would need Microsoft's SDK
# downloaded into the build) and Tauri's NSIS bundler with the system makensis. The installer is per user (no admin,
# `tauri.windows.conf.json`); WebView2 is installed by its bootstrapper when missing.
build_windows() {
    [[ "$(docker_arch)" != unknown ]] || { echo "Docker is not running (Windows packages are built in a container)."; exit 1; }
    rm -f release/*-setup.exe(N)
    docker/linux.sh sh -c '
        set -e
        rm -rf /tmp/ui && mkdir -p /tmp/ui && tar -C ui --exclude node_modules --exclude dist -cf - . | tar -C /tmp/ui -xf -
        (cd /tmp/ui && npm ci --no-audit --no-fund && npm run build)
        export MOLECP_BUILD_TIME="${1:?build time}" MOLECP_UPDATE_CHECK="${4:?update check}"
        target=x86_64-pc-windows-gnu
        cargo build --release --locked -p molecp-askpass -p molecp-cli --target "$target"
        mkdir -p crates/app/binaries
        cp "/target/$target/release/molecp-askpass.exe" "crates/app/binaries/molecp-askpass-$target.exe"
        cp "/target/$target/release/molecp-cli.exe" "crates/app/binaries/molecp-cli-$target.exe"
        cd crates/app && /tmp/ui/node_modules/.bin/tauri build --target "$target" --bundles nsis \
            --config "{\"build\":{\"frontendDist\":\"/tmp/ui/dist\"},\"bundle\":{\"externalBin\":[\"binaries/molecp-askpass\",\"binaries/molecp-cli\"]}}"
        mkdir -p /src/rust/release && cp /target/$target/release/bundle/nsis/*-setup.exe /src/rust/release/
        chown "$2:$3" /src/rust/release/*-setup.exe /src/rust/crates/app/binaries/*
    ' sh "$BUILD_TIME" "$(id -u)" "$(id -g)" "$UPDATE_CHECK"
    echo "Built the Windows x64 installer in rust/release/"
}

# MARK: Run

(( MACOS )) && build_macos
(( LINUX )) && build_linux
(( WINDOWS )) && build_windows
(( FULL && ! ON_MAC )) && SKIPPED+=("macOS (needs a Mac)")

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
