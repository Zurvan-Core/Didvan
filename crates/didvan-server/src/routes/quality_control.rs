use std::collections::{BTreeMap, HashMap};

use axum::Json;
use axum::extract::{Query, State};
use chrono::{Duration, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::AuthContext;
use crate::error::ApiError;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct QualityControlQuery {
    pub window: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct QualityControlSummary {
    pub total_bytes: u64,
    pub total_up_bytes: u64,
    pub total_down_bytes: u64,
    pub all_time_inbound_bytes: u64,
    pub tunnel_bytes: u64,
    pub direct_bytes: u64,
    pub tunnel_share_pct: f64,
    pub direct_share_pct: f64,
    pub tunnel_inbounds_count: usize,
    pub direct_inbounds_count: usize,
    pub enabled_inbounds_count: usize,
    pub unused_enabled_inbounds_count: usize,
    pub total_users: usize,
    pub active_users_total: usize,
    pub active_users_in_window: usize,
    pub inactive_users_in_window: usize,
    pub online_users_now: usize,
    pub active_connections_now: usize,
    pub avg_bytes_per_active_user: u64,
}

#[derive(Debug, Serialize)]
pub struct PathTrendPoint {
    pub bucket_ts: String,
    pub tunnel_bytes: u64,
    pub direct_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct NodeQualityRow {
    pub node_id: String,
    pub name: String,
    pub status: String,
    pub country_code: Option<String>,
    pub active_connections: usize,
    pub cpu_percent: f32,
    pub memory_used_bytes: u64,
    pub inbound_count: usize,
    pub enabled_inbound_count: usize,
    pub tunnel_bytes: u64,
    pub direct_bytes: u64,
    pub period_bytes: u64,
    pub total_bytes: u64,
    pub share_pct: f64,
}

#[derive(Debug, Serialize)]
pub struct LocationQualityRow {
    pub code: String,
    pub label: String,
    pub tunnel_bytes: u64,
    pub direct_bytes: u64,
    pub period_bytes: u64,
    pub share_pct: f64,
    pub inbound_count: usize,
}

#[derive(Debug, Serialize)]
pub struct ProtocolQualityRow {
    pub label: String,
    pub protocol: String,
    pub transport: String,
    pub period_bytes: u64,
    pub share_pct: f64,
    pub inbound_count: usize,
}

#[derive(Debug, Serialize)]
pub struct InboundQualityRow {
    pub id: String,
    pub node_name: String,
    pub tag: String,
    pub remark: String,
    pub protocol: String,
    pub transport: String,
    pub location: String,
    pub path_type: String,
    pub port: u16,
    pub is_enabled: bool,
    pub period_up_bytes: u64,
    pub period_down_bytes: u64,
    pub period_bytes: u64,
    pub total_bytes: u64,
    pub share_pct: f64,
}

#[derive(Debug, Serialize)]
pub struct PeakHourPoint {
    pub hour: u32,
    pub bytes: u64,
    pub active_user_samples: usize,
}

#[derive(Debug, Serialize)]
pub struct UserTiers {
    pub heavy_count: usize,
    pub medium_count: usize,
    pub light_count: usize,
    pub zero_count: usize,
}

#[derive(Debug, Serialize)]
pub struct TopUserQualityRow {
    pub username: String,
    pub status: String,
    pub period_up_bytes: u64,
    pub period_down_bytes: u64,
    pub period_bytes: u64,
    pub total_used_bytes: u64,
    pub traffic_limit_bytes: u64,
    pub quota_used_pct: f64,
    pub ip_limit: i32,
    pub online: bool,
    pub active_connections: u32,
}

#[derive(Debug, Serialize)]
pub struct QualityControlReport {
    pub window: String,
    pub generated_at: String,
    pub summary: QualityControlSummary,
    pub path_trend: Vec<PathTrendPoint>,
    pub nodes: Vec<NodeQualityRow>,
    pub locations: Vec<LocationQualityRow>,
    pub protocols: Vec<ProtocolQualityRow>,
    pub inbounds: Vec<InboundQualityRow>,
    pub peak_hours: Vec<PeakHourPoint>,
    pub user_tiers: UserTiers,
    pub top_users: Vec<TopUserQualityRow>,
}

fn is_tunnel_inbound(tag: &str, remark: &str) -> bool {
    let t = tag.to_ascii_lowercase();
    let r = remark.to_ascii_lowercase();
    t.contains("tunnel")
        || t.contains("relay")
        || t.contains("bridge")
        || r.contains("tunnel")
        || remark.contains("تانل")
        || remark.contains("🇮🇷")
}

fn infer_location(tag: &str, remark: &str, node_country: Option<&str>) -> (String, String) {
    let t = tag.to_ascii_lowercase();
    let candidates: &[(&str, &str, &[&str])] = &[
        ("CA", "Canada", &["ca-", "ca ", "canada", "🇨🇦", "کانادا"]),
        ("FR", "France", &["fr-", "fr ", "france", "🇫🇷", "فرانسه"]),
        (
            "UK",
            "United Kingdom",
            &["uk-", "uk ", "gb-", "britain", "🇬🇧", "انگلیس"],
        ),
        (
            "DE",
            "Germany",
            &["de-", "edge-de", "germany", "🇩🇪", "آلمان"],
        ),
        (
            "NL",
            "Netherlands",
            &["nl-", "edge-nl", "netherlands", "🇳🇱", "هلند"],
        ),
        (
            "PL",
            "Poland",
            &["pl-", "edge-pl", "poland", "🇵🇱", "لهستان"],
        ),
        (
            "US",
            "United States",
            &["us-", "us ", "usa", "🇺🇸", "آمریکا"],
        ),
        ("TR", "Turkey", &["tr-", "tr ", "turkey", "🇹🇷", "ترکیه"]),
        ("FI", "Finland", &["fi-", "fi ", "finland", "🇫🇮", "فنلاند"]),
        (
            "SG",
            "Singapore",
            &["sg-", "sg ", "singapore", "🇸🇬", "سنگاپور"],
        ),
        ("AE", "UAE", &["ae-", "ae ", "dubai", "🇦🇪", "امارات"]),
    ];
    for (code, label, needles) in candidates {
        if needles.iter().any(|n| t.contains(n) || remark.contains(n)) {
            return ((*code).to_owned(), (*label).to_owned());
        }
    }
    if let Some(cc) = node_country.filter(|c| !c.trim().is_empty()) {
        let up = cc.trim().to_ascii_uppercase();
        return (up.clone(), up);
    }
    ("OTHER".to_owned(), "Other".to_owned())
}

fn infer_transport(tag: &str, remark: &str, transport_json: &str, tls_json: &str) -> String {
    let t = tag.to_ascii_lowercase();
    let r = remark.to_ascii_lowercase();
    if t.contains("ml-kem") || r.contains("ml-kem") {
        return "ML-KEM".to_owned();
    }
    let has_reality = t.contains("reality")
        || r.contains("reality")
        || serde_json::from_str::<Value>(tls_json)
            .ok()
            .and_then(|v| {
                v.get("mode")
                    .or_else(|| v.get("security"))
                    .and_then(Value::as_str)
                    .map(|s| s.eq_ignore_ascii_case("reality"))
            })
            .unwrap_or(false);
    if let Ok(v) = serde_json::from_str::<Value>(transport_json) {
        if let Some(kind) = v
            .get("type")
            .or_else(|| v.get("network"))
            .and_then(Value::as_str)
        {
            let k = kind.to_ascii_lowercase();
            let base = match k.as_str() {
                "xhttp" | "splithttp" => "XHTTP",
                "ws" | "websocket" => "WS",
                "grpc" => "gRPC",
                "httpupgrade" => "HTTPUpgrade",
                "tcp" | "raw" | "none" | "" => "Raw/TCP",
                other => other,
            };
            if has_reality && base == "Raw/TCP" {
                return "REALITY".to_owned();
            }
            if has_reality {
                return format!("{base} REALITY");
            }
            return base.to_owned();
        }
    }
    if t.contains("xhttp") || r.contains("xhttp") {
        if has_reality {
            "XHTTP REALITY".to_owned()
        } else {
            "XHTTP".to_owned()
        }
    } else if t.contains("httpupgrade") || r.contains("httpupgrade") {
        "HTTPUpgrade".to_owned()
    } else if t.contains("-ws") || t.contains(" ws") || r.contains(" ws") {
        "WS".to_owned()
    } else if t.contains("grpc") || r.contains("grpc") {
        "gRPC".to_owned()
    } else if has_reality {
        "REALITY".to_owned()
    } else {
        "Raw/TLS".to_owned()
    }
}

fn pct(part: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        ((part as f64) * 1000.0 / (total as f64)).round() / 10.0
    }
}

pub async fn quality_control_report(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<QualityControlQuery>,
) -> Result<Json<QualityControlReport>, ApiError> {
    auth.require_role(didvan_shared::AdminRole::SuperAdmin)?;
    let window = match query.window.as_deref().unwrap_or("7d") {
        "24h" => "24h",
        "7d" => "7d",
        "30d" => "30d",
        "all" => "all",
        _ => "7d",
    };

    let now = Utc::now();
    let cutoff_ts: Option<String> = match window {
        "24h" => Some(
            (now - Duration::hours(24))
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string(),
        ),
        "7d" => Some((now - Duration::days(6)).format("%Y-%m-%d").to_string()),
        "30d" => Some((now - Duration::days(29)).format("%Y-%m-%d").to_string()),
        _ => None,
    };
    let trend_resolution = if window == "24h" { "hourly" } else { "daily" };

    let nodes = state.db.list_nodes().await?;
    let inbounds = state.db.list_inbounds().await?;
    let users = state.db.list_users().await?;
    let online_map = state.online_users_snapshot();

    let node_by_id: HashMap<String, &didvan_shared::NodeRecord> =
        nodes.iter().map(|n| (n.id.to_string(), n)).collect();

    let inbound_rows = state
        .db
        .list_raw_traffic_rollups(Some("inbound"), trend_resolution, cutoff_ts.as_deref())
        .await?;
    let user_rows = state
        .db
        .list_raw_traffic_rollups(Some("user"), trend_resolution, cutoff_ts.as_deref())
        .await?;
    let hourly_rows = state
        .db
        .list_raw_traffic_rollups(None, "hourly", cutoff_ts.as_deref())
        .await?;

    // Map inbound tag -> is_tunnel for trend aggregation
    let mut tag_is_tunnel: HashMap<String, bool> = HashMap::new();
    for ib in &inbounds {
        tag_is_tunnel.insert(ib.tag.clone(), is_tunnel_inbound(&ib.tag, &ib.remark));
    }

    let mut inbound_period_up: HashMap<String, u64> = HashMap::new();
    let mut inbound_period_down: HashMap<String, u64> = HashMap::new();
    let mut trend_buckets: BTreeMap<String, (u64, u64)> = BTreeMap::new();

    for (_etype, tag, bucket_ts, up_i, down_i) in &inbound_rows {
        let up = (*up_i).max(0) as u64;
        let down = (*down_i).max(0) as u64;
        let total = up.saturating_add(down);

        *inbound_period_up.entry(tag.clone()).or_insert(0) += up;
        *inbound_period_down.entry(tag.clone()).or_insert(0) += down;

        let is_tun = *tag_is_tunnel
            .get(tag.as_str())
            .unwrap_or(&is_tunnel_inbound(&tag, ""));
        let entry = trend_buckets.entry(bucket_ts.clone()).or_insert((0, 0));
        if is_tun {
            entry.0 = entry.0.saturating_add(total);
        } else {
            entry.1 = entry.1.saturating_add(total);
        }
    }

    let path_trend: Vec<PathTrendPoint> = trend_buckets
        .into_iter()
        .map(|(bucket_ts, (tunnel_bytes, direct_bytes))| PathTrendPoint {
            bucket_ts,
            tunnel_bytes,
            direct_bytes,
            total_bytes: tunnel_bytes.saturating_add(direct_bytes),
        })
        .collect();

    // Aggregate per-inbound, per-node, per-location, per-protocol
    let mut total_up_bytes: u64 = 0;
    let mut total_down_bytes: u64 = 0;
    let mut all_time_inbound_bytes: u64 = 0;
    let mut tunnel_bytes: u64 = 0;
    let mut direct_bytes: u64 = 0;
    let mut tunnel_inbounds_count: usize = 0;
    let mut direct_inbounds_count: usize = 0;
    let mut enabled_inbounds_count: usize = 0;
    let mut unused_enabled_inbounds_count: usize = 0;

    let mut node_agg: HashMap<String, (usize, usize, u64, u64, u64)> = HashMap::new();
    let mut loc_agg: HashMap<String, (String, u64, u64, usize)> = HashMap::new();
    let mut proto_agg: HashMap<String, (String, String, u64, usize)> = HashMap::new();
    let mut inbound_list: Vec<InboundQualityRow> = Vec::with_capacity(inbounds.len());

    for ib in &inbounds {
        let node_id_str = ib.node_id.to_string();
        let node_ref = node_by_id.get(&node_id_str).copied();
        let node_name = node_ref
            .map(|n| n.name.clone())
            .unwrap_or_else(|| "unknown".to_owned());
        let node_cc = node_ref.and_then(|n| n.country_code.as_deref());

        let is_tun = is_tunnel_inbound(&ib.tag, &ib.remark);
        let (loc_code, loc_label) = infer_location(&ib.tag, &ib.remark, node_cc);
        let transport = infer_transport(&ib.tag, &ib.remark, &ib.transport_json, &ib.tls_json);

        let p_up = *inbound_period_up.get(&ib.tag).unwrap_or(&0);
        let p_down = *inbound_period_down.get(&ib.tag).unwrap_or(&0);
        let p_total = p_up.saturating_add(p_down);
        let cum_total = ib.traffic_used_bytes.max(0) as u64;

        total_up_bytes = total_up_bytes.saturating_add(p_up);
        total_down_bytes = total_down_bytes.saturating_add(p_down);
        all_time_inbound_bytes = all_time_inbound_bytes.saturating_add(cum_total);

        if is_tun {
            tunnel_bytes = tunnel_bytes.saturating_add(p_total);
            tunnel_inbounds_count += 1;
        } else {
            direct_bytes = direct_bytes.saturating_add(p_total);
            direct_inbounds_count += 1;
        }

        if ib.is_enabled {
            enabled_inbounds_count += 1;
            if p_total == 0 {
                unused_enabled_inbounds_count += 1;
            }
        }

        let na = node_agg.entry(node_id_str).or_insert((0, 0, 0, 0, 0));
        na.0 += 1;
        if ib.is_enabled {
            na.1 += 1;
        }
        if is_tun {
            na.2 = na.2.saturating_add(p_total);
        } else {
            na.3 = na.3.saturating_add(p_total);
        }
        na.4 = na.4.saturating_add(cum_total);

        let la = loc_agg
            .entry(loc_code.clone())
            .or_insert_with(|| (loc_label.clone(), 0, 0, 0));
        if is_tun {
            la.1 = la.1.saturating_add(p_total);
        } else {
            la.2 = la.2.saturating_add(p_total);
        }
        la.3 += 1;

        let proto_label = format!("{} {}", ib.protocol.to_ascii_uppercase(), transport);
        let pa = proto_agg
            .entry(proto_label)
            .or_insert_with(|| (ib.protocol.clone(), transport.clone(), 0, 0));
        pa.2 = pa.2.saturating_add(p_total);
        pa.3 += 1;

        inbound_list.push(InboundQualityRow {
            id: ib.id.to_string(),
            node_name,
            tag: ib.tag.clone(),
            remark: ib.remark.clone(),
            protocol: ib.protocol.clone(),
            transport,
            location: loc_code,
            path_type: if is_tun {
                "tunnel".to_owned()
            } else {
                "direct".to_owned()
            },
            port: ib.port,
            is_enabled: ib.is_enabled,
            period_up_bytes: p_up,
            period_down_bytes: p_down,
            period_bytes: p_total,
            total_bytes: cum_total,
            share_pct: 0.0,
        });
    }

    let total_period_bytes = total_up_bytes.saturating_add(total_down_bytes);
    for row in &mut inbound_list {
        row.share_pct = pct(row.period_bytes, total_period_bytes);
    }
    inbound_list.sort_by(|a, b| {
        b.period_bytes
            .cmp(&a.period_bytes)
            .then_with(|| b.total_bytes.cmp(&a.total_bytes))
    });

    let mut node_rows: Vec<NodeQualityRow> = nodes
        .iter()
        .map(|n| {
            let nid = n.id.to_string();
            let (ib_cnt, en_cnt, t_bytes, d_bytes, cum_bytes) =
                *node_agg.get(&nid).unwrap_or(&(0, 0, 0, 0, 0));
            let p_bytes = t_bytes.saturating_add(d_bytes);
            let node_total = n
                .traffic_up_bytes
                .saturating_add(n.traffic_down_bytes)
                .max(cum_bytes);
            NodeQualityRow {
                node_id: nid,
                name: n.name.clone(),
                status: n.status.clone(),
                country_code: n.country_code.clone(),
                active_connections: n.active_connections,
                cpu_percent: n.cpu_percent,
                memory_used_bytes: n.memory_used_bytes,
                inbound_count: ib_cnt,
                enabled_inbound_count: en_cnt,
                tunnel_bytes: t_bytes,
                direct_bytes: d_bytes,
                period_bytes: p_bytes,
                total_bytes: node_total,
                share_pct: pct(p_bytes, total_period_bytes),
            }
        })
        .collect();
    node_rows.sort_by(|a, b| {
        b.period_bytes
            .cmp(&a.period_bytes)
            .then_with(|| b.active_connections.cmp(&a.active_connections))
    });

    let mut location_rows: Vec<LocationQualityRow> = loc_agg
        .into_iter()
        .map(|(code, (label, t_b, d_b, cnt))| {
            let p_b = t_b.saturating_add(d_b);
            LocationQualityRow {
                code,
                label,
                tunnel_bytes: t_b,
                direct_bytes: d_b,
                period_bytes: p_b,
                share_pct: pct(p_b, total_period_bytes),
                inbound_count: cnt,
            }
        })
        .collect();
    location_rows.sort_by(|a, b| b.period_bytes.cmp(&a.period_bytes));

    let mut protocol_rows: Vec<ProtocolQualityRow> = proto_agg
        .into_iter()
        .map(
            |(label, (protocol, transport, p_b, cnt))| ProtocolQualityRow {
                label,
                protocol,
                transport,
                period_bytes: p_b,
                share_pct: pct(p_b, total_period_bytes),
                inbound_count: cnt,
            },
        )
        .collect();
    protocol_rows.sort_by(|a, b| b.period_bytes.cmp(&a.period_bytes));

    // Peak hours (00..23 UTC)
    let mut hour_bytes = [0u64; 24];
    let mut hour_user_samples = [0usize; 24];
    for (etype, _eid, bts, up_i, down_i) in &hourly_rows {
        let up = (*up_i).max(0) as u64;
        let down = (*down_i).max(0) as u64;
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(bts) {
            let h = (dt.hour() as usize) % 24;
            if etype == "inbound" {
                hour_bytes[h] = hour_bytes[h].saturating_add(up.saturating_add(down));
            } else if etype == "user" && (up + down) > 0 {
                hour_user_samples[h] += 1;
            }
        }
    }
    let peak_hours: Vec<PeakHourPoint> = (0..24)
        .map(|h| PeakHourPoint {
            hour: h as u32,
            bytes: hour_bytes[h],
            active_user_samples: hour_user_samples[h],
        })
        .collect();

    // User consumption aggregation
    let mut user_period_up: HashMap<String, u64> = HashMap::new();
    let mut user_period_down: HashMap<String, u64> = HashMap::new();
    for (_etype, uname, _bts, up_i, down_i) in &user_rows {
        let up = (*up_i).max(0) as u64;
        let down = (*down_i).max(0) as u64;
        *user_period_up.entry(uname.clone()).or_insert(0) += up;
        *user_period_down.entry(uname.clone()).or_insert(0) += down;
    }

    const ONE_GB: u64 = 1024 * 1024 * 1024;
    const TEN_GB: u64 = 10 * ONE_GB;

    let mut active_users_total = 0usize;
    let mut active_users_in_window = 0usize;
    let mut total_user_window_bytes = 0u64;
    let mut tiers = UserTiers {
        heavy_count: 0,
        medium_count: 0,
        light_count: 0,
        zero_count: 0,
    };

    let mut top_users: Vec<TopUserQualityRow> = Vec::with_capacity(users.len());
    for u in &users {
        if u.status == "active" {
            active_users_total += 1;
        }
        let p_up = *user_period_up.get(&u.username).unwrap_or(&0);
        let p_down = *user_period_down.get(&u.username).unwrap_or(&0);
        let p_total = p_up.saturating_add(p_down);
        if p_total > 0 {
            active_users_in_window += 1;
            total_user_window_bytes = total_user_window_bytes.saturating_add(p_total);
        }
        if p_total >= TEN_GB {
            tiers.heavy_count += 1;
        } else if p_total >= ONE_GB {
            tiers.medium_count += 1;
        } else if p_total > 0 {
            tiers.light_count += 1;
        } else {
            tiers.zero_count += 1;
        }

        let used_all = u.traffic_used_bytes.max(0) as u64;
        let limit_all = u.traffic_limit_bytes.max(0) as u64;
        let conns = *online_map.get(&u.username).unwrap_or(&0);
        top_users.push(TopUserQualityRow {
            username: u.username.clone(),
            status: u.status.clone(),
            period_up_bytes: p_up,
            period_down_bytes: p_down,
            period_bytes: p_total,
            total_used_bytes: used_all,
            traffic_limit_bytes: limit_all,
            quota_used_pct: if limit_all > 0 {
                pct(used_all, limit_all)
            } else {
                0.0
            },
            ip_limit: u.ip_limit,
            online: conns > 0,
            active_connections: conns,
        });
    }
    top_users.sort_by(|a, b| {
        b.period_bytes
            .cmp(&a.period_bytes)
            .then_with(|| b.total_used_bytes.cmp(&a.total_used_bytes))
    });
    top_users.truncate(25);

    let online_users_now = online_map.len();
    let active_connections_now: usize = online_map.values().map(|&c| c as usize).sum();
    let total_users = users.len();
    let inactive_users_in_window = total_users.saturating_sub(active_users_in_window);
    let avg_bytes_per_active_user = if active_users_in_window > 0 {
        total_user_window_bytes / (active_users_in_window as u64)
    } else {
        0
    };

    Ok(Json(QualityControlReport {
        window: window.to_owned(),
        generated_at: now.to_rfc3339(),
        summary: QualityControlSummary {
            total_bytes: total_period_bytes,
            total_up_bytes,
            total_down_bytes,
            all_time_inbound_bytes,
            tunnel_bytes,
            direct_bytes,
            tunnel_share_pct: pct(tunnel_bytes, total_period_bytes),
            direct_share_pct: pct(direct_bytes, total_period_bytes),
            tunnel_inbounds_count,
            direct_inbounds_count,
            enabled_inbounds_count,
            unused_enabled_inbounds_count,
            total_users,
            active_users_total,
            active_users_in_window,
            inactive_users_in_window,
            online_users_now,
            active_connections_now,
            avg_bytes_per_active_user,
        },
        path_trend,
        nodes: node_rows,
        locations: location_rows,
        protocols: protocol_rows,
        inbounds: inbound_list,
        peak_hours,
        user_tiers: tiers,
        top_users,
    }))
}
