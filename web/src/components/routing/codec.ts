import type { OutboundRecord, RoutingRuleRecord } from "@/lib/api";
import type { Locale } from "@/lib/i18n";

export type OutboundProtocol =
  | "direct"
  | "block"
  | "wireguard"
  | "vless"
  | "hysteria2"
  | "selector"
  | "urltest"
  | "fallback"
  | "load_balancer";

export interface ParsedRuleMatch {
  inbound: string[];
  domainSuffix: string[];
  domainKeyword: string[];
  domains: string[];
  ipCidr: string[];
  ruleSets: string[];
  protocols: string[];
  ports: string[];
  extra: Record<string, unknown>;
}

export interface ParsedOutboundSettings {
  detour: string;
  address: string;
  port: string;
  uuid: string;
  password: string;
  security: string;
  sni: string;
  fingerprint: string;
  publicKey: string;
  shortId: string;
  transport: string;
  wsPath: string;
  obfs: string;
  obfsPassword: string;
  wgEndpoint: string;
  wgPrivateKey: string;
  wgPeerPublicKey: string;
  wgLocalAddress: string;
  wgMtu: string;
  wgReserved: string;
  groupMembers: string[];
  probeUrl: string;
  probeInterval: string;
  extra: Record<string, unknown>;
}

export interface RulePreset {
  id: string;
  labelFa: string;
  labelEn: string;
  nameFa: string;
  nameEn: string;
  outboundTag: string;
  match: Omit<ParsedRuleMatch, "inbound" | "extra">;
}

export const SAMPLE_VLESS_URI =
  "vless://7c1b3e9a-2d4f-4a6b-9c8e-1f2a3b4c5d6e@185.214.68.14:443?encryption=none&security=reality&sni=www.cloudflare.com&fp=chrome&pbk=4mJ8kP2rT9vW1xY6zA3bC5dE7fG0hI2jK4lM6nO8pQs&sid=a1b2c3d4&type=tcp#de-fra-reality-exit";

export const SAMPLE_HY2_URI =
  "hy2://DidvanHy2Pass9842@65.109.44.19:8443?sni=edge.example.net&obfs=salamander&obfs-password=SalamanderKey77#fi-hel-hy2-fast";

export const AVAILABLE_PROTOCOLS = ["bittorrent", "http", "tls", "quic", "dns"];

export const RULE_PRESETS: RulePreset[] = [
  {
    id: "ssrf-private",
    labelFa: "بستن IP خصوصی / SSRF",
    labelEn: "Block Private IP / SSRF",
    nameFa: "بستن شبکه‌های خصوصی و SSRF",
    nameEn: "Private LAN & SSRF Guard",
    outboundTag: "block",
    match: {
      domainSuffix: [],
      domainKeyword: [],
      domains: [],
      ipCidr: ["10.0.0.0/8", "127.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16"],
      ruleSets: [],
      protocols: [],
      ports: [],
    },
  },
  {
    id: "ads-block",
    labelFa: "مسدودسازی تبلیغات",
    labelEn: "Block Ads & Trackers",
    nameFa: "مسدودسازی تبلیغات و ردیاب‌ها",
    nameEn: "Block Ads & Trackers",
    outboundTag: "block",
    match: {
      domainSuffix: [],
      domainKeyword: [],
      domains: [],
      ipCidr: [],
      ruleSets: ["geosite-category-ads-all"],
      protocols: [],
      ports: [],
    },
  },
  {
    id: "bittorrent-block",
    labelFa: "بستن BitTorrent",
    labelEn: "Block BitTorrent",
    nameFa: "مسدودسازی BitTorrent و P2P",
    nameEn: "Block BitTorrent / P2P",
    outboundTag: "block",
    match: {
      domainSuffix: [],
      domainKeyword: [],
      domains: [],
      ipCidr: [],
      ruleSets: [],
      protocols: ["bittorrent"],
      ports: [],
    },
  },
  {
    id: "iran-direct",
    labelFa: "سایت‌های ایران مستقیم",
    labelEn: "Iran Sites Direct",
    nameFa: "سایت‌ها و IP ایران مستقیم",
    nameEn: "Iran Domestic Direct",
    outboundTag: "direct",
    match: {
      domainSuffix: [".ir"],
      domainKeyword: [],
      domains: [],
      ipCidr: [],
      ruleSets: ["geosite-ir", "geoip-ir"],
      protocols: [],
      ports: [],
    },
  },
  {
    id: "openai-warp",
    labelFa: "OpenAI ← WARP",
    labelEn: "OpenAI → WARP",
    nameFa: "OpenAI و سرویس‌های AI از WARP",
    nameEn: "OpenAI & AI via WARP",
    outboundTag: "warp-cf",
    match: {
      domainSuffix: [],
      domainKeyword: [],
      domains: ["chatgpt.com", "openai.com", "claude.ai"],
      ipCidr: [],
      ruleSets: ["geosite-openai"],
      protocols: [],
      ports: [],
    },
  },
];

