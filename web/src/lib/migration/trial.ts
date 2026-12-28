import initSqlJs, { type Database, type SqlValue } from "sql.js";
import { classify, inspect, type Report } from "./preview.ts";
import type { Row, Tables } from "./dump.ts";

const rules = "M2-1";
const names = ["admins", "nodes", "groups", "users", "memberships"] as const;
type Kind = (typeof names)[number];
type Problem = { table: string; row: number; reason: string };
type Binding = Pick<Report, "fileSha256" | "rules">;
type RecordSet = Record<Kind, Row[]>;

function disabled(value: unknown) {
  if (value === true || value === 1 || value === "1" || value === "true" || value === "t") return 1;
  if (value === false || value === 0 || value === "0" || value === "false" || value === "f") return 0;
  return null;
}

function mapping(tables: Tables, report: Report) {
  const issues: Problem[] = [];
  function candidates(table: string, summary: Report["nodes"]) {
    if (!summary) return [];
    const omitted = new Set(summary.issues.map((i) => i.row));
    for (const { row, reason } of summary.issues) issues.push({ table, row, reason });
    return (tables[table] ?? []).filter((row, i) => {
      if (omitted.has(i + 1)) return false;
      if (table === "users" && row.expire !== null && !/(?:Z|[+-]\d\d:\d\d)$/.test(String(row.expire))) {
        issues.push({ table, row: i + 1, reason: "timezone" });
        return false;
      }
      return true;
    });
  }
  const admins = candidates("admins", report.admins);
  const nodes = candidates("nodes", report.nodes);
  const users = candidates("users", report.users);
  const checked = classify(tables.groups ?? [], "name", true, (r) =>
    disabled(r.is_disabled) === null ? "groupState" : null,
  );
  const groups = candidates("groups", checked.summary);
  const userIds = new Set(users.map((r) => String(r.id)));
  const seen = new Set<string>();
  const memberships: Row[] = [];
  const association = "users_groups_association";
  (tables[association] ?? []).forEach((row, i) => {
    if (Object.keys(row).some((k) => k !== "user_id" && k !== "groups_id")) {
      issues.push({ table: association, row: i + 1, reason: "membershipFields" });
      return;
    }
    const key = String(row.user_id) + "/" + String(row.groups_id);
    const valid =
      ["number", "string"].includes(typeof row.user_id) &&
      ["number", "string"].includes(typeof row.groups_id) &&
      userIds.has(String(row.user_id)) &&
      checked.eligible.has(Number(row.groups_id)) &&
      String(Number(row.groups_id)) === String(row.groups_id);
    if (!valid || seen.has(key))
      issues.push({ table: association, row: i + 1, reason: valid ? "identical" : "reference" });
    else {
      seen.add(key);
      memberships.push(row);
    }
  });
  for (const [table, group] of Object.entries(report.other)) {
    if (table === "groups" || table === association) continue;
    for (const { row, reason } of group.issues) issues.push({ table, row, reason });
  }
  const records = { admins, nodes, groups, users, memberships };
  const rows = {
    admins: admins.length,
    nodes: nodes.length,
    groups: groups.length,
    users: users.length,
    memberships: memberships.length,
  };
  return { records, rows, issues };
}

function scalar(db: Database, sql: string) {
  return db.exec(sql)[0]?.values[0][0];
}

type Write = { table: string; values: Record<string, SqlValue> };

