type Json = Record<string, unknown>;

function object(value: unknown): Json {
  return value && typeof value === "object" && !Array.isArray(value) ? value as Json : {};
}

function text(value: unknown, fallback = ""): string {
  return typeof value === "string" || typeof value === "number" ? String(value) : fallback;
}

function list(value: string): string[] {
  return value.split(",").map((s) => s.trim()).filter(Boolean);
}

function omit(source: Json, keys: string[]): Json {
  return Object.fromEntries(Object.entries(source).filter(([key]) => !keys.includes(key)));
}

export const xmuxKeys = [
  "maxConnections", "maxConcurrency", "cMaxReuseTimes", "hMaxRequestTimes", "hMaxReusableSecs",
] as const;

export type Tuning = Record<typeof xmuxKeys[number] | "xPaddingBytes", string>;

function snakeCase(name: string) {
  return name.replace(/[A-Z]/g, (letter) => "_" + letter.toLowerCase());
}

const adaptiveLimits = {
  maxConnections: "", maxConcurrency: "2", cMaxReuseTimes: "8-16", hMaxReusableSecs: "60-180",
};

export function adaptiveXmux(draft: XhttpDraft, side: "upload" | "download"): XhttpDraft {
  return { ...draft, [side]: { ...draft[side], ...adaptiveLimits } };
}

function readTuning(source: Json): Tuning {
  const extra = object(source.extra);
  const raw = source.xmux ?? extra.xmux;
  const mux: Json = raw === "adaptive" ? adaptiveLimits : object(raw);
  const fields = {} as Tuning;
  for (const key of xmuxKeys) fields[key] = text(mux[key] ?? mux[snakeCase(key)]);
  fields.xPaddingBytes = text(source.xPaddingBytes ?? source.x_padding_bytes ?? extra.xPaddingBytes ?? extra.x_padding_bytes);
  return fields;
}

function updateTuning(source: Json, fields: Tuning): Json {
  const output = { ...source };
  const extra = { ...object(source.extra) };
  const muxOwner = source.xmux == null && extra.xmux != null ? extra : output;
  const mux = { ...object(muxOwner.xmux) };
  const paddingOwner = (source.xPaddingBytes ?? source.x_padding_bytes) == null
    && (extra.xPaddingBytes ?? extra.x_padding_bytes) != null ? extra : output;
  delete paddingOwner.x_padding_bytes;
  const padding = fields.xPaddingBytes.trim();
  if (padding) paddingOwner.xPaddingBytes = padding;
  else delete paddingOwner.xPaddingBytes;
  for (const key of xmuxKeys) {
    delete mux[snakeCase(key)];
    const raw = fields[key].trim();
    if (!raw) delete mux[key];
    else if (raw !== text(mux[key])) mux[key] = /^\d+$/.test(raw) ? Number(raw) : raw;
  }
  const keepPreset = muxOwner.xmux === "adaptive"
    && xmuxKeys.every((key) => fields[key].trim() === text(object(adaptiveLimits)[key]));
  if (Object.keys(mux).length) muxOwner.xmux = keepPreset ? "adaptive" : mux;
  else delete muxOwner.xmux;
  if (Object.keys(extra).length) output.extra = extra;
  else delete output.extra;
  return output;
}

export function readXhttp(transport: Json = {}) {
  const original = transport.type === "xhttp" ? transport : {};
  const down = object(original.download_settings);
  return {
    original,
    port: text(down.port),
    host: text(down.host),
    path: text(down.path),
    upload: readTuning(original),
    download: readTuning(down),
  };
}

export type XhttpDraft = ReturnType<typeof readXhttp>;

export const splitExamples: Record<"upload" | "download", Tuning> = {
  upload: {
    xPaddingBytes: "150-900", maxConnections: "1", maxConcurrency: "",
    cMaxReuseTimes: "64-128", hMaxRequestTimes: "600-900", hMaxReusableSecs: "1200-2400",
  },
  download: {
    xPaddingBytes: "150-900", maxConnections: "", maxConcurrency: "4-8",
    cMaxReuseTimes: "32-64", hMaxRequestTimes: "400-700", hMaxReusableSecs: "900-1800",
  },
};

export function fillSplitExample(draft: XhttpDraft): XhttpDraft {
  const fill = (side: keyof typeof splitExamples) => {
    const fields = { ...draft[side] };
    const example = splitExamples[side];
    const capped = fields.maxConcurrency.trim() || fields.maxConnections.trim();
    for (const key of Object.keys(example) as (keyof Tuning)[]) {
      if (capped && (key === "maxConnections" || key === "maxConcurrency")) continue;
      if (!fields[key].trim()) fields[key] = example[key];
    }
    return fields;
  };
  return { ...draft, upload: fill("upload"), download: fill("download") };
}

export function writeXhttp(
  draft: XhttpDraft,
  base: Json,
  endpoint?: { server: string; server_name?: string },
  pair?: { upload: string; download: string },
): Json {
  const rest = omit(draft.original, [
    "node_pair", "download_settings", "type", "host", "path", "mode", "accept_proxy_protocol",
    "sc_max_each_post_bytes",
  ]);
  const output = updateTuning({ ...rest, ...base }, draft.upload);
  if (!endpoint) return output;
  delete output.mux;
  const down = omit(object(draft.original.download_settings), ["server", "server_name", "port", "host", "path"]);
  if (pair) {
    output.node_pair = pair;
    if (draft.port.trim()) down.port = Number(draft.port);
    if (draft.path.trim()) down.path = draft.path.trim();
  }
  if (draft.host.trim()) down.host = draft.host.trim();
  output.download_settings = updateTuning({ ...down, ...endpoint }, draft.download);
  return output;
}

