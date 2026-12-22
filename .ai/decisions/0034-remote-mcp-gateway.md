# 0034 Remote MCP servers through the MoleCP gateway
**Status:** accepted (2026-11-24, with the user; extends 0015 and 0025)
**Context:** Teams run MCP servers that are only reachable behind a jump host / on a port of a server, or behind a
domain with OAuth. Registering them in every AI client by hand means one login per client, tunnels the user has to
start, and no help finding the right one. MoleCP already owns tunnels, approvals and the data catalog.
**Decision:**
- An `mcp` module names a remote MCP server: `url`, optional `local-port` (then the URL's host:port is reached through
  a tunnel of the connection), `auth: none|oauth`. AI clients keep talking only to `molecp-cli --mcp`; MoleCP lists the
  remote tools (prefixed with the connection) and forwards calls (**gateway**). The CLI process never sees tokens:
  remote calls run in the app (control socket ops `remoteTools`, `remoteCall`).
- **Transport: the system `curl`** (macOS built-in, Linux package) started with an argument array; the request
  (URL, headers incl. the bearer token, body) goes in a curl config on **stdin** – never in argv. No HTTP/TLS crate
  (ADR 0001: nothing new to trust in the binary; curl is a Requirements entry like ssh). Streamable HTTP: JSON or
  SSE responses, `Mcp-Session-Id` kept per server.
- **OAuth 2.1** only on the user's click ("Log in" in the MCP tab): protected-resource and authorization-server
  metadata, dynamic client registration, PKCE S256, authorization code via a loopback listener on 127.0.0.1, refresh
  tokens. Tokens live in the secret store (account `mcp <connection id>/<module>`), never in files, logs or the UI.
- **Read by default.** The server's `readOnlyHint` is only a suggestion: on first use the user confirms or corrects
  the classification per tool (stored on this device). A changed tool (new, other description or schema) is
  blocked until confirmed again. Write tools are offered only while write access is on for that server (device
  setting, enabled with a warning) and every write call is approved in the app.
- Remote tools go into the data catalog (`catalog/mcp-<connection>@<module>.json`: names, descriptions, input
  schemas) so `find_data` can point to them.
**Consequences:** OAuth needs a browser window the user opened on purpose; a remote server's tools appear only after
the review. Requirements lists curl. Remote tools are outside MoleCP's read-only SQL guarantee – the review and the
per-call approval of write tools are the guard.
**Rejected:** an HTTP/TLS crate (new dependency to trust, ADR 0001); registering the remote server directly in the AI
clients (no catalog, no tunnel on demand, one login per client); trusting `readOnlyHint` (comes from the server).
**Addendum 2026-11-26:** the stdio server announces `tools.listChanged` and sends `notifications/tools/list_changed`
when the reviewed remote tools differ from the last `tools/list` (watcher thread, 5 s, one notice per change) –
clients read the list once at start, so tools confirmed later never reached a running session. Login and review are
also in the Connections tab (connection → "MCP login and tools", same card, linked both ways) and the Data tab error
offers "Log in…" / "Try again" (a locked saved login is `RemoteError::LoginLocked`, never "not logged in"). An AI call that needs a login asks
like a tunnel approval (`Approver::ask_remote_login`, dialog `mcpLogin`), runs the browser login and repeats the call
once; "Not Now" fails the call with a hint.
**Addendum 2026-12-15 (logins like API modules, values in Your settings):** an `mcp` module takes every login kind of
an API module (ADR 0060: `api-key`, `bearer`, `basic`, `digest`, `ntlm`, `negotiate`, `oauth-client`, `oauth-code`,
`oauth-device`, `oidc`, `aws-sigv4`, `mtls`) plus its own `oauth` (discovery + dynamic client registration, as
before; refused for API modules). One implementation serves both: `molecp_core::connections::HttpLogin` (keys, check,
rendering, import risks) and `molecp_data::http_login` (saved values, the parts a login adds to a request, client
credentials tokens, browser / device login). The secret store entry `mcp <connection id>/<module>` holds the same
JSON as an API module's; an entry of a former build (bare OAuth tokens) is still read. The values (key, token,
password, client secret, AWS key, certificate passphrase; for basic / digest / NTLM without `user` in the file also
the user name) are entered in Connections → the module → **Your settings → Login** (also for API modules), sent to
Rust once and never back, and never written to connections.yaml or an export – the file says only *how* to log in.
Certificate / key / CA files are device settings (`mcpRemote` / `apiModules`). **Test Login** there sends one request
with the saved login (MCP: a fresh session with `tools/list`; API: `GET` of the description on the API, else the
base URL) – 401 / 403 = refused, it never prompts beyond the normal unlock and needs a connected tunnel. An AI call
without a login asks only for browser kinds (`ask_remote_login`); a missing key / password fails with a hint to Your
settings.
**Addendum 2026-12-15 (review of unmarked tools):** a server without `readOnlyHint` got Write suggested for every tool;
one "Confirm" with write access off left none of its 74 tools for the assistant. Now a new tool without the hint has
no suggestion ("Choose…" in the card) and Confirm sends no decision for it – the backend still treats it as pending
(`ToolState::New(Write)`, never offered). "set all" / "set shown" choose for many tools at once. A tool set to Write is
**not** offered as read-only while write access is off (asked 2026-12-15, declined): MoleCP cannot keep an MCP tool from
writing – unlike an API operation, whose method shows it – so the switch would then let the writing tools run without
asking. Instead the card warns how many Write tools are not offered and links to "Allow writing tools…" (each call
asks). No suggestion from tool names – they come from the server like the hint.

**Addendum 2026-12-22 (registered client, fixed callback port):** an MCP gateway with a client registered for MCP
clients (no dynamic registration; Claude Code adds it with `claude mcp add --client-id … --callback-port 8765`) refused
MoleCP's own registration and, for the API browser logins, its random loopback port ("Invalid parameter:
redirect_uri"). `auth: oauth` takes an optional `client-id` (used instead of the dynamic registration; discovery stays)
and `scopes` (instead of the server's `scopes_supported`); `oauth`, `oauth-code` and `oidc` take an optional
`callback-port` (1024–65535). With a port the listener binds `127.0.0.1:<port>` and the redirect URI is
`http://localhost:<port>/callback` – the address Claude Code registers, so one client serves both; without one it stays
a free port and `127.0.0.1` (RFC 8252). A port in use (Claude Code logging in at the same time) is named in the error,
never another port taken. A waiting browser login can be cancelled (`molecp_data::login_wait`).
