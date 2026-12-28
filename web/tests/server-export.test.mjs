import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import { randomBytes } from "node:crypto";
import { createHash } from "node:crypto";

const script = fileURLToPath(new URL("../scripts/prepare-migration.mjs", import.meta.url));
const ddl =
  "CREATE TABLE admins (id INTEGER,username TEXT);INSERT INTO admins VALUES (3,'owner');CREATE TABLE users (id INTEGER,username TEXT,admin_id INTEGER,data_limit INTEGER,used_traffic INTEGER,status TEXT,expire TEXT,data_limit_reset_strategy TEXT,proxy_settings TEXT,sub_revoked_at TEXT);INSERT INTO users VALUES (1,'private-marker',3,1000,700,'disabled',NULL,'no_reset','{}',NULL);";
const pg =
  "-- PostgreSQL database dump\nCOPY public.admins (id,username) FROM stdin;\n3\towner\n\\.\nCOPY public.users (id,username,admin_id,data_limit,used_traffic,status,expire,data_limit_reset_strategy,proxy_settings,sub_revoked_at) FROM stdin;\n1\tprivate-marker\t3\t1000\t700\tdisabled\t\\N\tno_reset\t{}\t\\N\n\\.\n";
function normalize(input, out, engine) {
  return spawnSync(process.execPath, [script, input, out, engine, "5.6.0"], { encoding: "utf8" });
}
for (const engine of ["SQLite", "PostgreSQL", "MySQL", "MariaDB"]) {
  test(engine + " prepares a new private server input without writing fields to stdout", () => {
    const dir = mkdtempSync(join(tmpdir(), "normalize-"));
    try {
      const file = join(dir, "input");
      if (engine === "SQLite") {
        const db = new DatabaseSync(file);
        db.exec(ddl);
        db.close();
      } else writeFileSync(file, engine === "PostgreSQL" ? pg : "-- " + engine + " dump\n" + ddl);
      const out = join(dir, "out.json");
      const run = normalize(file, out, engine);
      assert.equal(run.status, 0);
      assert.ok(!run.stdout.includes("private-marker") && !run.stderr.includes("private-marker"));
      const doc = JSON.parse(readFileSync(out));
      assert.equal(doc.source_panel, "PasarGuard");
      assert.equal(doc.users[0].used_traffic, 700);
      assert.deepEqual(doc.users[0].proxy_settings, {});
      assert.equal(doc.engine, engine);
      assert.equal(doc.original_sha256, createHash("sha256").update(readFileSync(file)).digest("hex"));
      assert.equal(statSync(out).mode & 0o777, 0o600);
      if (process.env.DIDVAN_MIGRATE_BIN) {
        const env = {
          DIDVAN_MASTER_KEY: randomBytes(32).toString("hex"),
          DIDVAN_INIT_USERNAME: "bootstrap",
          DIDVAN_INIT_PASSWORD: randomBytes(24).toString("hex"),
        };
        const target = join(dir, "target");
        const args = ["pasarguard", "--source", out, "--target", target];
        const call = (extra) => {
          const response = spawnSync(process.env.DIDVAN_MIGRATE_BIN, [...args, ...extra], {
            env,
            encoding: "utf8",
          });
          assert.equal(response.status, 0, response.stdout);
          return JSON.parse(response.stdout);
        };
        const plan = call([]);
        assert.equal(plan.original_sha256, doc.original_sha256);
        assert.equal(call(["--confirm", plan.confirmation]).status, "verified");
        const db = new DatabaseSync(join(target, "didvan.db"), { readOnly: true });
        try {
          const user = db.prepare("SELECT status,traffic_used_bytes,traffic_limit_bytes FROM users").get();
          assert.deepEqual(
            [user.status, user.traffic_used_bytes, user.traffic_limit_bytes],
            ["disabled", 700, 1000],
          );
        } finally {
          db.close();
        }
      }
      assert.notEqual(normalize(file, out, engine).status, 0);
      assert.notEqual(normalize(file, out + ".bad", "Wrong").status, 0);
    } finally {
      rmSync(dir, { recursive: true });
    }
  });
}

test("binds the snapshot cutoff and key fingerprint without printing them or reading a signing key", () => {
  const dir = mkdtempSync(join(tmpdir(), "legacy-links-"));
  try {
    const file = join(dir, "input");
    const db = new DatabaseSync(file);
    db.exec(ddl);
    db.exec("ALTER TABLE users ADD COLUMN created_at TEXT; UPDATE users SET created_at='2026-01-01T00:00:00Z', sub_revoked_at='2026-01-02T00:00:00Z'");
    db.close();
    const out = join(dir, "out.json");
    const digest = randomBytes(32).toString("hex");
    const cutoff = "2026-01-03T00:00:00Z";
    const run = (...args) => spawnSync(process.execPath, [script, file, out, "SQLite", "5.6.0", ...args], { encoding: "utf8" });
    assert.notEqual(run(cutoff).status, 0);
    assert.notEqual(run(cutoff, "bad").status, 0);
    const result = run(cutoff, digest);
    assert.equal(result.status, 0);
    assert.ok(!result.stdout.includes(digest));
    const input = JSON.parse(readFileSync(out));
    assert.deepEqual(input.legacy_subscriptions, { issued_through: cutoff, key_sha256: digest });
    assert.equal(input.users[0].sub_revoked_at, "2026-01-02T00:00:00Z");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
