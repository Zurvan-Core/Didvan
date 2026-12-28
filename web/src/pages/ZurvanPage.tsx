import { CoreInventory } from "@/components/core-inventory";
import { useI18n } from "@/lib/i18n";
import { useAutoAnimate } from "@formkit/auto-animate/react";
import { useQuery } from "@tanstack/react-query";
import { Activity, Database, GitBranch, KeyRound, Radar, RefreshCw, Server, Stethoscope, Terminal, XCircle } from "lucide-react";
import { motion } from "motion/react";
import { useState } from "react";
import { toast } from "sonner";
import { CopyableField } from "@/components/ui/origin-inputs";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { api, type CliCommandOutput } from "@/lib/api";
import { STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
import { formatBytes, formatLabel } from "@/lib/utils";

export function ZurvanPage() {
  const { t, locale } = useI18n();
  const fa = locale === "fa";
  const [logLevel, setLogLevel] = useState("all");
  const { data: status } = useQuery({
    queryKey: ["zurvan-status"],
    queryFn: api.zurvanStatus,
    refetchInterval: 5000,
  });

  const { data: geofiles, refetch: refetchGeofiles } = useQuery({
    queryKey: ["zurvan-geofiles"],
    queryFn: api.zurvanGeofiles,
    refetchInterval: 30_000,
  });

  const { data: recentLogs, refetch: refetchLogs, isFetching: logsFetching } = useQuery({
    queryKey: ["zurvan-logs", logLevel],
    queryFn: () => api.zurvanLogs(logLevel, 120),
    refetchInterval: 5000,
  });

  const { data: connections, refetch: refetchConnections } = useQuery({
    queryKey: ["zurvan-connections"],
    queryFn: api.zurvanConnections,
    refetchInterval: 5000,
  });

  const { data: selectors, refetch: refetchSelectors } = useQuery({
    queryKey: ["zurvan-selectors"],
    queryFn: api.zurvanSelectors,
    refetchInterval: 8000,
  });

  const [selectorTargets, setSelectorTargets] = useState<Record<string, string>>({});

  const [doctorOut, setDoctorOut] = useState<CliCommandOutput | null>(null);
  const [keygenOut, setKeygenOut] = useState<CliCommandOutput | null>(null);
  const [realityTarget, setRealityTarget] = useState("www.cloudflare.com:443");
  const [realityOut, setRealityOut] = useState<CliCommandOutput | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [toolError, setToolError] = useState<string | null>(null);
  const [keysParent] = useAutoAnimate();

  const runTool = async (
    name: string,
    fn: () => Promise<CliCommandOutput>,
    setter: (out: CliCommandOutput) => void,
  ) => {
    setBusy(name);
    setToolError(null);
    try {
      const out = await fn();
      setter(out);
      toast.success(t("{name} completed in {ms}ms", { name, ms: out.duration_ms }));
    } catch (err) {
      const msg = err instanceof Error ? err.message : t("{name} failed", { name });
      setToolError(msg);
      toast.error(msg);
    } finally {
      setBusy(null);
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
            {t("zurvan.title")}
          </h1>
          <p className="text-xs text-[#6E6E6E]">
            Native CLI bridge to <span className="font-mono text-[#FDFDFD]/80">{status?.binary_path ?? "zurvan"}</span>
          </p>
        </div>
        <Badge tone={status?.supervisor_state === "running" ? "blue" : "orange"}>
          {formatLabel(status?.supervisor_state ?? "unknown")}
        </Badge>
      </motion.div>

      <InlineAlert message={toolError} onDismiss={() => setToolError(null)} />

      <motion.div variants={STAGGER_ITEM} className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Card className="lg:col-span-7 p-5 space-y-3 hover-lift">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-medium">
              <Stethoscope className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("Host Offloads (`zurvan doctor`)")}</div>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy === "doctor"}
              onClick={() => runTool("doctor", api.zurvanDoctor, setDoctorOut)}
            >
              {busy === "doctor" ? "Probing..." : "Run Doctor"}
            </Button>
          </div>
          <pre className="rounded-lg border border-[#6E6E6E]/30 bg-[#161616] p-3.5 text-xs font-mono text-[#FDFDFD]/90 overflow-x-auto max-h-72 whitespace-pre-wrap">
            {doctorOut
              ? doctorOut.stdout || doctorOut.stderr || "No output returned."
              : "Run doctor to inspect Linux splice, kTLS, io_uring, BBR, IPv6, and hardware crypto."}
          </pre>
        </Card>

        <Card className="lg:col-span-5 p-5 space-y-3 hover-lift">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-medium">
              <KeyRound className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("Credential Workshop")}</div>
            <Button
              size="sm"
              disabled={busy === "keygen"}
              onClick={() => runTool("keygen", api.zurvanKeygen, setKeygenOut)}
            >
              {busy === "keygen" ? "Generating..." : "Generate Keys"}
            </Button>
          </div>
          <div ref={keysParent} className="space-y-2.5 max-h-72 overflow-y-auto pe-1">
            {keygenOut ? (
              keygenOut.stdout
                .split("\n")
                .map((line) => line.trim())
                .filter((line) => line.includes(":"))
                .map((line, i) => {
                  const idx = line.indexOf(":");
                  const k = line.slice(0, idx).trim();
                  const v = line.slice(idx + 1).trim();
                  return <CopyableField key={`${k}-${i}`} label={k} value={v} />;
                })
            ) : (
              <div className="rounded-lg border border-[#6E6E6E]/25 bg-[#161616] p-3.5 text-xs text-[#6E6E6E] leading-relaxed">{t("Generate fresh UUID, X25519 REALITY keypairs, shortIds, WireGuard keys, ML-KEM-768, and Shadowsocks 2022 PSKs.")}</div>
            )}
          </div>
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM}>
        <Card className="p-5 space-y-3 hover-lift">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2 text-sm font-medium">
              <Radar className="h-4 w-4 text-[#F08700]" strokeWidth={1.75} />{t("REALITY Camouflage Prober")}</div>
            <div className="flex items-center gap-2 w-full sm:w-auto">
              <Input
                value={realityTarget}
                onChange={(e) => setRealityTarget(e.target.value)}
                placeholder="www.example.com:443"
                className="font-mono text-xs sm:w-64"
              />
              <Button
                size="sm"
                variant="secondary"
                disabled={busy === "reality"}
                onClick={() =>
                  runTool(
                    "reality-check",
                    () => api.zurvanRealityCheck(realityTarget),
                    setRealityOut,
                  )
                }
              >
                {busy === "reality" ? "Probing..." : "Probe Target"}
              </Button>
            </div>
          </div>
          {realityOut && (
            <pre className="rounded-lg border border-[#6E6E6E]/30 bg-[#161616] p-3.5 text-xs font-mono text-[#FDFDFD]/90 overflow-x-auto max-h-56 whitespace-pre-wrap">
              {realityOut.stdout || realityOut.stderr}
            </pre>
          )}
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM} className="grid gap-4 lg:grid-cols-12">
        <Card className="lg:col-span-7 p-5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-semibold">
              <Database className="h-4 w-4 text-[#007BB5]" />
              {fa ? "نسخه هسته و فایل‌های جغرافیایی (.zrs)" : "Core Version & GeoFiles (.zrs)"}
            </div>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy === "geofiles"}
              onClick={async () => {
                setBusy("geofiles");
                try {
                  const res = await api.zurvanRefreshGeofiles();
                  await refetchGeofiles();
                  toast.success(
                    fa
                      ? `بروزرسانی فایل‌ها: ${res.refreshed} به‌روز، ${res.skipped} محلی`
                      : `GeoFiles refreshed: ${res.refreshed} updated, ${res.skipped} local`,
                  );
                  if (res.errors.length > 0) {
                    setToolError(res.errors.join(" · "));
                  }
                } catch (err) {
                  toast.error(err instanceof Error ? err.message : "Refresh failed");
                } finally {
                  setBusy(null);
                }
              }}
            >
              <RefreshCw size={13} className={busy === "geofiles" ? "animate-spin" : ""} />
              {fa ? "بروزرسانی فایل‌های راه دور" : "Refresh Remote GeoFiles"}
            </Button>
          </div>
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <Badge tone="blue" className="font-mono">
              {fa ? "هسته محلی" : "Local Core"}: {geofiles?.local_core_version ?? status?.health?.version ?? "—"}
            </Badge>
            <Badge tone="grey" className="font-mono">
              {geofiles?.binary_path ?? status?.binary_path ?? "zurvan"}
            </Badge>
          </div>
          {(geofiles?.rule_sets ?? []).length === 0 ? (
            <div className="rounded-lg bg-[#161616] border border-[#6E6E6E]/20 p-3.5 text-xs text-[#FDFDFD]/60">
              {fa
                ? "فایل Rule-Set یا GeoFile ثبت نشده است. از بخش مسیریابی اضافه کنید."
                : "No compiled rule-sets or GeoFiles registered. Add one in Routing."}
            </div>
          ) : (
            <div className="space-y-2 max-h-56 overflow-y-auto">
              {(geofiles?.rule_sets ?? []).map((rs) => (
                <div
                  key={rs.tag}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[#161616] border border-[#6E6E6E]/20 px-3 py-2 text-xs"
                >
                  <div className="min-w-0">
                    <div className="font-mono font-medium text-[#FDFDFD]">{rs.tag}</div>
                    <div dir="ltr" className="text-[11px] font-mono text-[#FDFDFD]/55 truncate">
                      {rs.local_path}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 font-mono">
                    <Badge tone={rs.exists ? "blue" : "orange"}>
                      {rs.exists ? formatBytes(rs.size_bytes) : fa ? "ناموجود" : "Missing"}
                    </Badge>
                    <Badge tone="grey">{rs.rule_count} {fa ? "قانون" : "rules"}</Badge>
                  </div>
                </div>
              ))}
            </div>
          )}
          {(geofiles?.node_versions ?? []).length > 0 && (
            <div className="pt-2 border-t border-[#6E6E6E]/20 space-y-2">
              <div className="flex items-center gap-1.5 text-xs font-medium text-[#FDFDFD]/75">
                <Server size={13} className="text-[#007BB5]" />
                {fa ? "نسخه Agent و هسته نودهای لبه" : "Edge Node Agent & Core Versions"}
              </div>
              <div className="grid gap-1.5 sm:grid-cols-2">
                {(geofiles?.node_versions ?? []).map((nv) => (
                  <div
                    key={nv.node_id}
                    className="flex items-center justify-between gap-2 rounded-lg bg-[#161616] px-2.5 py-1.5 text-[11px] font-mono"
                  >
                    <span className="truncate text-[#FDFDFD]">{nv.node_name}</span>
                    <span className="text-[#FDFDFD]/65 shrink-0">
                      A:{nv.agent_version ?? "—"} · C:{nv.core_version ?? "—"}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          )}
        </Card>

        <Card className="lg:col-span-5 p-5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-semibold">
              <Terminal className="h-4 w-4 text-[#007BB5]" />
              {fa ? "لاگ زنده هسته" : "Core Logs"}
            </div>
            <div className="flex items-center gap-1.5">
              <AppSelect
                value={logLevel}
                onValueChange={setLogLevel}
                className="h-8 w-28 text-xs"
                options={[
                  { value: "all", label: fa ? "همه سطوح" : "All Levels" },
                  { value: "info", label: "Info" },
                  { value: "warn", label: "Warn" },
                  { value: "error", label: "Error" },
                ]}
              />
              <Button
                size="icon"
                variant="ghost"
                onClick={() => void refetchLogs()}
                title={fa ? "بروزرسانی لاگ" : "Refresh Logs"}
              >
                <RefreshCw size={14} className={logsFetching ? "animate-spin" : ""} />
              </Button>
            </div>
          </div>
          <div
            dir="ltr"
            className="rounded-lg border border-[#6E6E6E]/25 bg-[#161616] p-3 font-mono text-[11px] space-y-1 max-h-72 overflow-y-auto"
          >
            {(recentLogs ?? []).length === 0 ? (
              <div className="text-[#FDFDFD]/50 py-6 text-center">
                {fa ? "هنوز لاگی از هسته ثبت نشده است." : "No core log entries captured yet."}
              </div>
            ) : (
              (recentLogs ?? []).map((entry, idx) => (
                <div key={idx} className="flex gap-2 leading-5 break-all">
                  <span className="text-[#6E6E6E] shrink-0">
                    {new Date(entry.timestamp).toLocaleTimeString()}
                  </span>
                  <span
                    className={
                      entry.level.toLowerCase().includes("err") ||
                      entry.level.toLowerCase().includes("warn")
                        ? "text-[#F08700] uppercase shrink-0"
                        : "text-[#007BB5] uppercase shrink-0"
                    }
                  >
                    {entry.level}
                  </span>
                  <span className="text-[#FDFDFD]/90">{entry.message}</span>
                </div>
              ))
            )}
          </div>
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM} className="grid gap-4 lg:grid-cols-12">
        <Card className="lg:col-span-8 p-5 space-y-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-semibold">
              <Activity className="h-4 w-4 text-[#007BB5]" />{t("Live Active Connections")}</div>
            <Badge tone="blue" className="font-mono">
              {(connections ?? []).length} Active
            </Badge>
          </div>
          {(connections ?? []).length === 0 ? (
            <div className="py-8 text-center text-xs text-[#6E6E6E]">{t("No active proxy sessions reported by Zurvan.")}</div>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full min-w-[640px] text-start text-xs">
                <thead>
                  <tr className="border-b border-[#6E6E6E]/25 text-[11px] text-[#6E6E6E] uppercase">
                    <th className="py-2 pr-3">ID</th>
                    <th className="py-2 pr-3">{t("Inbound")}</th>
                    <th className="py-2 pr-3">{t("Destination")}</th>
                    <th className="py-2 pr-3">{t("Up / Down")}</th>
                    <th className="py-2 text-end">{t("Action")}</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-[#6E6E6E]/15 font-mono">
                  {(connections ?? []).map((conn) => (
                    <tr key={conn.id}>
                      <td className="py-2 pr-3 text-[#6E6E6E]">{conn.id}</td>
                      <td className="py-2 pr-3 text-[#FDFDFD]">{conn.inbound}</td>
                      <td className="py-2 pr-3 truncate max-w-[240px] text-[#FDFDFD]/85">
                        {conn.destination}
                      </td>
                      <td className="py-2 pr-3 text-[#6E6E6E]">
                        {conn.upload}B / {conn.download}B
                      </td>
                      <td className="py-2 text-end">
                        <Button
                          size="sm"
                          variant="danger"
                          onClick={async () => {
                            try {
                              await api.zurvanKillSession(conn.id);
                              toast.success(t("Terminated session #{id}", { id: conn.id }));
                              void refetchConnections();
                            } catch (err) {
                              toast.error(
                                err instanceof Error ? err.message : t("Failed to kill session"),
                              );
                            }
                          }}
                        >
                          <XCircle className="h-3.5 w-3.5" />{t("Kill")}</Button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>

        <Card className="lg:col-span-4 p-5 space-y-3">
          <div className="flex items-center justify-between text-sm font-semibold">
            <div className="flex items-center gap-2">
              <GitBranch className="h-4 w-4 text-[#007BB5]" />{t("Outbound Selectors")}</div>
          </div>
          {(selectors ?? []).length === 0 ? (
            <div className="py-8 text-center text-xs text-[#6E6E6E]">{t("No active selector groups registered.")}</div>
          ) : (
            <div className="space-y-3">
              {(selectors ?? []).map((sel) => (
                <div
                  key={sel.group}
                  className="space-y-2 rounded-lg border border-[#6E6E6E]/25 bg-[#1D1D1D] p-3"
                >
                  <div className="flex items-center justify-between text-xs">
                    <span className="font-semibold text-[#FDFDFD]">{sel.group}</span>
                    <Badge tone="blue">{sel.current}</Badge>
                  </div>
                  <div className="flex items-center gap-2">
                    <Input
                      value={selectorTargets[sel.group] ?? sel.current}
                      onChange={(e) =>
                        setSelectorTargets((prev) => ({ ...prev, [sel.group]: e.target.value }))
                      }
                      placeholder={t("Target outbound tag")}
                      className="h-8 font-mono text-xs"
                    />
                    <Button
                      size="sm"
                      onClick={async () => {
                        const target = (selectorTargets[sel.group] ?? sel.current).trim();
                        if (!target) return;
                        try {
                          await api.zurvanSwitchSelector(sel.group, target);
                          toast.success(t("Switched '{group}' to '{target}'", { group: sel.group, target }));
                          void refetchSelectors();
                        } catch (err) {
                          toast.error(err instanceof Error ? err.message : t("Switch failed"));
                        }
                      }}
                    >{t("Switch")}</Button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Card>
      </motion.div>
      <CoreInventory/>
    </motion.div>
  );
}
