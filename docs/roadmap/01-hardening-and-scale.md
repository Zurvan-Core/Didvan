# موج ۰ — هاردنینگ امنیتی، مخفی‌کاری پنل و مقیاس‌پذیری (`v0.3.x` / پیش‌نیاز `v0.4.0`)

این موج بدون تغییر در هسته `Zurvan`، حفره‌های امنیتی و گلوگاه‌های مقیاس‌پذیری واقعی کشف‌شده در کد فعلی `didvan` را پیش از اضافه کردن قابلیت‌های جدید می‌بندد.

---

ترتیب پیشنهادی و سناریوهای بازگشت در [برنامهٔ اجرا](00-delivery.md) آمده‌اند.

## ۰.۱) قفل کردن `/metrics` و جداسازی مسیر ادمین (`panel_path`)

### مشکل فعلی در کد
- در `crates/didvan-server/src/lib.rs` (خط ۸۶)، اندپوینت `/metrics` روی `root_router` بدون احراز هویت و خارج از `ip_allowlist_middleware` قرار دارد؛ هر کس از اینترنت می‌تواند آمار کاربران، ترافیک و نودها را بخواند.
- در `crates/didvan-server/src/lib.rs` (خطوط ۴۹ تا ۵۵)، حتی وقتی `DIDVAN_PANEL_PATH=/secret-path` تنظیم شود، `/api/v1` همچنان روی ریشه `/` مانت می‌شود و `fallback(assets::serve_spa)` صفحه لاگین را روی `/` برمی‌گرداند.

### تغییرات مهندسی
1. **محافظت `/metrics`:**
   - افزودن متغیر اختیاری `DIDVAN_METRICS_TOKEN` (حداقل ۳۲ کاراکتر) یا احراز هویت ادمین.
   - اگر `DIDVAN_METRICS_TOKEN` ست باشد، فقط `Authorization: Bearer <token>` مجاز است.
   - اگر ست نباشد، فقط از loopback (`127.0.0.1` / `::1`) یا نشست معتبر ادمین (`AuthContext`) اجازه دسترسی داده شود.
2. **اعمال واقعی `DIDVAN_PANEL_PATH` و Decoy Response:**
   - وقتی `prefix` غیر از `/` است، `/api/v1` و `serve_spa` **فقط** زیر `{prefix}` مانت شوند (نه روی ریشه `/`).
   - بیرون از پیشوند، مسیرهای مدیریتی و SPA پاسخ خنثی `404` بدهند. مسیرهای عمومی پورتال، اشتراک، دارایی‌ها، ACME، سلامت و سیاست مستقل متریک را طبق [جدول سازگاری](00-delivery.md) حفظ کنید. پیش از حذف آدرس قبلی عامل، مهاجرت آن را آزمایش کنید.
   - مسیر `/api/v1/openapi.json` نیز صرفاً زیر `{prefix}` یا با نشست احراز هویت شده در دسترس باشد.

---

## ۰.۲) رفع `ip_allowlist` پشت Reverse Proxy (Nginx / RustOps / Cloudflare)

### مشکل فعلی در کد
- در `crates/didvan-server/src/lib.rs` (خط ۳۷)، میدل‌ویر `ip_allowlist_middleware` فقط `ConnectInfo<SocketAddr>` را چک می‌کند. پشت Nginx/Docker، این مقدار همیشه `127.0.0.1` یا IP شبکه داکر است.

### تغییرات مهندسی
- افزودن متغیر محیطی `DIDVAN_TRUSTED_PROXIES` (لیست CIDRهای پروکسی معتمد، مثلاً `127.0.0.1/32,172.16.0.0/12,10.0.0.0/8`).
- یک تابع مشترک استخراج IP واقعی کلاینت (`extract_client_ip`) که:
  - فقط اگر `peer_ip` داخل `DIDVAN_TRUSTED_PROXIES` بود، هدر `CF-Connecting-IP` / `X-Real-IP` / آخرین hop غیرمعتمد در `X-Forwarded-For` را بپذیرد.
  - در غیر این صورت، به هدرهای فوروارد اعتماد نکند و مستقیماً `peer_ip` را برگرداند (جلوگیری از IP Spoofing).
