# Configuration & Environment

Didvan (`didvan` / `didvan-server`) and its edge daemon (`didvan-agent` / `didvan-agent`) are configured through environment variables or matching CLI flags. For backward compatibility with existing deployments, `DIDVAN_*` environment variable names remain supported alongside `DIDVAN_*` runtime flags.

---

## Standalone backup service

See [setup and restore](roadmap/00-backup-recovery.md) and [example configuration](../packaging/backup.example.json). Configure the independent journal on the controller before taking the first archive.

| Variable | Consumers | Purpose |
| --- | --- | --- |
| `DIDVAN_MASTER_KEY` | Controller, backup and migration tools | Existing vault key, at least 32 bytes for the tools |
| `DIDVAN_RECOVERY_KEY_FILE` | Backup and encrypted migration restore | Private file with a separate recovery secret, mode 0600 |
| `DIDVAN_REVOCATION_LOG` | Controller and recovery tools | Absolute path on independent durable storage. Recovery disables all subscribers if the journal cannot be trusted. |

## `didvan` (`didvan-server`) Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `DIDVAN_LISTEN` | `0.0.0.0:8443` | TCP bind address and port for the panel server |
| `DIDVAN_DATABASE_URL` | `sqlite://didvan.db` | SQLite database URL (installer sets `sqlite:///var/lib/didvan/didvan.db`) |
| `DIDVAN_MASTER_KEY` | *(required in prod)* | Master secret for Argon2id + AES-256-GCM `SecretVault` encryption |
| `DIDVAN_LINKS_CONFIG` | *(unset)* | File path for [signed PasarGuard links](roadmap/00-legacy-subscriptions.md), exact HTTPS bases and optional loopback listener |
| `DIDVAN_PANEL_PATH` | `/` | Stealth URL prefix (e.g., `/dc06exnc33`) |
| `DIDVAN_TLS_CERT` | *(unset)* | Path to PEM fullchain certificate (e.g., `/etc/didvan/certs/panel.crt`) |
| `DIDVAN_TLS_KEY` | *(unset)* | Path to PEM private key (e.g., `/etc/didvan/certs/panel.key`) |
| `DIDVAN_TLS_HOST` | *(unset)* | Public server IPv4 or domain used for HTTPS URLs and Share URI fallback |
| `DIDVAN_SECURE_COOKIES` | `false` | Set `Secure` flag on session cookies (`true` when HTTPS is enabled) |
| `DIDVAN_IP_ALLOWLIST` | *(unset)* | Comma-separated list of IP addresses allowed to access the panel |
| `DIDVAN_ZURVAN_BIN` | `zurvan` | Path to the `Zurvan` (`zurvan`) Core binary (`/usr/local/bin/zurvan`) |
| `DIDVAN_ZURVAN_CONFIG` | `./zurvan.toml` | Path to managed core config (`/etc/zurvan/config.toml` or `/data/zurvan.toml`) |
| `DIDVAN_ZURVAN_API` | `http://127.0.0.1:9090` | Local `Zurvan` REST Control Plane URL |
| `DIDVAN_ZURVAN_TOKEN` | *(unset)* | Bearer secret for `Zurvan` REST API (32+ bytes required in managed mode) |

---

## `didvan-agent` (`didvan-agent`) Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `DIDVAN_CONTROLLER_URL` | `http://127.0.0.1:8443` | Primary Didvan controller URL (including stealth path if configured) |
| `DIDVAN_CONTROLLER_CA_FILE` | *(unset)* | Optional PEM trust anchor for private controller TLS. When set, every controller URL must use HTTPS and only this CA is trusted. |
| `DIDVAN_NODE_NAME` | `edge-node` | Unique node name matching the Fleet registry |
| `DIDVAN_API_KEY` | *(unset)* | Scoped `dv_live_...` admin API key for heartbeat & config sync |
| `DIDVAN_ZURVAN_API_URL` | `http://127.0.0.1:9090` | Local Zurvan Core API URL on the edge node |
| `DIDVAN_ZURVAN_CONFIG` | `./zurvan.toml` | Path where synced `zurvan.toml` is written atomically |
| `DIDVAN_HEARTBEAT_SECS` | `15` | Heartbeat & config-sync polling interval in seconds (minimum `5`) |

---

## Standard Server File Layout

| Path | Purpose |
| :--- | :--- |
| `/usr/local/bin/didvan-server` | Main single-binary Didvan control plane + embedded UI (`didvan` alias in release tarballs) |
| `/usr/local/bin/didvan-agent` | Edge node sync & heartbeat daemon (`didvan-agent` alias in release tarballs) |
| `/usr/local/bin/didvan` | Management CLI (`status`, `start`, `stop`, `restart`, `logs`, `reset-password`) |
| `/usr/local/bin/zurvan` | `Zurvan` proxy core binary |
| `/usr/local/bin/zurvan-reality` | Isolated XTLS REALITY worker paired with `Zurvan` |
| `/etc/didvan/didvan.env` | Environment configuration loaded by systemd |
| `/etc/didvan/certs/panel.crt` | Panel & default TLS inbound Let's Encrypt fullchain certificate |
| `/etc/didvan/certs/panel.key` | Panel & default TLS inbound private key (`chmod 600`) |
| `/etc/zurvan/config.toml` | Canonical Zurvan Core configuration synthesized by Didvan |
| `/var/lib/didvan/didvan.db` | SQLite WAL database |
| `/etc/systemd/system/didvan.service` | Systemd unit file |

## Optional tunnel installer

The Tunnels page can serve an operator-provided Linux installer from the panel. Installers are public to clients that can reach the panel path. Never include a node key, password or site-specific configuration in this file.

1. Obtain the compatible standalone tht installer and verify it against an independently trusted SHA-256 digest. For containers, mount it read-only in the panel service.
2. Set `DIDVAN_TUNNEL_INSTALLER` to the absolute path visible to the server and `DIDVAN_TUNNEL_INSTALLER_SHA256` to the 64 lowercase hex characters of that digest. Restart the panel after each change.
3. The server holds a verified copy in memory for the lifetime of the process. It rejects missing, empty, nonregular, oversized (over 32 MiB) or mismatched files. The download URL is `<panel-path>/tht-install.sh`. Without a valid installer it returns 404.
4. Over HTTPS the panel provides copyable commands for standalone installation, enrollment and staging. Each verifies the download before running the installer. With HTTP or no configured download the commands use a verified local `./tht-install.sh`. Staging passes `--stage` directly and leaves the active version in place.
