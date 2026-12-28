import { AlertDialog } from "@base-ui/react/alert-dialog";
import { useQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/primitives";
import { api } from "@/lib/api";
import { useI18n } from "@/lib/i18n";

const operations = {
  start: api.zurvanStart,
  restart: api.zurvanRestart,
  stop: api.zurvanStop,
};

type Action = keyof typeof operations;

export function useCoreActions(enabled: boolean, overview: boolean) {
  const { t, locale } = useI18n();
  const [pending, setPending] = useState<Action | null>(null);
  const [busy, setBusy] = useState(false);
  const lock = useRef(false);
  const { data: status, refetch, isError } = useQuery({
    queryKey: ["zurvan-status"],
    queryFn: api.zurvanStatus,
    enabled: enabled && (overview || !!pending || busy),
    refetchInterval: 5000,
  });
  const fa = locale === "fa";
  const state = isError ? undefined : status?.supervisor_state;
  const canStart = !busy && (state === "stopped" || state === "crashed");
  const canInterrupt = !busy && state === "running";
  const execute = async (action: Action) => {
    if (lock.current || !(action === "start" ? canStart : canInterrupt)) return;
    lock.current = true;
    setBusy(true);
    setPending(null);
    try {
      const current = await refetch({ throwOnError: true });
      if (current.data?.supervisor_state !== state) {
        toast.error(fa ? "وضعیت هسته تغییر کرد. دوباره بررسی کنید." : "Core state changed. Review before retrying.");
        return;
      }
      await operations[action]();
      const result = await refetch({ throwOnError: true });
      const expected = action === "stop" ? "stopped" : "running";
      if (result.data?.supervisor_state === expected) {
        toast.success(t(`status.${expected}`));
      } else {
        toast.warning(fa ? "وضعیت نهایی هسته هنوز تأیید نشده است." : "Final core state is still unconfirmed.");
      }
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("Action failed"));
    } finally {
      lock.current = false;
      setBusy(false);
    }
  };
  const request = (action: Action) => {
    if (lock.current) return;
    if (action === "start") void execute(action);
    else setPending(action);
  };
  const dialog = (
    <AlertDialog.Root open={!!pending} onOpenChange={(open) => { if (!open) setPending(null); }}>
      <AlertDialog.Portal>
        <AlertDialog.Backdrop className="fixed inset-0 z-[100] bg-[#161616]/80" />
        <AlertDialog.Popup className="fixed left-1/2 top-1/2 z-[101] w-[min(26rem,92vw)] -translate-x-1/2 -translate-y-1/2 rounded-xl border border-[#6E6E6E] bg-[#242424] p-5 text-[#FDFDFD]">
          <AlertDialog.Title className="text-base font-semibold">
            {t(pending === "stop" ? "overview.stop" : "overview.restart")} · Zurvan
          </AlertDialog.Title>
          <AlertDialog.Description className="my-4 space-y-2 text-sm leading-6" render={<div />}>
            <div dir="ltr" className="break-all font-mono">{window.location.host}</div>
            <div>{fa ? "این کار اتصال‌های این هسته را قطع می‌کند." : "This interrupts connections on this core."}</div>
            <div>{fa ? "اتصال‌های فعال" : "Active connections"} · {status?.health?.active_connections ?? "—"}</div>
            {!canInterrupt && <div className="text-[#F08700]">{t(`status.${state ?? "checking"}`)}</div>}
          </AlertDialog.Description>
          <div className="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setPending(null)}>{t("common.cancel")}</Button>
            <Button variant="danger" disabled={!canInterrupt} onClick={() => pending && void execute(pending)}>
              {t(pending === "stop" ? "overview.stop" : "overview.restart")}
            </Button>
          </div>
        </AlertDialog.Popup>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
  return { status: isError ? undefined : status, canStart, canInterrupt, request, dialog };
}