export function bi(locale: Locale, faText: string, enText: string): string {
  return locale === "fa" ? faText : enText;
}

export function isGroupProtocol(protocol: string): boolean {
  return (
    protocol === "selector" ||
    protocol === "urltest" ||
    protocol === "fallback" ||
    protocol === "load_balancer"
  );
}

export function formatProtocolLabel(protocol: string): string {
  switch (protocol) {
    case "direct":
      return "Direct";
    case "block":
      return "Block";
    case "wireguard":
      return "WireGuard / WARP";
    case "vless":
      return "VLESS";
    case "hysteria2":
      return "Hysteria 2";
    case "selector":
      return "Selector Group";
    case "urltest":
      return "URLTest Group";
    case "fallback":
      return "Fallback Group";
    case "load_balancer":
      return "Load Balancer";
    default:
      return protocol
        .replace(/[_-]+/g, " ")
        .replace(/\b\w/g, (ch) => ch.toUpperCase());
  }
}

export function getOutboundTone(
  outboundTag: string,
  outbounds: OutboundRecord[],
): "blue" | "grey" | "orange" {
  const ob = outbounds.find((item) => item.tag === outboundTag);
  if (ob?.protocol === "block" || outboundTag === "block") return "orange";
  if (ob?.protocol === "direct" || outboundTag === "direct") return "grey";
  return "blue";
}

function asStringArray(value: unknown): string[] {
  if (Array.isArray(value)) {
    return value
      .map((item) => (typeof item === "string" || typeof item === "number" ? String(item).trim() : ""))
      .filter(Boolean);
  }
  if (typeof value === "string" && value.trim()) {
    return value
      .split(",")
      .map((item) => item.trim())
      .filter(Boolean);
  }
  return [];
}

function safeJsonObject(raw: string): Record<string, unknown> {
  try {
    const parsed: unknown = JSON.parse(raw || "{}");
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
    return {};
  } catch {
    return {};
  }
}

export function createEmptyRuleMatch(): ParsedRuleMatch {
  return {
    inbound: [],
    domainSuffix: [],
    domainKeyword: [],
    domains: [],
    ipCidr: [],
    ruleSets: [],
    protocols: [],
    ports: [],
    extra: {},
  };
}

export function parseRuleMatch(matchJson: string): ParsedRuleMatch {
  const obj = safeJsonObject(matchJson);
  const known = new Set([
    "inbound",
    "domain_suffix",
    "domain_keyword",
    "domain",
    "ip_cidr",
    "rule_set",
    "protocol",
    "port",
  ]);
  const extra: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(obj)) {
    if (!known.has(key)) extra[key] = value;
  }
  return {
    inbound: asStringArray(obj.inbound),
    domainSuffix: asStringArray(obj.domain_suffix),
    domainKeyword: asStringArray(obj.domain_keyword),
    domains: asStringArray(obj.domain),
    ipCidr: asStringArray(obj.ip_cidr),
    ruleSets: asStringArray(obj.rule_set),
    protocols: asStringArray(obj.protocol),
    ports: asStringArray(obj.port),
    extra,
  };
}

