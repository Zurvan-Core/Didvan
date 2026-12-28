import { useState, type FormEvent } from "react";
import { useQuery } from "@tanstack/react-query";
import { Cloud, CloudUpload, KeyRound, LoaderCircle, Plus, RefreshCw, ShieldCheck } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { toast } from "sonner";
import { ConfirmAction } from "@/components/confirm-action";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { Switch } from "@/components/ui/switch";
import { apiFetch, getBasePath, proxyApi } from "@/lib/api";
import { useI18n } from "@/lib/i18n";

interface Worker {
  id: string;
  name: string;
  host: string;
  origin: string;
  path: string;
  status: "pending" | "enabled" | "disabled" | "unbound" | "missing";
}

interface Control {
  account: string;
  zone: string;
  domain: string;
  workers: Worker[];
  setup_origin?: string | null;
}

const labels = {
  pending: "Check Deployment", enabled: "Enabled", disabled: "Disabled",
  unbound: "Domain Missing", missing: "Script Missing",
};

const reveal = {
  initial: { opacity: 0, y: -4 },
  animate: { opacity: 1, y: 0 },
  exit: { opacity: 0, y: -4 },
  transition: { duration: 0.16 },
};

function Field({ label, name, example, value, pattern, secret = false, fixed = false }: {
  label: string; name: string; example?: string; value?: string;
  pattern?: string; secret?: boolean; fixed?: boolean;
}) {
  return (
    <label className="block min-w-0 space-y-2 text-sm">
      <span>{label}</span>
      <Input required name={name} type={secret ? "password" : "text"} readOnly={fixed}
        autoComplete={secret ? "new-password" : "off"} spellCheck={false} dir="ltr"
        className="font-mono text-xs" pattern={pattern} onBlur={secret ? undefined : e => { e.currentTarget.value = e.currentTarget.value.trim(); }} defaultValue={value} placeholder={example} />
    </label>
  );
}

