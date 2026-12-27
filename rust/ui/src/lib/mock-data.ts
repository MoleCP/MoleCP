// Browser mock of the Data / MCP commands (api-data.ts) – `npm run dev` without Tauri. Dev-only: simplified ports of
// the core logic (lexer, completion, function help, value formats, export) so every view can be clicked through.
// The real implementations live in molecp-core; nothing here is a security check.
import type {
  IndexHint,
  AddFilterResult,
  CatalogServer,
  CatalogState,
  CatalogTable,
  ColumnKind,
  ColumnMarks,
  CompletionItem,
  CountResult,
  DataError,
  DataServer,
  DataSettings,
  DataWindowState,
  DatabaseLogin,
  DatabaseLogins,
  Engine,
  ExportOptions,
  ExportOutcome,
  ExportRequest,
  FormattedValue,
  FunctionHint,
  GlossaryEntry,
  GlossaryGap,
  GlossaryGaps,
  GlossaryState,
  IndexedTable,
  MainPending,
  McpInfo,
  McpTool,
  McpToolRun,
  McpRecent,
  McpTools,
  QueryHistoryEntry,
  QueryRun,
  QueryTabs,
  SavedQuery,
  SchemaOverview,
  SchemaOverviewResult,
  ServerSchema,
  SortKey,
  StructureResult,
  TableInfo,
  Suggestions,
  TablePage,
  TableStructure,
  TabularResult,
  TunnelStatus,
  ValueFormat,
} from "./api-data";

/** Deep copy that also works on Vue proxies (structuredClone throws on them) */
const clone = <T>(value: T): T => JSON.parse(JSON.stringify(value)) as T;


// MARK: Events

const listeners = new Map<string, Set<(payload: unknown) => void>>();

export function mockListen(name: string, handler: (payload: unknown) => void): () => void {
  let set = listeners.get(name);
  if (!set) listeners.set(name, (set = new Set()));
  set.add(handler);
  // other browser tabs (extra Data windows) share query tabs / hidden columns through localStorage
  return () => set?.delete(handler);
}

/** For the other mocks (mock.ts file sources). */
export function mockEmit(name: string, payload: unknown): void {
  emit(name, payload);
}

function emit(name: string, payload: unknown, broadcast = false): void {
  for (const handler of listeners.get(name) ?? []) handler(payload);
  if (broadcast) {
    try {
      localStorage.setItem("molecp-mock-event", JSON.stringify({ name, payload, at: Date.now() }));
    } catch {
      /* storage blocked */
    }
  }
}

