# XHTTP Split-IP

Independent settings for two managed nodes require the paired development builds. See the [capacity measurements](https://github.com/Zurvan-Core/Zurvan/blob/master/docs/capacity.md). Follow the [upgrade and rollback checklist](../RELEASE.md#paired-xhttp-changes) before changing an existing pair.

The client sends application uploads and downloads over different HTTP/2 connections. TCP acknowledgements and TLS and HTTP control frames still travel in both directions. Choose one of two layouts.

| Layout | Client upload | Client download | Accounting |
| --- | --- | --- | --- |
| One server with two IPs | IP A | IP B on the same listener | One local session |
| Two independent nodes | Upload core A | Download core B | One session and one ledger on A |

## Set up the inbound

1. Install the matching Didvan, agent and Zurvan builds on the controller and each serving node. Use two different addresses of one IP family. A shared listener uses one port and path. Two managed nodes can use separate ports and paths. Use `0.0.0.0` for IPv4 or `::` for IPv6. Restrict ingress to the intended service addresses and ports.
2. In Didvan create a VLESS inbound, choose XHTTP, enable **Split-IP** and set **Upload IP** and **Download IP**. Select `stream-up` for a continuous POST or `packet-up` for sequenced POSTs. Set the upload path, for example `/lab`, and keep flow, encryption and decryption at `none`.
3. Configure verified TLS with explicit certificate and key paths and h2 first in ALPN, or configure REALITY with a valid key pair, destination, server names and short IDs. **Download SNI** defaults to the first server name. If different, include it in the appropriate certificate SANs or REALITY server names.
4. For one server, leave **Two Separate Nodes** off. Route both IPs to one inbound in one process. Assign the inbound and the user to the serving node.
5. For two servers, sign in as Super Admin, enable **Two Separate Nodes** and choose two different registered nodes for **Upload & Quota** and **Download Node**. Managed mode is required. This selection assigns the two roles automatically. The nodes page shows their roles. Use the inbound editor to change the pairing.
6. Assign the subscription to the upload owner. In OstaVPN choose the single paired entry in the plan or template. For paired-only orders the provider can select owners automatically. For a mixed plan select the required owners explicitly. The existing node, inbound and subscription weights apply to the ledger on A. B receives no user roster or quota for this inbound. When changing ownership, plan the allocation of existing users separately. Editing a pair does not migrate outstanding quota or active sessions.

## How the two nodes communicate

```text
Client  -- XHTTP POST -->  A  <-- destination socket -->  Internet
Client  <-- XHTTP GET --   B  <-- response stream ----   A
                           B  -- authenticated GET -->   A
```

B terminates the client download connection and opens an authenticated HTTP/2 connection to A's advertised upload IP and port. Allow B to reach this address. A accepts download requests with a valid pair credential and rejects direct client GET requests. B accepts download requests only. A matches the two streams by session ID, authorizes VLESS and opens the destination connection. The destination sees A's egress IP. The controller distributes policy and receives usage reports. Neither traffic leg goes through the controller when A and B are remote edges.

The B-to-A connection uses the upload SNI and verified TLS or REALITY. By default both nodes share one identity. For independent identities, enable separate download security in the inbound editor. Select TLS or REALITY for each leg. Place the TLS certificate and key on the node that terminates that leg. For REALITY, generate separate keys and short IDs and configure each destination and SNI. Node B receives its own private settings and only the public settings needed to connect to A. B forwards the original session ID to the upload path even when the client uses a different download path. Protect both hosts, agent credentials, the controller master key, generated configurations and backups. Didvan derives a separate pair token for the current inbound configuration. Clients receive the public connection settings only. The inter-node link carries the full download volume and needs enough capacity. Its latency and availability affect the session.

The API uses `share_address_strategy = custom` and `share_host_override` for the upload address. The decoded `transport_json` for upload IP `192.0.2.10` can look like this. Replace both UUIDs with real node IDs. Omit `node_pair` for one server.

```json
{
  "type": "xhttp",
  "mode": "stream-up",
  "path": "/lab",
  "download_settings": { "server": "192.0.2.11", "server_name": "service.example.org" },
  "node_pair": {
    "upload": "b73e89fe-41ef-4b13-9ed2-2584418d029a",
    "download": "a9c826a7-19d6-4dd1-90b6-245de7ed0589"
  }
}
```

## Independent node settings

Upgrade both cores and their agents before saving new options. In the decoded `tls_json`, the root describes A. Optional `download` holds a complete server identity with the same fields for B. Omitting the object shares A's identity. Avoid placing private material in transport options, public hosts or subscription links. Protect the panel database and backups as secrets. Both ports are reserved while the inbound is enabled.

```json
{
  "security": "tls", "enabled": true, "server_name": "up.example.org",
  "alpn": ["h2"], "certificate_path": "/etc/tls/up.crt", "key_path": "/etc/tls/up.key",
  "download": {
    "security": "tls", "enabled": true, "server_name": "down.example.org",
    "alpn": ["h2"], "certificate_path": "/etc/tls/down.crt", "key_path": "/etc/tls/down.key"
  }
}
```

Example transport for a pair with different paths. Keep the same user and upload mode for the session. Download is a GET in either mode. Omitted port and path inherit the upload values. A download host can be set independently. A separate identity defaults to its own SNI. Host catalog download overrides affect published client addresses, ports and SNI only.

```json
{
  "type": "xhttp", "mode": "stream-up", "path": "/send", "host": "up.example.org",
  "xPaddingBytes": "150-900",
  "xmux": {
    "maxConnections": 1, "cMaxReuseTimes": "64-128",
    "hMaxRequestTimes": "600-900", "hMaxReusableSecs": "1200-2400"
  },
  "download_settings": {
    "server": "192.0.2.11", "port": 8443, "server_name": "down.example.org",
    "path": "/receive", "host": "down.example.org", "xPaddingBytes": "150-900",
    "xmux": {
      "maxConcurrency": "4-8", "cMaxReuseTimes": "32-64",
      "hMaxRequestTimes": "400-700", "hMaxReusableSecs": "900-1800"
    }
  },
  "node_pair": {
    "upload": "b73e89fe-41ef-4b13-9ed2-2584418d029a",
    "download": "a9c826a7-19d6-4dd1-90b6-245de7ed0589"
  }
}
```

Use **Fill Blank Fields With Example Values** in **XMUX & Padding** to try these settings without changing any populated fields. These are test values. Each endpoint has its own optional settings. Use positive integers or ordered ranges. Padding is bounded to 4096 bytes. Set only one positive value among `maxConnections` and `maxConcurrency`. Leave generic Mux disabled. The [XHTTP reference](https://github.com/XTLS/Xray-core/discussions/4113) explains connection and request budgets. Test time to first byte, transfer integrity, reconnects, and resource usage on each network before rollout. An inbound byte total alone cannot establish a blocking threshold. Transport options require network reachability to both IPs.

## Adaptive XMUX

In **XMUX & Padding**, choose **Apply Adaptive XMUX** separately for Upload or Download. It clears that leg’s connection count, sets concurrency to 2, connection reuses to 8–16 and reuse time to 60–180 seconds. It keeps any request limit, padding and endpoint identity. Review the fields before saving and refresh the client subscription. To undo, restore the previous field values for that leg.

The panel API also accepts `"xmux": "adaptive"` on the transport or its `download_settings`. This preset replaces the XMUX object. Use individual fields to keep a custom request limit. Didvan expands the preset into standard fields in Xray JSON, the VLESS link and native TOML. Expand or remove the shorthand before downgrading the panel.

With XMUX configured, the native client adjusts sharing as latency changes. The new core automatically adjusts HTTP/2 receive windows independently of this preset. Stream windows range from 256 KiB to 1 MiB and connection targets from 1 to 4 MiB. Each receiver controls its own window. Xray and Throne use their own client algorithms with the exported limits. Updating only the panel cannot change a running core.

## Delivery and failure handling

- Didvan publishes a two-node route after both cores confirm the current configuration and A has a valid grant for the user. The provisioning API returns `split_ip` and, for two nodes, `upload_node_id`. An unconfirmed pair is withheld from subscriptions. Health and lease updates are asynchronous.
- Use the portal's Xray Split-IP JSON or Zurvan TOML. For multiple Xray profiles select one object from the returned array before running the Xray CLI. Raw and Base64 VLESS links require a client that preserves `extra.downloadSettings`. Clash and sing-box exports omit split routes and return HTTP 406 for a split-only subscription.
- On a stock [RustOps edge](../RUSTOPS.md#remote-edges) forward each public TCP endpoint on port 18443 to its serving host's loopback listener at `127.0.0.1:18443`. Preserve the original TLS stream and keep management ports private. Use wildcard binding inside the container. Adapt the edge mapping and readiness check if the port changes.
- A and B are complementary roles. Losing either connection requires a new session. Publish a second complete pair for failover. Each pair requires its own available inbound port in Didvan. An established stream cannot migrate between processes.

## Isolated verification

Build the debug server, agent and matching core first. Run the matrix from the Didvan repository root in a fresh Bash session. Set `DIDVAN_XRAY` and `CORE` to absolute executable paths. The lab uses Linux network namespaces, loopback, OpenSSL, curl with HTTP/2 and Python 3.11+ with requests. Leave both node flags unset for one server. Set only `DIDVAN_SPLIT_NODES=1` for a local owner with a remote download edge. Use both flags for two remote agents and separate cores. Repeat with `export DIDVAN_SPLIT_IPV6=1` for IPv6.

```bash
test -x "${DIDVAN_XRAY:?Set DIDVAN_XRAY to the Xray executable}" || exit 1
test -x "${CORE:?Set CORE to the matching zurvan executable}" || exit 1
export DIDVAN_XRAY CORE
export DIDVAN_SPLIT_NODES=1 DIDVAN_SPLIT_REMOTE=1
for layout in "" 1 mixed; do
  for mode in stream-up packet-up; do
    for tls in "" 1; do
      DIDVAN_SPLIT_INDEPENDENT="$layout" DIDVAN_SPLIT="$mode" DIDVAN_SPLIT_TLS="$tls" \
        unshare -Urn bash -ec '
          ip link set lo up
          python3 -B tests/lifecycle.py target/debug "$CORE"
        ' || exit 1
    done
  done
done
```

The loop runs 12 combinations on two remote agents. Empty `layout` shares one identity, `1` uses separate identities of the same type and `mixed` switches the download security. Empty `tls` selects REALITY on A and `1` selects TLS. For a single server or a local owner, use only the empty layout. Leave flags empty or unset to disable them.

To exercise the preset on both legs, use `for layout in 1 mixed; do` and export `DIDVAN_SPLIT_ADAPTIVE=1`. To add the Linux Throne client, set `DIDVAN_THRONE` and `DIDVAN_THRONECTL` to absolute executable paths. Use a build with headless support and its matching CLI. The test starts a new instance with a temporary data directory inside the loopback namespace and checks the imported settings in its own SQLite database. For TLS the fixture pins each lab leaf certificate in the test URI. For REALITY it imports the original Didvan URI. The test checks both remote sockets and the exact application bytes on A.

For the local load check replace the outer loop header with `for layout in 1; do` and the inner header with `for tls in ""; do`. Export `DIDVAN_SPLIT_SESSIONS=1000` before starting. Each mode runs 1000 loopback exchanges per client input (Xray JSON, Zurvan TOML and Zurvan VLESS URI), with one user and 16 workers. The two modes total 6000 exchanges. Adding Throne brings the total to 8000. This test does not measure simultaneous subscriber capacity.

The lab checks invalid settings, policy confirmation, unavailable endpoints, concurrent transfers, payload integrity, exact per-user accounting and revocation. With two remote agents it also kills and restarts the download core and verifies reconnection. To test controller loss instead of download restart, set `DIDVAN_SPLIT_OFFLINE=1` with both node flags and the default 18-second lab lease. The test verifies a new connection during the lease and denial after expiry. Set `DIDVAN_OSTA_LAB` and `DIDVAN_OSTA_PYTHON` to the OstaVPN checkout and its Python interpreter for sales integration. Keep the temporary test CA scoped to the lab.
