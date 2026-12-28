# Operations & Backups

Didvan includes built-in diagnostics, live connection inspection, encrypted backups, multi-channel notifications, panel migration, and Prometheus metrics.

---

## Live Diagnostics & Connection Inspector

Available on the **Zurvan** diagnostics page (`/zurvan`):
- **Live Active Connections (`GET /api/v1/zurvan/connections`):** Real-time table of active proxy sessions (Session ID, Inbound, Destination, Upload/Download bytes) with 1-click **Kill** (`DELETE /api/v1/zurvan/sessions/{id}`).
- **Host Doctor (`GET /api/v1/zurvan/doctor`):** Runs `zurvan doctor` to inspect kernel capabilities (`splice`, `kTLS`, `io_uring`, BBR, IPv6, hardware crypto).
- **Credential Workshop (`POST /api/v1/zurvan/keygen/structured`):** Generates UUIDs, REALITY X25519 keypairs + Short IDs, VLESS `mlkem768x25519plus` decryption/encryption pairs, WireGuard keypairs, SS-2022 PSKs, and DNSTT Noise keys.
- **REALITY Prober (`POST /api/v1/zurvan/reality-check`):** Tests candidate camouflage targets for TLS 1.3, H2, and X25519 compatibility.

---

## Standalone backup and recovery

Use [didvan-backup](roadmap/00-backup-recovery.md) for a SQLite controller and matching node ledgers. The standalone service verifies encrypted `.gzb` archives by restoring to a temporary directory. It supports scheduled retention, authenticated transfer with readback, failure webhooks and a local management UI. Restore publishes only to a new directory after confirmation. Keep the master key, recovery secret, legacy signing key and current revocation history available independently.

For managed fleets, enable [automatic node ledger transfer](roadmap/00-node-ledger-transfer.md). The same executable runs as `didvan-backup ledger-serve` on each edge. Manual and scheduled snapshots fetch fresh ledgers over mutual TLS. Confirmed recovery stages files on the nodes and waits for every receipt before publishing the local restore. For cold recovery, opt in with `ledger_transfer.activate_on_restore` on the recovery server and `allow_activation` on each edge. Fence traffic and stop agents and cores first. The engine checks usage, installs ledgers, keeps rollback copies and reports activation receipts. Verify all receipts and controller readiness before restarting services. See the [failure procedure](roadmap/00-node-ledger-transfer.md) for incomplete attempts.

## In-panel configuration exports

- **Manual Snapshots (`POST /api/v1/system/backups`):** Exports inbounds, outbounds, routing rules, users, nodes, and plan presets into an **AES-256-GCM encrypted** `.enc.json` bundle with SHA-256 checksum.
- **Automated Schedule (`GET/PUT /api/v1/system/backups/schedule`):** Background scheduler writes periodic encrypted snapshots to `local_dir` with automatic retention pruning (`retention_count`), plus optional HTTP `PUT` and `GET` readback at the configured storage endpoint (`s3_endpoint` + `s3_bucket`).
- **Restore (`POST /api/v1/system/backups/restore`):** Imports the supported configuration sections from a panel export. Use the standalone tool for database and ledger recovery.

---

## Legacy Panel Migration

Import existing users and inbounds from **3x-ui**, **s-ui**, or **Marzban** exports via `POST /api/v1/system/migrate` (accessible on the **System** page).

---

## Notification Channels

Configure alert channels on the **Operations** page (`/api/v1/notifications`) with built-in test dispatch (`POST /api/v1/notifications/{id}/test`):
- **`discord`:** Discord Incoming Webhook (`{ "webhook_url": "..." }`)
- **`telegram`:** Telegram Bot API `sendMessage` (`{ "bot_token": "...", "chat_id": "..." }`)
- **`slack`:** Slack Incoming Webhook (`{ "webhook_url": "..." }`)
- **`smtp` / `email`:** Email relay webhook (`{ "relay_url": "...", "to": "..." }`)
- **`webhook`:** Generic JSON webhook (`{ "url": "..." }`)

All outbound webhook URLs are validated against SSRF (blocking loopback, private RFC1918, link-local, and `.local`/`.internal` targets).

---

## Observability & Prometheus Metrics

- **1-Second WebSocket Telemetry (`/api/v1/ws`):** Streams host CPU, RAM, swap, load average, NIC Tx/Rx throughput, open FDs, Zurvan active connections, generation ID, logs, and alerts.
- **24-Hour Traffic Rollups (`GET /api/v1/traffic/rollups`):** Historical hourly and daily bandwidth buckets displayed on the Overview dashboard.
- **Prometheus Endpoint (`GET /metrics`):** Exports `didvan_host_cpu_percent`, `didvan_host_memory_used_bytes`, `didvan_users_total`, `didvan_inbounds_total`, `didvan_nodes_online`, and `didvan_active_bans`.
