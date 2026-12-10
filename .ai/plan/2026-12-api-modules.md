# API modules – REST APIs for AI assistants from an OpenAPI / Swagger description
Status: planned (2026-12-10) – `saphyr-parser` approved by the user; mockup `mockups/api-modules.html`

## Goal
"Make as many API variants as possible available – not only internal ones, also ones with different login methods"
(user, 2026-12-10, translated). AI assistants work read-only by default; writing is a per-endpoint, per-device
choice like the remote MCP tool review (ADR 0034). The API description can be uploaded as a file or loaded from a
URL; YAML descriptions are converted to JSON inside the app. Docker containers in `testenv/` cover every variant.
Follow-up (user, 2026-12-10, translated): "exclude endpoints from the MCP in general, so that it does not even see
them" and "the Swagger documentation in the catalog – an external one should land in the catalog as well".
Proposed decision record: ADR 0060 (`.ai/decisions/0060-api-modules.md`).

## Decisions
- **New module `type: api`** (ADR 0033) instead of asking teams to run an OpenAPI→MCP wrapper (variant A in the
  chat): no extra server to operate, tunnels / logins / review / log come from MoleCP.
  ```yaml
  - type: api
    name: billing
    base-url: https://api.example.com/v2     # https; http only to loopback / through local-port
    local-port: 48940                        # optional: base-url host:port through a tunnel of this connection
    spec: https://api.example.com/v2/openapi.yaml   # URL | path on the API (/openapi.json) | "file" (uploaded)
    auth: oauth-code                         # see "Login kinds"
    ai: auto                                 # auto | named | off (like database / files)
  ```
  A connection without `host` may hold api modules (public APIs: like an MCP server reached by URL).
- **Description formats:** OpenAPI 3.0 / 3.1 (JSON or YAML), Swagger 2.0 (converted into the same internal model).
  `$ref` resolved inside the document only (no remote refs – a description never makes the app fetch other URLs),
  cycles cut, limits: 20 MB file, depth 64, ≤ 5 000 operations, YAML aliases ≤ 1 000 expansions (billion laughs).
- **YAML → JSON: `saphyr-parser` 0.4.x** (approved by the user 2026-12-10; pure Rust YAML 1.2 event parser,
  MIT/Apache-2.0, deps `arraydeque` + `thiserror` – the latter already in the workspace, MSRV 1.85). A small own builder
  turns its events into a `serde_json::Value` and enforces the limits above. Our own `molecp_core::yaml` stays for our
  files (block style only); OpenAPI files use flow style, anchors and multi-line scalars that it does not read.
  Rejected: `serde_yaml` (deprecated 2024), `serde_yml` (unsound releases, maintainer issues), `yaml-rust2` (older API,
  one more dependency), an external converter tool (`yq` etc.: another Requirements entry, not integrated).
- **New pure crate `molecp-api`** (no I/O): description parsing + Swagger 2 conversion, operation model, search,
  request building (path/query/header/cookie parameters, JSON / form bodies), checks, read/write classification,
  answer shaping. The I/O part (curl, secrets, store, MCP tools) lives in `molecp_data::api`.
