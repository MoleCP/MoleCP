-- Runs once (empty data volume). Logins only via auth_socket: pwuser (dev-multidb-password) and dev (dev-mysql-passphrase) – the
-- SSH user is the MySQL user, no password (the app's default without a database login). Read-only grants.
SET NAMES utf8mb4;

CREATE DATABASE inventory_dev CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci;
USE inventory_dev;

CREATE TABLE warehouses (
    id    SMALLINT UNSIGNED NOT NULL PRIMARY KEY,
    city  VARCHAR(80) NOT NULL,
    kind  ENUM('main','satellite','returns') NOT NULL
) COMMENT = 'Warehouses (dummy data, second MySQL instance – auth_socket only)';

CREATE TABLE stock (
    id            INT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    warehouse_id  SMALLINT UNSIGNED NOT NULL,
    sku           VARCHAR(20) NOT NULL,
    quantity      INT NOT NULL,
    counted_at    DATETIME NOT NULL,
    KEY idx_sku (sku),
    CONSTRAINT fk_stock_warehouse FOREIGN KEY (warehouse_id) REFERENCES warehouses (id)
) COMMENT = 'Stock per warehouse and article';

INSERT INTO warehouses VALUES (1, 'Leipzig', 'main'), (2, 'München', 'satellite'), (3, 'Köln', 'returns');

INSERT INTO stock (warehouse_id, sku, quantity, counted_at)
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 600)
SELECT 1 + i % 3, CONCAT('SKU-', LPAD(i % 200, 4, '0')), (i * 37) % 500, '2026-11-01 08:00:00' + INTERVAL i HOUR
FROM n;

CREATE USER 'pwuser'@'localhost' IDENTIFIED WITH auth_socket;
CREATE USER 'dev'@'localhost' IDENTIFIED WITH auth_socket;
GRANT SELECT, SHOW VIEW ON inventory_dev.* TO 'pwuser'@'localhost', 'dev'@'localhost';
