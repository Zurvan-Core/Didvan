# موج ۱ — هم‌ترازی پروتکل‌ها (`Xray v26.12` / `Mihomo v1.19`)، موتور هوشمند سابسکریپشن و اکسپوز قابلیت‌های آماده `Zurvan` (`v0.4.0`)

کارهای باقی‌ماندهٔ این موج برای مخزن `didvan` برنامه‌ریزی شده‌اند. [تنظیم مستقل دو نود Split-IP](../split-ip-fa.md) در ساخت محلی جداگانه آزمایش شده و به ارتقای هماهنگ پنل، عامل‌ها و هستهٔ `Zurvan` نیاز دارد.

---

## ۱.۱) اکسپوز قابلیت‌های آماده داخل هسته `Zurvan` (طلای پنهان)

این قابلیت‌ها همین الان در `../Zurvan` پیاده‌سازی شده‌اند ولی در `crates/didvan-server/src/config_gen.rs` و UI پنل اکسپوز نشده‌اند:

1. **No-Response Fallback با Replay بسته اول (`../Zurvan/crates/zurvan-core/src/outbound.rs:843-1066`):**
   - وقتی DPI پس از برقراری TCP، ارتباط را بی‌صدا Blackhole می‌کند و پاسخی برنمی‌گردد، هسته بایت‌های اولیه را بافر کرده و روی `fallback_tag` دوباره پخش می‌کند.
   - **کار در Didvan:** افزودن فیلدهای `no_response_fallback_tag`، `no_response_timeout_ms` و `no_response_max_buffer_bytes` به تنظیمات Outbound در `config_gen.rs` و فرم Outbound Drawer.
2. **Observatory (`../Zurvan/crates/zurvan-core/src/observatory.rs`):**
   - تست سلامت پیوسته Outboundها (مثلاً `direct`، `warp-exit`، `eu-relay-1`، `eu-relay-2`) در هسته برای سوئیچ خودکار بدون قطعی.
   - **کار در Didvan:** بخش `[observatory]` در `config_gen.rs` (قابل تنظیم از صفحه Routing/Core Settings: لیست تگ‌های تحت پایش، URL تست، بازه چک).
3. **Reverse Tunnel (`../Zurvan/crates/zurvan-proto/src/reverse.rs`):**
   - ایجاد تانل معکوس بین نود ایران و نود خارج وقتی جهت شروع اتصال از یک طرف مسدود/تروتل شده است.
   - **کار در Didvan:** پشتیبانی `bridge` و `portal` در `config_gen.rs` + قالب راهنمای دوطرفه در UI نودها.
4. **گزارش واقعی `kTLS`، `splice()` و `Happy Eyeballs` در `/zurvan/doctor`:**
   - نمایش وضعیت واقعی مسیر Zero-Copy هسته در صفحه System/Core تا ادمین مطمئن شود بهینه‌سازی کرنل روی سرور فعال است.

---

## ۱.۲) تکمیل خروجی `Xray v26.12` و `Mihomo v1.19.36` در `share_uri.rs` و `payload.rs`

### الف) Xray v26.12
1. **خروجی `streamSettings.finalmask` و پارامتر `fm=` در لینک VLESS:**
   - الان `finalmask_json` فقط در TOML هسته (`config_gen.rs`) تولید می‌شود.
   - در `crates/didvan-server/src/share_uri.rs`:
     - اضافه کردن `streamSettings.finalmask` (`tcp` و `udp`: `fragment`، `noise`، `header-custom`، `sudoku`، `proxy-protocol`، `xdns`، `turn`، `xmc`) در `standard_xray_stream` و `split_stream`.
     - افزودن پارامتر URL-encoded `fm=` به لینک `vless://` در صورت وجود `finalmask`.
     - به‌روزرسانی `has_xray_overrides` و `routes/payload.rs::supports` تا اینباندهای دارای `finalmask` در فرمت `xray` نیز پذیرفته شوند.
