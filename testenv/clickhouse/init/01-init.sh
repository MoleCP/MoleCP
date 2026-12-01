#!/bin/bash
# Dummy data of the subscription shop for ClickHouse (ADR 0052): the user `dev` gets write grants on purpose – MoleCP's
# readonly setting must stop writes that pass the statement check (like the MySQL / PostgreSQL test users).
set -euo pipefail
clickhouse client -n <<SQL
CREATE DATABASE IF NOT EXISTS analytics;
CREATE TABLE analytics.page_views (
    ts DateTime,
    customer_id UInt32,
    plan LowCardinality(String) COMMENT 'basic, plus or pro',
    path String,
    city Nullable(String)
) ENGINE = MergeTree ORDER BY (ts, customer_id) COMMENT 'Page views of the shop';
INSERT INTO analytics.page_views VALUES
    ('2026-11-20 09:00:00', 1, 'basic', '/plans', 'München'),
    ('2026-11-20 09:05:00', 2, 'plus', '/checkout', 'Köln'),
    ('2026-11-21 10:00:00', 3, 'pro', '/account', NULL);
CREATE VIEW analytics.views_per_plan AS SELECT plan, count() AS views FROM analytics.page_views GROUP BY plan;
CREATE USER IF NOT EXISTS dev IDENTIFIED WITH sha256_password BY '${DEV_DB_PASSWORD}';
GRANT SELECT, INSERT, ALTER, CREATE TABLE, DROP TABLE ON analytics.* TO dev;
SQL
