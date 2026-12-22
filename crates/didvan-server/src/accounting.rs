use std::collections::{HashMap, HashSet};
use std::time::Duration;

use didvan_db::{Database, SecretVault};
use didvan_shared::{AlertSeverity, WsServerEvent};
use didvan_zurvan::ZurvanBridge;
use serde_json::Value;

use crate::telemetry::EventBus;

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
                    for (ch_type, cfg_enc, events_json) in channels {
                        let filters: Vec<String> =
                            serde_json::from_str(&events_json).unwrap_or_else(|_| vec!["*".to_owned()]);
                        let matched = filters.iter().any(|f| {
                            let fl = f.trim().to_ascii_lowercase();
                            fl == "*" || fl == severity_str || title_lower.contains(&fl)
                        });
                        if !matched {
                            continue;
                        }
                        if let Ok(cfg_json) = vault.decrypt(&cfg_enc) {
                            let title = alert.title.clone();
                            let message = alert.message.clone();
                            tokio::spawn(async move {
                                let _ = dispatch_notification(&ch_type, &cfg_json, &title, &message).await;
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
    conn.get("id")
        .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok())))
}

#[derive(Default)]
struct IpGuardState {
    // username -> (ip -> (last_seen, peak_bytes_in_window))
    ip_bytes: HashMap<String, HashMap<String, (std::time::Instant, u64)>>,
    // username -> (banned_until, user_id, was_suspended)
    temp_bans: HashMap<String, (std::time::Instant, uuid::Uuid, bool)>,
    // username -> cooldown_until (prevents rapid re-ban flapping)
    cooldowns: HashMap<String, std::time::Instant>,
}

static IP_GUARD: std::sync::OnceLock<std::sync::Mutex<IpGuardState>> = std::sync::OnceLock::new();

pub fn ip_limit_ban_remaining_mins(username: &str) -> Option<u64> {
    let guard = IP_GUARD.get_or_init(|| std::sync::Mutex::new(IpGuardState::default()));
    let lock = guard.lock().ok()?;
    let (until, _, _) = lock.temp_bans.get(username)?;
    let now = std::time::Instant::now();
    if *until <= now {
        return None;
    }
    let secs = until.duration_since(now).as_secs();
    Some(((secs + 59) / 60).max(1))
}

