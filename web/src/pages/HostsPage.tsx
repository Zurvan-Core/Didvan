import { ReviewHosts,CoverageList } from "@/components/route-health";
import { Dialog } from "@base-ui/react/dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import {
  ArrowUpDown,
  ChevronDown,
  ChevronUp,
  Copy,
  Eye,
  Globe,
  GripVertical,
  LayoutGrid,
  List,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Shield,
  Sliders,
  X,
} from "lucide-react";
import { AnimatePresence, Reorder, motion, useDragControls } from "motion/react";
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { toast } from "sonner";
import { Drawer } from "vaul";
import { ConfirmAction } from "@/components/confirm-action";
import { CopyableField } from "@/components/ui/origin-inputs";
import {
  Badge,
  Button,
  Card,
  InlineAlert,
  Input,
} from "@/components/ui/primitives";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import {
  apiFetch,
  opsApi,
  proxyApi,
  type InboundRecord,
} from "@/lib/api";
import {
  createHost,
  hostId,
  hostQuery,
  isSplitInbound,
  isWorkerInbound,
  previewHost,
  standard,
  type Catalog,
  type Host,
  type HostPreviewResponse,
  type Profile,
} from "@/lib/hosts";
import { copyToClipboard } from "@/lib/utils";
import { useI18n } from "@/lib/i18n";
import { EASE_OUT, SPRING_RAIL } from "@/lib/motion";

const STATUS_OPTIONS = [
  ["active", "فعال", "Active"],
  ["on_hold", "در انتظار شروع", "On Hold"],
  ["limited", "پایان حجم", "Limited"],
  ["expired", "منقضی", "Expired"],
  ["disabled", "غیرفعال", "Disabled"],
] as const;

const REMARK_TOKENS = [
  "{USERNAME}",
  "{DATA_LIMIT}",
  "{DATA_LEFT}",
  "{DAYS_LEFT}",
  "{PROTOCOL}",
  "{TRANSPORT}",
  "{STATUS}",
];

const splitValues = (v: string) =>
  Array.from(new Set(v.split(/[,،\s]+/).filter(Boolean)));

function parseTransportType(ib?: InboundRecord): string {
  if (!ib) return "tcp";
  try {
    const parsed = JSON.parse(ib.transport_json || "{}");
    return typeof parsed?.type === "string" ? parsed.type.toLowerCase() : "tcp";
  } catch {
    return "tcp";
  }
}

function isRealityInbound(ib?: InboundRecord): boolean {
  if (!ib) return false;
  try {
    const parsed = JSON.parse(ib.tls_json || "{}");
    return parsed?.security === "reality" || Boolean(parsed?.public_key);
  } catch {
    return false;
  }
}

function exclusionReasonLabel(reason: string, fa: boolean): string {
  const map: Record<string, [string, string]> = {
    disabled_host: ["هاست غیرفعال است", "Host Disabled"],
    missing_inbound: ["اینباند متصل حذف شده", "Missing Inbound"],
    status_mismatch: ["عدم تطابق با وضعیت کاربر", "Status Mismatch"],
    user_inactive: ["وضعیت کاربر غیرفعال است", "User Inactive"],
    inbound_disabled: ["اینباند غیرفعال است", "Inbound Disabled"],
    user_not_permitted: ["کاربر مجوز اینباند را ندارد", "User Not Permitted"],
    legacy_node_mismatch: ["محدود به نود دیگری است", "Legacy Node Mismatch"],
    incompatible_with_format: ["ناسازگار با فرمت انتخاب‌شده", "Incompatible With Format"],
    node_offline_or_unconfirmed: [
      "نود آفلاین، متوقف یا تأییدنشده",
      "Node Offline Or Unconfirmed",
    ],
  };
  const pair = map[reason];
  if (!pair) return reason;
  return fa ? pair[0] : pair[1];
}

function HostListReorderItem({
  host,
  sortable,
  children,
  onDragFinished,
}: {
  host: Host;
  sortable: boolean;
  children: (gripProps: { onPointerDown: (e: React.PointerEvent<HTMLDivElement>) => void }) => ReactNode;
  onDragFinished: () => void;
}) {
  const dragControls = useDragControls();
  return (
    <Reorder.Item
      value={host}
      dragListener={false}
      dragControls={dragControls}
      onDragEnd={() => {
        if (sortable) onDragFinished();
      }}
      className="list-none"
      whileDrag={{ scale: 1.01, zIndex: 20 }}
    >
      {children({
        onPointerDown: (e) => {
          if (sortable) {
            e.preventDefault();
            dragControls.start(e);
          }
        },
      })}
    </Reorder.Item>
  );
}

function isValidRangeExpr(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 32) return false;
  if (trimmed.includes("-")) {
    const parts = trimmed.split("-");
    if (parts.length !== 2) return false;
    const lo = Number(parts[0]);
    const hi = Number(parts[1]);
    return Number.isInteger(lo) && Number.isInteger(hi) && lo > 0 && lo <= hi;
  }
  const n = Number(trimmed);
  return Number.isInteger(n) && n > 0;
}

