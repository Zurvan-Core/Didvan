import { ConfirmAction } from "@/components/confirm-action";
import { useI18n } from "@/lib/i18n";
import { useQuery } from "@tanstack/react-query";
import { Bell, Flame, Layers, Send, ShieldBan, Trash2, Users, Waypoints } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { api, opsApi, type RouteTraceResponse } from "@/lib/api";
import { EASE_OUT, SPRING_RAIL, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
import { formatLabel } from "@/lib/utils";

const ALERT_EVENTS = [
  { key: "node_offline", labelEn: "Node Offline", labelFa: "آفلاین شدن نود" },
  { key: "node_quota", labelEn: "Node Quota ≥ 90%", labelFa: "سهمیه نود ≥ ۹۰٪" },
  { key: "user_expired", labelEn: "User Expired", labelFa: "انقضای کاربر" },
  { key: "user_limited", labelEn: "User Quota Exhausted", labelFa: "اتمام حجم کاربر" },
  { key: "admin_login_failed", labelEn: "Failed Admin Logins", labelFa: "ورود ناموفق ادمین" },
] as const;

function parseEventList(raw: string): string[] {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (Array.isArray(parsed)) {
      return parsed.filter((v): v is string => typeof v === "string");
    }
  } catch {
    return ["*"];
  }
  return ["*"];
}

function eventBadgeLabel(slug: string, fa: boolean): string {
  if (slug === "*") return fa ? "همه رویدادها" : "All Events";
  const match = ALERT_EVENTS.find((ev) => ev.key === slug);
  if (match) return fa ? match.labelFa : match.labelEn;
  return formatLabel(slug);
}

type OpsTab = "presets" | "resellers" | "notifications" | "firewall";

