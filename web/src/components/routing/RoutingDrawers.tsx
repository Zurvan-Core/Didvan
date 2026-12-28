import { Background, Controls, ReactFlow, type Edge, type Node } from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { Check, Database, Globe, Link2, Plus, Server, Trash2, X, Zap } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useMemo, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { CountryFlag } from "@/components/ui/country-flag";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import type {
  InboundRecord,
  NodeRecord,
  OutboundRecord,
  RoutingRuleRecord,
  RuleSetRecord,
  SplitDnsConfig,
  UpsertOutboundRequest,
  UpsertRoutingRuleRequest,
} from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT, SPRING_TACTILE } from "@/lib/motion";
import { cn } from "@/lib/utils";
import {
  AVAILABLE_PROTOCOLS,
  SAMPLE_HY2_URI,
  SAMPLE_VLESS_URI,
  bi,
  buildWarpSettings,
  createEmptyOutboundSettings,
  createEmptyRuleMatch,
  formatProtocolLabel,
  getOutboundTone,
  isGroupProtocol,
  outboundAppliesToNode,
  parseOutboundSettings,
  parseOutboundUri,
  parseRuleMatch,
  ruleAppliesToNode,
  ruleHasMatchConditions,
  serializeOutboundSettings,
  serializeRuleMatch,
  type OutboundProtocol,
  type ParsedRuleMatch,
} from "./codec";

export { EditorDrawer } from "@/components/ui/editor-drawer";

