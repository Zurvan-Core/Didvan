import { useEffect, useRef, useState } from "react";
import { Database, Download, Pause, Play, RotateCcw } from "lucide-react";
import { motion } from "motion/react";
import { Button, InlineAlert } from "@/components/ui/primitives";
import { useI18n } from "@/lib/i18n";
import { formatBytes } from "@/lib/utils";
import { EASE_OUT } from "@/lib/motion";
import type { Trial } from "@/lib/migration/trial";
import type { Report } from "@/lib/migration/preview";

type Plan = Trial["plan"];
type Progress = ReturnType<Trial["step"]>;
type Reply = { plan?: Plan; progress?: Progress; rolledBack?: boolean; error?: string };
type Phase =
  | "idle"
  | "preparing"
  | "ready"
  | "running"
  | "paused"
  | "pausing"
  | "reverting"
  | "reverted"
  | "done"
  | "failed";
const errors: Record<string, string> = {
  stale: "The file or rules changed. Select the backup again.",
  mismatch: "Verification failed. The trial database was discarded.",
  write: "The batch failed. The trial database was discarded.",
  empty: "No eligible rows for a trial.",
  invalid: "Cannot prepare this backup for a trial.",
  timeout: "Trial timed out. The temporary database was discarded.",
};

function saveResult(plan: Plan, progress: Progress | null, rolledBack: boolean) {
  const blob = new Blob(
    [JSON.stringify({ ...plan, progress, rolledBack, target: "temporary SQLite" }, null, 2)],
    { type: "application/json" },
  );
  const link = document.createElement("a");
  link.href = URL.createObjectURL(blob);
  link.download = (progress ? "trial-" : "mapping-") + plan.fileSha256.slice(0, 12) + ".json";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

export function MigrationTrial({ file, report }: { file: File; report: Report }) {
  const { t, locale } = useI18n();
  const [phase, setPhase] = useState<Phase>("idle");
  const [plan, setPlan] = useState<Plan>();
  const [progress, setProgress] = useState<Progress>();
  const [error, setError] = useState<string>();
  const worker = useRef<Worker | null>(null);
  const timer = useRef<number>(0);
  const pause = useRef(false);
  const count = (n: number) => n.toLocaleString(locale);
  const labels = {
    admins: "Admins",
    nodes: "Nodes",
    groups: "Groups",
    users: "Users",
    memberships: "User Memberships",
  };

  function close() {
    window.clearTimeout(timer.current);
    worker.current?.terminate();
    worker.current = null;
  }
  useEffect(() => close, []);
  function fail(code: string) {
    close();
    setError(code);
    setPhase("failed");
    setPlan(undefined);
    setProgress(undefined);
  }
  function send(action: "prepare" | "step" | "rollback") {
    timer.current = window.setTimeout(() => fail("timeout"), 30000);
    worker.current?.postMessage(
      action === "prepare"
        ? { action, file, fileSha256: report.fileSha256, rules: report.rules }
        : { action },
    );
  }
  function prepare() {
    close();
    setPhase("preparing");
    setError(undefined);
    try {
      const current = new Worker(new URL("../lib/migration/trial.worker.ts", import.meta.url), {
        type: "module",
      });
      worker.current = current;
      current.onerror = () => {
        if (current === worker.current) fail("invalid");
      };
      current.onmessage = ({ data }: MessageEvent<Reply>) => {
        if (current !== worker.current) return;
        window.clearTimeout(timer.current);
        if (data.error) return fail(data.error);
        if (data.plan) {
          setPlan(data.plan);
          setPhase("ready");
          return;
        }
        if (!data.progress) return fail("invalid");
        setProgress(data.progress);
        if (data.rolledBack) setPhase("reverted");
        else if (data.progress.verified) setPhase("done");
        else if (pause.current) setPhase("paused");
        else send("step");
      };
      send("prepare");
    } catch {
      fail("invalid");
    }
  }
  function run() {
    pause.current = false;
    setPhase("running");
    send("step");
  }
  if (report.panel === "unconfirmed") return null;
  return (
    <div className="space-y-3 border-t border-[#6E6E6E]/25 pt-4 text-xs leading-5" aria-live="polite">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h3 className="flex items-center gap-2 text-sm font-medium">
          <Database className="size-4 text-[#007BB5]" />
          {t("Trial Migration to Didvan")}
        </h3>
        {(phase === "idle" || phase === "failed") && (
          <Button size="sm" onClick={prepare}>
            {t("Review Mapping")}
          </Button>
        )}
      </div>
      <InlineAlert message={error ? t(errors[error] ?? errors.invalid) : null} />
      {phase === "preparing" && <p>{t("Preparing temporary SQLite database…")}</p>}
      {plan && (
        <motion.div
          initial={{ opacity: 0, y: 4 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.18, ease: EASE_OUT }}
          className="space-y-3"
        >
          <p>
            {t(
              "Temporary SQLite only. Accounts stay disabled and nodes stay offline. Closing this page discards the trial.",
            )}
          </p>
          <div className="flex flex-wrap gap-x-5 gap-y-1 rounded-lg bg-[#161616] p-3">
            {(Object.keys(labels) as (keyof typeof labels)[]).map((k) => (
              <span key={k}>
                {t(labels[k])} · {count(plan.rows[k])}
              </span>
            ))}
            <span className="text-[#F08700]">
              {t("Excluded Rows")} · {count(plan.excluded)}
            </span>
          </div>
          <p>
            {t(
              "The trial also checks group membership. Credentials, access grants, device IDs and future plans are excluded.",
            )}
          </p>
          <p className="text-[#FDFDFD]/75">
            {t("Estimated Size")} · <bdi>{formatBytes(plan.estimatedBytes)}</bdi> · {t("Live Downtime")} ·{" "}
            {count(0)} {t("seconds")} · {t("Rollback to Empty Database")} · <bdi>{plan.rules}</bdi>
          </p>
          <p className="font-medium tabular-nums">
            {t("Rows Written")} · {count(progress?.written ?? 0)} / {count(plan.total)}
            {phase === "done" && " · " + t("Trial Verified")}
            {phase === "paused" && " · " + t("Paused")}
            {phase === "reverted" && " · " + t("Rollback Verified")}
            {phase === "reverting" && " · " + t("Rolling back…")}
          </p>
          {phase === "done" && progress?.checks && (
            <p className="tabular-nums">
              {t("Owners Matched")} · {count(Number(progress.checks.owners))} · {t("Balances Matched")} ·{" "}
              {count(Number(progress.checks.balances))} · {t("Active Grants")} ·{" "}
              {count(Number(progress.checks.activeGrants))}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            {["ready", "paused", "reverted"].includes(phase) && (
              <Button size="sm" onClick={run}>
                <Play className="size-4" />
                {phase === "paused" ? t("Resume Trial") : t("Confirm Trial")}
              </Button>
            )}
            {phase === "ready" && (
              <Button size="sm" variant="ghost" onClick={() => saveResult(plan, null, false)}>
                <Download className="size-4" />
                {t("Download Mapping")}
              </Button>
            )}
            {["running", "pausing"].includes(phase) && (
              <Button
                size="sm"
                variant="secondary"
                disabled={phase === "pausing"}
                onClick={() => {
                  pause.current = true;
                  setPhase("pausing");
                }}
              >
                <Pause className="size-4" />
                {t("Pause Trial")}
              </Button>
            )}
            {["paused", "done"].includes(phase) && (
              <Button
                size="sm"
                variant="secondary"
                onClick={() => {
                  setPhase("reverting");
                  send("rollback");
                }}
              >
                <RotateCcw className="size-4" />
                {t("Roll Back Trial")}
              </Button>
            )}
            {progress && ["done", "paused", "reverted"].includes(phase) && (
              <Button
                size="sm"
                variant="ghost"
                onClick={() => saveResult(plan, progress, phase === "reverted")}
              >
                <Download className="size-4" />
                {t("Download Trial Report")}
              </Button>
            )}
          </div>
        </motion.div>
      )}
    </div>
  );
}
