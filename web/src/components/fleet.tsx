import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { Button, InlineAlert } from "@/components/ui/primitives";
import { Switch } from "@/components/ui/switch";
import {coresQuery} from "@/lib/cores";
import { api, apiFetch, opsApi, proxyApi, type NodeRecord } from "@/lib/api";
import { useI18n } from "@/lib/i18n";

interface Placement {
  node_id: string;
  inbound_ids: string[];
  user_ids: string[];
  status: "applied" | "pending" | "unconfirmed";
}

type Change = { node_id: string; inbound_id: string; enabled: boolean };
type Overrides = Record<string, boolean>;

export function useFleet(active = true) {
  const { locale } = useI18n();
  const fa = locale === "fa";
  const client = useQueryClient();
  const { data: auth } = useQuery({
    queryKey: ["auth-status"],
    queryFn: api.authStatus,
  });
  const role = auth?.admin?.role;
  const admin = role === "super_admin" || role === "admin";
  const enabled = admin && active;
  const query = useQuery({
    queryKey: ["node-assignments"],
    queryFn: () =>
      apiFetch<{ managed: boolean; nodes: Placement[] }>("/nodes/assignments"),
    enabled,
    refetchInterval: enabled ? 10000 : false,
  });
  const nodes = useQuery({
    queryKey: ["nodes"],
    queryFn: opsApi.listNodes,
    enabled,
  });
  const row = (id: string) => query.data?.nodes.find((p) => p.node_id === id);
  const items = (nodes.data ?? []).filter((n) => row(n.id));
  const remote = items.filter((n) => !n.is_local);
  const writable =
    role === "super_admin" && query.data?.managed && !query.isError;
  const save = async (changes: Change[]) => {
    if (!changes.length) return;
    await apiFetch<void>("/nodes/assignments", {
      method: "PATCH",
      body: JSON.stringify(changes),
    });
    await client.invalidateQueries({ queryKey: ["node-assignments"] });
    toast.success(
      fa
        ? "تخصیص ذخیره شد. وضعیت اعمال را در نودها ببینید."
        : "Assignment saved. Check Nodes for confirmation.",
    );
  };
  return {
    fa,
    admin,
    superAdmin: role === "super_admin",
    items,
    remote,
    row,
    writable,
    save,
    managed: query.data?.managed,
    error: query.error || nodes.error,
    refresh: () => client.invalidateQueries({ queryKey: ["node-assignments"] }),
  };
}

function Choice({
  label,
  checked,
  disabled,
  change,
}: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  change: (value: boolean) => void;
}) {
  return (
    <label className="flex min-h-10 items-center justify-between gap-3 text-xs">
      <bdi className="break-all">{label}</bdi>
      <Switch
        aria-label={label}
        checked={checked}
        disabled={disabled}
        onCheckedChange={change}
      />
    </label>
  );
}

export function useInboundTargets(open: boolean, id?: string) {
  const fleet = useFleet(open);
  const { fa } = fleet;
  const [changes, set] = useState<Overrides>({});
  const reset = () => set({});
  const apply = (inbound_id: string) =>
    fleet.save(
      Object.entries(changes).map(([node_id, enabled]) => ({
        node_id,
        inbound_id,
        enabled,
      })),
    );
  const field = !fleet.admin ? null : (
    <section className="space-y-1.5 rounded-lg bg-[#161616] p-3 text-xs border border-[#6E6E6E]/25">
      <strong className="text-[#FDFDFD]">{fa ? "نودهای مقصد" : "Target Nodes"}</strong>
      <p className="text-[#FDFDFD]/65">
        {fa
          ? "انتخاب کنید این ورودی روی کدام نودها (از جمله نود محلی) اجرا شود. دسترسی کاربران جداگانه تعیین می‌شود."
          : "Select which nodes (including the local node) run this listener. User access is assigned separately."}
      </p>
      {fleet.error ? (
        <InlineAlert message={fleet.error.message} />
      ) : (
        fleet.items.map((n) => {
          const initialChecked = id
            ? Boolean(fleet.row(n.id)?.inbound_ids.includes(id))
            : n.is_local;
          const canEdit = n.is_local ? fleet.superAdmin : fleet.writable;
          return (
            <Choice
              key={n.id}
              label={n.name + (n.is_local ? (fa ? " · محلی" : " · Local") : "")}
              disabled={!canEdit}
              checked={changes[n.id] ?? initialChecked}
              change={(value) => set({ ...changes, [n.id]: value })}
            />
          );
        })
      )}
    </section>
  );
  return { field, reset, apply, fa, items: fleet.items, writable: fleet.writable, refresh: fleet.refresh };
}

function pairLabel(raw: string, node: string, fa: boolean) {
  try {
    const pair = JSON.parse(raw)?.node_pair;
    if (!pair) return "";
    if (node === pair.upload) return fa ? "آپلود و سهمیه" : "Upload & Quota";
    if (node === pair.download) return fa ? "دانلود" : "Download";
    return fa ? "جفت دیگر" : "Other Pair";
  } catch {
    return "";
  }
}

