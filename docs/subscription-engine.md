# Subscription Engine

Didvan includes a built-in, high-speed subscription compiler (`/sub/:token`) and bilingual FA/EN RTL public client portal (`/portal/:token`) generating complete, spec-compliant configurations for major proxy clients.

---

## Share Address Resolution

Every inbound defines a `share_address_strategy` controlling which server address is written into client URIs:

| Strategy | Resolved Host |
| :--- | :--- |
| `panel_host` *(default)* | Resolved automatically from `X-Forwarded-Host` → HTTP/2 `:authority` / HTTP/1.1 `Host` → `DIDVAN_TLS_HOST` → server's public IPv4 |
| `custom` | Uses `share_host_override` (e.g., a CDN domain or relay hostname like `tun02.example.com`) |
| `node_address` | Uses the parent node's configured IP/hostname |
| `inbound_listen` | Uses the inbound's bind IP if non-wildcard (falls back to `panel_host` for `0.0.0.0` / `::`) |

Links are ordered deterministically by `(sub_sort_order ASC, created_at ASC)` and filtered by each inbound's `allow_all_users` flag and `user_inbounds` bindings.

---

## Share URI Formats

- **VLESS:** `vless://<uuid>@<host>:<port>?encryption=<none|mlkem768x25519plus.native.0rtt.PUB>&security=<none|tls|reality>&...#<remark>` (never exposes server `decryption`)
- **VMess:** Base64-encoded V2RayN v2 JSON (`v`, `ps`, `add`, `port`, `id`, `aid`, `scy`, `net`, `type`, `host`, `path`, `tls`, `sni`, `alpn`, `fp`)
- **Trojan:** `trojan://<password>@<host>:<port>?security=...&type=...#<remark>`
- **Shadowsocks / SS-2022:** `ss://<base64(method:password)>@<host>:<port>#<remark>` or `ss://<base64(method:iPSK:uPSK)>@<host>:<port>#<remark>`
- **Hysteria 2:** `hysteria2://<password>@<host>:<port>?sni=...&alpn=h3&obfs=salamander&obfs-password=...#<remark>`
- **TUIC v5:** `tuic://<uuid>:<password>@<host>:<port>?congestion_control=bbr&alpn=h3&sni=...&udp_relay_mode=native#<remark>`
- **AnyTLS / NaiveProxy / Hysteria 1 / DNS Tunnel / SOCKS5 / HTTP / WireGuard `.conf`:** Full protocol-native URIs and WireGuard interface/peer profiles.

---

## Subscription Formats (`/sub/:token`)

Didvan auto-detects the client from `User-Agent` or accepts an explicit `?format=` query parameter:

| Format | Trigger (`?format=` or `User-Agent`) | Output |
| :--- | :--- | :--- |
| **Raw URI List** | `raw` | Newline-separated share URIs |
| **Base64 URI List** | `base64` *(default)* | Standard Base64-encoded newline list of Share URIs (v2rayN, v2rayNG, Hiddify, Streisand, Shadowrocket) |
| **Clash / Mihomo** | `clash` (`clash`, `mihomo`) | Full YAML with `proxies`, TLS/REALITY/WS/gRPC options, `proxy-groups`, and `rules` |
| **sing-box 1.12+** | `singbox` (`sing-box`, `sfa`, `sfi`) | Complete JSON `outbounds` (`tls`, `utls`, `reality`, `transport`, `selector`, `direct`) and `route` |
| **Zurvan Native** | `zurvan` (`zurvan`) | Valid `Zurvan` client TOML with `[[outbounds]]`, `[outbounds.tls]`, `[outbounds.tls.reality]`, `[outbounds.obfs]`, `[outbounds.transport]`, `selector`, and local `mixed` inbound |
| **Xray JSON** | `xray` | VLESS profiles with Split-IP, explicit XHTTP XMUX or padding, or Mux/Fragment overrides |

All subscription responses include standard client metadata headers:
- `Subscription-Userinfo: upload=0; download=<used>; total=<limit>; expire=<unix_ts>`
- `Profile-Update-Interval: 12`

### Split-IP exports in the development build

One entry describes both legs. Xray JSON places upload options in `streamSettings.xhttpSettings` and the download transport under `downloadSettings.xhttpSettings` inside it. Raw and Base64 VLESS links require an importer that preserves `extra.downloadSettings`. Native TOML uses `outbounds.transport.download_settings`. Check each leg's `xmux` and padding after import. Generic Mux is a separate option and should stay off for split routes.

Clash and sing-box omit split routes. A confirmed split-only subscription returns HTTP 406 for those formats. If an unconfirmed pair leaves no usable route, the subscription is temporarily unavailable (HTTP 503). See [delivery and failure handling](split-ip.md#delivery-and-failure-handling).

---

## Public Client Portal (`/portal/:token`)

Unauthenticated mobile-friendly portal where end users can:
- View remaining traffic quota, usage progress bar, status, and expiration date.
- Copy their universal subscription URL or scan QR codes.
- Copy individual per-inbound Share URIs.
