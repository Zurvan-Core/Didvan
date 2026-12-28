# Security Policy

## Engineering & Hardening Guarantees

- **Strict Rust Safety:** All workspace crates enforce Rust Edition 2024 with `deny(unsafe_code)`, `deny(unwrap_used)`, `deny(expect_used)`, and `deny(panic)`.
- **Secret Protection:** Sensitive panel credentials, node keys, and Worker connection tokens are encrypted at rest with **AES-256-GCM** using `DIDVAN_MASTER_KEY` and kept out of client subscriptions.
- **Authentication & Access Control:** Passwords are hashed with **Argon2id**. Operator sessions support **Passkey/WebAuthn**, **TOTP 2FA**, CSRF verification, RBAC roles, scoped API keys (`provisioning`, `read_only`, `edge:<node_id>`), and login rate limiting.
- **Fleet Isolation:** Managed edge nodes authenticate with per-node API keys, optional source-IP/CIDR pinning (`allowed_ips_json`), and fail-closed time-limited authorization leases backed by `ZURVAN_LEDGER`.
- **Browser Hardening:** Embedded UI enforces strict CSP (`worker-src 'self' blob:`), `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, and `Permissions-Policy`.

## Operational Security Checklist

- Always use independent random secrets of at least 32 bytes for `DIDVAN_MASTER_KEY` and `DIDVAN_ZURVAN_TOKEN`.
- Serve the panel behind HTTPS with `DIDVAN_SECURE_COOKIES=true` and keep core management APIs on loopback or a private Docker network.
- Remove `DIDVAN_INIT_USERNAME` and `DIDVAN_INIT_PASSWORD` from runtime environments after initial bootstrap.
- Never commit `.env`, `.db`, `.ledger`, `.pem`, or `.key` files.

## Reporting a Vulnerability

Do **not** open public GitHub issues for security vulnerabilities.

Submit private reports via [GitHub Security Advisories](https://github.com/Zurvan-Core/Didvan/security/advisories/new) with:
- Affected version (`GET /api/v1/system/version` or commit SHA)
- Deployment topology (single-node, Docker/RustOps, remote edge fleet, or Worker ingress)
- Minimal reproduction steps or proof of concept (with real secrets redacted)
