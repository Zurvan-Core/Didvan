<div dir="rtl">

# دیدوان

[English](README.md)

<p align="center">
  <a href="https://zurvan-core.github.io/fa/docs/panel/installation"><img src="docs/images/didvan-banner.png" alt="Didvan" width="640"></a>
</p>

<p align="center">
  <a href="https://zurvan-core.github.io/docs/panel/installation">Documentation</a> ·
  <a href="https://zurvan-core.github.io/fa/docs/panel/installation">مستندات فارسی</a> ·
  <a href="https://zurvan-core.github.io/docs/introduction/quick-start">Build guide</a> ·
  <a href="https://github.com/Zurvan-Core/thehole-tunnel">TheHole Tunnel</a>
</p>

## تصاویر دیدوان

[![کاربران، مسیریابی، پورتال فارسی و ورود دیدوان](docs/images/showcase.png)](https://zurvan-core.github.io/fa/)

این تصاویر با داده‌های آزمایشی از شاخهٔ `master` گرفته شده‌اند. برای [مدیریت تونل از دیدوان](https://zurvan-core.github.io/fa/docs/tunnel/didvan)، پنل و عامل‌های سازگار را نصب کنید.

[کاربران](docs/images/screenshot-users.png) · [مسیریابی](docs/images/screenshot-routing.png) · [پورتال فارسی](docs/images/screenshot-portal-fa.png) · [ورود](docs/images/screenshot-login.png) · [ثبت تونل](docs/images/screenshot-tunnels.png)

## معرفی

**دیدوان (`Didvan`)** یک کنترل‌پلین خودمیزبان و memory-safe به زبان **Rust** (`axum`، `tokio`، `sqlx` با SQLite WAL) همراه با رابط وب داخلی **React 19 + TypeScript + Vite** است. این پنل برای مدیریت کاربران، سهمیه ترافیک، ناوگان چندنودی، روتینگ و اوت‌باندهای یکپارچه، هاست‌ها، سابسکریپشن‌ها و رله اختیاری Cloudflare Worker روی هسته [**Zurvan**](https://github.com/Zurvan-Core/Zurvan) طراحی شده است.

> **مرز معماری:** دیدوان فقط روی کنترل دسترسی، مدیریت ناوگان، روتینگ و حسابداری تمرکز دارد. فروش، پرداخت، کیف‌پول و ربات فروشگاه باید در سرویس مستقل و از طریق Provisioning API متصل شوند.

---

## معماری

```mermaid
flowchart LR
    U["Client Apps / Portal"] -->|"HTTPS /sub &amp; /portal"| P["Didvan Control Plane"]
    U -->|"WSS / XHTTP / REALITY"| E["Edge Nodes (Zurvan + didvan-agent)"]
    CF["Cloudflare Worker (optional WSS)"] -->|"Origin TLS + Header Auth"| E
    P <-->|"Lease Sync &amp; Ledger Snapshots"| E
    P --- DB[("SQLite WAL + AES-256-GCM Vault")]
    E --- LD[("ZURVAN_LEDGER (SQLite)")]
```

---

## قابلیت‌های کلیدی

### ناوگان، حسابداری و پایداری
- **دفتر کل ضدکرش SQLite (`ZURVAN_LEDGER`):** صدور مجوزهای زمان‌دار (Lease) با رزرو اتمی سهمیه، تایید مصرف واقعی، ردیابی بایت‌های `unsettled` و زنجیره سیاست (Policy Chain).
- **مدیریت نودهای ریموت (`didvan-agent`):** پین‌کردن IP/CIDR مجاز نود (`allowed_ips_json` با ثبت لاگ `agent.ip_rejected`)، چرخش یک‌کلیکی کلید `edge:<node_id>` و قطع خودکار دسترسی در صورت انقضای Lease.
- **پخش مرحله‌ای و پایش سلامت:** بازبینی Staged Rollout، پروب مسیر و دیسپچر هشدار با Cooldown (`node_offline`، `node_quota`، `user_expired`، `user_limited`، `admin_login_failed`).

### روتینگ، اوت‌باند و پروتکل‌ها
- **Ledger Routing و Outbounds با اسکوپ نود:** تعیین شفاف نود هدف (`همه نودها` یا نودهای خاص)، انتخاب چندتایی Inbound، فرم ویژوال Rule Builder بدون نیاز به JSON خام، Presetهای یک‌کلیکی و ایمپورت از لینک (`vless://` و `hy2://`).
- **پشتیبانی از بیش از ۲۰ پروتکل از طریق `Zurvan`:** `VLESS` (ورکر رسمی REALITY، رمزنگاری پساکوانتومی `mlkem768x25519plus`، `XHTTP` و `Split-IP`)، `VMess`، `Trojan`، `Shadowsocks 2022`، `Hysteria 1/2` (Salamander و Port Hopping)، `TUIC v5`، `AnyTLS`، `Naive`، `ShadowTLS`، `WireGuard`، `MASQUE`، تونل‌های DNS و `FinalMask`.
- **رله اختیاری Cloudflare Worker over WSS:** مدیریت کامل ورکر از داخل پنل (`worker/README.md`) متصل به یک Origin ثابت HTTPS.

### کاربران، هاست‌ها و سابسکریپشن
- **مدیریت کاربر:** یادداشت کاربر (CRUD، جستجو، بکاپ/بازیابی)، مودال ۴تب (`Subscription & QR`، `Devices (HWID)`، `Fetch History`، نمودار ترافیک `24h`/`7d`/`30d` با پاکسازی خودکار بالای ۳۵ روز)، فیلترهای هم‌زمان و خروجی امن CSV/JSON.
- **هاست‌ها و سابسکریپشن چندفرمتی:** تنظیمات Mux و TLS Fragment به‌ازای هر Host (در `xray`، `singbox` و لینک VLESS)، مرتب‌سازی اولویت با Drag &amp; Drop، ابزار پیش‌نمایش چندفرمتی و پورتال دوزبانه فارسی/انگلیسی (RTL) همراه با ۸ دیپ‌لینک کلاینت.

### امنیت و تجربه کاربری
- **احراز هویت سخت‌سازی‌شده:** هش Argon2id، Passkey/WebAuthn و TOTP 2FA، محافظت CSRF، کنترل دسترسی RBAC (شامل کلیدهای محدود `provisioning`) و گاوصندوق رمزنگاری‌شده AES-256-GCM.
- **رابط تمام‌آفلاین:** ادیتور Monaco باندل‌شده محلی (`worker-src 'self' blob:`)، پشتیبانی کامل فارسی (RTL) و انگلیسی (LTR) و بیلد code-split داخل باینری Rust.

---

## راه‌اندازی هماهنگ

این امکانات به شاخهٔ `master` اضافه شده‌اند و در آرشیو نسخهٔ ۰٫۱٫۱ وجود ندارند. برای آزمایش از ساخت هماهنگ دیدوان، عامل و [Zurvan](https://github.com/Zurvan-Core/Zurvan) و یک دیتابیس جدا استفاده کنید. پیش از هر ارتقا، دیتابیس، کلیدها و دفتر مصرف همهٔ نودها را پشتیبان بگیرید. [مراحل ارتقا و بازگشت](RELEASE.md) و [تنظیم مستقل دو سمت Split-IP](docs/split-ip-fa.md) را بخوانید.

## ساخت و راستی‌آزمایی

<div dir="ltr">

```bash
export CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8
pnpm --dir web install --frozen-lockfile
pnpm --dir web run build
cargo build --workspace --locked --release
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
bash packaging/package-release.sh
```

</div>

---

## مستندات و نقشه راه


| سند | توضیح |
| :--- | :--- |
| [docs/getting-started.md](docs/getting-started.md) | نصب از آرشیو ریلیز، استقرار Docker/RustOps، دستورات CLI و اولین ورود |
| [docs/roadmap/README.md](docs/roadmap/README.md) | نقشه راه کامل مهندسی (موج‌های ۰ تا ۳: هاردنینگ، Xray v26/SRR/QC، ناوگان/Smart IP Limit و ارتقای `Zurvan`) |
| [RUSTOPS.md](RUSTOPS.md) | ساخت ایمیج، شبکه خصوصی و استقرار RustOps |
| [RELEASE.md](RELEASE.md) | راه‌اندازی managed ledger، بازیابی و محدودیت‌های تست |
| [راهنمای فارسی](docs/split-ip-fa.md) و [نمونه‌های JSON](docs/split-ip.md) | راهنمای Split-IP با XHTTP، TLS و REALITY |
| [worker/README.md](worker/README.md) | راهنمای Cloudflare Worker over WSS |
| [docs/api-reference.md](docs/api-reference.md) | مستندات REST و Provisioning API |
| [docs/configuration-env.md](docs/configuration-env.md) | مرجع متغیرهای محیطی سرور و ایجنت |
| [docs/security-auth.md](docs/security-auth.md) | احراز هویت، RBAC، Passkey، TOTP و فایروال `nftables` |

---

## امنیت و مشارکت

- **گزارش آسیب‌پذیری امنیتی:** issue عمومی باز نکنید؛ از طریق [GitHub Security Advisories](https://github.com/Zurvan-Core/Didvan/security/advisories/new) محرمانه گزارش دهید ([SECURITY.md](SECURITY.md)).
- **مشارکت:** پیش از ارسال PR، فایل‌های [CONTRIBUTING.md](CONTRIBUTING.md) و [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) را مطالعه کنید.

---

## لایسنس و منبع

منتشرشده تحت لایسنس **GNU Affero General Public License v3.0** ([LICENSE](LICENSE)).


</div>
