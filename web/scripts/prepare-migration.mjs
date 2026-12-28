import { open, readFile, stat } from "node:fs/promises";
import { inspect } from "../src/lib/migration/preview.ts";
import { maxFile } from "../src/lib/migration/archive.ts";

const numbers = new Set([
  "id",
  "admin_id",
  "port",
  "api_port",
  "node_id",
  "user_id",
  "groups_id",
  "group_id",
  "inbound_id",
  "used_traffic",
  "raw_used",
  "data_limit",
  "on_hold_expire_duration",
  "priority",
]);
function normalize(row) {
  for (const [key, value] of Object.entries(row)) {
    if (value === null) continue;
    if (numbers.has(key)) {
      if (
        !["string", "number"].includes(typeof value) ||
        !/^(0|[1-9]\d*)$/.test(String(value)) ||
        !Number.isSafeInteger(Number(value))
      )
        throw new Error();
      row[key] = Number(value);
    } else if (key === "proxy_settings" || key === "profile") {
      if (typeof value === "string") row[key] = JSON.parse(value);
    } else if (key === "is_disabled") {
      if ([false, 0, "0", "f", "false"].includes(value)) row[key] = false;
      else if ([true, 1, "1", "t", "true"].includes(value)) row[key] = true;
      else throw new Error();
    }
  }
}

async function prepare() {
  const [input, output, engine, version, ...links] = process.argv.slice(2);
  const [cutoff, fingerprint] = links;
  if (links.length && (
    links.length !== 2 ||
    !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/.test(cutoff) ||
    !Number.isFinite(Date.parse(cutoff)) ||
    !/^[a-f0-9]{64}$/.test(fingerprint)
  )) throw new Error();
  if (
    !input ||
    !output ||
    version !== "5.6.0" ||
    !["SQLite", "MySQL", "MariaDB", "PostgreSQL"].includes(engine)
  )
    throw new Error();
  const info = await stat(input);
  if (!info.isFile() || info.size > maxFile) throw new Error();
  const { tables, report } = await inspect(Uint8Array.from(await readFile(input)));
  if (report.payload === "json" || report.panel !== "compatible" || tables.unrecognized?.length)
    throw new Error();
  if (report.engine !== "unknown" && report.engine !== engine) throw new Error();
  if (tables.alembic_version && (!report.schema || tables.alembic_version.length !== 1)) throw new Error();
  delete tables.alembic_version;
  for (const rows of Object.values(tables)) for (const row of rows) normalize(row);
  const meta = {
    source_panel: "PasarGuard",
    engine,
    schema_version: version,
    original_sha256: report.fileSha256,
  };
  const inputData = { ...meta, ...tables };
  if (links.length) {
    inputData.legacy_subscriptions = { issued_through: cutoff, key_sha256: fingerprint };
  }
  const text = JSON.stringify(inputData);
  const file = await open(output, "wx", 0o600);
  try {
    await file.writeFile(text);
    await file.sync();
  } finally {
    await file.close();
  }
  console.log(JSON.stringify({ ...meta, users: tables.users.length, revision: report.schema }));
}

try {
  await prepare();
} catch {
  console.error("Could not prepare input. Check format, source version, engine and unused output path.");
  process.exitCode = 1;
}
