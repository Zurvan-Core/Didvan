import { useQuery, useQueryClient } from "@tanstack/react-query";
import { CalendarPlus, Database, Layers, Pencil, Plus, RefreshCw, Shield, UserCheck } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { toast } from "sonner";
import { api, apiFetch, opsApi, proxyApi, type AdminView } from "@/lib/api";
import { hostId } from "@/lib/hosts";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT } from "@/lib/motion";
import { ConfirmAction } from "./confirm-action";
import { Badge, Button, Card, InlineAlert, Input } from "./ui/primitives";
import { AppSelect } from "./ui/select";
import { Switch } from "./ui/switch";

type Profile = {
  id: string;
  name: string;
  permissions: Record<string, string>;
  admins: string[];
};

const PERMISSION_SECTIONS: Array<[string, string, string]> = [
  ["users", "کاربران", "Clients"],
  ["subscriptions", "اشتراک‌ها و دستگاه‌ها", "Subscriptions & Devices"],
  ["hosts", "هاست‌های اشتراک", "Subscription Hosts"],
  ["inbounds", "اینباندها", "Inbounds"],
  ["groups", "گروه‌ها", "Groups"],
  ["nodes", "نودها و کنترل‌ها", "Nodes & Controls"],
  ["cores", "پروفایل‌های هسته", "Core Profiles"],
  ["templates", "قالب‌های کلاینت", "Client Templates"],
  ["core", "هسته، مسیریابی و DNS", "Core & Routing"],
  ["monitoring", "آمار و لاگ‌ها", "Monitoring & Logs"],
  ["system", "سایر مسیرهای مدیریت", "System Admin APIs"],
];

