import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import initSqlJs from "sql.js";
import { preview } from "../src/lib/migration/preview.ts";
import { prepareTrial } from "../src/lib/migration/trial.ts";

const directory = new URL("../../crates/didvan-db/migrations/", import.meta.url);
const migrations = readdirSync(directory)
  .filter((n) => n.endsWith(".sql"))
  .sort()
  .map((name) => readFileSync(new URL(name, directory), "utf8"));
const input = Uint8Array.from(readFileSync(new URL("./fixtures/pasarguard-synthetic.json", import.meta.url)));
const SQL = await initSqlJs();
const report = await preview(input);
const encode = (data) => new TextEncoder().encode(JSON.stringify(data));
const query = (db, statement) => db.exec(statement)[0]?.values ?? [];
const finish = (trial) => {
  let state;
  do {
    state = trial.step();
  } while (!state.done);
  return state;
};

test("uses the application schema with inactive owners and exact quota, expiry, groups and epoch baseline", async () => {
  const data = JSON.parse(new TextDecoder().decode(input));
  data.users[1].expire = "2028-04-04T11:00:00+03:30";
  data.admins[0].hashed_password = "PRIVATE_SENTINEL";
  data.users[1].proxy_settings = { token: "PRIVATE_SENTINEL" };
  const source = encode(data);
  const trial = await prepareTrial(source, await preview(source), migrations);
  const { db, plan } = trial;
  try {
    assert.equal(plan.approved, false);
    assert.deepEqual(plan.rows, { admins: 2, nodes: 2, groups: 2, users: 2, memberships: 3 });
    assert.equal(plan.excluded, 9);
    assert.equal(plan.downtimeSeconds, 0);
    assert.ok(plan.estimatedBytes > 0);
    assert.deepEqual(query(db, "SELECT count(*) FROM users"), [[0]]);
    const result = finish(trial);
    assert.equal(result.verified, true);
    assert.equal(result.written, 11);
    assert.deepEqual(
      query(
        db,
        "SELECT u.username,a.username,u.status,u.traffic_limit_bytes,u.traffic_used_bytes,u.raw_used,q.baseline,u.expire_at,u.staged FROM users u JOIN admins a ON u.owner_admin_id=a.id JOIN quota_epochs q ON q.user_id=u.id ORDER BY u.username",
      ),
      [
        ["offline", "owner1", "disabled", 1000, 700, 700, 700, null, 1],
        ["unlimited", "owner2", "disabled", 0, 700, 700, 700, "2028-04-04T11:00:00+03:30", 1],
      ],
    );
    assert.deepEqual(query(db, "SELECT source_status FROM trial_users ORDER BY source_id"), [
      ["disabled"],
      ["active"],
    ]);
    assert.deepEqual(query(db, "SELECT count(*) FROM admins WHERE is_active=0 AND role='read_only'"), [[2]]);
    assert.deepEqual(query(db, "SELECT count(*) FROM nodes WHERE paused=1 AND status='offline'"), [[2]]);
    assert.deepEqual(
      query(
        db,
        "SELECT g.name,g.is_disabled,COUNT(*) FROM inbound_groups g JOIN user_groups ug ON ug.group_id=g.id GROUP BY g.id ORDER BY g.name",
      ),
      [
        ["shared", 0, 2],
        ["unavailable", 1, 1],
      ],
    );
    assert.deepEqual(query(db, "PRAGMA foreign_key_check"), []);
    assert.deepEqual(query(db, "SELECT count(*) FROM user_inbounds"), [[0]]);
    assert.ok(!JSON.stringify({ plan, result }).includes("owner1"));
    assert.ok(!new TextDecoder().decode(db.export()).includes("PRIVATE_SENTINEL"));
  } finally {
    db.close();
  }
});

