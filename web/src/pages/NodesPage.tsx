import { useI18n } from "@/lib/i18n";
import { useAutoAnimate } from "@formkit/auto-animate/react";
import { useQuery } from "@tanstack/react-query";
import createGlobe from "cobe";
import { ArrowRightLeft, CheckCircle2, Globe2, MapPin, Pencil, Plus, RefreshCw, Server, Trash2, TriangleAlert, X, Zap } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { CountryFlag, getCountryName } from "@/components/ui/country-flag";
import { CopyableField } from "@/components/ui/origin-inputs";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { opsApi } from "@/lib/api";
import { SPRING_RAIL, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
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
  const { data: nodes, refetch } = useQuery({
    queryKey: ["nodes"],
    queryFn: opsApi.listNodes,
    refetchInterval: 10_000,
  });

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const phiRef = useRef(0.6);
  const markersRef = useRef<Array<{ location: [number, number]; size: number }>>([
    { location: [50.11, 8.68], size: 0.06 },
  ]);
  const globeRef = useRef<ReturnType<typeof createGlobe> | null>(null);
  const [listRef] = useAutoAnimate();
  const [addModalOpen, setAddModalOpen] = useState(false);
  const [addTab, setAddTab] = useState<"auto" | "manual">("auto");
  const [tunnelModalOpen, setTunnelModalOpen] = useState(false);
  const [sshPort, setSshPort] = useState("22");
  const [sshUsername, setSshUsername] = useState("root");
  const [sshPassword, setSshPassword] = useState("");
  const [autoInstalling, setAutoInstalling] = useState(false);
  const [installLog, setInstallLog] = useState<string | null>(null);
  const [installError, setInstallError] = useState<string | null>(null);
  const [name, setName] = useState("eu-fra-01");
  const [address, setAddress] = useState("198.51.100.10");
  const [apiPort, setApiPort] = useState("9090");
  const [tags, setTags] = useState("EU-Edge, Exit");
  const [cityIdx, setCityIdx] = useState(0);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const { locale } = useI18n();
  const isFa = locale === "fa";
  const { data: tunnels, refetch: refetchTunnels } = useQuery({
    queryKey: ["smart-tunnels"],
    queryFn: opsApi.listTunnels,
  });

  // Edit Node Modal state
  const [editingNode, setEditingNode] = useState<any | null>(null);
  const [editName, setEditName] = useState("");
  const [editAddress, setEditAddress] = useState("");
  const [editPort, setEditPort] = useState("9090");
  const [editCountry, setEditCountry] = useState("");
  const [editTags, setEditTags] = useState("");
  const [editSaving, setEditSaving] = useState(false);

  // Smart Tunneling form state
  const [tunSourceId, setTunSourceId] = useState("");
  const [tunTargetId, setTunTargetId] = useState("");
  const [tunMethod, setTunMethod] = useState("backhaul");
  const [tunTransport, setTunTransport] = useState("tcp");
  const [tunListenPort, setTunListenPort] = useState("443");
  const [tunTargetPort, setTunTargetPort] = useState("443");
  const [tunCreating, setTunCreating] = useState(false);
  const [retryingId, setRetryingId] = useState<string | null>(null);

  const openEditNode = (n: any) => {
    setEditingNode(n);
    setEditName(n.name);
    setEditAddress(n.address);
    setEditPort(String(n.api_port));
    setEditCountry(n.country_code ?? "");
    try {
      const parsed = JSON.parse(n.tags_json || "[]");
      setEditTags(Array.isArray(parsed) ? parsed.join(", ") : "");
    } catch {
      setEditTags("");
    }
  };

  const handleSaveNode = async (e: FormEvent) => {
    e.preventDefault();
    if (!editingNode) return;
    setEditSaving(true);
    try {
      await opsApi.updateNode(editingNode.id, {
        name: editName.trim(),
        address: editAddress.trim(),
        api_port: Number(editPort) || 9090,
        tags: editTags.split(",").map((s) => s.trim()).filter(Boolean),
        country_code: editCountry.trim() ? editCountry.trim().toUpperCase() : null,
      });
      toast.success(isFa ? "نود با موفقیت ویرایش شد" : "Node updated");
      setEditingNode(null);
      void refetch();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to update node");
    } finally {
      setEditSaving(false);
    }
  };

  const handleCreateTunnel = async (e: FormEvent) => {
    e.preventDefault();
    if (!tunSourceId || !tunTargetId) {
      toast.error(isFa ? "لطفاً نود مبدا و مقصد را انتخاب کنید" : "Please select both source and destination nodes");
      return;
    }
    setTunCreating(true);
    try {
      const res = await opsApi.createTunnel({
        source_node_id: tunSourceId,
        target_node_id: tunTargetId,
        method: tunMethod,
        transport: tunTransport,
        listen_port: Number(tunListenPort) || 443,
        target_port: Number(tunTargetPort) || 443,
      });
      if (res.status === "active") {
        toast.success(
          isFa
            ? `تانل با موفقیت برقرار و تست شد (${res.latency_ms ?? 0}ms)`
            : `Tunnel active and verified (${res.latency_ms ?? 0}ms)`,
        );
      } else {
        toast.warning(res.diagnostic_hint || res.last_error || "Tunnel created with warnings — see diagnostics");
      }
      setTunnelModalOpen(false);
      void refetchTunnels();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to create tunnel");
    } finally {
      setTunCreating(false);
    }
  };

  const handleRetryTunnel = async (id: string) => {
    setRetryingId(id);
    try {
      const res = await opsApi.retryTunnel(id);
      if (res.status === "active") {
        toast.success(isFa ? `تست تانل موفق بود (${res.latency_ms ?? 0}ms)` : `Tunnel verified (${res.latency_ms ?? 0}ms)`);
      } else {
        toast.warning(res.diagnostic_hint || res.last_error || "Still unreachable");
      }
      void refetchTunnels();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Retry failed");
    } finally {
      setRetryingId(null);
    }
  };

  const displayNodeAddress = (n: any): string => {
    if (n.address && n.address !== "127.0.0.1" && n.address !== "localhost") {
      return `${n.address}:${n.api_port}`;
    }
    try {
      const parsed = JSON.parse(n.tags_json || "[]");
      if (Array.isArray(parsed)) {
        const pub = parsed.find((x: string) => /^\d{1,3}(\.\d{1,3}){3}$/.test(String(x).trim()) && !String(x).startsWith("127."));
        if (pub) return `${pub} (${n.address}:${n.api_port})`;
      }
    } catch {}
    return `${n.address}:${n.api_port}`;
  };

  useEffect(() => {
    const nextMarkers = (nodes ?? [])
      .filter((n) => typeof n.lat === "number" && typeof n.lon === "number")
      .map((n) => ({
        location: [n.lat as number, n.lon as number] as [number, number],
        size: n.is_local ? 0.09 : 0.065,
      }));
    markersRef.current = nextMarkers.length > 0
      ? nextMarkers
      : [{ location: [50.11, 8.68], size: 0.06 }];
    if (globeRef.current) {
      globeRef.current.update({ phi: phiRef.current, markers: markersRef.current });
    }
  }, [nodes]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const GLOBE_SIZE = 280;
    const globe = createGlobe(canvas, {
      devicePixelRatio: 2,
      width: GLOBE_SIZE,
      height: GLOBE_SIZE,
      phi: phiRef.current,
      theta: 0.22,
      dark: 1,
      diffuse: 1.2,
      mapSamples: 14_000,
      mapBrightness: 6,
      baseColor: [0.13, 0.14, 0.16],
      markerColor: [0, 0.56, 0.85],
      glowColor: [0.07, 0.2, 0.3],
      markers: markersRef.current,
    });
    globeRef.current = globe;

    let rafId = 0;
    const tick = () => {
      phiRef.current += 0.0025;
      globe.update({ phi: phiRef.current, markers: markersRef.current });
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);

    return () => {
      cancelAnimationFrame(rafId);
      globe.destroy();
      globeRef.current = null;
    };
  }, []);

  const handleAutoInstall = async (e: FormEvent) => {
    e.preventDefault();
    setInstallError(null);
    setInstallLog(null);
    setAutoInstalling(true);
    const city = CITY_PRESETS[cityIdx] ?? CITY_PRESETS[0];
    try {
      const res = await opsApi.autoInstallNode({
        name: name.trim(),
        host: address.trim(),
        ssh_port: Number(sshPort) || 22,
        ssh_username: sshUsername.trim() || "root",
        ssh_password: sshPassword,
        api_port: Number(apiPort) || 9090,
        tags: tags.split(",").map((t) => t.trim()).filter(Boolean),
        country_code: city.cc,
        lat: city.lat,
        lon: city.lon,
        controller_url: window.location.origin,
      });
      setInstallLog(res.log);
      setSshPassword("");
      toast.success(isFa ? `نود ${res.node.name} به‌صورت خودکار نصب و متصل شد` : res.message);
      void refetch();
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Auto-install failed";
      setInstallError(msg);
      toast.error(isFa ? "نصب خودکار ناموفق بود" : "Auto-install failed");
    } finally {
      setAutoInstalling(false);
    }
  };

  const handleRegister = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    const city = CITY_PRESETS[cityIdx] ?? CITY_PRESETS[0];
    try {
      await opsApi.createNode({
        name,
        address,
        api_port: Number(apiPort) || 9090,
        tags: tags
          .split(",")
          .map((t) => t.trim())
          .filter(Boolean),
        country_code: city.cc,
        lat: city.lat,
        lon: city.lon,
      });
      toast.success(t("Edge node '{name}' registered", { name }));
      setName("");
      setAddModalOpen(false);
      void refetch();
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Node registration failed";
      setErrorMsg(msg);
      toast.error(msg);
    }
  };

  const nodeList = nodes ?? [];
  const onlineCount = nodeList.filter((n) => n.status === "online").length;
  const totalNodeTraffic = nodeList.reduce(
    (acc, n) => acc + (n.traffic_down_bytes ?? 0) + (n.traffic_up_bytes ?? 0),
    0,
  );
  const tunnelList = tunnels ?? [];

  return (
    <motion.div variants={STAGGER_CONTAINER} initial="hidden" animate="show" className="space-y-5">
      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {t("nodes.title")}
          </h1>
          <p className="text-xs text-[#6E6E6E]">
            {t("nodes.subtitle")}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            onClick={() => setTunnelModalOpen(true)}
          >
            <ArrowRightLeft className="h-3.5 w-3.5 text-[#F08700]" strokeWidth={1.75} />
            <span>{isFa ? "تانل هوشمند" : "Smart Tunneling"}</span>
          </Button>
          <Button
            size="sm"
            variant="primary"
            onClick={() => setAddModalOpen(true)}
          >
            <Plus className="h-3.5 w-3.5" strokeWidth={1.75} />
            <span>{isFa ? "ثبت نود جدید" : "Add Node"}</span>
          </Button>
        </div>
      </motion.div>

      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

      <motion.div variants={STAGGER_ITEM} className="grid grid-cols-1 lg:grid-cols-12 gap-4 items-stretch">
        <Card className="lg:col-span-5 p-5 flex flex-col justify-between gap-4 relative overflow-hidden">
          <div className="flex items-center justify-between gap-2 relative z-10">
            <div className="flex items-center gap-2 text-xs font-mono text-[#FDFDFD]/80">
              <Globe2 className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
              <span>{isFa ? "کره زنده نودها" : "Live Fleet Globe"}</span>
            </div>
            <Badge tone="blue" className="font-mono">
              {isFa ? `${onlineCount}/${nodeList.length} آنلاین` : `${onlineCount}/${nodeList.length} online`}
            </Badge>
          </div>

          <div className="flex w-full items-center justify-center py-2">
            <div className="relative h-[280px] w-[280px] shrink-0">
              <div className="pointer-events-none absolute inset-0 rounded-full bg-[radial-gradient(circle,rgba(0,123,181,0.22)_0%,rgba(0,123,181,0.05)_55%,transparent_75%)]" />
              <div className="relative z-10 h-[280px] w-[280px]">
                <canvas ref={canvasRef} style={{ width: "100%", height: "100%" }} className="block" />
              </div>
            </div>
          </div>

          <div className="grid grid-cols-3 gap-2 pt-3 border-t border-[#6E6E6E]/20 relative z-10">
            <div className="rounded-lg bg-[#161616] px-3 py-2">
              <div className="text-[10px] text-[#6E6E6E]">{isFa ? "کل نودها" : "Nodes"}</div>
              <div className="text-sm font-semibold font-mono text-[#FDFDFD] mt-0.5">{nodeList.length}</div>
            </div>
            <div className="rounded-lg bg-[#161616] px-3 py-2">
              <div className="text-[10px] text-[#6E6E6E]">{isFa ? "آنلاین" : "Online"}</div>
              <div className="text-sm font-semibold font-mono text-emerald-400 mt-0.5">{onlineCount}</div>
            </div>
            <div className="rounded-lg bg-[#161616] px-3 py-2">
              <div className="text-[10px] text-[#6E6E6E]">{isFa ? "کل ترافیک" : "Traffic"}</div>
              <div className="text-sm font-semibold font-mono text-[#007BB5] mt-0.5 truncate">{formatBytes(totalNodeTraffic)}</div>
            </div>
          </div>
        </Card>

        <Card className="lg:col-span-7 p-5 flex flex-col gap-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-semibold text-[#FDFDFD]">
              <Server className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
              <span>{t("Registered Nodes")}</span>
            </div>
            <span className="text-[11px] font-mono text-[#6E6E6E]">
              {isFa ? `${nodeList.length} سرور ثبت‌شده` : `${nodeList.length} servers`}
            </span>
          </div>

          <div ref={listRef} className="space-y-3 flex-1 overflow-y-auto pr-0.5">
            {nodeList.length === 0 ? (
              <div className="flex h-48 flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-[#6E6E6E]/30 bg-[#161616]/50 text-center px-4">
                <Server className="h-6 w-6 text-[#6E6E6E]" strokeWidth={1.5} />
                <div className="text-xs text-[#6E6E6E]">
                  {isFa ? "هنوز نودی ثبت نشده است" : "No edge nodes registered yet"}
                </div>
                <Button size="sm" variant="primary" onClick={() => setAddModalOpen(true)}>
                  <Plus className="h-3.5 w-3.5" />
                  {isFa ? "ثبت اولین نود" : "Add First Node"}
                </Button>
              </div>
            ) : (
              nodeList.map((n) => {
                const regionName = getCountryName(n.country_code);
                return (
                  <div
                    key={n.id}
                    className="flex items-start sm:items-center justify-between gap-3 rounded-xl border border-[#6E6E6E]/25 bg-[#161616] px-4 py-3.5 hover:border-[#007BB5]/45 transition-colors"
                  >
                    <div className="flex items-start sm:items-center gap-3.5 min-w-0">
                      <CountryFlag code={n.country_code} size="lg" />
                      <div className="space-y-1.5 min-w-0">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-sm font-semibold text-[#FDFDFD] truncate">
                            {n.name}
                          </span>
                          <Badge tone={n.status === "online" ? "blue" : "orange"}>
                            {formatLabel(n.status)}
                          </Badge>
                          {n.is_local && <Badge tone="grey">{t("Primary")}</Badge>}
                        </div>
                        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-xs">
                          <span className="font-mono text-[#FDFDFD]/85">
                            {displayNodeAddress(n)}
                          </span>
                          {regionName && (
                            <span className="inline-flex items-center gap-1 text-[#FDFDFD]/70">
                              <MapPin className="h-3 w-3 text-[#007BB5] shrink-0" strokeWidth={2} />
                              <span>{regionName}</span>
                              {n.country_code && (
                                <span className="font-mono text-[#6E6E6E]">
                                  · {n.country_code.toUpperCase()}
                                </span>
                              )}
                            </span>
                          )}
                          {n.last_seen_at && (
                            <span className="font-mono text-[#6E6E6E]">
                              · {new Date(n.last_seen_at).toLocaleTimeString()}
                            </span>
                          )}
                        </div>
                        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] font-mono text-[#6E6E6E]">
                          {!n.is_local && ((n.cpu_percent ?? 0) > 0 || (n.memory_used_bytes ?? 0) > 0) && (
                            <>
                              <span>CPU {(n.cpu_percent ?? 0).toFixed(1)}%</span>
                              <span>RAM {formatBytes(n.memory_used_bytes ?? 0)}</span>
                            </>
                          )}
                          <span>{n.active_connections ?? 0} Conns</span>
                          <span className="text-[#007BB5]">
                            ↓ {formatBytes(n.traffic_down_bytes ?? 0)}
                          </span>
                          <span className="text-[#F08700]">
                            ↑ {formatBytes(n.traffic_up_bytes ?? 0)}
                          </span>
                          <span className="text-[#FDFDFD]/85">
                            {t("nodes.traffic")}: {formatBytes((n.traffic_down_bytes ?? 0) + (n.traffic_up_bytes ?? 0))}
                          </span>
                        </div>
                      </div>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      <Button
                        size="icon"
                        variant="ghost"
                        title={isFa ? "ویرایش نود" : "Edit Node"}
                        onClick={() => openEditNode(n)}
                      >
                        <Pencil className="h-4 w-4 text-[#007BB5]" />
                      </Button>
                      {!n.is_local && (
                        <Button
                          size="icon"
                          variant="ghost"
                          onClick={async () => {
                            await opsApi.deleteNode(n.id);
                            toast.success(t("Removed node '{name}'", { name: n.name }));
                            void refetch();
                          }}
                        >
                          <Trash2 className="h-4 w-4 text-[#F08700]" />
                        </Button>
                      )}
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM}>
        <Card className="p-5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-semibold text-[#FDFDFD]">
              <ArrowRightLeft className="h-4 w-4 text-[#F08700]" strokeWidth={1.75} />
              <span>{isFa ? "تانل‌های هوشمند فعال" : "Smart Tunnels"}</span>
              <Badge tone={tunnelList.length > 0 ? "blue" : "grey"} className="font-mono">
                {tunnelList.length}
              </Badge>
            </div>
            <Button size="sm" variant="secondary" onClick={() => setTunnelModalOpen(true)}>
              <Plus className="h-3.5 w-3.5" />
              {isFa ? "ساخت تانل جدید" : "New Tunnel"}
            </Button>
          </div>

          {tunnelList.length === 0 ? (
            <div className="rounded-lg bg-[#161616] border border-[#6E6E6E]/20 px-4 py-4 text-xs text-[#6E6E6E] flex flex-wrap items-center justify-between gap-2">
              <span>
                {isFa
                  ? "هنوز تانلی ساخته نشده است. با دکمه «تانل هوشمند» روش‌هایی مثل BackPack، WatTunnel یا C-Tunnel را راه‌اندازی کنید."
                  : "No tunnels configured yet. Click Smart Tunneling to set up BackPack, WatTunnel, C-Tunnel, and more."}
              </span>
            </div>
          ) : (
            <div className="space-y-2.5">
              {tunnelList.map((tun) => (
                <div key={tun.id} className="rounded-lg border border-[#6E6E6E]/25 bg-[#161616] p-3.5 space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2 flex-wrap">
                      {tun.status === "active" ? (
                        <CheckCircle2 className="h-4 w-4 text-[#007BB5]" />
                      ) : (
                        <TriangleAlert className="h-4 w-4 text-[#F08700]" />
                      )}
                      <span className="text-xs font-semibold text-[#FDFDFD]">{tun.name}</span>
                      <Badge tone={tun.status === "active" ? "blue" : "orange"}>
                        {tun.status === "active"
                          ? isFa ? `فعال · ${tun.latency_ms ?? 0}ms` : `Active · ${tun.latency_ms ?? 0}ms`
                          : tun.status === "degraded"
                            ? isFa ? "نیاز به اجرای سرویس مبدا" : "Awaiting Source Listener"
                            : isFa ? "خطا در اتصال" : "Connection Failed"}
                      </Badge>
                      <span className="text-[11px] font-mono text-[#6E6E6E]">
                        {tun.method.toUpperCase()} · {tun.transport.toUpperCase()} · :{tun.listen_port} → :{tun.target_port}
                      </span>
                    </div>
                    <div className="flex items-center gap-1.5">
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={retryingId === tun.id}
                        onClick={() => void handleRetryTunnel(tun.id)}
                      >
                        <RefreshCw className={`h-3.5 w-3.5 ${retryingId === tun.id ? "animate-spin" : ""}`} />
                        <span>{isFa ? "تلاش مجدد" : "Retry"}</span>
                      </Button>
                      <Button
                        size="icon"
                        variant="ghost"
                        onClick={async () => {
                          await opsApi.deleteTunnel(tun.id);
                          void refetchTunnels();
                        }}
                      >
                        <Trash2 className="h-3.5 w-3.5 text-[#F08700]" />
                      </Button>
                    </div>
                  </div>
                  {(tun.diagnostic_hint || tun.last_error) && (
                    <div className="rounded-md bg-[#F08700]/10 border border-[#F08700]/30 px-3 py-2 text-xs text-[#F08700] space-y-1">
                      {tun.diagnostic_hint && <div>{tun.diagnostic_hint}</div>}
                      {tun.last_error && <div className="font-mono text-[10px] opacity-80">{tun.last_error}</div>}
                    </div>
                  )}
                  <details className="text-[11px]">
                    <summary className="cursor-pointer text-[#007BB5] hover:underline">
                      {isFa ? "نمایش کانفیگ آماده برای نود مبدا و مقصد" : "Show generated tunnel config"}
                    </summary>
                    <pre className="mt-2 rounded-md bg-[#1D1D1D] p-2.5 font-mono text-[11px] text-[#FDFDFD]/85 overflow-x-auto whitespace-pre-wrap">
                      {tun.config_preview}
                    </pre>
                  </details>
                </div>
              ))}
            </div>
          )}
        </Card>
      </motion.div>

      {addModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4"
          onClick={() => {
            if (!autoInstalling) setAddModalOpen(false);
          }}
        >
          <div
            className="w-full max-w-xl rounded-xl border border-[#6E6E6E]/35 bg-[#1D1D1D] p-5 space-y-4 shadow-2xl max-h-[90vh] overflow-y-auto"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2 text-sm font-semibold text-[#FDFDFD]">
                <Plus className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
                <span>{isFa ? "افزودن نود جدید" : "Add Edge Node"}</span>
              </div>
              <button
                type="button"
                disabled={autoInstalling}
                onClick={() => setAddModalOpen(false)}
                className="rounded-lg p-1 text-[#6E6E6E] hover:text-[#FDFDFD] cursor-pointer disabled:opacity-40"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="inline-flex w-full items-center gap-1 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] p-1">
              {(
                [
                  { key: "auto", label: isFa ? "افزودن هوشمند با SSH" : "Smart Auto-Install", icon: Zap },
                  { key: "manual", label: isFa ? "ثبت دستی" : "Manual", icon: Server },
                ] as const
              ).map((item) => {
                const Icon = item.icon;
                const active = addTab === item.key;
                return (
                  <button
                    key={item.key}
                    type="button"
                    disabled={autoInstalling}
                    onClick={() => {
                      setAddTab(item.key);
                      setInstallError(null);
                    }}
                    className="relative flex-1 flex items-center justify-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium cursor-pointer"
                  >
                    {active && (
                      <motion.div
                        layoutId="add-node-tab-pill"
                        transition={SPRING_RAIL}
                        className="absolute inset-0 rounded-md bg-[#007BB5]"
                      />
                    )}
                    <Icon
                      className={`relative z-10 h-3.5 w-3.5 ${active ? "text-[#FDFDFD]" : "text-[#6E6E6E]"}`}
                      strokeWidth={1.75}
                    />
                    <span className={`relative z-10 ${active ? "text-[#FDFDFD]" : "text-[#FDFDFD]/75"}`}>
                      {item.label}
                    </span>
                  </button>
                );
              })}
            </div>

            {addTab === "auto" ? (
              <form onSubmit={handleAutoInstall} className="space-y-3">
                <p className="text-[11px] text-[#6E6E6E] leading-relaxed">
                  {isFa
                    ? "اطلاعات SSH سرور جدید را وارد کنید تا هسته زروان و ایجنت دیدبان به‌صورت خودکار نصب، کانفیگ و به این پنل متصل شوند. رمز SSH ذخیره نمی‌شود."
                    : "Enter SSH credentials to automatically install Zurvan Core and Didvan Agent, connect back to this panel, and register the node. Your password is never stored."}
                </p>

                <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
                  <div className="space-y-1">
                    <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "نام نود" : "Node Name"}</label>
                    <Input required value={name} onChange={(e) => setName(e.target.value)} placeholder="eu-de-02" />
                  </div>
                  <div className="sm:col-span-2 space-y-1">
                    <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "آی‌پی یا دامنه سرور" : "Server IP / Hostname"}</label>
                    <Input
                      required
                      value={address}
                      onChange={(e) => setAddress(e.target.value)}
                      placeholder="198.51.100.10"
                      className="font-mono"
                    />
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
                  <div className="space-y-1">
                    <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "پورت SSH" : "SSH Port"}</label>
                    <Input required value={sshPort} onChange={(e) => setSshPort(e.target.value)} className="font-mono" />
                  </div>
                  <div className="space-y-1">
                    <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "نام کاربری" : "SSH User"}</label>
                    <Input required value={sshUsername} onChange={(e) => setSshUsername(e.target.value)} className="font-mono" />
                  </div>
                  <div className="space-y-1">
                    <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "پورت API هسته" : "API Port"}</label>
                    <Input required value={apiPort} onChange={(e) => setApiPort(e.target.value)} className="font-mono" />
                  </div>
                </div>

                <div className="space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "رمز عبور SSH" : "SSH Password"}</label>
                  <Input
                    required
                    type="password"
                    value={sshPassword}
                    onChange={(e) => setSshPassword(e.target.value)}
                    placeholder="••••••••"
                    className="font-mono"
                    autoComplete="new-password"
                  />
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                  <AppSelect
                    value={String(cityIdx)}
                    onValueChange={(v) => setCityIdx(Number(v))}
                    options={CITY_PRESETS.map((c, idx) => ({ value: String(idx), label: c.label }))}
                  />
                  <Input
                    value={tags}
                    onChange={(e) => setTags(e.target.value)}
                    placeholder="EU-Edge, Exit"
                  />
                </div>

                {installError && (
                  <pre className="rounded-lg border border-[#F08700]/40 bg-[#F08700]/10 p-3 text-[11px] font-mono text-[#F08700] whitespace-pre-wrap max-h-40 overflow-y-auto">
                    {installError}
                  </pre>
                )}

                {installLog && !installError && (
                  <pre className="rounded-lg border border-emerald-500/35 bg-emerald-500/10 p-3 text-[11px] font-mono text-emerald-300 whitespace-pre-wrap max-h-40 overflow-y-auto">
                    {installLog}
                  </pre>
                )}

                <div className="flex items-center justify-end gap-2 pt-1">
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    disabled={autoInstalling}
                    onClick={() => setAddModalOpen(false)}
                  >
                    {isFa ? "بستن" : "Close"}
                  </Button>
                  <Button type="submit" size="sm" disabled={autoInstalling}>
                    {autoInstalling ? (
                      <>
                        <RefreshCw className="h-3.5 w-3.5 animate-spin" />
                        <span>{isFa ? "در حال نصب و اتصال..." : "Installing & Connecting..."}</span>
                      </>
                    ) : (
                      <>
                        <Zap className="h-3.5 w-3.5" />
                        <span>{isFa ? "نصب و اتصال خودکار" : "Install & Connect"}</span>
                      </>
                    )}
                  </Button>
                </div>
              </form>
            ) : (
              <form onSubmit={handleRegister} className="space-y-3">
                <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
                  <Input required value={name} onChange={(e) => setName(e.target.value)} placeholder="eu-fra-01" />
                  <Input
                    required
                    value={address}
                    onChange={(e) => setAddress(e.target.value)}
                    placeholder={t("IP or Hostname")}
                    className="font-mono"
                  />
                  <Input value={apiPort} onChange={(e) => setApiPort(e.target.value)} className="font-mono" />
                </div>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                  <AppSelect
                    value={String(cityIdx)}
                    onValueChange={(v) => setCityIdx(Number(v))}
                    options={CITY_PRESETS.map((c, idx) => ({ value: String(idx), label: c.label }))}
                  />
                  <Input
                    value={tags}
                    onChange={(e) => setTags(e.target.value)}
                    placeholder="EU-Edge, Relay-Entry"
                  />
                </div>
                <div className="pt-2 border-t border-[#6E6E6E]/25">
                  <CopyableField
                    label="Remote Agent Launch Command"
                    value={`didvan-agent --controller-url ${window.location.origin} --node-name ${name || "eu-fra-01"}`}
                  />
                </div>
                <div className="flex items-center justify-end gap-2 pt-1">
                  <Button type="button" variant="secondary" size="sm" onClick={() => setAddModalOpen(false)}>
                    {isFa ? "انصراف" : "Cancel"}
                  </Button>
                  <Button type="submit" size="sm">{t("Register Node")}</Button>
                </div>
              </form>
            )}
          </div>
        </div>
      )}

      {tunnelModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4"
          onClick={() => setTunnelModalOpen(false)}
        >
          <div
            className="w-full max-w-xl rounded-xl border border-[#6E6E6E]/35 bg-[#1D1D1D] p-5 space-y-4 shadow-2xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start justify-between gap-3">
              <div>
                <div className="flex items-center gap-2 text-sm font-semibold text-[#FDFDFD]">
                  <ArrowRightLeft className="h-4 w-4 text-[#F08700]" strokeWidth={1.75} />
                  <span>{isFa ? "تانل هوشمند بین نودها" : "Smart Node-to-Node Tunneling"}</span>
                </div>
                <p className="text-xs text-[#6E6E6E] mt-0.5">
                  {isFa
                    ? "نود مبدا، مقصد و روش تانل را انتخاب کنید تا کانفیگ ساخته شود و اتصال تست شود"
                    : "Choose source and destination nodes with a method to generate config and probe connectivity"}
                </p>
              </div>
              <button
                type="button"
                onClick={() => setTunnelModalOpen(false)}
                className="rounded-lg p-1 text-[#6E6E6E] hover:text-[#FDFDFD] cursor-pointer"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <form onSubmit={handleCreateTunnel} className="space-y-3.5">
              {nodeList.length < 2 && (
                <div className="rounded-lg border border-[#F08700]/35 bg-[#F08700]/10 px-3 py-2 text-xs text-[#F08700]">
                  {isFa
                    ? "برای ایجاد تانل حداقل به 2 نود متفاوت نیاز است."
                    : "At least 2 different nodes are required to create a tunnel."}
                </div>
              )}
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <div className="space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "نود مبدا" : "Source Node"}</label>
                  <select
                    value={tunSourceId}
                    onChange={(e) => {
                      const val = e.target.value;
                      setTunSourceId(val);
                      if (val && val === tunTargetId) setTunTargetId("");
                    }}
                    className="w-full h-9 rounded-lg bg-[#161616] border border-[#6E6E6E]/30 px-2.5 text-xs text-[#FDFDFD] focus:outline-none focus:border-[#007BB5]"
                  >
                    <option value="">{isFa ? "انتخاب نود مبدا..." : "Select source..."}</option>
                    {nodeList
                      .filter((n) => n.id !== tunTargetId)
                      .map((n) => (
                        <option key={n.id} value={n.id}>
                          {n.name} {n.country_code ? `· ${n.country_code}` : ""}
                        </option>
                      ))}
                  </select>
                </div>

                <div className="space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "نود مقصد" : "Destination Node"}</label>
                  <select
                    value={tunTargetId}
                    onChange={(e) => {
                      const val = e.target.value;
                      setTunTargetId(val);
                      if (val && val === tunSourceId) setTunSourceId("");
                    }}
                    className="w-full h-9 rounded-lg bg-[#161616] border border-[#6E6E6E]/30 px-2.5 text-xs text-[#FDFDFD] focus:outline-none focus:border-[#007BB5]"
                  >
                    <option value="">{isFa ? "انتخاب نود مقصد..." : "Select target..."}</option>
                    {nodeList
                      .filter((n) => n.id !== tunSourceId)
                      .map((n) => (
                        <option key={n.id} value={n.id}>
                          {n.name} {n.country_code ? `· ${n.country_code}` : ""}
                        </option>
                      ))}
                  </select>
                </div>
              </div>

              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <div className="space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "روش تانل" : "Tunnel Method"}</label>
                  <select
                    value={tunMethod}
                    onChange={(e) => {
                      const next = e.target.value;
                      setTunMethod(next);
                      if (next === "ctunnel") setTunTransport("game-udp");
                      else if (next === "wattunnel") setTunTransport("icmp");
                      else if (next === "backpack") setTunTransport("tcp");
                    }}
                    className="w-full h-9 rounded-lg bg-[#161616] border border-[#6E6E6E]/30 px-2.5 text-xs font-mono text-[#FDFDFD] focus:outline-none focus:border-[#007BB5]"
                  >
                    <option value="backhaul">Backhaul</option>
                    <option value="backpack">BackPack</option>
                    <option value="wattunnel">WatTunnel</option>
                    <option value="ctunnel">C-Tunnel · Gaming</option>
                    <option value="rathole">Rathole</option>
                    <option value="gost">GOST</option>
                    <option value="ssh_reverse">SSH Reverse</option>
                    <option value="wireguard">WireGuard Mesh</option>
                    <option value="haproxy">HAProxy L4 TCP</option>
                  </select>
                </div>

                <div className="space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "ترنسپورت" : "Transport"}</label>
                  <select
                    value={tunTransport}
                    onChange={(e) => setTunTransport(e.target.value)}
                    className="w-full h-9 rounded-lg bg-[#161616] border border-[#6E6E6E]/30 px-2.5 text-xs font-mono text-[#FDFDFD] focus:outline-none focus:border-[#007BB5]"
                  >
                    <option value="tcp">TCP</option>
                    <option value="tcpmux">TCPMux</option>
                    <option value="ws">WebSocket</option>
                    <option value="wss">WSS</option>
                    <option value="tls">TLS</option>
                    <option value="h2">HTTP/2</option>
                    <option value="grpc">gRPC</option>
                    <option value="udp">UDP</option>
                    <option value="udpmux">UDPMux</option>
                    <option value="udp-dns">UDP-DNS</option>
                    <option value="udp-hop">UDP-Hop</option>
                    <option value="icmp">ICMP</option>
                    <option value="pck">PCK</option>
                    <option value="faketcp">FakeTCP</option>
                    <option value="stealth-tcp">Stealth TCP</option>
                    <option value="stealth-ws">Stealth WS</option>
                    <option value="awg">AmneziaWG</option>
                    <option value="game-udp">Game UDP · DSCP EF</option>
                    <option value="game-fec">Game FEC · XOR</option>
                    <option value="game-dup">Game Dup</option>
                    <option value="game-kcp">Game KCP · 5ms</option>
                  </select>
                </div>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div className="space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "پورت مبدا" : "Listen Port"}</label>
                  <Input value={tunListenPort} onChange={(e) => setTunListenPort(e.target.value)} className="h-9 text-xs font-mono" />
                </div>
                <div className="space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "پورت مقصد" : "Target Port"}</label>
                  <Input value={tunTargetPort} onChange={(e) => setTunTargetPort(e.target.value)} className="h-9 text-xs font-mono" />
                </div>
              </div>

              <div className="flex items-center justify-end gap-2 pt-2">
                <Button type="button" variant="secondary" size="sm" onClick={() => setTunnelModalOpen(false)}>
                  {isFa ? "انصراف" : "Cancel"}
                </Button>
                <Button type="submit" size="sm" disabled={tunCreating || !tunSourceId || !tunTargetId || tunSourceId === tunTargetId}>
                  {tunCreating
                    ? isFa ? "در حال تست..." : "Testing..."
                    : isFa ? "ساخت و تست تانل" : "Create & Test"}
                </Button>
              </div>
            </form>
          </div>
        </div>
      )}

      {editingNode && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4">
          <div className="w-full max-w-md rounded-xl border border-[#6E6E6E]/35 bg-[#1D1D1D] p-5 space-y-4 shadow-2xl">
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-semibold text-[#FDFDFD]">
                {isFa ? "ویرایش نود" : "Edit Node"}
              </h3>
              <button
                type="button"
                onClick={() => setEditingNode(null)}
                className="rounded-lg p-1 text-[#6E6E6E] hover:text-[#FDFDFD] cursor-pointer"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <form onSubmit={handleSaveNode} className="space-y-3">
              <div className="space-y-1">
                <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "نام نود" : "Node Name"}</label>
                <Input required value={editName} onChange={(e) => setEditName(e.target.value)} className="text-xs" />
              </div>
              <div className="grid grid-cols-3 gap-2.5">
                <div className="col-span-2 space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "آدرس یا IP" : "Address / IP"}</label>
                  <Input required value={editAddress} onChange={(e) => setEditAddress(e.target.value)} className="font-mono text-xs" />
                </div>
                <div className="space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "پورت API" : "API Port"}</label>
                  <Input required value={editPort} onChange={(e) => setEditPort(e.target.value)} className="font-mono text-xs" />
                </div>
              </div>
              <div className="grid grid-cols-3 gap-2.5">
                <div className="space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "کد کشور" : "Country Code"}</label>
                  <Input value={editCountry} onChange={(e) => setEditCountry(e.target.value)} placeholder="DE" className="font-mono text-xs uppercase" />
                </div>
                <div className="col-span-2 space-y-1">
                  <label className="text-[11px] text-[#FDFDFD]/70">{isFa ? "تگ‌ها" : "Tags"}</label>
                  <Input value={editTags} onChange={(e) => setEditTags(e.target.value)} placeholder="EU-Edge, Exit" className="text-xs" />
                </div>
              </div>
              <div className="flex items-center justify-end gap-2 pt-2">
                <Button type="button" variant="secondary" size="sm" onClick={() => setEditingNode(null)}>
                  {isFa ? "انصراف" : "Cancel"}
                </Button>
                <Button type="submit" size="sm" disabled={editSaving}>
                  {editSaving ? (isFa ? "در حال ذخیره..." : "Saving...") : (isFa ? "ذخیره تغییرات" : "Save Changes")}
                </Button>
              </div>
            </form>
          </div>
        </div>
      )}

    </motion.div>
  );
}
