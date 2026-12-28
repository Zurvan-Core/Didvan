import { Dialog } from "@base-ui/react/dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { motion } from "motion/react";
import { useState } from "react";
import { toast } from "sonner";
import { api, apiFetch, opsApi, type ZurvanStatusResponse } from "@/lib/api";
import { type Catalog, type Coverage, hostQuery } from "@/lib/hosts";
import { useI18n } from "@/lib/i18n";
import { formatUptime } from "@/lib/utils";
import { Badge, Button, Card, InlineAlert } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { ConfirmAction } from "@/components/confirm-action";

type Sample = {
  host: string;
  name: string | null;
  network: string;
  revision: string;
  n: number;
  day: number | null;
  week: number;
  ms: number | null;
  down: number | null;
  up: number | null;
  drops: number;
  partial: number;
  recovery: number | null;
  error: string | null;
  latest: number;
};
type Health = {
  recovering: boolean;
  panel_uptime: number;
  last_exit: string | null;
  version: number;
  nodes: { name: string; age: number | null; confirmed: boolean }[];
  stage: { id: string; users: number; expires: number } | null;
  rows: Sample[];
  pairs: {
    primary: string;
    backup: string;
    network: string;
    revision: string;
    n: number;
    both_failed: number;
    rescued: number;
  }[];
};
const queryKey = ["route-health"];
const load = () => apiFetch<Health>("/traffic/resilience");
const number = (v: number | null, unit: string, scale = 1) =>
  v == null ? "—" : (v / scale).toFixed(1) + unit;

