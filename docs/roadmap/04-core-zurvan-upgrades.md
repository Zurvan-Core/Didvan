# موج ۳ — ارتقای مشترک هسته `Zurvan` و پنل `Didvan` (`Zurvan v0.3.0` + `Didvan v0.6.0`)

در [ساخت محلی Split-IP](../split-ip.md) هسته برای هر سمت اتصال‌های XMUX را جدا مدیریت می‌کند. در نود دانلود، `peer.path` مسیر آپلود را برای درخواست داخلی تعیین می‌کند. نتایج این آزمون فقط به XHTTP روی HTTP/2 مربوط است.

## وضعیت هسته در ۲۷ دسامبر ۲۰۲۶

در ساخت مدیریت‌شده، شناسهٔ کامل کامیت آزمودهٔ هسته به گردش‌کار پنل داده می‌شود. راهنمای ساخت در [RustOps](../../RUSTOPS.md) است.

| ترتیب پیشنهادی | وضعیت | شرط تصمیم |
|---|---|---|
| K1 · سازگاری REALITY | اثر شرط انتخاب امضا روی کلاینت واقعی تأیید نشده | گزارش تفکیکی مسیر Rust و ورکر، نسخهٔ کلاینت و نتیجهٔ اتصال |
| K2 · پایداری خروجی‌ها | معافیت در سازندهٔ پیکربندی وجود دارد | آزمون با نام دلخواه قبل و بعد از بارگذاری مجدد |
| K3 · بارگذاری مجدد | تعویض وضعیت و آزمون نشست وجود دارند | انتقال واقعی بدون خرابی داده و اعمال مسیر جدید روی اتصال بعدی |
| K4 · حسابداری چندپروتکلی | محدودیت VLESS در دیدوان برقرار است | تأیید هر پروتکل به‌صورت مستقل روی هسته و عامل، سپس فعال‌سازی در پنل |
| K5 · کارایی XHTTP | تنظیم مستقل XMUX و پنجرهٔ HTTP/2 در کد وجود دارد | مقایسهٔ نسخهٔ فعلی با `d13e06c` تحت بار یکسان و [آزمون بسته‌ها](00-delivery.md) |

K1 و K2 می‌توانند هم‌زمان با موج صفر آغاز شوند. برای K5 هر دو ساخت را با تنظیمات مشترک قابل‌خواندن برای هر دو نسخه اجرا کنید. سپس تنظیم تطبیقی جدید را جدا بسنجید. نرخ انتقال، صدک ۹۵ زمان اولین بایت، حافظه، تعداد اتصال و خطای هر سمت را ثبت کنید. آزمون‌های `windows_follow_demand_with_bounds_and_hysteresis` و `pending_probe_marks_stall_and_a_fast_ack_restores_health` در `zurvan-transport/src/xhttp/adaptive.rs` نقطهٔ شروع‌اند.

## ۳.۰) سازگاری و آزمون رگرسیون هسته

### K1 · انتخاب امضا در REALITY

در `crates/zurvan-tls/src/reality.rs` تابع `RealityEd25519SigningKey::choose_scheme` برای فهرست غیرخالی فاقد `ED25519` مقدار `None` برمی‌گرداند. این مشاهده به‌تنهایی شکست اتصال همهٔ کلاینت‌ها را ثابت نمی‌کند. برای فهرست خالی، دارای الگوریتم مشترک و فاقد آن، نتیجهٔ انتخاب و نتیجهٔ واقعی اتصال را جدا ثبت کنید. فقط در صورت بازتولید ناسازگاری، اصلاح سازگار با مذاکرهٔ TLS را برنامه‌ریزی کنید. در نبود الگوریتم مشترک، رد کنترل‌شدهٔ اتصال را بیازمایید.

### K2 · رفتار Circuit Breaker

در `crates/zurvan-core/src/outbound.rs` تابع `register_shared` ابتدا برای هر خروجی Breaker می‌سازد. در پایان `build_outbounds_full_with_statuses` در `lifecycle.rs`، فراخوانی `disable_breaker` آن را برای انواع Direct، Block، Selector، UrlTest، Fallback و LoadBalance حذف می‌کند. این رفتار به نام خروجی وابسته نیست.

- [ ] از مسیر واقعی ساخت تنظیمات، Direct و Block با نام سفارشی بسازید و نبود Breaker را پیش و پس از reload بررسی کنید.
- [ ] خطاهای متوالی یک مقصد را شبیه‌سازی کنید و دسترسی مستقیم به مقصد سالم دوم را بسنجید. برای یک پروکسی عادی، فعال بودن حفاظت را هم کنترل کنید.

---