function HostEditorDialog({
  initial,
  inbounds,
  close,
  save,
  busy,
  error,
}: {
  initial: Host;
  inbounds: InboundRecord[];
  close: () => void;
  save: (h: Host) => void;
  busy: boolean;
  error: string | null;
}) {
  const { locale } = useI18n();
  const fa = locale === "fa";
  const [host, setHost] = useState(initial);
  const nodes=useQuery({queryKey:["nodes"],queryFn:opsApi.listNodes});
  const [deps,setDeps]=useState(initial.profile.dependencies?.join(", ")??"");
  const [tab, setTab] = useState<"basic" | "security" | "status">("basic");
  const p = host.profile;
  const patch = (part: Partial<Profile>) =>
    setHost({ ...host, profile: { ...p, ...part } });
  const ib = inbounds.find((i) => i.id === host.inbound_id);
  const reality = isRealityInbound(ib);
  const split = isSplitInbound(ib);
  const xhttpMode = split && !["stream-up", "packet-up"].includes(p.xhttp_mode ?? "") ? "" : p.xhttp_mode ?? "";
  const worker = isWorkerInbound(ib);
  const transport = parseTransportType(ib);
  const [addresses, setAddresses] = useState(p.addresses.join(", "));
  const [downloadAddresses, setDownloadAddresses] = useState(
    (p.download_addresses ?? []).join(", "),
  );
  const [sni, setSni] = useState(p.sni.join(", "));
  const [headers, setHeaders] = useState(p.http_hosts.join(", "));
  const [extraError, setExtraError] = useState<string | null>(null);
  const [fragError, setFragError] = useState<string | null>(null);

  const validateFragmentFields = (pk: string, ln: string, iv: string) => {
    const pkt = pk.trim();
    const lnt = ln.trim();
    const ivt = iv.trim();
    if (!pkt && !lnt && !ivt) {
      setFragError(null);
      return true;
    }
    if (pkt && pkt !== "tlshello" && !isValidRangeExpr(pkt)) {
      setFragError(fa ? "مقدار Packets نامعتبر است" : "Invalid Fragment Packets value");
      return false;
    }
    if (lnt && !isValidRangeExpr(lnt)) {
      setFragError(fa ? "بازه Length نامعتبر است (مثلاً 100-200)" : "Invalid Length range (e.g. 100-200)");
      return false;
    }
    if (ivt && !isValidRangeExpr(ivt)) {
      setFragError(fa ? "بازه Interval نامعتبر است (مثلاً 10-20)" : "Invalid Interval range (e.g. 10-20)");
      return false;
    }
    setFragError(null);
    return true;
  };

  const validateExtra = (raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) {
      setExtraError(null);
      return true;
    }
    try {
      const parsed = JSON.parse(trimmed);
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        setExtraError(fa ? "فیلد Extra باید یک شیء JSON معتبر باشد" : "Extra must be a valid JSON object");
        return false;
      }
      setExtraError(null);
      return true;
    } catch {
      setExtraError(fa ? "ساختار JSON نامعتبر است" : "Invalid JSON syntax");
      return false;
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!validateExtra(p.extra ?? "")) return;
    if (
      !validateFragmentFields(
        p.fragment_packets ?? "",
        p.fragment_length ?? "",
        p.fragment_interval ?? "",
      )
    ) {
      return;
    }
    const rawConc = p.mux_concurrency;
    const muxConc =
      !split && p.mux_enabled && typeof rawConc === "number" && rawConc >= 1 && rawConc <= 128
        ? Math.floor(rawConc)
        : null;
    save({
      ...host,
      profile: {
        ...p,
        remark: p.remark.trim(),
        dependencies:splitValues(deps),
        addresses: splitValues(addresses),
        download_addresses: split ? splitValues(downloadAddresses) : [],
        download_sni: split ? (p.download_sni ?? "").trim() : "",
        download_port: split ? (p.download_port ?? null) : null,
        sni: splitValues(sni),
        http_hosts: splitValues(headers),
        security: reality || split ? "" : p.security,
        allow_insecure: reality || split ? false : Boolean(p.allow_insecure),
        xhttp_mode: xhttpMode,
        extra: (p.extra ?? "").trim(),
        random_user_agent: Boolean(p.random_user_agent),
        mux_enabled: !split && Boolean(p.mux_enabled),
        mux_concurrency: muxConc,
        fragment_packets: (p.fragment_packets ?? "").trim(),
        fragment_length: (p.fragment_length ?? "").trim(),
        fragment_interval: (p.fragment_interval ?? "").trim(),
      },
    });
  };

  const inherited = fa ? "ارث‌بری از اینباند" : "Inherit From Inbound";
  const tabs = [
    { id: "basic" as const, label: fa ? "اطلاعات پایه" : "General", icon: Globe },
    { id: "security" as const, label: fa ? "امنیت و انتقال" : "Security & Transport", icon: Shield },
    { id: "status" as const, label: fa ? "شرایط انتشار" : "Publishing Rules", icon: Sliders },
  ];

  return (
    <Dialog.Root
      open
      onOpenChange={(v) => {
        if (!v && !busy) close();
      }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop className="fixed inset-0 z-[100] bg-black/70" />
        <Dialog.Popup className="fixed z-[110] top-1/2 left-1/2 w-[min(94vw,46rem)] -translate-x-1/2 -translate-y-1/2 rounded-2xl bg-[#242424] text-[#FDFDFD] border border-[#6E6E6E]/40 shadow-2xl overflow-hidden">
          <motion.form
            initial={{ opacity: 0, scale: 0.97 }}
            animate={{ opacity: 1, scale: 1 }}
            transition={{ duration: 0.18, ease: EASE_OUT }}
            onSubmit={submit}
            className="flex flex-col max-h-[90dvh]"
          >
            <div className="flex justify-between items-center px-5 py-4 border-b border-[#6E6E6E]/25 bg-[#161616]">
              <div>
                <Dialog.Title className="text-base font-semibold text-[#FDFDFD]">
                  {initial.profile.remark
                    ? fa
                      ? "ویرایش هاست اشتراک"
                      : "Edit Subscription Host"
                    : fa
                      ? "ساخت هاست جدید"
                      : "Create Subscription Host"}
                </Dialog.Title>
                <Dialog.Description className="text-xs text-[#FDFDFD]/65 mt-0.5">
                  {fa
                    ? "هر هاست یک گزینه در اشتراک تولید می‌کند؛ در صورت چند آدرس، هر بار یکی به‌صورت تصادفی انتخاب می‌شود."
                    : "Each host publishes one subscription entry; multiple addresses are selected at random per fetch."}
                </Dialog.Description>
              </div>
              <Button
                type="button"
                size="icon"
                variant="ghost"
                onClick={close}
                disabled={busy}
                aria-label={fa ? "بستن" : "Close"}
              >
                <X size={18} />
              </Button>
            </div>

            <div className="px-5 pt-3.5 pb-2 border-b border-[#6E6E6E]/20 bg-[#1D1D1D]">
              <div className="inline-flex flex-wrap gap-1 rounded-lg bg-[#161616] p-1 border border-[#6E6E6E]/25">
                {tabs.map((item) => {
                  const active = tab === item.id;
                  const Icon = item.icon;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      onClick={() => setTab(item.id)}
                      className="relative flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium cursor-pointer border-0 bg-transparent"
                    >
                      {active && (
                        <motion.div
                          layoutId="host-editor-tab"
                          transition={SPRING_RAIL}
                          className="absolute inset-0 rounded-md bg-[#007BB5]"
                        />
                      )}
                      <Icon className="relative z-10 h-3.5 w-3.5" />
                      <span className={`relative z-10 ${active ? "text-[#FDFDFD]" : "text-[#FDFDFD]/70"}`}>
                        {item.label}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="overflow-y-auto space-y-4 p-5 text-sm">
              {tab === "basic" && (
                <>
                  <div className="grid gap-3.5 sm:grid-cols-2">
                    <label className="space-y-1.5">
                      <span className="text-xs font-medium text-[#FDFDFD]/85">
                        {fa ? "عنوان نمایشی (Remark)" : "Display Remark"}
                      </span>
                      <Input
                        required
                        autoFocus
                        value={p.remark}
                        onChange={(e) => patch({ remark: e.target.value })}
                        placeholder="Frankfurt · {USERNAME}"
                      />
                    </label>
                    <div className="space-y-1.5">
                      <span className="block text-xs font-medium text-[#FDFDFD]/85">
                        {fa ? "اینباند متصل" : "Target Inbound"}
                      </span>
                      <AppSelect
                        value={ib?.id ?? ""}
                        placeholder={fa ? "انتخاب اینباند" : "Choose Inbound"}
                        options={inbounds.map((i) => ({
                          value: i.id,
                          label: `${i.tag} · ${i.protocol.toUpperCase()} · ${i.port}`,
                        }))}
                        onValueChange={(v) => setHost({ ...host, inbound_id: v })}
                      />
                    </div>
                  </div>

                  <div className="flex flex-wrap gap-1.5 items-center">
                    <span className="text-[11px] text-[#FDFDFD]/60">
                      {fa ? "متغیرهای عنوان:" : "Remark variables:"}
                    </span>
                    {REMARK_TOKENS.map((tok) => (
                      <button
                        key={tok}
                        type="button"
                        onClick={() =>
                          patch({
                            remark: p.remark ? `${p.remark} ${tok}` : tok,
                          })
                        }
                        className="rounded-md bg-[#161616] hover:bg-[#007BB5] px-2 py-0.5 font-mono text-[11px] text-[#FDFDFD]/85 hover:text-[#FDFDFD] border border-[#6E6E6E]/30 transition-colors cursor-pointer"
                      >
                        {tok}
                      </button>
                    ))}
                  </div>

                  <div className="grid gap-3 sm:grid-cols-2 text-xs">
                    <label className="space-y-2">{fa?"گره سرویس":"Serving Node"}
                      <AppSelect value={host.legacy_node_id??p.node_id??"any"} disabled={!!host.legacy_node_id}
                        onValueChange={v=>patch({node_id:v==="any"?null:v})}
                        options={[{value:"any",label:fa?"هر گره مجاز":"Any Eligible Node"},...(nodes.data??[]).map(n=>({value:n.id,label:n.name}))]}/>
                    </label>
                    <label className="space-y-2">{fa?"شناسه میزبان فیزیکی":"Physical Host ID"}<Input dir="ltr" value={p.machine??""} onChange={e=>patch({machine:e.target.value})}/></label>
                    <label className="space-y-2">{fa?"شبکه بالادست":"Upstream Network"}<Input dir="ltr" value={p.uplink??""} onChange={e=>patch({uplink:e.target.value})}/></label>
                    <label className="space-y-2">{fa?"ارائه‌دهنده DNS":"DNS Provider"}<Input dir="ltr" value={p.dns_provider??""} onChange={e=>patch({dns_provider:e.target.value})}/></label>
                    <label className="space-y-2">{fa?"شناسه گواهی":"Certificate ID"}<Input dir="ltr" value={p.certificate??""} onChange={e=>patch({certificate:e.target.value})}/></label>
                    <label className="space-y-2">{fa?"انقضای گواهی به وقت UTC":"Certificate Expiry (UTC)"}
                      <Input dir="ltr" type="datetime-local" value={p.certificate_expires?new Date(p.certificate_expires*1000).toISOString().slice(0,16):""} onChange={e=>patch({certificate_expires:e.target.value?Math.floor(Date.parse(e.target.value+"Z")/1000):null})}/>
                      {p.certificate_expires&&p.certificate_expires*1000<Date.now()+604800000?<span className="text-[#F08700]">{fa?"اعتبار گواهی را بررسی کنید":"Check Certificate Expiry"}</span>:null}
                    </label>
                    <label className="space-y-2">{fa?"وابستگی‌های مشترک":"Shared Dependencies"}<Input dir="ltr" value={deps} placeholder="dns-a, ca-b" onChange={e=>setDeps(e.target.value)}/></label>
                  </div>
                  <div className="grid gap-3.5 sm:grid-cols-[1fr_8rem]">
                    <label className="space-y-1.5">
                      <span className="text-xs font-medium text-[#FDFDFD]/85">
                        {split
                          ? fa
                            ? "آدرس‌های آپلود (Upload IP یا دامنه، با ویرگول)"
                            : "Upload Addresses (IP Or Domain, Comma Separated)"
                          : worker
                            ? fa
                              ? "آدرس‌های Worker یا Clean IP کلودفلر (با ویرگول)"
                              : "Worker Hostnames Or Clean IPs (Comma Separated)"
                            : fa
                              ? "آدرس‌ها (دامنه یا IP، با ویرگول)"
                              : "Addresses (Domain Or IP, Comma Separated)"}
                      </span>
                      <Input
                        required
                        dir="ltr"
                        className="font-mono"
                        value={addresses}
                        onChange={(e) => setAddresses(e.target.value)}
                        placeholder={
                          worker
                            ? "edge.example.com, 104.16.132.229"
                            : "edge1.example.com, 192.0.2.1"
                        }
                      />
                    </label>
                    <label className="space-y-1.5">
                      <span className="text-xs font-medium text-[#FDFDFD]/85">
                        {fa ? "پورت عمومی" : "Public Port"}
                      </span>
                      <Input
                        type="number"
                        dir="ltr"
                        min={1}
                        max={65535}
                        className="font-mono"
                        value={p.port ?? ""}
                        onChange={(e) =>
                          patch({
                            port: e.target.value ? Number(e.target.value) : null,
                          })
                        }
                        placeholder={String(ib?.port ?? "")}
                      />
                    </label>
                  </div>

                  {split && (
                    <div className="rounded-xl border border-[#007BB5]/45 bg-[#161616] p-3.5 space-y-3">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-xs font-semibold text-[#FDFDFD]">
                          {fa ? "تنظیمات مسیر دانلود Split-IP (اختیاری)" : "Split-IP Download Overrides (Optional)"}
                        </span>
                        <Badge tone="blue">Split-IP</Badge>
                      </div>
                      <p className="text-[11px] text-[#FDFDFD]/65">
                        {fa
                          ? "در صورت خالی گذاشتن، آدرس، SNI و پورت دانلود به‌طور خودکار از تنظیمات اینباند Split-IP به ارث می‌رسد."
                          : "Leave blank to inherit Download IP, SNI, and port directly from the Split-IP inbound."}
                      </p>
                      <div className="grid gap-3 sm:grid-cols-[1fr_1fr_7rem]">
                        <label className="space-y-1">
                          <span className="text-[11px] text-[#FDFDFD]/80">
                            {fa ? "آدرس‌های دانلود" : "Download Addresses"}
                          </span>
                          <Input
                            dir="ltr"
                            className="font-mono"
                            value={downloadAddresses}
                            onChange={(e) => setDownloadAddresses(e.target.value)}
                            placeholder={inherited}
                          />
                        </label>
                        <label className="space-y-1">
                          <span className="text-[11px] text-[#FDFDFD]/80">
                            {fa ? "SNI دانلود" : "Download SNI"}
                          </span>
                          <Input
                            dir="ltr"
                            className="font-mono"
                            value={p.download_sni ?? ""}
                            onChange={(e) => patch({ download_sni: e.target.value })}
                            placeholder={inherited}
                          />
                        </label>
                        <label className="space-y-1">
                          <span className="text-[11px] text-[#FDFDFD]/80">
                            {fa ? "پورت دانلود" : "Download Port"}
                          </span>
                          <Input
                            type="number"
                            dir="ltr"
                            min={1}
                            max={65535}
                            className="font-mono"
                            value={p.download_port ?? ""}
                            onChange={(e) =>
                              patch({
                                download_port: e.target.value
                                  ? Number(e.target.value)
                                  : null,
                              })
                            }
                            placeholder={String(p.port ?? ib?.port ?? "")}
                          />
                        </label>
                      </div>
                    </div>
                  )}

                  {worker && (
                    <div className="rounded-xl border border-[#6E6E6E]/30 bg-[#161616] px-3.5 py-2.5 text-xs text-[#FDFDFD]/75">
                      {fa
                        ? "برای Worker-WS می‌توانید Clean IP کلودفلر را در «آدرس‌ها» بگذارید و دامنهٔ Worker را در تب امنیت به‌عنوان SNI و HTTP Host تنظیم کنید."
                        : "For Worker-WS, enter Cloudflare Clean IPs in Addresses and set your Worker hostname as SNI and HTTP Host in Security & Transport."}
                    </div>
                  )}

                  <div className="rounded-xl border border-[#6E6E6E]/25 bg-[#161616] p-3.5 space-y-2">
                    <div className="flex items-center justify-between text-xs">
                      <span className="font-medium text-[#FDFDFD]">
                        {fa ? "پیش‌نمایش مقصد مؤثر" : "Effective Destination Preview"}
                      </span>
                      {ib && (
                        <div className="flex items-center gap-1.5">
                          <Badge tone="blue">{ib.protocol.toUpperCase()}</Badge>
                          <Badge tone="grey">{transport.toUpperCase()}</Badge>
                        </div>
                      )}
                    </div>
                    {splitValues(addresses).length === 0 ? (
                      <div className="text-xs text-[#FDFDFD]/55">
                        {fa ? "حداقل یک دامنه یا IP وارد کنید." : "Enter at least one domain or IP."}
                      </div>
                    ) : (
                      <div className="space-y-1">
                        {splitValues(addresses).map((a) => (
                          <div key={a} dir="ltr" className="font-mono text-xs text-[#FDFDFD]/90 break-all">
                            {a.includes(":") ? `[${a}]` : a}:{p.port ?? ib?.port ?? "—"}
                            {p.path}
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                </>
              )}

              {tab === "security" && (
                <div className="space-y-4">
                  {reality && (
                    <div className="rounded-lg bg-[#161616] border border-[#6E6E6E]/30 px-3.5 py-2.5 text-xs text-[#FDFDFD]/80">
                      {fa
                        ? "این اینباند از REALITY استفاده می‌کند؛ نوع امنیت و Allow Insecure از اینباند به ارث می‌رسد."
                        : "This inbound uses REALITY; security mode and Allow Insecure remain inherited from the inbound."}
                    </div>
                  )}
                  <div className="grid gap-3.5 sm:grid-cols-2">
                    <div className="space-y-1.5">
                      <span className="block text-xs font-medium text-[#FDFDFD]/85">
                        {fa ? "امنیت (Security)" : "Security Mode"}
                      </span>
                      <AppSelect
                        disabled={reality || split}
                        value={reality || split ? "inherit" : p.security || "inherit"}
                        options={[
                          { value: "inherit", label: inherited },
                          { value: "tls", label: "TLS" },
                          { value: "none", label: fa ? "بدون TLS" : "None" },
                        ]}
                        onValueChange={(v) =>
                          patch({ security: v === "inherit" ? "" : v })
                        }
                      />
                    </div>
                    <label className="space-y-1.5">
                      <span className="text-xs font-medium text-[#FDFDFD]/85">
                        {fa ? "اثر انگشت uTLS (Fingerprint)" : "uTLS Fingerprint"}
                      </span>
                      <Input
                        dir="ltr"
                        className="font-mono"
                        value={p.fingerprint}
                        onChange={(e) => patch({ fingerprint: e.target.value })}
                        placeholder={inherited}
                      />
                    </label>
                    <label className="space-y-1.5">
                      <span className="text-xs font-medium text-[#FDFDFD]/85">
                        SNI ({fa ? "با ویرگول" : "Comma Separated"})
                      </span>
                      <Input
                        dir="ltr"
                        className="font-mono"
                        value={sni}
                        onChange={(e) => setSni(e.target.value)}
                        placeholder={inherited}
                      />
                    </label>
                    <label className="space-y-1.5">
                      <span className="text-xs font-medium text-[#FDFDFD]/85">
                        HTTP Host ({fa ? "با ویرگول" : "Comma Separated"})
                      </span>
                      <Input
                        dir="ltr"
                        className="font-mono"
                        disabled={p.use_sni_as_host}
                        value={headers}
                        onChange={(e) => setHeaders(e.target.value)}
                        placeholder={inherited}
                      />
                    </label>
                    <label className="space-y-1.5">
                      <span className="text-xs font-medium text-[#FDFDFD]/85">
                        {fa ? "مسیر (Path)" : "Transport Path"}
                      </span>
                      <Input
                        dir="ltr"
                        className="font-mono"
                        value={p.path}
                        onChange={(e) => patch({ path: e.target.value })}
                        placeholder="/"
                      />
                    </label>
                    <label className="space-y-1.5">
                      <span className="text-xs font-medium text-[#FDFDFD]/85">
                        gRPC Service Name
                      </span>
                      <Input
                        dir="ltr"
                        className="font-mono"
                        value={p.service_name}
                        onChange={(e) => patch({ service_name: e.target.value })}
                        placeholder={inherited}
                      />
                    </label>
                  </div>

                  <div className="grid gap-3.5 sm:grid-cols-2">
                    <div className="space-y-1.5">
                      <span className="block text-xs font-medium text-[#FDFDFD]/85">
                        XHTTP Mode
                      </span>
                      <AppSelect
                        value={xhttpMode || "inherit"}
                        options={[
                          { value: "inherit", label: inherited },
                          { value: "auto", label: "Auto" },
                          { value: "packet-up", label: "Packet Up" },
                          { value: "stream-up", label: "Stream Up" },
                          { value: "stream-one", label: "Stream One" },
                        ].filter((o) => !split || ["inherit", "stream-up", "packet-up"].includes(o.value))}
                        onValueChange={(v) =>
                          patch({ xhttp_mode: v === "inherit" ? "" : v })
                        }
                      />
                    </div>
                    <div className="space-y-1.5">
                      <span className="block text-xs font-medium text-[#FDFDFD]/85">
                        ALPN
                      </span>
                      <div className="flex gap-1.5 pt-1">
                        {["h2", "h3", "http/1.1"].map((v) => (
                          <Button
                            type="button"
                            key={v}
                            size="sm"
                            variant={p.alpn.includes(v) ? "primary" : "secondary"}
                            onClick={() =>
                              patch({
                                alpn: p.alpn.includes(v)
                                  ? p.alpn.filter((a) => a !== v)
                                  : [...p.alpn, v],
                              })
                            }
                          >
                            {v}
                          </Button>
                        ))}
                      </div>
                    </div>
                  </div>

                  <div className="grid gap-3 sm:grid-cols-2 rounded-xl bg-[#161616] p-3.5 border border-[#6E6E6E]/25">
                    <label className="flex items-center justify-between gap-3 text-xs cursor-pointer">
                      <span>{fa ? "استفاده از SNI به‌عنوان HTTP Host" : "Use SNI As HTTP Host"}</span>
                      <Switch
                        size="sm"
                        checked={p.use_sni_as_host}
                        onCheckedChange={(v) => patch({ use_sni_as_host: v })}
                      />
                    </label>
                    <label className="flex items-center justify-between gap-3 text-xs cursor-pointer">
                      <span>{fa ? "اجازه گواهی نامعتبر (Allow Insecure)" : "Allow Insecure TLS"}</span>
                      <Switch
                        size="sm"
                        disabled={reality || split}
                        checked={Boolean(p.allow_insecure) && !reality && !split}
                        onCheckedChange={(v) => patch({ allow_insecure: v })}
                      />
                    </label>
                  </div>

                  <label className="block space-y-1.5">
                    <span className="text-xs font-medium text-[#FDFDFD]/85">
                      {fa ? "تنظیمات اضافی XHTTP (JSON Extra)" : "XHTTP Extra JSON"}
                    </span>
                    <textarea
                      dir="ltr"
                      rows={3}
                      value={p.extra ?? ""}
                      onChange={(e) => {
                        patch({ extra: e.target.value });
                        validateExtra(e.target.value);
                      }}
                      placeholder='{"scMaxEachPostBytes": 1000000}'
                      className="w-full rounded-lg border border-[#6E6E6E]/40 bg-[#161616] px-3 py-2 text-xs font-mono text-[#FDFDFD] placeholder:text-[#6E6E6E] focus:border-[#007BB5] focus:outline-none focus:ring-2 focus:ring-[#007BB5]/30"
                    />
                    {extraError && <span className="text-xs text-[#F08700]">{extraError}</span>}
                  </label>

                  <div className="rounded-xl bg-[#161616] p-3.5 border border-[#6E6E6E]/25 space-y-3">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div>
                        <div className="text-xs font-semibold text-[#FDFDFD]">
                          {fa ? "تلفیق اتصال (Mux / Multiplex)" : "Connection Multiplexing (Mux)"}
                        </div>
                        <div className="text-[11px] text-[#FDFDFD]/60 mt-0.5">
                          {split
                            ? fa ? "تنظیمات XMUX هر مسیر را در اینباند ویرایش کنید." : "Configure XMUX for each direction in Inbounds."
                            : fa
                            ? "در Xray JSON، Sing-Box (بدون flow) و پارامتر xmux برای XHTTP اعمال می‌شود."
                            : "Applied in Xray JSON, Sing-Box (when no flow), and XHTTP xmux extra."}
                        </div>
                      </div>
                      <Switch
                        size="sm"
                        disabled={split}
                        checked={!split && Boolean(p.mux_enabled)}
                        onCheckedChange={(v) =>
                          patch({
                            mux_enabled: v,
                            mux_concurrency: v ? (p.mux_concurrency ?? 8) : null,
                          })
                        }
                      />
                    </div>
                    {!split && p.mux_enabled && (
                      <label className="block max-w-44 space-y-1">
                        <span className="text-[11px] text-[#FDFDFD]/80">
                          {fa ? "هم‌زمانی Mux (۱ تا ۱۲۸)" : "Mux Concurrency (1–128)"}
                        </span>
                        <Input
                          dir="ltr"
                          type="number"
                          min={1}
                          max={128}
                          className="font-mono"
                          value={p.mux_concurrency ?? ""}
                          onChange={(e) =>
                            patch({
                              mux_concurrency: e.target.value
                                ? Number(e.target.value)
                                : null,
                            })
                          }
                          placeholder="8"
                        />
                      </label>
                    )}

                    <div className="border-t border-[#6E6E6E]/20 pt-3 space-y-2.5">
                      <div className="text-xs font-semibold text-[#FDFDFD]">
                        {fa ? "قطعه‌بندی TLS Fragment (اختیاری)" : "TLS Fragment Override (Optional)"}
                      </div>
                      <div className="grid gap-3 sm:grid-cols-3">
                        <div className="space-y-1">
                          <span className="block text-[11px] text-[#FDFDFD]/80">
                            Packets
                          </span>
                          <AppSelect
                            value={p.fragment_packets || "none"}
                            onValueChange={(v) => {
                              const next = v === "none" ? "" : v;
                              patch({ fragment_packets: next });
                              validateFragmentFields(
                                next,
                                p.fragment_length ?? "",
                                p.fragment_interval ?? "",
                              );
                            }}
                            options={[
                              { value: "none", label: fa ? "غیرفعال" : "Disabled" },
                              { value: "tlshello", label: "tlshello" },
                              { value: "1-1", label: "1-1" },
                              { value: "1-2", label: "1-2" },
                              { value: "1-3", label: "1-3" },
                              { value: "1-5", label: "1-5" },
                            ]}
                          />
                        </div>
                        <label className="space-y-1">
                          <span className="text-[11px] text-[#FDFDFD]/80">
                            Length (bytes)
                          </span>
                          <Input
                            dir="ltr"
                            className="font-mono"
                            value={p.fragment_length ?? ""}
                            onChange={(e) => {
                              patch({ fragment_length: e.target.value });
                              validateFragmentFields(
                                p.fragment_packets ?? "",
                                e.target.value,
                                p.fragment_interval ?? "",
                              );
                            }}
                            placeholder="100-200"
                          />
                        </label>
                        <label className="space-y-1">
                          <span className="text-[11px] text-[#FDFDFD]/80">
                            Interval (ms)
                          </span>
                          <Input
                            dir="ltr"
                            className="font-mono"
                            value={p.fragment_interval ?? ""}
                            onChange={(e) => {
                              patch({ fragment_interval: e.target.value });
                              validateFragmentFields(
                                p.fragment_packets ?? "",
                                p.fragment_length ?? "",
                                e.target.value,
                              );
                            }}
                            placeholder="10-20"
                          />
                        </label>
                      </div>
                      {fragError && (
                        <span className="block text-xs text-[#F08700]">{fragError}</span>
                      )}
                    </div>
                  </div>
                </div>
              )}

              {tab === "status" && (
                <div className="space-y-4">
                  <div className="rounded-xl bg-[#161616] p-4 border border-[#6E6E6E]/25 space-y-3">
                    <label className="flex items-center justify-between gap-3 cursor-pointer">
                      <div>
                        <div className="text-xs font-semibold text-[#FDFDFD]">
                          {fa ? "انتشار در لینک اشتراک" : "Publish In Subscriptions"}
                        </div>
                        <div className="text-[11px] text-[#FDFDFD]/60 mt-0.5">
                          {fa
                            ? "هاست غیرفعال در اشتراک منتشر نمی‌شود و آدرس اصلی نود را افشا نمی‌کند."
                            : "Disabled hosts stay hidden without falling back to the raw node IP."}
                        </div>
                      </div>
                      <Switch
                        checked={!p.disabled}
                        onCheckedChange={(v) => patch({ disabled: !v })}
                      />
                    </label>

                    {initial.legacy_node_id && (
                      <label className="flex items-center justify-between gap-3 pt-3 border-t border-[#6E6E6E]/20 cursor-pointer">
                        <div>
                          <div className="text-xs font-semibold text-[#F08700]">
                            {fa ? "محدودیت نود قدیمی" : "Legacy Node Restriction"}
                          </div>
                          <div className="text-[11px] text-[#FDFDFD]/65 mt-0.5">
                            {fa
                              ? "با خاموش کردن، این هاست روی همهٔ نودهای مجاز اینباند منتشر می‌شود."
                              : "Disable to publish across all eligible nodes for this inbound."}
                          </div>
                        </div>
                        <Switch
                          checked={Boolean(host.legacy_node_id)}
                          onCheckedChange={(v) =>
                            setHost({
                              ...host,
                              legacy_node_id: v ? initial.legacy_node_id : null,
                            })
                          }
                        />
                      </label>
                    )}
                  </div>

                  <div className="rounded-xl bg-[#161616] p-4 border border-[#6E6E6E]/25 space-y-3">
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-semibold text-[#FDFDFD]">
                        {fa ? "وضعیت‌های مجاز کاربر" : "Allowed User Statuses"}
                      </span>
                      <Badge tone="grey">
                        {p.statuses.length
                          ? `${p.statuses.length}`
                          : fa
                            ? "همه وضعیت‌های فعال"
                            : "All Active"}
                      </Badge>
                    </div>
                    <div className="grid sm:grid-cols-2 gap-2.5">
                      {STATUS_OPTIONS.map(([id, faName, en]) => (
                        <label
                          key={id}
                          className="flex items-center justify-between rounded-lg bg-[#242424] px-3 py-2 text-xs cursor-pointer"
                        >
                          <span>{fa ? faName : en}</span>
                          <Switch
                            size="sm"
                            checked={p.statuses.includes(id)}
                            onCheckedChange={(v) =>
                              patch({
                                statuses: v
                                  ? [...p.statuses, id]
                                  : p.statuses.filter((s) => s !== id),
                              })
                            }
                          />
                        </label>
                      ))}
                    </div>
                    <p className="text-[11px] text-[#FDFDFD]/60 leading-relaxed">
                      {fa
                        ? "اگر وضعیت «منقضی»، «پایان حجم» یا «غیرفعال» انتخاب شود، فقط همین هاست به‌عنوان اعلان تمدید برای کاربران آن وضعیت منتشر می‌شود و تونل‌های فعال افشا نمی‌شوند."
                        : "Selecting Expired, Limited, or Disabled publishes this host as a status notice for matching users without exposing active tunnels."}
                    </p>
                  </div>
                </div>
              )}
            </div>

            {error && (
              <div className="px-5 pb-2">
                <InlineAlert message={error} />
              </div>
            )}

            <div className="flex items-center justify-between gap-2 px-5 py-3.5 border-t border-[#6E6E6E]/25 bg-[#161616]">
              <Button type="button" variant="ghost" disabled={busy} onClick={close}>
                {fa ? "انصراف" : "Cancel"}
              </Button>
              <Button
                disabled={
                  busy ||
                  !ib ||
                  !p.remark.trim() ||
                  !splitValues(addresses).length ||
                  Boolean(extraError) ||
                  Boolean(fragError)
                }
              >
                {fa ? "ذخیره هاست" : "Save Host"}
              </Button>
            </div>
          </motion.form>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

const PREVIEW_FORMATS = [
  { value: "raw", label: "Raw URIs" },
  { value: "base64", label: "Base64" },
  { value: "xray", label: "Xray JSON" },
  { value: "singbox", label: "Sing-Box JSON" },
  { value: "clash", label: "Clash YAML" },
  { value: "zurvan", label: "Zurvan TOML" },
] as const;

function HostPreviewDrawer({
  open,
  onOpenChange,
  fa,
}: {
  open: boolean;
  onOpenChange: (v: boolean) => void;
  fa: boolean;
}) {
  const usersQuery = useQuery({
    queryKey: ["users"],
    queryFn: opsApi.listUsers,
    enabled: open,
  });
  const [userId, setUserId] = useState("");
  const [format, setFormat] = useState("raw");
  const effectiveId = userId || usersQuery.data?.[0]?.id || "";
  const preview = useQuery<HostPreviewResponse>({
    queryKey: ["host-preview", effectiveId, format],
    queryFn: () => previewHost(effectiveId, format),
    enabled: open && Boolean(effectiveId),
  });

  return (
    <Drawer.Root open={open} onOpenChange={onOpenChange} direction="right">
      <Drawer.Portal>
        <Drawer.Overlay className="fixed inset-0 bg-black/70 z-40" />
        <Drawer.Content className="fixed top-0 bottom-0 end-0 w-full max-w-2xl bg-[#242424] border-s border-[#6E6E6E]/35 p-5 z-50 flex flex-col gap-4 overflow-y-auto overflow-x-hidden text-[#FDFDFD] box-border">
          <div className="flex items-center justify-between gap-2 border-b border-[#6E6E6E]/25 pb-3">
            <div className="min-w-0">
              <Drawer.Title className="text-base font-semibold break-words">
                {fa ? "دیباگر چندفرمتی پیش‌نمایش اشتراک" : "Multi-Format Subscription Debugger"}
              </Drawer.Title>
              <p className="text-xs text-[#FDFDFD]/65 mt-0.5 break-words">
                {fa
                  ? "دقیقاً با همان موتور تولید اشتراک اجرا می‌شود؛ هدرها، خروجی نهایی و علت حذف هاست‌ها را ببینید."
                  : "Runs through the real subscription renderer showing HTTP headers, final payload, and excluded hosts."}
              </p>
            </div>
            <Button size="icon" variant="ghost" onClick={() => onOpenChange(false)}>
              <X size={18} />
            </Button>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-[1fr_10.5rem_auto] items-center gap-2">
            <AppSelect
              value={effectiveId}
              onValueChange={setUserId}
              placeholder={fa ? "انتخاب کاربر" : "Select Client"}
              options={(usersQuery.data ?? []).map((u) => ({
                value: u.id,
                label: `${u.username} (${u.status})`,
              }))}
            />
            <AppSelect
              value={format}
              onValueChange={setFormat}
              options={PREVIEW_FORMATS.map((f) => ({
                value: f.value,
                label: f.label,
              }))}
            />
            <Button
              size="icon"
              variant="secondary"
              disabled={!effectiveId || preview.isFetching}
              onClick={() => void preview.refetch()}
              title={fa ? "بروزرسانی" : "Refresh"}
            >
              <RefreshCw size={15} className={preview.isFetching ? "animate-spin" : ""} />
            </Button>
          </div>

          <InlineAlert message={preview.error?.message ?? usersQuery.error?.message ?? null} />

          {preview.data?.formats && <CoverageList rows={preview.data.formats}/>}
          {preview.data && (
            <div className="space-y-4 text-xs">
              <div className="flex flex-wrap items-center gap-2 rounded-xl bg-[#161616] p-3 border border-[#6E6E6E]/25">
                <span className="font-semibold text-sm">{preview.data.username}</span>
                <Badge
                  tone={
                    preview.data.effective_status === "active"
                      ? "blue"
                      : preview.data.effective_status === "on_hold"
                        ? "grey"
                        : "orange"
                  }
                >
                  {preview.data.effective_status}
                </Badge>
                <Badge tone="blue">{preview.data.selected_format.toUpperCase()}</Badge>
                <span className="ms-auto font-mono text-[#FDFDFD]/70">
                  {fa ? "منتشرشده" : "Published"}: {preview.data.published.length} ·{" "}
                  {fa ? "حذف‌شده" : "Excluded"}: {preview.data.excluded.length}
                </span>
              </div>

              <div className="rounded-xl bg-[#161616] p-3.5 border border-[#6E6E6E]/25 space-y-2">
                <h3 className="text-xs font-semibold text-[#FDFDFD]/85">
                  {fa ? "هدرهای پاسخ HTTP" : "HTTP Response Headers"}
                </h3>
                <div className="space-y-1.5 font-mono text-[11px]">
                  {Object.entries(preview.data.response_headers ?? {}).map(([k, v]) => (
                    <div
                      key={k}
                      dir="ltr"
                      className="flex flex-wrap items-baseline justify-between gap-2 rounded-md bg-[#242424] px-2.5 py-1.5"
                    >
                      <span className="text-[#007BB5] shrink-0">{k}</span>
                      <span className="text-[#FDFDFD]/85 break-all text-end">{v}</span>
                    </div>
                  ))}
                </div>
              </div>

              <div className="rounded-xl bg-[#161616] p-3.5 border border-[#6E6E6E]/25 space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <h3 className="text-xs font-semibold text-[#FDFDFD]/85">
                    {fa ? "خروجی رندرشده" : "Rendered Payload"} ({preview.data.content_type})
                  </h3>
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={!preview.data.rendered_payload}
                    onClick={async () => {
                      const ok = await copyToClipboard(preview.data.rendered_payload);
                      if (ok) {
                        toast.success(fa ? "خروجی کپی شد" : "Payload copied");
                      } else {
                        toast.error(fa ? "خطا در کپی" : "Copy failed");
                      }
                    }}
                  >
                    <Copy size={13} />
                    {fa ? "کپی" : "Copy"}
                  </Button>
                </div>
                {preview.data.rendered_payload ? (
                  <pre
                    dir="ltr"
                    className="max-h-72 overflow-auto rounded-lg bg-[#242424] border border-[#6E6E6E]/25 p-3 font-mono text-[11px] text-[#FDFDFD]/90 whitespace-pre-wrap break-all"
                  >
                    {preview.data.rendered_payload}
                  </pre>
                ) : (
                  <div className="rounded-lg bg-[#242424] p-3 text-[#FDFDFD]/60">
                    {fa
                      ? "هیچ مسیری با این فرمت سازگار نیست."
                      : "No active endpoints are compatible with this format."}
                  </div>
                )}
              </div>

              <div className="space-y-2">
                <h3 className="text-xs font-semibold uppercase tracking-wide text-[#FDFDFD]/75">
                  {fa ? "کانفیگ‌های منتشرشده" : "Published Endpoints"} ({preview.data.published.length})
                </h3>
                {preview.data.published.length === 0 ? (
                  <div className="rounded-xl bg-[#161616] p-4 text-[#FDFDFD]/60 text-center">
                    {fa
                      ? "هیچ مسیر فعالی برای این کاربر تولید نمی‌شود."
                      : "No active endpoints are published for this client."}
                  </div>
                ) : (
                  preview.data.published.map((item, idx) => (
                    <div
                      key={`${item.inbound_id}-${idx}`}
                      className="rounded-xl bg-[#161616] p-3 border border-[#6E6E6E]/25 space-y-2"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="font-semibold text-[#FDFDFD]">{item.remark}</span>
                        <div className="flex items-center gap-1.5">
                          <Badge tone="blue">{item.protocol.toUpperCase()}</Badge>
                          <Badge tone="grey">{item.inbound_tag}</Badge>
                        </div>
                      </div>
                      <div dir="ltr" className="font-mono text-[11px] text-[#FDFDFD]/75">
                        {item.address}:{item.port}
                      </div>
                      <CopyableField label="URI" value={item.uri} />
                    </div>
                  ))
                )}
              </div>

              <div className="space-y-2">
                <h3 className="text-xs font-semibold uppercase tracking-wide text-[#FDFDFD]/75">
                  {fa ? "هاست‌های حذف‌شده و علت" : "Excluded Hosts & Reasons"} ({preview.data.excluded.length})
                </h3>
                {preview.data.excluded.length === 0 ? (
                  <div className="rounded-xl bg-[#161616] p-3 text-[#FDFDFD]/60">
                    {fa ? "همهٔ هاست‌های کاتالوگ منتشر شدند." : "All catalog hosts were published."}
                  </div>
                ) : (
                  preview.data.excluded.map((item, idx) => (
                    <div
                      key={`${item.host_id ?? idx}`}
                      className="flex flex-wrap items-center justify-between gap-2 rounded-xl bg-[#161616] px-3.5 py-2.5 border border-[#6E6E6E]/25"
                    >
                      <div className="min-w-0">
                        <div className="font-medium text-[#FDFDFD] truncate">{item.remark}</div>
                        <div className="font-mono text-[11px] text-[#FDFDFD]/60">
                          {item.inbound_tag}
                        </div>
                      </div>
                      <Badge tone="orange">{exclusionReasonLabel(item.reason, fa)}</Badge>
                    </div>
                  ))
                )}
              </div>
            </div>
          )}
        </Drawer.Content>
      </Drawer.Portal>
    </Drawer.Root>
  );
}

export function HostsPage() {
  const { locale } = useI18n();
  const fa = locale === "fa";
  const navigate = useNavigate();
  const cache = useQueryClient();
  const catalog = useQuery(hostQuery);
  const ibs = useQuery({
    queryKey: ["inbounds"],
    queryFn: proxyApi.listInbounds,
  });
  const nodes = useQuery({ queryKey: ["nodes"], queryFn: opsApi.listNodes });
  const hosts = catalog.data?.hosts ?? [];
  const available = (ibs.data ?? []).filter(standard);
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState(
    () => new URLSearchParams(location.search).get("inbound") || "all",
  );
  const [status, setStatus] = useState("all");
  const [security, setSecurity] = useState("all");
  const [userStatus, setUserStatus] = useState("all");
  const [cards, setCards] = useState(
    () => localStorage.getItem("host-view") === "cards",
  );
  const [previewOpen, setPreviewOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [draft, setDraft] = useState<{ host: Host; source: Catalog } | null>(
    null,
  );
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [drag, setDrag] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);
  const [orderedHosts, setOrderedHosts] = useState<Host[]>([]);
  const latestOrderRef = useRef<Host[]>([]);

  useEffect(() => {
    setOrderedHosts(hosts);
    latestOrderRef.current = hosts;
  }, [catalog.data]);

  const inbound = (h: Host) => available.find((i) => i.id === h.inbound_id);
  const filtered = hosts.filter((h) => {
    const p = h.profile;
    return (
      (filter === "all" || filter === h.inbound_id) &&
      (status === "all" ||
        (status === "missing"
          ? !inbound(h)
          : status === (p.disabled ? "off" : "on"))) &&
      (security === "all" || (p.security || "inherit") === security) &&
      (userStatus === "all" || !p.statuses.length || p.statuses.includes(userStatus)) &&
      [p.remark, ...p.addresses, ...p.sni, ...p.http_hosts, inbound(h)?.tag]
        .join(" ")
        .toLowerCase()
        .includes(search.trim().toLowerCase())
    );
  });
  const sortable = filtered.length === hosts.length && !busy;
  const chosen = filtered.filter((h) => selected.includes(h.id));
  const activeCount = hosts.filter((h) => !h.profile.disabled && Boolean(inbound(h))).length;
  const missingCount = hosts.filter((h) => !inbound(h)).length;

  const [review,setReview]=useState<Catalog|null>(null);
  const save=async(next:Host[],source=catalog.data)=>{
    if(source&&!busy)setReview({...source,hosts:next});
  };
  const publish = async (next: Host[], source = catalog.data) => {
    if (!source || busy) return;
    setBusy(true);
    setError(null);
    try {
      const result = await apiFetch<Catalog>("/hosts", {
        method: "PUT",
        body: JSON.stringify({ ...source, hosts: next }),
      });
      cache.setQueryData(hostQuery.queryKey, result);
      await cache.invalidateQueries({queryKey:["host-preview"]});
      setDraft(null);
      setSelected([]);
      toast.success(fa ? "تغییرات هاست ذخیره شد" : "Host catalog saved");
    } catch (err) {
      setError(String(err));
      await catalog.refetch();
      throw err;
    } finally {
      setBusy(false);
    }
  };

  const start = (h: Host) => {
    if (catalog.data) {
      setError(null);
      setDraft({ host: h, source: catalog.data });
    }
  };

  const move = (id: string, to: number) => {
    const next = [...hosts];
    const from = hosts.findIndex((h) => h.id === id);
    if (!sortable || from < 0 || to < 0 || to >= hosts.length || from === to) return;
    next.splice(to, 0, ...next.splice(from, 1));
    void publish(next).catch(() => undefined);
  };

  const commitReorder = () => {
    const next = latestOrderRef.current;
    const same =
      next.length === hosts.length && next.every((h, idx) => h.id === hosts[idx]?.id);
    if (!sortable || same) return;
    void publish(next).catch(() => {
      setOrderedHosts(hosts);
      latestOrderRef.current = hosts;
    });
  };

  const toggle = (group: Host[], disabled: boolean) =>
    void save(
      hosts.map((h) =>
        group.includes(h) ? { ...h, profile: { ...h.profile, disabled } } : h,
      ),
    );

  const removeAction = (group: Host[]) => (
    <ConfirmAction
      disabled={busy}
      label={fa ? "حذف" : "Delete"}
      description={
        group.map((h) => h.profile.remark).join(" · ") +
        (fa
          ? " — با حذف آخرین هاست، این اینباند دیگر در خروجی اشتراک کاربران نمایش داده نمی‌شود."
          : " — Deleting the last host stops this inbound from appearing in user subscriptions.")
      }
      run={() => save(hosts.filter((h) => !group.includes(h)))}
    />
  );

  const issue = catalog.error || ibs.error;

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
            {fa ? "هاست‌های اشتراک" : "Subscription Hosts"}
          </h1>
          <p className="text-xs text-[#FDFDFD]/65 mt-0.5">
            {fa
              ? "مدیریت مستقل آدرس‌ها، پورت‌ها، امنیت TLS/Transport، اولویت و پیش‌نمایش خروجی اشتراک"
              : "Independent endpoints, multi-address pools, TLS/transport overrides, priority order, and live preview."}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            onClick={() => setPreviewOpen(true)}
          >
            <Eye size={15} />
            {fa ? "پیش‌نمایش کاربر" : "User Preview"}
          </Button>
          <Button
            size="sm"
            variant="secondary"
            disabled={busy || !available.length || !catalog.data}
            onClick={() => {
              const base = createHost(filter === "all" ? available[0]?.id ?? null : filter);
              start({
                ...base,
                profile: {
                  ...base.profile,
                  remark: fa
                    ? "⚠️ اشتراک {USERNAME} ({STATUS}) — تمدید کنید"
                    : "Notice · {USERNAME} ({STATUS}) · Renew",
                  addresses: ["127.0.0.1"],
                  statuses: ["expired", "limited", "disabled"],
                },
              });
            }}
          >
            <Shield size={15} />
            {fa ? "هاست پیام وضعیت" : "Status Notice Host"}
          </Button>
          <Button
            size="sm"
            disabled={busy || !available.length || !catalog.data}
            onClick={() =>
              start(createHost(filter === "all" ? available[0]?.id ?? null : filter))
            }
          >
            <Plus size={15} />
            {fa ? "افزودن هاست" : "Add Host"}
          </Button>
        </div>
      </header>

      <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "کل هاست‌ها" : "Total Hosts"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums mt-1">{hosts.length}</div>
        </Card>
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "منتشرشده" : "Active"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums text-[#007BB5] mt-1">
            {activeCount}
          </div>
        </Card>
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "اینباندهای در دسترس" : "Eligible Inbounds"}</div>
          <div className="text-xl font-semibold font-mono tabular-nums mt-1">{available.length}</div>
        </Card>
        <Card className="p-3.5 bg-[#161616]">
          <div className="text-[11px] text-[#FDFDFD]/60">{fa ? "اینباند مفقود" : "Missing Inbound"}</div>
          <div className={`text-xl font-semibold font-mono tabular-nums mt-1 ${missingCount > 0 ? "text-[#F08700]" : "text-[#FDFDFD]"}`}>
            {missingCount}
          </div>
        </Card>
      </div>

      {!draft && (
        <InlineAlert
          message={error ?? issue?.message ?? null}
          onDismiss={() => {
            setError(null);
            void catalog.refetch();
            void ibs.refetch();
          }}
        />
      )}

      <Card className="p-4 space-y-3">
        <div className="flex flex-wrap gap-3 items-center">
          <div className="relative flex-1 min-w-48">
            <Search size={15} className="pointer-events-none absolute start-3 top-1/2 -translate-y-1/2 text-[#6E6E6E]" />
            <Input
              className="ps-9 h-9 text-xs"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={
                fa ? "جست‌وجوی عنوان، آدرس، تگ یا SNI..." : "Search remark, address, tag, or SNI..."
              }
            />
          </div>
          <div className="flex items-center gap-1.5">
            <span className="font-mono text-xs text-[#FDFDFD]/70 me-1">
              {filtered.length} / {hosts.length}
            </span>
            <Button
              size="icon"
              variant="ghost"
              title={fa ? "تغییر نما" : "Toggle View"}
              onClick={() => {
                localStorage.setItem("host-view", cards ? "list" : "cards");
                setCards(!cards);
              }}
            >
              {cards ? <List size={17} /> : <LayoutGrid size={17} />}
            </Button>
          </div>
        </div>
        <div className="grid gap-2 grid-cols-2 lg:grid-cols-4">
          <AppSelect
            value={filter}
            onValueChange={setFilter}
            options={[
              { value: "all", label: fa ? "همه اینباندها" : "All Inbounds" },
              ...available.map((i) => ({ value: i.id, label: i.tag })),
            ]}
          />
          <AppSelect
            value={status}
            onValueChange={setStatus}
            options={[
              { value: "all", label: fa ? "همه وضعیت‌ها" : "All States" },
              { value: "on", label: fa ? "فعال" : "Published" },
              { value: "off", label: fa ? "غیرفعال" : "Disabled" },
              {
                value: "missing",
                label: fa ? "بدون اینباند معتبر" : "Missing Inbound",
              },
            ]}
          />
          <AppSelect
            value={security}
            onValueChange={setSecurity}
            options={[
              { value: "all", label: fa ? "همه تنظیمات امنیتی" : "All Security" },
              { value: "inherit", label: fa ? "ارث‌بری از اینباند" : "Inherited" },
              { value: "tls", label: "TLS" },
              { value: "none", label: fa ? "بدون TLS" : "None" },
            ]}
          />
          <AppSelect
            value={userStatus}
            onValueChange={setUserStatus}
            options={[
              { value: "all", label: fa ? "همه وضعیت‌های کاربر" : "All User Statuses" },
              ...STATUS_OPTIONS.map(([value, f, e]) => ({
                value,
                label: fa ? f : e,
              })),
            ]}
          />
        </div>
      </Card>

      <AnimatePresence>
        {filtered.length > 0 && (
          <motion.div
            initial={{ opacity: 0, y: -4 }}
            animate={{ opacity: 1, y: 0 }}
            className="flex flex-wrap items-center justify-between gap-3 rounded-xl bg-[#242424] border border-[#6E6E6E]/25 px-4 py-2.5 text-xs"
          >
            <label className="flex items-center gap-2 cursor-pointer">
              <Switch
                size="sm"
                checked={chosen.length === filtered.length && filtered.length > 0}
                onCheckedChange={(v) =>
                  setSelected(v ? filtered.map((h) => h.id) : [])
                }
              />
              <span>
                {fa ? "انتخاب همه" : "Select All"} ({chosen.length})
              </span>
            </label>
            {chosen.length > 0 ? (
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  size="sm"
                  variant="primary"
                  disabled={busy}
                  onClick={() => toggle(chosen, false)}
                >
                  {fa ? "فعال‌سازی گروهی" : "Enable Selected"}
                </Button>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={busy}
                  onClick={() => toggle(chosen, true)}
                >
                  {fa ? "غیرفعال‌سازی گروهی" : "Disable Selected"}
                </Button>
                {removeAction(chosen)}
              </div>
            ) : (
              <span className="flex items-center gap-1.5 text-[#FDFDFD]/65">
                <ArrowUpDown size={13} />
                {sortable
                  ? fa
                    ? "برای تغییر ترتیب، ردیف را بکشید یا از دکمه‌های بالا/پایین استفاده کنید."
                    : "Drag rows or use arrows to reorder priority."
                  : fa
                    ? "برای مرتب‌سازی فیلترها را پاک کنید."
                    : "Clear filters to reorder."}
              </span>
            )}
          </motion.div>
        )}
      </AnimatePresence>

      {(() => {
        const renderCard = (
          h: Host,
          index: number,
          gripProps?: { onPointerDown?: (e: React.PointerEvent<HTMLDivElement>) => void },
        ) => {
          const p = h.profile;
          const ib = inbound(h);
          const selectedNow = selected.includes(h.id);
          const hasFrag = Boolean(
            p.fragment_packets?.trim() ||
              p.fragment_length?.trim() ||
              p.fragment_interval?.trim(),
          );
          const isDropTarget = cards && dragOverId === h.id && drag !== h.id;
          return (
            <Card
              className={
                "p-4 h-full flex gap-4 hover-lift " +
                (cards
                  ? "flex-col"
                  : "flex-col xl:flex-row xl:items-center ") +
                (selectedNow || isDropTarget ? " border-[#007BB5]" : "")
              }
            >
              <div className="flex gap-3 items-start xl:items-center min-w-0 flex-1">
                <div
                  draggable={cards && sortable}
                  onPointerDown={gripProps?.onPointerDown}
                  onDragStart={(e) => {
                    e.dataTransfer.setData("text/plain", h.id);
                    setDrag(h.id);
                  }}
                  onDragEnd={() => {
                    setDrag(null);
                    setDragOverId(null);
                  }}
                  className={
                    "mt-0.5 xl:mt-0 touch-none select-none " +
                    (sortable ? "cursor-grab active:cursor-grabbing text-[#6E6E6E] hover:text-[#FDFDFD]" : "opacity-30")
                  }
                >
                  <GripVertical size={17} />
                </div>
                <Switch
                  size="sm"
                  aria-label={p.remark}
                  checked={selectedNow}
                  onCheckedChange={(v) =>
                    setSelected(
                      v
                        ? [...selected, h.id]
                        : selected.filter((id) => id !== h.id),
                    )
                  }
                />
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-semibold text-sm text-[#FDFDFD] break-words">
                      {p.remark}
                    </span>
                    {p.disabled || !ib?.is_enabled ? (
                      <Badge tone="orange">{fa ? "غیرفعال" : "Inactive"}</Badge>
                    ) : (
                      <Badge tone="blue">{fa ? "فعال" : "Active"}</Badge>
                    )}
                    {p.mux_enabled && (
                      <Badge tone="blue" className="font-mono">
                        <span dir="ltr">
                          Mux{p.mux_concurrency ? ` · ${p.mux_concurrency}` : ""}
                        </span>
                      </Badge>
                    )}
                    {hasFrag && (
                      <Badge tone="blue">Fragment</Badge>
                    )}
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5 text-xs text-[#FDFDFD]/70">
                    <span className="font-mono">
                      {ib?.tag ?? (fa ? "اینباند مفقود" : "Missing Inbound")}
                    </span>
                    {ib && <Badge tone="grey">{ib.protocol.toUpperCase()}</Badge>}
                    {p.xhttp_mode && <Badge tone="grey">{p.xhttp_mode}</Badge>}
                    {p.statuses.length > 0 && (
                      <Badge tone="grey">{p.statuses.join(", ")}</Badge>
                    )}
                    {h.legacy_node_id && (
                      <Badge tone="orange">
                        {nodes.data?.find((n) => n.id === h.legacy_node_id)?.name ??
                          (fa ? "نود حذف‌شده" : "Missing Node")}
                      </Badge>
                    )}
                  </div>
                </div>
              </div>

              <div className="flex-1 min-w-0 text-xs space-y-1 rounded-lg bg-[#161616] px-3 py-2 border border-[#6E6E6E]/20">
                <div dir="ltr" className="font-mono text-[#FDFDFD]/90 break-all">
                  {p.addresses.join(", ")}
                </div>
                <div className="flex flex-wrap gap-x-3 gap-y-1 text-[11px] font-mono text-[#FDFDFD]/65">
                  <span>
                    {fa ? "پورت" : "Port"}: {p.port ?? ib?.port ?? "—"}
                  </span>
                  <span>
                    {fa ? "امنیت" : "Sec"}:{" "}
                    {p.security ? p.security.toUpperCase() : fa ? "ارث‌بری" : "Inherit"}
                  </span>
                  {p.sni.length > 0 && <span>SNI: {p.sni[0]}</span>}
                  {p.allow_insecure && <span className="text-[#F08700]">Insecure</span>}
                </div>
              </div>

              <div className="flex flex-wrap gap-1 items-center">
                <Switch
                  aria-label={fa ? "انتشار" : "Publish"}
                  disabled={busy || !ib}
                  checked={!p.disabled}
                  onCheckedChange={(v) => toggle([h], !v)}
                />
                <Button
                  size="icon"
                  variant="ghost"
                  disabled={!sortable || index === 0}
                  title={fa ? "بالاتر" : "Move Up"}
                  onClick={() => move(h.id, index - 1)}
                >
                  <ChevronUp size={16} />
                </Button>
                <Button
                  size="icon"
                  variant="ghost"
                  disabled={!sortable || index === hosts.length - 1}
                  title={fa ? "پایین‌تر" : "Move Down"}
                  onClick={() => move(h.id, index + 1)}
                >
                  <ChevronDown size={16} />
                </Button>
                <Button
                  size="icon"
                  variant="ghost"
                  disabled={busy}
                  title={fa ? "تکثیر" : "Duplicate"}
                  onClick={() =>
                    start({
                      ...h,
                      id: hostId(),
                      legacy_node_id: null,
                      profile: {
                        ...p,
                        disabled: true,
                        remark: p.remark + (fa ? " · کپی" : " · Copy"),
                      },
                    })
                  }
                >
                  <Copy size={15} />
                </Button>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={busy}
                  onClick={() => start(h)}
                >
                  <Pencil size={13} />
                  {fa ? "ویرایش" : "Edit"}
                </Button>
                {removeAction([h])}
              </div>
            </Card>
          );
        };

        if (!cards && sortable) {
          return (
            <Reorder.Group
              axis="y"
              values={orderedHosts}
              onReorder={(next) => {
                setOrderedHosts(next);
                latestOrderRef.current = next;
              }}
              className="space-y-2.5 p-0 m-0"
            >
              {orderedHosts.map((h, index) => (
                <HostListReorderItem
                  key={h.id}
                  host={h}
                  sortable={sortable}
                  onDragFinished={commitReorder}
                >
                  {(gripProps) => renderCard(h, index, gripProps)}
                </HostListReorderItem>
              ))}
            </Reorder.Group>
          );
        }

        return (
          <div
            className={
              cards ? "grid gap-3 md:grid-cols-2 xl:grid-cols-3" : "space-y-2.5"
            }
          >
            {filtered.map((h, index) => (
              <motion.div
                layout="position"
                key={h.id}
                onDragOver={(e) => {
                  if (cards && sortable) {
                    e.preventDefault();
                    setDragOverId(h.id);
                  }
                }}
                onDragLeave={() => {
                  if (dragOverId === h.id) setDragOverId(null);
                }}
                onDrop={(e) => {
                  e.preventDefault();
                  setDragOverId(null);
                  if (drag) move(drag, index);
                  setDrag(null);
                }}
              >
                {renderCard(h, index)}
              </motion.div>
            ))}
          </div>
        );
      })()}

      {filtered.length === 0 && !issue && (
        <Card className="p-10 flex flex-col gap-3 items-center text-center">
          <div className="flex h-12 w-12 items-center justify-center rounded-xl bg-[#161616] text-[#007BB5]">
            <Globe size={24} />
          </div>
          <strong className="text-sm text-[#FDFDFD]">
            {catalog.isPending || ibs.isPending
              ? fa
                ? "در حال دریافت هاست‌ها…"
                : "Loading Hosts…"
              : hosts.length
                ? fa
                  ? "هاستی با این فیلتر پیدا نشد"
                  : "No Matching Hosts"
                : fa
                  ? "هنوز هاستی تعریف نشده است"
                  : "No Subscription Hosts Yet"}
          </strong>
          <p className="text-xs text-[#FDFDFD]/65 leading-6 max-w-md">
            {fa
              ? "هاست‌ها تنظیمات TLS، پورت و آدرس اشتراک را از اینباند ارث می‌برند یا بازنویسی می‌کنند. Worker و Split-IP در صفحه اینباندها تنظیم می‌شوند."
              : "Hosts inherit or override inbound TLS, port, and public addresses. Worker and Split-IP remain managed in Inbounds."}
          </p>
          <Button
            size="sm"
            variant="secondary"
            onClick={() => void navigate({ to: "/inbounds" })}
          >
            {fa ? "مدیریت اینباندها" : "Manage Inbounds"}
          </Button>
        </Card>
      )}

      {draft && (
        <HostEditorDialog
          initial={draft.host}
          inbounds={available}
          busy={busy}
          error={error}
          close={() => {
            setDraft(null);
            setError(null);
          }}
          save={(h) => {
            const list = draft.source.hosts;
            void save(
              list.some((old) => old.id === h.id)
                ? list.map((old) => (old.id === h.id ? h : old))
                : [...list, h],
              draft.source,
            );
          }}
        />
      )}

      {review&&<ReviewHosts catalog={review} close={()=>setReview(null)} completed={()=>{setReview(null);setDraft(null);setSelected([]);}} save={()=>publish(review.hosts,review)}/>}
      <HostPreviewDrawer open={previewOpen} onOpenChange={setPreviewOpen} fa={fa} />
    </motion.div>
  );
}
