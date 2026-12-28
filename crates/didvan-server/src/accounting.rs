use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use didvan_db::{Database, SecretVault};
use didvan_shared::{AlertSeverity, WsServerEvent};
use didvan_zurvan::ZurvanBridge;
use serde_json::Value;

use crate::telemetry::EventBus;

fn alert_cooldowns() -> &'static DashMap<String, Instant> {
    static MAP: OnceLock<DashMap<String, Instant>> = OnceLock::new();
    MAP.get_or_init(DashMap::new)
}

fn dispatch_dedup() -> &'static DashMap<String, Instant> {
    static MAP: OnceLock<DashMap<String, Instant>> = OnceLock::new();
    MAP.get_or_init(DashMap::new)
}

pub fn publish_alert_with_cooldown(
    events: &EventBus,
    cooldown_key: &str,
    cooldown: Duration,
    severity: AlertSeverity,
    title: impl Into<String>,
    message: impl Into<String>,
) -> bool {
    let now = Instant::now();
    let map = alert_cooldowns();
    if let Some(last) = map.get(cooldown_key)
        && now.duration_since(*last) < cooldown
    {
        return false;
    }
    map.insert(cooldown_key.to_owned(), now);
    events.publish_alert(severity, title, message);
    true
}

pub fn clear_alert_cooldown(cooldown_key: &str) {
    alert_cooldowns().remove(cooldown_key);
}

fn canonical_event_slug(title: &str) -> Option<&'static str> {
    match title {
        "Node Offline" => Some("node_offline"),
        "Node Quota Warning" => Some("node_quota"),
        "User Expired" => Some("user_expired"),
        "User Quota Exhausted" => Some("user_limited"),
        "Repeated Failed Admin Logins" => Some("admin_login_failed"),
        _ => None,
    }
}

pub async fn check_node_quota_alerts(db: &Database, events: &EventBus) {
    let Ok(controls) = db.controls().await else {
        return;
    };
    let Ok(nodes) = db.list_nodes().await else {
        return;
    };
    let names: HashMap<uuid::Uuid, String> = nodes.into_iter().map(|n| (n.id, n.name)).collect();
    for ctrl in controls {
        let key = format!("node_quota:{}", ctrl.id);
        if ctrl.cap <= 0 {
            clear_alert_cooldown(&key);
            continue;
        }
        let used = u128::try_from(ctrl.used.max(0)).unwrap_or(0);
        let cap = u128::try_from(ctrl.cap).unwrap_or(1);
        if used.saturating_mul(100) >= cap.saturating_mul(90) {
            let pct = used.saturating_mul(100) / cap;
            let node_name = names.get(&ctrl.id).map_or("unknown", String::as_str);
            publish_alert_with_cooldown(
                events,
                &key,
                Duration::from_secs(3600),
                AlertSeverity::Warning,
                "Node Quota Warning",
                format!("Edge node '{node_name}' has consumed {pct}% of its traffic quota"),
            );
        } else {
            clear_alert_cooldown(&key);
        }
    }
}

