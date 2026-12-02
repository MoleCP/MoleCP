#!/bin/sh
# Redis for the dev environment (ADR 0054): no default user; `dev` (password DEV_DB_PASSWORD) may run every command on
# purpose – MoleCP's command allowlist must stop writes. Dummy keys of the subscription shop are loaded once.
set -eu
redis-server --user default off --user dev on ">${DEV_DB_PASSWORD}" '~*' '&*' '+@all' --save '' &
server=$!
export REDISCLI_AUTH="$DEV_DB_PASSWORD"
until redis-cli --user dev --no-auth-warning ping >/dev/null 2>&1; do sleep 0.2; done
redis-cli --user dev --no-auth-warning >/dev/null <<'SEED'
HSET customer:1 name "Max Mustermann" city "München" plan basic
HSET customer:2 name "Erika Musterfrau" city "Köln" plan plus
HSET customer:3 name "Hans Beispiel" city Hamburg plan pro
SET session:abc123 "customer:1" EX 86400
SET session:def456 "customer:2" EX 86400
SET config:plans "basic,plus,pro"
RPUSH queue:mails "welcome:1" "invoice:2" "reminder:3"
SADD plan:pro:customers 3
SADD plan:plus:customers 2
ZADD leaderboard:orders 1 customer:1 2 customer:2 5 customer:3
XADD events:orders * customer 1 total 9.90 status paid
XADD events:orders * customer 2 total 19.90 status paid
SET greeting "Grüß Gott"
SELECT 1
SET cache:report:2026-11 "{\"orders\": 3, \"revenue\": 79.70}"
SEED
wait "$server"
