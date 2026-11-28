#!/usr/bin/env bash
# Prepares a Linux desktop for testing MoleCP against the Docker test environment: system packages (OpenSSH with
# FIDO, libfido2, sshfs/FUSE, MySQL/MariaDB + PostgreSQL clients, Docker, GStreamer for WebKitGTK), Docker service +
# group, and read-only checks of the desktop (Secret Service, tray host, security key). Nothing is installed or
# changed without asking first (y/N); every sudo command is shown before it runs.
# bash, not zsh: zsh is one of the packages this script installs.
#
#   testenv/setup-linux.sh            interactive setup
#   testenv/setup-linux.sh --check    only show what is missing (changes nothing)
#
# Supported package managers: pacman (Arch, CachyOS, Manjaro), apt (Debian, Ubuntu), dnf (Fedora). Package names for
# apt/dnf differ between releases – a name that does not exist is reported by the package manager, install it by hand.
set -euo pipefail
cd "$(dirname "$0")"

CHECK_ONLY=0
case "${1:-}" in
    --check) CHECK_ONLY=1 ;;
    "") ;;
    -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
    *) echo "Unknown option $1 (see --help)"; exit 2 ;;
esac

if [ "$(uname -s)" != "Linux" ]; then
    echo "This script is for Linux. On macOS: testenv/setup.sh (Homebrew packages: Settings → Requirements)."
    exit 2
fi

bold() { printf '\033[1m%s\033[0m\n' "$*"; }
ok() { printf '  \033[32m✓\033[0m %s\n' "$*"; }
warn() { printf '  \033[33m!\033[0m %s\n' "$*"; }
ask() {
    [ "$CHECK_ONLY" = 1 ] && return 1
    local answer
    read -r -p "$1 [y/N] " answer
    [ "$answer" = "y" ] || [ "$answer" = "Y" ]
}
run() {
    echo "  \$ $*"
    "$@"
}

# ---------------------------------------------------------------- packages
if command -v pacman >/dev/null; then
    PM=pacman
    PACKAGES=(openssh libfido2 sshfs fuse3 fuse2 mariadb-clients postgresql docker docker-compose docker-buildx
        gst-plugins-base gst-plugins-good zsh)
    missing() { pacman -T "${PACKAGES[@]}" 2>/dev/null || true; }
    install() { run sudo pacman -S --needed "$@"; }
elif command -v apt-get >/dev/null; then
    PM=apt
    PACKAGES=(openssh-client libfido2-1 fido2-tools sshfs fuse3 libfuse2t64 default-mysql-client postgresql-client
        docker.io docker-compose-v2 gstreamer1.0-plugins-base gstreamer1.0-plugins-good zsh)
    missing() {
        local p
        for p in "${PACKAGES[@]}"; do
            dpkg-query -W -f='${Status}' "$p" 2>/dev/null | grep -q "install ok installed" || echo "$p"
        done
    }
    install() { run sudo apt-get update && run sudo apt-get install -y "$@"; }
elif command -v dnf >/dev/null; then
    PM=dnf
    PACKAGES=(openssh-clients libfido2 fido2-tools fuse-sshfs fuse3 fuse-libs mariadb postgresql moby-engine
        docker-compose gstreamer1-plugins-base gstreamer1-plugins-good zsh)
    missing() {
        local p
        for p in "${PACKAGES[@]}"; do rpm -q "$p" >/dev/null 2>&1 || echo "$p"; done
    }
    install() { run sudo dnf install -y "$@"; }
else
    echo "No supported package manager found (pacman, apt, dnf) – install by hand: OpenSSH with FIDO support,"
    echo "libfido2 (fido2-token), sshfs + fuse3, a MySQL/MariaDB client, psql, Docker + compose, GStreamer plugins."
    exit 1
fi

