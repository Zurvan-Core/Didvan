use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::net::IpAddr;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use didvan_shared::{
    InboundRecord, OutboundRecord, RoutingRuleRecord, RuleSetRecord, SplitDnsConfig,
    UserInboundBinding, UserRecord,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub fn bootstrap_default_zurvan_toml(api_url: &str) -> String {
    let rest_listen = extract_rest_listen(api_url);
    format!(
        "[log]\nlevel = \"info\"\nformat = \"pretty\"\n\n\
         [api]\nrest_listen = \"{rest_listen}\"\n\n\
         [policy.system]\nstats_inbound_uplink = true\nstats_inbound_downlink = true\nstats_outbound_uplink = true\nstats_outbound_downlink = true\n\n\
         [[inbounds]]\ntag = \"didvan-mixed-in\"\ntype = \"mixed\"\nlisten = \"127.0.0.1\"\nlisten_port = 10808\nsniff = true\n\n\
         [[outbounds]]\ntag = \"direct\"\ntype = \"direct\"\n\n\
         [[outbounds]]\ntag = \"block\"\ntype = \"block\"\n\n\
         [route]\nfinal = \"direct\"\n"
    )
}

pub fn extract_rest_listen(api_url: &str) -> &str {
    api_url
        .trim()
        .strip_prefix("http://")
        .or_else(|| api_url.trim().strip_prefix("https://"))
        .unwrap_or("127.0.0.1:9090")
        .split('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("127.0.0.1:9090")
}

pub fn default_split_dns() -> SplitDnsConfig {
    SplitDnsConfig {
        servers: vec![
            didvan_shared::DnsServerEntry {
                tag: "cloudflare-doh".to_owned(),
                address: "https://1.1.1.1/dns-query".to_owned(),
                detour: None,
            },
            didvan_shared::DnsServerEntry {
                tag: "local-udp".to_owned(),
                address: "udp://8.8.8.8:53".to_owned(),
                detour: Some("direct".to_owned()),
            },
        ],
        fakeip_enabled: false,
        fakeip_inet4_range: "198.18.0.0/15".to_owned(),
        fakeip_inet6_range: "fc00::/18".to_owned(),
        cache_capacity: 4096,
        edns_client_subnet: None,
    }
}

pub fn normalize_zurvan_protocol(protocol: &str) -> &'static str {
    match protocol.trim().to_ascii_lowercase().as_str() {
        "vless" => "vless",
        "vmess" => "vmess",
        "trojan" => "trojan",
        "shadowsocks" | "shadowsocks_2022" | "ss" | "ss2022" => "shadowsocks",
        "hysteria2" | "hy2" => "hysteria2",
        "hysteria" | "hysteria1" | "hy1" => "hysteria1",
        "tuic" | "tuic_v5" => "tuic",
        "any-tls" | "anytls" => "any-tls",
        "wire-guard" | "wireguard" | "wg" | "amneziawg" => "wire-guard",
        "naive" | "naiveproxy" => "naive",
        "shadow-tls" | "shadowtls" => "shadow-tls",
        "mieru" => "mieru",
        "dns-tunnel" | "dnstunnel" | "dnstt" | "vaydns" | "noizdns" | "slipstream"
        | "masterdns" | "iodine" => "dns-tunnel",
        "socks" | "socks5" => "socks",
        "http" => "http",
        "tunnel" | "dokodemo-door" => "tunnel",
        "tailscale" => "tailscale",
        "masque" => "masque",
        _ => "mixed",
    }
}

pub fn derive_ss2022_user_psk(method: &str, sub_token: &str, inbound_tag: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"didvan-ss2022-upsk:");
    hasher.update(sub_token.as_bytes());
    hasher.update(b":");
    hasher.update(inbound_tag.as_bytes());
    let digest = hasher.finalize();
    if method.contains("128") {
        STANDARD.encode(&digest[..16])
    } else {
        STANDARD.encode(&digest[..32])
    }
}

