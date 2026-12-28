import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { toast } from "sonner";
import { Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { apiFetch, opsApi, proxyApi } from "@/lib/api";
import { useFleet } from "@/components/fleet";
import { formatBytes } from "@/lib/utils";

type Kind = "users" | "inbounds" | "nodes";
type Rates = Record<Kind | "raw" | "limits", Record<string, number>>;
const gib = 2 ** 30;

function RateEditor({
  kind,
  id,
  name,
  data,
  fa,
  refresh,
}: {
  kind: Kind;
  id: string;
  name: string;
  data: Rates;
  fa: boolean;
  refresh: () => Promise<unknown>;
}) {
  const pct = data[kind][id];
  const [value, setValue] = useState(pct == null ? "" : String(pct / 100));
  const [limit, setLimit] = useState(
    data.limits[id] ? String(data.limits[id] / gib) : "",
  );
  const [busy, setBusy] = useState(false);
  const rate = value === "" ? null : Math.round(Number(value) * 100);
  const cap =
    kind === "users" && limit !== "" ? Math.round(Number(limit) * gib) : null;
  const dirty = rate !== (pct ?? null) || cap !== (data.limits[id] ?? null);
  const placeholder = kind === "nodes" ? "1" : fa ? "ارث‌بری" : "Inherit";
  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault();
        if (busy || !dirty) return;
        if (cap !== null && (!Number.isSafeInteger(cap) || cap < 1)) {
          toast.error(fa ? "سقف نامعتبر" : "Invalid cap");
          return;
        }
        setBusy(true);
        try {
          await apiFetch<void>("/traffic-rates", {
            method: "PUT",
            body: JSON.stringify({ kind, id, rate_pct: rate, raw_limit: cap }),
          });
          await refresh();
          toast.success(
            fa
              ? "ذخیره شد. از همگام‌سازی بعدی اعمال می‌شود."
              : "Saved. Effective at the next sync.",
          );
        } catch (e) {
          toast.error(String(e));
        } finally {
          setBusy(false);
        }
      }}
      className="flex flex-wrap items-end gap-3 border-b border-[#6E6E6E]/30 py-4 text-xs"
    >
      <div className="min-w-36 flex-1 space-y-2">
        <strong>
          <bdi>{name}</bdi>
        </strong>
        {kind === "users" && (
          <p>
            {fa ? "مصرف واقعی" : "Actual usage"} ·{" "}
            {formatBytes(data.raw[id] ?? 0)}
          </p>
        )}
        <p>
          {rate === null
            ? placeholder
            : rate === 0
              ? fa
                ? "بدون کسر از سهمیه"
                : "Free traffic"
              : (fa ? "کسر بابت ۱۰ گیگ" : "Charge per 10 GiB") +
                " · " +
                rate / 10 +
                " GiB"}
        </p>
      </div>
      <label className="w-32 space-y-1">
        {fa ? "ضریب مصرف" : "Multiplier"}
        <Input
          type="number"
          dir="ltr"
          step=".01"
          min="0"
          max="10"
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder={placeholder}
        />
      </label>
      {kind === "users" && (
        <label className="w-44 space-y-1">
          {fa ? "سقف واقعی (GiB)" : "Raw cap (GiB)"}
          <Input
            dir="ltr"
            type="number"
            min="0"
            step="any"
            value={limit}
            placeholder={fa ? "نامحدود" : "Unlimited"}
            onChange={(e) => setLimit(e.target.value)}
          />
        </label>
      )}
      <Button
        type="button"
        variant="ghost"
        disabled={busy}
        onClick={() => setValue("")}
      >
        {fa ? "پیش‌فرض" : "Inherit"}
      </Button>
      <Button type="submit" disabled={!dirty || busy}>
        {fa ? "ذخیره" : "Save"}
      </Button>
    </form>
  );
}