export function serializeRuleMatch(match: ParsedRuleMatch): string {
  const out: Record<string, unknown> = { ...match.extra };
  if (match.inbound.length > 0) out.inbound = match.inbound;
  if (match.domainSuffix.length > 0) out.domain_suffix = match.domainSuffix;
  if (match.domainKeyword.length > 0) out.domain_keyword = match.domainKeyword;
  if (match.domains.length > 0) out.domain = match.domains;
  if (match.ipCidr.length > 0) out.ip_cidr = match.ipCidr;
  if (match.ruleSets.length > 0) out.rule_set = match.ruleSets;
  if (match.protocols.length > 0) out.protocol = match.protocols;
  if (match.ports.length > 0) {
    out.port = match.ports.map((p) => {
      const n = Number.parseInt(p, 10);
      return Number.isFinite(n) && String(n) === p.trim() ? n : p.trim();
    });
  }
  return JSON.stringify(out);
}

export function ruleHasMatchConditions(match: ParsedRuleMatch): boolean {
  return (
    match.domainSuffix.length > 0 ||
    match.domainKeyword.length > 0 ||
    match.domains.length > 0 ||
    match.ipCidr.length > 0 ||
    match.ruleSets.length > 0 ||
    match.protocols.length > 0 ||
    match.ports.length > 0
  );
}

export function createEmptyOutboundSettings(): ParsedOutboundSettings {
  return {
    detour: "",
    address: "",
    port: "",
    uuid: "",
    password: "",
    security: "reality",
    sni: "",
    fingerprint: "chrome",
    publicKey: "",
    shortId: "",
    transport: "tcp",
    wsPath: "",
    obfs: "none",
    obfsPassword: "",
    wgEndpoint: "engage.cloudflareclient.com:2408",
    wgPrivateKey: "",
    wgPeerPublicKey: "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=",
    wgLocalAddress: "172.16.0.2/32",
    wgMtu: "1280",
    wgReserved: "0, 0, 0",
    groupMembers: [],
    probeUrl: "https://cp.cloudflare.com/generate_204",
    probeInterval: "3m",
    extra: {},
  };
}

