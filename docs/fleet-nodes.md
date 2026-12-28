# Fleet & Nodes

Didvan supports multi-server deployments using the lightweight Rust daemon **`didvan-agent`** (`didvan-agent`) alongside a primary `didvan` (`didvan-server`) controller and `Zurvan` edge cores.

---

## Node Registry & 3D Fleet Globe

- Register remote edge/exit nodes on the **Nodes** page (`POST /api/v1/nodes`) with name, address, API port, country code, latitude/longitude, and tags (e.g., `EU-Edge`, `US-Exit`).
- The Fleet view plots all registered nodes on an interactive **COBE 3D Globe** with live online/offline status, CPU usage, RAM usage, and active connection counts.

---

## `didvan-agent` (`didvan-agent`) Remote Node Daemon

See [RustOps deployment and recovery](../RUSTOPS.md#remote-edges). Use one read-only key named `edge:<node UUID>` per registered node.

Each interval the agent submits the durable cumulative snapshot, requests the successor of its installed lease, installs it on the local core, persists the node configuration and confirms the lease by heartbeat. A lost acknowledgement is reconciled from the ledger on the next cycle. An expired or missing authorization blocks forwarding.

## Weighted traffic

Upgrade Zurvan on each managed node, the agents and Didvan before enabling rates or updating the sales catalog. Back up the controller database and all ledgers together. Keep the existing ledger identity and policy chain. Legacy counters and pending reservations start at 1×. A rated grant uses a tag-to-percent map with an empty legacy allowlist, so an older meter cannot accidentally serve a weighted subscription at full price.

A super admin can open **Traffic multipliers** at `/traffic-rates`. The first configured value wins in this order.

1. Subscription (the Didvan user)
2. Inbound
3. Node
4. Default of 1×

Empty means inherit. A value of 1 explicitly overrides a discount. A value of 0 waives the quota charge. Set a separate raw cap to bound free traffic. Quota and raw caps are split across assigned nodes using the existing fleet allocation. Inbounds on the same node spend the same account budget. A disabled or expired account still cannot connect.

The UI accepts 0 to 10 in steps of 0.01. The API accepts integer percentages from 0 to 1000. GET `/api/v1/traffic-rates` returns the three mappings, per-user raw byte counts and raw caps. PUT replaces one target's policy. Include the current raw limit when editing a subscription to retain it. Send null to clear a field.

```json
{"kind":"users","id":"00000000-0000-0000-0000-000000000001","rate_pct":50,"raw_limit":10737418240}
```

A saved change takes effect when the next policy reaches the node. In-flight reservations retain their original price. The meter accumulates hundredths of a byte across uploads and downloads within each account epoch. Node and inbound usage remain physical bytes. User quota and user traffic history use charged bytes. Duplicate cumulative reports advance neither counter.

The sales provider sends a subscription policy with POST `/api/v1/users/rated`. PUT `/api/v1/users/{id}/rated` accepts a future rate and an optional `add_raw_bytes` with a changed total quota or expiry. Retrying the same absolute quota and expiry does not add the raw allowance twice. A traffic reset starts a new accounting epoch for consumed accounts. Keep the rated endpoints restricted to the service owner or super admin.

Run the integration scenario from the repo root inside a network namespace with only loopback active.

```sh
DIDVAN_WEIGHTED=1 python3 tests/lifecycle.py target/debug /path/to/zurvan
```
