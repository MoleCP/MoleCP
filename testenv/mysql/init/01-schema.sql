-- Dummy schemas for the test environment (runs once, when the data volume is empty).
-- Column types cover what the Data tab colors / formats: ENUM, SET, JSON, DECIMAL, DATE/DATETIME, BINARY(16), TEXT with
-- line breaks, TINYINT(1), NULLs, foreign keys, indexes, a view.
SET NAMES utf8mb4;

CREATE DATABASE shop_dev CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci;
CREATE DATABASE finance_dev CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci;

USE shop_dev;

CREATE TABLE customers (
    id          INT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    email       VARCHAR(190) NOT NULL,
    firstname   VARCHAR(80)  NOT NULL,
    lastname    VARCHAR(80)  NOT NULL,
    birthdate   DATE         NULL,
    city        VARCHAR(80)  NOT NULL,
    zip         CHAR(5)      NOT NULL,
    newsletter  TINYINT(1)   NOT NULL DEFAULT 0,
    segment     ENUM('new','regular','vip') NOT NULL DEFAULT 'new',
    channels    SET('email','phone','letter') NULL,
    sso_uuid    BINARY(16)   NULL COMMENT 'SSO user (binary UUID)',
    notes       TEXT         NULL,
    meta        JSON         NULL,
    is_test     TINYINT(1)   NOT NULL DEFAULT 0 COMMENT 'internal test customer',
    created_at  DATETIME     NOT NULL,
    UNIQUE KEY uq_email (email),
    KEY idx_city (city),
    FULLTEXT KEY ft_notes (notes)
) COMMENT = 'One row per customer (dummy data)';

CREATE TABLE contracts (
    id              INT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    contract_no     VARCHAR(20)  NOT NULL,
    customer_id     INT UNSIGNED NOT NULL,
    product         ENUM('basic','plus','pro','team','student','business') NOT NULL,
    tariff          VARCHAR(40)  NOT NULL,
    status          ENUM('active','cancelled','pending') NOT NULL,
    premium_yearly  DECIMAL(10,2) NOT NULL,
    start_date      DATE         NOT NULL,
    end_date        DATE         NULL,
    attributes      JSON         NOT NULL,
    created_at      DATETIME     NOT NULL,
    UNIQUE KEY uq_contract_no (contract_no),
    KEY idx_product_status (product, status),
    CONSTRAINT fk_contracts_customer FOREIGN KEY (customer_id) REFERENCES customers (id)
) COMMENT = 'Subscription contracts – plan codes basic/plus/pro/team/student/business';

CREATE TABLE leads (
    id                INT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    customer_id       INT UNSIGNED NULL,
    product           ENUM('basic','plus','pro','team','student','business') NOT NULL,
    source            ENUM('web','app','partner') NOT NULL,
    converted         TINYINT(1)   NOT NULL DEFAULT 0,
    spam_reason_id    INT UNSIGNED NULL COMMENT 'set = spam lead (test)',
    utm               JSON         NULL,
    created_at        DATETIME     NOT NULL,
    KEY idx_created (created_at),
    CONSTRAINT fk_leads_customer FOREIGN KEY (customer_id) REFERENCES customers (id)
);

CREATE TABLE payments (
    id           INT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    contract_id  INT UNSIGNED NOT NULL,
    due_date     DATE          NOT NULL,
    amount       DECIMAL(10,2) NOT NULL,
    paid_at      DATETIME      NULL,
    method       ENUM('sepa','paypal','creditcard','invoice') NOT NULL,
    iban_masked  VARCHAR(34)   NULL,
    KEY idx_due (due_date),
    CONSTRAINT fk_payments_contract FOREIGN KEY (contract_id) REFERENCES contracts (id)
);

CREATE VIEW v_active_contracts AS
    SELECT c.id, c.contract_no, c.product, c.tariff, c.premium_yearly, cu.email, cu.city
    FROM contracts c JOIN customers cu ON cu.id = c.customer_id
    WHERE c.status = 'active' AND cu.is_test = 0;

USE finance_dev;

CREATE TABLE cost_centers (
    id    SMALLINT UNSIGNED NOT NULL PRIMARY KEY,
    code  VARCHAR(10)  NOT NULL UNIQUE,
    name  VARCHAR(100) NOT NULL
);

CREATE TABLE bank_statements (
    id                  INT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    booking_date        DATE          NOT NULL,
    value_date          DATE          NOT NULL,
    amount              DECIMAL(12,2) NOT NULL,
    currency            CHAR(3)       NOT NULL DEFAULT 'EUR',
    purpose             VARCHAR(255)  NOT NULL,
    counterparty        VARCHAR(120)  NOT NULL,
    iban                VARCHAR(34)   NOT NULL,
    matched_payment_id  INT UNSIGNED  NULL,
    raw                 MEDIUMTEXT    NULL COMMENT 'original MT940 line',
    KEY idx_booking (booking_date)
);

CREATE TABLE bookings (
    id              INT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    cost_center_id  SMALLINT UNSIGNED NOT NULL,
    booking_date    DATE          NOT NULL,
    amount          DECIMAL(12,2) NOT NULL,
    text            VARCHAR(200)  NOT NULL,
    CONSTRAINT fk_bookings_cc FOREIGN KEY (cost_center_id) REFERENCES cost_centers (id)
);

-- table name with a space and a dash (identifier quoting in the Data tab and MCP)
CREATE TABLE `export 2026-11` (
    id     INT NOT NULL PRIMARY KEY,
    label  VARCHAR(50) NOT NULL
);
