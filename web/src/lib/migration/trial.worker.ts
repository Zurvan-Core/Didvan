import wasm from "sql.js/dist/sql-wasm-browser.wasm?url";
import { maxFile } from "./archive.ts";
import { prepareTrial, type Trial } from "./trial.ts";

const scripts = import.meta.glob<string>("../../../../crates/didvan-db/migrations/*.sql", {
  query: "?raw",
  import: "default",
  eager: true,
});
const migrations = Object.keys(scripts)
  .sort()
  .map((key) => scripts[key]);
let trial: Trial | undefined;
type Request =
  | { action: "prepare"; file: File; fileSha256: string; rules: string }
  | { action: "step" | "rollback" };

self.onmessage = async ({ data }: MessageEvent<Request>) => {
  try {
    if (data.action === "prepare") {
      if (trial || data.file.size > maxFile || !migrations.length) throw new Error("invalid");
      trial = await prepareTrial(new Uint8Array(await data.file.arrayBuffer()), data, migrations, wasm);
      self.postMessage({ plan: trial.plan });
      return;
    }
    if (!trial) throw new Error("stale");
    if (data.action === "rollback") self.postMessage({ progress: trial.rollback(), rolledBack: true });
    else if (data.action === "step") self.postMessage({ progress: trial.step() });
  } catch (error) {
    const code = error instanceof Error ? error.message : "";
    self.postMessage({ error: ["empty", "stale", "mismatch", "write"].includes(code) ? code : "invalid" });
  }
};