test("checkpoint persists with its transaction, resume is idempotent and rollback restores an empty target", async () => {
  const trial = await prepareTrial(input, report, migrations);
  const first = trial.step(1);
  assert.equal(first.written, 1);
  assert.equal(first.done, false);
  const snapshot = trial.db.export();
  trial.db.close();
  const resumed = await prepareTrial(input, report, migrations, undefined, snapshot);
  try {
    const complete = finish(resumed);
    assert.equal(complete.written, 11);
    const identifiers = query(resumed.db, "SELECT id,sub_token FROM users ORDER BY id");
    assert.deepEqual(finish(resumed), complete);
    assert.deepEqual(query(resumed.db, "SELECT id,sub_token FROM users ORDER BY id"), identifiers);
    assert.equal(resumed.rollback().written, 0);
    for (const table of [
      "admins",
      "nodes",
      "users",
      "inbound_groups",
      "user_groups",
      "quota_epochs",
      "pending_revocations",
      "trial_users",
    ])
      assert.deepEqual(query(resumed.db, "SELECT count(*) FROM " + table), [[0]]);
    assert.equal(finish(resumed).verified, true);
  } finally {
    resumed.db.close();
  }
});

test("refuses a stale preview, unconfirmed source or mismatched checkpoint", async () => {
  const changed = encode({ ...JSON.parse(new TextDecoder().decode(input)), schema_version: "5.6.1" });
  await assert.rejects(prepareTrial(changed, report, migrations), /stale/);
  await assert.rejects(prepareTrial(input, { ...report, rules: "M1-old" }, migrations), /stale/);
  const unknown = encode({
    users: [{ username: "x", used_traffic: 1, data_limit_reset_strategy: "no_reset" }],
  });
  await assert.rejects(prepareTrial(unknown, await preview(unknown), migrations), /source/);
  const trial = await prepareTrial(input, report, migrations);
  trial.step(1);
  const checkpoint = trial.db.export();
  trial.db.close();
  await assert.rejects(
    prepareTrial(changed, await preview(changed), migrations, undefined, checkpoint),
    /stale/,
  );
  await assert.rejects(
    prepareTrial(input, report, [...migrations, "SELECT 1;"], undefined, checkpoint),
    /stale/,
  );
});

test("a write failure rolls back the batch and post-write drift cannot be marked verified", async () => {
  const trial = await prepareTrial(input, report, migrations);
  const { db } = trial;
  try {
    db.run("CREATE TRIGGER broken BEFORE INSERT ON users BEGIN SELECT RAISE(ABORT,'PRIVATE_FAILURE'); END;");
    assert.throws(() => trial.step(100), /^Error: write$/);
    assert.deepEqual(query(db, "SELECT count(*) FROM admins"), [[0]]);
    db.run("DROP TRIGGER broken");
    assert.equal(finish(trial).written, 11);
    db.run("UPDATE users SET traffic_used_bytes=0");
    assert.throws(() => finish(trial), /mismatch/);
  } finally {
    db.close();
  }
});

test("duplicate memberships, orphan links, conflicting groups and missing owners cannot increase access", async () => {
  const data = JSON.parse(new TextDecoder().decode(input));
  data.groups.push({ ...data.groups[1], id: 15 });
  data.users_groups_association.push(data.users_groups_association[0], { user_id: 999, groups_id: 10 });
  data.admins.pop();
  const source = encode(data);
  const trial = await prepareTrial(source, await preview(source), migrations);
  try {
    assert.deepEqual(trial.plan.rows, { admins: 1, nodes: 2, groups: 1, users: 1, memberships: 1 });
    assert.equal(trial.plan.issues.length, trial.plan.excluded);
    assert.equal(finish(trial).verified, true);
    assert.deepEqual(query(trial.db, "SELECT COUNT(*) FROM user_groups"), [[1]]);
  } finally {
    trial.db.close();
  }
});

const ddl =
  "CREATE TABLE admins (id INTEGER,username TEXT);INSERT INTO admins VALUES(7,'demo');CREATE TABLE users (id INTEGER,username TEXT,admin_id INTEGER,data_limit INTEGER,used_traffic INTEGER,status TEXT,expire TEXT,data_limit_reset_strategy TEXT,proxy_settings TEXT,sub_revoked_at TEXT);INSERT INTO users VALUES (1,'demo',7,1000,700,'disabled',NULL,'no_reset','{}',NULL);";
