# Runs once (empty data volume). Two databases so the catalog shows database.schema.table:
#   webstats   – tracking.events (jsonb, uuid, inet, timestamptz), tracking.sessions, reporting.daily_kpis + a view
#   crm        – public.tickets (text[], long text), public.agents
# Logins (the SSH users), read-only grants:
#   dev     – trusted, no password: dev-postgres-key works in the Data tab right after the import
#   pwuser  – password DEV_DB_PASSWORD: tests the database login feature on dev-multidb-password
# Sourced by the postgres image's entrypoint (bash, not executable on purpose).
# pg_hba is read when the server starts after the init scripts – the trust line must come before the image's catch-all.
sed -i '1i host all dev all trust' "$PGDATA/pg_hba.conf"
psql -v ON_ERROR_STOP=1 --username postgres <<SQL
CREATE ROLE dev LOGIN;
CREATE ROLE pwuser LOGIN PASSWORD '${DEV_DB_PASSWORD}';
CREATE DATABASE webstats;
CREATE DATABASE crm;
SQL

psql -v ON_ERROR_STOP=1 --username postgres --dbname webstats <<'SQL'
CREATE SCHEMA tracking;
CREATE SCHEMA reporting;

CREATE TABLE tracking.sessions (
    session_id   uuid PRIMARY KEY,
    customer_id  integer,
    started_at   timestamptz NOT NULL,
    device       text NOT NULL CHECK (device IN ('desktop', 'mobile', 'tablet')),
    ip           inet
);
COMMENT ON TABLE tracking.sessions IS 'Web sessions (dummy data)';

CREATE TABLE tracking.events (
    id           bigserial PRIMARY KEY,
    session_id   uuid NOT NULL REFERENCES tracking.sessions (session_id),
    occurred_at  timestamptz NOT NULL,
    event_type   text NOT NULL,
    page         text,
    payload      jsonb
);
CREATE INDEX events_occurred_idx ON tracking.events (occurred_at);
COMMENT ON COLUMN tracking.events.payload IS 'Event details as JSON';

CREATE TABLE reporting.daily_kpis (
    day       date NOT NULL,
    product   text NOT NULL,
    leads     integer NOT NULL,
    sales     integer NOT NULL,
    revenue   numeric(12, 2) NOT NULL,
    PRIMARY KEY (day, product)
);

INSERT INTO tracking.sessions
SELECT md5('s' || n)::uuid,
       CASE WHEN n % 4 = 0 THEN NULL ELSE 1 + (n * 13) % 2500 END,
       timestamptz '2024-01-01 00:00:00+01' + n * interval '17 minutes',
       (ARRAY['desktop', 'mobile', 'tablet'])[1 + n % 3],
       ('10.' || n % 250 || '.' || (n * 7) % 250 || '.' || (n * 13) % 250)::inet
FROM generate_series(1, 3000) AS n;

INSERT INTO tracking.events (session_id, occurred_at, event_type, page, payload)
SELECT md5('s' || (1 + n % 3000))::uuid,
       timestamptz '2024-01-01 00:00:00+01' + n * interval '3 minutes',
       (ARRAY['page_view', 'click', 'signup_start', 'signup_done', 'lead'])[1 + n % 5],
       (ARRAY['/basic', '/plus', '/pro', '/team', '/student', '/business', '/'])[1 + n % 7],
       CASE WHEN n % 3 = 0 THEN NULL
            ELSE jsonb_build_object('ab', jsonb_build_object('test', 'T' || n % 7, 'variant', CASE WHEN n % 2 = 0 THEN 'A' ELSE 'B' END),
                                    'duration_ms', (n * 37) % 5000, 'tags', jsonb_build_array('demo', 'dev')) END
FROM generate_series(1, 20000) AS n;

INSERT INTO reporting.daily_kpis
SELECT d::date, p, 20 + (extract(doy FROM d)::int * length(p)) % 80, 5 + extract(doy FROM d)::int % 20,
       round((100 + (extract(doy FROM d)::int * 17) % 900)::numeric * 1.19, 2)
FROM generate_series(date '2024-01-01', date '2025-12-31', interval '1 day') AS d,
     unnest(ARRAY['basic', 'plus', 'pro', 'team', 'student', 'business']) AS p;

CREATE VIEW reporting.monthly_revenue AS
    SELECT date_trunc('month', day)::date AS month, product, sum(revenue) AS revenue, sum(sales) AS sales
    FROM reporting.daily_kpis GROUP BY 1, 2;

GRANT USAGE ON SCHEMA tracking, reporting TO dev, pwuser;
GRANT SELECT ON ALL TABLES IN SCHEMA tracking, reporting TO dev, pwuser;
SQL

psql -v ON_ERROR_STOP=1 --username postgres --dbname crm <<'SQL'
CREATE TABLE agents (
    id    smallint PRIMARY KEY,
    name  text NOT NULL,
    team  text NOT NULL
);
CREATE TABLE tickets (
    id           serial PRIMARY KEY,
    customer_id  integer NOT NULL,
    agent_id     smallint REFERENCES agents (id),
    subject      text NOT NULL,
    body         text,
    status       text NOT NULL DEFAULT 'open',
    priority     smallint NOT NULL DEFAULT 3,
    tags         text[],
    created_at   timestamptz NOT NULL DEFAULT now()
);
INSERT INTO agents VALUES (1, 'Jana', 'Support'), (2, 'Tim', 'Support'), (3, 'Özlem', 'Sales'), (4, 'Ole', 'Sales');
INSERT INTO tickets (customer_id, agent_id, subject, body, status, priority, tags, created_at)
SELECT 1 + (n * 7) % 2500,
       CASE WHEN n % 6 = 0 THEN NULL ELSE 1 + n % 4 END,
       (ARRAY['Address change', 'Cancellation', 'Refund', 'Question about my tariff', 'Payment failed'])[1 + n % 5],
       CASE WHEN n % 4 = 0 THEN E'Hello,\nplease see the attachment.\n\nRegards' ELSE NULL END,
       (ARRAY['open', 'pending', 'closed', 'closed'])[1 + n % 4],
       1 + n % 5,
       CASE WHEN n % 3 = 0 THEN ARRAY['vip', 'callback'] ELSE ARRAY['standard'] END,
       timestamptz '2024-03-01 08:00:00+01' + n * interval '43 minutes'
FROM generate_series(1, 2500) AS n;
GRANT SELECT ON ALL TABLES IN SCHEMA public TO dev, pwuser;
SQL

# row estimates for the catalog (pg_class.reltuples is -1 until analyzed)
psql -v ON_ERROR_STOP=1 --username postgres --dbname webstats -c ANALYZE
psql -v ON_ERROR_STOP=1 --username postgres --dbname crm -c ANALYZE