function operations(records: RecordSet, seed: string) {
  function id(kind: Kind, key: unknown) {
    const suffix = Number(key).toString(16).padStart(14, "0");
    return (
      seed.slice(0, 17) +
      names.indexOf(kind) +
      "-8" +
      suffix.slice(0, 3) +
      "-" +
      suffix.slice(3).padStart(12, "0")
    );
  }
  const now = new Date().toISOString();
  const writes: Write[][] = [];
  for (const row of records.admins)
    writes.push([
      {
        table: "admins",
        values: {
          id: id("admins", row.id),
          username: String(row.username),
          role: "read_only",
          is_active: 0,
          password_hash: "!",
          created_at: now,
          updated_at: now,
        },
      },
    ]);
  for (const row of records.nodes)
    writes.push([
      {
        table: "nodes",
        values: {
          id: id("nodes", row.id),
          name: String(row.name),
          address: String(row.address),
          api_port: Number(row.api_port),
          paused: 1,
          status: "offline",
          is_local: 0,
          created_at: now,
        },
      },
    ]);
  for (const row of records.groups)
    writes.push([
      {
        table: "inbound_groups",
        values: {
          id: id("groups", row.id),
          name: String(row.name),
          is_disabled: disabled(row.is_disabled),
          created_at: now,
          updated_at: now,
        },
      },
    ]);
  for (const row of records.users) {
    const user = id("users", row.id);
    writes.push([
      {
        table: "users",
        values: {
          id: user,
          username: String(row.username),
          owner_admin_id: id("admins", row.admin_id),
          status: "disabled",
          staged: 1,
          traffic_limit_bytes: Number(row.data_limit ?? 0),
          traffic_used_bytes: Number(row.used_traffic),
          raw_used: Number(row.used_traffic),
          reset_strategy: "none",
          expire_at: row.expire === null ? null : String(row.expire).replace(" ", "T"),
          sub_token: crypto.randomUUID(),
          created_at: now,
          updated_at: now,
        },
      },
      {
        table: "trial_users",
        values: { user_id: user, source_id: Number(row.id), source_status: String(row.status) },
      },
    ]);
  }
  for (const row of records.memberships)
    writes.push([
      {
        table: "user_groups",
        values: {
          user_id: id("users", row.user_id),
          group_id: id("groups", row.groups_id),
        },
      },
    ]);
  return writes;
}

function verify(db: Database, writes: Write[][]) {
  const expected = new Map<string, Set<string>>();
  const columns = new Map<string, string[]>();
  function track(table: string, values: Record<string, SqlValue>) {
    const keys = Object.keys(values).filter((k) => !["created_at", "updated_at", "sub_token"].includes(k));
    columns.set(table, keys);
    if (!expected.has(table)) expected.set(table, new Set());
    expected.get(table)?.add(JSON.stringify(keys.map((k) => values[k])));
  }
  for (const batch of writes)
    for (const { table, values } of batch) {
      track(table, values);
      if (table === "users")
        track("quota_epochs", { user_id: values.id, baseline: values.traffic_used_bytes });
    }
  for (const table of [
    "admins",
    "nodes",
    "inbound_groups",
    "users",
    "trial_users",
    "user_groups",
    "quota_epochs",
    "user_inbounds",
    "inbound_group_members",
    "user_allocations",
    "pending_revocations",
    "admin_sessions",
    "operator_profiles",
  ]) {
    const keys = columns.get(table);
    const rows = expected.get(table);
    if (!rows || !keys) {
      if (scalar(db, "SELECT COUNT(*) FROM " + table) !== 0) throw new Error("mismatch");
      continue;
    }
    const query = db.prepare("SELECT " + keys.join(",") + " FROM " + table);
    try {
      while (query.step()) if (!rows.delete(JSON.stringify(query.get()))) throw new Error("mismatch");
      if (rows.size) throw new Error("mismatch");
    } finally {
      query.free();
    }
  }
  if (db.exec("PRAGMA foreign_key_check").length || scalar(db, "PRAGMA quick_check(1)") !== "ok")
    throw new Error("mismatch");
}

