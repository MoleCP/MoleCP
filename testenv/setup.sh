#!/usr/bin/env bash
# Prepares AND starts the test environment (macOS and Linux, bash 3.2+), then checks every test login itself – after
# it says "all checks passed" the servers work; only what it prints still has to be entered in the app.
# Existing keys and passwords are kept; the containers are recreated with the current .env and the database volumes
# reset (dummy data – the database users are created only on a fresh volume, an older volume kept old passwords).
#
#   testenv/setup.sh [--sk-pubkey FILE] [--host ADDR] [--bind ADDR] [--keep-data] [--no-start]
#   testenv/setup.sh --credentials    only print the test logins (users, passwords from .env) and what to enter where
#   testenv/setup.sh --check          only check the running containers (logins, databases, MCP)
#   testenv/setup.sh --otp-code       print the current one-time code of dev-otp-code (TOTP, computed in ssh-otp)
#
#   --sk-pubkey FILE  public key of your security key (sk-ssh-ed25519@openssh.com …), allowed on every SSH test host.
#                     Default: testenv/keys/security-key.pub, else ~/.ssh/*_sk.pub. A passphrase-protected key file
#                     has no .pub? Create it once: ssh-keygen -y -f ~/.ssh/id_ed25519_sk > testenv/keys/security-key.pub
#   --host ADDR       address the app connects to (written into dev-connections.yaml), default 127.0.0.1 – e.g. the Mac's
#                     LAN address when the app runs in a Linux VM and Docker on the Mac
#   --bind ADDR       address Docker publishes the SSH ports on (.env BIND), default 127.0.0.1 (0.0.0.0 for a VM –
#                     the password host is then reachable from your network)
#   --keep-data       recreate the containers but keep the database volumes (faster; fine while .env is unchanged)
#   --no-start        only write the files (Docker runs on another machine – start it there with setup.sh)
#
# Writes (all test values, git/sync safe to delete – rerun creates them again):
#   .env                       passwords (0600) – DEV_SSH_PASSWORD (pwuser), DEV_DB_PASSWORD (database logins dev /
#                              pwuser), DEV_KEY_PASSPHRASE (id_ed25519_dev_pass), DEV_MCP_PASSWORD (MCP OAuth login),
#                              DEV_OTP_SECRET (base32 TOTP secret of dev-otp-code), DEV_API_PASSWORD (REST test
#                              API: password, key, token, client secret and AWS secret – one test value)
#   keys/id_ed25519_dev(.pub)       test key without passphrase
#   keys/id_ed25519_dev_pass(.pub)  test key with passphrase DEV_KEY_PASSPHRASE
#   keys/hostkeys/<host>/      fixed host keys, pinned in dev-connections.yaml (hostkey:)
#   keys/authorized_keys       test keys + your security key
#   dev-connections.yaml       import it in the Connections tab
set -euo pipefail
cd "$(dirname "$0")"
umask 077

SK_PUBKEY=""
HOST_ADDR="127.0.0.1"
BIND_ADDR=""
KEEP_DATA=no
START=yes
ONLY_CHECK=no
ONLY_CREDENTIALS=no

# Test logins – they are test values (.env), printed so nobody has to guess what to enter in the app. One block per
# connection: where the app asks (dialog or settings field) → what to enter. Runs after the helpers below are defined.
credentials() {
    if [ ! -f .env ]; then
        echo "No .env yet – run testenv/setup.sh first."
        return 1
    fi
    v() { grep "^$1=" .env | cut -d= -f2-; }
    local direct_url
    direct_url=$(grep -m1 -o 'http://[^ ]*:42180/mcp' dev-connections.yaml 2>/dev/null || mcp_direct_url 42180)
    local db_login="Settings → Connections → <connection> → module <name> → Your settings → Login → New Login…"
    cat <<EOF2

Test logins (values from testenv/.env – test values only)

Import first: Settings → Connections → Import… → testenv/dev-connections.yaml → "My file – import".
Database logins: $db_login
  (one login can be assigned to several modules – create it once, then pick it in the other modules).

  WHERE                                   ENTER
  ─────────────────────────────────────── ──────────────────────────────────────────────────────────
  dev-mysql-key, dev-jump-key, dev-sftp-only, dev-scp-only, dev-web-*, dev-logs-*
    SSH login                             nothing (test key is set in the file)
    database mysql                        nothing (database user dev has no password)
    MCP module common (browser page)      user dev   password $(v DEV_MCP_PASSWORD)

  dev-postgres-key
    SSH login                             nothing (test key is set in the file)
    database postgres, shop-sqlite*       nothing
    database clickhouse, clickhouse-http  database login: user dev   password $(v DEV_DB_PASSWORD)
    database mongodb                      database login: user dev   password $(v DEV_DB_PASSWORD)
    database redis                        database login: user dev   password $(v DEV_DB_PASSWORD)
    database elasticsearch                database login: user dev   password $(v DEV_DB_PASSWORD)
                                          (reader = the same password, may only read customers and orders)

  dev-mysql-yubikey, dev-jump-yubikey
    SSH login                             PIN + touch of your security key
                                          (identity: Settings → SSH, e.g. ~/.ssh/id_ed25519_sk)
    database mysql                        nothing
    MCP module common (browser page)      user dev   password $(v DEV_MCP_PASSWORD)

  dev-mysql-passphrase
    SSH dialog "passphrase"               $(v DEV_KEY_PASSPHRASE)
    database mysql                        nothing

  dev-multidb-password
    SSH dialog "password"                 $(v DEV_SSH_PASSWORD)   (user pwuser is set in the file)
    database mysql, postgres              database login: user pwuser   password $(v DEV_DB_PASSWORD)
    database mysql-socket                 nothing (auth_socket: the SSH user is the database user)

  dev-otp-code
    SSH dialog "Verification code"        testenv/setup.sh --otp-code prints the current code
                                          (or add the TOTP secret $(v DEV_OTP_SECRET) to an authenticator app)

  dev-mcp-oauth-direct ($direct_url)
    MCP login (browser page)              user dev   password $(v DEV_MCP_PASSWORD)
  dev-mcp-open-direct                     nothing

  dev-local-folder, AI file access        nothing – Settings → MCP → File Sources

  dev-api-direct, dev-api-tunnel          Settings → MCP → APIs → the module → Login
    open                                  nothing
    key, bearer, basic, digest, client    $(v DEV_API_PASSWORD)   (basic/digest user dev is set in the file)
    aws                                   key id AKIDMOLECPTEST   secret $(v DEV_API_PASSWORD)
    code, oidc (browser page)             user dev   password $(v DEV_API_PASSWORD)
    device (code page)                    the shown code, user dev   password $(v DEV_API_PASSWORD)

Still asked again or "Permission denied"? A value saved by an earlier setup run (other .env) may be in the app's
secret store: Settings → Keychain (Linux: Secrets) → remove the entries of pwuser / the database login, then connect again.
EOF2
}

