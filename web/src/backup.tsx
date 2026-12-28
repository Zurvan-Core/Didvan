import {
  Archive,
  CalendarClock,
  CloudUpload,
  Download,
  FileCheck,
  Globe,
  HardDrive,
  LockKeyhole,
  LogOut,
  RotateCcw,
  ShieldCheck,
  Upload,
} from "lucide-react";
import { AnimatePresence, motion, MotionConfig } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { EditorDrawer } from "@/components/ui/editor-drawer";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { Switch } from "@/components/ui/switch";
import { I18nProvider, useI18n } from "@/lib/i18n";
import { EASE_OUT } from "@/lib/motion";
import { formatBytes } from "@/lib/utils";
import "@/index.css";

type Status = {
  files: { file: string; created: number; bytes: number }[];
  source: boolean;
  remote: boolean;
  receiver: boolean;
  last_local: number | null;
  last_remote: number | null;
  last_check: number | null;
  next_run: number | null;
  error: string | null;
  interval_minutes: number;
  keep: number;
};
type Report = {
  status: string;
  users: number;
  ledgers: number;
  links: number;
  certificates: number;
  runtime_files: number;
  locked: number;
  journal: boolean;
  sha256: string;
  duration_ms: number;
  confirmation?: string;
  activate_on_restore?: boolean;
  activation_id?: string;
  ledger_targets?: Record<string, string>;
  staged_ledgers?: Record<string, { bytes: number; sha256: string }>;
  fetched_ledgers?: number;
  settlement_retries?: number;
};

