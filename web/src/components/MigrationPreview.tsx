import { MigrationTrial } from "./MigrationTrial";
import { Download, FileSearch } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { Badge, Button, Card, InlineAlert } from "@/components/ui/primitives";
import { useI18n } from "@/lib/i18n";
import type { Report } from "@/lib/migration/preview";
import { EASE_OUT } from "@/lib/motion";

const errors: Record<string, string> = {
  wal: "Use a consistent standalone SQLite export without WAL mode.",
  limit: "The file exceeds 16 MiB or 25,000 rows.",
  archive: "Use one database or export per archive. Check the archive and its size.",
  unsupported: "Unrecognized source or unsupported backup structure.",
  invalid: "Cannot read this backup. Check that the file is complete.",
  context: "Open this panel over HTTPS or localhost for local inspection.",
  timeout: "Inspection timed out. Try a smaller export.",
};

const reasons: Record<string, string> = {
  collision: "Conflicting ID or name",
  identical: "Identical record",
  identity: "Invalid ID or name",
  owner: "Missing or conflicting owner",
  traffic: "Invalid quota or usage",
  expiry: "Invalid expiry date",
  status: "Unsupported account status",
  reset: "Reset schedule needs review",
  endpoint: "Invalid node address or port",
  source: "Unconfirmed source",
  revocation: "Subscription revocation needs review",
  settings: "Missing or invalid proxy settings",
};

const tables: Record<string, string> = {
  users: "Users",
  admins: "Admins",
  nodes: "Nodes",
  groups: "Groups",
  hosts: "Hosts",
  inbounds: "Inbounds",
  users_groups_association: "User Memberships",
  inbounds_groups_association: "Inbound Memberships",
  unrecognized: "Unrecognized Tables",
  core_configs: "Core Profiles",
  user_hwids: "Device IDs",
  next_plans: "Next Plans",
  user_usage_logs: "Usage History",
  alembic_version: "Schema Revision",
};

function download(report: Report) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([JSON.stringify(report, null, 2)], { type: "application/json" }));
  link.download = "preview-" + report.fileSha256.slice(0, 12) + ".json";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

function Findings({ report }: { report: Report }) {
  const { t, locale } = useI18n();
  const number = (value: number) => value.toLocaleString(locale);
  const names = (keys: string[]) => keys.map((k) => t(tables[k])).join(locale === "fa" ? "، " : ", ") || "—";
  const source = {
    declared: "PasarGuard (declared)",
    compatible: "PasarGuard (inferred)",
    unconfirmed: "Unconfirmed source",
  };
  const buckets = {
    candidate: "Candidates",
    duplicate: "Duplicates",
    conflict: "Conflicts",
    rejected: "Rejected",
  };
  return (
    <motion.div
      initial={{ opacity: 0, y: 4 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.18, ease: EASE_OUT }}
      className="space-y-3 text-xs"
    >
      <div className="flex flex-wrap items-center gap-2">
        <Badge tone={report.panel === "unconfirmed" ? "grey" : "blue"}>{t(source[report.panel])}</Badge>
        <span dir="ltr">{[...new Set([report.format, report.payload])].join(" / ").toUpperCase()}</span>
        <span>
          {t("Database Engine")} · {report.engine === "unknown" ? t("Unknown") : report.engine}
        </span>
        <span>
          {t("Schema Revision")} · {report.schema ?? t("Unknown")}
        </span>
      </div>
      <div className="grid gap-3 lg:grid-cols-3">
        {(["users", "admins", "nodes"] as const).map((key) => {
          const group = report[key];
          return (
            <div key={key} className="space-y-2 rounded-lg bg-[#161616] p-3">
              <div className="flex justify-between font-medium">
                <span>{t(tables[key])}</span>
                <span>{group ? number(group.total) : t("Table Missing")}</span>
              </div>
              {group && (
                <>
                  <dl className="grid grid-cols-2 gap-2 text-[#FDFDFD]/80">
                    {(Object.keys(buckets) as (keyof typeof buckets)[]).map((k) => (
                      <div className="flex justify-between gap-1" key={k}>
                        <dt>{t(buckets[k])}</dt>
                        <dd className="tabular-nums">{number(group[k])}</dd>
                      </div>
                    ))}
                  </dl>
                  {key === "users" && (
                    <p>
                      {t("Disabled at Source")} · {number(group.disabled)}
                    </p>
                  )}
                  {group.issues.slice(0, 4).map((issue) => (
                    <p key={issue.row} className="text-[#F08700]">
                      {t("Row")} {number(issue.row)} · {t(reasons[issue.reason])}
                    </p>
                  ))}
                  {group.issues.length > 4 && <p>{t("Download the report for all rows with issues.")}</p>}
                </>
              )}
            </div>
          );
        })}
      </div>
      {Object.values(report.other).some((group) => group.total) && (
        <p className="leading-5 text-[#F08700]">
          {t("Rejected without a mapping")} ·{" "}
          {Object.entries(report.other)
            .filter(([, group]) => group.total)
            .map(([name, group]) => t(tables[name]) + " (" + number(group.total) + ")")
            .join(locale === "fa" ? "، " : ", ")}
        </p>
      )}
      <p>
        {t("Detected Tables")} · {names(report.present)}
      </p>
      <p>
        {t("Missing Tables")} · {names(report.missing)}
      </p>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="break-all font-mono text-[11px] text-[#FDFDFD]/70" dir="ltr">
          {report.rules} · SHA-256 {report.fileSha256}
        </span>
        <Button size="sm" variant="secondary" onClick={() => download(report)}>
          <Download className="size-4" />
          {t("Download Report")}
        </Button>
      </div>
    </motion.div>
  );
}