# Current TOTP code of the otp user – computed inside ssh-otp (oathtool), so the host needs no OTP tool.
otp_code() {
    docker compose exec -T ssh-otp sh -c 'oathtool --totp -b "$OTP_SECRET"'
}

while [ $# -gt 0 ]; do
    case "$1" in
        --credentials) ONLY_CREDENTIALS=yes; shift ;;
        --check) ONLY_CHECK=yes; shift ;;
        --otp-code) otp_code; exit $? ;;
        --keep-data) KEEP_DATA=yes; shift ;;
        --no-start) START=no; shift ;;
        --sk-pubkey) SK_PUBKEY="$2"; shift 2 ;;
        --host) HOST_ADDR="$2"; shift 2 ;;
        --bind) BIND_ADDR="$2"; shift 2 ;;
        -h|--help) sed -n '2,30p' "$0"; exit 0 ;;
        *) echo "Unknown option $1 (see --help)"; exit 2 ;;
    esac
done

case "$HOST_ADDR" in
    *[!A-Za-z0-9.:_-]*|-*) echo "--host: only letters, digits, . : _ -"; exit 2 ;;
esac

random() { LC_ALL=C tr -dc 'A-Za-z0-9' < /dev/urandom | head -c 24; }

# Host of the MCP server reachable without SSH (mcp-direct, port 42180): a domain on this machine – *.localhost resolves
# to 127.0.0.1 without /etc/hosts (macOS, systemd-resolved, curl, browsers) – else the address given with --host.
mcp_direct_host() {
    case "$1" in
        127.0.0.1|localhost) echo "mcp.molecp.localhost" ;;
        *:*) echo "[$1]" ;;
        *) echo "$1" ;;
    esac
}
mcp_direct_url() { echo "http://$(mcp_direct_host "$HOST_ADDR"):$1/mcp"; }
MCP_OAUTH_URL=$(mcp_direct_url 42180)
MCP_OPEN_URL=$(mcp_direct_url 42181)
# REST test API without SSH (api-rest-public, port 42190) – the same loopback name rule as the MCP server
API_DIRECT_URL="http://$(mcp_direct_host "$HOST_ADDR" | sed 's/^mcp\./api./'):42190"

if [ "$ONLY_CREDENTIALS" = yes ]; then credentials; exit $?; fi

