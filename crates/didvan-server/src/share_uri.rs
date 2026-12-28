use std::fmt::Write;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use didvan_shared::{InboundRecord, ShareUriItem, SubscriptionProfile, UserInboundBinding};
use serde_json::Value;

use crate::config_gen::{
    derive_ss2022_user_psk, escape_toml, json_str, normalize_zurvan_protocol, parse_csv_or_array,
};

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

pub fn resolve_share_host<'a>(
    ib: &'a InboundRecord,
    panel_host: &'a str,
    node_address: Option<&'a str>,
) -> &'a str {
    match ib.share_address_strategy.as_str() {
        "custom" => ib
            .share_host_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(panel_host),
        "node_address" => node_address
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "127.0.0.1" && *s != "0.0.0.0")
            .unwrap_or(panel_host),
        "inbound_listen" => {
            let l = ib.listen.trim();
            if !l.is_empty() && l != "0.0.0.0" && l != "::" && l != "127.0.0.1" {
                l
            } else {
                panel_host
            }
        }
        _ => panel_host,
    }
}

pub fn build_single_share_uri(
    host: &str,
    sub: &SubscriptionProfile,
    ib: &InboundRecord,
) -> ShareUriItem {
    let proto = normalize_zurvan_protocol(&ib.protocol);
    let settings: Value = serde_json::from_str(&ib.settings_json).unwrap_or(Value::Null);
    let tls: Value = serde_json::from_str(&ib.tls_json).unwrap_or(Value::Null);
    let tr: Value = serde_json::from_str(&ib.transport_json).unwrap_or(Value::Null);
    let display_remark = if ib.remark.trim().is_empty() {
        ib.tag.trim()
    } else {
        ib.remark.trim()
    };
    let raw_label = if sub.username.is_empty() {
        display_remark.to_owned()
    } else {
        format!("{display_remark} - {}", sub.username)
    };
    let encoded_label = url_encode(&raw_label);

    let uri = match proto {
        "vless" => build_vless_uri(host, ib.port, sub, &settings, &tls, &tr, &encoded_label),
        "vmess" => build_vmess_uri(host, ib.port, sub, &settings, &tls, &tr, &raw_label),
        "trojan" => build_trojan_uri(host, ib.port, sub, &settings, &tls, &tr, &encoded_label),
        "shadowsocks" => build_shadowsocks_uri(host, ib, sub, &settings, &encoded_label),
        "hysteria2" => build_hysteria2_uri(host, ib.port, sub, &settings, &tls, &encoded_label),
        "hysteria1" => build_hysteria1_uri(host, ib.port, sub, &settings, &tls, &encoded_label),
        "tuic" => build_tuic_uri(host, ib.port, sub, &settings, &tls, &encoded_label),
        "any-tls" => build_anytls_uri(host, ib.port, sub, &tls, &encoded_label),
        "naive" => build_naive_uri(host, ib.port, sub, &encoded_label),
        "dns-tunnel" => build_dnst_uri(
            &ib.protocol,
            host,
            ib.port,
            sub,
            &settings,
            &tls,
            &encoded_label,
        ),
        "socks" => {
            let auth = STANDARD.encode(format!("{}:{}", sub.username, sub.sub_token));
            format!("socks://{auth}@{host}:{}#{encoded_label}", ib.port)
        }
        "http" | "mixed" => format!(
            "http://{}:{}@{host}:{}#{encoded_label}",
            url_encode(&sub.username),
            url_encode(&sub.sub_token),
            ib.port
        ),
        "wire-guard" => {
            let client = crate::wg::derive_wg_client_profile(sub.id, &sub.sub_token, &ib.tag);
            let pubkey = json_str(&settings, "public_key")
                .map(ToOwned::to_owned)
                .or_else(|| {
                    json_str(&settings, "private_key")
                        .and_then(crate::wg::derive_wg_server_public_key)
                })
                .unwrap_or_default();
            let mtu = settings.get("mtu").and_then(Value::as_u64).unwrap_or(1280);
            format!(
                "[Interface]\nPrivateKey = {}\nAddress = {}, {}\nDNS = 1.1.1.1, 2606:4700:4700::1111\nMTU = {mtu}\n\n[Peer]\nPublicKey = {pubkey}\nEndpoint = {host}:{}\nAllowedIPs = 0.0.0.0/0, ::/0\nPersistentKeepalive = 25",
                client.private_key, client.address_v4, client.address_v6, ib.port
            )
        }
        other => format!("{other}://{host}:{}#{encoded_label}", ib.port),
    };

    ShareUriItem {
        tag: ib.tag.clone(),
        protocol: ib.protocol.clone(),
        uri,
    }
}

pub fn build_share_uris(
    panel_host: &str,
    node_address: Option<&str>,
    sub: &SubscriptionProfile,
    inbounds: &[InboundRecord],
    bindings: &[UserInboundBinding],
) -> Vec<ShareUriItem> {
    let mut sorted: Vec<&InboundRecord> = inbounds
        .iter()
        .filter(|ib| {
            ib.is_enabled && crate::config_gen::is_user_allowed_on_inbound(ib, sub.id, bindings)
        })
        .collect();
    sorted.sort_by(|a, b| {
        a.sub_sort_order
            .cmp(&b.sub_sort_order)
            .then_with(|| a.created_at.cmp(&b.created_at))
    });

    sorted
        .into_iter()
        .map(|ib| {
            let host = resolve_share_host(ib, panel_host, node_address);
            build_single_share_uri(host, sub, ib)
        })
        .collect()
}

fn first_sni(tls: &Value, fallback: &str) -> String {
    let names = parse_csv_or_array(tls, "server_names", "server_name");
    names.into_iter().next().unwrap_or_else(|| fallback.to_owned())
}

fn detect_security(tls: &Value) -> &'static str {
    let raw = json_str(tls, "security").unwrap_or("");
    if raw == "reality" || json_str(tls, "public_key").is_some() {
        "reality"
    } else if raw == "tls" || tls.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
        "tls"
    } else {
        "none"
    }
}

fn normalized_uri_network(tr: &Value) -> &'static str {
    match json_str(tr, "type")
        .unwrap_or("tcp")
        .to_ascii_lowercase()
        .as_str()
    {
        "ws" => "ws",
        "grpc" => "grpc",
        "http-upgrade" | "httpupgrade" => "httpupgrade",
        "xhttp" | "splithttp" => "xhttp",
        "tcp-http" | "tcp_http" => "tcp-http",
        "mkcp" | "kcp" => "kcp",
        "meek" => "meek",
        _ => "tcp",
    }
}