export function OperationsPage() {
  const { t,locale } = useI18n();
  const [tab, setTab] = useState<OpsTab>("presets");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const { data: presets, refetch: refetchPresets } = useQuery({
    queryKey: ["presets"],
    queryFn: opsApi.listPresets,
  });
  const { data: channels, refetch: refetchChannels } = useQuery({
    queryKey: ["notifications"],
    queryFn: opsApi.listNotifications,
  });
  const { data: bans, refetch: refetchBans } = useQuery({
    queryKey: ["firewall-bans"],
    queryFn: opsApi.listBans,
  });
  const { data: nftPreview, refetch: refetchNft } = useQuery({
    queryKey: ["nft-preview"],
    queryFn: opsApi.nftablesPreview,
  });
  const { data: admins } = useQuery({
    queryKey: ["admins"],
    queryFn: api.listAdmins,
  });
  const { data: resellerQuotas, refetch: refetchQuotas } = useQuery({
    queryKey: ["reseller-quotas"],
    queryFn: opsApi.listResellerQuotas,
  });
  const [selectedResellerId, setSelectedResellerId] = useState("");
  const [quotaMaxUsers, setQuotaMaxUsers] = useState("100");
  const [quotaMaxTrafficGb, setQuotaMaxTrafficGb] = useState("1000");
  const [quotaCredit, setQuotaCredit] = useState("0");

  const [presetName, setPresetName] = useState("Pro 100GB / 30d");
  const [presetGb, setPresetGb] = useState("100");
  const [presetDays, setPresetDays] = useState("30");

  const [chName, setChName] = useState("Ops Webhook");
  const [chType, setChType] = useState("discord");
  const [chTarget, setChTarget] = useState("");
  const [chSecondary, setChSecondary] = useState("");
  const [chAllEvents, setChAllEvents] = useState(true);
  const [chEvents, setChEvents] = useState<string[]>(ALERT_EVENTS.map((ev) => ev.key));
  const fa = locale === "fa";

  const [banIp, setBanIp] = useState("");
  const [banReason, setBanReason] = useState("Active TLS probe / brute force");
  const [traceDomain, setTraceDomain] = useState("api.openai.com");
  const [traceIp, setTraceIp] = useState("");
  const [traceOut, setTraceOut] = useState<RouteTraceResponse | null>(null);

  const handleCreatePreset = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    try {
      await opsApi.createPreset({
        name: presetName,
        traffic_limit_gb: Number(presetGb) || 50,
        expire_days: Number(presetDays) || 30,
        ip_limit: 2,
        reset_strategy: "monthly",
      });
      toast.success(t("Plan preset created"));
      void refetchPresets();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t("Failed to create preset"));
    }
  };

  const handleCreateChannel = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    let cfg: Record<string, string>;
    if (chType === "discord" || chType === "slack") {
      cfg = { webhook_url: chTarget.trim() };
    } else if (chType === "telegram") {
      cfg = { bot_token: chTarget.trim(), chat_id: chSecondary.trim() };
    } else if (chType === "smtp") {
      cfg = { relay_url: chTarget.trim(), to: chSecondary.trim() || "admin@localhost" };
    } else {
      cfg = { url: chTarget.trim() };
    }
    const selectedEvents = chAllEvents ? ["*"] : chEvents;
    if (selectedEvents.length === 0) {
      setErrorMsg(
        fa
          ? "حداقل یک رویداد اعلان را انتخاب کنید"
          : "Select at least one alert event",
      );
      return;
    }
    try {
      await opsApi.createNotification({
        name: chName,
        channel_type: chType,
        config_json: JSON.stringify(cfg),
        events_json: JSON.stringify(selectedEvents),
      });
      setChTarget("");
      setChSecondary("");
      toast.success(t("Notification channel encrypted and saved"));
      void refetchChannels();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t("Failed to save channel"));
    }
  };

  const handleCreateBan = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    try {
      await opsApi.createBan({ ip_address: banIp, reason: banReason, ttl_minutes: 1440 });
      setBanIp("");
      toast.success(t("IP added to blocklist"));
      void refetchBans();
      void refetchNft();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Failed to ban IP");
    }
  };

  const handleTrace = async (e: FormEvent) => {
    e.preventDefault();
    try {
      const res = await opsApi.traceRoute({
        domain: traceDomain || null,
        ip: traceIp || null,
        protocol: null,
      });
      setTraceOut(res);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Route trace failed"));
    }
  };

  return (
    <motion.div variants={STAGGER_CONTAINER} initial="hidden" animate="show" className="space-y-5">
      <motion.div variants={STAGGER_ITEM}>
        <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
          {t("ops.title")}
        </h1>
        <p className="text-xs text-[#6E6E6E]">
          {t("ops.subtitle")}
        </p>
      </motion.div>

      <motion.div variants={STAGGER_ITEM} className="inline-flex rounded-lg border border-[#6E6E6E]/30 bg-[#161616] p-1">
        {(
          [
            { key: "presets", label: t("Plan Presets"), icon: Layers },
            { key: "resellers", label: t("Reseller Quotas"), icon: Users },
            { key: "notifications", label: t("Notifications"), icon: Bell },
            { key: "firewall", label: t("Firewall & Route Trace"), icon: Flame },
          ] as const
        ).map((item) => {
          const Icon = item.icon;
          const active = tab === item.key;
          return (
            <button
              key={item.key}
              type="button"
              onClick={() => setTab(item.key)}
              className="relative flex items-center gap-2 rounded-md px-3.5 py-1.5 text-xs font-medium cursor-pointer"
            >
              {active && (
                <motion.div
                  layoutId="ops-tab-pill"
                  transition={SPRING_RAIL}
                  className="absolute inset-0 rounded-md bg-[#007BB5]"
                />
              )}
              <Icon
                className={`relative z-10 h-3.5 w-3.5 ${active ? "text-[#FDFDFD]" : "text-[#6E6E6E]"}`}
                strokeWidth={1.75}
              />
              <span className={`relative z-10 ${active ? "text-[#FDFDFD]" : "text-[#FDFDFD]/70"}`}>
                {item.label}
              </span>
            </button>
          );
        })}
      </motion.div>

      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

      <AnimatePresence mode="wait">
        {tab === "presets" && (
          <motion.div
            key="presets"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="grid grid-cols-1 lg:grid-cols-12 gap-4"
          >
            <Card className="lg:col-span-5 p-5 space-y-3">
              <div className="text-sm font-medium">{t("Create Plan Preset")}</div>
              <form onSubmit={handleCreatePreset} className="space-y-3">
                <Input required value={presetName} onChange={(e) => setPresetName(e.target.value)} />
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  <Input value={presetGb} onChange={(e) => setPresetGb(e.target.value)} placeholder="GB" className="font-mono" />
                  <Input value={presetDays} onChange={(e) => setPresetDays(e.target.value)} placeholder={t("Days")} className="font-mono" />
                </div>
                <Button type="submit" size="sm">{t("Save Preset")}</Button>
              </form>
            </Card>
            <Card className="lg:col-span-7 p-5 space-y-2.5">
              <div className="text-sm font-medium">{t("Reusable Plan Presets")}</div>
              {(presets ?? []).map((p) => (
                <div
                  key={p.id}
                  className="flex items-center justify-between rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-4 py-3 text-xs"
                >
                  <div>
                    <div className="font-semibold text-[#FDFDFD]">{p.name}</div>
                    <div className="font-mono text-[#6E6E6E]">
                      {p.traffic_limit_gb} GB · {p.expire_days} days · {p.ip_limit} IPs · {p.reset_strategy}
                    </div>
                  </div>
                  <Button
                    size="icon"
                    variant="ghost"
                    onClick={async () => {
                      await opsApi.deletePreset(p.id);
                      void refetchPresets();
                    }}
                  >
                    <Trash2 className="h-4 w-4 text-[#F08700]" />
                  </Button>
                </div>
              ))}
            </Card>
          </motion.div>
        )}

        {tab === "resellers" && (
          <motion.div
            key="resellers"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="grid grid-cols-1 lg:grid-cols-12 gap-4"
          >
            <Card className="lg:col-span-5 p-5 space-y-3">
              <div className="text-sm font-medium">{t("Assign Reseller Quota")}</div>
              <form
                onSubmit={async (e) => {
                  e.preventDefault();
                  setErrorMsg(null);
                  const resellers = (admins ?? []).filter((a) => a.role === "reseller");
                  const targetId = selectedResellerId || resellers[0]?.id;
                  if (!targetId) {
                    setErrorMsg("Create a Reseller admin account in Security first");
                    return;
                  }
                  try {
                    await opsApi.upsertResellerQuota({
                      admin_id: targetId,
                      max_users: Number(quotaMaxUsers) || 0,
                      max_traffic_gb: Number(quotaMaxTrafficGb) || 0,
                      credit_balance: Number(quotaCredit) || 0,
                    });
                    toast.success(t("Reseller quota updated"));
                    void refetchQuotas();
                  } catch (err) {
                    setErrorMsg(err instanceof Error ? err.message : t("Failed to save quota"));
                  }
                }}
                className="space-y-3"
              >
                <AppSelect
                  value={
                    selectedResellerId ||
                    (admins ?? []).find((a) => a.role === "reseller")?.id ||
                    ""
                  }
                  onValueChange={setSelectedResellerId}
                  placeholder={t("Select Reseller Account")}
                  options={(admins ?? [])
                    .filter((a) => a.role === "reseller")
                    .map((a) => ({ value: a.id, label: a.username }))}
                />
                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                  <Input
                    value={quotaMaxUsers}
                    onChange={(e) => setQuotaMaxUsers(e.target.value)}
                    placeholder={t("Max Users")}
                    className="font-mono text-xs"
                  />
                  <Input
                    value={quotaMaxTrafficGb}
                    onChange={(e) => setQuotaMaxTrafficGb(e.target.value)}
                    placeholder={t("Max GB")}
                    className="font-mono text-xs"
                  />
                  <Input
                    value={quotaCredit}
                    onChange={(e) => setQuotaCredit(e.target.value)}
                    placeholder={t("Credit")}
                    className="font-mono text-xs"
                  />
                </div>
                <Button type="submit" size="sm">{t("Save Reseller Quota")}</Button>
              </form>
            </Card>
            <Card className="lg:col-span-7 p-5 space-y-2.5">
              <div className="text-sm font-medium">{t("Active Reseller Quotas")}</div>
              {(resellerQuotas ?? []).length === 0 ? (
                <div className="text-xs text-[#6E6E6E]">{t("No reseller quotas configured yet.")}</div>
              ) : (
                (resellerQuotas ?? []).map((q) => {
                  const adm = (admins ?? []).find((a) => a.id === q.admin_id);
                  return (
                    <div
                      key={q.admin_id}
                      className="flex items-center justify-between rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-4 py-3 text-xs"
                    >
                      <div>
                        <div className="font-semibold text-[#FDFDFD]">
                          {adm?.username ?? q.admin_id}
                        </div>
                        <div className="font-mono text-[#6E6E6E]">
                          Max {q.max_users} Users · {q.max_traffic_gb} GB Cap · Credit{" "}
                          {q.credit_balance}
                        </div>
                      </div>
                      <Badge tone="blue">{t("Reseller")}</Badge>
                    </div>
                  );
                })
              )}
            </Card>
          </motion.div>
        )}

        {tab === "notifications" && (
          <motion.div
            key="notifications"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="grid grid-cols-1 lg:grid-cols-12 gap-4"
          >
            <Card className="lg:col-span-5 p-5 space-y-3">
              <div className="text-sm font-medium">{t("Add Notification Channel")}</div>
              <form onSubmit={handleCreateChannel} className="space-y-3">
                <Input required value={chName} onChange={(e) => setChName(e.target.value)} />
                <AppSelect
                  value={chType}
                  onValueChange={(v) => {
                    setChType(v);
                    setChTarget("");
                    setChSecondary("");
                  }}
                  options={[
                    { value: "discord", label: t("Discord Webhook") },
                    { value: "telegram", label: t("Telegram Bot") },
                    { value: "slack", label: t("Slack Webhook") },
                    { value: "smtp", label: t("Email Relay") },
                    { value: "webhook", label: t("Generic JSON Webhook") },
                  ]}
                />
                <Input
                  required
                  value={chTarget}
                  onChange={(e) => setChTarget(e.target.value)}
                  placeholder={
                    chType === "telegram"
                      ? "Telegram Bot Token (123456:ABC...)"
                      : chType === "smtp"
                        ? "Email Relay HTTP Endpoint URL"
                        : "Webhook URL"
                  }
                  className="font-mono text-xs"
                />
                {(chType === "telegram" || chType === "smtp") && (
                  <Input
                    required
                    value={chSecondary}
                    onChange={(e) => setChSecondary(e.target.value)}
                    placeholder={
                      chType === "telegram" ? "Chat ID (e.g. -1001234567890)" : "Recipient Email"
                    }
                    className="font-mono text-xs"
                  />
                )}
                <div className="rounded-lg border border-[#6E6E6E]/25 bg-[#161616] p-3 space-y-2.5 text-xs">
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-medium text-[#FDFDFD]">
                      {fa ? "همه رویدادها" : "All Events"}
                    </span>
                    <Switch
                      size="sm"
                      checked={chAllEvents}
                      onCheckedChange={setChAllEvents}
                    />
                  </div>
                  <AnimatePresence initial={false}>
                    {!chAllEvents && (
                      <motion.div
                        initial={{ opacity: 0, height: 0 }}
                        animate={{ opacity: 1, height: "auto" }}
                        exit={{ opacity: 0, height: 0 }}
                        transition={{ duration: 0.16, ease: EASE_OUT }}
                        className="overflow-hidden space-y-2 border-t border-[#6E6E6E]/20 pt-2"
                      >
                        {ALERT_EVENTS.map((ev) => {
                          const enabled = chEvents.includes(ev.key);
                          return (
                            <div
                              key={ev.key}
                              className="flex items-center justify-between gap-2"
                            >
                              <span className="text-[#FDFDFD]/80">
                                {fa ? ev.labelFa : ev.labelEn}
                              </span>
                              <Switch
                                size="sm"
                                checked={enabled}
                                onCheckedChange={(checked) =>
                                  setChEvents((prev) =>
                                    checked
                                      ? Array.from(new Set([...prev, ev.key]))
                                      : prev.filter((item) => item !== ev.key),
                                  )
                                }
                              />
                            </div>
                          );
                        })}
                      </motion.div>
                    )}
                  </AnimatePresence>
                </div>
                <Button type="submit" size="sm">{t("Save Channel")}</Button>
              </form>
            </Card>

            <Card className="lg:col-span-7 p-5 space-y-2.5">
              <div className="text-sm font-medium">{t("Configured Alert Channels")}</div>
              {(channels ?? []).map((c) => {
                const subEvents = parseEventList(c.events_json);
                return (
                <div
                  key={c.id}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-4 py-3 text-xs"
                >
                  <div className="space-y-1.5 min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-semibold text-[#FDFDFD]">{c.name}</span>
                      <Badge tone="blue">{formatLabel(c.channel_type)}</Badge>
                    </div>
                    <div className="flex flex-wrap items-center gap-1">
                      {subEvents.map((ev) => (
                        <Badge key={ev} tone="grey">
                          {eventBadgeLabel(ev, fa)}
                        </Badge>
                      ))}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={async () => {
                        try {
                          await opsApi.testNotification(c.id);
                          toast.success(t("Test alert dispatched"));
                        } catch (err) {
                          toast.error(err instanceof Error ? err.message : t("Dispatch failed"));
                        }
                      }}
                    >
                      <Send className="h-3 w-3" />{t("Test")}</Button>
                    <Button
                      size="icon"
                      variant="ghost"
                      onClick={async () => {
                        await opsApi.deleteNotification(c.id);
                        void refetchChannels();
                      }}
                    >
                      <Trash2 className="h-4 w-4 text-[#F08700]" />
                    </Button>
                  </div>
                </div>
                );
              })}
            </Card>
          </motion.div>
        )}

        {tab === "firewall" && (
          <motion.div
            key="firewall"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="grid grid-cols-1 lg:grid-cols-12 gap-4"
          >
            <Card className="lg:col-span-5 p-5 space-y-4">
              <div className="flex items-center gap-2 text-sm font-medium">
                <ShieldBan className="h-4 w-4 text-[#F08700]" strokeWidth={1.75} />{t("IP Auto-Ban Blocklist")}</div>
              <form onSubmit={handleCreateBan} className="space-y-2.5">
                <Input required value={banIp} onChange={(e) => setBanIp(e.target.value)} placeholder="203.0.113.42" className="font-mono" />
                <Input value={banReason} onChange={(e) => setBanReason(e.target.value)} />
                <Button type="submit" size="sm" variant="danger">{t("Ban IP (24h)")}</Button>
              </form>
              <div className="space-y-2 pt-2 border-t border-[#6E6E6E]/25">
                {(bans ?? []).map((b) => (
                  <div
                    key={b.id}
                    className="flex items-center justify-between rounded-lg border border-[#F08700]/35 bg-[#161616] px-3 py-2 text-xs"
                  >
                    <div>
                      <div className="font-mono text-[#FDFDFD]">{b.ip_address}</div>
                      <div className="text-[11px] text-[#6E6E6E]">{b.reason}</div>
                    </div>
                    <Button
                      size="icon"
                      variant="ghost"
                      onClick={async () => {
                        await opsApi.deleteBan(b.id);
                        void refetchBans();
                        void refetchNft();
                      }}
                    >
                      <Trash2 className="h-3.5 w-3.5 text-[#F08700]" />
                    </Button>
                  </div>
                ))}
              </div>
            </Card>

            <div className="lg:col-span-7 space-y-4">
              <Card className="p-5 space-y-3">
                <div className="flex items-center gap-2 text-sm font-medium">
                  <Waypoints className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("Route Simulator")}</div>
                <form onSubmit={handleTrace} className="flex flex-wrap gap-2">
                  <Input
                    value={traceDomain}
                    onChange={(e) => setTraceDomain(e.target.value)}
                    placeholder={t("Domain (e.g. api.openai.com)")}
                    className="font-mono text-xs flex-1 min-w-[180px]"
                  />
                  <Input
                    value={traceIp}
                    onChange={(e) => setTraceIp(e.target.value)}
                    placeholder={t("IP (optional)")}
                    className="font-mono text-xs w-40"
                  />
                  <Button type="submit" size="sm">
                    Trace Route
                  </Button>
                </form>
                {traceOut && (
                  <div className="rounded-lg border border-[#007BB5]/45 bg-[#161616] p-3 text-xs space-y-1">
                    <div className="flex items-center gap-2">
                      <span className="text-[#6E6E6E]">{t("Selected outbound:")}</span>
                      <Badge tone="blue" className="font-mono">
                        {traceOut.outbound_tag}
                      </Badge>
                    </div>
                    <div className="text-[#FDFDFD]/85">{traceOut.reason}</div>
                  </div>
                )}
              </Card>

              <Card className="p-5 space-y-2.5">
                <div className="flex items-center justify-between text-sm font-medium">
                  <span>{t("Generated `nftables` Policy Preview")}</span>
                  <Badge tone="grey" className="font-mono">
                    {nftPreview?.port_count ?? 0} inbound ports
                  </Badge>
                </div>
                <pre className="rounded-lg border border-[#6E6E6E]/30 bg-[#161616] p-3 text-xs font-mono text-[#FDFDFD]/90 overflow-x-auto max-h-52">
                  {nftPreview?.script ?? "Loading nftables preview..."}
                </pre>
                <ConfirmAction label={locale==="fa"?"اعمال قوانین روی میزبان":"Apply host firewall"} disabled={!nftPreview?.script}
                  description={locale==="fa"?"این قوانین روی میزبان پنل اعمال می‌شوند و ممکن است دسترسی مدیریت را قطع کنند. پیش‌نمایش را بررسی کنید.":"This changes the panel host firewall and may interrupt administrative access. Review the preview first."}
                  run={async()=>{
                    const next=await refetchNft({throwOnError:true});
                    if(next.data?.script!==nftPreview?.script) throw new Error(locale==="fa"?"قوانین تغییر کردند. دوباره بررسی کنید.":"Rules changed. Review again.");
                    const result=await opsApi.applyFirewall();
                    if(!result.applied) throw new Error(result.message);
                    toast.success(result.message);
                  }}/>
              </Card>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </motion.div>
  );
}
