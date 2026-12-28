import { X } from "lucide-react";
import type { ReactNode } from "react";
import { Drawer } from "vaul";
import { Button } from "@/components/ui/primitives";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";

export function EditorDrawer({
  open,
  title,
  description,
  onClose,
  children,
}: {
  open: boolean;
  title: string;
  description?: string;
  onClose: () => void;
  children: ReactNode;
}) {
  const { dir, locale } = useI18n();

  return (
    <Drawer.Root
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      direction={dir === "rtl" ? "left" : "right"}
    >
      <Drawer.Portal>
        <Drawer.Overlay className="fixed inset-0 z-[90] bg-[#161616]/80" />
        <Drawer.Content
          dir={dir}
          className={cn(
            "fixed top-0 bottom-0 z-[100] w-full max-w-xl bg-[#242424] border-[#6E6E6E]/35 text-[#FDFDFD] flex flex-col shadow-2xl outline-none",
            dir === "rtl" ? "left-0 border-e" : "right-0 border-s",
          )}
        >
          <div className="flex items-start justify-between gap-3 px-5 py-4 border-b border-[#6E6E6E]/25 bg-[#161616] shrink-0">
            <div className="min-w-0">
              <Drawer.Title className="text-base font-semibold text-[#FDFDFD]">
                {title}
              </Drawer.Title>
              {description && (
                <Drawer.Description className="text-xs text-[#FDFDFD]/65 mt-0.5">
                  {description}
                </Drawer.Description>
              )}
            </div>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              onClick={onClose}
              aria-label={locale === "fa" ? "بستن" : "Close"}
            >
              <X className="h-4 w-4" strokeWidth={1.75} />
            </Button>
          </div>
          <div className="flex-1 overflow-y-auto p-5">{children}</div>
        </Drawer.Content>
      </Drawer.Portal>
    </Drawer.Root>
  );
}