export function WorkersPage() {
  const { t } = useI18n();
  const [form, setForm] = useState<"connect" | "create" | null>(null);
  const [origin, setOrigin] = useState("");
  const [authorized, setAuthorized] = useState(false);
  const [busy, setBusy] = useState("");
  const [error, setError] = useState<string | null>(null);
  const { data, isPending, error: loadError, refetch } = useQuery({
    queryKey: ["workers"], queryFn: () => apiFetch<Control | null>("/workers"), retry: false,
  });
  const inbounds = useQuery({
    queryKey: ["worker-inbounds"], enabled: !!data,
    queryFn: async () => (await proxyApi.listInbounds()).flatMap(ib => {
      try {
        const tr = JSON.parse(ib.transport_json);
        return ib.is_enabled && tr.type === "worker-ws" ? [{ host: tr.host, path: tr.path, tag: ib.tag }] : [];
      } catch { return []; }
    }),
  });
  const panel = data === null ? "connect" : form;
  const locked = !!busy;
  const items = data?.workers ?? [];

  function open(next: typeof form) {
    setOrigin(data?.setup_origin ?? "");
    setAuthorized(false);
    setError(null);
    setForm(next);
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (locked) return;
    const values = Object.fromEntries(new FormData(event.currentTarget).entries());
    const connecting = panel === "connect";
    setBusy("submit");
    setError(null);
    try {
      await apiFetch<void>(connecting ? "/workers/connection" : "/workers", {
        method: connecting ? "PUT" : "POST",
        body: JSON.stringify(connecting ? { ...values, authorized } : values),
      });
      open(null);
      toast.success(t(connecting ? "Cloudflare Connected" : "Worker Created And Disabled"));
    } catch (e) {
      setError(e instanceof Error ? t(e.message) : String(e));
    } finally {
      await refetch();
      setBusy("");
    }
  }

  async function run(w: Worker, action: "setup" | "check" | "attach" | "enable" | "disable" | "delete") {
    if (locked) return;
    setBusy(w.id);
    setError(null);
    try {
      await apiFetch<void>("/workers/" + w.id, action === "delete"
        ? { method: "DELETE" } : { method: "POST", body: JSON.stringify(action) });
      toast.success(t(action === "setup" ? "Inbound And Certificate Ready" : action === "delete" ? "Worker Deleted" : "Worker Status Updated"));
    } catch (e) {
      if (action === "delete") throw e;
      setError(e instanceof Error ? t(e.message) : String(e));
    } finally {
      await Promise.all([refetch(), inbounds.refetch()]);
      setBusy("");
    }
  }

  return (
    <div className="mx-auto max-w-5xl space-y-5">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="flex items-center gap-2 text-xl font-semibold"><Cloud />Cloudflare Workers</h1>
          <p className="mt-1 text-sm text-[#FDFDFD]/70">{t("Manage Worker domains and deployments created by this panel.")}</p>
        </div>
        {data && <Button disabled={locked || panel === "create"} onClick={() => open("create")}><Plus size={16}/>{t("New Worker")}</Button>}
      </header>
      {isPending && <LoaderCircle className="animate-spin" aria-label={t("Loading")} />}
      {loadError && <Button onClick={() => void refetch()}>{t("Retry")}</Button>}
      {data && <Card className="flex flex-wrap items-center gap-3 p-4">
        <ShieldCheck className="text-[#007BB5]" />
        <div className="min-w-0 flex-1">
          <div className="break-all font-mono text-sm"><bdi>{data.domain}</bdi></div>
          <div className="mt-1 text-xs text-[#FDFDFD]/70">{t("Account")} <bdi>••••{data.account.slice(-6)}</bdi></div>
        </div>
        <Button size="sm" variant="ghost" disabled={locked} onClick={() => open("connect")}><KeyRound size={15}/>{t("Connection Settings")}</Button>
      </Card>}
      <InlineAlert message={error ?? loadError?.message ?? null} onDismiss={() => setError(null)}/>
      <AnimatePresence mode="wait" initial={false}>
        {panel && <motion.div key={panel} {...reveal}>
          <Card className="p-5">
            <form className="space-y-4" onSubmit={submit} autoComplete="off">
              <h2 className="font-semibold">{t(panel === "connect" ? "Connect Cloudflare" : "New Worker")}</h2>
              {panel === "connect" ? <>
                <p className="text-sm leading-6 text-[#FDFDFD]/75">
                  {t("Scope the token to this account and zone. Grant Workers Scripts Edit, Zone Read and DNS Read. Didvan encrypts it with the panel key.")}
                </p>
                <div className="grid gap-4 sm:grid-cols-2">
                  <Field name="account" label={t("Account ID")} pattern="[a-fA-F0-9]{32}" value={data?.account} fixed={!!items.length}/>
                  <Field name="zone" label={t("Zone ID")} pattern="[a-fA-F0-9]{32}" value={data?.zone} fixed={!!items.length}/>
                </div>
                <div className="space-y-2">
                  <Field name="token" label={t("Cloudflare API Token")} secret/>
                  <p className="text-xs leading-6 text-[#FDFDFD]/75">
                    {t("Paste the token value shown once at creation. A token ID or Global API Key will not work.")}{" "}
                    <a className="underline" href="https://dash.cloudflare.com/profile/api-tokens" target="_blank" rel="noreferrer">{t("Manage API Tokens")}</a>
                  </p>
                </div>
                <div className="flex flex-wrap items-center gap-3 text-sm">
                  <Switch id="worker-consent" checked={authorized} onCheckedChange={v => setAuthorized(v)}/>
                  <label htmlFor="worker-consent" className="min-w-48 flex-1">{t("I have written permission from Cloudflare to provide this proxy service.")}</label>
                  <a className="underline" href="https://www.cloudflare.com/terms/" target="_blank" rel="noreferrer">{t("Service Terms")}</a>
                </div>
              </> : <>
                <div className="grid gap-4 sm:grid-cols-2">
                  <Field name="host" label={t("Worker Host")} example={"edge." + data?.domain}/>
                  <label className="block min-w-0 space-y-2 text-sm">
                    <span>{t("HTTPS Origin Host")}</span>
                    <Input name="origin" required dir="ltr" spellCheck={false} className="font-mono text-xs"
                      placeholder={"origin." + data?.domain} value={origin} onChange={e => setOrigin(e.currentTarget.value.trim())}/>
                  </label>
                  <Field name="path" label={t("Worker Path")} value="/service" pattern="/[a-zA-Z0-9_\-]{1,96}"/>
                  {data?.setup_origin && origin === data.setup_origin
                    ? <motion.p {...reveal} className="self-center text-sm leading-6">{t("The local core secret is set automatically.")}</motion.p>
                    : <Field name="secret" label={t("Origin Secret")} pattern="[0-9a-fA-F]{64}" secret example="ZURVAN_WORKER_TOKEN"/>}
                </div>
                {(!data?.setup_origin || origin !== data.setup_origin) && <p className="text-sm leading-6 text-[#FDFDFD]/75">{t("Use an unused subdomain and a separate TLS origin on port 443. Enter the core’s 64-character hex secret. Only Cloudflare stores the submitted copy.")}</p>}
                <p className="text-sm leading-6">{t("Creates a disabled Worker and attaches its domain. Configure a matching WSS inbound before enabling traffic.")}</p>
              </>}
              <div className="flex flex-wrap gap-2">
                <Button type="submit" disabled={locked || (panel === "connect" && !authorized)}>
                  {busy === "submit" ? <LoaderCircle size={16} className="animate-spin"/> : <CloudUpload size={16}/>}
                  {t(panel === "connect" ? "Verify And Save" : "Create Worker")}
                </Button>
                {data && <Button type="button" variant="ghost" disabled={locked} onClick={() => open(null)}>{t("Cancel")}</Button>}
              </div>
            </form>
          </Card>
        </motion.div>}
      </AnimatePresence>
      {data && <section className="space-y-3">
        <h2 className="flex flex-wrap items-center gap-2 text-sm font-medium">{t("Managed Workers")}<Badge>{items.length}</Badge>
          <a className="ms-auto underline" href={getBasePath() + "/inbounds"}>{t("nav.inbounds")}</a>
        </h2>
        {!items.length && !panel && <Card className="space-y-3 p-6 text-center">
          <CloudUpload className="mx-auto" size={28}/><p>{t("Create your first Worker with the New Worker button.")}</p>
        </Card>}
        {items.map(w => {
          const linked = inbounds.data?.find(i => i.host === w.host && i.path === w.path);
          const active = w.status === "enabled";
          return <motion.div layout key={w.id} {...reveal}>
            <Card className="space-y-3 p-4">
              <div className="flex flex-wrap items-center gap-2">
                <bdi className="break-all font-mono text-sm">{w.host}{w.path}</bdi>
                <Badge tone={active ? "blue" : w.status === "disabled" ? "grey" : "orange"}>{t(labels[w.status])}</Badge>
                {busy === w.id && <LoaderCircle size={16} className="animate-spin"/>}
              </div>
              <div className="flex flex-wrap gap-x-6 gap-y-1 text-xs text-[#FDFDFD]/75">
                <bdi className="break-all font-mono">{w.name}</bdi>
                <span>{t("Origin")} <bdi className="break-all">{w.origin}</bdi></span>
                <span>{linked?.tag ?? t(inbounds.isPending || inbounds.isError ? "Inbound Unknown" : "No Active WSS Inbound")}</span>
              </div>
              <AnimatePresence initial={false}>
                {!linked && w.status === "disabled" && <motion.div key="setup" {...reveal} className="space-y-2">
                  <p className="text-xs leading-6 text-[#FDFDFD]/75">{t(!data.setup_origin
                    ? "The local origin is not configured on this server."
                    : w.origin !== data.setup_origin ? "Choose the configured local origin for automatic setup"
                    : "Creates or reuses the matching inbound on 443, issues its internal certificate and replaces the Worker secret. The Worker stays disabled.")}</p>
                  <Button size="sm" disabled={locked || inbounds.isPending || inbounds.isError || data.setup_origin !== w.origin}
                    onClick={() => void run(w,"setup")}><ShieldCheck size={15}/>{t("Set Up Inbound And Certificate")}</Button>
                </motion.div>}
                {linked && !active && <motion.p key="ready" {...reveal} className="text-xs leading-6 text-[#FDFDFD]/75">{t("Check origin DNS and assign users before enabling the Worker.")}</motion.p>}
              </AnimatePresence>
              <div className="flex flex-wrap items-center gap-2">
                <Button size="sm" variant="secondary" disabled={locked} onClick={() => void run(w,"check")}><RefreshCw size={14}/>{t("Check Status")}</Button>
                {w.status === "unbound" && <Button size="sm" disabled={locked} onClick={() => void run(w,"attach")}>{t("Attach Domain")}</Button>}
                {(active || w.status === "disabled") && <Button size="sm" disabled={locked || (!active && !linked && data.setup_origin === w.origin)} onClick={() => void run(w,active ? "disable" : "enable")}>{t(active ? "Disable" : "Enable")}</Button>}
                <div className="ms-auto"><ConfirmAction disabled={locked} label={t("Delete Worker")} description={t("Delete {host} and its Worker from Cloudflare? The Didvan inbound will remain.", {host:w.host})} run={() => run(w,"delete")}/></div>
              </div>
            </Card>
          </motion.div>;
        })}
      </section>}
    </div>
  );
}
