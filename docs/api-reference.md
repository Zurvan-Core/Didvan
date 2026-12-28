# API Reference

All Didvan API routes are mounted under `/api/v1` (and also under `<DIDVAN_PANEL_PATH>/api/v1` when a stealth path is configured). Machine-readable OpenAPI 3.1 specification is served at `GET /api/v1/openapi.json`.

## Managed deployment routes

| Method | Path under `/api/v1` | Contract |
| --- | --- | --- |
| GET | `/system/version` | Panel uptime and panel, core and node versions |
| GET | `/traffic/quality-control` | Fleet-wide report for super administrators |
| GET, POST | `/routing/smart-iran` | Existing smart routing settings |
| GET, POST | `/tunnels` | Existing smart tunnel records and previews |
| GET, PUT | `/managed-tunnels` | Agent inventory and managed tunnel configuration |
| GET | `/managed-tunnels/metrics` | Managed tunnel metrics |
| POST | `/agent/traffic/snapshot` | Node-scoped usage snapshots |

Use matching agents for snapshot reporting. See the [upgrade boundaries](../RELEASE.md#upgrade-boundaries) before replacing a controller.

---

## Authentication & Security

| Method | Path | Description |
| :--- | :--- | :--- |
| `GET` | `/api/v1/auth/status` | Check initialization, auth state, CSRF token, and version |
| `POST` | `/api/v1/auth/setup` | Create initial `SuperAdmin` account |
| `POST` | `/api/v1/auth/login` | Login with username, password, and optional TOTP code |
| `POST` | `/api/v1/auth/api-key` | Exchange a `dv_live_...` API key for an authenticated session |
| `POST` | `/api/v1/auth/logout` | Terminate current session |
| `GET` | `/api/v1/auth/me` | Current authenticated admin profile |
| `POST` | `/api/v1/auth/2fa/enroll` | Generate TOTP secret, `otpauth://` URI, and recovery codes |
| `POST` | `/api/v1/auth/2fa/verify` | Enable TOTP 2FA |
| `POST` | `/api/v1/auth/2fa/disable` | Disable TOTP 2FA |
| `GET/POST` | `/api/v1/auth/passkeys` | List or register WebAuthn passkeys |
| `DELETE` | `/api/v1/auth/passkeys/{id}` | Revoke a passkey |
| `GET/POST` | `/api/v1/admins` | List or create admin/reseller accounts (`SuperAdmin`) |
| `DELETE` | `/api/v1/admins/{id}` | Delete an admin account |
| `GET` | `/api/v1/audit-logs` | View recent security audit logs |

---

## `Zurvan` Core Control Plane

| Method | Path | Description |
| :--- | :--- | :--- |
| `GET` | `/api/v1/zurvan/status` | Supervisor state, PID, restart count, and live `health` |
| `POST` | `/api/v1/zurvan/start` | Start local `Zurvan` process |
| `POST` | `/api/v1/zurvan/stop` | Stop local `Zurvan` process |
| `POST` | `/api/v1/zurvan/restart` | Restart local `Zurvan` process |
| `POST` | `/api/v1/zurvan/reload` | Validate (`zurvan check`), persist, and apply `zurvan.toml` |
| `GET` | `/api/v1/zurvan/doctor` | Run `zurvan doctor` diagnostics |
| `POST` | `/api/v1/zurvan/keygen` | Run raw `zurvan keygen` |
| `POST` | `/api/v1/zurvan/keygen/structured` | Structured keygen (`?kind=all\|reality\|vlessenc\|x25519\|ss2022\|dnstt`) |
| `POST` | `/api/v1/zurvan/reality-check` | Probe a REALITY target (`{ "target": "host:443" }`) |
| `GET/POST` | `/api/v1/zurvan/users` | List or hot-add live dynamic users in Zurvan Core |
| `DELETE` | `/api/v1/zurvan/users/{id}` | Live-revoke user from Zurvan Core |
| `GET` | `/api/v1/zurvan/stats` | Query live user & inbound traffic counters |
| `GET` | `/api/v1/zurvan/connections` | List live active proxy sessions |
| `DELETE` | `/api/v1/zurvan/sessions/{id}` | Kill an active proxy session by ID |
| `GET` | `/api/v1/zurvan/selectors` | List active outbound selector groups |
| `PUT` | `/api/v1/zurvan/selectors/{group}` | Switch active outbound in a selector group |
| `GET` | `/api/v1/zurvan/revisions` | List saved `zurvan.toml` config revisions |

---

## Proxy Configuration (Inbounds, Outbounds, Routing, DNS, Certs)

| Method | Path | Description |
| :--- | :--- | :--- |
| `GET/POST` | `/api/v1/inbounds` | List or create Build 83 inbounds (auto-syncs Zurvan Core) |
| `POST` | `/api/v1/inbounds/preview` | Preview compiled Zurvan TOML + sample Share URI + warnings |
| `PUT/DELETE` | `/api/v1/inbounds/{id}` | Update or delete an inbound (auto-syncs Zurvan Core) |
| `GET/POST` | `/api/v1/outbounds` | List or create outbounds |
| `DELETE` | `/api/v1/outbounds/{id}` | Delete an outbound |
| `GET/POST` | `/api/v1/certificates` | List or create/import TLS certificates |
| `DELETE` | `/api/v1/certificates/{id}` | Delete a certificate |
| `GET/POST` | `/api/v1/rule-sets` | List or compile `.zrs` rule-sets |
| `DELETE` | `/api/v1/rule-sets/{id}` | Delete a rule-set |
| `GET/POST` | `/api/v1/routing-rules` | List or create routing rules |
| `DELETE` | `/api/v1/routing-rules/{id}` | Delete a routing rule |
| `GET/PUT` | `/api/v1/dns` | Read or update Split-DNS & FakeIP configuration |
| `GET` | `/api/v1/config/synthesize` | Synthesize full canonical `zurvan.toml` |
| `GET` | `/api/v1/config/revisions/{id}` | Fetch full TOML of a saved revision |
| `POST` | `/api/v1/config/convert` | Convert Xray/sing-box/Clash config via `zurvan convert` |

---

## Users, Subscriptions, Fleet & System

| Method | Path | Description |
| :--- | :--- | :--- |
| `GET/POST` | `/api/v1/users` | List or create clients (auto-pushes live to Zurvan Core) |
| `PUT` | `/api/v1/users/{id}` | Edit client details, bindings, and rotate `sub_token` |
| `GET` | `/api/v1/users/{id}/bindings` | List bound inbound IDs for a client |
| `POST` | `/api/v1/users/bulk` | Bulk `enable`, `disable`, `reset_traffic`, or `delete` |
| `GET` | `/api/v1/traffic/rollups` | Query historical traffic rollups (`?entity_type=user&resolution=hourly&limit=24`) |
| `GET` | `/api/v1/subscriptions/{token}/uris` | Fetch all Share URIs for a subscription token |
| `GET` | `/sub/{token}` | Public subscription endpoint (`?format=base64\|clash\|singbox\|zurvan`) |
| `GET` | `/api/v1/public/sub/{token}` | Public portal JSON data |
| `GET/POST` | `/api/v1/nodes` | List or register fleet nodes |
| `POST` | `/api/v1/agent/heartbeat` | Edge node heartbeat ingestion |
| `GET` | `/api/v1/agent/sync` | Synthesized `zurvan.toml` + SHA-256 hash for `didvan-agent` (`didvan-agent`) |
| `GET/POST` | `/api/v1/firewall/bans` | List or add IP/CIDR bans |
| `GET` | `/api/v1/firewall/nftables-preview` | Preview `nftables` ruleset |
| `POST` | `/api/v1/firewall/apply` | Apply `nftables` ruleset on host |
| `GET/POST` | `/api/v1/system/backups` | List or create encrypted backup snapshots |
| `GET/PUT` | `/api/v1/system/backups/schedule` | Manage automated local/S3 backup schedule |
| `POST` | `/api/v1/system/backups/restore` | Restore an encrypted backup bundle |
| `POST` | `/api/v1/system/migrate` | Import from 3x-ui / s-ui / Marzban |
| `GET` | `/api/v1/ws` | Authenticated real-time WebSocket telemetry stream |
| `GET` | `/metrics` | Prometheus text exposition metrics |