## ۳.۱) باز کردن حالت Managed (`ZURVAN_LEDGER` + Edge Nodes) برای پروتکل‌های غیر-VLESS

### ترتیب فعال‌سازی K4

ابتدا VLESS را به‌عنوان شاهد اجرا کنید. سپس Hysteria 2 و AnyTLS را در دو مرحلهٔ جداگانه اضافه کنید. برای هرکدام دو کاربر با سهمیهٔ متفاوت، دو نود و یک عامل آفلاین در نظر بگیرید. مصرف هم‌زمان، قطع در پایان سهمیه، ابطال پس از همگام‌سازی، پایان مجوز در حالت آفلاین و بازیابی پس از راه‌اندازی مجدد را بسنجید. تا رسیدن سیاست جدید یا انقضای مجوز، ابطال فوری روی عامل آفلاین تضمین نمی‌شود.

اگر شمارنده‌ها اختلاف دارند یا عامل قدیمی پروتکل را نمی‌شناسد، تخصیص جدید را متوقف کنید. ابتدا گزارش مصرف و وضعیت مجوزهای قبلی را تطبیق دهید و سپس به آخرین سیاست سازگار برگردید. دفتر کل را حفظ کنید.

### مشکل فعلی
در `didvan/crates/didvan-server/src/sync.rs` (خطوط ۷۲ و ۱۱۰) و `RELEASE.md` (خط ۴۷)، حالت Managed و نودهای ریموت صرفاً به `vless` محدودند. این یعنی نمی‌توان `Hysteria 2`، `AnyTLS`، `TUIC v5`، `Trojan`، `Shadowsocks 2022` یا `WireGuard / AmneziaWG` را با سهمیه واقعی روی ناوگان ریموت اجرا کرد.

### تغییرات مهندسی
1. **در `Zurvan` (`zurvan-core` / `zurvan-proto`):**
   - اتصال لایه حسابداری و رزرو سهمیه SQLite Ledger (`meter.rs` / `policy`) به کلید هویتی یکپارچه کاربر روی سرورهای:
     - `hysteria2` (auth بر اساس `sub_token` / `user_id`)
     - `any-tls` (auth بر اساس `sub_token`)
     - `tuic` (auth بر اساس `uuid:sub_token`)
     - `trojan` (auth بر اساس `sub_token`)
     - `shadowsocks` (2022 per-user PSK)
     - `wire-guard` / `amneziawg` (auth بر اساس `peer public_key` مشتق‌شده)
   - اطمینان از اینکه انقضای Lease، ابطال پس از دریافت سیاست (Revocation) و `unsettled` bytes روی همه این پروتکل‌ها مثل VLESS دقیق و Fail-Closed عمل می‌کنند.
2. **در `didvan` (`sync.rs`):**
   - حذف فیلتر هاردکد `i.protocol == "vless"` در `node_inbounds` و `validate_managed` و جایگزینی با validator مخصوص هر پروتکل مجاز.
   - گسترش `tests/lifecycle.py` برای تست چرخه کامل سهمیه، ریووک و بازیابی روی حداقل `Hysteria 2` و `AnyTLS` در کنار `VLESS`.

---

## ۳.۲) محور سرعت (Speed Engineering)

1. **تایید و بهینه‌سازی `xtls-rprx-vision` + Zero-Copy `splice()` روی REALITY:**
   - مشکل فعلی: در `../Zurvan/crates/zurvan-tls/src/worker.rs`، عبور داده از Unix socket بین `zurvan` و `zurvan-reality` مسیر `splice()` مستقیم و Vision Direct-Copy را می‌شکند.
   - راه‌حل:
     - پشتیبانی از ارسال FD یا اجرای Vision framing به‌گونه‌ای که پس از پایان TLS Inner Handshake (فرمان `PaddingDirect = 0x02` در `zurvan-proto/src/vless/vision.rs`)، استریم به مسیر `LinuxSpliceFastPath` (`zurvan-net/src/offload/splice.rs`) بدون کپی اضافه در userspace تحویل داده شود.
     - تست کامل و Qualify کردن Vision در `tests/lifecycle.py` با Xray `26.12.22`.
2. **پشتیبانی از `TCP Brutal` (`TCP_BRUTAL_PARAMS`) در `zurvan-net`:**
   - افزودن تنظیمات `tcp_brutal = { enabled = true, up_mbps = ..., down_mbps = ... }` در `TcpListenerOptions` و `TcpDialerOptions` (`../Zurvan/crates/zurvan-net/src/options.rs` و `factory.rs`).
   - اعمال `setsockopt(SOL_TCP, TCP_CONGESTION, "brutal")` + `setsockopt(IPPROTO_TCP, TCP_BRUTAL_PARAMS, ...)` روی Linux با fallback خودکار و بی‌خطا به `bbr` اگر ماژول کرنل `brutal` نصب نباشد.
   - اکسپوز در `sockopt_json` اینباند و اوت‌باند Didvan.
