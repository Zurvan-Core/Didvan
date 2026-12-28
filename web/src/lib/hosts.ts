import { apiFetch, type InboundRecord } from "./api";

export type Coverage = {format:string;count:number;excluded:string[];pair:string[]|null};
export type Profile = {
  node_id?:string|null;
  machine?:string;
  uplink?:string;
  dns_provider?: string;
  certificate?: string;
  certificate_expires?: number | null;
  dependencies?:string[];
  remark: string;
  addresses: string[];
  port: number | null;
  disabled: boolean;
  statuses: string[];
  sni: string[];
  http_hosts: string[];
  path: string;
  security: string;
  fingerprint: string;
  alpn: string[];
  use_sni_as_host: boolean;
  service_name: string;
  allow_insecure?: boolean;
  xhttp_mode?: string;
  extra?: string;
  random_user_agent?: boolean;
  download_addresses?: string[];
  download_sni?: string;
  download_port?: number | null;
  mux_enabled?: boolean;
  mux_concurrency?: number | null;
  fragment_packets?: string;
  fragment_length?: string;
  fragment_interval?: string;
};
export type Host = {
  id: string;
  inbound_id: string | null;
  legacy_node_id: string | null;
  profile: Profile;
};
export type Catalog = { version: number; hosts: Host[] };
export type PreviewPublishedItem = {
  host_id: string | null;
  inbound_id: string;
  inbound_tag: string;
  remark: string;
  protocol: string;
  address: string;
  port: number;
  uri: string;
};
export type PreviewExcludedItem = {
  host_id: string | null;
  inbound_id: string | null;
  inbound_tag: string;
  remark: string;
  reason: string;
};
export type HostPreviewResponse = {
  user_id: string;
  username: string;
  effective_status: string;
  online_nodes: number;
  selected_format: string;
  content_type: string;
  rendered_payload: string;
  response_headers: Record<string, string>;
  formats: Coverage[];
  published: PreviewPublishedItem[];
  excluded: PreviewExcludedItem[];
};
export const hostQuery = {
  queryKey: ["host-catalog"],
  queryFn: () => apiFetch<Catalog>("/hosts"),
};
export function previewHost(userId: string, format = "raw") {
  return apiFetch<HostPreviewResponse>(
    `/hosts/preview/${encodeURIComponent(userId)}?format=${encodeURIComponent(format)}`,
  );
}
export function isSplitInbound(ib?: InboundRecord): boolean {
  if (!ib) return false;
  try {
    const t = JSON.parse(ib.transport_json || "{}");
    return t?.type === "xhttp" && Boolean(t.download_settings);
  } catch {
    return false;
  }
}
export function isWorkerInbound(ib?: InboundRecord): boolean {
  if (!ib) return false;
  try {
    const t = JSON.parse(ib.transport_json || "{}");
    return typeof t?.type === "string" && t.type.toLowerCase() === "worker-ws";
  } catch {
    return false;
  }
}
export function standard(_ib: InboundRecord) {
  return true;
}
export function hostId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 15) | 64;
  bytes[8] = (bytes[8] & 63) | 128;
  return Array.from(
    bytes,
    (v, i) =>
      ([4, 6, 8, 10].includes(i) ? "-" : "") + v.toString(16).padStart(2, "0"),
  ).join("");
}
export const createHost = (inbound_id: string | null): Host => ({
  id: hostId(),
  inbound_id,
  legacy_node_id: null,
  profile: {
    remark: "",
    addresses: [],
    port: null,
    disabled: false,
    statuses: [],
    sni: [],
    http_hosts: [],
    path: "",
    security: "",
    fingerprint: "",
    alpn: [],
    use_sni_as_host: false,
    service_name: "",
    allow_insecure: false,
    xhttp_mode: "",
    extra: "",
    random_user_agent: false,
    download_addresses: [],
    download_sni: "",
    download_port: null,
    mux_enabled: false,
    mux_concurrency: null,
    fragment_packets: "",
    fragment_length: "",
    fragment_interval: "",
  },
});
