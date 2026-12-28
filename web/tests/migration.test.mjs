import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { gzipSync } from "node:zlib";
import { DatabaseSync } from "node:sqlite";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ZipWriter, Uint8ArrayReader, Uint8ArrayWriter } from "@zip.js/zip.js";
import { preview } from "../src/lib/migration/preview.ts";

const secret = "PRIVATE_DO_NOT_PRINT";
const account = {
  id: 1,
  username: secret,
  admin_id: 7,
  data_limit: 1000,
  used_traffic: 700,
  status: "disabled",
  expire: "2026-01-01T00:00:00Z",
  data_limit_reset_strategy: "no_reset",
  proxy_settings: { token: secret },
  sub_revoked_at: null,
};
const sample = {
  source_panel: "PasarGuard",
  schema_version: "5.6.0",
  users: [account],
  admins: [{ id: 7, username: "owner", hashed_password: secret }],
  nodes: [{ id: 3, name: "edge", address: secret, port: 443, api_port: 62051, api_key: secret }],
};
const bytes = (s) => new TextEncoder().encode(s);
const json = (x) => bytes(JSON.stringify(x));
const sql = `CREATE TABLE users (id INTEGER,username TEXT,admin_id INTEGER,data_limit INTEGER,used_traffic INTEGER,status TEXT,expire TEXT,data_limit_reset_strategy TEXT,proxy_settings TEXT,sub_revoked_at TEXT);
INSERT INTO users VALUES (1,'${secret}',7,1000,700,'disabled',NULL,'no_reset','{}',NULL);
CREATE TABLE admins (id INTEGER, username TEXT);
INSERT INTO admins VALUES (7,'admin');
CREATE TABLE nodes (id INTEGER, name TEXT,address TEXT, port INTEGER,api_port INTEGER);
INSERT INTO nodes VALUES (3,'node','${secret}',443,62051);
CREATE TABLE alembic_version(version_num TEXT);
INSERT INTO alembic_version VALUES ('af9b26abcd12');`;

function sqlite(script) {
  const dir = mkdtempSync(join(tmpdir(), "preview-"));
  const file = join(dir, "data.db");
  try {
    const db = new DatabaseSync(file);
    try {
      db.exec(script);
    } finally {
      db.close();
    }
    return Uint8Array.from(readFileSync(file));
  } finally {
    rmSync(dir, { recursive: true });
  }
}

async function zip(entries) {
  const writer = new ZipWriter(new Uint8ArrayWriter(), { useWebWorkers: false });
  for (const [name, body] of entries) await writer.add(name, new Uint8ArrayReader(body));
  return writer.close();
}

function tar(name, body) {
  const raw = Buffer.alloc(1536 + Math.ceil(body.length / 512) * 512);
  raw.write(name);
  raw.write(body.length.toString(8).padStart(11, "0"), 124);
  raw.fill(32, 148, 156);
  raw[156] = 48;
  raw.write("ustar", 257);
  raw.write(
    raw
      .subarray(0, 512)
      .reduce((a, b) => a + b, 0)
      .toString(8)
      .padStart(6, "0") + "\0 ",
    148,
  );
  raw.set(body, 512);
  return Uint8Array.from(gzipSync(raw));
}

const fixtures = {
  json: async (good) => json(good ? sample : { users: [{ username: secret }] }),
  sqlite: async (good) => sqlite(good ? sql : "CREATE TABLE unrelated(a INTEGER)"),
  sql: async (good) => bytes(good ? "-- SQLite dump\n" + sql : "CREATE TABLE unrelated(a INTEGER);"),
  zip: async (good) => zip([["folder/data.json", json(good ? sample : { unrelated: true })]]),
  "tar.gz": async (good) => tar("data.json", json(good ? sample : { unrelated: true })),
};

