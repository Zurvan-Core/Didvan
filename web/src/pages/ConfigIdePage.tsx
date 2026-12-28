import { useI18n } from "@/lib/i18n";
import { useQuery } from "@tanstack/react-query";
import { FileCode2, History, Import, RefreshCw, RotateCcw } from "lucide-react";
import { motion } from "motion/react";
import { lazy, Suspense, useEffect, useState } from "react";
import { Panel, PanelGroup, PanelResizeHandle } from "react-resizable-panels";
import { toast } from "sonner";
import { Badge, Button, Card, InlineAlert } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { proxyApi } from "@/lib/api";
import { STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";

const MonacoCodeEditor = lazy(() => import("@/components/monaco-code-editor"));

export function ConfigIdePage() {
  const { t } = useI18n();
  const { data: synth, refetch: refetchSynth } = useQuery({
    queryKey: ["synthesized-config"],
    queryFn: proxyApi.synthesizeConfig,
  });
  const { data: revisions, refetch: refetchRevisions } = useQuery({
    queryKey: ["config-revisions"],
    queryFn: proxyApi.listRevisions,
  });

  const [editorText, setEditorText] = useState("");
  const [importText, setImportText] = useState("");
  const [importFormat, setImportFormat] = useState("json");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (synth && !editorText) {
      setEditorText(synth.config_toml);
    }
  }, [synth, editorText]);

  const handleSynthesize = async () => {
    const res = await refetchSynth();
    if (res.data) {
      setEditorText(res.data.config_toml);
      toast.info(t("Synthesized canonical Zurvan TOML from database"));
    }
  };

  const handleHotReload = async () => {
    setBusy(true);
    setErrorMsg(null);
    try {
      await proxyApi.reloadConfig(editorText, "Applied from Didvan Config IDE");
      toast.success(t("Config validated and hot-reloaded (0 dropped sessions)"));
      void refetchRevisions();
    } catch (err) {
      const msg = err instanceof Error ? err.message : t("Hot reload failed");
      setErrorMsg(msg);
      toast.error(msg);
    } finally {
      setBusy(false);
    }
  };

  const handleRollback = async (revId: number) => {
    try {
      const detail = await proxyApi.getRevisionDetail(revId);
      setEditorText(detail.config_toml);
      toast.info(t("Loaded revision #{id} into editor — click Hot Reload to apply", { id: detail.id }));
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Failed to load revision"));
    }
  };

  const handleConvert = async () => {
    if (!importText.trim()) return;
    setErrorMsg(null);
    try {
      const out = await proxyApi.convertLegacy(importFormat, importText);
      if (out.success && out.stdout.trim()) {
        setEditorText(out.stdout);
        toast.success(t("Converted legacy config into Zurvan TOML"));
      } else {
        setErrorMsg(out.stderr || t("Conversion returned empty output"));
      }
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Conversion failed");
    }
  };

  return (
    <motion.div
      variants={STAGGER_CONTAINER}
      initial="hidden"
      animate="show"
      className="space-y-4 h-[calc(100dvh-7.5rem)] flex flex-col"
    >
      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {t("config.title")}
          </h1>
          <p className="text-xs text-[#6E6E6E]">
            {t("config.subtitle")}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="secondary" onClick={handleSynthesize}>
            <FileCode2 className="h-3.5 w-3.5" strokeWidth={1.75} />{t("Synthesize from DB")}</Button>
          <Button size="sm" disabled={busy} onClick={handleHotReload}>
            <RefreshCw className="h-3.5 w-3.5" strokeWidth={1.75} />
            {busy ? "Validating..." : "Validate & Hot Reload"}
          </Button>
        </div>
      </motion.div>

      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

      <motion.div variants={STAGGER_ITEM} className="flex-1 min-h-0">
        <PanelGroup direction="horizontal" className="gap-2">
          <Panel defaultSize={64} minSize={35} className="flex flex-col min-h-0">
            <Card className="flex-1 overflow-hidden flex flex-col">
              <div className="px-4 py-2 border-b border-[#6E6E6E]/25 flex items-center justify-between text-xs">
                <span className="font-mono text-[#FDFDFD]">config.toml</span>
                <Badge tone="blue" className="font-mono">
                  {synth ? `${synth.inbound_count} in · ${synth.outbound_count} out · ${synth.rule_count} rules` : "TOML"}
                </Badge>
              </div>
              <div className="flex-1 min-h-0">
                <Suspense fallback={<div className="h-full w-full animate-pulse bg-[#161616]" />}>
                  <MonacoCodeEditor
                    height="100%"
                    defaultLanguage="ini"
                    theme="vs-dark"
                    value={editorText}
                    onChange={(val) => setEditorText(val ?? "")}
                    options={{
                      minimap: { enabled: false },
                      fontSize: 13,
                      fontFamily: "Geist Mono, monospace",
                      scrollBeyondLastLine: false,
                      automaticLayout: true,
                    }}
                  />
                </Suspense>
              </div>
            </Card>
          </Panel>

          <PanelResizeHandle className="w-1.5 rounded-full bg-[#6E6E6E]/30 hover:bg-[#007BB5] transition-[background-color] duration-150 cursor-col-resize" />

          <Panel defaultSize={36} minSize={26} className="flex flex-col gap-3 overflow-y-auto">
            <Card className="p-4 space-y-3">
              <div className="flex items-center gap-2 text-sm font-medium">
                <History className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("Revision History")}</div>
              <div className="space-y-2 max-h-52 overflow-y-auto">
                {(revisions ?? []).length === 0 ? (
                  <div className="text-xs text-[#6E6E6E]">{t("No snapshots saved yet. Trigger a hot reload to create revision #1.")}</div>
                ) : (
                  (revisions ?? []).map((rev) => (
                    <div
                      key={rev.id}
                      className="flex items-center justify-between gap-2 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3 py-2 text-xs"
                    >
                      <div className="min-w-0">
                        <div className="font-mono text-[#FDFDFD]">
                          rev #{rev.id} (gen {rev.generation})
                        </div>
                        <div className="text-[11px] text-[#6E6E6E] truncate">{rev.summary}</div>
                      </div>
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={() => handleRollback(rev.id)}
                        title={t("Load into editor")}
                      >
                        <RotateCcw className="h-3.5 w-3.5" />
                      </Button>
                    </div>
                  ))
                )}
              </div>
            </Card>

            <Card className="p-4 space-y-3">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2 text-sm font-medium">
                  <Import className="h-4 w-4 text-[#F08700]" strokeWidth={1.75} />{t("Xray / sing-box / Clash Importer")}</div>
                <AppSelect
                  value={importFormat}
                  onValueChange={setImportFormat}
                  className="h-8 w-44 text-xs"
                  options={[
                    { value: "json", label: "Xray / Sing-Box JSON" },
                    { value: "yaml", label: "Clash YAML" },
                  ]}
                />
              </div>
              <textarea
                rows={6}
                value={importText}
                onChange={(e) => setImportText(e.target.value)}
                placeholder={t("Paste Xray-core JSON, sing-box JSON, or Clash YAML here...")}
                className="w-full rounded-lg border border-[#6E6E6E]/40 bg-[#161616] p-2.5 text-xs font-mono text-[#FDFDFD] focus:border-[#007BB5] focus:outline-none"
              />
              <Button size="sm" variant="secondary" onClick={handleConvert} className="w-full">{t("Convert via zurvan convert")}</Button>
            </Card>
          </Panel>
        </PanelGroup>
      </motion.div>
    </motion.div>
  );
}
