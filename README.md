# Didvan

<p align="center">
  <a href="https://zurvan-core.github.io/docs/panel/installation"><img src="docs/images/didvan-banner.png" alt="Didvan" width="640"></a>
</p>

<p align="center">
  <a href="https://zurvan-core.github.io/docs/panel/installation">Documentation</a> ·
  <a href="https://zurvan-core.github.io/fa/docs/panel/installation">مستندات فارسی</a> ·
  <a href="https://zurvan-core.github.io/docs/introduction/quick-start">Build guide</a> ·
  <a href="https://github.com/Zurvan-Core/thehole-tunnel">TheHole Tunnel</a>
</p>

<p align="center">
  Self-hosted, single-binary proxy management control plane engineered from scratch in <strong>Rust</strong> and <strong>TypeScript 7</strong> natively for <a href="https://github.com/Zurvan-Core/Zurvan"><strong>Zurvan Core</strong></a> — with wait-free hot reloads, multi-node edge fleet orchestration, scoped API keys, automated ACME TLS, and encrypted backups.
</p>

<p align="center">
  <a href="https://github.com/Zurvan-Core/Didvan"><img src="https://img.shields.io/badge/version-v0.1.1-007BB5?style=for-the-badge&logo=rust" alt="Version v0.1.1"></a>
  <a href="https://github.com/Zurvan-Core/Zurvan"><img src="https://img.shields.io/badge/core-Zurvan%20Core-F08700?style=for-the-badge" alt="Powered by Zurvan Core"></a>
  <a href="#what-didvan-does"><img src="https://img.shields.io/badge/stack-Rust%20%7C%20TypeScript%207-1D1D1D?style=for-the-badge" alt="Rust and TypeScript 7"></a>
  <a href="https://github.com/Zurvan-Core/Didvan"><img src="https://img.shields.io/github/stars/Zurvan-Core/Didvan?style=for-the-badge&color=007BB5" alt="GitHub Stars"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-6E6E6E?style=for-the-badge" alt="AGPL-3.0 License"></a>
</p>