function validRange(value: string, min: number, max: number): boolean {
  const input = value.trim();
  if (!input) return true;
  if (!/^\d+(-\d+)?$/.test(input)) return false;
  const [start, end = start] = input.split("-").map(Number);
  return start >= min && end >= start && end <= max && (start > 0 || end === 0);
}

export function tuningError(fields: Tuning): string | null {
  if (!validRange(fields.xPaddingBytes, 1, 4096)) {
    return "Use 1–4096 bytes for padding, as a number or an ascending range.";
  }
  if (xmuxKeys.some((key) => !validRange(fields[key], 0, 2147483647))) {
    return "Use a whole number or an ascending range from 0 to 2147483647 for XMUX.";
  }
  if ([fields.maxConnections, fields.maxConcurrency].every((value) => /[1-9]/.test(value))) {
    return "Set either maximum connections or maximum concurrency. Leave the other blank or set it to 0.";
  }
  return null;
}

export type SecurityMode = "none" | "tls" | "reality";

export function readSecurity(value?: unknown) {
  const tls = object(value);
  const security: SecurityMode = tls.security === "reality" || typeof tls.public_key === "string"
    ? "reality"
    : tls.security === "tls" || tls.enabled ? "tls" : "none";
  const names = Array.isArray(tls.server_names) ? tls.server_names.join(",") : text(tls.server_names);
  return {
    security,
    sni: names || text(tls.server_name),
    dest: text(tls.dest, "www.cloudflare.com:443"),
    fingerprint: text(tls.fingerprint, "chrome"),
    privateKey: text(tls.private_key),
    publicKey: text(tls.public_key),
    shortId: Array.isArray(tls.short_ids) ? tls.short_ids.join(",") : text(tls.short_ids ?? tls.short_id),
    spiderX: text(tls.spider_x, "/"),
    certPath: text(tls.certificate_path),
    keyPath: text(tls.key_path),
    alpn: Array.isArray(tls.alpn) ? tls.alpn.join(",") : text(tls.alpn, "h2,http/1.1"),
    allowInsecure: Boolean(tls.allow_insecure),
    echEnabled: Boolean(tls.ech),
    extra: omit(tls, [
      "download", "enabled", "security", "server_name", "server_names", "dest", "fingerprint",
      "private_key", "public_key", "short_id", "short_ids", "spider_x", "certificate_path",
      "key_path", "alpn", "allow_insecure", "ech",
    ]),
  };
}

export type SecurityDraft = ReturnType<typeof readSecurity>;

export function writeSecurity(fields: SecurityDraft, download?: SecurityDraft): Json {
  const { security } = fields;
  const tls: Json = { ...fields.extra, security, enabled: security !== "none" };
  const names = list(fields.sni);
  if (security !== "none") {
    tls.fingerprint = fields.fingerprint;
    if (names.length) tls.server_name = names[0];
    if (names.length > 1 || security === "reality") tls.server_names = names;
  }
  if (security === "reality") {
    tls.dest = fields.dest.trim() || "www.cloudflare.com:443";
    tls.server_name ??= "www.cloudflare.com";
    tls.private_key = fields.privateKey.trim();
    tls.public_key = fields.publicKey.trim();
    tls.short_ids = list(fields.shortId);
    tls.spider_x = fields.spiderX.trim() || "/";
  } else if (security === "tls") {
    if (fields.certPath.trim()) tls.certificate_path = fields.certPath.trim();
    if (fields.keyPath.trim()) tls.key_path = fields.keyPath.trim();
    const alpn = list(fields.alpn);
    if (alpn.length) tls.alpn = alpn;
    if (fields.allowInsecure) tls.allow_insecure = true;
    if (fields.echEnabled) tls.ech = true;
  }
  if (download) tls.download = writeSecurity(download);
  return tls;
}

export function securityError(fields: SecurityDraft): string | null {
  if (fields.security === "none" || !list(fields.sni).length || (fields.security === "tls" && fields.allowInsecure)) {
    return "Split-IP requires verified TLS or REALITY and a server name.";
  }
  if (fields.security === "tls") {
    const alpn = list(fields.alpn);
    if (!fields.certPath.trim() || !fields.keyPath.trim()
      || (alpn.length && alpn[0] !== "h2") || alpn.some((v) => !["h2", "http/1.1"].includes(v))) {
      return "Set certificate and private key paths and put h2 first in ALPN.";
    }
  } else {
    if (!fields.privateKey.trim() || !fields.publicKey.trim()) {
      return "REALITY requires a private key and a public key. Generate a keypair on the Security tab.";
    }
    const ids = list(fields.shortId);
    if (!ids.length || ids.some((id) => !/^(?:[0-9a-f]{2}){1,8}$/i.test(id))) {
      return "Enter a short ID with an even number of hex digits, up to 16.";
    }
  }
  return null;
}

const mask = "••••••••";
const sensitiveKey = /^(?:private_?key|password|obfs_password|auth_str|token|mkey|decryption|mldsa65_?seed)$/i;

export function maskPreview(value: Json): Json {
  return JSON.parse(JSON.stringify(value, (key, data) =>
    sensitiveKey.test(key) && data && data !== "none" ? mask : data,
  ));
}

export function restorePreview(draft: Json, original: Json): Json {
  return Object.fromEntries(Object.entries(draft).map(([key, data]) => {
    if (sensitiveKey.test(key) && data === mask) return [key, original[key]];
    if (data && typeof data === "object" && !Array.isArray(data)) {
      return [key, restorePreview(object(data), object(original[key]))];
    }
    return [key, data];
  }));
}

export function maskToml(toml: string): string {
  return toml.replace(/^([ \t]*([\w]+)[ \t]*=[ \t]*).*$/gm, (line, prefix, key) =>
    sensitiveKey.test(key) ? prefix + '"' + mask + '"' : line,
  );
}