2. **تنظیمات کامل Mux XUDP روی Host:**
   - افزودن `mux_xudp_concurrency` (مثلاً `8` یا `16`) و `mux_xudp_proxy_udp443` (`reject` | `allow` | `skip`) به پروفایل Host (`didvan-db/src/hosts.rs` + مهاجرت DB) و اعمال در خروجی `xray` و `singbox`.
3. **پارامترهای XHTTP/2 و uTLS جدید (`v26.11.9` – `v26.12.22`):**
   - افزودن `h2_params` و `x_padding_obfs_mode` باز است. در ساخت محلی `xPaddingBytes` و پنج گزینهٔ `xmux` برای هر سمت به JSON، لینک VLESS و TOML منتقل می‌شوند. ورودی‌های قدیمی پدینگ با نام `x_padding_bytes` نیز پشتیبانی می‌شوند.
   - افزودن پارامتر `cs=` (Cipher Suites) در لینک‌ها با presetهای آماده.
   - به‌روزرسانی لیست presetهای uTLS (افزودن پروفایل‌های به‌روز Chromium / Chrome 155+، Firefox، Safari، `randomized`).
4. **ECH کامل سمت کلاینت و Hysteria 2 در Xray JSON:**
   - جایگزینی بولی ساده `ech=1` با پشتیبانی از `ech_config_list` و `ech_force_query` (`none` | `half` | `full`).
   - پشتیبانی از خروجی `hysteria2` (`"protocol": "hysteria"`, `"version": 2` + `quicParams` + `finalmask` Salamander) در فرمت `xray` JSON.

### ب) Mihomo v1.19.36 / Clash Meta
- در `share_uri.rs` (بخش `clash`) و `routes/payload.rs::supports`:
  - افزودن خروجی `anytls` (`type: anytls` + `sni` + `client-fingerprint`).
  - افزودن خروجی `xhttp` (`network: xhttp` + `xhttp-opts`).
  - افزودن خروجی `naive` (`type: naive` + `username`/`password` + `sni`).
  - پشتیبانی از `dialer-proxy` برای Proxy Chain و `alpn` / `skip-cert-verify` دقیق.

---

## ۱.۳) ارتقای Hosts برای ایران و کلودفلر (Clean IP / CIDR Pool، SNI Pool، Split-IP و Relay Chain)

1. **CIDR / Clean IP Pool و SNI Pool روی Host:**
   - اجازه وارد کردن رنج CIDR (مثل `104.16.0.0/24` یا IPv6 prefix) در کنار IP/دامنه در `addresses` و چند SNI در `sni`.
   - انتخاب/توسعه هوشمند (Deterministic per-user یا Random per-fetch با محدودیت تعداد خروجی) تا بدون ساخت ۵۰ Host تکراری، هر کاربر IP تمیز و SNI متنوع بگیرد.
2. **استفاده از Disabled Host به عنوان Downlink در XHTTP Split-IP:**
   - اکنون نود دانلود بخشی از همان پروفایل است و به‌تنهایی منتشر نمی‌شود. کار باقی‌مانده امکان ارجاع مستقیم از `download_settings` به رکورد Host غیرفعال یا دارای برچسب `download_only` است.
3. **Client-Side Relay / Proxy Chain از UI:**
   - افزودن فیلد اختیاری `dialer_host_id` (یا `relay_tag`) به پروفایل Host:
     - در خروجی `xray`: تنظیم `streamSettings.sockopt.dialerProxy`.
     - در خروجی `singbox`: تنظیم `detour`.
     - در خروجی `clash`/`mihomo`: تنظیم `dialer-proxy`.
4. **بسته Cloudflare بدون گلوگاه ۱۰۰K ریکوئست در بخش `Workers`:**
   - **CDN-Direct Preset:** الگوی آماده اتصال مستقیم `VLESS + WS / gRPC / XHTTP` پشت DNS ابر نارنجی کلودفلر (پورت‌های `443/2053/2083/2087/2096/8443`) بدون نیاز به Worker و بدون سقف ۱۰۰ هزار ریکوئست روزانه.
   - **Multi-Worker Pool + Cloudflare Snippets Export:** پشتیبانی از اتصال چند Worker به یک Origin برای تقسیم سهمیه ۱۰۰K + دکمه کپی/خروجی نسخه سازگار با **Cloudflare Snippets** (معادل ۳۰ خط `worker/ingress.mjs` بدون سقف ۱۰۰K روی پلن Pro+).
   - **توصیه‌گر خودکار Mux + TLS Fragment** روی Hostهای متصل به Worker/CDN (با هشدار صریح جلوگیری از روشن کردن `?ed=` روی `worker-ws` چون `worker/ingress.mjs` خط ۱۵ آن را رد می‌کند).

