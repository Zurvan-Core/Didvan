import NumberFlow from "@number-flow/react";
import { useQuery } from "@tanstack/react-query";
import { Activity, ArrowDownUp, Check, Cpu, ExternalLink, GitBranch,
  HardDrive, Network, Play, RefreshCw, RotateCcw, Square, X } from "lucide-react";
import { motion } from "motion/react";
import { useState } from "react";
import { toast } from "sonner";
import { Sparkline } from "@/components/sparkline";
import { TrafficRollupChart } from "@/components/traffic-rollup-chart";
import { Badge, Button, Card, InlineAlert } from "@/components/ui/primitives";
import { api, opsApi, type HostMetricsSnapshot, type ZurvanMetricsSnapshot , systemApi } from "@/lib/api";
import { STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
import { useI18n } from "@/lib/i18n";
import { formatBytes, formatRate, formatUptime } from "@/lib/utils";

export function OverviewPage({
  latestHost,
  hostHistory,
  zurvanMetrics,
}: {
  latestHost: HostMetricsSnapshot | null;
  hostHistory: HostMetricsSnapshot[];
  zurvanMetrics: ZurvanMetricsSnapshot | null;
}) {
  const { t } = useI18n();
  const { locale } = useI18n();
  const isFa = locale === "fa";
  const {
    data: versionInfo,
    refetch: refetchVersions,
    isFetching: checkingReleases,
  } = useQuery({
    queryKey: ["zurvan-releases"],
    queryFn: () => systemApi.zurvanReleases(false),
    staleTime: 25 * 1000,
    refetchInterval: 30_000,
  });
  const [coreModalOpen, setCoreModalOpen] = useState(false);
  const [switchingTag, setSwitchingTag] = useState<string | null>(null);
  const [refreshingReleases, setRefreshingReleases] = useState(false);

  const handleRefreshReleases = async () => {
    setRefreshingReleases(true);
    try {
      await systemApi.zurvanReleases(true);
      await refetchVersions();
      toast.success(isFa ? "لیست نسخه‌ها از گیت‌هاب بروز شد" : "Releases synced from GitHub");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to sync GitHub releases");
    } finally {
      setRefreshingReleases(false);
    }
  };

  const handleSwitchCore = async (targetTag: string) => {
    if (!targetTag || switchingTag) return;
    const rel = versionInfo?.releases.find((r) => r.tag === targetTag);
    setSwitchingTag(targetTag);
    try {
      const res = await systemApi.zurvanSwitch(targetTag, rel?.download_url || undefined);
      toast.success(res.message);
      void refetchVersions();
      void refetch();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to switch Zurvan Core version");
    } finally {
      setSwitchingTag(null);
    }
  };

  const installedCoreMatch = (versionInfo?.core_version ?? "").match(/v?(\d+\.\d+(?:\.\d+)?)/i);
  const installedCoreTag = installedCoreMatch ? `v${installedCoreMatch[1]}` : "";
  const shortCoreLabel = installedCoreTag
    ? (isFa ? `هسته ${installedCoreTag}` : `Core ${installedCoreTag}`)
    : (isFa ? "هسته" : "Core");
  const [actionError, setActionError] = useState<string | null>(null);
  const { data: trafficSummary } = useQuery({
    queryKey: ["traffic-summary"],
    queryFn: opsApi.trafficSummary,
    refetchInterval: 10_000,
  });
  const { data: status, refetch } = useQuery({
    queryKey: ["zurvan-status"],
    queryFn: api.zurvanStatus,
    refetchInterval: 5000,
  });

  const { data: rollups } = useQuery({
    queryKey: ["traffic-rollups-hourly"],
    queryFn: () => opsApi.trafficRollups("user", "hourly", 24),
    refetchInterval: 30000,
  });

  const rollupPoints = rollups ?? [];
  const rollupDownTotal = rollupPoints.reduce((acc, p) => acc + p.bytes_down, 0);
  const rollupUpTotal = rollupPoints.reduce((acc, p) => acc + p.bytes_up, 0);
  const rollupTotal = rollupDownTotal + rollupUpTotal;

  const memPct =
    latestHost && latestHost.memory_total_bytes > 0
      ? Number(((latestHost.memory_used_bytes / latestHost.memory_total_bytes) * 100).toFixed(1))
      : 0;
  const cpuPct = latestHost ? Number(latestHost.cpu_usage_percent.toFixed(1)) : 0;
  const activeConns = zurvanMetrics?.active_connections ?? status?.health?.active_connections ?? 0;
  const generation = zurvanMetrics?.generation ?? status?.health?.generation ?? 0;

  const cpuSeries = hostHistory.map((h) => h.cpu_usage_percent);
  const netSeries = hostHistory.map((h) => h.net_rx_bytes_per_sec + h.net_tx_bytes_per_sec);

  const runAction = async (label: string, fn: () => Promise<unknown>) => {
    setActionError(null);
    try {
      await fn();
      toast.success(label);
      void refetch();
    } catch (err) {
      const msg = err instanceof Error ? err.message : t("Action failed");
      setActionError(msg);
      toast.error(msg);
    }
  };

  const effectiveState = zurvanMetrics?.supervisor_state ?? status?.supervisor_state;
  const isApiHealthy = Boolean(status?.health);
  const isDegraded = effectiveState === "running" && status != null && !isApiHealthy;

  const stateTone =
    effectiveState === "running" && !isDegraded
      ? "blue"
      : effectiveState === "crashed" || effectiveState === "not_installed" || isDegraded
        ? "orange"
        : "grey";

  const stateLabel = isDegraded
    ? isFa
      ? "خطای ارتباط با هسته"
      : "Unhealthy"
    : t(`status.${effectiveState ?? "checking"}`);

  const coreErrorBanner =
    actionError ??
    status?.last_error ??
    (isDegraded
      ? isFa
        ? "پروسه هسته زروان پاسخ نمی‌دهد یا در هنگام راه‌اندازی با خطا مواجه شده است. لطفاً لاگ‌ها یا پورت اینباندها را بررسی کنید."
        : "Zurvan core is not responding on its health API. Check core logs or inbound port bindings."
      : effectiveState === "crashed"
        ? isFa
          ? "هسته زروان متوقف (کرش) شده است."
          : "Zurvan core has crashed and is not running."
        : null);

  const isCoreRunning =
    effectiveState === "running" || effectiveState === "starting";

  return (
    <motion.div
      variants={STAGGER_CONTAINER}
      initial="hidden"
      animate="show"
      className="space-y-5"
    >
      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">{t("overview.title")}</h1>
          <p className="text-xs text-[#6E6E6E]">
            {t("overview.subtitle")}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <a
            href="https://github.com/Zurvan-Core/Didvan"
            target="_blank"
            rel="noreferrer"
            className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#6E6E6E]/30 bg-[#161616] px-2.5 text-xs font-mono text-[#FDFDFD]/85 hover:border-[#007BB5]/60 hover:text-[#FDFDFD] transition-colors"
            title={isFa ? "نسخه پنل Didvan" : "Didvan Panel Version"}
          >
            <GitBranch className="h-3.5 w-3.5 text-[#007BB5]" strokeWidth={1.75} />
            <span>{isFa ? `پنل v${versionInfo?.panel_version ?? "0.1.2"}` : `Panel v${versionInfo?.panel_version ?? "0.1.2"}`}</span>
          </a>
          <button
            type="button"
            onClick={() => setCoreModalOpen(true)}
            className={`inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs font-mono transition-colors cursor-pointer ${
              versionInfo?.update_available
                ? "border-[#F08700]/60 bg-[#F08700]/10 text-[#FDFDFD] hover:bg-[#F08700]/20"
                : "border-[#6E6E6E]/30 bg-[#161616] text-[#FDFDFD]/85 hover:border-[#007BB5]/60 hover:text-[#FDFDFD]"
            }`}
            title={isFa ? "مدیریت و تغییر نسخه هسته زروان" : "Manage Zurvan Core versions"}
          >
            <Cpu
              className={`h-3.5 w-3.5 ${versionInfo?.update_available ? "text-[#F08700]" : "text-[#007BB5]"}`}
              strokeWidth={1.75}
            />
            <span>{shortCoreLabel}</span>
            {versionInfo?.update_available && (
              <span className="h-2 w-2 rounded-full bg-[#F08700]" />
            )}
          </button>
          <Button
            size="sm"
            variant="secondary"
            onClick={() => runAction("Zurvan Core restarted", api.zurvanRestart)}
          >
            <RefreshCw className="h-3.5 w-3.5" strokeWidth={1.75} /> {t("overview.restart")}
          </Button>
          {isCoreRunning ? (
            <Button
              size="sm"
              variant="danger"
              onClick={() => runAction("Zurvan Core stopped", api.zurvanStop)}
            >
              <Square className="h-3.5 w-3.5" strokeWidth={1.75} /> {t("overview.stop")}
            </Button>
          ) : (
            <Button
              size="sm"
              variant="primary"
              onClick={() => runAction("Zurvan Core started", api.zurvanStart)}
            >
              <Play className="h-3.5 w-3.5" strokeWidth={1.75} /> {t("overview.startCore")}
            </Button>
          )}
        </div>
      </motion.div>

      <InlineAlert
        message={coreErrorBanner}
        onDismiss={actionError ? () => setActionError(null) : undefined}
      />

      <motion.div variants={STAGGER_ITEM} className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Card className="lg:col-span-5 p-5 flex flex-col justify-between gap-4 hover-lift">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
              <Cpu className={`h-4 w-4 ${stateTone === "orange" ? "text-[#F08700]" : "text-[#007BB5]"}`} strokeWidth={1.75} />
              {t("overview.coreEngine")}
            </div>
            <Badge tone={stateTone}>{stateLabel}</Badge>
          </div>
          {(effectiveState === "crashed" || isDegraded) && status?.last_error && (
            <div className="rounded-lg border border-[#F08700]/40 bg-[#F08700]/10 px-3 py-2 text-xs font-mono text-[#F08700] break-words">
              {status.last_error}
            </div>
          )}

          <div className="grid grid-cols-2 sm:grid-cols-3 gap-4 py-2 border-y border-[#6E6E6E]/25">
            <div>
              <div className="text-xs text-[#6E6E6E]">{t("overview.activeSessions")}</div>
              <div className="text-2xl font-semibold font-mono tabular-nums text-[#FDFDFD] mt-1">
                <NumberFlow value={activeConns} />
              </div>
            </div>
            <div>
              <div className="text-xs text-[#6E6E6E]">{t("overview.onlineClients")}</div>
              <div className="text-2xl font-semibold font-mono tabular-nums text-emerald-400 mt-1">
                <NumberFlow value={trafficSummary?.online_users ?? 0} />
              </div>
            </div>
            <div>
              <div className="text-xs text-[#6E6E6E]">{t("overview.configGeneration")}</div>
              <div className="text-2xl font-semibold font-mono tabular-nums text-[#007BB5] mt-1">
                #<NumberFlow value={generation} />
              </div>
            </div>
          </div>
          {trafficSummary && (
            <div className="flex flex-wrap items-center justify-between gap-2 text-xs font-mono">
              <span className="text-[#FDFDFD]/90">
                {t("overview.totalTraffic")}: <strong>{formatBytes(trafficSummary.total_bytes)}</strong>
              </span>
              <span className="flex items-center gap-3">
                <span className="text-[#007BB5]">↓ {formatBytes(trafficSummary.total_down_bytes)}</span>
                <span className="text-[#F08700]">↑ {formatBytes(trafficSummary.total_up_bytes)}</span>
              </span>
            </div>
          )}

          <div className="flex items-center justify-between text-xs font-mono text-[#6E6E6E]">
            <span className="truncate">{status?.binary_path ?? "zurvan"}</span>
            <span>{status?.pid ? `PID ${status.pid}` : t("overview.standby")}</span>
          </div>
        </Card>

        <Card className="lg:col-span-7 p-5 space-y-4 hover-lift">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-medium">
              <ArrowDownUp className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
              {t("overview.networkThroughput")}
            </div>
            <Badge tone="blue" className="font-mono">
              <Network className="h-3 w-3" strokeWidth={1.75} />
              {latestHost ? formatRate(latestHost.net_rx_bytes_per_sec) : "0 B/s"} RX
            </Badge>
          </div>

          <Sparkline values={netSeries} stroke="#007BB5" height={88} />

          <div className="flex flex-wrap items-center justify-between gap-2 text-xs font-mono text-[#6E6E6E]">
            <span>TX {latestHost ? formatRate(latestHost.net_tx_bytes_per_sec) : "0 B/s"}</span>
            <span>{t("overview.openDescriptors")}: {latestHost?.open_fds ?? 0}</span>
            <span>{t("overview.hostUptime")}: {latestHost ? formatUptime(latestHost.uptime_secs) : "--"}</span>
            <span>{isFa ? "آپتایم پنل" : "Panel uptime"}: {versionInfo?.panel_uptime_secs != null ? formatUptime(versionInfo.panel_uptime_secs) : "--"}</span>
            <span>{isFa ? "آپتایم هسته" : "Core uptime"}: {status?.health?.uptime_secs != null ? formatUptime(status.health.uptime_secs) : "--"}</span>
          </div>
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM} className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Card className="lg:col-span-7 p-5 space-y-4 hover-lift">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-medium">
              <Activity className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
              {t("overview.cpuUtilization")}
              {latestHost && (
                <Badge tone="grey" className="font-mono text-[11px]">
                  {latestHost.cpu_physical_cores === latestHost.cpu_logical_cores
                    ? `${latestHost.cpu_logical_cores} ${t("overview.cores")}`
                    : `${latestHost.cpu_physical_cores} ${t("overview.cores")} · ${latestHost.cpu_logical_cores} ${t("overview.threads")}`}
                </Badge>
              )}
            </div>
            <div className="text-lg font-semibold font-mono tabular-nums text-[#FDFDFD]">
              <NumberFlow value={cpuPct} suffix="%" />
            </div>
          </div>
          <Sparkline values={cpuSeries} stroke={cpuPct > 85 ? "#F08700" : "#007BB5"} height={76} />
          <div className="space-y-2 border-t border-[#6E6E6E]/20 pt-3">
            <div className="text-xs font-medium text-[#FDFDFD] truncate">
              {latestHost?.cpu_brand || t("overview.detectingCpu")}
            </div>
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs font-mono">
              <div className="rounded-lg bg-[#161616] px-2.5 py-2">
                <div className="text-[10px] text-[#6E6E6E]">{t("overview.coresThreads")}</div>
                <div className="text-[#FDFDFD] mt-0.5">
                  {latestHost
                    ? `${latestHost.cpu_physical_cores} ${t("overview.cores")} / ${latestHost.cpu_logical_cores} ${t("overview.threads")}`
                    : "--"}
                </div>
              </div>
              <div className="rounded-lg bg-[#161616] px-2.5 py-2">
                <div className="text-[10px] text-[#6E6E6E]">{t("overview.clock")}</div>
                <div className="text-[#FDFDFD] mt-0.5">
                  {latestHost && latestHost.cpu_freq_mhz > 0
                    ? `${(latestHost.cpu_freq_mhz / 1000).toFixed(2)} GHz`
                    : "--"}
                </div>
              </div>
              <div className="rounded-lg bg-[#161616] px-2.5 py-2">
                <div className="text-[10px] text-[#6E6E6E]">{t("overview.arch")}</div>
                <div className="text-[#FDFDFD] mt-0.5">{latestHost?.cpu_arch ?? "--"}</div>
              </div>
              <div className="rounded-lg bg-[#161616] px-2.5 py-2">
                <div className="text-[10px] text-[#6E6E6E]">{t("overview.loadAvg")}</div>
                <div className="text-[#FDFDFD] mt-0.5">
                  {latestHost
                    ? `${latestHost.load_one.toFixed(2)} / ${latestHost.load_five.toFixed(2)}`
                    : "--"}
                </div>
              </div>
            </div>
          </div>
        </Card>

        <Card className="lg:col-span-5 p-5 flex flex-col justify-between gap-4 hover-lift">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-medium">
              <HardDrive className="h-4 w-4 text-[#6E6E6E]" strokeWidth={1.75} />{t("Memory Pressure")}</div>
            <Badge tone={memPct > 85 ? "orange" : "grey"} className="font-mono">
              <NumberFlow value={memPct} suffix="%" />
            </Badge>
          </div>

          <div className="space-y-2">
            <div className="h-2.5 w-full rounded-full bg-[#161616] overflow-hidden border border-[#6E6E6E]/25">
              <motion.div
                initial={false}
                animate={{ scaleX: Math.min(memPct / 100, 1) }}
                transition={{ duration: 0.3, ease: [0.23, 1, 0.32, 1] }}
                className="h-full w-full origin-left rounded-full"
                style={{ backgroundColor: memPct > 85 ? "#F08700" : "#007BB5" }}
              />
            </div>
            <div className="flex justify-between text-xs font-mono text-[#6E6E6E]">
              <span>{t("overview.ramUsed")}: {latestHost ? formatBytes(latestHost.memory_used_bytes) : "--"}</span>
              <span>{t("overview.total")}: {latestHost ? formatBytes(latestHost.memory_total_bytes) : "--"}</span>
            </div>
          </div>

          <div className="text-xs font-mono text-[#6E6E6E] border-t border-[#6E6E6E]/20 pt-3">
            Swap:{" "}
            {latestHost
              ? `${formatBytes(latestHost.swap_used_bytes)} / ${formatBytes(latestHost.swap_total_bytes)}`
              : "--"}
          </div>
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM}>
        <Card className="p-5 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2 text-sm font-medium">
              <ArrowDownUp className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
              {t("overview.traffic24h")}
            </div>
            <div className="flex flex-wrap items-center gap-3">
              <div className="flex items-center gap-3 text-xs font-mono text-[#6E6E6E]">
                <span className="inline-flex items-center gap-1.5">
                  <span className="h-2 w-2 rounded-xs bg-[#007BB5]" />
                  {t("overview.download")} {formatBytes(rollupDownTotal)}
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <span className="h-2 w-2 rounded-xs bg-[#6E6E6E]" />
                  {t("overview.upload")} {formatBytes(rollupUpTotal)}
                </span>
              </div>
              <Badge tone="blue" className="font-mono">
                {formatBytes(rollupTotal)}
              </Badge>
            </div>
          </div>
          {rollupPoints.length === 0 ? (
            <div className="flex h-36 items-center justify-center rounded-lg bg-[#161616] border border-[#6E6E6E]/20 text-xs text-[#6E6E6E]">{t("Hourly traffic buckets will appear here as users transfer data through Zurvan Core.")}</div>
          ) : (
            <TrafficRollupChart points={rollupPoints} height={184} />
          )}
        </Card>
      </motion.div>

      {coreModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4"
          onClick={() => {
            if (!switchingTag) setCoreModalOpen(false);
          }}
        >
          <div
            className="w-full max-w-lg rounded-xl border border-[#6E6E6E]/35 bg-[#1D1D1D] p-5 space-y-4 shadow-2xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start justify-between gap-3">
              <div className="space-y-1">
                <div className="flex items-center gap-2">
                  <Cpu className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
                  <h3 className="text-sm font-semibold text-[#FDFDFD]">
                    {isFa ? "نسخه‌های هسته زروان" : "Zurvan Core Versions"}
                  </h3>
                  {versionInfo?.update_available && versionInfo.latest_tag && (
                    <Badge tone="orange" className="font-mono">
                      {isFa ? `جدید: ${versionInfo.latest_tag}` : `New: ${versionInfo.latest_tag}`}
                    </Badge>
                  )}
                </div>
                <p className="text-xs font-mono text-[#6E6E6E]">
                  {isFa ? "نسخه فعلی:" : "Installed:"} {versionInfo?.core_version ?? "..."}
                </p>
              </div>
              <button
                type="button"
                disabled={Boolean(switchingTag)}
                onClick={() => setCoreModalOpen(false)}
                className="rounded-lg p-1 text-[#6E6E6E] hover:text-[#FDFDFD] cursor-pointer disabled:opacity-40"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 pb-3 border-b border-[#6E6E6E]/20">
              <a
                href={versionInfo?.repo_url ?? "https://github.com/Zurvan-Core/Zurvan"}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1.5 text-xs font-mono text-[#007BB5] hover:underline"
              >
                <ExternalLink className="h-3.5 w-3.5" strokeWidth={1.75} />
                Zurvan-Core/Zurvan
              </a>
              <Button
                size="sm"
                variant="secondary"
                disabled={refreshingReleases || checkingReleases || Boolean(switchingTag)}
                onClick={() => void handleRefreshReleases()}
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${refreshingReleases || checkingReleases ? "animate-spin" : ""}`}
                  strokeWidth={1.75}
                />
                {isFa ? "بررسی آپدیت" : "Check Updates"}
              </Button>
            </div>

            <div className="space-y-2 max-h-72 overflow-y-auto pr-1">
              {(versionInfo?.releases ?? []).length === 0 ? (
                <div className="rounded-lg bg-[#161616] border border-[#6E6E6E]/20 px-4 py-6 text-center text-xs text-[#6E6E6E]">
                  {checkingReleases || refreshingReleases
                    ? (isFa ? "در حال دریافت لیست نسخه‌ها از گیت‌هاب..." : "Loading releases from GitHub...")
                    : (isFa ? "نسخه‌ای دریافت نشد. دکمه بررسی آپدیت را بزنید." : "No releases loaded. Click Check Updates.")}
                </div>
              ) : (
                (versionInfo?.releases ?? []).map((r) => {
                  const isCurrent = Boolean(installedCoreTag) && r.tag.toLowerCase() === installedCoreTag.toLowerCase();
                  const isLatest = Boolean(versionInfo?.latest_tag) && r.tag === versionInfo?.latest_tag;
                  const isBusy = switchingTag === r.tag;
                  const canClick = Boolean(r.download_url) && !isCurrent && !switchingTag;

                  return (
                    <button
                      key={r.tag}
                      type="button"
                      disabled={!canClick}
                      onClick={() => void handleSwitchCore(r.tag)}
                      className={`w-full flex items-center justify-between gap-3 rounded-lg border px-3.5 py-2.5 text-left transition-colors ${
                        isCurrent
                          ? "border-[#007BB5]/60 bg-[#007BB5]/10 cursor-default"
                          : canClick
                            ? "border-[#6E6E6E]/25 bg-[#161616] hover:border-[#007BB5]/60 hover:bg-[#161616]/80 cursor-pointer"
                            : "border-[#6E6E6E]/15 bg-[#161616]/50 opacity-55 cursor-not-allowed"
                      }`}
                    >
                      <div className="flex flex-col gap-0.5 min-w-0">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-xs font-semibold font-mono text-[#FDFDFD]">{r.tag}</span>
                          {isLatest && (
                            <Badge tone={versionInfo?.update_available ? "orange" : "blue"}>
                              {isFa ? "آخرین نسخه" : "Latest"}
                            </Badge>
                          )}
                          {isCurrent && (
                            <Badge tone="blue">
                              <Check className="h-3 w-3" />
                              {isFa ? "نصب‌شده" : "Installed"}
                            </Badge>
                          )}
                          {r.prerelease && (
                            <Badge tone="grey">{isFa ? "پیش‌نسخه" : "Pre-release"}</Badge>
                          )}
                        </div>
                        <span className="text-[11px] font-mono text-[#6E6E6E]">
                          {r.published_at ? r.published_at.slice(0, 10) : ""}
                          {!r.download_url ? (isFa ? " · ناموجود برای این معماری" : " · No asset for arch") : ""}
                        </span>
                      </div>

                      <span className="shrink-0 text-[11px] font-medium text-[#007BB5]">
                        {isBusy ? (
                          <RefreshCw className="h-3.5 w-3.5 animate-spin" />
                        ) : isCurrent ? (
                          ""
                        ) : r.download_url ? (
                          isFa ? "نصب" : "Switch"
                        ) : (
                          ""
                        )}
                      </span>
                    </button>
                  );
                })
              )}

              {versionInfo?.has_local_backup && (
                <button
                  type="button"
                  disabled={Boolean(switchingTag)}
                  onClick={() => void handleSwitchCore("local-backup")}
                  className="w-full flex items-center justify-between gap-3 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3.5 py-2.5 text-left hover:border-[#F08700]/60 transition-colors cursor-pointer disabled:opacity-50"
                >
                  <div className="flex items-center gap-2 text-xs text-[#FDFDFD]/85">
                    <RotateCcw className="h-3.5 w-3.5 text-[#F08700]" />
                    <span>{isFa ? "بازگشت به نسخه قبلی ذخیره‌شده" : "Restore Previous Local Backup"}</span>
                  </div>
                  <span className="text-[11px] font-medium text-[#F08700]">
                    {switchingTag === "local-backup" ? (
                      <RefreshCw className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      isFa ? "بازگشت" : "Rollback"
                    )}
                  </span>
                </button>
              )}
            </div>
          </div>
        </div>
      )}

    </motion.div>
  );
}