# Checks every test login against the running containers, like the app logs in (pinned host keys, keys, password and
# passphrase through SSH_ASKPASS – secrets via environment, never argv). Returns 1 when one failed.
check_all() {
    local addr tmp failed=0
    set +e # every check reports its result; a failing login must not end the script
    env_value() { grep "^$1=" .env | cut -d= -f2-; }
    addr=$(env_value BIND)
    case "$addr" in ""|0.0.0.0) addr=127.0.0.1 ;; esac
    tmp=$(mktemp -d)
    for host in ssh-jump:42122 ssh-multidb:42124 sftp-only:42125 scp-only:42126 ssh-noforward:42127 ssh-otp:42128 ssh-nologin:42129 ssh-logs:42130 ssh-logs-nojq:42131; do
        printf '[%s]:%s %s\n' "$addr" "${host#*:}" "$(cut -d' ' -f1,2 "keys/hostkeys/${host%%:*}/ssh_host_ed25519_key.pub")"
    done > "$tmp/known_hosts"
    for host in ssh-mysql ssh-postgres; do
        printf '%s.molecp.test %s\n' "$host" "$(cut -d' ' -f1,2 "keys/hostkeys/$host/ssh_host_ed25519_key.pub")"
    done >> "$tmp/known_hosts"
    printf '#!/bin/sh\nprintf "%%s\\n" "$MOLECP_TESTENV_SECRET"\n' > "$tmp/askpass"
    chmod 700 "$tmp/askpass"
    local base=(-F /dev/null -o "UserKnownHostsFile=$tmp/known_hosts" -o StrictHostKeyChecking=yes -o BatchMode=no
        -o ConnectTimeout=10 -o IdentityAgent=none -o LogLevel=ERROR -o NumberOfPasswordPrompts=1)
    local devkey=(-i keys/id_ed25519_dev -o IdentitiesOnly=yes)
    local jump="ssh ${base[*]} ${devkey[*]} -W %h:%p -p 42122 dev@$addr"
    result() {
        if [ "$1" -eq 0 ]; then echo "  ok    $2"; else echo "  FAIL  $2${3:+ – $3}"; failed=1; fi
    }
    retry() { # retry <seconds> <command…> – the databases need a while for their first start
        local until=$(( $(date +%s) + $1 )); shift
        while ! "$@" >/dev/null 2>&1; do
            [ "$(date +%s)" -lt "$until" ] || return 1
            sleep 3
        done
    }
    askpass() { MOLECP_TESTENV_SECRET="$1" SSH_ASKPASS="$tmp/askpass" SSH_ASKPASS_REQUIRE=force DISPLAY=:0 "${@:2}"; }

    echo "Checking the test logins…"
    ssh "${base[@]}" "${devkey[@]}" -p 42122 "dev@$addr" true </dev/null >/dev/null 2>&1
    result $? "jump host: key login (dev)"
    ssh "${base[@]}" "${devkey[@]}" -o "ProxyCommand=$jump" dev@ssh-mysql.molecp.test \
        'test -S /var/run/mysqld/mysqld.sock && test -f files/.hidden-notes.txt' </dev/null >/dev/null 2>&1
    result $? "dev-mysql-key: via the jump host, MySQL socket and sample files there"
    ssh "${base[@]}" "${devkey[@]}" -o "ProxyCommand=$jump" dev@ssh-postgres.molecp.test true </dev/null >/dev/null 2>&1
    result $? "dev-postgres-key: via the jump host"
    ssh "${base[@]}" "${devkey[@]}" -p 42122 "dev@$addr" 'wget -qO- http://web-internal.molecp.test:8080/' \
        </dev/null 2>/dev/null | grep -q 'Internal dashboard'
    result $? "dev-web-forward: web-internal answers behind the jump host"
    askpass "$(env_value DEV_SSH_PASSWORD)" ssh "${base[@]}" -o PubkeyAuthentication=no \
        -o PreferredAuthentications=password -p 42124 "pwuser@$addr" 'test -S /var/run/mysqld2/mysqld.sock' \
        </dev/null >/dev/null 2>&1
    result $? "dev-multidb-password: password login (pwuser), auth_socket MySQL socket there" "password in .env does not match the container – rerun setup.sh"
    askpass "$(env_value DEV_KEY_PASSPHRASE)" ssh "${base[@]}" -i keys/id_ed25519_dev_pass -o IdentitiesOnly=yes \
        -p 42124 "dev@$addr" true </dev/null >/dev/null 2>&1
    result $? "dev-mysql-passphrase: key with passphrase"
    local sftp_base=(-q -F /dev/null -o "UserKnownHostsFile=$tmp/known_hosts" -o IdentityAgent=none
        -o IdentitiesOnly=yes -i keys/id_ed25519_dev)
    echo "ls /upload/files/docs" | sftp "${sftp_base[@]}" -P 42125 -b - "upload@$addr" 2>/dev/null | grep -q plans.md
    result $? "dev-sftp-only: SFTP-only account (upload), sample files"
    scp -O "${sftp_base[@]}" -P 42126 "dev@$addr:files/docs/plans.md" "$tmp/plans.md" </dev/null >/dev/null 2>&1 \
        && ! echo "ls" | sftp "${sftp_base[@]}" -P 42126 -b - "dev@$addr" >/dev/null 2>&1
    result $? "dev-scp-only: scp -O works, SFTP is refused"
    # the -W ssh fails by design (pipefail) – only grep decides
    ssh "${base[@]}" "${devkey[@]}" -p 42127 "dev@$addr" true </dev/null >/dev/null 2>&1 \
        && { ssh -o LogLevel=INFO "${base[@]}" "${devkey[@]}" -p 42127 -W web-internal.molecp.test:8080 "dev@$addr" \
            </dev/null 2>&1 || true; } | grep -q 'open failed: administratively prohibited'
    result $? "dev-web-noforward: key login works, every forward is refused (administratively prohibited)"
    # the tunnel and SFTP work, a command ends with nologin's exit status 1 (not ssh's 255)
    ssh "${base[@]}" "${devkey[@]}" -p 42129 "dev@$addr" true </dev/null >/dev/null 2>&1
    local nologin_code=$?
    [ "$nologin_code" -eq 1 ] \
        && ssh "${base[@]}" "${devkey[@]}" -p 42129 -W web-internal.molecp.test:8080 "dev@$addr" \
            < <(printf 'GET / HTTP/1.0\r\n\r\n') 2>/dev/null | grep -q 'Internal dashboard' \
        && echo "ls files/docs" | sftp "${sftp_base[@]}" -P 42129 -b - "dev@$addr" 2>/dev/null | grep -q plans.md
    result $? "dev-web-nologin: shell /sbin/nologin – command refused (exit $nologin_code), forward and SFTP work"
    # log modules (ADR 0062): jq there or not, the logs readable through the group adm, the 0600 file not
    ssh "${base[@]}" "${devkey[@]}" -p 42130 "dev@$addr" \
        'command -v jq && test -r /var/log/nginx/access.log && gzip -dc /var/log/nginx/access.log.2.gz | head -1 && ! test -r /var/log/secure.log' \
        </dev/null >/dev/null 2>&1
    result $? "dev-logs-jq-key: jq, readable nginx logs (rotated .1, .2.gz), unreadable secure.log"
    ssh "${base[@]}" "${devkey[@]}" -p 42131 "dev@$addr" '! command -v jq && test -r /var/log/app/events.json' \
        </dev/null >/dev/null 2>&1
    result $? "dev-logs-nojq-key: no jq (reduced mode), readable logs"
    echo "ls /upload/logs/nginx" | sftp "${sftp_base[@]}" -P 42125 -b - "upload@$addr" 2>/dev/null | grep -q access.log.2.gz
    result $? "dev-logs-sftp: the same logs over SFTP only (minimal mode)"
    # wrong code refused, the current one (computed in the container) accepted; the code goes through SSH_ASKPASS
    local code
    code=$(otp_code 2>/dev/null)
    ! askpass 000000 ssh "${base[@]}" "${devkey[@]}" -p 42128 "dev@$addr" true </dev/null >/dev/null 2>&1 \
        && [ -n "$code" ] \
        && askpass "$code" ssh "${base[@]}" "${devkey[@]}" -p 42128 "dev@$addr" true </dev/null >/dev/null 2>&1
    result $? "dev-otp-code: key + one-time code (wrong code refused, current code accepted)"
    retry 180 docker compose exec -T db-mysql mysql -h127.0.0.1 -udev -e 'SELECT COUNT(*) FROM shop_dev.customers'
    result $? "MySQL: user dev without password, dummy data loaded"
    MYSQL_PWD=$(env_value DEV_DB_PASSWORD) retry 30 docker compose exec -T -e MYSQL_PWD db-mysql \
        mysql -h127.0.0.1 -upwuser -e 'SELECT 1'
    result $? "MySQL: database login pwuser (password)" "database volume older than .env – rerun setup.sh without --keep-data"
    retry 120 docker compose exec -T db-postgres psql -h 127.0.0.1 -U dev -d webstats -tAc 'SELECT count(*) FROM tracking.sessions'
    result $? "PostgreSQL: user dev without password, dummy data loaded"
    PGPASSWORD=$(env_value DEV_DB_PASSWORD) retry 30 docker compose exec -T -e PGPASSWORD db-postgres \
        psql -h 127.0.0.1 -U pwuser -d crm -tAc 'SELECT 1'
    result $? "PostgreSQL: database login pwuser (password)" "database volume older than .env – rerun setup.sh without --keep-data"
    retry 120 docker compose exec -T db-clickhouse clickhouse client -q 'SELECT count() FROM analytics.page_views'
    result $? "ClickHouse: dummy data loaded"
    # Git Bash on Windows would turn /home/dev/… into C:/Program Files/Git/home/dev/…
    MSYS_NO_PATHCONV=1 retry 30 docker compose exec -T ssh-postgres sqlite3 -readonly -safe /home/dev/files/data/shop.db \
        'SELECT count(*) FROM customers'
    result $? "SQLite: sample database on ssh-postgres (sqlite3 installed)"
    retry 30 docker compose exec -T db-clickhouse clickhouse client --user dev --password "$(env_value DEV_DB_PASSWORD)" \
        -q 'SELECT 1'
    result $? "ClickHouse: database login dev (password)" "database volume older than .env – rerun setup.sh without --keep-data"
    retry 120 docker compose exec -T db-mongo mongosh --quiet -u dev -p "$(env_value DEV_DB_PASSWORD)" \
        --authenticationDatabase admin --eval 'db.getSiblingDB("shop").orders.countDocuments()'
    result $? "MongoDB: login dev (password), dummy data loaded" "database volume older than .env – rerun setup.sh without --keep-data"
    REDISCLI_AUTH=$(env_value DEV_DB_PASSWORD) retry 60 docker compose exec -T -e REDISCLI_AUTH db-redis \
        redis-cli --user dev --no-auth-warning hget customer:1 name
    result $? "Redis: login dev (password), dummy keys loaded"
    ELASTIC_LOGIN="dev:$(env_value DEV_DB_PASSWORD)" retry 180 docker compose exec -T -e ELASTIC_LOGIN db-elastic \
        bash -c 'curl -fsSk -u "$ELASTIC_LOGIN" https://127.0.0.1:9200/orders/_count | grep -q "\"count\":3"'
    result $? "Elasticsearch: HTTPS, login dev (password), dummy data loaded" "database volume older than .env – rerun setup.sh without --keep-data"
    retry 60 docker compose exec -T mcp-oauth python -c \
        "import urllib.request; urllib.request.urlopen('http://127.0.0.1:8080/.well-known/oauth-protected-resource')"
    result $? "common MCP server answers"
    local direct
    direct="http://$(mcp_direct_host "$addr"):42180"
    retry 60 sh -c "curl -fsS '$direct/.well-known/oauth-protected-resource' | grep -q '\"$direct/mcp\"'"
    result $? "dev-mcp-oauth-direct: OAuth MCP server without SSH at $direct/mcp"
    local open="http://$(mcp_direct_host "$addr"):42181/mcp"
    retry 60 sh -c "curl -fsS -X POST -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' \
        -d '{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"setup\",\"version\":\"1\"}}}' \
        '$open' | grep -q serverInfo"
    result $? "dev-mcp-open-direct: MCP server without login at $open"
    local api_url
    api_url="http://$(mcp_direct_host "$addr" | sed 's/^mcp\./api./'):42190"
    retry 60 sh -c "curl -fsS '$api_url/spec/openapi-3.0.json' | grep -q listInvoices" \
        && printf 'header = "X-Api-Key: %s"\n' "$(env_value DEV_API_PASSWORD)" \
            | curl -fsS -K - "$api_url/apikey/invoices" 2>/dev/null | grep -q INV-1000 \
        && ! curl -fsS "$api_url/apikey/invoices" >/dev/null 2>&1
    result $? "dev-api-direct: REST test API at $api_url (description, API key accepted, missing key refused)"
    ssh "${base[@]}" "${devkey[@]}" -p 42122 "dev@$addr" 'wget -qO- http://api-rest.molecp.test:8080/health' \
        </dev/null 2>/dev/null | grep -q '"ok"'
    result $? "dev-api-tunnel: REST test API answers behind the jump host"
    test -f local-files/reports/q3-summary.md && test -f local-files/.private/notes.txt
    result $? "dev-local-folder: sample folder testenv/local-files"
    echo "  –     *-yubikey connections: need your security key – not checked here"
    rm -rf "$tmp"
    set -e
    return $failed
}

