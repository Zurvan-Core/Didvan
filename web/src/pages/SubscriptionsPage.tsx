import { ClientTemplates, templateQuery } from "@/components/client-templates";
import { SubscriptionActivity } from "@/components/subscription-activity";
import { AppSelect } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { ConfirmAction } from "@/components/confirm-action";
import { useI18n } from "@/lib/i18n";
import { useAutoAnimate } from "@formkit/auto-animate/react";
import { useQuery } from "@tanstack/react-query";
import { ExternalLink, Link2, Plus, QrCode, Sliders } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { QRCodeSVG } from "qrcode.react";
import { useEffect, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Drawer } from "vaul";
import { CopyableField } from "@/components/ui/origin-inputs";
import {
  Badge,
  Button,
  Card,
  InlineAlert,
  Input,
} from "@/components/ui/primitives";
import {
  api,
  proxyApi,
  publicPortalUrl,
  type SubSettings,
  type SubscriptionProfile,
} from "@/lib/api";
import { STAGGER_CONTAINER, STAGGER_ITEM } from "@/lib/motion";
import { formatBytes } from "@/lib/utils";

export function SubscriptionsPage() {
  const { t, locale } = useI18n();
  const { data: subs, refetch } = useQuery({
    queryKey: ["subscriptions"],
    queryFn: proxyApi.listSubscriptions,
  });

  const auth = useQuery({ queryKey: ["auth-status"], queryFn: api.authStatus });
  const perms = useQuery({
    queryKey: ["auth-permissions"],
    queryFn: api.myPermissions,
    enabled: Boolean(auth.data?.authenticated),
  });
  const canTemplates =
    auth.data?.admin?.role === "super_admin" ||
    perms.data?.permissions?.templates === "read" ||
    perms.data?.permissions?.templates === "write";
  const templates = useQuery({
    ...templateQuery,
    enabled: canTemplates,
  });
  const canSubSettings =
    auth.data?.admin?.role === "super_admin" ||
    auth.data?.admin?.role === "admin" ||
    perms.data?.permissions?.subscriptions === "read" ||
    perms.data?.permissions?.subscriptions === "write";
  const subSettingsQuery = useQuery({
    queryKey: ["sub-settings"],
    queryFn: proxyApi.getSubSettings,
    enabled: canSubSettings,
  });
  const [subSettingsOpen, setSubSettingsOpen] = useState(false);
  const [subSettingsBusy, setSubSettingsBusy] = useState(false);
  const [subDraft, setSubDraft] = useState<SubSettings>({
    profile_title: "",
    support_url: "",
    profile_web_page_url: "",
    announce: "",
    update_interval_hours: 12,
    shuffle_configs: false,
  });
  useEffect(() => {
    if (subSettingsQuery.data) {
      setSubDraft(subSettingsQuery.data);
    }
  }, [subSettingsQuery.data]);
  const saveBranding = async (e: FormEvent) => {
    e.preventDefault();
    if (subSettingsBusy) return;
    setSubSettingsBusy(true);
    setErrorMsg(null);
    try {
      const saved = await proxyApi.saveSubSettings(subDraft);
      setSubDraft(saved);
      void subSettingsQuery.refetch();
      toast.success(
        locale === "fa"
          ? "تنظیمات برندینگ و هدر اشتراک ذخیره شد"
          : "Subscription branding & headers saved",
      );
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Failed to save settings";
      setErrorMsg(msg);
      toast.error(msg);
    } finally {
      setSubSettingsBusy(false);
    }
  };
  const [search, query] = useState("");
  const [format, choose] = useState("auto");
  const [username, setUsername] = useState("");
  const [limitGb, setLimitGb] = useState("100");
  const [expireDays, setExpireDays] = useState("30");
  const [ipLimit, setIpLimit] = useState("2");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [listRef] = useAutoAnimate();

  const [selectedSub, setSelectedSub] = useState<SubscriptionProfile | null>(
    null,
  );
  const links = useQuery({
    queryKey: ["subscription-uris", selectedSub?.id],
    enabled: !!selectedSub,
    queryFn: () => proxyApi.subscriptionUris(selectedSub!.sub_token),
    gcTime: 0,
  });
  const selectedUris = links.data ?? [];
  const subUrl =
    window.location.origin +
    "/sub/" +
    (selectedSub?.sub_token ?? "") +
    (format === "auto" ? "" : "?format=" + format);
  const filtered = (subs ?? []).filter((s) =>
    s.username.toLowerCase().includes(search.trim().toLowerCase()),
  );
  const handleCreate = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    try {
      await proxyApi.createSubscription({
        username,
        email: null,
        traffic_limit_gb: Number(limitGb) || 0,
        expire_days: Number(expireDays) || null,
        ip_limit: Number(ipLimit) || 0,
      });
      setUsername("");
      toast.success(t("Subscription profile created"));
      void refetch();
    } catch (err) {
      const msg =
        err instanceof Error ? err.message : t("Failed to create subscription");
      setErrorMsg(msg);
      toast.error(msg);
    }
  };

  const openShareDrawer = (sub: SubscriptionProfile) => {
    choose("auto");
    setSelectedSub(sub);
  };
  return (
    <motion.div
      variants={STAGGER_CONTAINER}
      initial="hidden"
      animate="show"
      className="space-y-5"
    >
      <motion.div variants={STAGGER_ITEM}>
        <h1 className="text-xl font-semibold tracking-tight text-[#FDFDFD]">
          {t("subs.title")}
        </h1>
        <p className="text-xs text-[#6E6E6E]">{t("subs.subtitle")}</p>
      </motion.div>

      <InlineAlert message={errorMsg} onDismiss={() => setErrorMsg(null)} />
      {canSubSettings && (
        <motion.div variants={STAGGER_ITEM}>
          <Card className="p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Sliders className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
                <div>
                  <div className="text-sm font-semibold text-[#FDFDFD]">
                    {locale === "fa"
                      ? "تنظیمات هدر، برندینگ و ترتیب اشتراک"
                      : "Subscription Branding, Headers & Shuffle"}
                  </div>
                  <div className="text-[11px] text-[#FDFDFD]/60">
                    {locale === "fa"
                      ? "ارسال هدرهای استاندارد profile-title، support-url، announce و تصادفی‌سازی ترتیب کانفیگ‌ها برای کلاینت‌ها"
                      : "Send standard profile-title, support-url, announce headers and randomize config order per fetch"}
                  </div>
                </div>
              </div>
              <Button
                size="sm"
                variant="secondary"
                onClick={() => setSubSettingsOpen((v) => !v)}
              >
                {subSettingsOpen
                  ? locale === "fa"
                    ? "بستن تنظیمات"
                    : "Hide Settings"
                  : locale === "fa"
                    ? "ویرایش تنظیمات اشتراک"
                    : "Edit Subscription Headers"}
              </Button>
            </div>
            <AnimatePresence initial={false}>
              {subSettingsOpen && (
                <motion.form
                  initial={{ opacity: 0, height: 0 }}
                  animate={{ opacity: 1, height: "auto" }}
                  exit={{ opacity: 0, height: 0 }}
                  onSubmit={saveBranding}
                  className="overflow-hidden pt-3 border-t border-[#6E6E6E]/25 space-y-3.5 text-xs"
                >
                  <div className="grid gap-3 sm:grid-cols-2">
                    <label className="space-y-1">
                      <span className="text-[#FDFDFD]/80">
                        {locale === "fa"
                          ? "عنوان پروفایل در کلاینت (profile-title)"
                          : "Profile Title (profile-title)"}
                      </span>
                      <Input
                        value={subDraft.profile_title}
                        onChange={(e) =>
                          setSubDraft({ ...subDraft, profile_title: e.target.value })
                        }
                        placeholder="Didvan VPN"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[#FDFDFD]/80">
                        {locale === "fa"
                          ? "لینک پشتیبانی (support-url)"
                          : "Support URL (support-url)"}
                      </span>
                      <Input
                        dir="ltr"
                        className="font-mono"
                        value={subDraft.support_url}
                        onChange={(e) =>
                          setSubDraft({ ...subDraft, support_url: e.target.value })
                        }
                        placeholder="https://t.me/your_support"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[#FDFDFD]/80">
                        {locale === "fa"
                          ? "آدرس صفحه وب پروفایل (profile-web-page-url)"
                          : "Profile Web Page URL"}
                      </span>
                      <Input
                        dir="ltr"
                        className="font-mono"
                        value={subDraft.profile_web_page_url}
                        onChange={(e) =>
                          setSubDraft({
                            ...subDraft,
                            profile_web_page_url: e.target.value,
                          })
                        }
                        placeholder="https://example.com"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[#FDFDFD]/80">
                        {locale === "fa"
                          ? "بازه بروزرسانی خودکار (ساعت)"
                          : "Auto-Update Interval (Hours)"}
                      </span>
                      <Input
                        type="number"
                        dir="ltr"
                        min={1}
                        max={168}
                        className="font-mono"
                        value={subDraft.update_interval_hours}
                        onChange={(e) =>
                          setSubDraft({
                            ...subDraft,
                            update_interval_hours: Math.max(
                              1,
                              Math.min(168, Number(e.target.value) || 12),
                            ),
                          })
                        }
                      />
                    </label>
                  </div>
                  <label className="block space-y-1">
                    <span className="text-[#FDFDFD]/80">
                      {locale === "fa"
                        ? "پیام اعلان در کلاینت (announce)"
                        : "Client Announcement Banner (announce)"}
                    </span>
                    <Input
                      value={subDraft.announce}
                      onChange={(e) =>
                        setSubDraft({ ...subDraft, announce: e.target.value })
                      }
                      placeholder={
                        locale === "fa"
                          ? "برای دریافت لینک جدید به کانال ما سر بزنید"
                          : "Check our channel for updates"
                      }
                    />
                  </label>
                  <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg bg-[#161616] px-3.5 py-2.5 border border-[#6E6E6E]/25">
                    <div>
                      <div className="font-medium text-[#FDFDFD]">
                        {locale === "fa"
                          ? "تصادفی‌سازی ترتیب کانفیگ‌ها (Shuffle Configs)"
                          : "Shuffle Config Order"}
                      </div>
                      <div className="text-[11px] text-[#FDFDFD]/60">
                        {locale === "fa"
                          ? "در هر دریافت اشتراک، ترتیب هاست‌ها و سرورها به‌صورت تصادفی چیده می‌شود تا بار بین نودها پخش شود."
                          : "Randomize outbound order on every subscription fetch to distribute client load."}
                      </div>
                    </div>
                    <Switch
                      checked={subDraft.shuffle_configs}
                      onCheckedChange={(v) =>
                        setSubDraft({ ...subDraft, shuffle_configs: v })
                      }
                    />
                  </div>
                  <div className="flex justify-end">
                    <Button size="sm" disabled={subSettingsBusy}>
                      {locale === "fa" ? "ذخیره تنظیمات اشتراک" : "Save Subscription Settings"}
                    </Button>
                  </div>
                </motion.form>
              )}
            </AnimatePresence>
          </Card>
        </motion.div>
      )}
      {canTemplates &&
        (templates.data ? (
          <ClientTemplates
            fa={locale === "fa"}
            rows={templates.data}
            refresh={templates.refetch}
          />
        ) : (
          <InlineAlert message={templates.error?.message ?? null} />
        ))}

      <motion.div
        variants={STAGGER_ITEM}
        className="grid grid-cols-1 lg:grid-cols-12 gap-4"
      >
        <Card className="lg:col-span-5 p-5 space-y-4">
          <div className="flex items-center gap-2 text-sm font-medium">
            <Plus className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
            {t("Create Subscription Profile")}
          </div>
          <form onSubmit={handleCreate} className="space-y-3">
            <p className="text-xs">
              {locale === "fa"
                ? "ساخت سریع روی هستهٔ محلی با ورودی‌های عمومی. برای انتخاب نود و ورودی اختصاصی، از کلاینت‌ها استفاده کنید."
                : "Quick creation uses public local inbounds. For specific nodes and listeners, use Clients."}
            </p>
            <div className="space-y-1.5">
              <label className="text-xs text-[#FDFDFD]/75">
                {t("Username")}
              </label>
              <Input
                required
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                placeholder="client-01"
              />
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
              <div className="space-y-1.5">
                <label className="text-xs text-[#6E6E6E]">
                  {t("Quota (GB)")}
                </label>
                <Input
                  value={limitGb}
                  onChange={(e) => setLimitGb(e.target.value)}
                  className="font-mono"
                />
              </div>
              <div className="space-y-1.5">
                <label className="text-xs text-[#6E6E6E]">{t("Days")}</label>
                <Input
                  value={expireDays}
                  onChange={(e) => setExpireDays(e.target.value)}
                  className="font-mono"
                />
              </div>
              <div className="space-y-1.5">
                <label className="text-xs text-[#6E6E6E]">
                  {t("IP Limit")}
                </label>
                <Input
                  value={ipLimit}
                  onChange={(e) => setIpLimit(e.target.value)}
                  className="font-mono"
                />
              </div>
            </div>
            <Button type="submit" className="w-full">
              {t("Generate subscription")}
            </Button>
          </form>
        </Card>

        <Card className="lg:col-span-7 p-5 space-y-3">
          <div className="flex items-center gap-2 text-sm font-medium">
            <Link2 className="h-4 w-4 text-[#007BB5]" strokeWidth={1.75} />
            {t("Active Subscriptions")}
          </div>
          <Input
            value={search}
            onChange={(e) => query(e.target.value)}
            placeholder={locale === "fa" ? "جست‌وجوی کاربر" : "Search username"}
          />
          <div ref={listRef} className="space-y-2.5">
            {(subs ?? []).length === 0 ? (
              <div className="text-xs text-[#6E6E6E]">
                {t(
                  "No subscriptions yet. Create one to generate live share URIs, QR codes, and a public user portal.",
                )}
              </div>
            ) : (
              filtered.map((sub) => (
                <div
                  key={sub.id}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[#6E6E6E]/25 bg-[#161616] px-4 py-3 hover-lift"
                >
                  <div className="space-y-1">
                    <div className="flex items-center gap-2">
                      <span className="text-sm font-semibold text-[#FDFDFD]">
                        {sub.username}
                      </span>
                      <Badge tone={sub.status === "active" ? "blue" : "orange"}>
                        {t("status." + sub.status)}
                      </Badge>
                    </div>
                    <div className="text-xs font-mono text-[#6E6E6E]">
                      {formatBytes(sub.traffic_used_bytes)} /{" "}
                      {sub.traffic_limit_bytes > 0
                        ? formatBytes(sub.traffic_limit_bytes)
                        : "Unlimited"}
                      {sub.expire_at
                        ? ` · exp ${new Date(sub.expire_at).toLocaleDateString()}`
                        : ""}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={() => openShareDrawer(sub)}
                    >
                      <QrCode className="h-3.5 w-3.5" />
                      {t("Share & QR")}
                    </Button>
                    <a
                      href={publicPortalUrl(sub.sub_token)}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex h-8 w-8 items-center justify-center rounded-lg border border-[#6E6E6E]/35 text-[#FDFDFD]/80 hover:border-[#007BB5] hover:text-[#FDFDFD]"
                      title={t("Open public user portal")}
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                    </a>
                    <ConfirmAction
                      label={
                        locale === "fa" ? "حذف اشتراک" : "Delete subscription"
                      }
                      description={
                        sub.username +
                        " · " +
                        (locale === "fa"
                          ? "حساب کاربر و دسترسی او حذف می‌شود."
                          : "This deletes the client account and its access.")
                      }
                      run={async () => {
                        await proxyApi.deleteSubscription(sub.id);
                        await refetch();
                      }}
                    />
                  </div>
                </div>
              ))
            )}
          </div>
        </Card>
      </motion.div>

      <Drawer.Root
        open={Boolean(selectedSub)}
        onOpenChange={(open) => {
          if (!open) setSelectedSub(null);
        }}
        direction="right"
      >
        <Drawer.Portal>
          <Drawer.Overlay className="fixed inset-0 bg-[#161616]/80 backdrop-blur-sm z-40" />
          <Drawer.Content className="fixed top-0 bottom-0 end-0 w-full max-w-md bg-[#242424] border-s border-[#6E6E6E]/35 p-6 z-50 flex flex-col gap-4 overflow-y-auto overflow-x-hidden text-[#FDFDFD] box-border">
            <Drawer.Title className="text-base font-semibold">
              {locale === "fa" ? "اشتراک و دستگاه‌ها" : "Share & Devices"} ·{" "}
              {selectedSub?.username}
            </Drawer.Title>
            {selectedSub && (
              <>
                <AppSelect
                  value={format}
                  onValueChange={choose}
                  options={[
                    ...(templates.data ?? []).map((t) => ({
                      value: "profile-" + t.id,
                      label: t.name + " · " + t.format,
                    })),
                    {
                      value: "auto",
                      label:
                        locale === "fa"
                          ? "تشخیص خودکار کلاینت"
                          : "Detect Client",
                    },
                    ...[
                      "raw",
                      "base64",
                      "clash",
                      "singbox",
                      "zurvan",
                      "xray",
                    ].map((value) => ({
                      value,
                      label:
                        value === "xray"
                          ? "Xray · Split-IP"
                          : value.toUpperCase(),
                    })),
                  ]}
                />
                <div className="flex justify-center rounded-xl bg-[#FDFDFD] p-4">
                  <QRCodeSVG
                    value={subUrl}
                    size={180}
                    bgColor="#FDFDFD"
                    fgColor="#1D1D1D"
                  />
                </div>
                <CopyableField
                  label={locale === "fa" ? "لینک اشتراک" : "Subscription URL"}
                  value={subUrl}
                />
                <CopyableField
                  label="Public User Portal"
                  value={publicPortalUrl(selectedSub.sub_token)}
                />
                {auth.data?.admin?.role === "super_admin" && (
                  <SubscriptionActivity
                    key={selectedSub.id}
                    id={selectedSub.id}
                    fa={locale === "fa"}
                  />
                )}
                <InlineAlert message={links.error?.message ?? null} />
                <div className="space-y-2 pt-2 border-t border-[#6E6E6E]/25">
                  <div className="text-xs font-medium text-[#6E6E6E]">
                    {t("Individual Inbound Share URIs")}
                  </div>
                  {selectedUris.length === 0 ? (
                    <div className="text-xs text-[#6E6E6E]">
                      {links.isPending
                        ? "…"
                        : locale === "fa"
                          ? "مسیر قابل انتشار برای این کاربر وجود ندارد."
                          : "No eligible routes for this user."}
                    </div>
                  ) : (
                    selectedUris.map((item, index) => (
                      <CopyableField
                        key={item.tag + index}
                        label={`${item.tag} (${item.protocol})`}
                        value={item.uri}
                      />
                    ))
                  )}
                </div>
              </>
            )}
          </Drawer.Content>
        </Drawer.Portal>
      </Drawer.Root>
    </motion.div>
  );
}