- استفاده یکسان از این تابع در `ip_allowlist_middleware`، `auth.rs`، `ops.rs` (پین کردن IP نودها) و Rate-Limiterها.

---

## ۰.۳) Rate-Limit عمومی، Body Limit، Timeout و کش/`ETag` روی `/sub/*`

### مشکل فعلی در کد
- در `crates/didvan-server/src/state.rs` (خط ۱۵۰)، فقط `login_limiter` وجود دارد. مسیرهای عمومی `/sub/{token}` و `/api/v1/public/sub/{token}` بدون هیچ Rate-Limit، کش یا `ETag` در هر درخواست دیتابیس را کوئری و کانفیگ را رندر می‌کنند.
- هیچ محدودیت Pre-Auth برای اندازه بدنه درخواست (`DefaultBodyLimit` سخت‌گیرانه روی مسیرهای بدون احراز هویت) و `TimeoutLayer` سراسری در `build_router` تنظیم نشده است.

### تغییرات مهندسی
1. **Rate-Limiter مخصوص مسیرهای عمومی سابسکریپشن:**
   - افزودن `sub_limiter` در `AppState` (مثلاً ۶۰ درخواست در دقیقه به ازای هر IP و هر توکن) با پاسخ `429 Too Many Requests` + هدر `Retry-After`.
2. **کش هوشمند سابسکریپشن + `ETag` (`304 Not Modified`):**
   - افزودن یک کش کوتاه‌عمر در حافظه (مثلاً با TTL ۳۰ ثانیه + invalidation فوری هنگام تغییر کاربر، هاست، اینباند، نود یا تنظیمات ساب) کلیدخورده با `(user_id, format, ua_class, host)`.
   - محاسبه `ETag` با SHA-256 روی بدنه + هدرهای `subscription-userinfo`.
   - پیش از پاسخ از کش یا ارسال `304`، اعتبار توکن، وضعیت حساب، سهمیه و محدودیت دستگاه را دوباره بررسی کنید. فقط برای نمایش مجاز و یکسان با `If-None-Match` منطبق، پاسخ بدون بدنه بدهید.
3. **سخت‌سازی لایه HTTP در `lib.rs`:**
   - افزودن `TimeoutLayer` (مثلاً ۳۰ ثانیه برای APIهای عادی، استثنا برای `/ws` و `/zurvan/geofiles/refresh`).
   - محدود کردن اندازه بدنه مسیرهای Pre-Auth (مثل `/auth/login` و `/auth/passkeys/*`) به ۶۴ کیلوبایت برای جلوگیری از Pre-Auth Body DoS.

---

## ۰.۴) بهینه‌سازی SQLite، بافر کردن `sub_fetches` و سیاست Retention

### مشکل فعلی در کد
- در `crates/didvan-db/src/lib.rs` (خطوط ۱۰۶ تا ۱۱۶)، دیتابیس با `SqliteSynchronous::Full` و بدون PRAGMAهای کارایی باز می‌شود. هر درخواست `/sub/{token}` یک `INSERT` در `sub_fetches` با `fsync` روی دیسک انجام می‌دهد.
- جداول `audit_logs`، `sub_fetches` و `config_revisions` هیچ پاکسازی دوره‌ای ندارند و بی‌نهایت رشد می‌کنند.

