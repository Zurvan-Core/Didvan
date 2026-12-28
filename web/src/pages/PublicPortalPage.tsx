import { useAutoAnimate } from "@formkit/auto-animate/react";
import NumberFlow from "@number-flow/react";
import { useQuery } from "@tanstack/react-query";
import {
  ArrowDownUp,
  Check,
  Clock,
  Copy,
  Download,
  ExternalLink,
  Globe2,
  Megaphone,
  MessageCircle,
  QrCode,
  RefreshCw,
  Search,
  Server,
  Shield,
  Smartphone,
  X,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { QRCodeSVG } from "qrcode.react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { Drawer } from "vaul";
import { useI18n } from "@/lib/i18n";
import { CountryFlag } from "@/components/ui/country-flag";
import { CopyableField } from "@/components/ui/origin-inputs";
import { Badge, Button, Card, InlineAlert, Input } from "@/components/ui/primitives";
import { getBasePath, proxyApi, type ShareUriItem } from "@/lib/api";
import {
  EASE_OUT,
  SPRING_RAIL,
  SPRING_TACTILE,
  STAGGER_CONTAINER,
  STAGGER_ITEM,
} from "@/lib/motion";
import { copyToClipboard, formatBytes, formatLabel } from "@/lib/utils";

type SubFormatKey = "auto" | "base64" | "clash" | "singbox" | "zurvan" | "raw" | "xray";
type PlatformKey = "all" | "ios" | "android" | "windows" | "macos" | "linux";

interface FormatOption {
  key: SubFormatKey;
  label: string;
  extension: string;
}

interface ClientAppItem {
  id: string;
  name: string;
  platforms: PlatformKey[];
  platformLabel: string;
  buildHref: (subUrl: string, username: string) => string;
}

const FORMAT_OPTIONS: FormatOption[] = [
  { key: "auto", label: "Auto", extension: "txt" },
  { key: "base64", label: "Base64", extension: "txt" },
  { key: "clash", label: "Clash", extension: "yaml" },
  { key: "singbox", label: "Sing-Box", extension: "json" },
  { key: "xray", label: "Xray Split-IP", extension: "json" },
  { key: "zurvan", label: "Zurvan", extension: "toml" },
  { key: "raw", label: "Raw", extension: "txt" },
];

const PLATFORM_OPTIONS: { key: PlatformKey; label: string }[] = [
  { key: "all", label: "All" },
  { key: "ios", label: "iOS" },
  { key: "android", label: "Android" },
  { key: "windows", label: "Windows" },
  { key: "macos", label: "macOS" },
  { key: "linux", label: "Linux" },
];

function encodeBase64UrlSafe(input: string): string {
  try {
    return btoa(unescape(encodeURIComponent(input)));
  } catch {
    return btoa(input);
  }
}

const CLIENT_APPS: ClientAppItem[] = [
  {
    id: "zurvan",
    name: "Zurvan Client",
    platforms: ["windows", "macos", "linux", "android", "ios"],
    platformLabel: "Cross-Platform",
    buildHref: (subUrl, profileName) =>
      `zurvan://import?url=${encodeURIComponent(`${subUrl}?format=zurvan`)}#${encodeURIComponent(profileName)}`,
  },
  {
    id: "hiddify",
    name: "Hiddify",
    platforms: ["ios", "android", "windows", "macos", "linux"],
    platformLabel: "iOS / Android / Desktop",
    buildHref: (subUrl, profileName) =>
      `hiddify://import/${subUrl}#${encodeURIComponent(profileName)}`,
  },
  {
    id: "singbox",
    name: "Sing-Box",
    platforms: ["ios", "android", "macos"],
    platformLabel: "iOS / Android / macOS",
    buildHref: (subUrl, profileName) =>
      `sing-box://import-remote-profile?url=${encodeURIComponent(`${subUrl}?format=singbox`)}#${encodeURIComponent(profileName)}`,
  },
  {
    id: "clash",
    name: "Clash Verge / Mihomo",
    platforms: ["windows", "macos", "linux", "android"],
    platformLabel: "Desktop / Android",
    buildHref: (subUrl, profileName) =>
      `clash://install-config?url=${encodeURIComponent(`${subUrl}?format=clash`)}&name=${encodeURIComponent(profileName)}`,
  },
  {
    id: "v2rayng",
    name: "v2rayNG",
    platforms: ["android"],
    platformLabel: "Android",
    buildHref: (subUrl, profileName) =>
      `v2rayng://install-config?url=${encodeURIComponent(subUrl)}&name=${encodeURIComponent(profileName)}`,
  },
  {
    id: "streisand",
    name: "Streisand",
    platforms: ["ios"],
    platformLabel: "iOS",
    buildHref: (subUrl, profileName) =>
      `streisand://import/${subUrl}#${encodeURIComponent(profileName)}`,
  },
  {
    id: "shadowrocket",
    name: "Shadowrocket",
    platforms: ["ios"],
    platformLabel: "iOS",
    buildHref: (subUrl, profileName) =>
      `shadowrocket://add/sub://${encodeBase64UrlSafe(subUrl)}?remark=${encodeURIComponent(profileName)}`,
  },
  {
    id: "happ",
    name: "Happ",
    platforms: ["ios", "android", "windows", "macos"],
    platformLabel: "iOS / Android / Desktop",
    buildHref: (subUrl, profileName) =>
      `happ://add/${subUrl}#${encodeURIComponent(profileName)}`,
  },
];

function applyResolverOverride(uri: string, customResolver: string): string {
  const clean = customResolver.trim();
  if (!clean || !uri.startsWith("dnst://")) return uri;
  const [withoutHash, hash] = uri.split("#");
  const [base, query] = withoutHash.split("?");
  const params = new URLSearchParams(query ?? "");
  params.set("resolvers", clean);
  return `${base}?${params.toString()}${hash ? `#${hash}` : ""}`;
}

function parseCountryFromTag(tag: string): string | null {
  const match = /^([A-Z]{2})\s*·/.exec(tag.trim());
  return match?.[1] ?? null;
}

function formatByteParts(bytes: number): { value: number; suffix: string } {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return { value: 0, suffix: " B" };
  }
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const raw = bytes / 1024 ** idx;
  return {
    value: Number(raw.toFixed(idx === 0 ? 0 : 1)),
    suffix: ` ${units[idx]}`,
  };
}

