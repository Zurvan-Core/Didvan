# Routing & DNS

Didvan manages `Zurvan`'s outbounds, node-scoped Ledger Routing rules, zero-copy `.zrs` rule-sets, Split-DNS, FakeIP, and live route tracing.

---

## Outbounds & Live Selectors

Manage outbounds and priority routing rules together in the unified **Routing & Outbounds** Ledger view (`/routing`, backed by `/api/v1/outbounds` and `/api/v1/routing-rules`) with explicit Node and Inbound scope selection:
- **Core Outbounds:** `direct` (default), `block`, and proxy client outbounds (`vless`, `vmess`, `trojan`, `shadowsocks`, `hysteria2`, `tuic`, `any-tls`, `wire-guard`, `ssh`, `tailscale`, `dns-tunnel`) for multi-hop detour chaining and WARP exit routing.
- **Outbound Groups:** `selector`, `url-test`, `fallback`, `load-balance`.
- **Live Selector Switching:** On the **Zurvan** page (or via `GET /api/v1/zurvan/selectors` and `PUT /api/v1/zurvan/selectors/{group}`), switch active targets inside a `Selector` group in real time without restarting Zurvan Core.

---

## Visual Routing Pipeline & `.zrs` Rule-Sets

- **Routing Rules (`/api/v1/routing-rules`):** Ordered by priority (`ASC`). Match by `inbound`, `network`, `protocol`, `domain`, `domain_suffix`, `domain_keyword`, `ip_cidr`, `source_ip_cidr`, `port`, `user`, or compiled `rule_set`, and route to any target `outbound_tag`.
- **Rule-Set Studio (`/api/v1/rule-sets`):** Upload plain domain/CIDR lists or configure remote URLs. Didvan invokes `zurvan compile-rules -i <in> -o <out>.zrs` to build zero-copy memory-mapped `.zrs` archives.
- **Route Simulator (`POST /api/v1/diagnostics/route-trace`):** Test any domain, IP, protocol, or inbound tag to trace which routing rule and outbound Zurvan will select.

---

## Split-DNS & FakeIP

Configure Split-DNS via **Routing → DNS** (`GET/PUT /api/v1/dns`):
- **DNS Servers:** Supports DoH (`https://...`), DoT (`tls://...`), DoQ (`quic://...`), DoH3, UDP, and TCP with optional per-server `detour` outbound tags.
- **Caching & ECS:** Configurable `cache_capacity` (default `4096`) and `edns_client_subnet` (`client_subnet`).
- **FakeIP:** Optional IPv4 (`198.18.0.0/15`) and IPv6 (`fc00::/18`) FakeIP pools for transparent/TUN routing.

---

## Raw Config IDE & Legacy Importer

- **Config IDE (`/config`):** Monaco Editor displaying synthesized `zurvan.toml`, revision history (`/api/v1/zurvan/revisions`), pre-flight `zurvan check` validation, and 1-click rollback.
- **Legacy Converter (`POST /api/v1/config/convert`):** Wraps `zurvan convert` to translate Xray-core JSON, sing-box JSON, or Clash/Mihomo YAML into canonical Zurvan TOML.