if [ "$ONLY_CHECK" = yes ]; then
    [ -f .env ] || { echo "No .env yet – run testenv/setup.sh first."; exit 1; }
    check_all
    exit $?
fi

# 1. Passwords (.env)
if [ ! -f .env ]; then
    {
        echo "# Test environment passwords (generated by setup.sh) – test values only"
        echo "BIND=127.0.0.1"
        echo "DEV_SSH_PASSWORD=$(random)"
        echo "DEV_DB_PASSWORD=$(random)"
        echo "DEV_KEY_PASSPHRASE=$(random)"
        echo "DEV_MCP_PASSWORD=$(random)"
        echo "DEV_MCP_DB_PASSWORD=$(random)"
        echo "MYSQL_ROOT_PASSWORD=$(random)"
        echo "POSTGRES_PASSWORD=$(random)"
        echo "MCP_AUTH=oauth"
    } > .env
    echo "Created .env (passwords)"
fi
# values added after the first setup run: appended to an existing .env (the other values stay)
if ! grep -q '^DEV_OTP_SECRET=' .env; then
    echo "DEV_OTP_SECRET=$(LC_ALL=C tr -dc 'A-Z2-7' < /dev/urandom | head -c 32)" >> .env
    echo "Added DEV_OTP_SECRET to .env (one-time code host)"