function Backup() {
  const { locale, setLocale } = useI18n();
  const fa = locale === "fa";
  const bi = (en: string, persian: string) => (fa ? persian : en);
  const [token, setToken] = useState("");
  const [status, setStatus] = useState<Status>();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [review, setReview] = useState<{ file: string; report: Report }>();
  const [schedule, setSchedule] = useState<{ keep: string; interval: string; enabled: boolean }>();
  const fileInput = useRef<HTMLInputElement>(null);
  const date = (seconds: number | null) =>
    seconds
      ? new Date(seconds * 1000).toLocaleString(locale, { dateStyle: "medium", timeStyle: "short" })
      : "—";

  function reason(code: string) {
    const errors: Record<string, string> = {
      unauthorized: bi("Check the backup access token.", "توکن ورود پشتیبان را بررسی کنید."),
      busy: bi(
        "A backup operation is running. Try again shortly.",
        "عملیات دیگری در حال اجراست. کمی بعد دوباره تلاش کنید.",
      ),
      upload: bi(
        "Offsite upload failed. Check the receiver and resend.",
        "ارسال ناموفق بود. مقصد را بررسی و دوباره ارسال کنید.",
      ),
      readback: bi(
        "Could not verify the remote copy. Resend it.",
        "تطبیق نسخهٔ راه‌دور ناموفق بود. دوباره ارسال کنید.",
      ),
      ledger_inventory: bi(
        "Match every remote ledger ID to its node.",
        "شناسهٔ دفتر هر نود را با تنظیمات انتقال تطبیق دهید.",
      ),
      ledger_fetch: bi(
        "Check node connectivity and the reader certificate.",
        "ارتباط نودها و گواهی دریافت دفتر را بررسی کنید.",
      ),
      ledger_activation: bi(
        "Activation stopped. Check local permissions, stop the cores and reconcile usage before retrying.",
        "فعال‌سازی متوقف شد. مجوزهای نودها را بررسی کنید، هسته‌ها را متوقف و مصرف را تطبیق دهید.",
      ),
      ledger_journal: bi(
        "Automatic activation requires trusted revocation history.",
        "برای فعال‌سازی خودکار، سابقهٔ معتبر ابطال لازم است.",
      ),
      ledger_rollback_pending: bi(
        "Rollback is unconfirmed. Keep services stopped and inspect pending.json on every node.",
        "بازگشت همهٔ نودها تأیید نشد. سرویس‌ها را متوقف نگه دارید و pending.json هر نود را بررسی کنید.",
      ),
      ledger_release_pending: bi(
        "The restore folder exists. Keep traffic paused and reconcile activation receipts before startup.",
        "پوشهٔ بازیابی ساخته شد. پیش از بازکردن ترافیک، رسیدهای فعال‌سازی همهٔ نودها را تطبیق دهید.",
      ),
      ledger_delivery: bi(
        "Delivery failed. Check node connectivity and the writer certificate. Staged files can be reused on retry.",
        "تحویل کامل نشد. ارتباط نودها و گواهی ارسال را بررسی کنید. فایل‌های تحویل‌شده در تلاش بعدی قابل استفاده‌اند.",
      ),
      ledger_digest: bi(
        "Ledger checksum mismatch. Retry the backup.",
        "هش دفتر مطابقت ندارد. دوباره بکاپ بگیرید.",
      ),
      ledger: bi(
        "Check the ledger identity and pending policy changes.",
        "شناسهٔ دفتر و تغییرات تأییدنشدهٔ نود را بررسی کنید.",
      ),
      counter_mismatch: bi(
        "Usage differs across ledgers. Reconcile usage and retry.",
        "مصرف دفترها با پنل یکسان نیست. پس از تسویه دوباره تلاش کنید.",
      ),
      unsettled: bi("Wait for pending usage to settle.", "برای تسویهٔ مصرف معلق صبر کنید."),
      stale: bi(
        "The recovery plan changed. Review it again.",
        "شرایط بازیابی تغییر کرد. دوباره بررسی کنید.",
      ),
      target_exists: bi(
        "This restore folder already exists. Check it on the server.",
        "پوشهٔ بازیابی از قبل وجود دارد. آن را روی سرور بررسی کنید.",
      ),
      limit: bi("Archive exceeds the size limit.", "حجم بسته از سقف مجاز بیشتر است."),
      schedule: bi(
        "Check the interval and retention limits.",
        "فاصلهٔ زمانی و تعداد نسخه‌ها را بررسی کنید.",
      ),
      network: bi(
        "Cannot reach the backup service. Check the connection.",
        "اتصال به سرویس پشتیبان را بررسی کنید.",
      ),
    };
    return (
      errors[code] ??
      bi(
        "Operation failed. Check the package, keys and server storage.",
        "عملیات ناموفق بود. بسته، کلیدها و فضای سرور را بررسی کنید.",
      )
    );
  }

  async function api(path: string, method = "GET", data?: object) {
    const response = await fetch("/api/" + path, {
      method,
      headers: {
        Authorization: "Bearer " + token,
        "Content-Type": data instanceof File ? "application/octet-stream" : "application/json",
      },
      body: data instanceof File ? data : JSON.stringify(data),
      redirect: "error",
      cache: "no-store",
    });
    if (response.status === 401) throw new Error("unauthorized");
    if (!response.ok) throw new Error((await response.json()).error);
    return response;
  }

  async function perform(task?: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await task?.();
      setStatus(await (await api("status")).json());
    } catch (e) {
      const code = e instanceof TypeError ? "network" : (e as Error).message;
      if (code === "unauthorized") setStatus(undefined);
      else if (status) {
        try {
          setStatus(await (await api("status")).json());
        } catch {
          setStatus(undefined);
        }
      }
      setError(reason(code));
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => {
    if (!status || busy) return;
    const timer = window.setTimeout(() => {
      void perform();
    }, 30_000);
    return () => window.clearTimeout(timer);
  }, [status, busy]);

  function operate(file: string, op: string, confirmation?: string) {
    void perform(async () => {
      const response = await api("files/" + file + "/" + op, "POST", { confirmation });
      const report = await response.json();
      if (op !== "send") setReview({ file, report });
    });
  }

  const stats = status && [
    [bi("Last Local Copy", "آخرین نسخهٔ محلی"), date(status.last_local)],
    [bi("Last Verified Transfer", "آخرین ارسال تأییدشده"), date(status.last_remote)],
    [bi("Last Restore Check", "آخرین آزمون بازیابی"), date(status.last_check)],
    [
      bi("Next Backup", "نسخهٔ بعدی"),
      status.interval_minutes ? date(status.next_run) : bi("Manual", "دستی"),
    ],
  ];
  const report = review?.report;

  return (
    <main className="mx-auto max-w-6xl px-4 pb-14 md:px-8" aria-busy={busy}>
      <header className="flex items-center justify-between gap-3 border-b border-[#6E6E6E]/30 py-5">
        <div className="flex items-center gap-3">
          <img src="/logo.png" width="36" height="36" alt="" />
          <h1 className="text-lg font-semibold">{bi("Didvan Backup", "پشتیبان دیدوان")}</h1>
        </div>
        <div className="flex items-center gap-1">
          <Button size="sm" variant="ghost" onClick={() => setLocale(fa ? "en" : "fa")}>
            <Globe size={16} />
            {fa ? "English" : "فارسی"}
          </Button>
          {status && (
            <Button
              variant="ghost"
              size="icon"
              disabled={busy}
              aria-label={bi("Sign Out", "خروج")}
              onClick={() => {
                setStatus(undefined);
                setToken("");
                setReview(undefined);
                setSchedule(undefined);
                setError(null);
              }}
            >
              <LogOut size={17} />
            </Button>
          )}
        </div>
      </header>
      <AnimatePresence mode="wait">
        {!status ? (
          <motion.div
            key="login"
            initial={{ opacity: 0, y: 8 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0 }}
            transition={{ ease: EASE_OUT }}
            className="mx-auto mt-[14vh] max-w-sm"
          >
            <Card className="space-y-5 p-7">
              <div className="grid size-11 place-items-center rounded-xl bg-[#007BB5]">
                <LockKeyhole size={23} />
              </div>
              <h2 className="text-xl font-semibold">
                {bi("Sign In to Backups", "ورود به پنل پشتیبان")}
              </h2>
              <form
                className="space-y-4"
                onSubmit={(event) => {
                  event.preventDefault();
                  void perform();
                }}
              >
                <label className="block space-y-2 text-sm">
                  <span>{bi("Backup Access Token", "توکن ورود پشتیبان")}</span>
                  <Input
                    type="password"
                    dir="ltr"
                    autoComplete="off"
                    value={token}
                    required
                    onChange={(event) => setToken(event.target.value)}
                  />
                </label>
                <InlineAlert message={error} />
                <Button className="w-full" type="submit" disabled={busy}>
                  {bi("Sign In", "ورود")}
                </Button>
              </form>
            </Card>
          </motion.div>
        ) : (
          <motion.section
            key="library"
            initial={{ opacity: 0, y: 8 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0 }}
            transition={{ ease: EASE_OUT }}
            className="space-y-5 pt-8"
          >
            <div className="flex flex-wrap items-center justify-between gap-4">
              <div className="flex items-center gap-3">
                <h2 className="text-xl font-semibold">
                  {bi("Recovery Points", "نسخه‌های پشتیبان")}
                </h2>
                <Badge tone="grey">{status.files.length.toLocaleString(locale)}</Badge>
              </div>
              <div className="flex flex-wrap gap-2">
                <Button
                  disabled={busy}
                  variant="secondary"
                  size="sm"
                  onClick={() =>
                    setSchedule({
                      keep: String(status.keep),
                      interval: String(status.interval_minutes || 60),
                      enabled: !!status.interval_minutes,
                    })
                  }
                >
                  <CalendarClock size={16} />
                  {bi("Schedule", "زمان‌بندی")}
                </Button>
                <input
                  ref={fileInput}
                  hidden
                  type="file"
                  accept=".gzb"
                  onChange={(event) => {
                    const file = event.target.files?.[0];
                    event.target.value = "";
                    if (file)
                      void perform(async () => {
                        const result = await (await api("import", "PUT", file)).json();
                        setReview({ file: result.file, report: result });
                      });
                  }}
                />
                <Button
                  disabled={busy}
                  variant="secondary"
                  size="sm"
                  onClick={() => fileInput.current?.click()}
                >
                  <Upload size={15} />
                  {bi("Import", "ورود فایل")}
                </Button>
                {status.source && (
                  <Button
                    disabled={busy}
                    size="sm"
                    onClick={() =>
                      void perform(async () => {
                        const result = await (await api("create", "POST", {})).json();
                        setReview({ file: result.file, report: result });
                      })
                    }
                  >
                    <Archive size={16} />
                    {bi("Back Up Now", "بکاپ فوری")}
                  </Button>
                )}
              </div>
            </div>
            <dl className="grid grid-cols-2 gap-5 rounded-xl bg-[#161616] p-5 md:grid-cols-4">
              {stats?.map(([label, value]) => (
                <div key={label} className="space-y-2">
                  <dt className="text-xs text-[#FDFDFD]/65">{label}</dt>
                  <dd className="text-sm tabular-nums">{value}</dd>
                </div>
              ))}
            </dl>
            <InlineAlert
              message={error || (status.error && reason(status.error))}
              onDismiss={error ? () => setError(null) : undefined}
            />
            <div
              role="status"
              className="flex flex-wrap items-center gap-2 text-xs text-[#FDFDFD]/70"
            >
              <ShieldCheck size={16} className="text-[#007BB5]" />
              {busy
                ? bi("Working…", "در حال اجرا…")
                : bi("Encrypted Archives", "بسته‌های رمزگذاری‌شده")}
              {status.receiver && (
                <Badge tone="blue">{bi("Receiver Enabled", "دریافت فعال")}</Badge>
              )}
              {status.remote && (
                <Badge tone="blue">{bi("Remote Configured", "مقصد تنظیم شده")}</Badge>
              )}
            </div>
            <Card className="divide-y divide-[#6E6E6E]/30">
              {status.files.length === 0 && (
                <div className="p-10 text-center text-sm text-[#FDFDFD]/70">
                  {bi(
                    "Create or import a backup to start.",
                    "یک نسخه بسازید یا فایل پشتیبان را وارد کنید.",
                  )}
                </div>
              )}
              {status.files.map((item) => (
                <div
                  key={item.file}
                  className="flex flex-wrap items-center justify-between gap-4 p-4"
                >
                  <div className="flex min-w-0 items-center gap-3">
                    <HardDrive size={19} className="shrink-0 text-[#FDFDFD]/65" />
                    <div className="min-w-0 space-y-1">
                      <div className="flex flex-wrap gap-2 text-sm">
                        {date(item.created / 1000)}
                        <span dir="ltr" className="text-[#FDFDFD]/65">
                          {formatBytes(item.bytes)}
                        </span>
                      </div>
                      <div
                        dir="ltr"
                        className="truncate font-mono text-xs text-[#FDFDFD]/60"
                        title={item.file}
                      >
                        {item.file}
                      </div>
                    </div>
                  </div>
                  <div className="flex flex-wrap items-center gap-1">
                    <Button
                      disabled={busy}
                      variant="ghost"
                      size="sm"
                      onClick={() => operate(item.file, "verify")}
                    >
                      <FileCheck size={16} />
                      {bi("Verify", "آزمون")}
                    </Button>
                    {status.remote && (
                      <Button
                        disabled={busy}
                        variant="ghost"
                        size="sm"
                        onClick={() => operate(item.file, "send")}
                      >
                        <CloudUpload size={16} />
                        {bi("Send", "ارسال")}
                      </Button>
                    )}
                    <Button
                      disabled={busy}
                      variant="ghost"
                      size="icon"
                      aria-label={bi("Download", "دانلود")}
                      onClick={() =>
                        void perform(async () => {
                          const url = URL.createObjectURL(
                            await (await api("files/" + item.file)).blob(),
                          );
                          const a = document.createElement("a");
                          a.href = url;
                          a.download = item.file;
                          a.click();
                          setTimeout(() => URL.revokeObjectURL(url), 2000);
                        })
                      }
                    >
                      <Download size={16} />
                    </Button>
                    <Button
                      disabled={busy}
                      variant="secondary"
                      size="sm"
                      onClick={() => operate(item.file, "plan")}
                    >
                      <RotateCcw size={15} />
                      {bi("Restore", "بازیابی")}
                    </Button>
                  </div>
                </div>
              ))}
            </Card>
          </motion.section>
        )}
      </AnimatePresence>
      <EditorDrawer
        open={!!schedule}
        title={bi("Schedule & Retention", "زمان‌بندی و نگهداری")}
        onClose={() => setSchedule(undefined)}
      >
        {schedule && (
          <form
            className="space-y-5"
            onSubmit={(event) => {
              event.preventDefault();
              void perform(async () => {
                await api("schedule", "PUT", {
                  keep: Number(schedule.keep),
                  interval_minutes: schedule.enabled ? Number(schedule.interval) : 0,
                });
                setSchedule(undefined);
              });
            }}
          >
            {status?.source && (
              <label className="flex items-center justify-between gap-3">
                {bi("Automatic Backups", "بکاپ خودکار")}
                <Switch
                  checked={schedule.enabled}
                  onCheckedChange={(enabled) => setSchedule({ ...schedule, enabled })}
                />
              </label>
            )}
            {schedule.enabled && (
              <label className="block space-y-2">
                <span>{bi("Interval in Minutes", "فاصله به دقیقه")}</span>
                <Input
                  dir="ltr"
                  type="number"
                  min={1}
                  max={525600}
                  required
                  value={schedule.interval}
                  onChange={(e) => setSchedule({ ...schedule, interval: e.target.value })}
                />
              </label>
            )}
            <label className="block space-y-2">
              <span>
                {bi("Copies to Keep Per Source", "تعداد نسخه‌های محلی و دریافتی به‌صورت جداگانه")}
              </span>
              <Input
                dir="ltr"
                type="number"
                min={1}
                max={1000}
                required
                value={schedule.keep}
                onChange={(e) => setSchedule({ ...schedule, keep: e.target.value })}
              />
            </label>
            <p className="text-sm text-[#FDFDFD]/65">
              {bi(
                "After a successful backup, older copies above the limit are deleted.",
                "پس از موفقیت بکاپ، نسخه‌های قدیمی‌تر از سقف تعیین‌شده حذف می‌شوند.",
              )}
            </p>
            <InlineAlert message={error} />
            <Button type="submit" disabled={busy}>
              {bi("Save Schedule", "ذخیرهٔ زمان‌بندی")}
            </Button>
          </form>
        )}
      </EditorDrawer>
      <EditorDrawer
        open={!!review}
        title={
          report?.status === "planned"
            ? bi("Review Restore", "بررسی بازیابی")
            : report?.status === "verified"
              ? bi("Restored to New Folder", "بازیابی در پوشهٔ تازه انجام شد")
              : bi("Backup Verified", "نسخه بررسی شد")
        }
        onClose={() => setReview(undefined)}
      >
        {report && review && (
          <div className="space-y-5">
            <div dir="ltr" className="break-all font-mono text-xs">
              {review.file}
            </div>
            <dl className="space-y-3">
              {[
                [bi("Accounts", "حساب‌ها"), report.users],
                [bi("Node Ledgers", "دفترهای نود"), report.ledgers],
                ...(report.fetched_ledgers
                  ? [[bi("Fetched via mTLS", "دریافت از طریق mTLS"), report.fetched_ledgers]]
                  : []),
                ...(report.settlement_retries
                  ? [[bi("Settlement Retries", "تلاش مجدد برای تسویه"), report.settlement_retries]]
                  : []),
                [bi("Certificates", "گواهی‌ها"), report.certificates],
                [bi("Configuration Files", "فایل‌های نصب"), report.runtime_files],
                [
                  bi("Previous Links Before Recovery", "پیوندهای قبلی پیش از بازیابی"),
                  report.links,
                ],
                [bi("Accounts Locked on Restore", "حساب‌های مسدود در بازیابی"), report.locked],
                [bi("Check Time (ms)", "زمان بررسی به میلی‌ثانیه"), report.duration_ms],
              ].map(([label, n]) => (
                <div className="flex justify-between gap-3 text-sm" key={label}>
                  <dt>{label}</dt>
                  <dd>{n.toLocaleString(locale)}</dd>
                </div>
              ))}
            </dl>
            <div className="space-y-1 text-xs text-[#FDFDFD]/65">
              <span>SHA-256</span>
              <p className="break-all font-mono" dir="ltr">
                {report.sha256}
              </p>
            </div>
            {report.ledger_targets && (
              <section className="space-y-3">
                <h3 className="text-sm font-semibold">
                  {report.staged_ledgers
                    ? bi("Ledger Receipts", "رسید دفترهای نود")
                    : bi("Ledger Destinations", "مقصد دفترهای نود")}
                </h3>
                <p className="text-sm leading-6">
                  {report.activation_id
                    ? bi(
                        "Ledger files replaced. Verify node heartbeats and usage before reopening traffic.",
                        "دفترها جایگزین شدند. پیش از بازکردن ترافیک، ارتباط نودها و مصرف را بررسی کنید.",
                      )
                    : report.activate_on_restore
                      ? bi(
                          "Stop the agents and cores first. Confirmation replaces the active ledger on every listed node over mTLS and retains a rollback copy.",
                          "ابتدا عامل و هستهٔ نودها را متوقف کنید. با تأیید، دفتر فعال هر نود فهرست‌شده از طریق mTLS جایگزین و نسخهٔ قبلی برای بازگشت نگهداری می‌شود.",
                        )
                      : report.staged_ledgers
                        ? bi(
                            "Check the files in each node’s incoming folder before activation.",
                            "پیش از فعال‌سازی، فایل‌ها را در پوشهٔ ورودی هر نود بررسی کنید.",
                          )
                        : bi(
                            "Confirmation sends a separate file to each node over mTLS. Active ledgers stay in place.",
                            "با تأیید، فایل هر نود از طریق mTLS به پوشهٔ ورودی آن فرستاده می‌شود. دفتر فعال تغییر نمی‌کند.",
                          )}
                </p>
                {report.activation_id && (
                  <p className="break-all font-mono text-xs" dir="ltr">
                    {report.activation_id}
                  </p>
                )}
                {Object.entries(report.ledger_targets).map(([id, url]) => {
                  const receipt = report.staged_ledgers?.[id];
                  return (
                    <div className="space-y-1 break-all font-mono text-xs" dir="ltr" key={id}>
                      <div className="flex items-center justify-between gap-2">
                        <span>{new URL(url).host}</span>
                        {receipt && <span>{formatBytes(receipt.bytes)}</span>}
                      </div>
                      <p className="text-[#FDFDFD]/65">{id}</p>
                      {receipt && (
                        <p>
                          {receipt.sha256}
                          {report.activation_id ? "" : ".db"}
                        </p>
                      )}
                    </div>
                  );
                })}
              </section>
            )}
            <InlineAlert
              message={
                report.journal
                  ? null
                  : bi(
                      "No trusted revocation history. All accounts will be disabled and tokens replaced.",
                      "سابقهٔ معتبر ابطال در دسترس نیست. همهٔ حساب‌ها غیرفعال و توکن‌ها تعویض می‌شوند.",
                    )
              }
            />
            <InlineAlert message={error} />
            {report.status === "planned" && (
              <>
                <p className="text-sm leading-6">
                  {bi(
                    "Recovery writes to a new folder. The running panel remains unchanged.",
                    "بازیابی در پوشه‌ای تازه انجام می‌شود. پنل در حال اجرا تغییری نمی‌کند.",
                  )}
                </p>
                <Button
                  disabled={busy}
                  onClick={() => operate(review.file, "restore", report.confirmation)}
                >
                  {bi("Confirm Restore", "تأیید بازیابی")}
                </Button>
              </>
            )}
            {report.status === "verified" && (
              <div className="space-y-2 text-sm">
                <p>
                  {bi(
                    "Folder under the configured restore root",
                    "پوشه در مسیر تعیین‌شدهٔ بازیابی",
                  )}
                </p>
                <p dir="ltr" className="break-all font-mono">
                  {review.file.slice(0, -4)}
                </p>
              </div>
            )}
          </div>
        )}
      </EditorDrawer>
    </main>
  );
}

const root = document.getElementById("root");
if (root)
  createRoot(root).render(
    <MotionConfig reducedMotion="user">
      <I18nProvider>
        <Backup />
      </I18nProvider>
    </MotionConfig>,
  );