export async function prepareTrial(
  bytes: Uint8Array<ArrayBuffer>,
  binding: Binding,
  migrations: string[],
  wasmUrl?: string,
  checkpoint?: Uint8Array,
) {
  const { report, tables } = await inspect(bytes, wasmUrl);
  if (report.fileSha256 !== binding.fileSha256 || report.rules !== binding.rules) throw new Error("stale");
  if (report.panel === "unconfirmed") throw new Error("source");
  const { records, rows, issues } = mapping(tables, report);
  const schema = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(JSON.stringify(migrations)));
  const schemaHash = Array.from(new Uint8Array(schema), (b) => b.toString(16).padStart(2, "0")).join("");
  const key = [report.fileSha256, report.rules, rules, schemaHash].join("/");
  const SQL = await initSqlJs(wasmUrl ? { locateFile: () => wasmUrl } : undefined);
  const db = new SQL.Database(checkpoint);
  try {
    db.run("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF");
    if (!checkpoint) {
      for (const sql of migrations) db.run(sql);
      db.run(
        "CREATE TABLE trial_users(user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,source_id INTEGER UNIQUE NOT NULL,source_status TEXT NOT NULL); CREATE TABLE trial_progress(binding TEXT PRIMARY KEY,seed TEXT NOT NULL,position INTEGER NOT NULL)",
      );
      db.run("INSERT INTO trial_progress VALUES(?,?,0)", [key, crypto.randomUUID()]);
    }
    const progress = db.exec("SELECT binding,seed,position FROM trial_progress")[0]?.values;
    if (progress?.length !== 1 || progress[0][0] !== key) throw new Error("stale");
    const writes = operations(records, String(progress[0][1]));
    if (!writes.length) throw new Error("empty");
    let position = Number(progress[0][2]);
    if (!Number.isInteger(position) || position < 0 || position > writes.length) throw new Error("stale");
    verify(db, writes.slice(0, position));
    const pageSize = Number(scalar(db, "PRAGMA page_size"));
    const plan = {
      rules,
      previewRules: report.rules,
      fileSha256: report.fileSha256,
      schemaHash,
      engine: report.engine,
      rows,
      issues,
      excluded: issues.length,
      approved: false,
      downtimeSeconds: 0,
      estimatedBytes:
        Number(scalar(db, "PRAGMA page_count")) * pageSize + bytes.length + writes.length * 1024,
      total: writes.length,
    };
    function state(written = position) {
      const done = written === writes.length;
      const checks = done
        ? {
            owners: scalar(db, "SELECT count(*) FROM users u JOIN admins a ON u.owner_admin_id=a.id"),
            balances: scalar(
              db,
              "SELECT count(*) FROM users u JOIN quota_epochs q ON q.user_id=u.id WHERE u.traffic_used_bytes=q.baseline AND u.raw_used=q.baseline",
            ),
            sourceDisabled: scalar(db, "SELECT count(*) FROM trial_users WHERE source_status='disabled'"),
            targetDisabled: scalar(db, "SELECT count(*) FROM users WHERE status='disabled' AND staged=1"),
            disabledGroups: scalar(db, "SELECT count(*) FROM inbound_groups WHERE is_disabled=1"),
            memberships: scalar(db, "SELECT count(*) FROM user_groups"),
            activeGrants: scalar(db, "SELECT count(*) FROM user_inbounds WHERE enabled=1"),
            foreignKeyErrors: scalar(db, "SELECT count(*) FROM pragma_foreign_key_check"),
          }
        : null;
      return { written, done, verified: done, total: writes.length, checks };
    }
    function commit(end: number, apply: () => void) {
      db.run("BEGIN IMMEDIATE");
      try {
        apply();
        db.run("UPDATE trial_progress SET position=? WHERE binding=? AND position=?", [end, key, position]);
        if (db.getRowsModified() !== 1) throw new Error("stale");
        if (end === writes.length || end === 0) verify(db, writes.slice(0, end));
        const result = state(end);
        db.run("COMMIT");
        position = end;
        return result;
      } catch (error) {
        db.run("ROLLBACK");
        if (error instanceof Error && ["mismatch", "stale"].includes(error.message)) throw error;
        throw new Error("write");
      }
    }
    function step(limit = 200) {
      if (!Number.isSafeInteger(limit) || limit < 1) throw new Error("limit");
      if (position === writes.length) {
        verify(db, writes);
        return state();
      }
      const end = Math.min(position + limit, writes.length);
      return commit(end, () => {
        for (const batch of writes.slice(position, end))
          for (const { table, values } of batch) {
            const keys = Object.keys(values);
            db.run(
              "INSERT INTO " +
                table +
                " (" +
                keys.join(",") +
                ") VALUES (" +
                keys.map(() => "?").join(",") +
                ")",
              Object.values(values),
            );
          }
      });
    }
    function rollback() {
      return commit(0, () =>
        db.run(
          "DELETE FROM user_groups;DELETE FROM users;DELETE FROM pending_revocations;DELETE FROM inbound_groups;DELETE FROM nodes;DELETE FROM admins;",
        ),
      );
    }
    return { db, plan, step, rollback };
  } catch (error) {
    db.close();
    throw error;
  }
}

export type Trial = Awaited<ReturnType<typeof prepareTrial>>;