pub fn derive_live_credential(
    proto: &str,
    settings: &Value,
    inbound_tag: &str,
    user_id: Uuid,
    sub_token: &str,
) -> String {
    match proto {
        "vless" | "vmess" => user_id.to_string(),
        "tuic" => format!("{user_id}:{sub_token}"),
        "shadowsocks" => {
            let method = json_str(settings, "method").unwrap_or("2022-blake3-aes-128-gcm");
            if method.starts_with("2022-") {
                derive_ss2022_user_psk(method, sub_token, inbound_tag)
            } else {
                sub_token.to_owned()
            }
        }
        "wire-guard" => crate::wg::derive_wg_client_profile(user_id, sub_token, inbound_tag).public_key,
        _ => sub_token.to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn synthesize_zurvan_toml(
    inbounds: &[InboundRecord],
    outbounds: &[OutboundRecord],
    rules: &[RoutingRuleRecord],
    rule_sets: &[RuleSetRecord],
    dns: &SplitDnsConfig,
    users: &[UserRecord],
    bindings: &[UserInboundBinding],
    api_url: &str,
    api_secret: Option<&str>,
) -> String {
    let mut out = String::with_capacity(8192);
    let _ = writeln!(out, "[log]");
    let _ = writeln!(out, "level = \"info\"");
    let _ = writeln!(out, "format = \"pretty\"\n");

    let _ = writeln!(out, "[api]");
    let _ = writeln!(out, "rest_listen = \"{}\"", escape_toml(extract_rest_listen(api_url)));
    if let Some(secret) = api_secret.filter(|s| !s.is_empty()) {
        let _ = writeln!(out, "secret = \"{}\"", escape_toml(secret));
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "[policy.system]");
    let _ = writeln!(out, "stats_inbound_uplink = true");
    let _ = writeln!(out, "stats_inbound_downlink = true");
    let _ = writeln!(out, "stats_outbound_uplink = true");
    let _ = writeln!(out, "stats_outbound_downlink = true\n");

    write_dns_section(&mut out, dns);

    for ib in inbounds.iter().filter(|i| i.is_enabled) {
        write_inbound_section(&mut out, ib, users, bindings);
    }

    let dns_backends = collect_dns_tunnel_backends(inbounds);
    write_synthesized_dns_ss_backends(&mut out, &dns_backends);

    for ob in outbounds {
        let _ = writeln!(out, "\n[[outbounds]]");
        let _ = writeln!(out, "tag = \"{}\"", escape_toml(&ob.tag));
        let _ = writeln!(out, "type = \"{}\"", escape_toml(&ob.protocol));
        append_json_kv(&mut out, &ob.settings_json);
    }

    let default_tag = outbounds
        .iter()
        .find(|o| o.is_default)
        .map_or("direct", |o| o.tag.as_str());

    let _ = writeln!(out, "\n[route]");
    let _ = writeln!(out, "final = \"{}\"", escape_toml(default_tag));

    for rs in rule_sets {
        let _ = writeln!(out, "\n[[route.rule_sets]]");
        let _ = writeln!(out, "tag = \"{}\"", escape_toml(&rs.tag));
        if let Some(url) = rs.source_url.as_deref().filter(|s| !s.is_empty()) {
            let _ = writeln!(out, "url = \"{}\"", escape_toml(url));
        } else if !rs.local_path.is_empty() {
            let _ = writeln!(out, "path = \"{}\"", escape_toml(&rs.local_path));
        }
    }

    write_dns_tunnel_target_route_rules(&mut out, &dns_backends);

    for rule in rules.iter().filter(|r| r.is_enabled) {
        let _ = writeln!(out, "\n[[route.rules]]");
        append_json_kv(&mut out, &rule.match_json);
        let _ = writeln!(out, "outbound = \"{}\"", escape_toml(&rule.outbound_tag));
    }

    out
}

pub fn synthesize_single_inbound_toml(
    ib: &InboundRecord,
    users: &[UserRecord],
    bindings: &[UserInboundBinding],
) -> String {
    let mut out = String::with_capacity(1024);
    write_inbound_section(&mut out, ib, users, bindings);
    out.trim_start().to_owned()
}

fn write_dns_section(out: &mut String, dns: &SplitDnsConfig) {
    let _ = writeln!(out, "[dns]");
    let _ = writeln!(out, "cache_capacity = {}", dns.cache_capacity);
    if dns.fakeip_enabled {
        let _ = writeln!(out, "\n[dns.fakeip]");
        let _ = writeln!(out, "enabled = true");
        let _ = writeln!(
            out,
            "inet4_range = \"{}\"",
            escape_toml(&dns.fakeip_inet4_range)
        );
        if !dns.fakeip_inet6_range.trim().is_empty() {
            let _ = writeln!(
                out,
                "inet6_range = \"{}\"",
                escape_toml(&dns.fakeip_inet6_range)
            );
        }
    }
    for srv in &dns.servers {
        let _ = writeln!(out, "\n[[dns.servers]]");
        let _ = writeln!(out, "tag = \"{}\"", escape_toml(&srv.tag));
        let _ = writeln!(out, "address = \"{}\"", escape_toml(&srv.address));
        if let Some(detour) = srv.detour.as_deref().filter(|s| !s.is_empty()) {
            let _ = writeln!(out, "detour = \"{}\"", escape_toml(detour));
        }
        if let Some(ecs) = dns.edns_client_subnet.as_deref().filter(|s| !s.is_empty()) {
            let _ = writeln!(out, "client_subnet = \"{}\"", escape_toml(ecs));
        }
    }
}

pub fn is_user_allowed_on_inbound(
    ib: &InboundRecord,
    user_id: Uuid,
    bindings: &[UserInboundBinding],
) -> bool {
    if let Some(b) = bindings
        .iter()
        .find(|b| b.user_id == user_id && b.inbound_id == ib.id)
    {
        b.enabled
    } else {
        ib.allow_all_users
    }
}

pub fn matching_users<'a>(
    ib: &InboundRecord,
    users: &'a [UserRecord],
    bindings: &[UserInboundBinding],
) -> Vec<&'a UserRecord> {
    users
        .iter()
        .filter(|u| {
            matches!(u.status.as_str(), "active" | "on_hold")
                && is_user_allowed_on_inbound(ib, u.id, bindings)
        })
        .collect()
}

