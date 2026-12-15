# 0060 API modules: REST APIs for AI assistants from an OpenAPI / Swagger description
**Status:** accepted (2026-12-10, with the user – also the new dependency `saphyr-parser`, ADR 0001) – plan
`2026-12-api-modules.md`, mockup `../plan/mockups/api-modules.html`; built 2026-12-10 (Data tab tables from API
answers still open). Extends 0033 (modules), 0034
(curl transport, OAuth, tool review), 0040 (MCP log), 0043 (secrets), 0058 (OAuth client credentials).

**Context:** The user wants AI assistants to use REST APIs – internal ones behind jump hosts as well as public ones,
with as many login methods as possible – read-only by default, writing adjustable per endpoint (user, 2026-12-10).
Running an OpenAPI→MCP wrapper per API and adding it as an `mcp` module works today, but every team would have to
operate one server per API.

**Decision:**
- A module `type: api` (`base-url`, optional `local-port` for a tunnel, `spec`, `auth`, `ai`). MoleCP reads the
  API's OpenAPI 3.0 / 3.1 or Swagger 2.0 description (uploaded file or loaded from a URL on click), stores a
  normalized JSON copy in the data catalog (`catalog/api-<connection id>@<module>.json` – an external description
  lands there too, refreshed only on click; Data tab → Data Catalog shows it) and offers three MCP tools
  (`api_list`, `api_describe`, `api_call`) instead of one tool per operation.
- YAML descriptions are read with **`saphyr-parser`** (pure Rust YAML 1.2 event parser) into `serde_json::Value` by
  own code with limits (size, depth, operations, alias expansions). The own `molecp_core::yaml` stays for MoleCP's
  files.
- Pure logic in a new crate `molecp-api`; requests over the system curl with the config on stdin (ADR 0034).
- Login kinds: none, API key (header / query / cookie), bearer, basic, digest, NTLM / Negotiate, OAuth 2 client
  credentials / authorization code + PKCE / device code, OpenID Connect discovery, client certificates (mTLS, with
  any other kind), AWS SigV4; optional own CA file. Secrets only in `secrets.bin`, added by the app after the AI's
  request was checked – the AI never sees them.
- Read by default: `GET`/`HEAD`/`OPTIONS` are proposed as read, everything else as write; the user confirms or
  corrects each operation on this device. Write operations need write access for the module (default off) and an
  approval per call (ADR 0034). New or changed operations after a refresh are excluded until reviewed.
- **Excluded operations are invisible and refused** – filtered before `api_list`, `api_describe` and `find_data`; the
  last check before curl matches the built request (method + normalized path) against all exclusions, whatever operation
  the AI named, and method-override headers / `_method` fields are always refused. The AI gets the same neutral answer
  as for an unknown name; the refusal is an MCP activity entry with outcome **Excluded** – only in the Activity tab and
  only while the activity log is on (ADR 0040), nothing kept or shown elsewhere. Remote MCP tools use the same term
  (their "Blocked" is renamed **Excluded**, stored `blocked` still read). Team exclusions (`exclude:` / `include:`
  patterns in the module: operationId, `METHOD /path` with `*` / `**`, `tag:<name>`) travel with the connections file
  and cannot be undone on a device; the device review adds its own exclusions.
- The description and the AI's arguments are untrusted: the host is always `base-url` (never the description's
  `servers`), only declared parameters, path parameters encoded, a header deny list, no cross-host redirects, no
  remote `$ref`, answer cap and rate limit per module.

**Consequences:** one new dependency (`saphyr-parser`, plus `arraydeque`). NTLM / Negotiate / SigV4 depend on the
curl build – Requirements shows it. Request signing that needs private-key crypto (JWT bearer assertions,
vendor HMAC schemes) is not covered. API calls are outside the read-only SQL guarantee – the review and per-call
approval are the guard, as for remote MCP tools.

**Rejected:** one MCP tool per operation (hundreds of tools flood the client); trusting HTTP methods or the
description's hints alone; the description choosing the target host; `serde_yaml` (deprecated), `serde_yml`
(unsound releases), `yaml-rust2`, an external converter tool (`yq`); an HTTP crate (ADR 0001, 0034).
**Addendum 2026-12-15:** the login keys are shared with MCP modules (`HttpLogin`, ADR 0034 addendum 2026-12-15);
login values, the client certificate files and a login test are also in Connections → the module → Your settings.
