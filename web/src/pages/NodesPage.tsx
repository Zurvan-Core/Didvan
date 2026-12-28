import { Dialog } from "@base-ui/react/dialog";
import { NodeControls, useControls } from "@/components/node-controls";
import { ConfirmAction } from "@/components/confirm-action";
import { NodeAssignments, useFleet } from "@/components/fleet";
import { CopyableField } from "@/components/ui/origin-inputs";
import { useI18n } from "@/lib/i18n";
import { useAutoAnimate } from "@formkit/auto-animate/react";
import { useQuery } from "@tanstack/react-query";
import createGlobe from "cobe";
import { Activity, Globe2, KeyRound, MapPin, Pencil, Plus, Radar, Server, ShieldCheck, Terminal, Trash2, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { CountryFlag, getCountryName } from "@/components/ui/country-flag";
import {
  Badge,
  Button,
  Card,
  InlineAlert,
  Input,
} from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import {
  api,
  apiFetch,
  opsApi,
  systemApi,
  type NodeProbeResult,
  type NodeRecord,
} from "@/lib/api";
import { EASE_OUT, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
import { formatBytes, formatLabel } from "@/lib/utils";

const CITY_PRESETS: Array<{
  label: string;
  cc: string | null;
  lat: number | null;
  lon: number | null;
}> = [
  { label: "Auto-Detect From IP", cc: null, lat: null, lon: null },
  { label: "Helsinki (Finland)", cc: "FI", lat: 60.17, lon: 24.94 },
  { label: "Frankfurt (Germany)", cc: "DE", lat: 50.11, lon: 8.68 },
  { label: "Amsterdam (Netherlands)", cc: "NL", lat: 52.37, lon: 4.89 },
  { label: "London (United Kingdom)", cc: "GB", lat: 51.51, lon: -0.13 },
  { label: "Paris (France)", cc: "FR", lat: 48.86, lon: 2.35 },
  { label: "Stockholm (Sweden)", cc: "SE", lat: 59.33, lon: 18.07 },
  { label: "Istanbul (Turkey)", cc: "TR", lat: 41.01, lon: 28.97 },
  { label: "Singapore (Singapore)", cc: "SG", lat: 1.35, lon: 103.82 },
  { label: "Tokyo (Japan)", cc: "JP", lat: 35.68, lon: 139.76 },
  { label: "New York (United States)", cc: "US", lat: 40.71, lon: -74.0 },
];

export function NodesPage() {
  const { t } = useI18n();
  const fleet = useFleet();
  const tools = useControls(fleet.superAdmin, fleet.fa);
  const {
    data: nodes,
    refetch,
    isPending,
    error,
  } = useQuery({
    queryKey: ["nodes"],
    queryFn: opsApi.listNodes,
    refetchInterval: 10_000,
  });

  const [showMap, setShowMap] = useState(false);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [listRef] = useAutoAnimate();
  const [name, setName] = useState("");
  const [address, setAddress] = useState("");
  const [apiPort, setApiPort] = useState("9090");
  const [tags, setTags] = useState("");
  const [allowedIps, setAllowedIps] = useState("");
  const [cityIdx, setCityIdx] = useState(0);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const [editing, setEditing] = useState<NodeRecord | null>(null);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [search, setSearch] = useState("");
  const [status, setStatus] = useState("all");
  const [probes, setProbes] = useState<Record<string, NodeProbeResult>>({});
  const [probingId, setProbingId] = useState<string | null>(null);
  const [probingAll, setProbingAll] = useState(false);
  const [connectNode, setConnectNode] = useState<NodeRecord | null>(null);
  const [issuedKey, setIssuedKey] = useState<string | null>(null);
  const [issuingKey, setIssuingKey] = useState(false);
  const [revokingKeyId, setRevokingKeyId] = useState<string | null>(null);
  const apiKeysQuery = useQuery({
    queryKey: ["api-keys"],
    queryFn: systemApi.listApiKeys,
    enabled: Boolean(connectNode),
  });
  const [showLocalSessions, setShowLocalSessions] = useState(false);
  const [killingSession, setKillingSession] = useState<number | null>(null);
  const localSessions = useQuery({
    queryKey: ["zurvan-connections"],
    queryFn: api.zurvanConnections,
    enabled: showLocalSessions,
    refetchInterval: showLocalSessions ? 5_000 : false,
  });
  const fa = fleet.fa;

  const nodeEdgeKeys = connectNode
    ? (apiKeysQuery.data ?? []).filter(
        (k) =>
          k.name === `edge:${connectNode.id}` ||
          k.name.startsWith(`edge:${connectNode.id}:`),
      )
    : [];

  const rotateAgentKey = async (node: NodeRecord) => {
    if (issuingKey) return;
    setIssuingKey(true);
    try {
      const res = await opsApi.rotateNodeAgentKey(node.id);
      setIssuedKey(res.raw_token);
      void apiKeysQuery.refetch();
      toast.success(
        fa
          ? `کلید اختصاصی نود «${node.name}» صادر/تعویض شد (فقط یک بار نمایش داده می‌شود)`
          : `Scoped key rotated for '${node.name}' (shown once)`,
      );
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Failed to rotate node key";
      toast.error(msg);
      throw err;
    } finally {
      setIssuingKey(false);
    }
  };

  const revokeEdgeKey = async (keyId: string) => {
    if (revokingKeyId) return;
    setRevokingKeyId(keyId);
    try {
      await systemApi.deleteApiKey(keyId);
      void apiKeysQuery.refetch();
      toast.success(fa ? "کلید نود باطل شد" : "Node key revoked");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to revoke node key");
    } finally {
      setRevokingKeyId(null);
    }
  };

  const killSession = async (id: number) => {
    setKillingSession(id);
    try {
      await api.zurvanKillSession(id);
      toast.success(fa ? "نشست بسته شد" : "Session terminated");
      void localSessions.refetch();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to terminate session");
    } finally {
      setKillingSession(null);
    }
  };

  const probeOne = async (id: string) => {
    setProbingId(id);
    try {
      const res = await opsApi.probeNode(id);
      setProbes((prev) => ({ ...prev, [id]: res }));
      if (res.reachable) {
        toast.success(`${res.name}: ${res.latency_ms ?? 0} ms`);
      } else {
        toast.warning(`${res.name}: ${res.error ?? (fa ? "غیرقابل دسترس" : "Unreachable")}`);
      }
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Probe failed");
    } finally {
      setProbingId(null);
    }
  };

  const probeAll = async () => {
    setProbingAll(true);
    try {
      const list = await opsApi.probeAllNodes();
      const map: Record<string, NodeProbeResult> = {};
      for (const item of list) map[item.id] = item;
      setProbes(map);
      const okCount = list.filter((x) => x.reachable).length;
      toast.success(
        fa
          ? `تست تأخیر انجام شد: ${okCount} از ${list.length} نود در دسترس`
          : `Latency probe complete: ${okCount}/${list.length} reachable`,
      );
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Probe failed");
    } finally {
      setProbingAll(false);
    }
  };
  const labels: Record<string, string> = {
    online: "آنلاین",
    offline: "آفلاین",
    provisioning: "در انتظار اتصال",
  };
  const filtered = (nodes ?? []).filter(
    (n) =>
      (status === "all" || n.status === status) &&
      [n.name, n.address, n.tags_json, n.country_code]
        .join(" ")
        .toLowerCase()
        .includes(search.trim().toLowerCase()),
  );
  function start(node: NodeRecord | null) {
    setEditing(node);
    setName(node?.name ?? "");
    setAddress(node?.address ?? "");
    setApiPort(String(node?.api_port ?? 9090));
    setTags(node ? JSON.parse(node.tags_json).join(", ") : "");
    setAllowedIps((node?.allowed_ips ?? []).join(", "));
    setCityIdx(node ? -1 : 0);
    setErrorMsg(null);
    setOpen(true);
    requestAnimationFrame(() => document.getElementById("node-name")?.focus());
  }
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !showMap) return;
    const markers = (nodes ?? [])
      .filter((n) => typeof n.lat === "number" && typeof n.lon === "number")
      .map((n) => ({
        location: [n.lat as number, n.lon as number] as [number, number],
        size: n.is_local ? 0.09 : 0.06,
      }));
    let phi = 0.6;
    const globe = createGlobe(canvas, {
      devicePixelRatio: 1,
      width: 280,
      height: 280,
      phi,
      theta: 0.25,
      dark: 1,
      diffuse: 1.2,
      mapSamples: 4_000,
      mapBrightness: 5.5,
      baseColor: [0.14, 0.14, 0.14],
      markerColor: [0, 0.48, 0.71],
      glowColor: [0.08, 0.18, 0.25],
      markers,
    });

    let rafId = 0;
    let last = 0;
    const tick = (now: number) => {
      if (now - last >= 65) {
        last = now;
        phi += 0.012;
        globe.update({ phi });
      }
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);

    return () => {
      cancelAnimationFrame(rafId);
      globe.destroy();
    };
  }, [nodes, showMap]);

  const handleRegister = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    if (busy) return;
    setBusy(true);
    const city =
      editing && cityIdx === -1
        ? { cc: editing.country_code, lat: editing.lat, lon: editing.lon }
        : (CITY_PRESETS[cityIdx] ?? CITY_PRESETS[0]);
    try {
      const payload = {
        name,
        address,
        api_port: Number(apiPort),
        tags: tags
          .split(/[,،]/)
          .map((t) => t.trim())
          .filter(Boolean),
        allowed_ips: allowedIps
          .split(/[,،\n]/)
          .map((s) => s.trim())
          .filter(Boolean),
        country_code: city.cc,
        lat: city.lat,
        lon: city.lon,
      };
      if (editing)
        await apiFetch<void>(`/nodes/${editing.id}`, {
          method: "PUT",
          body: JSON.stringify(payload),
        });
      else await opsApi.createNode(payload);
      setOpen(false);
      toast.success(
        editing
          ? fa
            ? "نود ویرایش شد"
            : "Node updated"
          : t("Edge node '{name}' registered", { name }),
      );
      setName("");
      void fleet.refresh();
      void refetch();
    } catch (err) {
      const msg =
        err instanceof Error ? err.message : "Node registration failed";
      setErrorMsg(msg);
      toast.error(msg);
    } finally {
      setBusy(false);
    }
  };

  return (
    <motion.div
      variants={STAGGER_CONTAINER}
      initial="hidden"
      animate="show"
      className="space-y-5"
    >
      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {t("nodes.title")}
          </h1>
          <p className="text-xs text-[#6E6E6E]">{t("nodes.subtitle")}</p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            disabled={probingAll}
            onClick={() => void probeAll()}
          >
            <Radar size={14} className={probingAll ? "animate-spin" : ""} />
            {fa ? "تست تأخیر همه نودها" : "Probe All Latency"}
          </Button>
          {fleet.admin && (
            <Button size="sm" disabled={open} onClick={() => start(null)}>
              <Plus size={15} />
              {fa ? "افزودن نود" : "Add Node"}
            </Button>
          )}
        </div>
      </motion.div>

      <motion.div variants={STAGGER_ITEM} className="grid grid-cols-2 lg:grid-cols-4 gap-3">
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "کل نودها" : "Total Nodes"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums mt-1">{(nodes ?? []).length}</div>
        </Card>
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "نودهای آنلاین" : "Online Nodes"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums text-[#007BB5] mt-1">
            {(nodes ?? []).filter((n) => n.status === "online").length}
          </div>
        </Card>
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "اتصال‌های فعال" : "Active Sessions"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums mt-1">
            {(nodes ?? []).reduce((sum, n) => sum + (n.active_connections ?? 0), 0)}
          </div>
        </Card>
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "ترافیک کل ناوگان" : "Fleet Traffic"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums mt-1">
            {formatBytes(
              (nodes ?? []).reduce(
                (sum, n) => sum + (n.traffic_up_bytes ?? 0) + (n.traffic_down_bytes ?? 0),
                0,
              ),
            )}
          </div>
        </Card>
      </motion.div>

      {open && (
        <motion.div
          initial={{ opacity: 0, y: -6 }}
          animate={{ opacity: 1, y: 0 }}
        >
          <Card className="p-5 space-y-4">
            <h2 className="text-sm font-semibold">
              {editing
                ? fa
                  ? "ویرایش نود"
                  : "Edit Node"
                : t("Register Remote Edge Node")}
            </h2>
            <InlineAlert
              message={errorMsg}
              onDismiss={() => setErrorMsg(null)}
            />
            <form onSubmit={handleRegister} className="space-y-4 text-xs">
              <div className="grid gap-3 sm:grid-cols-[1fr_1.5fr_7rem]">
                <label>
                  {fa ? "نام نود" : "Node Name"}
                  <Input
                    id="node-name"
                    required
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder="eu-fra-01"
                  />
                </label>
                <label>
                  {fa ? "دامنه یا IP" : "Domain or IP"}
                  <Input
                    required
                    dir="ltr"
                    value={address}
                    onChange={(e) => setAddress(e.target.value)}
                    placeholder="edge.example.com"
                    className="font-mono"
                  />
                </label>
                <label>
                  {fa ? "پورت API" : "API Port"}
                  <Input
                    required
                    dir="ltr"
                    type="number"
                    min={1}
                    max={65535}
                    value={apiPort}
                    onChange={(e) => setApiPort(e.target.value)}
                  />
                </label>
              </div>
              <div className="grid sm:grid-cols-2 gap-3">
                <div>
                  {fa ? "موقعیت" : "Location"}
                  <AppSelect
                    value={String(cityIdx)}
                    onValueChange={(v) => setCityIdx(Number(v))}
                    options={[
                      ...(editing
                        ? [
                            {
                              value: "-1",
                              label: fa
                                ? "حفظ موقعیت فعلی"
                                : "Keep Current Location",
                            },
                          ]
                        : []),
                      ...CITY_PRESETS.map((c, i) => ({
                        value: String(i),
                        label: i === 0 && fa ? "تشخیص از روی IP" : c.label,
                      })),
                    ]}
                  />
                </div>
                <label>
                  {fa ? "برچسب‌ها با ویرگول" : "Comma-separated Tags"}
                  <Input
                    value={tags}
                    onChange={(e) => setTags(e.target.value)}
                    placeholder="EU-Edge, Relay"
                  />
                </label>
              </div>
              <label className="block">
                {fa
                  ? "IP یا CIDR مجاز Agent (اختیاری)"
                  : "Allowed Agent Source IPs / CIDRs (Optional)"}
                <Input
                  dir="ltr"
                  value={allowedIps}
                  onChange={(e) => setAllowedIps(e.target.value)}
                  placeholder="198.51.100.10, 203.0.113.0/24"
                  className="font-mono"
                />
              </label>
              {editing && name.trim() !== editing.name && (
                <p className="text-[#F08700]">
                  {fa
                    ? "نام نود را در تنظیمات Agent هم تغییر دهید تا ارتباط قطع نماند."
                    : "Update the Agent name too so it can reconnect."}
                </p>
              )}
              {!editing && (
                <p>
                  {fa
                    ? "پس از ثبت، کلید Agent بسازید و اینباندهای نود را انتخاب کنید."
                    : "Create an Agent key and assign inbounds after registration."}
                </p>
              )}
              <div className="flex gap-2">
                <Button disabled={busy || !name.trim() || !address.trim()}>
                  {editing
                    ? fa
                      ? "ذخیره تغییرات"
                      : "Save Changes"
                    : t("Register Node")}
                </Button>
                <Button
                  type="button"
                  variant="ghost"
                  disabled={busy}
                  onClick={() => setOpen(false)}
                >
                  {fa ? "انصراف" : "Cancel"}
                </Button>
              </div>
            </form>
          </Card>
        </motion.div>
      )}
      <motion.div variants={STAGGER_ITEM}>
        <Card className="p-4 space-y-4">
          <div className="flex flex-wrap gap-3 items-center">
            <Server size={18} />
            <span className="text-sm">
              {t("Registered Nodes")} · {filtered.length}/{nodes?.length ?? 0}
            </span>
            <Input
              className="flex-1 min-w-44"
              placeholder={
                fa
                  ? "جست‌وجوی نام، آدرس یا برچسب"
                  : "Search name, address or tag"
              }
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
            <AppSelect
              className="w-auto"
              value={status}
              onValueChange={setStatus}
              options={[
                { value: "all", label: fa ? "همه وضعیت‌ها" : "All Statuses" },
                ...Array.from(new Set((nodes ?? []).map((n) => n.status))).map(
                  (v) => ({
                    value: v,
                    label: fa ? (labels[v] ?? formatLabel(v)) : formatLabel(v),
                  }),
                ),
              ]}
            />
            {fleet.admin && (
              <Button disabled={open} onClick={() => start(null)}>
                <Plus size={16} />
                {fa ? "افزودن نود" : "Add Node"}
              </Button>
            )}
          </div>
          {tools.batch}
          {error ? (
            <InlineAlert
              message={error.message}
              onDismiss={() => void refetch()}
            />
          ) : (
            !filtered.length && (
              <p className="text-sm">
                {isPending
                  ? fa
                    ? "در حال دریافت…"
                    : "Loading…"
                  : fa
                    ? "نودی پیدا نشد"
                    : "No nodes found"}
              </p>
            )
          )}
          <div
            ref={listRef}
            className="grid grid-cols-1 md:grid-cols-2 gap-3 items-start"
          >
            {filtered.map((n) => {
              const regionName = getCountryName(n.country_code);
              return (
                <div
                  key={n.id}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-4 py-3.5 hover-lift"
                >
                  <div className="flex items-center gap-3.5 min-w-0">
                    <CountryFlag code={n.country_code} size="lg" />
                    <div className="space-y-1 min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-sm font-semibold text-[#FDFDFD] truncate">
                          {n.name}
                        </span>
                        <Badge tone={n.status === "online" ? "blue" : "orange"}>
                          {fa
                            ? (labels[n.status] ?? formatLabel(n.status))
                            : formatLabel(n.status)}
                        </Badge>
                        {n.is_local && (
                          <Badge tone="grey">{t("Primary")}</Badge>
                        )}
                        {(n.allowed_ips?.length ?? 0) > 0 && (
                          <Badge tone="blue" className="font-mono">
                            <ShieldCheck size={11} />
                            {fa
                              ? `IP قفل‌شده · ${n.allowed_ips?.length ?? 0}`
                              : `IP Pinned · ${n.allowed_ips?.length ?? 0}`}
                          </Badge>
                        )}
                        {probes[n.id] && (
                          <Badge
                            tone={probes[n.id].reachable ? "blue" : "orange"}
                            className="font-mono"
                            title={probes[n.id].error ?? undefined}
                          >
                            <Activity size={11} />
                            {probes[n.id].reachable
                              ? `${probes[n.id].latency_ms ?? 0} ms`
                              : fa
                                ? "عدم پاسخ"
                                : "Unreachable"}
                          </Badge>
                        )}
                      </div>
                      <div className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-xs">
                        <span className="font-mono text-[#FDFDFD]/85">
                          <bdi dir="ltr">
                            {n.address.includes(":")
                              ? "[" + n.address + "]"
                              : n.address}
                            :{n.api_port}
                          </bdi>
                        </span>
                        {regionName && (
                          <span className="inline-flex items-center gap-1 text-[#FDFDFD]/75">
                            <MapPin
                              className="h-3 w-3 text-[#007BB5] shrink-0"
                              strokeWidth={2}
                            />
                            <span>{regionName}</span>
                            {n.country_code && (
                              <span className="font-mono text-[#6E6E6E]">
                                ({n.country_code.toUpperCase()})
                              </span>
                            )}
                          </span>
                        )}
                        {n.last_seen_at && (
                          <span className="font-mono text-[#6E6E6E]">
                            ·{" "}
                            {new Date(n.last_seen_at).toLocaleString(
                              fa ? "fa-IR" : "en",
                            )}
                          </span>
                        )}
                      </div>
                      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] font-mono text-[#6E6E6E] pt-0.5">
                        {!n.is_local &&
                          ((n.cpu_percent ?? 0) > 0 ||
                            (n.memory_used_bytes ?? 0) > 0) && (
                            <>
                              <span>
                                CPU {(n.cpu_percent ?? 0).toFixed(1)}%
                              </span>
                              <span>
                                RAM {formatBytes(n.memory_used_bytes ?? 0)}
                              </span>
                            </>
                          )}
                        <span>
                          {n.active_connections ?? 0}{" "}
                          {fa ? "اتصال" : "Connections"}
                        </span>
                        <span className="text-[#007BB5]">
                          ↓ {formatBytes(n.traffic_down_bytes ?? 0)}
                        </span>
                        <span className="text-[#F08700]">
                          ↑ {formatBytes(n.traffic_up_bytes ?? 0)}
                        </span>
                        <span className="text-[#FDFDFD]/85">
                          {t("nodes.traffic")}:{" "}
                          {formatBytes(
                            (n.traffic_down_bytes ?? 0) +
                              (n.traffic_up_bytes ?? 0),
                          )}
                        </span>
                      </div>
                    </div>
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                    <Button
                      size="sm"
                      variant="ghost"
                      className="whitespace-nowrap shrink-0"
                      disabled={probingId === n.id}
                      onClick={() => void probeOne(n.id)}
                      title={fa ? "تست تأخیر" : "Probe Latency"}
                    >
                      <Radar size={14} className={probingId === n.id ? "animate-spin" : ""} />
                      {fa ? "پینگ" : "Ping"}
                    </Button>
                    {fleet.superAdmin && !n.is_local && (
                      <Button
                        size="sm"
                        variant="secondary"
                        className="whitespace-nowrap shrink-0"
                        onClick={() => {
                          setIssuedKey(null);
                          setConnectNode(n);
                        }}
                      >
                        <Terminal size={14} />
                        {fa ? "اتصال Agent" : "Connect Agent"}
                      </Button>
                    )}
                    {fleet.admin && !n.is_local && (
                      <>
                        <Button
                          size="sm"
                          variant="secondary"
                          className="whitespace-nowrap shrink-0"
                          disabled={open}
                          onClick={() => start(n)}
                        >
                          <Pencil size={14} />
                          {fa ? "ویرایش" : "Edit"}
                        </Button>
                        <ConfirmAction
                          label={fleet.fa ? "حذف نود" : "Remove node"}
                          description={n.name + " · " + n.address}
                          run={async () => {
                            await opsApi.deleteNode(n.id);
                            await Promise.all([refetch(), fleet.refresh()]);
                          }}
                        />
                      </>
                    )}
                  </div>
                  {n.tags_json !== "[]" && (
                    <p className="w-full text-xs break-words">
                      {JSON.parse(n.tags_json).join(" · ")}
                    </p>
                  )}
                  <NodeControls node={n} tools={tools} />
                  {n.is_local && (
                    <div className="w-full space-y-2 border-t border-[#6E6E6E]/25 pt-2 text-xs">
                      <div className="flex items-center justify-between gap-2">
                        <Button
                          type="button"
                          size="sm"
                          variant="ghost"
                          aria-expanded={showLocalSessions}
                          onClick={() => setShowLocalSessions((v) => !v)}
                        >
                          <Activity size={13} />
                          {fa ? "اتصالات زنده هسته محلی" : "Local Live Sessions"}
                          {showLocalSessions && localSessions.data
                            ? ` (${localSessions.data.length})`
                            : ""}
                        </Button>
                      </div>
                      <AnimatePresence initial={false}>
                        {showLocalSessions && (
                          <motion.div
                            initial={{ opacity: 0, height: 0 }}
                            animate={{ opacity: 1, height: "auto" }}
                            exit={{ opacity: 0, height: 0 }}
                            transition={{ duration: 0.16, ease: EASE_OUT }}
                            className="overflow-hidden space-y-1.5"
                          >
                            {localSessions.isPending ? (
                              <div className="rounded-lg bg-[#242424] px-3 py-2 text-[#FDFDFD]/60">
                                {fa ? "در حال دریافت نشست‌ها..." : "Loading live sessions..."}
                              </div>
                            ) : !(localSessions.data?.length) ? (
                              <div className="rounded-lg bg-[#242424] px-3 py-2 text-[#FDFDFD]/55">
                                {fa ? "اتصال فعالی روی هسته محلی نیست." : "No active connections on local core."}
                              </div>
                            ) : (
                              <div className="max-h-48 overflow-y-auto space-y-1">
                                {localSessions.data.slice(0, 40).map((conn) => (
                                  <div
                                    key={conn.id}
                                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[#242424] px-3 py-1.5 border border-[#6E6E6E]/20"
                                  >
                                    <div className="flex flex-wrap items-center gap-2 min-w-0">
                                      <Badge tone="blue" className="font-mono">
                                        {conn.inbound}
                                      </Badge>
                                      <span dir="ltr" className="font-mono text-[11px] text-[#FDFDFD]/85 truncate max-w-[14rem]">
                                        {conn.destination}
                                      </span>
                                    </div>
                                    <div className="flex items-center gap-2 font-mono text-[11px]">
                                      <span className="text-[#007BB5]">
                                        ↓ {formatBytes(conn.download)}
                                      </span>
                                      <span className="text-[#F08700]">
                                        ↑ {formatBytes(conn.upload)}
                                      </span>
                                      <Button
                                        size="icon"
                                        variant="ghost"
                                        disabled={killingSession === conn.id}
                                        onClick={() => void killSession(conn.id)}
                                        title={fa ? "قطع نشست" : "Kill Session"}
                                      >
                                        <X size={13} />
                                      </Button>
                                    </div>
                                  </div>
                                ))}
                              </div>
                            )}
                          </motion.div>
                        )}
                      </AnimatePresence>
                    </div>
                  )}
                  <NodeAssignments node={n} fleet={fleet} />
                </div>
              );
            })}
          </div>
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM}>
        <Card className="p-5 flex flex-col items-center justify-center gap-3">
          <div className="flex items-center gap-2 text-xs font-mono text-[#6E6E6E] self-start">
            <Globe2 className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
            {fleet.fa ? "نقشهٔ نودها" : "Fleet map"} ({(nodes ?? []).length})
          </div>
          <Button
            size="sm"
            variant="secondary"
            aria-expanded={showMap}
            onClick={() => setShowMap(!showMap)}
          >
            {showMap
              ? fleet.fa
                ? "بستن نقشه"
                : "Hide map"
              : fleet.fa
                ? "نمایش نقشه"
                : "Show map"}
          </Button>
          {showMap && (
            <canvas
              ref={canvasRef}
              className="w-[280px] h-[280px] max-w-full"
            />
          )}
        </Card>
      </motion.div>

      {connectNode && (
        <Dialog.Root
          open
          onOpenChange={(v) => {
            if (!v) setConnectNode(null);
          }}
        >
          <Dialog.Portal>
            <Dialog.Backdrop className="fixed inset-0 z-[100] bg-black/70" />
            <Dialog.Popup className="fixed z-[110] top-1/2 left-1/2 w-[min(94vw,42rem)] -translate-x-1/2 -translate-y-1/2 rounded-2xl bg-[#242424] text-[#FDFDFD] border border-[#6E6E6E]/40 shadow-2xl overflow-hidden">
              <motion.div
                initial={{ opacity: 0, scale: 0.97 }}
                animate={{ opacity: 1, scale: 1 }}
                transition={{ duration: 0.16, ease: EASE_OUT }}
                className="flex flex-col max-h-[88dvh]"
              >
                <div className="flex items-center justify-between px-5 py-4 border-b border-[#6E6E6E]/25 bg-[#161616]">
                  <div>
                    <Dialog.Title className="text-base font-semibold text-[#FDFDFD]">
                      {fa
                        ? `اتصال Agent به نود «${connectNode.name}»`
                        : `Connect Agent To '${connectNode.name}'`}
                    </Dialog.Title>
                    <Dialog.Description className="text-xs text-[#FDFDFD]/65 mt-0.5">
                      {fa
                        ? "احراز هویت امن با کلید اختصاصی قفل‌شده روی همین نود، HTTPS اجباری و زنجیره لیز ۶۰ ثانیه‌ای."
                        : "Authenticated via node-scoped read-only key, strict HTTPS, Ledger Pinning, and 60s Lease Chain."}
                    </Dialog.Description>
                  </div>
                  <Button
                    size="icon"
                    variant="ghost"
                    onClick={() => setConnectNode(null)}
                    aria-label={fa ? "بستن" : "Close"}
                  >
                    <X size={18} />
                  </Button>
                </div>

                <div className="overflow-y-auto p-5 space-y-4 text-xs">
                  <div className="rounded-xl border border-[#6E6E6E]/25 bg-[#161616] p-3.5 space-y-3">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div>
                        <div className="font-semibold text-[#FDFDFD]">
                          {fa ? "۱. مدیریت کلید اختصاصی نود" : "1. Scoped Node Key Lifecycle"}
                        </div>
                        <div className="text-[11px] text-[#FDFDFD]/60 font-mono mt-0.5">
                          edge:{connectNode.id} · Read Only
                        </div>
                      </div>
                      {nodeEdgeKeys.length > 0 ? (
                        <ConfirmAction
                          label={fa ? "ابطال و تعویض کلید" : "Revoke & Rotate Key"}
                          description={
                            fa
                              ? `${nodeEdgeKeys.length} کلید فعلی بلافاصله باطل و یک کلید جدید برای «${connectNode.name}» صادر می‌شود.`
                              : `Immediately revoke ${nodeEdgeKeys.length} existing key(s) and issue a new key for '${connectNode.name}'.`
                          }
                          disabled={issuingKey}
                          run={async () => {
                            await rotateAgentKey(connectNode);
                          }}
                        />
                      ) : (
                        <Button
                          size="sm"
                          disabled={issuingKey}
                          onClick={() => void rotateAgentKey(connectNode).catch(() => undefined)}
                        >
                          <KeyRound size={14} />
                          {fa ? "ساخت کلید اختصاصی" : "Issue Node Key"}
                        </Button>
                      )}
                    </div>
                    {apiKeysQuery.isPending ? (
                      <div className="text-[11px] text-[#FDFDFD]/55">
                        {fa ? "در حال بررسی کلیدهای فعال…" : "Loading active keys…"}
                      </div>
                    ) : nodeEdgeKeys.length > 0 ? (
                      <div className="space-y-1.5">
                        {nodeEdgeKeys.map((k) => (
                          <div
                            key={k.id}
                            className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-[#6E6E6E]/25 bg-[#242424] px-3 py-2"
                          >
                            <div className="space-y-0.5 min-w-0">
                              <div dir="ltr" className="font-mono text-[11px] text-[#FDFDFD]">
                                {k.key_prefix}…
                              </div>
                              <div className="font-mono text-[10px] text-[#FDFDFD]/55">
                                {fa ? "ایجاد: " : "Created: "}
                                {new Date(k.created_at).toLocaleString(fa ? "fa-IR" : "en")}
                                {" · "}
                                {fa ? "آخرین استفاده: " : "Last Used: "}
                                {k.last_used_at
                                  ? new Date(k.last_used_at).toLocaleString(fa ? "fa-IR" : "en")
                                  : fa
                                    ? "استفاده‌نشده"
                                    : "Never Used"}
                              </div>
                            </div>
                            <Button
                              size="sm"
                              variant="ghost"
                              className="text-[#F08700]"
                              disabled={revokingKeyId === k.id}
                              onClick={() => void revokeEdgeKey(k.id)}
                            >
                              <Trash2 size={13} />
                              {fa ? "ابطال" : "Revoke"}
                            </Button>
                          </div>
                        ))}
                      </div>
                    ) : (
                      <div className="text-[11px] text-[#FDFDFD]/55">
                        {fa
                          ? "هنوز کلیدی برای این نود صادر نشده است."
                          : "No active key issued for this node yet."}
                      </div>
                    )}
                    {issuedKey && (
                      <CopyableField
                        label="DIDVAN_API_KEY"
                        value={issuedKey}
                      />
                    )}
                  </div>

                  <div className="space-y-2">
                    <CopyableField
                      label={fa ? "۲. دستور اجرای مستقیم didvan-agent" : "2. Direct didvan-agent Command"}
                      value={`DIDVAN_CONTROLLER_URL="${window.location.origin}" DIDVAN_NODE_NAME="${connectNode.name}" DIDVAN_API_KEY="${issuedKey ?? "<PASTE_NODE_API_KEY>"}" DIDVAN_ZURVAN_API_URL="http://127.0.0.1:${connectNode.api_port}" DIDVAN_ZURVAN_TOKEN="<32_CHAR_CORE_TOKEN>" didvan-agent`}
                    />
                  </div>

                  <div className="space-y-2">
                    <div className="font-semibold text-[#FDFDFD]">
                      {fa ? "۳. متغیرهای محیطی Docker / Systemd" : "3. Docker / Systemd Environment"}
                    </div>
                    <pre
                      dir="ltr"
                      className="rounded-xl bg-[#161616] border border-[#6E6E6E]/25 p-3 font-mono text-[11px] text-[#FDFDFD]/90 overflow-x-auto select-all"
                    >{`DIDVAN_CONTROLLER_URL=${window.location.origin}
DIDVAN_NODE_NAME=${connectNode.name}
DIDVAN_API_KEY=${issuedKey ?? "<PASTE_NODE_API_KEY>"}
DIDVAN_ZURVAN_API_URL=http://127.0.0.1:${connectNode.api_port}
DIDVAN_ZURVAN_TOKEN=<32_CHAR_CORE_TOKEN>
DIDVAN_HEARTBEAT_SECS=15`}</pre>
                  </div>
                </div>

                <div className="flex justify-end px-5 py-3 border-t border-[#6E6E6E]/25 bg-[#161616]">
                  <Button size="sm" variant="secondary" onClick={() => setConnectNode(null)}>
                    {fa ? "بستن" : "Done"}
                  </Button>
                </div>
              </motion.div>
            </Dialog.Popup>
          </Dialog.Portal>
        </Dialog.Root>
      )}
    </motion.div>
  );
}
