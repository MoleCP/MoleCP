#!/bin/zsh
# Runs the ignored Secret Service round-trip test of molecp-platform (secrets::tests::system_store_round_trip) in the
# Linux build container: a throwaway gnome-keyring inside a private D-Bus session (dbus-run-session), unlocked with a
# test password, in a temporary HOME. Never touches a real keyring; the item uses a throwaway service name.
#   rust/docker/secret-service-test.sh
set -euo pipefail
cd "${0:A:h}"
exec ./linux.sh bash -c '
    set -euo pipefail
    if ! command -v gnome-keyring-daemon >/dev/null; then
        apt-get update -qq
        DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends gnome-keyring dbus >/dev/null
    fi
    export HOME="$(mktemp -d)"
    dbus-run-session -- bash -c "
        set -euo pipefail
        printf test | gnome-keyring-daemon --unlock --components=secrets >/dev/null
        cargo test -p molecp-platform secrets::tests::system_store_round_trip -- --ignored --nocapture
    "
'
