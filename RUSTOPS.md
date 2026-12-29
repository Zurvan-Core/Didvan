# Didvan on RustOps

Use the matching `master` branches on Linux amd64. Keep one replica of each service. The panel owns the administrative database and renews policy on a separate core every ten seconds. The core owns its usage ledger. A new pair starts without a public VPN listener.

## Publish the images

1. Run the manual **RustOps image** workflow on Zurvan master first and wait for it to publish `ghcr.io/zurvan-core/zurvan:rustops`. The workflow also publishes the commit SHA.
2. For private images, grant the Didvan repository Actions read access to the Zurvan package. Didvan copies its CLI for validation and key generation. Then run the Didvan workflow on master with the full tested Zurvan commit as `core_revision` and wait for `ghcr.io/zurvan-core/didvan:rustops`. Rebuild Didvan after incompatible core changes.
3. In RustOps **Credentials & Registries**, configure GHCR read access for private images or reuse a GitHub credential with `read:packages`. Select the credential for both projects. Never place registry credentials in application variables.

## Configure the stack

1. In **Projects & Stacks**, create `didvan-stack` with an isolated per-stack bridge. Import both Git repositories with a saved credential, select the branch above and leave Loopback Port blank. Assign Zurvan order 10 and didvan order 20. Leave the global shared network off.
2. In **Stack → Env**, set `DIDVAN_ZURVAN_TOKEN` to the output of `openssl rand -hex 32`. Only these two services should join this stack. The management API uses a bearer token over the private bridge.
3. In **didvan → Environment**, set `DIDVAN_MASTER_KEY` to a separate output of the same command, plus `DIDVAN_INIT_USERNAME` and a unique long `DIDVAN_INIT_PASSWORD`. Never reuse the examples. The admin is created on an empty database only. Preserve the master key across releases. RustOps injects `DIDVAN_DATABASE_URL` and mounts /data. The panel runs its own migrations at startup. Plain Compose alone does not provide this volume.
4. The default `DIDVAN_ZURVAN_API=http://zurvan:9090` uses private DNS. An optional RustOps override is `http://${{zurvan.HOST}}:9090`. Keep Zurvan's project port blank to prevent automatic domain creation. Attach an HTTPS domain only to didvan. Its secure cookies require TLS at the reverse proxy.
5. Under **Git & Webhook**, choose successful GitHub Actions workflow **RustOps image** with digest pinning. Configure the workflow_run webhook for each project. Preview both with **Dry-Run**, then **Deploy Changed**. Check **Runtime Services & Logs** for both health checks. Use RustOps to restart or stop the core. Local process controls in the panel are disabled.

The panel publishes 127.0.0.1:8443. Its /health returns 503 until the ledger and an active confirmed lease agree. Back up the SQLite volume, the core ledger volume and secrets together. Restore a matching pair with both services stopped. Image rollback does not roll back data. Existing host installations require an explicit offline data migration before first startup.