bold "1. System packages ($PM)"
echo "  OpenSSH + libfido2: security keys and PIN retries · sshfs/fuse3: SFTP mounts (fuse2: starting AppImages)"
echo "  mysql/mariadb + psql: Data tab and MCP · docker: test servers · GStreamer: media of the web view (silences"
echo "  \"GStreamer element appsink not found\") · zsh: building the app yourself (rust/build.sh)"
MISSING=()
while IFS= read -r p; do [ -n "$p" ] && MISSING+=("$p"); done < <(missing)
if [ ${#MISSING[@]} -eq 0 ]; then
    ok "all packages installed"
else
    warn "missing: ${MISSING[*]}"
    if ask "Install them now (sudo)?"; then
        install "${MISSING[@]}"
    fi
fi
if command -v ssh >/dev/null && ssh -Q key 2>/dev/null | grep -q '^sk-ssh-ed25519'; then
    ok "ssh supports security keys"
else
    warn "ssh without security key support – install OpenSSH with FIDO (libfido2)"
fi

# ---------------------------------------------------------------- docker
bold "2. Docker"
if command -v systemctl >/dev/null && command -v docker >/dev/null; then
    if systemctl is-active --quiet docker; then
        ok "docker service running"
    else
        warn "docker service not running"
        if ask "Enable and start it (sudo systemctl enable --now docker)?"; then
            run sudo systemctl enable --now docker.service
        fi
    fi
    if id -nG "$USER" | tr ' ' '\n' | grep -qx docker; then
        ok "$USER is in the docker group"
    else
        warn "$USER is not in the docker group (docker needs sudo)"
        echo "    The docker group is root-equivalent. You have to log out and in afterwards."
        if ask "Add $USER to the docker group (sudo usermod -aG docker $USER)?"; then
            run sudo usermod -aG docker "$USER"
            echo "    Log out and in, then run this script again."
        fi
    fi
    docker compose version >/dev/null 2>&1 && ok "docker compose available" || warn "docker compose missing"
else
    warn "docker or systemctl not found – see step 1"
fi

# ---------------------------------------------------------------- desktop (read only)
bold "3. Desktop"
if command -v busctl >/dev/null && busctl --user list 2>/dev/null | grep -q 'org.freedesktop.secrets'; then
    ok "Secret Service running (saved passwords, passphrases and PIN)"
else
    warn "no Secret Service – MoleCP keeps secrets only in memory until it quits."
    echo "    KDE: System Settings → KWallet → enable + \"Use KWallet for the Secret Service interface\"."
    echo "    GNOME: install gnome-keyring."
fi
if command -v busctl >/dev/null && busctl --user list 2>/dev/null | grep -q 'org.kde.StatusNotifierWatcher'; then
    ok "tray host available (StatusNotifierItem)"
else
    warn "no tray host – GNOME needs the extension \"AppIndicator and KStatusNotifierItem Support\""
    echo "    (Arch: gnome-shell-extension-appindicator, Ubuntu: preinstalled). The app works from its window anyway."
fi
if command -v fido2-token >/dev/null && [ -n "$(fido2-token -L 2>/dev/null)" ]; then
    ok "security key found: $(fido2-token -L 2>/dev/null | head -1)"
else
    warn "no security key found (plugged in? libfido2 installed?) – only needed for the dev-yubikey servers"
fi
ls ~/.ssh/*_sk 2>/dev/null | head -1 | grep -q . && ok "key handle: $(ls ~/.ssh/*_sk | head -1)" \
    || warn "no ~/.ssh/*_sk key handle – copy it from the Mac or 'ssh-keygen -K' (resident key), see docs/linux-cachyos-dev.md"

# ---------------------------------------------------------------- test environment
bold "4. Test environment"
if [ "$CHECK_ONLY" = 1 ]; then
    [ -f .env ] && ok "testenv/.env exists" || warn "not set up yet: testenv/setup.sh"
    exit 0
fi
if ask "Run testenv/setup.sh (keys, passwords, dev-connections.yaml)?"; then
    ./setup.sh
fi
if [ -f .env ] && command -v docker >/dev/null && ask "Start the test servers (docker compose up -d --build)?"; then
    run docker compose up -d --build
fi
echo
echo "Next: start the app, Connections tab → Import… → testenv/dev-connections.yaml."
echo "Test logins: testenv/setup.sh --credentials"
