# Design System: Didvan — Zurvan Core Control Plane

## 0. Dials
VARIANCE: 6 | MOTION: 7 | DENSITY: 8

## 1. Atmosphere
Precision industrial control cockpit built for a pure-Rust proxy core. Matte carbon surfaces (`#1D1D1D`) hold high-contrast off-white data (`#FDFDFD`), anchored by a singular Zurvan Blue (`#007BB5`) for primary actions and active state, Industrial Grey (`#6E6E6E`) for secondary controls and structural hairlines, and Signal Orange (`#F08700`) strictly reserved for errors, warnings, and in-app notification alerts.

## 1b. Signature element (mandatory, exactly one)
**The Signal Rail & Tactile Cockpit** — A spring-driven `#007BB5` active rail (`layoutId`) and asymmetric telemetry cockpit where every interactive button responds with physical press compression (`scale: 0.97`), live metrics tick digit-by-digit (`NumberFlow`), and route changes crossfade cleanly through `AnimatePresence`.
Sustained in: Sidebar navigation rail, primary/secondary action buttons, live host/core telemetry cards, and inline `#F08700` alert banners.

## 2. Palette and roles
- **Carbon Base** (`#1D1D1D`) — Primary canvas background (elevated surface `#242424`, recessed well `#161616`; never `#000000`)
- **Zurvan Blue** (`#007BB5`) — Primary buttons, active navigation rail, focus rings, primary telemetry curves (hover `#0A89C4`)
- **Industrial Grey** (`#6E6E6E`) — Secondary buttons, subtle hairlines (`#6E6E6E/30`), muted metadata, inactive states
- **Signal Orange** (`#F08700`) — Errors, warnings, destructive actions, in-website notification banners and alert toasts
- **Crisp White** (`#FDFDFD`) — Primary typography, active icons, tabular telemetry readouts

## 3. Typography
- Display & UI: `Geist` — tight tracking, weight-based hierarchy, sentence case (no all-caps label spam)
- Mono: `Geist Mono` — all numbers (`tabular-nums`), PIDs, IPs, keys, log lines, and CLI output
- Banned: `Inter`, serif fonts in dashboard UI, gradient text headers
- **Bilingual FA/RTL + EN/LTR parity:** Every UI page must ship full Persian (`fa`, RTL, `Vazirmatn`) and English (`en`, LTR, `Geist`) parity, use logical CSS spacing and alignment (`ms-*`, `me-*`, `ps-*`, `pe-*`, `text-start`, `text-end`), flip slide-over drawers by `dir`, and wrap technical tokens (IPs, CIDRs, URIs, `host:port`, latencies such as `28ms`) in `dir="ltr"`.
  Why: *inferred:* Didvan operators work in both Persian (RTL) and English (LTR) daily; omitting `dir="ltr"` reverses units/values (e.g., `ms19`), and hardcoded English breaks Persian workflows.
  Source (2026-12-26): "با داده واقعی و فارسی/RTL + انگلیسی سازگار"

## 4. Components
- Buttons: `motion.button` with `whileTap={{ scale: 0.97 }}` and pointer-gated hover; `#007BB5` primary, `#6E6E6E` secondary, `#F08700` warning/danger. No outer neon glow.
- Surfaces: Flat `#242424` panels with crisp `1px solid rgba(110, 110, 110, 0.28)` borders; no generic drop shadows.
- Inputs: Label above, focus ring in `#007BB5`, inline error below in `#F08700`.
- Loaders: Layout-matched skeleton bars in `#2A2A2A` pulsing smoothly; never generic spinners.
- Empty & Error states: Actionable empty prompts and inline `#F08700` error banners stating what failed and how to recover.
- **No raw `*_json` inputs in CRUD/configuration forms:** Never expose raw `match_json`, `settings_json`, `config_json`, `tls_json`, or `transport_json` text inputs to users; always render structured typed fields, visual chip builders, or URI importers and serialize to JSON underneath while preserving unknown extra keys. Raw config editing belongs exclusively in `ConfigIdePage.tsx`. Enforced by `npm --prefix web run check:ui-taste`.
  Why: Operators expect real protocol fields, presets, and link import rather than hand-writing raw JSON blobs in CRUD forms.
  Source (2026-12-26): "فرم‌ها JSON خام می‌گیرند (مثل match_json و settings_json)، فیلدهای واقعی پروتکل/Import لینک ندارند" + "فرم ویژوال Rule Builder بدون JSON خام"

