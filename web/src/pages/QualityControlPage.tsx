import { useQuery } from "@tanstack/react-query";
import {
  Activity,
  ArrowDownRight,
  ArrowUpRight,
  BarChart3,
  Clock,
  Globe,
  Layers,
  Network,
  RefreshCw,
  Search,
  Server,
  Users,
} from "lucide-react";
import { useMemo, useState } from "react";
import { Badge, Button, Card, Input } from "@/components/ui/primitives";
import { opsApi, type QualityControlWindow } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { cn, formatBytes } from "@/lib/utils";

const WINDOWS: { id: QualityControlWindow; en: string; fa: string }[] = [
  { id: "24h", en: "24H", fa: "24 ساعت" },
  { id: "7d", en: "7D", fa: "7 روز" },
  { id: "30d", en: "30D", fa: "30 روز" },
  { id: "all", en: "ALL", fa: "کل دوره" },
];

type InboundFilter = "all" | "tunnel" | "direct" | "unused";

export function QualityControlPage() {
  const { locale } = useI18n();
  const isFa = locale === "fa";

  const [windowKey, setWindowKey] = useState<QualityControlWindow>("7d");
  const [inboundFilter, setInboundFilter] = useState<InboundFilter>("all");
  const [inboundSearch, setInboundSearch] = useState("");
  const [userSearch, setUserSearch] = useState("");

  const { data, isLoading, isFetching, refetch, error } = useQuery({
    queryKey: ["quality-control", windowKey],
    queryFn: () => opsApi.qualityControlReport(windowKey),
    refetchInterval: 30_000,
  });

  const filteredInbounds = useMemo(() => {
    if (!data) return [];
    const q = inboundSearch.trim().toLowerCase();
    return data.inbounds.filter((ib) => {
      if (inboundFilter === "tunnel" && ib.path_type !== "tunnel") return false;
      if (inboundFilter === "direct" && ib.path_type !== "direct") return false;
      if (inboundFilter === "unused" && !(ib.is_enabled && ib.period_bytes === 0)) return false;
      if (!q) return true;
      return (
        ib.tag.toLowerCase().includes(q) ||
        ib.remark.toLowerCase().includes(q) ||
        ib.node_name.toLowerCase().includes(q) ||
        ib.protocol.toLowerCase().includes(q) ||
        ib.location.toLowerCase().includes(q)
      );
    });
  }, [data, inboundFilter, inboundSearch]);

  const filteredUsers = useMemo(() => {
    if (!data) return [];
    const q = userSearch.trim().toLowerCase();
    if (!q) return data.top_users;
    return data.top_users.filter((u) => u.username.toLowerCase().includes(q));
  }, [data, userSearch]);

  const maxTrendBytes = useMemo(() => {
    if (!data || data.path_trend.length === 0) return 1;
    return Math.max(1, ...data.path_trend.map((p) => p.total_bytes));
  }, [data]);

  const maxHourBytes = useMemo(() => {
    if (!data || data.peak_hours.length === 0) return 1;
    return Math.max(1, ...data.peak_hours.map((p) => p.bytes));
  }, [data]);

  const peakHour = useMemo(() => {
    if (!data || data.peak_hours.length === 0) return null;
    return data.peak_hours.reduce((best, cur) => (cur.bytes > best.bytes ? cur : best), data.peak_hours[0]);
  }, [data]);

  return (
    <div className="space-y-5">
      {/* Header */}
      <div className="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3">
        <div>
          <div className="flex items-center gap-2">
            <BarChart3 className="h-5 w-5 text-[#007BB5]" />
            <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
              {isFa ? "کنترل کیفی و تحلیل مصرف" : "Quality Control & Usage Intelligence"}
            </h1>
          </div>
          <p className="text-xs text-[#FDFDFD]/60 mt-1">
            {isFa
              ? "تحلیل دقیق سهم تانل در برابر مستقیم، پرمصرف‌ترین سرورها، اینباندها، ساعات اوج و رفتار کاربران"
              : "Deep visibility into Tunnel vs Direct traffic, node & inbound utilization, peak hours, and client behavior"}
          </p>
        </div>

        <div className="flex items-center gap-2 flex-wrap">
          <div className="inline-flex rounded-lg bg-[#242424] p-1 gap-1">
            {WINDOWS.map((w) => (
              <button
                key={w.id}
                type="button"
                onClick={() => setWindowKey(w.id)}
                className={cn(
                  "px-2.5 py-1 rounded-md text-xs font-mono transition-colors cursor-pointer",
                  windowKey === w.id
                    ? "bg-[#007BB5] text-[#FDFDFD] font-semibold"
                    : "text-[#FDFDFD]/65 hover:text-[#FDFDFD]",
                )}
              >
                {isFa ? w.fa : w.en}
              </button>
            ))}
          </div>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => void refetch()}
            disabled={isFetching}
          >
            <RefreshCw className={cn("h-3.5 w-3.5", isFetching && "animate-spin")} />
            <span>{isFa ? "بروزرسانی" : "Refresh"}</span>
          </Button>
        </div>
      </div>

      {error && (
        <Card className="p-4 border border-[#F08700]/40 bg-[#F08700]/10 text-xs text-[#F08700]">
          {error instanceof Error ? error.message : "Failed to load quality control report"}
        </Card>
      )}

      {isLoading || !data ? (
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3.5">
          {[0, 1, 2, 3].map((i) => (
            <div key={i} className="h-28 rounded-xl bg-[#242424] animate-pulse" />
          ))}
        </div>
      ) : (
        <>
          {/* KPI Row */}
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3.5">
            {/* Total Traffic */}
            <Card className="p-4 space-y-2">
              <div className="flex items-center justify-between text-xs text-[#FDFDFD]/60">
                <span>{isFa ? "حجم مصرفی بازه" : "Period Traffic"}</span>
                <Activity className="h-4 w-4 text-[#007BB5]" />
              </div>
              <div className="text-2xl font-mono font-semibold text-[#FDFDFD]">
                {formatBytes(data.summary.total_bytes)}
              </div>
              <div className="flex items-center gap-3 text-[11px] font-mono text-[#FDFDFD]/60">
                <span className="inline-flex items-center gap-0.5 text-[#007BB5]">
                  <ArrowDownRight className="h-3 w-3" />
                  {formatBytes(data.summary.total_down_bytes)}
                </span>
                <span className="inline-flex items-center gap-0.5 text-[#F08700]">
                  <ArrowUpRight className="h-3 w-3" />
                  {formatBytes(data.summary.total_up_bytes)}
                </span>
              </div>
            </Card>

            {/* Tunnel vs Direct Ratio */}
            <Card className="p-4 space-y-2">
              <div className="flex items-center justify-between text-xs text-[#FDFDFD]/60">
                <span>{isFa ? "سهم تانل در برابر مستقیم" : "Tunnel vs Direct Share"}</span>
                <Layers className="h-4 w-4 text-[#F08700]" />
              </div>
              <div className="flex items-baseline justify-between font-mono">
                <div>
                  <span className="text-lg font-semibold text-[#F08700]">
                    {data.summary.tunnel_share_pct.toFixed(1)}%
                  </span>
                  <span className="text-[11px] text-[#FDFDFD]/60 mx-1">
                    {isFa ? "تانل" : "Tunnel"}
                  </span>
                </div>
                <div>
                  <span className="text-lg font-semibold text-[#007BB5]">
                    {data.summary.direct_share_pct.toFixed(1)}%
                  </span>
                  <span className="text-[11px] text-[#FDFDFD]/60 mx-1">
                    {isFa ? "مستقیم" : "Direct"}
                  </span>
                </div>
              </div>
              <div className="h-2 w-full rounded-full bg-[#1D1D1D] overflow-hidden flex">
                <div
                  className="bg-[#F08700] h-full transition-all"
                  style={{ width: `${Math.min(100, data.summary.tunnel_share_pct)}%` }}
                />
                <div
                  className="bg-[#007BB5] h-full transition-all"
                  style={{ width: `${Math.min(100, data.summary.direct_share_pct)}%` }}
                />
              </div>
              <div className="flex items-center justify-between text-[11px] font-mono text-[#FDFDFD]/55">
                <span>{formatBytes(data.summary.tunnel_bytes)}</span>
                <span>{formatBytes(data.summary.direct_bytes)}</span>
              </div>
            </Card>

            {/* Active Users */}
            <Card className="p-4 space-y-2">
              <div className="flex items-center justify-between text-xs text-[#FDFDFD]/60">
                <span>{isFa ? "کاربران مصرف‌کننده" : "Active Consumers"}</span>
                <Users className="h-4 w-4 text-[#007BB5]" />
              </div>
              <div className="flex items-baseline gap-2 font-mono">
                <span className="text-2xl font-semibold text-[#FDFDFD]">
                  {data.summary.active_users_in_window}
                </span>
                <span className="text-xs text-[#FDFDFD]/50">
                  / {data.summary.total_users}
                </span>
              </div>
              <div className="flex items-center justify-between text-[11px] text-[#FDFDFD]/60 font-mono">
                <span>
                  {isFa ? "آنلاین:" : "Online:"}{" "}
                  <strong className="text-[#007BB5]">{data.summary.online_users_now}</strong>{" "}
                  ({data.summary.active_connections_now} conn)
                </span>
                <span>
                  {isFa ? "میانگین:" : "Avg:"} {formatBytes(data.summary.avg_bytes_per_active_user)}
                </span>
              </div>
            </Card>

            {/* Inbound Utilization */}
            <Card className="p-4 space-y-2">
              <div className="flex items-center justify-between text-xs text-[#FDFDFD]/60">
                <span>{isFa ? "بهره‌وری اینباندها" : "Inbound Utilization"}</span>
                <Network className="h-4 w-4 text-[#007BB5]" />
              </div>
              <div className="flex items-baseline gap-2 font-mono">
                <span className="text-2xl font-semibold text-[#FDFDFD]">
                  {Math.max(0, data.summary.enabled_inbounds_count - data.summary.unused_enabled_inbounds_count)}
                </span>
                <span className="text-xs text-[#FDFDFD]/50">
                  / {data.summary.enabled_inbounds_count} {isFa ? "فعال" : "enabled"}
                </span>
              </div>
              <div className="flex items-center justify-between text-[11px] text-[#FDFDFD]/60 font-mono">
                <span>
                  {isFa ? "بدون مصرف:" : "Idle:"}{" "}
                  <strong className="text-[#F08700]">{data.summary.unused_enabled_inbounds_count}</strong>
                </span>
                <span>
                  T:{data.summary.tunnel_inbounds_count} / D:{data.summary.direct_inbounds_count}
                </span>
              </div>
            </Card>
          </div>

          {/* Trend + Peak Hours */}
          <div className="grid grid-cols-1 lg:grid-cols-3 gap-4">
            {/* Tunnel vs Direct Trend */}
            <Card className="p-4 lg:col-span-2 space-y-3">
              <div className="flex items-center justify-between flex-wrap gap-2">
                <div>
                  <h2 className="text-sm font-semibold text-[#FDFDFD]">
                    {isFa ? "روند مصرف تانل در برابر مستقیم" : "Tunnel vs Direct Traffic Trend"}
                  </h2>
                  <p className="text-[11px] text-[#FDFDFD]/55">
                    {isFa
                      ? "تفکیک حجم مصرفی در بازه‌های زمانی"
                      : "Stacked traffic distribution across time buckets"}
                  </p>
                </div>
                <div className="flex items-center gap-3 text-[11px] font-mono">
                  <span className="inline-flex items-center gap-1.5 text-[#FDFDFD]/75">
                    <span className="h-2.5 w-2.5 rounded-sm bg-[#F08700]" />
                    {isFa ? "تانل" : "Tunnel"}
                  </span>
                  <span className="inline-flex items-center gap-1.5 text-[#FDFDFD]/75">
                    <span className="h-2.5 w-2.5 rounded-sm bg-[#007BB5]" />
                    {isFa ? "مستقیم" : "Direct"}
                  </span>
                </div>
              </div>

              {data.path_trend.length === 0 ? (
                <div className="h-44 flex items-center justify-center text-xs text-[#FDFDFD]/45">
                  {isFa ? "داده‌ای در این بازه ثبت نشده است" : "No rollup data recorded in this window"}
                </div>
              ) : (
                <div className="h-44 flex items-end gap-1.5 pt-4 overflow-x-auto">
                  {data.path_trend.map((pt) => {
                    const totalPct = Math.max(3, (pt.total_bytes / maxTrendBytes) * 100);
                    const tunPct = pt.total_bytes > 0 ? (pt.tunnel_bytes / pt.total_bytes) * 100 : 0;
                    const dirPct = 100 - tunPct;
                    const shortLabel =
                      windowKey === "24h"
                        ? pt.bucket_ts.slice(11, 16)
                        : pt.bucket_ts.slice(5, 10);
                    return (
                      <div
                        key={pt.bucket_ts}
                        className="flex-1 min-w-[20px] flex flex-col items-center gap-1 group"
                        title={`${pt.bucket_ts}\nTunnel: ${formatBytes(pt.tunnel_bytes)}\nDirect: ${formatBytes(pt.direct_bytes)}`}
                      >
                        <div className="w-full h-36 flex items-end justify-center">
                          <div
                            className="w-full max-w-[28px] rounded-t-md overflow-hidden flex flex-col justify-end bg-[#1D1D1D]"
                            style={{ height: `${totalPct}%` }}
                          >
                            <div
                              className="w-full bg-[#F08700] opacity-90 group-hover:opacity-100"
                              style={{ height: `${tunPct}%` }}
                            />
                            <div
                              className="w-full bg-[#007BB5] opacity-90 group-hover:opacity-100"
                              style={{ height: `${dirPct}%` }}
                            />
                          </div>
                        </div>
                        <span className="text-[10px] font-mono text-[#FDFDFD]/45 truncate max-w-full">
                          {shortLabel}
                        </span>
                      </div>
                    );
                  })}
                </div>
              )}
            </Card>

            {/* Peak Hours + User Tiers */}
            <Card className="p-4 space-y-4">
              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-1.5">
                    <Clock className="h-4 w-4 text-[#F08700]" />
                    <h2 className="text-sm font-semibold text-[#FDFDFD]">
                      {isFa ? "ساعات اوج مصرف (UTC)" : "Peak Usage Hours (UTC)"}
                    </h2>
                  </div>
                  {peakHour && peakHour.bytes > 0 && (
                    <Badge tone="orange">
                      {String(peakHour.hour).padStart(2, "0")}:00
                    </Badge>
                  )}
                </div>
                <div className="h-24 flex items-end gap-[3px] pt-2">
                  {data.peak_hours.map((h) => {
                    const heightPct = h.bytes > 0 ? Math.max(8, (h.bytes / maxHourBytes) * 100) : 3;
                    const isPeak = peakHour && h.hour === peakHour.hour && h.bytes > 0;
                    return (
                      <div
                        key={h.hour}
                        className="flex-1 h-full flex items-end"
                        title={`${String(h.hour).padStart(2, "0")}:00 UTC — ${formatBytes(h.bytes)}`}
                      >
                        <div
                          className={cn(
                            "w-full rounded-t-sm transition-all",
                            isPeak ? "bg-[#F08700]" : h.bytes > 0 ? "bg-[#007BB5]/80" : "bg-[#1D1D1D]",
                          )}
                          style={{ height: `${heightPct}%` }}
                        />
                      </div>
                    );
                  })}
                </div>
                <div className="flex justify-between text-[10px] font-mono text-[#FDFDFD]/45">
                  <span>00:00</span>
                  <span>06:00</span>
                  <span>12:00</span>
                  <span>18:00</span>
                  <span>23:00</span>
                </div>
              </div>

              <div className="border-t border-[#FDFDFD]/10 pt-3 space-y-2">
                <div className="text-xs font-medium text-[#FDFDFD]/80">
                  {isFa ? "دسته‌بندی مصرف کاربران در این بازه" : "User Consumption Tiers"}
                </div>
                <div className="grid grid-cols-2 gap-2 text-xs font-mono">
                  <div className="rounded-lg bg-[#1D1D1D] p-2 flex items-center justify-between">
                    <span className="text-[#F08700]">{isFa ? "پرمصرف (>10G)" : "Heavy >10G"}</span>
                    <span className="font-semibold text-[#FDFDFD]">{data.user_tiers.heavy_count}</span>
                  </div>
                  <div className="rounded-lg bg-[#1D1D1D] p-2 flex items-center justify-between">
                    <span className="text-[#007BB5]">{isFa ? "متوسط (1-10G)" : "Mid 1-10G"}</span>
                    <span className="font-semibold text-[#FDFDFD]">{data.user_tiers.medium_count}</span>
                  </div>
                  <div className="rounded-lg bg-[#1D1D1D] p-2 flex items-center justify-between">
                    <span className="text-[#FDFDFD]/70">{isFa ? "سبک (<1G)" : "Light <1G"}</span>
                    <span className="font-semibold text-[#FDFDFD]">{data.user_tiers.light_count}</span>
                  </div>
                  <div className="rounded-lg bg-[#1D1D1D] p-2 flex items-center justify-between">
                    <span className="text-[#FDFDFD]/45">{isFa ? "بدون مصرف" : "Zero"}</span>
                    <span className="font-semibold text-[#FDFDFD]/70">{data.user_tiers.zero_count}</span>
                  </div>
                </div>
              </div>
            </Card>
          </div>

          {/* Nodes + Locations + Protocols */}
          <div className="grid grid-cols-1 lg:grid-cols-3 gap-4">
            {/* Nodes */}
            <Card className="p-4 space-y-3">
              <div className="flex items-center gap-2">
                <Server className="h-4 w-4 text-[#007BB5]" />
                <h2 className="text-sm font-semibold text-[#FDFDFD]">
                  {isFa ? "مصرف به تفکیک سرور (Node)" : "Usage by Server (Node)"}
                </h2>
              </div>
              <div className="space-y-3">
                {data.nodes.map((n) => (
                  <div key={n.node_id} className="rounded-lg bg-[#1D1D1D] p-3 space-y-2">
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-2 min-w-0">
                        <span
                          className={cn(
                            "h-2 w-2 rounded-full shrink-0",
                            n.status === "online" ? "bg-[#007BB5]" : "bg-[#F08700]",
                          )}
                        />
                        <span className="text-xs font-mono font-semibold text-[#FDFDFD] truncate">
                          {n.name}
                        </span>
                      </div>
                      <span className="text-xs font-mono text-[#007BB5]">
                        {n.share_pct.toFixed(1)}%
                      </span>
                    </div>
                    <div className="h-1.5 w-full rounded-full bg-[#242424] overflow-hidden flex">
                      <div
                        className="bg-[#F08700] h-full"
                        style={{
                          width: `${n.period_bytes > 0 ? (n.tunnel_bytes / n.period_bytes) * 100 : 0}%`,
                        }}
                      />
                      <div
                        className="bg-[#007BB5] h-full"
                        style={{
                          width: `${n.period_bytes > 0 ? (n.direct_bytes / n.period_bytes) * 100 : 0}%`,
                        }}
                      />
                    </div>
                    <div className="flex items-center justify-between text-[11px] font-mono text-[#FDFDFD]/60">
                      <span>{formatBytes(n.period_bytes)}</span>
                      <span>
                        {n.active_connections} conn · {n.enabled_inbound_count}/{n.inbound_count} ib
                      </span>
                    </div>
                  </div>
                ))}
              </div>
            </Card>

            {/* Locations */}
            <Card className="p-4 space-y-3">
              <div className="flex items-center gap-2">
                <Globe className="h-4 w-4 text-[#007BB5]" />
                <h2 className="text-sm font-semibold text-[#FDFDFD]">
                  {isFa ? "محبوبیت لوکیشن‌ها" : "Location Popularity"}
                </h2>
              </div>
              <div className="space-y-2.5">
                {data.locations.map((loc) => (
                  <div key={loc.code} className="space-y-1">
                    <div className="flex items-center justify-between text-xs font-mono">
                      <span className="text-[#FDFDFD]">
                        {loc.code}{" "}
                        <span className="text-[#FDFDFD]/50 text-[11px]">({loc.inbound_count})</span>
                      </span>
                      <span className="text-[#FDFDFD]/80">
                        {formatBytes(loc.period_bytes)}{" "}
                        <span className="text-[#007BB5]">({loc.share_pct.toFixed(1)}%)</span>
                      </span>
                    </div>
                    <div className="h-1.5 w-full rounded-full bg-[#1D1D1D] overflow-hidden flex">
                      <div
                        className="bg-[#F08700] h-full"
                        style={{
                          width: `${loc.period_bytes > 0 ? (loc.tunnel_bytes / loc.period_bytes) * loc.share_pct : 0}%`,
                        }}
                      />
                      <div
                        className="bg-[#007BB5] h-full"
                        style={{
                          width: `${loc.period_bytes > 0 ? (loc.direct_bytes / loc.period_bytes) * loc.share_pct : 0}%`,
                        }}
                      />
                    </div>
                  </div>
                ))}
              </div>
            </Card>

            {/* Protocols & Transports */}
            <Card className="p-4 space-y-3">
              <div className="flex items-center gap-2">
                <Layers className="h-4 w-4 text-[#F08700]" />
                <h2 className="text-sm font-semibold text-[#FDFDFD]">
                  {isFa ? "پروتکل‌ها و ترنسپورت‌های پرمصرف" : "Top Protocols & Transports"}
                </h2>
              </div>
              <div className="space-y-2.5 max-h-72 overflow-y-auto pr-1">
                {data.protocols.map((pr) => (
                  <div key={pr.label} className="space-y-1">
                    <div className="flex items-center justify-between text-xs font-mono">
                      <span className="text-[#FDFDFD] truncate">{pr.label}</span>
                      <span className="text-[#FDFDFD]/75 shrink-0">
                        {formatBytes(pr.period_bytes)} ({pr.share_pct.toFixed(1)}%)
                      </span>
                    </div>
                    <div className="h-1.5 w-full rounded-full bg-[#1D1D1D] overflow-hidden">
                      <div
                        className="bg-[#007BB5] h-full rounded-full"
                        style={{ width: `${Math.min(100, pr.share_pct)}%` }}
                      />
                    </div>
                  </div>
                ))}
              </div>
            </Card>
          </div>

          {/* Inbounds Ranking Table */}
          <Card className="p-4 space-y-3">
            <div className="flex flex-col md:flex-row md:items-center md:justify-between gap-3">
              <div>
                <h2 className="text-sm font-semibold text-[#FDFDFD]">
                  {isFa ? "رتبه‌بندی اینباندها (پرمصرف‌ترین تا بدون مصرف)" : "Inbound Usage Ranking"}
                </h2>
                <p className="text-[11px] text-[#FDFDFD]/55">
                  {isFa
                    ? "بررسی دقیق اینکه کاربران بیشتر روی کدام اینباند و مسیر (تانل یا مستقیم) وصل می‌شوند"
                    : "See exactly which inbounds and paths clients rely on most — and which ones are idle"}
                </p>
              </div>
              <div className="flex items-center gap-2 flex-wrap">
                <div className="inline-flex rounded-lg bg-[#1D1D1D] p-1 gap-1 text-[11px]">
                  {(
                    [
                      ["all", isFa ? "همه" : "All"],
                      ["tunnel", isFa ? "تانل" : "Tunnel"],
                      ["direct", isFa ? "مستقیم" : "Direct"],
                      ["unused", isFa ? "بدون مصرف" : "Idle"],
                    ] as [InboundFilter, string][]
                  ).map(([id, label]) => (
                    <button
                      key={id}
                      type="button"
                      onClick={() => setInboundFilter(id)}
                      className={cn(
                        "px-2.5 py-1 rounded-md cursor-pointer transition-colors",
                        inboundFilter === id
                          ? "bg-[#007BB5] text-[#FDFDFD] font-medium"
                          : "text-[#FDFDFD]/60 hover:text-[#FDFDFD]",
                      )}
                    >
                      {label}
                    </button>
                  ))}
                </div>
                <div className="relative w-48">
                  <Search className="h-3.5 w-3.5 text-[#6E6E6E] absolute top-1/2 -translate-y-1/2 left-2.5" />
                  <Input
                    value={inboundSearch}
                    onChange={(e) => setInboundSearch(e.target.value)}
                    placeholder={isFa ? "جستجوی اینباند..." : "Filter inbound..."}
                    className="pl-8 h-8 text-xs"
                  />
                </div>
              </div>
            </div>

            <div className="overflow-x-auto">
              <table className="w-full text-xs">
                <thead>
                  <tr className="border-b border-[#FDFDFD]/10 text-[#FDFDFD]/55 text-left">
                    <th className="py-2 px-2">#</th>
                    <th className="py-2 px-2">{isFa ? "اینباند" : "Inbound"}</th>
                    <th className="py-2 px-2">{isFa ? "سرور" : "Node"}</th>
                    <th className="py-2 px-2">{isFa ? "مسیر" : "Path"}</th>
                    <th className="py-2 px-2">{isFa ? "پروتکل" : "Protocol"}</th>
                    <th className="py-2 px-2">{isFa ? "مصرف بازه" : "Period Traffic"}</th>
                    <th className="py-2 px-2">{isFa ? "سهم" : "Share"}</th>
                    <th className="py-2 px-2">{isFa ? "مصرف کل" : "All-Time"}</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-[#FDFDFD]/5 font-mono">
                  {filteredInbounds.slice(0, 40).map((ib, idx) => (
                    <tr key={ib.id} className="hover:bg-[#1D1D1D]/70">
                      <td className="py-2 px-2 text-[#FDFDFD]/45">{idx + 1}</td>
                      <td className="py-2 px-2">
                        <div className="text-[#FDFDFD] font-medium">{ib.tag}</div>
                        {ib.remark && (
                          <div className="text-[11px] text-[#FDFDFD]/50 font-sans">{ib.remark}</div>
                        )}
                      </td>
                      <td className="py-2 px-2 text-[#FDFDFD]/75">{ib.node_name}</td>
                      <td className="py-2 px-2">
                        <Badge tone={ib.path_type === "tunnel" ? "orange" : "blue"}>
                          {ib.path_type === "tunnel"
                            ? isFa
                              ? "تانل"
                              : "Tunnel"
                            : isFa
                              ? "مستقیم"
                              : "Direct"}
                        </Badge>
                      </td>
                      <td className="py-2 px-2 text-[#FDFDFD]/75">
                        {ib.protocol.toUpperCase()} · {ib.transport}
                      </td>
                      <td className="py-2 px-2 text-[#FDFDFD] font-semibold">
                        {formatBytes(ib.period_bytes)}
                      </td>
                      <td className="py-2 px-2">
                        <div className="flex items-center gap-2">
                          <div className="w-16 h-1.5 rounded-full bg-[#1D1D1D] overflow-hidden">
                            <div
                              className={ib.path_type === "tunnel" ? "bg-[#F08700] h-full" : "bg-[#007BB5] h-full"}
                              style={{ width: `${Math.min(100, ib.share_pct)}%` }}
                            />
                          </div>
                          <span className="text-[#FDFDFD]/70">{ib.share_pct.toFixed(1)}%</span>
                        </div>
                      </td>
                      <td className="py-2 px-2 text-[#FDFDFD]/60">{formatBytes(ib.total_bytes)}</td>
                    </tr>
                  ))}
                  {filteredInbounds.length === 0 && (
                    <tr>
                      <td colSpan={8} className="py-6 text-center text-[#FDFDFD]/45 font-sans">
                        {isFa ? "موردی یافت نشد" : "No matching inbounds"}
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>
          </Card>

          {/* Top Consumers Table */}
          <Card className="p-4 space-y-3">
            <div className="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-2">
              <div>
                <h2 className="text-sm font-semibold text-[#FDFDFD]">
                  {isFa ? "پرمصرف‌ترین کاربران (Top 25)" : "Top Consuming Clients (Top 25)"}
                </h2>
                <p className="text-[11px] text-[#FDFDFD]/55">
                  {isFa
                    ? "شناخت کاربران پرمصرف، وضعیت آنلاین و میزان استفاده از سهمیه"
                    : "Identify heavy users, live online connections, and quota utilization"}
                </p>
              </div>
              <div className="relative w-48">
                <Search className="h-3.5 w-3.5 text-[#6E6E6E] absolute top-1/2 -translate-y-1/2 left-2.5" />
                <Input
                  value={userSearch}
                  onChange={(e) => setUserSearch(e.target.value)}
                  placeholder={isFa ? "جستجوی کاربر..." : "Filter user..."}
                  className="pl-8 h-8 text-xs"
                />
              </div>
            </div>

            <div className="overflow-x-auto">
              <table className="w-full text-xs">
                <thead>
                  <tr className="border-b border-[#FDFDFD]/10 text-[#FDFDFD]/55 text-left">
                    <th className="py-2 px-2">#</th>
                    <th className="py-2 px-2">{isFa ? "نام کاربری" : "Username"}</th>
                    <th className="py-2 px-2">{isFa ? "وضعیت" : "Status"}</th>
                    <th className="py-2 px-2">{isFa ? "مصرف بازه" : "Period Traffic"}</th>
                    <th className="py-2 px-2">{isFa ? "مصرف کل / سقف" : "Total / Limit"}</th>
                    <th className="py-2 px-2">{isFa ? "لیمیت IP" : "IP Limit"}</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-[#FDFDFD]/5 font-mono">
                  {filteredUsers.map((u, idx) => (
                    <tr key={u.username} className="hover:bg-[#1D1D1D]/70">
                      <td className="py-2 px-2 text-[#FDFDFD]/45">{idx + 1}</td>
                      <td className="py-2 px-2">
                        <div className="flex items-center gap-2">
                          <span
                            className={cn(
                              "h-2 w-2 rounded-full",
                              u.online ? "bg-[#007BB5]" : "bg-[#6E6E6E]/40",
                            )}
                          />
                          <span className="text-[#FDFDFD] font-medium">{u.username}</span>
                          {u.online && (
                            <span className="text-[10px] text-[#007BB5]">
                              ({u.active_connections} conn)
                            </span>
                          )}
                        </div>
                      </td>
                      <td className="py-2 px-2">
                        <Badge tone={u.status === "active" ? "blue" : "orange"}>{u.status}</Badge>
                      </td>
                      <td className="py-2 px-2 text-[#FDFDFD] font-semibold">
                        {formatBytes(u.period_bytes)}
                      </td>
                      <td className="py-2 px-2">
                        <div className="flex items-center gap-2">
                          <span className="text-[#FDFDFD]/80">
                            {formatBytes(u.total_used_bytes)}
                            {u.traffic_limit_bytes > 0
                              ? ` / ${formatBytes(u.traffic_limit_bytes)}`
                              : " / ∞"}
                          </span>
                          {u.traffic_limit_bytes > 0 && (
                            <span className="text-[10px] text-[#FDFDFD]/50">
                              ({u.quota_used_pct.toFixed(0)}%)
                            </span>
                          )}
                        </div>
                      </td>
                      <td className="py-2 px-2 text-[#FDFDFD]/70">
                        {u.ip_limit === 0 ? "∞" : u.ip_limit}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Card>
        </>
      )}
    </div>
  );
}