export function parseOutboundSettings(settingsJson: string): ParsedOutboundSettings {
  const obj = safeJsonObject(settingsJson);
  const tls =
    obj.tls && typeof obj.tls === "object" && !Array.isArray(obj.tls)
      ? (obj.tls as Record<string, unknown>)
      : {};
  const reality =
    tls.reality && typeof tls.reality === "object" && !Array.isArray(tls.reality)
      ? (tls.reality as Record<string, unknown>)
      : {};
  const transport =
    obj.transport && typeof obj.transport === "object" && !Array.isArray(obj.transport)
      ? (obj.transport as Record<string, unknown>)
      : {};
  const obfs =
    obj.obfs && typeof obj.obfs === "object" && !Array.isArray(obj.obfs)
      ? (obj.obfs as Record<string, unknown>)
      : {};

  const known = new Set([
    "detour",
    "server",
    "server_port",
    "uuid",
    "password",
    "tls",
    "transport",
    "obfs",
    "endpoint",
    "private_key",
    "peer_public_key",
    "local_address",
    "mtu",
    "reserved",
    "outbounds",
    "url",
    "interval",
  ]);
  const extra: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(obj)) {
    if (!known.has(key)) extra[key] = value;
  }

  const security = reality.enabled
    ? "reality"
    : tls.enabled
      ? "tls"
      : "none";

  const reservedArr = Array.isArray(obj.reserved)
    ? obj.reserved.map((v) => String(v)).join(", ")
    : typeof obj.reserved === "string"
      ? obj.reserved
      : "0, 0, 0";

  return {
    detour: typeof obj.detour === "string" ? obj.detour : "",
    address: typeof obj.server === "string" ? obj.server : "",
    port:
      typeof obj.server_port === "number" || typeof obj.server_port === "string"
        ? String(obj.server_port)
        : "",
    uuid: typeof obj.uuid === "string" ? obj.uuid : "",
    password: typeof obj.password === "string" ? obj.password : "",
    security,
    sni: typeof tls.server_name === "string" ? tls.server_name : "",
    fingerprint: typeof tls.utls === "string" ? tls.utls : "chrome",
    publicKey: typeof reality.public_key === "string" ? reality.public_key : "",
    shortId: typeof reality.short_id === "string" ? reality.short_id : "",
    transport: typeof transport.type === "string" ? transport.type : "tcp",
    wsPath: typeof transport.path === "string" ? transport.path : "",
    obfs: typeof obfs.type === "string" ? obfs.type : "none",
    obfsPassword: typeof obfs.password === "string" ? obfs.password : "",
    wgEndpoint:
      typeof obj.endpoint === "string"
        ? obj.endpoint
        : "engage.cloudflareclient.com:2408",
    wgPrivateKey: typeof obj.private_key === "string" ? obj.private_key : "",
    wgPeerPublicKey:
      typeof obj.peer_public_key === "string"
        ? obj.peer_public_key
        : "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=",
    wgLocalAddress:
      typeof obj.local_address === "string" ? obj.local_address : "172.16.0.2/32",
    wgMtu:
      typeof obj.mtu === "number" || typeof obj.mtu === "string"
        ? String(obj.mtu)
        : "1280",
    wgReserved: reservedArr,
    groupMembers: asStringArray(obj.outbounds),
    probeUrl:
      typeof obj.url === "string"
        ? obj.url
        : "https://cp.cloudflare.com/generate_204",
    probeInterval: typeof obj.interval === "string" ? obj.interval : "3m",
    extra,
  };
}

export function serializeOutboundSettings(
  protocol: string,
  settings: ParsedOutboundSettings,
): string {
  const out: Record<string, unknown> = { ...settings.extra };
  if (settings.detour.trim() && protocol !== "block" && !isGroupProtocol(protocol)) {
    out.detour = settings.detour.trim();
  }

  if (protocol === "vless") {
    if (settings.address.trim()) out.server = settings.address.trim();
    const portNum = Number.parseInt(settings.port, 10);
    if (Number.isFinite(portNum) && portNum > 0) out.server_port = portNum;
    if (settings.uuid.trim()) out.uuid = settings.uuid.trim();
    if (settings.security === "reality" || settings.security === "tls") {
      const tlsObj: Record<string, unknown> = { enabled: true };
      if (settings.sni.trim()) tlsObj.server_name = settings.sni.trim();
      if (settings.fingerprint.trim()) tlsObj.utls = settings.fingerprint.trim();
      if (settings.security === "reality") {
        tlsObj.reality = {
          enabled: true,
          ...(settings.publicKey.trim() ? { public_key: settings.publicKey.trim() } : {}),
          ...(settings.shortId.trim() ? { short_id: settings.shortId.trim() } : {}),
        };
      }
      out.tls = tlsObj;
    }
    if (settings.transport && settings.transport !== "tcp") {
      out.transport = {
        type: settings.transport,
        ...(settings.wsPath.trim() ? { path: settings.wsPath.trim() } : {}),
      };
    }
  } else if (protocol === "hysteria2") {
    if (settings.address.trim()) out.server = settings.address.trim();
    const portNum = Number.parseInt(settings.port, 10);
    if (Number.isFinite(portNum) && portNum > 0) out.server_port = portNum;
    if (settings.password.trim()) out.password = settings.password.trim();
    out.tls = {
      enabled: true,
      ...(settings.sni.trim() ? { server_name: settings.sni.trim() } : {}),
    };
    if (settings.obfs && settings.obfs !== "none") {
      out.obfs = {
        type: settings.obfs,
        ...(settings.obfsPassword.trim() ? { password: settings.obfsPassword.trim() } : {}),
      };
    }
  } else if (protocol === "wireguard") {
    if (settings.wgEndpoint.trim()) out.endpoint = settings.wgEndpoint.trim();
    if (settings.wgLocalAddress.trim()) out.local_address = settings.wgLocalAddress.trim();
    if (settings.wgPrivateKey.trim()) out.private_key = settings.wgPrivateKey.trim();
    if (settings.wgPeerPublicKey.trim()) out.peer_public_key = settings.wgPeerPublicKey.trim();
    const mtuNum = Number.parseInt(settings.wgMtu, 10);
    if (Number.isFinite(mtuNum) && mtuNum > 0) out.mtu = mtuNum;
    const reservedNums = settings.wgReserved
      .split(",")
      .map((s) => Number.parseInt(s.trim(), 10))
      .filter((n) => Number.isFinite(n));
    if (reservedNums.length > 0) out.reserved = reservedNums;
  } else if (isGroupProtocol(protocol)) {
    out.outbounds = settings.groupMembers;
    if (protocol === "urltest" || protocol === "fallback") {
      if (settings.probeUrl.trim()) out.url = settings.probeUrl.trim();
      if (settings.probeInterval.trim()) out.interval = settings.probeInterval.trim();
    }
  }

  return JSON.stringify(out);
}

