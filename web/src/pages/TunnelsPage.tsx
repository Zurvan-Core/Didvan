import { tunnelInstaller } from "@/lib/tunnel-installer";
import {Quality,Flags,ImportPanel,ReleasesPanel,type Insight,type Releases} from "./TunnelTools";
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  Activity,
  Gauge,
  Cable,
  Pencil,
  Plus,
  Server,
  Terminal,
  X,
} from "lucide-react";
import { motion } from "motion/react";
import { useAutoAnimate } from "@formkit/auto-animate/react";
import { toast } from "sonner";
import { ConfirmAction } from "@/components/confirm-action";
import { EditorDrawer } from "@/components/routing/RoutingDrawers";
import {
  Badge,
  Button,
  Card,
  InlineAlert,
  Input,
} from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { CopyableField } from "@/components/ui/origin-inputs";
import { apiFetch, opsApi, getBasePath } from "@/lib/api";
import { formatBytes } from "@/lib/utils";
import { useI18n } from "@/lib/i18n";

type Mapping = {
  listen: number;
  target: number;
  udp: boolean;
  backups?: number[];
  balance?: boolean;
};
type Tunnel = {
  id?: string;
  revision?: string;
  name: string;
  ingress: string;
  exit: string;
  enabled: boolean;
  reverse: boolean;
  transport: string;
  endpoints: string[];
  maps: Mapping[];
  group?: string;
  priority?: number;
  compact?: boolean;
  pool?: number;
};
type Report = {
  id: string;
  revision: string;
  lanes?: number | null;
  peak_lanes?: number | null;
  tx_bps?: number | null;
  rx_bps?: number | null;
  agent_cpu_milli?: number | null;
  status: "tcp" | "tcpmux" | "h2" | "wss" | "quic" | "denied" | "waiting";
  sent: number;
  received: number;
  rtt_us: number;
  active: number;
  errors: number;
  failovers: number;
  dial_errors: number;
  cooling: number;
  selected: boolean;
  switches: number;
  checked: number;
  kbps: number;
  compact: boolean;
  p95_us: number;
  rss_kib?: number;
  fds?: number;
};
type Fleet = {
  installer_sha256?: string | null;
  insights?:Record<string,Insight>;
  releases?:Releases;
  cli?: string[];
  tunnels: Tunnel[];
  now: number;
  checks: Record<
    string,
    {
      probe: number;
      watch: {
        start: number;
        stop: number;
        samples: number;
        covered: number;
        healthy: number;
        peak_rss: number;
        peak_active: number;
        peak_fd: number;
        peak_bps?: number;
        peak_lanes?: number;
        peak_cpu_milli?: number;
        peak_rtt_us: number;
        offline_events: number;
      };
    }
  >;
  peers: {
    node: string;
    protocol: number;
    online: boolean;
    reports: Report[];
  }[];
};
const initial: Mapping = { listen: 8080, target: 8080, udp: false };
function command(t: Tunnel, ingress: boolean, tunnels: Tunnel[]) {
  const node = ingress ? t.ingress : t.exit;
  const allow = {
    link: new Set<string>(),
    listen: new Set<number>(),
    target: new Set<number>(),
    peer: new Set<string>(),
  };
  for (const item of [
    t,
    ...tunnels.filter((a) => a.enabled && a.id !== t.id),
  ]) {
    if (item.ingress !== node && item.exit !== node) continue;
    const entry = item.ingress === node;
    for (const endpoint of item.endpoints) {
      const colon = endpoint.lastIndexOf(":");
      allow.link.add(endpoint.slice(colon + 1));
      if (entry !== item.reverse)
        allow.peer.add(
          endpoint.slice(0, colon).replaceAll("[", "").replaceAll("]", ""),
        );
    }
    for (const m of item.maps) {
      if (entry) allow.listen.add(m.listen);
      else
        for (const port of [m.target, ...(m.backups ?? [])])
          allow.target.add(port);
    }
  }
  const flags = Object.entries(allow)
    .filter(([, values]) => values.size)
    .map(([key, values]) => "--allow-" + key + " " + [...values].join(","));
  const url = (location.origin + getBasePath()).replaceAll("'", "%27");
  return [
    "tht agent --panel '" + url + "' --key-file node.key",
    ...flags,
  ].join(" ");
}

