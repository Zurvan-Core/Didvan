import { useInboundTargets } from "@/components/fleet";
import { SecurityFields } from "./SecurityFields";
import { XhttpFields } from "./XhttpFields";
import {
  maskPreview, maskToml, readSecurity, readXhttp, restorePreview, securityError, tuningError,
  writeSecurity, writeXhttp, type SecurityDraft,
} from "@/lib/xhttp";
import {
  Check,
  Copy,
  Dices,
  Info,
  KeyRound,
  Plus,
  RefreshCw,
  Trash2,
  X,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { lazy, Suspense, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";
import { toast } from "sonner";
import { Button, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import {
  api,
  proxyApi,
  type InboundPreviewResponse,
  type InboundRecord,
  type UpsertInboundRequest,
} from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT, SPRING_RAIL } from "@/lib/motion";

const MonacoCodeEditor = lazy(() => import("@/components/monaco-code-editor"));

export const ALL_PROTOCOLS = [
  { id: "vless", label: "VLESS" },
  { id: "vmess", label: "VMess AEAD" },
  { id: "trojan", label: "Trojan" },
  { id: "shadowsocks", label: "Shadowsocks 2022" },
  { id: "hysteria2", label: "Hysteria 2" },
  { id: "tuic", label: "TUIC v5" },
  { id: "any-tls", label: "AnyTLS" },
  { id: "wire-guard", label: "WireGuard" },
  { id: "naive", label: "NaiveProxy" },
  { id: "shadow-tls", label: "ShadowTLS v3" },
  { id: "hysteria1", label: "Hysteria 1" },
  { id: "mieru", label: "Mieru" },
  { id: "dnstt", label: "DNSTT (DNS Tunnel)" },
  { id: "vaydns", label: "VayDNS (DNS Tunnel)" },
  { id: "noizdns", label: "NoizDNS (DNS Tunnel)" },
  { id: "slipstream", label: "SlipStream (QUIC DNS)" },
  { id: "masterdns", label: "MasterDNS (DNS Tunnel)" },
  { id: "iodine", label: "Iodine (DNS Tunnel)" },
  { id: "mixed", label: "Mixed Proxy" },
  { id: "socks", label: "SOCKS5" },
  { id: "http", label: "HTTP Proxy" },
  { id: "tunnel", label: "Port Tunnel" },
];

const SS_METHODS = [
  { value: "2022-blake3-aes-128-gcm", label: "2022-blake3-aes-128-gcm" },
  { value: "2022-blake3-aes-256-gcm", label: "2022-blake3-aes-256-gcm" },
  { value: "2022-blake3-chacha20-poly1305", label: "2022-blake3-chacha20-poly1305" },
  { value: "aes-256-gcm", label: "aes-256-gcm" },
  { value: "aes-128-gcm", label: "aes-128-gcm" },
  { value: "chacha20-poly1305", label: "chacha20-poly1305" },
];

const TRANSMISSIONS = [
  { value: "tcp", label: "RAW" },
  { value: "tcp-http", label: "TCP HTTP" },
  { value: "ws", label: "WebSocket" },
  { value: "worker-ws", label: "Cloudflare Worker (WSS)" },
  { value: "http-upgrade", label: "HTTPUpgrade" },
  { value: "grpc", label: "gRPC" },
  { value: "xhttp", label: "XHTTP" },
  { value: "mkcp", label: "mKCP" },
  { value: "meek", label: "Meek" },
];

const SHARE_STRATEGIES = [
  { value: "panel_host", label: "Panel Host" },
  { value: "inbound_listen", label: "Inbound Listen" },
  { value: "node_address", label: "Node Address" },
  { value: "custom", label: "Custom Domain" },
];

const RESET_STRATEGIES = [
  { value: "never", label: "Never" },
  { value: "daily", label: "Daily" },
  { value: "weekly", label: "Weekly" },
  { value: "monthly", label: "Monthly" },
];

const VLESS_ENCRYPTION_PRESETS = [
  { value: "none", label: "None (Standard VLESS)" },
  { value: "native", label: "ML-KEM-768 + X25519 (Native 0-RTT)" },
  { value: "xorpub", label: "ML-KEM-768 + X25519 (XORPub 0-RTT)" },
  { value: "custom", label: "Custom Specification" },
];

const DNS_TUNNEL_IDS = new Set([
  "dns-tunnel",
  "dnstt",
  "vaydns",
  "noizdns",
  "slipstream",
  "masterdns",
  "iodine",
]);

function isDnsTunnelProtocol(proto: string): boolean {
  return DNS_TUNNEL_IDS.has(proto);
}

const DNS_RECORD_TYPES = [
  { value: "TXT", label: "TXT" },
  { value: "NULL", label: "NULL" },
  { value: "A", label: "A" },
  { value: "AAAA", label: "AAAA" },
  { value: "CNAME", label: "CNAME" },
  { value: "MX", label: "MX" },
  { value: "SRV", label: "SRV" },
];

const DNS_SCHEDULES = [
  { value: "round-robin", label: "Round Robin" },
  { value: "random", label: "Random" },
  { value: "latency", label: "Lowest Latency" },
];

const DNS_ENCRYPTIONS = [
  { value: "aes-128-gcm", label: "AES-128-GCM" },
  { value: "aes-256-gcm", label: "AES-256-GCM" },
  { value: "chacha20-poly1305", label: "ChaCha20-Poly1305" },
  { value: "xor", label: "XOR" },
  { value: "none", label: "None" },
];

const DNS_PROTOCOLS = [
  { value: "dnstt", label: "DNSTT" },
  { value: "vaydns", label: "VayDNS" },
  { value: "noizdns", label: "NoizDNS" },
  { value: "slipstream", label: "SlipStream" },
  { value: "masterdns", label: "MasterDNS" },
  { value: "iodine", label: "Iodine" },
];

type MainTab = "basics" | "protocol" | "stream" | "security" | "sniffing" | "advanced";
type AdvancedSubTab = "all" | "settings" | "stream" | "sniffing" | "toml";

const MAIN_TABS: { id: MainTab; label: string }[] = [
  { id: "basics", label: "Basics" },
  { id: "protocol", label: "Protocol" },
  { id: "stream", label: "Stream" },
  { id: "security", label: "Security" },
  { id: "sniffing", label: "Sniffing" },
  { id: "advanced", label: "Advanced" },
];

const ADVANCED_SUB_TABS: { id: AdvancedSubTab; label: string }[] = [
  { id: "all", label: "All" },
  { id: "settings", label: "Settings" },
  { id: "stream", label: "Stream" },
  { id: "sniffing", label: "Sniffing" },
  { id: "toml", label: "Zurvan TOML" },
];

interface TcpMaskStep {
  type: "fragment" | "merge" | "borrow" | "sudoku";
  lengths?: string;
  delays?: string;
  packets?: string;
}

interface FallbackEntry {
  dest: string;
  alpn: string;
  path: string;
  xver: number;
}

function parseJsonObj(raw: string): Record<string, unknown> {
  try {
    const parsed = JSON.parse(raw) as unknown;
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? (parsed as Record<string, unknown>)
      : {};
  } catch {
    return {};
  }
}

function parseJsonArr<T>(raw: string): T[] {
  try {
    const parsed = JSON.parse(raw) as unknown;
    return Array.isArray(parsed) ? (parsed as T[]) : [];
  } catch {
    return [];
  }
}

function randomUuid(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, (c) => {
    const r = Math.floor(Math.random() * 16);
    const v = c === "x" ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
}

function randomBase64Key(byteLen: number): string {
  const bytes = new Uint8Array(byteLen);
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    crypto.getRandomValues(bytes);
  }
  let bin = "";
  for (const b of bytes) {
    bin += String.fromCharCode(b);
  }
  return btoa(bin);
}

function randomHex(bytesLen: number): string {
  const bytes = new Uint8Array(bytesLen);
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    crypto.getRandomValues(bytes);
  }
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function randomPassword(len = 20): string {
  const chars = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
  const bytes = new Uint8Array(len);
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    crypto.getRandomValues(bytes);
  }
  return Array.from(bytes, (b) => chars[b % chars.length]).join("");
}

function supportsTransport(proto: string): boolean {
  return proto === "vless" || proto === "vmess" || proto === "trojan";
}

function supportsSecurity(proto: string): boolean {
  return (
    proto === "vless" ||
    proto === "vmess" ||
    proto === "trojan" ||
    proto === "hysteria2" ||
    proto === "hysteria1" ||
    proto === "tuic" ||
    proto === "any-tls" ||
    proto === "slipstream" ||
    proto === "naive" ||
    proto === "dns-tunnel"
  );
}

function supportsReality(proto: string): boolean {
  return proto === "vless" || proto === "trojan";
}

function FormRow({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <div className="grid grid-cols-1 items-center gap-2 sm:grid-cols-[180px_1fr]">
      <div className="flex items-center gap-1.5 sm:justify-end sm:pe-3">
        <span className="text-[13px] font-medium text-[#FDFDFD]">{label}</span>
        {hint && (
          <span title={hint} className="text-[#6E6E6E]">
            <Info className="h-3.5 w-3.5" />
          </span>
        )}
      </div>
      <div className="min-w-0">{children}</div>
    </div>
  );
}

export interface InboundEditorModalProps {
  open: boolean;
  editing: InboundRecord | null;
  onClose: () => void;
  onSaved: () => void;
}

export function InboundEditorModal({
  open,
  editing,
  onClose,
  onSaved,
}: InboundEditorModalProps) {
  const { t } = useI18n();
  const targets = useInboundTargets(open, editing?.id);
  const [activeTab, setActiveTab] = useState<MainTab>("basics");
  const [tabDir, setTabDir] = useState(1);
  const [advancedSubTab, setAdvancedSubTab] = useState<AdvancedSubTab>("all");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [keygenBusy, setKeygenBusy] = useState(false);
  const [preview, setPreview] = useState<InboundPreviewResponse | null>(null);
  const [rawDraft, setRawDraft] = useState<string | null>(null);
  const [rawJsonError, setRawJsonError] = useState<string | null>(null);

  const [isEnabled, setIsEnabled] = useState(true);
  const [remark, setRemark] = useState("");
  const [protocol, setProtocol] = useState("vless");
  const [listen, setListen] = useState("");
  const [shareStrategy, setShareStrategy] = useState("panel_host");
  const [shareHostOverride, setShareHostOverride] = useState("");
  const [subSortOrder, setSubSortOrder] = useState("1");
  const [port, setPort] = useState("443");
  const [totalFlowGb, setTotalFlowGb] = useState("0");
  const [trafficReset, setTrafficReset] = useState("never");
  const [expireDate, setExpireDate] = useState("");
  const [allowAllUsers, setAllowAllUsers] = useState(true);

  const [vlessDecryption, setVlessDecryption] = useState("none");
  const [vlessEncryption, setVlessEncryption] = useState("none");
  const [vlessKeyMode, setVlessKeyMode] = useState("none");
  const contentRef = useRef<HTMLDivElement | null>(null);
  const [measuredHeight, setMeasuredHeight] = useState<number | "auto">("auto");
  const [clientUuid, setClientUuid] = useState("");
  const [clientPassword, setClientPassword] = useState("");
  const [clientUsername, setClientUsername] = useState("");
  const [flow, setFlow] = useState("none");
  const [vmessSecurity, setVmessSecurity] = useState("auto");
  const [ssMethod, setSsMethod] = useState("2022-blake3-aes-128-gcm");
  const [hy2UpMbps, setHy2UpMbps] = useState("100");
  const [hy2DownMbps, setHy2DownMbps] = useState("100");
  const [hy2ObfsPassword, setHy2ObfsPassword] = useState("");
  const [hy2PortHopping, setHy2PortHopping] = useState("");
  const [tuicCc, setTuicCc] = useState("bbr");
  const [tuicUdpMode, setTuicUdpMode] = useState("native");
  const [wgPrivateKey, setWgPrivateKey] = useState("");
  const [wgPublicKey, setWgPublicKey] = useState("");
  const [wgMtu, setWgMtu] = useState("1280");
  const [dnsProto, setDnsProto] = useState("dnstt");
  const [dnsDomain, setDnsDomain] = useState("");
  const [dnsResolvers, setDnsResolvers] = useState("8.8.8.8:53, 1.1.1.1:53");
  const [dnsSchedule, setDnsSchedule] = useState("round-robin");
  const [dnsRecordType, setDnsRecordType] = useState("TXT");
  const [dnsPrivateKey, setDnsPrivateKey] = useState("");
  const [dnsPublicKey, setDnsPublicKey] = useState("");
  const [dnsClientIdSize, setDnsClientIdSize] = useState("");
  const [dnsMaxQnameLen, setDnsMaxQnameLen] = useState("");
  const [dnsDnsttCompat, setDnsDnsttCompat] = useState(false);
  const [dnsMkey, setDnsMkey] = useState("");
  const [dnsEncryption, setDnsEncryption] = useState("aes-128-gcm");
  const [dnsAlpn, setDnsAlpn] = useState("picoquic_sample");
  const [dnsSni, setDnsSni] = useState("");
  const [shadowTlsHandshake, setShadowTlsHandshake] = useState("www.cloudflare.com");
  const [shadowTlsPort, setShadowTlsPort] = useState("443");
  const [shadowTlsDetour, setShadowTlsDetour] = useState("");
  const [tunnelTargetHost, setTunnelTargetHost] = useState("127.0.0.1");
  const [tunnelTargetPort, setTunnelTargetPort] = useState("443");
  const [fallbacks, setFallbacks] = useState<FallbackEntry[]>([]);

  const [transport, setTransport] = useState("tcp");
  const [proxyProtocol, setProxyProtocol] = useState(false);
  const [httpObfuscation, setHttpObfuscation] = useState(false);
  const [sockoptEnabled, setSockoptEnabled] = useState(false);
  const [sockoptDialMode, setSockoptDialMode] = useState("");
  const [tcpMasks, setTcpMasks] = useState<TcpMaskStep[]>([]);
  const [transportPath, setTransportPath] = useState("/");
  const [transportHost, setTransportHost] = useState("");
  const [wsEarlyDataHeader, setWsEarlyDataHeader] = useState("");
  const [wsMaxEarlyData, setWsMaxEarlyData] = useState("");
  const [grpcServiceName, setGrpcServiceName] = useState("grpc");
  const [grpcAuthority, setGrpcAuthority] = useState("");
  const [grpcMultiMode, setGrpcMultiMode] = useState(false);
  const [xhttpMode, setXhttpMode] = useState("auto");
  const [xhttpMaxPost, setXhttpMaxPost] = useState("");
  const [splitIp, setSplitIp] = useState(false);
  const [downloadIp, setDownloadIp] = useState("");
  const [downloadSni, setDownloadSni] = useState("");
  const [twoNodes, setTwoNodes] = useState(false);
  const [uploadNode, setUploadNode] = useState("");
  const [downloadNode, setDownloadNode] = useState("");
  const split = protocol === "vless" && transport === "xhttp" && splitIp;
  const paired = split && twoNodes;
  const [xhttp, setXhttp] = useState(() => readXhttp());
  const [uploadSecurity, setUploadSecurity] = useState(() => readSecurity());
  const [downloadSecurity, setDownloadSecurity] = useState(() => readSecurity());
  const [independent, setIndependent] = useState(false);
  const separate = paired && independent;
  const { security, sni, privateKey, publicKey, allowInsecure, certPath, keyPath } = uploadSecurity;
  const updateSecurity = (changes: Partial<SecurityDraft>) =>
    setUploadSecurity((current) => ({ ...current, ...changes }));
  const downloadName = separate
    ? downloadSecurity.sni.split(",").map((name) => name.trim()).find(Boolean) ?? ""
    : downloadSni.trim();
  const nodeOptions = targets.items.map((n) => ({ value: n.id, label: n.name + (n.is_local ? " · " + t("Local") : "") }));
  const loadXhttp = (tr: Record<string, unknown>) => {
    setXhttp(readXhttp(tr));
    const roles = tr.node_pair as Record<string, unknown> | undefined;
    setTwoNodes(!!roles);
    setUploadNode(typeof roles?.upload === "string" ? roles.upload : "");
    setDownloadNode(typeof roles?.download === "string" ? roles.download : "");
    const dl = tr.download_settings as Record<string, unknown> | undefined;
    setSplitIp(!!dl);
    setDownloadIp(typeof dl?.server === "string" ? dl.server : "");
    setDownloadSni(typeof dl?.server_name === "string" ? dl.server_name : "");
    const mode = typeof tr.mode === "string" ? tr.mode : "auto";
    setXhttpMode(dl && !["packet-up", "stream-up"].includes(mode) ? "stream-up" : mode);
    setXhttpMaxPost(tr.sc_max_each_post_bytes ? String(tr.sc_max_each_post_bytes) : "");
  };
  const loadSecurity = (tls: Record<string, unknown>) => {
    setUploadSecurity(readSecurity(tls));
    setIndependent(Boolean(tls.download));
    if (tls.download) setDownloadSni("");
    setDownloadSecurity(readSecurity(tls.download));
  };
  const [mkcpSeed, setMkcpSeed] = useState("");
  const [mkcpMtu, setMkcpMtu] = useState("1350");
  const [meekUrl, setMeekUrl] = useState("");

  const [sniffEnabled, setSniffEnabled] = useState(true);
  const [sniffOverride, setSniffOverride] = useState(false);
  const [sniffHttp, setSniffHttp] = useState(true);
  const [sniffTls, setSniffTls] = useState(true);
  const [sniffQuic, setSniffQuic] = useState(true);
  const [sniffDns, setSniffDns] = useState(false);
  const [sniffBittorrent, setSniffBittorrent] = useState(false);

  useEffect(() => {
    if (!open) return;
    targets.reset();
    setActiveTab("basics");
    setAdvancedSubTab("all");
    setErrorMsg(null);
    setRawDraft(null);
    setRawJsonError(null);
    setPreview(null);

    if (!editing) {
      setIsEnabled(true);
      setRemark("");
      setProtocol("vless");
      setListen("");
      setShareStrategy("panel_host");
      setShareHostOverride("");
      setSubSortOrder("1");
      setPort(String(Math.floor(Math.random() * 40000 + 10000)));
      setTotalFlowGb("0");
      setTrafficReset("never");
      setExpireDate("");
      setAllowAllUsers(true);
      setVlessDecryption("none");
      setVlessEncryption("none");
      setVlessKeyMode("none");
      setClientUuid(randomUuid());
      setClientPassword(randomPassword(20));
      setClientUsername("");
      setFlow("none");
      setVmessSecurity("auto");
      setSsMethod("2022-blake3-aes-128-gcm");
      setHy2UpMbps("100");
      setHy2DownMbps("100");
      setHy2ObfsPassword("");
      setHy2PortHopping("");
      setTuicCc("bbr");
      setTuicUdpMode("native");
      setWgPrivateKey("");
      setWgPublicKey("");
      setWgMtu("1280");
      setDnsProto("dnstt");
      setDnsDomain("");
      setDnsResolvers("8.8.8.8:53, 1.1.1.1:53");
      setDnsSchedule("round-robin");
      setDnsRecordType("TXT");
      setDnsPrivateKey("");
      setDnsPublicKey("");
      setDnsClientIdSize("");
      setDnsMaxQnameLen("");
      setDnsDnsttCompat(false);
      setDnsMkey("");
      setDnsEncryption("aes-128-gcm");
      setDnsAlpn("picoquic_sample");
      setDnsSni("");
      setShadowTlsHandshake("www.cloudflare.com");
      setShadowTlsPort("443");
      setShadowTlsDetour("");
      setTunnelTargetHost("127.0.0.1");
      setTunnelTargetPort("443");
      setFallbacks([]);
      setTransport("tcp");
      setProxyProtocol(false);
      setHttpObfuscation(false);
      setSockoptEnabled(false);
      setSockoptDialMode("");
      setTcpMasks([]);
      setTransportPath("/");
      setTransportHost("");
      setWsEarlyDataHeader("");
      setWsMaxEarlyData("");
      setGrpcServiceName("grpc");
      setGrpcAuthority("");
      setGrpcMultiMode(false);
      loadXhttp({});
      setMkcpSeed("");
      setMkcpMtu("1350");
      setMeekUrl("");
      loadSecurity({ server_name: "www.cloudflare.com", short_id: randomHex(8) });
      setSniffEnabled(true);
      setSniffOverride(false);
      setSniffHttp(true);
      setSniffTls(true);
      setSniffQuic(true);
      setSniffDns(false);
      setSniffBittorrent(false);
      return;
    }

    const settings = parseJsonObj(editing.settings_json);
    const tls = parseJsonObj(editing.tls_json);
    const tr = parseJsonObj(editing.transport_json);
    const sock = parseJsonObj(editing.sockopt_json);
    const fm = parseJsonObj(editing.finalmask_json);
    const sniffProtos = parseJsonArr<string>(editing.sniff_protocols_json);

    setIsEnabled(editing.is_enabled);
    setRemark(editing.remark || editing.tag);
    setProtocol(editing.protocol);
    setListen(editing.listen === "0.0.0.0" ? "" : editing.listen);
    setShareStrategy(editing.share_address_strategy || "panel_host");
    setShareHostOverride(editing.share_host_override ?? "");
    setSubSortOrder(String(editing.sub_sort_order || 1));
    setPort(String(editing.port));
    setTotalFlowGb(
      editing.traffic_limit_bytes > 0
        ? String(Math.round(editing.traffic_limit_bytes / (1024 * 1024 * 1024)))
        : "0",
    );
    setTrafficReset(editing.traffic_reset_strategy || "never");
    setExpireDate(editing.expire_at ? editing.expire_at.slice(0, 10) : "");
    setAllowAllUsers(editing.allow_all_users ?? true);

    const decVal = typeof settings.decryption === "string" ? settings.decryption : "none";
    const encVal = typeof settings.encryption === "string" ? settings.encryption : "none";
    setVlessDecryption(decVal);
    setVlessEncryption(encVal);
    if (decVal === "none" && encVal === "none") {
      setVlessKeyMode("none");
    } else if (encVal.includes(".xorpub.") || decVal.includes(".xorpub.")) {
      setVlessKeyMode("xorpub");
    } else if (encVal.includes(".native.") || decVal.includes(".native.")) {
      setVlessKeyMode("native");
    } else {
      setVlessKeyMode("custom");
    }
    setClientUuid(typeof settings.uuid === "string" ? settings.uuid : randomUuid());
    setClientPassword(typeof settings.password === "string" ? settings.password : "");
    setClientUsername(typeof settings.username === "string" ? settings.username : "");
    setFlow(typeof settings.flow === "string" ? settings.flow : "none");
    setVmessSecurity(typeof settings.security === "string" ? settings.security : "auto");
    setSsMethod(typeof settings.method === "string" ? settings.method : "2022-blake3-aes-128-gcm");
    setHy2UpMbps(settings.up_mbps ? String(settings.up_mbps) : "100");
    setHy2DownMbps(settings.down_mbps ? String(settings.down_mbps) : "100");
    setHy2ObfsPassword(typeof settings.obfs_password === "string" ? settings.obfs_password : "");
    setHy2PortHopping(typeof settings.port_hopping === "string" ? settings.port_hopping : "");
    setTuicCc(
      typeof settings.congestion_control === "string" ? settings.congestion_control : "bbr",
    );
    setTuicUdpMode(
      typeof settings.udp_relay_mode === "string" ? settings.udp_relay_mode : "native",
    );
    setWgPrivateKey(typeof settings.private_key === "string" ? settings.private_key : "");
    setWgPublicKey(typeof settings.public_key === "string" ? settings.public_key : "");
    setWgMtu(settings.mtu ? String(settings.mtu) : "1280");
    const resolvedDnsProto =
      editing.protocol !== "dns-tunnel" && isDnsTunnelProtocol(editing.protocol)
        ? editing.protocol
        : typeof settings.dns_protocol === "string"
          ? settings.dns_protocol
          : "dnstt";
    setDnsProto(resolvedDnsProto);
    setDnsDomain(typeof settings.domain === "string" ? settings.domain : "");
    setDnsResolvers(
      Array.isArray(settings.resolvers)
        ? settings.resolvers.join(", ")
        : typeof settings.resolvers === "string"
          ? settings.resolvers
          : "8.8.8.8:53, 1.1.1.1:53",
    );
    setDnsSchedule(typeof settings.schedule === "string" ? settings.schedule : "round-robin");
    setDnsRecordType(typeof settings.record_type === "string" ? settings.record_type : "TXT");
    setDnsPrivateKey(typeof settings.private_key === "string" ? settings.private_key : "");
    setDnsPublicKey(typeof settings.public_key === "string" ? settings.public_key : "");
    setDnsClientIdSize(settings.clientid_size ? String(settings.clientid_size) : "");
    setDnsMaxQnameLen(settings.max_qname_len ? String(settings.max_qname_len) : "");
    setDnsDnsttCompat(Boolean(settings.dnstt_compat));
    setDnsMkey(typeof settings.mkey === "string" ? settings.mkey : "");
    setDnsEncryption(typeof settings.encryption === "string" ? settings.encryption : "aes-128-gcm");
    setDnsAlpn(typeof settings.alpn === "string" ? settings.alpn : "picoquic_sample");
    setDnsSni(typeof settings.sni === "string" ? settings.sni : "");
    setShadowTlsHandshake(
      typeof settings.handshake_server === "string"
        ? settings.handshake_server
        : "www.cloudflare.com",
    );
    setShadowTlsPort(settings.handshake_port ? String(settings.handshake_port) : "443");
    setShadowTlsDetour(typeof settings.detour === "string" ? settings.detour : "");
    setTunnelTargetHost(
      typeof settings.target_host === "string" ? settings.target_host : "127.0.0.1",
    );
    setTunnelTargetPort(settings.target_port ? String(settings.target_port) : "443");
    setFallbacks(parseJsonArr<FallbackEntry>(editing.fallbacks_json));

    const trType = typeof tr.type === "string" ? tr.type : "tcp";
    setTransport(trType);
    setProxyProtocol(Boolean(tr.accept_proxy_protocol));
    setHttpObfuscation(trType === "tcp-http");
    setSockoptEnabled(Object.keys(sock).length > 0);
    setSockoptDialMode(typeof sock.dial_mode === "string" ? sock.dial_mode : "");
    setTcpMasks(Array.isArray(fm.tcp) ? (fm.tcp as TcpMaskStep[]) : []);
    setTransportPath(typeof tr.path === "string" ? tr.path : "/");
    setTransportHost(typeof tr.host === "string" ? tr.host : "");
    setWsEarlyDataHeader(
      typeof tr.early_data_header === "string" ? tr.early_data_header : "",
    );
    setWsMaxEarlyData(tr.max_early_data ? String(tr.max_early_data) : "");
    setGrpcServiceName(typeof tr.service_name === "string" ? tr.service_name : "grpc");
    setGrpcAuthority(typeof tr.authority === "string" ? tr.authority : "");
    setGrpcMultiMode(Boolean(tr.multi_mode));
    loadXhttp(tr);
    setMkcpSeed(typeof tr.seed === "string" ? tr.seed : "");
    setMkcpMtu(tr.mtu ? String(tr.mtu) : "1350");
    setMeekUrl(typeof tr.url === "string" ? tr.url : "");

    loadSecurity(tls);

    setSniffEnabled(editing.sniff_enabled);
    setSniffOverride(editing.sniff_override_destination);
    setSniffHttp(sniffProtos.length === 0 || sniffProtos.includes("http"));
    setSniffTls(sniffProtos.length === 0 || sniffProtos.includes("tls"));
    setSniffQuic(sniffProtos.length === 0 || sniffProtos.includes("quic"));
    setSniffDns(sniffProtos.includes("dns"));
    setSniffBittorrent(sniffProtos.includes("bittorrent"));
  }, [open, editing]);

  const builtPayload = useMemo<UpsertInboundRequest>(() => {
    const parsedPort = Number(port) || 443;
    const effectiveTransport =
      transport === "tcp" && httpObfuscation ? "tcp-http" : transport;

    const settings: Record<string, unknown> = {};
    if (protocol === "vless") {
      settings.uuid = clientUuid.trim() || randomUuid();
      settings.decryption = vlessDecryption.trim() || "none";
      settings.encryption = vlessEncryption.trim() || "none";
      if (
        effectiveTransport === "tcp" &&
        (security === "tls" || security === "reality") &&
        flow !== "none"
      ) {
        settings.flow = flow;
      }
    } else if (protocol === "vmess") {
      settings.uuid = clientUuid.trim() || randomUuid();
      settings.security = vmessSecurity;
    } else if (protocol === "trojan" || protocol === "any-tls") {
      settings.password = clientPassword.trim() || randomPassword(20);
    } else if (protocol === "shadowsocks") {
      settings.method = ssMethod;
      const keyBytes = ssMethod.includes("128") ? 16 : 32;
      settings.password = clientPassword.trim() || randomBase64Key(keyBytes);
    } else if (protocol === "hysteria2") {
      settings.password = clientPassword.trim() || randomPassword(20);
      const up = Number(hy2UpMbps);
      const down = Number(hy2DownMbps);
      if (Number.isFinite(up) && up > 0) settings.up_mbps = up;
      if (Number.isFinite(down) && down > 0) settings.down_mbps = down;
      if (hy2ObfsPassword.trim()) {
        settings.obfs_type = "salamander";
        settings.obfs_password = hy2ObfsPassword.trim();
      }
      if (hy2PortHopping.trim()) settings.port_hopping = hy2PortHopping.trim();
    } else if (protocol === "hysteria1") {
      settings.auth_str = clientPassword.trim() || randomPassword(20);
      settings.up_mbps = Number(hy2UpMbps) || 50;
      settings.down_mbps = Number(hy2DownMbps) || 100;
    } else if (protocol === "tuic") {
      settings.uuid = clientUuid.trim() || randomUuid();
      settings.password = clientPassword.trim() || randomPassword(20);
      settings.congestion_control = tuicCc;
      settings.udp_relay_mode = tuicUdpMode;
    } else if (protocol === "wire-guard") {
      if (wgPrivateKey.trim()) settings.private_key = wgPrivateKey.trim();
      if (wgPublicKey.trim()) settings.public_key = wgPublicKey.trim();
      settings.mtu = Number(wgMtu) || 1280;
    } else if (isDnsTunnelProtocol(protocol)) {
      const effectiveDnsProto = protocol === "dns-tunnel" ? dnsProto : protocol;
      settings.dns_protocol = effectiveDnsProto;
      settings.domain = dnsDomain.trim() || "t.example.com";
      const resolverList = dnsResolvers
        .split(",")
        .map((r) => r.trim())
        .filter(Boolean);
      if (resolverList.length > 0) settings.resolvers = resolverList;
      if (dnsSchedule.trim()) settings.schedule = dnsSchedule.trim();
      if (dnsRecordType.trim()) settings.record_type = dnsRecordType.trim();
      if (dnsPrivateKey.trim()) settings.private_key = dnsPrivateKey.trim();
      if (dnsPublicKey.trim()) settings.public_key = dnsPublicKey.trim();
      if (Number(dnsClientIdSize) > 0) settings.clientid_size = Number(dnsClientIdSize);
      if (Number(dnsMaxQnameLen) > 0) settings.max_qname_len = Number(dnsMaxQnameLen);
      if (dnsDnsttCompat) settings.dnstt_compat = true;
      if (dnsMkey.trim()) settings.mkey = dnsMkey.trim();
      if (effectiveDnsProto === "masterdns" || effectiveDnsProto === "iodine") {
        settings.encryption = dnsEncryption;
      }
      if (effectiveDnsProto === "slipstream") {
        if (dnsAlpn.trim()) settings.alpn = dnsAlpn.trim();
        if (dnsSni.trim()) settings.sni = dnsSni.trim();
      }
    } else if (protocol === "shadow-tls") {
      settings.version = 3;
      settings.handshake_server = shadowTlsHandshake.trim() || "www.cloudflare.com";
      settings.handshake_port = Number(shadowTlsPort) || 443;
      if (clientPassword.trim()) settings.password = clientPassword.trim();
      if (shadowTlsDetour.trim()) settings.detour = shadowTlsDetour.trim();
    } else if (protocol === "tunnel") {
      settings.target_host = tunnelTargetHost.trim() || "127.0.0.1";
      settings.target_port = Number(tunnelTargetPort) || 443;
    } else if (
      protocol === "naive" ||
      protocol === "mieru" ||
      protocol === "socks" ||
      protocol === "http" ||
      protocol === "mixed"
    ) {
      if (clientUsername.trim()) settings.username = clientUsername.trim();
      if (clientPassword.trim()) settings.password = clientPassword.trim();
    }

    const tlsObj = supportsSecurity(protocol)
      ? writeSecurity(uploadSecurity, separate ? downloadSecurity : undefined)
      : { enabled: false, security: "none" };

    let trObj: Record<string, unknown> = { type: effectiveTransport };
    if (supportsTransport(protocol)) {
      if (proxyProtocol) trObj.accept_proxy_protocol = true;
      if (effectiveTransport === "worker-ws") {
        trObj.path = transportPath.trim();
        trObj.host = shareHostOverride.trim();
        tlsObj.server_name = shareHostOverride.trim();
      } else if (effectiveTransport === "ws") {
        trObj.path = transportPath.trim() || "/";
        if (transportHost.trim()) trObj.host = transportHost.trim();
        if (wsEarlyDataHeader.trim()) trObj.early_data_header = wsEarlyDataHeader.trim();
        const med = Number(wsMaxEarlyData);
        if (Number.isFinite(med) && med > 0) trObj.max_early_data = med;
      } else if (effectiveTransport === "http-upgrade" || effectiveTransport === "tcp-http") {
        trObj.path = transportPath.trim() || "/";
        if (transportHost.trim()) trObj.host = transportHost.trim();
      } else if (effectiveTransport === "xhttp") {
        trObj.path = transportPath.trim() || "/";
        if (transportHost.trim()) trObj.host = transportHost.trim();
        trObj.mode = xhttpMode;
        const maxPost = Number(xhttpMaxPost);
        if (Number.isFinite(maxPost) && maxPost > 0) trObj.sc_max_each_post_bytes = maxPost;
        trObj = writeXhttp(
          xhttp,
          trObj,
          split ? { server: downloadIp.trim(), ...(downloadName && { server_name: downloadName }) } : undefined,
          paired ? { upload: uploadNode, download: downloadNode } : undefined,
        );
      } else if (effectiveTransport === "grpc") {
        trObj.service_name = grpcServiceName.trim() || "grpc";
        if (grpcAuthority.trim()) trObj.authority = grpcAuthority.trim();
        if (grpcMultiMode) trObj.multi_mode = true;
      } else if (effectiveTransport === "mkcp") {
        trObj.mtu = Number(mkcpMtu) || 1350;
        if (mkcpSeed.trim()) trObj.seed = mkcpSeed.trim();
      } else if (effectiveTransport === "meek") {
        if (meekUrl.trim()) trObj.url = meekUrl.trim();
        if (transportHost.trim()) trObj.host = transportHost.trim();
        if (transportPath.trim()) trObj.path = transportPath.trim();
      }
    }

    const sniffProtos: string[] = [];
    if (sniffHttp) sniffProtos.push("http");
    if (sniffTls) sniffProtos.push("tls");
    if (sniffQuic) sniffProtos.push("quic");
    if (sniffDns) sniffProtos.push("dns");
    if (sniffBittorrent) sniffProtos.push("bittorrent");

    const sockObj: Record<string, unknown> = {};
    if (sockoptEnabled && sockoptDialMode.trim()) {
      sockObj.dial_mode = sockoptDialMode.trim();
    }

    const finalmaskObj = tcpMasks.length > 0 ? { tcp: tcpMasks } : {};
    const flowBytes = Math.max(0, Math.round((Number(totalFlowGb) || 0) * 1024 * 1024 * 1024));
    const tagVal =
      editing?.tag || remark.trim() || `in-${parsedPort}-${effectiveTransport}`;

    return {
      tag: tagVal,
      remark: remark.trim() || tagVal,
      protocol,
      listen: listen.trim() || "0.0.0.0",
      port: parsedPort,
      share_address_strategy: shareStrategy,
      share_host_override: shareHostOverride.trim() || null,
      sub_sort_order: Number(subSortOrder) || 1,
      traffic_limit_bytes: flowBytes,
      traffic_reset_strategy: trafficReset,
      expire_at: expireDate ? new Date(`${expireDate}T23:59:59Z`).toISOString() : null,
      settings_json: effectiveTransport === "worker-ws" ? "{}" : JSON.stringify(settings),
      tls_json: JSON.stringify(tlsObj),
      transport_json: JSON.stringify(trObj),
      sniff_enabled: sniffEnabled,
      sniff_override_destination: sniffOverride,
      sniff_protocols_json: JSON.stringify(sniffProtos),
      sockopt_json: JSON.stringify(sockObj),
      finalmask_json: JSON.stringify(finalmaskObj),
      fallbacks_json: JSON.stringify(fallbacks),
      allow_all_users: allowAllUsers,
      is_enabled: isEnabled,
    };
  }, [
    port,
    transport,
    httpObfuscation,
    protocol,
    clientUuid,
    vlessDecryption,
    vlessEncryption,
    security,
    flow,
    vmessSecurity,
    clientPassword,
    ssMethod,
    hy2UpMbps,
    hy2DownMbps,
    hy2ObfsPassword,
    hy2PortHopping,
    tuicCc,
    tuicUdpMode,
    wgPrivateKey,
    wgPublicKey,
    wgMtu,
    dnsProto,
    dnsDomain,
    dnsPrivateKey,
    dnsPublicKey,
    shadowTlsHandshake,
    shadowTlsPort,
    shadowTlsDetour,
    tunnelTargetHost,
    tunnelTargetPort,
    clientUsername,
    uploadSecurity,
    downloadSecurity,
    separate,
    xhttp,
    proxyProtocol,
    transportPath,
    transportHost,
    wsEarlyDataHeader,
    wsMaxEarlyData,
    split,
    paired,
    uploadNode,
    downloadNode,
    downloadIp,
    downloadName,
    xhttpMode,
    xhttpMaxPost,
    grpcServiceName,
    grpcAuthority,
    grpcMultiMode,
    mkcpMtu,
    mkcpSeed,
    meekUrl,
    sniffHttp,
    sniffTls,
    sniffQuic,
    sniffDns,
    sniffBittorrent,
    sockoptEnabled,
    sockoptDialMode,
    tcpMasks,
    totalFlowGb,
    editing?.tag,
    remark,
    listen,
    shareStrategy,
    shareHostOverride,
    subSortOrder,
    trafficReset,
    expireDate,
    sniffEnabled,
    sniffOverride,
    fallbacks,
    allowAllUsers,
    isEnabled,
  ]);

  useEffect(() => {
    if (!open) return;
    let active = true;
    const timer = window.setTimeout(() => {
      void proxyApi
        .previewInbound(builtPayload)
        .then((result) => { if (active) setPreview(result); })
        .catch(() => { if (active) setPreview(null); });
    }, 220);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [open, builtPayload]);

  useEffect(() => {
    if (errorMsg) contentRef.current?.parentElement?.scrollTo(0, 0);
  }, [errorMsg]);

  const switchTab = (next: MainTab) => {
    const curIdx = MAIN_TABS.findIndex((t) => t.id === activeTab);
    const nextIdx = MAIN_TABS.findIndex((t) => t.id === next);
    setTabDir(nextIdx >= curIdx ? 1 : -1);
    setActiveTab(next);
    contentRef.current?.parentElement?.scrollTo(0, 0);
  };

  const handleProtocolChange = (nextProto: string) => {
    setProtocol(nextProto);
    if (transport === "worker-ws") setTransport("tcp");
    if (nextProto === "vless") {
      setTransport("tcp");
      if (!clientUuid) setClientUuid(randomUuid());
    } else if (nextProto === "vmess") {
      updateSecurity({ security: "none" });
      setTransport("ws");
      setTransportPath("/vmess");
      if (!clientUuid) setClientUuid(randomUuid());
    } else if (nextProto === "trojan" || nextProto === "any-tls" || nextProto === "naive") {
      updateSecurity({ security: "tls", alpn: "h2,http/1.1" });
      if (!clientPassword) setClientPassword(randomPassword(20));
    } else if (nextProto === "shadowsocks") {
      updateSecurity({ security: "none" });
      setSsMethod("2022-blake3-aes-128-gcm");
      setClientPassword(randomBase64Key(16));
    } else if (nextProto === "hysteria2" || nextProto === "hysteria1") {
      updateSecurity({ security: "tls", alpn: "h3" });
      if (!clientPassword) setClientPassword(randomPassword(20));
    } else if (nextProto === "tuic") {
      updateSecurity({ security: "tls", alpn: "h3" });
      if (!clientUuid) setClientUuid(randomUuid());
      if (!clientPassword) setClientPassword(randomPassword(20));
    } else {
      updateSecurity({ security: "none" });
    }
  };

  useEffect(() => {
    if (!open) {
      setMeasuredHeight("auto");
      return;
    }
    const el = contentRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const update = () => {
      const next = Math.ceil(el.getBoundingClientRect().height);
      if (next > 0) {
        setMeasuredHeight(next);
      }
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => observer.disconnect();
  }, [open, activeTab]);

  const handleGenerateVlessKeys = async (modeOverride?: string) => {
    const mode = modeOverride ?? vlessKeyMode;
    setKeygenBusy(true);
    try {
      const res = await api.zurvanKeygenStructured("vlessenc");
      if (mode === "xorpub" && res.vless_xorpub_dec && res.vless_xorpub_enc) {
        setVlessDecryption(res.vless_xorpub_dec);
        setVlessEncryption(res.vless_xorpub_enc);
      } else if (res.vless_decryption && res.vless_encryption) {
        setVlessDecryption(res.vless_decryption);
        setVlessEncryption(res.vless_encryption);
      }
      toast.success(t("Generated VLESS encryption keypair"));
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Key generation failed"));
    } finally {
      setKeygenBusy(false);
    }
  };

  const handleVlessPresetChange = (nextMode: string) => {
    setVlessKeyMode(nextMode);
    if (nextMode === "none") {
      setVlessDecryption("none");
      setVlessEncryption("none");
      return;
    }
    if (nextMode === "native" || nextMode === "xorpub") {
      void handleGenerateVlessKeys(nextMode);
    }
  };

  const handleGenerateWgKeys = async () => {
    setKeygenBusy(true);
    try {
      const res = await api.zurvanKeygenStructured("x25519");
      if (res.wg_private) setWgPrivateKey(res.wg_private);
      if (res.wg_public) setWgPublicKey(res.wg_public);
      toast.success(t("Generated WireGuard keypair"));
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Key generation failed"));
    } finally {
      setKeygenBusy(false);
    }
  };

  const handleGenerateDnsKeys = async () => {
    setKeygenBusy(true);
    try {
      const res = await api.zurvanKeygenStructured("dnstt");
      if (res.dnstt_private) setDnsPrivateKey(res.dnstt_private);
      if (res.dnstt_public) setDnsPublicKey(res.dnstt_public);
      toast.success(t("Generated Noise keypair"));
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Key generation failed"));
    } finally {
      setKeygenBusy(false);
    }
  };

  const handleSave = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    const parsedPort = Number(port);
    if (!Number.isInteger(parsedPort) || parsedPort < 1 || parsedPort > 65535) {
      setErrorMsg(t("Port must be between 1 and 65535."));
      switchTab("basics");
      return;
    }
    if (
      supportsSecurity(protocol) &&
      security === "reality" &&
      (!privateKey.trim() || !publicKey.trim())
    ) {
      setErrorMsg(t("REALITY requires a private key and a public key. Generate a keypair on the Security tab."));
      switchTab("security");
      return;
    }

    if (supportsTransport(protocol) && transport === "xhttp") {
      const up = tuningError(xhttp.upload);
      const down = split && tuningError(xhttp.download);
      if (up || down) {
        setErrorMsg(t(up ? "Upload" : "Download") + " · " + t(up || down || ""));
        switchTab("stream");
        return;
      }
    }
    if (split) {
      if (vlessDecryption.trim() !== "none" || vlessEncryption.trim() !== "none") {
        setErrorMsg(t("Set VLESS encryption to None for Split-IP."));
        switchTab("protocol");
        return;
      }
      if (!downloadIp.trim() || !shareHostOverride.trim() || shareHostOverride.trim() === downloadIp.trim() || shareStrategy !== "custom") {
        setErrorMsg(t("Enter distinct upload and download IP addresses."));
        switchTab("stream");
        return;
      }
      if (paired && (!uploadNode || !downloadNode || uploadNode === downloadNode)) {
        setErrorMsg(t("Select two different nodes for upload and download."));
        switchTab("stream");
        return;
      }
      const expectedListen = shareHostOverride.includes(":") ? "::" : "0.0.0.0";
      if ((listen.trim() || "0.0.0.0") !== expectedListen && !(paired && listen.trim() === shareHostOverride.trim())) {
        setErrorMsg(t("Set Listen to {address}.", { address: expectedListen }));
        switchTab("basics");
        return;
      }
      if (paired && xhttp.port.trim() && (!/^\d+$/.test(xhttp.port.trim()) || Number(xhttp.port) < 1 || Number(xhttp.port) > 65535)) {
        setErrorMsg(t("Download port must be between 1 and 65535."));
        switchTab("stream");
        return;
      }
      if ([transportPath, paired ? xhttp.path : ""].some((path) => path.trim() && !/^\/[a-z0-9_./-]*$/i.test(path.trim()))) {
        setErrorMsg(t("Start each path with / and use only letters, numbers, dots, slashes, underscores or hyphens."));
        switchTab("stream");
        return;
      }
      if (xhttpMaxPost && (!Number.isInteger(Number(xhttpMaxPost)) || Number(xhttpMaxPost) < 1 || Number(xhttpMaxPost) > 4194304)) {
        setErrorMsg(t("Max POST bytes must be between 1 and 4194304."));
        switchTab("stream");
        return;
      }
      const up = securityError(uploadSecurity);
      const down = separate && securityError(downloadSecurity);
      if (up || down) {
        setErrorMsg(t(up ? "Upload" : "Download") + " · " + t(up || down || ""));
        switchTab("security");
        return;
      }
      if (!separate && security === "reality" && downloadName && !sni.split(",").some((name) => name.trim() === downloadName)) {
        setErrorMsg(t("Add the download SNI to the shared REALITY server names or use separate download security."));
        switchTab("security");
        return;
      }
    }

    if (transport === "worker-ws") {
      if (parsedPort !== 443 || allowAllUsers || shareStrategy !== "custom") {
        setErrorMsg("Workers require port 443, a custom share host and explicit user assignments.");
        switchTab("basics");
        return;
      }
      if (!shareHostOverride.trim() || !/^\/[A-Za-z0-9_-]{1,96}$/.test(transportPath.trim()) || proxyProtocol) {
        setErrorMsg("Enter the Worker hostname and a path such as /service. Disable Proxy Protocol.");
        switchTab("stream");
        return;
      }
      if (security !== "tls" || allowInsecure || !certPath.trim() || !keyPath.trim()) {
        setErrorMsg("Set TLS, verify the certificate and provide the origin certificate and key paths.");
        switchTab("security");
        return;
      }
    }

    setSaving(true);
    try {
      let savedId = editing?.id;
      if (savedId) await proxyApi.updateInbound(savedId, builtPayload);
      else savedId = (await proxyApi.createInbound(builtPayload)).id;
      try {
        if (paired) await targets.refresh();
        else if (protocol === "vless") await targets.apply(savedId);
        toast.success(targets.fa ? "اینباند ذخیره شد" : "Inbound saved");
      } catch (failure) {
        toast.error((targets.fa ? "اینباند ذخیره شد ولی تخصیص انجام نشد. در نودها دوباره تلاش کنید. " : "Inbound saved. Retry assignment in Nodes. ") + String(failure), {duration:10000});
      }
      onSaved();
      onClose();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Failed to save inbound");
    } finally {
      setSaving(false);
    }
  };

  const advancedObject = useMemo(() => {
    const settingsObj = parseJsonObj(builtPayload.settings_json);
    const tlsObj = parseJsonObj(builtPayload.tls_json);
    const trObj = parseJsonObj(builtPayload.transport_json);
    const sniffObj = {
      enabled: builtPayload.sniff_enabled,
      overrideDestination: builtPayload.sniff_override_destination,
      destOverride: parseJsonArr<string>(builtPayload.sniff_protocols_json ?? "[]"),
    };
    if (advancedSubTab === "settings") {
      return settingsObj;
    }
    if (advancedSubTab === "stream") {
      return { transport: trObj, tls: tlsObj };
    }
    if (advancedSubTab === "sniffing") {
      return sniffObj;
    }
    return {
      listen: builtPayload.listen,
      port: builtPayload.port,
      protocol: builtPayload.protocol,
      tag: builtPayload.tag,
      settings: settingsObj,
      sniffing: sniffObj,
      streamSettings: {
        network: trObj.type ?? "tcp",
        security: tlsObj.security ?? "none",
        transport: trObj,
        tls: tlsObj,
      },
    };
  }, [advancedSubTab, builtPayload]);
  const advancedEditorValue = useMemo(() => advancedSubTab === "toml"
    ? maskToml(preview?.zurvan_toml ?? "")
    : JSON.stringify(maskPreview(advancedObject), null, 2), [advancedSubTab, advancedObject, preview]);

  const applyRawJsonDraft = () => {
    if (!rawDraft) return;
    setRawJsonError(null);
    try {
      const draft = JSON.parse(rawDraft) as Record<string, unknown>;
      if (!draft || typeof draft !== "object" || Array.isArray(draft)) {
        setRawJsonError("JSON root must be an object.");
        return;
      }
      const parsed = restorePreview(draft, advancedObject);
      if (advancedSubTab === "settings") {
        if (typeof parsed.decryption === "string") setVlessDecryption(parsed.decryption);
        if (typeof parsed.encryption === "string") setVlessEncryption(parsed.encryption);
        if (typeof parsed.flow === "string") setFlow(parsed.flow);
        if (typeof parsed.password === "string") setClientPassword(parsed.password);
        if (typeof parsed.method === "string") setSsMethod(parsed.method);
        if (typeof parsed.uuid === "string") setClientUuid(parsed.uuid);
      } else if (advancedSubTab === "sniffing") {
        if (typeof parsed.enabled === "boolean") setSniffEnabled(parsed.enabled);
        if (typeof parsed.overrideDestination === "boolean") {
          setSniffOverride(parsed.overrideDestination);
        }
      } else if (advancedSubTab === "all") {
        if (typeof parsed.listen === "string") setListen(parsed.listen === "0.0.0.0" ? "" : parsed.listen);
        if (typeof parsed.port === "number") setPort(String(parsed.port));
        if (typeof parsed.tag === "string") setRemark(parsed.tag);
        if (typeof parsed.protocol === "string") setProtocol(parsed.protocol);
        const s = parsed.settings as Record<string, unknown> | undefined;
        if (s && typeof s === "object") {
          if (typeof s.decryption === "string") setVlessDecryption(s.decryption);
          if (typeof s.encryption === "string") setVlessEncryption(s.encryption);
          if (typeof s.flow === "string") setFlow(s.flow);
        }
      }
      const stream = advancedSubTab === "stream" ? parsed : parsed.streamSettings as Record<string, unknown> | undefined;
      if (stream && (advancedSubTab === "stream" || advancedSubTab === "all")) {
        const tr = stream.transport as Record<string, unknown> | undefined;
        const tls = stream.tls as Record<string, unknown> | undefined;
        if (tr && typeof tr === "object") {
          if (typeof tr.type === "string") setTransport(tr.type);
          setTransportPath(typeof tr.path === "string" ? tr.path : "/");
          setTransportHost(typeof tr.host === "string" ? tr.host : "");
          if (typeof tr.service_name === "string") setGrpcServiceName(tr.service_name);
          loadXhttp(tr);
        }
        if (tls && typeof tls === "object") loadSecurity(tls);
      }
      setRawDraft(null);
      toast.success(t("Applied JSON edits to inbound form"));
    } catch (err) {
      setRawJsonError(err instanceof Error ? err.message : t("Invalid JSON"));
    }
  };

  const fallbacksAvailable =
    (protocol === "vless" || protocol === "trojan") &&
    transport === "tcp" &&
    !httpObfuscation &&
    (security === "tls" || security === "reality");

  if (typeof document === "undefined") return null;

  return createPortal(
    <AnimatePresence>
      {open && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.16, ease: EASE_OUT }}
          className="fixed inset-0 z-[100] flex items-center justify-center bg-black/75 p-4"
        >
          <motion.div
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.96, y: 8 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="flex max-h-[90vh] w-full max-w-3xl flex-col overflow-hidden rounded-xl border border-[#6E6E6E]/35 bg-[#242424] text-[#FDFDFD] shadow-2xl"
          >
            <div className="flex items-center justify-between px-6 pt-5 pb-3">
              <h2 className="text-base font-semibold tracking-tight text-[#FDFDFD]">
                {t(editing ? "Edit Inbound" : "Add Inbound")}
              </h2>
              <button
                type="button"
                onClick={onClose}
                className="flex h-8 w-8 items-center justify-center rounded-lg bg-transparent text-[#6E6E6E] transition-colors duration-150 hover:text-[#FDFDFD]"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="grid shrink-0 grid-cols-3 items-center gap-1 border-b border-[#6E6E6E]/25 px-3 sm:flex sm:px-6">
              {MAIN_TABS.map((tab) => {
                const isActive = activeTab === tab.id;
                return (
                  <button
                    key={tab.id}
                    type="button"
                    onClick={() => switchTab(tab.id)}
                    className={`relative px-1 py-2 text-xs font-medium transition-colors duration-150 sm:px-3.5 sm:py-2.5 sm:text-[13px] ${
                      isActive ? "text-[#007BB5]" : "text-[#FDFDFD]/70 hover:text-[#FDFDFD]"
                    }`}
                  >
                    {t(tab.label)}
                    {isActive && (
                      <motion.div
                        layoutId="inbound-tab-underline"
                        transition={SPRING_RAIL}
                        className="absolute right-0 bottom-0 left-0 h-[2px] bg-[#007BB5]"
                      />
                    )}
                  </button>
                );
              })}
            </div>

            <form onSubmit={(e) => void handleSave(e)} className="flex min-h-0 flex-1 flex-col">
              {(() => {
                const maxBodyHeight =
                  typeof window !== "undefined" ? Math.max(320, window.innerHeight - 240) : 640;
                const targetHeight =
                  measuredHeight === "auto"
                    ? "auto"
                    : Math.min(measuredHeight, maxBodyHeight);
                return (
                  <motion.div
                    animate={{ height: targetHeight }}
                    transition={{ type: "spring", stiffness: 360, damping: 34, mass: 0.9 }}
                    className="overflow-y-auto overflow-x-hidden"
                  >
                    <div ref={contentRef} className="px-4 py-5 sm:px-6">
                {errorMsg && (
                  <div className="mb-4">
                    <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />
                  </div>
                )}

                <AnimatePresence mode="wait" initial={false}>
                  <motion.div
                    key={activeTab}
                    initial={{ opacity: 0, x: tabDir * 12 }}
                    animate={{ opacity: 1, x: 0 }}
                    exit={{ opacity: 0, x: tabDir * -12 }}
                    transition={{ duration: 0.16, ease: EASE_OUT }}
                    className="space-y-4"
                  >
                    {activeTab === "basics" && (
                      <>
                        <FormRow label="Enabled">
                          <Switch checked={isEnabled} onCheckedChange={setIsEnabled} />
                        </FormRow>
                        <FormRow label="Remark">
                          <Input
                            value={remark}
                            onChange={(e) => setRemark(e.target.value)}
                            placeholder="USA | VLESS Reality"
                          />
                        </FormRow>
                        <FormRow label="Protocol">
                          <AppSelect
                            value={protocol}
                            onValueChange={handleProtocolChange}
                            options={ALL_PROTOCOLS.map((p) => ({ value: p.id, label: p.label }))}
                          />
                        </FormRow>
                        <FormRow
                          label="Address"
                          hint="IP interface to bind. Leave blank to listen on all interfaces (0.0.0.0)."
                        >
                          <Input
                            dir="ltr"
                            value={listen}
                            onChange={(e) => setListen(e.target.value)}
                            placeholder="Leave blank to listen on all IPs"
                            className="font-mono"
                          />
                        </FormRow>
                        <FormRow
                          label="Share Address Strategy"
                          hint="Controls which host or domain is embedded into generated client Share URIs."
                        >
                          <AppSelect
                            value={shareStrategy}
                            onValueChange={setShareStrategy}
                            options={SHARE_STRATEGIES}
                          />
                        </FormRow>
                        {shareStrategy === "custom" && (
                          <FormRow label="Custom Share Host">
                            <Input
                              dir="ltr"
                              value={shareHostOverride}
                              onChange={(e) => setShareHostOverride(e.target.value)}
                              placeholder="tun02.example.com"
                              className="font-mono"
                            />
                          </FormRow>
                        )}
                        <FormRow
                          label="Subscription Sort Order"
                          hint="Lower numbers appear first in user subscriptions."
                        >
                          <Input
                            type="number"
                            value={subSortOrder}
                            onChange={(e) => setSubSortOrder(e.target.value)}
                            className="w-32 font-mono"
                          />
                        </FormRow>
                        <FormRow label={t(split ? "Upload Port" : "Port")}>
                          <div className="flex items-center gap-2">
                            <Input
                              type="number"
                              dir="ltr"
                              value={port}
                              onChange={(e) => setPort(e.target.value)}
                              className="w-40 font-mono"
                            />
                            <Button
                              type="button"
                              variant="secondary"
                              onClick={() =>
                                setPort(String(Math.floor(Math.random() * 45000 + 10000)))
                              }
                            >
                              <Dices className="h-4 w-4" />
                            </Button>
                          </div>
                        </FormRow>
                        <FormRow label="Total Flow (GB)" hint="0 means unlimited traffic.">
                          <Input
                            type="number"
                            value={totalFlowGb}
                            onChange={(e) => setTotalFlowGb(e.target.value)}
                            className="w-40 font-mono"
                          />
                        </FormRow>
                        <FormRow label="Traffic Reset">
                          <AppSelect
                            value={trafficReset}
                            onValueChange={setTrafficReset}
                            options={RESET_STRATEGIES}
                          />
                        </FormRow>
                        <FormRow label="Duration">
                          <Input
                            type="date"
                            value={expireDate}
                            onChange={(e) => setExpireDate(e.target.value)}
                            className="font-mono"
                          />
                        </FormRow>
                        <FormRow
                          label="Allow All Active Users"
                          hint="When enabled, all active Didvan users can connect to this inbound."
                        >
                          <Switch checked={allowAllUsers} onCheckedChange={setAllowAllUsers} />
                        </FormRow>
                        {protocol === "vless" && !paired && targets.field}
                      </>
                    )}

                    {activeTab === "protocol" && (
                      <>
                        {protocol === "vless" && transport === "worker-ws" && (
                          <p className="text-sm text-muted-foreground">
                            Assign each subscriber explicitly. Worker inbounds use standard VLESS without a default user or Vision.
                          </p>
                        )}
                        {protocol === "vless" && transport !== "worker-ws" && (
                          <>
                            <FormRow
                              label="VLESS Encryption"
                              hint="Post-quantum ML-KEM-768 + X25519 0-RTT encryption for VLESS payloads."
                            >
                              <div className="flex flex-wrap items-center gap-2">
                                <div className="min-w-[240px] flex-1">
                                  <AppSelect
                                    value={vlessKeyMode}
                                    onValueChange={handleVlessPresetChange}
                                    options={VLESS_ENCRYPTION_PRESETS}
                                  />
                                </div>
                                {vlessKeyMode !== "none" && (
                                  <>
                                    <Button
                                      type="button"
                                      onClick={() => void handleGenerateVlessKeys()}
                                      disabled={keygenBusy}
                                    >
                                      <KeyRound className="h-3.5 w-3.5" />
                                      Regenerate
                                    </Button>
                                    <Button
                                      type="button"
                                      variant="danger"
                                      onClick={() => handleVlessPresetChange("none")}
                                    >
                                      Clear
                                    </Button>
                                  </>
                                )}
                              </div>
                            </FormRow>
                            <AnimatePresence initial={false}>
                              {vlessKeyMode !== "none" && (
                                <motion.div
                                  initial={{ opacity: 0, height: 0 }}
                                  animate={{ opacity: 1, height: "auto" }}
                                  exit={{ opacity: 0, height: 0 }}
                                  transition={{ duration: 0.2, ease: EASE_OUT }}
                                  className="space-y-4 overflow-hidden"
                                >
                                  <FormRow
                                    label="Decryption (Server)"
                                    hint="Private server key written into Zurvan inbound config. Never shared with clients."
                                  >
                                    <Input
                                      value={vlessDecryption}
                                      onChange={(e) => setVlessDecryption(e.target.value)}
                                      className="font-mono text-xs"
                                    />
                                  </FormRow>
                                  <FormRow
                                    label="Encryption (Client)"
                                    hint="Public client key embedded into generated vless:// Share URIs."
                                  >
                                    <div className="flex items-center gap-2">
                                      <Input
                                        value={vlessEncryption}
                                        onChange={(e) => setVlessEncryption(e.target.value)}
                                        className="font-mono text-xs"
                                      />
                                      <Button
                                        type="button"
                                        variant="secondary"
                                        onClick={() => {
                                          void navigator.clipboard.writeText(vlessEncryption);
                                          toast.success(t("Copied client encryption string"));
                                        }}
                                      >
                                        <Copy className="h-3.5 w-3.5" />
                                      </Button>
                                    </div>
                                  </FormRow>
                                </motion.div>
                              )}
                            </AnimatePresence>
                            <FormRow label="Flow">
                              <AppSelect
                                value={flow}
                                onValueChange={setFlow}
                                options={[
                                  { value: "none", label: "None" },
                                  { value: "xtls-rprx-vision", label: "xtls-rprx-vision" },
                                  {
                                    value: "xtls-rprx-vision-udp443",
                                    label: "xtls-rprx-vision-udp443",
                                  },
                                ]}
                              />
                            </FormRow>
                            <div className="pt-2">
                              {fallbacksAvailable ? (
                                <div className="space-y-3 rounded-lg border border-[#6E6E6E]/25 bg-[#1D1D1D] p-4">
                                  <div className="flex items-center justify-between">
                                    <span className="text-xs font-semibold tracking-wider text-[#FDFDFD] uppercase">
                                      Fallbacks
                                    </span>
                                    <Button
                                      type="button"
                                      onClick={() =>
                                        setFallbacks((prev) => [
                                          ...prev,
                                          { dest: "80", alpn: "", path: "", xver: 0 },
                                        ])
                                      }
                                    >
                                      <Plus className="h-3.5 w-3.5" />
                                      Add Fallback
                                    </Button>
                                  </div>
                                  {fallbacks.map((fb, idx) => (
                                    <div
                                      key={idx}
                                      className="grid grid-cols-[1fr_100px_1fr_auto] items-center gap-2"
                                    >
                                      <Input
                                        value={fb.dest}
                                        onChange={(e) =>
                                          setFallbacks((prev) =>
                                            prev.map((item, i) =>
                                              i === idx ? { ...item, dest: e.target.value } : item,
                                            ),
                                          )
                                        }
                                        placeholder="Dest (80 or 127.0.0.1:8080)"
                                        className="font-mono text-xs"
                                      />
                                      <Input
                                        value={fb.alpn}
                                        onChange={(e) =>
                                          setFallbacks((prev) =>
                                            prev.map((item, i) =>
                                              i === idx ? { ...item, alpn: e.target.value } : item,
                                            ),
                                          )
                                        }
                                        placeholder="ALPN"
                                        className="font-mono text-xs"
                                      />
                                      <Input
                                        value={fb.path}
                                        onChange={(e) =>
                                          setFallbacks((prev) =>
                                            prev.map((item, i) =>
                                              i === idx ? { ...item, path: e.target.value } : item,
                                            ),
                                          )
                                        }
                                        placeholder="Path"
                                        className="font-mono text-xs"
                                      />
                                      <button
                                        type="button"
                                        onClick={() =>
                                          setFallbacks((prev) => prev.filter((_, i) => i !== idx))
                                        }
                                        className="p-2 text-[#F08700] hover:text-[#FDFDFD]"
                                      >
                                        <Trash2 className="h-4 w-4" />
                                      </button>
                                    </div>
                                  ))}
                                </div>
                              ) : (
                                <div className="flex items-start gap-2.5 rounded-lg border border-[#007BB5]/45 bg-[#1D1D1D] px-4 py-3 text-xs text-[#FDFDFD]/85">
                                  <Info className="mt-0.5 h-4 w-4 shrink-0 text-[#007BB5]" />
                                  <span>
                                    Fallbacks become available once Security is set to TLS or
                                    Reality on the Security tab (VLESS/Trojan over RAW only).
                                  </span>
                                </div>
                              )}
                            </div>
                          </>
                        )}

                        {protocol === "vmess" && (
                          <FormRow label="Cipher">
                            <AppSelect
                              value={vmessSecurity}
                              onValueChange={setVmessSecurity}
                              options={[
                                { value: "auto", label: "Auto" },
                                { value: "aes-128-gcm", label: "AES 128 GCM" },
                                { value: "chacha20-poly1305", label: "ChaCha20 Poly1305" },
                                { value: "zero", label: "Zero" },
                              ]}
                            />
                          </FormRow>
                        )}

                        {protocol === "shadowsocks" && (
                          <>
                            <FormRow label="Cipher Method">
                              <AppSelect
                                value={ssMethod}
                                onValueChange={setSsMethod}
                                options={SS_METHODS}
                              />
                            </FormRow>
                            <FormRow label="Server Key (iPSK)">
                              <div className="flex items-center gap-2">
                                <Input
                                  value={clientPassword}
                                  onChange={(e) => setClientPassword(e.target.value)}
                                  className="font-mono text-xs"
                                />
                                <Button
                                  type="button"
                                  variant="secondary"
                                  onClick={() =>
                                    setClientPassword(
                                      randomBase64Key(ssMethod.includes("128") ? 16 : 32),
                                    )
                                  }
                                >
                                  <RefreshCw className="h-3.5 w-3.5" />
                                </Button>
                              </div>
                            </FormRow>
                          </>
                        )}

                        {(protocol === "hysteria2" || protocol === "hysteria1") && (
                          <>
                            <FormRow label="Up Bandwidth (Mbps)">
                              <Input
                                type="number"
                                value={hy2UpMbps}
                                onChange={(e) => setHy2UpMbps(e.target.value)}
                                className="w-40 font-mono"
                              />
                            </FormRow>
                            <FormRow label="Down Bandwidth (Mbps)">
                              <Input
                                type="number"
                                value={hy2DownMbps}
                                onChange={(e) => setHy2DownMbps(e.target.value)}
                                className="w-40 font-mono"
                              />
                            </FormRow>
                            {protocol === "hysteria2" && (
                              <>
                                <FormRow label="Salamander Obfs Password">
                                  <Input
                                    value={hy2ObfsPassword}
                                    onChange={(e) => setHy2ObfsPassword(e.target.value)}
                                    placeholder="Optional obfuscation key"
                                    className="font-mono text-xs"
                                  />
                                </FormRow>
                                <FormRow label="Port Hopping Range">
                                  <Input
                                    value={hy2PortHopping}
                                    onChange={(e) => setHy2PortHopping(e.target.value)}
                                    placeholder="20000-50000"
                                    className="font-mono text-xs"
                                  />
                                </FormRow>
                              </>
                            )}
                          </>
                        )}

                        {protocol === "tuic" && (
                          <>
                            <FormRow label="Congestion Control">
                              <AppSelect
                                value={tuicCc}
                                onValueChange={setTuicCc}
                                options={[
                                  { value: "bbr", label: "BBR" },
                                  { value: "cubic", label: "CUBIC" },
                                  { value: "new_reno", label: "New Reno" },
                                ]}
                              />
                            </FormRow>
                            <FormRow label="UDP Relay Mode">
                              <AppSelect
                                value={tuicUdpMode}
                                onValueChange={setTuicUdpMode}
                                options={[
                                  { value: "native", label: "Native" },
                                  { value: "quic", label: "QUIC" },
                                ]}
                              />
                            </FormRow>
                          </>
                        )}

                        {protocol === "wire-guard" && (
                          <>
                            <FormRow label="Server Private Key">
                              <Input
                                value={wgPrivateKey}
                                onChange={(e) => setWgPrivateKey(e.target.value)}
                                className="font-mono text-xs"
                              />
                            </FormRow>
                            <FormRow label="Server Public Key">
                              <Input
                                value={wgPublicKey}
                                onChange={(e) => setWgPublicKey(e.target.value)}
                                className="font-mono text-xs"
                              />
                            </FormRow>
                            <FormRow label="Generate Keypair">
                              <Button
                                type="button"
                                onClick={() => void handleGenerateWgKeys()}
                                disabled={keygenBusy}
                              >
                                <KeyRound className="h-3.5 w-3.5" />
                                Generate WireGuard Keys
                              </Button>
                            </FormRow>
                            <FormRow label="MTU">
                              <Input
                                type="number"
                                value={wgMtu}
                                onChange={(e) => setWgMtu(e.target.value)}
                                className="w-36 font-mono"
                              />
                            </FormRow>
                          </>
                        )}

                        {isDnsTunnelProtocol(protocol) && (() => {
                          const activeDns = protocol === "dns-tunnel" ? dnsProto : protocol;
                          const appendResolver = (val: string) => {
                            const existing = dnsResolvers
                              .split(",")
                              .map((r) => r.trim())
                              .filter(Boolean);
                            if (!existing.includes(val)) {
                              setDnsResolvers([...existing, val].join(", "));
                            }
                          };
                          return (
                            <>
                              {protocol === "dns-tunnel" && (
                                <FormRow label="Tunnel Protocol">
                                  <AppSelect
                                    value={dnsProto}
                                    onValueChange={setDnsProto}
                                    options={DNS_PROTOCOLS}
                                  />
                                </FormRow>
                              )}
                              <FormRow
                                label="Tunnel Domain"
                                hint="Delegated NS domain pointing to this server (e.g. t.example.com)."
                              >
                                <Input
                                  value={dnsDomain}
                                  onChange={(e) => setDnsDomain(e.target.value)}
                                  placeholder="t.example.com"
                                  className="font-mono"
                                />
                              </FormRow>
                              <FormRow
                                label="DNS Resolvers"
                                hint="Comma-separated UDP, DoH (https://...), or DoT (tls://...) resolvers embedded in client configs."
                              >
                                <div className="space-y-2">
                                  <Input
                                    value={dnsResolvers}
                                    onChange={(e) => setDnsResolvers(e.target.value)}
                                    placeholder="8.8.8.8:53, 1.1.1.1:53"
                                    className="font-mono text-xs"
                                  />
                                  <div className="flex flex-wrap gap-1.5">
                                    {[
                                      "8.8.8.8:53",
                                      "1.1.1.1:53",
                                      "9.9.9.9:53",
                                      "https://dns.google/dns-query",
                                      "tls://1.1.1.1:853",
                                    ].map((preset) => (
                                      <button
                                        key={preset}
                                        type="button"
                                        onClick={() => appendResolver(preset)}
                                        className="rounded-md bg-[#242424] px-2 py-1 font-mono text-[11px] text-[#FDFDFD]/80 hover:bg-[#007BB5] hover:text-[#FDFDFD] transition-[background-color,color] duration-150 cursor-pointer"
                                      >
                                        + {preset}
                                      </button>
                                    ))}
                                  </div>
                                </div>
                              </FormRow>
                              <FormRow label="Resolver Schedule">
                                <AppSelect
                                  value={dnsSchedule}
                                  onValueChange={setDnsSchedule}
                                  options={DNS_SCHEDULES}
                                />
                              </FormRow>
                              <FormRow label="DNS Record Type">
                                <AppSelect
                                  value={dnsRecordType}
                                  onValueChange={setDnsRecordType}
                                  options={DNS_RECORD_TYPES}
                                />
                              </FormRow>
                              {(activeDns === "dnstt" ||
                                activeDns === "vaydns" ||
                                activeDns === "noizdns") && (
                                <>
                                  <FormRow label="Noise Private Key">
                                    <Input
                                      value={dnsPrivateKey}
                                      onChange={(e) => setDnsPrivateKey(e.target.value)}
                                      className="font-mono text-xs"
                                    />
                                  </FormRow>
                                  <FormRow label="Noise Public Key">
                                    <Input
                                      value={dnsPublicKey}
                                      onChange={(e) => setDnsPublicKey(e.target.value)}
                                      className="font-mono text-xs"
                                    />
                                  </FormRow>
                                  <FormRow label="Generate Keys">
                                    <Button
                                      type="button"
                                      onClick={() => void handleGenerateDnsKeys()}
                                      disabled={keygenBusy}
                                    >
                                      <KeyRound className="h-3.5 w-3.5" />
                                      Generate Noise Keys
                                    </Button>
                                  </FormRow>
                                </>
                              )}
                              {(activeDns === "vaydns" || activeDns === "noizdns") && (
                                <>
                                  <FormRow label="Client ID Size">
                                    <Input
                                      type="number"
                                      value={dnsClientIdSize}
                                      onChange={(e) => setDnsClientIdSize(e.target.value)}
                                      placeholder="8"
                                      className="w-36 font-mono"
                                    />
                                  </FormRow>
                                  <FormRow label="Max QName Length">
                                    <Input
                                      type="number"
                                      value={dnsMaxQnameLen}
                                      onChange={(e) => setDnsMaxQnameLen(e.target.value)}
                                      placeholder="250"
                                      className="w-36 font-mono"
                                    />
                                  </FormRow>
                                  <FormRow label="DNSTT Compatibility">
                                    <Switch
                                      checked={dnsDnsttCompat}
                                      onCheckedChange={setDnsDnsttCompat}
                                    />
                                  </FormRow>
                                </>
                              )}
                              {(activeDns === "masterdns" || activeDns === "iodine") && (
                                <>
                                  <FormRow label="Master Key (mkey)">
                                    <div className="flex items-center gap-2">
                                      <Input
                                        value={dnsMkey}
                                        onChange={(e) => setDnsMkey(e.target.value)}
                                        placeholder="Pre-shared tunnel master key"
                                        className="font-mono text-xs"
                                      />
                                      <Button
                                        type="button"
                                        size="sm"
                                        variant="secondary"
                                        onClick={() => {
                                          const bytes = new Uint8Array(16);
                                          crypto.getRandomValues(bytes);
                                          setDnsMkey(
                                            Array.from(bytes)
                                              .map((b) => b.toString(16).padStart(2, "0"))
                                              .join(""),
                                          );
                                        }}
                                      >
                                        Generate
                                      </Button>
                                    </div>
                                  </FormRow>
                                  <FormRow label="Encryption Cipher">
                                    <AppSelect
                                      value={dnsEncryption}
                                      onValueChange={setDnsEncryption}
                                      options={DNS_ENCRYPTIONS}
                                    />
                                  </FormRow>
                                </>
                              )}
                              {activeDns === "slipstream" && (
                                <>
                                  <FormRow label="QUIC ALPN">
                                    <Input
                                      value={dnsAlpn}
                                      onChange={(e) => setDnsAlpn(e.target.value)}
                                      placeholder="picoquic_sample"
                                      className="font-mono text-xs"
                                    />
                                  </FormRow>
                                  <FormRow label="TLS SNI">
                                    <Input
                                      value={dnsSni}
                                      onChange={(e) => setDnsSni(e.target.value)}
                                      placeholder="Optional QUIC SNI"
                                      className="font-mono text-xs"
                                    />
                                  </FormRow>
                                </>
                              )}
                            </>
                          );
                        })()}

                        {protocol === "shadow-tls" && (
                          <>
                            <FormRow label="Handshake Server">
                              <Input
                                value={shadowTlsHandshake}
                                onChange={(e) => setShadowTlsHandshake(e.target.value)}
                                className="font-mono"
                              />
                            </FormRow>
                            <FormRow label="Handshake Port">
                              <Input
                                type="number"
                                value={shadowTlsPort}
                                onChange={(e) => setShadowTlsPort(e.target.value)}
                                className="w-36 font-mono"
                              />
                            </FormRow>
                            <FormRow label="Detour Outbound">
                              <Input
                                value={shadowTlsDetour}
                                onChange={(e) => setShadowTlsDetour(e.target.value)}
                                placeholder="Optional downstream tag"
                              />
                            </FormRow>
                          </>
                        )}

                        {protocol === "tunnel" && (
                          <>
                            <FormRow label="Target Host">
                              <Input
                                value={tunnelTargetHost}
                                onChange={(e) => setTunnelTargetHost(e.target.value)}
                                className="font-mono"
                              />
                            </FormRow>
                            <FormRow label="Target Port">
                              <Input
                                type="number"
                                value={tunnelTargetPort}
                                onChange={(e) => setTunnelTargetPort(e.target.value)}
                                className="w-36 font-mono"
                              />
                            </FormRow>
                          </>
                        )}

                        {(protocol === "trojan" ||
                          protocol === "any-tls" ||
                          protocol === "naive" ||
                          protocol === "mieru" ||
                          protocol === "socks" ||
                          protocol === "http" ||
                          protocol === "mixed") && (
                          <>
                            {(protocol === "naive" ||
                              protocol === "mieru" ||
                              protocol === "socks" ||
                              protocol === "http" ||
                              protocol === "mixed") && (
                              <FormRow label="Default Username">
                                <Input
                                  value={clientUsername}
                                  onChange={(e) => setClientUsername(e.target.value)}
                                  placeholder="Optional static user"
                                />
                              </FormRow>
                            )}
                            <FormRow label="Default Password">
                              <div className="flex items-center gap-2">
                                <Input
                                  value={clientPassword}
                                  onChange={(e) => setClientPassword(e.target.value)}
                                  className="font-mono text-xs"
                                />
                                <Button
                                  type="button"
                                  variant="secondary"
                                  onClick={() => setClientPassword(randomPassword(20))}
                                >
                                  <RefreshCw className="h-3.5 w-3.5" />
                                </Button>
                              </div>
                            </FormRow>
                          </>
                        )}
                      </>
                    )}

                    {activeTab === "stream" && (
                      <>
                        {!supportsTransport(protocol) ? (
                          <div className="rounded-lg border border-[#6E6E6E]/25 bg-[#1D1D1D] p-4 text-xs text-[#6E6E6E]">
                            Stream transport settings apply to VLESS, VMess, and Trojan inbounds.
                          </div>
                        ) : (
                          <>
                            <FormRow label={t("Transmission")}>
                              <AppSelect
                                value={transport}
                                onValueChange={(v) => {
                                  setTransport(v);
                                  if (v === "worker-ws") {
                                    setPort("443");
                                    setShareStrategy("custom");
                                    setTransportPath("/service");
                                    setAllowAllUsers(false);
                                    setProxyProtocol(false);
                                    updateSecurity({ security: "tls", allowInsecure: false, alpn: "http/1.1", sni: shareHostOverride.trim() });
                                  }
                                  setHttpObfuscation(v === "tcp-http");
                                }}
                                options={TRANSMISSIONS.filter(
                                  (option) => protocol === "vless" || option.value !== "worker-ws",
                                )}
                              />
                            </FormRow>
                            {transport === "worker-ws" && (
                              <>
                                <FormRow label="Worker Host">
                                  <Input
                                    value={shareHostOverride}
                                    placeholder="edge.example.com"
                                    onChange={(e) => {
                                      setShareHostOverride(e.target.value);
                                      updateSecurity({ sni: e.target.value });
                                    }}
                                  />
                                </FormRow>
                                <FormRow label="Worker Path">
                                  <Input
                                    value={transportPath}
                                    onChange={(e) => setTransportPath(e.target.value)}
                                  />
                                </FormRow>
                                <p className="text-sm text-muted-foreground">
                                  Configure the origin certificate and shared secret on the server.
                                  Client SNI follows the Worker host.
                                </p>
                              </>
                            )}
                            <FormRow label={t("Proxy Protocol")}>
                              <Switch
                                checked={proxyProtocol}
                                onCheckedChange={setProxyProtocol}
                              />
                            </FormRow>
                            {transport === "tcp" && (
                              <FormRow label="HTTP Obfuscation">
                                <Switch
                                  checked={httpObfuscation}
                                  onCheckedChange={setHttpObfuscation}
                                />
                              </FormRow>
                            )}
                            {(transport === "ws" ||
                              transport === "http-upgrade" ||
                              transport === "xhttp" ||
                              transport === "tcp-http" ||
                              (transport === "tcp" && httpObfuscation) ||
                              transport === "meek") && (
                              <>
                                <FormRow label={t(split ? "Upload Path" : "Path")}>
                                  <Input
                                    dir="ltr"
                                    aria-label={t(split ? "Upload Path" : "Path")}
                                    value={transportPath}
                                    onChange={(e) => setTransportPath(e.target.value)}
                                    placeholder="/"
                                    className="font-mono"
                                  />
                                </FormRow>
                                <FormRow label={t(split ? "Upload Host Header" : "Host Header")}>
                                  <Input
                                    dir="ltr"
                                    aria-label={t(split ? "Upload Host Header" : "Host Header")}
                                    value={transportHost}
                                    onChange={(e) => setTransportHost(e.target.value)}
                                    placeholder="cdn.example.com"
                                    className="font-mono"
                                  />
                                </FormRow>
                              </>
                            )}
                            {transport === "ws" && (
                              <>
                                <FormRow label="Early Data Header">
                                  <Input
                                    value={wsEarlyDataHeader}
                                    onChange={(e) => setWsEarlyDataHeader(e.target.value)}
                                    placeholder="Sec-WebSocket-Protocol"
                                    className="font-mono text-xs"
                                  />
                                </FormRow>
                                <FormRow label="Max Early Data">
                                  <Input
                                    type="number"
                                    value={wsMaxEarlyData}
                                    onChange={(e) => setWsMaxEarlyData(e.target.value)}
                                    placeholder="2048"
                                    className="w-40 font-mono"
                                  />
                                </FormRow>
                              </>
                            )}
                            {transport === "xhttp" && (
                              <>
                                {protocol === "vless" && (
                                  <FormRow label="Split-IP">
                                    <Switch aria-label="Split-IP" checked={splitIp} onCheckedChange={(enabled) => {
                                      setSplitIp(enabled);
                                      if (enabled) {
                                        setXhttpMode("stream-up");
                                        setShareStrategy("custom");
                                        updateSecurity({
                                          allowInsecure: false,
                                          alpn: "h2",
                                          security: security === "none" ? "reality" : security,
                                        });
                                      }
                                    }} />
                                  </FormRow>
                                )}
                                <AnimatePresence initial={false}>
                                {split && (
                                  <motion.div
                                    initial={{ opacity: 0, y: 4 }}
                                    animate={{ opacity: 1, y: 0 }}
                                    exit={{ opacity: 0 }}
                                    transition={{ duration: 0.15, ease: EASE_OUT }}
                                    className="space-y-3"
                                  >
                                    <FormRow label={t("Two Separate Nodes")}>
                                      <Switch aria-label={t("Two Separate Nodes")} checked={twoNodes} disabled={!targets.writable || (!twoNodes && targets.items.length < 2)}
                                        onCheckedChange={(enabled) => {
                                          setTwoNodes(enabled);
                                          if (enabled) {
                                            targets.reset();
                                            const first = targets.items.find((n) => n.is_local) ?? targets.items[0];
                                            setUploadNode(first?.id ?? "");
                                            setDownloadNode(targets.items.find((n) => n.id !== first?.id)?.id ?? "");
                                          }
                                        }} />
                                    </FormRow>
                                    {paired && (
                                      <motion.div initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.15, ease: EASE_OUT }} className="space-y-3">
                                        <FormRow label={targets.fa ? "نود آپلود و سهمیه" : "Upload & Quota"}>
                                          <AppSelect value={uploadNode} onValueChange={(id) => {
                                            if (id === downloadNode) setDownloadNode(uploadNode);
                                            setUploadNode(id);
                                          }} options={nodeOptions} />
                                        </FormRow>
                                        <FormRow label={targets.fa ? "نود دانلود" : "Download Node"}>
                                          <AppSelect value={downloadNode} onValueChange={setDownloadNode}
                                            options={nodeOptions.filter((o) => o.value !== uploadNode)} />
                                        </FormRow>
                                      </motion.div>
                                    )}
                                    <p className="text-xs text-[#FDFDFD]/70">
                                      {paired
                                        ? targets.fa ? `نود دانلود باید به IP آپلود روی پورت ${port} دسترسی داشته باشد. سهمیه فقط روی نود آپلود است.` : `Download must reach the upload IP on port ${port}. Assign users to the upload node only.`
                                        : targets.fa ? `هر دو IP باید به یک اینباند روی پورت ${port} برسند. برای جفت مستقل، دو نود مدیریت‌شده لازم است.` : `Both addresses must reach this listener on port ${port}. Pairing requires two managed nodes.`}
                                    </p>
                                    <div className="grid gap-3 text-[13px] sm:grid-cols-2">
                                      <label className="min-w-0 space-y-1.5">
                                        <span>{t("Upload IP")}</span>
                                        <Input dir="ltr" value={shareHostOverride} onChange={(e) => {
                                          setShareStrategy("custom");
                                          setShareHostOverride(e.target.value);
                                        }} placeholder="192.0.2.10" className="font-mono" />
                                      </label>
                                      <label className="min-w-0 space-y-1.5">
                                        <span>{t("Download IP")}</span>
                                        <Input dir="ltr" value={downloadIp} onChange={(e) => setDownloadIp(e.target.value)} placeholder="192.0.2.11" className="font-mono" />
                                      </label>
                                      {paired && (
                                        <>
                                          <label className="min-w-0 space-y-1.5">
                                            <span>{t("Download Port")}</span>
                                            <Input dir="ltr" inputMode="numeric" value={xhttp.port} onChange={(e) => setXhttp({ ...xhttp, port: e.target.value })}
                                              placeholder={port} className="font-mono" />
                                          </label>
                                          <label className="min-w-0 space-y-1.5">
                                            <span>{t("Download Path")}</span>
                                            <Input dir="ltr" value={xhttp.path} onChange={(e) => setXhttp({ ...xhttp, path: e.target.value })}
                                              placeholder={transportPath || "/"} className="font-mono" />
                                          </label>
                                        </>
                                      )}
                                      <label className="min-w-0 space-y-1.5">
                                        <span>{t("Download Host Header")}</span>
                                        <Input dir="ltr" value={xhttp.host} onChange={(e) => setXhttp({ ...xhttp, host: e.target.value })}
                                          placeholder={(!separate && transportHost) || downloadName || (!separate && sni.split(",")[0]) || "cdn.example.com"}
                                          className="font-mono" />
                                      </label>
                                      <label className="min-w-0 space-y-1.5">
                                        <span>{t("Download SNI")}</span>
                                        <Input dir="ltr" value={separate ? downloadName : downloadSni}
                                          readOnly={separate} onChange={(e) => setDownloadSni(e.target.value)}
                                          placeholder={separate ? t("Set in Security") : sni.split(",")[0] || t("Use upload SNI")}
                                          className="font-mono" />
                                      </label>
                                    </div>
                                    {paired && (
                                      <div className="flex flex-wrap items-center justify-between gap-2">
                                        <p className="text-xs text-[#FDFDFD]/70">
                                          {t("Blank download port and path use the upload values.")}
                                        </p>
                                        <Button type="button" size="sm" variant="secondary" onClick={() => switchTab("security")}>
                                          {t(separate ? "Edit Download Security" : "Configure Security")}
                                        </Button>
                                      </div>
                                    )}
                                  </motion.div>
                                )}
                                </AnimatePresence>
                                <FormRow label={t("XHTTP Mode")}>
                                  <AppSelect
                                    value={xhttpMode}
                                    onValueChange={setXhttpMode}
                                    options={[
                                      { value: "auto", label: "Auto" },
                                      { value: "packet-up", label: "Packet Up" },
                                      { value: "stream-up", label: "Stream Up" },
                                      { value: "stream-one", label: "Stream One" },
                                    ].filter((o) => !splitIp || protocol !== "vless" || ["stream-up","packet-up"].includes(o.value))}
                                  />
                                </FormRow>
                                <FormRow label={t("Max POST Bytes")}>
                                  <Input
                                    type="number"
                                    dir="ltr"
                                    value={xhttpMaxPost}
                                    onChange={(e) => setXhttpMaxPost(e.target.value)}
                                    placeholder="1000000"
                                    className="w-44 font-mono"
                                  />
                                </FormRow>
                                <XhttpFields draft={xhttp} change={setXhttp} split={split} />
                              </>
                            )}
                            {transport === "grpc" && (
                              <>
                                <FormRow label="Service Name">
                                  <Input
                                    value={grpcServiceName}
                                    onChange={(e) => setGrpcServiceName(e.target.value)}
                                    className="font-mono"
                                  />
                                </FormRow>
                                <FormRow label="Authority">
                                  <Input
                                    value={grpcAuthority}
                                    onChange={(e) => setGrpcAuthority(e.target.value)}
                                    placeholder="Optional gRPC authority"
                                    className="font-mono"
                                  />
                                </FormRow>
                                <FormRow label="Multi Mode">
                                  <Switch
                                    checked={grpcMultiMode}
                                    onCheckedChange={setGrpcMultiMode}
                                  />
                                </FormRow>
                              </>
                            )}
                            {transport === "mkcp" && (
                              <>
                                <FormRow label="MTU">
                                  <Input
                                    type="number"
                                    value={mkcpMtu}
                                    onChange={(e) => setMkcpMtu(e.target.value)}
                                    className="w-36 font-mono"
                                  />
                                </FormRow>
                                <FormRow label="Seed">
                                  <Input
                                    value={mkcpSeed}
                                    onChange={(e) => setMkcpSeed(e.target.value)}
                                    placeholder="Optional obfuscation seed"
                                    className="font-mono"
                                  />
                                </FormRow>
                              </>
                            )}
                            {transport === "meek" && (
                              <FormRow label="Meek URL">
                                <Input
                                  value={meekUrl}
                                  onChange={(e) => setMeekUrl(e.target.value)}
                                  placeholder="https://example.com/meek"
                                  className="font-mono"
                                />
                              </FormRow>
                            )}
                            <FormRow label="Sockopt">
                              <Switch
                                checked={sockoptEnabled}
                                onCheckedChange={setSockoptEnabled}
                              />
                            </FormRow>
                            {sockoptEnabled && (
                              <FormRow label="Dial Mode">
                                <Input
                                  value={sockoptDialMode}
                                  onChange={(e) => setSockoptDialMode(e.target.value)}
                                  placeholder="oob / ttl"
                                  className="font-mono"
                                />
                              </FormRow>
                            )}
                            <FormRow label="TCP Masks">
                              <div className="space-y-2">
                                <Button
                                  type="button"
                                  onClick={() =>
                                    setTcpMasks((prev) => [
                                      ...prev,
                                      {
                                        type: "fragment",
                                        packets: "tlshello",
                                        lengths: "10-20",
                                        delays: "10-20",
                                      },
                                    ])
                                  }
                                >
                                  <Plus className="h-3.5 w-3.5" />
                                </Button>
                                {tcpMasks.map((mask, idx) => (
                                  <div
                                    key={idx}
                                    className="grid grid-cols-[110px_1fr_1fr_auto] items-center gap-2 rounded-lg border border-[#6E6E6E]/25 bg-[#1D1D1D] p-2"
                                  >
                                    <AppSelect
                                      value={mask.type}
                                      onValueChange={(val) =>
                                        setTcpMasks((prev) =>
                                          prev.map((m, i) =>
                                            i === idx
                                              ? { ...m, type: val as TcpMaskStep["type"] }
                                              : m,
                                          ),
                                        )
                                      }
                                      options={[
                                        { value: "fragment", label: "Fragment" },
                                        { value: "merge", label: "Merge" },
                                        { value: "borrow", label: "Borrow" },
                                        { value: "sudoku", label: "Sudoku" },
                                      ]}
                                    />
                                    <Input
                                      value={mask.lengths ?? ""}
                                      onChange={(e) =>
                                        setTcpMasks((prev) =>
                                          prev.map((m, i) =>
                                            i === idx ? { ...m, lengths: e.target.value } : m,
                                          ),
                                        )
                                      }
                                      placeholder="Lengths (10-20)"
                                      className="font-mono text-xs"
                                    />
                                    <Input
                                      value={mask.delays ?? ""}
                                      onChange={(e) =>
                                        setTcpMasks((prev) =>
                                          prev.map((m, i) =>
                                            i === idx ? { ...m, delays: e.target.value } : m,
                                          ),
                                        )
                                      }
                                      placeholder="Delays (10-20)"
                                      className="font-mono text-xs"
                                    />
                                    <button
                                      type="button"
                                      onClick={() =>
                                        setTcpMasks((prev) => prev.filter((_, i) => i !== idx))
                                      }
                                      className="p-1.5 text-[#F08700] hover:text-[#FDFDFD]"
                                    >
                                      <Trash2 className="h-4 w-4" />
                                    </button>
                                  </div>
                                ))}
                              </div>
                            </FormRow>
                          </>
                        )}
                      </>
                    )}

                    {activeTab === "security" && (
                      <>
                        {!supportsSecurity(protocol) ? (
                          <div className="rounded-lg border border-[#6E6E6E]/25 bg-[#1D1D1D] p-4 text-xs text-[#6E6E6E]">
                            Transport-layer TLS/REALITY is not applicable for {protocol}.
                          </div>
                        ) : (
                          <>
                            <SecurityFields
                              title={t(separate ? "Upload Security" : split ? "Shared Security" : "Security")}
                              fields={uploadSecurity}
                              change={setUploadSecurity}
                              split={split}
                              reality={supportsReality(protocol)}
                              workerHost={transport === "worker-ws" ? shareHostOverride : undefined}
                            />
                            {paired && (
                              <div className="space-y-3 border-t border-[#6E6E6E]/30 pt-4">
                                <label className="flex items-center justify-between gap-3 text-[13px] font-medium">
                                  {t("Separate Download Security")}
                                  <Switch checked={independent} onCheckedChange={(enabled) => {
                                    setIndependent(enabled);
                                    if (enabled && downloadSecurity.security === "none") {
                                      setDownloadSecurity({
                                        ...downloadSecurity,
                                        security: security === "tls" ? "tls" : "reality",
                                        sni: downloadSni.trim(),
                                        dest: downloadSni.trim() ? downloadSni.trim() + ":443" : "",
                                        alpn: "h2",
                                      });
                                    }
                                  }} />
                                </label>
                                <p className="text-xs text-[#FDFDFD]/70">
                                  {t(separate
                                    ? "The first server name below sets the download SNI."
                                    : "Both nodes use the same certificate or REALITY keypair. Enable this to give the download node its own credentials.")}
                                </p>
                                <AnimatePresence initial={false}>
                                  {separate && (
                                    <motion.div
                                      initial={{ opacity: 0, y: 4 }}
                                      animate={{ opacity: 1, y: 0 }}
                                      exit={{ opacity: 0 }}
                                      transition={{ duration: 0.15, ease: EASE_OUT }}
                                    >
                                      <SecurityFields
                                        title={t("Download Security")}
                                        fields={downloadSecurity}
                                        change={setDownloadSecurity}
                                        split
                                        reality
                                      />
                                    </motion.div>
                                  )}
                                </AnimatePresence>
                              </div>
                            )}
                          </>
                        )}
                      </>
                    )}

                    {activeTab === "sniffing" && (
                      <>
                        <FormRow label="Enabled">
                          <Switch checked={sniffEnabled} onCheckedChange={setSniffEnabled} />
                        </FormRow>
                        {sniffEnabled && (
                          <>
                            <FormRow
                              label="Override Destination"
                              hint="Rewrite target address to the sniffed domain name."
                            >
                              <Switch
                                checked={sniffOverride}
                                onCheckedChange={setSniffOverride}
                              />
                            </FormRow>
                            <FormRow label="HTTP">
                              <Switch checked={sniffHttp} onCheckedChange={setSniffHttp} />
                            </FormRow>
                            <FormRow label="TLS">
                              <Switch checked={sniffTls} onCheckedChange={setSniffTls} />
                            </FormRow>
                            <FormRow label="QUIC">
                              <Switch checked={sniffQuic} onCheckedChange={setSniffQuic} />
                            </FormRow>
                            <FormRow label="DNS">
                              <Switch checked={sniffDns} onCheckedChange={setSniffDns} />
                            </FormRow>
                            <FormRow label="BitTorrent">
                              <Switch
                                checked={sniffBittorrent}
                                onCheckedChange={setSniffBittorrent}
                              />
                            </FormRow>
                          </>
                        )}
                      </>
                    )}

                    {activeTab === "advanced" && (
                      <div className="space-y-3 rounded-xl border border-[#6E6E6E]/25 bg-[#1D1D1D] p-4">
                        <div>
                          <h3 className="text-sm font-semibold text-[#FDFDFD]">
                            Inbound JSON & Zurvan TOML
                          </h3>
                          <p className="text-xs text-[#6E6E6E]">
                            {t("Private keys are hidden. Use the Security tab to change them.")}
                          </p>
                        </div>
                        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#6E6E6E]/25">
                          <div className="flex flex-wrap items-center gap-1">
                            {ADVANCED_SUB_TABS.map((st) => {
                              const active = advancedSubTab === st.id;
                              return (
                                <button
                                  key={st.id}
                                  type="button"
                                  onClick={() => {
                                    setAdvancedSubTab(st.id);
                                    setRawDraft(null);
                                    setRawJsonError(null);
                                  }}
                                  className={`relative px-3 py-2 text-xs font-medium transition-colors duration-150 ${
                                    active
                                      ? "text-[#007BB5]"
                                      : "text-[#FDFDFD]/70 hover:text-[#FDFDFD]"
                                  }`}
                                >
                                  {t(st.label)}
                                  {active && (
                                    <motion.div
                                      layoutId="inbound-advanced-subtab"
                                      transition={SPRING_RAIL}
                                      className="absolute right-0 bottom-0 left-0 h-[2px] bg-[#007BB5]"
                                    />
                                  )}
                                </button>
                              );
                            })}
                          </div>
                          {advancedSubTab !== "toml" && rawDraft !== null && (
                            <Button
                              type="button"
                              onClick={applyRawJsonDraft}
                              className="mb-1 h-7 px-2.5 text-[11px]"
                            >
                              <Check className="h-3 w-3" />
                              Apply JSON
                            </Button>
                          )}
                        </div>
                        {rawJsonError && (
                          <div className="text-xs text-[#F08700]">{rawJsonError}</div>
                        )}
                        <div className="overflow-hidden rounded-lg border border-[#6E6E6E]/25 bg-[#161616]">
                          <Suspense fallback={<div className="h-[300px] w-full animate-pulse bg-[#161616]" />}>
                            <MonacoCodeEditor
                              height="300px"
                              language={advancedSubTab === "toml" ? "ini" : "json"}
                              theme="vs-dark"
                              value={rawDraft ?? advancedEditorValue}
                              onChange={(val) => {
                                if (advancedSubTab !== "toml") {
                                  setRawDraft(val ?? "");
                                }
                              }}
                              options={{
                                readOnly: advancedSubTab === "toml",
                                minimap: { enabled: false },
                                fontSize: 12,
                                fontFamily: "Geist Mono, monospace",
                                scrollBeyondLastLine: false,
                                lineNumbersMinChars: 3,
                              }}
                            />
                          </Suspense>
                        </div>
                      </div>
                    )}
                  </motion.div>
                </AnimatePresence>
                    </div>
                  </motion.div>
                );
              })()}

              <div className="border-t border-[#6E6E6E]/25 bg-[#1D1D1D] px-6 py-3.5">
                {preview?.sample_share_uri && (
                  <div className="mb-3 flex items-center gap-2 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3 py-2">
                    <span className="shrink-0 text-[11px] font-semibold text-[#6E6E6E] uppercase">
                      Preview URI
                    </span>
                    <code dir="ltr" className="min-w-0 flex-1 truncate font-mono text-[11px] text-[#FDFDFD]/90">
                      {preview.sample_share_uri}
                    </code>
                    <button
                      type="button"
                      onClick={() => {
                        void navigator.clipboard.writeText(preview.sample_share_uri);
                        toast.success(t("Copied sample Share URI"));
                      }}
                      className="shrink-0 text-[#6E6E6E] transition-colors hover:text-[#FDFDFD]"
                    >
                      <Copy className="h-3.5 w-3.5" />
                    </button>
                  </div>
                )}
                {preview && preview.warnings.length > 0 && (
                  <div className="mb-3 text-xs text-[#F08700]">{preview.warnings.join(" • ")}</div>
                )}
                <div className="flex items-center justify-end gap-2">
                  <Button type="button" variant="secondary" onClick={onClose}>
                    {t("Close")}
                  </Button>
                  <Button type="submit" disabled={saving}>
                    {t(saving ? "Syncing..." : editing ? "Save & Sync" : "Create")}
                  </Button>
                </div>
              </div>
            </form>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>,
    document.body,
  );
}