#[allow(clippy::too_many_lines)]
fn write_inbound_section(
    out: &mut String,
    ib: &InboundRecord,
    users: &[UserRecord],
    bindings: &[UserInboundBinding],
) {
    let proto = normalize_zurvan_protocol(&ib.protocol);
    let settings: Value = serde_json::from_str(&ib.settings_json).unwrap_or(Value::Null);
    let tls: Value = serde_json::from_str(&ib.tls_json).unwrap_or(Value::Null);
    let tr: Value = serde_json::from_str(&ib.transport_json).unwrap_or(Value::Null);
    let active_users = matching_users(ib, users, bindings);
    let listen = if ib.listen.trim().is_empty() {
        "0.0.0.0"
    } else {
        ib.listen.trim()
    };

    let _ = writeln!(out, "\n[[inbounds]]");
    let _ = writeln!(out, "tag = \"{}\"", escape_toml(&ib.tag));
    let _ = writeln!(out, "type = \"{proto}\"");
    let _ = writeln!(out, "listen = \"{}\"", escape_toml(listen));
    let _ = writeln!(out, "listen_port = {}", ib.port);
    let _ = writeln!(out, "sniff = {}", ib.sniff_enabled);
    if ib.sniff_override_destination {
        let _ = writeln!(out, "sniff_override_destination = true");
    }

    match proto {
        "vless" => {
            if let Some(dec) = json_str(&settings, "decryption").filter(|d| *d != "none") {
                let _ = writeln!(out, "decryption = \"{}\"", escape_toml(dec));
            }
            let flow = json_str(&settings, "flow").filter(|f| *f != "none");
            let mut entries = Vec::new();
            if let Some(default_uuid) = json_str(&settings, "uuid") {
                entries.push(format_vless_user("default", default_uuid, flow));
            }
            for u in &active_users {
                entries.push(format_vless_user(&u.username, &u.id.to_string(), flow));
            }
            if entries.is_empty() {
                entries.push(format_vless_user("default", &ib.id.to_string(), flow));
            }
            let _ = writeln!(out, "users = [{}]", entries.join(", "));
        }
        "vmess" => {
            let mut entries = Vec::new();
            if let Some(default_uuid) = json_str(&settings, "uuid") {
                entries.push(format_vless_user("default", default_uuid, None));
            }
            for u in &active_users {
                entries.push(format_vless_user(&u.username, &u.id.to_string(), None));
            }
            if entries.is_empty() {
                entries.push(format_vless_user("default", &ib.id.to_string(), None));
            }
            let _ = writeln!(out, "users = [{}]", entries.join(", "));
        }
        "trojan" | "any-tls" => {
            let mut entries = Vec::new();
            if let Some(pw) = json_str(&settings, "password") {
                entries.push(format_password_user("default", pw));
            }
            for u in &active_users {
                entries.push(format_password_user(&u.username, &u.sub_token));
            }
            if entries.is_empty() {
                entries.push(format_password_user("default", &ib.id.to_string()));
            }
            let _ = writeln!(out, "users = [{}]", entries.join(", "));
        }
        "shadowsocks" => {
            let method = json_str(&settings, "method").unwrap_or("2022-blake3-aes-128-gcm");
            let server_pw = json_str(&settings, "password").unwrap_or("didvan-ss-default-key");
            let _ = writeln!(out, "method = \"{}\"", escape_toml(method));
            let _ = writeln!(out, "password = \"{}\"", escape_toml(server_pw));
            let mut entries = Vec::new();
            for u in &active_users {
                let cred = derive_live_credential("shadowsocks", &settings, &ib.tag, u.id, &u.sub_token);
                entries.push(format_password_user(&u.username, &cred));
            }
            if !entries.is_empty() {
                let _ = writeln!(out, "users = [{}]", entries.join(", "));
            }
        }
        "hysteria2" => {
            if let Some(up) = settings.get("up_mbps").and_then(Value::as_u64) {
                let _ = writeln!(out, "up_mbps = {up}");
            }
            if let Some(down) = settings.get("down_mbps").and_then(Value::as_u64) {
                let _ = writeln!(out, "down_mbps = {down}");
            }
            let mut entries = Vec::new();
            if let Some(pw) = json_str(&settings, "password") {
                entries.push(format_password_user("default", pw));
            }
            for u in &active_users {
                entries.push(format_password_user(&u.username, &u.sub_token));
            }
            if entries.is_empty() {
                entries.push(format_password_user("default", &ib.id.to_string()));
            }
            let _ = writeln!(out, "users = [{}]", entries.join(", "));
            if let Some(mport) = json_str(&settings, "port_hopping")
                .or_else(|| json_str(&settings, "ports"))
            {
                let _ = writeln!(out, "ports = \"{}\"", escape_toml(mport));
            }
            if let Some(obfs_pw) = json_str(&settings, "obfs_password") {
                let obfs_type = json_str(&settings, "obfs_type").unwrap_or("salamander");
                let _ = writeln!(out, "[inbounds.obfs]");
                let _ = writeln!(out, "type = \"{}\"", escape_toml(obfs_type));
                let _ = writeln!(out, "password = \"{}\"", escape_toml(obfs_pw));
            }
        }
        "hysteria1" => {
            if let Some(auth) = json_str(&settings, "auth_str")
                .or_else(|| json_str(&settings, "password"))
            {
                let _ = writeln!(out, "auth_str = \"{}\"", escape_toml(auth));
            }
            if let Some(up) = settings.get("up_mbps").and_then(Value::as_u64) {
                let _ = writeln!(out, "up_mbps = {up}");
            }
            if let Some(down) = settings.get("down_mbps").and_then(Value::as_u64) {
                let _ = writeln!(out, "down_mbps = {down}");
            }
        }
        "tuic" => {
            let cc = json_str(&settings, "congestion_control").unwrap_or("bbr");
            let _ = writeln!(out, "congestion_control = \"{}\"", escape_toml(cc));
            let mut entries = Vec::new();
            if let Some(uuid) = json_str(&settings, "uuid") {
                let pw = json_str(&settings, "password").unwrap_or("didvan-tuic");
                entries.push(format_tuic_user("default", uuid, pw));
            }
            for u in &active_users {
                entries.push(format_tuic_user(&u.username, &u.id.to_string(), &u.sub_token));
            }
            if entries.is_empty() {
                let pw = json_str(&settings, "password").unwrap_or("didvan-tuic");
                entries.push(format_tuic_user("default", &ib.id.to_string(), pw));
            }
            let _ = writeln!(out, "users = [{}]", entries.join(", "));
        }
        "wire-guard" => {
            if let Some(pk) = json_str(&settings, "private_key") {
                let _ = writeln!(out, "private_key = \"{}\"", escape_toml(pk));
            }
            let mut peers = parse_csv_or_array(&settings, "peers", "peer_public_key");
            for u in &active_users {
                let profile = crate::wg::derive_wg_client_profile(u.id, &u.sub_token, &ib.tag);
                if !peers.contains(&profile.public_key) {
                    peers.push(profile.public_key);
                }
            }
            if !peers.is_empty() {
                let quoted: Vec<String> = peers
                    .iter()
                    .map(|p| format!("\"{}\"", escape_toml(p)))
                    .collect();
                let _ = writeln!(out, "peers = [{}]", quoted.join(", "));
            }
            if let Some(mtu) = settings.get("mtu").and_then(Value::as_u64) {
                let _ = writeln!(out, "mtu = {mtu}");
            }
        }
        "naive" | "socks" | "http" | "mixed" => {
            let mut entries = Vec::new();
            if let (Some(u), Some(p)) = (
                json_str(&settings, "username"),
                json_str(&settings, "password"),
            ) {
                entries.push(format_auth_user(u, p));
            }
            for u in &active_users {
                entries.push(format_auth_user(&u.username, &u.sub_token));
            }
            if !entries.is_empty() {
                let _ = writeln!(out, "users = [{}]", entries.join(", "));
            }
        }
        "shadow-tls" => {
            let version = settings.get("version").and_then(Value::as_u64).unwrap_or(3);
            let hs = json_str(&settings, "handshake_server").unwrap_or("www.cloudflare.com");
            let hp = settings
                .get("handshake_port")
                .and_then(Value::as_u64)
                .unwrap_or(443);
            let _ = writeln!(out, "version = {version}");
            let _ = writeln!(out, "handshake_server = \"{}\"", escape_toml(hs));
            let _ = writeln!(out, "handshake_port = {hp}");
            let mut passwords: Vec<String> = parse_csv_or_array(&settings, "passwords", "password");
            for u in &active_users {
                passwords.push(u.sub_token.clone());
            }
            if !passwords.is_empty() {
                let quoted: Vec<String> = passwords
                    .iter()
                    .map(|p| format!("\"{}\"", escape_toml(p)))
                    .collect();
                let _ = writeln!(out, "passwords = [{}]", quoted.join(", "));
            }
            if let Some(detour) = json_str(&settings, "detour") {
                let _ = writeln!(out, "detour = \"{}\"", escape_toml(detour));
            }
        }
        "mieru" => {
            let username = json_str(&settings, "username").unwrap_or("didvan");
            let password = json_str(&settings, "password").unwrap_or("didvan-mieru-secret");
            let mtu = settings.get("mtu").and_then(Value::as_u64).unwrap_or(1400);
            let _ = writeln!(out, "username = \"{}\"", escape_toml(username));
            let _ = writeln!(out, "password = \"{}\"", escape_toml(password));
            let _ = writeln!(out, "mtu = {mtu}");
        }
        "dns-tunnel" => {
            let raw_proto = ib.protocol.trim().to_ascii_lowercase();
            let sub_proto = if matches!(
                raw_proto.as_str(),
                "dnstt" | "vaydns" | "noizdns" | "slipstream" | "masterdns" | "iodine"
            ) {
                raw_proto.as_str()
            } else {
                json_str(&settings, "dns_protocol")
                    .or_else(|| json_str(&settings, "protocol"))
                    .unwrap_or("dnstt")
            };
            let domain = json_str(&settings, "domain").unwrap_or("t.example.com");
            let _ = writeln!(out, "protocol = \"{}\"", escape_toml(sub_proto));
            let _ = writeln!(out, "domain = \"{}\"", escape_toml(domain));
            if let Some(pk) = json_str(&settings, "private_key") {
                let _ = writeln!(out, "private_key = \"{}\"", escape_toml(pk));
            }
            if let Some(rt) = json_str(&settings, "record_type") {
                let _ = writeln!(out, "record_type = \"{}\"", escape_toml(rt));
            }
            if let Some(cid) = settings.get("clientid_size").and_then(Value::as_u64) {
                let _ = writeln!(out, "clientid_size = {cid}");
            }
            if let Some(ql) = settings.get("max_qname_len").and_then(Value::as_u64) {
                let _ = writeln!(out, "max_qname_len = {ql}");
            }
            if settings
                .get("dnstt_compat")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                let _ = writeln!(out, "dnstt_compat = true");
            }
            if let Some(mkey) = json_str(&settings, "mkey") {
                let _ = writeln!(out, "mkey = \"{}\"", escape_toml(mkey));
            }
            if let Some(enc) = json_str(&settings, "encryption") {
                let _ = writeln!(out, "encryption = \"{}\"", escape_toml(enc));
            }
            if let Some(alpn) = json_str(&settings, "alpn") {
                let _ = writeln!(out, "alpn = \"{}\"", escape_toml(alpn));
            }
            if let Some(ta) = json_str(&settings, "target_addr") {
                let _ = writeln!(out, "target_addr = \"{}\"", escape_toml(ta));
            }
            let mut entries = Vec::new();
            for u in &active_users {
                entries.push(format!(
                    "{{ name = \"{}\", token = \"{}\" }}",
                    escape_toml(&u.username),
                    escape_toml(&u.sub_token)
                ));
            }
            if !entries.is_empty() {
                let _ = writeln!(out, "users = [{}]", entries.join(", "));
            }
        }
        "tunnel" => {
            let target_host = json_str(&settings, "target_host").unwrap_or("127.0.0.1");
            let target_port = settings
                .get("target_port")
                .and_then(Value::as_u64)
                .unwrap_or(443);
            let _ = writeln!(out, "target_host = \"{}\"", escape_toml(target_host));
            let _ = writeln!(out, "target_port = {target_port}");
        }
        "tailscale" => {
            if let Some(url) = json_str(&settings, "control_url") {
                let _ = writeln!(out, "control_url = \"{}\"", escape_toml(url));
            }
            if let Some(key) = json_str(&settings, "auth_key") {
                let _ = writeln!(out, "auth_key = \"{}\"", escape_toml(key));
            }
            if let Some(hn) = json_str(&settings, "hostname") {
                let _ = writeln!(out, "hostname = \"{}\"", escape_toml(hn));
            }
            if settings
                .get("advertise_exit_node")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                let _ = writeln!(out, "advertise_exit_node = true");
            }
        }
        _ => {}
    }

    if matches!(
        proto,
        "vless"
            | "vmess"
            | "trojan"
            | "hysteria2"
            | "hysteria1"
            | "tuic"
            | "any-tls"
            | "naive"
            | "masque"
            | "dns-tunnel"
    ) {
        let force_tls = matches!(proto, "hysteria2" | "hysteria1" | "tuic" | "any-tls" | "naive" | "masque");
        let is_grpc = json_str(&tr, "type").is_some_and(|t| t.eq_ignore_ascii_case("grpc"));
        write_tls_section(out, &tls, force_tls, is_grpc);
    }

    if matches!(proto, "vless" | "vmess" | "trojan") {
        write_transport_section(out, &tr);
    }

    write_sockopt_section(out, &ib.sockopt_json, &tr);
    write_finalmask_section(out, &ib.finalmask_json);
    write_fallbacks_section(out, &ib.fallbacks_json);
}

