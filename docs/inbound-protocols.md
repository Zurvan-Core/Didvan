# Inbound Protocols

Didvan provides full configuration, live multi-user sync, and Share URI generation for **`Zurvan`** inbounds through the 6-tab **Add / Edit Inbound** modal.

---

## Supported Protocols

| Protocol | Zurvan Type | Multi-User Credential Format | TLS / REALITY | Transports |
| :--- | :--- | :--- | :---: | :---: |
| **VLESS** | `vless` | Per-user UUID (+ optional `flow`, `mlkem768x25519plus` decryption) | None / TLS / REALITY | All 7 |
| **VMess AEAD** | `vmess` | Per-user UUID | None / TLS | All 7 |
| **Trojan** | `trojan` | Per-user `sub_token` password | TLS / REALITY | All 7 |
| **Shadowsocks / SS-2022** | `shadowsocks` | Legacy password or SS-2022 `iPSK:uPSK` (16B/32B base64) | None | TCP/UDP |
| **Hysteria 2** | `hysteria2` | Per-user password + optional Salamander obfs & port hopping | TLS (`h3`) | QUIC |
| **Hysteria 1** | `hysteria1` | Auth string + `up_mbps` / `down_mbps` | TLS | QUIC |
| **TUIC v5** | `tuic` | Per-user `<uuid>:<password>`, `bbr`/`cubic`/`new_reno` | TLS (`h3`) | QUIC |
| **AnyTLS** | `any-tls` | Per-user password | TLS | TCP |
| **WireGuard** | `wire-guard` | Automatic per-user Curve25519 keypair + unique IPv4/IPv6 IPAM | Noise_IKpsk2 | UDP |
| **NaiveProxy** | `naive` | Per-user `username:password` | TLS | HTTP/2 |
| **ShadowTLS v3** | `shadow-tls` | Handshake server/port + per-user passwords + detour | Camouflage TLS | TCP |
| **Mieru** | `mieru` | Multi-user AEAD trial-decrypt credentials + MTU | AEAD | TCP/UDP |
| **DNS Tunnel Suite** | `dns-tunnel` | Per-user token across DNSTT, VayDNS, NoizDNS, SlipStream, MasterDNS, Iodine | Noise / TLS | DNS |
| **SOCKS5 / HTTP / Mixed** | `socks` / `http` / `mixed` | Live `AuthStore` per-user `username:password` | None | TCP/UDP |
| **Port Tunnel** | `tunnel` | Target host & port forwarding | None | TCP/UDP |
| **Tailscale / MASQUE** | `tailscale` / `masque` | Control URL / auth key / TLS | Native | Mesh / H3 |

---

## Transports (Stream Tab)

For `VLESS`, `VMess`, and `Trojan`:
- **RAW (`tcp`):** Standard TCP with optional Proxy Protocol, HTTP Obfuscation toggle, `sockopt` (`dial_mode`, `accept_proxy_protocol`), and TCP FinalMask steps (`fragment`, `merge`, `borrow`, `sudoku`).
- **TCP-HTTP (`tcp-http`):** HTTP header obfuscation (`headerType=http`, custom `host` and `path`).
- **WebSocket (`ws`):** Custom `path`, `host`, `early_data_header`, and `max_early_data` (0-RTT `?ed=`).
- **HTTPUpgrade (`http-upgrade`):** Lightweight HTTP/1.1 upgrade with custom `path` and `host`.
- **gRPC (`grpc`):** Custom `service_name`, `authority`, and `multi_mode`.
- **XHTTP (`xhttp`)** supports `path`, `host`, `mode`, `sc_max_each_post_bytes`, `xmux` and `xPaddingBytes`. For Split-IP select `packet-up` or `stream-up`. Reserve `auto` and `stream-one` for standalone XHTTP.
- **mKCP (`mkcp`) & Meek (`meek`):** UDP mKCP (`mtu`, `seed`) and HTTP polling Meek (`url`, `host`, `path`).

---

### Managed Split-IP in the development build

For VLESS over HTTP/2, the upload settings are at the root of decoded `transport_json`. Select distinct node UUIDs in `node_pair.upload` and `node_pair.download`. The upload address comes from `share_host_override` with the custom address strategy. Set `download_settings.server` to the second IP. Options include `port`, `path`, `host`, `server_name`, `xmux` and `xPaddingBytes`. An omitted download port or path inherits the upload value.

The root of decoded `tls_json` configures A. An optional complete `download` object configures B. Without it the nodes share an identity. Keep private keys out of transport settings and client exports. Host overrides affect advertised endpoints only. See [example payloads and listener requirements](split-ip.md#independent-node-settings).

## Automatic TLS Certificate Handling

When creating a TLS inbound with blank `Certificate Path` and `Key Path`:
1. Didvan checks `DIDVAN_TLS_CERT` / `DIDVAN_TLS_KEY` (defaulting to `/etc/didvan/certs/panel.crt` and `/etc/didvan/certs/panel.key`).
2. If your server's Let's Encrypt certificate exists, Didvan **automatically attaches it** with `allow_insecure = false`.
3. If no panel certificate exists on disk, Didvan generates a self-signed certificate via `rcgen` into `/var/lib/didvan/certs/` and sets `allow_insecure = true`.

---

## 6-Tab Inbound Editor Modal

1. **Basics:** Enable switch, Remark, Protocol, Listen Address, Share Address Strategy, Subscription Sort Order, Port (+ random generator), Total Flow (GB), Traffic Reset, Expiry Date, Allow All Active Users toggle.
2. **Protocol:** Protocol-specific settings — e.g., VLESS Encryption preset (`None`, `ML-KEM-768 + X25519 Native 0-RTT`, `XORPub 0-RTT`, `Custom`) with 1-click keypair generation, `flow`, and conditional `Fallbacks` (Build 83 `[[inbounds.fallbacks]]`).
3. **Stream:** Transmission selector, path/host/headers, Proxy Protocol, `sockopt`, and TCP FinalMask builder.
4. **Security:** Animated segmented control (`None` | `TLS` | `Reality`), Certificate Vault picker, 1-click Self-Signed generator, REALITY keygen, and inline `zurvan reality-check` target prober.
5. **Sniffing:** Enable switch, `sniff_override_destination`, and protocol target toggles (`HTTP`, `TLS`, `QUIC`, `DNS`, `BitTorrent`).
6. **Advanced:** Bidirectional **Monaco Editor** (`All`, `Settings`, `Stream`, `Sniffing`) with **Apply JSON**, read-only live compiled **Zurvan TOML** preview, and a live **Preview URI** bar at the bottom.
