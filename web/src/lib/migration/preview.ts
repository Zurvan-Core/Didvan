import initSqlJs from "sql.js";
import { maxFile, unpack } from "./archive.ts";
import { catalog, maxRows, readDump, type Row, type Tables } from "./dump.ts";

function record(value: unknown): value is Row {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function readJson(text: string) {
  const root: unknown = JSON.parse(text);
  if (!record(root)) throw new Error("unsupported");
  const source = root.tables ?? root;
  if (!record(source)) throw new Error("unsupported");
  const tables: Tables = Object.create(null);
  let count = 0;
  for (const name of Object.keys(source)) {
    const rows = source[name];
    if (!Array.isArray(rows)) {
      if (catalog.includes(name)) throw new Error("invalid");
      continue;
    }
    if ((count += rows.length) > maxRows) throw new Error("limit");
    if (catalog.includes(name)) tables[name] = rows.map((row) => (record(row) ? row : {}));
    else for (const _ of rows) (tables.unrecognized ??= []).push({});
  }
  const engine = ["SQLite", "MySQL", "MariaDB", "PostgreSQL"].find(
    (e) => e.toLowerCase() === String(root.engine).toLowerCase(),
  );
  return { tables, engine: engine ?? "unknown", declared: root.source_panel, version: root.schema_version };
}

async function readDatabase(data: Uint8Array, wasmUrl?: string) {
  if (data[18] === 2 || data[19] === 2) throw new Error("wal");
  let userColumns: string[] = [];
  const SQL = await initSqlJs(wasmUrl ? { locateFile: () => wasmUrl } : undefined);
  const db = new SQL.Database(data.slice());
  const tables: Tables = Object.create(null);
  try {
    db.run("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY");
    if (db.exec("PRAGMA quick_check(1)")[0]?.values[0]?.[0] !== "ok") throw new Error("invalid");
    const physical =
      db.exec(
        "SELECT name FROM pragma_table_list WHERE schema='main' AND type='table' AND name NOT GLOB 'sqlite_*'",
      )[0]?.values ?? [];
    if (physical.length > 512) throw new Error("limit");
    let count = 0;
    for (const [name] of physical) {
      if (typeof name !== "string" || !/^\w+$/.test(name)) throw new Error("unsupported");
      if (!catalog.includes(name)) {
        const size = Number(db.exec('SELECT COUNT(*) FROM main."' + name + '"')[0].values[0][0]);
        if ((count += size) > maxRows) throw new Error("limit");
        for (let i = 0; i < size; i++) (tables.unrecognized ??= []).push({});
        continue;
      }
      const rows: Row[] = [];
      const query = db.prepare('SELECT * FROM "' + name + '"');
      try {
        const columns = query.getColumnNames();
        if (name === "users") userColumns = columns;
        while (query.step()) {
          if (++count > maxRows) throw new Error("limit");
          const values = query.get();
          if (values.some((v) => v instanceof Uint8Array)) throw new Error("unsupported");
          rows.push(Object.fromEntries(columns.map((c, i) => [c, values[i]])));
        }
      } finally {
        query.free();
      }
      tables[name] = rows;
    }
    return { tables, engine: "SQLite", userColumns };
  } finally {
    db.close();
  }
}

function canonical(value: unknown, depth = 0): string {
  if (depth > 32) throw new Error("limit");
  if (Array.isArray(value)) return "[" + value.map((v) => canonical(v, depth + 1)).join(",") + "]";
  if (!record(value)) return JSON.stringify(value);
  return (
    "{" +
    Object.keys(value)
      .sort()
      .map((key) => JSON.stringify(key) + ":" + canonical(value[key], depth + 1))
      .join(",") +
    "}"
  );
}

function natural(value: unknown) {
  return (
    (typeof value === "number" || (typeof value === "string" && /^(0|[1-9]\d*)$/.test(value))) &&
    Number.isSafeInteger(Number(value)) &&
    Number(value) >= 0
  );
}

function positive(value: unknown) {
  return natural(value) && Number(value) > 0;
}

function label(value: unknown) {
  return typeof value === "string" && value.trim() === value && value.length > 0;
}

function expiry(value: unknown) {
  if (value === null) return true;
  if (
    typeof value !== "string" ||
    !/^\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(?:\.\d{1,6})?(?:Z|[+-]\d\d:\d\d)?$/.test(value)
  )
    return false;
  const day = value.slice(0, 10);
  return Number.isFinite(Date.parse(value)) && new Date(day).toISOString().slice(0, 10) === day;
}

function validateUser(row: Row, owners: Set<number>) {
  if (!positive(row.admin_id) || !owners.has(Number(row.admin_id))) return "owner";
  if (!natural(row.used_traffic) || !(row.data_limit === null || natural(row.data_limit))) return "traffic";
  if (!expiry(row.expire)) return "expiry";
  if (row.sub_revoked_at !== null) return "revocation";
  try {
    const settings = row.proxy_settings;
    if (!record(typeof settings === "string" ? JSON.parse(settings) : settings)) return "settings";
  } catch {
    return "settings";
  }
  if (row.status !== "disabled" && row.status !== "active") return "status";
  if (row.data_limit_reset_strategy !== "no_reset") return "reset";
  return null;
}

function validateNode(row: Row) {
  const port = (n: unknown) => positive(n) && Number(n) <= 65535;
  return label(row.address) && port(row.port) && port(row.api_port) ? null : "endpoint";
}

type Issue = { row: number; category: "duplicate" | "conflict" | "rejected"; reason: string };

export function classify(rows: Row[], key: string, known: boolean, validate: (row: Row) => string | null) {
  const summary = {
    total: rows.length,
    candidate: 0,
    duplicate: 0,
    conflict: 0,
    rejected: 0,
    disabled: 0,
    issues: [] as Issue[],
  };
  const signatures = new Map<string, string | null>();
  const entries = rows.map((row) => {
    const keys = [];
    if (positive(row.id)) keys.push("id:" + row.id);
    if (label(row[key])) keys.push("name:" + row[key]);
    const content = canonical(row);
    for (const id of keys) {
      signatures.set(id, signatures.has(id) && signatures.get(id) !== content ? null : content);
    }
    return { row, keys };
  });
  const eligible = new Set<number>();
  entries.forEach(({ row, keys }, index) => {
    if (row.status === "disabled") summary.disabled++;
    function issue(category: Issue["category"], reason: string) {
      summary[category]++;
      summary.issues.push({ row: index + 1, category, reason });
    }
    if (keys.some((id) => signatures.get(id) === null)) return issue("conflict", "collision");
    if (!known) return issue("rejected", "source");
    if (keys.length !== 2) return issue("rejected", "identity");
    const reason = validate(row);
    if (reason) return issue("rejected", reason);
    if (eligible.has(Number(row.id))) return issue("duplicate", "identical");
    eligible.add(Number(row.id));
    summary.candidate++;
  });
  return { summary, eligible };
}

export async function inspect(bytes: Uint8Array<ArrayBuffer>, wasmUrl?: string) {
  if (bytes.length > maxFile) throw new Error("limit");
  const { format, data } = await unpack(bytes);
  const sqlite = new TextDecoder().decode(data.subarray(0, 16)) === "SQLite format 3\0";
  const text = sqlite ? "" : new TextDecoder("utf-8", { fatal: true }).decode(data).trimStart();
  const payload = sqlite ? "sqlite" : text.startsWith("{") ? "json" : "sql";
  const source = sqlite
    ? await readDatabase(data, wasmUrl)
    : payload === "json"
      ? readJson(text)
      : readDump(text);
  const { tables, engine } = source;
  const declared = "declared" in source ? source.declared : undefined;
  const named = typeof declared === "string" && declared.toLowerCase() === "pasarguard";
  const users = tables.users;
  if (!users || (declared !== undefined && !named)) throw new Error("unsupported");
  const matches = (r: Row) => "used_traffic" in r && "data_limit_reset_strategy" in r && "username" in r;
  const shape =
    users.length || !("userColumns" in source)
      ? users
      : [Object.fromEntries(source.userColumns.map((column) => [column, null]))];
  const inferred = shape.some((r) => matches(r) && "proxy_settings" in r && "sub_revoked_at" in r);
  if (!named && !shape.some(matches)) throw new Error("unsupported");
  const panel: "declared" | "compatible" | "unconfirmed" = named
    ? "declared"
    : inferred
      ? "compatible"
      : "unconfirmed";
  const known = panel !== "unconfirmed";
  const admins = tables.admins && classify(tables.admins, "username", known, () => null);
  const owners = admins?.eligible ?? new Set<number>();
  const version = "version" in source ? source.version : undefined;
  const revision = tables.alembic_version?.length === 1 ? tables.alembic_version[0].version_num : null;
  const schema =
    typeof revision === "string" && /^[a-f0-9]{12}$/i.test(revision)
      ? revision
      : typeof version === "string" && /^\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(version)
        ? version
        : null;
  const other: Record<string, ReturnType<typeof classify>["summary"]> = {};
  for (const [name, rows] of Object.entries(tables)) {
    if (!rows || ["users", "nodes", "admins", "alembic_version"].includes(name)) continue;
    const issues = rows.map((_, i): Issue => ({ row: i + 1, category: "rejected", reason: "unmapped" }));
    other[name] = {
      total: rows.length,
      candidate: 0,
      duplicate: 0,
      conflict: 0,
      rejected: rows.length,
      disabled: 0,
      issues,
    };
  }
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  const report = {
    fileSha256: Array.from(digest, (b) => b.toString(16).padStart(2, "0")).join(""),
    rules: "M1-1",
    approved: false,
    format: format ?? payload,
    payload,
    engine,
    panel,
    schema,
    present: catalog.filter((name) => tables[name]),
    missing: catalog.filter((name) => !tables[name]),
    other,
    admins: admins?.summary ?? null,
    users: classify(users, "username", known, (r) => validateUser(r, owners)).summary,
    nodes: tables.nodes ? classify(tables.nodes, "name", known, validateNode).summary : null,
  };
  return { report, tables };
}

export async function preview(bytes: Uint8Array<ArrayBuffer>, wasmUrl?: string) {
  try {
    return (await inspect(bytes, wasmUrl)).report;
  } catch (error) {
    const code = error instanceof Error ? error.message : "";
    throw new Error(["limit", "unsupported", "archive", "wal"].includes(code) ? code : "invalid");
  }
}

export type Report = Awaited<ReturnType<typeof preview>>;
