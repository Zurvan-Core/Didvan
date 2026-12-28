import { MigrationPreview } from "@/components/MigrationPreview";
import { useI18n } from "@/lib/i18n";
import { useQuery } from "@tanstack/react-query";
import { Archive, Clock, Cpu, Download, ExternalLink, RotateCcw, Save, Upload } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type ChangeEvent, type FormEvent } from "react";
import { toast } from "sonner";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { getBasePath, systemApi } from "@/lib/api";
import { EASE_OUT, SPRING_RAIL, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
import { formatBytes, formatLabel } from "@/lib/utils";

type SysTab = "backup" | "version";

function LegacySubscriptions() {
  const { t, locale } = useI18n();
  const { data, isError } = useQuery({
    queryKey: ["legacy-subscriptions"],
    queryFn: systemApi.legacySubscriptions,
    refetchInterval: 60_000,
    retry: false,
  });
  if (isError) return <InlineAlert message={t("Could not check previous subscription links.")} />;
  if (!data || (!data.enabled && !data.remaining && !data.downloads)) return null;
  return (
    <Card className="space-y-3 p-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-sm font-medium">{t("Previous subscription links")}</h3>
        <Badge tone={data.enabled ? "blue" : "grey"}>{t(data.enabled ? "Enabled" : "Disabled")}</Badge>
      </div>
      <dl className="grid gap-3 text-sm sm:grid-cols-2 lg:grid-cols-4">
        {[
          [t("Accounts still mapped"), data.remaining.toLocaleString(locale)],
          [t("Accounts using old links in 30 days"), data.users_30d.toLocaleString(locale)],
          [t("Successful downloads"), data.downloads.toLocaleString(locale)],
          [t("Last successful download"), data.last_used_at ? new Date(data.last_used_at * 1000).toLocaleString(locale) : "—"],
        ].map(([label, value]) => (
          <div key={label} className="space-y-1">
            <dt className="text-xs text-[#FDFDFD]/60">{label}</dt>
            <dd className="tabular-nums">{value}</dd>
          </div>
        ))}
      </dl>
    </Card>
  );
}

export function SystemPage() {
  const { t } = useI18n();
  const [tab, setTab] = useState<SysTab>("backup");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const { data: backups, refetch: refetchBackups } = useQuery({
    queryKey: ["backups"],
    queryFn: systemApi.listBackups,
  });
  const { data: schedule, refetch: refetchSchedule } = useQuery({
    queryKey: ["backup-schedule"],
    queryFn: systemApi.getBackupSchedule,
  });
  const { data: version } = useQuery({
    queryKey: ["sys-version"],
    queryFn: systemApi.version,
  });

  const [schedEnabled, setSchedEnabled] = useState(false);
  const [intervalHours, setIntervalHours] = useState("24");
  const [retentionCount, setRetentionCount] = useState("14");
  const [localDir, setLocalDir] = useState("./backups");
  const [s3Endpoint, setS3Endpoint] = useState("");
  const [s3Bucket, setS3Bucket] = useState("");
  const [s3AccessKey, setS3AccessKey] = useState("");
  const [s3SecretKey, setS3SecretKey] = useState("");
  const [savingSched, setSavingSched] = useState(false);

  const [restorePayload, setRestorePayload] = useState("");
  const [restoring, setRestoring] = useState(false);

  const [sourcePanel, setSourcePanel] = useState("marzban");
  const [migratePayload, setMigratePayload] = useState("");

  useEffect(() => {
    if (!schedule) return;
    setSchedEnabled(schedule.enabled);
    setIntervalHours(String(schedule.interval_hours));
    setRetentionCount(String(schedule.retention_count));
    setLocalDir(schedule.local_dir);
    setS3Endpoint(schedule.s3_endpoint);
    setS3Bucket(schedule.s3_bucket);
  }, [schedule]);

  const handleCreateBackup = async () => {
    setErrorMsg(null);
    try {
      const res = await systemApi.createBackup();
      const blob = new Blob([res.encrypted_payload], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = res.snapshot.filename;
      a.click();
      URL.revokeObjectURL(url);
      toast.success(t("Encrypted backup {filename} downloaded", { filename: res.snapshot.filename }));
      void refetchBackups();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t("Backup failed"));
    }
  };

  const handleSaveSchedule = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSavingSched(true);
    try {
      await systemApi.updateBackupSchedule({
        enabled: schedEnabled,
        interval_hours: Number(intervalHours) || 24,
        retention_count: Number(retentionCount) || 14,
        local_dir: localDir,
        s3_endpoint: s3Endpoint,
        s3_bucket: s3Bucket,
        s3_access_key: s3AccessKey || null,
        s3_secret_key: s3SecretKey || null,
      });
      setS3AccessKey("");
      setS3SecretKey("");
      toast.success(t("Automated backup schedule updated"));
      void refetchSchedule();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t("Failed to save backup schedule"));
    } finally {
      setSavingSched(false);
    }
  };

  const handleFileSelected = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      setRestorePayload(text.trim());
      toast.info(t("Loaded {name} — click Restore Backup to apply", { name: file.name }));
    } catch {
      toast.error(t("Failed to read backup file"));
    }
  };

  const handleRestoreBackup = async (e: FormEvent) => {
    e.preventDefault();
    if (!restorePayload.trim()) return;
    setErrorMsg(null);
    setRestoring(true);
    try {
      const res = await systemApi.restoreBackup(restorePayload);
      setRestorePayload("");
      toast.success(
        t("Restored {inbounds} inbounds, {users} clients, {outbounds} outbounds, {rules} rules", {
          inbounds: res.restored_inbounds,
          users: res.restored_users,
          outbounds: res.restored_outbounds,
          rules: res.restored_rules,
        }),
      );
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Backup restore failed");
    } finally {
      setRestoring(false);
    }
  };

  const handleMigrate = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    try {
      const res = await systemApi.migratePanel(sourcePanel, migratePayload);
      toast.success(
        t("Import from {source} complete. {users} user(s) and {inbounds} inbound(s) saved as disabled.", {
          users: res.imported_users,
          inbounds: res.imported_inbounds,
          source: sourcePanel,
        }),
      );
      setMigratePayload("");
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Migration failed");
    }
  };

  return (
    <motion.div variants={STAGGER_CONTAINER} initial="hidden" animate="show" className="space-y-5">
      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {t("system.title")}
          </h1>
          <p className="text-xs text-[#6E6E6E]">
            {t("system.subtitle")}
          </p>
        </div>
        <a
          href={`${getBasePath()}/api/v1/openapi.json`}
          target="_blank"
          rel="noopener noreferrer"
          className="inline-flex items-center gap-1.5 rounded-lg border border-[#6E6E6E]/40 bg-[#242424] px-3 py-1.5 text-xs font-mono text-[#FDFDFD] hover:border-[#007BB5]"
        >
          OpenAPI 3.1 <ExternalLink className="h-3.5 w-3.5 text-[#007BB5]" />
        </a>
      </motion.div>

      <motion.div variants={STAGGER_ITEM} className="inline-flex rounded-lg border border-[#6E6E6E]/30 bg-[#161616] p-1">
        {(
          [
            { key: "backup", label: t("Backups & Restore"), icon: Archive },
            { key: "version", label: t("Runtime & Versions"), icon: Cpu },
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
                  layoutId="system-tab-pill"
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
        {tab === "backup" && (
          <motion.div
            key="backup"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="space-y-4"
          >
            <LegacySubscriptions />
            <MigrationPreview />
            <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
              <Card className="lg:col-span-6 p-5 space-y-4">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
                    <Clock className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("Scheduled Encrypted Backups")}</div>
                  <Badge tone={schedule?.last_status === "ok" ? "blue" : "grey"}>
                    {formatLabel(schedule?.last_status ?? "idle")}
                  </Badge>
                </div>

                <form onSubmit={handleSaveSchedule} className="space-y-3">
                  <div className="flex items-center justify-between rounded-lg bg-[#161616] px-4 py-3">
                    <div>
                      <div className="text-xs font-medium text-[#FDFDFD]">{t("Enable Automatic Snapshots")}</div>
                      <div className="text-[11px] text-[#6E6E6E]">{t("Encrypts inbounds, clients, rules, and nodes with AES-256-GCM")}</div>
                    </div>
                    <Switch checked={schedEnabled} onCheckedChange={setSchedEnabled} />
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div className="space-y-1.5">
                      <label className="text-xs text-[#FDFDFD]/75">{t("Frequency")}</label>
                      <AppSelect
                        value={intervalHours}
                        onValueChange={setIntervalHours}
                        options={[
                          { value: "6", label: t("Every 6 Hours") },
                          { value: "12", label: t("Every 12 Hours") },
                          { value: "24", label: t("Daily (24 Hours)") },
                          { value: "168", label: t("Weekly (7 Days)") },
                        ]}
                      />
                    </div>
                    <div className="space-y-1.5">
                      <label className="text-xs text-[#FDFDFD]/75">{t("Retention Count")}</label>
                      <Input
                        type="number"
                        min={1}
                        max={365}
                        value={retentionCount}
                        onChange={(e) => setRetentionCount(e.target.value)}
                        className="font-mono"
                      />
                    </div>
                  </div>

                  <div className="space-y-1.5">
                    <label className="text-xs text-[#FDFDFD]/75">{t("Local Snapshot Directory")}</label>
                    <Input
                      required
                      value={localDir}
                      onChange={(e) => setLocalDir(e.target.value)}
                      placeholder="./backups"
                      className="font-mono text-xs"
                    />
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div className="space-y-1.5">
                      <label className="text-xs text-[#FDFDFD]/75">{t("S3 / R2 Endpoint (Optional)")}</label>
                      <Input
                        value={s3Endpoint}
                        onChange={(e) => setS3Endpoint(e.target.value)}
                        placeholder="https://<account>.r2.cloudflarestorage.com"
                        className="font-mono text-xs"
                      />
                    </div>
                    <div className="space-y-1.5">
                      <label className="text-xs text-[#FDFDFD]/75">{t("Bucket Name")}</label>
                      <Input
                        value={s3Bucket}
                        onChange={(e) => setS3Bucket(e.target.value)}
                        placeholder="didvan-backups"
                        className="font-mono text-xs"
                      />
                    </div>
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <Input
                      value={s3AccessKey}
                      onChange={(e) => setS3AccessKey(e.target.value)}
                      placeholder={schedule?.has_s3_credentials ? "Access Key (Stored)" : "S3 Access Key"}
                      className="font-mono text-xs"
                    />
                    <Input
                      type="password"
                      value={s3SecretKey}
                      onChange={(e) => setS3SecretKey(e.target.value)}
                      placeholder={schedule?.has_s3_credentials ? "Secret Key (Stored)" : "S3 Secret Key"}
                      className="font-mono text-xs"
                    />
                  </div>

                  <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                    <Button type="submit" size="sm" disabled={savingSched}>
                      <Save className="h-3.5 w-3.5" />
                      {savingSched ? "Saving..." : "Save Schedule"}
                    </Button>
                    {schedule?.last_run_at && (
                      <span className="text-[11px] font-mono text-[#6E6E6E]">
                        Last Run: {new Date(schedule.last_run_at).toLocaleString()}
                      </span>
                    )}
                  </div>
                </form>
              </Card>

              <Card className="lg:col-span-6 p-5 space-y-4">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
                    <RotateCcw className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("1-Click Encrypted Restore")}</div>
                  <input
                    ref={fileInputRef}
                    type="file"
                    accept=".json,.enc.json,.txt"
                    onChange={(e) => void handleFileSelected(e)}
                    className="hidden"
                  />
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    onClick={() => fileInputRef.current?.click()}
                  >
                    <Upload className="h-3.5 w-3.5" />{t("Choose .enc.json File")}</Button>
                </div>

                <form onSubmit={handleRestoreBackup} className="space-y-3">
                  <textarea
                    required
                    rows={7}
                    value={restorePayload}
                    onChange={(e) => setRestorePayload(e.target.value)}
                    placeholder={t("Select a didvan-backup-*.enc.json file above or paste the encrypted payload here...")}
                    className="w-full rounded-lg border border-[#6E6E6E]/40 bg-[#161616] p-3 text-xs font-mono text-[#FDFDFD] focus:border-[#007BB5] focus:outline-none"
                  />
                  <Button type="submit" size="sm" disabled={restoring || !restorePayload.trim()}>
                    <RotateCcw className="h-3.5 w-3.5" />
                    {restoring ? "Restoring..." : "Restore Encrypted Backup"}
                  </Button>
                </form>
              </Card>
            </div>

            <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
              <Card className="lg:col-span-6 p-5 space-y-4">
                <div className="flex items-center justify-between">
                  <div className="text-sm font-medium">{t("Snapshot History")}</div>
                  <Button size="sm" onClick={handleCreateBackup}>
                    <Download className="h-3.5 w-3.5" />{t("Export Backup Now")}</Button>
                </div>
                <div className="space-y-2">
                  {(backups ?? []).map((b) => (
                    <div
                      key={b.id}
                      className="flex items-center justify-between rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3.5 py-2.5 text-xs font-mono"
                    >
                      <div className="min-w-0">
                        <div className="text-[#FDFDFD] truncate">{b.filename}</div>
                        <div className="text-[#6E6E6E] text-[11px] truncate">
                          {formatBytes(b.size_bytes)} · sha256:{b.sha256.slice(0, 16)}…
                        </div>
                      </div>
                      <Badge tone={b.destination === "scheduled" ? "blue" : "grey"}>
                        {formatLabel(b.destination)}
                      </Badge>
                    </div>
                  ))}
                  {(backups ?? []).length === 0 && (
                    <div className="rounded-lg bg-[#161616] px-4 py-6 text-center text-xs text-[#6E6E6E]">{t("No snapshots recorded yet.")}</div>
                  )}
                </div>
              </Card>

              <Card className="lg:col-span-6 p-5 space-y-3">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2 text-sm font-medium">
                    <Upload className="h-4 w-4 text-[#007BB5]" />{t("Legacy Panel Migrator")}</div>
                  <AppSelect
                    value={sourcePanel}
                    onValueChange={setSourcePanel}
                    className="h-8 w-40 text-xs"
                    options={[
                      { value: "marzban", label: "Marzban JSON" },
                      { value: "3x-ui", label: "3x-ui JSON" },
                      { value: "s-ui", label: "s-ui JSON" },
                    ]}
                  />
                </div>
                <p className="text-xs leading-5 text-[#FDFDFD]/75">
                  {t("Users and inbounds are imported disabled. Review quotas and permissions before activation. PasarGuard exports are unsupported here.")}
                </p>
                <form onSubmit={handleMigrate} className="space-y-3">
                  <textarea
                    required
                    rows={5}
                    value={migratePayload}
                    onChange={(e) => setMigratePayload(e.target.value)}
                    placeholder='{"users":[{"username":"alice","data_limit":53687091200}],"inbounds":[]}'
                    className="w-full rounded-lg border border-[#6E6E6E]/40 bg-[#161616] p-3 text-xs font-mono text-[#FDFDFD] focus:border-[#007BB5] focus:outline-none"
                  />
                  <Button type="submit" size="sm" variant="secondary">{t("Run Import")}</Button>
                </form>
              </Card>
            </div>
          </motion.div>
        )}

        {tab === "version" && (
          <motion.div
            key="version"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
          >
            <Card className="p-5 max-w-xl space-y-3 font-mono text-xs">
              <div className="flex justify-between py-1.5 border-b border-[#6E6E6E]/20">
                <span className="text-[#6E6E6E]">{t("Didvan Panel")}</span>
                <span className="text-[#FDFDFD]">v{version?.didvan_version ?? "0.1.0"}</span>
              </div>
              <div className="flex justify-between py-1.5 border-b border-[#6E6E6E]/20">
                <span className="text-[#6E6E6E]">{t("Zurvan")}</span>
                <span className="text-[#007BB5]">{version?.zurvan_version ?? "checking..."}</span>
              </div>
              <div className="flex justify-between py-1.5 border-b border-[#6E6E6E]/20">
                <span className="text-[#6E6E6E]">{t("Rust Edition / Arch")}</span>
                <span className="text-[#FDFDFD]">
                  {version?.rust_edition ?? "2024"} / {version?.target_arch ?? "x86_64"}
                </span>
              </div>
              <div className="flex justify-between py-1.5">
                <span className="text-[#6E6E6E]">{t("Storage Engine")}</span>
                <span className="text-[#FDFDFD]">{version?.database_engine ?? "SQLite WAL"}</span>
              </div>
            </Card>
          </motion.div>
        )}
      </AnimatePresence>
    </motion.div>
  );
}
