# نقشه راه مهندسی دیدوان و هسته (`Didvan` + `Zurvan`)

## وضعیت ادغام در دیدوان و Zurvan

تغییرات [دیدوان](https://github.com/Zurvan-Core/Didvan/pull/6) و [Zurvan](https://github.com/Zurvan-Core/Zurvan/pull/8) روی شاخهٔ `master` ادغام شده‌اند. [وضعیت انتشار و آزمون‌های باقی‌مانده](https://zurvan-core.github.io/fa/docs/operations/roadmap) را پیش از ارتقا بررسی کنید.

شناسه‌های نسخه و کامیت در یادداشت‌های تاریخی این پوشه مربوط به آزمایش‌های پیش از ادغام هستند. برای ساخت جفت فعلی، [راهنمای ارتقا](../../RELEASE.md) را ببینید.

نسخهٔ هماهنگ پنل، عامل و هسته شامل تنظیم مستقل دو مسیر، Adaptive XMUX، اصلاح UDP و ثبت گروهی مصرف است. در [آزمون ایزولهٔ دو میزبان](https://github.com/Zurvan-Core/Zurvan/blob/master/docs/capacity.md) هزار حساب هم‌زمان در دو اجرا ۱۵٬۰۰۰ پاسخ درست با مصرف دقیق گرفتند. صدک ۹۵ در ده دور آخر ۱٫۶۴ تا ۳٫۳۲ ثانیه بود. آزمون بار پیوسته با نرخ واقعی، پایش بلندمدت و پایلوت انتقال حساب‌های واقعی باز هستند. [راهنمای ارتقا و بازگشت](../../RELEASE.md#paired-xhttp-changes)

## اولویت اول · جایگزینی پایدار پنل پاسارگارد

**۲۸ دسامبر ۲۰۲۶ · پایلوت با حساب واقعی و انتقال کامل تأیید نشده‌اند.** در ساخت محلی، مسیر قدیمی ورود مستقیم پاسارگارد را پیش از نوشتن رد می‌کند. پیش‌نمایش محلی برای پنج قالب با نمونه‌های ساختگی آزموده شده است. [انتقال آزمایشی M2](00-migration-tools.md) از پاسارگارد به SQLite موقت در مرورگر قابل اجراست. [موتور سرور](00-server-migration.md) به مقصد SQLite تازه می‌نویسد. آزمون نصب واقعی و انتقال عملیاتی هنوز باز است. ربات فروش، پرداخت و سفارش خارج از دامنه‌اند.

[صف اجرای جایگزینی](00-delivery.md) ترتیب کار و [چک‌لیست پذیرش](00-pasarguard.md) شواهد لازم برای هر نصب را مشخص می‌کنند. خروجی بعدی [گزارش M1](00-migration-tools.md) از یک نسخهٔ بی‌نام نصب واقعی همراه با تطبیق تعداد ردیف‌هاست. برنامهٔ موج‌ها و شمارهٔ نسخه‌ها مجوز انتقال نیستند.

## مبنای نقشه راه

این مجموعه، نقشه راه جامع مهندسی پس از ریلیز `v0.3.0` (`c36f90a`) و کامیت `074152e` (شامل Unified Ledger Routing/Outbounds با اسکوپ نود و مایگریشن `0025_routing_outbound_node_scopes.sql`) را برای ارتقای **امنیت، مقیاس‌پذیری، سرعت، تانل ایران↔خارج، اتصال مستقیم، مخفی‌کاری (Anti-DPI) و مدیریت ناوگان** مشخص می‌کند.

تمام موارد این سند بر اساس ممیزی مستقیم سورس کد `didvan` و `../Zurvan`، بررسی کامیت‌به‌کامیت آپدیت‌های upstream (`Zurvan v0.1.1+` تا `1f04cdc` و `Didvan v0.1.1+` تا `81f6ed3`) و مقایسه با نسخه‌های ۲۰۲۶ (`Xray-core v26.12.22`، `sing-box v1.15`، `Mihomo v1.19.36`، `Remnawave v3.4`، `PasarGuard v5.6`، `3X-UI v3.13`، `S-UI v1.7`، `AmneziaWG 2.0`، `TrustTunnel v1.3`، کلاینت `Happ` و محدودیت‌های Cloudflare Worker/CDN) تدوین شده‌اند.

## مبنای فنی موج صفر

مبنای بازبینی موج صفر، شاخهٔ `codex/worker-ingress` در `08780e6` است. پس از ثبت دامنهٔ جایگزینی، کار موج صفر با قرارداد مسیرهای پنل و عامل شروع می‌شود. آزمون بسته‌های Split-IP می‌تواند هم‌زمان پیش برود.

## وضعیت Split-IP در ۲۶ دسامبر ۲۰۲۶

تغییرات زیر در ساخت محلی دیدوان و Zurvan آزمایش شده‌اند. انتشار آن‌ها به نسخهٔ مشخصی اختصاص نیافته است. [راهنمای فارسی](../split-ip-fa.md) و [نمونه‌ها و دستور اجرای آزمون](../split-ip.md) مبنای بازآزمایی‌اند.

- [x] در حالت دو نود، آدرس، پورت، مسیر، Host، هویت TLS یا REALITY، پدینگ و XMUX هر سمت جداست. پروفایل‌های قبلی با هویت مشترک هم آزمایش شدند.
- [x] در هر یک از ۱۲ ترکیب حالت و هویت، Xray با JSON و Zurvan با TOML و لینک VLESS داده را منتقل کردند. در آزمون بار جداگانه ۶۰۰۰ تبادل محلی با یک حساب در هر اجرا و ۱۶ کارگر موفق بود.
- [ ] از بسته‌های انتشار پنل، عامل و هسته، یک جفت آزمایشی بسازید. ارتقا، بازگشت به تنظیمات مشترک، بازصدور اشتراک و تداوم حسابداری A را بررسی کنید.
- [ ] روی دستگاه‌های واقعی، حفظ تنظیمات پس از واردکردن و به‌روزرسانی اشتراک را برای هر نسخهٔ کلاینت بسنجید. پایلوت ۱۴ روزه را به تفکیک اپراتور و ساعت اوج اجرا کنید.
- [ ] بار چندکاربره، ظرفیت لینک A به B، زمان اولین بایت، مصرف حافظه و خطای سهمیه را در آزمون پایداری ۷۲ ساعته اندازه بگیرید. ظرفیت ۱۰۰۰ کاربر هم‌زمان هنوز تأیید نشده است.

## مبنای برنامه‌ریزی موج‌ها

مواردی که در `Didvan v0.3.0` + `074152e` + `Zurvan` پیاده و فعال هستند (نیاز به تکرار ندارند):
- هسته Rust با بیش از ۲۰ پروتکل (`VLESS+PQ`, `XHTTP+Split-IP`, `Hysteria 1/2`, `TUIC v5`, `AnyTLS`, `Naive`, `Mieru`, `MASQUE`, `ShadowTLS`, `SS2022`, `WireGuard`, `Tailscale`, `Tor`, `DNS Tunnel`, `Meek`, `mKCP`).
- دفتر کل ضدکرش SQLite (`ZURVAN_LEDGER`)، آفلاین‌مُد نودها، Staged Rollout و Route Probe.
- پنل آفلاین (Monaco باندل‌شده)، Passkey/WebAuthn + TOTP، پین‌کردن IP/CIDR نود، چرخش کلید `edge:<node_id>`، هشدار با Cooldown، یادداشت کاربر، تاریخچه ترافیک و HWID، Mux/TLS Fragment روی Host، پیش‌نمایش چندفرمتی سابسکریپشن و Unified Routing/Outbounds با اسکوپ نود (`0025_routing_outbound_node_scopes.sql`).
- ورکر سبک کلودفلر (`worker/ingress.mjs`) به عنوان رله WebSocket متصل به VPS واقعی.

## ساختار فایل‌های نقشه راه

| موج | نسخه هدف | فایل | تمرکز اصلی | وابستگی به `Zurvan` |
| :--- | :--- | :--- | :--- | :--- |
| **جایگزینی پاسارگارد** | پیش از انتقال | [00-pasarguard.md](00-pasarguard.md) | مهاجرت، برابری امکانات پنل، تداوم سرویس، بازیابی و پذیرش عملیاتی | پنل، عامل و دفتر مصرف هسته |
| **ابزار مهاجرت و بکاپ** | P0 جایگزینی | [00-migration-tools.md](00-migration-tools.md) | راهنمای مرحله‌ای انتقال به دیدوان، حفظ لینک‌ها، تغییر دیتابیس، بکاپ زمان‌بندی‌شده و آزمون بازیابی | بازیابی هماهنگ دفتر نودها |
| **موج ۰** | `v0.3.x` / پیش‌نیاز `v0.4.0` | [01-hardening-and-scale.md](01-hardening-and-scale.md) | رفع حفره‌های امنیتی، مخفی‌کاری پنل، Rate-Limit، بهینه‌سازی SQLite، رفع نشت حافظه، فونت آفلاین، اصلاح تمدید TLS و آپتایم زنده پنل/هسته | ندارد (فقط `didvan`) |
| **موج ۱** | `v0.4.0` | [02-protocols-and-subscriptions.md](02-protocols-and-subscriptions.md) | اکسپوز طلاهای آماده `Zurvan` (`no_response_fallback`، `observatory`، `reverse`) + Xray v26 / Mihomo v1.19 + Clean IP/CIDR/SNI Pool + SRR/Sub Notice + جداسازی دامنه ساب + CDN/Snippets + داشبورد Quality Control | ندارد (فقط `didvan`) |
| **موج ۲** | `v0.5.0` | [03-fleet-agent-and-resilience.md](03-fleet-agent-and-resilience.md) | تقسیم پویای سهمیه نودها + REALITY Auto-Fallback + صف دستور ریموت `didvan-agent` + Node GeoCheck + Smart IP Limit پایدار ناوگان + سوییچر اتمیک هسته (`SHA256SUMS`) + عیب‌یاب تانل از دید ایجنت + بکاپ Off-Site و وب‌هوک HMAC | حداقلی (`didvan` + `didvan-agent`) |
| **موج ۳** | `Zurvan v0.2.1/v0.3.0` + `Didvan v0.6.0` | [04-core-zurvan-upgrades.md](04-core-zurvan-upgrades.md) | آزمون سازگاری REALITY و پوشش رگرسیون Breaker + باز کردن Edge Managed برای غیر-VLESS + `PROXY protocol v2` + REALITY ML-DSA-65 + AmneziaWG 2.0 (CPS) + Vision/`splice()` + TCP Brutal & UDP GSO + Per-User Mbps + Hot-Reload | تغییر مشترک (`Zurvan` + `didvan`) |

## نمودار وابستگی و ترتیب اجرا

```mermaid
flowchart LR
    P["PasarGuard inventory and migration fixtures"] --> W0
    P --> M["Migration, parity and recovery tests"]
    W0 --> G["Pilot and rollback decision"]
    M --> R["Restore and rollback after policy changes"]
    R --> G
    C["Core compatibility tests"] --> W3
    W0["Wave 0: Security & Scale Hardening (didvan)"] --> W1["Wave 1: Xray v26, SRR, Clean IP & Wired Zurvan Gems (didvan)"]
    W1 --> W2["Wave 2: Dynamic Quotas, Remote Agent, GeoCheck & Off-Site Backup (didvan + agent)"]
    W2 --> W3["Wave 3: Non-VLESS Managed Edge, PROXYv2, ML-DSA-65, AWG 2.0 & Brutal (Zurvan + didvan)"]
```

## ماتریس اولویت‌بندی (اثر واقعی در برابر هزینه)

برای جایگزینی پاسارگارد، اولویت‌های [چک‌لیست انتقال](00-pasarguard.md) بر این جدول مقدم‌اند. مثلاً اگر ناوگان مبدأ Trojan دارد، تأیید حسابداری آن در حالت مدیریت‌شده شرط انتقال همان ناوگان است.

| اولویت | قابلیت | موج | اثر عملی | هزینه |
| :--- | :--- | :--- | :--- | :--- |
| **P0** | بکاپ خارج از میزبان، بازیابی هماهنگ و بازگشت پس از تغییر طرح | پیش از پایلوت | جلوگیری از احیای دسترسی و خطای مصرف | بالا |
| **P0** | قفل `/metrics` + رفع لو رفتن `/api/v1` با `panel_path` + رفع `ip_allowlist` پشت پروکسی | ۰ | بحرانی (امنیت و مخفی‌کاری) | کم |
| **P0** | Rate-Limit + کش/`ETag` روی `/sub/*` + حذف `fsync` per-fetch + رفع نشت `DashMap` | ۰ | بحرانی (مقیاس‌پذیری) | کم |
| **P0** | بازتولید مشکل سازگاری REALITY و آزمون معافیت موجود `direct` و `block` | ۳ (موازی با موج صفر) | بالا (پایداری هسته) | نیازمند اندازه‌گیری |
| **P1** | خروجی `streamSettings.finalmask` + `fm=` + XUDP + `h2Params`/`xPaddingObfsMode` + ECH کامل + Hy2 JSON + Mihomo مدرن | ۱ | بسیار بالا | متوسط |
| **P1** | اکسپوز `no_response_fallback` (replay بسته اول) + `observatory` + `reverse` از `Zurvan` | ۱ | بسیار بالا (مقاومت DPI) | کم |
| **P1** | Clean IP/CIDR Pool + SNI Pool + ارجاع به Host غیرفعال برای دانلود Split-IP + CDN-Direct / Multi-Worker | ۱ | بسیار بالا (ایران) | متوسط |
| **P1** | SRR + پروفایل اطلاع‌رسانی چندفرمتی (`Sub Notice`) + هدرهای `routing` / `ping-type` / `hide-settings` + جداسازی دامنه ساب | ۱ | بالا | متوسط |
| **P1** | داشبورد کنترل کیفیت مسیر و پروتکل (`Quality Control`: سهم Tunnel/Direct، لوکیشن، اینباندهای بدون مصرف) | ۱ | بالا (تشخیص سریع فیلترینگ) | متوسط |
| **P1** | Smart IP Limit پایدار در SQLite (کل ناوگان + آستانه ترافیک + `Temp Ban`/`Cooldown` + `Sub Notice`) | ۲ | بسیار بالا (ضد اشتراک اکانت) | متوسط |
| **P1** | باز کردن Managed Edge برای Hysteria 2 / AnyTLS / TUIC / WireGuard | ۳ | بسیار بالا (معماری) | بالا |
| **P1** | تقسیم پویای سهمیه بین نودها (Dynamic Water-Filling Lease) | ۲ | بسیار بالا (UX واقعی) | متوسط |
| **P1** | `PROXY protocol v2` + REALITY ML-DSA-65 + REALITY Auto-Fallback (`spare_targets`) | ۲ و ۳ | بسیار بالا (تانل و stealth) | متوسط |
| **P2** | باندل آفلاین `Geist`/`Geist Mono`/`Vazirmatn` + نام گروه قابل تنظیم در Clash/Mihomo + آپتایم زنده پنل/هسته | ۰ | بالا (ایران/مخفی‌کاری/پایش) | کم |
| **P2** | AmneziaWG 2.0 (`I1–I5` CPS + `S3/S4` + `H1–H4` range) + TCP Brutal + UDP GSO + Vision/`splice()` | ۳ | بالا (سرعت و موبایل) | بالا |
| **P2** | صف دستور ریموت `didvan-agent` + سوییچر اتمیک هسته (`SHA256SUMS`) + عیب‌یاب تانل از دید ایجنت + GeoCheck | ۲ | بالا (عملیات ناوگان) | متوسط |
| **P2** | وضعیت و توزیع ۱-کلیکی Rule-Setهای ایران + Per-User Mbps Limit + HMAC Webhooks + Hot-Reload بدون قطعی | ۲ و ۳ | بالا | متوسط |

## خط قرمزها — چیزهایی که عمداً اضافه نمی‌شوند (Anti-Bloat)

برای جلوگیری از سنگین شدن، افت امنیت و تکرار اشتباهات پنل‌های دیگر، این موارد خارج از محدوده پروژه می‌مانند:
1. **سیستم فروش، کیف‌پول، درگاه پرداخت و ربات تلگرام سنگین داخل پنل:** خلاف معماری Clean Control Plane است؛ Provisioning API + HMAC Webhooks جایگزین تمیز و امن آن است.
2. **پیاده‌سازی `XDRIVE` (تانل روی Google Drive / S3) داخل `Zurvan`:** هزینه نگهداری بالا، وابستگی شکننده به APIهای بیرونی و ریسک مسدودسازی اکانت؛ فقط در قطعی کامل ۱۰۰٪ اینترنت توجیه دارد.
3. **موتور اسکریپت `Lua` داخل Finalmask:** سطح حمله بالا و سربار پردازشی؛ فیلترهای ساخت‌یافته (`fragment`, `noise`, `header-custom`, `sudoku v2`, `xdns`, `turn`) امن‌تر و سریع‌ترند.
4. **بازنویسی تانل‌های خام سرور-به-سرور (`Backhaul` / `Paqet` / `Waterwall`) داخل `Zurvan`:** راه درست، سازگاری کامل با آن‌ها از طریق `PROXY protocol v2` + `Reverse Tunnel` + `Relay Chain` است.
5. **پروتکل‌های قدیمی و کم‌بازده (`OpenVPN`, `MTProto`) داخل هسته.**
6. **اصلاحیه MPTCP پیش‌فرض Xray `v26.10.31`:** آن آسیب‌پذیری مربوط به Go 1.24+ بود؛ `Zurvan` با Rust/tokio است و MPTCP را به‌صورت پیش‌فرض فعال نمی‌کند.
7. **نصب خودکار نود با پسورد SSH از داخل وب‌پنل (`POST /api/v1/nodes/auto-install` در دیدوان):** ذخیره موقت پسورد `root` در `/tmp`، اتصال با `StrictHostKeyChecking=no` (آسیب‌پذیر در برابر MITM) و اجرای باینری بدون تایید چک‌سام، سطح حمله RCE کل ناوگان را باز می‌کند. روش امن همان تک‌خطی Bootstrap با توکن اسکوپ‌دار `edge:<node_id>` و IP Pinning است.
8. **درخواست‌های تزئینی از سرور پنل به سرویس‌های بیرونی (`GET /api/v1/system/github-stars` در دیدوان):** ایجاد ترافیک خروجی دائمی از سرور پنل به `api.github.com` خلاف اصول مخفی‌کاری (Stealth) روی سرورهای ایران است و در شبکه‌های ایزوله باعث کندی و تایم‌اوت می‌شود.

## قوانین مشترک اجرای تمام موج‌ها

- رعایت کامل `AGENTS.md`: ممنوعیت اکید هرگونه کامنت در کد، Rust Edition 2024 با `deny(unsafe_code)` (جز ماژول‌های syscall مجاز هسته)، `deny(unwrap_used)`، `deny(expect_used)`، `deny(panic)`.
- پیش از هر کامیت و پایان هر موج:
  - `pnpm --dir web run build`
  - `cargo clippy --offline --workspace --all-targets -- -D warnings`
  - `cargo test --offline --workspace`
  - ممیزی صفر کامنت روی diff و تست End-to-End (از جمله مسیر واقعی API و مرورگر برای تغییرات UI).
