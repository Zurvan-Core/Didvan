import { useAutoAnimate } from "@formkit/auto-animate/react";
import NumberFlow from "@number-flow/react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowDown,
  ArrowUp,
  Check,
  Database,
  Pencil,
  Play,
  Plus,
  Route as RouteIcon,
  Server,
  Trash2,
  Waypoints,
  Zap,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useMemo, useState } from "react";
import { toast } from "sonner";
import { CountryFlag } from "@/components/ui/country-flag";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import {
  opsApi,
  proxyApi,
  type OutboundRecord,
  type RouteTraceResponse,
  type RoutingRuleRecord,
  type SplitDnsConfig,
  type UpsertOutboundRequest,
  type UpsertRoutingRuleRequest,
} from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT, SPRING_RAIL, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
import { cn } from "@/lib/utils";
import {
  RULE_PRESETS,
  bi,
  buildWarpSettings,
  detectRulePresetId,
  formatProtocolLabel,
  getOutboundTone,
  outboundAppliesToNode,
  parseRuleMatch,
  ruleAppliesToNode,
  serializeOutboundSettings,
  serializeRuleMatch,
  summarizeOutboundEndpoint,
  type RulePreset,
} from "@/components/routing/codec";
import {
  EditorDrawer,
  OutboundEditorForm,
  RuleBuilderForm,
  RuleMatchChips,
  RuleSetsDnsPanel,
  ScopeBadges,
  TopologyFlowCanvas,
} from "@/components/routing/RoutingDrawers";

export type LedgerTab = "rules" | "outbounds" | "dns" | "graph";

