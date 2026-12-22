import { useI18n } from "@/lib/i18n";
import { useAutoAnimate } from "@formkit/auto-animate/react";
import { useQuery } from "@tanstack/react-query";
import { Background, Controls, ReactFlow, type Edge, type Node } from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { Database, Globe, Plus, Route as RouteIcon, Trash2 } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useMemo, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { Switch } from "@/components/ui/switch";
import { proxyApi, type SplitDnsConfig } from "@/lib/api";
import { EASE_OUT, SPRING_RAIL, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";

type RoutingTab = "pipeline" | "rules" | "dns";

export function RoutingPage() {
  const { t } = useI18n();
  const [tab, setTab] = useState<RoutingTab>("pipeline");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [rulesListRef] = useAutoAnimate();

  const { data: inbounds } = useQuery({ queryKey: ["inbounds"], queryFn: proxyApi.listInbounds });
  const { data: outbounds } = useQuery({ queryKey: ["outbounds"], queryFn: proxyApi.listOutbounds });
  const { locale } = useI18n();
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

  const { data: rules, refetch: refetchRules } = useQuery({
    queryKey: ["routing-rules"],
    queryFn: proxyApi.listRoutingRules,
  });
  const { data: ruleSets, refetch: refetchRuleSets } = useQuery({
    queryKey: ["rule-sets"],
    queryFn: proxyApi.listRuleSets,
  });
  const { data: dnsConfig, refetch: refetchDns } = useQuery({
    queryKey: ["dns-config"],
    queryFn: proxyApi.getDns,
  });

  const [ruleName, setRuleName] = useState("Block private LAN");
  const [rulePrio, setRulePrio] = useState("10");
  const [ruleMatch, setRuleMatch] = useState('{"ip_cidr":["10.0.0.0/8","192.168.0.0/16"]}');
  const [ruleOutbound, setRuleOutbound] = useState("direct");

  const [rsTag, setRsTag] = useState("custom-direct");
  const [rsRaw, setRsRaw] = useState("example.com\n192.168.0.0/16");

  const [dnsDraft, setDnsDraft] = useState<SplitDnsConfig | null>(null);
  const activeDns = dnsDraft ?? dnsConfig;

  const { nodes, edges } = useMemo(() => {
    const n: Node[] = [];
    const e: Edge[] = [];
    const ibs = inbounds ?? [];
    const rls = rules ?? [];
    const obs = outbounds ?? [];

    n.push({
      id: "sniffer",
      position: { x: 260, y: 120 },
      data: { label: "Protocol Sniffer\nTLS · QUIC · HTTP · DNS" },
      style: {
        background: "#242424",
        color: "#FDFDFD",
        border: "1px solid #007BB5",
        borderRadius: 10,
        fontSize: 12,
        padding: 10,
        width: 190,
      },
    });

    ibs.forEach((ib, idx) => {
      const id = `ib-${ib.id}`;
      n.push({
        id,
        position: { x: 20, y: 20 + idx * 82 },
        data: { label: `${ib.tag} (${ib.protocol}:${ib.port})` },
        style: {
          background: "#161616",
          color: "#FDFDFD",
          border: "1px solid #6E6E6E",
          borderRadius: 8,
          fontSize: 11,
          padding: 8,
          width: 190,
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
        position: { x: 510, y: 20 + idx * 82 },
        data: { label: `#${rl.priority} ${rl.name}` },
        style: {
          background: "#242424",
          color: "#FDFDFD",
          border: "1px solid #F08700",
          borderRadius: 8,
          fontSize: 11,
          padding: 8,
          width: 185,
        },
      });
      e.push({
        id: `e-sniffer-${id}`,
        source: "sniffer",
        target: id,
        style: { stroke: "#6E6E6E" },
      });
      e.push({
        id: `e-${id}-ob-${rl.outbound_tag}`,
        source: id,
        target: `ob-${rl.outbound_tag}`,
        animated: true,
        style: { stroke: "#F08700" },
      });
    });

    obs.forEach((ob, idx) => {
      const id = `ob-${ob.tag}`;
      n.push({
        id,
        position: { x: 760, y: 20 + idx * 82 },
        data: { label: `${ob.tag} (${ob.protocol})` },
        style: {
          background: ob.is_default ? "#007BB5" : "#161616",
          color: "#FDFDFD",
          border: "1px solid #007BB5",
          borderRadius: 8,
          fontSize: 11,
          padding: 8,
          width: 175,
        },
      });
      if (rls.length === 0) {
        e.push({
          id: `e-sniffer-${id}`,
          source: "sniffer",
          target: id,
          style: { stroke: "#007BB5" },
        });
      }
    });

    return { nodes: n, edges: e };
  }, [inbounds, rules, outbounds]);

  const handleCreateRule = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    try {
      JSON.parse(ruleMatch);
      await proxyApi.createRoutingRule({
        priority: Number(rulePrio) || 100,
        name: ruleName,
        match_json: ruleMatch,
        outbound_tag: ruleOutbound,
        is_enabled: true,
      });
      toast.success(t("Routing rule added"));
      void refetchRules();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t("Invalid rule or match JSON"));
    }
  };

  const handleCompileRuleSet = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    try {
      await proxyApi.createRuleSet({
        tag: rsTag,
        source_type: "local",
        source_url: null,
        format: "zrs",
        raw_rules: rsRaw,
      });
      toast.success(t("Compiled .zrs rule-set '{tag}'", { tag: rsTag }));
      void refetchRuleSets();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : t("Rule-set compilation failed"));
    }
  };

  const handleSaveDns = async (e: FormEvent) => {
    e.preventDefault();
    if (!activeDns) return;
    try {
      await proxyApi.updateDns(activeDns);
      toast.success(t("Split-DNS and FakeIP settings saved"));
      setDnsDraft(null);
      void refetchDns();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Failed to save DNS settings"));
    }
  };

  return (
    <motion.div variants={STAGGER_CONTAINER} initial="hidden" animate="show" className="space-y-5">
      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {t("routing.title")}
          </h1>
          <p className="text-xs text-[#6E6E6E]">
            {t("routing.subtitle")}
          </p>
        </div>
      </motion.div>

      <motion.div variants={STAGGER_ITEM} className="inline-flex rounded-lg border border-[#6E6E6E]/30 bg-[#161616] p-1">
        {(
          [
            { key: "pipeline", label: "Visual Pipeline", icon: RouteIcon },
            { key: "rules", label: "Rules & .zrs Studio", icon: Database },
            { key: "dns", label: "Split-DNS & FakeIP", icon: Globe },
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
                  layoutId="routing-tab-pill"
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
        {tab === "pipeline" && (
          <motion.div
            key="pipeline"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
          >
            <Card className="h-[480px] overflow-hidden">
              <ReactFlow nodes={nodes} edges={edges} fitView className="bg-[#161616]">
                <Background color="#6E6E6E" gap={24} size={1} />
                <Controls />
              </ReactFlow>
            </Card>
          </motion.div>
        )}

        {tab === "rules" && (
          <motion.div
            key="rules"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            className="grid grid-cols-1 lg:grid-cols-12 gap-4"
          >
            <div className="lg:col-span-12">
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
            </div>
            <Card className="lg:col-span-6 p-5 space-y-4">
              <div className="text-sm font-medium">Add Routing Rule</div>
              <form onSubmit={handleCreateRule} className="space-y-3">
                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                  <Input
                    required
                    value={ruleName}
                    onChange={(e) => setRuleName(e.target.value)}
                    placeholder="Rule name"
                    className="col-span-2"
                  />
                  <Input
                    value={rulePrio}
                    onChange={(e) => setRulePrio(e.target.value)}
                    placeholder="Priority"
                    className="font-mono"
                  />
                </div>
                <Input
                  value={ruleMatch}
                  onChange={(e) => setRuleMatch(e.target.value)}
                  placeholder='{"domain_suffix":[".ir"],"ip_cidr":["10.0.0.0/8"]}'
                  className="font-mono text-xs"
                />
                <div className="flex gap-2">
                  <Input
                    value={ruleOutbound}
                    onChange={(e) => setRuleOutbound(e.target.value)}
                    placeholder={t("Target outbound tag")}
                    className="font-mono"
                  />
                  <Button type="submit" size="sm">
                    <Plus className="h-3.5 w-3.5" /> Add
                  </Button>
                </div>
              </form>

              <div ref={rulesListRef} className="space-y-2 pt-2 border-t border-[#6E6E6E]/25">
                {(rules ?? []).map((rl) => (
                  <div
                    key={rl.id}
                    className="flex items-center justify-between gap-2 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3.5 py-2.5"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2 text-xs">
                        <Badge tone="orange" className="font-mono">
                          #{rl.priority}
                        </Badge>
                        <span className="font-medium text-[#FDFDFD] truncate">{rl.name}</span>
                        <Badge tone="blue" className="font-mono">
                          {rl.outbound_tag}
                        </Badge>
                      </div>
                      <div className="text-[11px] font-mono text-[#6E6E6E] truncate mt-1">
                        {rl.match_json}
                      </div>
                    </div>
                    <Button
                      size="icon"
                      variant="ghost"
                      onClick={async () => {
                        await proxyApi.deleteRoutingRule(rl.id);
                        toast.success(t("Rule deleted"));
                        void refetchRules();
                      }}
                    >
                      <Trash2 className="h-3.5 w-3.5 text-[#F08700]" />
                    </Button>
                  </div>
                ))}
              </div>
            </Card>

            <Card className="lg:col-span-6 p-5 space-y-4">
              <div className="text-sm font-medium">Zero-Copy .zrs Rule-Set Compiler</div>
              <form onSubmit={handleCompileRuleSet} className="space-y-3">
                <Input
                  required
                  value={rsTag}
                  onChange={(e) => setRsTag(e.target.value)}
                  placeholder="rule-set tag (e.g. geosite-ads)"
                  className="font-mono"
                />
                <textarea
                  rows={5}
                  value={rsRaw}
                  onChange={(e) => setRsRaw(e.target.value)}
                  placeholder="One domain or CIDR per line..."
                  className="w-full rounded-lg border border-[#6E6E6E]/40 bg-[#161616] p-3 text-xs font-mono text-[#FDFDFD] focus:border-[#007BB5] focus:outline-none"
                />
                <Button type="submit" size="sm">
                  Compile to .zrs
                </Button>
              </form>

              <div className="space-y-2 pt-2 border-t border-[#6E6E6E]/25">
                {(ruleSets ?? []).map((rs) => (
                  <div
                    key={rs.id}
                    className="flex items-center justify-between rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3.5 py-2.5 text-xs"
                  >
                    <div>
                      <div className="font-medium text-[#FDFDFD] font-mono">{rs.tag}</div>
                      <div className="text-[11px] text-[#6E6E6E] font-mono">
                        {rs.format} · {rs.rule_count} entries
                      </div>
                    </div>
                    <Button
                      size="icon"
                      variant="ghost"
                      onClick={async () => {
                        await proxyApi.deleteRuleSet(rs.id);
                        toast.success(t("Rule-set removed"));
                        void refetchRuleSets();
                      }}
                    >
                      <Trash2 className="h-3.5 w-3.5 text-[#F08700]" />
                    </Button>
                  </div>
                ))}
              </div>
            </Card>
          </motion.div>
        )}

        {tab === "dns" && activeDns && (
          <motion.div
            key="dns"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
          >
            <Card className="p-5 max-w-2xl">
              <form onSubmit={handleSaveDns} className="space-y-4">
                <div className="text-sm font-medium">Split-DNS &amp; Persistent FakeIP Pool</div>
                <label className="flex items-center gap-2.5 text-xs text-[#FDFDFD] cursor-pointer select-none">
                  <Switch
                    checked={activeDns.fakeip_enabled}
                    onCheckedChange={(checked) =>
                      setDnsDraft({ ...activeDns, fakeip_enabled: checked })
                    }
                  />
                  <span>Enable Lock-Free Persistent FakeIP Pool</span>
                </label>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  <div className="space-y-1.5">
                    <label className="text-xs text-[#6E6E6E]">FakeIP IPv4 Range</label>
                    <Input
                      value={activeDns.fakeip_inet4_range}
                      onChange={(e) =>
                        setDnsDraft({ ...activeDns, fakeip_inet4_range: e.target.value })
                      }
                      className="font-mono"
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs text-[#6E6E6E]">FakeIP IPv6 Range</label>
                    <Input
                      value={activeDns.fakeip_inet6_range}
                      onChange={(e) =>
                        setDnsDraft({ ...activeDns, fakeip_inet6_range: e.target.value })
                      }
                      className="font-mono"
                    />
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  <div className="space-y-1.5">
                    <label className="text-xs text-[#6E6E6E]">moka SWR Cache Capacity</label>
                    <Input
                      type="number"
                      value={activeDns.cache_capacity}
                      onChange={(e) =>
                        setDnsDraft({
                          ...activeDns,
                          cache_capacity: Number(e.target.value) || 4096,
                        })
                      }
                      className="font-mono"
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs text-[#6E6E6E]">EDNS0 Client Subnet (optional)</label>
                    <Input
                      value={activeDns.edns_client_subnet ?? ""}
                      onChange={(e) =>
                        setDnsDraft({
                          ...activeDns,
                          edns_client_subnet: e.target.value || null,
                        })
                      }
                      placeholder="1.1.1.0/24"
                      className="font-mono"
                    />
                  </div>
                </div>

                <Button type="submit" size="sm">
                  Save DNS configuration
                </Button>
              </form>
            </Card>
          </motion.div>
        )}
      </AnimatePresence>
    </motion.div>
  );
}