fn push_transport_params(params: &mut Vec<String>, tr: &Value, net: &str) {
    match net {
        "tcp-http" => {
            params.push("type=tcp".to_owned());
            params.push("headerType=http".to_owned());
            if let Some(h) = json_str(tr, "host") {
                params.push(format!("host={}", url_encode(h)));
            }
            let path = json_str(tr, "path").unwrap_or("/");
            params.push(format!("path={}", url_encode(path)));
        }
        "ws" => {
            params.push("type=ws".to_owned());
            let mut path = json_str(tr, "path").unwrap_or("/").to_owned();
            if let Some(med) = tr.get("max_early_data").and_then(Value::as_u64)
                && med > 0
                && !path.contains("?ed=")
            {
                let _ = write!(path, "?ed={med}");
            }
            params.push(format!("path={}", url_encode(&path)));
            if let Some(h) = json_str(tr, "host") {
                params.push(format!("host={}", url_encode(h)));
            }
        }
        "httpupgrade" => {
            params.push("type=httpupgrade".to_owned());
            let path = json_str(tr, "path").unwrap_or("/");
            params.push(format!("path={}", url_encode(path)));
            if let Some(h) = json_str(tr, "host") {
                params.push(format!("host={}", url_encode(h)));
            }
        }
        "xhttp" => {
            params.push("type=xhttp".to_owned());
            let path = json_str(tr, "path").unwrap_or("/");
            params.push(format!("path={}", url_encode(path)));
            if let Some(h) = json_str(tr, "host") {
                params.push(format!("host={}", url_encode(h)));
            }
            if let Some(m) = json_str(tr, "mode") {
                params.push(format!("mode={}", url_encode(m)));
            }
            let mut extra = serde_json::Map::new();
            if let Some(xmux) = tr.get("xmux").filter(|v| v.is_object()) {
                extra.insert("xmux".into(), xmux.clone());
            }
            let padding = [tr, &tr["extra"]].into_iter().find_map(|source| {
                source
                    .get("xPaddingBytes")
                    .or_else(|| source.get("x_padding_bytes"))
                    .filter(|value| value.is_string() || value.is_u64())
            });
            if let Some(value) = padding {
                extra.insert("xPaddingBytes".into(), value.clone());
            }
            if !extra.is_empty() {
                params.push(format!(
                    "extra={}",
                    url_encode(&Value::Object(extra).to_string())
                ));
            }
        }
        "grpc" => {
            params.push("type=grpc".to_owned());
            let raw_svc = json_str(tr, "service_name").unwrap_or("grpc").trim_start_matches('/');
            let svc = if raw_svc.is_empty() { "grpc" } else { raw_svc };
            params.push(format!("serviceName={}", url_encode(svc)));
            if let Some(auth) = json_str(tr, "authority") {
                params.push(format!("authority={}", url_encode(auth)));
            }
            if tr.get("multi_mode").and_then(Value::as_bool).unwrap_or(false) {
                params.push("mode=multi".to_owned());
            }
        }
        "kcp" => {
            params.push("type=kcp".to_owned());
            params.push("headerType=none".to_owned());
            if let Some(seed) = json_str(tr, "seed") {
                params.push(format!("seed={}", url_encode(seed)));
            }
        }
        "meek" => {
            params.push("type=meek".to_owned());
            if let Some(h) = json_str(tr, "host") {
                params.push(format!("host={}", url_encode(h)));
            }
            if let Some(p) = json_str(tr, "path") {
                params.push(format!("path={}", url_encode(p)));
            }
        }
        _ => {
            params.push("type=tcp".to_owned());
            params.push("headerType=none".to_owned());
        }
    }
}

fn derive_x25519_public_b64url(private_key_b64: &str) -> Option<String> {
    let trimmed = private_key_b64.trim();
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(trimmed)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(trimmed))
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(trimmed))
        .or_else(|_| base64::engine::general_purpose::STANDARD.decode(trimmed))
        .ok()?;
    let bytes: [u8; 32] = decoded.try_into().ok()?;
    let secret = x25519_dalek::StaticSecret::from(bytes);
    let public = x25519_dalek::PublicKey::from(&secret);
    Some(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public.as_bytes()))
}

fn should_allow_insecure(tls: &Value, host: &str, sni: &str) -> bool {
    if tls
        .get("allow_insecure")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return true;
    }
    let trimmed_sni = sni.trim();
    if trimmed_sni.is_empty() || trimmed_sni.eq_ignore_ascii_case(host.trim()) {
        return false;
    }
    let cert_path = json_str(tls, "cert_path")
        .or_else(|| json_str(tls, "certificate_path"))
        .unwrap_or("");
    cert_path.is_empty() || cert_path.ends_with("/panel.crt")
}

fn push_security_params(params: &mut Vec<String>, tls: &Value, host: &str, security: &str) {
    let is_grpc = params.iter().any(|p| p == "type=grpc");
    params.push(format!("security={security}"));
    let fp = json_str(tls, "fingerprint").unwrap_or("chrome");
    let sni = first_sni(tls, host);
    match security {
        "reality" => {
            params.push(format!("sni={}", url_encode(&sni)));
            params.push(format!("fp={}", url_encode(fp)));
            let derived_pbk = json_str(tls, "private_key").and_then(derive_x25519_public_b64url);
            if let Some(pbk) = derived_pbk.as_deref().or_else(|| json_str(tls, "public_key")) {
                params.push(format!("pbk={}", url_encode(pbk)));
            }
            let sids = parse_csv_or_array(tls, "short_ids", "short_id");
            if let Some(sid) = sids.first() {
                params.push(format!("sid={}", url_encode(&sid.trim().to_ascii_lowercase())));
            }
            if let Some(spx) = json_str(tls, "spider_x") {
                params.push(format!("spx={}", url_encode(spx)));
            }
        }
        "tls" => {
            params.push(format!("sni={}", url_encode(&sni)));
            params.push(format!("fp={}", url_encode(fp)));
            let mut alpn = parse_csv_or_array(tls, "alpn", "alpn");
            if is_grpc && !alpn.iter().any(|a| a.eq_ignore_ascii_case("h2")) {
                alpn.insert(0, "h2".to_owned());
            }
            if !alpn.is_empty() {
                params.push(format!("alpn={}", url_encode(&alpn.join(","))));
            }
            if should_allow_insecure(tls, host, &sni) {
                params.push("allowInsecure=1".to_owned());
            }
            if tls.get("ech").and_then(Value::as_bool).unwrap_or(false) {
                params.push("ech=1".to_owned());
            }
        }
        _ => {}
    }
}

fn build_vless_uri(
    host: &str,
    port: u16,
    sub: &SubscriptionProfile,
    settings: &Value,
    tls: &Value,
    tr: &Value,
    encoded_label: &str,
) -> String {
    let uuid = sub.id.to_string();
    let encryption = json_str(settings, "encryption").unwrap_or("none");
    let security = detect_security(tls);
    let net = normalized_uri_network(tr);
    let mut params = vec![format!("encryption={}", url_encode(encryption))];
    push_security_params(&mut params, tls, host, security);
    if net == "tcp"
        && matches!(security, "tls" | "reality")
        && let Some(flow) = json_str(settings, "flow").filter(|f| *f != "none")
    {
        params.push(format!("flow={}", url_encode(flow)));
    }
    push_transport_params(&mut params, tr, net);
    format!(
        "vless://{uuid}@{host}:{port}?{}#{encoded_label}",
        params.join("&")
    )
}