function computeExpiryInfo(expireAt: string | null, fa: boolean): {
  daysValue: number | null;
  label: string;
  expired: boolean;
} {
  if (!expireAt) {
    return { daysValue: null, label: fa ? "بدون انقضا" : "Never Expires", expired: false };
  }
  const target = new Date(expireAt).getTime();
  if (Number.isNaN(target)) {
    return { daysValue: null, label: expireAt, expired: false };
  }
  const diffMs = target - Date.now();
  if (diffMs <= 0) {
    return { daysValue: 0, label: fa ? "منقضی‌شده" : "Expired", expired: true };
  }
  const days = Math.ceil(diffMs / 86_400_000);
  return {
    daysValue: days,
    label: new Date(expireAt).toLocaleDateString(fa ? "fa-IR" : [], {
      year: "numeric",
      month: "short",
      day: "numeric",
    }),
    expired: false,
  };
}

function statusAlertMessage(status: string, fa: boolean): string | null {
  if (status === "active") return null;
  if (status === "expired") {
    return fa
      ? "این اشتراک منقضی شده است. برای تمدید با پشتیبانی تماس بگیرید."
      : "This subscription has expired. Contact your provider to renew access.";
  }
  if (status === "limited") {
    return fa
      ? "حجم ترافیک تمام شده است. اتصال تا زمان ریست یا ارتقا متوقف است."
      : "Traffic quota reached. Data transfer is paused until reset or upgrade.";
  }
  if (status === "on_hold") {
    return fa
      ? "اشتراک در انتظار شروع است و با اولین اتصال فعال می‌شود."
      : "Subscription is on hold and will activate automatically on first connection.";
  }
  return fa
    ? "این اشتراک در حال حاضر غیرفعال است. با پشتیبانی تماس بگیرید."
    : "This subscription is currently disabled. Contact your provider for assistance.";
}

