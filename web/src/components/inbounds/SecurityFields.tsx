import { useQuery } from "@tanstack/react-query";
import { KeyRound, Radar, ShieldCheck } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { toast } from "sonner";
import { Button, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { api, proxyApi } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT } from "@/lib/motion";
import type { SecurityDraft, SecurityMode } from "@/lib/xhttp";

const fingerprints = ["Chrome", "Firefox", "Safari", "iOS", "Android", "Edge", "Random", "Randomized"]
  .map((label) => ({ value: label.toLowerCase(), label }));

interface Props {
  title: string;
  fields: SecurityDraft;
  change: Dispatch<SetStateAction<SecurityDraft>>;
  split: boolean;
  reality: boolean;
  workerHost?: string;
}

export function SecurityFields({ title, fields, change, split, reality, workerHost }: Props) {
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);
  const [probeResult, setProbeResult] = useState("");
  const [selectedCert, setSelectedCert] = useState("manual");
  const active = useRef(false);
  useEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);
  const { data: certificates } = useQuery({
    queryKey: ["certificates"],
    queryFn: proxyApi.listCertificates,
    enabled: fields.security === "tls" && !split,
  });

  const patch = (values: Partial<SecurityDraft>) => change((prev) => ({ ...prev, ...values }));
  const generate = async () => {
    setBusy(true);
    try {
      const { x25519_private: privateKey, x25519_public: publicKey, reality_short_id: shortId } =
        await api.zurvanKeygenStructured("reality");
      if (!active.current) return;
      if (!privateKey || !publicKey || !shortId) throw new Error(t("Key generation failed"));
      patch({ privateKey, publicKey, shortId });
      toast.success(t("Generated REALITY X25519 keypair and Short ID"));
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Key generation failed"));
    } finally {
      setBusy(false);
    }
  };

  const probe = async () => {
    setBusy(true);
    setProbeResult("");
    try {
      const out = await api.zurvanRealityCheck(fields.dest.trim() || "www.cloudflare.com:443");
      setProbeResult(out.stdout || out.stderr || t("Probe completed"));
    } catch (err) {
      setProbeResult(err instanceof Error ? err.message : t("Probe failed"));
    } finally {
      setBusy(false);
    }
  };

  const createCert = async () => {
    const domain = fields.sni.trim() || "localhost";
    setBusy(true);
    try {
      const created = await proxyApi.createCertificate({ domain, provider: "self_signed", auto_renew: false });
      if (!active.current) return;
      patch({
        certPath: `/var/lib/didvan/certs/inbound-${domain}.crt`,
        keyPath: `/var/lib/didvan/certs/inbound-${domain}.key`,
      });
      setSelectedCert(created.id);
      toast.success(t("Created self-signed certificate for {domain}", { domain }));
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Certificate creation failed"));
    } finally {
      setBusy(false);
    }
  };

  const field = (name: "sni" | "dest" | "alpn" | "certPath" | "keyPath" | "privateKey" | "publicKey" | "shortId" | "spiderX",
    label: string, placeholder = "") => (
    <label className="block min-w-0 flex-1 space-y-1.5">
      <span>{t(label)}</span>
      <Input
        dir="ltr"
        type={name === "privateKey" ? "password" : "text"}
        autoComplete={name === "privateKey" ? "new-password" : "off"}
        spellCheck={false}
        className="font-mono text-xs"
        value={name === "sni" ? workerHost ?? fields.sni : fields[name]}
        readOnly={name === "sni" && workerHost !== undefined}
        onChange={(event) => patch({ [name]: event.target.value })}
        placeholder={placeholder}
      />
    </label>
  );
  const isReality = fields.security === "reality";
  return (
    <section aria-label={title} className="space-y-3 text-[13px]">
      <div className="grid items-center gap-2 sm:grid-cols-2">
        <h3 className="font-semibold">{title}</h3>
        <AppSelect
          value={fields.security}
          onValueChange={(value) => patch({ security: value as SecurityMode })}
          options={[
            ...(!split || fields.security === "none" ? [{ value: "none", label: t("None") }] : []),
            { value: "tls", label: "TLS" },
            ...(reality ? [{ value: "reality", label: "REALITY" }] : []),
          ]}
        />
      </div>
      <AnimatePresence mode="wait" initial={false}>
        {fields.security !== "none" && (
          <motion.div
            key={fields.security}
            initial={{ opacity: 0, y: 4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.15, ease: EASE_OUT }}
            className="space-y-3"
          >
            {fields.security === "tls" && !split && (
              <div className="flex flex-wrap items-end gap-2">
                <div className="min-w-0 basis-52 grow space-y-1.5">
                  <span>{t("Certificate Vault")}</span>
                  <AppSelect
                    value={selectedCert}
                    onValueChange={(value) => {
                      setSelectedCert(value);
                      const cert = certificates?.find((item) => item.id === value);
                      if (cert) patch({
                        sni: cert.domain,
                        certPath: `/var/lib/didvan/certs/${cert.domain}.crt`,
                        keyPath: `/var/lib/didvan/certs/${cert.domain}.key`,
                      });
                    }}
                    options={[
                      { value: "manual", label: t("Auto / Manual Paths") },
                      ...(certificates ?? []).map((c) => ({ value: c.id, label: `${c.domain} (${c.provider})` })),
                    ]}
                  />
                </div>
                <Button type="button" variant="secondary" onClick={createCert} disabled={busy}>
                  <ShieldCheck className="h-3.5 w-3.5" />
                  {t("Self-Signed")}
                </Button>
              </div>
            )}
            <div className="grid gap-3 sm:grid-cols-2">
              {field("sni", isReality ? "Server Names (SNI)" : "SNI (Server Name)", "proxy.example.com")}
              <div className="space-y-1.5">
                <span>{t("uTLS Fingerprint")}</span>
                <AppSelect value={fields.fingerprint} onValueChange={(fingerprint) => patch({ fingerprint })} options={fingerprints} />
              </div>
            </div>
            {isReality ? (
              <>
                <div className="flex items-end gap-2">
                  {field("dest", "Target / Dest", "www.cloudflare.com:443")}
                  <Button type="button" variant="secondary" disabled={busy} onClick={probe}>
                    <Radar className="h-3.5 w-3.5" />
                    {t("Probe")}
                  </Button>
                </div>
                {probeResult && (
                  <pre dir="ltr" className="max-h-28 overflow-auto rounded-lg border border-[#6E6E6E]/25 bg-[#161616] p-3 font-mono text-[11px]">
                    {probeResult}
                  </pre>
                )}
                {field("privateKey", "Private Key")}
                {field("publicKey", "Public Key")}
                <div className="grid gap-3 sm:grid-cols-2">
                  {field("shortId", "Short IDs", "a1b2c3d4")}
                  {field("spiderX", "SpiderX", "/")}
                </div>
                <Button type="button" disabled={busy} onClick={generate}>
                  <KeyRound className="h-3.5 w-3.5" />
                  {t("Get New Keys")}
                </Button>
              </>
            ) : (
              <>
                {field("alpn", "ALPN", "h2,http/1.1")}
                {split && (
                  <p className="text-xs text-[#FDFDFD]/70">
                    {t("Enter the paths on this node. The certificate must cover the server name.")}
                  </p>
                )}
                <div className="grid gap-3 sm:grid-cols-2">
                  {field("certPath", "Certificate Path", split ? "/etc/ssl/cert.pem" : t("Auto-generated if empty"))}
                  {field("keyPath", "Key Path", split ? "/etc/ssl/key.pem" : t("Auto-generated if empty"))}
                </div>
                <div className="flex flex-wrap items-center gap-4">
                  {!split && (
                    <label className="flex items-center gap-2">
                      <Switch checked={fields.allowInsecure} onCheckedChange={(allowInsecure) => patch({ allowInsecure })} />
                      {t("Allow Insecure")}
                    </label>
                  )}
                  <label className="flex items-center gap-2">
                    <Switch checked={fields.echEnabled} onCheckedChange={(echEnabled) => patch({ echEnabled })} />
                    {t("Encrypted ClientHello (ECH)")}
                  </label>
                </div>
              </>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </section>
  );
}