function ChipListEditor({
  label,
  placeholder,
  values,
  onChange,
  quickSuggestions = [],
}: {
  label: string;
  placeholder: string;
  values: string[];
  onChange: (next: string[]) => void;
  quickSuggestions?: string[];
}) {
  const { locale } = useI18n();
  const [draft, setDraft] = useState("");

  const addValue = (raw: string) => {
    const tokens = raw
      .split(/[\s,]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (tokens.length === 0) return;
    const merged = [...values];
    for (const token of tokens) {
      if (!merged.includes(token)) merged.push(token);
    }
    onChange(merged);
    setDraft("");
  };

  return (
    <div className="space-y-2 rounded-xl border border-[#6E6E6E]/25 bg-[#1D1D1D] p-3">
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-[#FDFDFD]/85">{label}</span>
        <span className="text-[11px] font-mono tabular-nums text-[#FDFDFD]/65">
          {values.length}
        </span>
      </div>
      <div className="flex gap-2">
        <Input
          dir="ltr"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === ",") {
              e.preventDefault();
              addValue(draft);
            }
          }}
          placeholder={placeholder}
          className="h-9 text-xs font-mono"
        />
        <Button
          type="button"
          size="sm"
          variant="secondary"
          className="h-9 shrink-0"
          onClick={() => addValue(draft)}
        >
          <Plus className="h-3.5 w-3.5" strokeWidth={1.75} />
          {bi(locale, "افزودن", "Add")}
        </Button>
      </div>
      {values.length > 0 && (
        <div className="flex flex-wrap gap-1.5 pt-0.5">
          {values.map((item) => (
            <span
              key={item}
              dir="ltr"
              className="inline-flex items-center gap-1.5 rounded-md bg-[#007BB5] px-2 py-1 text-[11px] font-mono font-medium text-[#FDFDFD]"
            >
              <span>{item}</span>
              <button
                type="button"
                onClick={() => onChange(values.filter((v) => v !== item))}
                className="text-[#FDFDFD]/80 hover:text-[#FDFDFD] cursor-pointer border-0 bg-transparent p-0"
                aria-label={`Remove ${item}`}
              >
                <X className="h-3 w-3" strokeWidth={2} />
              </button>
            </span>
          ))}
        </div>
      )}
      {quickSuggestions.length > 0 && (
        <div className="flex flex-wrap gap-1.5 pt-1">
          {quickSuggestions.map((sg) => {
            const active = values.includes(sg);
            return (
              <button
                key={sg}
                type="button"
                dir="ltr"
                onClick={() =>
                  onChange(active ? values.filter((v) => v !== sg) : [...values, sg])
                }
                className={cn(
                  "inline-flex items-center gap-1 rounded-md px-2 py-1 text-[11px] font-mono border-0 cursor-pointer transition-[background-color,color] duration-150",
                  active
                    ? "bg-[#007BB5] text-[#FDFDFD]"
                    : "bg-[#161616] text-[#FDFDFD]/75 hover:bg-[#2B2B2B]",
                )}
              >
                {active && <Check className="h-3 w-3" strokeWidth={2.25} />}
                {sg}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function RuleBuilderForm({
  initial,
  defaultNodeIds,
  defaultInboundTags,
  nextPriority,
  nodes,
  inbounds,
  outbounds,
  ruleSets,
  busy,
  onSave,
  onCancel,
}: {
  initial: RoutingRuleRecord | null;
  defaultNodeIds: string[];
  defaultInboundTags: string[];
  nextPriority: number;
  nodes: NodeRecord[];
  inbounds: InboundRecord[];
  outbounds: OutboundRecord[];
  ruleSets: RuleSetRecord[];
  busy: boolean;
  onSave: (req: UpsertRoutingRuleRequest) => Promise<void>;
  onCancel: () => void;
}) {
  const { locale } = useI18n();
  const [name, setName] = useState(initial?.name ?? "");
  const [priority, setPriority] = useState(String(initial?.priority ?? nextPriority));
  const [enabled, setEnabled] = useState(initial?.is_enabled ?? true);
  const [nodeIds, setNodeIds] = useState<string[]>(initial?.node_ids ?? defaultNodeIds);
  const [match, setMatch] = useState<ParsedRuleMatch>(() =>
    initial
      ? parseRuleMatch(initial.match_json)
      : { ...createEmptyRuleMatch(), inbound: defaultInboundTags },
  );
  const [outboundTag, setOutboundTag] = useState(
    initial?.outbound_tag ??
      outbounds.find((ob) => ob.is_default)?.tag ??
      outbounds[0]?.tag ??
      "direct",
  );
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const visibleInbounds = useMemo(() => {
    if (nodeIds.length === 0) return inbounds;
    return inbounds.filter((ib) => nodeIds.includes(ib.node_id));
  }, [inbounds, nodeIds]);

  const toggleNode = (nodeId: string) => {
    setNodeIds((prev) => {
      const next = prev.includes(nodeId)
        ? prev.filter((id) => id !== nodeId)
        : [...prev, nodeId];
      if (next.length > 0) {
        const validTags = new Set(
          inbounds.filter((ib) => next.includes(ib.node_id)).map((ib) => ib.tag),
        );
        setMatch((old) => ({
          ...old,
          inbound: old.inbound.filter((tag) => validTags.has(tag)),
        }));
      }
      return next;
    });
  };

  const toggleInbound = (tag: string) => {
    setMatch((prev) => ({
      ...prev,
      inbound: prev.inbound.includes(tag)
        ? prev.inbound.filter((t) => t !== tag)
        : [...prev.inbound, tag],
    }));
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    if (!name.trim()) {
      setErrorMsg(bi(locale, "نام قانون الزامی است.", "Rule name is required."));
      return;
    }
    if (!ruleHasMatchConditions(match) && match.inbound.length === 0) {
      setErrorMsg(
        bi(
          locale,
          "حداقل یک شرط تطبیق یا یک Inbound انتخاب کنید.",
          "Add at least one match condition or select an inbound scope.",
        ),
      );
      return;
    }
    try {
      await onSave({
        priority: Math.max(1, Number.parseInt(priority, 10) || nextPriority),
        name: name.trim(),
        match_json: serializeRuleMatch(match),
        outbound_tag: outboundTag,
        is_enabled: enabled,
        node_ids: nodeIds,
      });
    } catch (err) {
      setErrorMsg(
        err instanceof Error
          ? err.message
          : bi(locale, "ذخیره قانون ناموفق بود.", "Failed to save routing rule."),
      );
    }
  };

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

      <div className="grid grid-cols-1 sm:grid-cols-12 gap-3">
        <div className="sm:col-span-8 space-y-1.5">
          <label className="block text-xs font-medium text-[#FDFDFD]/80">
            {bi(locale, "نام قانون", "Rule Name")}
          </label>
          <Input
            required
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder={bi(locale, "مثلاً: هدایت OpenAI به WARP", "e.g. OpenAI via WARP")}
          />
        </div>
        <div className="sm:col-span-4 space-y-1.5">
          <label className="block text-xs font-medium text-[#FDFDFD]/80">
            {bi(locale, "اولویت", "Priority")}
          </label>
          <Input
            type="number"
            min={1}
            dir="ltr"
            value={priority}
            onChange={(e) => setPriority(e.target.value)}
            className="font-mono tabular-nums"
          />
        </div>
      </div>

      <div className="flex items-center justify-between gap-3 rounded-xl border border-[#6E6E6E]/25 bg-[#161616] px-3.5 py-2.5">
        <div>
          <div className="text-xs font-medium text-[#FDFDFD]">
            {bi(locale, "وضعیت اجرای قانون", "Rule Active State")}
          </div>
          <div className="text-[11px] text-[#FDFDFD]/65">
            {bi(
              locale,
              "قوانین غیرفعال در ترتیب اولویت باقی می‌مانند اما اعمال نمی‌شوند.",
              "Disabled rules keep their priority slot without matching traffic.",
            )}
          </div>
        </div>
        <Switch checked={enabled} onCheckedChange={setEnabled} />
      </div>

      <div className="space-y-2">
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-medium text-[#FDFDFD]/80">
            {bi(locale, "دامنه اجرا روی نودها", "Target Nodes")}
          </span>
          <span className="text-[11px] text-[#FDFDFD]/65">
            {nodeIds.length === 0
              ? bi(locale, "اعمال روی همه نودها", "Applies To All Nodes")
              : bi(locale, `${nodeIds.length} نود انتخاب شده`, `${nodeIds.length} Selected`)}
          </span>
        </div>
        <div className="flex flex-wrap gap-1.5">
          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            transition={SPRING_TACTILE}
            onClick={() => setNodeIds([])}
            className={cn(
              "inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium border-0 cursor-pointer transition-[background-color,color] duration-150",
              nodeIds.length === 0
                ? "bg-[#007BB5] text-[#FDFDFD]"
                : "bg-[#161616] text-[#FDFDFD]/75 hover:bg-[#2B2B2B]",
            )}
          >
            <Server className="h-3.5 w-3.5" strokeWidth={1.75} />
            {bi(locale, "همه نودها", "All Nodes")}
          </motion.button>
          {nodes.map((node) => {
            const selected = nodeIds.includes(node.id);
            return (
              <motion.button
                key={node.id}
                type="button"
                whileTap={{ scale: 0.97 }}
                transition={SPRING_TACTILE}
                onClick={() => toggleNode(node.id)}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium border-0 cursor-pointer transition-[background-color,color] duration-150",
                  selected
                    ? "bg-[#007BB5] text-[#FDFDFD]"
                    : "bg-[#161616] text-[#FDFDFD]/80 hover:bg-[#2B2B2B]",
                )}
              >
                <CountryFlag code={node.country_code} size="sm" />
                <span className="font-mono" dir="ltr">
                  {node.name}
                </span>
              </motion.button>
            );
          })}
        </div>
      </div>

      <div className="space-y-2">
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-medium text-[#FDFDFD]/80">
            {bi(locale, "اینباندهای هدف", "Target Inbounds")}
          </span>
          <span className="text-[11px] text-[#FDFDFD]/65">
            {match.inbound.length === 0
              ? bi(locale, "همه اینباندها", "All Inbounds")
              : bi(
                  locale,
                  `${match.inbound.length} اینباند انتخاب شده`,
                  `${match.inbound.length} Selected`,
                )}
          </span>
        </div>
        <div className="flex flex-wrap gap-1.5 max-h-32 overflow-y-auto rounded-xl border border-[#6E6E6E]/25 bg-[#161616] p-2.5">
          <button
            type="button"
            onClick={() => setMatch((prev) => ({ ...prev, inbound: [] }))}
            className={cn(
              "inline-flex items-center gap-1 rounded-md px-2.5 py-1 text-[11px] font-medium border-0 cursor-pointer",
              match.inbound.length === 0
                ? "bg-[#007BB5] text-[#FDFDFD]"
                : "bg-[#242424] text-[#FDFDFD]/75 hover:bg-[#2B2B2B]",
            )}
          >
            {bi(locale, "همه اینباندها", "All Inbounds")}
          </button>
          {visibleInbounds.map((ib) => {
            const active = match.inbound.includes(ib.tag);
            return (
              <button
                key={ib.id}
                type="button"
                dir="ltr"
                onClick={() => toggleInbound(ib.tag)}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-[11px] font-mono border-0 cursor-pointer transition-[background-color,color] duration-150",
                  active
                    ? "bg-[#007BB5] text-[#FDFDFD]"
                    : "bg-[#242424] text-[#FDFDFD]/80 hover:bg-[#2B2B2B]",
                )}
              >
                {active && <Check className="h-3 w-3" strokeWidth={2.25} />}
                <span>{ib.tag}</span>
                <span className="opacity-70 tabular-nums">:{ib.port}</span>
              </button>
            );
          })}
          {visibleInbounds.length === 0 && (
            <span className="text-[11px] text-[#FDFDFD]/60 px-1 py-1">
              {bi(locale, "اینباندی روی نودهای انتخابی ثبت نشده است.", "No inbounds on selected nodes.")}
            </span>
          )}
        </div>
      </div>

      <div className="space-y-2.5">
        <div className="text-xs font-medium text-[#FDFDFD]/80">
          {bi(locale, "شرط‌های تطبیق بصری", "Visual Match Conditions")}
        </div>
        <ChipListEditor
          label={bi(locale, "مجموعه قوانین (.zrs Rule-Sets)", ".zrs Rule-Sets")}
          placeholder="geosite-ir"
          values={match.ruleSets}
          onChange={(ruleSets) => setMatch({ ...match, ruleSets })}
          quickSuggestions={ruleSets.map((rs) => rs.tag)}
        />
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <ChipListEditor
            label={bi(locale, "پسوند دامنه", "Domain Suffix")}
            placeholder=".ir, .openai.com"
            values={match.domainSuffix}
            onChange={(domainSuffix) => setMatch({ ...match, domainSuffix })}
          />
          <ChipListEditor
            label={bi(locale, "رنج IP / CIDR", "IP CIDR")}
            placeholder="10.0.0.0/8"
            values={match.ipCidr}
            onChange={(ipCidr) => setMatch({ ...match, ipCidr })}
          />
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <ChipListEditor
            label={bi(locale, "دامنه‌های دقیق", "Exact Domains")}
            placeholder="chatgpt.com"
            values={match.domains}
            onChange={(domains) => setMatch({ ...match, domains })}
          />
          <ChipListEditor
            label={bi(locale, "کلیدواژه دامنه", "Domain Keyword")}
            placeholder="openai, telegram"
            values={match.domainKeyword}
            onChange={(domainKeyword) => setMatch({ ...match, domainKeyword })}
          />
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <ChipListEditor
            label={bi(locale, "پروتکل تشخیص‌داده‌شده", "Sniffed Protocol")}
            placeholder="bittorrent"
            values={match.protocols}
            onChange={(protocols) => setMatch({ ...match, protocols })}
            quickSuggestions={AVAILABLE_PROTOCOLS}
          />
          <ChipListEditor
            label={bi(locale, "پورت مقصد", "Destination Port")}
            placeholder="443, 80"
            values={match.ports}
            onChange={(ports) => setMatch({ ...match, ports })}
            quickSuggestions={["80", "443", "53", "6881"]}
          />
        </div>
      </div>

      <div className="space-y-2 rounded-xl border border-[#6E6E6E]/25 bg-[#161616] p-3.5">
        <label className="block text-xs font-medium text-[#FDFDFD]/85">
          {bi(locale, "خروجی مقصد", "Target Outbound")}
        </label>
        <AppSelect
          value={outboundTag}
          onValueChange={setOutboundTag}
          options={outbounds.map((ob) => ({
            value: ob.tag,
            label: `${ob.tag} (${formatProtocolLabel(ob.protocol)})`,
          }))}
        />
        <div className="flex flex-wrap gap-1.5 pt-1">
          {outbounds.slice(0, 5).map((ob) => (
            <button
              key={ob.id}
              type="button"
              onClick={() => setOutboundTag(ob.tag)}
              className={cn(
                "rounded-md px-2.5 py-1 text-[11px] font-mono border-0 cursor-pointer",
                outboundTag === ob.tag
                  ? getOutboundTone(ob.tag, outbounds) === "orange"
                    ? "bg-[#F08700] text-[#1D1D1D] font-semibold"
                    : getOutboundTone(ob.tag, outbounds) === "grey"
                      ? "bg-[#6E6E6E] text-[#FDFDFD]"
                      : "bg-[#007BB5] text-[#FDFDFD]"
                  : "bg-[#242424] text-[#FDFDFD]/75 hover:bg-[#2B2B2B]",
              )}
            >
              {ob.tag}
            </button>
          ))}
        </div>
      </div>

      <div className="flex items-center justify-end gap-2 pt-2 border-t border-[#6E6E6E]/25">
        <Button type="button" variant="ghost" disabled={busy} onClick={onCancel}>
          {bi(locale, "انصراف", "Cancel")}
        </Button>
        <Button type="submit" disabled={busy}>
          {initial
            ? bi(locale, "ذخیره تغییرات قانون", "Save Rule Changes")
            : bi(locale, "افزودن قانون مسیریابی", "Create Routing Rule")}
        </Button>
      </div>
    </form>
  );
}

export function OutboundEditorForm({
  initial,
  defaultNodeIds,
  nodes,
  outbounds,
  busy,
  onSave,
  onCancel,
}: {
  initial: OutboundRecord | null;
  defaultNodeIds: string[];
  nodes: NodeRecord[];
  outbounds: OutboundRecord[];
  busy: boolean;
  onSave: (req: UpsertOutboundRequest) => Promise<void>;
  onCancel: () => void;
}) {
  const { locale } = useI18n();
  const [uriInput, setUriInput] = useState("");
  const [tag, setTag] = useState(initial?.tag ?? "");
  const [protocol, setProtocol] = useState<OutboundProtocol>(
    (initial?.protocol as OutboundProtocol) || "vless",
  );
  const [nodeIds, setNodeIds] = useState<string[]>(initial?.node_ids ?? defaultNodeIds);
  const [isDefault, setIsDefault] = useState(initial?.is_default ?? false);
  const [settings, setSettings] = useState(() =>
    initial
      ? parseOutboundSettings(initial.settings_json)
      : createEmptyOutboundSettings(),
  );
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const importFromUri = (raw: string) => {
    setErrorMsg(null);
    const result = parseOutboundUri(raw, locale);
    if (!result.ok) {
      setErrorMsg(result.error);
      return;
    }
    setTag(result.tag);
    setProtocol(result.protocol);
    setSettings(result.settings);
    toast.success(
      bi(
        locale,
        `لینک ${formatProtocolLabel(result.protocol)} با موفقیت خوانده شد`,
        `Imported ${formatProtocolLabel(result.protocol)} link`,
      ),
    );
  };

  const fillWarpPreset = () => {
    setTag((prev) => prev.trim() || "warp-cf");
    setProtocol("wireguard");
    setSettings(buildWarpSettings());
    setErrorMsg(null);
    toast.success(bi(locale, "تنظیمات Cloudflare WARP اعمال شد", "Cloudflare WARP preset applied"));
  };

  const toggleNode = (nodeId: string) => {
    setNodeIds((prev) =>
      prev.includes(nodeId) ? prev.filter((id) => id !== nodeId) : [...prev, nodeId],
    );
  };

  const toggleMember = (memberTag: string) => {
    setSettings((prev) => ({
      ...prev,
      groupMembers: prev.groupMembers.includes(memberTag)
        ? prev.groupMembers.filter((t) => t !== memberTag)
        : [...prev.groupMembers, memberTag],
    }));
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    const cleanTag = tag.trim();
    if (!cleanTag) {
      setErrorMsg(bi(locale, "تگ خروجی الزامی است.", "Outbound tag is required."));
      return;
    }
    if (protocol === "vless" && (!settings.address.trim() || !settings.uuid.trim())) {
      setErrorMsg(
        bi(locale, "برای VLESS آدرس سرور و UUID الزامی است.", "VLESS requires host and UUID."),
      );
      return;
    }
    if (protocol === "hysteria2" && (!settings.address.trim() || !settings.password.trim())) {
      setErrorMsg(
        bi(
          locale,
          "برای Hysteria 2 آدرس سرور و رمز عبور الزامی است.",
          "Hysteria 2 requires host and password.",
        ),
      );
      return;
    }
    if (isGroupProtocol(protocol) && settings.groupMembers.length === 0) {
      setErrorMsg(
        bi(
          locale,
          "حداقل یک عضو برای گروه خروجی انتخاب کنید.",
          "Select at least one outbound group member.",
        ),
      );
      return;
    }
    try {
      await onSave({
        tag: cleanTag,
        protocol,
        settings_json: serializeOutboundSettings(protocol, settings),
        is_default: isDefault,
        node_ids: nodeIds,
      });
    } catch (err) {
      setErrorMsg(
        err instanceof Error
          ? err.message
          : bi(locale, "ذخیره خروجی ناموفق بود.", "Failed to save outbound."),
      );
    }
  };

  const candidateMembers = outbounds.filter(
    (ob) => ob.tag !== tag.trim() && !isGroupProtocol(ob.protocol),
  );

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

      <div className="rounded-xl border border-[#6E6E6E]/30 bg-[#161616] p-3.5 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1.5 text-xs font-medium text-[#FDFDFD]">
            <Link2 className="h-3.5 w-3.5 text-[#007BB5]" strokeWidth={1.75} />
            {bi(locale, "ایمپورت سریع از لینک vless:// یا hy2://", "Quick Import From URI")}
          </span>
          <div className="flex flex-wrap gap-1.5">
            <Button
              type="button"
              size="sm"
              variant="ghost"
              className="h-7 px-2 text-[11px] bg-[#242424]"
              onClick={() => {
                setUriInput(SAMPLE_VLESS_URI);
                importFromUri(SAMPLE_VLESS_URI);
              }}
            >
              {bi(locale, "نمونه VLESS", "Sample VLESS")}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              className="h-7 px-2 text-[11px] bg-[#242424]"
              onClick={() => {
                setUriInput(SAMPLE_HY2_URI);
                importFromUri(SAMPLE_HY2_URI);
              }}
            >
              {bi(locale, "نمونه HY2", "Sample HY2")}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="danger"
              className="h-7 px-2.5 text-[11px]"
              onClick={fillWarpPreset}
            >
              <Zap className="h-3 w-3" strokeWidth={2} />
              WARP Preset
            </Button>
          </div>
        </div>
        <div className="flex gap-2">
          <Input
            dir="ltr"
            value={uriInput}
            onChange={(e) => setUriInput(e.target.value)}
            placeholder="vless://... or hy2://..."
            className="h-9 text-xs font-mono"
          />
          <Button
            type="button"
            size="sm"
            variant="secondary"
            className="h-9 shrink-0"
            onClick={() => importFromUri(uriInput)}
          >
            {bi(locale, "خواندن لینک", "Import")}
          </Button>
        </div>
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
        <div className="space-y-1.5">
          <label className="block text-xs font-medium text-[#FDFDFD]/80">
            {bi(locale, "تگ خروجی", "Outbound Tag")}
          </label>
          <Input
            dir="ltr"
            required
            value={tag}
            onChange={(e) => setTag(e.target.value)}
            placeholder="de-fra-exit"
            className="font-mono"
          />
        </div>
        <div className="space-y-1.5">
          <label className="block text-xs font-medium text-[#FDFDFD]/80">
            {bi(locale, "پروتکل / نوع", "Protocol Type")}
          </label>
          <AppSelect
            value={protocol}
            onValueChange={(v) => setProtocol(v as OutboundProtocol)}
            options={[
              { value: "vless", label: "VLESS (Chain Exit)" },
              { value: "hysteria2", label: "Hysteria 2 (Chain Exit)" },
              { value: "wireguard", label: "WireGuard / WARP" },
              { value: "direct", label: "Direct" },
              { value: "block", label: "Block" },
              { value: "selector", label: "Selector Group" },
              { value: "urltest", label: "URLTest Group" },
              { value: "fallback", label: "Fallback Group" },
              { value: "load_balancer", label: "Load Balancer Group" },
            ]}
          />
        </div>
      </div>

      <div className="space-y-2">
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-medium text-[#FDFDFD]/80">
            {bi(locale, "اجرا روی کدام نودها؟", "Assigned Nodes")}
          </span>
          <span className="text-[11px] text-[#FDFDFD]/65">
            {nodeIds.length === 0
              ? bi(locale, "همه نودها", "All Nodes")
              : bi(locale, `${nodeIds.length} نود خاص`, `${nodeIds.length} Specific`)}
          </span>
        </div>
        <div className="flex flex-wrap gap-1.5">
          <button
            type="button"
            onClick={() => setNodeIds([])}
            className={cn(
              "inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium border-0 cursor-pointer",
              nodeIds.length === 0
                ? "bg-[#007BB5] text-[#FDFDFD]"
                : "bg-[#161616] text-[#FDFDFD]/75 hover:bg-[#2B2B2B]",
            )}
          >
            {bi(locale, "همه نودها", "All Nodes")}
          </button>
          {nodes.map((node) => {
            const active = nodeIds.includes(node.id);
            return (
              <button
                key={node.id}
                type="button"
                onClick={() => toggleNode(node.id)}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium border-0 cursor-pointer",
                  active
                    ? "bg-[#007BB5] text-[#FDFDFD]"
                    : "bg-[#161616] text-[#FDFDFD]/80 hover:bg-[#2B2B2B]",
                )}
              >
                <CountryFlag code={node.country_code} size="sm" />
                <span className="font-mono" dir="ltr">
                  {node.name}
                </span>
              </button>
            );
          })}
        </div>
      </div>

      <AnimatePresence mode="wait" initial={false}>
        {protocol === "vless" && (
          <motion.div
            key="vless"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="space-y-3 rounded-xl border border-[#6E6E6E]/25 bg-[#1D1D1D] p-3.5"
          >
            <div className="grid grid-cols-1 sm:grid-cols-12 gap-2.5">
              <div className="sm:col-span-8 space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">
                  {bi(locale, "آدرس سرور", "Server Address")}
                </label>
                <Input
                  dir="ltr"
                  value={settings.address}
                  onChange={(e) => setSettings({ ...settings, address: e.target.value })}
                  placeholder="185.214.68.14"
                  className="h-9 font-mono text-xs"
                />
              </div>
              <div className="sm:col-span-4 space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">
                  {bi(locale, "پورت", "Port")}
                </label>
                <Input
                  dir="ltr"
                  value={settings.port}
                  onChange={(e) => setSettings({ ...settings, port: e.target.value })}
                  placeholder="443"
                  className="h-9 font-mono text-xs tabular-nums"
                />
              </div>
            </div>
            <div className="space-y-1">
              <label className="block text-[11px] text-[#FDFDFD]/75">UUID</label>
              <Input
                dir="ltr"
                value={settings.uuid}
                onChange={(e) => setSettings({ ...settings, uuid: e.target.value })}
                placeholder="00000000-0000-4000-8000-000000000000"
                className="h-9 font-mono text-xs"
              />
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">Security</label>
                <AppSelect
                  value={settings.security}
                  onValueChange={(security) => setSettings({ ...settings, security })}
                  className="h-9 text-xs"
                  options={[
                    { value: "reality", label: "Reality" },
                    { value: "tls", label: "TLS" },
                    { value: "none", label: "None" },
                  ]}
                />
              </div>
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">Transport</label>
                <AppSelect
                  value={settings.transport}
                  onValueChange={(transport) => setSettings({ ...settings, transport })}
                  className="h-9 text-xs"
                  options={[
                    { value: "tcp", label: "TCP" },
                    { value: "ws", label: "WebSocket" },
                    { value: "grpc", label: "gRPC" },
                    { value: "xhttp", label: "xHTTP" },
                  ]}
                />
              </div>
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">Fingerprint</label>
                <AppSelect
                  value={settings.fingerprint}
                  onValueChange={(fingerprint) => setSettings({ ...settings, fingerprint })}
                  className="h-9 text-xs"
                  options={[
                    { value: "chrome", label: "Chrome" },
                    { value: "firefox", label: "Firefox" },
                    { value: "safari", label: "Safari" },
                    { value: "random", label: "Random" },
                  ]}
                />
              </div>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">SNI</label>
                <Input
                  dir="ltr"
                  value={settings.sni}
                  onChange={(e) => setSettings({ ...settings, sni: e.target.value })}
                  placeholder="www.cloudflare.com"
                  className="h-9 font-mono text-xs"
                />
              </div>
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">Short ID</label>
                <Input
                  dir="ltr"
                  value={settings.shortId}
                  onChange={(e) => setSettings({ ...settings, shortId: e.target.value })}
                  placeholder="a1b2c3d4"
                  className="h-9 font-mono text-xs"
                />
              </div>
            </div>
            {settings.security === "reality" && (
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">Reality Public Key</label>
                <Input
                  dir="ltr"
                  value={settings.publicKey}
                  onChange={(e) => setSettings({ ...settings, publicKey: e.target.value })}
                  className="h-9 font-mono text-xs"
                />
              </div>
            )}
            {settings.transport === "ws" && (
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">WS Path</label>
                <Input
                  dir="ltr"
                  value={settings.wsPath}
                  onChange={(e) => setSettings({ ...settings, wsPath: e.target.value })}
                  placeholder="/ws"
                  className="h-9 font-mono text-xs"
                />
              </div>
            )}
          </motion.div>
        )}

        {protocol === "hysteria2" && (
          <motion.div
            key="hysteria2"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="space-y-3 rounded-xl border border-[#6E6E6E]/25 bg-[#1D1D1D] p-3.5"
          >
            <div className="grid grid-cols-1 sm:grid-cols-12 gap-2.5">
              <div className="sm:col-span-8 space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">
                  {bi(locale, "آدرس سرور", "Server Address")}
                </label>
                <Input
                  dir="ltr"
                  value={settings.address}
                  onChange={(e) => setSettings({ ...settings, address: e.target.value })}
                  placeholder="65.109.44.19"
                  className="h-9 font-mono text-xs"
                />
              </div>
              <div className="sm:col-span-4 space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">
                  {bi(locale, "پورت", "Port")}
                </label>
                <Input
                  dir="ltr"
                  value={settings.port}
                  onChange={(e) => setSettings({ ...settings, port: e.target.value })}
                  placeholder="8443"
                  className="h-9 font-mono text-xs tabular-nums"
                />
              </div>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">
                  {bi(locale, "رمز عبور", "Auth Password")}
                </label>
                <Input
                  dir="ltr"
                  value={settings.password}
                  onChange={(e) => setSettings({ ...settings, password: e.target.value })}
                  className="h-9 font-mono text-xs"
                />
              </div>
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">SNI</label>
                <Input
                  dir="ltr"
                  value={settings.sni}
                  onChange={(e) => setSettings({ ...settings, sni: e.target.value })}
                  className="h-9 font-mono text-xs"
                />
              </div>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">Obfuscation</label>
                <AppSelect
                  value={settings.obfs}
                  onValueChange={(obfs) => setSettings({ ...settings, obfs })}
                  className="h-9 text-xs"
                  options={[
                    { value: "none", label: "None" },
                    { value: "salamander", label: "Salamander" },
                  ]}
                />
              </div>
              {settings.obfs !== "none" && (
                <div className="space-y-1">
                  <label className="block text-[11px] text-[#FDFDFD]/75">Obfs Password</label>
                  <Input
                    dir="ltr"
                    value={settings.obfsPassword}
                    onChange={(e) => setSettings({ ...settings, obfsPassword: e.target.value })}
                    className="h-9 font-mono text-xs"
                  />
                </div>
              )}
            </div>
          </motion.div>
        )}

        {protocol === "wireguard" && (
          <motion.div
            key="wireguard"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="space-y-3 rounded-xl border border-[#6E6E6E]/25 bg-[#1D1D1D] p-3.5"
          >
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">Endpoint</label>
                <Input
                  dir="ltr"
                  value={settings.wgEndpoint}
                  onChange={(e) => setSettings({ ...settings, wgEndpoint: e.target.value })}
                  className="h-9 font-mono text-xs"
                />
              </div>
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">Local Address</label>
                <Input
                  dir="ltr"
                  value={settings.wgLocalAddress}
                  onChange={(e) => setSettings({ ...settings, wgLocalAddress: e.target.value })}
                  className="h-9 font-mono text-xs"
                />
              </div>
            </div>
            <div className="space-y-1">
              <label className="block text-[11px] text-[#FDFDFD]/75">Private Key</label>
              <Input
                dir="ltr"
                value={settings.wgPrivateKey}
                onChange={(e) => setSettings({ ...settings, wgPrivateKey: e.target.value })}
                className="h-9 font-mono text-xs"
              />
            </div>
            <div className="space-y-1">
              <label className="block text-[11px] text-[#FDFDFD]/75">Peer Public Key</label>
              <Input
                dir="ltr"
                value={settings.wgPeerPublicKey}
                onChange={(e) => setSettings({ ...settings, wgPeerPublicKey: e.target.value })}
                className="h-9 font-mono text-xs"
              />
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">MTU</label>
                <Input
                  dir="ltr"
                  value={settings.wgMtu}
                  onChange={(e) => setSettings({ ...settings, wgMtu: e.target.value })}
                  className="h-9 font-mono text-xs tabular-nums"
                />
              </div>
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/75">Reserved Bytes</label>
                <Input
                  dir="ltr"
                  value={settings.wgReserved}
                  onChange={(e) => setSettings({ ...settings, wgReserved: e.target.value })}
                  placeholder="0, 0, 0"
                  className="h-9 font-mono text-xs tabular-nums"
                />
              </div>
            </div>
          </motion.div>
        )}

        {isGroupProtocol(protocol) && (
          <motion.div
            key="group"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="space-y-3 rounded-xl border border-[#6E6E6E]/25 bg-[#1D1D1D] p-3.5"
          >
            <div className="space-y-1.5">
              <div className="text-[11px] font-medium text-[#FDFDFD]/80">
                {bi(locale, "اعضای گروه خروجی", "Group Members")}
              </div>
              <div className="flex flex-wrap gap-1.5">
                {candidateMembers.map((ob) => {
                  const active = settings.groupMembers.includes(ob.tag);
                  return (
                    <button
                      key={ob.id}
                      type="button"
                      dir="ltr"
                      onClick={() => toggleMember(ob.tag)}
                      className={cn(
                        "inline-flex items-center gap-1.5 rounded-md px-2.5 py-1.5 text-xs font-mono border-0 cursor-pointer",
                        active
                          ? "bg-[#007BB5] text-[#FDFDFD]"
                          : "bg-[#161616] text-[#FDFDFD]/75 hover:bg-[#2B2B2B]",
                      )}
                    >
                      {active && <Check className="h-3 w-3" strokeWidth={2.25} />}
                      {ob.tag}
                    </button>
                  );
                })}
              </div>
            </div>
            {(protocol === "urltest" || protocol === "fallback") && (
              <div className="grid grid-cols-1 sm:grid-cols-12 gap-2.5">
                <div className="sm:col-span-8 space-y-1">
                  <label className="block text-[11px] text-[#FDFDFD]/75">Health Probe URL</label>
                  <Input
                    dir="ltr"
                    value={settings.probeUrl}
                    onChange={(e) => setSettings({ ...settings, probeUrl: e.target.value })}
                    className="h-9 font-mono text-xs"
                  />
                </div>
                <div className="sm:col-span-4 space-y-1">
                  <label className="block text-[11px] text-[#FDFDFD]/75">Interval</label>
                  <Input
                    dir="ltr"
                    value={settings.probeInterval}
                    onChange={(e) => setSettings({ ...settings, probeInterval: e.target.value })}
                    className="h-9 font-mono text-xs"
                  />
                </div>
              </div>
            )}
          </motion.div>
        )}

        {(protocol === "direct" || protocol === "block") && (
          <motion.div
            key="simple"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="rounded-xl border border-[#6E6E6E]/25 bg-[#1D1D1D] px-3.5 py-3 text-xs text-[#FDFDFD]/75"
          >
            {protocol === "direct"
              ? bi(
                  locale,
                  "ترافیک بدون رمزگذاری اضافه، مستقیم از کارت شبکه سرور خارج می‌شود.",
                  "Traffic leaves directly from the host network interface without chaining.",
                )
              : bi(
                  locale,
                  "اتصال بلافاصله رد می‌شود و هیچ ترافیکی از سرور خارج نمی‌شود.",
                  "Matched sessions are dropped immediately with no egress.",
                )}
          </motion.div>
        )}
      </AnimatePresence>

      {!isGroupProtocol(protocol) && protocol !== "block" && (
        <div className="space-y-1.5">
          <label className="block text-xs font-medium text-[#FDFDFD]/80">
            {bi(locale, "زنجیره عبور از خروجی دیگر (Detour اختیاری)", "Upstream Detour (Optional)")}
          </label>
          <AppSelect
            value={settings.detour || "__none__"}
            onValueChange={(v) => setSettings({ ...settings, detour: v === "__none__" ? "" : v })}
            options={[
              { value: "__none__", label: bi(locale, "بدون Detour", "No Detour") },
              ...outbounds
                .filter((ob) => ob.tag !== tag.trim() && ob.protocol !== "block")
                .map((ob) => ({ value: ob.tag, label: ob.tag })),
            ]}
          />
        </div>
      )}

      <div className="flex items-center justify-between gap-3 rounded-xl border border-[#6E6E6E]/25 bg-[#161616] px-3.5 py-2.5">
        <div>
          <div className="text-xs font-medium text-[#FDFDFD]">
            {bi(locale, "تنظیم به‌عنوان خروجی پیش‌فرض نهایی", "Set As Default Final Outbound")}
          </div>
          <div className="text-[11px] text-[#FDFDFD]/65">
            {bi(
              locale,
              "ترافیکی که با هیچ قانونی منطبق نشود از این خروجی عبور می‌کند.",
              "Unmatched traffic falls back to this outbound.",
            )}
          </div>
        </div>
        <Switch checked={isDefault} onCheckedChange={setIsDefault} />
      </div>

      <div className="flex items-center justify-end gap-2 pt-2 border-t border-[#6E6E6E]/25">
        <Button type="button" variant="ghost" disabled={busy} onClick={onCancel}>
          {bi(locale, "انصراف", "Cancel")}
        </Button>
        <Button type="submit" disabled={busy}>
          {initial
            ? bi(locale, "ذخیره خروجی", "Save Outbound")
            : bi(locale, "ساخت خروجی", "Create Outbound")}
        </Button>
      </div>
    </form>
  );
}

export function RuleMatchChips({ rule }: { rule: RoutingRuleRecord }) {
  const { locale } = useI18n();
  const m = parseRuleMatch(rule.match_json);
  const chips: Array<{ key: string; label: string; tone: "blue" | "grey" | "orange" }> = [];
  m.ruleSets.forEach((v) => chips.push({ key: `rs-${v}`, label: v, tone: "blue" }));
  m.ipCidr.forEach((v) => chips.push({ key: `ip-${v}`, label: v, tone: "orange" }));
  m.domainSuffix.forEach((v) => chips.push({ key: `sfx-${v}`, label: `*${v}`, tone: "grey" }));
  m.domains.forEach((v) => chips.push({ key: `dom-${v}`, label: v, tone: "grey" }));
  m.domainKeyword.forEach((v) => chips.push({ key: `kw-${v}`, label: `~${v}`, tone: "grey" }));
  m.protocols.forEach((v) => chips.push({ key: `pr-${v}`, label: `proto:${v}`, tone: "orange" }));
  m.ports.forEach((v) => chips.push({ key: `pt-${v}`, label: `port:${v}`, tone: "grey" }));

  if (chips.length === 0) {
    return (
      <span className="text-[11px] text-[#FDFDFD]/65">
        {m.inbound.length > 0
          ? bi(locale, "تمام ترافیک اینباند انتخاب‌شده", "All Traffic From Selected Inbounds")
          : bi(locale, "بدون شرط صریح", "No Match Criteria")}
      </span>
    );
  }

  const shown = chips.slice(0, 5);
  const rest = chips.length - shown.length;

  return (
    <div className="flex flex-wrap items-center gap-1" dir="ltr">
      {shown.map((chip) => (
        <span
          key={chip.key}
          className={cn(
            "inline-flex items-center rounded px-1.5 py-0.5 text-[10px] font-mono tabular-nums",
            chip.tone === "blue"
              ? "bg-[#007BB5] text-[#FDFDFD]"
              : chip.tone === "orange"
                ? "bg-[#F08700] text-[#1D1D1D] font-semibold"
                : "bg-[#161616] border border-[#6E6E6E]/35 text-[#FDFDFD]/85",
          )}
        >
          {chip.label}
        </span>
      ))}
      {rest > 0 && (
        <span className="inline-flex items-center rounded bg-[#6E6E6E] px-1.5 py-0.5 text-[10px] font-mono tabular-nums text-[#FDFDFD]">
          +{rest}
        </span>
      )}
    </div>
  );
}

export function ScopeBadges({
  nodeIds,
  inboundTags,
  nodes,
}: {
  nodeIds: string[];
  inboundTags: string[];
  nodes: NodeRecord[];
}) {
  const { locale } = useI18n();
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {nodeIds.length === 0 ? (
        <span className="inline-flex items-center gap-1 rounded bg-[#6E6E6E] px-1.5 py-0.5 text-[10px] font-medium text-[#FDFDFD]">
          <Server className="h-2.5 w-2.5" strokeWidth={2} />
          {bi(locale, "همه نودها", "All Nodes")}
        </span>
      ) : (
        nodeIds.map((nid) => {
          const node = nodes.find((n) => n.id === nid);
          if (!node) return null;
          return (
            <span
              key={nid}
              dir="ltr"
              className="inline-flex items-center gap-1 rounded bg-[#161616] border border-[#6E6E6E]/40 px-1.5 py-0.5 text-[10px] font-mono text-[#FDFDFD]"
            >
              <CountryFlag code={node.country_code} size="sm" className="h-3 w-4" />
              {node.name}
            </span>
          );
        })
      )}
      {inboundTags.length === 0 ? (
        <span className="inline-flex items-center rounded bg-[#2B2B2B] px-1.5 py-0.5 text-[10px] text-[#FDFDFD]/80">
          {bi(locale, "همه اینباندها", "All Inbounds")}
        </span>
      ) : (
        inboundTags.slice(0, 2).map((tag) => (
          <span
            key={tag}
            dir="ltr"
            className="inline-flex items-center rounded bg-[#2B2B2B] px-1.5 py-0.5 text-[10px] font-mono text-[#FDFDFD]"
          >
            {tag}
          </span>
        ))
      )}
      {inboundTags.length > 2 && (
        <span className="inline-flex items-center rounded bg-[#6E6E6E] px-1.5 py-0.5 text-[10px] font-mono tabular-nums text-[#FDFDFD]">
          +{inboundTags.length - 2}
        </span>
      )}
    </div>
  );
}

export function TopologyFlowCanvas({
  inbounds,
  rules,
  outbounds,
  nodeId,
  inboundFilter,
}: {
  inbounds: InboundRecord[];
  rules: RoutingRuleRecord[];
  outbounds: OutboundRecord[];
  nodeId: string;
  inboundFilter: string;
}) {
  const { nodes, edges } = useMemo(() => {
    const n: Node[] = [];
    const e: Edge[] = [];
    const ibs = inbounds.filter(
      (ib) =>
        (nodeId === "all" || ib.node_id === nodeId) &&
        (inboundFilter === "all" || ib.tag === inboundFilter),
    );
    const rls = rules
      .filter((rl) => ruleAppliesToNode(rl, nodeId))
      .sort((a, b) => a.priority - b.priority);
    const obs = outbounds.filter((ob) => outboundAppliesToNode(ob, nodeId));

    const maxCount = Math.max(ibs.length, rls.length, obs.length, 2);
    const snifferY = ((maxCount - 1) * 76) / 2;

    n.push({
      id: "sniffer",
      position: { x: 255, y: snifferY },
      data: { label: "Protocol Sniffer\nTLS · QUIC · HTTP · DNS" },
      style: {
        background: "#242424",
        color: "#FDFDFD",
        border: "1px solid #007BB5",
        borderRadius: 10,
        fontSize: 11,
        fontFamily: "Geist Mono, monospace",
        padding: 10,
        width: 195,
        textAlign: "center",
      },
    });

    ibs.forEach((ib, idx) => {
      const id = `ib-${ib.id}`;
      n.push({
        id,
        position: { x: 16, y: 16 + idx * 74 },
        data: { label: `${ib.tag} :${ib.port}` },
        style: {
          background: "#161616",
          color: "#FDFDFD",
          border: "1px solid #6E6E6E",
          borderRadius: 8,
          fontSize: 11,
          fontFamily: "Geist Mono, monospace",
          padding: 8,
          width: 195,
        },
      });
      e.push({
        id: `e-${id}-sniffer`,
        source: id,
        target: "sniffer",
        animated: true,
        style: { stroke: "#007BB5" },
      });
    });

    rls.forEach((rl, idx) => {
      const id = `rl-${rl.id}`;
      n.push({
        id,
        position: { x: 495, y: 16 + idx * 76 },
        data: { label: `#${rl.priority} ${rl.name}` },
        style: {
          background: rl.is_enabled ? "#242424" : "#161616",
          color: rl.is_enabled ? "#FDFDFD" : "#6E6E6E",
          border: rl.is_enabled ? "1px solid #F08700" : "1px solid #6E6E6E",
          borderRadius: 8,
          fontSize: 11,
          padding: 8,
          width: 210,
        },
      });
      e.push({
        id: `e-sniffer-${id}`,
        source: "sniffer",
        target: id,
        style: { stroke: rl.is_enabled ? "#6E6E6E" : "#3a3a3a" },
      });
      if (obs.some((ob) => ob.tag === rl.outbound_tag)) {
        e.push({
          id: `e-${id}-ob-${rl.outbound_tag}`,
          source: id,
          target: `ob-${rl.outbound_tag}`,
          animated: rl.is_enabled,
          style: { stroke: rl.outbound_tag === "block" ? "#F08700" : "#007BB5" },
        });
      }
    });

    obs.forEach((ob, idx) => {
      const id = `ob-${ob.tag}`;
      n.push({
        id,
        position: { x: 755, y: 16 + idx * 76 },
        data: { label: `${ob.tag} (${ob.protocol})` },
        style: {
          background: ob.is_default ? "#007BB5" : ob.protocol === "block" ? "#F08700" : "#161616",
          color: ob.protocol === "block" ? "#1D1D1D" : "#FDFDFD",
          border: "1px solid #007BB5",
          borderRadius: 8,
          fontSize: 11,
          fontFamily: "Geist Mono, monospace",
          fontWeight: ob.is_default || ob.protocol === "block" ? 600 : 400,
          padding: 8,
          width: 195,
        },
      });
    });

    return { nodes: n, edges: e };
  }, [inboundFilter, inbounds, nodeId, outbounds, rules]);

  return (
    <Card className="overflow-hidden h-[480px]" dir="ltr">
      <ReactFlow nodes={nodes} edges={edges} fitView className="bg-[#161616]">
        <Background color="#6E6E6E" gap={24} size={1} />
        <Controls />
      </ReactFlow>
    </Card>
  );
}

export function RuleSetsDnsPanel({
  ruleSets,
  dnsConfig,
  outbounds,
  onCreateRuleSet,
  onDeleteRuleSet,
  onSaveDns,
}: {
  ruleSets: RuleSetRecord[];
  dnsConfig?: SplitDnsConfig;
  outbounds: OutboundRecord[];
  onCreateRuleSet: (tag: string, rawRules: string) => Promise<void>;
  onDeleteRuleSet: (id: string) => Promise<void>;
  onSaveDns: (cfg: SplitDnsConfig) => Promise<void>;
}) {
  const { locale } = useI18n();
  const [rsTag, setRsTag] = useState("");
  const [rsRaw, setRsRaw] = useState("example.com\n192.168.0.0/16");
  const [compiling, setCompiling] = useState(false);
  const [savingDns, setSavingDns] = useState(false);
  const [dnsDraft, setDnsDraft] = useState<SplitDnsConfig | null>(null);
  const activeDns = dnsDraft ?? dnsConfig;

  const handleCompile = async (e: FormEvent) => {
    e.preventDefault();
    if (!rsTag.trim()) return;
    setCompiling(true);
    try {
      await onCreateRuleSet(rsTag.trim(), rsRaw);
      setRsTag("");
      setRsRaw("");
    } finally {
      setCompiling(false);
    }
  };

  const handleSaveDns = async (e: FormEvent) => {
    e.preventDefault();
    if (!activeDns) return;
    setSavingDns(true);
    try {
      await onSaveDns(activeDns);
      setDnsDraft(null);
    } finally {
      setSavingDns(false);
    }
  };

  return (
    <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
      <Card className="lg:col-span-6 p-5 space-y-4">
        <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
          <Database className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
          {bi(locale, "کامپایلر مجموعه قوانین .zrs", "Zero-Copy .zrs Rule-Set Compiler")}
        </div>
        <form onSubmit={handleCompile} className="space-y-3">
          <Input
            dir="ltr"
            required
            value={rsTag}
            onChange={(e) => setRsTag(e.target.value)}
            placeholder="geosite-custom"
            className="h-9 font-mono text-xs"
          />
          <textarea
            dir="ltr"
            rows={5}
            value={rsRaw}
            onChange={(e) => setRsRaw(e.target.value)}
            placeholder="One domain or CIDR per line..."
            className="w-full rounded-lg border border-[#6E6E6E]/40 bg-[#161616] p-3 text-xs font-mono text-[#FDFDFD] focus:border-[#007BB5] focus:outline-none"
          />
          <Button type="submit" size="sm" disabled={compiling}>
            {bi(locale, "کامپایل به .zrs", "Compile To .zrs")}
          </Button>
        </form>
        <div className="space-y-2 pt-2 border-t border-[#6E6E6E]/25">
          {ruleSets.map((rs) => (
            <div
              key={rs.id}
              className="flex items-center justify-between gap-2 rounded-lg bg-[#161616] border border-[#6E6E6E]/25 px-3 py-2 text-xs"
            >
              <div className="min-w-0">
                <div className="font-mono font-medium text-[#FDFDFD] truncate">{rs.tag}</div>
                <div className="text-[11px] font-mono tabular-nums text-[#FDFDFD]/65">
                  {rs.format} · {rs.rule_count} {bi(locale, "ورودی", "entries")}
                </div>
              </div>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                aria-label={`Delete ${rs.tag}`}
                onClick={() => void onDeleteRuleSet(rs.id)}
              >
                <Trash2 className="h-3.5 w-3.5 text-[#F08700]" strokeWidth={1.75} />
              </Button>
            </div>
          ))}
          {ruleSets.length === 0 && (
            <div className="text-xs text-[#FDFDFD]/60 py-4 text-center">
              {bi(locale, "هنوز مجموعه قانونی ثبت نشده است.", "No rule-sets compiled yet.")}
            </div>
          )}
        </div>
      </Card>

      <Card className="lg:col-span-6 p-5 space-y-4">
        <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
          <Globe className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
          {bi(locale, "Split-DNS و FakeIP", "Split-DNS & Persistent FakeIP")}
        </div>
        {activeDns ? (
          <form onSubmit={handleSaveDns} className="space-y-3.5">
            <div className="flex items-center justify-between gap-3 rounded-lg bg-[#161616] border border-[#6E6E6E]/25 px-3 py-2.5">
              <span className="text-xs text-[#FDFDFD]">
                {bi(locale, "فعال‌سازی FakeIP پایدار", "Enable Lock-Free Persistent FakeIP Pool")}
              </span>
              <Switch
                checked={activeDns.fakeip_enabled}
                onCheckedChange={(fakeip_enabled) =>
                  setDnsDraft({ ...activeDns, fakeip_enabled })
                }
              />
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/70">FakeIP IPv4 Range</label>
                <Input
                  dir="ltr"
                  value={activeDns.fakeip_inet4_range}
                  onChange={(e) =>
                    setDnsDraft({ ...activeDns, fakeip_inet4_range: e.target.value })
                  }
                  className="h-9 font-mono text-xs tabular-nums"
                />
              </div>
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/70">FakeIP IPv6 Range</label>
                <Input
                  dir="ltr"
                  value={activeDns.fakeip_inet6_range}
                  onChange={(e) =>
                    setDnsDraft({ ...activeDns, fakeip_inet6_range: e.target.value })
                  }
                  className="h-9 font-mono text-xs tabular-nums"
                />
              </div>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/70">Cache Capacity</label>
                <Input
                  type="number"
                  dir="ltr"
                  value={activeDns.cache_capacity}
                  onChange={(e) =>
                    setDnsDraft({
                      ...activeDns,
                      cache_capacity: Number(e.target.value) || 4096,
                    })
                  }
                  className="h-9 font-mono text-xs tabular-nums"
                />
              </div>
              <div className="space-y-1">
                <label className="block text-[11px] text-[#FDFDFD]/70">EDNS0 Client Subnet</label>
                <Input
                  dir="ltr"
                  value={activeDns.edns_client_subnet ?? ""}
                  onChange={(e) =>
                    setDnsDraft({
                      ...activeDns,
                      edns_client_subnet: e.target.value || null,
                    })
                  }
                  placeholder="1.1.1.0/24"
                  className="h-9 font-mono text-xs tabular-nums"
                />
              </div>
            </div>
            {activeDns.servers.length > 0 && (
              <div className="space-y-1.5">
                <div className="text-[11px] font-medium text-[#FDFDFD]/70">
                  {bi(locale, "سرورهای DNS فعال", "Configured Resolvers")}
                </div>
                {activeDns.servers.map((srv) => (
                  <div
                    key={srv.tag}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[#161616] border border-[#6E6E6E]/25 px-3 py-2 text-xs"
                  >
                    <span className="font-mono text-[#FDFDFD]">{srv.tag}</span>
                    <span className="font-mono text-[#FDFDFD]/70" dir="ltr">
                      {srv.address}
                    </span>
                    <Badge
                      tone={getOutboundTone(srv.detour ?? "direct", outbounds)}
                      className="font-mono"
                    >
                      {srv.detour ?? "direct"}
                    </Badge>
                  </div>
                ))}
              </div>
            )}
            <Button type="submit" size="sm" disabled={savingDns}>
              {bi(locale, "ذخیره تنظیمات DNS", "Save DNS Configuration")}
            </Button>
          </form>
        ) : (
          <div className="text-xs text-[#FDFDFD]/60 py-6 text-center">
            {bi(locale, "در حال بارگذاری تنظیمات DNS...", "Loading DNS configuration...")}
          </div>
        )}
      </Card>
    </div>
  );
}
