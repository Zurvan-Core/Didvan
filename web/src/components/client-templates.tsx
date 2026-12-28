import { FileCode2, Pencil, Plus, Shuffle } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { toast } from "sonner";
import { apiFetch } from "@/lib/api";
import { hostId } from "@/lib/hosts";
import { EASE_OUT } from "@/lib/motion";
import { ConfirmAction } from "./confirm-action";
import { Badge, Button, Card, Input } from "./ui/primitives";
import { AppSelect } from "./ui/select";
import { Switch } from "./ui/switch";

type Template = {
  id: string;
  name: string;
  format: string;
  label: string;
  interval: number;
  shuffle: boolean;
  port: number;
};

export const templateQuery = {
  queryKey: ["client-templates"],
  queryFn: () => apiFetch<Template[]>("/client-templates"),
};

export function ClientTemplates({
  rows,
  fa,
  refresh,
}: {
  rows: Template[];
  fa: boolean;
  refresh: () => Promise<unknown>;
}) {
  const [edit, setEdit] = useState<Template | null>(null);
  const [busy, setBusy] = useState(false);

  const save = async (next: Template[]) => {
    setBusy(true);
    try {
      await apiFetch("/client-templates", {
        method: "PUT",
        body: JSON.stringify(next),
      });
      await refresh();
      setEdit(null);
      toast.success(fa ? "قالب‌های خروجی ذخیره شدند" : "Client templates saved");
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const existing = rows.some((t) => t.id === edit?.id);

  return (
    <Card className="p-5 space-y-4">
      <div className="flex items-center flex-wrap gap-3 justify-between">
        <div className="flex items-center gap-2">
          <FileCode2 size={16} className="text-[#007BB5]" />
          <div>
            <h2 className="text-sm font-semibold text-[#FDFDFD]">
              {fa ? "قالب‌های خروجی کلاینت" : "Client Output Templates"} · {rows.length}
            </h2>
            <p className="text-xs text-[#FDFDFD]/60 mt-0.5">
              {fa
                ? "فرمت اختصاصی، عنوان کانفیگ‌ها، پورت محلی، ترتیب تصادفی و بازه به‌روزرسانی لینک اشتراک"
                : "Custom output formats, label patterns, local mixed ports, shuffle, and refresh intervals."}
            </p>
          </div>
        </div>
        <Button
          size="sm"
          variant="secondary"
          disabled={Boolean(edit)}
          onClick={() =>
            setEdit({
              id: hostId(),
              name: "",
              label: "{INDEX} · {NAME}",
              format: "singbox",
              interval: 12,
              shuffle: false,
              port: 0,
            })
          }
        >
          <Plus size={14} />
          {fa ? "قالب جدید" : "New Template"}
        </Button>
      </div>

      {rows.length > 0 ? (
        <div className="grid gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
          {rows.map((t) => (
            <div
              key={t.id}
              className="flex flex-col justify-between gap-2.5 rounded-xl bg-[#161616] border border-[#6E6E6E]/25 p-3.5 hover-lift"
            >
              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-semibold text-sm text-[#FDFDFD] truncate">
                    {t.name}
                  </span>
                  <Badge tone="blue" className="font-mono uppercase">
                    {t.format}
                  </Badge>
                </div>
                <div dir="ltr" className="font-mono text-[11px] text-[#FDFDFD]/65 truncate">
                  {t.label}
                </div>
                <div className="flex flex-wrap items-center gap-1.5 text-[11px] font-mono text-[#FDFDFD]/60">
                  <Badge tone="grey">{t.interval}h</Badge>
                  {t.port > 0 && <Badge tone="grey">:{t.port}</Badge>}
                  {t.shuffle && (
                    <Badge tone="grey">
                      <Shuffle size={10} /> {fa ? "تصادفی" : "Shuffle"}
                    </Badge>
                  )}
                </div>
              </div>
              <div className="flex justify-end">
                <Button size="sm" variant="ghost" onClick={() => setEdit(t)}>
                  <Pencil size={13} />
                  {fa ? "ویرایش" : "Edit"}
                </Button>
              </div>
            </div>
          ))}
        </div>
      ) : (
        !edit && (
          <div className="rounded-xl bg-[#161616] border border-[#6E6E6E]/25 p-4 text-xs text-[#FDFDFD]/60">
            {fa
              ? "هنوز قالب خروجی ساخته نشده است. پس از ساخت، در پنجره اشتراک و QR قابل انتخاب خواهد بود."
              : "No custom client templates yet. Create one to expose tailored links and QR codes."}
          </div>
        )
      )}

      <AnimatePresence>
        {edit && (
          <motion.div
            initial={{ opacity: 0, y: -6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.16, ease: EASE_OUT }}
            className="space-y-4 rounded-xl bg-[#161616] border border-[#007BB5] p-4 text-xs"
          >
            <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
              <label className="space-y-1">
                <span className="text-[#FDFDFD]/80">{fa ? "نام قالب" : "Template Name"}</span>
                <Input
                  value={edit.name}
                  onChange={(e) => setEdit({ ...edit, name: e.target.value })}
                  placeholder="Sing-box Mobile"
                />
              </label>
              <div className="space-y-1">
                <span className="block text-[#FDFDFD]/80">{fa ? "فرمت خروجی" : "Output Format"}</span>
                <AppSelect
                  value={edit.format}
                  onValueChange={(format) =>
                    setEdit({
                      ...edit,
                      format,
                      port:
                        format === "clash"
                          ? 7890
                          : format === "zurvan"
                            ? 10808
                            : 0,
                    })
                  }
                  options={["singbox", "clash", "zurvan", "base64", "raw", "xray"].map(
                    (value) => ({
                      value,
                      label:
                        value === "xray" ? "Xray · Split-IP" : value.toUpperCase(),
                    }),
                  )}
                />
              </div>
              <label className="space-y-1">
                <span className="text-[#FDFDFD]/80">{fa ? "الگوی عنوان گزینه" : "Label Pattern"}</span>
                <Input
                  dir="ltr"
                  className="font-mono"
                  value={edit.label}
                  onChange={(e) => setEdit({ ...edit, label: e.target.value })}
                />
                <span dir="ltr" className="text-[10px] font-mono text-[#FDFDFD]/55">
                  {"{NAME} · {INDEX} · {USERNAME}"}
                </span>
              </label>
              <label className="space-y-1">
                <span className="text-[#FDFDFD]/80">
                  {fa ? "بازه به‌روزرسانی (ساعت)" : "Update Interval (Hours)"}
                </span>
                <Input
                  type="number"
                  dir="ltr"
                  className="font-mono"
                  min={1}
                  max={168}
                  value={edit.interval}
                  onChange={(e) =>
                    setEdit({ ...edit, interval: Number(e.target.value) })
                  }
                />
              </label>
              {["singbox", "clash", "zurvan"].includes(edit.format) && (
                <label className="space-y-1">
                  <span className="text-[#FDFDFD]/80">
                    {fa ? "پورت محلی کلاینت" : "Local Mixed Port"}
                    {edit.format === "singbox" && (fa ? " (۰ برای حذف)" : " (0 To Omit)")}
                  </span>
                  <Input
                    type="number"
                    dir="ltr"
                    className="font-mono"
                    min={0}
                    max={65535}
                    value={edit.port}
                    onChange={(e) =>
                      setEdit({ ...edit, port: Number(e.target.value) })
                    }
                  />
                </label>
              )}
              <label className="flex items-center justify-between gap-2 rounded-lg bg-[#242424] px-3 py-2 self-end cursor-pointer">
                <span>{fa ? "ترتیب تصادفی گزینه‌ها" : "Shuffle Entries"}</span>
                <Switch
                  size="sm"
                  checked={edit.shuffle}
                  onCheckedChange={(shuffle) => setEdit({ ...edit, shuffle })}
                />
              </label>
            </div>

            <div className="flex items-center justify-between gap-2 pt-2 border-t border-[#6E6E6E]/20">
              <div className="flex items-center gap-2">
                {existing && (
                  <ConfirmAction
                    disabled={busy}
                    label={fa ? "حذف قالب" : "Delete"}
                    description={
                      fa
                        ? "لینک‌های وابسته به این قالب از کار می‌افتند."
                        : "Subscription URLs referencing this template will stop working."
                    }
                    run={() => save(rows.filter((t) => t.id !== edit.id))}
                  />
                )}
              </div>
              <div className="flex items-center gap-2">
                <Button size="sm" variant="ghost" disabled={busy} onClick={() => setEdit(null)}>
                  {fa ? "انصراف" : "Cancel"}
                </Button>
                <ConfirmAction
                  disabled={
                    busy ||
                    !edit.name.trim() ||
                    !edit.label.includes("{NAME}") ||
                    edit.interval < 1 ||
                    edit.interval > 168
                  }
                  label={fa ? "ذخیره قالب" : "Save Template"}
                  description={
                    fa
                      ? "لینک‌های این قالب در دریافت بعدی کلاینت به‌روز می‌شوند."
                      : "Links using this template update on the next client refresh."
                  }
                  run={() =>
                    save(
                      existing
                        ? rows.map((t) => (t.id === edit.id ? edit : t))
                        : [...rows, edit],
                    )
                  }
                />
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </Card>
  );
}