### تغییرات مهندسی
1. **تنظیم PRAGMAهای استاندارد SQLite WAL در `didvan-db/src/lib.rs`:**
   - `PRAGMA cache_size = -32000;` (حدود ۳۲ مگابایت کش صفحه)
   - `PRAGMA temp_store = MEMORY;`
   - `PRAGMA mmap_size = 134217728;` (۱۲۸ مگابایت)
   - قابل‌تنظیم کردن `DIDVAN_DB_SYNCHRONOUS` (`normal` پیش‌فرض امن برای حالت WAL جهت حذف گلوگاه `fsync` در هر ریکوئست، و `full` برای حالت فوق‌محافظه‌کارانه).
2. **بافر کردن نوشتن `sub_fetches` (Batch Writer):**
   - ارسال رویدادهای `devices::record` به یک کانال `mpsc` غیرمسدودکننده و فلاش دسته‌ای هر ۲ ثانیه (یا هر ۶۴ رکورد) در یک تراکنش واحد SQLite.
   - نکته: بررسی/اجرای محدودیت HWID همچنان به‌صورت هم‌زمان و دقیق انجام شود، فقط ثبت لاگ تاریخچه fetch دسته‌ای شود.
3. **سیاست نگهداری قابل‌تنظیم (Retention Settings):**
   - افزودن تنظیمات در `panel_settings` (و پاکسازی دوره‌ای هر ۶ ساعت در پس‌زمینه):
     - `retention_audit_days` (پیش‌فرض ۹۰ روز)
     - `retention_sub_fetches_days` (پیش‌فرض ۳۰ روز)
     - `retention_traffic_history_days` (پیش‌فرض ۳۵ روز)
     - `retention_revisions_keep` (پیش‌فرض ۵۰ نسخه آخر)
   - اجرای دوره‌ای `PRAGMA wal_checkpoint(TRUNCATE);` و `PRAGMA optimize;` در بازه‌های کم‌بار.

---

## ۰.۵) رفع نشت حافظه `DashMap` در `accounting.rs`

### مشکل فعلی در کد
- در `crates/didvan-server/src/accounting.rs` (خطوط ۱۳ تا ۲۱)، مپ‌های استاتیک `alert_cooldowns()` و `dispatch_dedup()` کلیدهای قدیمی را هرگز پاک نمی‌کنند.

### تغییرات مهندسی
- افزودن تابع `prune_alert_maps()` با `retain` بر اساس TTL (مثلاً حذف کلیدهای قدیمی‌تر از ۲۴ ساعت در `alert_cooldowns` و قدیمی‌تر از ۱۵ دقیقه در `dispatch_dedup`) که در هر تیک حلقه‌ی accounting اجرا شود.
- تعیین سقف ایمنی تعداد کلیدها (مثلاً ۱۰,۰۰۰ کلید) برای جلوگیری از رشد بی‌مهار در شرایط طوفان هشدار.

---

## ۰.۶) اصلاح تسک تمدید خودکار TLS و پشتیبانی از Cloudflare DNS-01

### مشکل فعلی در کد
- در `crates/didvan-server/src/routes/system.rs` (خطوط ۱۲۹۸ تا ۱۳۳۱)، تسک `spawn_tls_renewal_task` فقط ۲ روز قبل انقضا (`172800` ثانیه) چک می‌کند، مسیر `/root/.acme.sh/acme.sh` را هاردکد کرده و گواهی تمدیدشده را ریلود نمی‌کند.

### تغییرات مهندسی
- تغییر آستانه تمدید به ۳۰ روز (`2_592_000` ثانیه) و اضافه کردن هشدار ادمین وقتی گواهی زیر ۱۴ روز مانده و تمدید ناموفق بوده است.
- استفاده از موتور ACME داخلی (یا DNS-01 از طریق Cloudflare API Token ذخیره‌شده در کاتالوگ Workers برای صدور گواهی Wildcard بدون نیاز به پورت ۸۰).
- پس از ذخیره گواهی جدید، بارگذاری مجدد `RustlsConfig::reload_from_pem_file` روی `axum_server` بدون ری‌استارت پنل.

---

