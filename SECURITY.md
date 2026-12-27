# Security

MoleCP handles SSH logins (security-key PINs, passphrases, passwords), the macOS Keychain / Linux Secret Service and
read-only database access for AI assistants. Security reports are very welcome.

## Reporting a vulnerability

Please **do not open a public issue**. Report it privately via
[GitHub Security Advisories](https://github.com/MoleCP/MoleCP/security/advisories/new) with:

- what an attacker can do and under which conditions (local user, shared `connections.yaml`, MCP client, remote
  server output, …),
- steps or a proof of concept,
- the version (Settings → General → Version, incl. build time) and the OS.

You get an answer within a few days. Please give us time to fix it before you publish details.

## Scope and design

The safety rules the code must keep are written down in [`.ai/rules/30-ssh-security-keys.md`](.ai/rules/30-ssh-security-keys.md)
and the decision records in [`.ai/decisions/`](.ai/decisions/) – e.g. the askpass peer check (ADR 0022), read-only SQL
(`ReadOnlySQL` + read-only transaction), shared connection files as untrusted input (ADR 0033), AI file access
(ADR 0037) and the 2026-12-22 security-check hardening (ADR 0073). A way around one of them is a vulnerability.

**Data that AI assistants read leaves the computer:** rows, log lines, files and API answers go to the provider of the
assistant's model, unless that model runs locally. MoleCP decides what an assistant can read (your approval, AI access per
module, data rules – ADR 0083), not what happens to it afterwards. The hard limit is on the server: database and SSH users
with few rights. See [What leaves your computer](docs/guide/user-guide.md#what-leaves-your-computer).

Known limits (not vulnerabilities): the builds are ad-hoc signed and not notarized; on Linux every process of the
desktop session can read the Secret Service item; side-effect functions inside a `SELECT` are not caught by the SQL
check – use a read-only database user (for ClickHouse also one without the `SOURCES` privileges such as `URL`,
`REMOTE`, `FILE`, `S3`: its table functions are refused by name, a list that cannot be complete); with OpenSSH
older than 8.4 a server can imitate ssh's own passphrase and password prompts (newer versions mark server prompts – ADR 0046; Settings → Requirements flags an old ssh); the OAuth
login of a remote MCP server follows the login server its metadata names – MoleCP fetches that server's metadata and
endpoints (https, or the MCP server's own host) after your click on **Log in…**.