## 5. Layout
- **Overview / telemetry dashboards only:** Asymmetric 12-column CSS Grid (5/7 and 7/5 splits; no rows of identical cookie-cutter cards).
- **CRUD & management pages use the Ledger layout:** Always structure panel management views with a wrapping top scope/filter ribbon, segmented tabs, a full-width operational table or list, and a slide-over Vaul `Drawer` (`EditorDrawer`) for create/edit — never a persistent side-by-side creation form or a split-pane workbench.
  Why: Persistent side forms make the workspace cluttered and stiff; a full-width Ledger table with slide-over drawers keeps the whole panel familiar and operational (like PasarGuard and 3X-UI).
  Source (2026-12-26): "فرم ثابت کنار صفحه محیط را شلوغ و خشک کرده است" + "داخل Drawer یا Modal تمیز" + "Ledger خوبه برای کل پنل"
- **Operational list first, graph second:** On any page combining an editable table/list with a visual canvas (`ReactFlow`, globe, topology diagram), the actionable list/table is always the first default tab and the graph is a secondary tab.
  Why: *inferred:* Daily operator tasks center on scanning, toggling, reordering, and editing records; leading with a canvas adds an extra click before every routine action.
  Source (2026-12-26): "تب اول Routing به‌جای لیست قوانین، گراف ReactFlow است" + "آشنا و عملیاتی مثل PasarGuard و 3X-UI"
- **Explicit Node & Inbound scope visibility:** Every fleet-scoped management view always provides a wrapping top Node scope ribbon (`All Nodes` + individual nodes with `CountryFlag` and count) and renders explicit Node and Inbound scope badges on every row/card.
  Why: Without a top Node filter and per-row scope badges, operators cannot tell which Node or Inbound executes a given configuration.
  Source (2026-12-26): "در UI فعلی مشخص نیست هر Outbound و هر قانون Routing روی کدام Node و برای کدام Inbound اجرا می‌شود" + "انتخابگر شفاف Node (همه نودها یا نودهای خاص)، انتخاب چندتایی Inbound"
- Full viewport uses `min-h-[100dvh]`, never `h-screen`.
- Collapses cleanly to single column below `768px` with zero horizontal scroll.

## 6. Motion
- Primary engine: `motion` (`motion.dev` v15, hardware-accelerated transforms) + `@number-flow/react` + `@formkit/auto-animate`.
- Curves: `--ease-out: cubic-bezier(0.23, 1, 0.32, 1)`, `--ease-in-out: cubic-bezier(0.77, 0, 0.175, 1)`, `--ease-drawer: cubic-bezier(0.32, 0.72, 0, 1)`.
- Springs: `{ type: "spring", stiffness: 420, damping: 32 }` for tab rail & tactile controls; `{ type: "spring", stiffness: 320, damping: 28 }` for surfaces.
- Only `transform`, `opacity`, and subtle `filter: blur(2px)` on crossfades. Never `scale(0)`. Never `transition: all`.
- Global `<MotionConfig reducedMotion="user">` wrapper.

## 7. Anti-patterns (BANNED)
No `Inter`. No `#000000`. No purple/emerald/neon glows. No `scale(0)` entrances. No `ease-in` on UI. No `transition: all`. No `h-screen`. No emojis. No three identical cards. No generic placeholder names or AI copy cliches.
