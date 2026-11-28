-- Deterministic dummy rows (no real persons). Test/fake rows follow the team rule of the glossary:
-- e-mail @example.com, "Max Muster…", is_test = 1, spam_reason_id set.
SET NAMES utf8mb4;
SET SESSION cte_max_recursion_depth = 100000;

USE shop_dev;

INSERT INTO customers (email, firstname, lastname, birthdate, city, zip, newsletter, segment, channels, sso_uuid, notes,
                       meta, is_test, created_at)
WITH RECURSIVE seq (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 2500)
SELECT
    CASE WHEN n % 97 = 0 THEN CONCAT('qa', n, '@example.com')
         ELSE CONCAT(LOWER(ELT(1 + n % 16, 'anna','ben','clara','david','emma','felix','greta','hannah','jonas',
                                         'lena','lukas','mia','noah','paul','sophie','max')),
                     '.', n, '@example.com') END,
    CASE WHEN n % 113 = 0 THEN 'Max'
         ELSE ELT(1 + n % 16, 'Anna','Ben','Clara','David','Emma','Felix','Greta','Hannah','Jonas','Lena','Lukas',
                  'Mia','Noah','Paul','Sophie','Max') END,
    CASE WHEN n % 113 = 0 THEN 'Mustermann'
         ELSE ELT(1 + (n * 7) % 12, 'Müller','Schmidt','Schneider','Fischer','Weber','Wolf','Wagner','Becker',
                  'Schulz','Hoffmann','Kraus','Öztürk') END,
    IF(n % 10 = 0, NULL, DATE_ADD('1950-01-01', INTERVAL (n * 37) % 20000 DAY)),
    ELT(1 + (n * 3) % 8, 'Berlin','München','Hamburg','Köln','Frankfurt','Leipzig','Dresden','Stuttgart'),
    LPAD((n * 7919) % 99999, 5, '0'),
    n % 3 = 0,
    ELT(1 + n % 10, 'new','new','new','regular','regular','regular','regular','regular','vip','vip'),
    IF(n % 4 = 0, NULL, ELT(1 + n % 3, 'email', 'email,phone', 'letter')),
    IF(n % 5 = 0, UUID_TO_BIN(UUID()), NULL),
    CASE WHEN n % 9 = 0 THEN 'Customer asked for a callback.\nPlease call after 17:00.'
         WHEN n % 14 = 0 THEN 'Address changed by phone'
         ELSE NULL END,
    IF(n % 4 = 0, NULL,
       JSON_OBJECT('source', ELT(1 + n % 3, 'web', 'app', 'partner'),
                   'device', ELT(1 + n % 3, 'desktop', 'mobile', 'tablet'),
                   'ab', JSON_OBJECT('test', CONCAT('T', n % 7), 'variant', IF(n % 2 = 0, 'A', 'B')),
                   'score', ROUND(n % 1000 / 7, 3),
                   'big_id', 9007199254740993 + n,
                   'tags', JSON_ARRAY('demo', ELT(1 + n % 6, 'basic','plus','pro','team','student','business')))),
    n % 61 = 0,
    DATE_ADD('2024-01-01 08:00:00', INTERVAL n * 173 MINUTE)
FROM seq;

INSERT INTO contracts (contract_no, customer_id, product, tariff, status, premium_yearly, start_date, end_date,
                       attributes, created_at)
WITH RECURSIVE seq (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 6000)
SELECT
    CONCAT('CT-', 2024 + n % 3, '-', LPAD(n, 6, '0')),
    1 + (n * 13) % 2500,
    ELT(1 + n % 6, 'basic','plus','pro','team','student','business'),
    ELT(1 + n % 3, 'Basis', 'Komfort', 'Premium'),
    ELT(1 + n % 8, 'active','active','active','active','active','cancelled','cancelled','pending'),
    ROUND(30 + (n * 7.31) % 400, 2),
    DATE_ADD('2024-01-01', INTERVAL n % 700 DAY),
    IF(n % 8 IN (5, 6), DATE_ADD('2024-01-01', INTERVAL n % 700 + 365 DAY), NULL),
    JSON_OBJECT('discount_pct', ELT(1 + n % 4, 0, 5, 10, 20), 'quota_mb', (1 + n % 50) * 100000,
                'options', JSON_ARRAY(IF(n % 2 = 0, 'support', 'backup'), 'online')),
    DATE_ADD('2024-01-01 09:00:00', INTERVAL n * 97 MINUTE)
