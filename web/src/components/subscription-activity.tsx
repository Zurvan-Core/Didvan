import { useQuery, useQueryClient } from "@tanstack/react-query";
import { History, Smartphone } from "lucide-react";
import { useState } from "react";
import { apiFetch } from "@/lib/api";
import { ConfirmAction } from "./confirm-action";
import { Badge, Button, InlineAlert, Input } from "./ui/primitives";

type Data = {
  limit: number;
  devices: [string, string][];
  history: [string, string, string][];
};

export function SubscriptionActivity({
  id,
  fa,
  view = "both",
}: {
  id: string;
  fa: boolean;
  view?: "both" | "devices" | "history";
}) {
  const url = `/subscriptions/${id}/activity`;
  const cache = useQueryClient();
  const q = useQuery({
    queryKey: ["device-list", id],
    queryFn: () => apiFetch<Data>(url),
    refetchInterval: 30_000,
  });
  const [tab, setTab] = useState<"devices" | "history">(view === "history" ? "history" : "devices");
  const activeTab = view === "both" ? tab : view;
  const [limit, setLimit] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const save = async (change: { limit?: number; remove?: string }) => {
    setBusy(true);
    setError(null);
    try {
      const result = await apiFetch<Data>(url, {
        method: "PUT",
        body: JSON.stringify(change),
      });
      cache.setQueryData(["device-list", id], result);
      setLimit(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const formatDate = (v: string) =>
    new Date(`${v.replace(" ", "T")}Z`).toLocaleString(fa ? "fa-IR" : "en");

  return (
    <div className="space-y-3 rounded-xl bg-[#161616] border border-[#6E6E6E]/25 p-4 text-xs">
      <InlineAlert message={error ?? q.error?.message ?? null} />
      {q.isPending && !q.data && (
        <div className="h-24 rounded-lg bg-[#242424] animate-pulse" />
      )}
      {q.data && (
        <>
          <div className="flex flex-wrap items-center justify-between gap-2">
            {view === "both" ? (
              <div className="inline-flex rounded-lg bg-[#242424] p-1 border border-[#6E6E6E]/25">
                <button
                  type="button"
                  onClick={() => setTab("devices")}
                  className={`flex items-center gap-1.5 rounded-md px-2.5 py-1 text-[11px] font-medium cursor-pointer border-0 transition-colors ${
                    tab === "devices"
                      ? "bg-[#007BB5] text-[#FDFDFD]"
                      : "bg-transparent text-[#FDFDFD]/70 hover:text-[#FDFDFD]"
                  }`}
                >
                  <Smartphone size={12} />
                  {fa ? "دستگاه‌ها (HWID)" : "Devices (HWID)"} · {q.data.devices.length}
                </button>
                <button
                  type="button"
                  onClick={() => setTab("history")}
                  className={`flex items-center gap-1.5 rounded-md px-2.5 py-1 text-[11px] font-medium cursor-pointer border-0 transition-colors ${
                    tab === "history"
                      ? "bg-[#007BB5] text-[#FDFDFD]"
                      : "bg-transparent text-[#FDFDFD]/70 hover:text-[#FDFDFD]"
                  }`}
                >
                  <History size={12} />
                  {fa ? "تاریخچه دریافت" : "Fetch History"} · {q.data.history.length}
                </button>
              </div>
            ) : (
              <span className="inline-flex items-center gap-1.5 font-medium text-[#FDFDFD]">
                {view === "devices" ? <Smartphone size={13} className="text-[#007BB5]" /> : <History size={13} className="text-[#007BB5]" />}
                {view === "devices"
                  ? `${fa ? "دستگاه‌های ثبت‌شده" : "Registered Devices"} · ${q.data.devices.length}`
                  : `${fa ? "تاریخچه دریافت اشتراک" : "Subscription Fetch History"} · ${q.data.history.length}`}
              </span>
            )}
            <Badge tone={q.data.limit > 0 ? "blue" : "grey"} className="font-mono">
              {q.data.limit > 0
                ? `${q.data.devices.length} / ${q.data.limit}`
                : fa
                  ? "نامحدود"
                  : "Unlimited"}
            </Badge>
          </div>

          {activeTab === "devices" && (
            <div className="space-y-3">
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void save({ limit: Number(limit) });
                }}
                className="flex items-end gap-2"
              >
                <label className="flex-1 space-y-1">
                  <span className="text-[11px] text-[#FDFDFD]/75">
                    {fa ? "سقف دستگاه HWID (۰ نامحدود)" : "HWID Device Limit (0 Unlimited)"}
                  </span>
                  <Input
                    type="number"
                    dir="ltr"
                    min={0}
                    max={1000}
                    required
                    className="h-9 font-mono text-xs"
                    value={limit ?? q.data.limit}
                    onChange={(e) => setLimit(e.target.value)}
                  />
                </label>
                <Button size="sm" disabled={busy || limit === null}>
                  {fa ? "ذخیره" : "Save"}
                </Button>
              </form>

              <p className="text-[11px] text-[#F08700] leading-relaxed">
                {fa
                  ? "با تعیین سقف دستگاه، فقط کلاینت‌های دارای هدر X-HWID مجاز به دریافت اشتراک هستند و لینک‌های تکی در پورتال عمومی مخفی می‌شوند."
                  : "Setting a device limit requires X-HWID on subscription fetches and hides raw links in the public portal."}
              </p>

              {q.data.devices.length === 0 ? (
                <div className="rounded-lg bg-[#242424] p-3 text-[#FDFDFD]/55 text-center">
                  {fa ? "هنوز دستگاهی ثبت نشده است." : "No devices registered yet."}
                </div>
              ) : (
                <div className="space-y-1.5 max-h-44 overflow-y-auto">
                  {q.data.devices.map(([digest, at]) => (
                    <div
                      key={digest}
                      className="flex items-center justify-between gap-2 rounded-lg bg-[#242424] px-3 py-2"
                    >
                      <div className="min-w-0">
                        <div dir="ltr" className="font-mono text-[#FDFDFD]">
                          {digest.slice(0, 14)}…
                        </div>
                        <div dir="ltr" className="text-[10px] font-mono text-[#FDFDFD]/60">
                          {formatDate(at)}
                        </div>
                      </div>
                      <ConfirmAction
                        disabled={busy}
                        label={fa ? "حذف" : "Remove"}
                        description={digest.slice(0, 14)}
                        run={() => save({ remove: digest })}
                      />
                    </div>
                  ))}
                </div>
              )}

              {q.data.devices.length > 0 && (
                <div className="flex justify-end">
                  <ConfirmAction
                    disabled={busy}
                    label={fa ? "بازنشانی همه دستگاه‌ها" : "Reset All Devices"}
                    description={
                      fa ? "همه جایگاه‌های HWID آزاد می‌شوند." : "Release all registered HWID slots?"
                    }
                    run={() => save({ remove: "all" })}
                  />
                </div>
              )}
            </div>
          )}

          {activeTab === "history" && (
            <div className="space-y-1.5 max-h-56 overflow-y-auto">
              {q.data.history.length === 0 ? (
                <div className="rounded-lg bg-[#242424] p-3 text-[#FDFDFD]/55 text-center">
                  {fa ? "هنوز دریافتی ثبت نشده است." : "No subscription fetches recorded yet."}
                </div>
              ) : (
                q.data.history.map(([at, format, client], i) => (
                  <div
                    key={i}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[#242424] px-3 py-2"
                  >
                    <div className="flex items-center gap-1.5">
                      <Badge tone="blue" className="font-mono uppercase">
                        {format}
                      </Badge>
                      <Badge tone="grey" className="font-mono">
                        {client}
                      </Badge>
                    </div>
                    <span dir="ltr" className="font-mono text-[11px] text-[#FDFDFD]/65">
                      {formatDate(at)}
                    </span>
                  </div>
                ))
              )}
            </div>
          )}
        </>
      )}
    </div>
  );
}