See the [core guide](https://github.com/Zurvan-Core/Zurvan/blob/master/RUSTOPS.md) for data ingress. The optional Worker is deployed separately.

## Local verification

Build the web assets, then run `cargo build --locked -p didvan-server` here and `cargo build --locked -p zurvan-cli` in the sibling Zurvan checkout. Run `bash tests/rustops.sh` on Linux with unprivileged user namespaces, iproute2, OpenSSL, curl and Python 3. It tests authentication, readiness, loss of core connectivity and restart against temporary databases in an isolated network.

## Remote edges

Keep sales and billing in OstaVPN. Use a single managed Didvan controller database. Install the matching core and Didvan first. After a successful Didvan image workflow on the source branch, run `bash ops/publish_edge.sh` from that commit. The resulting `rustops-edge` branch has a root manifest and a Compose image pinned to the Didvan commit. The image contains the core, REALITY helper, agent and launcher.

1. Prepare one Linux amd64 RustOps server per edge with Docker, a verified SSH host key and an SSH alias allowed to forward its local RustOps CLI socket. The remote SSH user needs permission to use that socket. Keep it private. Configure registry credentials in RustOps if required.
2. In Didvan register a remote public address and assign an enabled managed VLESS TCP inbound listening on `0.0.0.0:18443`. Allocate the subscription to the intended nodes. Create a separate read-only API key named `edge:<node UUID>`. Supply its raw token through the operator's secret manager as the variable named by `key_env`. Use a different key for every node.
3. Create a private inventory outside the repository. Optional `credential_id` and `registry_credential_id` fields refer to saved credentials on that host. Controller origins must serve the agent API at /api/v1. All origins must lead to the same fenced writer.

```json
[
  {
    "host": "edge-a",
    "name": "edgeA",
    "controllers": ["https://control-a.example.org", "https://control-b.example.org"],
    "key_env": "EDGE_A_KEY"
  }
]
```

4. Run `python3 ops/rollout.py /secure/fleet.json` for read-only identity checks. Then add `--apply`. The tool creates the RustOps project, seeds the four required secrets once, runs dry-run and deploy, checks the resulting revision and health, and stops on failure. Retry only after inspecting failed releases. Prevent concurrent operators or changes to the deployment branch during rollout. Configure controllers and key rotation explicitly in RustOps before changing the project identity. Preserve the core token and volume. Never delete or duplicate an enrolled ledger.
5. For manual import use **Projects → New** with the Didvan Git URL and `rustops-edge`, Compose service `edge`, no application domain, no shared network and no webhook. In **Environment** set DIDVAN_NODE_NAME, DIDVAN_CONTROLLER_URL (comma-separated), DIDVAN_API_KEY and a unique DIDVAN_ZURVAN_TOKEN from `openssl rand -hex 32`. Check **Dry-Run**, then **Deploy**. Check runtime logs and the Didvan node acknowledgement.
6. On the host route the intended public port through a TCP passthrough to 127.0.0.1:18443. Keep public and advertised ports consistent. The host health endpoint on 127.0.0.1:19090 checks a fresh acknowledgement and listener. The authenticated API stays on container loopback. A first installation needs a reachable controller. Check an external client separately before admitting traffic.

## Outage policy

Upgrade all agents and cores before increasing DIDVAN_EDGE_LEASE_SECONDS on the controller. It applies to all remote nodes. Start with 60 seconds. Set 900 for a 15-minute window if the delay in revocation is acceptable. The maximum is 3600. The edge image sets ZURVAN_OFFLINE_MAX_SECS to 3600 to permit bounded recovery. Standalone cores default to 120 without restart recovery. Keep clocks synchronized. Do not rewind the host clock or restore a stale ledger.

An edge retains its original absolute deadline and local quota share through an outage. Revocation, rate changes and limit reductions may take the remaining lease time to reach it. Never reassign its remaining budget while partitioned. A recovered grant requires a matching configuration, ledger and policy chain. Failed reconciliation requires investigation. Preserve the last known configuration and ledger together, including SQLite WAL data. A health check may fail while an offline grant still permits forwarding. Keep the existing process alive during partitions.

Multiple controller addresses are tried on transport failures and server errors. Authentication and policy denials stop that cycle. Discovery uses a separate short deadline. With no confirmed routes, a managed subscription returns 503 with Retry-After. Already downloaded multi-route profiles select a fallback in Mihomo or a latency-tested route in sing-box and Zurvan. Configure DIDVAN_FAILOVER_PROBE_URL to an operator-controlled HTTPS endpoint returning 204. The default is https://www.gstatic.com/generate_204. Probes consume traffic and disclose the exit IP to the endpoint. Raw URI consumers need their own selection logic. Active TCP sessions require reconnection.

## Controller availability

The Compose panel enables DIDVAN_HA_STANDBY=1 with the external core. Two processes contend on the same local database file before migrations. The lock holder owns the listener. A supervisor replaces failed processes. The watchdog checks /live for controller responsiveness independently of core health. Persistent failure exits the container for restart. Route core-dependent checks to /health. Do not run maintenance or replace the database file under a live process.

For host failover, move the whole RustOps controller VM, including both volumes, secrets, network identity and core, under a fencing-capable HA manager. Never share SQLite WAL over a network filesystem or promote independent replicas. A single VM remains the writer. On an existing Proxmox cluster with tested watchdog fencing, quorum, redundant shared VM storage and equivalent network bridges, run `python3 ops/controller_ha.py 101 didvan` from an authorized cluster node with the actual VM ID and name. The optional profile checks cluster status, running VM identity and storage visibility. After verifying fencing and backups, add `--apply-after-fencing-drill` to enroll the VM. It does not create, power off or migrate a VM during preflight. Existing HA policy is preserved. See the [Proxmox HA guide](https://github.com/proxmox/pve-docs/blob/production/ha-manager.adoc) and [SQLite WAL constraints](https://sqlite.org/wal.html).

Before claiming host availability, isolate the active hypervisor in a disposable cluster, confirm fencing before takeover, verify only one writer, compare ledger IDs and cumulative counters, check subscriptions and measure the outage against the lease. Repeat with lost quorum, blocked storage and rejoining hosts. A local process drill cannot establish host RTO or RPO.

## Reproducible offline upgrades

Both manual workflows export the tested Linux archive, an image archive, the image ID and checksums for three days in GitHub Actions. Download the artifact for the exact commit from a successful run. Check the image archive with `sha256sum --strict -c deployment.sha256`, run `docker load -i image.tar.gz` and compare the loaded image ID with `image.id`. Use the full commit tag in Compose with `--pull never` for an offline deployment. A future automatic RustOps deployment still needs working registry access.

For a manual offline build with a verified managed release, run `bash ops/load_release_core.sh REVISION VERSION ARCHIVE_SHA256 LAUNCHER_SHA256` with independently verified hashes and a numeric version. Pass `--build-arg CORE_IMAGE=paired-core:REVISION` to Docker. The CI path requires read access to GHCR.

## Native release handoff

The Didvan **RustOps image** run also exports `managed-<didvan SHA>-<zurvan SHA>` for the [signed release workflow](RELEASE.md#signed-native-releases). The native archive takes both binaries and helpers from the same tested image. The panel image includes the matching Zurvan CLI and REALITY worker. The workflow compares them with the pinned core before packaging. The native edge reuses edge.sh, stores its ledger outside restorable data and restricts readiness to loopback. Container deployments keep their existing network and volume paths.

Use the manifest pair to select the matching commit tags and pin their image digests in RustOps. In **Projects & Stacks** import Zurvan and Didvan using a saved Git credential, leaving Loopback Port blank. Assign an isolated bridge and deploy the core before the panel. Keep the core private. Use the stack's encrypted environment for shared secrets and the panel Environment editor for bootstrap values. Configure registry credentials under **Git & Webhook**, select the successful **RustOps image** trigger, run **Dry-Run Deploy Preview**, then **Deploy Changed**. Confirm both health checks in **Runtime Services & Logs**. Keep the panel database and ledger volumes attached. The native installer manages a separate systemd deployment and does not modify RustOps volumes.