fn write_sockopt_section(out: &mut String, sockopt_json: &str, tr: &Value) {
    let sock: Value = serde_json::from_str(sockopt_json).unwrap_or(Value::Null);
    let accept_pp = tr
        .get("accept_proxy_protocol")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || sock
            .get("accept_proxy_protocol")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let has_fields = accept_pp
        || sock
            .as_object()
            .is_some_and(|m| !m.is_empty());
    if !has_fields {
        return;
    }
    let _ = writeln!(out, "[inbounds.sockopt]");
    if accept_pp {
        let _ = writeln!(out, "accept_proxy_protocol = true");
    }
    if let Some(obj) = sock.as_object() {
        for (k, v) in obj {
            if k == "accept_proxy_protocol" {
                continue;
            }
            if matches!(
                k.as_str(),
                "tcp_fast_open"
                    | "tcp_keep_alive_idle"
                    | "mark"
                    | "tproxy"
                    | "reuse_port"
                    | "dial_mode"
                    | "tcp_mptcp"
                    | "tcp_congestion"
            ) {
                match v {
                    Value::String(s) if !s.is_empty() => {
                        let _ = writeln!(out, "{k} = \"{}\"", escape_toml(s));
                    }
                    Value::Number(n) => {
                        let _ = writeln!(out, "{k} = {n}");
                    }
                    Value::Bool(b) => {
                        let _ = writeln!(out, "{k} = {b}");
                    }
                    _ => {}
                }
            }
        }
    }
}