fn extract_conn_bytes(conn: &Value) -> u64 {
    let up = conn
        .get("upload")
        .or_else(|| conn.get("bytes_up"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let down = conn
        .get("download")
        .or_else(|| conn.get("bytes_down"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    up.saturating_add(down)
}

async fn enforce_ip_limits(db: &Database, zurvan: &ZurvanBridge, events: &EventBus) {
    let policy = match db.get_setting_raw("ip_limit_policy").await {
        Ok(Some(raw)) => serde_json::from_str::<crate::routes::system::IpLimitPolicy>(&raw)
            .unwrap_or_default(),
        _ => crate::routes::system::IpLimitPolicy::default(),
    };

    let now = std::time::Instant::now();

    // 1. Always process expired temporary bans (auto-unban + start cooldown)
    let expired: Vec<(String, uuid::Uuid, bool)> = {
        let guard = IP_GUARD.get_or_init(|| std::sync::Mutex::new(IpGuardState::default()));
        let mut lock = guard.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        lock.temp_bans.retain(|uname, (until, uid, was_suspended)| {
            if *until <= now {
                out.push((uname.clone(), *uid, *was_suspended));
                false
            } else {
                true
            }
        });
        let cd = Duration::from_secs(policy.cooldown_minutes.max(1) * 60);
        for (uname, _, _) in &out {
            lock.cooldowns.insert(uname.clone(), now + cd);
            lock.ip_bytes.remove(uname);
        }
        lock.cooldowns.retain(|_, until| *until > now);
        out
    };

    for (uname, uid, was_suspended) in expired {
        if was_suspended {
            let _ = db.update_user_status(uid, "active").await;
        }
        events.publish_alert(
            AlertSeverity::Info,
            "IP Limit Ban Lifted",
            format!("Temporary IP limit restriction expired for '{uname}'; access restored"),
        );
    }

    if !policy.enabled {
        return;
    }

    let Ok(envelope) = zurvan.api.list_connections().await else {
        return;
    };
    if envelope.connections.is_empty() {
        return;
    }
    let Ok(users) = db.list_users().await else {
        return;
    };

    let min_bytes = policy.min_active_traffic_mb.saturating_mul(1024 * 1024);
    let window = Duration::from_secs(policy.detection_window_secs.max(30));

    // Aggregate current live bytes per (user, ip) and session IDs
    let mut live_ip_bytes: HashMap<String, HashMap<String, u64>> = HashMap::new();
    let mut user_sessions: HashMap<String, Vec<u64>> = HashMap::new();
    for conn in &envelope.connections {
        let Some(username) = extract_conn_user(conn) else {
            continue;
        };
        let Some(ip) = extract_conn_ip(conn) else {
            continue;
        };
        let b = extract_conn_bytes(conn);
        let entry = live_ip_bytes
            .entry(username.to_owned())
            .or_default()
            .entry(ip)
            .or_insert(0);
        *entry = entry.saturating_add(b);
        if let Some(sid) = extract_conn_id(conn) {
            user_sessions.entry(username.to_owned()).or_default().push(sid);
        }
    }

    // Detect genuine simultaneous multi-IP abuse (ignoring idle/low-traffic IPs & cooldowns)
    let mut violations: Vec<(String, uuid::Uuid, usize, usize)> = Vec::new();
    {
        let guard = IP_GUARD.get_or_init(|| std::sync::Mutex::new(IpGuardState::default()));
        let mut lock = guard.lock().unwrap_or_else(|e| e.into_inner());

        for (uname, ip_map) in &live_ip_bytes {
            let tracked = lock.ip_bytes.entry(uname.clone()).or_default();
            tracked.retain(|_, (seen, _)| now.duration_since(*seen) <= window);
            for (ip, &bytes) in ip_map {
                let rec = tracked.entry(ip.clone()).or_insert((now, 0));
                rec.0 = now;
                if bytes > rec.1 {
                    rec.1 = bytes;
                }
            }
        }

        for u in &users {
            if u.status != "active" {
                continue;
            }
            let effective_limit = if u.ip_limit > 0 {
                u.ip_limit as usize
            } else if policy.default_ip_limit > 0 {
                policy.default_ip_limit as usize
            } else {
                continue;
            };
            if lock.temp_bans.contains_key(&u.username) || lock.cooldowns.contains_key(&u.username) {
                continue;
            }
            let active_heavy_ips = lock
                .ip_bytes
                .get(&u.username)
                .map(|m| {
                    m.values()
                        .filter(|(seen, bytes)| {
                            now.duration_since(*seen) <= window && *bytes >= min_bytes
                        })
                        .count()
                })
                .unwrap_or(0);

            if active_heavy_ips > effective_limit {
                let should_suspend = policy.action == "temp_ban" || policy.action == "both";
                let ban_until = now + Duration::from_secs(policy.ban_minutes.max(1) * 60);
                lock.temp_bans
                    .insert(u.username.clone(), (ban_until, u.id, should_suspend));
                violations.push((u.username.clone(), u.id, active_heavy_ips, effective_limit));
            }
        }
    }

    let should_suspend = policy.action == "temp_ban" || policy.action == "both";
    for (uname, uid, active_cnt, limit) in violations {
        if should_suspend {
            if let Some(sids) = user_sessions.get(&uname) {
                for &sid in sids {
                    let _ = zurvan.api.kill_session(sid).await;
                }
            }
            let _ = db.update_user_status(uid, "limited").await;
            let _ = zurvan.api.remove_user(&uname).await;
        }
        events.publish_alert(
            AlertSeverity::Warning,
            "Smart IP Limit Enforced",
            format!(
                "User '{uname}' had {active_cnt} active IPs (>= {} MB each, limit {limit}); restricted for {} min(s)",
                policy.min_active_traffic_mb,
                policy.ban_minutes
            ),
        );
    }
}

#[allow(clippy::too_many_lines)]
pub fn spawn_accounting_task(
    db: Database,
    zurvan: ZurvanBridge,
    events: EventBus,
    online_users_by_node: std::sync::Arc<
        dashmap::DashMap<String, (std::time::Instant, std::collections::BTreeMap<String, usize>)>,
    >,
) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(10));
        loop {
            interval.tick().await;

            if let Ok(health) = zurvan.api.health().await {
                let _ = db.touch_local_node_connections(health.active_connections).await;
                online_users_by_node.insert(
                    "local".to_owned(),
                    (std::time::Instant::now(), health.online_users),
                );
            }

            if let Ok(stats) = zurvan.api.query_stats(true).await {
                let mut local_up: u64 = 0;
                let mut local_down: u64 = 0;
                for item in stats.users {
                    local_up = local_up.saturating_add(item.bytes_up);
                    local_down = local_down.saturating_add(item.bytes_down);
                    if item.bytes_up == 0 && item.bytes_down == 0 {
                        continue;
                    }
                    if let Ok(Some((user_id, status, limit, used))) = db
                        .record_user_traffic_delta(&item.name, item.bytes_up, item.bytes_down)
                        .await
                        && status == "active"
                        && limit > 0
                        && used >= limit
                    {
                        let _ = db.update_user_status(user_id, "limited").await;
                        let _ = zurvan.api.remove_user(&item.name).await;
                        events.publish_alert(
                            AlertSeverity::Warning,
                            "Quota Exceeded",
                            format!("User '{}' reached traffic cap and was suspended", item.name),
                        );
                    }
                }
                if local_up > 0 || local_down > 0 {
                    let _ = db.record_local_node_traffic_delta(local_up, local_down).await;
                }
                let mut inbound_disabled = false;
                for item in stats.inbounds {
                    if item.bytes_up == 0 && item.bytes_down == 0 {
                        continue;
                    }
                    if let Ok(Some((inbound_id, is_enabled, limit, used))) = db
                        .record_inbound_traffic_delta(&item.name, item.bytes_up, item.bytes_down)
                        .await
                        && is_enabled
                        && limit > 0
                        && used >= limit
                    {
                        let _ = db.set_inbound_enabled(inbound_id, false).await;
                        inbound_disabled = true;
                        events.publish_alert(
                            AlertSeverity::Warning,
                            "Inbound Traffic Cap Reached",
                            format!("Inbound '{}' reached its total flow cap and was disabled", item.name),
                        );
                    }
                }
                if let Ok(expired_inbounds) = db.expire_overdue_inbounds().await {
                    for tag in expired_inbounds {
                        inbound_disabled = true;
                        events.publish_alert(
                            AlertSeverity::Warning,
                            "Inbound Expired",
                            format!("Inbound '{tag}' expired and was disabled"),
                        );
                    }
                }
                if inbound_disabled
                    && let (Ok(inbounds), Ok(outbounds), Ok(rules), Ok(rule_sets), Ok(users), Ok(bindings)) = (
                        db.list_inbounds().await,
                        db.list_outbounds().await,
                        db.list_routing_rules().await,
                        db.list_rule_sets().await,
                        db.list_users().await,
                        db.list_all_user_inbound_bindings().await,
                    )
                {
                    let dns = match db.get_setting("split_dns_config").await.ok().flatten() {
                        Some(raw) => serde_json::from_str(&raw)
                            .unwrap_or_else(|_| crate::config_gen::default_split_dns()),
                        None => crate::config_gen::default_split_dns(),
                    };
                    let toml = crate::config_gen::synthesize_zurvan_toml(
                        &inbounds,
                        &outbounds,
                        &rules,
                        &rule_sets,
                        &dns,
                        &users,
                        &bindings,
                        zurvan.api.base_url(),
                        None,
                    );
                    let _ = zurvan.api.trigger_reload(&toml).await;
                }
            }

            if let Ok(reset_count) = db.run_scheduled_traffic_resets().await
                && reset_count > 0
            {
                events.publish_alert(
                    AlertSeverity::Info,
                    "Scheduled Traffic Reset",
                    format!("Reset periodic traffic counters for {reset_count} record(s)"),
                );
            }

            if let Ok(expired_users) = db.expire_overdue_users().await {
                for username in expired_users {
                    let _ = zurvan.api.remove_user(&username).await;
                    events.publish_alert(
                        AlertSeverity::Warning,
                        "Subscription Expired",
                        format!("User '{username}' expired and was revoked from Zurvan Core"),
                    );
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
                    events.publish_alert(
                        AlertSeverity::Warning,
                        "Node Offline",
                        format!("Edge node '{node_name}' missed heartbeats for >60s and was marked offline"),
                    );
                }
            }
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
        let family = if ban.ip_address.contains(':') { "ip6" } else { "ip" };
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