fn build_vmess_uri(
    host: &str,
    port: u16,
    sub: &SubscriptionProfile,
    settings: &Value,
    tls: &Value,
    tr: &Value,
    raw_label: &str,
) -> String {
    let uuid = sub.id.to_string();
    let scy = json_str(settings, "security").unwrap_or("auto");
    let net = normalized_uri_network(tr);
    let security = detect_security(tls);
    let (vmess_net, header_type) = match net {
        "tcp-http" => ("tcp", "http"),
        other => (other, "none"),
    };
    let path = if net == "grpc" {
        json_str(tr, "service_name").unwrap_or("grpc")
    } else if net == "tcp" {
        ""
    } else {
        json_str(tr, "path").unwrap_or("/")
    };
    let tr_host = json_str(tr, "host").unwrap_or("");
    let sni = if security == "tls" {
        first_sni(tls, host)
    } else {
        String::new()
    };
    let alpn = parse_csv_or_array(tls, "alpn", "alpn").join(",");
    let fp = if security == "tls" {
        json_str(tls, "fingerprint").unwrap_or("chrome")
    } else {
        ""
    };

    let allow_insecure = security == "tls" && should_allow_insecure(tls, host, &sni);
    let mut payload = serde_json::json!({
        "v": "2",
        "ps": raw_label,
        "add": host,
        "port": port.to_string(),
        "id": uuid,
        "aid": "0",
        "scy": scy,
        "net": vmess_net,
        "type": header_type,
        "host": tr_host,
        "path": path,
        "tls": if security == "tls" { "tls" } else { "" },
        "sni": sni,
        "alpn": alpn,
        "fp": fp,
    });
    if allow_insecure && let Some(obj) = payload.as_object_mut() {
        obj.insert("allowInsecure".to_owned(), Value::Bool(true));
    }
    let json_text = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_owned());
    format!("vmess://{}", STANDARD.encode(json_text))
}

fn build_trojan_uri(
    host: &str,
    port: u16,
    sub: &SubscriptionProfile,
    _settings: &Value,
    tls: &Value,
    tr: &Value,
    encoded_label: &str,
) -> String {
    let pw = &sub.sub_token;
    let security = detect_security(tls);
    let net = normalized_uri_network(tr);
    let mut params = Vec::new();
    push_security_params(&mut params, tls, host, security);
    push_transport_params(&mut params, tr, net);
    format!(
        "trojan://{}@{host}:{port}?{}#{encoded_label}",
        url_encode(pw),
        params.join("&")
    )
}

fn build_shadowsocks_uri(
    host: &str,
    ib: &InboundRecord,
    sub: &SubscriptionProfile,
    settings: &Value,
    encoded_label: &str,
) -> String {
    let method = json_str(settings, "method").unwrap_or("2022-blake3-aes-128-gcm");
    let server_pw = json_str(settings, "password").unwrap_or("");
    if method.starts_with("2022-") {
        let upsk = derive_ss2022_user_psk(method, &sub.sub_token, &ib.tag);
        let combined_pw = if server_pw.is_empty() {
            upsk
        } else {
            format!("{server_pw}:{upsk}")
        };
        format!(
            "ss://{method}:{}@{host}:{}#{encoded_label}",
            url_encode(&combined_pw),
            ib.port
        )
    } else {
        let encoded = STANDARD.encode(format!("{method}:{}", sub.sub_token));
        format!("ss://{encoded}@{host}:{}#{encoded_label}", ib.port)
    }
}

fn build_hysteria2_uri(
    host: &str,
    port: u16,
    sub: &SubscriptionProfile,
    settings: &Value,
    tls: &Value,
    encoded_label: &str,
) -> String {
    let pw = &sub.sub_token;
    let sni = first_sni(tls, host);
    let mut params = vec![format!("sni={}", url_encode(&sni)), "alpn=h3".to_owned()];
    if tls
        .get("allow_insecure")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        params.push("insecure=1".to_owned());
    }
    if let Some(obfs_pw) = json_str(settings, "obfs_password") {
        let obfs_type = json_str(settings, "obfs_type").unwrap_or("salamander");
        params.push(format!("obfs={}", url_encode(obfs_type)));
        params.push(format!("obfs-password={}", url_encode(obfs_pw)));
    }
    if let Some(mport) = json_str(settings, "port_hopping") {
        params.push(format!("mport={}", url_encode(mport)));
    }
    format!(
        "hysteria2://{}@{host}:{port}?{}#{encoded_label}",
        url_encode(pw),
        params.join("&")
    )
}

fn build_hysteria1_uri(
    host: &str,
    port: u16,
    sub: &SubscriptionProfile,
    settings: &Value,
    tls: &Value,
    encoded_label: &str,
) -> String {
    let sni = first_sni(tls, host);
    let up = settings.get("up_mbps").and_then(Value::as_u64).unwrap_or(50);
    let down = settings
        .get("down_mbps")
        .and_then(Value::as_u64)
        .unwrap_or(100);
    let mut params = vec![
        format!("auth={}", url_encode(&sub.sub_token)),
        format!("peer={}", url_encode(&sni)),
        format!("upmbps={up}"),
        format!("downmbps={down}"),
    ];
    if tls
        .get("allow_insecure")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        params.push("insecure=1".to_owned());
    }
    format!("hysteria://{host}:{port}?{}#{encoded_label}", params.join("&"))
}

fn build_tuic_uri(
    host: &str,
    port: u16,
    sub: &SubscriptionProfile,
    settings: &Value,
    tls: &Value,
    encoded_label: &str,
) -> String {
    let uuid = sub.id.to_string();
    let pw = &sub.sub_token;
    let sni = first_sni(tls, host);
    let cc = json_str(settings, "congestion_control").unwrap_or("bbr");
    let udp_mode = json_str(settings, "udp_relay_mode").unwrap_or("native");
    let mut params = vec![
        format!("congestion_control={}", url_encode(cc)),
        "alpn=h3".to_owned(),
        format!("sni={}", url_encode(&sni)),
        format!("udp_relay_mode={}", url_encode(udp_mode)),
    ];
    if tls
        .get("allow_insecure")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        params.push("allow_insecure=1".to_owned());
    }
    format!(
        "tuic://{uuid}:{}@{host}:{port}?{}#{encoded_label}",
        url_encode(pw),
        params.join("&")
    )
}

fn build_anytls_uri(
    host: &str,
    port: u16,
    sub: &SubscriptionProfile,
    tls: &Value,
    encoded_label: &str,
) -> String {
    let sni = first_sni(tls, host);
    let mut params = vec![format!("sni={}", url_encode(&sni))];
    let alpn = parse_csv_or_array(tls, "alpn", "alpn");
    if !alpn.is_empty() {
        params.push(format!("alpn={}", url_encode(&alpn.join(","))));
    }
    if tls
        .get("allow_insecure")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        params.push("insecure=1".to_owned());
    }
    format!(
        "anytls://{}@{host}:{port}?{}#{encoded_label}",
        url_encode(&sub.sub_token),
        params.join("&")
    )
}

fn build_naive_uri(
    host: &str,
    port: u16,
    sub: &SubscriptionProfile,
    encoded_label: &str,
) -> String {
    format!(
        "naive+https://{}:{}@{host}:{port}?padding=true#{encoded_label}",
        url_encode(&sub.username),
        url_encode(&sub.sub_token)
    )
}

