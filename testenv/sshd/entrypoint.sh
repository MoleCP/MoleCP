#!/bin/sh
# Configures sshd for one role of the test environment and runs it in the foreground (log → docker logs).
#
# Environment:
#   SSH_USERS      space separated "name:mode[:uid]" – mode: key (public key, also security keys), password (password
#                  only), sftp (public key, SFTP only, chrooted to /srv/sftp, writable folder /srv/sftp/upload),
#                  noforward (public key, no port forwarding – AllowTcpForwarding no), otp (public key AND a one-time
#                  code: keyboard-interactive over PAM with pam_google_authenticator, TOTP secret OTP_SECRET), nologin
#                  (public key, login shell /sbin/nologin: tunnels and SFTP work, a terminal or command does not); uid
#                  fixed when another container must know the user by uid (MySQL auth_socket, db-mysql-socket)
#   SSH_PASSWORD   password of the "password" users (from testenv/.env)
#   SAMPLE_FILES   yes = put sample files into ~/files of the key users and /srv/sftp/upload/files of the sftp users
#                  (file browser, upload, drag, AI file access: text documents, hidden names, umlauts, symlinks)
#   SFTP_SUBSYSTEM no = no SFTP subsystem at all (SCP-only host: `sftp` fails, `scp -O` and `ls`/`find` work);
#                  external = the sftp-server binary instead of internal-sftp (sshd starts it through the login shell –
#                  with /sbin/nologin SFTP fails, like on distributions that default to the binary)
#   LOG_SAMPLES    yes = dummy logs (ADR 0062) in /var/log (root:adm 0640 – the key users join the group adm) and, for
#                  the sftp users, in /srv/sftp/upload/logs: nginx access log (Combined Log Format, rotated .1 and
#                  .2.gz) and error log, JSON lines with nested keys, csv with a header, logfmt, an unreadable file
#   JQ             no = remove jq (the reduced mode: grep + gzip on the server, evaluated by the app)
#   OTP_SECRET     base32 TOTP secret of the "otp" users (from testenv/.env); `oathtool --totp -b "$OTP_SECRET"` in the
#                  container prints the current code (testenv/setup.sh --otp-code)
#
# Mounts: /keys/authorized_keys (public keys of the test keys + your security key), /hostkeys (pre-generated host
# key, so dev-servers.yaml can pin it with `hostkey:`).
set -eu

for key in /hostkeys/ssh_host_*_key; do
    install -m 0600 "$key" /etc/ssh/
    install -m 0644 "$key.pub" /etc/ssh/
done

# sample_files <folder> <owner> – dummy files only (neutral names, no real data); created once per container
sample_files() {
    files=$1
    [ -e "$files" ] && return 0
    mkdir -p "$files/reports/2026" "$files/exports" "$files/docs" "$files/empty folder" "$files/Ümlaut & Spaces" \
        "$files/.config"
    for i in $(seq 1 40); do
        printf 'id;product;amount\n%s;basic;%s.99\n' "$i" "$i" > "$files/exports/export_$i.csv"
    done
    printf 'Monthly report\n\nAll numbers are dummy data.\n' > "$files/reports/2026/report-11.txt"
    printf '{"server": "%s", "dummy": true, "items": [1, 2, 3]}\n' "$(hostname)" > "$files/config.json"
    head -c 5242880 /dev/urandom > "$files/random-5mb.bin"
    printf 'name with spaces\n' > "$files/Ümlaut & Spaces/file with spaces.txt"
    # SQLite sample database (ADR 0052): read on the server or as a local copy
    mkdir -p "$files/data"
    sqlite3 "$files/data/shop.db" <<'SQL'
CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, city TEXT, plan TEXT DEFAULT 'basic');
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customers(id), amount REAL, note TEXT);
CREATE INDEX orders_customer ON orders (customer_id);
CREATE VIEW plan_counts AS SELECT plan, count(*) AS n FROM customers GROUP BY plan;
INSERT INTO customers VALUES (1, 'Max Mustermann', 'München', 'pro'), (2, 'Erika Musterfrau', 'Köln', 'plus'),
    (3, 'Hans Beispiel', NULL, 'basic');
