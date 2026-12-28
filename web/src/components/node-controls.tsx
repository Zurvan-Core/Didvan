import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { Activity, Clock, Gauge, RefreshCw, Settings2 } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { toast } from "sonner";
import { apiFetch, type NodeRecord } from "@/lib/api";
import { EASE_OUT } from "@/lib/motion";
import { formatBytes } from "@/lib/utils";
import { ConfirmAction } from "./confirm-action";
import { Sparkline } from "./sparkline";
import { Badge, Button, InlineAlert, Input } from "./ui/primitives";
import { Switch } from "./ui/switch";

type Control = {
  id: string;
  paused: boolean;
  cap: number;
  used: number;
  monthly: boolean;
};

type Change =
  | { action: "pause" | "resume" | "reset" | "sync" }
  | { action: "quota"; cap: number; monthly: boolean };

type ActivityData = {
  samples: {
    hour: number;
    total: number;
    agent: string | null;
    core: string | null;
    connections: number;
  }[];
  users: Record<string, number>;
  history: { at: string; actor: string; change: Change }[];
};

export function useControls(enabled: boolean, fa: boolean) {
  const client = useQueryClient();
  const [selected, select] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const query = useQuery({
    queryKey: ["node-controls"],
    queryFn: () => apiFetch<Control[]>("/nodes/controls"),
    enabled,
    refetchInterval: enabled ? 10_000 : false,
  });

  const apply = async (ids: string[], change: Change) => {
    if (busy) return;
    setBusy(true);
    try {
      await apiFetch("/nodes/controls", {
        method: "PUT",
        body: JSON.stringify({ ids, change }),
      });
      select([]);
      await Promise.all(
        ["node-controls", "node-assignments", "node-activity"].map((key) =>
          client.invalidateQueries({ queryKey: [key] }),
        ),
      );
      toast.success(
        fa
          ? "تغییر ثبت شد و در همگام‌سازی بعدی Agent اعمال می‌شود"
          : "Saved; takes effect on the next Agent sync",
      );
    } finally {
      setBusy(false);
    }
  };

  const batch = enabled && (
    <AnimatePresence>
      {(query.error || selected.length > 0) && (
        <motion.div
          initial={{ opacity: 0, y: -4 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -4 }}
          transition={{ duration: 0.16, ease: EASE_OUT }}
          className="space-y-2"
        >
          {query.error && <InlineAlert message={query.error.message} />}
          {selected.length > 0 && (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-[#007BB5] bg-[#161616] px-3.5 py-2.5 text-xs">
              <span className="font-mono text-[#FDFDFD]">
                {fa ? "نودهای انتخاب‌شده" : "Selected Nodes"}: {selected.length}
              </span>
              <div className="flex flex-wrap items-center gap-1.5">
                <ConfirmAction
                  disabled={busy}
                  label={fa ? "توقف سرویس" : "Pause"}
                  description={
                    fa
                      ? "اتصال کاربران نودهای انتخابی قطع می‌شود."
                      : "Disconnect active users on selected nodes?"
                  }
                  run={() => apply(selected, { action: "pause" })}
                />
                <Button
                  size="sm"
                  disabled={busy}
                  onClick={() =>
                    apply(selected, { action: "resume" }).catch((e) =>
                      toast.error(String(e)),
                    )
                  }
                >
                  {fa ? "فعال‌سازی" : "Resume"}
                </Button>
                <ConfirmAction
                  disabled={busy}
                  label={fa ? "همگام‌سازی مجدد" : "Reconfirm Sync"}
                  description={
                    fa
                      ? "تا تأیید بعدی Agent، مسیرها از اشتراک حذف می‌شوند."
                      : "Hide routes until the next Agent confirmation?"
                  }
                  run={() => apply(selected, { action: "sync" })}
                />
                <Button size="sm" variant="ghost" onClick={() => select([])}>
                  {fa ? "لغو انتخاب" : "Clear"}
                </Button>
              </div>
            </div>
          )}
        </motion.div>
      )}
    </AnimatePresence>
  );

  return {
    fa,
    selected,
    select,
    apply,
    busy,
    batch,
    controls: query.data ?? [],
  };
}

export function NodeControls({
  node,
  tools,
}: {
  node: NodeRecord;
  tools: ReturnType<typeof useControls>;
}) {
  const { fa, selected, select, controls, busy, apply } = tools;
  const navigate = useNavigate();
  const c = controls.find((item) => item.id === node.id);
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<"quota" | "telemetry" | "history">("quota");
  const [limit, setLimit] = useState("");
  const [monthly, setMonthly] = useState(false);
  const activity = useQuery({
    queryKey: ["node-activity", node.id],
    queryFn: () => apiFetch<ActivityData>(`/nodes/${node.id}/activity`),
    enabled: Boolean(c) && open,
    refetchInterval: open ? 10_000 : false,
  });

  if (!c) return null;

  const samples = activity.data?.samples ?? [];
  const latest = samples.at(-1);
  const exhausted = c.cap > 0 && c.used >= c.cap;
  const quotaPct = c.cap > 0 ? Math.min(100, (c.used / c.cap) * 100) : 0;
  const onlineEntries = Object.entries(activity.data?.users ?? {}).filter(
    ([, count]) => count > 0,
  );
  const names = fa
    ? {
        pause: "توقف",
        resume: "فعال‌سازی",
        reset: "بازنشانی دوره",
        quota: "تنظیم سقف مصرف",
        sync: "همگام‌سازی مجدد",
      }
    : {
        pause: "Pause",
        resume: "Resume",
        reset: "Reset Usage",
        quota: "Quota",
        sync: "Reconfirm",
      };

  return (
    <section className="w-full space-y-2.5 pt-2.5 border-t border-[#6E6E6E]/20 text-xs">
      <div className="flex flex-wrap gap-2 items-center">
        <label className="flex items-center gap-2 cursor-pointer">
          <Switch
            size="sm"
            checked={selected.includes(node.id)}
            onCheckedChange={(v) =>
              select(
                v
                  ? [...selected, node.id]
                  : selected.filter((id) => id !== node.id),
              )
            }
          />
          <span className="text-[#FDFDFD]/75">{fa ? "انتخاب" : "Select"}</span>
        </label>
        {c.paused && <Badge tone="orange">{fa ? "متوقف" : "Paused"}</Badge>}
        {exhausted && (
          <Badge tone="orange">{fa ? "پایان سهمیه" : "Quota Reached"}</Badge>
        )}
        <div className="ms-auto flex items-center gap-2">
          <span dir="ltr" className="font-mono text-[#FDFDFD]/80 tabular-nums">
            {formatBytes(c.used)} / {c.cap ? formatBytes(c.cap) : "∞"}
          </span>
          <Button
            variant="secondary"
            size="sm"
            aria-expanded={open}
            onClick={() => {
              setLimit(String(Number((c.cap / 2 ** 30).toFixed(2))));
              setMonthly(c.monthly);
              setOpen(!open);
            }}
          >
            <Settings2 size={14} />
            {fa ? "مدیریت و آمار" : "Controls & Stats"}
          </Button>
        </div>
      </div>

      {c.cap > 0 && (
        <div className="h-1.5 w-full rounded-full bg-[#242424] overflow-hidden">
          <motion.div
            initial={false}
            animate={{ scaleX: quotaPct / 100 }}
            transition={{ duration: 0.25, ease: EASE_OUT }}
            className="h-full w-full origin-left rounded-full"
            style={{ backgroundColor: exhausted || quotaPct > 85 ? "#F08700" : "#007BB5" }}
          />
        </div>
      )}

      <AnimatePresence initial={false}>
        {open && (
          <motion.div
            initial={{ opacity: 0, y: -4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="space-y-3 rounded-xl bg-[#242424] border border-[#6E6E6E]/25 p-3.5"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="inline-flex rounded-lg bg-[#161616] p-1 border border-[#6E6E6E]/25">
                {[
                  { id: "quota" as const, icon: Gauge, label: fa ? "سهمیه و کنترل" : "Quota & Controls" },
                  { id: "telemetry" as const, icon: Activity, label: fa ? "آمار و آنلاین‌ها" : "Telemetry" },
                  { id: "history" as const, icon: Clock, label: fa ? "تاریخچه" : "History" },
                ].map((item) => {
                  const Icon = item.icon;
                  const active = tab === item.id;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      onClick={() => setTab(item.id)}
                      className={`flex items-center gap-1.5 rounded-md px-2.5 py-1 text-[11px] font-medium cursor-pointer border-0 transition-colors ${
                        active
                          ? "bg-[#007BB5] text-[#FDFDFD]"
                          : "bg-transparent text-[#FDFDFD]/70 hover:text-[#FDFDFD]"
                      }`}
                    >
                      <Icon size={12} />
                      {item.label}
                    </button>
                  );
                })}
              </div>
              <Button
                size="icon"
                variant="ghost"
                onClick={() => void activity.refetch()}
                title={fa ? "بروزرسانی" : "Refresh"}
              >
                <RefreshCw size={13} className={activity.isFetching ? "animate-spin" : ""} />
              </Button>
            </div>

            <InlineAlert message={activity.error?.message ?? null} />

            {tab === "quota" && (
              <div className="space-y-3">
                <form
                  className="space-y-3 rounded-lg bg-[#161616] p-3 border border-[#6E6E6E]/20"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void apply([node.id], {
                      action: "quota",
                      monthly,
                      cap: Math.round(Number(limit) * 2 ** 30),
                    }).catch((err) => toast.error(String(err)));
                  }}
                >
                  <div className="grid gap-3 sm:grid-cols-2 items-end">
                    <label className="space-y-1">
                      <span className="text-[11px] text-[#FDFDFD]/75">
                        {fa ? "سقف مصرف (GiB، ۰ نامحدود)" : "Traffic Cap (GiB, 0 Unlimited)"}
                      </span>
                      <Input
                        type="number"
                        step="any"
                        min={0}
                        required
                        dir="ltr"
                        className="h-9 font-mono text-xs"
                        value={limit}
                        onChange={(e) => setLimit(e.target.value)}
                      />
                    </label>
                    <label className="flex items-center justify-between gap-2 rounded-lg bg-[#242424] px-3 py-2 cursor-pointer">
                      <span>{fa ? "بازنشانی ماهانه (UTC)" : "Monthly Reset (UTC)"}</span>
                      <Switch size="sm" checked={monthly} onCheckedChange={setMonthly} />
                    </label>
                  </div>
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <Button size="sm" disabled={busy}>
                        {fa ? "ذخیره سقف" : "Save Quota"}
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        onClick={() => void navigate({ to: "/traffic-rates" })}
                      >
                        {fa ? "ضریب مصرف نود" : "Traffic Multipliers"}
                      </Button>
                    </div>
                  </div>
                </form>

                <div className="flex flex-wrap gap-2">
                  <ConfirmAction
                    disabled={busy}
                    label={names.reset}
                    description={
                      fa
                        ? "مصرف دورهٔ نود صفر می‌شود. آمار کل و مصرف کاربران حفظ می‌شود."
                        : "Reset node period usage? Lifetime and client totals stay unchanged."
                    }
                    run={() => apply([node.id], { action: "reset" })}
                  />
                  <ConfirmAction
                    disabled={busy}
                    label={c.paused ? names.resume : names.pause}
                    description={
                      fa
                        ? "تغییر وضعیت در همگام‌سازی بعدی Agent اعمال می‌شود."
                        : "Change service state on next Agent sync?"
                    }
                    run={() =>
                      apply([node.id], { action: c.paused ? "resume" : "pause" })
                    }
                  />
                  <ConfirmAction
                    disabled={busy}
                    label={names.sync}
                    description={
                      fa
                        ? "تا تأیید بعدی Agent، این نود در اشتراک نمایش داده نمی‌شود."
                        : "Hide this node until the next Agent confirmation?"
                    }
                    run={() => apply([node.id], { action: "sync" })}
                  />
                </div>
              </div>
            )}

            {tab === "telemetry" && (
              <div className="space-y-3">
                <div className="flex flex-wrap items-center gap-2">
                  <Badge tone="grey" className="font-mono">
                    Agent: {latest?.agent ?? "—"}
                  </Badge>
                  <Badge tone="blue" className="font-mono">
                    Core: {latest?.core ?? "—"}
                  </Badge>
                  <Badge tone="grey" className="font-mono">
                    {fa ? "نمونه‌ها" : "Samples"}: {samples.length}
                  </Badge>
                </div>

                {samples.length > 1 ? (
                  <div className="rounded-lg bg-[#161616] p-3 border border-[#6E6E6E]/20 space-y-2">
                    <div className="text-[11px] text-[#FDFDFD]/65">
                      {fa
                        ? "مصرف بین نمونه‌های ساعتی · ۷ روز اخیر"
                        : "Hourly Traffic Delta · Last 7 Days"}
                    </div>
                    <Sparkline
                      values={samples
                        .slice(1)
                        .map((v, i) => Math.max(0, v.total - samples[i].total))}
                    />
                  </div>
                ) : (
                  <div className="rounded-lg bg-[#161616] p-3 text-[#FDFDFD]/55">
                    {fa
                      ? "هنوز نمونه ترافیک کافی از Agent ثبت نشده است."
                      : "Not enough hourly telemetry samples recorded yet."}
                  </div>
                )}

                <div className="rounded-lg bg-[#161616] p-3 border border-[#6E6E6E]/20 space-y-2">
                  <div className="text-[11px] font-medium text-[#FDFDFD]/75">
                    {fa ? "کاربران آنلاین روی این نود" : "Online Clients On Node"} ({onlineEntries.length})
                  </div>
                  {onlineEntries.length === 0 ? (
                    <div className="text-[#FDFDFD]/50">
                      {fa ? "کاربر آنلاینی گزارش نشده است." : "No online clients reported."}
                    </div>
                  ) : (
                    <div className="flex flex-wrap gap-1.5">
                      {onlineEntries.map(([name, count]) => (
                        <Badge key={name} tone="blue" className="font-mono">
                          {name} · {count}
                        </Badge>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}

            {tab === "history" && (
              <div className="max-h-48 overflow-y-auto space-y-1.5">
                {!(activity.data?.history.length) ? (
                  <div className="rounded-lg bg-[#161616] p-3 text-[#FDFDFD]/55">
                    {fa ? "هنوز عملیاتی ثبت نشده است." : "No admin actions recorded yet."}
                  </div>
                ) : (
                  activity.data.history.map((v, i) => (
                    <div
                      key={i}
                      className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[#161616] px-3 py-2 border border-[#6E6E6E]/20"
                    >
                      <div className="flex items-center gap-2">
                        <Badge tone="grey">{v.actor}</Badge>
                        <span className="font-medium text-[#FDFDFD]">
                          {names[v.change.action]}
                        </span>
                      </div>
                      <span dir="ltr" className="font-mono text-[11px] text-[#FDFDFD]/60">
                        {new Date(`${v.at.replace(" ", "T")}Z`).toLocaleString(
                          fa ? "fa-IR" : "en",
                        )}
                      </span>
                    </div>
                  ))
                )}
              </div>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </section>
  );
}