fn build_dnst_uri(
    raw_protocol: &str,
    host: &str,
    port: u16,
    sub: &SubscriptionProfile,
    settings: &Value,
    tls: &Value,
    encoded_label: &str,
) -> String {
    let lower_proto = raw_protocol.trim().to_ascii_lowercase();
    let sub_proto = if matches!(
        lower_proto.as_str(),
        "dnstt" | "vaydns" | "noizdns" | "slipstream" | "masterdns" | "iodine"
    ) {
        lower_proto.as_str()
    } else {
        json_str(settings, "dns_protocol")
            .or_else(|| json_str(settings, "protocol"))
            .unwrap_or("dnstt")
    };
    let domain = json_str(settings, "domain").unwrap_or(host);
    let mut params = vec![format!("token={}", url_encode(&sub.sub_token))];
    if let Some(pk) = json_str(settings, "public_key") {
        params.push(format!("pubkey={}", url_encode(pk)));
    }
    let resolvers = parse_csv_or_array(settings, "resolvers", "resolver");
    if resolvers.is_empty() {
        params.push(format!("resolvers={}:{}", url_encode(host), port));
    } else {
        params.push(format!("resolvers={}", url_encode(&resolvers.join(","))));
    }
    if let Some(rt) = json_str(settings, "record_type") {
        params.push(format!("record-type={}", url_encode(rt)));
    }
    if let Some(cid) = settings.get("clientid_size").and_then(Value::as_u64) {
        params.push(format!("clientid-size={cid}"));
    }
    if let Some(ql) = settings.get("max_qname_len").and_then(Value::as_u64) {
        params.push(format!("qname-len={ql}"));
    }
    if settings
        .get("dnstt_compat")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        params.push("dnstt-compat=1".to_owned());
    }
    if let Some(alpn) = json_str(settings, "alpn") {
        params.push(format!("alpn={}", url_encode(alpn)));
    }
    if let Some(sni) = json_str(settings, "sni").or_else(|| json_str(tls, "server_name")) {
        params.push(format!("sni={}", url_encode(sni)));
    }
    if let Some(mkey) = json_str(settings, "mkey") {
        params.push(format!("mkey={}", url_encode(mkey)));
    }
    if let Some(enc) = json_str(settings, "encryption") {
        params.push(format!("encryption={}", url_encode(enc)));
    }
    if let Some(sched) = json_str(settings, "schedule") {
        params.push(format!("schedule={}", url_encode(sched)));
    }
    format!(
        "dnst://{domain}/{sub_proto}/custom?{}#{encoded_label}",
        params.join("&")
    )
}