INSERT INTO orders VALUES (1, 1, 49.99, 'line1
line2'), (2, 2, 19.99, NULL), (3, 1, 49.99, 'tab	inside');
SQL
    # text documents for AI summaries (find_files / read_file / save_summary)
    cat > "$files/docs/plans.md" <<'DOC'
# Subscription plans (dummy)

| Plan  | Monthly | Seats | Support       |
|-------|---------|-------|---------------|
| basic | 9.99    | 1     | e-mail        |
| plus  | 19.99   | 5     | e-mail, chat  |
| pro   | 49.99   | 25    | phone, 24/7   |

Upgrades take effect at once, downgrades at the end of the billing period.
DOC
    cat > "$files/docs/onboarding.md" <<'DOC'
# Onboarding checklist (dummy)

1. Create the shop account and pick a plan.
2. Import the product catalog (CSV, semicolon separated).
3. Connect the payment provider in the sandbox first.
4. Go live after the test order went through.
DOC
    # hidden names: not shared with AI assistants unless the module says `hidden-files: yes`
    printf 'Hidden notes – only visible with hidden-files: yes\n' > "$files/.hidden-notes.txt"
    printf '[app]\ntoken = dummy-not-a-secret\n' > "$files/.config/app.ini"
    ln -s reports/2026/report-11.txt "$files/link-to-report.txt"
    ln -s /etc "$files/link-outside-home"
    chown -R "$2:$2" "$files"
}

