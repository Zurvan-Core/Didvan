# System Architecture

Didvan compiles the entire web UI and Rust control plane into a single zero-runtime-dependency binary (`didvan` / `didvan-server`), paired with an optional remote edge-node daemon (`didvan-agent` / `didvan-agent`) and the [`Zurvan`](https://github.com/Zurvan-Core/Zurvan) proxy core.

---

## Workspace Crates

| Crate | Path | Responsibility |
| :--- | :--- | :--- |
| `didvan-server` | `crates/didvan-server` | Axum 0.8 REST/WS server, embedded SPA (`rust-embed`), Zurvan config compiler, Share URI & subscription engine, accounting daemon, backup scheduler |
| `didvan-db` | `crates/didvan-db` | SQLite (`sqlx`, WAL mode) persistence, versioned SQL migrations, Argon2id + AES-256-GCM `SecretVault` |
| `didvan-zurvan` | `crates/didvan-zurvan` | Zurvan Core process supervisor, HTTP REST control-plane client (`/api/v1/*`), and `zurvan` CLI wrapper (`check`, `keygen`, `doctor`, `reality-check`, `compile-rules`, `convert`) |
| `didvan-shared` | `crates/didvan-shared` | Shared Rust DTOs exported to TypeScript 7 bindings via `ts-rs` |
| `didvan-agent` | `crates/didvan-agent` | Lightweight remote edge-node daemon sending heartbeats and pulling/hot-reloading synthesized `zurvan.toml` |
| `web/` | `web/` | Vite + React 19 + TypeScript 7 + Tailwind CSS v4 SPA embedded directly into `didvan-server` |

---

## High-Level Data Flow

```text
Browser / API Client
  │  HTTPS (HTTP/2, rustls aws-lc-rs) + WebSocket (/api/v1/ws)
  ▼
didvan-server (Rust Axum)
  ├── SQLite (WAL) + SecretVault (AES-256-GCM)
  ├── Config Compiler (config_gen.rs) ──► zurvan check ──► /etc/zurvan/config.toml
  ├── Live Sync (sync.rs) ──► POST/DELETE http://127.0.0.1:9090/api/v1/users
  ├── Accounting Loop (10s) ──► GET /api/v1/stats/{users,inbounds}?reset=true
  ├── Subscription Engine (/sub/:token, /portal/:token)
  └── Remote Fleet Sync (/api/v1/agent/{heartbeat,sync}) ◄── didvan-agent
```

---

## `Zurvan` Control Plane Integration

Didvan supervises the local `Zurvan` (`zurvan`) binary (or connects to an external `Zurvan` container when `DIDVAN_EXTERNAL_CORE=1`) over its authenticated REST Control Plane (`http://127.0.0.1:9090`):

- **Zero-Restart User Mutations:** Creating, editing, enabling, disabling, or deleting a user pushes protocol-native credentials directly to `POST /api/v1/users` and `DELETE /api/v1/users/{id}` across all bound inbounds without restarting Zurvan.
- **Inbound & Certificate Sync:** Creating, editing, toggling, or deleting an inbound synthesizes a canonical `zurvan.toml`, validates it with `zurvan check`, atomically writes `/etc/zurvan/config.toml`, records a snapshot in `config_revisions`, and rebinds listeners cleanly.
- **Per-User & Per-Inbound Billing:** Every 10 seconds, `accounting.rs` drains atomic byte counters via `GET /api/v1/stats/users?reset=true` and `GET /api/v1/stats/inbounds?reset=true`, persists deltas and hourly/daily `traffic_rollups`, activates `on_hold` users, and enforces quotas/expiries.

---

## Frontend Stack & Design System

- **Framework:** Vite 8 + React 19 + TypeScript 7 + TanStack Router + TanStack Query.
- **UI Primitives:** `@base-ui/react/switch`, `@radix-ui/react-select`, Monaco Editor, React Flow, ECharts, COBE 3D Globe, Sonner toasts, `cmdk` command palette, `motion/react` v15 physics.
- **Brand Palette:** 5-color industrial palette (`#1D1D1D` canvas, `#242424` panels, `#161616` inputs, `#007BB5` solid primary blue, `#6E6E6E` neutral grey, `#F08700` signal orange, `#FDFDFD` off-white) with `Geist` + `Geist Mono` typography.
