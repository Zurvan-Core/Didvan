use std::net::IpAddr;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use didvan_shared::{AdminRole, NodeRecord};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use uuid::Uuid;

use crate::auth::AuthContext;
use crate::error::ApiError;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
pub struct SmartTunnelRecord {
    pub id: String,
    pub name: String,
    pub source_node_id: String,
    pub source_node_name: String,
    pub target_node_id: String,
    pub target_node_name: String,
    pub method: String,
    pub listen_port: u16,
    pub target_port: u16,
    pub transport: String,
    pub status: String,
    pub latency_ms: Option<i64>,
    pub last_error: Option<String>,
    pub diagnostic_hint: Option<String>,
    pub config_preview: String,
    pub last_tested_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateSmartTunnelRequest {
    pub name: Option<String>,
    pub source_node_id: Uuid,
    pub target_node_id: Uuid,
    pub method: String,
    pub listen_port: u16,
    pub target_port: u16,
    #[serde(default = "default_tcp")]
    pub transport: String,
}

fn default_tcp() -> String {
    "tcp".to_owned()
}

fn extract_node_ip(node: &NodeRecord) -> String {
    let addr = node.address.trim();
    if !addr.is_empty() && addr != "127.0.0.1" && addr != "localhost" && addr != "::1" {
        return addr.to_owned();
    }
    if let Ok(tags) = serde_json::from_str::<Vec<String>>(&node.tags_json) {
        for tag in tags {
            if let Ok(ip) = tag.trim().parse::<IpAddr>() {
                if !ip.is_loopback() {
                    return ip.to_string();
                }
            }
        }
    }
    addr.to_owned()
}

fn build_tunnel_config(
    method: &str,
    src_ip: &str,
    dst_ip: &str,
    listen_port: u16,
    target_port: u16,
    transport: &str,
) -> String {
    match method {
        "backhaul" => format!(
            "# Source ({src_ip}) server.toml:\n[server]\nbind_addr = \"0.0.0.0:{listen_port}\"\ntransport = \"{transport}\"\ntoken = \"change-me\"\nports = [\"{listen_port}={target_port}\"]\n\n# Destination ({dst_ip}) client.toml:\n[client]\nremote_addr = \"{src_ip}:{listen_port}\"\ntransport = \"{transport}\"\ntoken = \"change-me\""
        ),
        "rathole" => format!(
            "# Source ({src_ip}) server.toml:\n[server]\nbind_addr = \"0.0.0.0:{listen_port}\"\n[server.services.didvan]\ntoken = \"change-me\"\nbind_addr = \"0.0.0.0:{target_port}\"\n\n# Destination ({dst_ip}) client.toml:\n[client]\nremote_addr = \"{src_ip}:{listen_port}\"\n[client.services.didvan]\ntoken = \"change-me\"\nlocal_addr = \"127.0.0.1:{target_port}\""
        ),
        "gost" => format!(
            "# Run on Source ({src_ip}):\ngost -L {transport}://:{listen_port}/{dst_ip}:{target_port}"
        ),
        "ssh_reverse" => format!(
            "# Run on Source ({src_ip}):\nssh -NT -o ExitOnForwardFailure=yes -o ServerAliveInterval=15 -L 0.0.0.0:{listen_port}:127.0.0.1:{target_port} root@{dst_ip}"
        ),
        "wireguard" => format!(
            "# WireGuard Mesh ({src_ip} <-> {dst_ip})\n# Interface wg-didvan, ListenPort={listen_port}, Peer Endpoint={dst_ip}:{listen_port}\n# PostUp: iptables -t nat -A PREROUTING -p tcp --dport {target_port} -j DNAT --to-destination 10.66.0.2:{target_port}"
        ),
        "haproxy" => format!(
            "# HAProxy /etc/haproxy/haproxy.cfg on Source ({src_ip}):\nfrontend ft_didvan_{listen_port}\n  bind *:{listen_port}\n  mode tcp\n  default_backend bk_didvan_{target_port}\nbackend bk_didvan_{target_port}\n  mode tcp\n  server dst {dst_ip}:{target_port} check"
        ),
        "backpack" => format!(
            "# BackPack (https://github.com/AminMGMT/BackPack)\n# 1. Install on BOTH Source ({src_ip}) and Destination ({dst_ip}):\nbash <(curl -fsSL https://raw.githubusercontent.com/AminMGMT/BackPack/main/install.sh)\n\n# 2. Source / Entry ({src_ip}):\nsudo backpack\n#   -> 1. Setup Iran -> Reverse -> Transport: {transport}\n#   -> Iran IP: {src_ip} | Tunnel Port: {listen_port} | Forwarded Ports: {listen_port}={target_port}\n#   -> Copy the generated backpack:// setup link\n\n# 3. Destination / Exit ({dst_ip}):\nsudo backpack\n#   -> 2. Setup Kharej -> Paste the backpack:// setup link\n#   -> Allow port {listen_port} ({transport}) in firewall on both servers"
        ),
        "wattunnel" => format!(
            "# WatTunnel (https://github.com/JohnWatsoon/WatTunnel)\n# 1. Install on BOTH Destination ({dst_ip}) and Source ({src_ip}):\nbash <(curl -fsSL https://raw.githubusercontent.com/JohnWatsoon/WatTunnel/main/install.sh)\n\n# 2. Destination / Exit ({dst_ip}) first:\n#   Run installer -> 1. Exit server -> copy pairing token\n\n# 3. Source / Entry ({src_ip}):\n#   Run installer -> 2. Entry server -> paste Exit token\n#   Open wattun (or Web panel) -> New tunnel:\n#   Forward rule: {listen_port}:{target_port} | Carrier: {transport}\n#   Note: supports icmp, udp, udp-dns, udp-hop, tcp, tls, ws, wss, h2, grpc"
        ),
        "ctunnel" => format!(
            "# C-Tunnel (https://github.com/CIAUB/C-TUNNEL)\n# 1. Install on BOTH Source ({src_ip}) and Destination ({dst_ip}):\ncurl -fsSLo install.sh https://raw.githubusercontent.com/CIAUB/C-TUNNEL/main/install.sh && sudo bash install.sh && sudo ctunnel\n\n# 2. Source / Iran ({src_ip}):\n#   Open sudo ctunnel -> Setup Iran\n#   Method / Transport: {transport} | Peer IP: {dst_ip} | Forward: {listen_port}:{target_port}\n#   Gaming modes: game-udp (DSCP EF), game-fec (0-RTT XOR-FEC), game-dup, game-kcp (5ms L4)\n#   Stealth modes: faketcp, icmp, stealth-tcp, stealth-ws | L4: tcp, tcpmux, ws, wss, udp, udpmux\n#   Copy the setup link\n\n# 3. Destination / Kharej ({dst_ip}):\n#   Open sudo ctunnel -> Setup Kharej -> Paste setup link\n#   Allow UDP 7719 if enabling alternate-IP failover agent\n#   Verify: sudo ctunnel status"
        ),
        _ => format!("Tunnel {method}: {src_ip}:{listen_port} -> {dst_ip}:{target_port} ({transport})"),
    }
}

async fn probe_tunnel(
    src: &NodeRecord,
    dst: &NodeRecord,
    method: &str,
    listen_port: u16,
    target_port: u16,
) -> (String, Option<i64>, Option<String>, Option<String>) {
    let dst_ip = extract_node_ip(dst);
    let src_ip = extract_node_ip(src);

    if dst_ip.is_empty() {
        return (
            "error".to_owned(),
            None,
            Some("Destination node has no reachable IP address".to_owned()),
            Some("آی‌پی عمومی نود مقصد تنظیم نشده است. از دکمه ویرایش نود، آی‌پی واقعی سرور مقصد را وارد کنید و مجدد تلاش کنید.".to_owned()),
        );
    }

    // 1. Check destination target_port reachability & measure RTT
    let dst_addr = format!("{dst_ip}:{target_port}");
    let start = Instant::now();
    let dst_probe = tokio::time::timeout(Duration::from_secs(4), TcpStream::connect(&dst_addr)).await;

    match dst_probe {
        Ok(Ok(_stream)) => {
            let rtt = start.elapsed().as_millis() as i64;
            // 2. Also check source node listen_port reachability (if non-loopback or local)
            let src_check_host = if src.is_local {
                "127.0.0.1".to_owned()
            } else {
                src_ip.clone()
            };
            let src_addr = format!("{src_check_host}:{listen_port}");
            let src_probe =
                tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(&src_addr)).await;
            match src_probe {
                Ok(Ok(_)) => (
                    "active".to_owned(),
                    Some(rtt),
                    None,
                    None,
                ),
                _ => (
                    "degraded".to_owned(),
                    Some(rtt),
                    Some(format!(
                        "Destination {dst_addr} is reachable ({rtt} ms), but source tunnel port {src_addr} is not listening yet"
                    )),
                    Some(format!(
                        "سرور مقصد ({dst_addr}) با پینگ {rtt}ms در دسترس است، اما سرویس تانل ({method}) هنوز روی پورت {listen_port} نود مبدا فعال نشده است. دستور/کانفیگ آماده زیر را روی نود مبدا و مقصد اجرا کرده و دکمه «تلاش مجدد» را بزنید. اگر ترنسپورت UDP یا ICMP است، دسترسی آن را در فایروال بررسی کنید."
                    )),
                ),
            }
        }
        Ok(Err(e)) => (
            "error".to_owned(),
            None,
            Some(format!("TCP connect to {dst_addr} failed: {e}")),
            Some(format!(
                "اتصال به پورت {target_port} روی سرور مقصد ({dst_ip}) برقرار نشد ({e}). فایروال (ufw/iptables) سرور مقصد را بررسی کنید که پورت {target_port} باز باشد و اینباند/سرویس روی آن گوش دهد، سپس «تلاش مجدد» را بزنید."
            )),
        ),
        Err(_) => (
            "error".to_owned(),
            None,
            Some(format!("Connection to {dst_addr} timed out after 4s")),
            Some(format!(
                "اتصال به {dst_addr} پس از 4 ثانیه Timeout شد. احتمالاً فایروال سرور مقصد پورت {target_port} را بسته یا مسیر شبکه بین دو سرور مسدود است. پس از بررسی فایروال، دکمه «تلاش مجدد» را بزنید."
            )),
        ),
    }
}