function SubPageSkeleton() {
  return (
    <div className="min-h-[100dvh] bg-[#1D1D1D] didvan-grid-bg px-4 py-8 sm:py-10 flex justify-center">
      <div className="w-full max-w-5xl space-y-5">
        <div className="flex items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <div className="h-10 w-10 rounded-xl bg-[#242424] animate-pulse" />
            <div className="space-y-2">
              <div className="h-4 w-36 rounded bg-[#242424] animate-pulse" />
              <div className="h-3 w-48 rounded bg-[#242424] animate-pulse" />
            </div>
          </div>
          <div className="h-8 w-28 rounded-lg bg-[#242424] animate-pulse" />
        </div>
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
          <div className="lg:col-span-7 h-64 rounded-xl bg-[#242424] animate-pulse" />
          <div className="lg:col-span-5 h-64 rounded-xl bg-[#242424] animate-pulse" />
        </div>
        <div className="h-44 rounded-xl bg-[#242424] animate-pulse" />
        <div className="h-56 rounded-xl bg-[#242424] animate-pulse" />
      </div>
    </div>
  );
}

export function PublicPortalPage({ token }: { token: string }) {
  const { t, locale, setLocale } = useI18n();
  const fa = locale === "fa";
  const [selectedFormat, setSelectedFormat] = useState<SubFormatKey>("auto");
  const [selectedPlatform, setSelectedPlatform] = useState<PlatformKey>("all");
  const [protocolFilter, setProtocolFilter] = useState<string>("all");
  const [searchQuery, setSearchQuery] = useState("");
  const [customResolver, setCustomResolver] = useState("");
  const [copiedUriTag, setCopiedUriTag] = useState<string | null>(null);
  const [qrItem, setQrItem] = useState<ShareUriItem | null>(null);
  const [listRef] = useAutoAnimate();

  const { data, isLoading, error, refetch, isFetching } = useQuery({
    queryKey: ["public-portal", token],
    queryFn: () => proxyApi.publicPortal(token),
    enabled: token.trim().length > 0,
  });

  useEffect(() => {
    const title = data?.profile_title?.trim();
    if (title) {
      document.title = title;
    }
  }, [data?.profile_title]);

  const protocols = useMemo(() => {
    if (!data) return [];
    const unique = new Set(data.uris.map((u) => u.protocol.toLowerCase()));
    return Array.from(unique).sort();
  }, [data]);

  const filteredUris = useMemo(() => {
    if (!data) return [];
    const q = searchQuery.trim().toLowerCase();
    return data.uris.filter((item) => {
      if (protocolFilter !== "all" && item.protocol.toLowerCase() !== protocolFilter) {
        return false;
      }
      if (!q) return true;
      return (
        item.tag.toLowerCase().includes(q) ||
        item.protocol.toLowerCase().includes(q)
      );
    });
  }, [data, protocolFilter, searchQuery]);

  const splitCount = data?.uris.filter((u) => u.uri.includes("downloadSettings")).length ?? 0;
  const onlySplit = splitCount > 0 && splitCount === data?.uris.length;
  const visibleApps = CLIENT_APPS.filter((app) =>
    (selectedPlatform === "all" || app.platforms.includes(selectedPlatform)) &&
    (!onlySplit || app.id === "zurvan" || app.id === "v2rayng")
  );

  if (isLoading) {
    return <SubPageSkeleton />;
  }

  if (error || !data) {
    return (
      <div className="min-h-[100dvh] bg-[#1D1D1D] didvan-grid-bg flex items-center justify-center p-6">
        <motion.div
          initial={{ opacity: 0, y: 8, scale: 0.97 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          transition={{ duration: 0.22, ease: EASE_OUT }}
          className="w-full max-w-md space-y-4"
        >
          <div className="flex items-center gap-3">
            <div className="h-10 w-10 rounded-xl bg-[#242424] border border-[#6E6E6E]/25 flex items-center justify-center overflow-hidden">
              <img src={`${getBasePath()}/logo.png`} alt="Didvan" className="h-7 w-7 object-contain" />
            </div>
            <div>
              <div className="text-base font-semibold text-[#FDFDFD]">
                {fa ? "اشتراک دیدوان" : "Didvan Subscription"}
              </div>
              <div className="text-xs text-[#6E6E6E]">
                {fa ? "تأیید دسترسی ناموفق بود" : "Access Verification Failed"}
              </div>
            </div>
          </div>
          <InlineAlert
            message={
              fa
                ? "لینک اشتراک پیدا نشد، منقضی شده یا باطل شده است."
                : "Subscription link not found, expired, or revoked."
            }
          />
          <div className="flex justify-end gap-2">
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setLocale(fa ? "en" : "fa")}
            >
              {fa ? "EN" : "فارسی"}
            </Button>
            <Button
              size="sm"
              variant="secondary"
              onClick={() => {
                void refetch();
              }}
              disabled={isFetching}
            >
              <RefreshCw className="h-3.5 w-3.5" strokeWidth={1.75} />
              {fa ? "تلاش مجدد" : "Retry"}
            </Button>
          </div>
        </motion.div>
      </div>
    );
  }

  const activeFormatUrl =
    selectedFormat === "auto"
      ? data.sub_url
      : `${data.sub_url}?format=${encodeURIComponent(selectedFormat)}`;

  const usedParts = formatByteParts(data.traffic_used_bytes);
  const unlimited = data.traffic_limit_bytes <= 0;
  const remainingBytes = unlimited
    ? 0
    : Math.max(0, data.traffic_limit_bytes - data.traffic_used_bytes);
  const remainingParts = formatByteParts(remainingBytes);
  const usagePct = unlimited
    ? 0
    : Math.min((data.traffic_used_bytes / data.traffic_limit_bytes) * 100, 100);
  const expiryInfo = computeExpiryInfo(data.expire_at, fa);
  const hasDnsTunnel = data.uris.some((u) => u.uri.startsWith("dnst://"));
  const alertMsg = statusAlertMessage(data.status, fa);
  const statusTone = data.status === "active" ? "blue" : "orange";
  const barColor = data.status !== "active" || usagePct > 85 ? "#F08700" : "#007BB5";
  const brandTitle = data.profile_title?.trim() || (fa ? "اشتراک دیدوان" : "Didvan Subscription");
  const profileName = data.profile_title?.trim() || data.username;
  const supportUrl = data.support_url?.trim() || "";
  const webPageUrl = data.profile_web_page_url?.trim() || "";
  const announceText = data.announce?.trim() || "";
  const deviceLimit = data.device_limit ?? 0;
  const registeredDevices = data.registered_devices ?? 0;

  const copySubLink = async () => {
    const ok = await copyToClipboard(activeFormatUrl);
    if (ok) {
      toast.success(t("Copied Subscription URL"));
    } else {
      toast.error(t("Clipboard write failed"));
    }
  };

  const downloadProfile = () => {
    const opt = FORMAT_OPTIONS.find((f) => f.key === selectedFormat) ?? FORMAT_OPTIONS[0];
    const fmt = selectedFormat === "auto" ? "base64" : selectedFormat;
    const url = `${data.sub_url}?format=${encodeURIComponent(fmt)}`;
    const link = document.createElement("a");
    link.href = url;
    link.download = `${data.username}-${fmt}.${opt.extension}`;
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
  };

  const copyEndpointUri = async (item: ShareUriItem) => {
    const resolved = applyResolverOverride(item.uri, customResolver);
    const ok = await copyToClipboard(resolved);
    if (ok) {
      setCopiedUriTag(item.tag);
      toast.success(t("Copied {label}", { label: item.tag }));
      setTimeout(() => {
        setCopiedUriTag((prev) => (prev === item.tag ? null : prev));
      }, 1600);
    } else {
      toast.error(t("Clipboard write failed"));
    }
  };

  return (
    <div className="min-h-[100dvh] bg-[#1D1D1D] didvan-grid-bg px-4 py-7 sm:py-10 flex justify-center overflow-x-hidden">
      <motion.div
        variants={STAGGER_CONTAINER}
        initial="hidden"
        animate="show"
        className="w-full max-w-5xl space-y-5"
      >
        <motion.header
          variants={STAGGER_ITEM}
          className="flex flex-wrap items-center justify-between gap-4"
        >
          <div className="flex items-center gap-3 min-w-0">
            <div className="h-10 w-10 shrink-0 rounded-xl bg-[#242424] border border-[#6E6E6E]/25 flex items-center justify-center overflow-hidden">
              <img
                src={`${getBasePath()}/logo.png`}
                alt="Didvan"
                className="h-7 w-7 object-contain"
                onError={(e) => {
                  e.currentTarget.style.display = "none";
                }}
              />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2.5">
                <h1 className="text-lg sm:text-xl font-semibold tracking-tight text-[#FDFDFD] truncate">
                  {data.username}
                </h1>
                <Badge tone={statusTone}>{formatLabel(data.status)}</Badge>
              </div>
              <p className="text-xs text-[#6E6E6E] truncate">{brandTitle}</p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setLocale(fa ? "en" : "fa")}
            >
              {fa ? "EN" : "فارسی"}
            </Button>
            {webPageUrl && (
              <a
                href={webPageUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6E6E6E] hover:bg-[#7D7D7D] px-3 text-xs font-medium text-[#FDFDFD] transition-[background-color] duration-150"
              >
                <Globe2 className="h-3.5 w-3.5" strokeWidth={1.75} />
                {fa ? "وب‌سایت" : "Website"}
              </a>
            )}
            {supportUrl && (
              <a
                href={supportUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6E6E6E] hover:bg-[#7D7D7D] px-3 text-xs font-medium text-[#FDFDFD] transition-[background-color] duration-150"
              >
                <MessageCircle className="h-3.5 w-3.5" strokeWidth={1.75} />
                {fa ? "پشتیبانی" : "Support"}
              </a>
            )}
            <Button
              size="sm"
              variant="secondary"
              onClick={() => {
                void refetch();
              }}
              disabled={isFetching}
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${isFetching ? "animate-spin" : ""}`}
                strokeWidth={1.75}
              />
              {fa ? "بروزرسانی" : "Refresh"}
            </Button>
            <Button size="sm" variant="primary" onClick={copySubLink}>
              <Copy className="h-3.5 w-3.5" strokeWidth={1.75} />
              {fa ? "کپی لینک اشتراک" : "Copy Subscription Link"}
            </Button>
          </div>
        </motion.header>

        {announceText && (
          <motion.div variants={STAGGER_ITEM}>
            <div className="flex items-start gap-2.5 rounded-xl bg-[#242424] border border-[#007BB5] px-4 py-3 text-xs text-[#FDFDFD]">
              <Megaphone className="h-4 w-4 shrink-0 text-[#007BB5] mt-0.5" strokeWidth={1.75} />
              <p className="leading-relaxed break-words">{announceText}</p>
            </div>
          </motion.div>
        )}

        {alertMsg && (
          <motion.div variants={STAGGER_ITEM}>
            <InlineAlert message={alertMsg} />
          </motion.div>
        )}

        <motion.section
          variants={STAGGER_ITEM}
          className="grid grid-cols-1 lg:grid-cols-12 gap-4"
        >
          <Card className="lg:col-span-7 p-5 flex flex-col justify-between gap-5">
            <div className="flex items-center justify-between gap-3">
              <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
                <ArrowDownUp className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
                {fa ? "حجم ترافیک و وضعیت حساب" : "Traffic Quota & Account Status"}
              </div>
              <Badge tone={usagePct > 85 ? "orange" : "grey"} className="font-mono">
                {unlimited
                  ? fa
                    ? "نامحدود"
                    : "Unlimited"
                  : fa
                    ? `${usagePct.toFixed(1)}% مصرف‌شده`
                    : `${usagePct.toFixed(1)}% Used`}
              </Badge>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-3 gap-4 py-3 border-y border-[#6E6E6E]/25">
              <div>
                <div className="text-xs text-[#6E6E6E]">
                  {fa ? "مصرف‌شده" : "Used Traffic"}
                </div>
                <div dir="ltr" className="text-2xl font-semibold font-mono tabular-nums text-[#FDFDFD] mt-1 text-start">
                  <NumberFlow value={usedParts.value} suffix={usedParts.suffix} />
                </div>
              </div>
              <div>
                <div className="text-xs text-[#6E6E6E]">
                  {fa ? "باقی‌مانده" : "Remaining"}
                </div>
                <div dir="ltr" className="text-2xl font-semibold font-mono tabular-nums text-[#007BB5] mt-1 text-start">
                  {unlimited ? (
                    fa ? "نامحدود" : "Unlimited"
                  ) : (
                    <NumberFlow value={remainingParts.value} suffix={remainingParts.suffix} />
                  )}
                </div>
              </div>
              <div>
                <div className="text-xs text-[#6E6E6E]">
                  {fa ? "زمان باقی‌مانده" : "Time Remaining"}
                </div>
                <div
                  dir={expiryInfo.daysValue === null ? undefined : "ltr"}
                  className={`text-2xl font-semibold font-mono tabular-nums mt-1 text-start ${
                    expiryInfo.expired ? "text-[#F08700]" : "text-[#FDFDFD]"
                  }`}
                >
                  {expiryInfo.daysValue === null ? (
                    fa ? "نامحدود" : "Never"
                  ) : (
                    <NumberFlow
                      value={expiryInfo.daysValue}
                      suffix={
                        fa
                          ? " روز"
                          : expiryInfo.daysValue === 1
                            ? " Day"
                            : " Days"
                      }
                    />
                  )}
                </div>
              </div>
            </div>

            <div className="space-y-2">
              <div className="h-2.5 w-full rounded-full bg-[#161616] overflow-hidden border border-[#6E6E6E]/25">
                <motion.div
                  initial={{ scaleX: 0 }}
                  animate={{ scaleX: unlimited ? 0.08 : usagePct / 100 }}
                  transition={{ duration: 0.4, ease: EASE_OUT }}
                  className="h-full w-full origin-left rtl:origin-right rounded-full"
                  style={{ backgroundColor: barColor }}
                />
              </div>
              <div className="flex flex-wrap items-center justify-between gap-2 text-xs font-mono text-[#6E6E6E]">
                <span dir="ltr">
                  {fa ? "سقف: " : "Limit: "}
                  {unlimited
                    ? fa
                      ? "نامحدود"
                      : "Unlimited"
                    : formatBytes(data.traffic_limit_bytes)}
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <Clock className="h-3 w-3" strokeWidth={1.75} />
                  {expiryInfo.label}
                </span>
              </div>
            </div>

            <div className={`grid gap-2.5 text-xs font-mono ${deviceLimit > 0 ? "grid-cols-2 sm:grid-cols-4" : "grid-cols-2 sm:grid-cols-3"}`}>
              <div className="rounded-lg bg-[#161616] px-3 py-2.5 border border-[#6E6E6E]/20">
                <div className="text-[11px] text-[#6E6E6E]">
                  {fa ? "محدودیت IP" : "IP Limit"}
                </div>
                <div className="text-[#FDFDFD] mt-0.5">
                  {data.ip_limit > 0
                    ? fa
                      ? `${data.ip_limit} دستگاه`
                      : `${data.ip_limit} ${data.ip_limit === 1 ? "Device" : "Devices"}`
                    : fa
                      ? "نامحدود"
                      : "Unlimited"}
                </div>
              </div>
              {deviceLimit > 0 && (
                <div className="rounded-lg bg-[#161616] px-3 py-2.5 border border-[#007BB5]/45">
                  <div className="text-[11px] text-[#6E6E6E]">
                    {fa ? "دستگاه‌های HWID" : "Registered Devices"}
                  </div>
                  <div dir="ltr" className="text-[#007BB5] mt-0.5 text-start tabular-nums">
                    {registeredDevices} / {deviceLimit}
                  </div>
                </div>
              )}
              <div className="rounded-lg bg-[#161616] px-3 py-2.5 border border-[#6E6E6E]/20">
                <div className="text-[11px] text-[#6E6E6E]">
                  {fa ? "دوره ریست" : "Reset Cycle"}
                </div>
                <div className="text-[#FDFDFD] mt-0.5 truncate">
                  {formatLabel(data.reset_strategy || "none")}
                </div>
              </div>
              <div className="rounded-lg bg-[#161616] px-3 py-2.5 border border-[#6E6E6E]/20">
                <div className="text-[11px] text-[#6E6E6E]">
                  {fa ? "سرورها" : "Endpoints"}
                </div>
                <div className="text-[#FDFDFD] mt-0.5 tabular-nums">
                  <bdi dir="ltr">{data.uris.length} / {data.online_nodes}</bdi>{" "}
                  {fa ? "نود" : data.online_nodes === 1 ? "Node" : "Nodes"}
                </div>
              </div>
            </div>
          </Card>

          <Card className="lg:col-span-5 p-5 flex flex-col justify-between gap-4">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
                <QrCode className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
                {fa ? "اسکن سریع و فرمت" : "Quick Scan & Format"}
              </div>
              <Button size="sm" variant="secondary" onClick={downloadProfile}>
                <Download className="h-3.5 w-3.5" strokeWidth={1.75} />
                {fa ? "دانلود" : "Download"}
              </Button>
            </div>

            {splitCount > 0 && <p className="text-xs text-[#FDFDFD]/75">Split-IP · Xray JSON / Zurvan TOML</p>}
            <div className="flex flex-wrap gap-1 rounded-lg bg-[#161616] p-1 border border-[#6E6E6E]/25">
              {FORMAT_OPTIONS.filter((opt) => opt.key === "xray" ? splitCount > 0 : !onlySplit || !["singbox","clash"].includes(opt.key)).map((opt) => {
                const active = selectedFormat === opt.key;
                return (
                  <button
                    key={opt.key}
                    type="button"
                    onClick={() => setSelectedFormat(opt.key)}
                    className={`relative flex-1 min-w-[54px] whitespace-nowrap rounded-md px-2 py-1.5 text-xs font-medium transition-[color] duration-150 cursor-pointer border-0 bg-transparent ${
                      active ? "text-[#FDFDFD]" : "text-[#6E6E6E] hover:text-[#FDFDFD]"
                    }`}
                  >
                    {active && (
                      <motion.span
                        layoutId="sub-format-rail"
                        transition={SPRING_RAIL}
                        className="absolute inset-0 rounded-md bg-[#007BB5]"
                      />
                    )}
                    <span className="relative z-10">{opt.label}</span>
                  </button>
                );
              })}
            </div>

            <div className="flex justify-center rounded-xl bg-[#161616] p-4 border border-[#6E6E6E]/20">
              <AnimatePresence mode="wait" initial={false}>
                <motion.div
                  key={activeFormatUrl}
                  initial={{ opacity: 0, scale: 0.96 }}
                  animate={{ opacity: 1, scale: 1 }}
                  exit={{ opacity: 0, scale: 0.96 }}
                  transition={{ duration: 0.16, ease: EASE_OUT }}
                  className="rounded-lg bg-[#FDFDFD] p-3"
                >
                  <QRCodeSVG
                    value={activeFormatUrl}
                    size={164}
                    bgColor="#FDFDFD"
                    fgColor="#1D1D1D"
                  />
                </motion.div>
              </AnimatePresence>
            </div>

            <CopyableField
              label={
                fa
                  ? `لینک اشتراک (${FORMAT_OPTIONS.find((f) => f.key === selectedFormat)?.label ?? "Auto"})`
                  : `${FORMAT_OPTIONS.find((f) => f.key === selectedFormat)?.label ?? "Auto"} Subscription URL`
              }
              value={activeFormatUrl}
            />
          </Card>
        </motion.section>

        <motion.section variants={STAGGER_ITEM}>
          <Card className="p-5 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
                <Smartphone className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
                {fa ? "افزودن یک‌کلیک به کلاینت‌ها" : "One-Click Client Import"}
              </div>
              <div className="flex flex-wrap gap-1 rounded-lg bg-[#161616] p-1 border border-[#6E6E6E]/25">
                {PLATFORM_OPTIONS.map((plat) => {
                  const active = selectedPlatform === plat.key;
                  return (
                    <button
                      key={plat.key}
                      type="button"
                      onClick={() => setSelectedPlatform(plat.key)}
                      className={`relative rounded-md px-2.5 py-1 text-xs font-medium transition-[color] duration-150 cursor-pointer border-0 bg-transparent ${
                        active ? "text-[#FDFDFD]" : "text-[#6E6E6E] hover:text-[#FDFDFD]"
                      }`}
                    >
                      {active && (
                        <motion.span
                          layoutId="sub-platform-rail"
                          transition={SPRING_RAIL}
                          className="absolute inset-0 rounded-md bg-[#007BB5]"
                        />
                      )}
                      <span className="relative z-10">{plat.label}</span>
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2.5">
              {visibleApps.map((app) => (
                <motion.a
                  key={app.id}
                  href={app.buildHref(data.sub_url, profileName)}
                  whileTap={{ scale: 0.97 }}
                  transition={SPRING_TACTILE}
                  className="group flex items-center justify-between gap-3 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3.5 py-3 hover:border-[#007BB5] transition-[border-color] duration-150"
                >
                  <div className="min-w-0">
                    <div className="text-xs font-semibold text-[#FDFDFD] truncate">
                      {app.name}
                    </div>
                    <div className="text-[11px] text-[#6E6E6E] truncate mt-0.5">
                      {app.platformLabel}
                    </div>
                  </div>
                  <ExternalLink
                    className="h-3.5 w-3.5 shrink-0 text-[#6E6E6E] group-hover:text-[#007BB5] transition-[color] duration-150"
                    strokeWidth={1.75}
                  />
                </motion.a>
              ))}
            </div>
          </Card>
        </motion.section>

        <motion.section variants={STAGGER_ITEM}>
          <Card className="p-5 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-2 text-sm font-medium text-[#FDFDFD]">
                <Server className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
                {fa ? "کانفیگ‌ها و سرورها" : "Server Endpoints"}
                <Badge tone="grey" className="font-mono">
                  {filteredUris.length}
                </Badge>
              </div>
              <div className="relative w-full sm:w-64">
                <Search
                  className="h-3.5 w-3.5 text-[#6E6E6E] absolute start-3 top-1/2 -translate-y-1/2 pointer-events-none"
                  strokeWidth={1.75}
                />
                <Input
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder={fa ? "فیلتر بر اساس نام یا پروتکل..." : "Filter By Tag Or Protocol..."}
                  className="h-8 ps-8 text-xs"
                />
              </div>
            </div>

            {protocols.length > 1 && (
              <div className="flex flex-wrap items-center gap-1.5">
                <Button
                  size="sm"
                  variant={protocolFilter === "all" ? "primary" : "secondary"}
                  onClick={() => setProtocolFilter("all")}
                  className="h-7 px-2.5 text-xs"
                >
                  All Protocols
                </Button>
                {protocols.map((proto) => (
                  <Button
                    key={proto}
                    size="sm"
                    variant={protocolFilter === proto ? "primary" : "secondary"}
                    onClick={() => setProtocolFilter(proto)}
                    className="h-7 px-2.5 text-xs"
                  >
                    {formatLabel(proto)}
                  </Button>
                ))}
              </div>
            )}

            {hasDnsTunnel && (
              <div className="rounded-lg bg-[#161616] border border-[#6E6E6E]/25 p-3.5 space-y-2">
                <div className="flex items-center gap-2 text-xs font-medium text-[#FDFDFD]">
                  <Globe2 className="h-3.5 w-3.5 text-[#007BB5]" strokeWidth={1.75} />
                  Custom DNS Resolver Override (Optional)
                </div>
                <Input
                  value={customResolver}
                  onChange={(e) => setCustomResolver(e.target.value)}
                  placeholder="e.g. 8.8.8.8:53 or local ISP DNS IP:53"
                  className="font-mono text-xs h-9"
                />
              </div>
            )}

            {filteredUris.length === 0 ? (
              <div className="flex flex-col items-center justify-center rounded-lg bg-[#161616] border border-[#6E6E6E]/20 py-10 px-4 text-center space-y-1.5">
                <Shield className="h-5 w-5 text-[#6E6E6E]" strokeWidth={1.75} />
                <div className="text-xs font-medium text-[#FDFDFD]">
                  {deviceLimit > 0
                    ? fa
                      ? "محدودیت دستگاه (HWID) فعال است"
                      : "HWID Device Binding Active"
                    : fa
                      ? "کانفیگی یافت نشد"
                      : "No Matching Endpoints"}
                </div>
                <div className="text-xs text-[#FDFDFD]/65 max-w-md leading-relaxed">
                  {deviceLimit > 0
                    ? fa
                      ? `برای امنیت بیشتر، لینک‌های خام مخفی شده‌اند (${registeredDevices} از ${deviceLimit} دستگاه ثبت‌شده). لطفاً از دکمه‌های افزودن یک‌کلیک یا لینک اشتراک استفاده کنید.`
                      : `Raw endpoint URIs are hidden while HWID device binding is enabled (${registeredDevices}/${deviceLimit} registered). Use the one-click client import buttons or subscription link.`
                    : data.uris.length === 0
                      ? fa
                        ? "هنوز اینباند فعالی به این اشتراک اختصاص داده نشده است."
                        : "No active inbounds are assigned to this subscription yet."
                      : fa
                        ? "فیلتر جست‌وجو یا پروتکل را پاک کنید."
                        : "Clear your search or protocol filter to view all endpoints."}
                </div>
              </div>
            ) : (
              <div ref={listRef} className="space-y-2">
                {filteredUris.map((item) => {
                  const countryCode = parseCountryFromTag(item.tag);
                  const isCopied = copiedUriTag === item.tag;
                  return (
                    <div
                      key={`${item.tag}-${item.protocol}`}
                      className="flex items-center justify-between gap-3 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-3.5 py-2.5"
                    >
                      <div className="flex items-center gap-3 min-w-0">
                        <CountryFlag code={countryCode} size="sm" />
                        <div className="min-w-0">
                          <div className="text-xs font-medium text-[#FDFDFD] truncate">
                            {item.tag}
                          </div>
                          <div dir="ltr" className="text-[11px] font-mono text-[#6E6E6E] truncate mt-0.5 text-start">
                            {applyResolverOverride(item.uri, customResolver).slice(0, 64)}
                          </div>
                        </div>
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        <Badge tone="grey" className="hidden sm:inline-flex">
                          {formatLabel(item.protocol)}
                        </Badge>
                        <motion.button
                          type="button"
                          whileTap={{ scale: 0.92 }}
                          transition={SPRING_TACTILE}
                          onClick={() => {
                            void copyEndpointUri(item);
                          }}
                          className="h-8 w-8 rounded-lg bg-transparent text-[#FDFDFD]/75 hover:text-[#007BB5] hover:bg-[#242424] flex items-center justify-center cursor-pointer border-0 transition-[color,background-color] duration-150"
                          aria-label={`Copy ${item.tag}`}
                        >
                          {isCopied ? (
                            <Check className="h-4 w-4 text-[#007BB5]" strokeWidth={2} />
                          ) : (
                            <Copy className="h-4 w-4" strokeWidth={1.75} />
                          )}
                        </motion.button>
                        <motion.button
                          type="button"
                          whileTap={{ scale: 0.92 }}
                          transition={SPRING_TACTILE}
                          onClick={() => setQrItem(item)}
                          className="h-8 w-8 rounded-lg bg-transparent text-[#FDFDFD]/75 hover:text-[#007BB5] hover:bg-[#242424] flex items-center justify-center cursor-pointer border-0 transition-[color,background-color] duration-150"
                          aria-label={`Show QR For ${item.tag}`}
                        >
                          <QrCode className="h-4 w-4" strokeWidth={1.75} />
                        </motion.button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </Card>
        </motion.section>
      </motion.div>

      <Drawer.Root
        open={Boolean(qrItem)}
        onOpenChange={(open) => {
          if (!open) setQrItem(null);
        }}
      >
        <Drawer.Portal>
          <Drawer.Overlay className="fixed inset-0 z-[90] bg-black/70" />
          <Drawer.Content className="fixed inset-x-0 bottom-0 z-[100] mx-auto w-full max-w-lg rounded-t-2xl border-t border-x border-[#6E6E6E]/30 bg-[#242424] p-5 text-[#FDFDFD] focus:outline-none">
            <div className="mx-auto mb-4 h-1 w-10 rounded-full bg-[#6E6E6E]/50" />
            {qrItem && (
              <div className="space-y-4">
                <div className="flex items-center justify-between gap-3">
                  <div className="flex items-center gap-2.5 min-w-0">
                    <CountryFlag code={parseCountryFromTag(qrItem.tag)} size="sm" />
                    <div className="min-w-0">
                      <Drawer.Title className="text-sm font-semibold text-[#FDFDFD] truncate">
                        {qrItem.tag}
                      </Drawer.Title>
                      <Drawer.Description className="text-xs text-[#6E6E6E]">
                        {formatLabel(qrItem.protocol)} Endpoint Configuration
                      </Drawer.Description>
                    </div>
                  </div>
                  <motion.button
                    type="button"
                    whileTap={{ scale: 0.92 }}
                    transition={SPRING_TACTILE}
                    onClick={() => setQrItem(null)}
                    className="h-8 w-8 rounded-lg bg-transparent text-[#6E6E6E] hover:text-[#FDFDFD] flex items-center justify-center cursor-pointer border-0"
                    aria-label="Close Drawer"
                  >
                    <X className="h-4 w-4" strokeWidth={1.75} />
                  </motion.button>
                </div>

                <div className="flex justify-center rounded-xl bg-[#161616] p-5 border border-[#6E6E6E]/20">
                  <div className="rounded-lg bg-[#FDFDFD] p-3.5">
                    <QRCodeSVG
                      value={applyResolverOverride(qrItem.uri, customResolver)}
                      size={212}
                      bgColor="#FDFDFD"
                      fgColor="#1D1D1D"
                    />
                  </div>
                </div>

                <CopyableField
                  label="Endpoint Share URI"
                  value={applyResolverOverride(qrItem.uri, customResolver)}
                />
              </div>
            )}
          </Drawer.Content>
        </Drawer.Portal>
      </Drawer.Root>
    </div>
  );
}
