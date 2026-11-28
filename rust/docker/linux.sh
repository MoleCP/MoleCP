#!/bin/zsh
# Runs a command in the Linux build container (Docker), e.g.:
#   rust/docker/linux.sh cargo test --workspace
#   rust/docker/linux.sh cargo build -p molecp-app
# The project is mounted read-write at /src; build output stays in the Docker volume molecp-linux-target.
#   MOLECP_LINUX_PLATFORM=amd64 rust/docker/linux.sh …   x86_64 container on an Apple Silicon Mac (emulated – slow,
#                                                       but CachyOS / most Linux desktops are x86_64)
set -euo pipefail
HERE="${0:A:h}"            # resolve before cd – a relative $0 would resolve against the new folder
PROJECT="${HERE:h:h}"
cd "$HERE"
PLATFORM="${MOLECP_LINUX_PLATFORM:-}"
platform_args=()
suffix=""
if [[ -n "$PLATFORM" ]]; then
    [[ "$PLATFORM" == (amd64|arm64) ]] || { echo "MOLECP_LINUX_PLATFORM: amd64 or arm64"; exit 2; }
    platform_args=(--platform "linux/$PLATFORM")
    suffix="-$PLATFORM"       # own image and volumes – never mix the architectures' build output
fi
docker build -q "${platform_args[@]}" -t "molecp-linux-dev$suffix" -f linux-dev.Dockerfile . >/dev/null
exec docker run --rm "${platform_args[@]}" -v "$PROJECT:/src" -v "molecp-linux-target$suffix:/target" \
    -v "molecp-linux-cargo$suffix:/root/.cargo/registry" -w /src/rust "molecp-linux-dev$suffix" "$@"
