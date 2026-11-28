"""Minimal "common" MCP server for the MoleCP test environment.

Runs next to the MySQL test database and is reached through an SSH tunnel (MCP module "common" of dev-mysql-yubikey / dev-mysql-key), e.g.
http://127.0.0.1:48980/mcp. It stands in for a team-wide MCP server that is not the app's own MCP mode.

* Transport: MCP Streamable HTTP, JSON responses only (POST /mcp), protocol 2025-06-18 (also answers older versions).
* Auth (MCP_AUTH=oauth, default): OAuth 2.1 as the MCP spec describes it – protected resource metadata (RFC 9728),
  authorization server metadata (RFC 8414), dynamic client registration (RFC 7591), authorization code + PKCE S256,
  refresh tokens. The login form takes MCP_LOGIN_USER / MCP_LOGIN_PASSWORD (testenv/.env). Tokens live in memory –
  a restart means logging in again. MCP_AUTH=none switches auth off.
* Tools: list_tables, describe_table, query (read-only: SELECT/WITH/SHOW/DESCRIBE/EXPLAIN only, one statement, in a
  READ ONLY transaction, with a database user that only has SELECT) – the MoleCP Data tab uses these three as table
  list, structure and query (ADR 0036); customer_lookup (JSON answer, form with several argument types) and
  server_info (structuredContent) for the Data tab's tool browser. All tools carry readOnlyHint.

Test environment only – plain HTTP behind the tunnel, no persistence, no rate limits.
"""

import base64
import hashlib
import html
import json
import os
import re
import secrets
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Lock

import pymysql

AUTH = os.environ.get("MCP_AUTH", "oauth")
LOGIN_USER = os.environ.get("MCP_LOGIN_USER", "dev")
LOGIN_PASSWORD = os.environ.get("MCP_LOGIN_PASSWORD", "")
# Unix socket of the MySQL container (shared volume): caching_sha2_password over TCP would need the cryptography
# package for its RSA exchange – the socket counts as a secure transport and keeps the image small.
DB = dict(
    unix_socket=os.environ.get("DB_SOCKET", "/var/run/mysqld/mysqld.sock"),
    user=os.environ.get("DB_USER", "mcp_ro"),
    password=os.environ.get("DB_PASSWORD", ""),
    charset="utf8mb4",
    connect_timeout=5,
    read_timeout=30,
)
SCHEMAS = ("shop_dev", "finance_dev")
MAX_ROWS = 500
TOKEN_TTL = 3600
PROTOCOLS = ("2025-06-18", "2025-03-26", "2024-11-05")

lock = Lock()
clients = {}  # client_id → registration
codes = {}  # code → {client_id, redirect_uri, challenge, resource, expires}
tokens = {}  # access token → expires
refresh_tokens = {}  # refresh token → client_id

TOOLS = [
    {
        "name": "list_tables",
        "description": "Tables and views of the dummy MySQL databases (shop_dev: customers, contracts, leads, payments; "
        "finance_dev: bank statements, bookings) with row estimates and comments.",
        "annotations": {"readOnlyHint": True},
        "inputSchema": {
            "type": "object",
            "properties": {"schema": {"type": "string", "enum": list(SCHEMAS), "description": "Optional filter"}},
        },
    },
    {
        "name": "describe_table",
        "description": "Columns (name, type, nullable, key, comment) of one table, e.g. shop_dev.contracts.",
        "annotations": {"readOnlyHint": True},
        "inputSchema": {
            "type": "object",
            "properties": {"table": {"type": "string", "description": "schema.table"}},
            "required": ["table"],
        },
    },
    {
        "name": "query",
        "description": "Runs one read-only MySQL 8.4 statement (SELECT / WITH / SHOW / DESCRIBE / EXPLAIN) and returns "
        f"at most {MAX_ROWS} rows as tab separated text. Exclude test data: customers.is_test = 1, e-mails ending in "
        "@example.com, 'Max Muster%' and leads with spam_reason_id.",
        "annotations": {"readOnlyHint": True},
        "inputSchema": {
            "type": "object",
            "properties": {"sql": {"type": "string"}},
            "required": ["sql"],
        },
    },
    {
        "name": "customer_lookup",
        "description": "Customers of shop_dev by e-mail / city with their contract count, as JSON.",
        "annotations": {"readOnlyHint": True},
        "inputSchema": {
            "type": "object",
            "properties": {
                "email": {"type": "string", "description": "Part of the e-mail address"},
                "city": {"type": "string", "description": "City (exact)"},
                "segment": {"type": "string", "enum": ["new", "regular", "vip"]},
                "include_tests": {"type": "boolean", "default": False, "description": "Also test customers"},
                "limit": {"type": "integer", "default": 20, "description": "At most 200"},
            },
        },
    },
    {
        "name": "server_info",
        "description": "Version and size of the test database (structured content).",
        "annotations": {"readOnlyHint": True},
        "inputSchema": {"type": "object", "properties": {}},
    },
]


