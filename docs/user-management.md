# User Management

Didvan manages multi-protocol client accounts with per-user credentials, live zero-restart core syncing, crash-safe `ZURVAN_LEDGER` lease enforcement, traffic accounting, and automated quota/expiry enforcement.

---

## Lifecycle States

| Status | Meaning |
| :--- | :--- |
| `active` | User is live in Zurvan Core and can connect to all permitted inbounds |
| `on_hold` | Account countdown (`on_hold_duration_secs`) starts automatically on the user's **first transferred byte**, transitioning to `active` and setting `expire_at` |
| `limited` | User reached `traffic_limit_bytes`; automatically revoked from Zurvan Core via `DELETE /api/v1/users/{username}` |
| `expired` | User passed `expire_at`; automatically revoked from Zurvan Core |
| `disabled` | Manually suspended by an admin or reseller |

---

## Per-Protocol Multi-User Credentials

Each user has a unique `id` (UUID v4), `username`, and `sub_token`. Didvan automatically derives exact protocol-native credentials for every `Zurvan` inbound:

- **VLESS / VMess:** `user.id` (UUID)
- **Trojan / Hysteria 2 / Hysteria 1 / AnyTLS / ShadowTLS / DNS Tunnel:** `user.sub_token`
- **Shadowsocks 2022:** Deterministic exact-length base64 `uPSK` (16 bytes for `128`, 32 bytes for `256`/`chacha20`) derived via SHA-256 from `(sub_token, inbound_tag)`, paired with the inbound's server `iPSK` as `iPSK:uPSK`
- **TUIC v5:** `<user.id>:<user.sub_token>`
- **WireGuard:** Deterministic Curve25519 keypair (`x25519-dalek`) + unique IPAM address (`10.66.x.y/32`, `fd66::x:y/128`); client public key is pushed to Zurvan `peers`
- **SOCKS5 / HTTP / Mixed / NaiveProxy / Mieru:** `username` + `sub_token`

Rotating a user's `sub_token` (in the **Edit Client** drawer) immediately invalidates old links, rotates protocol secrets, and re-syncs the user live to Zurvan Core.

---

## Creating, Editing & Bulk Actions

- **Create Client (`POST /api/v1/users`):** Set username, email, traffic limit (GB), expiry days or on-hold days, IP limit, traffic reset strategy, plan preset, and bound inbounds. Immediately pushes the user live to Zurvan Core.
- **Edit Client Drawer (`PUT /api/v1/users/{id}`):** Slide-over drawer on the Users page to update status, email, traffic limit, extend expiry, IP limit, reset strategy, bound inbounds (`user_inbounds`), and rotate `sub_token`.
- **Bulk Actions (`POST /api/v1/users/bulk`):** Multi-select clients to `enable`, `disable`, `reset_traffic`, or `delete` with automatic live Zurvan Core sync.
- **Plan Presets (`/api/v1/presets`):** Reusable templates (e.g., *50 GB / 30 Days / 2 IPs*) for 1-click provisioning.

---

## Traffic Accounting, Rollups & Scheduled Resets

The background accounting task (`crates/didvan-server/src/accounting.rs`) runs every 10 seconds:
1. Polls `GET /api/v1/stats/users?reset=true` and `GET /api/v1/stats/inbounds?reset=true`.
2. Records deltas into `users.traffic_used_bytes`, `inbounds.traffic_used_bytes`, and `traffic_rollups` (`hourly` and `daily` buckets).
3. Auto-activates `on_hold` users on first traffic.
4. Revokes users who exceed `traffic_limit_bytes` or `expire_at`, and disables + re-syncs inbounds that hit their own total flow cap or expiry.
5. Executes scheduled periodic traffic resets (`daily`, `weekly`, `monthly`) for both users and inbounds, re-enabling `limited` users on reset.
