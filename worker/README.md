# Cloudflare Worker ingress

This feature requires matching builds of [Didvan](https://github.com/Zurvan-Core/Didvan/tree/master) and [Zurvan](https://github.com/Zurvan-Core/Zurvan/tree/master).

A client uses VLESS over WebSocket with TLS on port 443. The Worker accepts the upgrade and relays the connection to one fixed HTTPS origin. The origin authenticates the Worker before completing the WebSocket handshake. The core verifies the subscriber UUID, applies its existing access and traffic policy and opens the destination connection. The Worker carries traffic. It requires the origin for egress, access control and accounting.

## Boundaries

- Use this only within the scope of written authorization from Cloudflare. See the [service terms](https://www.cloudflare.com/terms/). Both Workers Free and Paid use this module. The account determines the plan. Check [request and CPU limits](https://developers.cloudflare.com/workers/platform/pricing/) against the expected connection rate before enabling a route.
- TLS terminates at the Cloudflare edge. A second verified TLS connection protects the hop to the origin. Treat Cloudflare as a trusted intermediary that can see the VLESS credentials and any unencrypted application data. Do not log request headers, tokens or frames.
- The Worker accepts one hostname and one simple path. It rejects browser Origin headers, subprotocols, early data, query parameters, redirects and ordinary HTTP. Clients must support WSS over HTTP/1.1. REALITY, Vision, raw TCP and native UDP are outside the scope of this transport.
- Use one credential per traffic tier. Keep grants and ledgers enabled, keep your administrative listener private and enforce a destination policy on the core network. Deny loopback, private, link-local, metadata and management destinations for subscriber traffic. The isolated test deliberately allows only loopback. Rate-limit upgrades at the edge. An invalid UUID can consume an upgrade before the core rejects it.
- A Worker credential with an enabled Worker binding does not inherit subsequent general inbounds. Explicitly attaching other inbounds or groups can still mix traffic under one counter. Retire affected credentials before deleting or repurposing an inbound.
- The shared token covers one core process. Use separate processes for separate trust domains. The token authenticates a relay, never a customer. Restrict origin ingress to the authorized relay where possible and keep the origin outside the Worker route.

## Configuration contract

The supplied Wrangler configuration is disabled and has no route. Replace the example hostnames with two distinct names under your control. Use a valid origin certificate for the origin hostname. The public hostname must point to the Worker. Avoid wildcard routes that include the origin.

| Field | Example or meaning |
| --- | --- |
| `PUBLIC_HOST` | `edge.example.invalid` in the Worker, client SNI, Host header and share address |
| `ORIGIN_HOST` | `origin.example.invalid` for the upstream TLS connection |
| `WS_PATH` | `/service` on both hops. One segment with 1 to 96 letters, digits, underscores or hyphens |
| `ORIGIN_TOKEN` | Worker secret containing 32 random bytes encoded as exactly 64 hex characters |
| `ZURVAN_WORKER_TOKEN` | Identical secret in the origin process environment, inherited from the controller if it launches the core |
| `ENABLED` | Only the string `true` enables this relay |

Use a secret store for both copies. Keep the token out of configuration files, subscription links and the panel database. Missing or malformed values prevent startup of the protected inbound. To rotate, disable the route, replace both values and restart the core before enabling the route. Disable the inbound and revoke the affected accounts to end access during incident response.

In the Didvan inbound editor choose VLESS and **Cloudflare Worker (WSS)** under Transmission. Set **Worker Host** and **Worker Path** and configure the origin certificate and key file paths under TLS. Keep port 443, custom share address, explicit user assignment and HTTP/1.1. Disable Proxy Protocol, early data and insecure TLS. Provision a separate managed user for each offer. The public share uses standard `type=ws`. The server uses `type=worker-ws` and expects exactly one matching `X-Didvan-Worker` header. The API exposes only the transport type to provisioning keys.

Each upgrade is handled by the [Workers WebSocket API](https://developers.cloudflare.com/workers/runtime-apis/websockets/). No Worker KV, Durable Objects, customer database or payment credentials are required. The application cannot disable the account's own platform limits. Keep an independent primary route for outages.

## Local verification

From this directory on Linux x86_64, provide the matching `didvan-server`, `zurvan` and Xray 26.12.22 executables in one directory. The script requires Python 3.11+, Requests, cryptography, iproute2 and unprivileged user and network namespaces. Install the runtime before isolating the test.

```bash
node --test tests/*.test.mjs
runtime=$(mktemp -d)
npm install --prefix "$runtime" --ignore-scripts --no-audit --no-fund @cloudflare/workerd-linux-64@1.20261217.1
export WORKERD="$runtime/node_modules/@cloudflare/workerd-linux-64/bin/workerd"
export BIN_DIR=/absolute/path/to/test-binaries
unshare --user --map-root-user --net bash -c 'ip link set lo up && exec python3 -B tests/integration.py "$BIN_DIR" "$WORKERD"'
```

The test creates disposable certificates, accounts, a relay secret and a local echo destination. It checks generated links, authorization, exact directional byte counters, revocation and quota exhaustion. It makes no requests to a Cloudflare account. Edge routing, plan limits and mobile handover need separate field verification.

## Manage from Didvan

Sign in with a Super Admin session and open **Workers**. After receiving written authorization, connect one Cloudflare account and one active zone using an API token scoped to Workers Scripts Edit, Zone Read and DNS Read. Replace the token in Connection Settings. Account and zone changes require an empty list. The panel encrypts the connection and managed catalog in SQLite with its master key. Include the database and that key in protected disaster recovery backups. This requires migration 0014. Standard configuration exports omit the catalog.

Choose **New Worker** and enter an unused subdomain, a separate HTTPS origin and a single WSS path segment. For a manually managed origin, also supply the 64-digit hexadecimal relay secret configured on its core. The local origin uses the server's configured secret. **Create Worker** uploads the bundled module disabled, sets a Cloudflare secret, disables preview and workers.dev endpoints and attaches a custom domain. Cloudflare may take time to provision TLS.

For a disabled Worker using the local origin, select **Set Up Inbound And Certificate**. The panel checks ownership, replaces the Worker secret with the local core secret, and creates a scoped WSS inbound or reuses a disabled one with the same hostname and path. An active listener on port 443 blocks setup. A rejected core configuration rolls back the inbound change. The secret update at Cloudflare is separate. The Worker stays disabled. Verify the origin DNS and public certificate, assign users explicitly, then select **Enable**.

### Local origin prerequisites

Configure the panel with `DIDVAN_WORKER_ORIGIN` and an absolute `DIDVAN_WORKER_CERT_DIR`. Mount that directory read-only at the same path on the local core, with both services running under the same UID. Inject the same random 64-digit hexadecimal `ZURVAN_WORKER_TOKEN` into both services. Mount a dedicated ECDSA P-256 PKCS#8 CA key read-only at `/run/didvan-worker-ca.key` on the panel only. Its CA certificate must have the sole subject CN `Didvan Worker Origin`. Trust it only on the local reverse proxy's upstream connection and verify the configured origin hostname.

The button issues an internal TLS certificate. The reverse proxy needs its own valid public certificate, origin DNS, and a WebSocket route to the core's private port 443 that forwards the upgrade and `X-Didvan-Worker` headers. Maintain public certificate renewal independently. Keep the CA key, shared secret and certificate volume in protected backups.

The list shows the last observed deployment status. **Check Status** reads Cloudflare script settings and the domain association. It does not test subscriber traffic or certificate issuance. If creation stops after upload, check status and use **Attach Domain** once the hostname is available. If the script is missing, verify in Cloudflare before deleting the pending entry and creating it again. Enabling or disabling redeploys the bundled code and retains the existing Worker secrets. Keep these scripts dedicated to Didvan. **Delete Worker** removes the managed custom domain and script after confirmation. The origin and user bindings remain unchanged. Revoke the API token at Cloudflare to immediately end the panel's access.
