#!/bin/sh
# Configures sshd for one role of the test environment and runs it in the foreground (log → docker logs).
#
# Environment:
#   SSH_USERS      space separated "name:mode[:uid]" – mode: key (public key, also security keys), password (password
#                  only), sftp (public key, SFTP only, chrooted to /srv/sftp, writable folder /srv/sftp/upload); uid
#                  fixed when another container must know the user by uid (MySQL auth_socket, db-mysql-socket)
#   SSH_PASSWORD   password of the "password" users (from testenv/.env)
#   SAMPLE_FILES   yes = put sample files into ~/files of the key users and /srv/sftp/upload/files of the sftp users
#                  (file browser, upload, drag, AI file access: text documents, hidden names, umlauts, symlinks)
#   SFTP_SUBSYSTEM no = no SFTP subsystem at all (SCP-only host: `sftp` fails, `scp -O` and `ls`/`find` work)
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

password_auth=no
sftp_users=""
for entry in ${SSH_USERS:-}; do
    name=${entry%%:*}
    rest=${entry#*:}
    mode=${rest%%:*}
    uid=""
    [ "$rest" = "$mode" ] || uid=${rest#*:}
    if ! id "$name" >/dev/null 2>&1; then
        if [ -n "$uid" ]; then
            addgroup -g "$uid" "$name"
            adduser -D -s /bin/sh -u "$uid" -G "$name" "$name"
        else
            adduser -D -s /bin/sh "$name"
        fi
    fi
    case "$mode" in
        password)
            [ -n "${SSH_PASSWORD:-}" ] || { echo "SSH_PASSWORD is not set"; exit 1; }
            echo "$name:$SSH_PASSWORD" | chpasswd
            password_auth=yes
            ;;
        key|sftp)
            # not locked ("!"): without PAM sshd refuses locked accounts even for public keys
            echo "$name:*" | chpasswd -e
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
            if [ "${SAMPLE_FILES:-no}" = yes ]; then
                if [ "$mode" = sftp ]; then sample_files /srv/sftp/upload/files "$name"; else sample_files "$home/files" "$name"; fi
            fi
            ;;
        *)
            echo "unknown mode $mode for $name"; exit 1 ;;
    esac
done

{
    echo "Port 22"
    echo "HostKey /etc/ssh/ssh_host_ed25519_key"
    echo "PubkeyAuthentication yes"
    echo "PasswordAuthentication $password_auth"
    echo "KbdInteractiveAuthentication no"
    echo "PermitRootLogin no"
    echo "UseDNS no"
    echo "AllowTcpForwarding yes"
    echo "AllowStreamLocalForwarding yes"
    echo "AllowAgentForwarding yes"
    echo "ClientAliveInterval 30"
    echo "LogLevel VERBOSE"
    [ "${SFTP_SUBSYSTEM:-yes}" = no ] || echo "Subsystem sftp internal-sftp"
    for name in $sftp_users; do
        echo "Match User $name"
        echo "    ChrootDirectory /srv/sftp"
        echo "    ForceCommand internal-sftp -d /upload"
        echo "    AllowTcpForwarding no"
        echo "    AllowStreamLocalForwarding no"
    done
} > /etc/ssh/sshd_config

exec /usr/sbin/sshd -D -e
