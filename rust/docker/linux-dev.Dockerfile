# Linux build/test environment (headless) for the Rust port: compiles all crates incl. the Tauri app and runs the
# tests. GUI, tray, FUSE and security keys need a real Linux desktop (see .ai/plan/2026-11-rust-tauri-rewrite.md).
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential curl ca-certificates pkg-config git \
      libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libssl-dev libxdo-dev libayatana-appindicator3-dev \
      libdbus-1-dev openssh-client openssh-server sshfs fuse3 zsh xz-utils file \
    && rm -rf /var/lib/apt/lists/*
# Node.js 24 LTS (Ubuntu's 18 is too old for Vite 8; bundles npm 11) – official release tarball
RUN arch="$(dpkg --print-architecture | sed 's/amd64/x64/')" \
    && curl -fsSL "https://nodejs.org/dist/v24.24.0/node-v24.24.0-linux-${arch}.tar.xz" | tar -xJ -C /usr/local --strip-components=1
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.94.1 -c clippy,rustfmt
ENV PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=/target
WORKDIR /src/rust
# Windows cross-build (ADR 0064, `build.sh --windows`): MinGW (linker, dlltool, windres) + NSIS for Tauri's installer
RUN apt-get update && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64 binutils-mingw-w64-x86-64 nsis \
    && rm -rf /var/lib/apt/lists/* && rustup target add x86_64-pc-windows-gnu