# MARK: database


def run(sql, args=None):
    conn = pymysql.connect(**DB)
    try:
        with conn.cursor() as cur:
            cur.execute("START TRANSACTION READ ONLY")
            cur.execute(sql, args)
            columns = [d[0] for d in cur.description] if cur.description else []
            rows = cur.fetchmany(MAX_ROWS + 1)
            conn.rollback()
            return columns, rows
    finally:
        conn.close()


def cell(value):
    if value is None:
        return "NULL"
    if isinstance(value, (bytes, bytearray)):
        return "0x" + value.hex()
    return str(value).replace("\t", " ").replace("\n", "\\n")


def table_text(columns, rows):
    cut = len(rows) > MAX_ROWS
    lines = ["\t".join(columns)] + ["\t".join(cell(v) for v in row) for row in rows[:MAX_ROWS]]
    if cut:
        lines.append(f"… more than {MAX_ROWS} rows – add a LIMIT or narrow the WHERE clause")
    return "\n".join(lines)


READ_ONLY = re.compile(r"^\s*(select|with|show|describe|desc|explain)\b", re.IGNORECASE)


def check_read_only(sql):
    """Second line of defense (the database user only has SELECT): one statement of an allowed kind."""
    body = sql.strip().rstrip(";")
    if not READ_ONLY.match(body):
        raise ValueError("Only SELECT, WITH, SHOW, DESCRIBE and EXPLAIN are allowed")
    if ";" in body:
        raise ValueError("Only one statement is allowed")
    if re.search(r"\b(into\s+outfile|into\s+dumpfile|for\s+update|lock\s+in\s+share\s+mode)\b", body, re.I):
        raise ValueError("This clause is not allowed")
    return body


def call_tool(name, args):
    if name == "list_tables":
        schema = args.get("schema")
        schemas = [schema] if schema in SCHEMAS else list(SCHEMAS)
        marks = ",".join(["%s"] * len(schemas))
        columns, rows = run(
            "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, TABLE_ROWS, TABLE_COMMENT FROM information_schema.TABLES "
            f"WHERE TABLE_SCHEMA IN ({marks}) ORDER BY 1, 2",
            schemas,
        )
        return table_text(columns, rows)
    if name == "describe_table":
        schema, _, table = str(args.get("table", "")).partition(".")
        if schema not in SCHEMAS or not table:
            raise ValueError(f"Use schema.table with a schema of {', '.join(SCHEMAS)}")
        columns, rows = run(
            "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY, COLUMN_COMMENT FROM information_schema.COLUMNS "
            "WHERE TABLE_SCHEMA = %s AND TABLE_NAME = %s ORDER BY ORDINAL_POSITION",
            (schema, table),
        )
        if not rows:
            raise ValueError(f"Unknown table {schema}.{table}")
        return table_text(columns, rows)
    if name == "query":
        columns, rows = run(check_read_only(str(args.get("sql", ""))))
        return table_text(columns, rows)
    if name == "customer_lookup":
        where, values = [], []
        if args.get("email"):
            where.append("c.email LIKE %s")
            values.append(f"%{args['email']}%")
        if args.get("city"):
            where.append("c.city = %s")
            values.append(str(args["city"]))
        if args.get("segment") in ("new", "regular", "vip"):
            where.append("c.segment = %s")
            values.append(args["segment"])
        if not args.get("include_tests"):
            where.append("c.is_test = 0")
        limit = max(1, min(int(args.get("limit") or 20), 200))
        columns, rows = run(
            "SELECT c.id, c.email, c.firstname, c.lastname, c.city, c.segment, COUNT(k.id) AS contracts "
            "FROM shop_dev.customers c LEFT JOIN shop_dev.contracts k ON k.customer_id = c.id "
            + ("WHERE " + " AND ".join(where) + " " if where else "")
            + f"GROUP BY c.id ORDER BY c.id LIMIT {limit}",
            values,
        )
        return json.dumps([dict(zip(columns, (cell_json(v) for v in row))) for row in rows], ensure_ascii=False)
    raise ValueError(f"Unknown tool {name}")