type Result = { file?: File; report?: Report; error?: string; busy?: boolean };

export function MigrationPreview() {
  const { t } = useI18n();
  const input = useRef<HTMLInputElement>(null);
  const stop = useRef<(() => void) | null>(null);
  const [state, setState] = useState<Result>({});
  useEffect(() => () => stop.current?.(), []);

  function inspect(file: File) {
    stop.current?.();
    setState({ busy: true });
    try {
      const worker = new Worker(new URL("../lib/migration/preview.worker.ts", import.meta.url), {
        type: "module",
      });
      const timer = window.setTimeout(() => finish({ error: "timeout" }), 15000);
      function cancel() {
        clearTimeout(timer);
        worker.terminate();
        stop.current = null;
      }
      function finish(result: Result) {
        if (stop.current !== cancel) return;
        cancel();
        setState(result.report ? { ...result, file } : result);
      }
      stop.current = cancel;
      worker.onmessage = (event: MessageEvent<Result>) => finish(event.data);
      worker.onerror = () => finish({ error: "invalid" });
      worker.postMessage(file);
    } catch {
      stop.current?.();
      setState({ error: "invalid" });
    }
  }

  return (
    <Card className="space-y-4 p-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="space-y-2">
          <h2 className="flex items-center gap-2 text-sm font-medium">
            <FileSearch className="size-4 text-[#007BB5]" strokeWidth={1.75} />
            {t("PasarGuard Migration Preview")}
          </h2>
          <p className="text-xs leading-5 text-[#FDFDFD]/80">
            {t("This browser checks the file locally. No upload, approval or import takes place.")}
          </p>
          <p className="w-fit font-mono text-[11px] text-[#FDFDFD]/70" dir="ltr">
            ZIP · TAR.GZ · SQL · DB · JSON · 16 MiB
          </p>
        </div>
        <input
          ref={input}
          hidden
          type="file"
          accept=".zip,.tar.gz,.sql,.db,.json"
          onChange={(event) => {
            const file = event.target.files?.[0];
            event.target.value = "";
            if (file) inspect(file);
          }}
        />
        <Button onClick={() => input.current?.click()}>{t("Select Backup")}</Button>
      </div>
      <div className="space-y-4" aria-live="polite">
        {state.busy && <p className="text-xs">{t("Inspecting backup…")}</p>}
        <InlineAlert message={state.error ? t(errors[state.error] ?? errors.invalid) : null} />
        {state.report && <Findings report={state.report} />}
        {state.report && state.file && <MigrationTrial key={state.report.fileSha256} file={state.file} report={state.report} />}
      </div>
    </Card>
  );
}