export function RoutingPage({ initialTab = "rules" }: { initialTab?: LedgerTab }) {
  const { locale } = useI18n();
  const queryClient = useQueryClient();
  const [selectedNodeId, setSelectedNodeId] = useState("all");
  const [activeTab, setActiveTab] = useState<LedgerTab>(initialTab);
  const [search, setSearch] = useState("");
  const [inboundFilter, setInboundFilter] = useState("all");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [statusMessage, setStatusMessage] = useState("");

  const [ruleDrawer, setRuleDrawer] = useState<{ open: boolean; item: RoutingRuleRecord | null }>({
    open: false,
    item: null,
  });
  const [outboundDrawer, setOutboundDrawer] = useState<{
    open: boolean;
    item: OutboundRecord | null;
  }>({ open: false, item: null });

  const [simTarget, setSimTarget] = useState("");
  const [simInbound, setSimInbound] = useState("all");
  const [simLoading, setSimLoading] = useState(false);
  const [simResult, setSimResult] = useState<RouteTraceResponse | null>(null);
  const [rulesBodyRef] = useAutoAnimate<HTMLTableSectionElement>();

  const { data: nodesData } = useQuery({
    queryKey: ["nodes"],
    queryFn: opsApi.listNodes,
  });
  const { data: inboundsData } = useQuery({
    queryKey: ["inbounds"],
    queryFn: proxyApi.listInbounds,
  });
  const { data: outboundsData, refetch: refetchOutbounds } = useQuery({
    queryKey: ["outbounds"],
    queryFn: proxyApi.listOutbounds,
  });
  const isFa = locale === "fa";
  const { data: smartIran, refetch: refetchSmartIran } = useQuery({
    queryKey: ["smart-iran-routing"],
    queryFn: proxyApi.getSmartIranRouting,
  });
  const [smartBusy, setSmartBusy] = useState(false);

  const applySmartIran = async (patch: {
    enabled: boolean;
    block_ads?: boolean;
    block_security?: boolean;
    block_ir_domains?: boolean;
    block_ir_ips?: boolean;
    refresh_rules?: boolean;
  }) => {
    setSmartBusy(true);
    try {
      await proxyApi.updateSmartIranRouting({
        enabled: patch.enabled,
        block_ads: patch.block_ads ?? (smartIran?.block_ads ?? true),
        block_security: patch.block_security ?? (smartIran?.block_security ?? true),
        block_ir_domains: patch.block_ir_domains ?? (smartIran?.block_ir_domains ?? false),
        block_ir_ips: patch.block_ir_ips ?? (smartIran?.block_ir_ips ?? false),
        refresh_rules: patch.refresh_rules ?? false,
      });
      toast.success(
        patch.refresh_rules
          ? isFa ? "لیست‌های مسیریابی هوشمند بروزرسانی و اعمال شد" : "Smart routing lists updated and reloaded"
          : patch.enabled
            ? isFa ? "مسیریابی هوشمند فعال شد" : "Smart routing enabled"
            : isFa ? "مسیریابی هوشمند غیرفعال شد" : "Smart routing disabled",
      );
      void refetchSmartIran();
      void refetchRules();
      void refetchRuleSets();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Smart routing update failed");
    } finally {
      setSmartBusy(false);
    }
  };

  const { data: rulesData, refetch: refetchRules } = useQuery({
    queryKey: ["routing-rules"],
    queryFn: proxyApi.listRoutingRules,
  });
  const { data: ruleSetsData, refetch: refetchRuleSets } = useQuery({
    queryKey: ["rule-sets"],
    queryFn: proxyApi.listRuleSets,
  });
  const { data: dnsConfig, refetch: refetchDns } = useQuery({
    queryKey: ["dns-config"],
    queryFn: proxyApi.getDns,
  });

  const nodes = nodesData ?? [];
  const inbounds = inboundsData ?? [];
  const outbounds = outboundsData ?? [];
  const rules = rulesData ?? [];
  const ruleSets = ruleSetsData ?? [];

  const defaultOutbound = outbounds.find((ob) => ob.is_default) ?? outbounds[0];

  const availableInbounds = useMemo(
    () => inbounds.filter((ib) => selectedNodeId === "all" || ib.node_id === selectedNodeId),
    [inbounds, selectedNodeId],
  );

  const visibleRules = useMemo(() => {
    const q = search.trim().toLowerCase();
    return [...rules]
      .sort((a, b) => a.priority - b.priority)
      .filter((rl) => ruleAppliesToNode(rl, selectedNodeId))
      .filter((rl) => {
        if (inboundFilter === "all") return true;
        const m = parseRuleMatch(rl.match_json);
        return m.inbound.length === 0 || m.inbound.includes(inboundFilter);
      })
      .filter((rl) => {
        if (!q) return true;
        const m = parseRuleMatch(rl.match_json);
        return (
          rl.name.toLowerCase().includes(q) ||
          rl.outbound_tag.toLowerCase().includes(q) ||
          m.ruleSets.some((x) => x.toLowerCase().includes(q)) ||
          m.domainSuffix.some((x) => x.toLowerCase().includes(q)) ||
          m.domains.some((x) => x.toLowerCase().includes(q)) ||
          m.ipCidr.some((x) => x.toLowerCase().includes(q)) ||
          m.protocols.some((x) => x.toLowerCase().includes(q))
        );
      });
  }, [inboundFilter, rules, search, selectedNodeId]);

  const visibleOutbounds = useMemo(
    () => outbounds.filter((ob) => outboundAppliesToNode(ob, selectedNodeId)),
    [outbounds, selectedNodeId],
  );

  const activeRuleCount = visibleRules.filter((rl) => rl.is_enabled).length;
  const nextPriority =
    rules.length > 0 ? Math.max(...rules.map((rl) => rl.priority)) + 10 : 10;

  const appliedPresetIds = useMemo(() => {
    const set = new Set<string>();
    for (const rl of rules) {
      const pid = detectRulePresetId(rl);
      if (pid) set.add(pid);
    }
    return set;
  }, [rules]);

  const handleSaveRule = async (req: UpsertRoutingRuleRequest) => {
    setBusy(true);
    setErrorMsg(null);
    try {
      if (ruleDrawer.item) {
        await proxyApi.updateRoutingRule(ruleDrawer.item.id, req);
        toast.success(bi(locale, "قانون به‌روزرسانی شد", "Routing rule updated"));
      } else {
        await proxyApi.createRoutingRule(req);
        toast.success(bi(locale, "قانون جدید اضافه شد", "Routing rule added"));
      }
      setRuleDrawer({ open: false, item: null });
      await refetchRules();
    } finally {
      setBusy(false);
    }
  };

  const handleToggleRule = async (rl: RoutingRuleRecord, enabled: boolean) => {
    setErrorMsg(null);
    try {
      await proxyApi.updateRoutingRule(rl.id, {
        priority: rl.priority,
        name: rl.name,
        match_json: rl.match_json,
        outbound_tag: rl.outbound_tag,
        is_enabled: enabled,
        node_ids: rl.node_ids ?? [],
      });
      await refetchRules();
    } catch (err) {
      const msg = err instanceof Error ? err.message : bi(locale, "تغییر وضعیت ناموفق بود", "Failed to toggle rule");
      setErrorMsg(msg);
      toast.error(msg);
    }
  };

  const handleMoveRule = async (ruleId: string, direction: "up" | "down") => {
    const idx = visibleRules.findIndex((item) => item.id === ruleId);
    if (idx === -1) return;
    const targetIdx = direction === "up" ? idx - 1 : idx + 1;
    if (targetIdx < 0 || targetIdx >= visibleRules.length) return;
    const current = visibleRules[idx];
    const neighbor = visibleRules[targetIdx];
    const nextCurrentPrio =
      current.priority === neighbor.priority
        ? direction === "up"
          ? Math.max(1, neighbor.priority - 1)
          : neighbor.priority + 1
        : neighbor.priority;
    const nextNeighborPrio = current.priority;

    setErrorMsg(null);
    try {
      await Promise.all([
        proxyApi.updateRoutingRule(current.id, {
          priority: nextCurrentPrio,
          name: current.name,
          match_json: current.match_json,
          outbound_tag: current.outbound_tag,
          is_enabled: current.is_enabled,
          node_ids: current.node_ids ?? [],
        }),
        proxyApi.updateRoutingRule(neighbor.id, {
          priority: nextNeighborPrio,
          name: neighbor.name,
          match_json: neighbor.match_json,
          outbound_tag: neighbor.outbound_tag,
          is_enabled: neighbor.is_enabled,
          node_ids: neighbor.node_ids ?? [],
        }),
      ]);
      setStatusMessage(
        bi(
          locale,
          `قانون ${current.name} به اولویت #${nextCurrentPrio} منتقل شد`,
          `Moved rule ${current.name} to priority #${nextCurrentPrio}`,
        ),
      );
      await refetchRules();
    } catch (err) {
      const msg = err instanceof Error ? err.message : bi(locale, "تغییر اولویت ناموفق بود", "Failed to reorder rules");
      setErrorMsg(msg);
      toast.error(msg);
    }
  };

  const handleApplyPreset = async (preset: RulePreset) => {
    if (appliedPresetIds.has(preset.id)) {
      toast.info(bi(locale, "این الگو قبلاً در قوانین وجود دارد.", "This preset is already applied."));
      return;
    }
    setErrorMsg(null);
    setBusy(true);
    try {
      let targetTag = preset.outboundTag;
      if (preset.outboundTag === "warp-cf") {
        const existingWarp = outbounds.find(
          (ob) => ob.tag === "warp-cf" || ob.protocol === "wireguard",
        );
        if (existingWarp) {
          targetTag = existingWarp.tag;
        } else {
          await proxyApi.createOutbound({
            tag: "warp-cf",
            protocol: "wireguard",
            settings_json: serializeOutboundSettings("wireguard", buildWarpSettings()),
            is_default: false,
            node_ids: [],
          });
          await refetchOutbounds();
        }
      }
      const matchJson = serializeRuleMatch({
        ...preset.match,
        inbound: inboundFilter === "all" ? [] : [inboundFilter],
        extra: {},
      });
      await proxyApi.createRoutingRule({
        priority: preset.id === "ssrf-private" ? 5 : nextPriority,
        name: bi(locale, preset.nameFa, preset.nameEn),
        match_json: matchJson,
        outbound_tag: targetTag,
        is_enabled: true,
        node_ids: selectedNodeId === "all" ? [] : [selectedNodeId],
      });
      toast.success(bi(locale, "الگوی آماده با موفقیت اضافه شد.", "Preset rule added."));
      await refetchRules();
    } catch (err) {
      const msg = err instanceof Error ? err.message : bi(locale, "اعمال الگو ناموفق بود", "Failed to apply preset");
      setErrorMsg(msg);
      toast.error(msg);
    } finally {
      setBusy(false);
    }
  };

  const handleSaveOutbound = async (req: UpsertOutboundRequest) => {
    setBusy(true);
    setErrorMsg(null);
    try {
      if (outboundDrawer.item) {
        await proxyApi.updateOutbound(outboundDrawer.item.id, req);
        toast.success(bi(locale, "خروجی به‌روزرسانی شد", "Outbound updated"));
      } else {
        await proxyApi.createOutbound(req);
        toast.success(bi(locale, "خروجی جدید اضافه شد", "Outbound created"));
      }
      setOutboundDrawer({ open: false, item: null });
      await refetchOutbounds();
    } finally {
      setBusy(false);
    }
  };

  const handleSetDefaultOutbound = async (ob: OutboundRecord) => {
    setErrorMsg(null);
    try {
      await proxyApi.updateOutbound(ob.id, {
        tag: ob.tag,
        protocol: ob.protocol,
        settings_json: ob.settings_json,
        is_default: true,
        node_ids: ob.node_ids ?? [],
      });
      toast.success(
        bi(
          locale,
          `${ob.tag} به‌عنوان خروجی پیش‌فرض تنظیم شد`,
          `${ob.tag} set as default outbound`,
        ),
      );
      await refetchOutbounds();
    } catch (err) {
      const msg = err instanceof Error ? err.message : bi(locale, "تغییر پیش‌فرض ناموفق بود", "Failed to update default");
      setErrorMsg(msg);
      toast.error(msg);
    }
  };

  const handleAddWarpPreset = async () => {
    setErrorMsg(null);
    const hasBase = outbounds.some((ob) => ob.tag === "warp-cf");
    const tag = hasBase ? `warp-${Math.floor(Math.random() * 89 + 10)}` : "warp-cf";
    try {
      await proxyApi.createOutbound({
        tag,
        protocol: "wireguard",
        settings_json: serializeOutboundSettings("wireguard", buildWarpSettings()),
        is_default: false,
        node_ids: selectedNodeId === "all" ? [] : [selectedNodeId],
      });
      toast.success(
        bi(locale, `خروجی WARP با تگ ${tag} اضافه شد`, `WARP outbound '${tag}' added`),
      );
      await refetchOutbounds();
    } catch (err) {
      const msg = err instanceof Error ? err.message : bi(locale, "افزودن WARP ناموفق بود", "Failed to add WARP preset");
      setErrorMsg(msg);
      toast.error(msg);
    }
  };

  const handleRunTrace = async () => {
    const raw = simTarget.trim();
    if (!raw) return;
    setSimLoading(true);
    setErrorMsg(null);
    try {
      const isIp = /^\d{1,3}(\.\d{1,3}){3}$/.test(raw) || raw.includes(":");
      const res = await opsApi.traceRoute({
        domain: isIp ? null : raw,
        ip: isIp ? raw : null,
        protocol: raw.toLowerCase().includes("torrent") ? "bittorrent" : null,
        node_id: selectedNodeId === "all" ? null : selectedNodeId,
        inbound: simInbound === "all" ? null : simInbound,
      });
      setSimResult(res);
    } catch (err) {
      const msg = err instanceof Error ? err.message : bi(locale, "تست مسیر ناموفق بود", "Route trace failed");
      setErrorMsg(msg);
      toast.error(msg);
    } finally {
      setSimLoading(false);
    }
  };

  const handleCreateRuleSet = async (tag: string, rawRules: string) => {
    setErrorMsg(null);
    try {
      await proxyApi.createRuleSet({
        tag,
        source_type: "local",
        source_url: null,
        format: "zrs",
        raw_rules: rawRules,
      });
      toast.success(bi(locale, `مجموعه ${tag}.zrs کامپایل شد`, `Compiled ${tag}.zrs`));
      await refetchRuleSets();
    } catch (err) {
      const msg = err instanceof Error ? err.message : bi(locale, "کامپایل ناموفق بود", "Rule-set compilation failed");
      setErrorMsg(msg);
      toast.error(msg);
    }
  };

  const handleDeleteRuleSet = async (id: string) => {
    try {
      await proxyApi.deleteRuleSet(id);
      toast.success(bi(locale, "مجموعه قوانین حذف شد", "Rule-set removed"));
      await refetchRuleSets();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : bi(locale, "حذف ناموفق بود", "Delete failed"));
    }
  };

  const handleSaveDns = async (cfg: SplitDnsConfig) => {
    try {
      await proxyApi.updateDns(cfg);
      toast.success(bi(locale, "تنظیمات Split-DNS ذخیره شد", "Split-DNS settings saved"));
      await refetchDns();
      await queryClient.invalidateQueries({ queryKey: ["dns-config"] });
    } catch (err) {
      toast.error(err instanceof Error ? err.message : bi(locale, "ذخیره DNS ناموفق بود", "Failed to save DNS settings"));
    }
  };

  return (
    <motion.div
      variants={STAGGER_CONTAINER}
      initial="hidden"
      animate="show"
      className="space-y-4"
    >
      <p role="status" className="sr-only">
        {statusMessage}
      </p>

      <motion.div
        variants={STAGGER_ITEM}
        className="flex flex-wrap items-start justify-between gap-3"
      >
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {bi(locale, "مسیریابی و خروجی‌ها", "Routing & Outbounds")}
          </h1>
          <p className="text-xs text-[#FDFDFD]/70 mt-0.5">
            {bi(
              locale,
              "مدیریت یکپارچه قوانین اولویت‌دار، خروجی‌های زنجیره‌ای، WARP و دامنه‌ی اجرا روی نودها",
              "Unified ledger for priority rules, chain outbounds, WARP, and per-node execution scope",
            )}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="hidden sm:flex items-center gap-3 rounded-lg bg-[#242424] border border-[#6E6E6E]/25 px-3 py-1.5 text-xs">
            <span className="flex items-center gap-1.5 text-[#FDFDFD]/75">
              <span>{bi(locale, "قانون فعال", "Active")}</span>
              <strong className="font-mono tabular-nums text-[#FDFDFD]">
                <NumberFlow value={activeRuleCount} />
              </strong>
            </span>
            <span className="h-3 w-px bg-[#6E6E6E]/35" />
            <span className="flex items-center gap-1.5 text-[#FDFDFD]/75">
              <span>{bi(locale, "خروجی", "Outbounds")}</span>
              <strong className="font-mono tabular-nums text-[#FDFDFD]">
                <NumberFlow value={visibleOutbounds.length} />
              </strong>
            </span>
          </div>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            onClick={() => setOutboundDrawer({ open: true, item: null })}
          >
            <Waypoints className="h-3.5 w-3.5" strokeWidth={1.75} />
            {bi(locale, "افزودن / ایمپورت Outbound", "Add / Import Outbound")}
          </Button>
          <Button
            type="button"
            size="sm"
            onClick={() => setRuleDrawer({ open: true, item: null })}
          >
            <Plus className="h-3.5 w-3.5" strokeWidth={2} />
            {bi(locale, "قانون جدید", "New Rule")}
          </Button>
        </div>
      </motion.div>

      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onClick={() => {
            setSelectedNodeId("all");
            setInboundFilter("all");
          }}
          className={cn(
            "shrink-0 inline-flex items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium border-0 cursor-pointer transition-[background-color,color] duration-150",
            selectedNodeId === "all"
              ? "bg-[#007BB5] text-[#FDFDFD]"
              : "bg-[#242424] text-[#FDFDFD]/80 hover:bg-[#2B2B2B]",
          )}
        >
          <Server className="h-3.5 w-3.5" strokeWidth={1.75} />
          <span>{bi(locale, "همه نودها", "All Nodes")}</span>
          <span className="rounded bg-[#161616] px-1.5 py-0.5 text-[10px] font-mono tabular-nums text-[#FDFDFD]">
            {rules.length}
          </span>
        </button>

        {nodes.map((node) => {
          const active = selectedNodeId === node.id;
          const nodeRules = rules.filter((rl) => ruleAppliesToNode(rl, node.id)).length;
          return (
            <button
              key={node.id}
              type="button"
              onClick={() => {
                setSelectedNodeId(node.id);
                setInboundFilter("all");
              }}
              className={cn(
                "shrink-0 inline-flex items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium border-0 cursor-pointer transition-[background-color,color] duration-150",
                active
                  ? "bg-[#007BB5] text-[#FDFDFD]"
                  : "bg-[#242424] text-[#FDFDFD]/80 hover:bg-[#2B2B2B]",
              )}
            >
              <CountryFlag code={node.country_code} size="sm" />
              <span className="font-mono" dir="ltr">
                {node.name}
              </span>
              <span className="rounded bg-[#161616] px-1.5 py-0.5 text-[10px] font-mono tabular-nums text-[#FDFDFD]">
                {nodeRules}
              </span>
            </button>
          );
        })}
      </motion.div>

      <motion.div
        variants={STAGGER_ITEM}
        className="inline-flex flex-wrap rounded-lg border border-[#6E6E6E]/30 bg-[#161616] p-1 gap-0.5"
      >
        {(
          [
            {
              key: "rules",
              label: bi(locale, "قوانین مسیریابی", "Routing Rules"),
              icon: RouteIcon,
              count: visibleRules.length,
            },
            {
              key: "outbounds",
              label: bi(locale, "خروجی‌ها", "Outbounds"),
              icon: Waypoints,
              count: visibleOutbounds.length,
            },
            {
              key: "dns",
              label: bi(locale, "Rule-Set و DNS", "Rule-Sets & DNS"),
              icon: Database,
              count: ruleSets.length,
            },
            {
              key: "graph",
              label: bi(locale, "گراف جریان", "Flow Graph"),
              icon: Server,
              count: null,
            },
          ] as const
        ).map((item) => {
          const Icon = item.icon;
          const active = activeTab === item.key;
          return (
            <button
              key={item.key}
              type="button"
              onClick={() => setActiveTab(item.key)}
              className="relative inline-flex items-center gap-2 rounded-md px-3.5 py-1.5 text-xs font-medium cursor-pointer border-0 bg-transparent"
            >
              {active && (
                <motion.div
                  layoutId="routing-tab-pill"
                  transition={SPRING_RAIL}
                  className="absolute inset-0 rounded-md bg-[#007BB5]"
                />
              )}
              <Icon
                className={cn(
                  "relative z-10 h-3.5 w-3.5",
                  active ? "text-[#FDFDFD]" : "text-[#6E6E6E]",
                )}
                strokeWidth={1.75}
              />
              <span
                className={cn(
                  "relative z-10",
                  active ? "text-[#FDFDFD]" : "text-[#FDFDFD]/75",
                )}
              >
                {item.label}
              </span>
              {item.count !== null && (
                <span className="relative z-10 rounded bg-[#161616] px-1.5 py-0.5 text-[10px] font-mono tabular-nums text-[#FDFDFD]">
                  {item.count}
                </span>
              )}
            </button>
          );
        })}
      </motion.div>

      <AnimatePresence mode="wait">
        {activeTab === "rules" && (
          <motion.div
            key="ledger-rules"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="space-y-4"
          >
            <Card className="p-4 space-y-3 border border-[#007BB5]/30">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="space-y-0.5">
                  <div className="flex items-center gap-2">
                    <h2 className="text-sm font-semibold text-[#FDFDFD]">
                      {isFa ? "مسیریابی هوشمند" : "Smart Routing"}
                    </h2>
                    <Badge tone={smartIran?.enabled ? "blue" : "grey"}>
                      {smartIran?.enabled
                        ? isFa ? "فعال" : "Active"
                        : isFa ? "غیرفعال" : "Disabled"}
                    </Badge>
                  </div>
                  <p className="text-xs text-[#FDFDFD]/60">
                    {isFa
                      ? "بلاک خودکار تبلیغات، بدافزار و فیشینگ و مدیریت دامنه‌ها و آی‌پی‌های ایران"
                      : "Auto-managed ads, security, and Iran domain/IP routing rules"}
                  </p>
                </div>
                <div className="flex items-center gap-2.5">
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={smartBusy}
                    onClick={() => void applySmartIran({ enabled: smartIran?.enabled ?? true, refresh_rules: true })}
                  >
                    {smartBusy
                      ? isFa ? "در حال بروزرسانی..." : "Updating..."
                      : isFa ? "آپدیت از GitHub" : "Sync GitHub Rules"}
                  </Button>
                  <Switch
                    checked={Boolean(smartIran?.enabled)}
                    disabled={smartBusy}
                    onCheckedChange={(checked) =>
                      void applySmartIran({
                        enabled: checked,
                        block_ads: checked ? (smartIran?.block_ads || true) : false,
                        block_security: checked ? (smartIran?.block_security || true) : false,
                      })
                    }
                  />
                </div>
              </div>

              {smartIran && (
                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2.5 pt-2 border-t border-[#6E6E6E]/20">
                  <div className="flex items-center justify-between rounded-lg bg-[#161616] px-3 py-2 text-xs">
                    <div>
                      <div className="font-medium text-[#FDFDFD]">{isFa ? "بلاک تبلیغات" : "Block Ads"}</div>
                      <div className="text-[10px] font-mono text-[#6E6E6E]">
                        iran-ads · {smartIran.rule_sets.find((r) => r.tag === "iran-ads")?.rule_count ?? 0}
                      </div>
                    </div>
                    <Switch
                      size="sm"
                      checked={smartIran.block_ads}
                      disabled={smartBusy}
                      onCheckedChange={(v) => void applySmartIran({ enabled: true, block_ads: v })}
                    />
                  </div>
                  <div className="flex items-center justify-between rounded-lg bg-[#161616] px-3 py-2 text-xs">
                    <div>
                      <div className="font-medium text-[#FDFDFD]">{isFa ? "بلاک بدافزار و فیشینگ" : "Block Malware/Phishing"}</div>
                      <div className="text-[10px] font-mono text-[#6E6E6E]">
                        iran-security · {smartIran.rule_sets.find((r) => r.tag === "iran-security")?.rule_count ?? 0}
                      </div>
                    </div>
                    <Switch
                      size="sm"
                      checked={smartIran.block_security}
                      disabled={smartBusy}
                      onCheckedChange={(v) => void applySmartIran({ enabled: true, block_security: v })}
                    />
                  </div>
                  <div className="flex items-center justify-between rounded-lg bg-[#161616] px-3 py-2 text-xs">
                    <div>
                      <div className="font-medium text-[#FDFDFD]">{isFa ? "بلاک دامنه‌های ایران" : "Block IR Domains"}</div>
                      <div className="text-[10px] font-mono text-[#6E6E6E]">
                        iran-ir-domains · {smartIran.rule_sets.find((r) => r.tag === "iran-ir-domains")?.rule_count ?? 0}
                      </div>
                    </div>
                    <Switch
                      size="sm"
                      checked={smartIran.block_ir_domains}
                      disabled={smartBusy}
                      onCheckedChange={(v) => void applySmartIran({ enabled: true, block_ir_domains: v })}
                    />
                  </div>
                  <div className="flex items-center justify-between rounded-lg bg-[#161616] px-3 py-2 text-xs">
                    <div>
                      <div className="font-medium text-[#FDFDFD]">{isFa ? "بلاک آی‌پی‌های ایران" : "Block IR IPs"}</div>
                      <div className="text-[10px] font-mono text-[#6E6E6E]">
                        iran-ir-ips · {smartIran.rule_sets.find((r) => r.tag === "iran-ir-ips")?.rule_count ?? 0}
                      </div>
                    </div>
                    <Switch
                      size="sm"
                      checked={smartIran.block_ir_ips}
                      disabled={smartBusy}
                      onCheckedChange={(v) => void applySmartIran({ enabled: true, block_ir_ips: v })}
                    />
                  </div>
                </div>
              )}
            </Card>
            <Card className="p-3.5 space-y-2.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-xs font-medium text-[#FDFDFD]/85">
                  {bi(locale, "الگوهای آماده یک‌کلیکی", "One-Click Presets")}
                </span>
                <span className="text-[11px] text-[#FDFDFD]/65">
                  {selectedNodeId === "all"
                    ? bi(locale, "روی همه نودها اعمال می‌شود", "Applies globally to all nodes")
                    : bi(locale, "روی نود انتخاب‌شده اعمال می‌شود", "Applies to the active node")}
                </span>
              </div>
              <div className="flex flex-wrap gap-2">
                {RULE_PRESETS.map((preset) => {
                  const applied = appliedPresetIds.has(preset.id);
                  return (
                    <motion.button
                      key={preset.id}
                      type="button"
                      disabled={busy}
                      whileTap={{ scale: 0.97 }}
                      onClick={() => void handleApplyPreset(preset)}
                      className={cn(
                        "inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium border-0 cursor-pointer transition-[background-color,color] duration-150 disabled:opacity-50",
                        applied
                          ? "bg-[#6E6E6E] text-[#FDFDFD]"
                          : preset.outboundTag === "block"
                            ? "bg-[#F08700] text-[#1D1D1D] font-semibold hover:bg-[#FF9614]"
                            : "bg-[#161616] text-[#FDFDFD] hover:bg-[#007BB5]",
                      )}
                    >
                      {applied ? (
                        <Check className="h-3.5 w-3.5" strokeWidth={2.25} />
                      ) : (
                        <Zap className="h-3.5 w-3.5" strokeWidth={2} />
                      )}
                      {bi(locale, preset.labelFa, preset.labelEn)}
                    </motion.button>
                  );
                })}
              </div>
            </Card>

            <Card className="p-3.5">
              <div className="grid grid-cols-1 lg:grid-cols-12 gap-2.5 items-center">
                <div className="lg:col-span-4">
                  <Input
                    value={search}
                    onChange={(e) => setSearch(e.target.value)}
                    placeholder={bi(
                      locale,
                      "جستجو در نام قانون، دامنه یا خروجی...",
                      "Filter rules, domains, or outbounds...",
                    )}
                    className="h-9 text-xs"
                  />
                </div>
                <div className="lg:col-span-2">
                  <AppSelect
                    value={inboundFilter}
                    onValueChange={setInboundFilter}
                    className="h-9 text-xs"
                    options={[
                      { value: "all", label: bi(locale, "همه اینباندها", "All Inbounds") },
                      ...availableInbounds.map((ib) => ({ value: ib.tag, label: ib.tag })),
                    ]}
                  />
                </div>
                <div className="lg:col-span-4 flex gap-2">
                  <Input
                    dir="ltr"
                    value={simTarget}
                    onChange={(e) => setSimTarget(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void handleRunTrace();
                      }
                    }}
                    placeholder="chatgpt.com / 10.0.0.5"
                    className="h-9 font-mono text-xs"
                  />
                  <AppSelect
                    value={simInbound}
                    onValueChange={setSimInbound}
                    className="h-9 text-xs w-40 shrink-0"
                    options={[
                      { value: "all", label: bi(locale, "هر Inbound", "Any Inbound") },
                      ...availableInbounds.map((ib) => ({ value: ib.tag, label: ib.tag })),
                    ]}
                  />
                </div>
                <div className="lg:col-span-2">
                  <Button
                    type="button"
                    size="sm"
                    disabled={simLoading || !simTarget.trim()}
                    className="w-full h-9"
                    onClick={() => void handleRunTrace()}
                  >
                    <Play className="h-3.5 w-3.5" strokeWidth={2} />
                    {bi(locale, "تست مسیر", "Trace Route")}
                  </Button>
                </div>
              </div>
              {simResult && (
                <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[#161616] border border-[#6E6E6E]/30 px-3 py-2 text-xs">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-[#FDFDFD]/70">
                      {bi(locale, "نتیجه شبیه‌ساز:", "Trace Result:")}
                    </span>
                    {simResult.matched_priority !== null ? (
                      <Badge tone="orange" className="font-mono tabular-nums">
                        #{simResult.matched_priority}
                      </Badge>
                    ) : (
                      <Badge tone="grey">{bi(locale, "پیش‌فرض", "Default")}</Badge>
                    )}
                    <span className="font-medium text-[#FDFDFD]">
                      {simResult.matched_rule_name ?? bi(locale, "خروج پیش‌فرض", "Default Fallback")}
                    </span>
                    <span className="text-[#FDFDFD]/65">{simResult.reason}</span>
                  </div>
                  <Badge
                    tone={getOutboundTone(simResult.outbound_tag, outbounds)}
                    className="font-mono"
                  >
                    {simResult.outbound_tag}
                  </Badge>
                </div>
              )}
            </Card>

            <Card className="overflow-hidden">
              <div className="overflow-x-auto">
                <table className="w-full text-xs">
                  <thead>
                    <tr className="border-b border-[#6E6E6E]/25 text-[#FDFDFD]/70">
                      <th className="py-3 px-3 text-start font-medium w-28">
                        {bi(locale, "اولویت", "Priority")}
                      </th>
                      <th className="py-3 px-3 text-start font-medium">
                        {bi(locale, "قانون و دامنه‌ی اجرا", "Rule & Scope")}
                      </th>
                      <th className="py-3 px-3 text-start font-medium">
                        {bi(locale, "شرط‌های تطبیق", "Match Conditions")}
                      </th>
                      <th className="py-3 px-3 text-start font-medium w-40">
                        {bi(locale, "خروجی مقصد", "Target Outbound")}
                      </th>
                      <th className="py-3 px-3 text-center font-medium w-20">
                        {bi(locale, "فعال", "Active")}
                      </th>
                      <th className="py-3 px-3 text-end font-medium w-24">
                        {bi(locale, "عملیات", "Actions")}
                      </th>
                    </tr>
                  </thead>
                  <tbody ref={rulesBodyRef} className="divide-y divide-[#6E6E6E]/20">
                    {visibleRules.map((rl, idx) => {
                      const m = parseRuleMatch(rl.match_json);
                      const highlighted =
                        simResult?.matched_rule_name === rl.name &&
                        simResult?.matched_priority === rl.priority;
                      return (
                        <tr
                          key={rl.id}
                          className={cn(
                            "transition-[background-color,opacity] duration-150",
                            !rl.is_enabled && "opacity-55",
                            highlighted && "bg-[#161616]",
                          )}
                        >
                          <td className="py-3 px-3 align-middle">
                            <div className="flex items-center gap-1.5">
                              <Badge tone="orange" className="font-mono tabular-nums px-2">
                                #{rl.priority}
                              </Badge>
                              <div className="flex flex-col">
                                <Button
                                  type="button"
                                  size="icon"
                                  variant="ghost"
                                  className="h-5 w-5"
                                  disabled={idx === 0}
                                  aria-label={`Move ${rl.name} up`}
                                  onClick={() => void handleMoveRule(rl.id, "up")}
                                >
                                  <ArrowUp className="h-3 w-3" strokeWidth={2} />
                                </Button>
                                <Button
                                  type="button"
                                  size="icon"
                                  variant="ghost"
                                  className="h-5 w-5"
                                  disabled={idx === visibleRules.length - 1}
                                  aria-label={`Move ${rl.name} down`}
                                  onClick={() => void handleMoveRule(rl.id, "down")}
                                >
                                  <ArrowDown className="h-3 w-3" strokeWidth={2} />
                                </Button>
                              </div>
                            </div>
                          </td>
                          <td className="py-3 px-3 align-middle">
                            <div className="space-y-1.5 min-w-[200px]">
                              <div className="flex items-center gap-2">
                                <span className="text-[13px] font-medium text-[#FDFDFD]">
                                  {rl.name}
                                </span>
                                {highlighted && (
                                  <Badge tone="blue" className="text-[10px] py-0 px-1.5">
                                    {bi(locale, "تطبیق", "Matched")}
                                  </Badge>
                                )}
                              </div>
                              <ScopeBadges
                                nodeIds={rl.node_ids ?? []}
                                inboundTags={m.inbound}
                                nodes={nodes}
                              />
                            </div>
                          </td>
                          <td className="py-3 px-3 align-middle min-w-[200px]">
                            <RuleMatchChips rule={rl} />
                          </td>
                          <td className="py-3 px-3 align-middle">
                            <Badge
                              tone={getOutboundTone(rl.outbound_tag, outbounds)}
                              className="font-mono"
                            >
                              {rl.outbound_tag}
                            </Badge>
                          </td>
                          <td className="py-3 px-3 align-middle text-center">
                            <div className="inline-flex justify-center">
                              <Switch
                                size="sm"
                                checked={rl.is_enabled}
                                onCheckedChange={(checked) => void handleToggleRule(rl, checked)}
                              />
                            </div>
                          </td>
                          <td className="py-3 px-3 align-middle text-end">
                            <div className="inline-flex items-center gap-1">
                              <Button
                                type="button"
                                size="icon"
                                variant="ghost"
                                aria-label={`Edit ${rl.name}`}
                                onClick={() => setRuleDrawer({ open: true, item: rl })}
                              >
                                <Pencil className="h-3.5 w-3.5 text-[#FDFDFD]/80" strokeWidth={1.75} />
                              </Button>
                              <Button
                                type="button"
                                size="icon"
                                variant="ghost"
                                aria-label={`Delete ${rl.name}`}
                                onClick={async () => {
                                  await proxyApi.deleteRoutingRule(rl.id);
                                  toast.success(bi(locale, "قانون حذف شد", "Rule deleted"));
                                  await refetchRules();
                                }}
                              >
                                <Trash2 className="h-3.5 w-3.5 text-[#F08700]" strokeWidth={1.75} />
                              </Button>
                            </div>
                          </td>
                        </tr>
                      );
                    })}
                    {visibleRules.length === 0 && (
                      <tr>
                        <td colSpan={6} className="py-10 text-center text-xs text-[#FDFDFD]/65">
                          {bi(
                            locale,
                            "هنوز قانونی در این دامنه ثبت نشده است. از دکمه «قانون جدید» یا یکی از Presetهای بالا استفاده کنید.",
                            "No rules in this scope yet. Click New Rule or apply a preset above.",
                          )}
                        </td>
                      </tr>
                    )}
                  </tbody>
                </table>
              </div>
              <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3 bg-[#161616] border-t border-[#6E6E6E]/25 text-xs">
                <span className="text-[#FDFDFD]/70">
                  {bi(
                    locale,
                    "مسیر نهایی برای ترافیک بدون تطبیق (Catch-All Default):",
                    "Final Fallback For Unmatched Traffic:",
                  )}
                </span>
                <div className="flex items-center gap-2">
                  <Badge
                    tone={getOutboundTone(defaultOutbound?.tag ?? "direct", outbounds)}
                    className="font-mono"
                  >
                    {defaultOutbound?.tag ?? "direct"}
                  </Badge>
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() => setActiveTab("outbounds")}
                  >
                    {bi(locale, "مدیریت خروجی‌ها", "Manage Outbounds")}
                  </Button>
                </div>
              </div>
            </Card>
          </motion.div>
        )}

        {activeTab === "outbounds" && (
          <motion.div
            key="ledger-outbounds"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="space-y-3"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="text-xs text-[#FDFDFD]/70">
                {bi(
                  locale,
                  `${visibleOutbounds.length} خروجی در دامنه‌ی انتخاب‌شده`,
                  `${visibleOutbounds.length} Outbounds In Scope`,
                )}
              </div>
              <Button
                type="button"
                variant="danger"
                size="sm"
                onClick={() => void handleAddWarpPreset()}
              >
                <Zap className="h-3.5 w-3.5" strokeWidth={2} />
                {bi(locale, "افزودن WARP Preset", "Add WARP Preset")}
              </Button>
            </div>
            <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3.5">
              {visibleOutbounds.map((ob) => {
                const ruleCount = rules.filter((rl) => rl.outbound_tag === ob.tag).length;
                return (
                  <Card key={ob.id} className="p-4 flex flex-col justify-between gap-3 hover-lift">
                    <div className="space-y-2.5">
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="font-mono text-sm font-semibold text-[#FDFDFD] truncate">
                              {ob.tag}
                            </span>
                            <Badge tone={getOutboundTone(ob.tag, outbounds)}>
                              {formatProtocolLabel(ob.protocol)}
                            </Badge>
                            {ob.is_default && (
                              <Badge tone="orange">{bi(locale, "پیش‌فرض", "Default")}</Badge>
                            )}
                          </div>
                          <div
                            className="text-xs font-mono text-[#FDFDFD]/70 mt-1 truncate"
                            dir="ltr"
                          >
                            {summarizeOutboundEndpoint(ob, locale)}
                          </div>
                        </div>
                      </div>
                      <ScopeBadges nodeIds={ob.node_ids ?? []} inboundTags={[]} nodes={nodes} />
                    </div>

                    <div className="flex items-center justify-between gap-2 pt-2.5 border-t border-[#6E6E6E]/25">
                      <span className="text-[11px] text-[#FDFDFD]/70 tabular-nums">
                        {bi(locale, `${ruleCount} قانون متصل`, `${ruleCount} linked rules`)}
                      </span>
                      <div className="flex items-center gap-1">
                        {!ob.is_default && ob.protocol !== "block" && (
                          <Button
                            type="button"
                            size="sm"
                            variant="ghost"
                            className="h-7 px-2 text-[11px]"
                            onClick={() => void handleSetDefaultOutbound(ob)}
                          >
                            {bi(locale, "پیش‌فرض", "Set Default")}
                          </Button>
                        )}
                        <Button
                          type="button"
                          size="icon"
                          variant="ghost"
                          aria-label={`Edit ${ob.tag}`}
                          onClick={() => setOutboundDrawer({ open: true, item: ob })}
                        >
                          <Pencil className="h-3.5 w-3.5 text-[#FDFDFD]/80" strokeWidth={1.75} />
                        </Button>
                        <Button
                          type="button"
                          size="icon"
                          variant="ghost"
                          aria-label={`Delete ${ob.tag}`}
                          onClick={async () => {
                            await proxyApi.deleteOutbound(ob.id);
                            toast.success(bi(locale, "خروجی حذف شد", "Outbound deleted"));
                            await refetchOutbounds();
                          }}
                        >
                          <Trash2 className="h-3.5 w-3.5 text-[#F08700]" strokeWidth={1.75} />
                        </Button>
                      </div>
                    </div>
                  </Card>
                );
              })}
              {visibleOutbounds.length === 0 && (
                <Card className="p-8 text-center text-xs text-[#FDFDFD]/65 md:col-span-2 xl:col-span-3">
                  {bi(
                    locale,
                    "خروجی‌ای برای نود انتخاب‌شده ثبت نشده است.",
                    "No outbounds configured for this node scope.",
                  )}
                </Card>
              )}
            </div>
          </motion.div>
        )}

        {activeTab === "dns" && (
          <motion.div
            key="ledger-dns"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
          >
            <RuleSetsDnsPanel
              ruleSets={ruleSets}
              dnsConfig={dnsConfig}
              outbounds={outbounds}
              onCreateRuleSet={handleCreateRuleSet}
              onDeleteRuleSet={handleDeleteRuleSet}
              onSaveDns={handleSaveDns}
            />
          </motion.div>
        )}

        {activeTab === "graph" && (
          <motion.div
            key="ledger-graph"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
          >
            <TopologyFlowCanvas
              inbounds={inbounds}
              rules={rules}
              outbounds={outbounds}
              nodeId={selectedNodeId}
              inboundFilter={inboundFilter}
            />
          </motion.div>
        )}
      </AnimatePresence>

      <EditorDrawer
        open={ruleDrawer.open}
        title={
          ruleDrawer.item
            ? bi(locale, "ویرایش قانون مسیریابی", "Edit Routing Rule")
            : bi(locale, "ساخت قانون مسیریابی جدید", "Create Routing Rule")
        }
        description={bi(
          locale,
          "دامنه‌ی نود، اینباندها و شرط‌ها را بدون نوشتن JSON خام تنظیم کنید.",
          "Configure target nodes, inbounds, and match chips without raw JSON.",
        )}
        onClose={() => setRuleDrawer({ open: false, item: null })}
      >
        {ruleDrawer.open && (
          <RuleBuilderForm
            initial={ruleDrawer.item}
            defaultNodeIds={selectedNodeId === "all" ? [] : [selectedNodeId]}
            defaultInboundTags={inboundFilter === "all" ? [] : [inboundFilter]}
            nextPriority={nextPriority}
            nodes={nodes}
            inbounds={inbounds}
            outbounds={outbounds}
            ruleSets={ruleSets}
            busy={busy}
            onSave={handleSaveRule}
            onCancel={() => setRuleDrawer({ open: false, item: null })}
          />
        )}
      </EditorDrawer>

      <EditorDrawer
        open={outboundDrawer.open}
        title={
          outboundDrawer.item
            ? bi(locale, "ویرایش خروجی", "Edit Outbound")
            : bi(locale, "افزودن یا ایمپورت خروجی", "Add Or Import Outbound")
        }
        description={bi(
          locale,
          "لینک vless:// یا hy2:// را بچسبانید یا از Preset آماده WARP استفاده کنید.",
          "Paste a vless:// or hy2:// URI or apply the WARP preset.",
        )}
        onClose={() => setOutboundDrawer({ open: false, item: null })}
      >
        {outboundDrawer.open && (
          <OutboundEditorForm
            initial={outboundDrawer.item}
            defaultNodeIds={selectedNodeId === "all" ? [] : [selectedNodeId]}
            nodes={nodes}
            outbounds={outbounds}
            busy={busy}
            onSave={handleSaveOutbound}
            onCancel={() => setOutboundDrawer({ open: false, item: null })}
          />
        )}
      </EditorDrawer>
    </motion.div>
  );
}