export function TunnelsPage() {
  const { locale } = useI18n();
  const bi = (fa: string, en: string) => (locale === "fa" ? fa : en);
  const fleet = useQuery({
    queryKey: ["tunnels"],
    queryFn: () => apiFetch<Fleet>("/managed-tunnels"),
    refetchInterval: 5000,
  });
  const nodes = useQuery({
    queryKey: ["tunnel-nodes"],
    queryFn: opsApi.listNodes,
  });
  const remote = (nodes.data ?? []).filter((n) => !n.is_local);
  const names = (id: string) => remote.find((n) => n.id === id)?.name ?? id;
  const [draft, setDraft] = useState<Tunnel | null>(null);
  const [importing, setImporting] = useState(false);
  const [install, setInstall] = useState(false);
  const installer = tunnelInstaller(location.origin + getBasePath(), fleet.data?.installer_sha256);
  const [setup, setSetup] = useState<Tunnel | null>(null);
  const [inspect, setInspect] = useState<string | null>(null);
  const [scope, setScope] = useState("all");
  const [filter, setFilter] = useState("all");
  const [search, setSearch] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [list] = useAutoAnimate<HTMLDivElement>();
  const [rows] = useAutoAnimate<HTMLDivElement>();
  const tunnels = fleet.data?.tunnels ?? [];
  const peer = (id: string) => fleet.data?.peers.find((p) => p.node === id);
  const report = (t: Tunnel, id: string) =>
    peer(id)?.online
      ? peer(id)?.reports.find(
          (r) => r.id === t.id && r.revision === t.revision,
        )
      : undefined;
  const live = (r?: Report) =>
    r?.status === "tcp" ||
    r?.status === "tcpmux" ||
    r?.status === "wss" ||
    r?.status === "h2" ||
    r?.status === "quic";
  const online = (t: Tunnel) =>
    t.enabled && live(report(t, t.ingress)) && live(report(t, t.exit));
  const visible = tunnels.filter(
    (t) =>
      (scope === "all" || t.ingress === scope || t.exit === scope) &&
      (filter === "all" || (filter === "online" ? online(t) : !online(t))) &&
      [t.name, t.group, names(t.ingress), names(t.exit), ...t.endpoints]
        .join(" ")
        .toLowerCase()
        .includes(search.trim().toLowerCase()),
  );
  const update = (patch: Partial<Tunnel>) =>
    setDraft((prev) => (prev ? { ...prev, ...patch } : null));
  const change = (i: number, patch: Partial<Mapping>) =>
    update({
      maps: draft?.maps.map((m, j) => (j === i ? { ...m, ...patch } : m)),
    });
  function changeNode(patch: Partial<Tunnel>) {
    if (!draft) return;
    const updated = { ...draft, ...patch };
    const oldNode = draft.reverse ? draft.ingress : draft.exit;
    const nextNode = updated.reverse ? updated.ingress : updated.exit;
    if (oldNode !== nextNode) {
      const address = remote.find((n) => n.id === nextNode)?.address ?? "";
      const port = draft.endpoints[0].split(":").at(-1) || "7443";
      updated.endpoints = [
        (address.includes(":") ? "[" + address + "]" : address) + ":" + port,
      ];
    }
    setDraft(updated);
  }
  function create() {
    const address = remote[0]?.address ?? "";
    setError(null);
    setDraft({
      name: "",
      ingress: remote[0]?.id ?? "",
      exit: remote[1]?.id ?? "",
      enabled: true,
      reverse: true,
      transport: "auto",
      endpoints: [
        (address.includes(":") ? "[" + address + "]" : address) + ":7443",
      ],
      maps: [initial],
    });
  }
  function transportError(t: Tunnel) {
    const tcpOnly = ["tcp", "tcpmux"].includes(t.transport);
    if ((tcpOnly || (t.pool ?? 0) > 1) && t.maps.some((m) => m.udp))
      return bi(
        "برای UDP از QUIC، حالت خودکار یا H2 و WSS تک‌اتصالی استفاده کنید.",
        "UDP Requires QUIC, Auto Or A Single H2 Or WSS Connection.",
      );
    if (
      t.enabled &&
      (tcpOnly || !!t.pool) &&
      [t.ingress, t.exit].some(
        (id) => peer(id)?.online && (peer(id)?.protocol ?? 0) < 4,
      )
    )
      return bi(
        "عامل تانل هر دو نود را به نسخهٔ ۰٫۶٫۰ یا جدیدتر ارتقا دهید.",
        "Upgrade Both Tunnel Agents To 0.6.0 Or Later.",
      );
    return null;
  }
  function invalidPool(t: Tunnel) {
    return t.maps.some(
      (m) =>
        new Set([m.target, ...(m.backups ?? [])]).size !==
        1 + (m.backups?.length ?? 0),
    );
  }
  async function save(t: Tunnel) {
    const issue = transportError(t);
    if (issue) {
      setError(issue);
      return;
    }
    if (invalidPool(t)) return;
    setBusy(true);
    setError(null);
    try {
      const result = await apiFetch<Tunnel>("/managed-tunnels", {
        method: "PUT",
        body: JSON.stringify({
          ...t,
          endpoints: t.endpoints.map((e) => e.trim()),
        }),
      });
      setDraft(null);
      if (!t.id) setSetup(result);
      toast.success(bi("تنظیمات ذخیره شد", "Settings Saved"));
      await fleet.refetch();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  const active = tunnels.find((t) => t.id === inspect);
  const entry = active && report(active, active.ingress);
  const result = inspect ? fleet.data?.checks?.[inspect] : undefined;
  const now = fleet.data?.now ?? 0;
  const watch = result?.watch;
  const duration = watch?.start
    ? Math.max(0, Math.min(259200, (watch.stop || now) - watch.start))
    : 0;
  const running = !!watch?.start && !watch.stop && duration < 259200;
  const supported =
    !!active &&
    [active.ingress, active.exit].every((id) => (peer(id)?.protocol ?? 0) >= 3);
  const waiting =
    !!result?.probe &&
    result.probe !== entry?.checked &&
    now - result.probe < 60;
  const lastProbe = !!result?.probe && result.probe === entry?.checked;
  const metricsUrl =
    location.origin + getBasePath() + "/api/v1/managed-tunnels/metrics";
  const wrongGroup = (t: Tunnel) =>
    !!t.group &&
    (t.maps.some((m) => m.udp) ||
      tunnels.some(
        (other) =>
          other.id !== t.id &&
          other.enabled &&
          other.ingress === t.ingress &&
          other.group === t.group &&
          (t.exit === other.exit ||
            t.maps.map((m) => m.listen).join(",") !==
              other.maps.map((m) => m.listen).join(",")),
      ));
  async function action(kind: "probe" | "start" | "stop") {
    if (!active) return;
    setBusy(true);
    setError(null);
    try {
      await apiFetch("/managed-tunnels/" + active.id + "/actions", {
        method: "POST",
        body: JSON.stringify({ revision: active.revision, action: kind }),
      });
      await fleet.refetch();
      toast.success(
        kind === "probe"
          ? bi("آزمون در صف اجرا قرار گرفت", "Test Queued")
          : kind === "start"
            ? bi("پایش شروع شد", "Monitoring Started")
            : bi("پایش متوقف شد", "Monitoring Stopped"),
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  const endpoint = (t: Tunnel, id: string) => {
    const r = report(t, id);
    const caption = !t.enabled
      ? bi("خاموش", "Disabled")
      : !peer(id)
        ? bi("ثبت نشده", "Unregistered")
        : !peer(id)?.online
          ? bi("آفلاین", "Offline")
          : r?.status === "denied"
            ? bi("محدودیت محلی", "Local Policy")
            : live(r)
              ? r?.status.toUpperCase()
              : bi("در انتظار", "Waiting");
    return (
      <div className="min-w-0 space-y-1">
        <div className="flex items-center gap-2">
          <Server size={15} />
          <span className="truncate">{names(id)}</span>
        </div>
        <Badge
          tone={
            t.enabled && live(r)
              ? "blue"
              : r?.status === "denied"
                ? "orange"
                : "grey"
          }
        >
          {caption}
        </Badge>
      </div>
    );
  };
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold">
            {bi("تانل‌های دیدوان", "Service Tunnels")}
          </h1>
          <p className="mt-1 text-sm text-[#FDFDFD]/65">
            {bi(
              "از ورودی تا سرویس مقصد • به‌روزرسانی هر ۵ ثانیه",
              "Ingress To Service • Refreshes Every 5 Seconds",
            )}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button variant="ghost" onClick={()=>setImporting(true)} disabled={remote.length<2}>{bi("انتقال گروهی BackPack","Import BackPack")}</Button>
          <Button variant="ghost" onClick={() => setInstall(true)}>
            <Terminal size={16} />
            {bi("نصب و اتصال CLI", "Install & Connect CLI")}
          </Button>
          <Button onClick={create} disabled={remote.length < 2}>
            <Plus size={16} />
            {bi("تانل جدید", "New Tunnel")}
          </Button>
        </div>
      </div>
      <InlineAlert
        message={
          fleet.error?.message ??
          nodes.error?.message ??
          (!draft && !inspect ? error : null)
        }
      />
      <Card className="overflow-hidden">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[#6E6E6E]/30 p-3">
          <div className="flex gap-1">
            {[
              ["all", bi("همه", "All"), tunnels.length],
              [
                "online",
                bi("متصل", "Connected"),
                tunnels.filter(online).length,
              ],
              [
                "other",
                bi("سایر", "Other"),
                tunnels.filter((t) => !online(t)).length,
              ],
            ].map(([key, title, total]) => (
              <Button
                key={key}
                size="sm"
                variant={filter === key ? "primary" : "ghost"}
                onClick={() => setFilter(String(key))}
              >
                {title} <span className="font-mono">{total}</span>
              </Button>
            ))}
          </div>
          <div className="flex min-w-0 flex-wrap items-center gap-2 sm:flex-nowrap">
            <AppSelect
              className="min-w-36 w-auto max-w-56"
              value={scope}
              onValueChange={setScope}
              options={[
                { value: "all", label: bi("همهٔ نودها", "All Nodes") },
                ...remote.map((n) => ({ label: n.name, value: n.id })),
              ]}
            />
            <Input
              className="sm:w-64"
              placeholder={bi(
                "جستجوی نام، نود یا آدرس",
                "Search Name, Node Or Address",
              )}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
          </div>
        </div>
        {fleet.isPending || nodes.isPending ? (
          <div className="m-4 h-20 animate-pulse rounded-lg bg-[#161616]" />
        ) : !visible.length ? (
          <div className="flex flex-col items-center gap-3 px-5 py-12 text-center">
            <Cable size={32} />
            <h2 className="font-medium">
              {tunnels.length
                ? bi("موردی پیدا نشد", "No Matches")
                : bi("اولین تانل را بسازید", "Create Your First Tunnel")}
            </h2>
            <p className="max-w-md text-sm leading-6 text-[#FDFDFD]/70">
              {remote.length < 2
                ? bi(
                    "در بخش نودها دو سرور راه دور ثبت کنید. بعد از ساخت تانل دستور راه‌اندازی هر سمت نمایش داده می‌شود.",
                    "Register Two Remote Fleet Nodes First. Setup Commands Appear After You Save.",
                  )
                : bi(
                    "ورودی، مقصد و پورت‌ها را انتخاب کنید. عامل هر سرور تنظیمات را از دیدوان دریافت می‌کند.",
                    "Choose Ingress, Service Node And Ports. Each Agent Pulls Its Settings From Didvan.",
                  )}
            </p>
          </div>
        ) : null}
        <div ref={list} className="divide-y divide-[#6E6E6E]/30">
          {visible.map((t) => {
            const r = report(t, t.ingress);
            const exitStats = report(t, t.exit);
            return (
              <motion.article
                layout="position"
                key={t.id}
                className="p-4 text-sm"
              >
                <div className="grid items-start gap-4 sm:grid-cols-2 xl:grid-cols-[1.3fr_1fr_1fr_1.2fr_auto]">
                  <div className="space-y-1">
                    <div className="flex items-center gap-2">
                      <Switch
                        aria-label={t.name}
                        checked={t.enabled}
                        disabled={busy}
                        onCheckedChange={(enabled) =>
                          void save({ ...t, enabled })
                        }
                      />
                      <strong className="break-all">{t.name}</strong>
                      {t.id&&<Flags data={fleet.data?.insights?.[t.id]}/>}
                      {t.id && fleet.data?.cli?.includes(t.id) && (
                        <Badge tone="blue">CLI</Badge>
                      )}
                    </div>
                    <div className="text-xs text-[#FDFDFD]/70">
                      {t.reverse
                        ? bi("معکوس", "Reverse")
                        : bi("مستقیم", "Direct")}{" "}
                      · <bdi>{t.transport.toUpperCase()}</bdi>
                    </div>
                    <bdi dir="ltr" className="break-all font-mono text-xs">
                      {t.endpoints[0]}
                    </bdi>
                  </div>
                  <div>
                    <p className="mb-1 text-xs text-[#FDFDFD]/60">
                      {bi("ورودی", "Ingress")}
                    </p>
                    {endpoint(t, t.ingress)}
                  </div>
                  <div>
                    <p className="mb-1 text-xs text-[#FDFDFD]/60">
                      {bi("مقصد", "Exit")}
                    </p>
                    {endpoint(t, t.exit)}
                  </div>
                  <div className="space-y-1">
                    <p className="text-xs text-[#FDFDFD]/60">
                      {bi("نشست فعال و تأخیر", "Active Sessions & RTT")}
                    </p>
                    {online(t) && r ? (
                      <div dir="ltr" className="w-fit font-mono text-xs">
                        <div>
                          {r.active} · {(r.rtt_us / 1000).toFixed(1)} ms
                        </div>
                        <div>
                          ↑ {formatBytes(r.sent)} ↓ {formatBytes(r.received)}
                        </div>
                        {r.errors > 0 && (
                          <div dir="auto" className="text-[#F08700]">
                            {bi("خطا", "Errors")} {r.errors}
                          </div>
                        )}
                      </div>
                    ) : (
                      <span>—</span>
                    )}
                  </div>
                  <div className="flex items-center gap-1">
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={() => setSetup(t)}
                    >
                      <Terminal size={14} />
                      {bi("راه‌اندازی", "Setup")}
                    </Button>
                    <Button
                      aria-label={bi("ویرایش", "Edit")}
                      variant="ghost"
                      size="icon"
                      onClick={() => {
                        setError(null);
                        setDraft(t);
                      }}
                    >
                      <Pencil size={15} />
                    </Button>
                    <ConfirmAction
                      label={bi("حذف", "Delete")}
                      description={bi(
                        "حذف تانل ارتباط فعال را قطع می‌کند.",
                        "Deleting This Tunnel Disconnects Its Sessions.",
                      )}
                      run={async () => {
                        await apiFetch("/managed-tunnels/" + t.id, {
                          method: "DELETE",
                        });
                        await fleet.refetch();
                      }}
                    />
                  </div>
                </div>
                <div className="mt-3 flex flex-wrap gap-2">
                  {t.maps.map((m, i) => (
                    <span
                      key={i}
                      dir="ltr"
                      className="rounded bg-[#161616] px-2 py-1 font-mono text-xs"
                    >
                      {m.udp ? "UDP" : "TCP"} {m.listen} →{" "}
                      {[m.target, ...(m.backups ?? [])].join(
                        m.balance ? " / " : " → ",
                      )}
                      {m.backups?.length ? (
                        <span className="ms-2 text-[#FDFDFD]/70">
                          {m.balance
                            ? bi("گردشی", "Round Robin")
                            : bi("پشتیبان", "Failover")}
                        </span>
                      ) : null}
                    </span>
                  ))}
                </div>
                <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-[#6E6E6E]/25 pt-2 text-xs">
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => {
                      setError(null);
                      setInspect(t.id ?? null);
                    }}
                  >
                    <Activity size={15} />
                    {bi("آزمون و پایش", "Test & Monitor")}
                  </Button>
                  {t.group && (
                    <span>
                      {bi("گروه", "Group")}{" "}
                      <bdi dir="ltr" className="font-mono">
                        {t.group}
                      </bdi>{" "}
                      · {bi("اولویت", "Priority")} {t.priority ?? 0}
                    </span>
                  )}
                  {r?.selected && t.group && (
                    <Badge tone="blue">
                      {bi("آخرین انتخاب", "Last Selected")}
                    </Badge>
                  )}
                  {(r?.compact || t.compact) && (
                    <Badge>{bi("کم‌مصرف", "Compact")}</Badge>
                  )}
                  {r?.tx_bps != null && r.rx_bps != null && (
                    <bdi dir="ltr" className="font-mono">
                      ↑ {(r.tx_bps / 1e6).toFixed(2)} · ↓{" "}
                      {(r.rx_bps / 1e6).toFixed(2)} Mbps
                    </bdi>
                  )}
                  {r?.lanes != null && (
                    <span>
                      {bi("اتصال‌های لینک", "Link Connections")}{" "}
                      <bdi className="font-mono" dir="ltr">
                        {r.lanes}
                      </bdi>
                    </span>
                  )}
                  {!!r?.p95_us && (
                    <bdi dir="ltr" className="font-mono">
                      P95 {(r.p95_us / 1000).toFixed(1)} ms
                    </bdi>
                  )}
                  {!!r?.checked && r.kbps > 0 && (
                    <bdi dir="ltr" className="font-mono">
                      {(r.kbps / 1000).toFixed(1)} Mbps
                    </bdi>
                  )}
                  {!!r?.switches && (
                    <span>
                      {bi("تغییر مسیر", "Switches")} {r.switches}
                    </span>
                  )}
                </div>
                {exitStats &&
                  t.enabled &&
                  (t.maps.some((m) => m.backups?.length) ||
                    exitStats.dial_errors > 0) && (
                    <div className="mt-3 flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-[#6E6E6E]/25 pt-3 text-xs">
                      <span>
                        {bi("خطای اتصال به سرویس", "Service Dial Errors")}{" "}
                        <bdi className="font-mono">
                          {exitStats.dial_errors ?? 0}
                        </bdi>
                      </span>
                      <span>
                        {bi("انتقال به مقصد جایگزین", "Failovers")}{" "}
                        <bdi className="font-mono">
                          {exitStats.failovers ?? 0}
                        </bdi>
                      </span>
                      {exitStats.cooling > 0 && (
                        <Badge tone="orange">
                          {bi("مقصد در انتظار آزمون مجدد", "Cooling Down")}{" "}
                          {exitStats.cooling}
                        </Badge>
                      )}
                    </div>
                  )}
              </motion.article>
            );
          })}
        </div>
      </Card>
      <EditorDrawer
        open={!!active}
        title={bi("آزمون و پایش مسیر", "Test & Monitor Path")}
        onClose={() => {
          setInspect(null);
          setError(null);
        }}
      >
        {active && (
          <div className="space-y-5 text-sm">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <strong className="break-all">{active.name}</strong>
              <Badge tone={online(active) ? "blue" : "grey"}>
                {online(active)
                  ? entry?.status.toUpperCase()
                  : bi("قطع", "Offline")}
              </Badge>
            </div>
            <div className="grid gap-3 sm:grid-cols-2">
              {[active.ingress, active.exit].map((id) => {
                const x = report(active, id);
                return (
                  <div
                    key={id}
                    className="space-y-2 border border-[#6E6E6E]/30 rounded-lg p-3"
                  >
                    <p className="text-xs text-[#FDFDFD]/60">
                      {id === active.ingress
                        ? bi("ورودی", "Ingress")
                        : bi("مقصد", "Exit")}
                    </p>
                    {endpoint(active, id)}
                    <p className="font-mono text-xs" dir="ltr">
                      RTT {x?.rtt_us ? (x.rtt_us / 1000).toFixed(2) : "—"} ms ·
                      P95 {x?.p95_us ? (x.p95_us / 1000).toFixed(2) : "—"} ms
                    </p>
                    <p className="font-mono text-xs" dir="ltr">
                      RSS {x?.rss_kib ? (x.rss_kib / 1024).toFixed(1) : "—"} MiB
                      · FD {x?.fds ?? "—"}
                    </p>
                    {x?.lanes != null && (
                      <>
                        <p className="font-mono text-xs" dir="ltr">
                          ↑{" "}
                          {x.tx_bps != null ? (x.tx_bps / 1e6).toFixed(2) : "—"}{" "}
                          · ↓{" "}
                          {x.rx_bps != null ? (x.rx_bps / 1e6).toFixed(2) : "—"}{" "}
                          Mbps
                        </p>
                        <p className="text-xs">
                          {bi("اتصال فعلی / اوج", "Connections / Peak")}{" "}
                          <bdi className="font-mono" dir="ltr">
                            {x.lanes} / {x.peak_lanes ?? "—"}
                          </bdi>
                        </p>
                        <p className="text-xs">
                          {bi("پردازندهٔ عامل", "Agent CPU")}{" "}
                          <bdi className="font-mono" dir="ltr">
                            {x.agent_cpu_milli != null
                              ? (x.agent_cpu_milli / 10).toFixed(1) + "%"
                              : "—"}
                          </bdi>
                        </p>
                      </>
                    )}
                  </div>
                );
              })}
            </div>
            <p className="text-xs text-[#FDFDFD]/70 leading-5">
              {bi(
                "نرخ زنده از اختلاف حجم در دو گزارش اخیر محاسبه می‌شود. حافظه، تعداد فایل‌های باز و پردازنده برای کل عامل نود هستند. هر ۱۰۰٪ معادل یک هسته است.",
                "Live Rates Use The Last Two Reports. RSS, File Descriptors And CPU Cover The Whole Node Agent. 100% Represents One Core.",
              )}
            </p>
            <section className="space-y-2">
              <div className="flex items-center justify-between flex-wrap gap-2">
                <strong>
                  {bi("سرعت ورودی به مقصد", "Ingress To Exit Speed")}
                </strong>
                <Button
                  size="sm"
                  disabled={
                    busy ||
                    !supported ||
                    !online(active) ||
                    waiting ||
                    !!(result?.probe && now - result.probe < 30)
                  }
                  onClick={() => void action("probe")}
                >
                  <Gauge size={15} />
                  {bi("سنجش سرعت", "Test Speed")}
                </Button>
              </div>
              <p className="text-xs leading-5 text-[#FDFDFD]/70">
                {bi(
                  "۲۵۶ کیبی‌بایت داده از خود لینک می‌گذرد. نتیجه به تأخیر و بار لحظه‌ای حساس است. حافظه و فایل‌های باز مربوط به کل عامل هستند.",
                  "Sends 256 KiB Over The Current Link. Latency And Load Affect The Result. RSS And Open Files Cover The Entire Agent.",
                )}
              </p>
              {!!result?.probe && (
                <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[#161616] p-3">
                  <span className="font-mono" dir="auto">
                    {waiting ? (
                      bi("در انتظار پاسخ", "Waiting For Response")
                    ) : lastProbe && entry?.kbps ? (
                      <bdi dir="ltr">{(entry.kbps / 1000).toFixed(2)} Mbps</bdi>
                    ) : (
                      bi("نتیجه در دسترس نیست", "Result Unavailable")
                    )}
                  </span>
                  <span className="text-xs text-[#FDFDFD]/65">
                    {new Date(result.probe * 1000).toLocaleString(
                      locale === "fa" ? "fa-IR" : "en-US",
                    )}
                  </span>
                </div>
              )}
            </section>
            <section className="space-y-3 border-t border-[#6E6E6E]/30 pt-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <strong>{bi("پایش ۷۲ ساعته", "72-Hour Monitoring")}</strong>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={
                    busy || (!running && (!supported || !online(active)))
                  }
                  onClick={() => void action(running ? "stop" : "start")}
                >
                  {running
                    ? bi("توقف پایش", "Stop Monitoring")
                    : watch?.start
                      ? bi("شروع مجدد", "Restart Monitoring")
                      : bi("شروع پایش", "Start Monitoring")}
                </Button>
              </div>
              <p className="text-xs text-[#FDFDFD]/70 leading-5">
                {bi(
                  "پایش از گزارش‌های عامل ورودی استفاده می‌کند. فاصلهٔ بیش از ۲۰ ثانیه بین دو نمونه از زمان پوشش حذف می‌شود. شروع مجدد، نتیجهٔ قبلی را جایگزین می‌کند.",
                  "Uses Ingress Reports. Gaps Over 20 Seconds Are Excluded From Coverage. Restarting Replaces The Previous Run.",
                )}
              </p>
              {!!watch?.start && (
                <div className="rounded-lg bg-[#161616] p-3 space-y-3 text-xs">
                  <div className="flex items-center justify-between gap-2">
                    <Badge tone={running ? "blue" : "grey"}>
                      {running
                        ? bi("در حال پایش", "Monitoring")
                        : watch.stop
                          ? bi("متوقف شده", "Stopped")
                          : bi("پایان بازه", "Window Ended")}
                    </Badge>
                    <bdi dir="ltr" className="font-mono">
                      {Math.floor(duration / 3600)}h{" "}
                      {Math.floor(duration / 60) % 60}m {duration % 60}s / 72h
                    </bdi>
                  </div>
                  <div className="grid grid-cols-2 gap-3">
                    {[
                      [bi("نمونه‌ها", "Samples"), watch.samples],
                      [bi("زمان پوشش", "Coverage"), watch.covered + " s"],
                      [
                        bi("زمان اتصال مشاهده‌شده", "Observed Online"),
                        watch.healthy + " s",
                      ],
                      [bi("وقفه‌ها", "Interruptions"), watch.offline_events],
                      [
                        bi("بیشترین حافظه", "Peak RSS"),
                        watch.peak_rss
                          ? (watch.peak_rss / 1024).toFixed(1) + " MiB"
                          : "—",
                      ],
                      [
                        bi("بیشترین تأخیر", "Peak RTT"),
                        (watch.peak_rtt_us / 1000).toFixed(2) + " ms",
                      ],
                      [bi("اوج نشست‌ها", "Peak Sessions"), watch.peak_active],
                      [
                        bi("اوج مجموع دو جهت", "Peak Combined Rate"),
                        watch.peak_bps != null
                          ? (watch.peak_bps / 1e6).toFixed(2) + " Mbps"
                          : "—",
                      ],
                      [
                        bi("اوج اتصال‌های لینک", "Peak Link Connections"),
                        watch.peak_lanes ?? "—",
                      ],
                      [
                        bi("اوج پردازندهٔ عامل", "Peak Agent CPU"),
                        watch.peak_cpu_milli != null
                          ? (watch.peak_cpu_milli / 10).toFixed(1) + "%"
                          : "—",
                      ],
                      [bi("اوج فایل‌های باز", "Peak FD"), watch.peak_fd || "—"],
                    ].map(([label, v]) => (
                      <div key={label} className="space-y-1">
                        <div className="text-[#FDFDFD]/60">{label}</div>
                        <bdi dir="ltr" className="font-mono">
                          {v}
                        </bdi>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </section>
            <CopyableField
              label={bi(
                "آدرس Prometheus با کلید فقط‌خواندنی",
                "Prometheus URL With Read-Only Key",
              )}
              value={metricsUrl}
            />
            {active.id && active.revision && fleet.data?.insights?.[active.id] && <Quality key={active.id} id={active.id} revision={active.revision} data={fleet.data.insights[active.id]} eligible={active.enabled&&!active.group&&active.transport!=="quic"&&online(active)&&[active.ingress,active.exit].every(n=>(peer(n)?.protocol??0)>=5&&report(active,n)?.active===0)} refresh={fleet.refetch}/>}
            <InlineAlert
              message={
                error ??
                (!supported
                  ? bi(
                      "هر دو عامل را به نسخهٔ ۰٫۳ یا جدیدتر ارتقا دهید.",
                      "Update Both Agents To Version 0.3 Or Later.",
                    )
                  : null)
              }
            />
          </div>
        )}
      </EditorDrawer>
      <EditorDrawer open={importing} title={bi("انتقال گروهی BackPack","Import BackPack")} onClose={()=>setImporting(false)}>
       {importing&&<ImportPanel nodes={remote} done={()=>setImporting(false)} refresh={fleet.refetch}/>}
      </EditorDrawer>
      <EditorDrawer
        open={install}
        title={bi("نصب و اتصال CLI", "Install & Connect CLI")}
        onClose={() => setInstall(false)}
      >
        <div className="space-y-5 text-sm leading-6">
          <p>
            {installer.hosted
              ? bi("نصاب از همین پنل دریافت می‌شود و پیش از اجرا بررسی می‌شود.", "The command downloads the installer from this panel and checks its SHA-256 before running it.")
              : bi("نصاب تأییدشدهٔ tht-install.sh را در پوشهٔ فعلی قرار دهید.", "Place the verified tht-install.sh file in the current directory.")}
            {" "}
            {bi("هر دو سرور را در بخش نودها ثبت کنید. دستور را روی هر سرور اجرا کنید و کلید همان نود را در ورودی مخفی وارد کنید.", "Register both servers in Nodes. Run the command on each server and enter its own node key at the hidden prompt.")}
          </p>
          <CopyableField
            label={bi(
              "نصب و اتصال به همین پنل",
              "Install And Connect To This Panel",
            )}
            value={installer.enroll}
          />
          <CopyableField
            label={bi("نصب مستقل", "Standalone Installation")}
            value={installer.standalone}
          />
          <CopyableField
            label={bi("ساخت لینک روی سرور اول", "Create Link On First Server")}
            value="sudo tht create"
          />
          <CopyableField
            label={bi("ورود لینک روی سرور دوم", "Join On Second Server")}
            value="sudo tht addtunnel"
          />
          <p>
            {bi(
              "بعد از تأیید هر دو نود، تانل خودکار به همین فهرست اضافه می‌شود. از اینجا می‌توانید آن را ویرایش یا متوقف کنید. برای انتقال نگاشت‌های BackPack ابتدا روی سمت شنونده دستور زیر را اجرا کنید. لینک تازه را در سمت دوم وارد کنید.",
              "Once Both Nodes Confirm, The Tunnel Appears Here For Editing And Control. To Migrate BackPack Ports, Run This On The Listening Server And Use The New Link On The Second Server.",
            )}
          </p>
          <CopyableField
            label={bi("انتقال پورت‌ها", "Migrate Ports")}
            value="sudo tht addtunnel --migrate"
          />
          <ReleasesPanel nodes={remote} releases={fleet.data?.releases??{}} stageCommand={installer.stage} refresh={fleet.refetch}/>
        </div>
      </EditorDrawer>
      <EditorDrawer
        open={!!setup}
        title={bi("راه‌اندازی عامل‌ها", "Agent Setup")}
        onClose={() => setSetup(null)}
      >
        {setup && (
          <div className="space-y-5 text-sm leading-6">
            <p>
              {bi(
                "روی هر سرور، کلید اختصاصی همان نود را با دسترسی ۶۰۰ در فایل node.key ذخیره کنید. برای هر نود فقط یک عامل اجرا کنید. دستورها شامل مجوزهای این تانل و سایر تانل‌های فعال همان نود هستند.",
                "Save Each Node’s Own Edge Key In node.key With Mode 600. Run One Agent Per Node With Permissions For This Tunnel And Its Other Enabled Tunnels.",
              )}
            </p>
            {[true, false].map((side) => (
              <CopyableField
                key={String(side)}
                label={names(side ? setup.ingress : setup.exit)}
                value={command(setup, side, tunnels)}
              />
            ))}
            <p>
              {bi(
                "ورودی پیش‌فرض فقط محلی است. برای دسترسی شبکه، در سمت ورودی آدرس رابط مجاز را با ‎--bind تعیین کنید. مقصد روی 127.0.0.1 است. تغییر پورت، آدرس یا جهت ممکن است نیاز به تغییر مجوز محلی داشته باشد.",
                "Ingress Defaults To Loopback. Use --bind With An Approved Interface For Network Access. Targets Use 127.0.0.1. Update Local Permissions After Port, Address Or Direction Changes.",
              )}
            </p>
          </div>
        )}
      </EditorDrawer>
      <EditorDrawer
        open={!!draft}
        title={
          draft?.id
            ? bi("ویرایش تانل", "Edit Tunnel")
            : bi("تانل جدید", "New Tunnel")
        }
        onClose={() => setDraft(null)}
      >
        {draft && (
          <form
            className="space-y-5 text-sm"
            onSubmit={(e) => {
              e.preventDefault();
              void save(draft);
            }}
          >
            <label className="block space-y-2">
              <span>{bi("نام تانل", "Tunnel Name")}</span>
              <Input
                required
                value={draft.name}
                onChange={(e) => update({ name: e.target.value })}
              />
            </label>
            <div className="grid gap-3 sm:grid-cols-2">
              {(["ingress", "exit"] as const).map((key) => (
                <div key={key} className="space-y-2">
                  <p>
                    {key === "ingress"
                      ? bi("نود ورودی", "Ingress Node")
                      : bi("نود مقصد", "Exit Node")}
                  </p>
                  <AppSelect
                    value={draft[key]}
                    options={remote.map((n) => ({
                      label: n.name,
                      value: n.id,
                    }))}
                    onValueChange={(v) => changeNode({ [key]: v })}
                  />
                </div>
              ))}
            </div>
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="space-y-2">
                <p>{bi("جهت اتصال", "Direction")}</p>
                <AppSelect
                  value={draft.reverse ? "reverse" : "direct"}
                  onValueChange={(v) =>
                    changeNode({ reverse: v === "reverse" })
                  }
                  options={[
                    { label: bi("معکوس", "Reverse"), value: "reverse" },
                    { label: bi("مستقیم", "Direct"), value: "direct" },
                  ]}
                />
              </div>
              <div className="space-y-2">
                <p>{bi("انتقال", "Transport")}</p>
                <AppSelect
                  value={draft.transport}
                  options={[
                    { value: "auto", label: "Auto · QUIC / H2" },
                    { value: "quic", label: "QUIC" },
                    { value: "wss", label: "WebSocket · TLS / WSS" },
                    { value: "h2", label: "HTTP/2 · TLS" },
                    { value: "tcp", label: "TCP · TLS" },
                    { value: "tcpmux", label: "TCPMUX · TLS" },
                  ]}
                  onValueChange={(v) =>
                    update({
                      transport: v,
                      pool: ["auto", "quic"].includes(v)
                        ? 0
                        : (draft.pool ?? 0),
                    })
                  }
                />
              </div>
            </div>
            {["tcp", "tcpmux", "h2", "wss"].includes(draft.transport) && (
              <motion.div
                initial={{ opacity: 0, y: 4 }}
                animate={{ opacity: 1, y: 0 }}
                className="space-y-2"
              >
                <p>
                  {draft.transport === "tcp"
                    ? bi("سقف اتصال‌های آماده", "Maximum Spare Connections")
                    : bi("سقف اتصال‌های موازی", "Maximum Parallel Connections")}
                </p>
                <AppSelect
                  value={String(draft.pool ?? 0)}
                  options={[
                    {
                      value: "0",
                      label: ["tcp", "tcpmux"].includes(draft.transport)
                        ? bi("خودکار", "Automatic")
                        : bi(
                            "پیش‌فرض · یک اتصال",
                            "Default · Single Connection",
                          ),
                    },
                    ...Array.from({ length: 8 }, (_, i) => ({
                      label: String(i + 1),
                      value: String(i + 1),
                    })),
                  ]}
                  onValueChange={(v) => update({ pool: Number(v) })}
                />
                <p className="text-xs text-[#FDFDFD]/70 leading-5">
                  {draft.transport === "tcp"
                    ? bi(
                        "برای هر نشست یک اتصال TLS مستقل ساخته می‌شود. سقف فقط تعداد اتصال‌های آماده را محدود می‌کند.",
                        "Each Session Uses A Separate TLS Connection. The Limit Applies To Spare Connections.",
                      )
                    : bi(
                        "تعداد اتصال‌ها با بار تغییر می‌کند. ابتدا ۲ یا ۴ را امتحان کنید. سقف بالاتر ممکن است حافظهٔ بیشتری بخواهد.",
                        "Connections Scale With Load. Start With 2 Or 4. A Higher Limit Can Use More Memory.",
                      )}
                </p>
              </motion.div>
            )}
            <label className="block space-y-2">
              <span>
                {bi("آدرس و پورت اتصال روی ", "Link IP And Port On ")}
                {names(draft.reverse ? draft.ingress : draft.exit)}
              </span>
              <Input
                dir="ltr"
                required
                className="font-mono"
                value={draft.endpoints.join(",")}
                onChange={(e) =>
                  update({ endpoints: e.target.value.split(",") })
                }
              />
            </label>
            <p className="text-xs text-[#FDFDFD]/65">
              {bi(
                "آدرس‌های جایگزین را با ویرگول جدا کنید. همه باید IP و دارای پورت یکسان باشند.",
                "Separate Backup IP:Port Entries With Commas. Use The Same Port And Address Family.",
              )}
            </p>
            <div className="space-y-3 rounded-lg border border-[#6E6E6E]/30 p-3">
              <label className="flex items-center justify-between gap-3">
                <span>
                  {bi("پنجره و بافر کم‌مصرف", "Compact Windows & Buffers")}
                </span>
                <Switch
                  checked={!!draft.compact}
                  onCheckedChange={(v) => update({ compact: v })}
                />
              </label>
              <div className="grid gap-3 grid-cols-[1fr_6rem]">
                <label className="space-y-2">
                  <span>{bi("گروه مسیرهای جایگزین", "Failover Group")}</span>
                  <Input
                    dir="ltr"
                    className="font-mono"
                    maxLength={40}
                    pattern="[a-zA-Z0-9_\-]*"
                    placeholder={bi("اختیاری", "Optional")}
                    value={draft.group ?? ""}
                    onChange={(e) => update({ group: e.target.value })}
                  />
                </label>
                <label className="space-y-2">
                  <span>{bi("اولویت", "Priority")}</span>
                  <Input
                    dir="ltr"
                    type="number"
                    min={0}
                    max={255}
                    required
                    disabled={!draft.group}
                    value={draft.priority ?? 0}
                    onChange={(e) =>
                      update({ priority: Number(e.target.value) })
                    }
                  />
                </label>
              </div>
              <p className="text-xs leading-5 text-[#FDFDFD]/70">
                {bi(
                  "برای هر نود مقصد، تانلی با همین گروه، ورودی و ترتیب پورت‌های TCP بسازید. عدد کمتر مقدم است. بین اولویت‌های برابر مسیر با تأخیر کمتر انتخاب می‌شود.",
                  "Use The Same Group, Ingress And Ordered TCP Ports On Different Exits. Lower Priorities Win. Equal Priorities Prefer Lower Latency.",
                )}
              </p>
              {draft.maps.some((m) => m.udp) && (
                <p className="text-xs text-[#FDFDFD]/70">
                  {bi(
                    "در QUIC بسته‌ها مستقل ارسال می‌شوند. روی H2 و WSS افت یک قطعهٔ TCP می‌تواند بسته‌های بعدی را به تأخیر بیندازد.",
                    "QUIC Sends Datagrams Independently. TCP Loss Can Delay Later Datagrams Over H2 Or WSS.",
                  )}
                </p>
              )}
              {draft.id && !!fleet.data?.checks?.[draft.id]?.watch?.start && (
                <p className="text-xs text-[#F08700]">
                  {bi(
                    "ذخیرهٔ تغییرات، گزارش پایش این نسخه را پاک می‌کند.",
                    "Saving Changes Clears This Revision’s Monitoring Report.",
                  )}
                </p>
              )}
            </div>
            <div className="flex items-center justify-between">
              <strong>{bi("انتقال پورت", "Port Mappings")}</strong>
              <Button
                type="button"
                size="sm"
                variant="secondary"
                disabled={draft.maps.length >= 32}
                onClick={() => update({ maps: [...draft.maps, initial] })}
              >
                <Plus size={14} />
                {bi("پورت", "Port")}
              </Button>
            </div>
            <div ref={rows} className="space-y-3">
              {draft.maps.map((m, i) => (
                <div
                  key={i}
                  className="rounded-lg border border-[#6E6E6E]/30 p-3 space-y-3"
                >
                  <div className="grid grid-cols-[1fr_1fr_1fr_auto] items-end gap-2">
                    <AppSelect
                      value={m.udp ? "udp" : "tcp"}
                      options={[
                        { value: "tcp", label: "TCP" },
                        { value: "udp", label: "UDP" },
                      ]}
                      onValueChange={(v) => {
                        change(i, {
                          udp: v === "udp",
                          backups: [],
                          balance: false,
                        });
                      }}
                    />
                    {(["listen", "target"] as const).map((key) => (
                      <label key={key}>
                        {key === "listen"
                          ? bi("ورودی", "Listen")
                          : bi("مقصد", "Target")}
                        <Input
                          dir="ltr"
                          className="mt-2 font-mono"
                          type="number"
                          min={1}
                          max={65535}
                          required
                          value={m[key] || ""}
                          onChange={(e) =>
                            change(i, { [key]: Number(e.target.value) })
                          }
                        />
                      </label>
                    ))}
                    <Button
                      type="button"
                      size="icon"
                      variant="ghost"
                      disabled={draft.maps.length === 1}
                      aria-label={bi("حذف پورت", "Remove Port")}
                      onClick={() =>
                        update({ maps: draft.maps.filter((_, j) => i !== j) })
                      }
                    >
                      <X size={15} />
                    </Button>
                  </div>
                  {!m.udp && (
                    <div className="space-y-3">
                      <div className="flex items-center justify-between gap-2 flex-wrap">
                        <Button
                          type="button"
                          size="sm"
                          variant="ghost"
                          disabled={(m.backups?.length ?? 0) >= 3}
                          onClick={() =>
                            change(i, { backups: [...(m.backups ?? []), 0] })
                          }
                        >
                          <Plus size={14} />
                          {bi("افزودن مقصد", "Add Target")}
                        </Button>
                        {!!m.backups?.length && (
                          <AppSelect
                            className="w-auto min-w-36"
                            value={m.balance ? "rr" : "failover"}
                            onValueChange={(v) =>
                              change(i, { balance: v === "rr" })
                            }
                            options={[
                              {
                                value: "failover",
                                label: bi("اولویت و پشتیبان", "Failover"),
                              },
                              {
                                value: "rr",
                                label: bi("تقسیم گردشی", "Round Robin"),
                              },
                            ]}
                          />
                        )}
                      </div>
                      {m.backups?.map((port, j) => (
                        <motion.div
                          initial={{ opacity: 0, y: -4 }}
                          animate={{ opacity: 1, y: 0 }}
                          key={j}
                          className="flex items-center gap-2"
                        >
                          <label className="flex flex-1 items-center gap-3 text-xs">
                            <span className="shrink-0">
                              {bi("مقصد", "Target")} {j + 2}
                            </span>
                            <Input
                              className="font-mono"
                              required
                              type="number"
                              dir="ltr"
                              min={1}
                              max={65535}
                              value={port || ""}
                              onChange={(e) =>
                                change(i, {
                                  backups: m.backups?.map((old, k) =>
                                    j === k ? Number(e.target.value) : old,
                                  ),
                                })
                              }
                            />
                          </label>
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon"
                            aria-label={bi("حذف مقصد", "Remove Target")}
                            onClick={() =>
                              change(i, {
                                backups: m.backups?.filter((_, k) => k !== j),
                                balance:
                                  m.backups?.length === 1 ? false : m.balance,
                              })
                            }
                          >
                            <X size={15} />
                          </Button>
                        </motion.div>
                      ))}
                      {!!m.backups?.length && (
                        <p className="text-xs text-[#FDFDFD]/70 leading-5">
                          {bi(
                            "هر پورت باید روی عامل مقصد مجاز باشد. تغییر مقصد روی اتصال‌های جدید اعمال می‌شود. در صورت شکست اتصال، آن پورت ۵ ثانیه کنار گذاشته می‌شود.",
                            "Allow Each Port On The Exit Agent. Changes Apply To New Connections. Failed Ports Are Skipped For Five Seconds.",
                          )}
                        </p>
                      )}
                    </div>
                  )}
                </div>
              ))}
            </div>
            <InlineAlert
              message={
                transportError(draft) ??
                (invalidPool(draft)
                  ? bi(
                      "پورت‌های مقصد نباید تکراری باشند.",
                      "Target Ports Must Be Unique.",
                    )
                  : draft.exit === draft.ingress
                    ? bi(
                        "دو نود متفاوت انتخاب کنید.",
                        "Select Two Different Nodes.",
                      )
                    : wrongGroup(draft)
                      ? bi(
                          "گروه به خروجی‌های متفاوت و فهرست یکسان پورت‌های ورودی TCP نیاز دارد.",
                          "Use Different Exits And Matching TCP Listen Ports For This Group.",
                        )
                      : error)
              }
            />
            <Button
              className="w-full"
              disabled={
                busy ||
                !!transportError(draft) ||
                invalidPool(draft) ||
                draft.ingress === draft.exit ||
                wrongGroup(draft)
              }
            >
              {bi("ذخیره تنظیمات", "Save Settings")}
            </Button>
          </form>
        )}
      </EditorDrawer>
    </div>
  );
}