export function OperatorAccess({ admins }: { admins: AdminView[] }) {
  const fa = useI18n().locale === "fa";
  const q = useQuery({
    queryKey: ["access-profiles"],
    queryFn: () => apiFetch<Profile[]>("/access-profiles"),
  });
  const [draft, setDraft] = useState<Profile | null>(null);
  const [busy, setBusy] = useState(false);

  const save = async () => {
    if (!draft || busy) return;
    setBusy(true);
    try {
      await apiFetch("/access-profiles", {
        method: "PUT",
        body: JSON.stringify(draft),
      });
      setDraft(null);
      await q.refetch();
      toast.success(fa ? "پروفایل دسترسی ذخیره شد" : "Access profile saved");
    } catch (e) {
      toast.error(String(e));
    } finally {
      setBusy(false);
    }
  };

  const levelBadge = (lvl: string) => {
    if (lvl === "write") return <Badge tone="blue">{fa ? "ویرایش" : "Write"}</Badge>;
    if (lvl === "read") return <Badge tone="grey">{fa ? "مشاهده" : "Read"}</Badge>;
    return null;
  };

  return (
    <Card className="space-y-4 p-5 text-sm">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Shield size={16} className="text-[#007BB5]" />
          <div>
            <h2 className="font-semibold text-sm text-[#FDFDFD]">
              {fa ? "پروفایل‌های سطح دسترسی مدیران (RBAC)" : "Operator Permission Profiles (RBAC)"}
            </h2>
            <p className="text-xs text-[#FDFDFD]/60 mt-0.5">
              {fa
                ? "تفکیک دقیق مجوز مشاهده و ویرایش برای هاست‌ها، نودها، هسته، قالب‌ها، کاربران و گزارش‌ها"
                : "Granular read/write access per section for hosts, nodes, cores, templates, clients, and monitoring."}
            </p>
          </div>
        </div>
        <Button
          size="sm"
          disabled={Boolean(draft)}
          onClick={() =>
            setDraft({
              id: hostId(),
              name: "",
              permissions: {
                users: "read",
                subscriptions: "read",
                hosts: "none",
                inbounds: "read",
                groups: "read",
                nodes: "read",
                cores: "none",
                templates: "none",
                core: "none",
                monitoring: "read",
                system: "none",
              },
              admins: [],
            })
          }
        >
          <Plus size={14} />
          {fa ? "پروفایل جدید" : "New Profile"}
        </Button>
      </div>

      <InlineAlert message={q.error?.message ?? null} />

      {(q.data ?? []).length === 0 && !draft && (
        <div className="rounded-xl bg-[#161616] border border-[#6E6E6E]/25 p-4 text-xs text-[#FDFDFD]/60">
          {fa
            ? "هنوز پروفایل دسترسی سفارشی تعریف نشده است. مدیران از اختیارات نقش پایه خود استفاده می‌کنند."
            : "No custom access profiles yet. Operators use their base role permissions."}
        </div>
      )}

      <div className="space-y-2.5">
        {(q.data ?? []).map((p) => (
          <div
            key={p.id}
            className="rounded-xl bg-[#161616] border border-[#6E6E6E]/25 p-3.5 space-y-2.5"
          >
            <div className="flex items-center flex-wrap gap-2">
              <strong className="text-sm text-[#FDFDFD]">{p.name}</strong>
              <Badge tone="blue">
                {p.admins.length} {fa ? "مدیر" : "Operators"}
              </Badge>
              <div className="ms-auto flex items-center gap-1.5">
                <Button
                  size="sm"
                  disabled={Boolean(draft)}
                  variant="secondary"
                  onClick={() => setDraft(p)}
                >
                  <Pencil size={13} />
                  {fa ? "ویرایش" : "Edit"}
                </Button>
                <ConfirmAction
                  label={fa ? "حذف" : "Delete"}
                  description={p.name}
                  disabled={Boolean(draft) || p.admins.length > 0}
                  run={async () => {
                    await apiFetch(`/access-profiles/${p.id}`, { method: "DELETE" });
                    await q.refetch();
                    toast.success(fa ? "پروفایل حذف شد" : "Profile deleted");
                  }}
                />
              </div>
            </div>
            <div className="flex flex-wrap gap-1.5 text-[11px]">
              {PERMISSION_SECTIONS.filter(
                ([key]) => p.permissions[key] && p.permissions[key] !== "none",
              ).map(([key, faLabel, enLabel]) => (
                <span
                  key={key}
                  className="inline-flex items-center gap-1 rounded-md bg-[#242424] px-2 py-0.5 text-[#FDFDFD]/80"
                >
                  <span>{fa ? faLabel : enLabel}</span>
                  {levelBadge(p.permissions[key])}
                </span>
              ))}
            </div>
          </div>
        ))}
      </div>

      <AnimatePresence>
        {draft && (
          <motion.div
            initial={{ opacity: 0, y: -6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="space-y-4 rounded-xl bg-[#161616] border border-[#007BB5] p-4"
          >
            <label className="block space-y-1.5">
              <span className="text-xs font-medium text-[#FDFDFD]/80">
                {fa ? "نام پروفایل دسترسی" : "Profile Name"}
              </span>
              <Input
                placeholder={fa ? "مثلاً: مدیر هاست و پشتیبانی" : "e.g. Host & Support Manager"}
                value={draft.name}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              />
            </label>

            <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3 text-xs">
              {PERMISSION_SECTIONS.map(([key, faLabel, enLabel]) => (
                <div key={key} className="space-y-1">
                  <span className="block text-[#FDFDFD]/75">{fa ? faLabel : enLabel}</span>
                  <AppSelect
                    value={draft.permissions[key] ?? "none"}
                    onValueChange={(v) =>
                      setDraft({
                        ...draft,
                        permissions: { ...draft.permissions, [key]: v },
                      })
                    }
                    options={[
                      { value: "none", label: fa ? "بدون دسترسی" : "No Access" },
                      { value: "read", label: fa ? "فقط مشاهده" : "Read Only" },
                      { value: "write", label: fa ? "مشاهده و ویرایش" : "Read & Write" },
                    ]}
                  />
                </div>
              ))}
            </div>

            <div className="space-y-2 pt-2 border-t border-[#6E6E6E]/20">
              <div className="text-xs font-medium text-[#FDFDFD]/80">
                {fa ? "اپراتورهای متصل به این پروفایل" : "Assigned Operators"}
              </div>
              <div className="flex flex-wrap gap-2">
                {admins
                  .filter((a) => a.role !== "super_admin")
                  .map((a) => {
                    const takenByOther = q.data?.some(
                      (p) => p.id !== draft.id && p.admins.includes(a.id),
                    );
                    return (
                      <label
                        key={a.id}
                        className="flex items-center gap-2 rounded-lg bg-[#242424] px-3 py-1.5 text-xs cursor-pointer"
                      >
                        <Switch
                          size="sm"
                          checked={draft.admins.includes(a.id)}
                          disabled={Boolean(takenByOther)}
                          onCheckedChange={(v) =>
                            setDraft({
                              ...draft,
                              admins: v
                                ? [...draft.admins, a.id]
                                : draft.admins.filter((id) => id !== a.id),
                            })
                          }
                        />
                        <span>{a.username}</span>
                        <Badge tone="grey">{a.role}</Badge>
                      </label>
                    );
                  })}
              </div>
            </div>

            <div className="flex items-center justify-end gap-2 pt-2 border-t border-[#6E6E6E]/20">
              <Button size="sm" disabled={busy} variant="ghost" onClick={() => setDraft(null)}>
                {fa ? "انصراف" : "Cancel"}
              </Button>
              <Button size="sm" disabled={!draft.name.trim() || busy} onClick={() => void save()}>
                {fa ? "ذخیره پروفایل" : "Save Profile"}
              </Button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </Card>
  );
}

export function ManageClients({
  ids,
  fa,
  superAdmin,
  onDone,
}: {
  ids: string[];
  fa: boolean;
  superAdmin: boolean;
  onDone?: () => void;
}) {
  const cache = useQueryClient();
  const admins = useQuery({
    queryKey: ["admins"],
    queryFn: api.listAdmins,
    enabled: superAdmin,
  });
  const plans = useQuery({
    queryKey: ["presets"],
    queryFn: opsApi.listPresets,
    enabled: superAdmin,
  });
  const queued = useQuery({
    queryKey: ["next-plans"],
    queryFn: () => apiFetch<Record<string, string>>("/next-plans"),
    enabled: superAdmin,
  });
  const groups = useQuery({
    queryKey: ["inbound-groups"],
    queryFn: proxyApi.listInboundGroups,
  });

  const [owner, setOwner] = useState("");
  const [preset, setPreset] = useState("");
  const [deltaGb, setDeltaGb] = useState("10");
  const [deltaDays, setDeltaDays] = useState("30");
  const [groupId, setGroupId] = useState("");
  const [busy, setBusy] = useState(false);

  const refreshUsers = async () => {
    await Promise.all([
      cache.invalidateQueries({ queryKey: ["users"] }),
      superAdmin ? queued.refetch() : Promise.resolve(),
    ]);
    onDone?.();
  };

  const assignNextPlan = async (change: {
    owner?: string;
    preset?: string | null;
    now?: boolean;
  }) => {
    setBusy(true);
    try {
      await apiFetch("/next-plans", {
        method: "PUT",
        body: JSON.stringify({ ids, ...change }),
      });
      await refreshUsers();
      toast.success(fa ? "تغییرات گروهی اعمال شد" : "Bulk update applied");
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const runBulkExtra = async (
    action: "revoke_sub" | "add_data" | "extend_expire" | "assign_groups",
    extras?: { delta_gb?: number; delta_days?: number; group_ids?: string[] },
  ) => {
    setBusy(true);
    try {
      await opsApi.bulkUserAction(ids, action, extras);
      await refreshUsers();
      toast.success(fa ? "عملیات گروهی با موفقیت انجام شد" : "Bulk operation completed");
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="w-full space-y-3 pt-2 border-t border-[#6E6E6E]/25">
      <InlineAlert
        message={
          plans.error?.message ??
          queued.error?.message ??
          admins.error?.message ??
          null
        }
      />
      {superAdmin && ids.length === 1 && queued.data?.[ids[0]] && (
        <div className="flex items-center gap-2 text-xs">
          <Badge tone="blue">{fa ? "پلن بعدی در صف" : "Queued Next Plan"}</Badge>
          <span className="font-medium">
            {plans.data?.find((p) => p.id === queued.data?.[ids[0]])?.name}
          </span>
        </div>
      )}

      <div className="grid gap-2.5 md:grid-cols-2 xl:grid-cols-3 text-xs">
        <div className="flex items-center gap-1.5 rounded-lg bg-[#161616] p-2 border border-[#6E6E6E]/20">
          <Database size={14} className="text-[#007BB5] shrink-0" />
          <Input
            type="number"
            dir="ltr"
            value={deltaGb}
            onChange={(e) => setDeltaGb(e.target.value)}
            className="h-8 w-20 font-mono text-xs"
            placeholder="±GB"
          />
          <Button
            size="sm"
            variant="secondary"
            disabled={busy || !deltaGb || Number(deltaGb) === 0}
            onClick={() => void runBulkExtra("add_data", { delta_gb: Number(deltaGb) })}
          >
            {fa ? "تغییر حجم (GB)" : "Adjust GB"}
          </Button>
        </div>

        <div className="flex items-center gap-1.5 rounded-lg bg-[#161616] p-2 border border-[#6E6E6E]/20">
          <CalendarPlus size={14} className="text-[#007BB5] shrink-0" />
          <Input
            type="number"
            dir="ltr"
            value={deltaDays}
            onChange={(e) => setDeltaDays(e.target.value)}
            className="h-8 w-20 font-mono text-xs"
            placeholder="±Days"
          />
          <Button
            size="sm"
            variant="secondary"
            disabled={busy || !deltaDays || Number(deltaDays) === 0}
            onClick={() =>
              void runBulkExtra("extend_expire", { delta_days: Number(deltaDays) })
            }
          >
            {fa ? "تمدید (روز)" : "Adjust Days"}
          </Button>
        </div>

        <div className="flex items-center gap-1.5 rounded-lg bg-[#161616] p-2 border border-[#6E6E6E]/20">
          <Layers size={14} className="text-[#007BB5] shrink-0" />
          <div className="flex-1 min-w-0">
            <AppSelect
              value={groupId}
              onValueChange={setGroupId}
              placeholder={fa ? "انتخاب گروه" : "Select Group"}
              className="h-8 text-xs"
              options={(groups.data ?? []).map((g) => ({ value: g.id, label: g.name }))}
            />
          </div>
          <Button
            size="sm"
            variant="secondary"
            disabled={busy || !groupId}
            onClick={() => void runBulkExtra("assign_groups", { group_ids: [groupId] })}
          >
            {fa ? "اعمال گروه" : "Assign"}
          </Button>
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2.5 text-xs">
        <ConfirmAction
          disabled={busy}
          label={fa ? "ابطال و تعویض لینک اشتراک" : "Revoke Sub Links"}
          description={
            String(ids.length) +
            (fa
              ? " کاربر · لینک اشتراک قبلی از کار می‌افتد و توکن جدید صادر می‌شود."
              : " clients · Previous subscription URLs will stop working and new tokens will be issued.")
          }
          run={() => runBulkExtra("revoke_sub")}
        />

        {superAdmin && (
          <>
            <div className="flex flex-wrap items-center gap-1.5 rounded-lg bg-[#161616] px-2 py-1.5 border border-[#6E6E6E]/20">
              <RefreshCw size={13} className="text-[#007BB5]" />
              <AppSelect
                value={preset}
                onValueChange={setPreset}
                placeholder={fa ? "پلن / پلن بعدی" : "Plan / Next Plan"}
                className="h-8 w-40 text-xs"
                options={[
                  { value: "clear", label: fa ? "لغو پلن بعدی" : "Clear Next Plan" },
                  ...(plans.data ?? []).map((p) => ({ value: p.id, label: p.name })),
                ]}
              />
              <ConfirmAction
                disabled={!preset || busy}
                label={fa ? "ثبت پلن بعدی" : "Queue Next"}
                description={
                  String(ids.length) +
                  (fa
                    ? " کاربر · در پایان حجم یا انقضا به‌صورت خودکار فعال می‌شود."
                    : " clients · Activates automatically on expiry or quota exhaustion.")
                }
                run={() => assignNextPlan({ preset: preset === "clear" ? null : preset })}
              />
              {preset && preset !== "clear" && (
                <ConfirmAction
                  disabled={busy}
                  label={fa ? "اعمال فوری" : "Apply Now"}
                  description={
                    String(ids.length) +
                    (fa
                      ? " کاربر · حجم، انقضا و محدودیت IP جایگزین و مصرف صفر می‌شود."
                      : " clients · Replaces quota, expiry, IP limit, and resets usage immediately.")
                  }
                  run={() => assignNextPlan({ preset, now: true })}
                />
              )}
            </div>

            <div className="flex flex-wrap items-center gap-1.5 rounded-lg bg-[#161616] px-2 py-1.5 border border-[#6E6E6E]/20">
              <UserCheck size={13} className="text-[#007BB5]" />
              <AppSelect
                value={owner}
                onValueChange={setOwner}
                placeholder={fa ? "انتقال مالکیت به..." : "Transfer Owner To..."}
                className="h-8 w-40 text-xs"
                options={(admins.data ?? [])
                  .filter((a) => a.is_active && a.role !== "read_only")
                  .map((a) => ({ value: a.id, label: a.username }))}
              />
              <ConfirmAction
                disabled={!owner || busy}
                label={fa ? "انتقال" : "Transfer"}
                description={
                  (fa ? "انتقال مدیریت اشتراک‌های انتخابی به " : "Transfer ownership to ") +
                  (admins.data?.find((a) => a.id === owner)?.username ?? "") +
                  ` · ${ids.length}`
                }
                run={() => assignNextPlan({ owner })}
              />
            </div>
          </>
        )}
      </div>
    </div>
  );
}