if (typeof window !== "undefined") {
  window.addEventListener("storage", (event) => {
    if (event.key !== "molecp-mock-event" || !event.newValue) return;
    try {
      const { name, payload } = JSON.parse(event.newValue) as { name: string; payload: unknown };
      loadPersisted();
      for (const handler of listeners.get(name) ?? []) handler(payload);
    } catch {
      /* ignore */
    }
  });
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const latency = () => sleep(60 + Math.random() * 180);

// MARK: Random data

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

type Rng = () => number;
const pick = <T>(r: Rng, list: readonly T[]): T => list[Math.floor(r() * list.length)] as T;
const int = (r: Rng, min: number, max: number) => min + Math.floor(r() * (max - min + 1));
const pad = (n: number | string, width = 2) => String(n).padStart(width, "0");
const maybe = (r: Rng, p: number, value: () => string) => (r() < p ? null : value());
function dateTime(r: Rng, i: number, total: number, withTime = true): string {
  const start = Date.UTC(2024, 0, 1);
  const end = Date.UTC(2026, 10, 20);
  const t = new Date(start + ((end - start) * (i + r() * 0.9)) / total);
  const d = `${t.getUTCFullYear()}-${pad(t.getUTCMonth() + 1)}-${pad(t.getUTCDate())}`;
  return withTime ? `${d} ${pad(t.getUTCHours())}:${pad(t.getUTCMinutes())}:${pad(t.getUTCSeconds())}` : d;
}
const hex = (r: Rng, bytes: number) => Array.from({ length: bytes }, () => pad(int(r, 0, 255).toString(16))).join("");
const uuid = (r: Rng) => {
  const h = hex(r, 16);
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
};

const FIRST = ["Anna", "Ben", "Clara", "David", "Emma", "Felix", "Greta", "Hannah", "Jonas", "Lea", "Max", "Mia", "Noah", "Paul", "Sophie", "Tim", "Lukas", "Marie"];
const LAST = ["Müller", "Schmidt", "Schneider", "Fischer", "Weber", "Krause", "Wagner", "Becker", "Hoffmann", "Schulz", "Koch", "Wolf", "Richter", "Klein"];
const CITIES: [string, string][] = [["München", "80331"], ["Berlin", "10115"], ["Hamburg", "20095"], ["Köln", "50667"], ["Frankfurt", "60311"], ["Leipzig", "04109"], ["Dresden", "01067"], ["Stuttgart", "70173"]];
const PRODUCTS = ["BASIC", "PLUS", "PRO", "TEAM", "STUDENT", "BUSINESS", "FAMILY"] as const;
const STREETS = ["Hauptstraße", "Bahnhofstraße", "Gartenweg", "Lindenallee", "Schulstraße", "Am Markt"];

interface ColumnDef {
  name: string;
  type: string;
  comment?: string;
  nullable?: boolean;
  defaultValue?: string | null;
  extra?: string;
  /** Another collation than the table's (MySQL demo of mixed collations) */
  collation?: string;
  gen: (i: number, r: Rng) => string | null;
}

interface KeyDef {
  name: string;
  kind: "PRIMARY" | "UNIQUE" | "INDEX";
  columns: string[];
  type?: string;
}

interface TableDef {
  schema: string;
  name: string;
  /** MySQL table collation (default utf8mb4_0900_ai_ci) */
  collation?: string;
  comment?: string;
  view?: boolean;
  rows: number;
  columns: ColumnDef[];
  keys: KeyDef[];
  foreignKeys: { name: string; columns: string[]; referencedTable: string; referencedColumns: string[] }[];
}

const id = (name = "id", type = "int(10) unsigned"): ColumnDef => ({ name, type, extra: "auto_increment", gen: (i) => String(i + 1) });

function ordersTable(): TableDef {
  return {
    schema: "shop",
    name: "orders",
    comment: "One row per order (all products)",
    rows: 5000,
    columns: [
      id(),
      { name: "order_no", type: "varchar(32)", comment: "Shown to the customer", collation: "utf8mb4_bin", gen: (i) => `CT-${2026 - (i % 3)}-${pad(i + 1, 6)}` },
      { name: "customer_id", type: "int(10) unsigned", gen: (_i, r) => String(int(r, 1, 1200)) },
      { name: "shop_id", type: "smallint(5) unsigned", defaultValue: "1", gen: (_i, r) => String(int(r, 1, 6)) },
      { name: "created_at", type: "datetime", defaultValue: "CURRENT_TIMESTAMP", gen: (i, r) => dateTime(r, i, 5000) },
      { name: "updated_at", type: "timestamp", defaultValue: "CURRENT_TIMESTAMP", extra: "on update CURRENT_TIMESTAMP", gen: (i, r) => dateTime(r, i + 3, 5000) },
      { name: "status", type: "enum('new','paid','shipped','cancelled','refunded')", defaultValue: "new", gen: (_i, r) => pick(r, ["new", "paid", "paid", "shipped", "shipped", "cancelled", "refunded"]) },
      { name: "product_code", type: "enum('BASIC','PLUS','PRO','TEAM','STUDENT','BUSINESS','FAMILY')", comment: "Plan", gen: (_i, r) => pick(r, PRODUCTS) },
      { name: "amount", type: "decimal(10,2)", comment: "Gross amount in EUR", gen: (_i, r) => (r() * 900 + 9).toFixed(2) },
      { name: "tax", type: "decimal(10,2)", gen: (_i, r) => (r() * 120).toFixed(2) },
      { name: "currency", type: "char(3)", defaultValue: "EUR", gen: () => "EUR" },
      { name: "quantity", type: "int(11)", defaultValue: "1", gen: (_i, r) => String(int(r, 1, 4)) },
      { name: "discount_pct", type: "float", nullable: true, gen: (_i, r) => maybe(r, 0.6, () => (r() * 20).toFixed(1)) },
      { name: "is_test", type: "tinyint(1)", defaultValue: "0", comment: "Test order – exclude in reports", gen: (_i, r) => (r() < 0.04 ? "1" : "0") },
      { name: "email", type: "varchar(255)", gen: (i, r) => `${pick(r, FIRST).toLowerCase()}.${i}@${r() < 0.03 ? "example.com" : pick(r, ["example.net", "example.org", "mail.test", "post.test"])}` },
      { name: "firstname", type: "varchar(100)", gen: (_i, r) => pick(r, FIRST) },
      { name: "lastname", type: "varchar(100)", gen: (_i, r) => pick(r, LAST) },
      { name: "street", type: "varchar(150)", gen: (_i, r) => `${pick(r, STREETS)} ${int(r, 1, 120)}` },
      { name: "zip", type: "char(5)", gen: (_i, r) => pick(r, CITIES)[1] },
      { name: "city", type: "varchar(100)", gen: (_i, r) => pick(r, CITIES)[0] },
      { name: "country", type: "char(2)", defaultValue: "DE", gen: () => "DE" },
      { name: "phone", type: "varchar(40)", nullable: true, gen: (_i, r) => maybe(r, 0.3, () => `+49 1${int(r, 50, 79)} ${int(r, 1000000, 9999999)}`) },
      { name: "birthdate", type: "date", nullable: true, gen: (_i, r) => maybe(r, 0.1, () => `${int(r, 1945, 2004)}-${pad(int(r, 1, 12))}-${pad(int(r, 1, 28))}`) },
      { name: "payment_method", type: "enum('sepa','paypal','creditcard','invoice')", gen: (_i, r) => pick(r, ["sepa", "paypal", "creditcard", "invoice"]) },
      { name: "iban_masked", type: "varchar(34)", nullable: true, gen: (_i, r) => maybe(r, 0.4, () => `DE** **** **** **** ${int(r, 1000, 9999)} ${pad(int(r, 0, 99))}`) },
      { name: "sso_uuid_user_id", type: "binary(16)", nullable: true, comment: "SSO user (binary UUID)", gen: (_i, r) => maybe(r, 0.2, () => uuid(r)) },
      { name: "tracking_id", type: "varchar(64)", nullable: true, gen: (_i, r) => maybe(r, 0.5, () => hex(r, 12)) },
      {
        name: "meta",
        type: "json",
        nullable: true,
        gen: (i, r) =>
          maybe(r, 0.25, () =>
            JSON.stringify({ source: pick(r, ["web", "app", "partner"]), device: pick(r, ["desktop", "mobile", "tablet"]), ab: { test: `T${i % 7}`, variant: pick(r, ["A", "B"]) }, tags: ["demo", pick(r, PRODUCTS).toLowerCase()] }),
          ),
      },
      { name: "note", type: "text", nullable: true, gen: (_i, r) => maybe(r, 0.7, () => pick(r, ["Customer asked for a callback.\nPlease call after 17:00.", "Address changed by phone", "Duplicate of an earlier order – check before shipping", "VIP"])) },
      { name: "campaign", type: "varchar(50)", nullable: true, gen: (_i, r) => maybe(r, 0.5, () => pick(r, ["black_friday", "newsletter_11", "sea_brand", "partner_xyz"])) },
      { name: "partner_id", type: "int(11)", nullable: true, gen: (_i, r) => maybe(r, 0.8, () => String(int(r, 100, 140))) },
      { name: "spam_reason_id", type: "int(11)", nullable: true, comment: "Set = spam lead (test)", gen: (_i, r) => maybe(r, 0.97, () => String(int(r, 1, 99))) },
      { name: "cancel_reason", type: "varchar(255)", nullable: true, gen: (_i, r) => maybe(r, 0.9, () => pick(r, ["too expensive", "found a cheaper offer", "changed my mind"])) },
      { name: "shipped_at", type: "datetime", nullable: true, gen: (i, r) => maybe(r, 0.4, () => dateTime(r, i + 5, 5000)) },
      { name: "delivered_at", type: "date", nullable: true, gen: (i, r) => maybe(r, 0.5, () => dateTime(r, i + 8, 5000, false)) },
      { name: "ip_address", type: "varchar(45)", gen: (_i, r) => `${int(r, 10, 220)}.${int(r, 0, 255)}.${int(r, 0, 255)}.${int(r, 1, 254)}` },
      { name: "user_agent", type: "varchar(255)", gen: (_i, r) => pick(r, ["Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15", "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X)", "ShopApp/9.3 (Android 15)"]) },
      { name: "version", type: "int(11)", defaultValue: "1", gen: (_i, r) => String(int(r, 1, 5)) },
    ],
    keys: [
      { name: "PRIMARY", kind: "PRIMARY", columns: ["id"] },
      { name: "uq_order_no", kind: "UNIQUE", columns: ["order_no"] },
      { name: "idx_customer", kind: "INDEX", columns: ["customer_id"] },
      { name: "idx_shop_created", kind: "INDEX", columns: ["shop_id", "created_at"] },
      { name: "ft_note", kind: "INDEX", columns: ["note"], type: "FULLTEXT" },
    ],
    foreignKeys: [{ name: "fk_orders_customer", columns: ["customer_id"], referencedTable: "shop.customers", referencedColumns: ["id"] }],
  };
}

/** A key group of a Redis catalog: the fixed columns and the fields of its hashes. */
const keyGroup = (name: string, rows: number, fields: string[] = []): TableDef => ({
  schema: "db0",
  name,
  rows,
  columns: [
    { name: "key", type: "string", gen: (i) => name.replace("*", String(i + 1)) },
    { name: "ttl", type: "integer", gen: () => "3600" },
    ...fields.map((f) => ({ name: f, type: "hash field", gen: () => "" })),
  ],
  keys: [],
  foreignKeys: [],
});

const TABLES: Record<string, TableDef[]> = {
  "shop-db1/mongodb": [
    {
      schema: "shop",
      name: "reviews",
      rows: 340,
      columns: ["_id", "product", "rating", "author", "author.email", "author.phone"].map((name) => ({ name, type: name === "author" ? "object" : "string", gen: (i) => `${name} ${i + 1}` })),
      keys: [],
      foreignKeys: [],
    },
    { schema: "shop", name: "fs.files", rows: 12, columns: [{ name: "filename", type: "string", gen: (i) => `invoice-${i + 1}.pdf` }], keys: [], foreignKeys: [] },
  ],
  "shop-db1/elasticsearch": [
    {
      schema: "indices",
      name: "products",
      rows: 860,
      columns: [
        { name: "_id", type: "keyword", gen: (i) => `p-${i + 1}` },
        { name: "title", type: "text (.keyword)", gen: (_i, r) => `Plan ${pick(r, ["basic", "plus", "pro"])}` },
        { name: "price", type: "scaled_float", gen: (i) => `${(i % 5) * 10 + 9.9}` },
        { name: "tags", type: "keyword", gen: (_i, r) => `["${pick(r, ["new", "sale", "bundle"])}"]` },
        { name: "supplier.email", type: "keyword", gen: (i) => `supplier${i}@example.com` },
      ],
      keys: [],
      foreignKeys: [],
    },
    {
      schema: "indices",
      name: "orders-*",
      rows: 5210,
      columns: [
        { name: "_id", type: "keyword", gen: (i) => `${1000 + i}` },
        { name: "status", type: "keyword", gen: (_i, r) => pick(r, ["paid", "open"]) },
        { name: "email", type: "keyword", gen: (i) => `customer${i}@example.com` },
      ],
      keys: [],
      foreignKeys: [],
    },
  ],
  "shop-db1/redis": [keyGroup("session:*", 420), keyGroup("user:*", 80, ["name", "email", "password"])],
  // the mock MCP server (ADR 0036) reads the shop schema of shop-db1 – filled in below
  "shop-db1": [
    ordersTable(),
    {
      schema: "shop",
      name: "customers",
      rows: 1200,
      columns: [
        id(),
        { name: "email", type: "varchar(255)", collation: "utf8mb4_unicode_ci", gen: (i, r) => `${pick(r, FIRST).toLowerCase()}${i}@example.net` },
        { name: "firstname", type: "varchar(100)", gen: (_i, r) => pick(r, FIRST) },
        { name: "lastname", type: "varchar(100)", gen: (_i, r) => pick(r, LAST) },
        { name: "created_at", type: "datetime", gen: (i, r) => dateTime(r, i, 1200) },
        { name: "city", type: "varchar(100)", gen: (_i, r) => pick(r, CITIES)[0] },
        { name: "newsletter", type: "tinyint(1)", gen: (_i, r) => (r() < 0.3 ? "1" : "0") },
        { name: "segment", type: "enum('new','regular','vip')", gen: (_i, r) => pick(r, ["new", "regular", "regular", "vip"]) },
        { name: "lifetime_value", type: "decimal(12,2)", gen: (_i, r) => (r() * 5000).toFixed(2) },
        { name: "last_login", type: "datetime", nullable: true, gen: (i, r) => maybe(r, 0.2, () => dateTime(r, i, 1200)) },
        { name: "sso_uuid", type: "binary(16)", nullable: true, gen: (_i, r) => maybe(r, 0.1, () => uuid(r)) },
      ],
      keys: [
        { name: "PRIMARY", kind: "PRIMARY", columns: ["id"] },
        { name: "uq_email", kind: "UNIQUE", columns: ["email"] },
      ],
      foreignKeys: [],
    },
    {
      schema: "shop",
      name: "products",
      rows: 42,
      columns: [
        id(),
        { name: "code", type: "varchar(10)", gen: (i) => `${PRODUCTS[i % PRODUCTS.length]}-${pad(i, 3)}` },
        { name: "name", type: "varchar(200)", gen: (i, r) => `${pick(r, ["Basis", "Komfort", "Premium"])} ${PRODUCTS[i % PRODUCTS.length]}` },
        { name: "price", type: "decimal(10,2)", gen: (_i, r) => (r() * 30 + 3).toFixed(2) },
        { name: "active", type: "tinyint(1)", gen: (_i, r) => (r() < 0.8 ? "1" : "0") },
        { name: "attributes", type: "json", gen: (_i, r) => JSON.stringify({ seats: int(r, 1, 50), storage_gb: int(r, 1, 20) * 50 }) },
      ],
      keys: [{ name: "PRIMARY", kind: "PRIMARY", columns: ["id"] }],
      foreignKeys: [],
    },
    {
      schema: "shop",
      name: "order_items",
      rows: 3000,
      columns: [
        id("id", "bigint(20) unsigned"),
        { name: "order_id", type: "int(10) unsigned", gen: (_i, r) => String(int(r, 1, 5000)) },
        { name: "product_id", type: "int(10) unsigned", gen: (_i, r) => String(int(r, 1, 42)) },
        { name: "qty", type: "int(11)", gen: (_i, r) => String(int(r, 1, 3)) },
        { name: "price", type: "decimal(10,2)", gen: (_i, r) => (r() * 40).toFixed(2) },
      ],
      keys: [
        { name: "PRIMARY", kind: "PRIMARY", columns: ["id"] },
        { name: "idx_order_product", kind: "INDEX", columns: ["order_id", "product_id"] },
      ],
      foreignKeys: [
        { name: "fk_items_order", columns: ["order_id"], referencedTable: "shop.orders", referencedColumns: ["id"] },
        { name: "fk_items_product", columns: ["product_id"], referencedTable: "shop.products", referencedColumns: ["id"] },
      ],
    },
    {
      schema: "finance",
      name: "invoices",
      comment: "Invoices – one per order and month",
      rows: 2500,
      columns: [
        id(),
        { name: "invoice_no", type: "varchar(20)", gen: (i) => `RE-${pad(i + 1, 7)}` },
        { name: "order_id", type: "int(10) unsigned", gen: (_i, r) => String(int(r, 1, 5000)) },
        { name: "issued_at", type: "date", gen: (i, r) => dateTime(r, i, 2500, false) },
        { name: "due_date", type: "date", gen: (i, r) => dateTime(r, i + 30, 2500, false) },
        { name: "paid_at", type: "datetime", nullable: true, gen: (i, r) => maybe(r, 0.25, () => dateTime(r, i + 10, 2500)) },
        { name: "net", type: "decimal(12,2)", gen: (_i, r) => (r() * 800).toFixed(2) },
        { name: "vat", type: "decimal(12,2)", gen: (_i, r) => (r() * 150).toFixed(2) },
        { name: "status", type: "enum('open','paid','dunning','written_off')", gen: (_i, r) => pick(r, ["open", "paid", "paid", "paid", "dunning", "written_off"]) },
        { name: "dunning_level", type: "tinyint(3) unsigned", defaultValue: "0", gen: (_i, r) => String(r() < 0.85 ? 0 : int(r, 1, 3)) },
        { name: "pdf", type: "mediumblob", nullable: true, gen: (_i, r) => maybe(r, 0.5, () => `0x255044462d312e34${hex(r, 6)}`) },
      ],
      keys: [
        { name: "PRIMARY", kind: "PRIMARY", columns: ["id"] },
        { name: "uq_invoice_no", kind: "UNIQUE", columns: ["invoice_no"] },
      ],
      foreignKeys: [{ name: "fk_invoice_order", columns: ["order_id"], referencedTable: "shop.orders", referencedColumns: ["id"] }],
    },
    {
      schema: "finance",
      name: "payments",
      collation: "latin1_swedish_ci",
      rows: 4000,
      columns: [
        id(),
        { name: "invoice_id", type: "int(10) unsigned", gen: (_i, r) => String(int(r, 1, 2500)) },
        { name: "amount", type: "decimal(12,2)", gen: (_i, r) => (r() * 900).toFixed(2) },
        { name: "booked_at", type: "datetime", gen: (i, r) => dateTime(r, i, 4000) },
        { name: "provider_response", type: "text", nullable: true, gen: (i, r) => maybe(r, 0.6, () => `<response><id>${i}</id><status>${pick(r, ["OK", "PENDING"])}</status><amount currency="EUR">${(r() * 900).toFixed(2)}</amount></response>`) },
      ],
      keys: [{ name: "PRIMARY", kind: "PRIMARY", columns: ["id"] }],
      foreignKeys: [{ name: "fk_payment_invoice", columns: ["invoice_id"], referencedTable: "finance.invoices", referencedColumns: ["id"] }],
    },
    {
      schema: "finance",
      name: "v_monthly_revenue",
      view: true,
      rows: 35,
      columns: [
        { name: "month", type: "char(7)", gen: (i) => `${2024 + Math.floor(i / 12)}-${pad((i % 12) + 1)}` },
        { name: "orders", type: "bigint(21)", gen: (_i, r) => String(int(r, 100, 400)) },
        { name: "revenue", type: "decimal(34,2)", gen: (_i, r) => (r() * 90000 + 20000).toFixed(2) },
      ],
      keys: [],
      foreignKeys: [],
    },
  ],
  "bi-dwh1": [
    {
      schema: "bi.public",
      name: "dashboards",
      rows: 800,
      columns: [
        { name: "id", type: "integer", defaultValue: "nextval('dashboards_id_seq'::regclass)", gen: (i) => String(i + 1) },
        { name: "name", type: "character varying(255)", gen: (i, r) => `${pick(r, ["Sales", "Finance", "Marketing", "Claims"])} Dashboard ${i}` },
        { name: "owner_id", type: "integer", gen: (_i, r) => String(int(r, 1, 120)) },
        { name: "created_at", type: "timestamp with time zone", gen: (i, r) => `${dateTime(r, i, 800)}+01` },
        { name: "size", type: "bigint", gen: (_i, r) => String(int(r, 20000, 90000000)) },
        { name: "luid", type: "uuid", gen: (_i, r) => uuid(r) },
        { name: "is_public", type: "boolean", gen: (_i, r) => (r() < 0.5 ? "t" : "f") },
        { name: "tags", type: "text[]", nullable: true, gen: (_i, r) => maybe(r, 0.5, () => `{${pick(r, ["finance", "kpi"])},${pick(r, ["daily", "weekly"])}}`) },
        { name: "content", type: "xml", nullable: true, gen: (i, r) => maybe(r, 0.3, () => `<?xml version="1.0"?>\n<dashboard version="3.2">\n  <datasources>\n    <datasource name="ds${i}" caption="${pick(r, ["orders", "claims"])}"/>\n  </datasources>\n</dashboard>`) },
      ],
      keys: [{ name: "dashboards_pkey", kind: "PRIMARY", columns: ["id"], type: "btree" }],
      foreignKeys: [{ name: "dashboards_owner_fk", columns: ["owner_id"], referencedTable: "public.users", referencedColumns: ["id"] }],
    },
    {
      schema: "bi.public",
      name: "users",
      rows: 120,
      columns: [
        { name: "id", type: "integer", gen: (i) => String(i + 1) },
        { name: "name", type: "character varying(255)", gen: (_i, r) => `${pick(r, FIRST)} ${pick(r, LAST)}` },
        { name: "site_role", type: "character varying(50)", gen: (_i, r) => pick(r, ["Viewer", "Explorer", "Creator", "Admin"]) },
        { name: "last_login", type: "timestamp without time zone", nullable: true, gen: (i, r) => maybe(r, 0.1, () => dateTime(r, i, 120)) },
      ],
      keys: [{ name: "users_pkey", kind: "PRIMARY", columns: ["id"], type: "btree" }],
      foreignKeys: [],
    },
    {
      schema: "bi.reporting",
      name: "daily_kpis",
      comment: "Materialized daily KPIs",
      rows: 700,
      columns: [
        { name: "day", type: "date", gen: (i, r) => dateTime(r, i, 700, false) },
        { name: "product", type: "text", gen: (_i, r) => pick(r, PRODUCTS) },
        { name: "conversions", type: "integer", gen: (_i, r) => String(int(r, 0, 900)) },
        { name: "conversion_rate", type: "numeric(5,4)", gen: (_i, r) => (r() * 0.2).toFixed(4) },
        { name: "payload", type: "jsonb", nullable: true, gen: (_i, r) => maybe(r, 0.5, () => JSON.stringify({ visits: int(r, 1000, 9000) })) },
      ],
      keys: [{ name: "daily_kpis_pkey", kind: "PRIMARY", columns: ["day", "product"], type: "btree" }],
      foreignKeys: [],
    },
  ],
  "reports-sftp1": [
    {
      schema: "reports",
      name: "documents",
      rows: 300,
      columns: [id(), { name: "path", type: "varchar(500)", gen: (i) => `/mnt/reports/${2026}/${pad(i, 5)}.pdf` }, { name: "received_at", type: "datetime", gen: (i, r) => dateTime(r, i, 300) }],
      keys: [{ name: "PRIMARY", kind: "PRIMARY", columns: ["id"] }],
      foreignKeys: [],
    },
  ],
};

TABLES["mcp:shop-db1/common"] = (TABLES["shop-db1"] ?? []).filter((t) => t.schema === "shop");

// MARK: Servers and tunnels

/** An MCP server without a tool that lists tables (ADR 0075) */
export const HELPDESK_SOURCE = "mcp:helpdesk/tickets";
export const HELPDESK_KEY = "C-HELPDESK/tickets";

interface MockServer {
  /** Source id (ADR 0031): "<server>/<forward>" for a further database of a server. */
  id: string;
  /** Server of a further database (the tunnel is the server's). */
  server?: string;
  /** Remote MCP server (ADR 0036): source id "mcp:<connection>/<module>" */
  kind?: "mcp";
  title?: string;
  engine: Engine | null;
  tunnel: TunnelStatus;
  aiNamed: boolean;
  catalog: boolean;
  updated: string;
}

const servers: MockServer[] = [
  { id: "shop-db1", engine: "mysql", tunnel: { state: "connected" }, aiNamed: false, catalog: true, updated: "2026-11-21T08:14:00Z" },
  { id: "shop-db1/redis", server: "shop-db1", engine: "redis", tunnel: { state: "connected" }, aiNamed: false, catalog: true, updated: "2026-11-21T08:14:00Z" },
  { id: "shop-db1/mongodb", server: "shop-db1", engine: "mongodb", tunnel: { state: "connected" }, aiNamed: false, catalog: true, updated: "2026-11-21T08:14:00Z" },
  { id: "shop-db1/elasticsearch", server: "shop-db1", engine: "elasticsearch", tunnel: { state: "connected" }, aiNamed: false, catalog: true, updated: "2026-11-21T08:14:00Z" },
  { id: "bi-dwh1", engine: "postgresql", tunnel: { state: "disconnected", blocker: null }, aiNamed: false, catalog: true, updated: "2026-11-20T16:02:00Z" },
  { id: "bi-dwh1/mysql-socket", server: "bi-dwh1", engine: "mysql", tunnel: { state: "disconnected", blocker: null }, aiNamed: false, catalog: false, updated: "" },
  { id: "reports-sftp1", engine: "mysql", tunnel: { state: "failed", message: "Permission denied (publickey)" }, aiNamed: true, catalog: true, updated: "2026-11-12T10:30:00Z" },
  { id: "legacy-reports1", engine: null, tunnel: { state: "disconnected", blocker: null }, aiNamed: false, catalog: false, updated: "" },
  { id: HELPDESK_SOURCE, server: "helpdesk", kind: "mcp", title: "helpdesk · tickets", engine: null, tunnel: { state: "connected" }, aiNamed: false, catalog: false, updated: "" },
  { id: "mcp:shop-db1/common", server: "shop-db1", kind: "mcp", title: "shop-db1 · common", engine: "mysql", tunnel: { state: "disconnected", blocker: null }, aiNamed: false, catalog: true, updated: "2026-11-25T09:30:00Z" },
];

function server(id: string): MockServer | undefined {
  return servers.find((s) => s.id === id);
}

const serverOf = (entry: MockServer) => entry.server ?? entry.id;
/** Module label of a database (glossary scopes, ADR 0042) */
const moduleOf = (entry: MockServer) => (entry.kind === "mcp" ? "" : entry.server ? entry.id.slice(entry.server.length + 1) : entry.engine === "postgresql" ? "postgres" : "mysql");
const titleOf = (entry: MockServer) => entry.title ?? (entry.server ? `${entry.server} · ${entry.id.slice(entry.server.length + 1)}` : entry.id);

// MARK: Remote MCP server in the Data tab (ADR 0036)

export const MCP_SOURCE = "mcp:shop-db1/common";
export const MCP_KEY = "C-SHOP/common";
/** Tools of the mock MCP server – mock.ts' remote_mcp_review / login change them too. */
export const mcpMock = {
  loggedIn: true,
  fetched: "2026-11-25 09:30:00",
  tools: [
    { name: "list_tables", description: "Tables and views of the shop database with row estimates.", state: "confirmed", access: "read", runnable: true, role: "tables", canList: true, canQuery: false, fields: [{ name: "schema", kind: "text", required: false, description: "Optional filter", defaultValue: null, options: [] }] },
    { name: "describe_table", description: "Columns of one table, e.g. shop.orders.", state: "confirmed", access: "read", runnable: true, role: "structure", canList: false, canQuery: false, fields: [{ name: "table", kind: "text", required: true, description: "schema.table", defaultValue: null, options: [] }] },
    { name: "query", description: "Runs one read-only MySQL statement and returns at most 500 rows as tab separated text.", state: "confirmed", access: "read", runnable: true, role: "query", canList: false, canQuery: true, fields: [{ name: "sql", kind: "multiline", required: true, description: "", defaultValue: null, options: [] }] },
    {
      name: "customer_lookup",
      description: "Customers by e-mail / city with their order count, as JSON.",
      state: "confirmed",
      access: "read",
      runnable: true,
      role: null,
      canList: true,
      canQuery: false,
      fields: [
        { name: "city", kind: "text", required: false, description: "City (exact)", defaultValue: null, options: [] },
        { name: "email", kind: "text", required: false, description: "Part of the e-mail address", defaultValue: null, options: [] },
        { name: "include_tests", kind: "boolean", required: false, description: "Also test customers", defaultValue: "false", options: [] },
        { name: "limit", kind: "integer", required: false, description: "At most 200", defaultValue: "20", options: [] },
        { name: "segment", kind: "choice", required: false, description: "", defaultValue: null, options: ["new", "regular", "vip"] },
      ],
    },
    { name: "server_info", description: "Version and size of the database (structured content).", state: "new", access: "read", runnable: false, role: null, canList: false, canQuery: false, fields: [] },
    { name: "rebuild_cache", description: "Rebuilds the reporting cache.", state: "confirmed", access: "write", runnable: false, role: null, canList: false, canQuery: false, fields: [{ name: "full", kind: "boolean", required: false, description: "", defaultValue: null, options: [] }] },
  ] as McpTool[],
};

const mockField = (name: string, required: boolean, description: string, options: string[] = []) => ({ name, kind: options.length ? ("choice" as const) : ("text" as const), required, description, defaultValue: null, options });
export const helpdeskMock: typeof mcpMock = {
  loggedIn: true,
  fetched: "2026-12-23 09:12:00",
  tools: [
    { name: "search_tickets", description: "Tickets by subject, customer or status, newest first.", state: "confirmed", access: "read", runnable: true, role: null, canList: false, canQuery: false, fields: [mockField("query", true, "Words in the subject"), mockField("status", false, "", ["open", "pending", "closed"])] },
    { name: "get_ticket", description: "One ticket with its messages.", state: "confirmed", access: "read", runnable: true, role: null, canList: false, canQuery: false, fields: [mockField("ticket_id", true, "Number of the ticket")] },
    { name: "list_customer_tickets", description: "All tickets of a customer.", state: "confirmed", access: "read", runnable: true, role: null, canList: false, canQuery: false, fields: [mockField("customer_id", true, "")] },
    { name: "list_queues", description: "Queues with their open tickets.", state: "confirmed", access: "read", runnable: true, role: null, canList: true, canQuery: false, fields: [] },
    { name: "get_agent_stats", description: "Tickets per agent and week.", state: "new", access: "read", runnable: false, role: null, canList: true, canQuery: false, fields: [] },
    { name: "reply_ticket", description: "Sends an answer to the customer.", state: "confirmed", access: "write", runnable: false, role: null, canList: false, canQuery: false, fields: [mockField("ticket_id", true, ""), mockField("text", true, "")] },
    { name: "delete_ticket", description: "Deletes a ticket.", state: "confirmed", access: "excluded", runnable: false, role: null, canList: false, canQuery: false, fields: [mockField("ticket_id", true, "")] },
  ],
};
const mcpOf = (id: string) => (id === HELPDESK_SOURCE ? helpdeskMock : mcpMock);
/** Earlier arguments per "server|tool" – the engine keeps them in memory too */
const mockRecent: Record<string, McpRecent[]> = {};

function helpdeskRun(tool: string, values: Record<string, string>): McpToolRun {
  const base: McpToolRun = { arguments: JSON.stringify(values, null, 2), result: null, note: null, text: "", json: null, error: null, elapsedMs: 180, resultId: null };
  const t = helpdeskMock.tools.find((x) => x.name === tool);
  if (!t?.runnable) return { ...base, error: { kind: "refused", message: `“${tool}” is not confirmed for reading – review it first.` } };
  const missing = t.fields.find((f) => f.required && !values[f.name]?.trim());
  if (missing) return { ...base, error: { kind: "server", message: `“${missing.name}” is required` } };
  const table = (columns: string[], rows: (string | null)[][]): McpToolRun => {
    const result: TabularResult = { columns, rows, kinds: kindsOf(columns, rows, {}) };
    const objects = rows.map((r) => Object.fromEntries(columns.map((c, i) => [c, r[i]])));
    return { ...base, result, text: JSON.stringify(objects), json: JSON.stringify(objects, null, 2), resultId: keepResult(result, tool, "mysql", () => result) };
  };
  const subjects = ["Login not possible after the update", "Login code never arrives", "Login on a second device", "Wrong login page language", "Login blocked after three attempts", "Invoice shows the old address", "Cancel the plus plan"];
  const tickets = subjects.map((subject, i) => [String(4711 - i * 13), subject, i % 3 === 1 ? "open" : "closed", String(1001 + (i % 4)), `customer${i + 1}@example.com`, `2026-12-${String(22 - i).padStart(2, "0")} 09:${10 + i}:00`]);
  if (tool === "search_tickets") {
    const words = (values.query ?? "").toLowerCase();
    return table(["id", "subject", "status", "customer_id", "email", "created"], tickets.filter((r) => (r[1] ?? "").toLowerCase().includes(words) && (!values.status || r[2] === values.status)));
  }
  if (tool === "get_ticket") {
    const row = tickets.find((r) => r[0] === values.ticket_id);
    if (!row) return { ...base, error: { kind: "server", message: `No ticket ${values.ticket_id}` } };
    return table(["ticket_id", "from", "sent", "text"], [[row[0] ?? "", row[4] ?? "", row[5] ?? "", `${row[1]}.`], [row[0] ?? "", "Max Mustermann", row[5] ?? "", "We are looking into it."]]);
  }
  if (tool === "list_queues") return table(["queue", "open"], [["accounts", "12"], ["billing", "4"]]);
  if (tool === "list_customer_tickets") return table(["id", "subject", "status"], tickets.filter((r) => r[3] === values.customer_id).map((r) => r.slice(0, 3)));
  return table(["agent", "week", "tickets"], [["Max Mustermann", "2026-51", "31"]]);
}

export function reviewMcpMock(decisions: { tool: string; access: "read" | "write" | "excluded" }[], mock: typeof mcpMock = mcpMock): void {
  for (const d of decisions) {
    const t = mock.tools.find((x) => x.name === d.tool);
    if (t) Object.assign(t, { access: d.access, state: "confirmed", runnable: d.access === "read" });
  }
}

function mcpInfo(id: string): McpInfo {
  const mock = mcpOf(id);
  const role = (r: string) => mock.tools.find((t) => t.role === r && t.runnable)?.name ?? null;
  return {
    key: id === HELPDESK_SOURCE ? HELPDESK_KEY : MCP_KEY,
    tables: role("tables"),
    structure: role("structure"),
    query: role("query"),
    pending: mock.tools.filter((t) => t.state !== "confirmed").length,
    toolCount: mock.tools.length,
    oauth: mock === mcpMock,
    loggedIn: mock.loggedIn,
    engineGuessed: false,
    fetched: mock.fetched,
    direct: mock !== mcpMock,
  };
}

function mcpTools(id: string): McpTools {
  const info = mcpInfo(id);
  const entry = server(id);
  return { serverId: id, title: entry?.title ?? id, key: info.key, info, tunnel: entry?.tunnel ?? { state: "disconnected", blocker: null }, tools: clone(mcpOf(id).tools) };
}

function mcpRun(tool: string, values: Record<string, string>): McpToolRun {
  const none: McpToolRun = { arguments: JSON.stringify(values, null, 2), result: null, note: null, text: "", json: null, error: null, elapsedMs: 80 + Math.round(Math.random() * 200), resultId: null };
  const t = mcpMock.tools.find((x) => x.name === tool);
  if (!t?.runnable) return { ...none, error: { kind: "refused", message: `“${tool}” is not confirmed for reading – review it first.` } };
  if (!mcpMock.loggedIn) return { ...none, error: { kind: "login", message: "Not logged in to shop-db1 · common – Log in first." } };
  const defs = TABLES["shop-db1"] ?? [];
  const asTable = (columns: string[], rows: (string | null)[][], note: string | null = null): McpToolRun => {
    const result: TabularResult = { columns, rows, kinds: kindsOf(columns, rows, {}) };
    const lines = [columns.join("\t"), ...rows.map((row) => row.map((v) => v ?? "NULL").join("\t"))];
    return { ...none, result, note, text: lines.join("\n"), resultId: keepResult(result, tool, "mysql", () => result) };
  };
  switch (tool) {
    case "list_tables": {
      const wanted = values.schema?.trim();
      const rows = defs.filter((d) => !wanted || d.schema === wanted).map((d) => [d.schema, d.name, d.view ? "VIEW" : "BASE TABLE", d.view ? null : String(d.rows), d.comment ?? ""]);
      return asTable(["TABLE_SCHEMA", "TABLE_NAME", "TABLE_TYPE", "TABLE_ROWS", "TABLE_COMMENT"], rows);
    }
    case "describe_table": {
      const def = defs.find((d) => `${d.schema}.${d.name}` === values.table?.trim());
      if (!def) return { ...none, error: { kind: "server", message: `Error: Unknown table ${values.table ?? ""}` } };
      const primary = def.keys.find((k) => k.kind === "PRIMARY")?.columns ?? [];
      return asTable(
        ["COLUMN_NAME", "COLUMN_TYPE", "IS_NULLABLE", "COLUMN_KEY", "COLUMN_COMMENT"],
        def.columns.map((c) => [c.name, c.type, c.nullable ? "YES" : "NO", primary.includes(c.name) ? "PRI" : "", c.comment ?? ""]),
      );
    }
    case "query": {
      const run = runQuery("shop-db1", values.sql ?? "", 0, (values.sql ?? "").length, 500);
      if (run.error) return { ...none, error: { kind: "server", message: `Error: ${run.error.message}` } };
      return run.result ? asTable(run.result.columns, run.result.rows, run.more ? "… more than 500 rows – add a LIMIT or narrow the WHERE clause" : null) : none;
    }
    case "customer_lookup": {
      const def = defs.find((d) => d.name === "customers");
      if (!def) return none;
      const columns = def.columns.map((c) => c.name);
      const at = (name: string) => columns.indexOf(name);
      const limit = Math.min(Math.max(parseInt(values.limit ?? "20", 10) || 20, 1), 200);
      const rows = rowsOf("shop-db1", def)
        .filter((row) => !values.city || row[at("city")] === values.city)
        .filter((row) => !values.email || (row[at("email")] ?? "").includes(values.email))
        .filter((row) => !values.segment || row[at("segment")] === values.segment)
        .slice(0, limit);
      const objects = rows.map((row) => ({ id: Number(row[at("id")]), email: row[at("email")], firstname: row[at("firstname")], city: row[at("city")], segment: row[at("segment")], orders: (Number(row[at("id")]) * 7) % 13 }));
      const columnsOut = ["id", "email", "firstname", "city", "segment", "orders"];
      const table = asTable(columnsOut, objects.map((o) => columnsOut.map((c) => String(o[c as keyof typeof o] ?? ""))));
      const json = JSON.stringify(objects, null, 2);
      return { ...table, text: JSON.stringify(objects), json };
    }
    default:
      return { ...none, text: `${tool} done.` };
  }
}

/** Every database has its own module tunnel (ADR 0033): the event names the database source. */
function setTunnel(entry: MockServer, tunnel: TunnelStatus): void {
  entry.tunnel = tunnel;
  emit("data-tunnel-status", { serverId: entry.id, tunnel });
  emit("catalog-overview-changed", {});
}

function connect(id: string): void {
  const entry = server(id);
  if (!entry || entry.tunnel.state === "connected" || entry.tunnel.state === "connecting") return;
  // MCP server: Connect = tunnel + login + session (ADR 0036 addendum 2026-11-27)
  if (entry.kind === "mcp") {
    setTunnel(entry, { state: "connecting", text: `Connecting to ${entry.title}…` });
    setTimeout(() => setTunnel(entry, { state: "connected" }), 900);
    return;
  }
  setTunnel(entry, { state: "connecting", text: "Confirm user presence on the security key…" });
  setTimeout(() => setTunnel(entry, { state: "connecting", text: "2/2 Logging in…" }), 700);
  setTimeout(() => {
    setTunnel(entry, { state: "connected" });
    if (entry.catalog) {
      entry.updated = new Date().toISOString();
      emit("data-catalog-changed", { serverId: id });
    }
  }, 1500);
}

function tunnelError(entry: MockServer): DataError | null {
  switch (entry.tunnel.state) {
    case "connected":
      return null;
    case "connecting":
      return { kind: "tunnel", tunnel: "connecting", message: entry.kind === "mcp" ? `Connecting to ${titleOf(entry)} – this runs as soon as it is connected.` : `Waiting for the tunnel of ${entry.id} – this runs as soon as it is connected.` };
    default:
      return { kind: "tunnel", tunnel: "disconnected", message: entry.kind === "mcp" ? `${titleOf(entry)} is not connected.` : `The tunnel of ${entry.id} is not connected.` };
  }
}

// MARK: Catalog

function catalogTable(def: TableDef): CatalogTable {
  return {
    schema: def.schema,
    name: def.name,
    qualifiedName: `${def.schema}.${def.name}`,
    note: def.comment ?? null,
    rows: def.view ? null : def.rows,
    view: def.view === true,
    columns: def.columns.map((c) => ({ name: c.name, type: c.type, comment: c.comment ?? null })),
  };
}

/** This database refuses the SSH user (ADR 0077) until a login is saved – `mock.ts` adds the sources with a login. */
const NEEDS_LOGIN = "bi-dwh1/mysql-socket";
export const mockLoginSources = new Set<string>();
function loginError(entry: MockServer): DataError | null {
  if (entry.id !== NEEDS_LOGIN || entry.tunnel.state !== "connected" || mockLoginSources.has(entry.id)) return null;
  const detail = "ERROR 1045 (28000): Access denied for user 'firstname.lastname'@'localhost' (using password: NO)";
  const text = "No login is set for bi-dwh1 · mysql-socket – MoleCP used the SSH user “firstname.lastname” without password (MySQL auth_socket).";
  return { kind: "databaseLogin", message: `${text}\n\n${detail}`, databaseLogin: { issue: "missing", source: entry.id, title: "MySQL needs a login", text, detail } };
}

export function schemaOf(id: string): ServerSchema | null {
  const entry = server(id);
  if (!entry || !entry.catalog) return null;
  return {
    server: id,
    updated: entry.updated,
    access: true,
    error: null,
    engine: entry.engine ?? "mysql",
    tables: (TABLES[id] ?? []).map(catalogTable),
  };
}

function tableDef(serverId: string, table: string): TableDef | undefined {
  return (TABLES[serverId] ?? []).find((t) => `${t.schema}.${t.name}` === table);
}

const rowCache = new Map<string, (string | null)[][]>();

function rowsOf(serverId: string, def: TableDef): (string | null)[][] {
  const key = `${serverId}|${def.schema}.${def.name}`;
  const cached = rowCache.get(key);
  if (cached) return cached;
  const seed = [...key].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
  const rows: (string | null)[][] = [];
  for (let i = 0; i < def.rows; i++) {
    const r = mulberry32(seed + i * 7919);
    rows.push(def.columns.map((c) => c.gen(i, r)));
  }
  rowCache.set(key, rows);
  return rows;
}

// MARK: Column kinds (ColumnKind port)

export function kindOfType(type: string): ColumnKind | null {
  const t = type.toLowerCase().trim();
  if (!t) return null;
  if (t.endsWith("[]")) return "other";
  if (t.startsWith("tinyint(1)") || t.startsWith("bool")) return "bool";
  if (["date", "time", "timestamp", "interval", "year"].some((p) => t.startsWith(p))) return "date";
  if (["tinyint", "smallint", "mediumint", "bigint", "int", "integer", "serial", "bigserial", "smallserial", "bit", "oid"].some((p) => t === p || t.startsWith(p + "(") || t.startsWith(p + " "))) return "integer";
  if (["decimal", "numeric", "float", "double", "real", "money"].some((p) => t.startsWith(p))) return "decimal";
  if (t.startsWith("json")) return "json";
  if (t.includes("blob") || t.includes("binary") || t === "bytea") return "binary";
  if (t.startsWith("enum") || t.startsWith("set(")) return "enumeration";
  if (t.includes("char") || t.includes("text") || t === "uuid" || t === "name" || t === "citext" || t === "inet") return "text";
  return "other";
}

function inferKind(values: (string | null)[]): ColumnKind {
  const sample = values.filter((v): v is string => v !== null).slice(0, 200);
  if (!sample.length) return "text";
  const all = (re: RegExp) => sample.every((v) => re.test(v));
  if (all(/^-?[0-9]+$/)) return "integer";
  if (all(/^-?[0-9]*\.?[0-9]+([eE][-+]?[0-9]+)?$/)) return "decimal";
  if (all(/^[0-9]{4}-[0-9]{2}-[0-9]{2}([ T][0-9]{2}:[0-9]{2}(:[0-9]{2}(\.[0-9]+)?)?([+-][0-9:]+|Z)?)?$|^[0-9]{2}:[0-9]{2}:[0-9]{2}(\.[0-9]+)?$/)) return "date";
  if (sample.every((v) => (v.startsWith("{") && v.endsWith("}")) || (v.startsWith("[") && v.endsWith("]")))) return "json";
  return "text";
}

function kindsOf(columns: string[], rows: (string | null)[][], types: Record<string, string>): ColumnKind[] {
  return columns.map((name, index) => kindOfType(types[name] ?? "") ?? inferKind(rows.map((row) => row[index] ?? null)));
}

// MARK: Lexer (SQLLexer port, simplified)

type TokenKind = "keyword" | "function" | "identifier" | "quotedIdentifier" | "string" | "number" | "comment" | "semicolon";
interface Token {
  kind: TokenKind;
  from: number;
  to: number;
}

const KEYWORDS = new Set(
  ("select from where and or not in is null like ilike between join left right inner outer cross full natural on using group by order having limit " +
    "offset as distinct union intersect except all any some case when then else end asc desc with recursive exists true false interval regexp rlike " +
    "div mod xor lateral over partition window rows range unbounded preceding following current row fetch first next only similar collate escape " +
    "nulls last show describe explain insert into values update set delete create drop alter table view index truncate replace grant revoke merge " +
    "call lock unlock for share key primary foreign references default binary unsigned date time timestamp year month day hour minute second week " +
    "quarter character charset filter within returning do load handler rename commit rollback begin start transaction use outfile dumpfile").split(" "),
);
const NOT_FUNCTIONS = new Set(
  "in exists values not and or any all some using over as on from join into select where with when then else union intersect except lateral by is table filter within partition recursive".split(" "),
);
const WRITE_WORDS = new Set("insert update delete merge replace truncate drop alter create grant revoke call into lock handler".split(" "));

function tokens(text: string, engine: Engine): Token[] {
  const mysql = engine === "mysql";
  const out: Token[] = [];
  const n = text.length;
  const isWordStart = (c: string) => /[A-Za-z_]/.test(c) || c.charCodeAt(0) > 127;
  const isWord = (c: string) => isWordStart(c) || /[0-9$]/.test(c);
  let i = 0;
  while (i < n) {
    const c = text[i] as string;
    if (/\s/.test(c)) {
      i++;
      continue;
    }
    if ((c === "-" && text[i + 1] === "-" && (!mysql || i + 2 >= n || /\s/.test(text[i + 2] as string))) || (mysql && c === "#")) {
      const start = i;
      while (i < n && text[i] !== "\n") i++;
      out.push({ kind: "comment", from: start, to: i });
      continue;
    }
    if (c === "/" && text[i + 1] === "*") {
      const start = i;
      i += 2;
      while (i < n && !(text[i] === "*" && text[i + 1] === "/")) i++;
      i = Math.min(i + 2, n);
      out.push({ kind: "comment", from: start, to: i });
      continue;
    }
    if (c === "'" || c === '"' || (mysql && c === "`")) {
      const start = i;
      i++;
      while (i < n) {
        if (text[i] === "\\" && c !== "`") {
          i += 2;
          continue;
        }
        if (text[i] === c) {
          if (text[i + 1] === c) {
            i += 2;
            continue;
          }
          i++;
          break;
        }
        i++;
      }
      i = Math.min(i, n);
      out.push({ kind: c === "'" || (mysql && c === '"') ? "string" : "quotedIdentifier", from: start, to: i });
      continue;
    }
    if (/[0-9]/.test(c)) {
      const start = i;
      while (i < n && /[0-9.]/.test(text[i] as string)) i++;
      if (i < n && isWordStart(text[i] as string)) {
        while (i < n && isWord(text[i] as string)) i++;
        out.push({ kind: "identifier", from: start, to: i });
      } else out.push({ kind: "number", from: start, to: i });
      continue;
    }
    if (isWordStart(c) || (c === "@" && i + 1 < n)) {
      const start = i;
      i++;
      while (i < n && isWord(text[i] as string)) i++;
      const word = text.slice(start, i).toLowerCase();
      let next = i;
      while (next < n && /\s/.test(text[next] as string)) next++;
      const afterDot = start > 0 && text[start - 1] === ".";
      if (text[next] === "(" && !afterDot && !NOT_FUNCTIONS.has(word)) out.push({ kind: "function", from: start, to: i });
      else if (KEYWORDS.has(word) && !afterDot) out.push({ kind: "keyword", from: start, to: i });
      else out.push({ kind: "identifier", from: start, to: i });
      continue;
    }
    if (c === ";") out.push({ kind: "semicolon", from: i, to: i + 1 });
    i++;
  }
  return out;
}

/** Range of the statement around `at` (SQLLexer.statement, simplified). */
function statementAt(text: string, at: number, engine: Engine): [number, number] | null {
  const parts: { from: number; to: number; code: boolean }[] = [];
  let start = 0;
  let code = false;
  for (const token of tokens(text, engine)) {
    if (token.kind === "semicolon") {
      parts.push({ from: start, to: token.from, code });
      start = token.to;
      code = false;
    } else if (token.kind !== "comment") code = true;
  }
  parts.push({ from: start, to: text.length, code });
  let index = parts.findIndex((p) => at >= p.from && at <= p.to + 1);
  if (index < 0) return null;
  if (!parts[index]?.code) {
    let before = -1;
    for (let k = index - 1; k >= 0; k--) if (parts[k]?.code) { before = k; break; }
    if (before < 0) {
      const after = parts.findIndex((p, k) => k >= index && p.code);
      if (after < 0) return null;
      index = after;
    } else index = before;
  }
  const part = parts[index] as { from: number; to: number };
  let from = part.from;
  let to = part.to;
  while (from < to && /\s/.test(text[from] as string)) from++;
  while (to > from && /\s/.test(text[to - 1] as string)) to--;
  return to > from ? [from, to] : null;
}

function oneLine(sql: string, engine: Engine): string {
  let out = sql;
  for (const token of tokens(sql, engine).filter((t) => t.kind === "comment").reverse()) out = out.slice(0, token.from) + " " + out.slice(token.to);
  return out.replace(/\s+/g, " ").trim();
}

// MARK: Quoting

const ident = (name: string, engine: Engine) => (engine === "mysql" ? "`" + name.replace(/`/g, "``") + "`" : '"' + name.replace(/"/g, '""') + '"');
const literal = (value: string): string | null => (/[\\\u0000-\u001f]/.test(value) ? null : "'" + value.replace(/'/g, "''") + "'");
const quickValue = (value: string) => (/^-?[0-9]+(\.[0-9]+)?$/.test(value) ? value : literal(value));
function binaryLiteral(shown: string): string | null {
  let h = shown.toLowerCase();
  if (h.startsWith("0x")) h = h.slice(2);
  else if (/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(h)) h = h.replace(/-/g, "");
  else return null;
  if (!/^[0-9a-f]*$/.test(h) || h.length % 2) return null;
  return h ? "0x" + h : "''";
}

function tableRef(serverId: string, table: string): { engine: Engine; schema: string; table: string; database: string } | null {
  const entry = server(serverId);
  const def = tableDef(serverId, table);
  if (!entry || !def) return null;
  const engine = entry.engine ?? "mysql";
  if (engine === "postgresql") {
    const [database = "", schema = ""] = def.schema.split(".");
    return { engine, schema, table: def.name, database };
  }
  return { engine, schema: def.schema, table: def.name, database: def.schema };
}

function selectSql(ref: { engine: Engine; schema: string; table: string }, def: TableDef, filter: string, order: SortKey[], limit: number, offset: number, columns?: string[], script = false): string {
  const binary = ref.engine === "mysql" ? new Set(def.columns.filter((c) => kindOfType(c.type) === "binary").map((c) => c.name)) : new Set<string>();
  const list = columns ?? (binary.size ? def.columns.map((c) => c.name) : null);
  const columnList = list ? list.map((c) => (binary.has(c) ? `HEX(${ident(c, ref.engine)}) AS ${ident(c, ref.engine)}` : ident(c, ref.engine))).join(", ") : "*";
  const qualified = `${ident(ref.schema, ref.engine)}.${ident(ref.table, ref.engine)}`;
  const where = filter.trim();
  const orderList = order.map((k) => ident(k.column, ref.engine) + (k.descending ? " DESC" : "")).join(", ");
  if (script) {
    const lines = [`SELECT ${columnList}`, `FROM ${qualified}`];
    if (where) lines.push(`WHERE ${where}`);
    if (order.length) lines.push(`ORDER BY ${orderList}`);
    lines.push(`LIMIT ${limit}` + (offset > 0 ? ` OFFSET ${offset}` : ""));
    return lines.join("\n") + ";";
  }
  let sql = `SELECT ${columnList} FROM ${qualified}${where ? ` WHERE ${where}` : ""}`;
  if (order.length) sql += ` ORDER BY ${orderList}`;
  sql += ` LIMIT ${limit}`;
  if (offset > 0) sql += ` OFFSET ${offset}`;
  return sql;
}

// MARK: WHERE evaluation (mock only: comparisons, IN, LIKE, IS NULL, BETWEEN, AND/OR/NOT, parentheses)

type Row = (string | null)[];
type Predicate = (row: Row) => boolean;

class FilterError extends Error {
  constructor(message: string, readonly refused = false) {
    super(message);
  }
}

function compileFilter(filter: string, columns: string[], engine: Engine): Predicate {
  const text = filter.trim();
  if (!text) return () => true;
  const toks = tokens(text, engine);
  if (toks.some((t) => t.kind === "semicolon")) throw new FilterError("Filter refused: only one statement is allowed (no ;)", true);
  for (const t of toks) {
    const word = text.slice(t.from, t.to).toLowerCase();
    if ((t.kind === "keyword" || t.kind === "identifier") && WRITE_WORDS.has(word)) throw new FilterError(`Filter refused: “${word}” is not allowed in a read-only query`, true);
    if (word === "select") throw new FilterError("mock: subqueries are not simulated (the real engine runs them)");
  }
  // own small tokenizer for operators
  const parts: string[] = text.match(/'(?:[^']|'')*'|`[^`]*`|"[^"]*"|<>|!=|<=|>=|[=<>(),]|[^\s=<>(),!]+/g) ?? [];
  let pos = 0;
  const peek = () => parts[pos]?.toLowerCase();
  const next = () => parts[pos++] ?? "";
  const value = (raw: string): string | null => {
    if (raw.startsWith("'")) return raw.slice(1, -1).replace(/''/g, "'");
    if (raw.toLowerCase() === "null") return null;
    return raw;
  };
  const column = (raw: string): number => {
    const name = raw.replace(/^[`"]|[`"]$/g, "").split(".").pop() ?? raw;
    const index = columns.indexOf(name);
    if (index < 0) throw new FilterError(engine === "mysql" ? `ERROR 1054 (42S22) at line 1: Unknown column '${name}' in 'where clause'` : `ERROR:  column "${name}" does not exist`);
    return index;
  };
  const cmp = (a: string, b: string) => {
    const x = Number(a);
    const y = Number(b);
    if (a.trim() !== "" && b.trim() !== "" && !isNaN(x) && !isNaN(y)) return x - y;
    return a.localeCompare(b, undefined, { sensitivity: "base" });
  };
  function predicate(): Predicate {
    const index = column(next());
    let negate = false;
    if (peek() === "not") {
      next();
      negate = true;
    }
    const op = next().toLowerCase();
    const wrap = (p: Predicate): Predicate => (negate ? (row) => !p(row) : p);
    if (op === "is") {
      let isNot = false;
      if (peek() === "not") {
        next();
        isNot = true;
      }
      if (next().toLowerCase() !== "null") throw new FilterError("ERROR 1064 (42000): syntax error near IS");
      return (row) => (row[index] === null) !== isNot;
    }
    if (op === "in") {
      if (next() !== "(") throw new FilterError("ERROR 1064 (42000): syntax error near IN");
      const list: (string | null)[] = [];
      while (pos < parts.length && peek() !== ")") {
        const raw = next();
        if (raw !== ",") list.push(value(raw));
      }
      next();
      return wrap((row) => {
        const v = row[index] ?? null;
        return v !== null && list.some((x) => x !== null && cmp(v, x) === 0);
      });
    }
    if (op === "like") {
      const pattern = value(next()) ?? "";
      const re = new RegExp("^" + pattern.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/%/g, ".*").replace(/_/g, ".") + "$", "is");
      return wrap((row) => row[index] != null && re.test(row[index] as string));
    }
    if (op === "between") {
      const low = value(next()) ?? "";
      if (peek() !== "and") throw new FilterError("ERROR 1064 (42000): BETWEEN needs AND");
      next();
      const high = value(next()) ?? "";
      return wrap((row) => row[index] != null && cmp(row[index] as string, low) >= 0 && cmp(row[index] as string, high) <= 0);
    }
    const right = value(next());
    const test = (v: string | null): boolean => {
      if (v === null || right === null) return false;
      const c = cmp(v, right);
      switch (op) {
        case "=": return c === 0;
        case "!=":
        case "<>": return c !== 0;
        case "<": return c < 0;
        case ">": return c > 0;
        case "<=": return c <= 0;
        case ">=": return c >= 0;
        default: throw new FilterError(`ERROR 1064 (42000): You have an error in your SQL syntax near '${op}'`);
      }
    };
    return (row) => test(row[index] ?? null);
  }
  function factor(): Predicate {
    if (peek() === "not") {
      next();
      const inner = factor();
      return (row) => !inner(row);
    }
    if (peek() === "(") {
      next();
      const inner = expr();
      next();
      return inner;
    }
    return predicate();
  }
  function term(): Predicate {
    let left = factor();
    while (peek() === "and") {
      next();
      const a = left;
      const b = factor();
      left = (row) => a(row) && b(row);
    }
    return left;
  }
  function expr(): Predicate {
    let left = term();
    while (peek() === "or") {
      next();
      const a = left;
      const b = term();
      left = (row) => a(row) || b(row);
    }
    return left;
  }
  const result = expr();
  if (pos < parts.length) throw new FilterError(`ERROR 1064 (42000): You have an error in your SQL syntax near '${parts.slice(pos).join(" ")}'`);
  // compile once with a sample to surface errors early
  return result;
}

function compareValues(x: string | null, y: string | null): number {
  if (x === null && y === null) return 0;
  if (x === null) return -1;
  if (y === null) return 1;
  const a = Number(x);
  const b = Number(y);
  if (x.trim() !== "" && y.trim() !== "" && !isNaN(a) && !isNaN(b)) return a - b;
  return x.localeCompare(y, undefined, { numeric: true, sensitivity: "base" });
}

function sortRows(rows: Row[], columns: string[], order: SortKey[]): Row[] {
  if (!order.length) return rows;
  const keys = order.map((k) => ({ index: columns.indexOf(k.column), desc: k.descending })).filter((k) => k.index >= 0);
  return [...rows].sort((a, b) => {
    for (const k of keys) {
      const c = compareValues(a[k.index] ?? null, b[k.index] ?? null);
      if (c !== 0) return k.desc ? -c : c;
    }
    return 0;
  });
}

// MARK: Results kept for export / quick filters

const results = new Map<string, { result: TabularResult; name: string; all: () => TabularResult; engine: Engine }>();
let resultCounter = 0;
function keepResult(result: TabularResult, name: string, engine: Engine, all: () => TabularResult): string {
  const key = `r${++resultCounter}`;
  results.set(key, { result, name, engine, all });
  if (results.size > 60) results.delete(results.keys().next().value as string);
  return key;
}

// MARK: Persisted shared state (query tabs, hidden columns, filter history, export options, row limit)

interface Persisted {
  history: Record<string, QueryHistoryEntry[]>;
  queries: Record<string, SavedQuery[]>;
  selected: Record<string, string>;
  hidden: Record<string, string[]>;
  filters: Record<string, string[]>;
  exportOptions: ExportOptions;
  rowLimit: number;
  windows: Record<string, DataWindowState>;
}

const defaultExport: ExportOptions = { format: "csv", delimiter: ",", header: true, quoteAll: false, nullText: "", bom: false, crlf: false, rowsPerInsert: 100, tableName: "export" };

let store: Persisted = {
  queries: {
    "shop-db1": [
      { id: "q-1", temporary: false, name: "Revenue by product", sql: "-- conversions per product\nSELECT product_code, COUNT(*) AS orders, SUM(amount) AS revenue\nFROM shop.orders o\nWHERE o.is_test = 0 AND o.status <> 'cancelled'\nGROUP BY product_code;\n\nSET @PRODUCT = 'PRO';\nSELECT id, order_no, amount, created_at FROM shop.orders WHERE product_code = @PRODUCT ORDER BY created_at DESC LIMIT 50;", database: "shop" },
      { id: "q-2", temporary: false, name: "Open invoices", sql: "SELECT * FROM finance.invoices WHERE status = 'open' ORDER BY due_date", database: "finance" },
    ],
  },
  history: {
    "shop-db1": [
      { id: "h-1", at: Date.now() - 4 * 60_000, sql: "SELECT id, order_no, amount\nFROM shop.orders\nWHERE status = 'paid'\nORDER BY created_at DESC", database: "shop", rows: 100, more: true, ms: 84 },
      { id: "h-2", at: Date.now() - 95 * 60_000, sql: "SELECT statsu FROM shop.orders", database: "shop", ms: 12 },
      { id: "h-3", at: Date.now() - 26 * 3_600_000, sql: "SELECT * FROM finance.invoices WHERE status = 'open' ORDER BY due_date", database: "finance", rows: 1, ms: 31 },
    ],
  },
  selected: {},
  hidden: {},
  filters: { "shop-db1|shop.orders": ["status = 'paid'", "id IN (10, 20, 33, 45)", "created_at > '2026-11-01' AND is_test = 0"] },
  exportOptions: defaultExport,
  rowLimit: 100,
  windows: {},
};

const STORAGE = "molecp-mock-data-store";
function loadPersisted(): void {
  try {
    const raw = localStorage.getItem(STORAGE);
    if (raw) store = { ...store, ...(JSON.parse(raw) as Partial<Persisted>) };
  } catch {
    /* storage blocked */
  }
}
function persist(): void {
  try {
    // temporary tabs live only until the app quits – never stored (like the engine's saved::save)
    const queries = Object.fromEntries(Object.entries(store.queries).map(([id, list]) => [id, list.filter((q) => !q.temporary)]));
    localStorage.setItem(STORAGE, JSON.stringify({ ...store, queries }));
  } catch {
    /* storage blocked */
  }
}
loadPersisted();

let queryCounter = Date.now();
const newId = () => `q-${(++queryCounter).toString(36)}`;

function queriesOf(serverId: string): SavedQuery[] {
  let list = store.queries[serverId];
  if (!list || !list.length) {
    list = [{ id: newId(), name: "Query 1", sql: "", database: null, temporary: false }];
    store.queries[serverId] = list;
    persist();
  }
  return list;
}

function newName(existing: SavedQuery[]): string {
  let n = existing.length + 1;
  const names = new Set(existing.map((q) => q.name));
  while (names.has(`Query ${n}`)) n++;
  return `Query ${n}`;
}

function changed(what: "queries" | "hidden" | "filters" | "history", serverId: string): void {
  persist();
  emit("data-store-changed", { what, serverId }, true);
}

// MARK: Completion (SQLCompletion port, simplified)

function sqlSchema(table: CatalogTable, engine: Engine): string {
  if (engine !== "postgresql") return table.schema;
  const dot = table.schema.indexOf(".");
  return dot < 0 ? table.schema : table.schema.slice(dot + 1);
}

function writeName(value: string, engine: Engine): string {
  const simple = /^[A-Za-z_][A-Za-z0-9_]*$/.test(value) && !KEYWORDS.has(value.toLowerCase()) && (engine === "mysql" || value === value.toLowerCase());
  return simple ? value : ident(value, engine);
}

function references(toks: Token[], text: string, engine: Engine, tables: CatalogTable[], defaultSchema: string | null): { table: CatalogTable; alias: string | null }[] {
  const val = (t: Token) => (t.kind === "quotedIdentifier" ? text.slice(t.from + 1, t.to - 1) : text.slice(t.from, t.to));
  const isName = (t: Token | undefined) => !!t && (t.kind === "identifier" || t.kind === "quotedIdentifier");
  const charAfter = (t: Token) => {
    let k = t.to;
    while (k < text.length && /\s/.test(text[k] as string)) k++;
    return text[k];
  };
  const out: { table: CatalogTable; alias: string | null }[] = [];
  let i = 0;
  while (i < toks.length) {
    const t = toks[i] as Token;
    const word = t.kind === "keyword" ? text.slice(t.from, t.to).toLowerCase() : "";
    if (word !== "from" && word !== "join") {
      i++;
      continue;
    }
    let j = i + 1;
    while (j < toks.length && isName(toks[j])) {
      let schema: string | null = null;
      let name = val(toks[j] as Token);
      const nextTok = toks[j + 1];
      if (nextTok && isName(nextTok) && text[(toks[j] as Token).to] === "." && nextTok.from === (toks[j] as Token).to + 1) {
        schema = name;
        name = val(nextTok);
        j++;
      }
      const end = toks[j] as Token;
      j++;
      let alias: string | null = null;
      if (charAfter(end) !== "," && j < toks.length) {
        const a = toks[j] as Token;
        if (a.kind === "keyword" && text.slice(a.from, a.to).toLowerCase() === "as" && isName(toks[j + 1])) {
          alias = val(toks[j + 1] as Token);
          j += 2;
        } else if (isName(a)) {
          alias = val(a);
          j++;
        }
      }
      const candidates = tables.filter((tb) => tb.name.toLowerCase() === name.toLowerCase() && (schema === null || sqlSchema(tb, engine).toLowerCase() === schema.toLowerCase()));
      const hit = candidates.find((tb) => sqlSchema(tb, engine) === defaultSchema) ?? candidates[0];
      if (hit) out.push({ table: hit, alias });
      const last = toks[j - 1] ?? end;
      if (charAfter(last) !== ",") break;
    }
    i = Math.max(j, i + 1);
  }
  return out;
}

function completions(serverId: string, text: string, cursor: number, manual: boolean, database: string | null, contextName: string | null): Suggestions | null {
  const entry = server(serverId);
  const schema = schemaOf(serverId);
  if (!entry || !schema || !schema.tables.length) return null;
  const engine = entry.engine ?? "mysql";
  const context = contextName ? schema.tables.find((t) => t.qualifiedName === contextName) ?? null : null;
  let tables = schema.tables;
  let defaultSchema: string | null;
  if (engine === "postgresql") {
    const db = database ?? (context ? context.schema.split(".")[0] ?? null : null);
    if (db) tables = tables.filter((t) => t.schema.startsWith(db + "."));
    defaultSchema = context ? sqlSchema(context, engine) : "public";
  } else defaultSchema = context?.schema ?? database;

  const toks = tokens(text, engine);
  const inside = toks.some((t) => {
    if (!["string", "comment", "quotedIdentifier"].includes(t.kind) || !(t.from < cursor && cursor <= t.to)) return false;
    if (cursor < t.to || t.kind === "comment") return true;
    const body = text.slice(t.from, t.to);
    return body.length < 2 || body[body.length - 1] !== body[0];
  });
  if (inside) return null;
  let start = cursor;
  while (start > 0 && /[A-Za-z0-9_$\u0080-\uffff]/.test(text[start - 1] as string)) start--;
  const prefix = text.slice(start, cursor);
  if (/^[0-9]/.test(prefix)) return null;

  let qualifier: string | null = null;
  let qualifierSchema: string | null = null;
  if (start > 0 && text[start - 1] === ".") {
    const nameEnding = (end: number): [string, number] | null => {
      const t = [...toks].reverse().find((x) => x.to === end && ["identifier", "quotedIdentifier", "keyword"].includes(x.kind));
      if (!t) return null;
      const v = text.slice(t.from, t.to);
      return [t.kind === "quotedIdentifier" ? v.slice(1, -1) : v, t.from];
    };
    const q = nameEnding(start - 1);
    if (!q) return null;
    qualifier = q[0];
    if (q[1] > 0 && text[q[1] - 1] === ".") qualifierSchema = nameEnding(q[1] - 1)?.[0] ?? null;
  }
  if (!manual && !prefix && qualifier === null) return null;

  const stmt = statementAt(text, cursor, engine) ?? [0, text.length];
  const stmtTokens = toks.filter((t) => (t.from >= stmt[0] && t.from < stmt[1]) || t.from === stmt[1]);
  const referenced = references(stmtTokens, text, engine, tables, defaultSchema);
  const lower = prefix.toLowerCase();
  const matches = (value: string): number | null => {
    const v = value.toLowerCase();
    if (!lower || v.startsWith(lower)) return 0;
    return v.includes(lower) ? 1 : null;
  };
  const columnsOf = (t: CatalogTable): CompletionItem[] => t.columns.map((c) => ({ kind: "column", text: writeName(c.name, engine), detail: c.type }));
  const tableItem = (t: CatalogTable, qualified: boolean): CompletionItem => {
    const s = sqlSchema(t, engine);
    return {
      kind: "table",
      text: qualified ? writeName(s, engine) + "." + writeName(t.name, engine) : writeName(t.name, engine),
      detail: (t.view ? "view in " : "") + s + (t.rows !== null ? ` · ~${t.rows}` : ""),
    };
  };
  const finish = (groups: CompletionItem[][]): Suggestions | null => {
    const seen = new Set<string>();
    const ranked: [number, number, CompletionItem][] = [];
    let order = 0;
    for (const group of groups)
      for (const item of group) {
        const key = item.text.toLowerCase();
        const plain = item.text.replace(/^[`"]|[`"]$/g, "");
        const last = plain.split(".").pop() ?? plain;
        const quality = matches(last) ?? matches(plain);
        if (seen.has(key) || quality === null) continue;
        seen.add(key);
        if (lower && last.toLowerCase() === lower && item.kind !== "table") continue;
        ranked.push([quality, order++, item]);
      }
    const items = ranked.sort((a, b) => a[0] - b[0] || a[1] - b[1]).slice(0, 60).map((x) => x[2]);
    return items.length ? { from: start, to: cursor, items } : null;
  };

  if (qualifier !== null) {
    const q = qualifier.toLowerCase();
    const groups: CompletionItem[][] = [];
    const hit = referenced.find((r) => r.alias?.toLowerCase() === q) ?? referenced.find((r) => r.table.name.toLowerCase() === q);
    if (hit) groups.push(columnsOf(hit.table));
    const named = tables.filter((t) => t.name.toLowerCase() === q && (qualifierSchema === null || sqlSchema(t, engine).toLowerCase() === qualifierSchema.toLowerCase()));
    const table = named.find((t) => sqlSchema(t, engine) === defaultSchema) ?? named[0];
    if (table) groups.push(columnsOf(table));
    if (qualifierSchema === null) groups.push(tables.filter((t) => sqlSchema(t, engine).toLowerCase() === q).map((t) => tableItem(t, false)));
    return finish(groups);
  }

  const previous = [...toks].reverse().find((t) => t.to <= start && t.kind !== "comment");
  const previousWord = previous ? text.slice(previous.from, previous.to).toLowerCase() : "";
  const wantsTable = previous?.kind === "keyword" && ["from", "join", "into", "update", "table"].includes(previousWord);
  const contextColumns = [...referenced.map((r) => r.table), ...(context ? [context] : [])].flatMap(columnsOf);
  const aliases = referenced.flatMap((r) => (r.alias ? [{ kind: "table" as const, text: r.alias, detail: `alias of ${r.table.name}` }] : []));
  const rank = (t: CatalogTable) => (sqlSchema(t, engine) === defaultSchema ? 0 : 1);
  const sorted = [...tables].sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
  const tableItems = sorted.map((t) => tableItem(t, defaultSchema !== null && sqlSchema(t, engine) !== defaultSchema));
  const schemas: CompletionItem[] = [];
  for (const t of tables) {
    const s = writeName(sqlSchema(t, engine), engine);
    if (!schemas.some((x) => x.text === s)) schemas.push({ kind: "schema", text: s, detail: engine === "postgresql" ? "schema" : "database" });
  }
  const upper = prefix ? prefix[0] === (prefix[0] as string).toUpperCase() : true;
  const keywords: CompletionItem[] =
    lower.length < 2 || wantsTable
      ? []
      : [...KEYWORDS].filter((k) => !WRITE_WORDS.has(k) && k.startsWith(lower)).sort().map((k) => ({ kind: "keyword", text: upper ? k.toUpperCase() : k, detail: "keyword" }));
  const functions: CompletionItem[] =
    lower.length < 2 || wantsTable
      ? []
      : FUNCTIONS.filter((f) => f.engines === "both" || f.engines === engine).map((f) => ({ kind: "function", text: (upper ? f.name : f.name.toLowerCase()) + "(", detail: `${f.name}(${f.arguments.join(", ")})` }));
  return finish(wantsTable ? [tableItems, schemas, contextColumns] : [aliases, contextColumns, tableItems, schemas, functions, keywords]);
}

// MARK: Function help (SQLFunctionHelp port, subset)

type FnEntry = Omit<FunctionHint, "argument">;
const fn = (name: string, args: string[], summary: string, engines: FnEntry["engines"] = "both", example: string | null = null): FnEntry => ({ name, arguments: args, summary, engines, example });
const FUNCTIONS: FnEntry[] = [
  fn("COUNT", ["expr | * | DISTINCT expr"], "Number of rows (COUNT(*)) or of non-NULL values of expr in the group.", "both", "COUNT(DISTINCT customer_id)"),
  fn("SUM", ["[DISTINCT] expr"], "Sum of the non-NULL values in the group; NULL if there are none."),
  fn("AVG", ["[DISTINCT] expr"], "Average of the non-NULL values in the group."),
  fn("MIN", ["expr"], "Smallest value of expr in the group (NULLs ignored)."),
  fn("MAX", ["expr"], "Largest value of expr in the group (NULLs ignored).", "both", "MAX(created_at)"),
  fn("GROUP_CONCAT", ["[DISTINCT] expr [ORDER BY …] [SEPARATOR 'str']"], "Joins the group's values into one string (default separator ',').", "mysql", "GROUP_CONCAT(id ORDER BY id SEPARATOR ', ')"),
  fn("STRING_AGG", ["expr", "delimiter [ORDER BY …]"], "Joins the group's values into one string with the delimiter.", "postgresql", "STRING_AGG(name, ', ' ORDER BY name)"),
  fn("COALESCE", ["value1", "value2", "…"], "First argument that is not NULL.", "both", "COALESCE(nickname, firstname, '-')"),
  fn("IFNULL", ["expr", "fallback"], "expr, or fallback if expr is NULL.", "mysql"),
  fn("NULLIF", ["a", "b"], "NULL if a = b, else a (e.g. avoid division by zero: x / NULLIF(y, 0))."),
  fn("IF", ["condition", "then", "else"], "then if the condition is true, else the third argument.", "mysql", "IF(amount > 100, 'big', 'small')"),
  fn("CONCAT", ["str1", "str2", "…"], "Joins the strings. MySQL: NULL if any argument is NULL; PostgreSQL treats NULL as ''."),
  fn("LOWER", ["str"], "Lower case."),
  fn("UPPER", ["str"], "Upper case."),
  fn("SUBSTRING", ["str", "start (1 = first)", "[length]"], "Part of str from start (1-based).", "both", "SUBSTRING(email, 1, 5)"),
  fn("SUBSTRING_INDEX", ["str", "delimiter", "count"], "Part before the count-th delimiter (negative count: after it, from the right).", "mysql", "SUBSTRING_INDEX(email, '@', -1)"),
  fn("ROUND", ["x", "[decimals]"], "Rounds x to the given decimals (default 0)."),
  fn("DATE_FORMAT", ["date", "format"], "Formats a date: %Y year, %m month, %d day, %H hour, %i minute.", "mysql", "DATE_FORMAT(created_at, '%Y-%m')"),
  fn("DATE", ["expr"], "Date part of a datetime.", "mysql"),
  fn("DATE_TRUNC", ["field", "source"], "Truncates a timestamp to year/month/day/hour….", "postgresql", "DATE_TRUNC('month', created_at)"),
  fn("NOW", [], "Current date and time."),
  fn("DATEDIFF", ["date1", "date2"], "Days between date1 and date2 (date1 − date2).", "mysql"),
  fn("JSON_EXTRACT", ["json_doc", "path"], "Value at the path, e.g. '$.source'.", "mysql", "JSON_EXTRACT(meta, '$.ab.variant')"),
  fn("JSON_UNQUOTE", ["json_val"], "Removes the quotes of a JSON string value.", "mysql"),
  fn("HEX", ["str | n"], "Hexadecimal representation (binary columns: HEX(col)).", "mysql"),
  fn("BIN_TO_UUID", ["binary_uuid", "[swap_flag]"], "binary(16) → UUID text (MySQL 8).", "mysql"),
  fn("ROW_NUMBER", [], "Number of the row in its window partition (OVER (…)).", "both", "ROW_NUMBER() OVER (PARTITION BY customer_id ORDER BY created_at)"),
];

function functionHint(engine: Engine, text: string, cursor: number): FunctionHint | null {
  const entry = (name: string) => FUNCTIONS.find((f) => f.name === name.toUpperCase() && (f.engines === "both" || f.engines === engine));
  const toks = tokens(text, engine);
  const on = toks.find((t) => t.kind === "function" && t.from <= cursor && cursor <= t.to);
  if (on) {
    const e = entry(text.slice(on.from, on.to));
    if (e) return { ...e, argument: null };
  }
  const skipped = toks.filter((t) => ["string", "comment", "quotedIdentifier"].includes(t.kind));
  const stack: { name: string | null; commas: number }[] = [];
  let i = 0;
  while (i < cursor) {
    const skip = skipped.find((t) => t.from <= i && i < t.to);
    if (skip) {
      i = skip.to;
      continue;
    }
    const c = text[i];
    if (c === "(") {
      const f = [...toks].reverse().find((t) => t.kind === "function" && t.to <= i && text.slice(t.to, i).trim() === "");
      stack.push({ name: f ? text.slice(f.from, f.to) : null, commas: 0 });
    } else if (c === ")") stack.pop();
    else if (c === "," && stack.length) (stack[stack.length - 1] as { commas: number }).commas++;
    i++;
  }
  for (const frame of [...stack].reverse()) {
    const e = frame.name ? entry(frame.name) : undefined;
    if (e) return { ...e, argument: e.arguments.length ? Math.min(frame.commas, e.arguments.length - 1) : null };
  }
  return null;
}

// MARK: Value formats (ValueFormatter port)

function prettyJSON(value: string): string | null {
  const trimmed = value.trim();
  if (!(trimmed.startsWith("{") || trimmed.startsWith("["))) return null;
  try {
    JSON.parse(trimmed);
  } catch {
    return null;
  }
  let out = "";
  let indent = 0;
  let inString = false;
  let escaped = false;
  const nl = () => (out += "\n" + "  ".repeat(indent));
  for (let i = 0; i < trimmed.length; i++) {
    const c = trimmed[i] as string;
    if (inString) {
      out += c;
      if (escaped) escaped = false;
      else if (c === "\\") escaped = true;
      else if (c === '"') inString = false;
      continue;
    }
    if (c === '"') {
      inString = true;
      out += c;
    } else if (c === "{" || c === "[") {
      let j = i + 1;
      while (j < trimmed.length && /\s/.test(trimmed[j] as string)) j++;
      if (trimmed[j] === (c === "{" ? "}" : "]")) {
        out += c === "{" ? "{}" : "[]";
        i = j;
      } else {
        out += c;
        indent++;
        nl();
      }
    } else if (c === "}" || c === "]") {
      indent--;
      nl();
      out += c;
    } else if (c === ",") {
      out += c;
      nl();
    } else if (c === ":") out += ": ";
    else if (!/\s/.test(c)) out += c;
  }
  return out;
}

function prettyXML(value: string): string | null {
  const trimmed = value.trim();
  if (!trimmed.startsWith("<") || !trimmed.endsWith(">") || typeof DOMParser === "undefined") return null;
  const doc = new DOMParser().parseFromString(trimmed, "application/xml");
  if (doc.getElementsByTagName("parsererror").length) return null;
  const lines: string[] = [];
  const walk = (node: Element, depth: number) => {
    const attrs = [...node.attributes].map((a) => ` ${a.name}="${a.value}"`).join("");
    const children = [...node.children];
    const text = children.length ? "" : (node.textContent ?? "").trim();
    const pad = "  ".repeat(depth);
    if (!children.length) lines.push(text ? `${pad}<${node.tagName}${attrs}>${text}</${node.tagName}>` : `${pad}<${node.tagName}${attrs}/>`);
    else {
      lines.push(`${pad}<${node.tagName}${attrs}>`);
      for (const child of children) walk(child, depth + 1);
      lines.push(`${pad}</${node.tagName}>`);
    }
  };
  walk(doc.documentElement, 0);
  return lines.join("\n");
}

function hexDump(value: string): string {
  const bytes = new TextEncoder().encode(value).slice(0, 1 << 20);
  const lines: string[] = [];
  for (let offset = 0; offset < bytes.length; offset += 16) {
    const chunk = [...bytes.slice(offset, offset + 16)];
    const h = chunk.map((b) => pad(b.toString(16)));
    while (h.length < 16) h.push("  ");
    const ascii = chunk.map((b) => (b >= 32 && b < 127 ? String.fromCharCode(b) : ".")).join("");
    lines.push(`${offset.toString(16).padStart(8, "0")}  ${h.slice(0, 8).join(" ")}  ${h.slice(8).join(" ")}  |${ascii}|`);
  }
  return lines.join("\n");
}

function formatValue(value: string, format?: ValueFormat): FormattedValue {
  const json = prettyJSON(value);
  const xml = json ? null : prettyXML(value);
  const formats: ValueFormat[] = [...(json ? (["json"] as const) : []), ...(xml ? (["xml"] as const) : []), "text", "hex"];
  const chosen = format && formats.includes(format) ? format : (formats[0] as ValueFormat);
  const text = chosen === "json" ? (json ?? value) : chosen === "xml" ? (xml ?? value) : chosen === "hex" ? hexDump(value) : value;
  return { formats, format: chosen, text };
}

// MARK: Export (DataExport port)

function renderExport(result: TabularResult, columns: number[], options: ExportOptions, engine: Engine): string {
  const names = columns.map((i) => result.columns[i] ?? `column${i + 1}`);
  const kind = (i: number) => result.kinds[i] ?? "text";
  const isNumber = (t: string) => /^-?[0-9]+(\.[0-9]+)?([eE][-+]?[0-9]+)?$/.test(t);
  const nl = options.crlf ? "\r\n" : "\n";
  const lines: string[] = [];
  switch (options.format) {
    case "csv": {
      const d = options.delimiter || ",";
      const field = (t: string) => (options.quoteAll || t.includes(d) || /["\n\r]/.test(t) || t.startsWith(" ") || t.endsWith(" ") ? `"${t.replace(/"/g, '""')}"` : t);
      if (options.header) lines.push(names.map(field).join(d));
      for (const row of result.rows) lines.push(columns.map((i) => (row[i] == null ? options.nullText : field(row[i] as string))).join(d));
      break;
    }
    case "json": {
      const objects = result.rows.map((row) => "  {" + columns.map((i, k) => {
        const key = JSON.stringify(names[k]);
        const v = row[i] ?? null;
        if (v === null) return `${key}: null`;
        if ((kind(i) === "integer" || kind(i) === "decimal") && isNumber(v)) return `${key}: ${v}`;
        if (kind(i) === "json") {
          try {
            JSON.parse(v);
            return `${key}: ${v}`;
          } catch {
            /* text */
          }
        }
        return `${key}: ${JSON.stringify(v)}`;
      }).join(", ") + "}");
      return (objects.length ? "[" + nl + objects.join("," + nl) + nl + "]" : "[]") + nl;
    }
    case "sql": {
      const table = options.tableName.split(".").filter(Boolean).map((p) => ident(p, engine)).join(".") || ident("export", engine);
      const header = `INSERT INTO ${table} (${names.map((n) => ident(n, engine)).join(", ")}) VALUES`;
      const lit = (v: string | null, i: number) => {
        if (v === null) return "NULL";
        if ((kind(i) === "integer" || kind(i) === "decimal") && isNumber(v)) return v;
        if (kind(i) === "binary") {
          const b = binaryLiteral(v);
          if (b) return b;
        }
        const escaped = engine === "mysql" ? v.replace(/\\/g, "\\\\").replace(/'/g, "''") : v.replace(/'/g, "''");
        return `'${escaped}'`;
      };
      const size = Math.max(options.rowsPerInsert, 1);
      for (let s = 0; s < result.rows.length; s += size) {
        const values = result.rows.slice(s, s + size).map((row) => "  (" + columns.map((i) => lit(row[i] ?? null, i)).join(", ") + ")");
        lines.push(header + nl + values.join("," + nl) + ";");
      }
      break;
    }
    case "markdown": {
      const cell = (t: string) => t.replace(/\|/g, "\\|").replace(/\r/g, "").replace(/\n/g, "<br>");
      lines.push("| " + names.map(cell).join(" | ") + " |");
      lines.push("|" + columns.map((i) => (kind(i) === "integer" || kind(i) === "decimal" ? " ---: |" : " --- |")).join(""));
      for (const row of result.rows) lines.push("| " + columns.map((i) => (row[i] == null ? options.nullText : cell(row[i] as string))).join(" | ") + " |");
      break;
    }
  }
  return lines.join(nl) + (lines.length ? nl : "");
}

function exportRows(request: ExportRequest, all: boolean): TabularResult | null {
  const kept = results.get(request.resultId);
  if (!kept) return null;
  let base = all ? kept.all() : kept.result;
  // a locally sorted query result: display order (shown/selected), the sort itself for all rows (like the engine)
  if (!all && request.rowOrder) base = { ...base, rows: request.rowOrder.map((i) => base.rows[i]).filter((r): r is Row => !!r) };
  const sort = request.sort;
  if (all && sort) {
    const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
    const rows = [...base.rows].sort((a, b) => {
      const x = a[sort.column] ?? null;
      const y = b[sort.column] ?? null;
      const c = x === null || y === null ? (x === y ? 0 : x === null ? -1 : 1) : collator.compare(x, y);
      return sort.descending ? -c : c;
    });
    base = { ...base, rows };
  }
  if (request.rows === "selected") return { ...base, rows: request.rowIndexes.map((i) => base.rows[i]).filter((r): r is Row => !!r) };
  return base;
}

// MARK: Structure

const MYSQL_COLLATION = "utf8mb4_0900_ai_ci";
const collatable = (type: string) => /^(var)?char|text|enum|set/i.test(type);

/** information_schema.TABLES-like metadata (sizes derived from the row count) */
function tableInfoOf(def: TableDef, engine: Engine): TableInfo {
  const mysql = engine === "mysql";
  const pages = (bytes: number) => Math.max(16384, Math.ceil(bytes / 16384) * 16384);
  const table = !def.view;
  return {
    name: def.name,
    kind: def.view ? "VIEW" : "BASE TABLE",
    view: def.view === true,
    engine: table ? (mysql ? (def.collation?.startsWith("latin1") ? "MyISAM" : "InnoDB") : "heap") : null,
    rows: table ? Math.round(def.rows * 0.93) : null,
    dataBytes: table ? pages(def.rows * def.columns.length * 22) : null,
    indexBytes: table ? pages(def.rows * def.keys.length * 14) : null,
    freeBytes: table && mysql ? 4194304 : null,
    autoIncrement: table && mysql && def.columns.some((c) => c.extra === "auto_increment") ? def.rows + 1 : null,
    collation: table && mysql ? (def.collation ?? MYSQL_COLLATION) : null,
    rowFormat: table && mysql ? "Dynamic" : null,
    created: mysql ? "2024-03-14 09:12:44" : null,
    updated: table && mysql ? "2026-11-20 16:02:11" : null,
    comment: def.comment ?? "",
  };
}

function collationOf(def: TableDef, column: ColumnDef, engine: Engine): string | null {
  if (!collatable(column.type)) return null;
  if (engine === "postgresql") return column.collation ?? "default";
  return column.collation ?? def.collation ?? MYSQL_COLLATION;
}

function schemaOverviewOf(serverId: string, schema: string, engine: Engine): SchemaOverview {
  const defs = (TABLES[serverId] ?? []).filter((t) => t.schema === schema);
  const tables = defs.map((d) => tableInfoOf(d, engine));
  const otherCollations = defs.flatMap((d) => {
    const base = engine === "mysql" ? (d.view ? null : (d.collation ?? MYSQL_COLLATION)) : "default";
    return d.columns
      .map((c) => ({ table: d.name, column: c.name, collation: collationOf(d, c, engine) }))
      .filter((c): c is { table: string; column: string; collation: string } => c.collation !== null && base !== null && c.collation !== base);
  });
  const uses: SchemaOverview["collations"] = [];
  const add = (collation: string, table: boolean) => {
    const use = uses.find((u) => u.collation === collation) ?? (uses.push({ collation, tables: 0, columns: 0 }), uses[uses.length - 1]);
    if (use && table) use.tables++;
    else if (use) use.columns++;
  };
  tables.forEach((t) => t.collation && add(t.collation, true));
  otherCollations.forEach((c) => add(c.collation, false));
  uses.sort((a, b) => b.tables + b.columns - (a.tables + a.columns) || a.collation.localeCompare(b.collation));
  return {
    schema,
    charset: engine === "mysql" ? "utf8mb4" : "UTF8",
    collation: engine === "mysql" ? MYSQL_COLLATION : "en_US.UTF-8",
    tables,
    otherCollations,
    collations: uses,
    truncated: false,
  };
}

function structureOf(def: TableDef, engine: Engine = "mysql"): TableStructure {
  const keys = def.keys.map((k) => ({ name: k.name, kind: k.kind, displayKind: k.kind === "INDEX" && k.type ? k.type : k.kind, columns: k.columns, type: k.type ?? "BTREE" }));
  const columns = def.columns.map((c) => {
    let key = "";
    if (keys.some((k) => k.kind === "PRIMARY" && k.columns.includes(c.name))) key = "PRI";
    else if (keys.some((k) => k.kind === "UNIQUE" && k.columns[0] === c.name)) key = "UNI";
    else if (keys.some((k) => k.columns[0] === c.name)) key = "MUL";
    const collation = collationOf(def, c, engine);
    const base = engine === "mysql" ? (def.view ? null : (def.collation ?? MYSQL_COLLATION)) : "default";
    return {
      name: c.name,
      type: c.type,
      nullable: c.nullable === true,
      defaultValue: c.defaultValue ?? null,
      extra: c.extra ?? "",
      comment: c.comment ?? "",
      key,
      collation,
      collationDiffers: collation !== null && base !== null && collation !== base,
    };
  });
  const marks: Record<string, ColumnMarks> = {};
  const mark = (name: string) => (marks[name] ??= { primary: false, unique: false, indexed: false, inIndex: false, fulltext: false, spatial: false, foreignKey: null, notes: [] });
  for (const k of keys)
    k.columns.forEach((column, position) => {
      const m = mark(column);
      const part = k.columns.length > 1 ? ` (column ${position + 1} of ${k.columns.length})` : "";
      if (k.kind === "PRIMARY") {
        m.primary = true;
        m.notes.push("Primary key" + part);
      } else if (k.kind === "UNIQUE") {
        if (position === 0) m.unique = true;
        else m.inIndex = true;
        m.notes.push(`Unique index ${k.name}` + part);
      } else if (k.displayKind === "FULLTEXT") {
        m.fulltext = true;
        m.notes.push(`Fulltext index ${k.name}` + part);
      } else {
        if (position === 0) m.indexed = true;
        else m.inIndex = true;
        m.notes.push(`Index ${k.name}` + part);
      }
    });
  for (const f of def.foreignKeys)
    f.columns.forEach((column, i) => {
      const m = mark(column);
      m.foreignKey = `${f.referencedTable} (${f.referencedColumns[i] ?? ""})`;
      m.notes.push(`Foreign key ${f.name} → ${f.referencedTable} (${f.referencedColumns[i] ?? ""})`);
    });
  const table = tableInfoOf(def, engine);
  const defaultCollation = engine === "mysql" ? table.collation : "default";
  return { columns, keys, foreignKeys: def.foreignKeys, columnMarks: marks, table, defaultCollation };
}

// MARK: Index hints (mock: column words in the filter / after WHERE or ON that no index leads – the engine's
// molecp_sql::index_use also knows later index columns, functions and leading wildcards)

function indexHints(serverId: string, text: string, filter: boolean, contextTable: string | null): IndexHint[] {
  const defs: TableDef[] = [];
  if (filter) {
    const def = contextTable ? tableDef(serverId, contextTable) : undefined;
    if (def) defs.push(def);
  } else {
    for (const m of text.matchAll(/\b(?:from|join)\s+([\w.]+)/gi)) {
      const name = (m[1] ?? "").split(".").pop() ?? "";
      const def = (TABLES[serverId] ?? []).find((t) => t.name === name);
      if (def && !defs.includes(def)) defs.push(def);
    }
  }
  if (!defs.length) return [];
  const hints: IndexHint[] = [];
  const conditions = filter ? [{ from: 0, to: text.length }] : [];
  if (!filter)
    for (const m of text.matchAll(/\b(where|on)\b([\s\S]*?)(?=\b(?:group|order|limit|join|having|union)\b|;|$)/gi))
      conditions.push({ from: (m.index ?? 0) + (m[1]?.length ?? 0), to: (m.index ?? 0) + m[0].length });
  for (const range of conditions)
    for (const m of text.slice(range.from, range.to).matchAll(/[A-Za-z_][\w]*/g)) {
      const word = m[0];
      const from = range.from + (m.index ?? 0);
      const def = defs.find((d) => d.columns.some((c) => c.name === word));
      if (!def) {
        // mock: a lowercase word that is no keyword / literal and no column of a filter's table
        const keyword = /^(and|or|not|in|is|null|like|between|true|false|current_date|now|date|interval|day|asc|desc)$/i.test(word);
        const quoted = /['"`]$/.test(text.slice(0, from)) || text[from - 1] === "@" || text[from - 1] === ".";
        if (filter && !keyword && !quoted && word === word.toLowerCase() && defs[0])
          hints.push({ from, to: from + word.length, table: defs[0].name, column: word, kind: "unknownColumn", message: `Unknown column ${word} – ${defs[0].name} has no such column.` });
        continue;
      }
      if (def.keys.some((k) => k.columns[0] === word)) continue;
      const rows = def.rows ? ` (≈ ${def.rows.toLocaleString("en-US")} rows)` : "";
      hints.push({
        from,
        to: from + word.length,
        table: def.name,
        column: word,
        kind: "noIndex",
        message: `No index on ${word} – this condition cannot use an index. Unless another condition narrows the rows with an index, the database reads the whole table${rows}.`,
      });
    }
  return hints;
}

// MARK: Query run (mock: simple SELECT … FROM table [WHERE] [ORDER BY] [LIMIT])

function runQuery(serverId: string, sql: string, from: number, to: number, limit: number): QueryRun {
  const entry = server(serverId);
  const engine = entry?.engine ?? "mysql";
  const empty: QueryRun = { plan: null, sql: "", variables: [], result: null, more: false, error: null, elapsedMs: null, resultId: null, ranges: [] };
  const refuse = (message: string, statement = ""): QueryRun => ({ ...empty, sql: statement, error: { kind: "refused", message: `Query refused: ${message}` } });
  const range = from !== to ? ([Math.min(from, to), Math.max(from, to)] as [number, number]) : statementAt(sql, from, engine);
  if (!range) return refuse("nothing to run – write a SELECT query");
  // the mock outlines the statement / selection only (the engine adds the SET statements it used)
  empty.ranges = [{ from: range[0], to: range[1] }];
  const isSet = (s: string) => /^\s*set\b/i.test(oneLine(s, engine));
  let target = sql.slice(range[0], range[1]);
  // SET @var = value; before the statement (or inside the selection)
  const statements = target.split(";").map((s) => s.trim()).filter(Boolean);
  const sets: string[] = [];
  if (from !== to) {
    const queries = statements.filter((s) => !isSet(s));
    if (queries.length !== 1) return refuse(queries.length ? `the selection holds ${queries.length} queries – select one (SET @… statements may be included)` : "the selection holds no query, only SET statements");
    sets.push(...statements.filter(isSet));
    target = queries[0] as string;
  } else {
    if (isSet(target)) return refuse("the cursor is on a SET statement – put it on the query below (the SET values are applied)");
    sets.push(...sql.slice(0, range[0]).split(";").map((s) => s.trim()).filter(isSet));
  }
  const variables: [string, string][] = [];
  for (const set of sets) {
    if (engine !== "mysql") return refuse("SET statements are not supported for PostgreSQL – write the values into the query");
    for (const part of oneLine(set, engine).replace(/^set\s+/i, "").split(",")) {
      const m = /^\s*(@[A-Za-z0-9_$.]+)\s*:?=\s*(.+)$/.exec(part);
      if (!m) return refuse(`only SET @variable = value is supported (got “${part.trim()}”)`);
      variables.push([(m[1] as string).toLowerCase(), (m[2] as string).trim()]);
    }
  }
  let statement = target;
  for (const t of tokens(target, engine).filter((x) => x.kind === "identifier").reverse()) {
    const word = target.slice(t.from, t.to);
    if (!word.startsWith("@") || word.startsWith("@@")) continue;
    const found = [...variables].reverse().find(([name]) => name === word.toLowerCase());
    if (!found) return refuse(`${word} is not set – add SET ${word} = …; above the query`, statement);
    const v = found[1];
    const lit = /^'.*'$|^-?[0-9]+(\.[0-9]+)?$/.test(v) ? v : `(${v})`;
    statement = statement.slice(0, t.from) + lit + statement.slice(t.to);
  }
  const variableTexts = variables.map(([n, v]) => `${n} = ${v}`);
  const sent = oneLine(statement, engine);
  const first = tokens(sent, engine)[0];
  const firstWord = first ? sent.slice(first.from, first.to).toLowerCase() : "";
  if (firstWord !== "select" && firstWord !== "with") return { ...refuse("only SELECT queries are allowed (SELECT … or WITH … SELECT …)", sent), variables: variableTexts };
  for (const t of tokens(sent, engine)) {
    const word = sent.slice(t.from, t.to).toLowerCase();
    if ((t.kind === "keyword" || t.kind === "identifier") && WRITE_WORDS.has(word))
      return { ...refuse(`only SELECT queries are allowed – “${sent.slice(t.from, t.to)}” is not (quote a column named like that: ${ident(word, engine)})`, sent), variables: variableTexts };
  }
  const base = { ...empty, sql: sent, variables: variableTexts };
  if (!entry) return base;
  const tunnel = tunnelError(entry);
  if (tunnel) return { ...base, error: tunnel };
  const denied = loginError(entry);
  if (denied) return { ...base, error: denied };
  if (entry.id === NEEDS_LOGIN && /^select 1\b/i.test(sent)) return { ...base, result: { columns: ["1"], rows: [["1"]], kinds: ["integer"] }, elapsedMs: 12 };
  const m = /^select\s+(.+?)\s+from\s+([\w.`"]+)(?:\s+(?:as\s+)?(?!where\b|order\b|limit\b|group\b)(\w+))?(?:\s+where\s+(.+?))?(?:\s+group\s+by\s+(.+?))?(?:\s+order\s+by\s+(.+?))?(?:\s+limit\s+(\d+)(?:\s+offset\s+(\d+))?)?$/is.exec(sent);
  if (!m) return { ...base, error: { kind: "server", message: "mock: only SELECT … FROM table [WHERE …] [GROUP BY col] [ORDER BY …] [LIMIT n] is simulated – the real engine runs any SELECT." } };
  const [, list = "*", tableName = "", , where = "", groupBy = "", orderBy = "", lim, off] = m;
  const name = tableName.replace(/[`"]/g, "");
  const defs = TABLES[serverId] ?? [];
  const def = defs.find((t) => `${t.schema}.${t.name}` === name || t.name === name.split(".").pop());
  if (!def) {
    return { ...base, error: { kind: "server", message: engine === "mysql" ? `ERROR 1146 (42S02) at line 1: Table '${name}' doesn't exist` : `ERROR:  relation "${name}" does not exist` } };
  }
  const started = performance.now();
  const columnNames = def.columns.map((c) => c.name);
  let rows = rowsOf(serverId, def).map((r) => r.map((v, i) => (v !== null && kindOfType(def.columns[i]?.type ?? "") === "binary" && engine === "mysql" ? v : v)));
  try {
    rows = rows.filter(compileFilter(where, columnNames, engine));
  } catch (error) {
    return { ...base, error: { kind: "server", message: (error as Error).message } };
  }
  let outColumns: string[];
  let outRows: Row[];
  if (groupBy) {
    const g = groupBy.trim().replace(/[`"]/g, "");
    const gi = columnNames.indexOf(g);
    if (gi < 0) return { ...base, error: { kind: "server", message: `ERROR 1054 (42S22): Unknown column '${g}' in 'group statement'` } };
    const groups = new Map<string, Row[]>();
    for (const r of rows) {
      const key = r[gi] ?? "NULL";
      groups.set(key, [...(groups.get(key) ?? []), r]);
    }
    const ai = columnNames.indexOf("amount");
    outColumns = [g, "orders", ...(ai >= 0 ? ["revenue"] : [])];
    outRows = [...groups.entries()].map(([key, rs]) => [key, String(rs.length), ...(ai >= 0 ? [rs.reduce((s, r) => s + Number(r[ai] ?? 0), 0).toFixed(2)] : [])]);
  } else if (/^count\s*\(\s*\*\s*\)/i.test(list.trim())) {
    outColumns = ["COUNT(*)"];
    outRows = [[String(rows.length)]];
  } else {
    const wanted = list.trim() === "*" ? columnNames : list.split(",").map((c) => c.trim().split(/\s+as\s+/i)[0]?.replace(/[`"]/g, "").split(".").pop() ?? "");
    const indexes = wanted.map((c) => columnNames.indexOf(c));
    const missing = wanted.find((_c, k) => (indexes[k] ?? -1) < 0);
    if (missing !== undefined) return { ...base, error: { kind: "server", message: `ERROR 1054 (42S22) at line 1: Unknown column '${missing}' in 'field list'` } };
    if (orderBy) {
      const order = orderBy.split(",").map((part) => {
        const [col = "", dir = ""] = part.trim().split(/\s+/);
        return { column: col.replace(/[`"]/g, "").split(".").pop() ?? col, descending: dir.toLowerCase() === "desc" };
      });
      rows = sortRows(rows, columnNames, order);
    }
    outColumns = wanted;
    outRows = rows.map((r) => indexes.map((i) => r[i] ?? null));
  }
  const offset = off ? Number(off) : 0;
  const statementLimit = lim ? Number(lim) : Infinity;
  const windowed = outRows.slice(offset, offset + Math.min(statementLimit, limit + 1));
  const more = windowed.length > limit;
  const shown = windowed.slice(0, limit);
  const types: Record<string, string> = {};
  const result: TabularResult = { columns: outColumns, rows: shown, kinds: kindsOf(outColumns, shown, types) };
  const allRows = outRows.slice(offset, offset + Math.min(statementLimit, 1_000_000));
  const resultId = keepResult(result, "query", engine, () => ({ ...result, rows: allRows }));
  return { ...base, result, more, elapsedMs: Math.round(performance.now() - started + 40 + Math.random() * 90), resultId };
}

// MARK: Glossary, catalog servers, logins

let glossaryEntries: GlossaryEntry[] = [
  {
    id: "g-1",
    topic: "team rules",
    term: "Test data",
    aliases: "tests, dummy rows",
    description: "Test customers and test orders created by QA. They are marked, not deleted.",
    scopes: [],
    tables: [],
    columns: [],
    example: "",
    instructions: "Leave out test data unless the user asks for it: is_test = 1, spam_reason_id set, e-mail ending in @example.com.\nPrefer a replica over the primary server.",
    always: true,
  },
  {
    id: "g-2",
    topic: "products",
    term: "Conversion",
    aliases: "Abschluss, Sale, CR",
    description: "A paid order. Count orders with status paid or shipped, without tests.",
    scopes: [],
    tables: [{ name: "shop.orders", source: "" }],
    columns: [
      { id: "c-1", name: "status", description: "paid / shipped count as conversion" },
      { id: "c-2", name: "is_test", description: "1 = test order, always exclude" },
    ],
    example: "SELECT product_code, COUNT(*)\nFROM shop.orders\nWHERE status IN ('paid', 'shipped') AND is_test = 0\nGROUP BY product_code;",
    instructions: "",
    always: false,
  },
  {
    id: "g-3",
    topic: "finance",
    term: "Open invoice",
    aliases: "offene Rechnung, OP",
    description: "Invoice with status open or dunning.",
    scopes: [],
    tables: [
      { name: "finance.invoices", source: "shop-db1" },
      { name: "finance.payments", source: "" },
    ],
    columns: [],
    example: "",
    instructions: "Always use LIMIT 100 when reading invoices.",
    always: false,
  },
  {
    id: "g-4",
    topic: "bi",
    term: "Dashboard",
    aliases: "KPI board, Kennzahlen",
    description: "BI dashboard – the content column holds the XML.",
    scopes: ["bi-dwh1/postgres"],
    tables: [
      { name: "public.dashboards", source: "bi-dwh1" },
      { name: "public.unknown_table", source: "" },
    ],
    columns: [],
    example: "",
    instructions: "Dashboards are drafts unless published = true.",
    always: true,
  },
];
const OWN_GLOSSARY = "~/Library/Application Support/MoleCP/glossary.yaml";
/** Glossary files (ADR 0044): the main one first; a further one dedicated to a database */
const glossaryFiles: { path: string; scopes: string[]; entries: GlossaryEntry[] }[] = [
  { path: OWN_GLOSSARY, scopes: [], entries: [] },
  {
    path: "~/Sync/team/glossary-reports.yaml",
    scopes: ["reports1"],
    entries: [{ id: "g-r1", topic: "reports", term: "Status 3", aliases: "", description: "On the reports server: the report was sent to the customer.", scopes: [], tables: [{ name: "reports.jobs", source: "" }], columns: [], example: "", instructions: "", always: false }],
  },
];
let glossaryIndex = 0;

const HOUR = 3_600_000;
const gap = (word: string, count: number, hours: number, client: string, texts: string[], more: Partial<GlossaryGap> = {}): GlossaryGap => ({
  word, count, at: Date.now() - hours * HOUR, client, texts, namedTables: 0, tables: [], guess: null, ...more,
});
/** Words no glossary term explains (ADR 0084) */
const glossaryGaps: GlossaryGaps = {
  enabled: true,
  days: 30,
  words: [
    gap("churn", 9, 1, "Claude Code", ["churn per month by plan", "why did churn go up in november"], { tables: [{ name: "shop.subscriptions", count: 6 }, { name: "shop.orders", count: 4 }] }),
    gap("Mahnung", 6, 5, "Claude Desktop", ["offene Mahnungen pro Kunde"], { namedTables: 1, tables: [{ name: "finance.invoices", count: 3 }], guess: "Open invoice" }),
    gap("trial", 4, 50, "Claude Code", ["trial signups per week"], { namedTables: 2 }),
    gap("refund", 3, 74, "Codex", ["refund rate december"]),
    gap("winback", 1, 100, "Codex", ["winback campaign"]),
    gap("upsell", 1, 120, "Claude Code", ["upsell per plan"]),
  ],
  ignored: ["foobar"],
};
/** The settings of the other mock (`settings_patch`): switching off removes everything like the app */
export function mockGapSettings(enabled: boolean, days: number): void {
  if (!enabled) Object.assign(glossaryGaps, { words: [], ignored: [] });
  Object.assign(glossaryGaps, { enabled, days });
  emit("glossary-gaps-changed", {});
}

function glossaryState(): GlossaryState {
  const file = glossaryFiles[glossaryIndex] ?? glossaryFiles[0]!;
  const entries = glossaryIndex === 0 ? glossaryEntries : file.entries;
  return {
    displayPath: file.path,
    isOwnCopy: file.path === OWN_GLOSSARY,
    scopes: [...file.scopes],
    entries: clone(entries),
    loadError: null,
    files: glossaryFiles.map((f, i) => ({ displayPath: f.path, name: f.path.split("/").pop() ?? f.path, scopes: [...f.scopes], count: (i === 0 ? glossaryEntries : f.entries).length })),
    fileIndex: glossaryIndex,
  };
}
function setGlossaryPath(path: string) {
  glossaryFiles[glossaryIndex]!.path = path;
}

const running = new Set<string>();
const failures: Record<string, string> = { "reports-sftp1": "Permission denied (publickey) – the tunnel login failed" };

const logins: DatabaseLogin[] = [
  { id: "l-1", name: "Reporting readonly", user: "report_ro", database: "bi", engine: "postgresql", hasPassword: true, usedBy: ["bi-dwh1"], title: "Reporting readonly (report_ro)" },
];
const assignments: Record<string, string> = { "bi-dwh1": "l-1" };

function loginsState(): DatabaseLogins {
  for (const login of logins) login.usedBy = Object.entries(assignments).filter(([, l]) => l === login.id).map(([s]) => s);
  return { logins: clone(logins), assignments: { ...assignments } };
}

// MARK: Dispatcher

type Args = Record<string, unknown>;
const str = (args: Args, key: string) => (typeof args[key] === "string" ? (args[key] as string) : "");
const optStr = (args: Args, key: string) => (typeof args[key] === "string" ? (args[key] as string) : null);
const num = (args: Args, key: string, fallback = 0) => (typeof args[key] === "number" ? (args[key] as number) : fallback);

import { mockLogServers } from "./mock-logs";

export async function mockInvoke(command: string, args: Args): Promise<unknown> {
  await latency();
  switch (command) {
    // Data
    case "data_servers":
      return servers.map<DataServer>((s) => ({
        id: s.id,
        server: serverOf(s),
        title: titleOf(s),
        kind: s.kind ?? s.engine ?? "sql",
        engine: s.engine,
        tunnel: s.tunnel,
        ...(s.kind === "mcp" ? { mcp: mcpInfo(s.id) } : {}),
      })).concat(mockLogServers());
    case "data_mcp_tools":
    case "data_mcp_refresh_tools":
      return mcpTools(str(args, "serverId"));
    case "data_mcp_recent":
      return clone(mockRecent[`${str(args, "serverId")}|${str(args, "tool")}`] ?? []);
    case "data_mcp_recent_clear":
      delete mockRecent[`${str(args, "serverId")}|${str(args, "tool")}`];
      return null;
    case "data_mcp_set_role": {
      const id = str(args, "serverId");
      const mock = mcpOf(id);
      const role = str(args, "role") as "tables" | "query";
      const t = mock.tools.find((x) => x.name === str(args, "tool"));
      if (args.on === true && role === "tables" && t?.name !== "list_tables") throw new Error(`No tables could be read from the answer of “${t?.name}” (schema-qualified names are needed):\n[{"queue":"accounts","open":12},{"queue":"billing","open":4}]`);
      for (const x of mock.tools) if (x.role === role) x.role = null;
      if (t && args.on === true) t.role = role;
      const entry = server(id);
      if (entry && role === "tables") entry.catalog = args.on === true;
      emit("data-servers-changed", {});
      return mcpTools(id);
    }
    case "data_mcp_tool_run": {
      await sleep(200);
      const values = (args.values as Record<string, string> | undefined) ?? {};
      const run = str(args, "serverId") === HELPDESK_SOURCE ? helpdeskRun(str(args, "tool"), values) : mcpRun(str(args, "tool"), values);
      if (!run.error && Object.keys(values).length) {
        const key = `${str(args, "serverId")}|${str(args, "tool")}`;
        const same = JSON.stringify(values);
        mockRecent[key] = [{ values, rows: run.result?.rows.length ?? null, at: Math.floor(Date.now() / 1000) }, ...(mockRecent[key] ?? []).filter((r) => JSON.stringify(r.values) !== same)].slice(0, 10);
      }
      return run;
    }
    case "data_connect_tunnel":
      connect(str(args, "serverId"));
      return null;
    case "data_disconnect": {
      const entry = server(str(args, "serverId"));
      if (entry) setTunnel(entry, { state: "disconnected", blocker: null });
      return null;
    }
    case "data_catalog": {
      const id = str(args, "serverId");
      const entry = server(id);
      const catalog = schemaOf(id);
      const state: CatalogState = { catalog, error: (entry && loginError(entry)) ?? (entry && !entry.catalog && !entry.engine ? { kind: "server", message: "No MySQL/PostgreSQL forward – the table list cannot be read" } : null), collecting: running.has(id) };
      return state;
    }
    case "data_sqlite_cache": {
      const entry = server(str(args, "serverId"));
      if (entry?.engine !== "sqlite") return null;
      return { hours: 24, plain: false, storedAt: Math.floor(Date.now() / 1000) - 1800, downloadDone: null, downloadTotal: null };
    }
    case "data_sqlite_refresh":
    case "data_sqlite_set_plain":
      return null;
    case "data_catalog_reload": {
      const id = str(args, "serverId");
      running.add(id);
      emit("catalog-overview-changed", {});
      setTimeout(() => {
        running.delete(id);
        const entry = server(id);
        if (entry) entry.updated = new Date().toISOString();
        emit("data-catalog-changed", { serverId: id });
        emit("catalog-overview-changed", {});
      }, 900);
      return null;
    }
    case "data_table_page": {
      const serverId = str(args, "serverId");
      const table = str(args, "table");
      const filter = str(args, "filter");
      const order = (args.order as SortKey[] | undefined) ?? [];
      const limit = Math.min(Math.max(num(args, "limit", 100), 1), 100_000);
      const offset = num(args, "offset");
      const entry = server(serverId);
      const def = tableDef(serverId, table);
      const ref = tableRef(serverId, table);
      if (!entry || !def || !ref) return { sql: "", result: null, error: { kind: "input", message: "Unknown table" }, elapsedMs: null, hasNextPage: false, resultId: null } satisfies TablePage;
      const sql = selectSql(ref, def, filter, order, limit, offset);
      const page: TablePage = { sql, result: null, error: null, elapsedMs: null, hasNextPage: false, resultId: null };
      const tunnel = tunnelError(entry);
      if (tunnel) return { ...page, error: tunnel };
      const columns = def.columns.map((c) => c.name);
      let predicate: Predicate;
      try {
        predicate = compileFilter(filter, columns, ref.engine);
      } catch (error) {
        const e = error as FilterError;
        return { ...page, error: { kind: e.refused ? "refused" : "server", message: e.message } };
      }
      const started = performance.now();
      const matching = sortRows(rowsOf(serverId, def).filter(predicate), columns, order);
      const rows = matching.slice(offset, offset + limit + 1);
      const types = Object.fromEntries(def.columns.map((c) => [c.name, c.type]));
      const shown = rows.slice(0, limit);
      const result: TabularResult = { columns, rows: shown, kinds: kindsOf(columns, shown, types) };
      if (filter.trim()) {
        const key = `${serverId}|${table}`;
        store.filters[key] = [filter.trim(), ...(store.filters[key] ?? []).filter((f) => f !== filter.trim())].slice(0, 10);
        changed("filters", serverId);
      }
      const resultId = keepResult(result, def.name, ref.engine, () => ({ ...result, rows: matching.slice(0, 1_000_000) }));
      return { ...page, result, hasNextPage: rows.length > limit, elapsedMs: Math.round(performance.now() - started + 30 + Math.random() * 120), resultId };
    }
    case "data_table_count": {
      const serverId = str(args, "serverId");
      const def = tableDef(serverId, str(args, "table"));
      const entry = server(serverId);
      await sleep(400);
      if (!def || !entry) return { total: null, text: "count failed" } satisfies CountResult;
      try {
        const total = rowsOf(serverId, def).filter(compileFilter(str(args, "filter"), def.columns.map((c) => c.name), entry.engine ?? "mysql")).length;
        return { total, text: total.toLocaleString("en-US") } satisfies CountResult;
      } catch {
        return { total: null, text: "count failed" } satisfies CountResult;
      }
    }
    case "data_structure": {
      const serverId = str(args, "serverId");
      const entry = server(serverId);
      const def = tableDef(serverId, str(args, "table"));
      if (!entry || !def) return { structure: null, error: { kind: "input", message: "Unknown table" } } satisfies StructureResult;
      const tunnel = tunnelError(entry);
      if (tunnel) return { structure: null, error: tunnel } satisfies StructureResult;
      return { structure: structureOf(def, entry.engine ?? "mysql"), error: null } satisfies StructureResult;
    }
    case "data_schema_overview": {
      const serverId = str(args, "serverId");
      const schema = str(args, "schema");
      const entry = server(serverId);
      if (entry?.kind === "mcp") return { overview: null, error: { kind: "input", message: "The schema overview needs a database connection – MCP servers only show their table list." } } satisfies SchemaOverviewResult;
      if (!entry || !(TABLES[serverId] ?? []).some((t) => t.schema === schema))
        return { overview: null, error: { kind: "input", message: `Unknown schema ${schema} – reload the table list.` } } satisfies SchemaOverviewResult;
      await sleep(250);
      const tunnel = tunnelError(entry);
      if (tunnel) return { overview: null, error: tunnel } satisfies SchemaOverviewResult;
      return { overview: schemaOverviewOf(serverId, schema, entry.engine ?? "mysql"), error: null } satisfies SchemaOverviewResult;
    }
    case "data_add_filter": {
      const serverId = str(args, "serverId");
      const def = tableDef(serverId, str(args, "table"));
      const engine = server(serverId)?.engine ?? "mysql";
      const column = str(args, "column");
      const values = (args.values as (string | null)[] | undefined) ?? [];
      const binary = def?.columns.some((c) => c.name === column && kindOfType(c.type) === "binary") ?? false;
      const nonNull = values.filter((v): v is string => v !== null);
      const literals = nonNull.map((v) => (binary ? binaryLiteral(v) : quickValue(v)));
      if (literals.some((l) => l === null)) return { error: "This value cannot be used in a filter (backslash or control characters)" } satisfies AddFilterResult;
      const unique = [...new Set(literals as string[])];
      const name = ident(column, engine);
      const parts: string[] = [];
      if (unique.length === 1) parts.push(`${name} = ${unique[0]}`);
      if (unique.length > 1) parts.push(`${name} IN (${unique.join(", ")})`);
      if (values.some((v) => v === null)) parts.push(`${name} IS NULL`);
      const condition = parts.length > 1 ? `(${parts.join(" OR ")})` : parts.join("");
      const current = str(args, "filter").trim();
      return { filter: current ? `${current} AND ${condition}` : condition } satisfies AddFilterResult;
    }
    case "data_open_in_query": {
      const serverId = str(args, "serverId");
      const table = str(args, "table");
      const def = tableDef(serverId, table);
      const ref = tableRef(serverId, table);
      if (!def || !ref) throw { kind: "input", message: "Unknown table" };
      const hidden = new Set(store.hidden[`${serverId}|${table}`] ?? []);
      const visible = def.columns.map((c) => c.name).filter((c) => !hidden.has(c));
      let filter = str(args, "filter");
      let offset = num(args, "offset");
      const rowIndexes = (args.rowIndexes as number[] | undefined) ?? [];
      const kept = optStr(args, "resultId") ? results.get(str(args, "resultId")) : undefined;
      const pk = def.keys.find((k) => k.kind === "PRIMARY");
      if (kept && rowIndexes.length && pk && pk.columns.length === 1) {
        const index = kept.result.columns.indexOf(pk.columns[0] as string);
        const values = rowIndexes.map((i) => kept.result.rows[i]?.[index]).filter((v): v is string => typeof v === "string").map(quickValue).filter((v): v is string => v !== null);
        if (values.length) {
          const condition = `${ident(pk.columns[0] as string, ref.engine)} IN (${values.join(", ")})`;
          filter = filter.trim() ? `(${filter.trim()}) AND ${condition}` : condition;
          offset = 0;
        }
      }
      const order = (args.order as SortKey[] | undefined) ?? [];
      const sql = selectSql(ref, def, filter, order, num(args, "limit", 100), offset, hidden.size ? visible : undefined, true);
      const query: SavedQuery = { id: newId(), name: def.name, sql, database: ref.database, temporary: false };
      queriesOf(serverId).push(query);
      if (str(args, "windowId") === "main") store.selected[serverId] = query.id;
      changed("queries", serverId);
      return query;
    }
    case "data_queries": {
      const serverId = str(args, "serverId");
      const list = queriesOf(serverId);
      const windowId = str(args, "windowId");
      // extra windows: the tab they were opened on (engine: DataWindowState.query), only for their server
      const selected = windowId === "main" ? store.selected[serverId] : store.selected[`${windowId}|${serverId}`];
      return { queries: clone(list), selectedId: list.find((q) => q.id === selected)?.id ?? list[0]?.id ?? null } satisfies QueryTabs;
    }
    case "data_query_create": {
      const serverId = str(args, "serverId");
      const list = queriesOf(serverId);
      const query: SavedQuery = { id: newId(), name: newName(list), sql: str(args, "sql"), database: optStr(args, "database"), temporary: args.temporary === true };
      const after = list.findIndex((q) => q.id === str(args, "after"));
      list.splice(after >= 0 ? after + 1 : list.length, 0, query);
      if (str(args, "windowId") === "main") store.selected[serverId] = query.id;
      changed("queries", serverId);
      return query;
    }
    case "data_query_update": {
      const serverId = str(args, "serverId");
      const query = queriesOf(serverId).find((q) => q.id === str(args, "id"));
      if (!query) return null;
      if ("sql" in args) query.sql = str(args, "sql");
      if ("name" in args) query.name = str(args, "name").trim().slice(0, 60) || query.name;
      if ("database" in args) query.database = optStr(args, "database");
      if (typeof args.temporary === "boolean") query.temporary = args.temporary;
      changed("queries", serverId);
      return null;
    }
    case "data_query_open": {
      const serverId = str(args, "serverId");
      if (!server(serverId)) throw { kind: "input", message: `Unknown server: ${serverId}` };
      const list = queriesOf(serverId);
      const name = (optStr(args, "name") ?? "").trim().slice(0, 60);
      const query: SavedQuery = { id: newId(), name: name || newName(list), sql: str(args, "sql"), database: optStr(args, "database"), temporary: true };
      list.push(query);
      // main window on another database (and shown) → extra Data window, the main window keeps its scope
      const mainServer = store.windows["main"]?.serverId;
      if (mainServer && mainServer !== serverId && !location.hash.startsWith("#/data/")) {
        const windowId = `w${Date.now().toString(36)}`;
        store.windows[windowId] = { serverId, table: null, pane: "query" };
        store.selected[`${windowId}|${serverId}`] = query.id;
        changed("queries", serverId);
        persist();
        // mock only: the new window is another page – temporary tabs are not stored, it shows the first tab
        window.open(`${location.pathname}#/data/${windowId}`, "_blank", "width=1100,height=680");
        return query;
      }
      store.selected[serverId] = query.id;
      store.windows["main"] = { serverId, table: null, pane: "data" };
      changed("queries", serverId);
      emit("data-open-query", { serverId, query: clone(query) }, true);
      if (!location.hash.startsWith("#/data/")) location.hash = "#/?tab=data";
      return query;
    }
    case "data_table_open": {
      // MCP activity → "Open in Data" (Redis key group): the main window's Data tab
      const serverId = str(args, "serverId");
      if (!server(serverId)) throw { kind: "input", message: `Unknown server: ${serverId}` };
      store.windows["main"] = { serverId, table: null, pane: "data" };
      emit("data-open-table", { serverId, table: str(args, "table"), filter: str(args, "filter") }, true);
      if (!location.hash.startsWith("#/data/")) location.hash = "#/?tab=data";
      return null;
    }
    case "data_query_duplicate": {
      const serverId = str(args, "serverId");
      const list = queriesOf(serverId);
      const index = list.findIndex((q) => q.id === str(args, "id"));
      const source = list[index];
      if (!source) throw { kind: "input", message: "Unknown query tab" };
      const copy: SavedQuery = { id: newId(), name: source.name + " copy", sql: source.sql, database: source.database, temporary: source.temporary };
      list.splice(index + 1, 0, copy);
      if (str(args, "windowId") === "main") store.selected[serverId] = copy.id;
      changed("queries", serverId);
      return copy;
    }
    case "data_query_close": {
      const serverId = str(args, "serverId");
      const id = str(args, "id");
      store.queries[serverId] = queriesOf(serverId).filter((q) => q.id !== id);
      delete store.hidden[`${serverId}|query:${id}`];
      const list = queriesOf(serverId);
      changed("queries", serverId);
      return clone(list);
    }
    case "data_query_select":
      if (str(args, "windowId") === "main") {
        store.selected[str(args, "serverId")] = str(args, "id");
        persist();
      }
      return null;
    case "data_query_run": {
      await sleep(150 + Math.random() * 250);
      const id = str(args, "serverId");
      const run = runQuery(id, str(args, "sql"), num(args, "selectionFrom"), num(args, "selectionTo"), Math.min(Math.max(num(args, "limit", 100), 1), 100_000));
      if (!run.error || run.error.kind === "server") {
        const sql = run.ranges.map((r) => str(args, "sql").slice(r.from, r.to)).join(";\n").trim();
        const database = optStr(args, "database");
        const rest = (store.history[id] ?? []).filter((e) => e.sql !== sql || (e.database ?? null) !== database);
        store.history[id] = [{ id: newId(), at: Date.now(), sql, database, rows: run.result?.rows.length ?? null, more: run.more, ms: run.elapsedMs ?? 9 }, ...rest].slice(0, 200);
        changed("history", id);
      }
      return run;
    }
    case "data_query_explain": {
      await sleep(150);
      const run = runQuery(str(args, "serverId"), str(args, "sql"), num(args, "selectionFrom"), num(args, "selectionTo"), 1);
      if (!run.result) return run;
      const table = /\bfrom\s+([\w.`"]+)/i.exec(run.sql)?.[1] ?? "orders";
      const engine = server(str(args, "serverId"))?.engine;
      if (engine === "postgresql") {
        const lines = ["Limit  (cost=0.00..12.40 rows=100 width=48)", `  ->  Seq Scan on ${table}  (cost=0.00..18450.00 rows=850000 width=48)`, "        Filter: (status = 'paid'::text)"];
        return { ...run, sql: `EXPLAIN ${run.sql}`, more: false, result: { columns: ["QUERY PLAN"], rows: lines.map((l) => [l]), kinds: ["text"] }, plan: { lines, facts: [{ text: `Full table scan: ${table} – about 850,000 rows expected after the filter`, line: 1 }] } };
      }
      const columns = ["id", "select_type", "table", "type", "possible_keys", "key", "key_len", "ref", "rows", "Extra"];
      return {
        ...run,
        sql: `EXPLAIN FORMAT=TRADITIONAL ${run.sql}`,
        more: false,
        result: { columns, rows: [["1", "SIMPLE", table, "ALL", null, null, null, null, "1234567", "Using where; Using filesort"]], kinds: columns.map((c) => (c === "id" || c === "rows" ? "integer" : "text")) },
        plan: { lines: [], facts: [{ text: `Full table scan: ${table} – about 1,234,567 rows to read`, line: 0 }] },
      };
    }
    case "data_query_history":
      return { enabled: true, days: 30, entries: clone(store.history[str(args, "serverId")] ?? []) };
    case "data_query_history_remove": {
      const id = str(args, "serverId");
      store.history[id] = (store.history[id] ?? []).filter((e) => e.id !== str(args, "id"));
      changed("history", id);
      return null;
    }
    case "data_query_history_clear": {
      const id = optStr(args, "serverId");
      if (id) delete store.history[id];
      else store.history = {};
      changed("history", id ?? "");
      return null;
    }
    case "data_completions":
      return completions(str(args, "serverId"), str(args, "text"), num(args, "cursor"), args.manual === true, optStr(args, "database"), optStr(args, "contextTable"));
    case "data_index_hints":
      return indexHints(str(args, "serverId"), str(args, "text"), args.filter === true, optStr(args, "contextTable"));
    case "data_format_sql":
      // mock only: clause keywords on their own lines, content indented (the engine's molecp_sql::pretty does the
      // real layout: lists one item per line, joins, subqueries)
      return str(args, "sql")
        .replace(/\s+/g, " ")
        .trim()
        .replace(/^select\s+/i, "SELECT\n    ")
        .replace(/\s+(from|where|group by|order by|having|limit)\s+/gi, (_m, w: string) => `\n${w.toUpperCase()}\n    `)
        .replace(/\s+(and|or)\s+/gi, (_m, w: string) => `\n    ${w.toUpperCase()} `);
    case "data_function_hint":
      return functionHint((str(args, "engine") || "mysql") as Engine, str(args, "text"), num(args, "cursor"));
    case "data_format_value":
      return formatValue(str(args, "value"), (optStr(args, "format") ?? undefined) as ValueFormat | undefined);
    case "data_settings":
      return { rowLimit: store.rowLimit, defaultLimit: 100, maxLimit: 100_000, exportMaxRows: 1_000_000 } satisfies DataSettings;
    case "data_set_row_limit":
      store.rowLimit = Math.min(Math.max(Math.round(num(args, "limit", 100)), 1), 100_000);
      persist();
      return store.rowLimit;
    case "data_hidden_columns":
      return [...(store.hidden[str(args, "key")] ?? [])];
    case "data_set_hidden_columns": {
      const key = str(args, "key");
      const names = (args.names as string[] | undefined) ?? [];
      if (names.length) store.hidden[key] = [...names].sort();
      else delete store.hidden[key];
      changed("hidden", key.split("|")[0] ?? "");
      return null;
    }
    case "data_filter_history":
      return [...(store.filters[str(args, "key")] ?? [])];
    case "data_clear_filter_history": {
      const key = str(args, "key");
      delete store.filters[key];
      changed("filters", key.split("|")[0] ?? "");
      return null;
    }
    case "data_export_options":
      return { ...store.exportOptions };
    case "data_set_export_options":
      store.exportOptions = { ...(args.options as ExportOptions) };
      persist();
      return null;
    case "data_export_preview": {
      const request = args.request as ExportRequest;
      const rows = exportRows({ ...request, rows: request.rows === "all" ? "shown" : request.rows }, false);
      if (!rows) return "";
      const kept = results.get(request.resultId);
      return renderExport({ ...rows, rows: rows.rows.slice(0, 12) }, request.columns, request.options, kept?.engine ?? "mysql").slice(0, 4000);
    }
    case "data_export": {
      const request = args.request as ExportRequest;
      const kept = results.get(request.resultId);
      if (request.rows === "all") await sleep(600);
      const rows = exportRows(request, request.rows === "all");
      if (!rows || !kept) return { done: false, cancelled: false, error: "The result is gone – run it again" } satisfies ExportOutcome;
      const text = renderExport(rows, request.columns, request.options, kept.engine);
      if (args.target === "clipboard") {
        try {
          await navigator.clipboard.writeText(text);
        } catch {
          /* the mock may lack clipboard access */
        }
        return { done: true, rows: rows.rows.length, capped: false, path: null } satisfies ExportOutcome;
      }
      const extension = request.options.format === "csv" && request.options.delimiter === "\t" ? "tsv" : { csv: "csv", json: "json", sql: "sql", markdown: "md" }[request.options.format];
      const blob = new Blob([(request.options.bom && request.options.format === "csv" ? "\ufeff" : "") + text], { type: "text/plain" });
      const link = document.createElement("a");
      link.href = URL.createObjectURL(blob);
      link.download = `${request.name.replace(/\//g, "_")}.${extension}`;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 1000);
      return { done: true, rows: rows.rows.length, capped: false, path: `~/Downloads/${link.download}` } satisfies ExportOutcome;
    }
    case "data_open_window": {
      const windowId = `w${Date.now().toString(36)}`;
      store.windows[windowId] = { serverId: optStr(args, "serverId"), table: optStr(args, "table"), pane: ((optStr(args, "pane") ?? "data") as DataWindowState["pane"]), start: (args.start as DataWindowState["start"]) ?? null };
      persist();
      window.open(`${location.pathname}#/data/${windowId}`, "_blank", "width=1100,height=680");
      return { windowId };
    }
    case "data_main_pending":
      return { openQuery: null, openTable: null } satisfies MainPending;
    case "data_window_state":
      return store.windows[str(args, "windowId")] ?? ({ serverId: null, table: null, pane: "data" } satisfies DataWindowState);
    case "data_set_window_state": {
      const state = args.state as DataWindowState;
      const windowId = str(args, "windowId");
      store.windows[windowId] = windowId === "main" ? { serverId: state.serverId, table: null, pane: "data" } : state;
      persist();
      if (windowId !== "main") document.title = `Data – ${state.serverId ?? "no server"}` + (state.pane === "query" ? " · Query" : state.table ? ` · ${state.table}` : "");
      return null;
    }

    // MCP
    case "mcp_catalog_servers":
      return servers
        .filter((s) => s.kind === "mcp" || s.engine !== null || s.catalog)
        .map<CatalogServer>((s) => {
          const schema = schemaOf(s.id);
          return {
            id: s.id,
            kind: s.kind === "mcp" ? "mcp" : "database",
            direct: false,
            server: serverOf(s),
            module: moduleOf(s),
            title: titleOf(s),
            engine: s.engine ?? "mysql",
            tunnel: s.tunnel,
            aiNamed: s.aiNamed,
            overview: schema ? { updated: schema.updated, access: schema.access, tables: schema.tables.length, databases: new Set(schema.tables.map((t) => t.schema)).size } : null,
            running: running.has(s.id),
            failure: failures[s.id] ?? null,
            sshUser: "demo",
          };
        });
    case "mcp_catalog":
      return schemaOf(str(args, "serverId"));
    case "mcp_catalog_update":
      return mockInvoke("data_catalog_reload", args);
    case "mcp_catalog_delete": {
      const entry = server(str(args, "serverId"));
      if (entry) entry.catalog = false;
      emit("catalog-overview-changed", {});
      emit("data-catalog-changed", { serverId: str(args, "serverId") });
      return null;
    }
    case "mcp_catalog_reveal":
      console.info("mock: reveal catalog file of", args.serverId);
      return null;
    case "mcp_catalog_index": {
      const index = new Map<string, IndexedTable>();
      for (const s of servers) {
        const schema = schemaOf(s.id);
        if (!schema?.access) continue;
        for (const t of schema.tables) {
          const name = s.engine === "postgresql" ? `${sqlSchema(t, "postgresql")}.${t.name}` : t.qualifiedName;
          const key = name.toLowerCase();
          const existing = index.get(key);
          if (existing) existing.servers.push(s.id);
          else index.set(key, { name, servers: [s.id], columns: t.columns.map((c) => c.name) });
        }
      }
      return [...index.values()];
    }
    case "glossary_load":
      if (typeof args.index === "number" && glossaryFiles[args.index]) glossaryIndex = args.index;
      return glossaryState();
    case "glossary_save": {
      const entries = args.entries as GlossaryEntry[];
      const problems = entries.filter((e) => !e.term.trim()).map((e) => ({ term: e.term || "(unnamed)", problems: ["Term is required"] }));
      if (problems.length) throw { kind: "invalid", message: "The glossary has problems", problems };
      if (glossaryIndex === 0) glossaryEntries = clone(entries);
      else glossaryFiles[glossaryIndex]!.entries = clone(entries);
      glossaryFiles[glossaryIndex]!.scopes = [...((args.scopes as string[]) ?? [])];
      return glossaryState();
    }
    case "glossary_use_file":
      setGlossaryPath("~/Sync/team/glossary.yaml");
      return glossaryState();
    case "glossary_save_as":
      if (glossaryIndex === 0) glossaryEntries = clone(args.entries as GlossaryEntry[]);
      else glossaryFiles[glossaryIndex]!.entries = clone(args.entries as GlossaryEntry[]);
      setGlossaryPath("~/Documents/glossary.yaml");
      return glossaryState();
    case "glossary_use_own_copy":
      glossaryIndex = 0;
      setGlossaryPath(OWN_GLOSSARY);
      return glossaryState();
    case "glossary_add_file":
      glossaryFiles.push({ path: args.create ? `~/Documents/glossary-database-${glossaryFiles.length}.yaml` : "~/Sync/team/glossary-shop.yaml", scopes: [], entries: [] });
      glossaryIndex = glossaryFiles.length - 1;
      return glossaryState();
    case "glossary_remove_file":
      if (glossaryIndex > 0) glossaryFiles.splice(glossaryIndex, 1);
      glossaryIndex = 0;
      return glossaryState();
    case "glossary_gaps": {
      const names = glossaryEntries.map((e) => `${e.term}\n${e.aliases}`.toLowerCase());
      const hidden = (w: string) => glossaryGaps.ignored.includes(w) || names.some((n) => n.includes(w));
      return clone({ ...glossaryGaps, words: glossaryGaps.words.filter((w) => !hidden(w.word.toLowerCase())) });
    }
    case "glossary_gap_ignore": {
      const word = str(args, "word").toLowerCase();
      glossaryGaps.ignored = glossaryGaps.ignored.filter((w) => w !== word);
      if (args.ignored === true) glossaryGaps.ignored.push(word);
      emit("glossary-gaps-changed", {});
      return null;
    }
    case "glossary_gaps_clear":
      glossaryGaps.words = [];
      emit("glossary-gaps-changed", {});
      return null;
    case "glossary_export":
      return true;
    case "glossary_import":
      return [{ id: `g-${Date.now()}`, topic: "products", term: "Lead", aliases: "Anfrage", description: "A request before the order.", scopes: [], tables: [{ name: "shop.orders", source: "" }], columns: [], example: "", instructions: "", always: false }] satisfies GlossaryEntry[];
    case "db_logins":
      return loginsState();
    case "db_login_assign": {
      const serverId = str(args, "serverId");
      const loginId = optStr(args, "loginId");
      if (loginId) assignments[serverId] = loginId;
      else delete assignments[serverId];
      emit("db-logins-changed", {});
      return null;
    }
    case "db_login_save": {
      const input = args.login as { id: string | null; name: string; user: string; database: string };
      const password = optStr(args, "password");
      let login = logins.find((l) => l.id === input.id);
      if (!login) {
        login = { id: `l-${Date.now()}`, name: "", user: "", database: "", engine: null, hasPassword: false, usedBy: [], title: "" };
        logins.push(login);
      }
      login.name = input.name.trim();
      login.user = input.user.trim();
      login.database = input.database.trim();
      if (password !== null) login.hasPassword = password.length > 0;
      login.title = login.name ? `${login.name} (${login.user})` : login.user;
      const assignTo = optStr(args, "assignTo");
      if (assignTo) assignments[assignTo] = login.id;
      emit("db-logins-changed", {});
      return clone(login);
    }
    case "db_login_delete": {
      const index = logins.findIndex((l) => l.id === str(args, "id"));
      if (index >= 0) logins.splice(index, 1);
      for (const [s, l] of Object.entries(assignments)) if (l === str(args, "id")) delete assignments[s];
      emit("db-logins-changed", {});
      return null;
    }
    default:
      throw { kind: "unknownCommand", message: `mock: unknown command ${command}` };
  }
}