#[allow(clippy::too_many_lines)]
pub fn render_subscription(
    format: &str,
    panel_host: &str,
    node_address: Option<&str>,
    sub: &SubscriptionProfile,
    inbounds: &[InboundRecord],
    bindings: &[UserInboundBinding],
) -> (&'static str, String) {
    let mut active_inbounds: Vec<&InboundRecord> = inbounds
        .iter()
        .filter(|ib| {
            ib.is_enabled && crate::config_gen::is_user_allowed_on_inbound(ib, sub.id, bindings)
        })
        .collect();
    active_inbounds.sort_by(|a, b| {
        a.sub_sort_order
            .cmp(&b.sub_sort_order)
            .then_with(|| a.created_at.cmp(&b.created_at))
    });

    match format {
        "clash" => {
            let mut yaml = String::from("mixed-port: 7890\nallow-lan: false\nmode: rule\nproxies:\n");
            let mut proxy_names = Vec::new();
            for ib in &active_inbounds {
                let proto = normalize_zurvan_protocol(&ib.protocol);
                let host = resolve_share_host(ib, panel_host, node_address);
                let settings: Value = serde_json::from_str(&ib.settings_json).unwrap_or(Value::Null);
                let tls: Value = serde_json::from_str(&ib.tls_json).unwrap_or(Value::Null);
                let tr: Value = serde_json::from_str(&ib.transport_json).unwrap_or(Value::Null);
                let name = if ib.remark.trim().is_empty() {
                    ib.tag.as_str()
                } else {
                    ib.remark.as_str()
                };
                let security = detect_security(&tls);
                let net = normalized_uri_network(&tr);
                let sni = first_sni(&tls, host);
                let fp = json_str(&tls, "fingerprint").unwrap_or("chrome");

                match proto {
                    "vless" | "vmess" | "trojan" | "shadowsocks" | "hysteria2" | "tuic" => {
                        proxy_names.push(name.to_owned());
                        let clash_type = if proto == "shadowsocks" { "ss" } else { proto };
                        let _ = writeln!(yaml, "  - name: \"{}\"", escape_toml(name));
                        let _ = writeln!(yaml, "    type: {clash_type}");
                        let _ = writeln!(yaml, "    server: {host}");
                        let _ = writeln!(yaml, "    port: {}", ib.port);
                        match proto {
                            "vless" => {
                                let _ = writeln!(yaml, "    uuid: {}", sub.id);
                                let _ = writeln!(yaml, "    udp: true");
                                if security != "none" {
                                    let _ = writeln!(yaml, "    tls: true");
                                    let _ = writeln!(yaml, "    servername: {sni}");
                                    let _ = writeln!(yaml, "    client-fingerprint: {fp}");
                                }
                                if security == "reality" {
                                    let _ = writeln!(yaml, "    reality-opts:");
                                    if let Some(pbk) = json_str(&tls, "public_key") {
                                        let _ = writeln!(yaml, "      public-key: {pbk}");
                                    }
                                    let sids = parse_csv_or_array(&tls, "short_ids", "short_id");
                                    if let Some(sid) = sids.first() {
                                        let _ = writeln!(yaml, "      short-id: {sid}");
                                    }
                                }
                                if let Some(flow) = json_str(&settings, "flow").filter(|f| *f != "none") {
                                    let _ = writeln!(yaml, "    flow: {flow}");
                                }
                            }
                            "vmess" => {
                                let _ = writeln!(yaml, "    uuid: {}", sub.id);
                                let _ = writeln!(yaml, "    alterId: 0");
                                let _ = writeln!(
                                    yaml,
                                    "    cipher: {}",
                                    json_str(&settings, "security").unwrap_or("auto")
                                );
                                if security == "tls" {
                                    let _ = writeln!(yaml, "    tls: true");
                                    let _ = writeln!(yaml, "    servername: {sni}");
                                }
                            }
                            "trojan" => {
                                let _ = writeln!(yaml, "    password: \"{}\"", escape_toml(&sub.sub_token));
                                let _ = writeln!(yaml, "    sni: {sni}");
                                let _ = writeln!(yaml, "    udp: true");
                            }
                            "shadowsocks" => {
                                let method = json_str(&settings, "method").unwrap_or("2022-blake3-aes-128-gcm");
                                let pw = if method.starts_with("2022-") {
                                    let upsk = derive_ss2022_user_psk(method, &sub.sub_token, &ib.tag);
                                    let ipsk = json_str(&settings, "password").unwrap_or("");
                                    if ipsk.is_empty() { upsk } else { format!("{ipsk}:{upsk}") }
                                } else {
                                    sub.sub_token.clone()
                                };
                                let _ = writeln!(yaml, "    cipher: {method}");
                                let _ = writeln!(yaml, "    password: \"{}\"", escape_toml(&pw));
                            }
                            "hysteria2" => {
                                let _ = writeln!(yaml, "    password: \"{}\"", escape_toml(&sub.sub_token));
                                let _ = writeln!(yaml, "    sni: {sni}");
                                if let Some(obfs_pw) = json_str(&settings, "obfs_password") {
                                    let _ = writeln!(yaml, "    obfs: salamander");
                                    let _ = writeln!(yaml, "    obfs-password: \"{}\"", escape_toml(obfs_pw));
                                }
                            }
                            "tuic" => {
                                let _ = writeln!(yaml, "    uuid: {}", sub.id);
                                let _ = writeln!(yaml, "    password: \"{}\"", escape_toml(&sub.sub_token));
                                let _ = writeln!(yaml, "    sni: {sni}");
                                let _ = writeln!(
                                    yaml,
                                    "    congestion-controller: {}",
                                    json_str(&settings, "congestion_control").unwrap_or("bbr")
                                );
                            }
                            _ => {}
                        }
                        if matches!(proto, "vless" | "vmess" | "trojan") && net != "tcp" {
                            let _ = writeln!(yaml, "    network: {net}");
                            if net == "ws" {
                                let _ = writeln!(yaml, "    ws-opts:");
                                let _ = writeln!(
                                    yaml,
                                    "      path: \"{}\"",
                                    escape_toml(json_str(&tr, "path").unwrap_or("/"))
                                );
                                if let Some(h) = json_str(&tr, "host") {
                                    let _ = writeln!(yaml, "      headers:\n        Host: {h}");
                                }
                            } else if net == "grpc" {
                                let _ = writeln!(yaml, "    grpc-opts:");
                                let _ = writeln!(
                                    yaml,
                                    "      grpc-service-name: \"{}\"",
                                    escape_toml(json_str(&tr, "service_name").unwrap_or("grpc"))
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            let _ = writeln!(yaml, "proxy-groups:\n  - name: Didvan\n    type: select\n    proxies:");
            for name in &proxy_names {
                let _ = writeln!(yaml, "      - \"{}\"", escape_toml(name));
            }
            let _ = writeln!(yaml, "      - DIRECT\nrules:\n  - MATCH,Didvan");
            ("text/yaml; charset=utf-8", yaml)
        }
        "singbox" => {
            let mut outbounds = Vec::new();
            let mut tags = Vec::new();
            for ib in &active_inbounds {
                let proto = normalize_zurvan_protocol(&ib.protocol);
                let host = resolve_share_host(ib, panel_host, node_address);
                let settings: Value = serde_json::from_str(&ib.settings_json).unwrap_or(Value::Null);
                let tls: Value = serde_json::from_str(&ib.tls_json).unwrap_or(Value::Null);
                let tr: Value = serde_json::from_str(&ib.transport_json).unwrap_or(Value::Null);
                let security = detect_security(&tls);
                let net = normalized_uri_network(&tr);
                let sni = first_sni(&tls, host);
                let fp = json_str(&tls, "fingerprint").unwrap_or("chrome");

                let mut obj = serde_json::Map::new();
                obj.insert("tag".to_owned(), Value::String(ib.tag.clone()));
                obj.insert("type".to_owned(), Value::String(proto.to_owned()));
                obj.insert("server".to_owned(), Value::String(host.to_owned()));
                obj.insert("server_port".to_owned(), Value::Number(ib.port.into()));

                match proto {
                    "vless" => {
                        obj.insert("uuid".to_owned(), Value::String(sub.id.to_string()));
                        if let Some(flow) = json_str(&settings, "flow").filter(|f| *f != "none") {
                            obj.insert("flow".to_owned(), Value::String(flow.to_owned()));
                        }
                    }
                    "vmess" => {
                        obj.insert("uuid".to_owned(), Value::String(sub.id.to_string()));
                        obj.insert(
                            "security".to_owned(),
                            Value::String(json_str(&settings, "security").unwrap_or("auto").to_owned()),
                        );
                    }
                    "trojan" | "hysteria2" | "any-tls" => {
                        obj.insert("password".to_owned(), Value::String(sub.sub_token.clone()));
                    }
                    "tuic" => {
                        obj.insert("uuid".to_owned(), Value::String(sub.id.to_string()));
                        obj.insert("password".to_owned(), Value::String(sub.sub_token.clone()));
                        obj.insert(
                            "congestion_control".to_owned(),
                            Value::String(
                                json_str(&settings, "congestion_control")
                                    .unwrap_or("bbr")
                                    .to_owned(),
                            ),
                        );
                    }
                    "shadowsocks" => {
                        let method = json_str(&settings, "method").unwrap_or("2022-blake3-aes-128-gcm");
                        let pw = if method.starts_with("2022-") {
                            let upsk = derive_ss2022_user_psk(method, &sub.sub_token, &ib.tag);
                            let ipsk = json_str(&settings, "password").unwrap_or("");
                            if ipsk.is_empty() { upsk } else { format!("{ipsk}:{upsk}") }
                        } else {
                            sub.sub_token.clone()
                        };
                        obj.insert("method".to_owned(), Value::String(method.to_owned()));
                        obj.insert("password".to_owned(), Value::String(pw));
                    }
                    _ => continue,
                }

                if security != "none" {
                    let mut tls_obj = serde_json::Map::new();
                    tls_obj.insert("enabled".to_owned(), Value::Bool(true));
                    tls_obj.insert("server_name".to_owned(), Value::String(sni));
                    tls_obj.insert(
                        "utls".to_owned(),
                        serde_json::json!({ "enabled": true, "fingerprint": fp }),
                    );
                    if security == "reality" {
                        let sid = parse_csv_or_array(&tls, "short_ids", "short_id")
                            .into_iter()
                            .next()
                            .unwrap_or_default();
                        tls_obj.insert(
                            "reality".to_owned(),
                            serde_json::json!({
                                "enabled": true,
                                "public_key": json_str(&tls, "public_key").unwrap_or(""),
                                "short_id": sid,
                            }),
                        );
                    }
                    obj.insert("tls".to_owned(), Value::Object(tls_obj));
                }

                if matches!(proto, "vless" | "vmess" | "trojan") && net != "tcp" {
                    let tr_obj = match net {
                        "ws" => serde_json::json!({
                            "type": "ws",
                            "path": json_str(&tr, "path").unwrap_or("/"),
                            "headers": json_str(&tr, "host").map_or_else(|| serde_json::json!({}), |h| serde_json::json!({ "Host": h })),
                        }),
                        "grpc" => serde_json::json!({
                            "type": "grpc",
                            "service_name": json_str(&tr, "service_name").unwrap_or("grpc"),
                        }),
                        "httpupgrade" => serde_json::json!({
                            "type": "httpupgrade",
                            "path": json_str(&tr, "path").unwrap_or("/"),
                            "host": json_str(&tr, "host").unwrap_or(""),
                        }),
                        _ => Value::Null,
                    };
                    if !tr_obj.is_null() {
                        obj.insert("transport".to_owned(), tr_obj);
                    }
                }

                tags.push(ib.tag.clone());
                outbounds.push(Value::Object(obj));
            }
            outbounds.push(serde_json::json!({ "tag": "proxy", "type": "selector", "outbounds": tags }));
            outbounds.push(serde_json::json!({ "tag": "direct", "type": "direct" }));
            let doc = serde_json::json!({
                "outbounds": outbounds,
                "route": { "final": "proxy" },
            });
            (
                "application/json; charset=utf-8",
                serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_owned()),
            )
        }
        "zurvan" => {
            let mut toml = String::from(
                "[log]\nlevel = \"info\"\n\n[[inbounds]]\ntag = \"mixed-in\"\ntype = \"mixed\"\nlisten = \"127.0.0.1\"\nlisten_port = 10808\nsniff = true\n",
            );
            let mut tags = Vec::new();
            for ib in &active_inbounds {
                let proto = normalize_zurvan_protocol(&ib.protocol);
                let host = resolve_share_host(ib, panel_host, node_address);
                let settings: Value = serde_json::from_str(&ib.settings_json).unwrap_or(Value::Null);
                let tls: Value = serde_json::from_str(&ib.tls_json).unwrap_or(Value::Null);
                let tr: Value = serde_json::from_str(&ib.transport_json).unwrap_or(Value::Null);
                let security = detect_security(&tls);
                let sni = first_sni(&tls, host);
                let fp = json_str(&tls, "fingerprint").unwrap_or("chrome");

                tags.push(format!("\"{}\"", escape_toml(&ib.tag)));
                let _ = writeln!(toml, "\n[[outbounds]]");
                let _ = writeln!(toml, "tag = \"{}\"", escape_toml(&ib.tag));
                let _ = writeln!(toml, "type = \"{proto}\"");
                if proto == "dns-tunnel" {
                    let lower_p = ib.protocol.trim().to_ascii_lowercase();
                    let sub_proto = if matches!(
                        lower_p.as_str(),
                        "dnstt" | "vaydns" | "noizdns" | "slipstream" | "masterdns" | "iodine"
                    ) {
                        lower_p.as_str()
                    } else {
                        json_str(&settings, "dns_protocol")
                            .or_else(|| json_str(&settings, "protocol"))
                            .unwrap_or("dnstt")
                    };
                    let domain = json_str(&settings, "domain").unwrap_or(host);
                    let resolvers = parse_csv_or_array(&settings, "resolvers", "resolver");
                    let _ = writeln!(toml, "protocol = \"{}\"", escape_toml(sub_proto));
                    let _ = writeln!(toml, "domain = \"{}\"", escape_toml(domain));
                    if resolvers.is_empty() {
                        let _ = writeln!(toml, "resolvers = [\"{}:{}\"]", escape_toml(host), ib.port);
                    } else {
                        let quoted: Vec<String> = resolvers
                            .iter()
                            .map(|r| format!("\"{}\"", escape_toml(r)))
                            .collect();
                        let _ = writeln!(toml, "resolvers = [{}]", quoted.join(", "));
                    }
                    let _ = writeln!(toml, "auth_token = \"{}\"", escape_toml(&sub.sub_token));
                    if let Some(pk) = json_str(&settings, "public_key") {
                        let _ = writeln!(toml, "pubkey = \"{}\"", escape_toml(pk));
                    }
                    if let Some(rt) = json_str(&settings, "record_type") {
                        let _ = writeln!(toml, "record_type = \"{}\"", escape_toml(rt));
                    }
                    if let Some(mkey) = json_str(&settings, "mkey") {
                        let _ = writeln!(toml, "mkey = \"{}\"", escape_toml(mkey));
                    }
                    if let Some(enc) = json_str(&settings, "encryption") {
                        let _ = writeln!(toml, "encryption = \"{}\"", escape_toml(enc));
                    }
                    if let Some(sched) = json_str(&settings, "schedule") {
                        let _ = writeln!(toml, "schedule = \"{}\"", escape_toml(sched));
                    }
                    continue;
                }
                let _ = writeln!(toml, "server = \"{}\"", escape_toml(host));
                let _ = writeln!(toml, "server_port = {}", ib.port);
                match proto {
                    "vless" => {
                        let _ = writeln!(toml, "uuid = \"{}\"", sub.id);
                        if let Some(enc) = json_str(&settings, "encryption").filter(|e| *e != "none") {
                            let _ = writeln!(toml, "encryption = \"{}\"", escape_toml(enc));
                        }
                        if let Some(flow) = json_str(&settings, "flow").filter(|f| *f != "none") {
                            let _ = writeln!(toml, "flow = \"{}\"", escape_toml(flow));
                        }
                    }
                    "vmess" => {
                        let _ = writeln!(toml, "uuid = \"{}\"", sub.id);
                    }
                    "trojan" | "any-tls" => {
                        let _ = writeln!(toml, "password = \"{}\"", escape_toml(&sub.sub_token));
                    }
                    "hysteria2" => {
                        let _ = writeln!(toml, "password = \"{}\"", escape_toml(&sub.sub_token));
                        if let Some(mport) = json_str(&settings, "port_hopping")
                            .or_else(|| json_str(&settings, "ports"))
                        {
                            let _ = writeln!(toml, "ports = \"{}\"", escape_toml(mport));
                            let hop = settings
                                .get("hop_interval")
                                .and_then(Value::as_u64)
                                .unwrap_or(30);
                            let _ = writeln!(toml, "hop_interval = {hop}");
                        }
                        if let Some(obfs_pw) = json_str(&settings, "obfs_password") {
                            let obfs_type = json_str(&settings, "obfs_type").unwrap_or("salamander");
                            let _ = writeln!(toml, "[outbounds.obfs]");
                            let _ = writeln!(toml, "type = \"{}\"", escape_toml(obfs_type));
                            let _ = writeln!(toml, "password = \"{}\"", escape_toml(obfs_pw));
                        }
                    }
                    "tuic" => {
                        let _ = writeln!(toml, "uuid = \"{}\"", sub.id);
                        let _ = writeln!(toml, "password = \"{}\"", escape_toml(&sub.sub_token));
                    }
                    "shadowsocks" => {
                        let method = json_str(&settings, "method").unwrap_or("2022-blake3-aes-128-gcm");
                        let pw = if method.starts_with("2022-") {
                            let upsk = derive_ss2022_user_psk(method, &sub.sub_token, &ib.tag);
                            let ipsk = json_str(&settings, "password").unwrap_or("");
                            if ipsk.is_empty() { upsk } else { format!("{ipsk}:{upsk}") }
                        } else {
                            sub.sub_token.clone()
                        };
                        let _ = writeln!(toml, "method = \"{}\"", escape_toml(method));
                        let _ = writeln!(toml, "password = \"{}\"", escape_toml(&pw));
                    }
                    _ => {}
                }
                if security != "none" {
                    let _ = writeln!(toml, "[outbounds.tls]");
                    let _ = writeln!(toml, "enabled = true");
                    let _ = writeln!(toml, "server_name = \"{}\"", escape_toml(&sni));
                    let _ = writeln!(toml, "fingerprint = \"{}\"", escape_toml(fp));
                    if security == "tls" && should_allow_insecure(&tls, host, &sni) {
                        let _ = writeln!(toml, "insecure = true");
                    }
                    let alpn = parse_csv_or_array(&tls, "alpn", "alpn");
                    if !alpn.is_empty() {
                        let quoted: Vec<String> = alpn
                            .iter()
                            .map(|a| format!("\"{}\"", escape_toml(a)))
                            .collect();
                        let _ = writeln!(toml, "alpn = [{}]", quoted.join(", "));
                    }
                    if security == "reality" {
                        let _ = writeln!(toml, "[outbounds.tls.reality]");
                        let _ = writeln!(toml, "enabled = true");
                        if let Some(pbk) = json_str(&tls, "public_key") {
                            let _ = writeln!(toml, "public_key = \"{}\"", escape_toml(pbk));
                        }
                        let sids = parse_csv_or_array(&tls, "short_ids", "short_id");
                        if let Some(sid) = sids.first() {
                            let _ = writeln!(toml, "short_id = \"{}\"", escape_toml(sid));
                        }
                    }
                }
                let net = normalized_uri_network(&tr);
                if matches!(proto, "vless" | "vmess" | "trojan") && net != "tcp" {
                    let tr_type = match net {
                        "httpupgrade" => "http-upgrade",
                        "kcp" => "mkcp",
                        other => other,
                    };
                    let _ = writeln!(toml, "[outbounds.transport]");
                    let _ = writeln!(toml, "type = \"{tr_type}\"");
                    if let Some(p) = json_str(&tr, "path") {
                        let _ = writeln!(toml, "path = \"{}\"", escape_toml(p));
                    }
                    if let Some(h) = json_str(&tr, "host") {
                        let _ = writeln!(toml, "host = \"{}\"", escape_toml(h));
                    }
                    if let Some(s) = json_str(&tr, "service_name") {
                        let _ = writeln!(toml, "service_name = \"{}\"", escape_toml(s));
                    }
                }
            }
            if !tags.is_empty() {
                let _ = writeln!(toml, "\n[[outbounds]]\ntag = \"proxy\"\ntype = \"selector\"\noutbounds = [{}]", tags.join(", "));
            }
            let _ = writeln!(toml, "\n[[outbounds]]\ntag = \"direct\"\ntype = \"direct\"\n\n[route]\nfinal = \"proxy\"");
            ("text/plain; charset=utf-8", toml)
        }
        _ => {
            let uris = build_share_uris(panel_host, node_address, sub, inbounds, bindings);
            let joined = uris
                .iter()
                .map(|u| u.uri.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            ("text/plain; charset=utf-8", STANDARD.encode(joined))
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use uuid::Uuid;

    use super::*;
    use crate::config_gen::{default_split_dns, synthesize_zurvan_toml};

    fn sample_sub() -> SubscriptionProfile {
        SubscriptionProfile {
            id: Uuid::from_u128(0xc1da_6d73_a86a_45a7_88e3_fda7_4157_e50e),
            username: "alice".to_owned(),
            email: None,
            status: "active".to_owned(),
            traffic_limit_bytes: 0,
            traffic_used_bytes: 0,
            expire_at: None,
            ip_limit: 0,
            sub_token: "AliceSecretToken2026".to_owned(),
            created_at: Utc::now(),
        }
    }

    fn base_inbound(protocol: &str, port: u16) -> InboundRecord {
        let now = Utc::now();
        InboundRecord {
            id: Uuid::new_v4(),
            node_id: Uuid::new_v4(),
            tag: format!("{protocol}-in"),
            remark: format!("{protocol}-remark"),
            protocol: protocol.to_owned(),
            listen: "0.0.0.0".to_owned(),
            port,
            share_address_strategy: "custom".to_owned(),
            share_host_override: Some("tun02.zunfar.ir".to_owned()),
            sub_sort_order: 1,
            traffic_limit_bytes: 0,
            traffic_used_bytes: 0,
            traffic_reset_strategy: "never".to_owned(),
            expire_at: None,
            settings_json: "{}".to_owned(),
            tls_json: "{}".to_owned(),
            transport_json: "{}".to_owned(),
            sniff_enabled: true,
            sniff_override_destination: false,
            sniff_protocols_json: r#"["http","tls","quic"]"#.to_owned(),
            sockopt_json: "{}".to_owned(),
            finalmask_json: "{}".to_owned(),
            fallbacks_json: "[]".to_owned(),
            allow_all_users: true,
            is_enabled: true,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn xhttp_preserves_padding_and_xmux_in_one_extra_parameter() {
        let sub = sample_sub();
        let mut ib = base_inbound("vless", 443);
        for (settings, expected) in [
            (
                serde_json::json!({
                    "xmux": {"maxConcurrency": 2},
                    "xPaddingBytes": "150-900",
                    "extra": {"xPaddingBytes": "10-20", "private_key": "ignored"}
                }),
                serde_json::json!({"xmux": {"maxConcurrency": 2}, "xPaddingBytes": "150-900"}),
            ),
            (
                serde_json::json!({"extra": {"x_padding_bytes": 128}}),
                serde_json::json!({"xPaddingBytes": 128}),
            ),
            (
                serde_json::json!({"xmux": {"maxConnections": 3}}),
                serde_json::json!({"xmux": {"maxConnections": 3}}),
            ),
            (serde_json::json!({"xPaddingBytes": false}), Value::Null),
        ] {
            let mut transport = settings;
            transport["type"] = Value::String("xhttp".into());
            ib.transport_json = transport.to_string();
            let item = build_single_share_uri("example.org", &sub, &ib);
            let extra: Vec<_> = item
                .uri
                .split('#')
                .next()
                .unwrap_or_default()
                .split('&')
                .filter_map(|s| s.strip_prefix("extra="))
                .collect();
            if expected.is_null() {
                assert!(extra.is_empty());
            } else {
                assert_eq!(extra, [url_encode(&expected.to_string())]);
            }
        }
    }

    #[test]
    fn vless_mlkem_uri_uses_client_encryption_never_server_decryption() {
        let sub = sample_sub();
        let mut ib = base_inbound("vless", 2400);
        ib.settings_json = serde_json::json!({
            "uuid": "00000000-0000-0000-0000-000000000001",
            "decryption": "mlkem768x25519plus.native.600s.SERVER_PRIVATE_KEY_DO_NOT_LEAK",
            "encryption": "mlkem768x25519plus.native.0rtt.O1mDQUsesPTS-FuNA-O7UrKkSswje4yxKEU557iTQzs"
        })
        .to_string();
        ib.tls_json = serde_json::json!({ "security": "none", "enabled": false }).to_string();
        ib.transport_json = serde_json::json!({ "type": "tcp" }).to_string();

        let uris = build_share_uris("127.0.0.1", None, &sub, &[ib], &[]);
        assert_eq!(uris.len(), 1);
        let uri = &uris[0].uri;
        assert!(uri.starts_with("vless://c1da6d73-a86a-45a7-88e3-fda74157e50e@tun02.zunfar.ir:2400?"));
        assert!(uri.contains("encryption=mlkem768x25519plus.native.0rtt.O1mDQUsesPTS-FuNA-O7UrKkSswje4yxKEU557iTQzs"));
        assert!(!uri.contains("SERVER_PRIVATE_KEY_DO_NOT_LEAK"));
        assert!(uri.contains("security=none"));
        assert!(uri.contains("type=tcp"));
        assert!(uri.contains("headerType=none"));
    }

    #[test]
    fn vless_reality_and_vmess_ws_and_ss2022_multi_user_uris() {
        let sub = sample_sub();

        let mut vless_r = base_inbound("vless", 443);
        vless_r.settings_json = serde_json::json!({ "flow": "xtls-rprx-vision" }).to_string();
        vless_r.tls_json = serde_json::json!({
            "security": "reality",
            "enabled": true,
            "dest": "www.cloudflare.com:443",
            "server_names": ["www.cloudflare.com"],
            "fingerprint": "chrome",
            "private_key": "priv123",
            "public_key": "pub456",
            "short_ids": ["a1b2c3d4"],
            "spider_x": "/"
        })
        .to_string();

        let mut vmess = base_inbound("vmess", 8443);
        vmess.tls_json = serde_json::json!({
            "security": "tls",
            "enabled": true,
            "server_name": "cdn.example.com"
        })
        .to_string();
        vmess.transport_json = serde_json::json!({
            "type": "ws",
            "path": "/ws-vmess",
            "host": "cdn.example.com"
        })
        .to_string();

        let mut ss = base_inbound("shadowsocks", 9443);
        ss.settings_json = serde_json::json!({
            "method": "2022-blake3-aes-128-gcm",
            "password": "AAAAAAAAAAAAAAAAAAAAAA=="
        })
        .to_string();

        let uris = build_share_uris("127.0.0.1", None, &sub, &[vless_r.clone(), vmess, ss.clone()], &[]);
        assert_eq!(uris.len(), 3);

        assert!(uris[0].uri.contains("security=reality"));
        assert!(uris[0].uri.contains("pbk=pub456"));
        assert!(uris[0].uri.contains("sid=a1b2c3d4"));
        assert!(uris[0].uri.contains("flow=xtls-rprx-vision"));

        assert!(uris[1].uri.starts_with("vmess://"));
        let vmess_b64 = uris[1].uri.trim_start_matches("vmess://");
        let decoded = STANDARD.decode(vmess_b64);
        assert!(decoded.is_ok());
        if let Ok(bytes) = decoded {
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains(r#""net":"ws""#));
            assert!(text.contains(r#""path":"/ws-vmess""#));
            assert!(text.contains(r#""tls":"tls""#));
            assert!(text.contains("c1da6d73-a86a-45a7-88e3-fda74157e50e"));
        }

        assert!(
            uris[2]
                .uri
                .starts_with("ss://2022-blake3-aes-128-gcm:AAAAAAAAAAAAAAAAAAAAAA%3D%3D%3A")
        );

        let toml = synthesize_zurvan_toml(
            &[vless_r, ss],
            &[],
            &[],
            &[],
            &default_split_dns(),
            &[],
            &[],
            "http://127.0.0.1:9090",
            None,
        );
        assert!(toml.contains("[policy.system]"));
        assert!(toml.contains("[inbounds.tls.reality]"));
        assert!(toml.contains("2022-blake3-aes-128-gcm"));
    }

    #[test]
    fn build83_sockopt_finalmask_fallbacks_and_wireguard_per_user_ipam() {
        let sub = sample_sub();
        let mut vless = base_inbound("vless", 443);
        vless.sockopt_json = serde_json::json!({
            "accept_proxy_protocol": true,
            "dial_mode": "oob"
        })
        .to_string();
        vless.finalmask_json = serde_json::json!({
            "tcp": [{ "type": "fragment", "packets": "tlshello", "lengths": "10-20", "delays": "10-20" }]
        })
        .to_string();
        vless.fallbacks_json = serde_json::json!([
            { "dest": "127.0.0.1:8080", "alpn": "http/1.1", "xver": 1 }
        ])
        .to_string();

        let mut wg = base_inbound("wire-guard", 51820);
        wg.settings_json = serde_json::json!({
            "private_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            "mtu": 1280
        })
        .to_string();

        let uris = build_share_uris("127.0.0.1", None, &sub, &[wg.clone()], &[]);
        assert_eq!(uris.len(), 1);
        assert!(!uris[0].uri.contains("<client-private-key>"));
        assert!(!uris[0].uri.contains("<server-public-key>"));
        assert!(uris[0].uri.contains("Address = 10.66."));
        assert!(uris[0].uri.contains("fd66::"));

        let toml = synthesize_zurvan_toml(
            &[vless, wg],
            &[],
            &[],
            &[],
            &default_split_dns(),
            &[],
            &[],
            "http://127.0.0.1:9090",
            None,
        );
        assert!(toml.contains("[inbounds.sockopt]"));
        assert!(toml.contains("accept_proxy_protocol = true"));
        assert!(toml.contains("[[inbounds.finalmask.tcp]]"));
        assert!(toml.contains("[[inbounds.fallbacks]]"));
        assert!(toml.contains("dest = \"127.0.0.1:8080\""));
    }

    #[test]
    fn all_six_dns_tunnel_protocols_generate_zurvan_uris_and_toml() {
        let sub = sample_sub();
        let protos = ["dnstt", "vaydns", "noizdns", "slipstream", "masterdns", "iodine"];
        let mut inbounds = Vec::new();
        for (idx, proto) in protos.iter().enumerate() {
            let mut ib = base_inbound(proto, 5300 + u16::try_from(idx).unwrap_or(0));
            ib.tag = format!("dns-{proto}");
            ib.settings_json = serde_json::json!({
                "dns_protocol": proto,
                "domain": format!("{proto}.tun.example.com"),
                "resolvers": "8.8.8.8:53,1.1.1.1:53",
                "public_key": "0123456789abcdef",
                "private_key": "fedcba9876543210",
                "record_type": "TXT",
                "schedule": "round-robin",
                "mkey": "master-secret",
                "encryption": "aes-128-gcm",
                "dnstt_compat": *proto == "vaydns",
            })
            .to_string();
            inbounds.push(ib);
        }

        let uris = build_share_uris("65.109.191.197", None, &sub, &inbounds, &[]);
        assert_eq!(uris.len(), 6);
        for (idx, proto) in protos.iter().enumerate() {
            let uri = &uris[idx].uri;
            assert!(uri.starts_with(&format!("dnst://{proto}.tun.example.com/{proto}/custom?")));
            assert!(uri.contains("token=AliceSecretToken2026"));
            assert!(uri.contains("resolvers=8.8.8.8%3A53%2C1.1.1.1%3A53"));
        }
        assert!(uris[1].uri.contains("dnstt-compat=1"));

        let toml = synthesize_zurvan_toml(
            &inbounds,
            &[],
            &[],
            &[],
            &default_split_dns(),
            &[],
            &[],
            "http://127.0.0.1:9090",
            None,
        );
        for proto in protos {
            assert!(toml.contains(&format!("protocol = \"{proto}\"")));
            assert!(toml.contains(&format!("domain = \"{proto}.tun.example.com\"")));
        }
    }
}
