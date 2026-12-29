# Signed Didvan installer

[فارسی](installer-fa.md) · [Release procedure](../RELEASE.md) · [RustOps](../RUSTOPS.md)

Use a stable Didvan release containing all four managed assets. The original v0.1.1 archives and standalone musl downloads cannot be used for this installation. The new release needs a successful **RustOps image** run and a release signature. Version strings in Cargo are insufficient to identify a pair.

## Prerequisites

- A clean Linux x86_64 host with systemd, glibc compatible with Debian 12, Bash, OpenSSL, Python 3.10+, CA certificates and useradd. Allow space for two complete releases and a full state copy before updating.
- One native role per machine. Do not use this tool to update an existing Docker, RustOps, legacy Didvan, Gozar or TheHole installation. It refuses common legacy paths. Stage an [offline migration](../RELEASE.md) separately. Keep a recovery copy of every database, ledger and key.
- A trusted checkout at the reviewed release commit and the maintainer's public PEM obtained independently. Check the public key fingerprint through a trusted channel. Store the key in a root-controlled file such as /root/didvan-release.pem. Keep the signing key off servers.
- Choose the exact stable tag in Releases. Set TAG below to that value. The installer never selects independent latest versions or reads Git credentials. For private access download the assets yourself on a trusted machine and use offline mode.

## Install

From the trusted checkout run the interactive menu with `sudo ./install.sh`, or choose one role explicitly.

```bash
read -r -p 'Stable tag (vMAJOR.MINOR.PATCH) ' TAG
sudo ./install.sh verify --version "$TAG" --key /root/didvan-release.pem
sudo ./install.sh panel --version "$TAG" --key /root/didvan-release.pem
sudo didvan-stack doctor
```

| Action | Service and access |
| --- | --- |
| panel | Didvan supervises the matching local Zurvan with a persistent ledger. HTTP binds to 127.0.0.1 on port 8443. Use an SSH port forward for first login or a TLS reverse proxy. |
| edge | An enrolled agent and local core use the RustOps edge launcher. Start with a remote node in Didvan and a dedicated read-only key named `edge:<node UUID>`. Supply the node name, HTTPS controller URL and raw node key at the prompts. |
| core | Zurvan with a loopback API and an initial direct outbound. Configure /var/lib/didvan-stack/data/zurvan.toml before exposing any listeners. Preserve the API secret and ledger. |
| tunnel | Optional TheHole Tunnel v0.7.0, independent of the panel and managed through `tht`. The installer checks its pinned SHA256. Use `sudo ./install.sh tunnel` and follow the [tunnel guide](https://github.com/Zurvan-Core/thehole-tunnel). |

The core API uses 127.0.0.1 on port 9090. The native edge readiness endpoint uses 127.0.0.1 on port 19090 and requires a fresh lease. A local HTTP controller on 127.0.0.1 is supported for isolated tests. Use HTTPS for remote enrollment. If first startup fails, inspect the journal and the configuration, correct the issue and run `sudo ./install.sh resume`.

The root-only file `/etc/didvan-stack/service.env` holds generated credentials including the initial admin password. Read it privately, sign in and rotate the password. Preserve the master key. For automation provide DIDVAN_INIT_USERNAME, DIDVAN_INIT_PASSWORD and DIDVAN_MASTER_KEY or the edge values DIDVAN_CONTROLLER_URL, DIDVAN_NODE_NAME and DIDVAN_API_KEY through a protected environment. The optional DIDVAN_ZURVAN_TOKEN is 64 hex digits. Use single-line URL-safe values. Keep the default paths and loopback health ports. The unprivileged service cannot change legacy settings in /etc/didvan.

## Offline installation and trust

Copy manifest.json, manifest.sig, didvan-install.py and didvan-managed-linux-x86_64.tar.gz from one release into an otherwise empty root-controlled directory. Include tht-install.sh from the pinned tunnel release only if needed. Append `--offline /path/to/bundle` to verify, panel, edge, core, update or tunnel. Installation needs no GitHub connection in offline mode. An edge still needs its controller.

If the checkout is unavailable, verify the bootstrap **before executing it** in a trusted directory. Use a previously authenticated public key and select the exact tag.

```bash
set -eu
openssl dgst -sha256 -verify /root/didvan-release.pem -signature manifest.sig manifest.json
python3 -I - "$TAG" <<'PY'
import hashlib, json, pathlib, sys
manifest = json.loads(pathlib.Path("manifest.json").read_bytes())
name = "didvan-install.py"
if manifest["tag"] != sys.argv[1] or hashlib.sha256(pathlib.Path(name).read_bytes()).hexdigest() != manifest["sha256"][name]:
    raise SystemExit("Unexpected installer")
PY
python3 -I didvan-install.py panel --key /root/didvan-release.pem --version "$TAG" --offline .
```

Run that block as root. The installer rechecks the signature, platform, commit IDs, archive hash and extracted files. Only named regular files are accepted. The public key is pinned on first install. Rotation requires separate authenticated provisioning.

## Operations and recovery

```bash
sudo systemctl status didvan-stack.service
sudo journalctl -u didvan-stack.service -n 100
sudo didvan-stack doctor
sudo didvan-stack backup
sudo didvan-stack update --version "$NEXT_TAG"
sudo didvan-stack rollback
```

Run each operation separately. Set NEXT_TAG to the desired newer stable release. Backups, upgrades, rollback and restore briefly stop the service. Budget downtime for file copies and readiness. Plan maintenance across peers, especially before changing wire formats. The installer stages verified files under /opt/didvan-stack and atomically replaces the current symlink. Updates keep the original role, credentials and data. An unsuccessful health check triggers automatic binary rollback if SQLx migrations still match. A schema change or unreadable database disables automatic restart until recovery. Schema equality alone cannot establish protocol compatibility.

- Backups in /var/backups/didvan-stack contain **unencrypted** secrets, SQLite files, WAL, configuration and ledger data. Restrict access, encrypt off-host copies, preserve ownership and retain matching releases. Manage retention yourself.
- Rollback keeps the live data. It defaults to the previous successful switch. Use `--backup ID` to select another compatible snapshot. An ID is the directory name printed by the backup step.
- Restore replaces application data and service settings, retaining the **live usage ledger**. Reconcile changes since the backup first. Old database state can invalidate grants or lose newer updates. Use `sudo didvan-stack restore --backup ID` and confirm both prompts. For unattended restore only, add `--yes --accept-data-loss`. A corrupt database is copied for manual rescue. Never rewind a live ledger. Whole-host disaster recovery requires [separate reconciliation](operations-backups.md).
- `sudo didvan-stack uninstall` disables and removes this systemd unit and command. It keeps the account, release cache, keys, application data and snapshots. Use `sudo ./install.sh resume` from a trusted checkout to restore the service. The independent tunnel is unaffected.