export function buildWarpSettings(): ParsedOutboundSettings {
  return {
    ...createEmptyOutboundSettings(),
    wgEndpoint: "engage.cloudflareclient.com:2408",
    wgLocalAddress: "172.16.0.2/32",
    wgPeerPublicKey: "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=",
    wgMtu: "1280",
    wgReserved: "0, 0, 0",
  };
}

export function summarizeOutboundEndpoint(ob: OutboundRecord, locale: Locale): string {
  const s = parseOutboundSettings(ob.settings_json);
  if (ob.protocol === "direct") {
    return bi(locale, "خروج مستقیم از سرور", "Direct Host Egress");
  }
  if (ob.protocol === "block") {
    return bi(locale, "مسدودسازی فوری نشست", "Reject / Blackhole");
  }
  if (ob.protocol === "wireguard") {
    return s.wgEndpoint || "engage.cloudflareclient.com:2408";
  }
  if (ob.protocol === "vless") {
    const host = s.address || "0.0.0.0";
    const port = s.port || "443";
    const sec = s.security && s.security !== "none" ? ` · ${s.security.toUpperCase()}` : "";
    return `${host}:${port}${sec}`;
  }
  if (ob.protocol === "hysteria2") {
    const host = s.address || "0.0.0.0";
    const port = s.port || "8443";
    const obfs = s.obfs && s.obfs !== "none" ? ` · ${s.obfs}` : "";
    return `${host}:${port}${obfs}`;
  }
  if (isGroupProtocol(ob.protocol)) {
    return s.groupMembers.length > 0
      ? s.groupMembers.join(" · ")
      : bi(locale, "بدون عضو", "No Members");
  }
  if (s.detour) return `detour: ${s.detour}`;
  return formatProtocolLabel(ob.protocol);
}

