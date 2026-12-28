import { useI18n } from "@/lib/i18n";
import { BookOpen, Check, Copy, ExternalLink, Play, Send, Shield, Terminal, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { toast } from "sonner";
import { Badge, Button, Card, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { getCsrfToken, getBasePath } from "@/lib/api";
import { EASE_OUT, SPRING_RAIL, SPRING_TACTILE } from "@/lib/motion";
import { copyToClipboard } from "@/lib/utils";

interface ParamRow {
  field: string;
  type: string;
  required: string;
  description: string;
}

interface EndpointDoc {
  id: string;
  method: "GET" | "POST" | "PUT" | "DELETE";
  path: string;
  title: string;
  summary: string;
  role: string;
  params?: ParamRow[];
  curl: string;
  typescript: string;
  rust: string;
  response: string;
}

interface DocSection {
  id: string;
  group: string;
  title: string;
  intro: string;
  callout?: { tone: "blue" | "orange"; title: string; body: string };
  tableTitle?: string;
  tableHeaders?: string[];
  tableRows?: string[][];
  endpoints: EndpointDoc[];
}

const DOC_SECTIONS: DocSection[] = [
  {
    id: "quickstart",
    group: "Getting Started",
    title: "Introduction & Quickstart",
    intro:
      "Didvan exposes a JSON-first REST API under /api/v1 alongside public client subscription endpoints (/sub/{token}) and Prometheus metrics (/metrics). All routes are served directly from the single Rust binary with zero external proxy dependencies.",
    callout: {
      tone: "blue",
      title: "Live OpenAPI 3.1 Schema",
      body: "Download or inspect the machine-readable schema at GET /api/v1/openapi.json to generate SDKs or import directly into Postman, Insomnia, or Bruno.",
    },
    tableTitle: "Core Base Paths",
    tableHeaders: ["Prefix", "Auth", "Purpose"],
    tableRows: [
      ["/api/v1/*", "Session Cookie or API Key", "Control plane CRUD, Zurvan lifecycle, users, fleet, backups"],
      ["/sub/{token}", "Public Token", "Auto-detecting Base64, Clash YAML, Sing-Box JSON, Xray JSON, or Zurvan TOML"],
      ["/portal/{token}", "Public Token", "Client-facing mobile web portal with QR codes & usage"],
      ["/metrics", "Optional Network ACL", "Prometheus text exposition (CPU, RAM, users, nodes, bans)"],
    ],
    endpoints: [
      {
        id: "auth-status",
        method: "GET",
        path: "/api/v1/auth/status",
        title: "Check Panel Initialization & Session",
        summary: "Returns whether the first Super Admin exists, current session state, CSRF token, and panel version.",
        role: "Public",
        curl: `curl -s http://127.0.0.1:8443/api/v1/auth/status`,
        typescript: `const res = await fetch("/api/v1/auth/status", { credentials: "include" });\nconst data = await res.json();`,
        rust: `let status: serde_json::Value = reqwest::get("http://127.0.0.1:8443/api/v1/auth/status")\n    .await?\n    .json()\n    .await?;`,
        response: `{\n  "initialized": true,\n  "authenticated": true,\n  "panel_path": "/",\n  "version": "0.1.1"\n}`,
      },
    ],
  },
  {
    id: "authentication",
    group: "Getting Started",
    title: "Authentication, RBAC & CSRF",
    intro:
      "Operators authenticate using Argon2id passwords plus optional RFC 6238 TOTP 2FA. Browser sessions use HttpOnly SameSite=Strict cookies paired with an X-CSRF-Token header on all mutating requests. Automated bots can create scoped dv_live_* API keys under Panel Settings.",
    callout: {
      tone: "orange",
      title: "CSRF Protection on Mutations",
      body: "Every POST, PUT, and DELETE request authenticated via cookie MUST include the X-CSRF-Token header returned by /auth/login or /auth/status.",
    },
    tableTitle: "RBAC Permission Matrix",
    tableHeaders: ["Role", "Read Status", "Manage Clients", "Mutate Core & Inbounds", "Manage Admins & Backups"],
    tableRows: [
      ["Read Only", "Yes", "No", "No", "No"],
      ["Reseller", "Yes", "Yes", "No", "No"],
      ["Admin", "Yes", "Yes", "Yes", "No"],
      ["Super Admin", "Yes", "Yes", "Yes", "Yes"],
    ],
    endpoints: [
      {
        id: "auth-login",
        method: "POST",
        path: "/api/v1/auth/login",
        title: "Sign In Operator",
        summary: "Verifies credentials and optional 6-digit TOTP or recovery code. Sets HttpOnly session cookie and returns csrf_token.",
        role: "Public",
        params: [
          { field: "username", type: "string", required: "Yes", description: "Operator username" },
          { field: "password", type: "string", required: "Yes", description: "Account password (min 8 chars)" },
          { field: "totp_code", type: "string | null", required: "No", description: "6-digit TOTP or recovery code if 2FA is enabled" },
        ],
        curl: `curl -c cookies.txt -X POST http://127.0.0.1:8443/api/v1/auth/login \\\n  -H "Content-Type: application/json" \\\n  -d '{"username":"zeth","password":"YourPassword123!"}'`,
        typescript: `const res = await fetch("/api/v1/auth/login", {\n  method: "POST",\n  headers: { "Content-Type": "application/json" },\n  body: JSON.stringify({ username: "zeth", password: "YourPassword123!" }),\n});`,
        rust: `let res = client.post("http://127.0.0.1:8443/api/v1/auth/login")\n    .json(&serde_json::json!({ "username": "zeth", "password": "YourPassword123!" }))\n    .send()\n    .await?;`,
        response: `{\n  "admin": { "username": "zeth", "role": "super_admin", "totp_enabled": false },\n  "csrf_token": "8xK9m...",\n  "requires_totp": false\n}`,
      },
      {
        id: "auth-api-key",
        method: "POST",
        path: "/api/v1/auth/api-key",
        title: "Sign In With API Key (API Only)",
        summary: "Only a full_admin key can start a browser session. Use Bearer authentication on the permitted endpoints for provisioning and node keys.",
        role: "Public",
        params: [
          { field: "api_key", type: "string", required: "Yes", description: "Full admin API key (dv_live_...) generated in Panel Settings -> API Key Settings" },
        ],
        curl: `curl -c cookies.txt -X POST http://127.0.0.1:8443/api/v1/auth/api-key \\\n  -H "Content-Type: application/json" \\\n  -d '{"api_key":"dv_live_YOUR_API_KEY"}'`,
        typescript: `const res = await fetch("/api/v1/auth/api-key", {\n  method: "POST",\n  headers: { "Content-Type": "application/json" },\n  body: JSON.stringify({ api_key: "dv_live_YOUR_API_KEY" }),\n});`,
        rust: `let res = client.post("http://127.0.0.1:8443/api/v1/auth/api-key")\n    .json(&serde_json::json!({ "api_key": "dv_live_YOUR_API_KEY" }))\n    .send()\n    .await?;`,
        response: `{\n  "admin": { "username": "zeth", "role": "admin", "totp_enabled": false },\n  "csrf_token": "9pL2q...",\n  "requires_totp": false\n}`,
      },
    ],
  },
  {
    id: "zurvan-core",
    group: "Core Engine",
    title: "Zurvan Lifecycle & Hot Reload",
    intro:
      "Control the local Zurvan process directly, validate TOML before applying, reload configuration, and invoke native CLI diagnostics (doctor, keygen, reality-check).",
    endpoints: [
      {
        id: "zurvan-start",
        method: "POST",
        path: "/api/v1/zurvan/start",
        title: "Start Zurvan",
        summary: "Bootstraps a valid default zurvan.toml if missing and spawns the supervised Zurvan process.",
        role: "Admin",
        curl: `curl -b cookies.txt -X POST http://127.0.0.1:8443/api/v1/zurvan/start \\\n  -H "X-CSRF-Token: <csrf>"`,
        typescript: `await apiFetch("/zurvan/start", { method: "POST" });`,
        rust: `client.post(format!("{base}/api/v1/zurvan/start")).send().await?;`,
        response: `{\n  "supervisor_state": "running",\n  "pid": 4182,\n  "config_path": "./zurvan.toml",\n  "restart_count": 0\n}`,
      },
      {
        id: "zurvan-reload",
        method: "POST",
        path: "/api/v1/zurvan/reload",
        title: "Validate & Wait-Free Hot Reload",
        summary: "Runs zurvan check on the submitted TOML, persists a versioned revision snapshot, writes config_path, and triggers arc-swap reload.",
        role: "Admin",
        params: [
          { field: "config_toml", type: "string", required: "Yes", description: "Complete canonical Zurvan TOML document" },
          { field: "summary", type: "string | null", required: "No", description: "Revision description stored in history" },
        ],
        curl: `curl -b cookies.txt -X POST http://127.0.0.1:8443/api/v1/zurvan/reload \\\n  -H "Content-Type: application/json" \\\n  -H "X-CSRF-Token: <csrf>" \\\n  -d '{"config_toml":"[log]\\nlevel = \\"info\\"","summary":"Enable VLESS"}'`,
        typescript: `await proxyApi.reloadConfig(tomlText, "Updated routing rules");`,
        rust: `client.post(format!("{base}/api/v1/zurvan/reload"))\n    .json(&serde_json::json!({ "config_toml": toml, "summary": "Hot reload" }))\n    .send()\n    .await?;`,
        response: `{\n  "success": true,\n  "exit_code": 0,\n  "stdout": "Configuration is valid",\n  "duration_ms": 14\n}`,
      },
      {
        id: "zurvan-keygen",
        method: "POST",
        path: "/api/v1/zurvan/keygen",
        title: "Generate Cryptographic Keys",
        summary: "Runs zurvan keygen to produce UUIDs, X25519 REALITY keypairs, shortIds, WireGuard keys, ML-KEM-768, and SS-2022 PSKs.",
        role: "Reseller",
        curl: `curl -b cookies.txt -X POST http://127.0.0.1:8443/api/v1/zurvan/keygen \\\n  -H "X-CSRF-Token: <csrf>"`,
        typescript: `const keys = await api.zurvanKeygen();`,
        rust: `let out = client.post(format!("{base}/api/v1/zurvan/keygen")).send().await?;`,
        response: `{\n  "success": true,\n  "stdout": "UUID: 550e8400-...\\nX25519 Private: ...\\nX25519 Public: ..."\n}`,
      },
    ],
  },
  {
    id: "inbounds-outbounds",
    group: "Core Engine",
    title: "Inbounds, Outbounds & Routing",
    intro:
      "Create and toggle protocol listeners (VLESS/REALITY, Hysteria 2, TUIC v5, XHTTP, AnyTLS, Trojan, Shadowsocks 2022, WireGuard, AmneziaWG) with automatic port conflict detection, detour chaining, and canonical TOML synthesis.",
    endpoints: [
      {
        id: "create-inbound",
        method: "POST",
        path: "/api/v1/inbounds",
        title: "Create Inbound Listener",
        summary: "Creates a new inbound record. Returns 409 Conflict if another enabled inbound already binds the same port.",
        role: "Admin",
        params: [
          { field: "tag", type: "string", required: "Yes", description: "Unique remark / inbound tag" },
          { field: "protocol", type: "string", required: "Yes", description: "vless, hysteria2, tuic_v5, xhttp, wireguard, etc." },
          { field: "listen", type: "string", required: "Yes", description: "Bind address (0.0.0.0 or ::)" },
          { field: "port", type: "u16", required: "Yes", description: "Listening TCP/UDP port (1–65535)" },
          { field: "tls_json", type: "string", required: "Yes", description: "JSON object for TLS / REALITY / PQC settings" },
          { field: "transport_json", type: "string", required: "Yes", description: "JSON object for ws, xhttp, grpc, or sing-mux" },
        ],
        curl: `curl -b cookies.txt -X POST http://127.0.0.1:8443/api/v1/inbounds \\\n  -H "Content-Type: application/json" \\\n  -H "X-CSRF-Token: <csrf>" \\\n  -d '{"tag":"VLESS-443","protocol":"vless","listen":"127.0.0.1","port":443,"settings_json":"{}","tls_json":"{}","transport_json":"{}","sniff_enabled":true,"is_enabled":true}'`,
        typescript: `await proxyApi.createInbound({ tag: "VLESS-443", protocol: "vless", listen: "0.0.0.0", port: 443, settings_json: "{}", tls_json: "{}", transport_json: "{}", sniff_enabled: true, is_enabled: true });`,
        rust: `client.post(format!("{base}/api/v1/inbounds")).json(&req).send().await?;`,
        response: `{\n  "id": "a7f2...",\n  "tag": "VLESS-443",\n  "protocol": "vless",\n  "port": 443,\n  "is_enabled": true\n}`,
      },
      {
        id: "synthesize-config",
        method: "GET",
        path: "/api/v1/config/synthesize",
        title: "Synthesize Zurvan TOML",
        summary: "Generates a complete canonical Zurvan config.toml from all enabled inbounds, outbounds, routing rules, .zrs rule-sets, and Split-DNS settings.",
        role: "Read Only",
        curl: `curl -b cookies.txt http://127.0.0.1:8443/api/v1/config/synthesize`,
        typescript: `const { config_toml } = await proxyApi.synthesizeConfig();`,
        rust: `let gen = client.get(format!("{base}/api/v1/config/synthesize")).send().await?;`,
        response: `{\n  "config_toml": "[log]\\nlevel = \\"info\\"...",\n  "inbound_count": 2,\n  "outbound_count": 2,\n  "rule_count": 3\n}`,
      },
    ],
  },
  {
    id: "clients-subs",
    group: "Clients & Subscriptions",
    title: "Clients, Quotas & Subscription Engine",
    intro:
      "Provision clients with GB traffic caps, expiry dates, On-Hold activation, IP limits, and explicit inbound bindings. Each client automatically receives a high-entropy subscription token served at /sub/{token}.",
    tableTitle: "Auto-Detected Subscription Formats (GET /sub/{token})",
    tableHeaders: ["Query / User-Agent", "Content-Type", "Output"],
    tableRows: [
      ["Default / ?format=base64", "text/plain", "Base64-encoded list of vless://, hy2://, tuic://, ss://, trojan:// URIs"],
      ["Clash / Mihomo / ?format=clash", "text/yaml", "Clash / Mihomo proxies YAML bundle"],
      ["Sing-Box / SFA / ?format=singbox", "application/json", "Sing-Box outbounds JSON bundle"],
      ["Zurvan / ?format=zurvan", "text/plain", "Native Zurvan TOML outbounds"],
    ],
    endpoints: [
      {
        id: "create-client",
        method: "POST",
        path: "/api/v1/users",
        title: "Create a Client",
        summary: "Select an enabled inbound. Optional node_ids fix the allocation. Reuse an operation_id UUID only for an identical request. Use traffic_limit_bytes instead of traffic_limit_gb for exact byte limits.",
        role: "Reseller",
        params: [
          { field: "username", type: "string", required: "Yes", description: "Unique client identifier (2–64 chars)" },
          { field: "traffic_limit_gb", type: "u64", required: "Yes", description: "Data limit in GiB (0 = unlimited)" },
          { field: "expire_days", type: "u32 | null", required: "No", description: "Days until expiry from now" },
          { field: "on_hold_days", type: "u32 | null", required: "No", description: "Start countdown on first connection" },
          { field: "ip_limit", type: "i32", required: "Yes", description: "Concurrent IP cap (0 = unlimited)" },
          { field: "inbound_ids", type: "Uuid[]", required: "No", description: "Inbounds assigned to this client" },
        ],
        curl: `curl -b cookies.txt -X POST http://127.0.0.1:8443/api/v1/users \\\n  -H "Content-Type: application/json" \\\n  -H "X-CSRF-Token: <csrf>" \\\n  -d '{"username":"alice","traffic_limit_gb":100,"expire_days":30,"ip_limit":2,"reset_strategy":"monthly","inbound_ids":["<inbound-uuid>"]}'`,
        typescript: `const client = await opsApi.createUser({ username: "alice", traffic_limit_gb: 100, expire_days: 30, ip_limit: 2, reset_strategy: "monthly", inbound_ids: [] });`,
        rust: `client.post(format!("{base}/api/v1/users")).json(&payload).send().await?;`,
        response: `{\n  "id": "9c1e...",\n  "username": "alice",\n  "status": "active",\n  "sub_token": "rP4nQ..."\n}`,
      },
      {
        id: "bulk-clients",
        method: "POST",
        path: "/api/v1/users/bulk",
        title: "Bulk Client Actions",
        summary: "Applies enable, disable, reset_traffic, or delete across an array of client UUIDs in a single request.",
        role: "Reseller",
        params: [
          { field: "ids", type: "Uuid[]", required: "Yes", description: "Target client IDs" },
          { field: "action", type: "string", required: "Yes", description: "enable | disable | reset_traffic | delete" },
        ],
        curl: `curl -b cookies.txt -X POST http://127.0.0.1:8443/api/v1/users/bulk \\\n  -H "Content-Type: application/json" \\\n  -H "X-CSRF-Token: <csrf>" \\\n  -d '{"ids":["9c1e..."],"action":"reset_traffic"}'`,
        typescript: `await opsApi.bulkUserAction(["9c1e..."], "reset_traffic");`,
        rust: `client.post(format!("{base}/api/v1/users/bulk")).json(&bulk).send().await?;`,
        response: `HTTP 204 No Content`,
      },
    ],
  },
  {
    id: "fleet-system",
    group: "Operations & System",
    title: "Fleet Agents, Firewall & Backups",
    intro:
      "Register remote edge nodes running didvan-agent, trace routing rules against any domain or IP, manage nftables IP bans, export AES-256-GCM encrypted backups, or migrate users and inbounds from Marzban, 3x-ui, and s-ui.",
    endpoints: [
      {
        id: "route-trace",
        method: "POST",
        path: "/api/v1/diagnostics/route-trace",
        title: "Simulate Route Match",
        summary: "Evaluates a domain, IP, or protocol against active routing rules in priority order and returns the winning outbound.",
        role: "Read Only",
        params: [
          { field: "domain", type: "string | null", required: "No", description: "Target hostname (e.g. api.openai.com)" },
          { field: "ip", type: "string | null", required: "No", description: "Target IPv4/IPv6 address" },
        ],
        curl: `curl -b cookies.txt -X POST http://127.0.0.1:8443/api/v1/diagnostics/route-trace \\\n  -H "Content-Type: application/json" \\\n  -H "X-CSRF-Token: <csrf>" \\\n  -d '{"domain":"api.openai.com"}'`,
        typescript: `const trace = await opsApi.traceRoute({ domain: "api.openai.com" });`,
        rust: `let trace = client.post(format!("{base}/api/v1/diagnostics/route-trace")).json(&req).send().await?;`,
        response: `{\n  "matched_rule_name": null,\n  "outbound_tag": "direct",\n  "reason": "No explicit rule matched; fell through to default final outbound"\n}`,
      },
      {
        id: "encrypted-backup",
        method: "POST",
        path: "/api/v1/system/backups",
        title: "Export Encrypted Backup",
        summary: "Produces an AES-256-GCM encrypted snapshot of inbounds, outbounds, routing rules, clients, nodes, and presets with SHA-256 digest.",
        role: "Super Admin",
        curl: `curl -b cookies.txt -X POST http://127.0.0.1:8443/api/v1/system/backups \\\n  -H "X-CSRF-Token: <csrf>"`,
        typescript: `const { snapshot, encrypted_payload } = await systemApi.createBackup();`,
        rust: `let backup = client.post(format!("{base}/api/v1/system/backups")).send().await?;`,
        response: `{\n  "snapshot": { "filename": "didvan-backup-20261209.enc.json", "size_bytes": 4820 },\n  "encrypted_payload": "v1:..."\n}`,
      },
    ],
  },
];

function MethodBadge({ method }: { method: EndpointDoc["method"] }) {
  const tone = method === "DELETE" ? "orange" : method === "GET" ? "grey" : "blue";
  return (
    <Badge tone={tone} className="font-mono text-[11px] px-2 py-0.5">
      {method}
    </Badge>
  );
}

function extractDefaultBody(curl: string): string {
  const match = curl.match(/-d\s+'([\s\S]+?)'/);
  if (!match) return "{}";
  try {
    return JSON.stringify(JSON.parse(match[1]), null, 2);
  } catch {
    return match[1];
  }
}

function EndpointBlock({
  ep,
  authMode,
  onAuthModeChange,
  apiKey,
  onApiKeyChange,
}: {
  ep: EndpointDoc;
  authMode: "session" | "api_key";
  onAuthModeChange: (v: "session" | "api_key") => void;
  apiKey: string;
  onApiKeyChange: (v: string) => void;
}) {
  const { t } = useI18n();
  const [lang, setLang] = useState<"curl" | "typescript" | "rust" | "response">("curl");
  const [copied, setCopied] = useState(false);
  const [tryOpen, setTryOpen] = useState(false);
  const [reqPath, setReqPath] = useState(ep.path);
  const [reqBody, setReqBody] = useState(() =>
    ep.method === "GET" || ep.method === "DELETE" ? "" : extractDefaultBody(ep.curl),
  );
  const [running, setRunning] = useState(false);
  const [liveResult, setLiveResult] = useState<{
    status: number;
    statusText: string;
    durationMs: number;
    body: string;
  } | null>(null);
  const [copiedRes, setCopiedRes] = useState(false);

  const code =
    lang === "curl"
      ? ep.curl
      : lang === "typescript"
        ? ep.typescript
        : lang === "rust"
          ? ep.rust
          : ep.response;

  const onCopy = async () => {
    const ok = await copyToClipboard(code);
    if (ok) {
      setCopied(true);
      toast.success(t("Code copied"));
      setTimeout(() => setCopied(false), 1500);
    } else {
      toast.error(t("Copy failed"));
    }
  };

  const onRunPlayground = async () => {
    const cleanPath = reqPath.trim();
    if (!cleanPath.startsWith("/") || cleanPath.startsWith("//")) {
      toast.error(t("Playground requests must use a same-origin relative path starting with /"));
      return;
    }
    setRunning(true);
    const start = performance.now();
    try {
      const headers = new Headers();
      if (ep.method !== "GET" && ep.method !== "DELETE") {
        headers.set("Content-Type", "application/json");
      }
      if (authMode === "api_key" && apiKey.trim()) {
        headers.set("Authorization", `Bearer ${apiKey.trim()}`);
      } else {
        const csrf = getCsrfToken();
        if (csrf && ep.method !== "GET") {
          headers.set("X-CSRF-Token", csrf);
        }
      }
      const res = await fetch(cleanPath, {
        method: ep.method,
        credentials: authMode === "session" ? "include" : "omit",
        headers,
        body:
          ep.method !== "GET" && ep.method !== "DELETE" && reqBody.trim()
            ? reqBody
            : undefined,
      });
      const elapsed = Math.round(performance.now() - start);
      const raw = await res.text();
      let formatted = raw;
      if (raw) {
        try {
          formatted = JSON.stringify(JSON.parse(raw), null, 2);
        } catch {
          formatted = raw;
        }
      } else {
        formatted = t("(Empty Response Body)");
      }
      setLiveResult({
        status: res.status,
        statusText: res.statusText || (res.ok ? "OK" : t("Error")),
        durationMs: elapsed,
        body: formatted,
      });
    } catch (err) {
      const elapsed = Math.round(performance.now() - start);
      setLiveResult({
        status: 0,
        statusText: t("Network Error"),
        durationMs: elapsed,
        body: err instanceof Error ? err.message : t("Request failed"),
      });
    } finally {
      setRunning(false);
    }
  };

  return (
    <section id={ep.id} className="scroll-mt-20 space-y-4 pt-6 border-t border-[#6E6E6E]/25">
      <div className="space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-base font-semibold text-[#FDFDFD]">{t(ep.title)}</h3>
          <div className="flex items-center gap-2">
            <Badge tone="grey" className="text-[11px]">
              {t("Role")}: {t(ep.role)}
            </Badge>
            <motion.button
              type="button"
              whileTap={{ scale: 0.96 }}
              transition={SPRING_TACTILE}
              onClick={() => setTryOpen((v) => !v)}
              className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium cursor-pointer border-0 transition-[background-color,color] duration-150 ${
                tryOpen
                  ? "bg-[#007BB5] text-[#FDFDFD]"
                  : "bg-[#242424] text-[#FDFDFD]/85 hover:bg-[#2E2E2E]"
              }`}
            >
              {tryOpen ? <X className="h-3 w-3" /> : <Play className="h-3 w-3" />}
              {tryOpen ? t("Close Playground") : t("Try It")}
            </motion.button>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2.5 rounded-lg bg-[#161616] px-3 py-2 font-mono text-xs" dir="ltr">
          <MethodBadge method={ep.method} />
          <span className="text-[#FDFDFD]">{ep.path}</span>
        </div>
        <p className="text-sm text-[#FDFDFD]/75 leading-relaxed">{t(ep.summary)}</p>
      </div>

      <AnimatePresence initial={false}>
        {tryOpen && (
          <motion.div
            key={`playground-${ep.id}`}
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            className="overflow-hidden"
          >
            <div className="rounded-xl border border-[#007BB5]/45 bg-[#242424] p-4 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="text-xs font-semibold text-[#FDFDFD]">{t("Interactive API Playground")}</div>
                <div className="flex flex-wrap items-center gap-2">
                  <AppSelect
                    value={authMode}
                    onValueChange={(v) => onAuthModeChange(v as "session" | "api_key")}
                    className="h-8 w-44 text-xs"
                    options={[
                      { value: "session", label: t("Active Panel Session") },
                      { value: "api_key", label: t("Custom API Key") },
                    ]}
                  />
                  {authMode === "api_key" && (
                    <Input
                      value={apiKey}
                      onChange={(e) => onApiKeyChange(e.target.value)}
                      placeholder="dv_live_..."
                      className="h-8 w-56 font-mono text-xs"
                    />
                  )}
                </div>
              </div>

              <div className="flex flex-wrap sm:flex-nowrap items-center gap-2">
                <MethodBadge method={ep.method} />
                <Input
                  value={reqPath}
                  onChange={(e) => setReqPath(e.target.value)}
                  className="h-9 font-mono text-xs flex-1"
                />
                <Button
                  type="button"
                  size="sm"
                  disabled={running}
                  onClick={() => void onRunPlayground()}
                >
                  <Send className="h-3.5 w-3.5" />
                  {running ? t("Sending...") : t("Send Request")}
                </Button>
              </div>

              {ep.method !== "GET" && ep.method !== "DELETE" && (
                <div className="space-y-1">
                  <label className="text-[11px] font-medium text-[#6E6E6E]">{t("Request Body (JSON)")}</label>
                  <textarea
                    rows={5}
                    value={reqBody}
                    onChange={(e) => setReqBody(e.target.value)}
                    className="w-full rounded-lg border border-[#6E6E6E]/35 bg-[#161616] p-3 text-xs font-mono text-[#FDFDFD] focus:border-[#007BB5] focus:outline-none"
                  />
                </div>
              )}

              {liveResult && (
                <div className="rounded-lg border border-[#6E6E6E]/30 bg-[#161616] overflow-hidden">
                  <div className="flex items-center justify-between border-b border-[#6E6E6E]/25 bg-[#1D1D1D] px-3 py-2 text-xs">
                    <div className="flex items-center gap-2.5">
                      <Badge
                        tone={liveResult.status >= 200 && liveResult.status < 300 ? "blue" : "orange"}
                        className="font-mono"
                      >
                        {liveResult.status} {liveResult.statusText}
                      </Badge>
                      <span className="font-mono text-[#6E6E6E]">{liveResult.durationMs} ms</span>
                    </div>
                    <motion.button
                      type="button"
                      whileTap={{ scale: 0.92 }}
                      transition={SPRING_TACTILE}
                      onClick={async () => {
                        const ok = await copyToClipboard(liveResult.body);
                        if (ok) {
                          setCopiedRes(true);
                          setTimeout(() => setCopiedRes(false), 1500);
                        } else {
                          toast.error(t("Copy failed"));
                        }
                      }}
                      className="inline-flex items-center gap-1 text-xs text-[#FDFDFD]/75 hover:text-[#FDFDFD] border-0 bg-transparent cursor-pointer"
                    >
                      {copiedRes ? (
                        <Check className="h-3.5 w-3.5 text-[#007BB5]" />
                      ) : (
                        <Copy className="h-3.5 w-3.5" />
                      )}
                      {copiedRes ? t("Copied") : t("Copy")}
                    </motion.button>
                  </div>
                  <pre dir="ltr" className="p-3.5 text-xs font-mono text-[#FDFDFD]/90 overflow-x-auto max-h-80 leading-relaxed text-left">
                    {liveResult.body}
                  </pre>
                </div>
              )}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {ep.params && ep.params.length > 0 && (
        <div className="overflow-x-auto rounded-lg border border-[#6E6E6E]/25 bg-[#161616]">
          <table className="w-full text-xs text-start">
            <thead className="border-b border-[#6E6E6E]/25 text-[#6E6E6E] bg-[#242424]/70">
              <tr>
                <th className="px-3.5 py-2.5 text-start font-medium">{t("Field")}</th>
                <th className="px-3.5 py-2.5 text-start font-medium">{t("Type")}</th>
                <th className="px-3.5 py-2.5 text-start font-medium">{t("Required")}</th>
                <th className="px-3.5 py-2.5 text-start font-medium">{t("Description")}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#6E6E6E]/20">
              {ep.params.map((p) => (
                <tr key={p.field}>
                  <td className="px-3.5 py-2.5 font-mono text-[#007BB5]">{p.field}</td>
                  <td className="px-3.5 py-2.5 font-mono text-[#FDFDFD]/80">{p.type}</td>
                  <td className="px-3.5 py-2.5">
                    <Badge tone={p.required === "Yes" ? "blue" : "grey"}>{t(p.required)}</Badge>
                  </td>
                  <td className="px-3.5 py-2.5 text-[#FDFDFD]/75">{t(p.description)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      <div className="rounded-xl border border-[#6E6E6E]/30 bg-[#161616] overflow-hidden">
        <div className="flex items-center justify-between border-b border-[#6E6E6E]/25 bg-[#242424] px-3 py-2">
          <div className="inline-flex items-center gap-1">
            {(
              [
                { id: "curl", label: "cURL" },
                { id: "typescript", label: "TypeScript" },
                { id: "rust", label: "Rust" },
                { id: "response", label: t("Response") },
              ] as const
            ).map((tab) => {
              const active = lang === tab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => setLang(tab.id)}
                  className="relative rounded-md px-2.5 py-1 text-xs font-medium cursor-pointer border-0 bg-transparent"
                >
                  {active && (
                    <motion.div
                      layoutId={`code-tab-${ep.id}`}
                      transition={SPRING_RAIL}
                      className="absolute inset-0 rounded-md bg-[#007BB5]"
                    />
                  )}
                  <span className={`relative z-10 ${active ? "text-[#FDFDFD]" : "text-[#FDFDFD]/70"}`}>
                    {tab.label}
                  </span>
                </button>
              );
            })}
          </div>
          <motion.button
            type="button"
            whileTap={{ scale: 0.92 }}
            transition={SPRING_TACTILE}
            onClick={() => void onCopy()}
            className="inline-flex items-center gap-1.5 rounded-md px-2 py-1 text-xs text-[#FDFDFD]/75 hover:text-[#FDFDFD] border-0 bg-transparent cursor-pointer"
          >
            {copied ? <Check className="h-3.5 w-3.5 text-[#007BB5]" /> : <Copy className="h-3.5 w-3.5" />}
            {copied ? t("Copied") : t("Copy")}
          </motion.button>
        </div>
        <pre dir="ltr" className="p-4 text-xs font-mono text-[#FDFDFD]/90 overflow-x-auto leading-relaxed text-left">
          {code}
        </pre>
      </div>
    </section>
  );
}

export function ApiDocsPage() {
  const { t, locale } = useI18n();
  const externalDocsUrl = "https://github.com/Zurvan-Core/Didvan/blob/master/docs/api-reference.md";
  const [activeId, setActiveId] = useState<string>(DOC_SECTIONS[0].id);
  const [playgroundAuthMode, setPlaygroundAuthMode] = useState<"session" | "api_key">("session");
  const [playgroundApiKey, setPlaygroundApiKey] = useState("");
  const current = DOC_SECTIONS.find((s) => s.id === activeId) ?? DOC_SECTIONS[0];

  const groups = Array.from(new Set(DOC_SECTIONS.map((s) => s.group)));

  return (
    <div className="flex flex-col lg:flex-row gap-6 xl:gap-8 items-start w-full">
      <aside className="w-full lg:w-[240px] xl:w-[260px] shrink-0 lg:sticky lg:top-20 space-y-5">
        <div className="space-y-2">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-semibold text-[#FDFDFD]">
              <BookOpen className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
              {t("API Reference")}
            </div>
            <a
              href={getBasePath() + "/api/v1/openapi.json"}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1 text-xs font-mono text-[#007BB5] hover:underline"
            >
              OpenAPI <ExternalLink className="h-3 w-3" />
            </a>
          </div>
          <a
            href={externalDocsUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex items-center gap-1.5 text-xs text-[#FDFDFD]/75 hover:text-[#007BB5] transition-[color] duration-150"
          >
            <span>{locale === "fa" ? "مستندات کامل در GitHub" : "Full Guide on GitHub"}</span>
            <ExternalLink className="h-3 w-3 shrink-0" />
          </a>
        </div>

        <nav className="space-y-4">
          {groups.map((grp) => (
            <div key={grp} className="space-y-1">
              <div className="px-2.5 text-[11px] font-semibold text-[#6E6E6E]">{t(grp)}</div>
              {DOC_SECTIONS.filter((s) => s.group === grp).map((sec) => {
                const active = sec.id === activeId;
                return (
                  <motion.button
                    key={sec.id}
                    type="button"
                    whileTap={{ scale: 0.98 }}
                    transition={SPRING_TACTILE}
                    onClick={() => setActiveId(sec.id)}
                    className={`relative w-full text-start rounded-lg px-3 py-2 text-xs font-medium cursor-pointer border-0 transition-[color] duration-150 ${
                      active ? "text-[#FDFDFD]" : "text-[#FDFDFD]/70 hover:text-[#FDFDFD] hover:bg-[#242424]"
                    }`}
                  >
                    {active && (
                      <motion.div
                        layoutId="docs-nav-pill"
                        transition={SPRING_RAIL}
                        className="absolute inset-0 rounded-lg bg-[#007BB5]"
                      />
                    )}
                    <span className="relative z-10">{t(sec.title)}</span>
                  </motion.button>
                );
              })}
            </div>
          ))}
        </nav>
      </aside>

      <div className="flex-1 w-full min-w-0">
        <AnimatePresence mode="wait" initial={false}>
          <motion.article
            key={current.id}
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="space-y-6"
          >
            <div className="space-y-2">
              <div className="text-xs font-medium text-[#007BB5]">{t(current.group)}</div>
              <h1 className="text-2xl font-semibold tracking-tight text-[#FDFDFD]">
                {t(current.title)}
              </h1>
              <p className="text-sm text-[#FDFDFD]/75 leading-relaxed">
                {t(current.intro)}
              </p>
            </div>

            {current.callout && (
              <div
                className={`rounded-xl p-4 flex items-start gap-3 text-xs leading-relaxed ${
                  current.callout.tone === "orange"
                    ? "bg-[#F08700] text-[#1D1D1D]"
                    : "bg-[#242424] text-[#FDFDFD]"
                }`}
              >
                {current.callout.tone === "orange" ? (
                  <Shield className="h-4 w-4 shrink-0 mt-0.5" strokeWidth={2} />
                ) : (
                  <Terminal className="h-4 w-4 shrink-0 mt-0.5 text-[#007BB5]" strokeWidth={2} />
                )}
                <div className="space-y-1">
                  <div className="font-semibold">{t(current.callout.title)}</div>
                  <div className={current.callout.tone === "orange" ? "opacity-90" : "text-[#FDFDFD]/80"}>
                    {t(current.callout.body)}
                  </div>
                </div>
              </div>
            )}

            {current.tableHeaders && current.tableRows && (
              <Card className="overflow-hidden">
                {current.tableTitle && (
                  <div className="px-4 py-2.5 border-b border-[#6E6E6E]/25 text-xs font-semibold text-[#FDFDFD]">
                    {t(current.tableTitle)}
                  </div>
                )}
                <div className="overflow-x-auto">
                  <table className="w-full text-xs text-start">
                    <thead className="border-b border-[#6E6E6E]/25 text-[#6E6E6E] bg-[#161616]">
                      <tr>
                        {current.tableHeaders.map((h) => (
                          <th key={h} className="px-4 py-2.5 text-start font-medium">
                            {t(h)}
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-[#6E6E6E]/20">
                      {current.tableRows.map((row, idx) => (
                        <tr key={idx}>
                          {row.map((cell, cIdx) => (
                            <td
                              key={cIdx}
                              dir={cIdx === 0 && current.id !== "authentication" ? "ltr" : undefined}
                              className={`px-4 py-2.5 ${
                                cIdx === 0
                                  ? current.id === "authentication"
                                    ? "font-medium text-[#007BB5]"
                                    : "font-mono text-[#007BB5] text-start"
                                  : "text-[#FDFDFD]/80"
                              }`}
                            >
                              {cIdx === 0 && current.id !== "authentication" ? cell : t(cell)}
                            </td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </Card>
            )}

            <div className="space-y-8">
              {current.endpoints.map((ep) => (
                <EndpointBlock
                  key={ep.id}
                  ep={ep}
                  authMode={playgroundAuthMode}
                  onAuthModeChange={setPlaygroundAuthMode}
                  apiKey={playgroundApiKey}
                  onApiKeyChange={setPlaygroundApiKey}
                />
              ))}
            </div>
          </motion.article>
        </AnimatePresence>
      </div>

      <aside className="hidden lg:block lg:w-[210px] xl:w-[230px] shrink-0 lg:sticky lg:top-20 space-y-2.5 border-s border-[#6E6E6E]/25 ps-4">
        <div className="text-[11px] font-semibold text-[#6E6E6E]">{t("On This Page")}</div>
        <div className="space-y-1.5 text-xs">
          {current.endpoints.map((ep) => (
            <a
              key={ep.id}
              href={`#${ep.id}`}
              className="block text-[#FDFDFD]/70 hover:text-[#007BB5] transition-[color] duration-150 truncate"
            >
              {t(ep.title)}
            </a>
          ))}
        </div>
      </aside>
    </div>
  );
}
