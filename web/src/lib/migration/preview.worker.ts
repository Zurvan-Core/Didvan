import wasm from "sql.js/dist/sql-wasm-browser.wasm?url";
import { maxFile } from "./archive.ts";
import { preview } from "./preview.ts";

self.onmessage = async ({ data }: MessageEvent<File>) => {
  if (data.size > maxFile) return self.postMessage({ error: "limit" });
  if (!crypto.subtle) return self.postMessage({ error: "context" });
  try {
    const report = await preview(new Uint8Array(await data.arrayBuffer()), wasm);
    self.postMessage({ report });
  } catch (error) {
    const code = error instanceof Error ? error.message : "";
    self.postMessage({ error: ["limit", "unsupported", "archive", "wal"].includes(code) ? code : "invalid" });
  }
};