export function parseOutboundUri(
  rawUri: string,
  locale: Locale,
):
  | { ok: true; tag: string; protocol: OutboundProtocol; settings: ParsedOutboundSettings }
  | { ok: false; error: string } {
  const trimmed = rawUri.trim();
  if (!trimmed) {
    return {
      ok: false,
      error: bi(locale, "لینک vless:// یا hy2:// را وارد کنید.", "Paste a vless:// or hy2:// link first."),
    };
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return {
      ok: false,
      error: bi(locale, "ساختار لینک نامعتبر است.", "Malformed URI syntax."),
    };
  }

  const scheme = parsed.protocol.replace(":", "").toLowerCase();
  const decodedTag = parsed.hash ? decodeURIComponent(parsed.hash.slice(1)).trim() : "";
  const safeTag = decodedTag
    .toLowerCase()
    .replace(/[^a-z0-9-_]+/g, "-")
    .replace(/^-+|-+$/g, "");

  if (scheme === "vless") {
    const uuid = decodeURIComponent(parsed.username || "");
    const address = parsed.hostname;
    const port = parsed.port || "443";
    if (!uuid || !address) {
      return {
        ok: false,
        error: bi(locale, "لینک VLESS فاقد UUID یا آدرس سرور است.", "VLESS URI is missing UUID or host."),
      };
    }
    const q = parsed.searchParams;
    return {
      ok: true,
      tag: safeTag || `vless-${address.replace(/\./g, "-")}`,
      protocol: "vless",
      settings: {
        ...createEmptyOutboundSettings(),
        address,
        port,
        uuid,
        security: q.get("security") || "none",
        sni: q.get("sni") || "",
        fingerprint: q.get("fp") || "chrome",
        publicKey: q.get("pbk") || "",
        shortId: q.get("sid") || "",
        transport: q.get("type") || "tcp",
        wsPath: q.get("path") || "",
      },
    };
  }

  if (scheme === "hy2" || scheme === "hysteria2") {
    const password = decodeURIComponent(parsed.username || "");
    const address = parsed.hostname;
    const port = parsed.port || "443";
    if (!address) {
      return {
        ok: false,
        error: bi(locale, "لینک Hysteria 2 فاقد آدرس سرور است.", "Hysteria 2 URI is missing host."),
      };
    }
    const q = parsed.searchParams;
    return {
      ok: true,
      tag: safeTag || `hy2-${address.replace(/\./g, "-")}`,
      protocol: "hysteria2",
      settings: {
        ...createEmptyOutboundSettings(),
        address,
        port,
        password,
        security: "tls",
        sni: q.get("sni") || address,
        obfs: q.get("obfs") || "none",
        obfsPassword: q.get("obfs-password") || "",
        transport: "udp",
      },
    };
  }

  return {
    ok: false,
    error: bi(
      locale,
      "فقط لینک‌های vless:// و hy2:// / hysteria2:// پشتیبانی می‌شوند.",
      "Only vless:// and hy2:// / hysteria2:// URIs are supported.",
    ),
  };
}

export function ruleAppliesToNode(rule: RoutingRuleRecord, nodeId: string): boolean {
  if (nodeId === "all") return true;
  const scoped = rule.node_ids ?? [];
  if (scoped.length === 0) return true;
  return scoped.includes(nodeId);
}

export function outboundAppliesToNode(ob: OutboundRecord, nodeId: string): boolean {
  if (nodeId === "all") return true;
  const scoped = ob.node_ids ?? [];
  if (scoped.length === 0) return true;
  return scoped.includes(nodeId);
}

export function detectRulePresetId(rule: RoutingRuleRecord): string | null {
  const m = parseRuleMatch(rule.match_json);
  const name = rule.name.toLowerCase();
  if (
    m.ipCidr.includes("10.0.0.0/8") &&
    (m.ipCidr.includes("192.168.0.0/16") || m.ipCidr.includes("127.0.0.0/8")) &&
    rule.outbound_tag === "block"
  ) {
    return "ssrf-private";
  }
  if (m.ruleSets.includes("geosite-category-ads-all") && rule.outbound_tag === "block") {
    return "ads-block";
  }
  if (m.protocols.includes("bittorrent") && rule.outbound_tag === "block") {
    return "bittorrent-block";
  }
  if (
    (m.ruleSets.includes("geosite-ir") || m.domainSuffix.includes(".ir")) &&
    rule.outbound_tag === "direct"
  ) {
    return "iran-direct";
  }
  if (
    (m.ruleSets.includes("geosite-openai") ||
      m.domains.includes("chatgpt.com") ||
      name.includes("openai")) &&
    rule.outbound_tag.toLowerCase().includes("warp")
  ) {
    return "openai-warp";
  }
  return null;
}