## ۰.۷) آفلاین کامل فونت‌ها و حذف ردپای ثابت برند قدیمی

### مشکل فعلی در کد
- در `crates/didvan-server/src/lib.rs` (خط ۱۳۱)، هدر CSP به `https://fonts.googleapis.com` و `https://fonts.gstatic.com` اجازه می‌دهد و فرانت‌اند فونت را از سرور گوگل لود می‌کند (در ایران کند/مسدود و از نظر مخفی‌کاری نامطلوب).
- از کامیت `41f98a9`، تولیدکننده در `share_uri.rs` و اعتبارسنج در `routes/payload.rs` از نام ثابت `Didvan` استفاده می‌کنند. تغییر برند انجام شده و انتخاب نام از تنظیمات باقی مانده است.

### تغییرات مهندسی
- باندل محلی فایل‌های `woff2` فونت‌های `Geist`، `Geist Mono` و `Vazirmatn` داخل `web/` و حذف کامل `fonts.googleapis.com` و `fonts.gstatic.com` از `index.html` و هدر CSP در `lib.rs`.
- جایگزینی نام گروه `Didvan` در خروجی Clash/Mihomo با مقدار `profile_title` از `SubSettings` (با fallback خنثی مثل `Proxy`) و به‌روزرسانی هم‌زمان validator در `routes/payload.rs` و تست‌های `share_uri.rs`.

---

## ۰.۸) نمایش آپتایم زنده پنل و هسته در کنار آپتایم سرور (Live Panel & Core Uptime)

### مشکل فعلی در کد
- در `crates/didvan-server/src/state.rs` و `routes/system.rs` (`system_version`)، زمان شروع پروسه پنل (`started_at: Instant`) ثبت نمی‌شود و در `OverviewPage` فقط آپتایم سیستم‌عامل هاست نمایش داده می‌شود؛ اپراتور متوجه ری‌استارت ناگهانی سرویس پنل یا ری‌استارت اخیر هسته `Zurvan` نمی‌شود.

### تغییرات مهندسی
- افزودن `pub started_at: Instant` به `AppState` در `crates/didvan-server/src/state.rs`.
- برگرداندن `panel_uptime_secs: state.started_at.elapsed().as_secs()` در `/api/v1/system/version` (کاملاً محلی و بدون هیچ درخواست خارجی به GitHub).
- نمایش هم‌زمان **آپتایم سرور (Host)**، **آپتایم پنل (Panel)** و **آپتایم هسته (`status.health.uptime_secs`)** با فونت `Geist Mono` (`tabular-nums`) در نوار وضعیت `OverviewPage.tsx`.

---

## معیارهای پذیرش و تست (Verification Gate)

- تست یکپارچه در `crates/didvan-server/tests/api_flow.rs`:
  1. درخواست بدون احراز هویت به `/metrics` از IP غیرلوکال ← `401` یا `403`.
  2. درخواست به `/api/v1/users` وقتی `panel_path = "/ops-secret"` است ← `404`، ولی `/ops-secret/api/v1/users` ← معتبر.
  3. با سقف آزمایشی ۶۰ درخواست در دقیقه، ارسال ۶۱ درخواست سریع به `/sub/{token}` ← دریافت `429` + `Retry-After`.
  4. ارسال درخواست دوم به `/sub/{token}` با `If-None-Match` ← `304 Not Modified`.
  5. بررسی DevTools / شبکه در مرورگر: صفر درخواست به `fonts.googleapis.com`، `fonts.gstatic.com` یا `api.github.com` در بارگذاری پیش‌فرض پنل.
  6. بررسی `/api/v1/system/version` و صفحه Overview: نمایش دقیق `panel_uptime_secs` و آپتایم هسته در کنار آپتایم سیستم‌عامل.
- اجرای `pnpm --dir web run build && cargo clippy --offline --workspace --all-targets -- -D warnings && cargo test --offline --workspace`.
