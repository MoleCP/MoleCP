# Elasticsearch
Status: done in code 2026-12-27
## Goal
Business data in Elasticsearch 8 in the Data tab and for AI assistants, read-only, with data rules (user, translated: "the plan with an ADR
draft for the real integration … do not forget the Docker containers for testing … then the complete implementation with the README").
## Decisions
ADR 0084. In short: own engine over curl, Dev Tools syntax parsed and rebuilt, closed list of endpoints, structure from the mapping, own data
rule check with the grammar of Redis.
## Steps
- [x] `testenv`: `db-elastic` (8.19, HTTPS + logins like a new installation), dummy data, module `elasticsearch` (48906), check in `setup.sh`
- [x] `molecp-core`: engine, validation, `DataRule::parse_for`
- [x] `molecp-sql`: `elastic.rs` (requests, answers → rows, mapping, errors), `elastic_rules.rs` (guard, role text), self-test cases
- [x] `molecp-data`: curl transport, catalog, structure, Data tab, MCP, data rules
- [x] `molecp-app` + `ui`: engine in editor / logins / Data page / Data Catalog, Requirements (curl), mocks
- [x] README, user guide, CHANGELOG, `.ai/`
## Verification
Done against Elasticsearch 8.19.0: pages, filters, sorting, count, aggregations, documents, structure, logins (password, API key, wrong ones, a user
that may only read), http/https mismatch, refused writes with a user that may write. Data rules: 837 requests (every listed form, 24 fields in 35
kinds of request), each on two data sets that differ only in excluded values – same answers. Not tested: the way through the SSH containers of
`testenv` (their image could not be built in the cloud session), the app on a real desktop, field limits of the role text (needs a paid license).

Unit and self-test cases; `elastic_e2e.rs` and `data_rules_elastic.rs` against `db-elastic`; UI tests against the mocks; `tests/regression.sh`.
## Open points
- ES|QL, exports beyond 10,000 documents, OpenSearch → backlog.