- **Description sources:** "Load from URL" (button, through the module's tunnel when `local-port` is set, the
  module's login applied – many descriptions need it) and "Upload file…" (file dialog). "Refresh" reloads on click
  only. Operations that are new or changed after a refresh are excluded until reviewed again (ADR 0034 rule).
- **The description lives in the data catalog** (user's wish): uploaded or external, the app stores the normalized
  JSON in `catalog/api-<connection id>@<module>.json` (0600, folder 0700 – like the other catalog files) with its
  source (URL or file name), load time, SHA-256 of the original and the description's `info.version`. The external
  URL is never fetched again behind the user's back: the catalog shows its age and "Refresh"; an AI call works on the
  stored copy. Data tab → Data Catalog lists API modules beside databases and remote MCP servers: operations grouped
  by tag (method, path, summary, read / write / excluded), one operation's parameters, request body and answer
  schema, the source line with Refresh / Upload New Version / Show File. `find_data` ranks the operations the AI may
  see (never excluded ones). Reset removes the files (they are in the catalog folder already).
- **Login kinds** (secrets only in `secrets.bin` as `api <connection id>/<module>`, ADR 0043; the AI never sees
  them – they are added by the app after the AI's request was checked):
  | `auth` | What | Through |
  |---|---|---|
  | `none` | public API | – |
  | `api-key` | key in header / query / cookie, name configurable (`key-in`, `key-name`) | curl config |
  | `bearer` | static token (personal access tokens, GitHub, GitLab, …) | header |
  | `basic` | user + password | curl `user` |
  | `digest` | user + password | curl `--digest` |
  | `ntlm` / `negotiate` | Windows / Kerberos intranet APIs | curl `--ntlm` / `--negotiate` |
  | `oauth-client` | OAuth 2 client credentials (machine-to-machine) | ADR 0058 code |
  | `oauth-code` | OAuth 2 authorization code + PKCE, browser login on click, refresh tokens; client id (+ optional secret) given or dynamic registration | ADR 0034 code |
  | `oauth-device` | OAuth 2 device code (code shown in the app, user confirms in the browser) | new, small |
  | `oidc` | `openIdConnect` discovery URL → code flow | ADR 0034 metadata code |
  | `mtls` | client certificate + key (files chosen per device, key passphrase in the store), combinable with any other kind | curl `cert` / `key` / `pass` |
  | `aws-sigv4` | AWS-style signed requests (API Gateway, S3-compatible APIs): access key + secret, region, service | curl `--aws-sigv4` |
  Combination of several schemes (OpenAPI `security` with two keys, e.g. key + secret header): `headers` list of
  named secret headers. Per module optional `ca-file` (own CA for internal TLS) – never "insecure".
  Out of scope for now (backlog): JWT bearer assertions signed with a private key (Google service accounts – needs an
  RSA/ECDSA crate), vendor-specific HMAC request signatures, OAuth password grant (deprecated).
  The description's `securitySchemes` pre-fill the login form; the user confirms.
- **Read-only by default, adjustable (user's wish):** on first use every operation gets a proposed class – `GET`,
  `HEAD`, `OPTIONS` read, everything else write; the description's hints (`x-readonly`, GraphQL-style `/search`
  POST) only propose. The user corrects per operation (stored on this device). Write operations are offered to the
  AI only while write access is on for that module (device setting, default off, warning) and every write call is
  approved in the app (ADR 0034).
- **Excluded operations – invisible and refused** (user's wish, 2026-12-10: "excluded should really be excluded, not
  only invisible – catch and stop requests to it, and show them in Activity", translated):
  - *Invisible:* filtered out before anything reaches the MCP side – not in `api_list`, `api_describe`, `find_data`
    or the tool descriptions; schemas only an excluded operation uses are left out of `api_describe` as well.
  - *Refused at the request:* the last step before curl matches the **built request** (method + normalized path:
    percent-decoded once, `//` and trailing `/` folded, case as the description writes it) against every exclusion
    rule and every excluded operation's method + path template – independent of the operationId the AI named. So
    path parameter tricks (`%2F`, `%2e%2e`, `;`, a value that lands on an excluded path) and method overrides
    (`X-HTTP-Method-Override`, `X-HTTP-Method`, `X-Method-Override` headers, `_method` query / form fields – always
    refused, also for visible operations) cannot reach an excluded route. A refused request never leaves the app.
  - *Answer to the AI:* the same neutral text as for a name that does not exist ("operation not available") – no
    hint that it exists, nothing to argue with.
  - *Recorded:* every refusal is an MCP activity entry with outcome **Excluded** (client, module, method + path
    template, the matching rule – team rule or device choice; never parameter values) – only in the Activity tab
    and only while the activity log is on (ADR 0040, opt-in; user, 2026-12-10). With the log off nothing is kept and
    no counter or notice appears elsewhere: the request is refused either way, so nothing needs the user's action.
  - Same meaning for remote MCP tools (ADR 0034): their third review choice "Blocked" is renamed **Excluded**
    (one term per meaning – user, 2026-12-10); such tools are already not offered, and a call to one is refused and
    recorded the same way.
  Two levels, the stricter wins:
  - **Team** – in the connections file, travels with the team export:
    ```yaml
    exclude:                       # operationId, "METHOD /path" (`*` = one path segment, `**` = the rest), tag:<name>
      - tag:admin
      - DELETE /**
      - /users/*/password
      - exportAllCustomers
    ```
    The user cannot re-include a team exclusion on their device (shown locked with "excluded by the connections
    file"). The same patterns as `include:` (optional allowlist: only matching operations exist for the AI).
  - **Device** – the review list's third choice "Excluded" next to Read / Write, also in bulk (per tag, per method).
  New or changed operations after a refresh start as excluded until reviewed; a rule that matches nothing is shown as
  a hint (typo), never an error.
- **AI tools** (stdio server → control socket, like the file and monitor tools; not one tool per operation – big
  APIs have hundreds): `api_list` (APIs + operations, search with `|`), `api_describe` (one operation: parameters,
  body / response schema shortened), `api_call` (module, operationId, parameters, body). Answers: JSON pretty and
  capped (default 2 MB / module setting), status + selected headers (pagination links); the answer is wrapped as
  untrusted data. Operations go into `find_data` ranking.
- **Request checks (the description and the AI's arguments are untrusted):** target host always `base-url` (the
  description's `servers` only pre-fill it on creation); path parameters percent-encoded, `..` / `/` in a parameter
  refused; only parameters the operation declares; headers the AI sets come from the operation's declared header
  parameters minus a deny list (`Authorization`, `Cookie`, `Host`, `Proxy-*`, `X-Forwarded-*`); no redirects to
  another host and credentials never follow one; timeout; rate limit per module (default 60 calls / min – protects
  paid APIs and quotas); http to anything but loopback / tunnel is a warning like `is_unencrypted_mcp_url`.
- **Transport:** system `curl` with the config on stdin (`molecp_data::remote::send`, ADR 0034) – no HTTP crate.
- **MCP activity log** (ADR 0040): records module, operation, method + path template and outcome (ok / failed /
  denied by the user / **Excluded**) – never parameter values, never bodies or answers.
- **Data tab** (later phase): `GET` operations returning lists as tables through `remote_data`'s JSON → rows.

## Steps
- [x] ADR 0060 accepted; user OK for `saphyr-parser` (ADR 0001 addendum: reason in `Cargo.toml`)
- [x] `crates/api` (pure): YAML/JSON → `Value` with limits, OpenAPI 3.0/3.1 + Swagger 2 → `ApiSpec`, `$ref`
      resolution, operation search, classification proposal, request building + checks, answer shaping; self-test
      cases (hostile descriptions: foreign `servers`, `../` parameters, header injection, alias bombs, ref cycles,
      prompt-injection descriptions stay data) + unit tests
- [x] `core/src/connections.rs`: module `api` (fields above incl. `exclude` / `include` patterns, checked as
      untrusted input), problems, round trip, `40-connections.md` example,
      fixture `tests/fixtures/shop.yaml` + golden update
- [x] `data/src/api.rs`: description store (load URL / upload / refresh), curl requests per login kind, OAuth flows
      (reuse ADR 0034 / 0058 code, device flow new), rate limit, tool answers; control ops `apiTools` / `apiCall`;
      stdio tools; MCP log kind; Reset removes `catalog/api-*.json` and the `api …` secrets
- [x] Data tab → Data Catalog: API section (operations by tag, detail with schemas, source + Refresh / Upload New
      Version / Show File, excluded operations greyed with the reason); `find_data` ranking of visible operations
- [x] Remote MCP review: "Blocked" → "Excluded" (UI labels in `RemoteServerCard.vue` / `ToolsPane.vue`, types,
      mocks, guide; stored `access: blocked` read as excluded, written as `excluded` –
      `molecp_catalog::remote::Access`), refused calls recorded as Excluded
- [x] Excluded check on the built request + method-override refusal (`molecp-api`, self-test cases with `%2F`,
      `%2e%2e`, `;`, override headers / `_method`), MCP log outcome `excluded`, no counter outside the
      Activity tab
- [x] settings: per-module review (`apiReview`: read / write / excluded), write access, mTLS file paths,
      `ca-file` override
- [x] app commands `commands/servers/api.rs` + UI: module editor (login form pre-filled from `securitySchemes`),
      "Load from URL" / "Upload file…", operation review list (search, read/write/hidden, bulk by tag / method),
      login / test call, Settings → MCP section; mocks
- [~] Requirements: curl already listed – mark it needed for api modules (`Usage` flag); `ntlm` / `negotiate` /
      `aws-sigv4` need a curl build with that feature: check `curl -V` features and show it
      (done: `Usage::api` lists curl; the curl feature check is in the backlog)
- [x] `testenv/api/`: see Verification; `setup.sh` + `check_all` + README rows; `dev-connections.yaml` entries
      `dev-api-<auth>`
      (done as `dev-api-direct` with one module per login kind + `dev-api-tunnel`; no https/mTLS, no dynamic
      registration, no combined header keys in the test server – backlog)
- [x] Docs: guide section + screenshots (mock UI), CHANGELOG, `00-project.md` rows + files list, backlog

## Verification
- `testenv/api/` – one container `api-rest` (Python standard library only, like `mcp/`) serving a small shop API
  (customers, invoices, plans; GET lists + details, POST/PATCH/DELETE for the write path) under one route per login
  kind: none, api key in header / query / cookie, bearer, basic, digest, OAuth client credentials, OAuth code +
  PKCE (own mini authorization server with metadata + dynamic registration), device code, OIDC discovery, mTLS
  (own test CA, client certificate in `testenv/keys`), AWS SigV4 (signature verified by the server itself), two
  combined header keys. It serves its descriptions as OpenAPI 3.1 YAML, OpenAPI 3.0 JSON and Swagger 2.0, plus
  hostile variants (foreign `servers`, ref cycle, 2 000 generated operations, alias bomb, injected instructions in
  descriptions). Reachable twice: directly (public case, https with the test CA) and only from inside the docker
  network behind `ssh-jump` (tunnel case). `ntlm` / `negotiate` are tested only against curl's request (no
  domain controller in the testenv) – said so in the README.
- `crates/data/tests/api_e2e.rs` against it (`MOLECP_TEST_API_URL`, secrets from `testenv/.env`), self-test cases,
  `tests/regression.sh` (fixture round trip), the usual fmt / clippy / tests / vue-tsc, UI against the mocks, then
  the installed app with a real public API (e.g. a read-only public API without login and one with a personal token).
- What only the user can test: OAuth logins of their real providers, NTLM / Kerberos in the company network.

## Open points
- Uploaded descriptions in a team export: embed the JSON in a separate export file, or share only `spec` URLs?
- APIs without any description: allow plain `GET` under `base-url` (read only, never write), or require a description?
- GraphQL APIs (introspection instead of OpenAPI) as a later variant of the same module?
- Default answer cap and rate limit per module – 2 MB / 60 per minute ok?