for (const [format, fixture] of Object.entries(fixtures)) {
  test(format + " inspects in memory and emits only sanitized values", async () => {
    const source = await fixture(true);
    const digest = createHash("sha256").update(source).digest("hex");
    const report = await preview(source);
    assert.equal(report.format, format);
    assert.equal(report.fileSha256, digest);
    assert.match(report.rules, /^M1-/);
    assert.equal(report.users.total, 1);
    assert.equal(report.nodes.total, 1);
    assert.equal(report.users.candidate, 1);
    assert.equal(report.nodes.candidate, 1);
    assert.equal(report.users.disabled, 1);
    assert.equal(report.schema, ["sqlite", "sql"].includes(format) ? "af9b26abcd12" : "5.6.0");
    assert.ok(report.missing.includes("groups"));
    assert.equal(report.approved, false);
    assert.ok(!JSON.stringify(report).includes(secret));
    assert.equal(createHash("sha256").update(source).digest("hex"), digest);
  });
  test(format + " rejects corruption and unknown input", async () => {
    const input = await fixture(true);
    await assert.rejects(
      preview(input.slice(0, Math.floor(input.length / 2))),
      /invalid|unsupported|archive/,
    );
    await assert.rejects(preview(await fixture(false)), /unsupported/);
  });
}

test("classifies every row without picking an arbitrary conflict winner", async () => {
  const users = [
    account,
    { ...account },
    { ...account, id: 2, username: "same" },
    { ...account, id: 3, username: "same" },
    { ...account, id: 4, username: "orphan", admin_id: 9 },
    { ...account, id: 5, username: "later", data_limit_reset_strategy: "year" },
    { ...account, id: 6, username: "start", status: "on_hold" },
    { ...account, id: 7, username: "bad", used_traffic: -1 },
  ];
  const first = await preview(json({ ...sample, users }));
  const second = await preview(json({ ...sample, users: [...users].reverse() }));
  for (const result of [first, second]) {
    const { total, candidate, duplicate, conflict, rejected, issues } = result.users;
    assert.deepEqual([total, candidate, duplicate, conflict, rejected], [8, 1, 1, 2, 4]);
    assert.equal(issues.length, 7);
    assert.equal(new Set(issues.map((x) => x.row)).size, 7);
    assert.equal(total, candidate + duplicate + conflict + rejected);
    assert.ok(!JSON.stringify(result).includes(secret));
  }
  assert.notEqual(first.fileSha256, second.fileSha256);
});

test("incomplete account and imprecise counters never qualify", async () => {
  const users = [
    { ...account, admin_id: null },
    { ...account, id: 2, username: "huge", data_limit: 2 ** 55 },
    { ...account, id: 3, username: "bad", expire: "not a time" },
  ];
  assert.equal((await preview(json({ ...sample, users }))).users.rejected, 3);
  const partial = await preview(
    json({
      users: [
        {
          username: "fixture1",
          status: "disabled",
          data_limit: 1000,
          used_traffic: 700,
          data_limit_reset_strategy: "year",
        },
      ],
    }),
  );
  assert.equal(partial.panel, "unconfirmed");
  assert.equal(partial.users.candidate, 0);
  assert.equal(partial.nodes, null);
});

test("archive ambiguity, sidecars and excessive input fail closed", async () => {
  for (const extra of ["second.db", "data.db-wal", "../test.json", "nested.zip"]) {
    await assert.rejects(
      preview(
        await zip([
          ["data.json", json(sample)],
          [extra, bytes("x")],
        ]),
      ),
      /archive/,
    );
  }
  await assert.rejects(preview(new Uint8Array(16 * 1024 * 1024 + 1)), /limit/);
  await assert.rejects(preview(tar("../data.json", json(sample))), /archive/);
});

test("SQL is treated as data only, including quotes and COPY", async () => {
  await assert.rejects(preview(bytes(sql + "\nDELETE FROM users;")), /unsupported/);
  const text =
    "-- PostgreSQL database dump\nCOPY public.users (id, username, admin_id, status, data_limit, used_traffic, data_limit_reset_strategy, expire, proxy_settings, sub_revoked_at) FROM stdin;\n1\tuser\t7\tdisabled\t1000\t700\tno_reset\t\\N\t{}\t\\N\n\\.\n";
  const pg = await preview(bytes(text));
  assert.equal(pg.engine, "PostgreSQL");
  assert.equal(pg.users.rejected, 1);
  const mysql = await preview(bytes("-- MySQL dump\n" + sql.replace(secret, "it''s;a,value")));
  assert.equal(mysql.engine, "MySQL");
  assert.equal(mysql.users.total, 1);
});