# log_samples <folder> <group> – dummy log lines (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24 only), timed around
# the container's start so "last 24 hours" finds lines; created once per container
log_samples() {
    dir=$1
    [ -e "$dir/nginx/access.log" ] && return 0
    mkdir -p "$dir/nginx" "$dir/app"
    now=$(date -u +%s)
    # BusyBox awk's strftime takes no UTC flag – the container's zone is set for it
    export TZ=UTC
    # access_log <file> <lines> <newest unix time> <seconds between lines>
    access_log() {
        awk -v n="$2" -v end="$3" -v step="$4" 'BEGIN {
            split("/shop/plans /shop/plans/pro /api/cart /api/orders /wp-login.php /.env /login /static/app.js", paths, " ")
            split("200 200 200 201 404 404 302 200", codes, " ")
            split("GET GET POST GET GET GET POST GET", methods, " ")
            for (i = n - 1; i >= 0; i--) {
                t = end - i * step
                k = (i * 7) % 8 + 1
                ip = (k == 5 || k == 6) ? sprintf("198.51.100.%d", i % 5 + 1) : sprintf("192.0.2.%d", i % 40 + 1)
                if (i % 97 == 0) ip = "203.0.113.9"
                st = codes[k]; if (i % 53 == 0) st = 500
                agent = (k == 5 || k == 6) ? "scanner/1.0" : "Mozilla/5.0 (X11; Linux x86_64)"
                ref = (k == 4) ? "https://shop.example.com/cart" : "-"
                printf "%s - %s [%s] \"%s %s HTTP/1.1\" %d %d \"%s\" \"%s\"\n", ip, (i % 9 == 0 ? "max" : "-"), \
                    strftime("%d/%b/%Y:%H:%M:%S +0000", t), methods[k], paths[k], st, 100 + (i * 37) % 9000, ref, agent
            }
        }' > "$1"
    }
    access_log "$dir/nginx/access.log" 1500 "$now" 50
    access_log "$dir/nginx/access.log.1" 1000 $((now - 1500 * 50)) 80
    access_log "$dir/nginx/access.log.2" 800 $((now - 1500 * 50 - 1000 * 80)) 100
    gzip -f "$dir/nginx/access.log.2"
    awk -v end="$now" 'BEGIN {
        for (i = 99; i >= 0; i--) printf "%s [%s] %d#0: *%d %s, client: 192.0.2.%d, server: shop.example.com\n", \
            strftime("%Y/%m/%d %H:%M:%S", end - i * 600), (i % 4 == 0 ? "error" : "warn"), 10 + i % 3, i, \
            (i % 4 == 0 ? "open() \"/srv/www/.env\" failed (2: No such file or directory)" : "upstream response is buffered"), i % 40 + 1
    }' > "$dir/nginx/error.log"
    awk -v end="$now" 'BEGIN {
        split("login logout order.created order.paid plan.changed", events, " ")
        for (i = 599; i >= 0; i--) {
            e = events[i % 5 + 1]
            printf "{\"time\":\"%s\",\"level\":\"%s\",\"event\":\"%s\",\"user\":{\"id\":%d,\"plan\":\"%s\"},\"client\":{\"ip\":\"192.0.2.%d\"},\"amount\":%s,\"tags\":[\"shop\",\"%s\"]}\n", \
                strftime("%Y-%m-%dT%H:%M:%SZ", end - i * 120), (i % 17 == 0 ? "error" : "info"), e, 1000 + i % 50, \
                (i % 3 == 0 ? "pro" : i % 3 == 1 ? "plus" : "basic"), i % 40 + 1, (e ~ /^order/ ? sprintf("%d.99", 9 + i % 40) : "null"), e
        }
    }' > "$dir/app/events.json"
    awk -v end="$now" 'BEGIN {
        print "time;user;action;object;result"
        for (i = 299; i >= 0; i--) printf "%s;%s;%s;%s;%s\n", strftime("%Y-%m-%d %H:%M:%S", end - i * 300), \
            (i % 4 == 0 ? "erika" : "max"), (i % 3 == 0 ? "delete" : "update"), "customer/" (i % 25), (i % 11 == 0 ? "denied" : "ok")
    }' > "$dir/app/audit.csv"
    awk -v end="$now" 'BEGIN {
        for (i = 199; i >= 0; i--) printf "ts=%s level=%s msg=\"job finished\" job=%s duration_ms=%d\n", \
            strftime("%Y-%m-%dT%H:%M:%SZ", end - i * 240), (i % 13 == 0 ? "warn" : "info"), (i % 2 ? "invoices" : "reminders"), 50 + (i * 31) % 4000
    }' > "$dir/app/jobs.log"
    printf 'not for this login\n' > "$dir/secure.log"
    chown -R "root:$2" "$dir/nginx" "$dir/app"
    chmod 0750 "$dir/nginx" "$dir/app"
    find "$dir/nginx" "$dir/app" -type f -exec chmod 0640 {} +
    chown root:root "$dir/secure.log" && chmod 0600 "$dir/secure.log"
}

[ "${JQ:-yes}" = no ] && rm -f /usr/bin/jq
if [ "${LOG_SAMPLES:-no}" = yes ]; then
    log_samples /var/log adm
fi