def cell_json(value):
    """JSON-safe value (DECIMAL, dates, bytes as text)."""
    if value is None or isinstance(value, (int, float, str, bool)):
        return value
    if isinstance(value, (bytes, bytearray)):
        return "0x" + value.hex()
    return str(value)


def server_info():
    columns, rows = run(
        "SELECT VERSION() AS version, (SELECT COUNT(*) FROM information_schema.TABLES WHERE TABLE_SCHEMA IN "
        "('shop_dev', 'finance_dev')) AS tables"
    )
    info = {**dict(zip(columns, (cell_json(v) for v in rows[0]))), "schemas": list(SCHEMAS)}
    return {"content": [{"type": "text", "text": json.dumps(info)}], "structuredContent": info, "isError": False}


# MARK: OAuth


def b64url(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def new_token():
    token, refresh = secrets.token_urlsafe(32), secrets.token_urlsafe(32)
    tokens[token] = time.time() + TOKEN_TTL
    return token, refresh


def valid_token(header):
    if AUTH != "oauth":
        return True
    if not header.startswith("Bearer "):
        return False
    with lock:
        expires = tokens.get(header[7:].strip())
    return expires is not None and expires > time.time()


LOGIN_PAGE = """<!doctype html><html><head><meta charset="utf-8"><title>Dev MCP login</title>
<style>body{{font:15px -apple-system,system-ui,sans-serif;max-width:360px;margin:60px auto;padding:0 16px}}
input{{display:block;width:100%;margin:6px 0 12px;padding:7px;font:inherit;box-sizing:border-box}}
button{{padding:7px 14px;font:inherit}} .err{{color:#c00}} small{{color:#666}}</style></head><body>
<h2>Dev MCP (test environment)</h2><p><small>Client: {client}</small></p>{error}
<form method="post" action="/authorize">{hidden}
<label>User<input name="username" value="{user}" autocomplete="username"></label>
<label>Password<input name="password" type="password" autofocus autocomplete="current-password"></label>
<button type="submit">Allow access</button></form>
<p><small>Password: DEV_MCP_PASSWORD in testenv/.env</small></p></body></html>"""


# MARK: HTTP


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "molecp-dev-mcp"

    def log_message(self, fmt, *args):
        print(f"{self.address_string()} {fmt % args}")

    def base(self):
        return f"http://{self.headers.get('Host', 'localhost:8080')}"

    def send(self, status, body=b"", content_type="application/json", headers=None):
        if isinstance(body, (dict, list)):
            body = json.dumps(body).encode()
        elif isinstance(body, str):
            body = body.encode()
        self.send_response(status)
        if body:
            self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        for key, value in (headers or {}).items():
            self.send_header(key, value)
        self.end_headers()
        if body and self.command != "HEAD":
            self.wfile.write(body)

    def read_body(self):
        length = int(self.headers.get("Content-Length") or 0)
        return self.rfile.read(length) if length else b""

    def form(self):
        return {k: v[0] for k, v in urllib.parse.parse_qs(self.read_body().decode()).items()}

    def oauth_error(self, error, description, status=400):
        self.send(status, {"error": error, "error_description": description})

    # GET: metadata, login page
    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        if url.path.startswith("/.well-known/oauth-protected-resource"):
            return self.send(200, {"resource": self.base() + "/mcp", "authorization_servers": [self.base()],
                                   "bearer_methods_supported": ["header"]})
        if url.path.startswith("/.well-known/oauth-authorization-server") or url.path.startswith(
            "/.well-known/openid-configuration"
        ):
            b = self.base()
            return self.send(200, {
                "issuer": b,
                "authorization_endpoint": b + "/authorize",
                "token_endpoint": b + "/token",
                "registration_endpoint": b + "/register",
                "response_types_supported": ["code"],
                "grant_types_supported": ["authorization_code", "refresh_token"],
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none"],
            })
        if url.path == "/authorize":
            return self.login_page({k: v[0] for k, v in urllib.parse.parse_qs(url.query).items()})
        if url.path == "/health":
            return self.send(200, {"ok": True})
        if url.path == "/mcp":
            return self.send(405, {"error": "Use POST (no server-sent event stream)"}, headers={"Allow": "POST"})
        return self.send(404, {"error": "not found"})

    def login_page(self, params, error=""):
        with lock:
            client = clients.get(params.get("client_id", ""))
        if not client:
            return self.send(400, "Unknown client_id – register first (/register)", "text/plain")
        if params.get("redirect_uri") not in client["redirect_uris"]:
            return self.send(400, "redirect_uri is not registered for this client", "text/plain")
        if params.get("response_type") != "code" or params.get("code_challenge_method") != "S256" \
                or not params.get("code_challenge"):
            return self.send(400, "response_type=code and PKCE (S256) are required", "text/plain")
        keep = ("client_id", "redirect_uri", "state", "code_challenge", "code_challenge_method", "response_type",
                "resource", "scope")
        hidden = "".join(
            f'<input type="hidden" name="{k}" value="{html.escape(params[k])}">' for k in keep if k in params
        )
        page = LOGIN_PAGE.format(client=html.escape(client.get("client_name", params["client_id"])),
                                 error=f'<p class="err">{html.escape(error)}</p>' if error else "",
                                 hidden=hidden, user=html.escape(LOGIN_USER))
        self.send(200 if not error else 401, page, "text/html; charset=utf-8")

    def do_POST(self):
        path = urllib.parse.urlparse(self.path).path
        if path == "/register":
            return self.register()
        if path == "/authorize":
            return self.authorize()
        if path == "/token":
            return self.token()
        if path == "/mcp":
            return self.mcp()
        return self.send(404, {"error": "not found"})

    def register(self):
        try:
            meta = json.loads(self.read_body() or b"{}")
        except json.JSONDecodeError:
            return self.oauth_error("invalid_client_metadata", "Body is not JSON")
        uris = meta.get("redirect_uris") or []
        if not uris or not all(isinstance(u, str) and u.startswith(("http://localhost", "http://127.0.0.1", "https://"))
                               for u in uris):
            return self.oauth_error("invalid_redirect_uri", "redirect_uris must be loopback http or https URLs")
        client_id = secrets.token_urlsafe(16)
        registration = {"client_id": client_id, "client_id_issued_at": int(time.time()), "redirect_uris": uris,
                        "client_name": str(meta.get("client_name", "MCP client"))[:80],
                        "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
                        "token_endpoint_auth_method": "none"}
        with lock:
            clients[client_id] = registration
        self.send(201, registration)

    def authorize(self):
        params = self.form()
        if params.get("username") != LOGIN_USER or not secrets.compare_digest(
            params.get("password", ""), LOGIN_PASSWORD
        ) or not LOGIN_PASSWORD:
            return self.login_page(params, "Wrong user or password")
        with lock:
            client = clients.get(params.get("client_id", ""))
            if not client or params.get("redirect_uri") not in client["redirect_uris"]:
                return self.send(400, "Unknown client or redirect_uri", "text/plain")
            code = secrets.token_urlsafe(24)
            codes[code] = {"client_id": params["client_id"], "redirect_uri": params["redirect_uri"],
                           "challenge": params.get("code_challenge", ""), "expires": time.time() + 300}
        query = {"code": code}
        if "state" in params:
            query["state"] = params["state"]
        sep = "&" if "?" in params["redirect_uri"] else "?"
        self.send(302, headers={"Location": params["redirect_uri"] + sep + urllib.parse.urlencode(query)})

    def token(self):
        params = self.form()
        grant = params.get("grant_type")
        with lock:
            if grant == "authorization_code":
                entry = codes.pop(params.get("code", ""), None)
                if not entry or entry["expires"] < time.time():
                    return self.oauth_error("invalid_grant", "Unknown or expired code")
                if entry["client_id"] != params.get("client_id") or entry["redirect_uri"] != params.get("redirect_uri"):
                    return self.oauth_error("invalid_grant", "client_id or redirect_uri does not match")
                verifier = params.get("code_verifier", "")
                if b64url(hashlib.sha256(verifier.encode()).digest()) != entry["challenge"]:
                    return self.oauth_error("invalid_grant", "PKCE verification failed")
                client_id = entry["client_id"]
            elif grant == "refresh_token":
                client_id = refresh_tokens.pop(params.get("refresh_token", ""), None)
                if not client_id or client_id != params.get("client_id", client_id):
                    return self.oauth_error("invalid_grant", "Unknown refresh token")
            else:
                return self.oauth_error("unsupported_grant_type", "authorization_code or refresh_token")
            access, refresh = new_token()
            refresh_tokens[refresh] = client_id
        self.send(200, {"access_token": access, "token_type": "Bearer", "expires_in": TOKEN_TTL,
                        "refresh_token": refresh})

    # MCP JSON-RPC
    def mcp(self):
        if not valid_token(self.headers.get("Authorization", "")):
            meta = self.base() + "/.well-known/oauth-protected-resource"
            return self.send(401, {"error": "invalid_token"},
                             headers={"WWW-Authenticate": f'Bearer resource_metadata="{meta}"'})
        try:
            message = json.loads(self.read_body() or b"null")
        except json.JSONDecodeError:
            return self.send(400, {"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": "Parse error"}})
        if isinstance(message, list):
            answers = [a for a in (self.answer(m) for m in message) if a is not None]
            return self.send(200, answers) if answers else self.send(202)
        answer = self.answer(message)
        return self.send(200, answer) if answer is not None else self.send(202)

    def answer(self, message):
        if not isinstance(message, dict) or "method" not in message:
            return None  # a response or junk – nothing to answer
        mid, method, params = message.get("id"), message["method"], message.get("params") or {}
        if mid is None:
            return None  # notification (notifications/initialized, cancelled, …)

        def ok(result):
            return {"jsonrpc": "2.0", "id": mid, "result": result}

        if method == "initialize":
            wanted = params.get("protocolVersion")
            return ok({"protocolVersion": wanted if wanted in PROTOCOLS else PROTOCOLS[0],
                       "capabilities": {"tools": {"listChanged": False}},
                       "serverInfo": {"name": "molecp-dev-common-mcp", "version": "1.0"},
                       "instructions": "Dummy shop data (test environment). Use list_tables, then "
                                       "describe_table, then query. Always exclude test data."})
        if method == "ping":
            return ok({})
        if method == "tools/list":
            return ok({"tools": TOOLS})
        if method == "tools/call":
            try:
                if params.get("name") == "server_info":
                    return ok(server_info())
                text = call_tool(params.get("name"), params.get("arguments") or {})
                return ok({"content": [{"type": "text", "text": text}], "isError": False})
            except (ValueError, pymysql.MySQLError) as e:
                return ok({"content": [{"type": "text", "text": f"Error: {e}"}], "isError": True})
            except Exception as e:  # noqa: BLE001 – the client gets an error result instead of a broken response
                print(f"tool {params.get('name')} failed: {e!r}")
                return ok({"content": [{"type": "text", "text": f"Internal error: {type(e).__name__}"}],
                           "isError": True})
        return {"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": f"Unknown method {method}"}}


if __name__ == "__main__":
    if AUTH == "oauth" and not LOGIN_PASSWORD:
        raise SystemExit("MCP_LOGIN_PASSWORD is not set")
    print(f"dev MCP on :8080 (auth: {AUTH})")
    ThreadingHTTPServer(("0.0.0.0", 8080), Handler).serve_forever()
