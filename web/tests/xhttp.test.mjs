import { test } from "node:test";
import assert from "node:assert/strict";
import {
  readXhttp, writeXhttp, tuningError, readSecurity, writeSecurity, securityError,
  maskPreview, restorePreview, maskToml,
} from "../src/lib/xhttp.ts";

const upload = {
  type: "xhttp", mode: "stream-up", path: "/api/v3/stream",
  xmux: { maxConnections: 1, cMaxReuseTimes: "64-128", hMaxRequestTimes: "600-900", hMaxReusableSecs: "1200-2400" },
  xPaddingBytes: "150-900",
};
const download = {
  server: "192.0.2.12", server_name: "down.example.org", port: 8443,
  path: "/cdn/pull", host: "images.example.org", xPaddingBytes: "128-512",
  xmux: { maxConcurrency: "4-8", cMaxReuseTimes: "32-64", hMaxRequestTimes: "400-700", hMaxReusableSecs: "900-1800" },
};
const pair = { upload: "node-a", download: "node-b" };
const transport = { ...upload, node_pair: pair, download_settings: download };
const identity = {
  security: "reality", enabled: true, server_name: "down.example.org", server_names: ["down.example.org", "alt.example.org"],
  fingerprint: "safari", spider_x: "/down", dest: "down.example.org:443", short_ids: ["0102", "0304"],
  public_key: "publicB", private_key: "secretB",
};
const shared = { server: download.server, server_name: download.server_name };
const base = { type: "xhttp", mode: upload.mode, path: upload.path };

test("each leg keeps its own port, path, host, XMUX and padding", () => {
  const fields = readXhttp(transport);
  assert.deepEqual(writeXhttp(fields, base, shared, pair), transport);
  fields.upload.maxConnections = "2";
  fields.download.hMaxReusableSecs = "40";
  const edited = writeXhttp(fields, base, shared, pair);
  assert.equal(edited.xmux.maxConnections, 2);
  assert.equal(edited.download_settings.xmux.hMaxReusableSecs, 40);
  assert.equal(edited.xmux.hMaxReusableSecs, "1200-2400");
  assert.equal(edited.download_settings.xmux.maxConnections, undefined);
  assert.equal(transport.xmux.maxConnections, 1);
});

test("one listener shares path and port, split off removes the download entirely", () => {
  const fields = readXhttp(transport);
  const single = writeXhttp(fields, base, shared);
  assert.equal(single.node_pair, undefined);
  assert.equal(single.download_settings.path, undefined);
  assert.equal(single.download_settings.port, undefined);
  assert.equal(single.download_settings.host, download.host);
  assert.deepEqual(single.download_settings.xmux, download.xmux);
  assert.deepEqual(writeXhttp(fields, base), upload);
});

test("legacy profiles preserve implicit defaults, extra tuning and unknown keys", () => {
  const legacy = {
    ...base, node_pair: pair, download_settings: { server: download.server },
    extra: { xmux: { maxConcurrency: "8", hKeepAlivePeriod: 22 }, xPaddingBytes: "40-900", other: true },
    headers: { Accept: "*/*" },
  };
  const fields = readXhttp(legacy);
  assert.equal(fields.upload.maxConcurrency, "8");
  assert.deepEqual(writeXhttp(fields, base, legacy.download_settings, pair), legacy);
  fields.upload.maxConcurrency = "";
  fields.upload.xPaddingBytes = "";
  const edited = writeXhttp(fields, base, legacy.download_settings, pair);
  assert.deepEqual(edited.extra, { xmux: { hKeepAlivePeriod: 22 }, other: true });
  assert.equal(edited.xmux, undefined);
  assert.equal(edited.download_settings.xmux, undefined);
});

test("ordered ranges respect bounds and connection/concurrency limits are exclusive per leg", () => {
  const { upload, download } = readXhttp(transport);
  assert.equal(tuningError(upload), null);
  assert.equal(tuningError(download), null);
  for (const bad of ["1.2", "2-1", "-1", "1-2-3", "0x4", "2147483648", "2e4"]) {
    assert.ok(tuningError({ ...download, cMaxReuseTimes: bad }));
  }
  assert.ok(tuningError({ ...upload, maxConcurrency: "4-8" }));
  assert.equal(tuningError({ ...upload, maxConcurrency: "0" }), null);
  for (const bad of ["0", "1-4097", "4096-120", "-2"]) assert.ok(tuningError({ ...upload, xPaddingBytes: bad }));
  assert.equal(tuningError({ ...upload, xPaddingBytes: "1-4096" }), null);
});

test("a separate REALITY identity has its own SNI and is omitted when disabled", () => {
  const tls = { ...identity, private_key: "secretA", public_key: "publicA", download: identity, custom: true };
  const up = readSecurity(tls);
  const down = readSecurity(tls.download);
  assert.deepEqual(writeSecurity(up, down), tls);
  down.sni = "new.example.org, alt.example.org";
  const edited = writeSecurity(up, down);
  assert.equal(edited.download.server_name, "new.example.org");
  assert.equal(edited.server_name, identity.server_name);
  assert.equal(edited.download.private_key, "secretB");
  assert.equal(writeSecurity(up).download, undefined);
  assert.ok(!JSON.stringify(writeSecurity(up)).includes("secretB"));
  assert.ok(securityError({ ...down, shortId: "x" }));
  assert.ok(securityError({ ...down, privateKey: "" }));
  assert.equal(securityError(down), null);
});