---

## ۱.۴) موتور Subscription Response Rules (SRR)، هدرهای کلاینت ۲۰۲۶ و جداسازی دامنه ساب

1. **جدول و موتور SRR (الهام از Remnawave v3.3–3.4):**
   - قوانین اولویت‌بندی‌شده روی درخواست `/sub/{token}` با شرط‌های ترکیبی:
     - `user_agent_regex` (مثلاً `Happ`, `v2rayNG`, `Hiddify`, `Shadowrocket`, `Streisand`, `FlClash`, `sing-box`)
     - `header_match` (مثلاً وجود `x-hwid` یا نسخه اپ)
     - `group_ids` / `user_status`
   - اکشن‌ها:
     - اجبار فرمت خروجی (`raw`, `base64`, `xray`, `singbox`, `clash`)
     - فیلتر کردن پروتکل/ترنسپورت ناسازگار (مثلاً حذف XHTTP/Finalmask برای کلاینت قدیمی)
     - برگرداندن پروفایل اطلاع‌رسانی چندفرمتی (`respond_with_remark` / `Sub Notice`) برای کاربر منقضی، حجم‌تمام یا محدودشده توسط Smart IP Limit به‌جای خطای خام یا لینک شکسته — با پشتیبانی یکسان در همه فرمت‌ها (`raw`/`base64` لینک `vless://00000000-0000-0000-0000-000000000000@127.0.0.1:443` با عنوان درصد-کدگذاری‌شده، `xray` JSON، `singbox` JSON و `clash`/`mihomo` YAML) و متغیرهای پویا مثل `{minutes}` برای شمارش معکوس رفع محدودیت.
     - اعمال `Host Mapper` (تغییر remark یا پارامترهای Host متناسب با هر کلاینت بدون تکثیر Host)
2. **هدرهای استاندارد کلاینت‌های ۲۰۲۶ در `subscriptions.rs`:**
   - افزودن تنظیمات در `SubSettings`:
     - `client_routing_rule` ← ارسال هدر `routing` (مثلاً `happ://routing/onadd/<base64>` برای مستقیم کردن `.ir` و مسدودسازی تبلیغات سمت کلاینت)
     - `ping_type` (`proxy` | `proxy-head` | `tcp` | `icmp`) ← ارسال هدر `ping-type`
     - `hide_settings` (`bool`) ← ارسال هدر `hide-settings: 1`
   - پشتیبانی اختیاری از خروجی رمزنگاری‌شده سابسکریپشن (`happ://crypt` + `encrypt-tag` با AES-128-GCM) برای جلوگیری از کپی و اسکرپ لینک.
3. **جداسازی دامنه سابسکریپشن از دامنه پنل (Subscription Mirror Domains):**
   - افزودن لیست `sub_domains` در تنظیمات پنل + متغیر محیطی `DIDVAN_SUB_ONLY_HOSTS`.
   - هر درخواستی که با `Host` موجود در `sub_domains` بیاید، **فقط** مسیرهای `/sub/{token}`، `/portal/{token}`، `/api/v1/public/sub/{token}` و فایل‌های استاتیک پورتال را پاسخ دهد و روی `/api/v1/*` و صفحه لاگین ادمین پاسخ `404` بدهد.
   - امکان تولید لینک ساب با دامنه Mirror (یا چرخش بین چند دامنه آینه در پورتال کاربر) تا در صورت فیلتر شدن دامنه اصلی پنل، آپدیت ساب کاربران قطع نشود.

---

