# Dev install on CachyOS (app + Docker test servers)

For testing the Linux build against the Docker test environment (`testenv/`). CachyOS is Arch based and x86_64 only;
commands are for bash/zsh (CachyOS' default shell is fish – run `bash` first or adapt the `$(…)` parts).

## 1. System packages

`testenv/setup-linux.sh` does steps 1–2 and 4 interactively: it shows the missing packages (pacman, apt, dnf),
installs them only after asking, enables Docker, adds you to the `docker` group (asks), checks Secret Service, tray
host and security key, and offers to run the test environment setup. `--check` only reports. By hand:

```bash
sudo pacman -Syu
sudo pacman -S --needed openssh libfido2 sshfs fuse3 mariadb-clients postgresql \
    docker docker-compose docker-buildx gst-plugins-base gst-plugins-good zsh
```

- `libfido2` – security key support for OpenSSH + `fido2-token` (PIN retries in the app)
- `sshfs fuse3` – SFTP mounts and starting AppImages (`fusermount3`; the AppImage runtime is static, no `fuse2`)
- `mariadb-clients` – the `mariadb` client (Arch has no MySQL client; it reads MySQL 8 servers fine), `postgresql` – `psql`
- `gst-plugins-base gst-plugins-good` – media for WebKitGTK (without them the terminal shows "GStreamer element
  appsink not found" – harmless)
- `zsh` – only for building the app yourself (`rust/build.sh`)

Tray and secrets:

- **KDE Plasma** (CachyOS default): tray works out of the box. Secrets: System Settings → KWallet → enable KWallet and
  "Use KWallet for the Secret Service interface".
- **GNOME**: `sudo pacman -S --needed gnome-shell-extension-appindicator gnome-keyring`, enable the extension in the
  Extensions app, log out and in.

```bash
busctl --user list | grep org.freedesktop.secrets     # Secret Service running? (else secrets live only in memory)
```

## 2. Docker

```bash
sudo systemctl enable --now docker.service
sudo usermod -aG docker "$USER"          # docker group = root-equivalent; log out and in afterwards
docker run --rm hello-world
docker compose version
```

## 3. YubiKey

Access works through systemd's udev rules (`60-fido-id.rules`) for the logged-in user – no extra setup.

```bash
fido2-token -L                           # the key must be listed
```

Get the key handle onto this machine – **either** copy it from the Mac (`~/.ssh/id_ed25519_sk` is a handle, useless
without the YubiKey, still keep it 0600):

```bash
mkdir -p ~/.ssh && chmod 700 ~/.ssh
scp mac:.ssh/id_ed25519_sk ~/.ssh/        # or via your sync folder
chmod 600 ~/.ssh/id_ed25519_sk
```

**or**, for a resident (discoverable) key, download it from the YubiKey:

```bash
cd ~/.ssh && ssh-keygen -K && ls id_*_rk*      # PIN + touch; writes id_ed25519_sk_rk[_<user>] (+ .pub)
mv id_ed25519_sk_rk id_ed25519_sk && mv id_ed25519_sk_rk.pub id_ed25519_sk.pub   # adjust to the listed names
```

Public key (asks for the key file's passphrase if it has one):

```bash
ssh-keygen -y -f ~/.ssh/id_ed25519_sk > ~/.ssh/id_ed25519_sk.pub
```

## 4. Test servers (Docker)

Project folder on this machine (sync or copy), then:

```bash
cd ~/path/to/MoleCP
testenv/setup.sh --sk-pubkey ~/.ssh/id_ed25519_sk.pub   # keys, passwords (.env), dev-connections.yaml with local paths
cd testenv && docker compose up -d --build && docker compose ps
```

Changed the security key later: rerun `testenv/setup.sh`, then `docker compose up -d --force-recreate`.
Details and what each server tests: `testenv/README.md`. All test logins (SSH users, database login, passphrase,
MCP): `testenv/setup.sh --credentials`.

## 5. App

**Released AppImage** (newest GitHub release; run again to update):

```bash
curl -fsSL https://github.com/MoleCP/MoleCP/releases/latest/download/install-linux.sh | bash
```

**Prebuilt AppImage** (built on the Mac with `rust/build.sh` or `rust/build.sh --linux` → `rust/release/`) – the same
script installs a local file: `packaging/install-linux.sh rust/release/*_amd64.AppImage --no-start`, or by hand:

```bash
mkdir -p ~/Applications
cp rust/release/*_amd64.AppImage ~/Applications/MoleCP.AppImage
chmod +x ~/Applications/MoleCP.AppImage
~/Applications/MoleCP.AppImage       # logs go to this terminal
```

Keep the name without version: "Open at login" and the MCP setup store the AppImage's path – an update that
replaces the file under the same name keeps both working.

**Or build it here** (Docker, native x86_64 – a few minutes):

```bash
rust/build.sh --linux                     # → rust/release/*.AppImage + *.deb (arm64 too with qemu-user-static)
```

## 6. First start

1. Settings → Connections → *Import…* → `testenv/dev-connections.yaml` (*My file – import*).
2. Settings → SSH → Identities: the default identity's key → `~/.ssh/id_ed25519_sk` (used by the `*-yubikey`
   connections); the user may stay empty (the dev servers set `user: dev` themselves).
3. Settings → Connections: tick the dev connections for Connect. Settings → Requirements: everything green?
4. Connect `dev-mysql-yubikey` (YubiKey: PIN + touch for jump host 1/2 and server 2/2) or `dev-mysql-key` (no YubiKey).
5. Database login (Data tab, MCP): Settings → Connections → connection → database module → Your settings → Login → New Login…,
   user `dev`, password from `testenv/setup.sh --credentials`; assign the same login to the other dev servers.
   Without a login the Data tab shows `Access denied for user 'dev'@'localhost' (using password: NO)`.

Checklist for the Linux test (tray menu, notifications, Secret Service, sshfs mount, security key plug/unplug):
`.ai/plan/2026-11-linux.md` → platform checklist.

## Troubleshooting

```bash
docker compose -f testenv/compose.yaml logs -f ssh-jump ssh-mysql   # sshd log: rejected keys, auth methods
ssh -v -p 42122 dev@127.0.0.1                                # direct login test (YubiKey, identity from ~/.ssh)
fusermount3 -u ~/mnt/<name>                                  # stuck sshfs mount
journalctl --user -b | grep -i molecp                        # desktop notifications / tray errors
```
