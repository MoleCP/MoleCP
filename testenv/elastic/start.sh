#!/bin/bash
# Elasticsearch 8 for the dev environment (ADR 0085): security and HTTPS with the self-signed certificate the image makes
# on its own first start – the default of every new Elasticsearch 8. `dev` (password DEV_DB_PASSWORD) may write on
# purpose – MoleCP's request check must stop writes. Dummy data of the subscription shop is loaded once.
set -eu
seed() {
    local url=https://127.0.0.1:9200
    api() { # api <method> <path> [body on stdin]
        curl -fsSk -u "elastic:$ELASTIC_PASSWORD" -X "$1" -H 'Content-Type: application/json' "$url$2" ${3:+--data-binary @-} >/dev/null
    }
    until api GET '/_cluster/health?wait_for_status=yellow&timeout=1s' 2>/dev/null; do sleep 1; done
    api HEAD /seeded 2>/dev/null && return
    api PUT /_security/role/dev body <<<'{"cluster": ["monitor"], "indices": [{"names": ["*"], "privileges": ["all"]}]}'
    api PUT /_security/user/dev body <<<"{\"password\": \"$DEV_DB_PASSWORD\", \"roles\": [\"dev\"]}"
    # an API key user: reads only, without the right to see index statistics – like a login made for MoleCP
    api PUT /_security/role/reader body <<<'{"indices": [{"names": ["customers", "orders*"], "privileges": ["read", "view_index_metadata"]}]}'
    api PUT /_security/user/reader body <<<"{\"password\": \"$DEV_DB_PASSWORD\", \"roles\": [\"reader\"]}"
    api PUT /customers body </seed/customers.json
    # a rolling pair of indexes behind an alias, and a data stream with its hidden backing index
    api PUT /orders-000001 body </seed/orders.json
    api PUT /orders-000002 body </seed/orders.json
    api PUT /_index_template/app-events body <<<'{"index_patterns": ["app-events*"], "data_stream": {}, "template": {"settings": {"number_of_replicas": 0}, "mappings": {"properties": {"message": {"type": "text"}, "level": {"type": "keyword"}}}}}'
    api POST '/_bulk?refresh=true' body </seed/data.ndjson
    api PUT /seeded body <<<'{"settings": {"index.hidden": true, "number_of_replicas": 0}}'
}
seed &
exec /usr/local/bin/docker-entrypoint.sh eswrapper