## ۱.۵) داشبورد و موتور کنترل کیفیت مسیر و پروتکل‌ها (Quality Control & Path Analytics)

الهام‌گرفته از ممیزی آپدیت `quality_control` دیدوان (`6567551`)، بازطراحی‌شده مطابق معماری چندنودی و سیستم طراحی ۵ رنگ Ledger در `DESIGN.md`:

1. **اندپوینت تحلیلی `GET /api/v1/traffic/quality-control?window=24h|7d|30d`:**
   - **تفکیک مسیر (`Tunnel vs Direct`):** محاسبه حجم، درصد سهم و روند ساعتی/روزانه ترافیک عبوری از مسیرهای تانل/رله/ورکر در برابر اتصال مستقیم.
   - **سهم لوکیشن و نودها:** جدول عملکرد هر نود و هر کشور (`country_code`) شامل ترافیک دوره، سهم درصدی، کانکشن‌های فعال، مصرف CPU/RAM و وضعیت سلامت.
   - **سهم پروتکل و ترنسپورت:** رتبه‌بندی ترکیب‌های `protocol + transport` (مثلاً `VLESS + REALITY`, `VLESS + XHTTP Split-IP`, `Hysteria 2`, `VLESS + Worker WSS`) بر اساس حجم مصرفی واقعی.
   - **شناسایی اینباندهای فعالِ بدون مصرف (`Unused Enabled Inbounds`):** فهرست کردن اینباندهایی که `enabled = true` هستند اما در بازه انتخابی ترافیک صفر داشته‌اند (نشانه کلیدی فیلتر شدن پورت/SNI یا خطای کانفیگ).
   - **شاخص‌های کاربری:** نسبت کاربران فعال در بازه به کل کاربران فعال، کاربران آنلاین لحظه‌ای و میانگین مصرف هر کاربر فعال.
2. **رابط کاربری `QualityControlPage` (یا تب تحلیلی یکپارچه در `Overview` / `Nodes`):**
   - پیاده‌سازی строго با کامپوننت‌های مجاز `AGENTS.md` (**Apache ECharts** برای نمودار روند `Tunnel vs Direct`، **Tremor** برای کارت‌های KPI با `NumberFlow` و `tabular-nums`، و **TanStack Table** برای جداول نود/پروتکل/اینباندهای بدون مصرف) و پالت دقیق ۵ رنگ (`#1D1D1D`, `#007BB5`, `#6E6E6E`, `#F08700`, `#FDFDFD`).

---

## معیارهای پذیرش و تست

- تست‌های واحد در `crates/didvan-server/src/share_uri.rs`:
  - تولید دقیق `streamSettings.finalmask` و `fm=` برای `fragment`، `noise`، `header-custom` و `sudoku`.
  - تولید `xudpConcurrency`/`xudpProxyUDP443`، `h2Params`، `echConfigList`، Hysteria 2 در Xray JSON، و `anytls`/`xhttp`/`naive` در Mihomo YAML.
  - تولید صحیح `dialerProxy` / `detour` / `dialer-proxy` برای Relay Chain.
  - توسعه CIDR و SNI Pool و پذیرش Disabled Host به عنوان `download_settings`.
- تست‌های یکپارچه در `crates/didvan-server/tests/api_flow.rs`:
  - اعمال SRR بر اساس User-Agent و بازگشت هدرهای `routing`، `ping-type` و `hide-settings`.
  - مسدود شدن `/api/v1/auth/login` روی دامنه `sub_only_hosts` در حالی که `/sub/{token}` پاسخ `200` می‌دهد.
  - تولید صحیح `[observatory]` و `no_response_fallback` در خروجی `/api/v1/config/synthesize`.
  - بازگشت صحیح پروفایل اطلاع‌رسانی `Sub Notice` با جایگذاری `{minutes}` در هر ۴ فرمت `base64`، `xray`، `singbox` و `clash`.
  - دقت محاسبات `/api/v1/traffic/quality-control` در تفکیک `tunnel_bytes`، `direct_bytes` و شمارش `unused_enabled_inbounds_count`.
