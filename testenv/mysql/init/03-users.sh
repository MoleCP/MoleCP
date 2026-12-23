# Sourced by the mysql image's entrypoint (not executable on purpose → docker_process_sql is available).
# Database logins: without a login the app uses the SSH user as MySQL user without password.
#   dev     – no password: the key servers work in the Data tab right after the import (nothing to enter)
#   pwuser  – password DEV_DB_PASSWORD: the database login feature (Settings → Databases) is tested on dev-multidb-password
# mcp_ro is the MCP server's read-only user.
# Docker Desktop on Windows shows every bind-mounted file as executable: the entrypoint then runs this file as an own
# process, where its function is missing ("docker_process_sql: command not found", 2026-12-23).
command -v docker_process_sql >/dev/null || docker_process_sql() {
    MYSQL_PWD="$MYSQL_ROOT_PASSWORD" mysql --protocol=socket -uroot
}
docker_process_sql <<SQL
CREATE USER 'dev'@'%' IDENTIFIED BY '';
CREATE USER 'dev'@'localhost' IDENTIFIED BY '';
CREATE USER 'pwuser'@'%' IDENTIFIED BY '${DEV_DB_PASSWORD}';
CREATE USER 'mcp_ro'@'localhost' IDENTIFIED BY '${DEV_MCP_DB_PASSWORD}';
GRANT SELECT, SHOW VIEW ON shop_dev.* TO 'dev'@'%', 'dev'@'localhost', 'pwuser'@'%', 'mcp_ro'@'localhost';
GRANT SELECT, SHOW VIEW ON finance_dev.* TO 'dev'@'%', 'dev'@'localhost', 'mcp_ro'@'localhost';
-- dev may write (to check that the app's read-only transaction / ReadOnlySQL stop writes, not the grants)
GRANT INSERT, UPDATE, DELETE ON shop_dev.* TO 'dev'@'%', 'dev'@'localhost';
SQL
