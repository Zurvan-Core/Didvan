# Agent Rules — Didvan

Before building or changing UI, read DESIGN.md.

## 1. Code Comments (Strictly Forbidden)

- No comments, comment blocks, doc comments, inline comments, TODO/FIXME notes, or any other sort of comment are allowed anywhere in the code.
- Never write `//`, `/* ... */`, `///`, `//!`, `#` (in code/scripts), `<!-- ... -->`, or any other language-specific comment syntax in source files.
- Keep all code self-explanatory through clear naming and structure only.

## 2. Strict UI Component Rule (No Made-Up UI)

- NEVER invent raw hand-rolled UI primitives, native OS `<select>` dropdowns, native `<input type="checkbox">` tick toggles, unstyled modals, or AI-slop widgets from scratch.
- ALWAYS use `<Switch />` (`@base-ui/react/switch`, wide pill thumb) for boolean toggles and `<AppSelect />` (`@radix-ui/react-select`) for dropdowns, re-tokenized strictly to Didvan's 5-color palette.
- Every UI layer has one dedicated source:

| Space | Approved Source | URL |
| :--- | :--- | :--- |
| Core App Shell, Select, Dialog, Tabs, Primitives | **shadcn/ui** (`@radix-ui/*`) | https://ui.shadcn.com |
| Precision Forms & Copyable Credential Inputs | **Origin UI** | https://originui.com |
| High-Density Data Tables | **TanStack Table** | https://tanstack.com/table |
| Enterprise Table Toolbars & Workflow Chrome | **Kibo UI** | https://kibo-ui.com |
| Executive KPI & Quota Summary Cards | **Tremor** | https://tremor.so |
| Real-Time 1s Telemetry Charts | **Apache ECharts** | https://echarts.apache.org |
| Visual Routing Pipeline & Topology | **React Flow** (`@xyflow/react`) | https://reactflow.dev |
| 3D Global Fleet & GeoIP Globe | **COBE** | https://cobe.vercel.app |
| Raw Config & Rule-Set IDE | **Monaco Editor** | https://microsoft.github.io/monaco-editor |
| Live Log Console & Diagnostic Terminal | **xterm.js** | https://xtermjs.org |
| Global Command Palette (`⌘K`) | **cmdk** | https://cmdk.paco.me |
| Slide-Over Resource Inspection Drawers | **Vaul** | https://vaul.emilkowal.ski |
| Async Event & System Toasts | **Sonner** | https://sonner.emilkowal.ski |
| Multi-Pane Split Workspaces | **react-resizable-panels** | https://react-resizable-panels.vercel.app |
| Login & Public Portal Accents | **Magic UI** | https://magicui.design |
| Iconography & Client Badges | **Lucide Icons** + **Simple Icons** | https://lucide.dev |

## 3. Approved Motion Sources & Rules

| Role | Approved Source | URL |
| :--- | :--- | :--- |
| Primary Physics, Springs, Layout & Transitions | **Motion (`motion.dev` v15)** | https://motion.dev |
| Digit-by-Digit Live Telemetry Counters | **NumberFlow** (`@number-flow/react`) | https://number-flow.barvian.me |
| Zero-Config List & Row Reorder Transitions | **AutoAnimate** (`@formkit/auto-animate`) | https://auto-animate.formkit.com |
| Restrained SaaS Motion Primitives | **Motion Primitives** | https://motion-primitives.com |
| Animated shadcn Primitives | **Animate UI** | https://animate-ui.com |
| Hero / Portal Creative Motion | **React Bits** | https://reactbits.dev |

- Every interactive action, tab switch, modal open/close, and conditional settings panel MUST animate smoothly (`AnimatePresence`, `layoutId`, `whileTap={{ scale: 0.97 }}`).
- Never animate from `scale(0)` — start from `scale(0.95–0.97)` + `opacity: 0`.
- Never use `ease-in` on UI entrances; use `--ease-out: cubic-bezier(0.23, 1, 0.32, 1)` or springs.
- Never use `transition: all`; name explicit properties (`transform`, `opacity`, `background-color`, `color`).
- Always wrap the app in `<MotionConfig reducedMotion="user">`.
- Always portal centered modals to `document.body` (`createPortal`, `z-[100]`) so ancestor transforms never clip them.

## 4. Brand Palette, Typography & Copy Rules

- **Exact 5-Color Palette Only:**
  - `#1D1D1D` — Main carbon background (`#242424` panels, `#161616` sidebar/inputs)
  - `#007BB5` — Primary solid blue (buttons, active sidebar items, focus rings)
  - `#6E6E6E` — Neutral industrial grey (secondary buttons, muted metadata, hairlines)
  - `#F08700` — Signal orange (errors, warnings, destructive actions, inline alerts)
  - `#FDFDFD` — Crisp off-white (primary text, active icons)
- **No Blurry / Translucent Buttons or Badges:** Use solid full colors (`#007BB5`, `#6E6E6E`, `#F08700`) with zero translucent wash.
- **No Left Accent Bars on Sections or Callouts:** Never add vertical colored left-border strips (`border-s-4`, `border-l-4`, `border-s-2`, `border-l-2`) on cards, callouts, or section headers.
- **Borderless Icon Buttons:** Icon-only buttons use transparent background matching their container with zero borders.
- **Font:** `Geist` (UI) + `Geist Mono` (numbers, IPs, ports, keys, logs). Never use `Inter`.
- **Title Case & No Underscores:** Never display raw `_` underscores (`on_hold`, `super_admin`, `read_only`) in buttons, badges, tabs, or dropdowns. Capitalize the first letter of every word.

## 5. Engineering Standards

- **Rust:** Rust Edition 2024, `deny(unsafe_code)`, `deny(unwrap_used)`, `deny(expect_used)`, `deny(panic)`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- **Frontend:** Vite + React 19 + TypeScript 7 (`tsc --noEmit` must pass with 0 errors), embedded into `didvan-server` via `rust-embed`.
- Keep this file updated whenever new recurring UI, architecture, or engineering rules are established.