export function RatesPage() {
  const { fa, writable, items, error } = useFleet();
  const [kind, setKind] = useState<Kind>("inbounds");
  const [search, setSearch] = useState("");
  const [page, setPage] = useState(0);
  const rates = useQuery({
    queryKey: ["rates"],
    queryFn: () => apiFetch<Rates>("/traffic-rates"),
    enabled: !!writable,
  });
  const clients = useQuery({
    queryKey: ["users"],
    queryFn: opsApi.listUsers,
    enabled: !!writable && kind === "users",
  });
  const inputs = useQuery({
    queryKey: ["inbounds"],
    queryFn: proxyApi.listInbounds,
    enabled: !!writable && kind === "inbounds",
  });
  const titles = fa
    ? { users: "اشتراک‌ها", nodes: "نودها", inbounds: "اینباندها" }
    : { users: "Subscriptions", nodes: "Nodes", inbounds: "Inbounds" };
  const rows = (
    kind === "users"
      ? (clients.data ?? []).map((u) => ({
          id: u.id,
          name:
            u.username +
            " · " +
            (fa ? "کسرشده " : "Charged ") +
            formatBytes(u.traffic_used_bytes),
        }))
      : kind === "inbounds"
        ? (inputs.data ?? []).map((i) => ({
            id: i.id,
            name: i.tag + " · " + i.port,
          }))
        : items
  ).filter((r) => r.name.toLowerCase().includes(search.trim().toLowerCase()));
  return (
    <div className="space-y-4">
      <h1 className="text-xl font-semibold">
        {fa ? "ضریب مصرف ترافیک" : "Traffic multipliers"}
      </h1>
      <p className="text-sm leading-7">
        {fa
          ? "اولویت از اشتراک به اینباند و سپس نود است. مقدار خالی از سطح بعدی گرفته می‌شود. پیش‌فرض ۱ است. ضریب ۰ تا ۱۰ با دو رقم اعشار، فقط روی مصرف آینده اثر دارد. برای ترافیک رایگان، سقف واقعی اشتراک را بررسی کنید."
          : "Subscription overrides inbound, then node. Blank inherits. Default 1. Enter 0–10 with up to two decimals. Only future usage changes. Check the raw cap for free traffic."}
      </p>
      <InlineAlert
        message={
          (error || rates.error || inputs.error || clients.error)?.message ??
          null
        }
      />
      {!writable ? (
        <p>
          {fa
            ? "به حالت مدیریت‌شده و دسترسی مدیر ارشد نیاز است."
            : "Requires managed mode and Super Admin."}
        </p>
      ) : (
        <>
          <div className="flex flex-wrap gap-2">
            {(Object.keys(titles) as Kind[]).map((k) => (
              <Button
                key={k}
                variant={kind === k ? "primary" : "secondary"}
                onClick={() => {
                  setKind(k);
                  setPage(0);
                  setSearch("");
                }}
              >
                {titles[k]}
              </Button>
            ))}
          </div>
          <Card className="p-4">
            <Input
              value={search}
              placeholder={fa ? "جستجو" : "Search"}
              onChange={(e) => {
                setSearch(e.target.value);
                setPage(0);
              }}
            />
            {rates.data &&
              rows
                .slice(page * 25, page * 25 + 25)
                .map((r) => (
                  <RateEditor
                    key={
                      r.id +
                      ":" +
                      rates.data[kind][r.id] +
                      ":" +
                      rates.data.limits[r.id]
                    }
                    kind={kind}
                    {...r}
                    fa={fa}
                    data={rates.data!}
                    refresh={() => rates.refetch()}
                  />
                ))}
            <div className="mt-3 flex items-center justify-between">
              <Button disabled={!page} onClick={() => setPage(page - 1)}>
                {fa ? "قبلی" : "Previous"}
              </Button>
              {rows.length}
              <Button
                disabled={(page + 1) * 25 >= rows.length}
                onClick={() => setPage(page + 1)}
              >
                {fa ? "بعدی" : "Next"}
              </Button>
            </div>
          </Card>
        </>
      )}
    </div>
  );
}