password_auth=no
sftp_users=""
noforward_users=""
otp_users=""
for entry in ${SSH_USERS:-}; do
    name=${entry%%:*}
    rest=${entry#*:}
    mode=${rest%%:*}
    uid=""
    [ "$rest" = "$mode" ] || uid=${rest#*:}
    shell=/bin/sh
    [ "$mode" = nologin ] && shell=/sbin/nologin
    if ! id "$name" >/dev/null 2>&1; then
        if [ -n "$uid" ]; then
            addgroup -g "$uid" "$name"
            adduser -D -s "$shell" -u "$uid" -G "$name" "$name"
        else
            adduser -D -s "$shell" "$name"
        fi
    fi
    case "$mode" in
        password)
            [ -n "${SSH_PASSWORD:-}" ] || { echo "SSH_PASSWORD is not set"; exit 1; }
            echo "$name:$SSH_PASSWORD" | chpasswd
            password_auth=yes
            ;;
        key|sftp|noforward|otp|nologin)
            # not locked ("!"): without PAM sshd refuses locked accounts even for public keys
            echo "$name:*" | chpasswd -e
            [ "$mode" = noforward ] && noforward_users="$noforward_users $name"
            if [ "$mode" = otp ]; then
                [ -n "${OTP_SECRET:-}" ] || { echo "OTP_SECRET is not set"; exit 1; }
                otp_users="$otp_users $name"
                # pam_google_authenticator's file: secret, then options – no DISALLOW_REUSE (the setup check and the
                # app may log in twice within 30 s), a window of 3 codes for clock skew
                printf '%s\n" RATE_LIMIT 10 30\n" WINDOW_SIZE 3\n" TOTP_AUTH\n' "$OTP_SECRET" > "/home/$name/.google_authenticator"
                chown "$name:$name" "/home/$name/.google_authenticator"
                chmod 0400 "/home/$name/.google_authenticator"
            fi
            if [ "$mode" = sftp ]; then
                home=/srv/sftp
                sftp_users="$sftp_users $name"
                mkdir -p /srv/sftp/upload
                chown root:root /srv/sftp && chmod 0755 /srv/sftp
                chown "$name:$name" /srv/sftp/upload
            else
                home=/home/$name
            fi
            install -d -m 0700 -o "$name" -g "$name" "/home/$name/.ssh"
            install -m 0600 -o "$name" -g "$name" /keys/authorized_keys "/home/$name/.ssh/authorized_keys"
            if [ "${LOG_SAMPLES:-no}" = yes ]; then
                if [ "$mode" = sftp ]; then
                    log_samples /srv/sftp/upload/logs "$name"
                    chown "$name:$name" /srv/sftp/upload/logs
                else
                    addgroup "$name" adm 2>/dev/null || true
                fi
            fi
            if [ "${SAMPLE_FILES:-no}" = yes ]; then
                if [ "$mode" = sftp ]; then sample_files /srv/sftp/upload/files "$name"; else sample_files "$home/files" "$name"; fi
            fi
            ;;
        *)
            echo "unknown mode $mode for $name"; exit 1 ;;
    esac
done

# one-time codes go through PAM (only on hosts with otp users – the other hosts keep running without PAM): the code
# is the only PAM auth step, the key is checked by sshd itself (AuthenticationMethods publickey,keyboard-interactive)
sshd=/usr/sbin/sshd
kbd_auth=no
if [ -n "$otp_users" ]; then
    sshd=/usr/sbin/sshd.pam
    kbd_auth=yes
    cat > /etc/pam.d/sshd <<'PAM'
auth     required pam_google_authenticator.so
account  include  base-account
session  include  base-session
PAM
fi

{
    echo "Port 22"
    echo "HostKey /etc/ssh/ssh_host_ed25519_key"
    echo "PubkeyAuthentication yes"
    echo "PasswordAuthentication $password_auth"
    echo "KbdInteractiveAuthentication $kbd_auth"
    [ -z "$otp_users" ] || echo "UsePAM yes"
    echo "PermitRootLogin no"
    echo "UseDNS no"
    echo "AllowTcpForwarding yes"
    echo "AllowStreamLocalForwarding yes"
    echo "AllowAgentForwarding yes"
    echo "ClientAliveInterval 30"
    echo "LogLevel VERBOSE"
    case "${SFTP_SUBSYSTEM:-yes}" in
        no) ;;
        external) echo "Subsystem sftp /usr/lib/ssh/sftp-server" ;;
        *) echo "Subsystem sftp internal-sftp" ;;
    esac
    for name in $sftp_users; do
        echo "Match User $name"
        echo "    ChrootDirectory /srv/sftp"
        echo "    ForceCommand internal-sftp -d /upload"
        echo "    AllowTcpForwarding no"
        echo "    AllowStreamLocalForwarding no"
    done
    # a login that may not forward: ssh connects, the local port listens, every connection through it is refused
    # ("open failed: administratively prohibited") – the app ends such a tunnel with a clear message
    for name in $noforward_users; do
        echo "Match User $name"
        echo "    AllowTcpForwarding no"
        echo "    AllowStreamLocalForwarding no"
    done
    for name in $otp_users; do
        echo "Match User $name"
        echo "    AuthenticationMethods publickey,keyboard-interactive"
    done
} > /etc/ssh/sshd_config

exec "$sshd" -D -e
