import { AlertDialog } from "@base-ui/react/alert-dialog";
import { useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/primitives";
import { useI18n } from "@/lib/i18n";

export function ConfirmAction({
  label,
  description,
  run,
  disabled = false,
}: {
  label: string;
  description: string;
  run: () => Promise<void>;
  disabled?: boolean;
}) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  return (
    <AlertDialog.Root
      open={open}
      onOpenChange={(v) => {
        if (!busy) setOpen(v);
      }}
    >
      <Button
        size="sm"
        type="button"
        variant="ghost"
        disabled={disabled}
        onClick={() => setOpen(true)}
        className="text-[#F08700]"
      >
        {label}
      </Button>
      <AlertDialog.Portal>
        <AlertDialog.Backdrop className="fixed inset-0 z-[100] bg-[#161616]/80" />
        <AlertDialog.Popup className="fixed left-1/2 top-1/2 z-[101] w-[min(26rem,92vw)] -translate-x-1/2 -translate-y-1/2 rounded-xl border border-[#6E6E6E] bg-[#242424] p-5 text-[#FDFDFD]">
          <AlertDialog.Title className="font-semibold">
            {label}
          </AlertDialog.Title>
          <AlertDialog.Description className="my-4 break-words text-sm leading-6">
            {description}
          </AlertDialog.Description>
          <div className="flex justify-end gap-2">
            <Button
              variant="secondary"
              disabled={busy}
              onClick={() => setOpen(false)}
            >
              {t("common.cancel")}
            </Button>
            <Button
              variant="danger"
              disabled={busy}
              onClick={async () => {
                if (busy) return;
                setBusy(true);
                try {
                  await run();
                  setOpen(false);
                } catch (e) {
                  toast.error(String(e));
                } finally {
                  setBusy(false);
                }
              }}
            >
              {label}
            </Button>
          </div>
        </AlertDialog.Popup>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}