fi
if ! grep -q '^DEV_API_PASSWORD=' .env; then
    echo "DEV_API_PASSWORD=$(random)" >> .env
    echo "Added DEV_API_PASSWORD to .env (REST test API)"
fi
if [ -n "$BIND_ADDR" ]; then
    sed -i.bak "s/^BIND=.*/BIND=$BIND_ADDR/" .env && rm -f .env.bak
fi
chmod 600 .env
passphrase=$(sed -n 's/^DEV_KEY_PASSPHRASE=//p' .env)

# 2. Keys
mkdir -p keys/hostkeys
chmod 700 keys
[ -f keys/id_ed25519_dev ] || ssh-keygen -q -t ed25519 -N "" -C "molecp-dev" -f keys/id_ed25519_dev
[ -f keys/id_ed25519_dev_pass ] || ssh-keygen -q -t ed25519 -N "$passphrase" -C "molecp-dev-passphrase" \
    -f keys/id_ed25519_dev_pass
for host in ssh-jump ssh-mysql ssh-postgres ssh-multidb sftp-only scp-only ssh-noforward ssh-otp ssh-nologin ssh-logs ssh-logs-nojq; do
    mkdir -p "keys/hostkeys/$host"
    [ -f "keys/hostkeys/$host/ssh_host_ed25519_key" ] || \
        ssh-keygen -q -t ed25519 -N "" -C "$host.molecp.test" -f "keys/hostkeys/$host/ssh_host_ed25519_key"
    # the containers read them as root; 0644 for the folder content mounted read-only
    chmod 755 "keys/hostkeys/$host"
    chmod 644 "keys/hostkeys/$host/"*
done
# a key no container uses – its fingerprint is the deliberately wrong pin of dev-wrong-hostkey
[ -f keys/wrong-hostkey ] || ssh-keygen -q -t ed25519 -N "" -C "wrong" -f keys/wrong-hostkey

