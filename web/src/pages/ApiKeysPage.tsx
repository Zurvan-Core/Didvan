import { useI18n } from "@/lib/i18n";
import { useQuery } from "@tanstack/react-query";
import { Check, Copy, KeyRound, Trash2 } from "lucide-react";
import { motion } from "motion/react";
import { useState, type FormEvent } from "react";
import { toast } from "sonner";
import { CopyableField } from "@/components/ui/origin-inputs";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { systemApi, opsApi } from "@/lib/api";
import { SPRING_TACTILE, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
import { copyToClipboard, formatLabel } from "@/lib/utils";

export function ApiKeysPage() {
  const { t,locale } = useI18n();
  const [edge,setEdge] = useState("none");
  const {data:nodes}=useQuery({queryKey:["nodes"],queryFn:opsApi.listNodes});
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [keyName, setKeyName] = useState("Automation Client");
  const [keyScope, setKeyScope] = useState("provisioning");
  const [createdToken, setCreatedToken] = useState<string | null>(null);
  const [copiedSnippet, setCopiedSnippet] = useState<string | null>(null);

  const { data: keys, refetch: refetchKeys } = useQuery({
    queryKey: ["api-keys"],
    queryFn: systemApi.listApiKeys,
  });

  const handleCreateKey = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    try {
      const res = await systemApi.createApiKey(edge==="none"?keyName:"edge:"+edge,edge==="none"?keyScope:"read_only");
      setCreatedToken(res.raw_token);
      toast.success(t("Scoped API key generated"));
      void refetchKeys();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t("Failed to create API key"));
    }
  };

  const copySnippet = async (id: string, text: string) => {
    const ok = await copyToClipboard(text);
    if (ok) {
      setCopiedSnippet(id);
      toast.success(t("Copied to clipboard"));
      setTimeout(() => setCopiedSnippet(null), 1500);
    } else {
      toast.error(t("Clipboard unavailable"));
    }
  };

  const origin = typeof window !== "undefined" ? window.location.origin : "http://127.0.0.1:8443";
  const directCurl = `curl -s ${origin}/api/v1/users \\\n  -H "Authorization: Bearer dv_live_YOUR_API_KEY"`;
  const sessionCurl = `curl -s -c cookies.txt -X POST ${origin}/api/v1/auth/api-key \\\n  -H "Content-Type: application/json" \\\n  -d '{"api_key":"dv_live_YOUR_API_KEY"}'`;

  return (
    <motion.div variants={STAGGER_CONTAINER} initial="hidden" animate="show" className="space-y-5">
      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {t("apikeys.title")}
          </h1>
          <p className="text-xs text-[#6E6E6E]">
            {t("apikeys.subtitle")}
          </p>
        </div>
      </motion.div>

      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

      <motion.div variants={STAGGER_ITEM} className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Card className="lg:col-span-5 p-5 space-y-3.5">
          <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
            <KeyRound className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />{t("Generate Scoped API Key")}</div>
          <form onSubmit={handleCreateKey} className="space-y-3">
            <label className="text-xs">{locale==="fa"?"کاربرد کلید":"Key purpose"}</label>
            <AppSelect value={edge} onValueChange={v=>{setEdge(v);setCreatedToken(null);}} options={[
              {value:"none",label:locale==="fa"?"اتصال معمولی":"API integration"},
              ...(nodes??[]).filter(n=>!n.is_local).map(n=>({value:n.id,label:"Agent · "+n.name}))
            ]}/>
            {edge!=="none"?<p className="text-xs break-all">{locale==="fa"?"کلید مختص ارتباط Agent همین نود است.":"Agent key restricted to this node."} <bdi>edge:{edge}</bdi></p>:<>
            <div className="space-y-1.5">
              <label className="text-xs text-[#FDFDFD]/75">{t("Key Name")}</label>
              <Input
                required
                value={keyName}
                onChange={(e) => setKeyName(e.target.value)}
                placeholder="Billing Service"
              />
            </div>
            <div className="space-y-1.5">
              <label className="text-xs text-[#FDFDFD]/75">{t("Permission Scope")}</label>
              <AppSelect
                value={keyScope}
                onValueChange={setKeyScope}
                options={[
                  { value: "read_only", label: t("Read Only") },
                  { value: "provisioning", label: t("Provisioning") },
                  { value: "full_admin", label: t("Full Admin") },
                ]}
              />
            </div>
            </>}
            <Button type="submit" size="sm">{t("Generate Key")}</Button>
          </form>
          {createdToken && (
            <div className="pt-3 border-t border-[#6E6E6E]/25">
              <CopyableField label="Secret Token (Shown Once)" value={createdToken} />
            </div>
          )}
        </Card>

        <Card className="lg:col-span-7 p-5 space-y-3">
          <div className="flex items-center justify-between">
            <div className="text-sm font-medium text-[#FDFDFD]">{t("Active API Keys")}</div>
            <Badge tone="grey" className="font-mono">
              {(keys ?? []).length} Active
            </Badge>
          </div>
          <div className="space-y-2">
            {(keys ?? []).map((k) => (
              <div
                key={k.id}
                className="flex items-center justify-between rounded-lg bg-[#161616] px-4 py-3 text-xs"
              >
                <div className="space-y-1">
                  <div className="flex items-center gap-2">
                    <span className="font-semibold text-[#FDFDFD]">{k.name}</span>
                    <Badge tone="blue">{formatLabel(k.scope)}</Badge>
                  </div>
                  <div className="flex flex-wrap items-center gap-3 font-mono text-[11px] text-[#6E6E6E]">
                    <span>{k.key_prefix}••••••••</span>
                    <span>
                      {k.last_used_at
                        ? `Last Used: ${new Date(k.last_used_at).toLocaleString()}`
                        : "Never Used"}
                    </span>
                  </div>
                </div>
                <Button
                  size="icon"
                  variant="ghost"
                  onClick={async () => {
                    await systemApi.deleteApiKey(k.id);
                    toast.info(t("API key revoked"));
                    void refetchKeys();
                  }}
                >
                  <Trash2 className="h-3.5 w-3.5 text-[#F08700]" />
                </Button>
              </div>
            ))}
            {(keys ?? []).length === 0 && (
              <div className="rounded-lg bg-[#161616] px-4 py-6 text-center text-xs text-[#6E6E6E]">{t("No API keys created yet. Generate one to authenticate headless clients without a username or password.")}</div>
            )}
          </div>
        </Card>
      </motion.div>

      <motion.div variants={STAGGER_ITEM} className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <Card className="p-5 space-y-2.5">
          <div className="flex items-center justify-between">
            <div className="text-sm font-medium text-[#FDFDFD]">{t("Direct Header Authentication")}</div>
            <motion.button
              type="button"
              whileTap={{ scale: 0.96 }}
              transition={SPRING_TACTILE}
              onClick={() => void copySnippet("direct", directCurl)}
              className="inline-flex items-center gap-1.5 text-xs text-[#FDFDFD]/75 hover:text-[#FDFDFD] cursor-pointer border-0 bg-transparent"
            >
              {copiedSnippet === "direct" ? (
                <Check className="h-3.5 w-3.5 text-[#007BB5]" />
              ) : (
                <Copy className="h-3.5 w-3.5" />
              )}
              {copiedSnippet === "direct" ? "Copied" : "Copy"}
            </motion.button>
          </div>
          <p className="text-xs text-[#6E6E6E]">
            Send your key in the <code className="font-mono text-[#FDFDFD]">Authorization: Bearer</code> or{" "}
            <code className="font-mono text-[#FDFDFD]">X-API-Key</code> header on any endpoint—no CSRF header or login required.
          </p>
          <pre className="rounded-lg bg-[#161616] p-3 text-xs font-mono text-[#FDFDFD]/90 overflow-x-auto leading-relaxed">
            <code>{directCurl}</code>
          </pre>
        </Card>

        <Card className="p-5 space-y-2.5">
          <div className="flex items-center justify-between">
            <div className="text-sm font-medium text-[#FDFDFD]">{t("API Key Session Login (Full Admin Only)")}</div>
            <motion.button
              type="button"
              whileTap={{ scale: 0.96 }}
              transition={SPRING_TACTILE}
              onClick={() => void copySnippet("session", sessionCurl)}
              className="inline-flex items-center gap-1.5 text-xs text-[#FDFDFD]/75 hover:text-[#FDFDFD] cursor-pointer border-0 bg-transparent"
            >
              {copiedSnippet === "session" ? (
                <Check className="h-3.5 w-3.5 text-[#007BB5]" />
              ) : (
                <Copy className="h-3.5 w-3.5" />
              )}
              {copiedSnippet === "session" ? "Copied" : "Copy"}
            </motion.button>
          </div>
          <p className="text-xs text-[#6E6E6E]">
            Exchange an API key for a 24-hour <code className="font-mono text-[#FDFDFD]">didvan_session</code> cookie and CSRF token without username or password.
          </p>
          <pre className="rounded-lg bg-[#161616] p-3 text-xs font-mono text-[#FDFDFD]/90 overflow-x-auto leading-relaxed">
            <code>{sessionCurl}</code>
          </pre>
        </Card>
      </motion.div>
    </motion.div>
  );
}
