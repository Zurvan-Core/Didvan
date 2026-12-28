# موج ۲ — مدیریت هوشمند ناوگان، `didvan-agent` ریموت، پایداری و اتوماسیون (`v0.5.0`)

این موج مشکلات واقعی کار با چند نود در تولید را حل می‌کند: تکه‌تکه شدن حجم کاربر بین نودها، کور بودن کنترلر نسبت به نود ریموت، فیلتر شدن ناگهانی تارگت REALITY، کثیف شدن IP خروجی نودها و نبود بکاپ خارج از سرور.

---

## ۲.۱) تقسیم پویای سهمیه بین نودها (Dynamic Quota Rebalancing / Water-Filling)

### مشکل فعلی
طبق [محدودیت‌های انتشار](../../RELEASE.md#qualification-limits)، سهمیهٔ حجمی کاربر بین نودهای مالک به‌صورت ایستا تقسیم می‌شود. در [جفت Split-IP](../split-ip-fa.md) فقط A مالک حساب است. B سهم جداگانه‌ای نمی‌گیرد. هزینهٔ انتقال بین نودها را در سنجه‌های شبکه ثبت کنید تا دانلود دوباره از سهمیهٔ کاربر کم نشود.

### طراحی مهندسی
- جایگزینی تخصیص ایستای `1/N` با **برش پویا (Adaptive Rolling Slice)** هنگام صدور Lease در `crates/didvan-server/src/sync.rs` و `didvan-db/src/fleet.rs`:
  - محاسبه باقیمانده کل کاربر: `remaining = max(0, user_limit - sum_confirmed_all_nodes - sum_unsettled_all_nodes)`.
  - تخصیص سقف هر نود در Lease فعلی:
    - اگر کاربر فقط روی ۱ نود فعال است ← کل `remaining`.
    - اگر روی چند نود است ← نودهایی که در ۵ دقیقه اخیر ترافیک داشته‌اند برش بزرگ‌تری بگیرند (`min(remaining, max(slice_floor, remaining * 0.5))`) و نودهای بیکار برش آماده (مثلاً `min(remaining, slice_floor)` با کف قابل تنظیم مثلاً `512MB` یا `1GB`).
  - هم‌زمان با دریافت هر `agent/traffic/snapshot` (هر ۱۵ ثانیه)، اگر نودی به ۷۵٪ برش فعلی خود رسید و `remaining > 0` بود، بلافاصله در sync بعدی برش آن شارژ شود.
  - حفظ کامل ویژگی fail-closed: در صورت قطع ارتباط نود، سقف نود از برش صادرشده تجاوز نمی‌کند (بیشترین خطای احتمالی در قطعی هم‌زمان همه نودها محدود و کنترل‌شده است).

---

## ۲.۲) REALITY Auto-Fallback (`spare_targets`) + Validate-Before-Swap

### الف) REALITY Auto-Fallback (الهام از 3X-UI v3.12)
- افزودن آرایه `spare_targets` (لیست جفت‌های `{ dest, server_names }`) به `tls_json` اینباندهای REALITY.
- افزودن تسک دوره‌ای (قابل تنظیم، مثلاً هر ۵ دقیقه) که با همان منطق `reality_check` سلامت `dest` فعلی را روی نود محلی (و از طریق ایجنت روی نودهای ریموت) می‌سنجد.
- اگر `dest` فعلی در ۳ پروب متوالی شکست خورد (Timeout، Reset، TLS نامعتبر یا تغییر نسخه TLS < 1.3):
  - پنل به‌صورت خودکار اولین `spare_target` سالم را جایگزین می‌کند، کانفیگ را hot-reload/sync می‌کند، سابسکریپشن‌ها را آپدیت می‌کند و هشدار `reality_target_swapped` می‌فرستد.

### ب) Validate-Before-Swap + Rollback خودکار + بستن یک‌کلیک SSRF
- در `sync.rs` و `routes/zurvan.rs`:
  - قبل از جایگزین کردن فایل کانفیگ و ری‌استارت/ریلود هسته، اجرای `zurvan check --config <temp_path>` و بررسی عدم تداخل پورت.
  - اگر ریلود یا healthcheck پس از ریلود شکست خورد، بازگشت خودکار به آخرین `config_revision` سالم و ثبت رویداد `core.reload_rollback` در `audit_logs`.
- افزودن کلید یک‌کلیک (و پیش‌فرض برای نصب جدید) **Block Private / Loopback / CGNAT / Cloud Metadata** (`127.0.0.0/8`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `100.64.0.0/10`, `169.254.0.0/16`, `::1/128`, `fc00::/7`, `fe80::/10`) روی قوانین Routing.

---

## ۲.۳) صف دستور ریموت و تله‌متری پیشرفته در `didvan-agent`

### مشکل فعلی
در `crates/didvan-agent/src/main.rs`، ایجنت فقط `heartbeat`، `traffic/snapshot` و `sync` می‌زند و کنترلر هیچ دیدی به لاگ، کانکشن‌های فعال، ری‌استارت هسته، آپدیت geofile یا وضعیت کرنل نود ریموت ندارد.

### تغییرات مهندسی
1. **صف دستور سبک داخل `AgentSyncResponse` (`pending_commands`):**
   - دستورات پشتیبانی‌شده با `command_id` و بازگرداندن نتیجه در heartbeat/ack بعدی:
     - `restart_core`
     - `kill_session { session_id }`
     - `refresh_geofiles { urls }`
     - `run_geocheck`
     - `fetch_logs { lines }`
     - `list_connections`
     - `update_tls_cert { domain, cert_pem_enc, key_pem_enc }` (توزیع امن گواهی‌های تمدیدشده به نودها)
2. **گزارش سلامت سیستم‌عامل نود (Node Kernel & Clock Doctor) در Heartbeat:**
   - افزودن فیلدهای سبک به `AgentHeartbeatRequest`:
     - `node_unix_ts` ← کنترلر اختلاف ساعت (`abs(controller_ts - node_unix_ts)`) را محاسبه می‌کند و اگر بیش از **۱۰ ثانیه** بود هشدار Critical `node_clock_drift` می‌دهد (حیاتی برای REALITY و انقضای Lease!).
     - `tcp_cc` (مثلاً `bbr` یا `cubic`)، `qdisc` (`fq`)، `ktls_loaded` (`bool`)، `ulimit_nofile`، `rmem_max`، `wmem_max` و `core_version`.
   - نمایش وضعیت سلامت کرنل و پیشنهاد یک‌خطی `sysctl` در کارت نود در UI.

---

## ۲.۴) Node GeoCheck (پروب تمیزی IP و سرویس‌های تحریمی)

الهام از `remnawave/geocheck`:
- اجرای پروب دوره‌ای (مثلاً هر ۶ ساعت یا دستی از UI نود) روی هسته محلی و از طریق دستور `run_geocheck` روی نودهای ریموت:
  - بررسی دسترسی و وضعیت بلاک/کپچا برای: **OpenAI/ChatGPT**، **Google/Gemini**، **Cloudflare Trace/Score**، **YouTube**، **Netflix** و **ASN / IP Type (Datacenter vs Residential)**.
- ذخیره آخرین نتیجه در جدول `node_geochecks` و نمایش تمیز روی کارت هر نود.
- در صورت کثیف شدن IP نود برای OpenAI/Google، نمایش پیشنهاد مستقیم ساخت/اتصال قانون Routing به Outbound `warp-exit` برای همان نود.

---

## ۲.۵) سیاست هوشمند و پایدار محدودیت IP در کل ناوگان (Fleet Smart IP-Limit) و هشدار Spike

الهام‌گرفته از UX سیاست IP Limit دیدوان (`6567551`) با **حذف کامل باگ نگهداری وضعیت در RAM (`OnceLock<Mutex>`)** که هنگام ری‌استارت پنل کاربران را برای همیشه در حالت `suspended` قفل می‌کرد:

1. **تجمیع IP فعال در کل ناوگان + آستانه حذف خطای کاذب:**
   - ایجنت‌ها در heartbeat، خلاصه `(user_id -> [(client_ip, window_bytes)])` فعال در پنجره تشخیص (`detection_window_secs`، پیش‌فرض `180s`) را گزارش دهند و کنترلر آن‌ها را با سشن‌های نود محلی تجمیع کند.
   - یک IP فقط زمانی جزو سهمیه هم‌زمان شمرده شود که مصرفش در پنجره از `min_active_traffic_mb` (مثلاً پیش‌فرض قابل تنظیم `50MB` یا `100MB`) عبور کرده باشد تا سوییچ سریع موبایل دیتا ↔ وای‌فای یا Background Prefetch کلاینت‌ها باعث بن کاذب نشود.
2. **ذخیره‌سازی ضدکرش در SQLite (نه در RAM) + اکشن‌های ترکیبی:**
   - ذخیره وضعیت محدودیت موقت در SQLite (`ip_ban_until`, `ip_cooldown_until`, `pre_ban_status`) تا در صورت ری‌استارت یا کرش پنل، آزادسازی خودکار (`auto-unban`) و بازگشت به وضعیت قبلی ۱۰۰٪ تضمین شود.
   - سیاست قابل تنظیم در `PanelSettingsPage` (`GET/PUT /api/v1/system/ip-limit-policy`):
     - `default_ip_limit` (وقتی `user.ip_limit == 0` است یا سقف پیش‌فرض گروه)
     - `min_active_traffic_mb`, `detection_window_secs`, `ban_minutes`, `cooldown_minutes` (جلوگیری از Flapping و بن‌های پیاپی)
     - `action`: `kill_excess` | `temp_ban` | `sub_notice` | `both` (`temp_ban` + نمایش پیام شمارش معکوس `{minutes}` در تمام فرمت‌های سابسکریپشن + ثبت هشدار `user_ip_abuse`).
3. **هشدار مصرف ناگهانی (Traffic Spike / Burst Alert):**
   - تنظیم آستانه در پنل (مثلاً مصرف بیش از `X` گیگابایت توسط یک کاربر در ۱۰ دقیقه).
   - تریگر هشدار `user_traffic_spike` جهت شناسایی سریع لینک‌های لورفته.

---

## ۲.۶) بکاپ خودکار خارج از سرور (Off-Site Backup)، Geofile خودکار و وب‌هوک HMAC

1. **Off-Site Encrypted Backup:**
   - پس از تولید بکاپ محلی با `SQLite VACUUM INTO` و رمزنگاری با کلید vault، آپلود خودکار به مقصدهای قابل انتخاب در `SystemPage`:
     - **S3-Compatible / Cloudflare R2** (بدون وابستگی سنگین، با امضای SigV4 مستقیم روی `reqwest`)
     - **Telegram Bot `sendDocument`** به چت/کانال خصوصی ادمین (با چک سقف ۵۰MB تلگرام)
   - همراه با retention تعداد بکاپ‌های نگهداری‌شده و تست یک‌کلیکی اتصال.
2. **کاتالوگ، وضعیت و توزیع خودکار GeoSite / GeoIP و Rule-Setهای ایران:**
   - نمایش وضعیت دقیق هر Rule-Set در صفحه Unified Ledger Routing (`installed`, `rule_count`, `updated_at`) با پریست ۱-کلیکی لیست‌های ایران (`Iran-v2ray-rules`: مسدودسازی تبلیغات، فیشینگ/بدافزار، مستقیم/مسدود کردن دامنه‌های `.ir` و IPهای ایران).
   - کامپایل اتمیک به فرمت `.zrs` و توزیع خودکار به تمام نودهای Edge از طریق فرمان `refresh_geofiles` (رفع نقص `smart_routing.rs` دیدوان که فایل‌ها را فقط در `cwd/rulesets` سرور پنل می‌نوشت و نودهای ریموت را بی‌نصیب می‌گذاشت) + کرون روزانه/هفتگی قابل تنظیم.
3. **Outbound Webhooks با امضای HMAC-SHA256:**
   - برای اتصال تمیز ربات فروش یا پنل بیلینگ خارجی بدون آلوده کردن Didvan:
     - رویدادها: `user.created`, `user.expired`, `user.limited`, `user.near_expiry`, `user.ip_abuse`, `user.traffic_spike`, `node.offline`, `node.recovered`, `node.quota_warning`, `reality.swapped`.
     - هدرهای امضا: `X-Didvan-Event`, `X-Didvan-Timestamp`, `X-Didvan-Signature: sha256=<hmac>`.
     - صف ارسال با Retry نمایی (۳ تلاش) و لاگ وضعیت آخرین ارسال.
4. **ارتقای `/api/v1/system/version` و سوییچر اتمیک و تاییدشده نسخه هسته (`Zurvan` + `zurvan-reality`):**
   - افزودن `git_sha`، `build_timestamp` و `panel_uptime_secs` به `/api/v1/system/version`.
   - سوییچر/آپدیتر اختیاری هسته از ریپوی رسمی `Zurvan-Core/Zurvan` (فقط با درخواست دستی اپراتور، بدون ترافیک پس‌زمینه ناخواسته):
     - دانلود آرشیو ریلیز منطبق با معماری سرور (`x86_64` / `aarch64`) **به همراه فایل `SHA256SUMS`** و تایید اجباری هش SHA-256 پیش از استخراج (رفع نقص Supply-Chain در `zurvan_switch` دیدوان).
     - استخراج هم‌زمان هر دو باینری `zurvan` و ورکر همراه `zurvan-reality`، اجرای تست سلامت `--version` روی باینری جدید، تهیه بکاپ `.bak`، جابه‌جایی اتمیک (`rename`) و **Rollback خودکار** هر دو باینری اگر `supervisor.restart()` یا healthcheck پس از استارت شکست خورد.
     - امکان ارسال فرمان ارتقای مشابه (`switch_core_version { tag, sha256 }`) به نودهای Edge از طریق `pending_commands`.

---

## ۲.۷) مولد کانفیگ و عیب‌یاب دوطرفه تانل بین نودها (Tunnel Wizard & Agent-Side Probe)

جایگزین مهندسی‌شده و امن برای `tunnels.rs` دیدوان (بدون ذخیره پسورد SSH در پنل و بدون خطای کاذب پروب از سرور پنل):

1. **مولد قالب آماده تانل ایران ↔ خارج:**
   - تولید کانفیگ و دستورات آماده راه‌اندازی برای حامل‌های مرسوم (`Backhaul`, `WatTunnel`, `BackPack`, `C-Tunnel`, `Rathole`, `WireGuard`, `HAProxy`) در کنار تانل بومی `Zurvan` (`Reverse Tunnel` / `XHTTP + REALITY`) بر اساس IP، پورت و ترنسپورت نود مبدا و مقصد.
2. **پروب واقعی از دید ایجنت نود مبدا (`probe_tunnel_target` در `pending_commands`):**
   - به‌جای اینکه سرور پنل مستقیماً به پورت تانل `TcpStream::connect` بزند (که وقتی پنل روی سرور سوم است یا فایروال مقصد فقط به IP نود ایران اجازه می‌دهد خطای کاذب می‌دهد)، دستور تست اتصال به `didvan-agent` نود مبدا فرستاده می‌شود تا:
     - هم شنود پورت ورودی محلی (`127.0.0.1:listen_port`) روی نود مبدا بررسی شود؛
     - هم دسترسی و RTT واقعی از **نود مبدا به `dst_ip:target_port`** اندازه‌گیری شود.
   - نمایش وضعیت دقیق (`Active` / `Degraded` / `Error`) به همراه راهنمای عیب‌یابی دوزبانه (فایروال `ufw`/`nftables`، باز بودن UDP/ICMP، یا خاموش بودن سرویس حامل روی مبدا).

---

## معیارهای پذیرش و تست

- تست‌های واحد برای الگوریتم Dynamic Quota Rebalancing (کاربر روی ۵ نود بتواند ۱۰۰٪ سهمیه را روی ۱ نود مصرف کند بدون تجاوز از سقف کل).
- تست یکپارچه برای `AgentSyncResponse.pending_commands` و گزارش اختلاف ساعت NTP (>۱۰ ثانیه ← تولید هشدار `node_clock_drift`).
- تست واحد برای امضای `X-Didvan-Signature` وب‌هوک HMAC و تست Retry در صورت `500`.
- تست یکپارچه برای REALITY Auto-Fallback با یک سرور mock محلی که عمداً fail می‌شود و جابه‌جایی به `spare_targets[0]` را تایید می‌کند.
- تست پایداری Smart IP Limit پس از ری‌استارت سرویس پنل: کاربری که تحت `temp_ban` قرار گرفته، پس از ری‌استارت پروسه سرور و گذشت `ban_minutes` به‌صورت خودکار به وضعیت `active` برگردد و در طول بن پیام `Sub Notice` دریافت کند.
- تست واحد برای سوییچر هسته: رد شدن آرشیو با `SHA256` نامعتبر و Rollback خودکار به باینری `.bak` در صورت خروج غیرصفر باینری جدید.
