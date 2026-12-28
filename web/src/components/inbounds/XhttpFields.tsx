import { Button, Input } from "@/components/ui/primitives";
import { useI18n } from "@/lib/i18n";
import { adaptiveXmux, fillSplitExample, splitExamples, tuningError, type Tuning, type XhttpDraft } from "@/lib/xhttp";

const controls: [keyof Tuning, string][] = [
  ["xPaddingBytes", "Padding (Bytes)"],
  ["maxConnections", "Max Connections"],
  ["maxConcurrency", "Max Concurrency"],
  ["cMaxReuseTimes", "Max Connection Reuses"],
  ["hMaxRequestTimes", "Max Requests"],
  ["hMaxReusableSecs", "Max Reuse Time (Seconds)"],
];

export function XhttpFields({ draft, change, split }: {
  draft: XhttpDraft;
  change: (value: XhttpDraft) => void;
  split: boolean;
}) {
  const { t } = useI18n();
  const leg = (side: "upload" | "download") => {
    const fields = draft[side];
    const error = tuningError(fields);
    return (
      <fieldset className="min-w-0 space-y-2">
        {split && <legend className="mb-1 font-medium">{t(side === "upload" ? "Upload" : "Download")}</legend>}
        <Button type="button" variant="secondary" onClick={() => change(adaptiveXmux(draft, side))}>
          {t("Apply Adaptive XMUX")}
        </Button>
        <div className={split ? "grid gap-2.5" : "grid gap-2.5 sm:grid-cols-2"}>
          {controls.map(([key, title]) => (
            <label key={key} className="block min-w-0 space-y-1">
              <span className="text-xs text-[#FDFDFD]/80">{t(title)}</span>
              <Input
                dir="ltr"
                className="font-mono text-xs"
                value={fields[key]}
                placeholder={splitExamples[side][key]}
                onChange={(event) => change({ ...draft, [side]: { ...fields, [key]: event.target.value } })}
              />
            </label>
          ))}
        </div>
        {error && <p className="text-xs text-[#F08700]">{t(error)}</p>}
      </fieldset>
    );
  };
  return (
    <section className="space-y-3 rounded-lg border border-[#6E6E6E]/30 bg-[#1D1D1D] p-3.5 text-[13px]">
      <div className="space-y-1">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="font-semibold">{t("XMUX & Padding")}</h3>
          {split && (
            <Button type="button" variant="secondary" onClick={() => change(fillSplitExample(draft))}>
              {t("Fill Blank Fields With Example Values")}
            </Button>
          )}
        </div>
        <p className="text-xs leading-relaxed text-[#FDFDFD]/70">
          {t("Leave blank for defaults. Enter a number or a range such as 4-8. Set only one of the two connection limits per direction.")}
        </p>
        <p className="text-xs leading-relaxed text-[#FDFDFD]/70">
          {t("Zurvan automatically adjusts HTTP/2 windows and prefers healthy connections. Xray and Throne receive standard XMUX limits.")}
        </p>
      </div>
      <div className={split ? "grid gap-4 sm:grid-cols-2" : ""}>
        {leg("upload")}
        {split && leg("download")}
      </div>
    </section>
  );
}