3. **UDP GSO / GRO و تیونینگ بافر QUIC:**
   - فعال‌سازی `UDP_SEGMENT` (GSO) و `UDP_GRO` در `zurvan-net` برای `hysteria2`، `tuic`، `masque` و `wire-guard`.
   - قابل تنظیم کردن `initial_stream_receive_window` و `initial_conn_receive_window` (هماهنگ با sing-box v1.15 و Mihomo v1.19.35).
4. **فعال‌سازی واقعی `kTLS` روی اتصالات TLS 1.3 خالص + DNS `serve-stale`:**
   - اتصال `zurvan-net/src/offload/ktls.rs` به مسیر `zurvan-tls` وقتی کرنل از `tls` ULP پشتیبانی می‌کند.
   - افزودن کش `serve-stale` (پاسخ فوری از کش منقضی‌شده همراه با رفرش در پس‌زمینه) در `zurvan-dns/src/cache.rs` برای حذف تاخیر DNS.

---

## ۳.۳) محور تانل ایران ↔ خارج (Tunneling Engineering)

1. **`PROXY protocol v2` (Inbound و Outbound — هماهنگ با Xray v26.12.22):**
   - **در `Zurvan`:**
     - پارس هدر `PROXY protocol v1/v2` در ابتدای اتصال TCP (یا به عنوان Finalmask `proxy-protocol`) با محدودیت امنیتی اکید `trusted_proxy_cidrs` (تا هیچ کلاینت خارجی نتواند IP جعل کند!).
     - جایگزینی `peer_addr` سشن با IP واقعی کاربر برای اعمال دقیق `ip_limit`، قوانین Routing بر اساس `source_ip` و گزارش‌های ترافیک.
     - امکان ارسال هدر `PROXY protocol v2` روی Outboundهای فوروارد/رله.
   - **در `didvan`:** افزودن تنظیم `proxy_protocol` + `trusted_proxy_cidrs` در Inbound/Outbound و تست با HAProxy / نود رله ایران.
2. **معماری رسمی Relay Node (ایران) ← Exit Node (خارج):**
   - ترکیب `reverse.rs` / `xhttp+reality` / `hysteria2` + `PROXY protocol v2` + `observatory` + `no_response_fallback` برای ساخت تانل دوطرفه پایدار بین دو نود تحت مدیریت Didvan با Failover خودکار به سرور خارج دوم.

---

## ۳.۴) محور مستقیم و مخفی‌کاری ۲۰۲۶ (Direct & Anti-DPI)

1. **REALITY پساکوانتومی `ML-DSA-65` (`mldsa65Seed` / `mldsa65Verify` / `pqv=`):**
   - در `Zurvan`:
     - اضافه کردن `mldsa65_seed` به `RealityServerConfig` و ارسال آن در JSON راه‌اندازی `zurvan-reality` (`zurvan-tls/src/worker.rs:45-51`).
     - افزودن تولید جفت کلید `ML-DSA-65` به `zurvan keygen`.
   - در `didvan`:
     - دکمه یک‌کلیک تولید `mldsa65Seed` / `mldsa65Verify` در فرم REALITY (`routes/zurvan.rs::keygen_structured`).
     - صدور پارامتر `pqv=` در لینک VLESS و `mldsa65Verify` در Xray JSON (`share_uri.rs`).
2. **AmneziaWG 2.0 کامل روی `zurvan-proto/src/wireguard.rs`:**
   - پشتیبانی کامل از پارامترهای نسخه 2.0:
     - `Jc`, `Jmin`, `Jmax` (Junk packets)
     - `S1`, `S2`, **`S3` (Cookie reply padding)** و **`S4` (Data packet padding)**
     - **`H1`–`H4` به‌صورت بازه داینامیک (`min-max`)** به‌جای عدد ثابت
     - **`I1` تا `I5` (CPS — Camouflage Packet Sequence)** با presetهای آماده شبیه‌سازی QUIC Initial و DNS
   - تولید کانفیگ استاندارد `.conf` کلاینت AmneziaWG 2.0 و لینک `amnezia://` در `share_uri.rs`.