export function NodeAssignments({
  node,
  fleet,
}: {
  node: NodeRecord;
  fleet: ReturnType<typeof useFleet>;
}) {
  const { fa } = fleet;
  const [changes, set] = useState<Overrides>({});
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const inbound = useQuery({
    queryKey: ["inbounds"],
    queryFn: proxyApi.listInbounds,
    enabled: fleet.admin,
  });
  const cores=useQuery({...coresQuery,enabled:fleet.superAdmin});
  const owner=cores.data?.find(c=>c.node_ids.includes(node.id));
  const data = fleet.row(node.id);
  if (!fleet.admin) return null;
  if (fleet.error || inbound.error)
    return (
      <InlineAlert message={(fleet.error || inbound.error)?.message ?? null} />
    );
  if (!data) return null;
  const labels = fa
    ? {
        applied: "اعمال شد",
        pending: "در انتظار اعمال",
        unconfirmed: "تأیید نشده",
      }
    : { applied: "Applied", pending: "Pending", unconfirmed: "Unconfirmed" };
  const edits = Object.entries(changes).filter(
    ([id, val]) => data.inbound_ids.includes(id) !== val,
  );
  const removing = edits.some(([, val]) => !val);
  const save = async () => {
    if (busy) return;
    if (removing && !confirm) {
      setConfirm(true);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await fleet.save(
        edits.map(([inbound_id, enabled]) => ({
          node_id: node.id,
          inbound_id,
          enabled,
        })),
      );
      set({});
      setConfirm(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="w-full space-y-2 border-t border-[#6E6E6E]/40 pt-2 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Button
          type="button"
          size="sm"
          variant="ghost"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {fa ? "اینباندها" : "Inbounds"} ({data.inbound_ids.length}) ·{" "}
          {fa ? "کاربران" : "Users"} ({data.user_ids.length})
        </Button>
        <span
          className={
            data.status === "applied" ? "text-[#FDFDFD]" : "text-[#F08700]"
          }
        >
          {labels[data.status]}
        </span>
      </div>
      {open && (
        <>
          <p className="text-[#FDFDFD]/70">
            {node.is_local
              ? fa
                ? "تعیین کنید کدام اینباندها روی نود محلی اجرا شوند. با غیرفعال کردن یک اینباند، پورت آن روی سرور پنل بسته می‌شود."
                : "Choose which inbounds run on the local node. Turning an inbound off removes its listener from the panel server."
              : fa
                ? "نود راه دور فقط VLESS می‌پذیرد. تأیید پس از همگام‌سازی Agent نمایش داده می‌شود."
                : "Remote nodes support VLESS only. Confirmation follows agent sync."}
          </p>
          {owner && (
            <div className="text-[#6E6E6E]">
              {fa ? "پروفایل متصل" : "Attached Profile"} · {owner.name}
            </div>
          )}
          {!node.is_local && !fleet.writable && (
            <p className="text-[#FDFDFD]/60">
              {fa
                ? "ویرایش نود راه‌دور به حالت مدیریت‌شده و دسترسی مدیر ارشد نیاز دارد."
                : "Managed mode and Super Admin access required for remote nodes."}
            </p>
          )}
          {(inbound.data ?? [])
            .filter(
              (i) =>
                node.is_local ||
                i.protocol === "vless" ||
                data.inbound_ids.includes(i.id),
            )
            .map((i) => (
              <Choice
                key={i.id}
                label={
                  i.tag +
                  " · " +
                  i.port +
                  (pairLabel(i.transport_json, node.id, fa) ? " · " + pairLabel(i.transport_json, node.id, fa) : "") +
                  (i.is_enabled ? "" : fa ? " · غیرفعال" : " · Disabled")
                }
                checked={changes[i.id] ?? data.inbound_ids.includes(i.id)}
                disabled={
                  busy ||
                  !!owner ||
                  !!pairLabel(i.transport_json, node.id, fa) ||
                  (node.is_local ? !fleet.superAdmin : !fleet.writable) ||
                  (!node.is_local && i.protocol !== "vless" && !data.inbound_ids.includes(i.id))
                }
                change={(val) => {
                  setConfirm(false);
                  set({ ...changes, [i.id]: val });
                }}
              />
            ))}
          <InlineAlert message={error} />
          {removing && (
            <p className="text-[#F08700]">
              {fa
                ? "حذف ورودی ممکن است اتصال کاربران این نود را قطع کند."
                : "Removing a listener may disconnect users on this node."}
            </p>
          )}
          {!!edits.length && (
            <div className="flex gap-2">
              <Button
                size="sm"
                disabled={busy || (node.is_local ? !fleet.superAdmin : !fleet.writable)}
                variant={removing ? "danger" : "primary"}
                onClick={save}
              >
                {confirm
                  ? fa
                    ? "تأیید حذف تخصیص"
                    : "Confirm removal"
                  : fa
                    ? "ذخیرهٔ تغییرات"
                    : "Save changes"}
              </Button>
              <Button
                size="sm"
                variant="secondary"
                disabled={busy}
                onClick={() => {
                  set({});
                  setConfirm(false);
                  setError(null);
                }}
              >
                {fa ? "انصراف" : "Cancel"}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

export function ClientTargets({
  fleet,
  selected,
  onChange,
}: {
  fleet: ReturnType<typeof useFleet>;
  selected: string[];
  onChange: (ids: string[]) => void;
}) {
  const { fa } = fleet;
  if (!fleet.admin) return null;
  if (fleet.error) return <InlineAlert message={fleet.error.message} />;
  if (!fleet.managed || !fleet.remote.length) return null;
  return (
    <section className="rounded-lg bg-[#161616] p-3 text-xs">
      <strong>{fa ? "تخصیص کاربر به نود" : "Client nodes"}</strong>
      <p>
        {fa
          ? "برای Split-IP دو نودی فقط نود آپلود را انتخاب کنید. پیش‌فرض سایر مسیرها نود محلی است. حجم محدود بین نودهای انتخابی تقسیم می‌شود."
          : "Choose only the upload owner for a pair. Other routes default to local. Limited quota is split across selected nodes."}
      </p>
      {fleet.items.map((n) => (
        <Choice
          key={n.id}
          label={n.name}
          checked={selected.includes(n.id)}
          change={(v) =>
            onChange(
              v ? [...selected, n.id] : selected.filter((id) => id !== n.id),
            )
          }
        />
      ))}
    </section>
  );
}