fn write_finalmask_section(out: &mut String, finalmask_json: &str) {
    let fm: Value = serde_json::from_str(finalmask_json).unwrap_or(Value::Null);
    let tcp_steps = fm
        .get("tcp")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let udp_steps = fm
        .get("udp")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if tcp_steps.is_empty() && udp_steps.is_empty() {
        return;
    }
    for step in tcp_steps {
        if let Some(obj) = step.as_object()
            && obj.get("type").and_then(Value::as_str).is_some()
        {
            let _ = writeln!(out, "[[inbounds.finalmask.tcp]]");
            append_map_kv(out, obj);
        }
    }
    for step in udp_steps {
        if let Some(obj) = step.as_object()
            && !obj.is_empty()
        {
            let _ = writeln!(out, "[[inbounds.finalmask.udp]]");
            append_map_kv(out, obj);
        }
    }
}

fn write_fallbacks_section(out: &mut String, fallbacks_json: &str) {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(fallbacks_json) else {
        return;
    };
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(dest) = obj
            .get("dest")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let _ = writeln!(out, "[[inbounds.fallbacks]]");
        let _ = writeln!(out, "dest = \"{}\"", escape_toml(dest));
        if let Some(name) = obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let _ = writeln!(out, "name = \"{}\"", escape_toml(name));
        }
        if let Some(alpn) = obj
            .get("alpn")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let _ = writeln!(out, "alpn = \"{}\"", escape_toml(alpn));
        }
        if let Some(path) = obj
            .get("path")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let _ = writeln!(out, "path = \"{}\"", escape_toml(path));
        }
        if let Some(xver) = obj.get("xver").and_then(Value::as_u64)
            && xver > 0
        {
            let _ = writeln!(out, "xver = {xver}");
        }
    }
}

fn format_vless_user(name: &str, uuid: &str, flow: Option<&str>) -> String {
    match flow {
        Some(f) if !f.is_empty() => format!(
            "{{ name = \"{}\", uuid = \"{}\", flow = \"{}\" }}",
            escape_toml(name),
            escape_toml(uuid),
            escape_toml(f)
        ),
        _ => format!(
            "{{ name = \"{}\", uuid = \"{}\" }}",
            escape_toml(name),
            escape_toml(uuid)
        ),
    }
}

fn format_password_user(name: &str, password: &str) -> String {
    format!(
        "{{ name = \"{}\", password = \"{}\" }}",
        escape_toml(name),
        escape_toml(password)
    )
}

fn format_auth_user(username: &str, password: &str) -> String {
    format!(
        "{{ username = \"{}\", password = \"{}\" }}",
        escape_toml(username),
        escape_toml(password)
    )
}

fn format_tuic_user(name: &str, uuid: &str, password: &str) -> String {
    format!(
        "{{ name = \"{}\", uuid = \"{}\", password = \"{}\" }}",
        escape_toml(name),
        escape_toml(uuid),
        escape_toml(password)
    )
}