pub async fn list_tunnels(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<Vec<SmartTunnelRecord>>, ApiError> {
    let nodes = state.db.list_nodes().await?;
    let rows = state.db.list_smart_tunnels_raw().await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let src_name = nodes
            .iter()
            .find(|n| n.id.to_string() == r.2)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| r.2.clone());
        let dst_name = nodes
            .iter()
            .find(|n| n.id.to_string() == r.3)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| r.3.clone());
        out.push(SmartTunnelRecord {
            id: r.0,
            name: r.1,
            source_node_id: r.2,
            source_node_name: src_name,
            target_node_id: r.3,
            target_node_name: dst_name,
            method: r.4,
            listen_port: r.5 as u16,
            target_port: r.6 as u16,
            transport: r.7,
            status: r.8,
            latency_ms: r.9,
            last_error: r.10,
            diagnostic_hint: r.11,
            config_preview: r.12,
            last_tested_at: r.13,
            created_at: r.14,
            updated_at: r.15,
        });
    }
    Ok(Json(out))
}

pub async fn create_tunnel(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateSmartTunnelRequest>,
) -> Result<(StatusCode, Json<SmartTunnelRecord>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.source_node_id == req.target_node_id {
        return Err(ApiError::BadRequest(
            "Source and destination nodes must be different".to_owned(),
        ));
    }
    let method = match req.method.as_str() {
        "backhaul" | "rathole" | "gost" | "ssh_reverse" | "wireguard" | "haproxy" | "backpack" | "wattunnel" | "ctunnel" => {
            req.method.as_str()
        }
        _ => return Err(ApiError::BadRequest("Unsupported tunnel method".to_owned())),
    };

    let nodes = state.db.list_nodes().await?;
    let src = nodes
        .iter()
        .find(|n| n.id == req.source_node_id)
        .ok_or_else(|| ApiError::NotFound("Source node not found".to_owned()))?;
    let dst = nodes
        .iter()
        .find(|n| n.id == req.target_node_id)
        .ok_or_else(|| ApiError::NotFound("Target node not found".to_owned()))?;

    let name = req
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("{} → {} ({method})", src.name, dst.name));

    let src_ip = extract_node_ip(src);
    let dst_ip = extract_node_ip(dst);
    let cfg = build_tunnel_config(
        method,
        &src_ip,
        &dst_ip,
        req.listen_port,
        req.target_port,
        &req.transport,
    );
    let (status, latency_ms, last_error, diagnostic_hint) =
        probe_tunnel(src, dst, method, req.listen_port, req.target_port).await;

    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    state
        .db
        .insert_smart_tunnel(
            &id,
            &name,
            &req.source_node_id.to_string(),
            &req.target_node_id.to_string(),
            method,
            i32::from(req.listen_port),
            i32::from(req.target_port),
            &req.transport,
            &status,
            latency_ms,
            last_error.as_deref(),
            diagnostic_hint.as_deref(),
            &cfg,
            &now,
        )
        .await?;

    Ok((
        StatusCode::CREATED,
        Json(SmartTunnelRecord {
            id,
            name,
            source_node_id: src.id.to_string(),
            source_node_name: src.name.clone(),
            target_node_id: dst.id.to_string(),
            target_node_name: dst.name.clone(),
            method: method.to_owned(),
            listen_port: req.listen_port,
            target_port: req.target_port,
            transport: req.transport,
            status,
            latency_ms,
            last_error,
            diagnostic_hint,
            config_preview: cfg,
            last_tested_at: Some(now.clone()),
            created_at: now.clone(),
            updated_at: now,
        }),
    ))
}

