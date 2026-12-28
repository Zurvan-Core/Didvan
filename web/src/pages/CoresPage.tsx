import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { Copy, Cpu, Network, Pencil, Plus, Server } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { toast } from "sonner";
import { ConfirmAction } from "@/components/confirm-action";
import { useFleet } from "@/components/fleet";
import {
  Badge,
  Button,
  Card,
  InlineAlert,
  Input,
} from "@/components/ui/primitives";
import { Switch } from "@/components/ui/switch";
import { apiFetch, proxyApi } from "@/lib/api";
import { coresQuery, type Profile } from "@/lib/cores";
import { hostId } from "@/lib/hosts";
import { EASE_OUT } from "@/lib/motion";

export function CoresPage() {
  const fleet = useFleet();
  const { fa } = fleet;
  const navigate = useNavigate();
  const cache = useQueryClient();
  const q = useQuery(coresQuery);
  const inputs = useQuery({
    queryKey: ["inbounds"],
    queryFn: proxyApi.listInbounds,
  });
  const [draft, setDraft] = useState<Profile | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const edit = (profile: Profile) => {
    setDraft(profile);
    setError(null);
    requestAnimationFrame(() => document.getElementById("core-name")?.focus());
  };

  const save = async () => {
    if (!draft || busy) return;
    setBusy(true);
    try {
      await apiFetch("/cores", { method: "PUT", body: JSON.stringify(draft) });
      setDraft(null);
      await Promise.all([
        q.refetch(),
        cache.invalidateQueries({ queryKey: ["node-assignments"] }),
      ]);
      toast.success(
        fa
          ? "پروفایل هسته ذخیره شد و نودها در صف همگام‌سازی قرار گرفتند"
          : "Core profile saved and attached nodes queued for sync",
      );
    } catch (e) {
      setError(String(e));
      await q.refetch();
    } finally {
      setBusy(false);
    }
  };

  const changed =
    draft?.node_ids.filter((id) => {
      const ids = fleet.row(id)?.inbound_ids ?? [];
      return (
        ids.some((i) => !draft.inbound_ids.includes(i)) ||
        draft.inbound_ids.some((i) => !ids.includes(i))
      );
    }) ?? [];

  const available = (inputs.data ?? []).filter((i) => {
    try {
      return (
        i.protocol === "vless" &&
        !JSON.parse(i.transport_json || "{}")?.node_pair
      );
    } catch {
      return false;
    }
  });

  const toggle = (key: "node_ids" | "inbound_ids", id: string, v: boolean) => {
    if (draft) {
      setDraft({
        ...draft,
        [key]: v ? [...draft[key], id] : draft[key].filter((x) => x !== id),
      });
    }
  };

  const profiles = q.data ?? [];
  const attachedNodesCount = profiles.reduce((acc, c) => acc + c.node_ids.length, 0);

  return (
    <motion.div
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.2, ease: EASE_OUT }}
      className="space-y-5"
    >
      <header className="flex items-center justify-between flex-wrap gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
            {fa ? "پروفایل‌های هسته" : "Core Profiles"}
          </h1>
          <p className="text-xs text-[#FDFDFD]/65 mt-0.5">
            {fa
              ? "مجموعه‌ای از اینباندهای VLESS را یک‌جا روی چند نود لبه اعمال و همگام‌سازی کنید."
              : "Assign a shared VLESS listener template across multiple remote edge nodes."}
          </p>
        </div>
        <Button
          size="sm"
          disabled={Boolean(draft)}
          onClick={() =>
            edit({
              id: hostId(),
              revision: 0,
              name: "",
              node_ids: [],
              inbound_ids: [],
            })
          }
        >
          <Plus size={15} />
          {fa ? "پروفایل جدید" : "New Core Profile"}
        </Button>
      </header>

      <div className="grid grid-cols-3 gap-3">
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "پروفایل‌ها" : "Profiles"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums mt-1">{profiles.length}</div>
        </Card>
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "نودهای متصل" : "Attached Nodes"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums text-[#007BB5] mt-1">
            {attachedNodesCount}
          </div>
        </Card>
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "اینباندهای مجاز VLESS" : "Eligible VLESS"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums mt-1">{available.length}</div>
        </Card>
      </div>

      <InlineAlert
        message={
          error ??
          q.error?.message ??
          inputs.error?.message ??
          fleet.error?.message ??
          null
        }
        onDismiss={() => setError(null)}
      />

      <AnimatePresence>
        {draft && (
          <motion.div
            initial={{ opacity: 0, y: -6, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -4, scale: 0.98 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
          >
            <Card className="p-5 space-y-4 border-[#007BB5]">
              <div className="flex items-center justify-between gap-2">
                <h2 className="text-sm font-semibold flex items-center gap-2">
                  <Cpu size={16} className="text-[#007BB5]" />
                  {draft.revision === 0
                    ? fa
                      ? "پروفایل هسته جدید"
                      : "New Core Profile"
                    : fa
                      ? "ویرایش پروفایل هسته"
                      : "Edit Core Profile"}
                </h2>
                <Badge tone="grey">Rev #{draft.revision}</Badge>
              </div>

              <label className="block space-y-1.5">
                <span className="text-xs font-medium text-[#FDFDFD]/80">
                  {fa ? "نام پروفایل" : "Profile Name"}
                </span>
                <Input
                  id="core-name"
                  value={draft.name}
                  onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                  placeholder={fa ? "مثلاً: EU Standard VLESS" : "e.g. EU Standard VLESS"}
                />
              </label>

              <div className="grid gap-4 md:grid-cols-2 text-xs">
                <div className="rounded-xl bg-[#161616] p-4 border border-[#6E6E6E]/25 space-y-3">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold flex items-center gap-1.5">
                      <Network size={14} className="text-[#007BB5]" />
                      {fa ? "اینباندهای پروفایل" : "Profile Inbounds"}
                    </span>
                    <Badge tone="blue">{draft.inbound_ids.length}</Badge>
                  </div>
                  {available.length === 0 ? (
                    <div className="space-y-2 py-2 text-[#FDFDFD]/65">
                      <p>
                        {fa
                          ? "اینباند VLESS استانداردی یافت نشد (جفت‌های Split-IP مستقل مدیریت می‌شوند)."
                          : "No standard VLESS inbounds found (Split-IP pairs are managed separately)."}
                      </p>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => void navigate({ to: "/inbounds" })}
                      >
                        {fa ? "ساخت اینباند" : "Create Inbound"}
                      </Button>
                    </div>
                  ) : (
                    <div className="space-y-2 max-h-56 overflow-y-auto pe-1">
                      {available.map((i) => (
                        <label
                          key={i.id}
                          className="flex items-center justify-between gap-2 rounded-lg bg-[#242424] px-3 py-2 cursor-pointer"
                        >
                          <div className="flex items-center gap-2 min-w-0">
                            <span className="font-mono truncate">{i.tag}</span>
                            <Badge tone="grey">:{i.port}</Badge>
                            {!i.is_enabled && (
                              <Badge tone="orange">{fa ? "غیرفعال" : "Disabled"}</Badge>
                            )}
                          </div>
                          <Switch
                            size="sm"
                            checked={draft.inbound_ids.includes(i.id)}
                            onCheckedChange={(v) => toggle("inbound_ids", i.id, v)}
                          />
                        </label>
                      ))}
                    </div>
                  )}
                </div>

                <div className="rounded-xl bg-[#161616] p-4 border border-[#6E6E6E]/25 space-y-3">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold flex items-center gap-1.5">
                      <Server size={14} className="text-[#007BB5]" />
                      {fa ? "نودهای لبه هدف" : "Target Edge Nodes"}
                    </span>
                    <Badge tone="blue">{draft.node_ids.length}</Badge>
                  </div>
                  {!fleet.writable && (
                    <p className="text-[11px] text-[#F08700]">
                      {fa
                        ? "اتصال نودها نیازمند فعال بودن حالت مدیریت‌شده (Managed Mode) است."
                        : "Attaching edge nodes requires Managed Mode."}
                    </p>
                  )}
                  {fleet.remote.length === 0 ? (
                    <div className="space-y-2 py-2 text-[#FDFDFD]/65">
                      <p>{fa ? "هنوز نود راه دوری ثبت نشده است." : "No remote edge nodes registered yet."}</p>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => void navigate({ to: "/nodes" })}
                      >
                        {fa ? "رفتن به نودها" : "Go To Nodes"}
                      </Button>
                    </div>
                  ) : (
                    <div className="space-y-2 max-h-56 overflow-y-auto pe-1">
                      {fleet.remote.map((n) => {
                        const owner = profiles.find(
                          (c) => c.id !== draft.id && c.node_ids.includes(n.id),
                        );
                        return (
                          <label
                            key={n.id}
                            className="flex items-center justify-between gap-2 rounded-lg bg-[#242424] px-3 py-2 cursor-pointer"
                          >
                            <div className="flex items-center gap-2 min-w-0">
                              <span className="font-medium truncate">{n.name}</span>
                              <Badge tone={n.status === "online" ? "blue" : "grey"}>
                                {n.status}
                              </Badge>
                              {owner && <Badge tone="orange">{owner.name}</Badge>}
                            </div>
                            <Switch
                              size="sm"
                              disabled={Boolean(owner) || !fleet.writable}
                              checked={draft.node_ids.includes(n.id)}
                              onCheckedChange={(v) => toggle("node_ids", n.id, v)}
                            />
                          </label>
                        );
                      })}
                    </div>
                  )}
                </div>
              </div>

              <div className="flex items-center justify-between gap-2 pt-2 border-t border-[#6E6E6E]/20">
                <span className="text-[11px] text-[#FDFDFD]/60">
                  {fa
                    ? "با ذخیره، lease نودهای تغییریافته بازنشانی می‌شود تا Agent پیکربندی جدید را تأیید کند."
                    : "Saving invalidates affected node leases so Edge Agents confirm the updated policy."}
                </span>
                <div className="flex items-center gap-2 shrink-0">
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy}
                    onClick={() => {
                      setDraft(null);
                      setError(null);
                    }}
                  >
                    {fa ? "انصراف" : "Cancel"}
                  </Button>
                  {changed.length > 0 ? (
                    <ConfirmAction
                      disabled={busy || !draft.name.trim() || !draft.inbound_ids.length}
                      label={fa ? "اعمال روی نودها" : "Apply To Nodes"}
                      description={
                        (fa
                          ? "تخصیص‌های فعلی این نودها جایگزین می‌شوند و ممکن است اتصال‌های فعال ریست شوند: "
                          : "Replaces current listeners on these nodes and triggers re-sync: ") +
                        fleet.remote
                          .filter((n) => changed.includes(n.id))
                          .map((n) => n.name)
                          .join(", ")
                      }
                      run={save}
                    />
                  ) : (
                    <Button
                      size="sm"
                      disabled={busy || !draft.name.trim() || !draft.inbound_ids.length}
                      onClick={() => void save()}
                    >
                      {fa ? "ذخیره پروفایل" : "Save Profile"}
                    </Button>
                  )}
                </div>
              </div>
            </Card>
          </motion.div>
        )}
      </AnimatePresence>

      {profiles.length === 0 && !draft ? (
        <Card className="p-10 flex flex-col items-center text-center gap-3">
          <div className="flex h-12 w-12 items-center justify-center rounded-xl bg-[#161616] text-[#007BB5]">
            <Cpu size={24} />
          </div>
          <strong className="text-sm">
            {fa ? "هنوز پروفایل هسته‌ای نساخته‌اید" : "No Core Profiles Yet"}
          </strong>
          <p className="text-xs text-[#FDFDFD]/65 max-w-md leading-6">
            {fa
              ? "پروفایل‌های هسته به شما اجازه می‌دهند یک مجموعه اینباند VLESS مشترک را بدون ویرایش تک‌تک روی چندین نود لبه همگام کنید."
              : "Core profiles let you manage and sync one VLESS inbound set across multiple edge nodes at once."}
          </p>
        </Card>
      ) : (
        <div className="grid gap-3 md:grid-cols-2">
          {profiles.map((c) => (
            <Card key={c.id} className="p-5 flex flex-col justify-between gap-4 hover-lift">
              <div className="space-y-3">
                <div className="flex items-center justify-between gap-2">
                  <h2 className="flex items-center gap-2 font-semibold text-sm">
                    <Cpu size={16} className="text-[#007BB5]" />
                    {c.name}
                  </h2>
                  <Badge tone="grey" className="font-mono">
                    Rev #{c.revision}
                  </Badge>
                </div>

                <div className="space-y-1.5">
                  <div className="text-[11px] text-[#FDFDFD]/60">
                    {fa ? "اینباندها" : "Inbounds"} ({c.inbound_ids.length})
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {c.inbound_ids.map((id) => {
                      const found = inputs.data?.find((i) => i.id === id);
                      return (
                        <Badge key={id} tone="grey" className="font-mono">
                          {found ? `${found.tag}:${found.port}` : "—"}
                        </Badge>
                      );
                    })}
                  </div>
                </div>

                <div className="space-y-1.5">
                  <div className="text-[11px] text-[#FDFDFD]/60">
                    {fa ? "نودهای متصل" : "Attached Nodes"} ({c.node_ids.length})
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {c.node_ids.length === 0 ? (
                      <span className="text-xs text-[#FDFDFD]/50">
                        {fa ? "بدون نود متصل" : "No nodes attached"}
                      </span>
                    ) : (
                      c.node_ids.map((id) => (
                        <Badge key={id} tone="blue">
                          {fleet.items.find((n) => n.id === id)?.name ?? "—"}
                        </Badge>
                      ))
                    )}
                  </div>
                </div>
              </div>

              <div className="flex flex-wrap items-center justify-end gap-2 pt-3 border-t border-[#6E6E6E]/20">
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={Boolean(draft)}
                  onClick={() => edit(c)}
                >
                  <Pencil size={13} />
                  {fa ? "ویرایش" : "Edit"}
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={Boolean(draft)}
                  onClick={() =>
                    edit({
                      ...c,
                      id: hostId(),
                      revision: 0,
                      node_ids: [],
                      name: `${c.name} · Copy`,
                    })
                  }
                >
                  <Copy size={13} />
                  {fa ? "تکثیر" : "Duplicate"}
                </Button>
                <ConfirmAction
                  disabled={Boolean(draft) || c.node_ids.length > 0}
                  label={fa ? "حذف" : "Delete"}
                  description={c.name}
                  run={async () => {
                    await apiFetch(`/cores/${c.id}`, { method: "DELETE" });
                    await q.refetch();
                    toast.success(fa ? "پروفایل حذف شد" : "Profile deleted");
                  }}
                />
              </div>
            </Card>
          ))}
        </div>
      )}
    </motion.div>
  );
}
