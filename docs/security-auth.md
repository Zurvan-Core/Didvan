# Security & Auth

Didvan enforces defense-in-depth across authentication, authorization, secret storage, transport security, and host firewall controls.

---

## Authentication & Sessions

- **Password Hashing:** Argon2id with unique random salts.
- **Sessions:** `HttpOnly`, `SameSite=Strict` cookies (with `Secure` automatically enabled when HTTPS is active via `DIDVAN_SECURE_COOKIES=true`).
- **CSRF Protection:** All mutating browser requests validate the `X-CSRF-Token` header tied to the active session.
- **TOTP 2FA:** Standard RFC 6238 TOTP enrollment (`/api/v1/auth/2fa/enroll`, `/verify`, `/disable`) with encrypted secrets and one-time recovery codes.
- **WebAuthn / Passkeys:** Credential registration, listing, and revocation via `GET/POST/DELETE /api/v1/auth/passkeys`.
- **Scoped API Keys:** Create `dv_live_...` keys (`/api/v1/system/api-keys`) with role scopes and expiration dates; exchange via `POST /api/v1/auth/api-key` or pass as `Authorization: Bearer dv_live_...`.

---

## Role-Based Access Control (RBAC)

| Role | Permissions |
| :--- | :--- |
| `read_only` | View dashboards, status, inbounds, outbounds, and logs |
| `reseller` | Manage clients, subscriptions, plan presets, and run keygen |
| `admin` | Manage inbounds, outbounds, routing, DNS, certificates, `Zurvan` core, firewall, and backups |
| `super_admin` | Full access including admin user management, panel settings, API keys, and system restarts |

---

## Encrypted Secret Vault

All sensitive secrets (TOTP secrets, recovery codes, TLS private keys, S3 credentials, user inbound credentials, and backup bundles) are encrypted at rest with **AES-256-GCM** using a key derived from `DIDVAN_MASTER_KEY` via Argon2id.

---

## Stealth Access & Rate Limiting

- **Stealth Panel Path:** Mount the entire panel under a random URL prefix (`DIDVAN_PANEL_PATH=/dc06exnc33`).
- **IP Allowlist:** Restrict panel access to specific IPs via `DIDVAN_IP_ALLOWLIST`.
- **Brute-Force Rate Limiter:** Per-IP sliding-window login rate limiting.
- **Security Headers:** Strict `Content-Security-Policy`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and `Permissions-Policy`.
- **Audit Logs:** Immutable audit trail (`/api/v1/audit-logs`) recording admin logins, mutations, and source IPs.

---

## Firewall Controls (`nftables`)

- Manage IP/CIDR bans via `/api/v1/firewall/bans`.
- Preview the generated `table inet didvan_guard` ruleset (dropping banned IPs and opening active TCP/UDP inbound ports) via `GET /api/v1/firewall/nftables-preview`.
- Apply directly to the Linux host with `POST /api/v1/firewall/apply` (`nft -f -`).