FROM seq;

INSERT INTO leads (customer_id, product, source, converted, spam_reason_id, utm, created_at)
WITH RECURSIVE seq (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 9000)
SELECT
    IF(n % 3 = 0, NULL, 1 + (n * 17) % 2500),
    ELT(1 + (n * 5) % 6, 'basic','plus','pro','team','student','business'),
    ELT(1 + n % 3, 'web', 'app', 'partner'),
    n % 4 = 0,
    IF(n % 150 = 0, n, NULL),
    IF(n % 2 = 0, JSON_OBJECT('utm_source', ELT(1 + n % 4, 'google', 'newsletter', 'partner_xyz', 'black_friday'),
                              'utm_medium', IF(n % 3 = 0, 'cpc', 'email')), NULL),
    DATE_ADD('2024-01-01 00:00:00', INTERVAL n * 61 MINUTE)
FROM seq;

INSERT INTO payments (contract_id, due_date, amount, paid_at, method, iban_masked)
WITH RECURSIVE seq (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 12000)
SELECT
    1 + n % 6000,
    DATE_ADD('2024-01-01', INTERVAL n % 730 DAY),
    ROUND(5 + (n * 3.17) % 60, 2),
    IF(n % 11 = 0, NULL, DATE_ADD('2024-01-02 06:00:00', INTERVAL n % 730 DAY)),
    ELT(1 + n % 4, 'sepa', 'paypal', 'creditcard', 'invoice'),
    IF(n % 4 = 0, CONCAT('DE** **** **** **** ', LPAD(n % 10000, 4, '0'), ' ', LPAD(n % 100, 2, '0')), NULL)
FROM seq;

USE finance_dev;

INSERT INTO cost_centers VALUES
    (1, 'CC-100', 'Marketing'), (2, 'CC-200', 'Sales'), (3, 'CC-300', 'IT'), (4, 'CC-400', 'Finance'),
    (5, 'CC-500', 'Customer Service');

INSERT INTO bank_statements (booking_date, value_date, amount, currency, purpose, counterparty, iban,
                             matched_payment_id, raw)
WITH RECURSIVE seq (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 4000)
SELECT
    DATE_ADD('2024-01-01', INTERVAL n % 700 DAY),
    DATE_ADD('2024-01-01', INTERVAL n % 700 + n % 3 DAY),
    ROUND(IF(n % 5 = 0, -1, 1) * (10 + (n * 9.73) % 900), 2),
    IF(n % 50 = 0, 'CHF', 'EUR'),
    CONCAT('Beitrag CT-', 2024 + n % 3, '-', LPAD(n % 6000 + 1, 6, '0'), ' Ref ', HEX(n * 7919)),
    ELT(1 + n % 5, 'Max Mustermann', 'Erika Musterfrau', 'Partner GmbH', 'Example AG', 'PayPal Europe'),
    CONCAT('DE', LPAD(n % 100, 2, '0'), ' 5001 0517 ', LPAD(n, 10, '0')),
    IF(n % 3 = 0, NULL, n % 12000 + 1),
    IF(n % 7 = 0, CONCAT(':61:2401010101C', n, 'NTRFNONREF\n:86:166?00GUTSCHRIFT?20Beitrag'), NULL)
FROM seq;

INSERT INTO bookings (cost_center_id, booking_date, amount, text)
WITH RECURSIVE seq (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 1500)
SELECT 1 + n % 5, DATE_ADD('2024-01-01', INTERVAL n % 700 DAY), ROUND((n * 13.37) % 5000, 2),
       ELT(1 + n % 4, 'Licence', 'Travel', 'Campaign', 'Hardware')
FROM seq;

INSERT INTO `export 2026-11` VALUES (1, 'first'), (2, 'second');

-- row estimates for the table tree / catalog (information_schema.TABLES.TABLE_ROWS is 0 until analyzed)
ANALYZE TABLE shop_dev.customers, shop_dev.contracts, shop_dev.leads, shop_dev.payments,
    finance_dev.cost_centers, finance_dev.bank_statements, finance_dev.bookings,
    finance_dev.`export 2026-11`;
