## Didvan managed build preview

Pair the Linux x86_64 distribution with the matching Zurvan build. The archive includes the panel, agent, didvan-migrate and didvan-backup. Verify the archive and its internal checksums before installation. Take an online backup of the controller database and every node ledger, save keys separately and verify a recovery copy before switching versions. Schema migrations 0011–0033 run on startup. Keep the current ledgers during rollback and reconcile new usage before restoring any older database.

The release includes tunnel management, migration previews, legacy subscription handling and [backup and recovery](docs/operations-backups.md). Use a fresh isolated database for migration trials. The 72-hour recovery exercise and a live migration pilot remain open.

### Upgrade boundaries

Migrations 0001–0010 retain the original Didvan checksums. Existing smart tunnels remain under `/api/v1/tunnels`. Managed tunnels use `/api/v1/managed-tunnels` and require a compatible external tht agent. Use a verified local installer or [serve it from the panel](docs/configuration-env.md#optional-tunnel-installer). Migration numbers from independently developed databases can conflict. Never edit SQLx checksums or open such databases in place.

Stage the upgrade offline with a copy of the database. Stop legacy agents before switching accounting to `/agent/traffic/snapshot`. Rotate node credentials and confirm node-specific leases before admitting traffic. The old SSH bootstrap, single-binary switch and temporary IP-ban policy endpoints are outside this build. Use paired artifacts, explicit enrollment and the per-user connection limit. Keep the old binaries and a consistent pre-upgrade backup for rollback.

### Paired XHTTP changes

Local debug builds passed the [Split-IP matrix](docs/split-ip.md#isolated-verification) with shared, independent and mixed identities. This does not qualify a release package or establish network availability. Use matching development builds. See [capacity test scope](https://github.com/Zurvan-Core/Zurvan/blob/master/docs/capacity.md).

The [adaptive XMUX preset](docs/split-ip.md#adaptive-xmux) expands to standard client fields. A local run on 2026-12-27 used Xray 26.12.22, Throne 1.4.6 (embedded Xray 26.11.9) and the native client with TOML and URI input. The eight combinations of upload mode and independent TLS or REALITY identities passed on loopback. The REALITY load run completed 8000 exchanges with 16 workers per client run. TLS used the lab CA or test certificate pins. Mobile network performance remains unmeasured.

1. Save the working configuration securely. Stage matching panel, agent and core builds on a test pair. Confirm existing shared profiles before enabling independent settings.
2. Check both policy acknowledgements, the user grant on A, client imports, transfer integrity and exactly one quota debit. Reconnect after restarting B. Repeat with packaged binaries and real client devices.
3. Before downgrading, expand any `"xmux": "adaptive"` presets to explicit limits and restore a compatible shared profile on the newer build. Verify both nodes and refresh subscriptions. Preserve the current ledger. Test the downgrade on the staged pair first.

## Build the managed Linux archive

Use a clean checkout and build both projects from the paired development revisions. The managed package is separate from the standard release workflow. The workspace version alone cannot identify compatible development binaries. Record the full commit IDs and verify the REVISION file in each package.

```bash
pnpm --dir web install --frozen-lockfile
pnpm --dir web build
cargo build --locked --release -p didvan-server -p didvan-agent
bash packaging/package-release.sh
(cd dist && sha256sum --strict -c SHA256SUMS)
```

Extract the archive into a new directory and run its own install.sh. The installer verifies file checksums and updates the current symlink under the chosen PREFIX. It does not start services. Keep a separate prefix for each staging build.

## Managed operation

Use one controller writer and one private on-disk SQLite ledger per core. Set `ZURVAN_LEDGER` to an absolute, persistent, writable path on the controller and independently on each remote core. The local child inherits the controller's setting. The generated core API section carries `require_ledger = true`. Without enrollment, a legacy process still uses volatile counters. Never reuse a ledger across nodes or deploy legacy mode for quota enforcement.

Keep core management on a loopback IP with gRPC disabled. Use independent random secrets of at least 32 bytes. Keep files and environments private. On the controller set `DIDVAN_MASTER_KEY`, `DIDVAN_ZURVAN_TOKEN`, `DIDVAN_ZURVAN_BIN` (absolute Zurvan path), `DIDVAN_LISTEN=127.0.0.1:8443`, `DIDVAN_ZURVAN_API=http://127.0.0.1:9090` and persistent `DIDVAN_DATABASE_URL` and `DIDVAN_ZURVAN_CONFIG`. Bootstrap with `DIDVAN_INIT_USERNAME` and `DIDVAN_INIT_PASSWORD` in a private environment, then remove the bootstrap variables. Use HTTPS for clients, enable `DIDVAN_SECURE_COOKIES` over HTTPS and protect admin access. Only use plaintext test inbounds on loopback.

For a new edge start the core with a private bootstrap configuration containing a loopback REST listener, `api.require_ledger = true`, a unique `api.secret`, and a direct outbound. Keep the controller secret off the edge. Configure the agent with `DIDVAN_CONTROLLER_URL` (HTTPS), `DIDVAN_NODE_NAME`, `DIDVAN_API_KEY`, `DIDVAN_ZURVAN_CONFIG`, `DIDVAN_ZURVAN_API_URL` and the matching local `DIDVAN_ZURVAN_TOKEN`. Use a 15 second heartbeat and the default 60 second policy lifetime. Synchronize clocks. Expired policies deny traffic even when the agent has stopped.

## Accounting and recovery

A core reserves quota in SQLite before forwarding and confirms the accepted bytes after writing. A crash or interrupted write can leave `unsettled` bytes. Those reservations reduce capacity and stay separate from confirmed usage. Reconcile them against independent evidence before making adjustments. A snapshot identifies the ledger by `runtime_id` and each account by UUID and quota epoch. Repeating a snapshot does not duplicate confirmed usage.

The panel's encrypted configuration export omits the managed ledger, account assignments, operation history and revocations. Managed mode refuses to merge that export through the restore API. Back up the controller database, vault key, configurations and node ledgers together using a consistent SQLite backup or a clean shutdown. Migration 0011 assigns existing users to the local node and records the existing usage baseline. Keep the old binaries and a pre-migration backup. Rollback requires restoring a compatible data set, reconciling intervening usage and waiting for outstanding grants to expire. Replacing a pinned ledger stops renewal. Never delete ledger pins to reset counters.

## REALITY and node acknowledgements

Use the paired panel, agent and core. The Linux archive includes a required sibling executable named `zurvan-reality` and third-party notices. Build it with Go 1.27 using `bash packaging/reality/build.sh` in the core checkout before packaging. The core passes accepted connections to the pinned XTLS REALITY implementation over a private Unix socket. The worker opens no additional listening port. Keep the installation directory writable only by trusted operators. Replacing a failed worker allows new connections. Clients on that worker must reconnect.

Configure a valid TLS destination, DNS server names, an X25519 private key and one or more even-length hex short IDs of up to 16 digits. Didvan derives the public key for subscriptions. Keep node clocks synchronized. Do not copy private keys into client profiles.

An agent now confirms the latest lease after the core accepts it and any changed configuration is persisted. An old agent cannot confirm these leases. The controller only advertises managed grants with an active confirmation and matching inbound settings. Confirmations are in memory. Subscriptions may be empty after a controller restart until renewal. If a node disconnects, a previous confirmation may remain visible until its expiration. A successful provisioning request alone does not establish edge availability.

## Policy history

Migration 0012 and the core ledger track policy succession per node. A controller offers a fresh lease based on the last applied identifier reported by the core. The core durably records the new identifier before installing grants. A lost response can be reconciled on the next snapshot. Replayed policies and divergent copies fail closed. Use a single controller writer and one agent per ledger. Upgrade all components together. Before first activation, back up each ledger and the database together. An older core cannot report the required policy identifier.

If the history diverges, isolate the node and restore a matched pair from a known good backup. Preserve all copies for reconciliation. Rolling back both stores together cannot detect a missing event by itself. Reconcile revocations and usage against independent records before resuming service.

## Recovery check

Run the paired test with `DIDVAN_RECOVERY=1` on an isolated Linux system with IPv6 loopback. This exercises the IPv6 share link, IPv4 and IPv6 destinations, subscription token rotation, refusal to merge an old partial export, and a cold SQLite backup restored in a fresh directory. It verifies the last captured deletion, recorded usage, ledger identity and replay of the original order. The test also restores the controller to before deletion with a current ledger and verifies that no grants resume. Use DIDVAN_ISOLATION=1 separately to test reseller ownership, capacity races, malformed credentials and concurrent updates during revocation.

## Qualification limits

Managed profiles are limited to VLESS. The isolated reference test covers VLESS over raw TCP with REALITY and Xray 26.12.22. It checks generated profiles, round trips, short ID rejection, worker recovery and revocation. Vision and other client implementations are unqualified. Local TLS/XHTTP checks do not qualify mobile clients, arbitrary transport combinations, production load, public networks or billing. Release qualification requires two continuous hours in each isolated path. This short run does not establish multi-day reliability. Per-user byte quotas are statically split across the assigned nodes. Unused portions stay on their original nodes. Changes reach an offline node only on successful synchronization or lease expiry. IP limits and inbound-wide totals are not strict global concurrency or traffic controls. Avoid selling those guarantees.

## Provisioning API

- Use a separate bearer credential with scope `provisioning`. It can manage users across this controller, read inbounds and check core status. Reserve it for the trusted provisioning service. Keep orders, balances, payments and bot code outside the panel. Scoped credentials cannot start browser sessions.
- Register each edge, bind enabled inbounds with `PUT /api/v1/nodes/{uuid}/inbounds` using an array of inbound UUIDs, then issue a `read_only` key named `edge:<node UUID>` for that node. The four-letter prefix and UUID bind the credential to agent routes. Only share outbound and routing configuration with trusted operators.
- Send `POST /api/v1/users` with username, `inbound_ids`, `traffic_limit_bytes` (zero means unlimited), `reset_strategy`, `ip_limit`, optional `lifetime_seconds`, optional `node_ids` and a stable `operation_id` UUID. Without nodes the allocation is local. Use the same operation ID and payload for retries. A successful replay returns 200 with the same account. A changed payload, deleted original or duplicate username returns 409. Never derive connection credentials from the order ID.
- Use `GET /api/v1/users?username=...` for reconciliation. Use `PUT /api/v1/users/{id}` with an absolute `expire_at` or `clear_expiry` for changes. Rotating a subscription token leaves the VLESS UUID unchanged. A remote assignment is eventually applied. A removal may already be committed when a local core error returns 502. Verify state after a failed request.

## Portal paths

Direct browser requests for the public portal load their assets from the site root even when the administration panel uses a custom prefix. If the panel itself uses the portal path, the UI shares the public subscription URL instead. Raw subscription formats still require a valid token. Check both installations by running the isolated lifecycle lab with `DIDVAN_PORTAL=/`, `DIDVAN_PORTAL=/control` and `DIDVAN_PORTAL=/portal` in separate runs. Use the Groups page for inbound group management.

The root asset fix and consolidation of group editing adapt [Didvan PR 3](https://github.com/Zurvan-Core/Didvan/pull/3).

## Signed native releases

Use [the unified installer](docs/installer.md) for new systemd hosts. Its stable bundle uses exactly the six executables, edge launcher and REALITY notices from the tested RustOps image. The separate component archives above remain useful for staging. The original musl archives retain their standalone layout for legacy consumers.

1. Provision an RSA signing key in a trusted release environment. Protect the GitHub environment `managed-release` with master-only deployment rules and reviewer approval. Store the private PEM as the environment secret `DIDVAN_RELEASE_PRIVATE_KEY` and its public PEM as the environment variable `DIDVAN_RELEASE_PUBLIC_KEY`. Distribute the authenticated public key independently. Never commit the private key. Missing keys or an incorrect pair fail signing.
2. Publish the tested core and run **RustOps image** from Didvan master with its full core revision. The workflow tests the native package in a temporary prefix using a throwaway key, including controller, core, edge enrollment, persistent restart and binary rollback. It retains the unsigned managed pair for 14 days. Record the workflow run ID and both commit IDs.
3. On the same Didvan master commit run **Release Didvan** with a fresh stable vMAJOR.MINOR.PATCH tag, that Didvan run ID as `rustops_run` and the same `core_revision`. The signing job checks the run repository, workflow path, event, branch, status, commits, bootstrap and package layout. A new master commit requires a new RustOps run. Prerelease drafts contain only standalone archives.
4. Inspect the draft before publication. The signed manifest binds the release tag, platform, both Git revisions, archive, extracted files and bootstrap SHA256 values. Verify all four managed files offline using the independent public key. Test on a disposable systemd host before approving rollout. The release job creates a draft only.

Run `python3 -B tests/installer_test.py -v` for isolated signing, tamper, backup, rollback and migration tests. For integration testing run `python3 -B tests/installer_live.py DIRECTORY DIDVAN_SHA ZURVAN_SHA` on a disposable copy of the unsigned managed artifact with loopback ports 8443, 9090 and 19090 free. The integration test creates and removes temporary manifest files and runs real processes with a test service adapter. It never controls the host systemd manager.
