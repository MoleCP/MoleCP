# 0084 Elasticsearch as a database engine
**Status:** accepted (2026-12-27) – extends 0027, 0031, 0054, 0083
**Context:** The user asked for the real integration of Elasticsearch (translated: "business data, Elasticsearch 8 … the plan
with an ADR draft for the real integration … do not forget the Docker containers for testing … then the complete
implementation"). Without code there were two ways: a port forward to Kibana, or an API module (ADR 0060) with a hand-made
OpenAPI file. Neither shows documents in the Data tab, knows the fields of an index or applies data rules.

**Decision:**
- `engine: elasticsearch` – a database module like MongoDB: a tunnel to `host:port` (a socket is refused), local ports 48xxx.
  The transport is the system's curl like ClickHouse over HTTP (ADR 0052 addendum): no new tool, no library. URL, login and
  body reach curl as config on stdin, never as arguments.
- **TLS:** a new Elasticsearch 8 speaks HTTPS only. `tls: require` = HTTPS without the certificate check (curl only sees
  127.0.0.1 behind the tunnel), `prefer` = plain HTTP, `verify` is refused like for the other engines. The app never tries the
  other one by itself – the login would go over the line in a way nobody chose. A connection that fails because of it says so.
- **Login:** the database logins of ADR 0031. User and password = Basic; **an empty user = the password is an API key** (the
  `encoded` value Kibana shows). The login's database is ignored.
- **Requests** are written as in Kibana's Dev Tools (assistants and users know it): `GET orders/_search` + a JSON body. The
  text is parsed (`molecp_sql::elastic`), never passed on: MoleCP builds the URL itself from a closed list – `_search`,
  `_count`, `_doc/<id>`, `_mapping`, `_cat/indices`, `_cat/aliases` – and sends the body it parsed. Everything else is refused, also
  read endpoints that keep state or reach further (`_pit`, `_scroll`, `_async_search`, `_sql`, `_msearch`, `_reindex`).
- An index is always named (`*` and lists are fine); clusters (`other:index`), date math, exclusions and `_all` are refused.
- **The body** may use a list of top-level keys. Refused anywhere: scripts (`script`, `script_fields`, `runtime_mappings`,
  `scripted_metric`, …) – they cost the server unlimited time and read any field; `pit` (it replaces the index in the URL).
  Elasticsearch has no read-only session: recommend a role with `read` and `view_index_metadata`.
- **What is there** comes from `_resolve/index` and `_mapping`, exact and without reading documents – unlike MongoDB's samples.
  Schema name `indices`: indexes, aliases and data streams. Indexes that start with a dot or are hidden are left out, also those of a data
  stream and numbered ones behind an alias (`orders-000001`, `customers-v3`); `products` stays next to its alias `products-active`, which
  may show only some of the documents. A series without an alias
  (`logs-2026.12.26`, `logs-2026.12.27`) is one entry `logs-*` when that pattern fits exactly its members.
- **Data tab:** documents as rows (`_id` first, nested values as JSON), filter = a query clause (`{"term": {"status": "paid"}}`)
  or plain text in Lucene syntax (`status:paid AND total:>10`). Sorting a `text` column uses its keyword sub-field. Aggregations
  become rows: one per bucket, nested buckets multiplied out. Without `size` a request gets the row limit instead of Elasticsearch's 10
  (0 with aggregations). `from` + `size` ends at 10,000 (`index.max_result_window`), also for exports.
- An answer with failed shards is an error (`allow_partial_search_results=false`): a wrong number is worse than none.
- **MCP:** the existing tools, no new names. `query` takes the Dev Tools text, `browse_table` the index with the same filter.

**Data rules (ADR 0083)** – an own check (`molecp_sql::elastic_rules`):
- **Grammar:** `customers`, `customers-*` (index, alias, data stream; `*`, `?`), `customers->email`, `*->email` – like Redis. `schema.table.column`
  cannot work: index names contain dots (`logs-2026.12.27`) and so do fields. A field rule counts wherever these path parts stand
  next to each other (`email` also closes `contact.email` and `email.keyword`).
- A rule for an alias or data stream counts for its indexes and the other way round; an alias over a closed index is closed.
- Other fields that hand the value on are closed too, read from the mapping: `alias` fields, the targets of `copy_to`, fields with a
  script, runtime fields. `flattened` fields and objects cannot be searched as a whole (the search reads every value inside).
- **The request** passes only with query and aggregation types that are listed, each with explicit field names (no `*`). Not listed:
  `query_string` (names fields inside a text), `more_like_this`, `highlight`, `suggest`, `inner_hits`, `top_hits`, `knn`, lookups in other
  indexes (`terms` with `index`, `geo_shape`, `percolate`).
- **The answer** loses the excluded fields from `_source` and `fields`; of a hit only known keys are kept. This is no masking – the field is missing,
  and a request that names it is an error.
- The mapping lists every field, so new and disappeared fields are noticed (`new-columns: review` works).
- The structure is read before every request of an assistant, also one of an index without rules.

**Rejected:** a Rust client crate (ADR 0001); Elastic's MCP server through the remote gateway (what it may read would be its
decision, no Data tab); `_sql` / ES|QL now (a second language with its own check – backlog); OpenSearch as an own engine name (its search API
is close and may work, but was not tested).
**Consequences:** two languages in the filter field. No Explain, no SQL completion. Excluded values inside free text
(`message`) stay readable, as with every engine. Requests with a field called `script` are refused.
**Checked** against Elasticsearch 8.19.0: every form of the request list and 24 fields in 35 kinds of request (837 requests), each on two data sets
that differ only in excluded values – same answers, no value in any. Found on the way: `term` on a `flattened` field, a `copy_to` target
and an `alias` field do return the excluded value on the server, so the mapping has to be part of the check.