pub async fn retry_tunnel(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> Result<Json<SmartTunnelRecord>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let rows = state.db.list_smart_tunnels_raw().await?;
    let row = rows
        .into_iter()
        .find(|r| r.0 == id)
        .ok_or_else(|| ApiError::NotFound("Tunnel not found".to_owned()))?;
    let nodes = state.db.list_nodes().await?;
    let src = nodes
        .iter()
        .find(|n| n.id.to_string() == row.2)
        .ok_or_else(|| ApiError::NotFound("Source node not found".to_owned()))?;
    let dst = nodes
        .iter()
        .find(|n| n.id.to_string() == row.3)
        .ok_or_else(|| ApiError::NotFound("Target node not found".to_owned()))?;

    let (status, latency_ms, last_error, diagnostic_hint) =
        probe_tunnel(src, dst, &row.4, row.5 as u16, row.6 as u16).await;
    let now = Utc::now().to_rfc3339();
    state
        .db
        .update_smart_tunnel_status(
            &id,
            &status,
            latency_ms,
            last_error.as_deref(),
            diagnostic_hint.as_deref(),
            &now,
        )
        .await?;

    Ok(Json(SmartTunnelRecord {
        id: row.0,
        name: row.1,
        source_node_id: row.2,
        source_node_name: src.name.clone(),
        target_node_id: row.3,
        target_node_name: dst.name.clone(),
        method: row.4,
        listen_port: row.5 as u16,
        target_port: row.6 as u16,
        transport: row.7,
        status,
        latency_ms,
        last_error,
        diagnostic_hint,
        config_preview: row.12,
        last_tested_at: Some(now.clone()),
        created_at: row.14,
        updated_at: now,
    }))
}

pub async fn delete_tunnel(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    state.db.delete_smart_tunnel(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}