# 3. authorized_keys: test keys + security key
if [ -z "$SK_PUBKEY" ]; then
    if [ -f keys/security-key.pub ]; then
        SK_PUBKEY=keys/security-key.pub
    else
        for candidate in "$HOME"/.ssh/*_sk.pub; do
            [ -f "$candidate" ] && { SK_PUBKEY="$candidate"; break; }
        done
    fi
fi
{
    cat keys/id_ed25519_dev.pub keys/id_ed25519_dev_pass.pub
    if [ -n "$SK_PUBKEY" ]; then
        grep -E '^(sk-|ssh-|ecdsa-)' "$SK_PUBKEY"
    fi
} > keys/authorized_keys
chmod 644 keys/authorized_keys
if [ -n "$SK_PUBKEY" ]; then
    [ "$SK_PUBKEY" = keys/security-key.pub ] || cp "$SK_PUBKEY" keys/security-key.pub
    echo "Security key: $(ssh-keygen -lf keys/security-key.pub | head -1)"
else
    echo "WARNING: no security key public key – the *-yubikey connections will refuse your key."
    echo "         ssh-keygen -y -f ~/.ssh/id_ed25519_sk > testenv/keys/security-key.pub && testenv/setup.sh"
fi

# 4. dev-connections.yaml
KEYDIR="$(pwd)/keys"
# Below $HOME as ~/…: the project is synced between the Mac and the Linux test machine, and an absolute
# /Users/<name>/… path from the Mac failed there ("no such identity", Linux test 2026-11-24). ssh and the app
# expand ~ in `key:` on both systems.
case "$KEYDIR" in
    "$HOME"/*) KEYDIR="~/${KEYDIR#"$HOME"/}" ;;
esac
case "$KEYDIR" in
    *" "*) echo "WARNING: the key path contains spaces – ssh may not read it from the generated config." ;;
esac
LOCALDIR="$(pwd)/local-files"
case "$LOCALDIR" in
    "$HOME"/*) LOCALDIR="~/${LOCALDIR#"$HOME"/}" ;;
esac
fp() { ssh-keygen -lf "$1" -E sha256 | awk '{print $2}'; }
FP_JUMP=$(fp keys/hostkeys/ssh-jump/ssh_host_ed25519_key.pub)
FP_MYSQL=$(fp keys/hostkeys/ssh-mysql/ssh_host_ed25519_key.pub)
FP_POSTGRES=$(fp keys/hostkeys/ssh-postgres/ssh_host_ed25519_key.pub)
FP_MULTIDB=$(fp keys/hostkeys/ssh-multidb/ssh_host_ed25519_key.pub)
FP_SFTP=$(fp keys/hostkeys/sftp-only/ssh_host_ed25519_key.pub)
FP_SCP=$(fp keys/hostkeys/scp-only/ssh_host_ed25519_key.pub)
FP_NOFORWARD=$(fp keys/hostkeys/ssh-noforward/ssh_host_ed25519_key.pub)
FP_OTP=$(fp keys/hostkeys/ssh-otp/ssh_host_ed25519_key.pub)
FP_NOLOGIN=$(fp keys/hostkeys/ssh-nologin/ssh_host_ed25519_key.pub)
FP_LOGS=$(fp keys/hostkeys/ssh-logs/ssh_host_ed25519_key.pub)
FP_LOGS_NOJQ=$(fp keys/hostkeys/ssh-logs-nojq/ssh_host_ed25519_key.pub)
FP_WRONG=$(fp keys/wrong-hostkey.pub)

cat > dev-connections.yaml <<YAML
# Test connections of testenv/compose.yaml (generated by testenv/setup.sh – rerun it instead of editing; import it in
# the Connections tab). Names say what is tested: dev-<target>-<login>. Logins: *-yubikey = your security key
# (identity from Settings), *-key = test key, *-password / *-passphrase = values in testenv/.env. Database logins: user
# dev / pwuser, password DEV_DB_PASSWORD. The ids are fixed so a re-import updates the connections (also renamed ones)
# instead of adding new ones.
format: molecp-connections
version: 1
scope: team
team: dev
connections:
  # Jump hosts
  - id: DEV-JUMP-YUBIKEY
    name: dev-jump-yubikey
    group: Jump hosts
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42122
    user: dev
    hostkey: ${FP_JUMP}
    jump-host: yes
    control:
      master: auto
      path: /tmp/molecp-dev-jy-%h:%p
      persist: 10m
    modules:
      - type: terminal
      - type: files
  - id: DEV-JUMP-KEY
    name: dev-jump-key
    group: Jump hosts
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42122
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_JUMP}
    jump-host: yes
    control:
      master: auto
      path: /tmp/molecp-dev-jk-%h:%p
      persist: 10m
    modules:
      - type: terminal
      - type: files
  # dev-yubikey: security key, jump host 1/2 + server 2/2
  - id: DEV-MYSQL1
    name: dev-mysql-yubikey
    group: dev-yubikey
    teams:
      - dev
    host: ssh-mysql.molecp.test
    port: 22
    via: dev-jump-yubikey
    user: dev
    hostkey: ${FP_MYSQL}
    modules:
      - type: terminal
      - type: files
      - type: database
        name: mysql
        engine: mysql
        local-port: 33901
        target: /var/run/mysqld/mysqld.sock
      - type: mcp
        name: common
        url: http://mcp-oauth.molecp.test:8080/mcp
        local-port: 48980
        auth: oauth
      - type: mount
        path: /upload
        mount: molecp-dev-sftp-only
        endpoint:
          host: ${HOST_ADDR}
          port: 42125
          user: upload
          key: ${KEYDIR}/id_ed25519_dev
          hostkey: ${FP_SFTP}
  # dev-key: test key, no security key
  - id: DEV-MYSQL1-KEY
    name: dev-mysql-key
    group: dev-key
    teams:
      - dev
    host: ssh-mysql.molecp.test
    port: 22
    via: dev-jump-key
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_MYSQL}
    modules:
      - type: terminal
      - type: database
        name: mysql
        engine: mysql
        local-port: 33911
        target: /var/run/mysqld/mysqld.sock
      - type: mcp
        name: common
        url: http://mcp-oauth.molecp.test:8080/mcp
        local-port: 48981
        auth: oauth
      - type: files
        path: /home/dev/files
        ai: auto
      - type: mount
        path: /home/dev/files
        mount: molecp-dev-mysql
        ai: named
  - id: DEV-POSTGRES1
    name: dev-postgres-key
    group: dev-key
    teams:
      - dev
    host: ssh-postgres.molecp.test
    port: 22
    via: dev-jump-key
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_POSTGRES}
    modules:
      - type: terminal
      - type: database
        name: postgres
        engine: postgresql
        local-port: 48901
        target: db-postgres.molecp.test:5432
      - type: database
        name: clickhouse
        engine: clickhouse
        local-port: 48902
        target: db-clickhouse.molecp.test:9000
      - type: database
        name: clickhouse-http
        engine: clickhouse
        local-port: 48905
        target: db-clickhouse.molecp.test:8123
        protocol: http
      - type: database
        name: mongodb
        engine: mongodb
        local-port: 48903
        target: db-mongo.molecp.test:27017
      - type: database
        name: redis
        engine: redis
        local-port: 48904
        target: db-redis.molecp.test:6379
      - type: database
        name: elasticsearch
        engine: elasticsearch
        local-port: 48906
        target: db-elastic.molecp.test:9200
        tls: require
      - type: database
        name: shop-sqlite
        engine: sqlite
        target: ~/files/data/shop.db
      - type: database
        name: shop-sqlite-copy
        engine: sqlite
        target: ~/files/data/shop.db
        process: local
        cache-hours: 1
      - type: files
        path: /home/dev/files
        ai: named
        hidden-files: yes
        max-age: 1
      - type: mount
        path: /home/dev/files
        mount: molecp-dev-postgres
  # dev-password: password login / key with passphrase on the multi-database host
  - id: DEV-PASSWORD1
    name: dev-multidb-password
    group: dev-password
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42124
    user: pwuser
    auth: password
    hostkey: ${FP_MULTIDB}
    modules:
      - type: terminal
      - type: files
      - type: database
        name: mysql
        engine: mysql
        local-port: 33902
        target: db-mysql.molecp.test:3306
        ai: named
      - type: database
        name: postgres
        engine: postgresql
        local-port: 48906
        target: db-postgres.molecp.test:5432
        ai: named
      - type: database
        name: mysql-socket
        engine: mysql
        local-port: 33905
        target: /var/run/mysqld2/mysqld.sock
        ai: named
  - id: DEV-PASSPHRASE1
    name: dev-mysql-passphrase
    group: dev-password
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42124
    user: dev
    key: ${KEYDIR}/id_ed25519_dev_pass
    hostkey: ${FP_MULTIDB}
    modules:
      - type: terminal
      - type: database
        name: mysql
        engine: mysql
        local-port: 33903
        target: db-mysql.molecp.test:3306
      - type: files
        path: /home/dev/files
      - type: mount
        path: /home/dev/files
        mount: molecp-dev-multidb
  # dev-files: file accounts without a terminal or mount, and a local folder
  - id: DEV-SFTP-ONLY
    name: dev-sftp-only
    group: dev-files
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42125
    user: upload
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_SFTP}
    modules:
      - type: files
        path: /upload/files
        ai: auto
        summaries: session
  - id: DEV-SCP-ONLY
    name: dev-scp-only
    group: dev-files
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42126
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_SCP}
    modules:
      - type: files
        path: /home/dev/files
        protocol: scp
        ai: auto
        summaries: never
  # dev-logs: log modules (ADR 0062) – full mode (jq), reduced mode (no jq), minimal mode (SFTP only)
  - id: DEV-LOGS-JQ
    name: dev-logs-jq-key
    group: dev-logs
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42130
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_LOGS}
    modules:
      - type: terminal
      - type: logs
        name: access
        format: pattern
        path: /var/log/nginx/access.log
        pattern: '{remote_addr} - {remote_user} [{time:%d/%b/%Y:%H:%M:%S %z}] "{method} {path} {protocol}" {status} {bytes} {referer:quoted} {user_agent:quoted}'
        ai: auto
        mask-ips: yes
      - type: logs
        name: errors
        format: pattern
        path: /var/log/nginx/error.log
        rotated: no
        pattern: '{time:%Y/%m/%d %H:%M:%S} [{level}] {pid}#{tid}: {message}'
      - type: logs
        name: events
        format: json
        path: /var/log/app/events.json
        ai: auto
      - type: logs
        name: audit
        format: csv
        path: /var/log/app/audit.csv
        delimiter: ';'
      - type: logs
        name: jobs
        format: logfmt
        path: /var/log/app/jobs.log
        time-field: ts
  - id: DEV-LOGS-NOJQ
    name: dev-logs-nojq-key
    group: dev-logs
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42131
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_LOGS_NOJQ}
    modules:
      - type: terminal
      - type: logs
        name: access
        format: pattern
        path: /var/log/nginx/access.log
        pattern: '{remote_addr} - {remote_user} [{time:%d/%b/%Y:%H:%M:%S %z}] "{method} {path} {protocol}" {status} {bytes} {referer:quoted} {user_agent:quoted}'
        ai: auto
        mask-ips: yes
      - type: logs
        name: errors
        format: pattern
        path: /var/log/nginx/error.log
        rotated: no
        pattern: '{time:%Y/%m/%d %H:%M:%S} [{level}] {pid}#{tid}: {message}'
      - type: logs
        name: events
        format: json
        path: /var/log/app/events.json
        ai: auto
      - type: logs
        name: audit
        format: csv
        path: /var/log/app/audit.csv
        delimiter: ';'
      - type: logs
        name: jobs
        format: logfmt
        path: /var/log/app/jobs.log
        time-field: ts
  - id: DEV-LOGS-SFTP
    name: dev-logs-sftp-key
    group: dev-logs
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42125
    user: upload
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_SFTP}
    modules:
      - type: logs
        name: access
        format: pattern
        path: /upload/logs/nginx/access.log
        pattern: '{remote_addr} - {remote_user} [{time:%d/%b/%Y:%H:%M:%S %z}] "{method} {path} {protocol}" {status} {bytes} {referer:quoted} {user_agent:quoted}'
        ai: auto
        mask-ips: yes
      - type: logs
        name: errors
        format: pattern
        path: /upload/logs/nginx/error.log
        rotated: no
        pattern: '{time:%Y/%m/%d %H:%M:%S} [{level}] {pid}#{tid}: {message}'
      - type: logs
        name: events
        format: json
        path: /upload/logs/app/events.json
        ai: auto
      - type: logs
        name: audit
        format: csv
        path: /upload/logs/app/audit.csv
        delimiter: ';'
      - type: logs
        name: jobs
        format: logfmt
        path: /upload/logs/app/jobs.log
        time-field: ts
  - id: DEV-LOCAL-FOLDER
    name: dev-local-folder
    group: dev-files
    teams:
      - dev
    modules:
      - type: folder
        name: samples
        path: ${LOCALDIR}
        max-age: 72
  # dev-mcp: MCP servers without SSH
  - id: DEV-MCP-DIRECT
    name: dev-mcp-oauth-direct
    group: dev-mcp
    teams:
      - dev
    modules:
      - type: mcp
        name: common
        url: ${MCP_OAUTH_URL}
        auth: oauth
  - id: DEV-MCP-OPEN
    name: dev-mcp-open-direct
    group: dev-mcp
    teams:
      - dev
    modules:
      - type: mcp
        name: open
        url: ${MCP_OPEN_URL}
        auth: none
  # dev-api: REST API modules (ADR 0060) – testenv/api/server.py, one module per login kind
  - id: DEV-API-DIRECT
    name: dev-api-direct
    group: dev-api
    teams:
      - dev
    modules:
      - type: api
        name: open
        base-url: ${API_DIRECT_URL}/none
        spec: /spec/openapi-3.1.yaml
        exclude:
          - deleteCustomer
      - type: api
        name: key
        base-url: ${API_DIRECT_URL}/apikey
        spec: /spec/openapi-3.0.json
        auth: api-key
        key-in: header
        key-name: X-Api-Key
      - type: api
        name: basic
        base-url: ${API_DIRECT_URL}/basic
        spec: /spec/openapi-3.0.json
        auth: basic
        user: dev
      - type: api
        name: digest
        base-url: ${API_DIRECT_URL}/digest
        spec: /spec/openapi-3.0.json
        auth: digest
        user: dev
      - type: api
        name: client
        base-url: ${API_DIRECT_URL}/oauth
        spec: /spec/openapi-3.0.json
        auth: oauth-client
        token-url: ${API_DIRECT_URL}/oauth2/token
        client-id: molecp-test
      - type: api
        name: code
        base-url: ${API_DIRECT_URL}/oauth
        spec: /spec/openapi-3.0.json
        auth: oauth-code
        authorization-url: ${API_DIRECT_URL}/oauth2/authorize
        token-url: ${API_DIRECT_URL}/oauth2/token
        client-id: molecp-test
      - type: api
        name: device
        base-url: ${API_DIRECT_URL}/oauth
        spec: /spec/openapi-3.0.json
        auth: oauth-device
        device-url: ${API_DIRECT_URL}/oauth2/device
        token-url: ${API_DIRECT_URL}/oauth2/token
        client-id: molecp-test
      - type: api
        name: oidc
        base-url: ${API_DIRECT_URL}/oauth
        spec: /spec/openapi-3.0.json
        auth: oidc
        discovery-url: ${API_DIRECT_URL}/.well-known/openid-configuration
        client-id: molecp-test
      - type: api
        name: aws
        base-url: ${API_DIRECT_URL}/aws
        spec: /spec/openapi-3.0.json
        auth: aws-sigv4
        region: eu-test-1
        service: billing
  # the same API behind the jump host: the module's own tunnel (bearer token, Swagger 2.0 description)
  - id: DEV-API-TUNNEL
    name: dev-api-tunnel
    group: dev-api
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42122
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_JUMP}
    modules:
      - type: api
        name: billing
        base-url: http://api-rest.molecp.test:8080/bearer
        local-port: 48995
        spec: /spec/swagger-2.0.json
        auth: bearer
  # dev-forward: a web app only reachable inside the network, opened through an SSH forward (no terminal)
  - id: DEV-WEB-FORWARD
    name: dev-web-forward
    group: dev-forward
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42122
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_JUMP}
    modules:
      - type: forward
        name: web
        local-port: 48310
        target: web-internal.molecp.test:8080
        open: http://127.0.0.1:48310/
  # the same forward on a login without port forwarding (AllowTcpForwarding no): logs in, then the first connection
  # is refused – the tunnel shows "Port forwarding not allowed for this login"
  - id: DEV-WEB-NOFORWARD
    name: dev-web-noforward
    group: dev-forward
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42127
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_NOFORWARD}
    modules:
      - type: terminal
      - type: forward
        name: web
        local-port: 48311
        target: web-internal.molecp.test:8080
        open: http://127.0.0.1:48311/
  # the same forward on a login whose shell is /sbin/nologin: tunnel and files work, the terminal is refused before a
  # window opens ("The server allows no shell for this login")
  - id: DEV-WEB-NOLOGIN
    name: dev-web-nologin
    group: dev-forward
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42129
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_NOLOGIN}
    modules:
      - type: terminal
      - type: files
        path: /home/dev/files
      - type: forward
        name: web
        local-port: 48312
        target: web-internal.molecp.test:8080
        open: http://127.0.0.1:48312/
  # dev-otp: test key AND a one-time code (askpass kind code – never saved, never sent automatically, ADR 0024)
  - id: DEV-OTP-CODE
    name: dev-otp-code
    group: dev-otp
    teams:
      - dev
    host: ${HOST_ADDR}
    port: 42128
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_OTP}
    modules:
      - type: terminal
      - type: files
  # dev-hostkey: pinned host key mismatch
  - id: DEV-WRONG-HOSTKEY
    name: dev-wrong-hostkey
    group: dev-hostkey
    teams:
      - dev
    host: localhost
    port: 42124
    user: dev
    key: ${KEYDIR}/id_ed25519_dev
    hostkey: ${FP_WRONG}
    modules:
      - type: terminal
      - type: files
      - type: database
        name: mysql
        engine: mysql
        local-port: 33904
        target: db-mysql.molecp.test:3306
YAML
chmod 644 dev-connections.yaml
echo "Wrote dev-connections.yaml (host $HOST_ADDR)"

if [ "$START" = no ]; then
    credentials
    echo
    echo "Next (where Docker runs): testenv/setup.sh – starts the containers and checks every login"
    exit 0
fi
if ! docker info >/dev/null 2>&1; then
    echo "Docker is not running – start it, then run testenv/setup.sh again (or --no-start to only write the files)."
    exit 1
fi

# 5. Containers: recreated with the current .env (a restart keeps the old environment); the database volumes are reset
#    unless --keep-data – their users and passwords are created only on a fresh volume.
if [ "$KEEP_DATA" = no ]; then
    echo "Resetting the containers and database volumes (dummy data)…"
    docker compose down -v --remove-orphans >/dev/null 2>&1 || true
fi
echo "Starting the containers…"
docker compose up -d --build --force-recreate --wait --wait-timeout 300

echo
if check_all; then
    echo
    echo "All checks passed – the test servers work."
else
    echo
    echo "Some checks failed (see above) – `docker compose logs <service>` shows why."
fi
credentials
