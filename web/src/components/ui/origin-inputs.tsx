import { Check, Copy, Eye, EyeOff } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { toast } from "sonner";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT, SPRING_TACTILE } from "@/lib/motion";
import { cn, copyToClipboard } from "@/lib/utils";

export function CopyableField({
  label,
  value,
  mono = true,
}: {
  label: string;
  value: string;
  mono?: boolean;
}) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);

  const onCopy = async () => {
    const ok = await copyToClipboard(value);
    if (ok) {
      setCopied(true);
      toast.success(t("Copied {label}", { label }));
      setTimeout(() => setCopied(false), 1600);
    } else {
      toast.error(t("Clipboard write failed"));
    }
  };

  return (
    <div className="space-y-1.5 min-w-0">
      <div className="text-xs font-medium text-[#FDFDFD]/75">{label}</div>
      <div className="flex min-w-0 items-center rounded-lg border border-[#6E6E6E]/40 bg-[#161616] overflow-hidden focus-within:border-[#007BB5] transition-[border-color] duration-150">
        <input
          readOnly
          dir={mono ? "ltr" : undefined}
          value={value}
          className={cn(
            "w-full min-w-0 bg-transparent px-3 py-2 text-xs text-[#FDFDFD] focus:outline-none truncate",
            mono && "font-mono",
          )}
        />
        <motion.button
          type="button"
          whileTap={{ scale: 0.92 }}
          transition={SPRING_TACTILE}
          onClick={onCopy}
          className="shrink-0 px-3 py-2 text-[#FDFDFD]/70 hover:text-[#007BB5] border-s border-[#6E6E6E]/35 transition-[color] duration-150 cursor-pointer"
          aria-label={`Copy ${label}`}
        >
          <AnimatePresence mode="wait" initial={false}>
            {copied ? (
              <motion.span
                key="check"
                initial={{ opacity: 0, scale: 0.85 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0, scale: 0.85 }}
                transition={{ duration: 0.14, ease: EASE_OUT }}
                className="block"
              >
                <Check className="h-3.5 w-3.5 text-[#007BB5]" strokeWidth={2} />
              </motion.span>
            ) : (
              <motion.span
                key="copy"
                initial={{ opacity: 0, scale: 0.85 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0, scale: 0.85 }}
                transition={{ duration: 0.14, ease: EASE_OUT }}
                className="block"
              >
                <Copy className="h-3.5 w-3.5" strokeWidth={1.75} />
              </motion.span>
            )}
          </AnimatePresence>
        </motion.button>
      </div>
    </div>
  );
}

export function PasswordStrengthInput({
  value,
  onChange,
  placeholder,
  showStrength = false,
}: {
  value: string;
  onChange: (next: string) => void;
  placeholder?: string;
  showStrength?: boolean;
}) {
  const [visible, setVisible] = useState(false);
  const score = [
    value.length >= 8,
    value.length >= 12,
    /[A-Z]/.test(value) && /[a-z]/.test(value),
    /\d/.test(value) && /[^A-Za-z0-9]/.test(value),
  ].filter(Boolean).length;

  return (
    <div className="space-y-2">
      <div className="relative">
        <input
          type={visible ? "text" : "password"}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          placeholder={placeholder}
          className="flex h-10 w-full rounded-lg border border-[#6E6E6E]/40 bg-[#161616] ps-3 pe-10 text-sm text-[#FDFDFD] placeholder:text-[#6E6E6E] transition-[border-color,box-shadow] duration-150 focus:border-[#007BB5] focus:outline-none focus:ring-2 focus:ring-[#007BB5]/30"
        />
        <motion.button
          type="button"
          whileTap={{ scale: 0.92 }}
          onClick={() => setVisible((v) => !v)}
          className="absolute inset-y-0 end-0 flex items-center px-3 text-[#6E6E6E] hover:text-[#FDFDFD] transition-[color] duration-150 cursor-pointer"
          aria-label={visible ? "Hide password" : "Show password"}
        >
          {visible ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
        </motion.button>
      </div>
      {showStrength && (
        <div className="grid grid-cols-4 gap-1.5">
          {[1, 2, 3, 4].map((step) => {
            const active = score >= step;
            return (
              <div key={step} className="h-1.5 rounded-full bg-[#6E6E6E]/25 overflow-hidden">
                <motion.div
                  initial={false}
                  animate={{
                    scaleX: active ? 1 : 0,
                    backgroundColor: score >= 3 ? "#007BB5" : "#F08700",
                  }}
                  transition={{ duration: 0.2, ease: EASE_OUT }}
                  className="h-full w-full origin-left rounded-full"
                />
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