fn write_tls_section(out: &mut String, tls: &Value, force_tls: bool, is_grpc: bool) {
    let sec = json_str(tls, "security").unwrap_or("");
    let enabled = force_tls
        || tls
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(!sec.is_empty() && sec != "none");
    if !enabled || (!force_tls && sec == "none") {
        return;
    }

    let is_reality = sec == "reality" || (!force_tls && json_str(tls, "private_key").is_some());
    let server_names = parse_csv_or_array(tls, "server_names", "server_name");

    let _ = writeln!(out, "[inbounds.tls]");
    let _ = writeln!(out, "enabled = true");
    if let Some(first_sni) = server_names.first() {
        let _ = writeln!(out, "server_name = \"{}\"", escape_toml(first_sni));
    }

    if is_reality {
        let dest = json_str(tls, "dest").unwrap_or("www.cloudflare.com:443");
        let (handshake_server, handshake_port) = split_host_port(dest, 443);
        let private_key = json_str(tls, "private_key").unwrap_or("");
        let short_ids: Vec<String> = parse_csv_or_array(tls, "short_ids", "short_id")
            .into_iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .collect();
        let _ = writeln!(out, "[inbounds.tls.reality]");
        let _ = writeln!(out, "enabled = true");
        let _ = writeln!(
            out,
            "handshake_server = \"{}\"",
            escape_toml(&handshake_server)
        );
        let _ = writeln!(out, "handshake_port = {handshake_port}");
        let _ = writeln!(out, "private_key = \"{}\"", escape_toml(private_key));
        if short_ids.is_empty() {
            let _ = writeln!(out, "short_ids = [\"\"]");
        } else {
            let quoted: Vec<String> = short_ids
                .iter()
                .map(|s| format!("\"{}\"", escape_toml(s)))
                .collect();
            let _ = writeln!(out, "short_ids = [{}]", quoted.join(", "));
        }
        let effective_sni: Vec<String> = if server_names.is_empty() {
            vec![handshake_server]
        } else {
            server_names
        };
        let quoted: Vec<String> = effective_sni
            .iter()
            .map(|s| format!("\"{}\"", escape_toml(s)))
            .collect();
        let _ = writeln!(out, "server_names = [{}]", quoted.join(", "));
    } else {
        if let Some(cert) = json_str(tls, "certificate_path") {
            let _ = writeln!(out, "certificate_path = \"{}\"", escape_toml(cert));
        }
        if let Some(key) = json_str(tls, "key_path") {
            let _ = writeln!(out, "key_path = \"{}\"", escape_toml(key));
        }
        let mut alpn = parse_csv_or_array(tls, "alpn", "alpn");
        if is_grpc && !alpn.iter().any(|a| a.eq_ignore_ascii_case("h2")) {
            alpn.insert(0, "h2".to_owned());
        }
        if !alpn.is_empty() {
            let quoted: Vec<String> = alpn
                .iter()
                .map(|a| format!("\"{}\"", escape_toml(a)))
                .collect();
            let _ = writeln!(out, "alpn = [{}]", quoted.join(", "));
        }
    }
}

#[allow(clippy::too_many_lines)]
fn write_transport_section(out: &mut String, tr: &Value) {
    let raw_type = json_str(tr, "type").unwrap_or("tcp").to_ascii_lowercase();
    match raw_type.as_str() {
        "tcp-http" | "tcp_http" => {
            let _ = writeln!(out, "[inbounds.transport]");
            let _ = writeln!(out, "type = \"tcp-http\"");
            if let Some(path) = json_str(tr, "path") {
                let _ = writeln!(out, "path = \"{}\"", escape_toml(path));
            }
            if let Some(h) = json_str(tr, "host") {
                let _ = writeln!(out, "host = \"{}\"", escape_toml(h));
            }
        }
        "ws" => {
            let _ = writeln!(out, "[inbounds.transport]");
            let _ = writeln!(out, "type = \"ws\"");
            let path = json_str(tr, "path").unwrap_or("/");
            let _ = writeln!(out, "path = \"{}\"", escape_toml(path));
            if let Some(h) = json_str(tr, "host") {
                let _ = writeln!(out, "host = \"{}\"", escape_toml(h));
            }
            if let Some(edh) = json_str(tr, "early_data_header") {
                let _ = writeln!(out, "early_data_header = \"{}\"", escape_toml(edh));
            }
            if let Some(med) = tr.get("max_early_data").and_then(Value::as_u64) {
                let _ = writeln!(out, "max_early_data = {med}");
            }
        }
        "grpc" => {
            let _ = writeln!(out, "[inbounds.transport]");
            let _ = writeln!(out, "type = \"grpc\"");
            let raw_svc = json_str(tr, "service_name").unwrap_or("grpc").trim_start_matches('/');
            let svc = if raw_svc.is_empty() { "grpc" } else { raw_svc };
            let _ = writeln!(out, "service_name = \"{}\"", escape_toml(svc));
        }
        "http-upgrade" | "httpupgrade" => {
            let _ = writeln!(out, "[inbounds.transport]");
            let _ = writeln!(out, "type = \"http-upgrade\"");
            let path = json_str(tr, "path").unwrap_or("/");
            let _ = writeln!(out, "path = \"{}\"", escape_toml(path));
            if let Some(h) = json_str(tr, "host") {
                let _ = writeln!(out, "host = \"{}\"", escape_toml(h));
            }
        }
        "xhttp" | "splithttp" => {
            let _ = writeln!(out, "[inbounds.transport]");
            let _ = writeln!(out, "type = \"xhttp\"");
            let path = json_str(tr, "path").unwrap_or("/");
            let _ = writeln!(out, "path = \"{}\"", escape_toml(path));
            if let Some(h) = json_str(tr, "host") {
                let _ = writeln!(out, "host = \"{}\"", escape_toml(h));
            }
            if let Some(m) = json_str(tr, "mode") {
                let _ = writeln!(out, "mode = \"{}\"", escape_toml(m));
            }
            if let Some(max_post) = tr.get("sc_max_each_post_bytes").and_then(Value::as_u64) {
                let _ = writeln!(out, "sc_max_each_post_bytes = {max_post}");
            }
            if let Some(xmux) = tr.get("xmux").and_then(Value::as_object)
                && !xmux.is_empty()
            {
                let _ = writeln!(out, "[inbounds.transport.xmux]");
                append_map_kv(out, xmux);
            }
        }
        "mkcp" | "kcp" => {
            let _ = writeln!(out, "[inbounds.transport]");
            let _ = writeln!(out, "type = \"mkcp\"");
            if let Some(mtu) = tr.get("mtu").and_then(Value::as_u64) {
                let _ = writeln!(out, "mtu = {mtu}");
            }
            if let Some(tti) = tr.get("tti_ms").and_then(Value::as_u64) {
                let _ = writeln!(out, "tti_ms = {tti}");
            }
            if let Some(up) = tr.get("uplink_capacity_mbps").and_then(Value::as_u64) {
                let _ = writeln!(out, "uplink_capacity_mbps = {up}");
            }
            if let Some(down) = tr.get("downlink_capacity_mbps").and_then(Value::as_u64) {
                let _ = writeln!(out, "downlink_capacity_mbps = {down}");
            }
            if tr.get("congestion").and_then(Value::as_bool).unwrap_or(false) {
                let _ = writeln!(out, "congestion = true");
            }
            if let Some(seed) = json_str(tr, "seed") {
                let _ = writeln!(out, "seed = \"{}\"", escape_toml(seed));
            }
        }
        "meek" => {
            let _ = writeln!(out, "[inbounds.transport]");
            let _ = writeln!(out, "type = \"meek\"");
            if let Some(url) = json_str(tr, "url") {
                let _ = writeln!(out, "url = \"{}\"", escape_toml(url));
            }
            if let Some(h) = json_str(tr, "host") {
                let _ = writeln!(out, "host = \"{}\"", escape_toml(h));
            }
            if let Some(p) = json_str(tr, "path") {
                let _ = writeln!(out, "path = \"{}\"", escape_toml(p));
            }
        }
        _ => {}
    }
}

