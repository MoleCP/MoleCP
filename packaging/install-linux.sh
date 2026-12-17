#!/usr/bin/env bash
# Installs or updates the MoleCP AppImage for the current user – any Linux distribution (Arch, CachyOS, Fedora, …),
# no root. It does the steps the guide lists by hand: picks the AppImage for this processor, checks it against the
# release's SHA256SUMS, saves it as ~/Applications/MoleCP.AppImage (the one name "Open at login" and the AI
# assistants' setup store – the version is not part of it), makes it executable and starts it once, which adds
# MoleCP to the start menu. Running it again updates to the newest release.
#
#   curl -fsSL https://github.com/MoleCP/MoleCP/releases/latest/download/install-linux.sh | bash
#   bash install-linux.sh                       newest release from GitHub
#   bash install-linux.sh MoleCP_<v>_amd64.AppImage   a file already downloaded (checked against a SHA256SUMS next to it)
#   bash install-linux.sh --no-start            install only, do not start MoleCP
#
# A running MoleCP is never stopped (quitting drops its tunnels): the file is replaced – the running app keeps the old
# one – and the script says to quit and start it again. bash, not zsh or sh: bash is on every desktop distribution.
# The whole script is one function called on the last line, so a download cut off midway runs nothing.
set -euo pipefail

main() {
    local repo="MoleCP/MoleCP"
    local base="https://github.com/${repo}/releases/latest/download"
    local dir="${HOME:?}/Applications"
    local target="${dir}/MoleCP.AppImage"
    local file="" start=1 current=0

    while (($#)); do
        case "$1" in
            --no-start) start=0 ;;
            -h | --help)
                sed -n '2,15p' "${BASH_SOURCE[0]:-$0}" 2>/dev/null ||
                    echo "Usage: install-linux.sh [MoleCP_<version>_<arch>.AppImage] [--no-start]"
                return 0
                ;;
            -*) fail 2 "Unknown option $1 (see --help)." ;;
            *)
                [[ -z "$file" ]] || fail 2 "Only one AppImage file, please."
                file="$1"
                ;;
        esac
        shift
    done

    [[ "$(uname -s)" == Linux ]] || fail 2 "This script is for Linux. macOS: open the disk image; Windows: run the setup."
    # sudo … | bash would install into root's home – the app runs as the user
    [[ "$(id -u)" != 0 ]] || fail 2 "Run this as your normal user, not as root or with sudo – MoleCP installs for you only."

    local arch
    case "$(uname -m)" in
        x86_64 | amd64) arch=amd64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) fail 1 "MoleCP has no AppImage for this processor ($(uname -m)) – only x86_64 and arm64." ;;
    esac
    need sha256sum

    mkdir -p "$dir"
    # temp file in the target folder: the final mv is a rename, never a copy over a running file
    TMP="$(mktemp "${dir}/.MoleCP.AppImage.XXXXXX")"
    trap 'rm -f "${TMP:-}" "${SUMS:-}"' EXIT

    local name expected
    if [[ -n "$file" ]]; then
        [[ -f "$file" ]] || fail 1 "File not found: $file"
        name="$(basename -- "$file")"
        [[ "$name" == *_"${arch}".AppImage ]] ||
            warn "$name does not look like the AppImage for this processor (expected …_${arch}.AppImage)."
        cp -- "$file" "$TMP"
        local sums
        sums="$(dirname -- "$file")/SHA256SUMS"
        if [[ -f "$sums" ]]; then
            expected="$(checksum_of "$name" <"$sums")"
            [[ -n "$expected" ]] || fail 1 "$sums has no line for $name."
        else
            expected=""
            warn "No SHA256SUMS next to $name – the file is not checked. Download SHA256SUMS of the release to check it."
        fi
    else
        need curl
        echo "Looking up the newest MoleCP release …"
        SUMS="$(mktemp)"
        download "${base}/SHA256SUMS" "$SUMS" --silent
        # the line of this processor's AppImage: "<sha256>  MoleCP_<version>_<arch>.AppImage"
        name="$(sed -n "s/^[0-9a-f]\{64\}  \(MoleCP_[0-9A-Za-z.-]*_${arch}\.AppImage\)\$/\1/p" "$SUMS" | head -n 1)"
        [[ -n "$name" ]] || fail 1 "The newest release has no AppImage for ${arch}."
        expected="$(checksum_of "$name" <"$SUMS")"
        if [[ -f "$target" ]] && [[ "$(sha256sum <"$target" | cut -d' ' -f1)" == "$expected" ]]; then
            echo "MoleCP is up to date: $target is ${name}."
            current=1
        else
            echo "Downloading $name …"
            download "${base}/${name}" "$TMP"
        fi
    fi

    if ((!current)); then
        if [[ -n "$expected" ]]; then
            [[ "$(sha256sum <"$TMP" | cut -d' ' -f1)" == "$expected" ]] ||
                fail 1 "$name does not match its checksum in SHA256SUMS – nothing installed. Download it again."
            echo "Checksum OK."
        fi
        # ELF with the AppImage type 2 magic "AI\x02" at offset 8
        [[ "$(head -c 4 "$TMP" | od -An -c | tr -d ' ')" == '177ELF' &&
            "$(head -c 11 "$TMP" | tail -c 3 | od -An -tx1 | tr -d ' ')" == 414902 ]] ||
            fail 1 "$name is not an AppImage – nothing installed."
        chmod 0755 "$TMP"
        mv -f "$TMP" "$target"
        echo "Installed: $target ($name)"
    fi

    check_fuse

    if pgrep -x -u "$(id -u)" molecp >/dev/null 2>&1; then
        echo
        echo "MoleCP is running. Quit it (tray icon → Quit; this ends its tunnels and mounts) and start it again"
        echo "from the start menu to use the new version."
    elif ((start)); then
        echo "Starting MoleCP – it adds itself to the start menu and opens the setup on the first start."
        if command -v setsid >/dev/null 2>&1; then
            setsid -f "$target" </dev/null >/dev/null 2>&1
        else
            nohup "$target" </dev/null >/dev/null 2>&1 &
        fi
    else
        echo "Start it with: $target  (the first start adds MoleCP to the start menu)"
    fi
    echo
    echo "Updates: MoleCP tells you when a new version is out – run this script again to install it."
    echo "Tools for your connections (ssh, sshfs, database clients): MoleCP → Requirements shows what is missing."
}