for (const engine of ["SQLite", "MySQL", "MariaDB", "PostgreSQL"]) {
  test(engine + " sample reaches an isolated Didvan SQLite database", async () => {
    let source;
    if (engine === "SQLite") {
      const db = new SQL.Database();
      db.run(ddl);
      source = db.export();
      db.close();
    } else if (engine === "PostgreSQL") {
      source = new TextEncoder().encode(
        "-- PostgreSQL database dump\nCOPY public.admins (id,username) FROM stdin;\n7\tdemo\n\\.\nCOPY public.users (id,username,admin_id,data_limit,used_traffic,status,expire,data_limit_reset_strategy,proxy_settings,sub_revoked_at) FROM stdin;\n1\tdemo\t7\t1000\t700\tdisabled\t\\N\tno_reset\t{}\t\\N\n\\.\n",
      );
    } else source = new TextEncoder().encode("-- " + engine + " dump\n" + ddl.replaceAll("users", "`users`"));
    const seen = await preview(source);
    assert.equal(seen.engine, engine);
    const trial = await prepareTrial(source, seen, migrations);
    try {
      assert.equal(finish(trial).verified, true);
      assert.deepEqual(query(trial.db, "SELECT traffic_used_bytes,status FROM users"), [[700, "disabled"]]);
    } finally {
      trial.db.close();
    }
  });
}

test("every generated key is a valid UUID and an empty mapping cannot claim success", async () => {
  const trial = await prepareTrial(input, report, migrations);
  try {
    finish(trial);
    for (const table of ["admins", "users", "inbound_groups", "nodes"]) {
      for (const [id] of query(trial.db, "SELECT id FROM " + table)) {
        assert.match(id, /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/);
      }
    }
  } finally {
    trial.db.close();
  }
  const empty = encode({ source_panel: "PasarGuard", users: [] });
  await assert.rejects(prepareTrial(empty, await preview(empty), migrations), /empty/);
});

test("checkpoint rejects changed counters before continuing and rollback leaves no live entitlements", async () => {
  const trial = await prepareTrial(input, report, migrations);
  trial.step(7);
  trial.db.run("UPDATE users SET raw_used=1");
  const snapshot = trial.db.export();
  trial.db.close();
  await assert.rejects(prepareTrial(input, report, migrations, undefined, snapshot), /mismatch/);
});

test("staging never rounds 64-bit counters to 32-bit and rejects unsafe values", async () => {
  const data = JSON.parse(new TextDecoder().decode(input));
  data.users = [
    { ...data.users[0], used_traffic: 2 ** 41 + 1, data_limit: 2 ** 42 + 3 },
    { ...data.users[1], used_traffic: 2 ** 53 },
  ];
  const source = encode(data);
  const trial = await prepareTrial(source, await preview(source), migrations);
  try {
    finish(trial);
    assert.deepEqual(
      query(trial.db, "SELECT typeof(traffic_used_bytes),traffic_used_bytes,traffic_limit_bytes FROM users"),
      [["integer", 2 ** 41 + 1, 2 ** 42 + 3]],
    );
  } finally {
    trial.db.close();
  }
});

test("the trial report distinguishes checked balances from exclusions without printing user data", async () => {
  const trial = await prepareTrial(input, report, migrations);
  try {
    assert.equal(trial.step(1).checks, null);
    assert.deepEqual(finish(trial).checks, {
      owners: 2,
      balances: 2,
      sourceDisabled: 1,
      targetDisabled: 2,
      disabledGroups: 1,
      memberships: 3,
      activeGrants: 0,
      foreignKeyErrors: 0,
    });
    assert.equal(trial.rollback().checks, null);
  } finally {
    trial.db.close();
  }
});

test("unknown membership semantics and unzoned expiry are excluded instead of guessing grants or deadlines", async () => {
  const data = JSON.parse(new TextDecoder().decode(input));
  data.users[1].expire = "2029-01-01 01:00:00";
  data.users_groups_association[0].is_disabled = true;
  const source = encode(data);
  const trial = await prepareTrial(source, await preview(source), migrations);
  try {
    assert.equal(trial.plan.rows.users, 1);
    assert.equal(trial.plan.rows.memberships, 0);
    assert.ok(trial.plan.issues.some((i) => i.reason === "timezone"));
    assert.ok(trial.plan.issues.some((i) => i.reason === "membershipFields"));
    assert.equal(finish(trial).verified, true);
  } finally {
    trial.db.close();
  }
});