pub fn split_host_port(raw: &str, default_port: u16) -> (String, u16) {
    let trimmed = raw.trim();
    if let Some((h, p)) = trimmed.rsplit_once(':')
        && let Ok(port) = p.parse::<u16>()
    {
        return (h.trim_matches(['[', ']']).to_owned(), port);
    }
    (trimmed.to_owned(), default_port)
}

pub fn parse_csv_or_array(val: &Value, array_key: &str, single_key: &str) -> Vec<String> {
    if let Some(arr) = val.get(array_key).and_then(Value::as_array) {
        let items: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        if !items.is_empty() {
            return items;
        }
    }
    if let Some(raw) = val
        .get(array_key)
        .and_then(Value::as_str)
        .or_else(|| val.get(single_key).and_then(Value::as_str))
    {
        return raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();
    }
    Vec::new()
}

pub fn json_str<'a>(val: &'a Value, key: &str) -> Option<&'a str> {
    val.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

pub fn escape_toml(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn append_json_kv(out: &mut String, raw: &str) {
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) {
        append_map_kv(out, &map);
    }
}

fn append_map_kv(out: &mut String, map: &serde_json::Map<String, Value>) {
    for (k, v) in map {
        match v {
            Value::String(s) if !s.is_empty() => {
                let _ = writeln!(out, "{k} = \"{}\"", escape_toml(s));
            }
            Value::Number(n) => {
                let _ = writeln!(out, "{k} = {n}");
            }
            Value::Bool(b) => {
                let _ = writeln!(out, "{k} = {b}");
            }
            Value::Array(arr) if !arr.is_empty() => {
                let items: Vec<String> = arr
                    .iter()
                    .filter_map(|x| match x {
                        Value::String(s) => Some(format!("\"{}\"", escape_toml(s))),
                        Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    })
                    .collect();
                if !items.is_empty() {
                    let _ = writeln!(out, "{k} = [{}]", items.join(", "));
                }
            }
            _ => {}
        }
    }
}

struct DnsTunnelBackends {
    /// Internal Shadowsocks backends to synthesize, keyed by `(listen_ip, port)` -> `(method, password)`.
    ss_inbounds: BTreeMap<(String, u16), (String, String)>,
    /// Scoped route allow-rules for DNS tunnel inbounds targeting loopback/private `target_addr`,
    /// keyed by CIDR (`"127.0.0.34/32"`) -> set of DNS tunnel inbound tags.
    target_route_allows: BTreeMap<String, BTreeSet<String>>,
}

fn is_loopback_or_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