pub fn spawn_notification_dispatcher(
    db: Database,
    vault: std::sync::Arc<SecretVault>,
    events: EventBus,
) {
    tokio::spawn(async move {
        let mut rx = events.subscribe();
        loop {
            match rx.recv().await {
                Ok(WsServerEvent::Alert(alert)) => {
                    let Ok(channels) = db.list_enabled_notification_channels_with_secrets().await
                    else {
                        continue;
                    };
                    let severity_str = match alert.severity {
                        AlertSeverity::Info => "info",
                        AlertSeverity::Warning => "warning",
                        AlertSeverity::Critical => "critical",
                    };
                    let title_lower = alert.title.to_ascii_lowercase();
                    let slug = canonical_event_slug(&alert.title);
                    for (ch_type, cfg_enc, events_json) in channels {
                        let filters: Vec<String> = serde_json::from_str(&events_json)
                            .unwrap_or_else(|_| vec!["*".to_owned()]);
                        let matched = filters.iter().any(|f| {
                            let fl = f.trim().to_ascii_lowercase();
                            fl == "*"
                                || fl == severity_str
                                || slug.is_some_and(|s| fl == s)
                                || (!fl.is_empty() && title_lower.contains(&fl))
                        });
                        if !matched {
                            continue;
                        }
                        if let Ok(cfg_json) = vault.decrypt(&cfg_enc) {
                            let cfg_hash =
                                crate::auth::password::sha256_hex(&format!("{ch_type}:{cfg_json}"));
                            let dedup_key = format!("{cfg_hash}:{}:{}", alert.title, alert.message);
                            let now = Instant::now();
                            if let Some(last) = dispatch_dedup().get(&dedup_key)
                                && now.duration_since(*last) < Duration::from_secs(60)
                            {
                                continue;
                            }
                            dispatch_dedup().insert(dedup_key, now);
                            let title = alert.title.clone();
                            let message = alert.message.clone();
                            tokio::spawn(async move {
                                let _ =
                                    dispatch_notification(&ch_type, &cfg_json, &title, &message)
                                        .await;
                            });
                        }
                    }
                }
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn extract_conn_user(conn: &Value) -> Option<&str> {
    conn.get("metadata")
        .and_then(|m| m.get("user"))
        .and_then(Value::as_str)
        .or_else(|| conn.get("user").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn extract_conn_ip(conn: &Value) -> Option<String> {
    let raw = conn
        .get("metadata")
        .and_then(|m| m.get("sourceIP").or_else(|| m.get("source_ip")))
        .and_then(Value::as_str)
        .or_else(|| conn.get("source_ip").and_then(Value::as_str))
        .or_else(|| conn.get("source").and_then(Value::as_str))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(sock) = trimmed.parse::<std::net::SocketAddr>() {
        return Some(sock.ip().to_string());
    }
    Some(trimmed.to_owned())
}

fn extract_conn_id(conn: &Value) -> Option<u64> {
    conn.get("id").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
    })
}

async fn enforce_ip_limits(db: &Database, zurvan: &ZurvanBridge, events: &EventBus) {
    let Ok(envelope) = zurvan.api.list_connections().await else {
        return;
    };
    if envelope.connections.is_empty() {
        return;
    }
    let Ok(users) = db.list_users().await else {
        return;
    };
    let limits: HashMap<String, usize> = users
        .into_iter()
        .filter(|u| u.ip_limit > 0)
        .filter_map(|u| {
            usize::try_from(u.ip_limit)
                .ok()
                .map(|lim| (u.username, lim))
        })
        .collect();
    if limits.is_empty() {
        return;
    }

    let mut seen_ips: HashMap<String, HashSet<String>> = HashMap::new();
    let mut excess_sessions: HashMap<String, Vec<u64>> = HashMap::new();

    for conn in &envelope.connections {
        let Some(username) = extract_conn_user(conn) else {
            continue;
        };
        let Some(&limit) = limits.get(username) else {
            continue;
        };
        let Some(ip) = extract_conn_ip(conn) else {
            continue;
        };
        let entry = seen_ips.entry(username.to_owned()).or_default();
        if entry.contains(&ip) {
            continue;
        }
        if entry.len() < limit {
            entry.insert(ip);
        } else if let Some(sid) = extract_conn_id(conn) {
            excess_sessions
                .entry(username.to_owned())
                .or_default()
                .push(sid);
        }
    }

    for (username, session_ids) in excess_sessions {
        let limit = limits.get(&username).copied().unwrap_or(0);
        let mut killed = 0usize;
        for sid in session_ids {
            if zurvan.api.kill_session(sid).await.is_ok() {
                killed += 1;
            }
        }
        if killed > 0 {
            events.publish_alert(
                AlertSeverity::Warning,
                "IP Limit Exceeded",
                format!(
                    "Terminated {killed} excess session(s) for user '{username}' (concurrent IP limit: {limit})"
                ),
            );
        }
    }
}

#[allow(clippy::too_many_lines)]
pub fn spawn_accounting_task(state: crate::state::AppState) {
    tokio::spawn(async move {
        let db = state.db.clone();
        let zurvan = state.zurvan.clone();
        let events = state.events.clone();
        let online_users_by_node = state.online_users_by_node.clone();
        let mut sync_inbounds = false;
        let mut interval = tokio::time::interval(Duration::from_secs(10));
        loop {
            interval.tick().await;

            if let Ok(health) = zurvan.api.health().await {
                let _ = db
                    .touch_local_node_connections(health.active_connections)
                    .await;
                online_users_by_node.insert(
                    "local".to_owned(),
                    (std::time::Instant::now(), health.online_users),
                );
            }

            {
                let _lock = state.config_lock.lock().await;
                if let Ok(stats) = zurvan.api.snapshot().await {
                    if crate::sync::managed() {
                        let Ok(id) = db.ensure_local_node().await else {
                            continue;
                        };
                        if !stats.durable || db.pin_ledger(id, stats.runtime_id).await.is_err() {
                            tracing::error!("local ledger mismatch");
                            continue;
                        }
                    }
                    match db.apply_snapshot_detailed(None, &stats).await {
                        Ok((disabled, newly_limited)) => {
                            sync_inbounds |= !disabled.is_empty();
                            for username in newly_limited {
                                publish_alert_with_cooldown(
                                    &events,
                                    &format!("user_limited:{username}"),
                                    Duration::from_secs(1800),
                                    AlertSeverity::Warning,
                                    "User Quota Exhausted",
                                    format!(
                                        "User '{username}' reached traffic limit and was marked limited"
                                    ),
                                );
                            }
                            if crate::sync::managed()
                                && let Err(err) = crate::sync::renew_local(
                                    &state,
                                    stats.runtime_id,
                                    stats.applied_lease,
                                )
                                .await
                            {
                                tracing::error!(%err,"lease renewal failed");
                            }
                        }
                        Err(err) => tracing::warn!(%err, "accounting transaction failed"),
                    }
                }
                if let Ok(expired) = db.expire_overdue_inbounds().await {
                    sync_inbounds |= !expired.is_empty();
                }
                match db.run_scheduled_traffic_resets().await {
                    Ok(count) => sync_inbounds |= count > 0,
                    Err(err) => tracing::warn!(%err, "traffic reset failed"),
                }
                match db.expire_overdue_users().await {
                    Ok(expired_users) => {
                        for username in expired_users {
                            publish_alert_with_cooldown(
                                &events,
                                &format!("user_expired:{username}"),
                                Duration::from_secs(1800),
                                AlertSeverity::Info,
                                "User Expired",
                                format!(
                                    "User '{username}' subscription expired and was deactivated"
                                ),
                            );
                        }
                    }
                    Err(err) => tracing::warn!(%err, "expiry processing failed"),
                }
                if let Err(err) = crate::sync::drain_revocations(&state).await {
                    tracing::warn!(%err, "revocation pending, will retry");
                } else {
                    match db.apply_plans().await {
                        Ok(count) => sync_inbounds |= count > 0,
                        Err(err) => tracing::warn!(%err, "queued plan activation failed"),
                    }
                }
            }
            if sync_inbounds {
                match crate::sync::auto_sync_zurvan(&state, None, "Inbound limit or expiry").await {
                    Ok(()) => sync_inbounds = false,
                    Err(err) => tracing::warn!(%err, "inbound update pending"),
                }
            }
            enforce_ip_limits(&db, &zurvan, &events).await;

            if let Ok(purged) = db.purge_expired_firewall_bans().await
                && purged > 0
            {
                let _ = reapply_nftables_silent(&db).await;
                events.publish_alert(
                    AlertSeverity::Info,
                    "Firewall Bans Expired",
                    format!("Purged {purged} expired IP ban(s) and refreshed firewall rules"),
                );
            }

            if let Ok(offline_nodes) = db.mark_stale_nodes_offline(60).await {
                for node_name in offline_nodes {
                    publish_alert_with_cooldown(
                        &events,
                        &format!("node_offline:{node_name}"),
                        Duration::from_secs(600),
                        AlertSeverity::Warning,
                        "Node Offline",
                        format!(
                            "Edge node '{node_name}' missed heartbeats for >60s and was marked offline"
                        ),
                    );
                }
            }
            check_node_quota_alerts(&db, &events).await;
        }
    });
}

async fn reapply_nftables_silent(db: &Database) -> Result<(), ()> {
    use std::fmt::Write;
    let inbounds = db.list_inbounds().await.map_err(|_| ())?;
    let bans = db.list_firewall_bans().await.map_err(|_| ())?;
    let mut script = String::from(
        "table inet didvan_guard {\n  chain input {\n    type filter hook input priority 0; policy accept;\n",
    );
    for ban in &bans {
        let family = if ban.ip_address.contains(':') {
            "ip6"
        } else {
            "ip"
        };
        let _ = writeln!(script, "    {family} saddr {} drop", ban.ip_address.trim());
    }
    for ib in inbounds.iter().filter(|i| i.is_enabled) {
        let l4 = if matches!(
            ib.protocol.as_str(),
            "hysteria2"
                | "tuic"
                | "tuic_v5"
                | "wire-guard"
                | "wireguard"
                | "amneziawg"
                | "dns-tunnel"
                | "dnstt"
                | "vaydns"
                | "noizdns"
                | "slipstream"
                | "masterdns"
                | "iodine"
        ) {
            "udp"
        } else {
            "tcp"
        };
        let _ = writeln!(script, "    {l4} dport {} accept", ib.port);
    }
    script.push_str("  }\n}\n");

    let mut child = tokio::process::Command::new("nft")
        .arg("-f")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| ())?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(script.as_bytes()).await;
    }
    let _ = child.wait().await;
    Ok(())
}

fn validate_webhook_url(raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|e| format!("invalid webhook URL: {e}"))?;
    if !matches!(url.scheme(), "https" | "http") {
        return Err("webhook URL must use http or https".to_owned());
    }
    let Some(host) = url.host_str() else {
        return Err("webhook URL missing host".to_owned());
    };
    let lower = host.to_ascii_lowercase();
    let tld = lower.rsplit('.').next().unwrap_or("");
    if lower == "localhost" || matches!(tld, "localhost" | "local" | "internal") {
        return Err("webhook host points to a local or internal address".to_owned());
    }
    let clean_host = lower.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = clean_host.parse::<std::net::IpAddr>() {
        let forbidden = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || v4.is_broadcast()
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
        if forbidden {
            return Err("webhook IP address is in a blocked private or loopback range".to_owned());
        }
    }
    Ok(url)
}

#[allow(clippy::too_many_lines)]
pub async fn dispatch_notification(
    channel_type: &str,
    config_json: &str,
    title: &str,
    body: &str,
) -> Result<(), String> {
    let cfg: Value = serde_json::from_str(config_json)
        .map_err(|e| format!("invalid channel config JSON: {e}"))?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;

    match channel_type {
        "discord" => {
            let raw_url = cfg
                .get("webhook_url")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing webhook_url".to_owned())?;
            let url = validate_webhook_url(raw_url)?;
            let resp = client
                .post(url)
                .json(&serde_json::json!({
                    "content": format!("**{title}**\n{body}"),
                }))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("Discord webhook returned {}", resp.status()));
            }
            Ok(())
        }
        "telegram" => {
            let bot_token = cfg
                .get("bot_token")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "missing bot_token".to_owned())?;
            let chat_id = cfg
                .get("chat_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "missing chat_id".to_owned())?;
            let tg_url = format!("https://api.telegram.org/bot{bot_token}/sendMessage");
            let resp = client
                .post(&tg_url)
                .json(&serde_json::json!({
                    "chat_id": chat_id,
                    "text": format!("{title}\n\n{body}"),
                }))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("Telegram API returned {}", resp.status()));
            }
            Ok(())
        }
        "slack" => {
            let raw_url = cfg
                .get("webhook_url")
                .or_else(|| cfg.get("url"))
                .and_then(Value::as_str)
                .ok_or_else(|| "missing webhook_url".to_owned())?;
            let url = validate_webhook_url(raw_url)?;
            let resp = client
                .post(url)
                .json(&serde_json::json!({
                    "text": format!("*{title}*\n{body}"),
                }))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("Slack webhook returned {}", resp.status()));
            }
            Ok(())
        }
        "smtp" | "email" => {
            let raw_url = cfg
                .get("relay_url")
                .or_else(|| cfg.get("url"))
                .and_then(Value::as_str)
                .ok_or_else(|| "missing relay_url for email notification".to_owned())?;
            let to = cfg
                .get("to")
                .and_then(Value::as_str)
                .unwrap_or("admin@localhost");
            let url = validate_webhook_url(raw_url)?;
            let resp = client
                .post(url)
                .json(&serde_json::json!({
                    "to": to,
                    "subject": title,
                    "text": body,
                }))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("Email relay returned {}", resp.status()));
            }
            Ok(())
        }
        "webhook" => {
            let raw_url = cfg
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing url".to_owned())?;
            let url = validate_webhook_url(raw_url)?;
            let resp = client
                .post(url)
                .json(&serde_json::json!({
                    "source": "didvan",
                    "title": title,
                    "message": body,
                }))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("Webhook returned {}", resp.status()));
            }
            Ok(())
        }
        other => Err(format!("unsupported channel type: {other}")),
    }
}
