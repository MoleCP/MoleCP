# 0047 Cloud access: AWS Session Manager as a fixed ProxyCommand, TLS per database module
**Status:** accepted (2026-12-01) – extends 0033 (connections and modules), 0027 / 0019 (database clients); 0046's
`dbname=` rule stays

**Context:** The user asked (translated) "what would be needed to support AWS and Azure databases / file storages –
does it work already or can it be simplified?". What already worked without code: a database in a VPC / VNet
behind an SSH bastion VM (`database` module with `target: <endpoint>:5432`), Azure Blob Storage through its built-in
SFTP endpoint and S3 through AWS Transfer Family (both a plain `files` module). Two gaps: (1) many AWS setups have
**no SSH port at all** – instances are reached through Systems Manager Session Manager (`aws ssm start-session`),
which ssh can use only as a `ProxyCommand`; a connections file never may carry a command (shared files come from
chat). (2) Cloud databases demand TLS (Azure: always; RDS with `rds.force_ssl`), and the clients connected with their
default "TLS if offered, certificate not checked" – there was no way to require TLS or check the certificate.

**Decision:**
- **`cloud:` block on a connection** with a fixed `type`; the only type is `aws-ssm` (`region` required, `profile`
  optional). `host` is the instance id (`i-` + 8/17 hex, `mi-` + 17 hex). The app renders a fixed command:
  `ProxyCommand <aws> ssm start-session --target %h --document-name AWS-StartSSHSession --parameters portNumber=%p
  --region <region> [--profile <profile>]` – on the host block and on its `-sftp` alias when the mount has no own
  host. Region and profile pass only as plain names (`models::is_aws_region`, `is_valid_alias`), so nothing ever
  needs quoting; the file never contributes a command or an option. Checked in `Connection::problem` and again in
  `ServerEntry::unsafe_value_problem` (login test of unsaved drafts). `cloud` and `via` exclude each other; an SSM
  connection can itself be a **jump host** (`via: <it>` from other connections = RDS behind an SSM instance).
- The user's own SSH export writes `aws`; the app-internal config names the detected binary through
  `/usr/bin/env PATH=<plugin dir>:<aws dir>:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin <aws>`
  (`molecp_engine::config::aws_command`): a GUI app has a minimal `PATH` and the AWS CLI finds the Session Manager
  plugin only there. Never `$PATH` – ssh runs the command with the user's shell, and fish would split a list variable.
  Tested with a fake `aws` that runs `sshd -i`: bash, zsh and sh as login shell log in.
- No `ConnectTimeout` on a cloud host (like a host behind a jump host): the CLI may refresh an SSO token first.
- The AWS login is the user's (`aws sso login` / `aws configure`); the app never stores AWS credentials. CLI errors
  in ssh's log become a next step (`ssh_output::cloud_session_problem`: plugin missing, SSO expired, profile without
  login, `TargetNotConnected`, `AccessDenied`). Settings → Requirements lists "AWS CLI + Session Manager plugin"
  (missing = orange only while a `cloud` connection exists). The import review names an incoming `cloud` block as a
  risk (it runs the user's AWS CLI with that profile).
- **`tls:` on a database module**: `prefer` (default, unchanged behavior, not written), `require` (MySQL
  `--ssl-mode=REQUIRED`; MariaDB's client `--ssl --disable-ssl-verify-server-cert` – 11.4+ checks by default and
  127.0.0.1 never matches; psql `sslmode='require'`), `verify` (**PostgreSQL only**: `sslmode='verify-full'
  sslrootcert='system' host='<target host>' hostaddr='127.0.0.1'` – libpq connects to the tunnel and checks the
  certificate against the target's name and the system CAs; libpq 16+). The keys are appended to the quoted
  `dbname=` connection string (`client::psql_conninfo`); `host` is one quoted value and `hostaddr` always the tunnel,
  so a hostile target name cannot redirect the password (checked with psql 16: a name containing
  `' hostaddr='192.0.2.1` stays the certificate name). `verify` needs a `host:port` target and is refused for MySQL:
  the MySQL clients cannot check a name other than the one they connect to. The MySQL flavor comes from the client's
  resolved file name (`/usr/bin/mysql` → `mariadb` on most distributions).

**Not done (backlog):** Azure Bastion (`az network bastion tunnel` opens a local port, no stdio – would need a managed
background process per connection); a database without SSH (public endpoint); IAM / Entra ID token logins for
databases (short-lived tokens from `aws rds generate-db-auth-token` / `az account get-access-token`); S3 / Blob
through their APIs (a new file protocol; SFTP gateways cover it for now).

**Rejected:** a free `proxy-command:` field (a shared file would run any command); putting AWS keys into the secret
store (the CLI's own login is the source of truth and supports SSO); `tls: verify` for MySQL by pointing the client
at the remote host name through `/etc/hosts` tricks.