fn collect_dns_tunnel_backends(inbounds: &[InboundRecord]) -> DnsTunnelBackends {
    let mut ss_inbounds: BTreeMap<(String, u16), (String, String)> = BTreeMap::new();
    let mut target_route_allows: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for ib in inbounds.iter().filter(|i| i.is_enabled) {
        if normalize_zurvan_protocol(&ib.protocol) != "dns-tunnel" {
            continue;
        }
        let settings: Value = serde_json::from_str(&ib.settings_json).unwrap_or(Value::Null);
        let Some(raw_ta) = json_str(&settings, "target_addr") else {
            continue;
        };
        let default_port = settings
            .get("ss_port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(443);
        let (host, port) = split_host_port(raw_ta, default_port);
        if host.is_empty() || port == 0 {
            continue;
        }

        if let Ok(ip) = host.parse::<IpAddr>()
            && is_loopback_or_private_ip(ip)
        {
            let cidr = match ip {
                IpAddr::V4(v4) => format!("{v4}/32"),
                IpAddr::V6(v6) => format!("{v6}/128"),
            };
            target_route_allows
                .entry(cidr)
                .or_default()
                .insert(ib.tag.clone());
        }

        let backend = json_str(&settings, "backend").unwrap_or("");
        if !backend.eq_ignore_ascii_case("shadowsocks") && !backend.eq_ignore_ascii_case("ss") {
            continue;
        }
        let Some(password) = json_str(&settings, "ss_password") else {
            continue;
        };
        let method = json_str(&settings, "ss_method").unwrap_or("aes-256-gcm");

        // Skip synthesizing if an explicit enabled inbound already binds this address and port.
        let already_bound = inbounds.iter().any(|other| {
            if !other.is_enabled || other.port != port {
                return false;
            }
            let other_listen = other.listen.trim();
            other_listen.is_empty()
                || other_listen == "0.0.0.0"
                || other_listen == "::"
                || other_listen.eq_ignore_ascii_case(&host)
        });
        if !already_bound {
            ss_inbounds
                .entry((host, port))
                .or_insert_with(|| (method.to_owned(), password.to_owned()));
        }
    }

    DnsTunnelBackends {
        ss_inbounds,
        target_route_allows,
    }
}

fn write_synthesized_dns_ss_backends(out: &mut String, backends: &DnsTunnelBackends) {
    for ((host, port), (method, password)) in &backends.ss_inbounds {
        let safe_host: String = host
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let _ = writeln!(out, "\n[[inbounds]]");
        let _ = writeln!(out, "tag = \"didvan-dns-ss-{safe_host}-{port}\"");
        let _ = writeln!(out, "type = \"shadowsocks\"");
        let _ = writeln!(out, "listen = \"{}\"", escape_toml(host));
        let _ = writeln!(out, "listen_port = {port}");
        let _ = writeln!(out, "sniff = true");
        let _ = writeln!(out, "sniff_override_destination = true");
        let _ = writeln!(out, "method = \"{}\"", escape_toml(method));
        let _ = writeln!(out, "password = \"{}\"", escape_toml(password));
    }
}

fn write_dns_tunnel_target_route_rules(out: &mut String, backends: &DnsTunnelBackends) {
    for (cidr, inbound_tags) in &backends.target_route_allows {
        if inbound_tags.is_empty() {
            continue;
        }
        let tags: Vec<String> = inbound_tags
            .iter()
            .map(|t| format!("\"{}\"", escape_toml(t)))
            .collect();
        let _ = writeln!(out, "\n[[route.rules]]");
        let _ = writeln!(out, "inbound = [{}]", tags.join(", "));
        let _ = writeln!(out, "ip_cidr = [\"{}\"]", escape_toml(cidr));
        let _ = writeln!(out, "outbound = \"direct\"");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn sample_inbound(tag: &str, protocol: &str, listen: &str, port: u16, settings_json: &str) -> InboundRecord {
        let now = Utc::now();
        InboundRecord {
            id: Uuid::new_v4(),
            node_id: Uuid::nil(),
            tag: tag.to_owned(),
            remark: tag.to_owned(),
            protocol: protocol.to_owned(),
            listen: listen.to_owned(),
            port,
            settings_json: settings_json.to_owned(),
            tls_json: "{}".to_owned(),
            transport_json: "{}".to_owned(),
            sniff_enabled: true,
            sniff_override_destination: false,
            sniff_protocols_json: "[\"http\",\"tls\"]".to_owned(),
            sockopt_json: "{}".to_owned(),
            finalmask_json: "{}".to_owned(),
            fallbacks_json: "[]".to_owned(),
            share_address_strategy: "panel_host".to_owned(),
            share_host_override: None,
            sub_sort_order: 0,
            traffic_limit_bytes: 0,
            traffic_used_bytes: 0,
            traffic_reset_strategy: "never".to_owned(),
            expire_at: None,
            is_enabled: true,
            allow_all_users: false,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn synthesizes_dns_tunnel_ss_backend_and_route_allow_before_private_block() {
        let settings = r#"{"dns_protocol":"dnstt","domain":"t.example.com","target_addr":"127.0.0.34:443","backend":"shadowsocks","ss_method":"aes-256-gcm","ss_password":"secret-pass","ss_port":443}"#;
        let ib1 = sample_inbound("dns-tunnel-dnstt", "dnstt", "104.234.138.22", 25301, settings);
        let ib2 = sample_inbound("dns-tunnel-vaydns", "vaydns", "163.5.214.38", 25302, settings);

        let block_private = RoutingRuleRecord {
            id: Uuid::new_v4(),
            node_id: Uuid::nil(),
            priority: 10,
            name: "Block private destinations".to_owned(),
            match_json: r#"{"ip_cidr":["127.0.0.0/8"]}"#.to_owned(),
            outbound_tag: "block".to_owned(),
            is_enabled: true,
            created_at: Utc::now(),
        };

        let toml = synthesize_zurvan_toml(
            &[ib1, ib2],
            &[],
            &[block_private],
            &[],
            &default_split_dns(),
            &[],
            &[],
            "http://127.0.0.1:9090",
            None,
        );

        // Deduplicated single SS backend inbound
        assert_eq!(toml.matches("tag = \"didvan-dns-ss-127-0-0-34-443\"").count(), 1);
        assert!(toml.contains("type = \"shadowsocks\""));
        assert!(toml.contains("listen = \"127.0.0.34\""));
        assert!(toml.contains("listen_port = 443"));
        assert!(toml.contains("method = \"aes-256-gcm\""));
        assert!(toml.contains("password = \"secret-pass\""));

        // Scoped allow rule emitted BEFORE block-private rule
        let allow_pos = toml
            .find("ip_cidr = [\"127.0.0.34/32\"]")
            .expect("missing 127.0.0.34/32 allow rule");
        let block_pos = toml
            .find("ip_cidr = [\"127.0.0.0/8\"]")
            .expect("missing block private rule");
        assert!(allow_pos < block_pos, "allow rule must precede private block rule");
        assert!(toml.contains("inbound = [\"dns-tunnel-dnstt\", \"dns-tunnel-vaydns\"]"));
    }

    #[test]
    fn skips_synthesizing_ss_backend_when_explicit_inbound_exists() {
        let settings = r#"{"dns_protocol":"dnstt","domain":"t.example.com","target_addr":"127.0.0.34:443","backend":"shadowsocks","ss_method":"aes-256-gcm","ss_password":"secret-pass","ss_port":443}"#;
        let ib1 = sample_inbound("dns-tunnel-dnstt", "dnstt", "104.234.138.22", 25301, settings);
        let explicit_ss = sample_inbound(
            "custom-ss",
            "shadowsocks",
            "127.0.0.34",
            443,
            r#"{"method":"aes-256-gcm","password":"secret-pass"}"#,
        );

        let toml = synthesize_zurvan_toml(
            &[ib1, explicit_ss],
            &[],
            &[],
            &[],
            &default_split_dns(),
            &[],
            &[],
            "http://127.0.0.1:9090",
            None,
        );

        assert!(!toml.contains("didvan-dns-ss-127-0-0-34-443"));
        assert!(toml.contains("tag = \"custom-ss\""));
        assert!(toml.contains("ip_cidr = [\"127.0.0.34/32\"]"));
    }
}
