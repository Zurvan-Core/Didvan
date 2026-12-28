import { useI18n } from "@/lib/i18n";
import { useQuery } from "@tanstack/react-query";
import { Dices, Globe, Lock, RefreshCw, Save, ShieldCheck } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { systemApi } from "@/lib/api";
import { EASE_OUT, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";

export function PanelSettingsPage() {
  const { t } = useI18n();
  const { data: settings, refetch } = useQuery({
    queryKey: ["panel-settings"],
    queryFn: systemApi.getPanelSettings,
  });

  const [listenHost, setListenHost] = useState("0.0.0.0");
  const [listenPort, setListenPort] = useState("8443");
  const [panelPath, setPanelPath] = useState("/");
  const [ipAllowlist, setIpAllowlist] = useState("");
  const [secureCookies, setSecureCookies] = useState(false);

  const [httpsEnabled, setHttpsEnabled] = useState(false);
  const [tlsMode, setTlsMode] = useState("self_signed");
  const [tlsDomain, setTlsDomain] = useState("");
  const [acmeEmail, setAcmeEmail] = useState("");
  const [acmeChallenge, setAcmeChallenge] = useState("http_01");
  const [tlsCertPath, setTlsCertPath] = useState("");
  const [tlsKeyPath, setTlsKeyPath] = useState("");

  const [saving, setSaving] = useState(false);
  const [issuing, setIssuing] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [restartNeeded, setRestartNeeded] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!settings) return;
    setListenHost(settings.listen_host);
    setListenPort(String(settings.listen_port));
    setPanelPath(settings.panel_path);
    setIpAllowlist(settings.ip_allowlist);
    setSecureCookies(settings.secure_cookies);
    setHttpsEnabled(settings.https_enabled);
    setTlsMode(settings.tls_mode);
    setTlsDomain(settings.tls_domain);
    setAcmeEmail(settings.acme_email);
    setAcmeChallenge(settings.acme_challenge);
    setTlsCertPath(settings.tls_cert_path);
    setTlsKeyPath(settings.tls_key_path);
  }, [settings]);

  const randomizePort = () => {
    const port = Math.floor(Math.random() * 50000) + 10000;
    setListenPort(String(port));
  };

  const generateSecretPath = () => {
    const chars = "abcdefghijklmnopqrstuvwxyz0123456789";
    let slug = "";
    for (let i = 0; i < 12; i++) {
      slug += chars[Math.floor(Math.random() * chars.length)];
    }
    setPanelPath(`/${slug}`);
  };

  const handleSave = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setSaving(true);
    try {
      const saved = await systemApi.updatePanelSettings({
        listen_host: listenHost,
        listen_port: Number(listenPort) || 8443,
        panel_path: panelPath,
        ip_allowlist: ipAllowlist,
        https_enabled: httpsEnabled,
        tls_mode: tlsMode,
        tls_domain: tlsDomain,
        acme_email: acmeEmail,
        acme_challenge: acmeChallenge,
        tls_cert_path: tlsCertPath,
        tls_key_path: tlsKeyPath,
        secure_cookies: secureCookies,
      });
      setRestartNeeded(saved.restart_required);
      toast.success(
        saved.restart_required
          ? t("Settings saved — restart panel to apply bind/TLS changes")
          : t("Panel settings saved"),
      );
      void refetch();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Failed to save panel settings");
    } finally {
      setSaving(false);
    }
  };

  const handleIssueCert = async () => {
    setErrorMsg(null);
    setIssuing(true);
    try {
      const res = await systemApi.issueTlsCert({
        mode: tlsMode,
        domain: tlsDomain || "127.0.0.1",
        acme_email: acmeEmail || null,
        acme_challenge: acmeChallenge,
      });
      setTlsCertPath(res.cert_path);
      setTlsKeyPath(res.key_path);
      setHttpsEnabled(true);
      setRestartNeeded(true);
      toast.success(res.message);
      void refetch();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t("Certificate issuance failed"));
    } finally {
      setIssuing(false);
    }
  };

  const handleRestart = async () => {
    setErrorMsg(null);
    setRestarting(true);
    try {
      const res = await systemApi.restartPanel();
      toast.info(res.message);
      setRestartNeeded(false);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t("Restart request failed"));
    } finally {
      setRestarting(false);
    }
  };

  return (
    <motion.div variants={STAGGER_CONTAINER} initial="hidden" animate="show" className="space-y-5">
      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {t("settings.title")}
          </h1>
          <p className="text-xs text-[#6E6E6E]">
            {t("settings.subtitle")}
          </p>
        </div>
        <div className="flex items-center gap-2">
          {restartNeeded && <Badge tone="orange">{t("Restart Required")}</Badge>}
          <Button
            type="button"
            variant="danger"
            size="sm"
            disabled={restarting}
            onClick={() => void handleRestart()}
          >
            <RefreshCw className={`h-3.5 w-3.5 ${restarting ? "animate-spin" : ""}`} />
            {restarting ? "Restarting..." : "Restart Panel"}
          </Button>
        </div>
      </motion.div>

      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

      <form onSubmit={handleSave} className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Card className="lg:col-span-6 p-5 space-y-4">
          <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
            <Globe className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("Network & Access Control")}</div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <label className="text-xs text-[#FDFDFD]/75">{t("Bind Host")}</label>
              <Input
                required
                value={listenHost}
                onChange={(e) => setListenHost(e.target.value)}
                placeholder="0.0.0.0"
                className="font-mono"
              />
            </div>

            <div className="space-y-1.5">
              <label className="text-xs text-[#FDFDFD]/75">{t("Panel Port")}</label>
              <div className="flex items-center gap-2">
                <Input
                  required
                  type="number"
                  min={1024}
                  max={65535}
                  value={listenPort}
                  onChange={(e) => setListenPort(e.target.value)}
                  className="font-mono"
                />
                <Button type="button" variant="secondary" size="sm" onClick={randomizePort}>
                  <Dices className="h-3.5 w-3.5" />{t("Random")}</Button>
              </div>
            </div>
          </div>

          <div className="space-y-1.5">
            <label className="text-xs text-[#FDFDFD]/75">{t("Secret Base Path")}</label>
            <div className="flex items-center gap-2">
              <Input
                required
                value={panelPath}
                onChange={(e) => setPanelPath(e.target.value)}
                placeholder="/"
                className="font-mono"
              />
              <Button type="button" variant="secondary" size="sm" onClick={generateSecretPath}>{t("Generate")}</Button>
            </div>
          </div>

          <div className="space-y-1.5">
            <label className="text-xs text-[#FDFDFD]/75">{t("IP Allowlist (Comma-Separated, Empty = All)")}</label>
            <Input
              value={ipAllowlist}
              onChange={(e) => setIpAllowlist(e.target.value)}
              placeholder="203.0.113.10, 198.51.100.25"
              className="font-mono text-xs"
            />
          </div>

          <div className="flex items-center justify-between rounded-lg bg-[#161616] px-4 py-3">
            <div>
              <div className="text-xs font-medium text-[#FDFDFD]">{t("Secure Session Cookies")}</div>
              <div className="text-[11px] text-[#6E6E6E]">{t("Require HTTPS transport for session cookies")}</div>
            </div>
            <Switch checked={secureCookies} onCheckedChange={setSecureCookies} />
          </div>

          <div className="pt-2">
            <Button type="submit" size="sm" disabled={saving}>
              <Save className="h-3.5 w-3.5" />
              {saving ? "Saving..." : "Save Settings"}
            </Button>
          </div>
        </Card>

        <Card className="lg:col-span-6 p-5 space-y-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
              <Lock className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("Panel HTTPS & Automated TLS (ACME)")}</div>
            {settings?.tls_expires_at && (
              <Badge tone="blue" className="font-mono">
                Expires {new Date(settings.tls_expires_at).toLocaleDateString()}
              </Badge>
            )}
          </div>

          <div className="flex items-center justify-between rounded-lg bg-[#161616] px-4 py-3">
            <div>
              <div className="text-xs font-medium text-[#FDFDFD]">{t("Enable Panel HTTPS")}</div>
              <div className="text-[11px] text-[#6E6E6E]">{t("Serve Didvan over TLS using the configured certificate")}</div>
            </div>
            <Switch checked={httpsEnabled} onCheckedChange={setHttpsEnabled} />
          </div>

          <div className="space-y-1.5">
            <label className="text-xs text-[#FDFDFD]/75">{t("Certificate Mode")}</label>
            <AppSelect
              value={tlsMode}
              onValueChange={setTlsMode}
              options={[
                { value: "self_signed", label: t("Self-Signed (Instant X.509)") },
                { value: "acme", label: t("ACME Automated (Let's Encrypt)") },
                { value: "custom", label: t("Custom PEM Certificate") },
              ]}
            />
          </div>

          <div className="space-y-1.5">
            <label className="text-xs text-[#FDFDFD]/75">{t("Domain Or Server IP")}</label>
            <Input
              value={tlsDomain}
              onChange={(e) => setTlsDomain(e.target.value)}
              placeholder="panel.example.com"
              className="font-mono"
            />
          </div>

          <AnimatePresence mode="wait" initial={false}>
            {tlsMode === "acme" && (
              <motion.div
                key="acme-fields"
                initial={{ opacity: 0, height: 0 }}
                animate={{ opacity: 1, height: "auto" }}
                exit={{ opacity: 0, height: 0 }}
                transition={{ duration: 0.2, ease: EASE_OUT }}
                className="overflow-hidden"
              >
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
                  <div className="space-y-1.5">
                    <label className="text-xs text-[#FDFDFD]/75">{t("ACME Account Email")}</label>
                    <Input
                      type="email"
                      value={acmeEmail}
                      onChange={(e) => setAcmeEmail(e.target.value)}
                      placeholder="ops@example.com"
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs text-[#FDFDFD]/75">{t("Challenge Type")}</label>
                    <AppSelect
                      value={acmeChallenge}
                      onValueChange={setAcmeChallenge}
                      options={[
                        { value: "http_01", label: t("HTTP-01 (/.well-known)") },
                        { value: "dns_01", label: t("DNS-01 (Wildcard)") },
                      ]}
                    />
                  </div>
                </div>
              </motion.div>
            )}

            {tlsMode === "custom" && (
              <motion.div
                key="custom-fields"
                initial={{ opacity: 0, height: 0 }}
                animate={{ opacity: 1, height: "auto" }}
                exit={{ opacity: 0, height: 0 }}
                transition={{ duration: 0.2, ease: EASE_OUT }}
                className="overflow-hidden"
              >
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
                  <div className="space-y-1.5">
                    <label className="text-xs text-[#FDFDFD]/75">{t("Certificate PEM Path")}</label>
                    <Input
                      value={tlsCertPath}
                      onChange={(e) => setTlsCertPath(e.target.value)}
                      placeholder="./certs/panel.crt"
                      className="font-mono text-xs"
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs text-[#FDFDFD]/75">{t("Private Key PEM Path")}</label>
                    <Input
                      value={tlsKeyPath}
                      onChange={(e) => setTlsKeyPath(e.target.value)}
                      placeholder="./certs/panel.key"
                      className="font-mono text-xs"
                    />
                  </div>
                </div>
              </motion.div>
            )}
          </AnimatePresence>

          <div className="pt-2 flex flex-wrap items-center gap-2">
            <Button
              type="button"
              size="sm"
              disabled={issuing}
              onClick={() => void handleIssueCert()}
            >
              <ShieldCheck className="h-3.5 w-3.5" />
              {issuing ? "Issuing Certificate..." : "Issue / Renew Certificate"}
            </Button>
            {tlsCertPath && (
              <span className="text-[11px] font-mono text-[#6E6E6E] truncate">
                {tlsCertPath}
              </span>
            )}
          </div>
        </Card>
      </form>
    </motion.div>
  );
}