export function RouteHealth({
  status,
  owner,
}: {
  status: ZurvanStatusResponse | undefined | null;
  owner: boolean;
}) {
  const fa = useI18n().locale === "fa";
  const cache = useQueryClient();
  const { data, error } = useQuery({
    queryKey,
    queryFn: load,
    refetchInterval: 30000,
    retry: false,
  });
  const [network, setNetwork] = useState("*");
  if (!data) return <InlineAlert message={error?.message ?? null} />;
  const stage = data.stage;
  const decide = async (promote: boolean) => {
    if (!stage) return;
    const updated = await apiFetch<Catalog>("/hosts/stage", {
      method: "PUT",
      body: JSON.stringify({ id: stage.id, promote }),
    });
    cache.setQueryData(hostQuery.queryKey, updated);
    await cache.invalidateQueries({ queryKey });
    await cache.invalidateQueries({ queryKey: ["host-preview"] });
  };
  return (
    <Card className="p-5 space-y-4 text-xs">
      <div className="flex items-center justify-between flex-wrap gap-3">
        <h2 className="text-sm font-semibold">
          {fa ? "سلامت مسیرهای اشتراک" : "Subscription Route Health"}
        </h2>
        <Badge tone="grey">v{data.version}</Badge>
        <span>
          {fa ? "زمان فعالیت پنل" : "Panel Uptime"}{" "}
          {formatUptime(data.panel_uptime)}
        </span>
        <span>
          {fa ? "هسته" : "Core"}{" "}
          {status?.health ? formatUptime(status.health.uptime_secs) : "—"}
        </span>
        <span>
          {fa ? "بازشروع" : "Restarts"} {status?.restart_count ?? "—"}
        </span>
      </div>
      {data.recovering && (
        <InlineAlert
          message={
            fa
              ? "مسیرهای محلی در انتظار آزمون موفق پس از بازیابی هسته هستند."
              : "Local publication is waiting for a successful post-restart probe."
          }
        />
      )}
      <InlineAlert message={error?.message ?? data.last_exit} />
      <div className="flex flex-wrap gap-2">
        {data.nodes.map((n) => (
          <div key={n.name} className="rounded-lg bg-[#161616] p-3 space-x-2">
            <strong>{n.name}</strong>{" "}
            <Badge tone={n.confirmed ? "blue" : "grey"}>
              {n.confirmed
                ? fa
                  ? "مجوز معتبر"
                  : "Lease Confirmed"
                : fa
                  ? "بدون تأیید"
                  : "Unconfirmed"}
            </Badge>
            <span
              className={n.age != null && n.age > 60 ? "text-[#F08700]" : ""}
            >
              {fa ? "گزارش مصرف" : "Usage Report"}{" "}
              {n.age == null ? "—" : n.age + "s"}
            </span>
          </div>
        ))}
      </div>
      {stage && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          className="flex gap-3 flex-wrap items-center bg-[#161616] p-3 rounded-lg"
        >
          <strong>
            {fa ? "انتشار آزمایشی" : "Pilot"} {stage.id.slice(0, 8)}
          </strong>
          <span>
            {stage.users} {fa ? "کاربر، تا" : "Users Until"}{" "}
            {new Date(stage.expires * 1000).toLocaleString(fa ? "fa-IR" : "en")}
          </span>
          {owner && (
            <>
              <ConfirmAction
                label={fa ? "انتشار عمومی" : "Promote"}
                description={
                  fa
                    ? "این نسخه جایگزین فهرست هاست‌ها می‌شود. نتایج آزمون را بررسی کنید."
                    : "Replace the live catalog after verifying test results?"
                }
                run={() => decide(true)}
              />
              <ConfirmAction
                label={fa ? "بازگشت" : "Roll Back"}
                description={
                  fa ? "نسخه آزمایشی حذف شود؟" : "Discard the staged version?"
                }
                run={() => decide(false)}
              />
            </>
          )}
        </motion.div>
      )}
      {data.rows.length === 0 ? (
        <p className="text-[#FDFDFD]/70">
          {fa
            ? "هنوز نتیجه‌ای از آزمون واقعی مسیر نرسیده است. این آزمون به حساب محدود و دو مقصد آزمایشی نیاز دارد."
            : "No path samples yet. Connect a capped probe account and two test destinations."}
        </p>
      ) : (
        <>
          <AppSelect
            className="max-w-60"
            value={network}
            onValueChange={setNetwork}
            options={[
              { value: "*", label: fa ? "همه شبکه‌ها" : "All Networks" },
              ...Array.from(new Set(data.rows.map((r) => r.network))).map(
                (n) => ({ label: n, value: n }),
              ),
            ]}
          />
          <div className="overflow-auto max-h-96">
            <table className="w-full whitespace-nowrap text-start">
              <thead className="sticky top-0 bg-[#161616]">
                <tr>
                  {(fa
                    ? [
                        "هاست",
                        "شبکه",
                        "نسخه",
                        "نمونه",
                        "۲۴ ساعت",
                        "۷ روز",
                        "اولین بایت",
                        "دریافت",
                        "ارسال",
                        "قطعی",
                        "بازیابی تقریبی",
                        "یک مقصد سالم",
                        "آخرین خطا",
                        "آخرین نمونه",
                      ]
                    : [
                        "Host",
                        "Network",
                        "Revision",
                        "Samples",
                        "24 Hours",
                        "7 Days",
                        "First Byte",
                        "Download",
                        "Upload",
                        "Outages",
                        "Est. Recovery",
                        "One Target Only",
                        "Last Error",
                        "Last Sample",
                      ]
                  ).map((h) => (
                    <th key={h} className="p-3 text-start">
                      {h}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {data.rows
                  .filter((r) => network === "*" || r.network === network)
                  .map((r) => (
                    <tr
                      key={r.host + r.network + r.revision}
                      className="border-b border-[#6E6E6E]/25"
                    >
                      {[
                        r.name ?? r.host.slice(0, 8),
                        r.network,
                        r.revision.slice(0, 8),
                        r.n,
                        number(r.day, "%"),
                        number(r.week, "%"),
                        number(r.ms, " ms"),
                        number(r.down, " Mbps", 125000),
                        number(r.up, " Mbps", 125000),
                        r.drops,
                        number(r.recovery, " s"),
                        r.partial,
                        r.error ?? "—",
                        new Date(r.latest * 1000).toLocaleString(
                          fa ? "fa-IR" : "en",
                        ),
                      ].map((cell, i) => (
                        <td key={i} className="p-3">
                          {cell}
                        </td>
                      ))}
                    </tr>
                  ))}
              </tbody>
            </table>
          </div>
          {data.pairs
            .filter((p) => network === "*" || p.network === network)
            .map((p, i) => (
              <p key={i}>
                {p.network} · {p.revision.slice(0, 8)} · {p.primary} →{" "}
                {p.backup} ·{" "}
                {fa
                  ? "موفقیت پشتیبان هنگام خرابی اصلی"
                  : "Backup Success During Primary Outage"}{" "}
                {number(p.rescued, "%")} ·{" "}
                {fa ? "خرابی هم‌زمان" : "Both Failed"} {p.both_failed}/{p.n}
              </p>
            ))}
        </>
      )}
    </Card>
  );
}

export function CoverageList({ rows }: { rows: Coverage[] }) {
  const fa = useI18n().locale === "fa";
  return (
    <div className="grid gap-2 sm:grid-cols-2 text-xs">
      {rows.map((r) => (
        <div key={r.format} className="p-3 bg-[#161616] rounded-lg space-y-1">
          <strong>
            {r.format.toUpperCase()} · {r.count}
          </strong>{" "}
          <Badge tone={r.pair ? "blue" : "orange"}>
            {r.pair
              ? fa
                ? "دو مسیر مستقل"
                : "Independent Pair"
              : fa
                ? "استقلال تأیید نشده"
                : "Pair Unverified"}
          </Badge>
          {r.excluded.length > 0 && (
            <p className="break-words">
              {fa ? "ناسازگار با قالب" : "Incompatible"} ·{" "}
              {r.excluded.join("، ")}
            </p>
          )}
        </div>
      ))}
    </div>
  );
}

export function ReviewHosts({
  catalog,
  close,
  completed,
  save,
}: {
  catalog: Catalog;
  close: () => void;
  completed: () => void;
  save: () => Promise<void>;
}) {
  const fa = useI18n().locale === "fa";
  const cache = useQueryClient();
  const auth = useQuery({ queryKey: ["auth-status"], queryFn: api.authStatus });
  const owner = auth.data?.admin?.role === "super_admin";
  const users = useQuery({
    queryKey: ["pilot-users"],
    queryFn: opsApi.listUsers,
    enabled: owner,
  });
  const [pilot, setPilot] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const review = useQuery({
    queryKey: ["host-review", catalog, pilot],
    queryFn: () =>
      apiFetch<{
        removed: number;
        degraded: number;
        formats: Coverage[] | null;
      }>("/hosts/review", {
        method: "POST",
        body: JSON.stringify({ catalog, users: pilot }),
      }),
    retry: false,
    gcTime: 0,
  });
  const submit = async (stage: boolean) => {
    setBusy(true);
    try {
      if (stage) {
        await apiFetch("/hosts/stage", {
          method: "POST",
          body: JSON.stringify({ catalog, users: pilot }),
        });
        await cache.invalidateQueries({ queryKey });
        await cache.invalidateQueries({ queryKey: ["host-preview"] });
        toast.success(
          fa
            ? "انتشار آزمایشی شروع شد. نتیجه در نمای کلی است."
            : "Pilot started. See Overview for results.",
        );
      } else await save();
      completed();
    } catch (e) {
      toast.error(String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog.Root
      open
      onOpenChange={(v) => {
        if (!v && !busy) close();
      }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop className="fixed inset-0 z-[120] bg-[#161616]/80" />
        <Dialog.Popup className="fixed z-[130] top-1/2 left-1/2 w-[min(94vw,40rem)] max-h-[90dvh] overflow-auto -translate-x-1/2 -translate-y-1/2 rounded-xl bg-[#242424] p-5 text-[#FDFDFD]">
          <motion.div
            initial={{ opacity: 0, scale: 0.97 }}
            animate={{ opacity: 1, scale: 1 }}
            className="space-y-4 text-sm"
          >
            <Dialog.Title className="font-semibold">
              {fa ? "بازبینی انتشار هاست‌ها" : "Review Host Changes"}
            </Dialog.Title>
            <Dialog.Description className="text-xs">
              {fa
                ? "اثر تغییر روی تخصیص‌ها بررسی می‌شود. پیش‌نمایش قالب‌ها برای اولین کاربر آزمایشی است."
                : "Impact uses configured assignments. Format preview uses the first pilot user."}
            </Dialog.Description>
            <InlineAlert message={review.error?.message ?? null} />
            {review.data && (
              <p
                className={
                  review.data.removed || review.data.degraded
                    ? "text-[#F08700]"
                    : ""
                }
              >
                {fa ? "از دست دادن آخرین هاست" : "Losing Last Host"} ·{" "}
                {review.data.removed} &nbsp;{" "}
                {fa ? "کاهش به کمتر از دو هاست" : "Below Two Hosts"} ·{" "}
                {review.data.degraded}
              </p>
            )}
            {owner && (
              <>
                <AppSelect
                  value=""
                  placeholder={fa ? "افزودن کاربر آزمایشی" : "Add Pilot User"}
                  options={(users.data ?? [])
                    .filter(
                      (u) =>
                        !pilot.includes(u.id) &&
                        ["active", "on_hold"].includes(u.status),
                    )
                    .map((u) => ({ value: u.id, label: u.username }))}
                  onValueChange={(v) => {
                    if (v && pilot.length < 50) setPilot((old) => [...old, v]);
                  }}
                />
                <div className="flex flex-wrap gap-1">
                  {pilot.map((id) => (
                    <Button
                      size="sm"
                      key={id}
                      variant="secondary"
                      onClick={() => setPilot(pilot.filter((p) => p !== id))}
                    >
                      {users.data?.find((u) => u.id === id)?.username} ×
                    </Button>
                  ))}
                </div>
                {review.data?.formats && (
                  <CoverageList rows={review.data.formats} />
                )}
              </>
            )}
            <div className="flex justify-end flex-wrap gap-2">
              <Button variant="ghost" disabled={busy} onClick={close}>
                {fa ? "انصراف" : "Cancel"}
              </Button>
              {owner && (
                <Button
                  variant="secondary"
                  disabled={!pilot.length || !review.data || busy}
                  onClick={() => void submit(true)}
                >
                  {fa ? "آزمون ۲۴ ساعته" : "24-Hour Pilot"}
                </Button>
              )}
              <Button
                disabled={!review.data || busy}
                onClick={() => void submit(false)}
              >
                {fa ? "انتشار برای همه" : "Publish To All"}
              </Button>
            </div>
          </motion.div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