> [!WARNING]
> **v0.1.1** — **Didvan** is a purpose-built management panel for [Zurvan Core](https://github.com/Zurvan-Core/Zurvan). It compiles the entire backend and React/TypeScript 7 web interface into a single memory-safe Rust binary with zero Node.js runtime on the server. it's STILL under development and exprimental. the project is formed and built with the help of AI Agents

## Managed fleet preview

Use matching development builds of [Zurvan](https://github.com/Zurvan-Core/Zurvan) and Didvan for durable traffic accounting, per-node access policies, managed tunnels, subscription migration and [independent XHTTP upload and download settings](docs/split-ip.md). The [upgrade notes](RELEASE.md) cover the database and agent transition. See the [Persian guide](README-fa.md), [HTTP API](docs/api-reference.md) and [operational roadmap](docs/roadmap/README.md).

## Screenshots

[![Didvan clients, routing, Persian portal and sign-in](docs/images/showcase.png)](https://zurvan-core.github.io/)

These screenshots show the `master` build with sample accounts. The v0.1.1 archive predates managed fleet integration. For [TheHole Tunnel enrollment](https://zurvan-core.github.io/docs/tunnel/didvan), use a compatible panel and agents.

[Clients](docs/images/screenshot-users.png) · [Routing](docs/images/screenshot-routing.png) · [Persian portal](docs/images/screenshot-portal-fa.png) · [Sign-in](docs/images/screenshot-login.png) · [Tunnel setup](docs/images/screenshot-tunnels.png)

## What Didvan does

Didvan supervises [Zurvan Core](https://github.com/Zurvan-Core/Zurvan) directly on the host and across remote edge servers, translating structured inbounds, clients, outbounds, split-DNS, and `.zrs` routing rules into canonical `zurvan.toml` configurations validated by `zurvan check` before applying wait-free `arc-swap` hot reloads with zero dropped sessions.

```text
Web UI (React 19 + TS 7 embedded via rust-embed) / REST & API Key Clients / Prometheus
                                        │
                                        ▼
     didvan-server (Axum · IP Allowlist · Argon2id + TOTP · CSRF · Rate Limiter)
                                        │
                  ┌─────────────────────┼─────────────────────┐
                  ▼                     ▼                     ▼
     SQLite WAL + AES-256-GCM    didvan-zurvan Bridge     Fleet & Ops Engine
     (Inbounds · Clients ·       (Auto-Start Supervisor · (Authenticated Edge
      RBAC · API Keys ·           zurvan check/keygen ·    didvan-agent ·
      Scheduled Backups)          arc-swap Hot Reload)     nftables · ACME TLS)
                                        │
                                        ▼
                   Zurvan Core (https://github.com/Zurvan-Core/Zurvan)
```

## Highlights

- **Single-Binary, Zero-Node Deployment**: The Vite + React 19 + TypeScript 7 frontend is compiled into `didvan-server` via `rust-embed`. Deploy one binary with SQLite WAL — no Node.js, Redis, or external database required.
- **Native [Zurvan Core](https://github.com/Zurvan-Core/Zurvan) Integration**:
  - Automatically bootstraps a valid `zurvan.toml` and **auto-starts Zurvan Core** when `didvan-server` boots.
  - Native wrappers for `zurvan check`, `zurvan doctor`, `zurvan keygen` (UUID, X25519 REALITY, shortId, WireGuard, ML-KEM-768, SS-2022 PSK), `zurvan reality-check`, and wait-free `arc-swap` hot reloads with versioned revision history.
- **Operator-First Proxy & Client Management**:
  - Streamlined **Inbounds** manager supporting VLESS + REALITY + Vision + Post-Quantum TLS, XHTTP, Trojan, Hysteria 2, TUIC v5, Shadowsocks 2022, WireGuard / AmneziaWG, and Mixed listeners with 1-click key generation.
  - **Clients & Quotas** manager with GB limits, expiry dates, on-hold countdowns, IP limits, inbound bindings, QR codes, auto-detecting `/sub/{token}` subscription links (Base64, Clash YAML, Sing-Box JSON, Zurvan TOML), and a mobile-friendly `/portal/{token}` client portal.
  - Visual routing pipeline (`@xyflow/react`), Route Simulator, Split-DNS configurator, and full raw TOML **Config IDE** (Monaco Editor) with Xray/sing-box legacy config conversion.
- **Scoped API Keys & Interactive API Docs**:
  - Generate `dv_live_*` keys scoped to `Read Only`, `Provisioning`, or `Full Admin` under **Panel Settings → API Key Settings**.
  - Authenticate programmatically via `Authorization: Bearer <key>`, `X-API-Key: <key>`, or passwordless API session login (`POST /api/v1/auth/api-key`) without username/password.
  - Built-in 3-column **API Docs** portal (`/api-docs`) with OpenAPI 3.1 schema (`/api/v1/openapi.json`), `cURL` / `TypeScript` / `Rust` examples, and a live **Try It** playground.
- **General Panel Settings, Automated ACME TLS & Self-Restart**:
  - Server installs automatically select a random unused port (`10000–60000`) and generate a 32-byte `DIDVAN_MASTER_KEY` in `/etc/didvan/didvan.env`.
  - Configure bind host, random port, secret base path, IP allowlist, HTTPS (`Self-Signed`, `ACME Let's Encrypt` with `/.well-known/acme-challenge/` responder, or `Custom PEM`), and trigger 1-click graceful restarts from **Panel Settings → General & HTTPS**.
- **Scheduled AES-256-GCM Backups & 1-Click Restore**:
  - Automated hourly/daily/weekly encrypted snapshots with retention pruning, optional encrypted S3/R2 target credentials, 1-click `.enc.json` restore, and a legacy panel migrator for `3x-ui`, `s-ui`, and `Marzban`.
- **Hardened & Privacy-First Security**:
  - Rust Edition 2024 with workspace `deny(unsafe_code)`, `deny(unwrap_used)`, `deny(expect_used)`, and `deny(panic)`.
  - Argon2id password hashing, TOTP 2FA with encrypted recovery codes, 4-tier RBAC (`Read Only`, `Reseller`, `Admin`, `Super Admin`), constant-time CSRF checks, proxy-aware login rate limiting, enforced IP allowlist middleware, SSRF-protected webhooks, validated IP/CIDR nftables generation, and strict CSP + security headers.

## Quick start

### One-line install (prebuilt release)

Installs the latest prebuilt Linux `amd64` / `arm64` release binaries for both **Didvan** and **[Zurvan Core](https://github.com/Zurvan-Core/Zurvan)** without compiling anything on your server. It automatically picks a random unused port (`10000–60000`), generates a random secret path and 32-byte `DIDVAN_MASTER_KEY`, creates a local SuperAdmin username and password on the server, installs the `didvan` CLI into `/usr/local/bin/didvan`, and starts `didvan.service`:

```bash
curl -fsSL https://raw.githubusercontent.com/Zurvan-Core/Didvan/master/install.sh | sudo bash
```

### `didvan` CLI

After installing, manage the panel directly from your terminal:

| Command | Action |
| --- | --- |
| `didvan` | Open interactive control menu with live status |
| `didvan status` | Show Didvan & Zurvan service state, URL, port, versions, memory, and load |
| `didvan start` / `stop` / `restart` | Control `didvan.service` via `systemd` |
| `didvan logs` | Stream live `journalctl` logs |
| `didvan reset-pass` | Generate and apply a new random SuperAdmin password locally |
| `didvan update` | Download and install the latest Didvan & Zurvan release binaries |
| `didvan uninstall` | Stop services and remove binaries (preserves `/var/lib/didvan` data) |

### Compile from source

#### Requirements

- **Rust `1.90+`** (Edition 2024)
- **Node.js + `pnpm`** (build-time only for compiling `web/dist`; not needed on target servers)
- **[Zurvan Core](https://github.com/Zurvan-Core/Zurvan)** (`zurvan` binary on `PATH` or configured via `DIDVAN_ZURVAN_BIN`)

```bash
# 1. Clone the repository on your server
git clone https://github.com/Zurvan-Core/Didvan.git
cd Didvan

# 2. Build the embedded frontend bundle
pnpm --dir web install
pnpm --dir web build

# 3. Build stripped release binaries (didvan-server + didvan-agent)
cargo build --release -p didvan-server -p didvan-agent

# 4. Install via systemd (auto-selects random port + master key) or run directly
sudo ./packaging/install.sh
```

### Docker Compose

```bash
docker compose up -d --build
```

### Edge node agent (`didvan-agent`)

Generate a `Provisioning` or `Full Admin` API key in **Panel Settings → API Key Settings**, then run `didvan-agent` on each edge node:

```bash
./target/release/didvan-agent \
  --controller-url https://panel.example.com:24819 \
  --node-name eu-fra-01 \
  --api-key dv_live_YOUR_API_KEY
```

### Environment variables

| Variable | Default | Description |
| --- | --- | --- |
| `DIDVAN_LISTEN` | `0.0.0.0:8443` | Bind IP and port (randomized automatically by `install.sh`) |
| `DIDVAN_DATABASE_URL` | `sqlite://didvan.db` | SQLite WAL database path |
| `DIDVAN_MASTER_KEY` | *(dev default — set in prod)* | Passphrase deriving the AES-256-GCM `SecretVault` key |
| `DIDVAN_PANEL_PATH` | `/` | Optional secret base path prefix (e.g. `/x8k2p9`) |
| `DIDVAN_IP_ALLOWLIST` | *(empty = allow all)* | Comma-separated operator IPs enforced on panel/API routes |
| `DIDVAN_SECURE_COOKIES` | `false` | Set `true` when serving over HTTPS |
| `DIDVAN_ZURVAN_BIN` | `zurvan` | Path to the [Zurvan Core](https://github.com/Zurvan-Core/Zurvan) binary |
| `DIDVAN_ZURVAN_CONFIG` | `./zurvan.toml` | Canonical Zurvan configuration path |
| `DIDVAN_ZURVAN_API` | `http://127.0.0.1:9090` | Local Zurvan REST API endpoint |
| `DIDVAN_ZURVAN_TOKEN` | *(optional)* | Bearer token for Zurvan REST API if configured |

## API & automation

Every panel operation is exposed under `/api/v1/*` and documented interactively at `/api-docs`:

```bash
# Direct header authentication (no login or CSRF required)
curl -s http://127.0.0.1:8443/api/v1/users \
  -H "Authorization: Bearer dv_live_YOUR_API_KEY"

# Passwordless API session login (API-only)
curl -s -c cookies.txt -X POST http://127.0.0.1:8443/api/v1/auth/api-key \
  -H "Content-Type: application/json" \
  -d '{"api_key":"dv_live_YOUR_API_KEY"}'
```

## Verification

```bash
pnpm --dir web build
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Project layout

```text
crates/didvan-server/   Axum HTTP/WS control plane, RBAC/TOTP/API-key auth, ACME TLS, backup scheduler, embedded SPA
crates/didvan-db/       SQLite WAL connection pool, sqlx migrations (0001–0004), AES-256-GCM SecretVault
crates/didvan-zurvan/   Zurvan Core process supervisor, CLI wrapper (check/doctor/keygen), REST bridge
crates/didvan-shared/   Shared domain DTOs with ts-rs TypeScript binding generation
crates/didvan-agent/    Lightweight authenticated edge node heartbeat daemon
web/                    Vite 8 + React 19 + TypeScript 7 + Tailwind v4 + motion.dev SPA
packaging/              systemd units (didvan.service, didvan-agent.service) and random-port install.sh
logo.png                4K transparent Didvan sentinel emblem
```

## Security

Do not disclose security vulnerabilities in public issues. Send private reports to `ZethRise@proton.me`.

## License

Didvan is licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** (see [LICENSE](LICENSE)).

## Credits

- Built and maintained by [ZethRise](https://github.com/ZethRise).
- Engineered natively for **[Zurvan Core](https://github.com/Zurvan-Core/Zurvan)**.
