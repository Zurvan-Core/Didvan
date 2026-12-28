import { ManageClients } from "@/components/management";
import { ConfirmAction } from "@/components/confirm-action";
import { ClientTargets, useFleet } from "@/components/fleet";
import { SubscriptionActivity } from "@/components/subscription-activity";
import { TrafficRollupChart } from "@/components/traffic-rollup-chart";
import { useQuery } from "@tanstack/react-query";
import {
  Activity,
  Check,
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  History,
  Info,
  PauseCircle,
  Pencil,
  Plus,
  QrCode,
  RotateCcw,
  Search,
  Smartphone,
  Trash2,
  Users as UsersIcon,
  X,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { QRCodeSVG } from "qrcode.react";
import { useMemo, useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";
import { toast } from "sonner";
import { CopyableField } from "@/components/ui/origin-inputs";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { api, opsApi, proxyApi, publicPortalUrl, type ShareUriItem, type UserRecord } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT, SPRING_RAIL, STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
import { copyToClipboard, formatBytes, formatLabel } from "@/lib/utils";

const STATUS_TABS = ["all", "online", "active", "on_hold", "limited", "expired", "disabled"] as const;
const PAGE_SIZE_OPTIONS = [25, 50, 100, 0] as const;
type InfoTab = "subscription" | "devices" | "history" | "traffic";
type TrafficRange = "24h" | "7d" | "30d";

function csvCell(raw: string | number | boolean | null | undefined): string {
  const s = raw == null ? "" : String(raw);
  const safe = /^[=+\-@\t\r]/.test(s) ? `'${s}` : s;
  return `"${safe.replace(/"/g, '""')}"`;
}

function triggerDownload(content: string, mime: string, filename: string) {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function defaultDateInDays(days: number): string {
  const dt = new Date(Date.now() + days * 86_400_000);
  return new Date(dt.getTime()-dt.getTimezoneOffset()*60000).toISOString().slice(0,10);
}

function quotaBytes(raw:string) {
  const bytes = Math.round(Number(raw)*2**30);
  if (!raw.trim() || !Number.isSafeInteger(bytes) || bytes<0 || (bytes===0 && Number(raw)!==0)) throw new Error("Invalid GiB limit");
  return bytes;
}

export function UsersPage() {
  const { data: users, refetch } = useQuery({
    queryKey: ["users"],
    queryFn: opsApi.listUsers,
    refetchInterval: 10_000,
  });
  const { data: trafficSummary } = useQuery({
    queryKey: ["traffic-summary"],
    queryFn: opsApi.trafficSummary,
    refetchInterval: 10_000,
  });
  const { data: presets } = useQuery({
    queryKey: ["presets"],
    queryFn: opsApi.listPresets,
  });
  const { data: inbounds } = useQuery({
    queryKey: ["inbounds"],
    queryFn: proxyApi.listInbounds,
  });
  const { data: inboundGroups } = useQuery({
    queryKey: ["inbound-groups"],
    queryFn: proxyApi.listInboundGroups,
  });
  const { t } = useI18n();
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState<number>(() => {
    try {
      const saved = Number(localStorage.getItem("didvan_users_page_size"));
      return saved === 25 || saved === 50 || saved === 100 || saved === 0 ? saved : 25;
    } catch {
      return 25;
    }
  });
  const handlePageSizeChange = (val: number) => {
    setPageSize(val);
    setPage(1);
    try {
      localStorage.setItem("didvan_users_page_size", String(val));
    } catch {
      return;
    }
  };
  const [togglingStatusIds, setTogglingStatusIds] = useState<Record<string, boolean>>({});

  const handleToggleUserStatus = async (u: UserRecord) => {
    const currentlyEnabled = u.status === "active" || u.status === "on_hold";
    const nextAction = currentlyEnabled ? "disable" : "enable";
    setTogglingStatusIds((prev) => ({ ...prev, [u.id]: !currentlyEnabled }));
    try {
      await opsApi.bulkUserAction([u.id], nextAction);
      toast.success(
        `${u.username} ${currentlyEnabled ? t("status.disabled") : t("status.active")}`,
      );
      await refetch();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Toggle failed"));
    } finally {
      setTogglingStatusIds((prev) => {
        const next = { ...prev };
        delete next[u.id];
        return next;
      });
    }
  };

  const [statusFilter, setStatusFilter] = useState<(typeof STATUS_TABS)[number]>("all");
  const [search, setSearch] = useState("");
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [createOpen, setCreateOpen] = useState(false);
  const [editUser, setEditUser] = useState<UserRecord | null>(null);
  const [editEmail, setEditEmail] = useState("");
  const [editNote, setEditNote] = useState("");
  const [editStatus, setEditStatus] = useState("active");
  const [editLimitGb, setEditLimitGb] = useState("0");
  const [expiryMode,setExpiryMode] = useState("keep");
  const [exactDate,setExactDate] = useState("");
  const [bindingsReady,setBindingsReady] = useState(false);
  const editSequence=useRef(0);
  const [editExpireDays, setEditExpireDays] = useState("");
  const [editIpLimit, setEditIpLimit] = useState("0");
  const [editResetStrategy, setEditResetStrategy] = useState("none");
  const [editInboundIds, setEditInboundIds] = useState<string[]>([]);
  const [editGroupIds, setEditGroupIds] = useState<string[]>([]);
  const [editRotateToken, setEditRotateToken] = useState(false);
  const [editSaving, setEditSaving] = useState(false);
  const [customDnsResolver, setCustomDnsResolver] = useState("");

  const openEditModal = async (u: UserRecord) => {
    const sequence=++editSequence.current;
    setBindingsReady(false);
    setEditInboundIds([]);
    setExpiryMode("keep");
    setExactDate("");
    setEditUser(u);
    setEditEmail(u.email ?? "");
    setEditNote(u.note ?? "");
    setEditStatus(u.status);
    setEditLimitGb(
      u.traffic_limit_bytes > 0
        ? String(u.traffic_limit_bytes / 2**30)
        : "0",
    );
    setEditExpireDays("");
    setEditIpLimit(String(u.ip_limit));
    setEditResetStrategy(u.reset_strategy || "none");
    setEditGroupIds([...(u.group_ids ?? [])]);
    setEditRotateToken(false);
    try {
      const bound = await opsApi.userBindings(u.id);
      if(sequence!==editSequence.current)return;
      setEditInboundIds(bound);
      setBindingsReady(true);
    } catch (error) {
      if(sequence===editSequence.current) toast.error(String(error));
    }
  };

  const handleSaveEdit = async (e: FormEvent) => {
    e.preventDefault();
    if (!editUser || !bindingsReady || editSaving) return;
    setEditSaving(true);
    try {
      await opsApi.updateUser(editUser.id, {
        email: editEmail.trim() || null,
        note: editNote,
        status: editStatus,
        traffic_limit_bytes: quotaBytes(editLimitGb),
        expire_days: expiryMode==="days" ? Number(editExpireDays) : null,
        expire_at: expiryMode==="exact" ? new Date(exactDate).toISOString() : null,
        clear_expiry: expiryMode==="clear",
        ip_limit: Math.max(0, Number(editIpLimit) || 0),
        reset_strategy: editResetStrategy,
        inbound_ids: editInboundIds,
        group_ids: editGroupIds,
        rotate_token: editRotateToken,
      });
      toast.success(t("Updated client '{name}'", { name: editUser.username }));
      setEditUser(null);
      void refetch();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Failed to update client"));
    } finally {
      setEditSaving(false);
    }
  };
  const [infoClient, setInfoClient] = useState<UserRecord | null>(null);
  const [infoTab, setInfoTab] = useState<InfoTab>("subscription");
  const [trafficRange, setTrafficRange] = useState<TrafficRange>("24h");
  const [infoUris, setInfoUris] = useState<ShareUriItem[]>([]);
  const [copiedSub, setCopiedSub] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const [username, setUsername] = useState("");
  const [email, setEmail] = useState("");
  const [note, setNote] = useState("");
  const [factor, setFactor] = useState("");
  const [rawCap, setRawCap] = useState("");
  const [limitGb, setLimitGb] = useState("100");
  const [lifetime,setLifetime]=useState("");
  const [creating,setCreating]=useState(false);
  const operation=useRef({payload:"",id:""});
  const [expireDate, setExpireDate] = useState(() => defaultDateInDays(30));
  const [onHold, setOnHold] = useState(false);
  const [ipLimit, setIpLimit] = useState("2");
  const [resetStrategy, setResetStrategy] = useState("monthly");
  const fleet = useFleet();
  const [chosenNodes, setChosenNodes] = useState<string[]>([]);
  const [chosenInbounds, setChosenInbounds] = useState<Set<string>>(new Set());
  const [chosenGroupIds, setChosenGroupIds] = useState<Set<string>>(new Set());
  const [groupFilter, setGroupFilter] = useState<string>("all");
  const [ownerFilter, setOwnerFilter] = useState<string>("all");
  const [nodeFilter, setNodeFilter] = useState<string>("all");
  const [expiringSoonOnly, setExpiringSoonOnly] = useState(false);
  const [highUsageOnly, setHighUsageOnly] = useState(false);

  const { data: admins } = useQuery({
    queryKey: ["admins"],
    queryFn: api.listAdmins,
    enabled: fleet.admin,
  });

  const userTrafficQuery = useQuery({
    queryKey: ["user-traffic", infoClient?.id, trafficRange],
    queryFn: () => opsApi.userTraffic(infoClient!.id, trafficRange),
    enabled: Boolean(infoClient && infoTab === "traffic"),
  });

  const trafficTotals = useMemo(() => {
    const pts = userTrafficQuery.data ?? [];
    let up = 0;
    let down = 0;
    for (const p of pts) {
      up += p.bytes_up || 0;
      down += p.bytes_down || 0;
    }
    return { up, down, total: up + down };
  }, [userTrafficQuery.data]);

  const ownerNameMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const a of admins ?? []) {
      map.set(a.id, a.username);
    }
    return map;
  }, [admins]);

  const groupNameMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const g of inboundGroups ?? []) {
      map.set(g.id, g.name);
    }
    return map;
  }, [inboundGroups]);

  const userStats = useMemo(() => {
    const list = users ?? [];
    let online = 0;
    let active = 0;
    let onHold = 0;
    let expired = 0;
    let disabled = 0;
    let limited = 0;
    let usedTotal = 0;
    for (const u of list) {
      if (u.online) online += 1;
      if (u.status === "active") active += 1;
      else if (u.status === "on_hold") onHold += 1;
      else if (u.status === "expired") expired += 1;
      else if (u.status === "disabled") disabled += 1;
      else if (u.status === "limited") limited += 1;
      usedTotal += u.traffic_used_bytes || 0;
    }
    return { total: list.length, online, active, onHold, expired, disabled, limited, usedTotal };
  }, [users]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const nowMs = Date.now();
    const threeDaysMs = 3 * 86_400_000;
    const nodeUsers = nodeFilter !== "all" ? fleet.row(nodeFilter)?.user_ids ?? [] : null;
    return (users ?? []).filter((u) => {
      if (statusFilter === "online") {
        if (!u.online) return false;
      } else if (statusFilter !== "all" && u.status !== statusFilter) {
        return false;
      }
      if (groupFilter !== "all" && !(u.group_ids ?? []).includes(groupFilter)) return false;
      if (ownerFilter !== "all" && u.owner_admin_id !== ownerFilter) return false;
      if (nodeUsers !== null && !nodeUsers.includes(u.id)) return false;
      if (expiringSoonOnly) {
        if (!u.expire_at) return false;
        const diff = Date.parse(u.expire_at) - nowMs;
        if (Number.isNaN(diff) || diff <= 0 || diff > threeDaysMs) return false;
      }
      if (highUsageOnly) {
        if (u.traffic_limit_bytes <= 0 || u.traffic_used_bytes / u.traffic_limit_bytes < 0.85) {
          return false;
        }
      }
      if (q) {
        const hay = `${u.username}\n${u.email ?? ""}\n${u.note ?? ""}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [users, statusFilter, groupFilter, ownerFilter, nodeFilter, expiringSoonOnly, highUsageOnly, search, fleet]);

  const hasActiveFilters =
    statusFilter !== "all" ||
    groupFilter !== "all" ||
    ownerFilter !== "all" ||
    nodeFilter !== "all" ||
    expiringSoonOnly ||
    highUsageOnly ||
    search.trim().length > 0;

  const clearAllFilters = () => {
    setStatusFilter("all");
    setGroupFilter("all");
    setOwnerFilter("all");
    setNodeFilter("all");
    setExpiringSoonOnly(false);
    setHighUsageOnly(false);
    setSearch("");
    setPage(1);
  };

  const exportCsv = () => {
    const headers = [
      "username",
      "email",
      "note",
      "status",
      "traffic_used_bytes",
      "traffic_limit_bytes",
      "expire_at",
      "ip_limit",
      "reset_strategy",
      "owner",
      "groups",
    ];
    const lines = [headers.join(",")];
    for (const u of filtered) {
      lines.push(
        [
          csvCell(u.username),
          csvCell(u.email ?? ""),
          csvCell(u.note ?? ""),
          csvCell(u.status),
          csvCell(u.traffic_used_bytes),
          csvCell(u.traffic_limit_bytes),
          csvCell(u.expire_at ?? ""),
          csvCell(u.ip_limit),
          csvCell(u.reset_strategy),
          csvCell(u.owner_admin_id ? ownerNameMap.get(u.owner_admin_id) ?? u.owner_admin_id : ""),
          csvCell((u.group_ids ?? []).map((id) => groupNameMap.get(id) ?? id).join("|")),
        ].join(","),
      );
    }
    triggerDownload(lines.join("\n"), "text/csv;charset=utf-8", `didvan-users-${new Date().toISOString().slice(0, 10)}.csv`);
    toast.success(fleet.fa ? `خروجی CSV (${filtered.length} کاربر) آماده شد` : `Exported ${filtered.length} client(s) to CSV`);
  };

  const exportJson = () => {
    const rows = filtered.map((u) => ({
      id: u.id,
      username: u.username,
      email: u.email,
      note: u.note ?? "",
      status: u.status,
      traffic_used_bytes: u.traffic_used_bytes,
      traffic_limit_bytes: u.traffic_limit_bytes,
      expire_at: u.expire_at,
      ip_limit: u.ip_limit,
      reset_strategy: u.reset_strategy,
      owner_admin_id: u.owner_admin_id,
      group_ids: u.group_ids ?? [],
      online: Boolean(u.online),
    }));
    triggerDownload(
      JSON.stringify(rows, null, 2),
      "application/json;charset=utf-8",
      `didvan-users-${new Date().toISOString().slice(0, 10)}.json`,
    );
    toast.success(fleet.fa ? `خروجی JSON (${filtered.length} کاربر) آماده شد` : `Exported ${filtered.length} client(s) to JSON`);
  };

  const effectivePageSize = pageSize === 0 ? Math.max(1, filtered.length) : pageSize;
  const totalPages = Math.max(1, Math.ceil(filtered.length / effectivePageSize));
  const safePage = Math.min(page, totalPages);
  const paginated = useMemo(() => {
    if (pageSize === 0) return filtered;
    const start = (safePage - 1) * pageSize;
    return filtered.slice(start, start + pageSize);
  }, [filtered, safePage, pageSize]);

  const toggleSelect = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const directTouched = useRef(false);
  const toggleInboundChoice = (id: string) => {
    directTouched.current=true;
    setChosenInbounds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const openCreateModal = () => {
    operation.current={payload:"",id:""};
    setChosenNodes([]);
    setFactor("");
    setRawCap("");
    setNote("");
    setChosenGroupIds(new Set());
    setErrorMsg(null);
    directTouched.current=false;
    setChosenInbounds(new Set((inbounds ?? []).filter((i) => i.is_enabled && i.allow_all_users).map((i) => i.id)));
    setCreateOpen(true);
  };

  const openInfoModal = async (client: UserRecord) => {
    setInfoClient(client);
    setInfoTab("subscription");
    setTrafficRange("24h");
    setCopiedSub(false);
    try {
      const uris = await proxyApi.subscriptionUris(client.sub_token);
      setInfoUris(uris);
    } catch {
      setInfoUris([]);
    }
  };

  const runBulk = async (action: string) => {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    try {
      await opsApi.bulkUserAction(ids, action);
      toast.success(t("Applied '{action}' to {count} client(s)", { action, count: ids.length }));
      setSelectedIds(new Set());
      void refetch();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : t("Bulk action failed"));
    }
  };

  const handleCreate = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    if(creating)return;
    setCreating(true);
    let expireDays: number | null = null;
    if (expireDate) {
      const diffMs = new Date(`${expireDate}T23:59:59Z`).getTime() - Date.now();
      expireDays = Math.max(1, Math.ceil(diffMs / 86_400_000));
    }

    try {
      for (const id of chosenNodes) {
        const ids = fleet.row(id)?.inbound_ids;
        if (fleet.error || !ids || !inbounds?.some(i => i.is_enabled && ids.includes(i.id) && (chosenInbounds.has(i.id) || inboundGroups?.some(g=>chosenGroupIds.has(g.id)&&!g.is_disabled&&g.inbound_ids.includes(i.id)) || (!chosenGroupIds.size&&!chosenInbounds.size&&i.allow_all_users)))) {
          throw new Error(fleet.fa ? "برای هر نود یک اینباند فعال و مجاز انتخاب کنید." : "Choose an enabled allowed inbound for each node.");
        }
      }
      const payload = {
        rate_pct: factor === "" ? undefined : Math.round(Number(factor) * 100),
        raw_limit: rawCap === "" ? undefined : quotaBytes(rawCap),
        node_ids: chosenNodes,
        username,
        email: email.trim() || null,
        note: note.trim() || null,
        traffic_limit_bytes: quotaBytes(limitGb),
        expire_at: !onHold && !lifetime && expireDate ? new Date(expireDate+"T23:59:59").toISOString() : null,
        lifetime_seconds: !onHold && lifetime ? Number(lifetime)*3600 : null,
        on_hold_days: onHold ? expireDays ?? 30 : null,
        ip_limit: Number(ipLimit) || 0,
        reset_strategy: resetStrategy,
        inbound_ids: Array.from(chosenInbounds),
        group_ids: Array.from(chosenGroupIds),
      };
      const serialized=JSON.stringify(payload);
      if(operation.current.payload!==serialized) operation.current={payload:serialized,id:crypto.randomUUID?.()??""};
      const created=await opsApi.createUser({...payload,operation_id:operation.current.id||undefined});
      setUsername("");
      setEmail("");
      setNote("");
      setChosenInbounds(new Set());
      setChosenGroupIds(new Set());
      setCreateOpen(false);
      toast.success(t("Client '{name}' created", { name: created.username }));
      void refetch();
      void fleet.refresh();
      void openInfoModal(created);
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Failed to create client";
      setErrorMsg(msg);
      toast.error(msg);
    } finally {setCreating(false);}
  };

  const baseOrigin = window.location.origin;

  const copySubUrl = async (token: string) => {
    const ok = await copyToClipboard(`${baseOrigin}/sub/${token}`);
    if (ok) {
      setCopiedSub(true);
      toast.success(t("Subscription link copied"));
      setTimeout(() => setCopiedSub(false), 1800);
    } else {
      toast.error(t("Failed to copy link"));
    }
  };

  return (
    <motion.div variants={STAGGER_CONTAINER} initial="hidden" animate="show" className="space-y-5">
      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">{t("users.title")}</h1>
          <p className="text-xs text-[#6E6E6E]">
            {t("users.subtitle")}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="secondary" disabled={filtered.length === 0} onClick={exportCsv}>
            <Download className="h-3.5 w-3.5" strokeWidth={1.75} />
            CSV
          </Button>
          <Button size="sm" variant="secondary" disabled={filtered.length === 0} onClick={exportJson}>
            <Download className="h-3.5 w-3.5" strokeWidth={1.75} />
            JSON
          </Button>
          <Button size="sm" onClick={openCreateModal}>
            <Plus className="h-3.5 w-3.5" strokeWidth={2} /> {t("users.create")}
          </Button>
        </div>
      </motion.div>

      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />

      <motion.div variants={STAGGER_ITEM} className="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-7 gap-2.5">
        <button
          type="button"
          onClick={() => { setStatusFilter("all"); setPage(1); }}
          className="text-start rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3 py-2.5 hover:border-[#007BB5]/60 transition-colors cursor-pointer"
        >
          <div className="text-[11px] text-[#6E6E6E]">{t("users.totalClients")}</div>
          <div className="text-lg font-semibold font-mono tabular-nums text-[#FDFDFD] mt-0.5">{userStats.total}</div>
        </button>
        <button
          type="button"
          onClick={() => { setStatusFilter("online"); setPage(1); }}
          className="text-start rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3 py-2.5 hover:border-[#007BB5] transition-colors cursor-pointer"
        >
          <div className="flex items-center gap-1.5 text-[11px] text-[#6E6E6E]">
            <span className="h-2 w-2 rounded-full bg-[#007BB5] animate-pulse" />
            {t("users.onlineNow")}
          </div>
          <div className="text-lg font-semibold font-mono tabular-nums text-[#007BB5] mt-0.5">{userStats.online}</div>
        </button>
        <button
          type="button"
          onClick={() => { setStatusFilter("active"); setPage(1); }}
          className="text-start rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3 py-2.5 hover:border-[#007BB5]/60 transition-colors cursor-pointer"
        >
          <div className="text-[11px] text-[#6E6E6E]">{t("status.active")}</div>
          <div className="text-lg font-semibold font-mono tabular-nums text-[#007BB5] mt-0.5">{userStats.active}</div>
        </button>
        <button
          type="button"
          onClick={() => { setStatusFilter("on_hold"); setPage(1); }}
          className="text-start rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3 py-2.5 hover:border-[#6E6E6E]/60 transition-colors cursor-pointer"
        >
          <div className="text-[11px] text-[#6E6E6E]">{t("status.on_hold")}</div>
          <div className="text-lg font-semibold font-mono tabular-nums text-[#FDFDFD]/85 mt-0.5">{userStats.onHold}</div>
        </button>
        <button
          type="button"
          onClick={() => { setStatusFilter("expired"); setPage(1); }}
          className="text-start rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3 py-2.5 hover:border-[#F08700]/60 transition-colors cursor-pointer"
        >
          <div className="text-[11px] text-[#6E6E6E]">{t("status.expired")}</div>
          <div className="text-lg font-semibold font-mono tabular-nums text-[#F08700] mt-0.5">{userStats.expired}</div>
        </button>
        <button
          type="button"
          onClick={() => { setStatusFilter("disabled"); setPage(1); }}
          className="text-start rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3 py-2.5 hover:border-[#F08700]/60 transition-colors cursor-pointer"
        >
          <div className="text-[11px] text-[#6E6E6E]">{t("status.disabled")} / {t("status.limited")}</div>
          <div className="text-lg font-semibold font-mono tabular-nums text-[#FDFDFD]/75 mt-0.5">{userStats.disabled + userStats.limited}</div>
        </button>
        <div className="col-span-2 sm:col-span-2 lg:col-span-1 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3 py-2.5">
          <div className="text-[11px] text-[#6E6E6E]">{t("users.totalTraffic")}</div>
          <div className="text-sm font-semibold font-mono tabular-nums text-[#FDFDFD] mt-0.5">
            {formatBytes(trafficSummary?.total_bytes ?? userStats.usedTotal)}
          </div>
          {trafficSummary && (
            <div className="flex items-center gap-2 text-[10px] font-mono mt-0.5">
              <span className="text-[#007BB5]">↓{formatBytes(trafficSummary.total_down_bytes)}</span>
              <span className="text-[#F08700]">↑{formatBytes(trafficSummary.total_up_bytes)}</span>
            </div>
          )}
        </div>
      </motion.div>

      <motion.div variants={STAGGER_ITEM} className="flex flex-wrap items-center justify-between gap-3">
        <div className="inline-flex flex-wrap rounded-lg border border-[#6E6E6E]/30 bg-[#161616] p-1">
          {STATUS_TABS.map((st) => {
            const active = statusFilter === st;
            return (
              <button
                key={st}
                type="button"
                onClick={() => { setStatusFilter(st); setPage(1); }}
                className="relative rounded-md px-3 py-1 text-xs font-medium cursor-pointer border-0 bg-transparent"
              >
                {active && (
                  <motion.div
                    layoutId="clients-status-pill"
                    transition={SPRING_RAIL}
                    className="absolute inset-0 rounded-md bg-[#007BB5]"
                  />
                )}
                <span className={`relative z-10 ${active ? "text-[#FDFDFD]" : "text-[#FDFDFD]/70"}`}>
                  {t(`status.${st}`)}
                </span>
              </button>
            );
          })}
        </div>

        <div className="flex flex-wrap items-center gap-2 w-full">
          {(inboundGroups ?? []).length > 0 && (
            <AppSelect
              value={groupFilter}
              onValueChange={(v) => { setGroupFilter(v); setPage(1); }}
              className="h-9 w-44 text-xs"
              options={[
                { value: "all", label: t("groups.allGroups") },
                ...(inboundGroups ?? []).map((g) => ({
                  value: g.id,
                  label: `${g.name} (${g.user_count ?? g.user_ids?.length ?? 0})`,
                })),
              ]}
            />
          )}
          {fleet.admin && (admins ?? []).length > 0 && (
            <AppSelect
              value={ownerFilter}
              onValueChange={(v) => { setOwnerFilter(v); setPage(1); }}
              className="h-9 w-44 text-xs"
              options={[
                { value: "all", label: fleet.fa ? "همه مالک‌ها" : "All Owners" },
                ...(admins ?? []).map((a) => ({
                  value: a.id,
                  label: `${a.username} (${formatLabel(a.role)})`,
                })),
              ]}
            />
          )}
          {fleet.admin && fleet.items.length > 0 && (
            <AppSelect
              value={nodeFilter}
              onValueChange={(v) => { setNodeFilter(v); setPage(1); }}
              className="h-9 w-44 text-xs"
              options={[
                { value: "all", label: fleet.fa ? "همه نودها" : "All Nodes" },
                ...fleet.items.map((n) => ({
                  value: n.id,
                  label: n.name + (n.is_local ? (fleet.fa ? " · محلی" : " · Local") : ""),
                })),
              ]}
            />
          )}
          <Button
            type="button"
            size="sm"
            variant={expiringSoonOnly ? "danger" : "secondary"}
            onClick={() => { setExpiringSoonOnly((v) => !v); setPage(1); }}
            className="h-9"
          >
            {fleet.fa ? "انقضا ≤ ۳ روز" : "Expiring ≤ 3d"}
          </Button>
          <Button
            type="button"
            size="sm"
            variant={highUsageOnly ? "danger" : "secondary"}
            onClick={() => { setHighUsageOnly((v) => !v); setPage(1); }}
            className="h-9"
          >
            {fleet.fa ? "مصرف ≥ ۸۵٪" : "Usage ≥ 85%"}
          </Button>
          <div className="relative flex-1 min-w-[200px] sm:max-w-xs ms-auto">
            <Search className="h-3.5 w-3.5 text-[#6E6E6E] absolute start-3 top-1/2 -translate-y-1/2" />
            <Input
              value={search}
              onChange={(e) => { setSearch(e.target.value); setPage(1); }}
              placeholder={fleet.fa ? "جستجو نام، ایمیل یا یادداشت..." : "Search name, email, or note..."}
              className="ps-9 h-9 text-xs"
            />
          </div>
          {hasActiveFilters && (
            <Button type="button" size="sm" variant="ghost" onClick={clearAllFilters} className="h-9">
              <X className="h-3.5 w-3.5" />
              {fleet.fa ? "پاک کردن فیلترها" : "Clear Filters"}
            </Button>
          )}
        </div>
      </motion.div>

      <AnimatePresence>
        {selectedIds.size > 0 && (
          <motion.div
            initial={{ opacity: 0, y: -6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -6 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[#242424] border border-[#007BB5] px-4 py-2.5 text-xs"
          >
            <div className="flex flex-wrap items-center justify-between gap-2 w-full">
              <span className="font-mono font-semibold text-[#FDFDFD]">
                {selectedIds.size} {t("users.selected")}
              </span>
              <div className="flex flex-wrap items-center gap-2">
                <Button size="sm" variant="primary" onClick={() => runBulk("enable")}>
                  <CheckCircle2 className="h-3.5 w-3.5" /> {t("users.enable")}
                </Button>
                <Button size="sm" variant="secondary" onClick={() => runBulk("disable")}>
                  <PauseCircle className="h-3.5 w-3.5" /> {t("users.disable")}
                </Button>
                <Button size="sm" variant="secondary" onClick={() => runBulk("reset_traffic")}>
                  <RotateCcw className="h-3.5 w-3.5" /> {t("users.resetTraffic")}
                </Button>
                <ConfirmAction
                  label={t("users.delete")}
                  description={
                    String(selectedIds.size) +
                    (fleet.fa
                      ? " کاربر و اشتراک‌های آن‌ها حذف می‌شوند."
                      : " clients and their subscriptions will be deleted.")
                  }
                  run={() => runBulk("delete")}
                />
              </div>
            </div>
            <ManageClients
              ids={Array.from(selectedIds)}
              fa={fleet.fa}
              superAdmin={fleet.superAdmin}
              onDone={() => {
                setSelectedIds(new Set());
                void refetch();
              }}
            />
          </motion.div>
        )}
      </AnimatePresence>

      <motion.div variants={STAGGER_ITEM}>
        <Card className="p-3 sm:p-4">
          <div className="md:hidden space-y-2.5">
            {paginated.length === 0 ? (
              <div className="py-10 text-center text-xs text-[#6E6E6E]">
                <div className="flex flex-col items-center gap-2">
                  <UsersIcon className="h-5 w-5 text-[#6E6E6E]" />
                  <span>{t("users.empty")}</span>
                </div>
              </div>
            ) : (
              paginated.map((u) => {
                const pct =
                  u.traffic_limit_bytes > 0
                    ? Math.min((u.traffic_used_bytes / u.traffic_limit_bytes) * 100, 100)
                    : 0;
                const isEnabled =
                  u.id in togglingStatusIds
                    ? togglingStatusIds[u.id]
                    : u.status === "active" || u.status === "on_hold";
                const tone =
                  u.status === "active" ? "blue" : u.status === "on_hold" ? "grey" : "orange";
                return (
                  <div
                    key={u.id}
                    className="rounded-lg border border-[#6E6E6E]/25 bg-[#161616] p-3 space-y-2.5"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-2 min-w-0">
                        <Switch
                          size="sm"
                          checked={selectedIds.has(u.id)}
                          onCheckedChange={() => toggleSelect(u.id)}
                          aria-label={`Select ${u.username}`}
                        />
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5 min-w-0">
                            <span
                              title={u.online ? `${t("users.onlineNow")} (${u.active_connections ?? 1})` : t("users.offline")}
                              className={`h-2 w-2 shrink-0 rounded-full ${u.online ? "bg-[#007BB5]" : "bg-[#6E6E6E]/40"}`}
                            />
                            <span className="font-medium text-sm text-[#FDFDFD] truncate">{u.username}</span>
                            {u.online && (u.active_connections ?? 0) > 0 && (
                              <Badge tone="blue" className="px-1.5 py-0 text-[10px] font-mono shrink-0">
                                {u.active_connections} {fleet.fa ? "اتصال" : "conn"}
                              </Badge>
                            )}
                          </div>
                          {u.email && <div className="text-[11px] text-[#6E6E6E] truncate">{u.email}</div>}
                          {u.note && <div className="text-[11px] text-[#FDFDFD]/70 truncate max-w-[220px]">{u.note}</div>}
                        </div>
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        <Switch
                          size="sm"
                          checked={isEnabled}
                          onCheckedChange={() => void handleToggleUserStatus(u)}
                          aria-label={`${u.username} ${isEnabled ? t("users.disable") : t("users.enable")}`}
                        />
                        <Badge tone={tone}>{t(`status.${u.status}`)}</Badge>
                      </div>
                    </div>
                    <div className="space-y-1">
                      <div className="flex items-center justify-between text-[11px] font-mono text-[#FDFDFD]/85">
                        <span dir="ltr">
                          {formatBytes(u.traffic_used_bytes)} /{" "}
                          {u.traffic_limit_bytes > 0 ? formatBytes(u.traffic_limit_bytes) : t("users.unlimited")}
                        </span>
                        <span className="text-[#6E6E6E]">
                          {u.expire_at
                            ? new Date(u.expire_at).toLocaleDateString()
                            : u.on_hold_duration_secs
                              ? `${Math.round(u.on_hold_duration_secs / 86400)}d`
                              : t("users.never")}
                        </span>
                      </div>
                      <div className="h-1.5 w-full rounded-full bg-[#242424] overflow-hidden">
                        <div
                          className="h-full rounded-full"
                          style={{
                            width: `${pct}%`,
                            backgroundColor: pct > 85 ? "#F08700" : "#007BB5",
                          }}
                        />
                      </div>
                    </div>
                    <div className="flex items-center justify-between gap-2 pt-1 border-t border-[#6E6E6E]/20">
                      <span className="font-mono text-[11px] text-[#6E6E6E]">
                        {u.ip_limit > 0 ? `${u.ip_limit} IP` : "∞ IP"} · {u.reset_strategy}
                      </span>
                      <div className="flex items-center gap-1.5">
                        <Button size="sm" variant="secondary" onClick={() => void openEditModal(u)}>
                          <Pencil className="h-3.5 w-3.5" /> {t("users.edit")}
                        </Button>
                        <Button size="sm" variant="primary" onClick={() => void openInfoModal(u)}>
                          <Info className="h-3.5 w-3.5" /> {t("users.info")}
                        </Button>
                        <Button
                          size="icon"
                          variant="ghost"
                          onClick={async () => {
                            await opsApi.bulkUserAction([u.id], "delete");
                            toast.success(u.username);
                            void refetch();
                          }}
                          title={t("users.delete")}
                        >
                          <Trash2 className="h-3.5 w-3.5 text-[#F08700]" />
                        </Button>
                      </div>
                    </div>
                  </div>
                );
              })
            )}
          </div>
          <div className="hidden md:block overflow-x-auto">
          <table className="w-full text-xs text-start">
            <thead className="text-[#6E6E6E] border-b border-[#6E6E6E]/25">
              <tr>
                <th className="px-2 py-2.5 w-10">
                  <Switch
                    size="sm"
                    checked={filtered.length > 0 && selectedIds.size === filtered.length}
                    onCheckedChange={(checked) =>
                      setSelectedIds(checked ? new Set(filtered.map((u) => u.id)) : new Set())
                    }
                    aria-label={t("users.selectAll")}
                  />
                </th>
                <th className="px-2 py-2.5 text-start font-medium whitespace-nowrap">{t("users.colClient")}</th>
                <th className="px-2 py-2.5 text-start font-medium whitespace-nowrap">{t("users.colStatus")}</th>
                <th className="px-2 py-2.5 text-start font-medium whitespace-nowrap">{t("users.colQuota")}</th>
                <th className="px-2 py-2.5 text-start font-medium whitespace-nowrap">{t("users.colIpReset")}</th>
                <th className="px-2 py-2.5 text-start font-medium whitespace-nowrap">{t("users.colExpires")}</th>
                <th className="px-2 py-2.5 text-end font-medium whitespace-nowrap">{t("users.colActions")}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#6E6E6E]/20">
              {filtered.length === 0 ? (
                <tr>
                  <td colSpan={7} className="py-10 text-center text-[#6E6E6E]">
                    <div className="flex flex-col items-center gap-2">
                      <UsersIcon className="h-5 w-5 text-[#6E6E6E]" />
                      <span>{t("users.empty")}</span>
                    </div>
                  </td>
                </tr>
              ) : (
                paginated.map((u) => {
                  const pct =
                    u.traffic_limit_bytes > 0
                      ? Math.min((u.traffic_used_bytes / u.traffic_limit_bytes) * 100, 100)
                      : 0;
                  const isEnabled =
                    u.id in togglingStatusIds
                      ? togglingStatusIds[u.id]
                      : u.status === "active" || u.status === "on_hold";
                  const tone =
                    u.status === "active" ? "blue" : u.status === "on_hold" ? "grey" : "orange";
                  return (
                    <tr key={u.id} className="hover:bg-[#161616]/60 transition-[background-color] duration-100">
                      <td className="px-2 py-3 whitespace-nowrap">
                        <Switch
                          size="sm"
                          checked={selectedIds.has(u.id)}
                          onCheckedChange={() => toggleSelect(u.id)}
                          aria-label={`Select ${u.username}`}
                        />
                      </td>
                      <td className="px-2 py-3 whitespace-nowrap max-w-[14rem]">
                        <div className="flex items-center gap-2">
                          <span
                            title={u.online ? `${t("users.onlineNow")} (${u.active_connections ?? 1})` : t("users.offline")}
                            className={`h-2 w-2 shrink-0 rounded-full ${u.online ? "bg-[#007BB5]" : "bg-[#6E6E6E]/40"}`}
                          />
                          <span className="font-medium text-[#FDFDFD]">{u.username}</span>
                          {u.online && (u.active_connections ?? 0) > 0 && (
                            <Badge tone="blue" className="px-1.5 py-0 text-[10px] font-mono">
                              {u.active_connections} {fleet.fa ? "اتصال" : "conn"}
                            </Badge>
                          )}
                        </div>
                        {u.email && <div className="text-[11px] text-[#6E6E6E]">{u.email}</div>}
                        {u.note && (
                          <div className="text-[11px] text-[#FDFDFD]/70 truncate max-w-[190px]" title={u.note}>
                            {u.note}
                          </div>
                        )}
                        {(u.group_ids ?? []).length > 0 && (
                          <div className="mt-1 flex flex-wrap gap-1">
                            {(u.group_ids ?? []).map((gid) => {
                              const gName = groupNameMap.get(gid);
                              if (!gName) return null;
                              return (
                                <Badge key={gid} tone="blue" className="px-1.5 py-0 text-[10px]">
                                  {gName}
                                </Badge>
                              );
                            })}
                          </div>
                        )}
                      </td>
                      <td className="px-2 py-3 whitespace-nowrap">
                        <div className="flex items-center gap-2">
                          <Switch
                            size="sm"
                            checked={isEnabled}
                            onCheckedChange={() => void handleToggleUserStatus(u)}
                            aria-label={`${u.username} ${isEnabled ? t("users.disable") : t("users.enable")}`}
                          />
                          <Badge tone={tone}>{t(`status.${u.status}`)}</Badge>
                        </div>
                      </td>
                      <td className="px-2 py-3 min-w-[120px]">
                        <div className="space-y-1">
                          <div dir="ltr" className="font-mono text-[11px] text-[#FDFDFD]/90 w-fit">
                            {formatBytes(u.traffic_used_bytes)} /{" "}
                            {u.traffic_limit_bytes > 0 ? formatBytes(u.traffic_limit_bytes) : t("users.unlimited")}
                          </div>
                          <div className="h-1.5 w-28 rounded-full bg-[#161616] overflow-hidden">
                            <div
                              className="h-full rounded-full"
                              style={{
                                width: `${pct}%`,
                                backgroundColor: pct > 85 ? "#F08700" : "#007BB5",
                              }}
                            />
                          </div>
                        </div>
                      </td>
                      <td className="px-3 py-3 font-mono text-[#6E6E6E] whitespace-nowrap">
                        {u.ip_limit > 0 ? `${u.ip_limit} IPs` : "∞ IPs"} · {u.reset_strategy}
                      </td>
                      <td className="px-3 py-3 font-mono text-[#6E6E6E] whitespace-nowrap">
                        {u.expire_at
                          ? new Date(u.expire_at).toLocaleDateString()
                          : u.on_hold_duration_secs
                            ? `On-Hold (${Math.round(u.on_hold_duration_secs / 86400)}d)`
                            : t("users.never")}
                      </td>
                      <td className="px-3 py-3 text-end whitespace-nowrap">
                        <div className="inline-flex items-center gap-1.5">
                          <Button size="sm" variant="secondary" onClick={() => void openEditModal(u)}>
                            <Pencil className="h-3.5 w-3.5" /> {t("users.edit")}
                          </Button>
                          <Button size="sm" variant="primary" onClick={() => void openInfoModal(u)}>
                            <Info className="h-3.5 w-3.5" /> {t("users.info")}
                          </Button>
                          <Button
                            size="icon"
                            variant="ghost"
                            onClick={async () => {
                              await opsApi.bulkUserAction([u.id], "delete");
                              toast.success(t("Client '{name}' deleted", { name: u.username }));
                              void refetch();
                            }}
                            title={t("Delete client")}
                          >
                            <Trash2 className="h-3.5 w-3.5 text-[#F08700]" />
                          </Button>
                        </div>
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
          </div>
          {filtered.length > 0 && (
            <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-[#6E6E6E]/25 pt-3 text-xs text-[#6E6E6E]">
              <div className="flex flex-wrap items-center gap-3">
                <span className="font-mono">
                  {t("users.showing")} {pageSize === 0 ? 1 : (safePage - 1) * pageSize + 1}–{pageSize === 0 ? filtered.length : Math.min(safePage * pageSize, filtered.length)} {t("users.of")} {filtered.length}
                </span>
                <div className="inline-flex items-center gap-1 rounded-md border border-[#6E6E6E]/30 bg-[#161616] p-0.5">
                  <span className="px-1.5 text-[11px] text-[#6E6E6E]">{t("users.perPage")}:</span>
                  {PAGE_SIZE_OPTIONS.map((opt) => (
                    <button
                      key={opt}
                      type="button"
                      onClick={() => handlePageSizeChange(opt)}
                      className={`rounded px-2 py-0.5 text-[11px] font-mono cursor-pointer border-0 transition-colors ${
                        pageSize === opt
                          ? "bg-[#007BB5] text-[#FDFDFD]"
                          : "bg-transparent text-[#FDFDFD]/70 hover:text-[#FDFDFD]"
                      }`}
                    >
                      {opt === 0 ? t("users.allRows") : opt}
                    </button>
                  ))}
                </div>
              </div>
              {totalPages > 1 && (
                <div className="flex items-center gap-2">
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={safePage <= 1}
                    onClick={() => setPage((p) => Math.max(1, p - 1))}
                  >
                    {t("users.prev")}
                  </Button>
                  <span className="font-mono text-[#FDFDFD]">
                    {t("users.page")} {safePage} {t("users.of")} {totalPages}
                  </span>
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={safePage >= totalPages}
                    onClick={() => setPage((p) => Math.min(totalPages, p + 1))}
                  >
                    {t("users.next")}
                  </Button>
                </div>
              )}
            </div>
          )}
        </Card>
      </motion.div>

      {createPortal(
        <AnimatePresence>
          {editUser && (
            <motion.div
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.16, ease: EASE_OUT }}
              className="fixed inset-0 z-[100] flex items-center justify-end bg-black/75"
              onClick={() => setEditUser(null)}
            >
              <motion.div
                initial={{ opacity: 0, x: 40 }}
                animate={{ opacity: 1, x: 0 }}
                exit={{ opacity: 0, x: 40 }}
                transition={{ duration: 0.2, ease: EASE_OUT }}
                onClick={(e) => e.stopPropagation()}
                className="flex h-full w-full max-w-md flex-col border-l border-[#6E6E6E]/35 bg-[#242424] p-6 text-[#FDFDFD] shadow-2xl"
              >
                <div className="mb-4 flex items-center justify-between">
                  <div>
                    <div><h2 className="text-base font-semibold">{fleet.fa?"ویرایش کاربر":"Edit client"} · {editUser.username}</h2>
                    {fleet.admin && <p className="text-xs">{fleet.fa?"نودها":"Nodes"} · {fleet.items.filter(n=>fleet.row(n.id)?.user_ids.includes(editUser.id)).map(n=>n.name).join(" · ") || "—"}</p>}</div>
                    <p className="font-mono text-xs text-[#6E6E6E]">{editUser.id}</p>
                  </div>
                  <button
                    type="button"
                    onClick={() => setEditUser(null)}
                    className="p-1.5 text-[#6E6E6E] hover:text-[#FDFDFD]"
                  >
                    <X className="h-4 w-4" />
                  </button>
                </div>
                <form
                  onSubmit={(e) => void handleSaveEdit(e)}
                  className="flex flex-1 flex-col space-y-4 overflow-y-auto"
                >
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#6E6E6E]">{t("Status")}</label>
                    <AppSelect
                      value={editStatus}
                      onValueChange={setEditStatus}
                      options={[
                        { value: "active", label: t("Active") },
                        { value: "disabled", label: t("Disabled") },
                        { value: "on_hold", label: t("On Hold") },
                        { value: "limited", label: t("Limited") },
                        { value: "expired", label: t("Expired") },
                      ]}
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#6E6E6E]">{t("Email")}</label>
                    <Input
                      value={editEmail}
                      onChange={(e) => setEditEmail(e.target.value)}
                      placeholder="client@example.com"
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#6E6E6E]">
                      {fleet.fa ? "یادداشت مدیر (اختیاری)" : "Admin Note (Optional)"}
                    </label>
                    <textarea
                      rows={2}
                      maxLength={500}
                      value={editNote}
                      onChange={(e) => setEditNote(e.target.value)}
                      placeholder={fleet.fa ? "توضیح داخلی درباره کاربر..." : "Internal note about this client..."}
                      className="w-full rounded-lg border border-[#6E6E6E]/40 bg-[#161616] px-3 py-2 text-xs text-[#FDFDFD] placeholder:text-[#6E6E6E] focus:border-[#007BB5] focus:outline-none focus:ring-2 focus:ring-[#007BB5]/30"
                    />
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div className="space-y-1.5">
                      <label className="text-xs font-medium text-[#6E6E6E]">Traffic Limit (GiB)</label>
                      <Input
                        type="number"
                        min={0} step="any" required value={editLimitGb}
                        onChange={(e) => setEditLimitGb(e.target.value)}
                        className="font-mono"
                      />
                    </div>
                    <div className="space-y-1.5">
                      <label className="text-xs">{fleet.fa?"زمان پایان اشتراک":"Expiry"}</label>
                      <AppSelect value={expiryMode} onValueChange={setExpiryMode} options={[
                        {value:"keep",label:fleet.fa?"بدون تغییر":"Keep current"},
                        {value:"days",label:fleet.fa?"تعداد روز از امروز":"Days from now"},
                        {value:"exact",label:fleet.fa?"تاریخ و ساعت محلی":"Local date and time"},
                        {value:"clear",label:fleet.fa?"حذف انقضا · نامحدود":"Clear expiry · unlimited"},
                      ]}/>
                      {expiryMode==="days" && <Input required type="number" min={1} value={editExpireDays} onChange={e=>setEditExpireDays(e.target.value)}/>}
                      {expiryMode==="exact" && <Input required type="datetime-local" value={exactDate} onChange={e=>setExactDate(e.target.value)}/>}
                    </div>
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div className="space-y-1.5">
                      <label className="text-xs font-medium text-[#6E6E6E]">{t("IP Limit")}</label>
                      <Input
                        type="number"
                        value={editIpLimit}
                        onChange={(e) => setEditIpLimit(e.target.value)}
                        className="font-mono"
                      />
                    </div>
                    <div className="space-y-1.5">
                      <label className="text-xs font-medium text-[#6E6E6E]">Reset Strategy</label>
                      <AppSelect
                        value={editResetStrategy}
                        onValueChange={setEditResetStrategy}
                        options={[
                          { value: "none", label: t("Never") },
                          { value: "daily", label: t("Daily") },
                          { value: "weekly", label: t("Weekly") },
                          { value: "monthly", label: t("Monthly") },
                        ]}
                      />
                    </div>
                  </div>
                  <div className="space-y-2">
                    <label className="text-xs font-medium text-[#6E6E6E]">{t("users.boundInbounds")}</label>
                    {(inboundGroups ?? []).length > 0 && (
                      <div className="flex flex-wrap gap-1.5">
                        {(inboundGroups ?? []).map((g) => {
                          const assigned = editGroupIds.includes(g.id);
                          return (
                            <button
                              key={g.id}
                              type="button"
                              onClick={() => {
                                setEditGroupIds((prev) =>
                                  assigned ? prev.filter((x) => x !== g.id) : [...prev, g.id],
                                );

                              }}
                              className={`rounded-md px-2 py-1 text-[11px] font-medium transition-colors cursor-pointer ${
                                assigned
                                  ? "bg-[#007BB5] text-[#FDFDFD] border border-[#007BB5]"
                                  : "border border-[#007BB5]/50 bg-[#161616] text-[#FDFDFD] hover:bg-[#007BB5]/30"
                              }`}
                            >
                              {g.name} ({g.inbound_ids.length}) {g.is_disabled && (fleet.fa?"غیرفعال":"Disabled")}
                            </button>
                          );
                        })}
                      </div>
                    )}
                    <div className="text-xs">{fleet.fa?"دسترسی مستقیم، مستقل از عضویت گروه":"Direct access, independent of groups"}</div>
                    <div className="max-h-40 space-y-1.5 overflow-y-auto rounded-lg border border-[#6E6E6E]/25 bg-[#1D1D1D] p-3">
                      {(inbounds ?? []).map((ib) => {
                        const checked = editInboundIds.includes(ib.id);
                        return (
                          <div key={ib.id} className="flex items-center justify-between text-xs">
                            <span className="truncate text-[#FDFDFD]">
                              {ib.remark || ib.tag}{" "}
                              <span className="font-mono text-[#6E6E6E]">:{ib.port}</span>
                            </span>
                            <Switch
                              checked={checked}
                              onCheckedChange={(v) =>
                                setEditInboundIds((prev) =>
                                  v ? [...prev, ib.id] : prev.filter((x) => x !== ib.id),
                                )
                              }
                            />
                          </div>
                        );
                      })}
                    </div>
                  </div>
                  <div className="flex items-center justify-between rounded-lg border border-[#6E6E6E]/25 bg-[#1D1D1D] px-3 py-2.5">
                    <div>
                      <div className="text-xs font-medium text-[#FDFDFD]">{t("users.rotateToken")}</div>
                      <div className="text-[11px] text-[#6E6E6E]">
                        {t("users.rotateTokenDesc")}
                      </div>
                    </div>
                    <Switch checked={editRotateToken} onCheckedChange={setEditRotateToken} />
                  </div>
                  <div className="mt-auto flex items-center justify-end gap-2 border-t border-[#6E6E6E]/25 pt-4">
                    <Button type="button" variant="secondary" onClick={() => setEditUser(null)}>{t("Cancel")}</Button>
                    <Button type="submit" disabled={editSaving || !bindingsReady}>
                      {editSaving ? t("users.saving") : t("users.saveSync")}
                    </Button>
                  </div>
                </form>
              </motion.div>
            </motion.div>
          )}
        </AnimatePresence>,
        document.body,
      )}

      {createPortal(
        <AnimatePresence>
          {createOpen && (
            <motion.div
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.16, ease: EASE_OUT }}
              className="fixed inset-0 z-[100] flex items-center justify-center bg-black/75 p-4"
              onClick={() => setCreateOpen(false)}
            >
              <motion.div
                initial={{ opacity: 0, scale: 0.96, y: 8 }}
                animate={{ opacity: 1, scale: 1, y: 0 }}
                exit={{ opacity: 0, scale: 0.96, y: 6 }}
                transition={{ duration: 0.18, ease: EASE_OUT }}
                onClick={(e) => e.stopPropagation()}
                className="w-full max-w-lg max-h-[88dvh] overflow-y-auto rounded-xl border border-[#6E6E6E]/35 bg-[#242424] p-6 shadow-2xl text-[#FDFDFD] space-y-4"
              >
              <div className="flex items-center justify-between">
                <div>
                  <h2 className="text-base font-semibold">{t("Create a Client")}</h2>
                  <p className="text-xs text-[#6E6E6E]">{t("Configure client credentials, data cap, expiry date, and assigned inbounds")}</p>
                </div>
                <Button size="icon" variant="ghost" onClick={() => setCreateOpen(false)}>
                  <X className="h-4 w-4" />
                </Button>
              </div>

              {(presets ?? []).length > 0 && (
                <div className="space-y-1.5">
                  <div className="text-xs text-[#6E6E6E]">{t("Quick Plan Presets")}</div>
                  <div className="flex flex-wrap gap-1.5">
                    {(presets ?? []).map((p) => (
                      <Button
                        key={p.id}
                        type="button"
                        size="sm"
                        variant="secondary"
                        onClick={() => {
                          setLimitGb(String(p.traffic_limit_gb));
                          setLifetime("");
                          setExpireDate(p.expire_days ? defaultDateInDays(p.expire_days) : "");
                          setIpLimit(String(p.ip_limit));
                          setResetStrategy(p.reset_strategy);
                          toast.info(t("Applied preset '{name}'", { name: p.name }));
                        }}
                      >
                        {p.name}
                      </Button>
                    ))}
                  </div>
                </div>
              )}

              <form onSubmit={handleCreate} className="space-y-4">
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#FDFDFD]/80">{t("Client ID / Name")}</label>
                    <Input
                      required
                      autoFocus
                      value={username}
                      onChange={(e) => setUsername(e.target.value)}
                      placeholder="alice-01"
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#FDFDFD]/80">{t("Email")}</label>
                    <Input
                      value={email}
                      onChange={(e) => setEmail(e.target.value)}
                      placeholder="alice@example.com"
                    />
                  </div>
                </div>
                <div className="space-y-1.5">
                  <label className="text-xs font-medium text-[#FDFDFD]/80">
                    {fleet.fa ? "یادداشت (اختیاری)" : "Note (Optional)"}
                  </label>
                  <textarea
                    rows={2}
                    maxLength={500}
                    value={note}
                    onChange={(e) => setNote(e.target.value)}
                    placeholder={fleet.fa ? "یادداشت داخلی درباره اشتراک..." : "Internal operator note..."}
                    className="w-full rounded-lg border border-[#6E6E6E]/40 bg-[#161616] px-3 py-2 text-xs text-[#FDFDFD] placeholder:text-[#6E6E6E] focus:border-[#007BB5] focus:outline-none focus:ring-2 focus:ring-[#007BB5]/30"
                  />
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#FDFDFD]/80">{fleet.fa?"حجم به GiB (صفر نامحدود)":"GiB limit (0 = ∞)"}</label>
                    <Input
                      type="number"
                      min={0}
                      step="any" required value={limitGb}
                      onChange={(e) => setLimitGb(e.target.value)}
                      className="font-mono"
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#FDFDFD]/80">{t("Expiry Date")}</label>
                    <Input
                      type="date" disabled={!onHold && !!lifetime}
                      value={expireDate}
                      onChange={(e) => setExpireDate(e.target.value)}
                      className="font-mono text-xs"
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-[#FDFDFD]/80">{t("IP Limit")}</label>
                    <Input
                      type="number"
                      min={0}
                      value={ipLimit}
                      onChange={(e) => setIpLimit(e.target.value)}
                      className="font-mono"
                    />
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 items-end">
                  <div className="space-y-1.5">
                    <label className="block text-xs font-medium text-[#FDFDFD]/80">Traffic Reset</label>
                    <AppSelect
                      value={resetStrategy}
                      onValueChange={setResetStrategy}
                      options={[
                        { value: "none", label: t("None") },
                        { value: "daily", label: t("Daily") },
                        { value: "weekly", label: t("Weekly") },
                        { value: "monthly", label: t("Monthly") },
                      ]}
                    />
                  </div>
                  <label className="flex items-center gap-2.5 text-xs text-[#FDFDFD]/90 cursor-pointer select-none h-10">
                    <Switch checked={onHold} onCheckedChange={setOnHold} />
                    <span>{t("users.onHoldLabel")}</span>
                  </label>
                </div>

                <div className="space-y-2 pt-1">
                  <div className="flex items-center justify-between">
                    <label className="text-xs font-medium text-[#FDFDFD]/80">
                      {t("users.chooseInbounds")} ({chosenInbounds.size})
                    </label>
                    {(inbounds ?? []).length > 0 && (
                      <button
                        type="button"
                        onClick={() => {directTouched.current=true;
                          setChosenInbounds(
                            chosenInbounds.size === (inbounds ?? []).length
                              ? new Set()
                              : new Set((inbounds ?? []).map((i) => i.id)),
                          )}
                        }
                        className="text-[11px] text-[#007BB5] hover:underline cursor-pointer border-0 bg-transparent"
                      >
                        {chosenInbounds.size === (inbounds ?? []).length ? "Clear all" : "Select all"}
                      </button>
                    )}
                  </div>
                  {(inbounds ?? []).length === 0 ? (
                    <div className="rounded-lg bg-[#161616] p-3 text-xs text-[#6E6E6E]">{t("No inbounds configured yet. You can create inbounds anytime and they will attach automatically.")}</div>
                  ) : (
                    <>
                      {(inboundGroups ?? []).length > 0 && (
                    <div className="flex flex-wrap items-center gap-1.5 pb-1">
                      <span className="text-[11px] text-[#6E6E6E]">{t("users.inboundGroups")}:</span>
                      {(inboundGroups ?? []).map((g) => {
                        const assigned = chosenGroupIds.has(g.id);
                        return (
                          <button
                            key={g.id}
                            type="button"
                            onClick={() => {
                              if(!directTouched.current) setChosenInbounds(new Set(assigned && chosenGroupIds.size===1 ? (inbounds??[]).filter(i=>i.is_enabled&&i.allow_all_users).map(i=>i.id):[]));
                              setChosenGroupIds((prev) => {
                                const next = new Set(prev);
                                if (next.has(g.id)) next.delete(g.id);
                                else next.add(g.id);
                                return next;
                              });

                            }}
                            className={`rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors cursor-pointer ${
                              assigned
                                ? "bg-[#007BB5] text-[#FDFDFD] border border-[#007BB5]"
                                : "border border-[#007BB5]/50 bg-[#161616] text-[#FDFDFD] hover:bg-[#007BB5]/30"
                            }`}
                          >
                            {g.name} ({g.inbound_ids.length}) {g.is_disabled && (fleet.fa?"غیرفعال":"Disabled")}
                          </button>
                        );
                      })}
                    </div>
                  )}
                  <div className="text-xs">{fleet.fa?"دسترسی مستقیم، مستقل از عضویت گروه":"Direct access, independent of groups"}</div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 max-h-36 overflow-y-auto rounded-lg bg-[#161616] p-2.5">
                      {(inbounds ?? []).map((ib) => {
                        const checked = chosenInbounds.has(ib.id);
                        return (
                          <div
                            key={ib.id}
                            onClick={() => toggleInboundChoice(ib.id)}
                            className={`flex items-center gap-2.5 rounded-md px-2.5 py-2 text-xs cursor-pointer select-none transition-[background-color] duration-150 ${
                              checked ? "bg-[#007BB5] text-[#FDFDFD]" : "bg-[#242424] text-[#FDFDFD]/80 hover:bg-[#2C2C2C]"
                            }`}
                          >
                            <Switch
                              size="sm"
                              checked={checked}
                              onCheckedChange={() => toggleInboundChoice(ib.id)}
                              onClick={(e) => e.stopPropagation()}
                            />
                            <span className="truncate font-medium">{ib.tag}</span>
                            <span className="ms-auto font-mono text-[10px] opacity-80">
                              {ib.protocol}:{ib.port}
                            </span>
                          </div>
                        );
                      })}
                    </div>
                    </>
                  )}
                </div>

                {!onHold && <label className="block text-xs">{fleet.fa?"مدت به ساعت (اختیاری، جایگزین تاریخ پایان)":"Lifetime hours (optional, overrides date)"}
                  <Input type="number" min={1} value={lifetime} onChange={e=>setLifetime(e.target.value)}/></label>}
                {fleet.writable && (
                  <div className="grid gap-3 sm:grid-cols-2 text-xs">
                    <label className="space-y-1">
                      {fleet.fa ? "ضریب اشتراک (۰ تا ۱۰)" : "Subscription multiplier (0–10)"}
                      <Input type="number" dir="ltr" step=".01" min="0" max="10" value={factor}
                        onChange={e => setFactor(e.target.value)} placeholder={fleet.fa ? "از اینباند یا نود" : "Inherit"}/>
                    </label>
                    <label className="space-y-1">
                      {fleet.fa ? "سقف مصرف واقعی (GiB)" : "Raw cap (GiB)"}
                      <Input type="number" dir="ltr" step="any" min="0.000000001" value={rawCap}
                        onChange={e => setRawCap(e.target.value)} placeholder={fleet.fa ? "نامحدود" : "Unlimited"}/>
                    </label>
                    {factor !== "" && Number(factor) === 0 && !rawCap && <p className="text-[#F08700] sm:col-span-2">
                      {fleet.fa ? "مصرف بدون کسر از سهمیه و بدون سقف واقعی خواهد بود." : "Traffic is free with no raw cap."}
                    </p>}
                  </div>
                )}
                <ClientTargets fleet={fleet} selected={chosenNodes} onChange={setChosenNodes}/>
                <InlineAlert message={errorMsg}/>
                <div className="flex justify-end gap-2 pt-2">
                  <Button type="button" variant="secondary" onClick={() => setCreateOpen(false)}>{t("Cancel")}</Button>
                  <Button type="submit" disabled={creating}>{t("Create Client")}</Button>
                </div>
              </form>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>,
        document.body,
      )}

      {createPortal(
        <AnimatePresence>
          {infoClient && (
            <motion.div
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.16, ease: EASE_OUT }}
              className="fixed inset-0 z-[100] flex items-center justify-center bg-black/75 p-4"
              onClick={() => setInfoClient(null)}
            >
              <motion.div
                initial={{ opacity: 0, scale: 0.96, y: 8 }}
                animate={{ opacity: 1, scale: 1, y: 0 }}
                exit={{ opacity: 0, scale: 0.96, y: 6 }}
                transition={{ duration: 0.18, ease: EASE_OUT }}
                onClick={(e) => e.stopPropagation()}
                className="w-full max-w-2xl max-h-[88dvh] overflow-y-auto rounded-xl border border-[#6E6E6E]/35 bg-[#242424] p-6 shadow-2xl text-[#FDFDFD] space-y-4"
              >
              <div className="flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2.5">
                    <h2 className="text-base font-semibold truncate">{infoClient.username}</h2>
                    <Badge tone={infoClient.status === "active" ? "blue" : "orange"}>
                      {formatLabel(infoClient.status)}
                    </Badge>
                  </div>
                  {infoClient.note && (
                    <p className="mt-1 text-xs text-[#FDFDFD]/70 break-words">{infoClient.note}</p>
                  )}
                </div>
                <Button size="icon" variant="ghost" onClick={() => setInfoClient(null)}>
                  <X className="h-4 w-4" />
                </Button>
              </div>

              <div className="flex flex-wrap gap-1 rounded-lg bg-[#161616] p-1 border border-[#6E6E6E]/25">
                {(
                  [
                    { key: "subscription", label: fleet.fa ? "اشتراک و QR" : "Subscription & QR", icon: QrCode },
                    { key: "devices", label: fleet.fa ? "دستگاه‌ها (HWID)" : "Devices (HWID)", icon: Smartphone },
                    { key: "history", label: fleet.fa ? "تاریخچه دریافت" : "Fetch History", icon: History },
                    { key: "traffic", label: fleet.fa ? "نمودار مصرف" : "Traffic Chart", icon: Activity },
                  ] as const
                ).map((item) => {
                  const active = infoTab === item.key;
                  const Icon = item.icon;
                  return (
                    <button
                      key={item.key}
                      type="button"
                      onClick={() => setInfoTab(item.key)}
                      className="relative flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium cursor-pointer border-0 bg-transparent"
                    >
                      {active && (
                        <motion.div
                          layoutId="user-info-tab"
                          transition={SPRING_RAIL}
                          className="absolute inset-0 rounded-md bg-[#007BB5]"
                        />
                      )}
                      <Icon className="relative z-10 h-3.5 w-3.5" strokeWidth={1.75} />
                      <span className={`relative z-10 ${active ? "text-[#FDFDFD]" : "text-[#FDFDFD]/70"}`}>
                        {item.label}
                      </span>
                    </button>
                  );
                })}
              </div>

              {infoTab === "subscription" && (
                <div className="space-y-4">
                  <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5 rounded-lg bg-[#161616] p-3 text-xs font-mono">
                    <div>
                      <div className="text-[#6E6E6E] text-[11px]">{t("Quota")}</div>
                      <div className="text-[#FDFDFD] mt-0.5">
                        {infoClient.traffic_limit_bytes > 0
                          ? formatBytes(infoClient.traffic_limit_bytes)
                          : t("users.unlimited")}
                      </div>
                    </div>
                    <div>
                      <div className="text-[#6E6E6E] text-[11px]">{t("Expires")}</div>
                      <div className="text-[#FDFDFD] mt-0.5">
                        {infoClient.expire_at
                          ? new Date(infoClient.expire_at).toLocaleDateString()
                          : t("users.never")}
                      </div>
                    </div>
                    <div>
                      <div className="text-[#6E6E6E] text-[11px]">{t("IP Limit")}</div>
                      <div className="text-[#FDFDFD] mt-0.5">
                        {infoClient.ip_limit > 0 ? `${infoClient.ip_limit} IPs` : t("users.unlimited")}
                      </div>
                    </div>
                  </div>

                  <div className="flex justify-center rounded-xl bg-[#FDFDFD] p-4">
                    <QRCodeSVG
                      value={`${baseOrigin}/sub/${infoClient.sub_token}`}
                      size={172}
                      bgColor="#FDFDFD"
                      fgColor="#1D1D1D"
                    />
                  </div>

                  <div className="flex flex-wrap gap-2">
                    <Button className="flex-1" onClick={() => void copySubUrl(infoClient.sub_token)}>
                      {copiedSub ? <Check className="h-4 w-4" /> : <Copy className="h-4 w-4" />}
                      {copiedSub ? "Copied Sub Link" : "Copy Subscription Link"}
                    </Button>
                    <a
                      href={publicPortalUrl(infoClient.sub_token)}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex h-9 items-center justify-center gap-1.5 rounded-lg bg-[#6E6E6E] px-3.5 text-xs font-medium text-[#FDFDFD] hover:bg-[#7D7D7D]"
                    >{t("Portal")}<ExternalLink className="h-3.5 w-3.5" />
                    </a>
                  </div>

                  <div className="flex flex-wrap items-center gap-2">
                    <ConfirmAction
                      label={fleet.fa ? "ابطال لینک اشتراک" : "Revoke Sub Link"}
                      description={
                        fleet.fa
                          ? `توکن اشتراک «${infoClient.username}» تغییر می‌کند و لینک قبلی دیگر کار نمی‌کند.`
                          : `Rotate '${infoClient.username}' subscription token? The previous URL will stop working.`
                      }
                      run={async () => {
                        await opsApi.bulkUserAction([infoClient.id], "revoke_sub");
                        const refreshed = await refetch();
                        const updated = refreshed.data?.find((item) => item.id === infoClient.id);
                        if (updated) {
                          void openInfoModal(updated);
                        }
                        toast.success(
                          fleet.fa ? "لینک اشتراک جدید صادر شد" : "Subscription link rotated",
                        );
                      }}
                    />
                    <ConfirmAction
                      label={fleet.fa ? "ریست حجم مصرفی" : "Reset Traffic"}
                      description={
                        fleet.fa
                          ? `مصرف ثبت‌شدهٔ «${infoClient.username}» صفر می‌شود.`
                          : `Reset recorded traffic usage for '${infoClient.username}' to zero?`
                      }
                      run={async () => {
                        await opsApi.bulkUserAction([infoClient.id], "reset_traffic");
                        const refreshed = await refetch();
                        const updated = refreshed.data?.find((item) => item.id === infoClient.id);
                        if (updated) {
                          setInfoClient(updated);
                        }
                        toast.success(fleet.fa ? "حجم مصرفی ریست شد" : "Traffic usage reset");
                      }}
                    />
                  </div>

                  <CopyableField
                    label="Subscription URL"
                    value={`${baseOrigin}/sub/${infoClient.sub_token}`}
                  />

                  {infoUris.length > 0 && (
                    <div className="space-y-2 pt-2 border-t border-[#6E6E6E]/25">
                      <div className="text-xs font-medium text-[#6E6E6E]">{t("Inbound Share Links")}</div>
                      {infoUris.some((u) => u.uri.startsWith("dnst://")) && (
                        <div className="space-y-1">
                          <label className="text-[11px] text-[#FDFDFD]/75">{t("Custom DNS Resolver Override (Optional)")}</label>
                          <Input
                            value={customDnsResolver}
                            onChange={(e) => setCustomDnsResolver(e.target.value)}
                            placeholder="e.g. 8.8.8.8:53 or local ISP DNS IP:53"
                            className="h-8 font-mono text-xs"
                          />
                        </div>
                      )}
                      {infoUris.map((item) => {
                        let finalUri = item.uri;
                        const cleanRes = customDnsResolver.trim();
                        if (cleanRes && finalUri.startsWith("dnst://")) {
                          const [withoutHash, hash] = finalUri.split("#");
                          const [base, query] = withoutHash.split("?");
                          const params = new URLSearchParams(query ?? "");
                          params.set("resolvers", cleanRes);
                          finalUri = `${base}?${params.toString()}${hash ? `#${hash}` : ""}`;
                        }
                        return (
                          <CopyableField
                            key={item.tag}
                            label={`${item.tag} (${formatLabel(item.protocol)})`}
                            value={finalUri}
                          />
                        );
                      })}
                    </div>
                  )}
                </div>
              )}

              {infoTab === "devices" && (
                <SubscriptionActivity id={infoClient.id} fa={fleet.fa} view="devices" />
              )}

              {infoTab === "history" && (
                <SubscriptionActivity id={infoClient.id} fa={fleet.fa} view="history" />
              )}

              {infoTab === "traffic" && (
                <div className="space-y-3 rounded-xl bg-[#161616] border border-[#6E6E6E]/25 p-4">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="inline-flex rounded-lg bg-[#242424] p-1 border border-[#6E6E6E]/25">
                      {(
                        [
                          { key: "24h", label: fleet.fa ? "۲۴ ساعت" : "24h" },
                          { key: "7d", label: fleet.fa ? "۷ روز" : "7d" },
                          { key: "30d", label: fleet.fa ? "۳۰ روز" : "30d" },
                        ] as const
                      ).map((opt) => {
                        const active = trafficRange === opt.key;
                        return (
                          <button
                            key={opt.key}
                            type="button"
                            onClick={() => setTrafficRange(opt.key)}
                            className="relative rounded-md px-3 py-1 text-xs font-medium cursor-pointer border-0 bg-transparent"
                          >
                            {active && (
                              <motion.div
                                layoutId="user-traffic-range"
                                transition={SPRING_RAIL}
                                className="absolute inset-0 rounded-md bg-[#007BB5]"
                              />
                            )}
                            <span className={`relative z-10 font-mono ${active ? "text-[#FDFDFD]" : "text-[#FDFDFD]/70"}`}>
                              {opt.label}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                    <div className="flex flex-wrap items-center gap-3 text-xs font-mono tabular-nums">
                      <span className="text-[#007BB5]">↓ {formatBytes(trafficTotals.down)}</span>
                      <span className="text-[#6E6E6E]">↑ {formatBytes(trafficTotals.up)}</span>
                      <span className="text-[#FDFDFD]">{formatBytes(trafficTotals.total)}</span>
                    </div>
                  </div>
                  <InlineAlert message={userTrafficQuery.error?.message ?? null} />
                  {userTrafficQuery.isPending ? (
                    <div className="h-[210px] rounded-lg bg-[#242424] animate-pulse" />
                  ) : trafficTotals.total === 0 ? (
                    <div className="h-[210px] flex flex-col items-center justify-center rounded-lg bg-[#242424] text-xs text-[#6E6E6E] gap-1.5">
                      <Activity className="h-5 w-5" strokeWidth={1.75} />
                      <span>{fleet.fa ? "در این بازه مصرفی ثبت نشده است." : "No traffic recorded in this window."}</span>
                    </div>
                  ) : (
                    <TrafficRollupChart
                      points={userTrafficQuery.data ?? []}
                      height={210}
                      granularity={trafficRange === "24h" ? "hour" : "day"}
                    />
                  )}
                </div>
              )}
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>,
        document.body,
      )}
    </motion.div>
  );
}