3. **پلاگین‌های جدید Finalmask سمت سرور (`zurvan-transport/src/finalmask.rs`):**
   - `header-custom` (TCP/UDP با DROP امن بسته‌های بیش از اندازه مطابق Xray PR #7723)
   - `noise` (UDP noise با الگوی تصادفی و reset timer)
   - `sudoku v2` (`tsudoku` هماهنگ با Mihomo v1.19.36)
   - `xdns` (DNS/DoH Finalmask با مدیریت صحیح بستن کانکشن H2 مطابق Xray PR #7717)
   - `turn` (UDP TURN Relay Finalmask از Xray v26.12.22)
4. **به‌روزرسانی uTLS و هدرهای مرورگر (چرخه ۲ هفته‌ای Chrome/Firefox — Xray PR #7259 و #7725):**
   - به‌روزرسانی `zurvan-tls/src/fingerprint.rs` و `utls.rs` به پروفایل‌های Chrome 155+ و Firefox/Edge جدید برای عبور از فیلترهای مبتنی بر اثرانگشت مرورگرهای قدیمی (مثل TSPU).
5. **Server-side ECH (`echServerKeys`) + بهبود NaiveProxy (`UoT` و `connection_rotation_interval`):**
   - تولید و بارگذاری کلید ECH در `zurvan-tls` و keygen در Didvan.
   - افزودن چرخش دوره‌ای کانکشن (`connection_rotation_interval`: ۱۰ دقیقه موبایل / ۳۰ دقیقه دسکتاپ، الهام از sing-box v1.15) و UoT روی NaiveProxy.
6. **ارزیابی و یکپارچه‌سازی آینده‌نگر `TrustTunnel` (Apache-2.0، Rust):**
   - بررسی افزودن inbound/outbound سازگار با `TrustTunnel` (`HTTP/2` + `HTTP/3/QUIC` با تقلید کامل ترافیک مرورگر) به عنوان پروتکل بومی Rust در `zurvan-proto` به عنوان جایگزین فوق‌مقاوم در برابر DPI.

---

## ۳.۵) کنترل سرعت کاربر، آمار زنده و Hot-Reload بدون قطعی

1. **محدودکننده سرعت به ازای کاربر (Per-User Bandwidth Throttling / Mbps Limit):**
   - افزودن `speed_limit_kbps` (یا `down_mbps`/`up_mbps`) به `Grant` و Token Bucket مشترک per-user در `zurvan-core/src/meter.rs`.
   - جلوگیری از اشباع پورت نود توسط یک کاربر پرمصرف بدون قطع کردن اتصال او.
2. **سرعت لحظه‌ای کاربر + تفکیک ترافیک Outbound در REST API هسته:**
   - افزودن نرخ لحظه‌ای `rx_bps` / `tx_bps` برای هر کاربر و شمارنده‌های per-outbound (`direct`, `warp`, `relay`) در پاسخ `/stats` هسته و نمایش در `UsersPage` و `OverviewPage`.
3. **Hot-Reload بدون قطع کانکشن برای Routing / DNS / Outbounds (الهام از PasarGuard v5.5 و S-UI v1.7):**
   - در `zurvan-core/src/lifecycle.rs` تابع `reload_config` تغییرات listenerها را مقایسه می‌کند و با `self.snapshot.store(new_snap)` وضعیت جدید را اعمال می‌کند. آزمون `zero_downtime_hot_reload_100_times_preserves_active_sessions` در `src/lib.rs` نشست ثبت‌شده در tracker را می‌سنجد.
   - برای K3 یک دانلود واقعی با محتوای معلوم برقرار کنید. مسیر را تغییر دهید و صحت محتوای نهایی و نبود اتصال مجدد را بررسی کنید. اتصال دوم باید از مسیر جدید عبور کند. تنظیم نامعتبر باید رد شود و آخرین تنظیم سالم کار کند. تغییر DNS و خروجی را در دو اجرای جدا بسنجید.

---

## معیارهای پذیرش و تست

- `cargo clippy --workspace --all-targets -- -D warnings` و `cargo test --workspace` در هر دو مخزن `Zurvan` و `didvan`.
- نتایج K1 و K2 را از مسیر واقعی ساخت و اجرای هسته ثبت کنید.
- برای سناریوهای زیر، پوشش `tests/lifecycle.py` را گسترش دهید. از کلاینت سازگار هر پروتکل استفاده کنید و نسخهٔ آن را ثبت کنید.
  - VLESS + REALITY + ML-DSA-65 + `xtls-rprx-vision` + `splice()`
  - Hysteria 2 و AnyTLS در حالت Managed Ledger (سهمیه، ریووک، بازیابی)
  - `PROXY protocol v2` (تایید ثبت IP واقعی کلاینت و مسدودسازی spoof از IP نامعتمد)
  - AmneziaWG 2.0 (هندشیک موفق با `I1–I3`، `S3/S4` و بازه `H1–H4`)
  - Hot-Reload قوانین Routing هنگام برقرار بودن جریان دانلود بدون قطع اتصال.