fail() {
    local code="$1"
    shift
    printf '\033[31mError:\033[0m %s\n' "$*" >&2
    exit "$code"
}

warn() { printf '\033[33mNote:\033[0m %s\n' "$*" >&2; }

need() { command -v "$1" >/dev/null 2>&1 || fail 1 "$1 is missing – install it with your package manager first."; }

# The checksum of file $1 from a SHA256SUMS text on stdin ("<sha256>  <name>", also "<sha256> *<name>").
checksum_of() {
    local sum rest
    while read -r sum rest; do
        [[ "${rest#\*}" == "$1" ]] && { printf '%s\n' "$sum"; return 0; }
    done
    return 0
}

download() {
    curl -fL --proto '=https' --tlsv1.2 --retry 3 --show-error "${3:---progress-bar}" -o "$2" "$1" ||
        fail 1 "Download failed: $1"
}

# The AppImage runtime is static (no libfuse2 needed) but mounts itself with fusermount3 / fusermount. Without them
# it still starts with --appimage-extract-and-run (slower, unpacks every time).
check_fuse() {
    command -v fusermount3 >/dev/null 2>&1 || command -v fusermount >/dev/null 2>&1 && return 0
    local cmd="your package manager: fuse3"
    if command -v pacman >/dev/null 2>&1; then cmd="sudo pacman -S --needed fuse3"
    elif command -v apt-get >/dev/null 2>&1; then cmd="sudo apt install fuse3"
    elif command -v dnf >/dev/null 2>&1; then cmd="sudo dnf install fuse3"
    elif command -v zypper >/dev/null 2>&1; then cmd="sudo zypper install fuse3"
    fi
    warn "FUSE is missing – AppImages need it to start. Install it with:  $cmd"
    start=0 # main's local (bash scoping): starting would only fail now
}

main "$@"