test("switching security drops old key material and validates TLS independently", () => {
  const tls = { security: "tls", enabled: true, server_name: "tls.example.org", alpn: ["h2"], fingerprint: "chrome", certificate_path: "/path/cert.pem", key_path: "/path/key.pem" };
  const down = readSecurity(tls);
  assert.deepEqual(writeSecurity(readSecurity(identity), down).download, tls);
  assert.equal(securityError(down), null);
  for (const change of [{ alpn: "h3" }, { allowInsecure: true }, { keyPath: "" }, { sni: "" }]) {
    assert.ok(securityError({ ...down, ...change }));
  }
  const reality = readSecurity(identity);
  assert.equal(writeSecurity({ ...reality, security: "tls" }).private_key, undefined);
});

test("preview masks both private keys while edits keep the real keys in their original place", () => {
  const tls = { ...identity, private_key: "secretA", download: identity };
  const original = { streamSettings: { tls }, settings: { password: "sensitive" } };
  const visible = maskPreview(original);
  assert.doesNotMatch(JSON.stringify(visible), /secretA|secretB|sensitive/);
  visible.streamSettings.tls.download.dest = "changed.example.org:443";
  const restored = restorePreview(visible, original);
  assert.equal(restored.streamSettings.tls.private_key, "secretA");
  assert.equal(restored.streamSettings.tls.download.private_key, "secretB");
  assert.equal(restored.streamSettings.tls.download.dest, "changed.example.org:443");
  assert.doesNotMatch(maskToml('private_key = "secretA"\n  private_key = "secretB"'), /secretA|secretB/);
});

test("snake case names are edited as one field without leaving stale aliases", () => {
  const legacy = {
    ...base, extra: { x_padding_bytes: "20-30", xmux: { h_max_reusable_secs: 6, max_concurrency: "1-4" } },
    download_settings: { ...shared, xmux: { max_connections: 3 }, x_padding_bytes: "2-42" },
  };
  const fields = readXhttp(legacy);
  assert.equal(fields.upload.maxConcurrency, "1-4");
  assert.equal(fields.download.xPaddingBytes, "2-42");
  fields.upload.hMaxReusableSecs = "3-9";
  fields.download.maxConnections = "1";
  const result = writeXhttp(fields, base, shared);
  assert.deepEqual(result.extra.xmux, { maxConcurrency: "1-4", hMaxReusableSecs: "3-9" });
  assert.deepEqual(result.download_settings.xmux, { maxConnections: 1 });
  assert.equal(result.download_settings.x_padding_bytes, undefined);
  assert.equal(result.download_settings.xPaddingBytes, "2-42");
  assert.equal(result.extra.x_padding_bytes, undefined);
  assert.equal(result.extra.xPaddingBytes, "20-30");
  assert.ok(tuningError({ ...fields.upload, cMaxReuseTimes: "0-1" }));
});

test("the engineering example fills blank controls and respects existing limits", async () => {
  const xhttp = await import("../src/lib/xhttp.ts");
  const draft = readXhttp({type: "xhttp", download_settings: shared});
  const full = xhttp.fillSplitExample(draft);
  const output = writeXhttp(full, base, shared, pair);
  assert.deepEqual(output.xmux, upload.xmux);
  assert.deepEqual(output.download_settings.xmux, download.xmux);
  assert.equal(output.download_settings.xPaddingBytes, "150-900");
  assert.equal(output.xPaddingBytes, "150-900");
  draft.download.maxConnections = "2";
  draft.upload.xPaddingBytes = "256";
  draft.upload.maxConcurrency = "8";
  const edited = xhttp.fillSplitExample(draft);
  assert.equal(edited.upload.maxConnections, "");
  assert.equal(edited.download.maxConcurrency, "");
  assert.equal(edited.upload.xPaddingBytes, "256");
  assert.equal(edited.download.maxConnections, "2");
});

test("adaptive limits are independent, portable and leave padding and identity intact", async () => {
  const { adaptiveXmux } = await import("../src/lib/xhttp.ts");
  const original = readXhttp(transport);
  const a = adaptiveXmux(original, "upload");
  assert.deepEqual(a.download, original.download);
  assert.deepEqual(writeXhttp(original, base, shared, pair), transport);
  const b = adaptiveXmux(a, "download");
  const edited = writeXhttp(b, base, shared, pair);
  for (const [result, prior] of [[edited, upload], [edited.download_settings, download]]) {
    assert.equal(result.path, prior.path);
    assert.equal(result.xPaddingBytes, prior.xPaddingBytes);
    assert.deepEqual(result.xmux, {
      maxConcurrency: 2, cMaxReuseTimes: "8-16", hMaxReusableSecs: "60-180",
      hMaxRequestTimes: prior.xmux.hMaxRequestTimes,
    });
  }
});

test("adaptive API preset expands per leg and remains editable", () => {
  const ib = { ...transport, xmux: "adaptive", download_settings: { ...download, xmux: "adaptive" } };
  const draft = readXhttp(ib);
  assert.equal(draft.upload.maxConcurrency, "2");
  assert.equal(draft.download.cMaxReuseTimes, "8-16");
  assert.deepEqual(writeXhttp(draft, base, shared, pair), ib);
  draft.download.maxConcurrency = "3";
  const updated = writeXhttp(draft, base, shared, pair);
  assert.equal(updated.xmux, "adaptive");
  assert.equal(updated.download_settings.xmux.maxConcurrency, 3);
  assert.equal(updated.download_settings.xmux.hMaxReusableSecs, "60-180");
});