test("owner conflicts and unsupported relationships are accounted for without leaking table names", async () => {
  const data = {
    ...sample,
    admins: [...sample.admins, { id: 7, username: "different" }],
    groups: [{ id: 7, name: secret }],
    users_groups_association: [{ user_id: 1, groups_id: 7 }],
    [secret]: [{ value: secret }],
  };
  const result = await preview(json(data));
  assert.equal(result.admins.conflict, 2);
  assert.equal(result.users.issues[0].reason, "owner");
  assert.equal(result.other.groups.rejected, 1);
  assert.equal(result.other.users_groups_association.rejected, 1);
  assert.equal(result.other.unrecognized.rejected, 1);
  assert.ok(!JSON.stringify(result).includes(secret));
});

test("incomplete credentials, invalid timestamps and revoked subscriptions require review", async () => {
  const { proxy_settings, ...incomplete } = account;
  for (const user of [
    incomplete,
    { ...account, expire: "2026-02-31 00:00:00" },
    { ...account, sub_revoked_at: "2026-12-01 10:00:00" },
    { ...account, proxy_settings: "invalid" },
  ]) {
    const report = await preview(json({ ...sample, users: [user] }));
    assert.equal(report.users.rejected, 1);
  }
  await assert.rejects(preview(json({ ...sample, source_panel: "other" })), /unsupported/);
});

test("SQLite, JSON and SQL all account for unknown tables without exposing them", async () => {
  const extra = "CREATE TABLE " + secret + " (id INTEGER); INSERT INTO " + secret + " VALUES (1),(2);";
  for (const source of [bytes(sql + extra), sqlite(sql + extra), json({ ...sample, [secret]: [{}, {}] })]) {
    const report = await preview(source);
    assert.equal(report.other.unrecognized.total, 2);
    assert.equal(report.other.unrecognized.issues.length, 2);
    assert.ok(!JSON.stringify(report).includes(secret.toLowerCase()));
  }
});

test("oversized input and deeply nested rows fail with a fixed error code", async () => {
  await assert.rejects(preview(json({ ...sample, users: Array(25001).fill({}) })), /limit/);
  let nested = {};
  for (let i = 0; i < 34; i++) nested = { nested };
  await assert.rejects(preview(json({ ...sample, users: [{ ...account, nested }] })), /limit/);
});

test("P0-1 synthetic panel keeps all five states and all relationship rows in the accounting", async () => {
  const data = readFileSync(new URL("./fixtures/pasarguard-synthetic.json", import.meta.url));
  const result = await preview(Uint8Array.from(data));
  const source = JSON.parse(data);
  assert.equal(result.nodes.total, 2);
  assert.equal(result.admins.total, 2);
  const { candidate, duplicate, conflict, rejected, issues } = result.users;
  assert.deepEqual([candidate, duplicate, conflict, rejected], [2, 1, 2, 4]);
  assert.deepEqual(
    issues.slice(0, 4).map((i) => i.reason),
    ["status", "status", "status", "revocation"],
  );
  for (const [name, rows] of Object.entries(source)) {
    if (!Array.isArray(rows)) continue;
    const group = result[name] ?? result.other[name];
    assert.equal(group.total, rows.length);
    assert.equal(group.candidate + group.duplicate + group.conflict + group.rejected, rows.length);
    assert.equal(group.issues.length, rows.length - group.candidate);
  }
  assert.equal(result.approved, false);
  assert.ok(!JSON.stringify(result).includes("synthetic-device"));
});

test("inconsistent standalone SQLite snapshots and truncated SQL transactions are not reported as complete", async () => {
  const wal = sqlite(sql);
  wal[18] = 2;
  wal[19] = 2;
  await assert.rejects(preview(wal), /wal/);
  await assert.rejects(preview(bytes("BEGIN TRANSACTION;\n" + sql)), /invalid|unsupported/);
  await assert.rejects(preview(bytes(sql + "\nCOMMIT;")), /invalid|unsupported/);
  assert.equal((await preview(bytes("BEGIN TRANSACTION;\n" + sql + "\nCOMMIT;"))).users.total, 1);
});

test("recognizes an empty users table by columns when data is absent", async () => {
  const empty = sql.replace(/INSERT INTO users .*?;/, "");
  for (const input of [sqlite(empty), bytes(empty)]) {
    const report = await preview(input);
    assert.equal(report.panel, "compatible");
    assert.equal(report.users.total, 0);
  }
});
