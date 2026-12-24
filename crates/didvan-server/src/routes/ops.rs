use std::collections::HashMap;
use std::fmt::Write;
use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::{Duration as StdDuration, Instant};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{Duration, Utc};
use didvan_shared::{
    AdminRole, AgentHeartbeatRequest, AgentSyncResponse, AgentTrafficReportRequest, AlertSeverity,
    BulkUserActionRequest, CreateFirewallBanRequest, CreateNodeRequest,
    CreateNotificationChannelRequest, CreatePlanPresetRequest, CreateUserRequest,
    FirewallApplyResponse, FirewallBanRecord, NftablesPreviewResponse, NodeRecord,
    NotificationChannelView, PlanPresetRecord, ResellerQuotaView, RouteTraceRequest,
    RouteTraceResponse, TrafficRollupPoint, TrafficSummaryResponse, UpdateUserRequest, UpsertResellerQuotaRequest,
    UserRecord,
};
use serde::Deserialize;
use serde_json::Value;
use sysinfo::System;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::accounting::dispatch_notification;
use crate::auth::{AuthContext, password};
use crate::error::ApiError;
use crate::state::AppState;
use crate::sync::{sync_user_live_add, sync_user_live_remove, synthesize_current_config};

#[derive(Debug, Deserialize)]
pub struct RollupQuery {
    pub entity_type: Option<String>,
    pub resolution: Option<String>,
    pub limit: Option<i64>,
}

pub async fn list_users(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<UserRecord>>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let mut users = if auth.admin.role == AdminRole::Reseller {
        state.db.list_users_by_owner(auth.admin.id).await?
    } else {
        state.db.list_users().await?
    };
    let online_map = state.online_users_snapshot();
    for u in &mut users {
        if let Some(&conns) = online_map.get(&u.username) {
            u.online = conns > 0;
            u.active_connections = conns;
        }
    }
    Ok(Json(users))
}

pub async fn create_user(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateUserRequest>,
) -> Result<(StatusCode, Json<UserRecord>), ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let username = req.username.trim();
    if username.len() < 2 || username.len() > 64 {
        return Err(ApiError::BadRequest(
            "username must be between 2 and 64 characters".to_owned(),
        ));
    }
    let limit_bytes = i64::try_from(req.traffic_limit_gb.saturating_mul(1024 * 1024 * 1024))
        .unwrap_or(i64::MAX);
    if auth.admin.role == AdminRole::Reseller
        && let Some(quota) = state.db.get_reseller_quota(auth.admin.id).await?
    {
        let (used_users, used_bytes) = state.db.get_reseller_usage(auth.admin.id).await?;
        if quota.max_users > 0 && used_users >= quota.max_users {
            return Err(ApiError::Forbidden(format!(
                "reseller user limit reached ({used_users}/{})",
                quota.max_users
            )));
        }
        let max_bytes = quota.max_traffic_gb.saturating_mul(1024 * 1024 * 1024);
        if max_bytes > 0 && used_bytes.saturating_add(limit_bytes) > max_bytes {
            return Err(ApiError::Forbidden(format!(
                "reseller traffic allocation exceeds quota ({} GB)",
                quota.max_traffic_gb
            )));
        }
    }
    let (status, expire_at, on_hold_secs) = if let Some(hold_days) = req.on_hold_days.filter(|&d| d > 0) {
        ("on_hold", None, Some(i64::from(hold_days) * 86_400))
    } else {
        let exp = req
            .expire_days
            .filter(|&d| d > 0)
            .map(|d| Utc::now() + Duration::days(i64::from(d)));
        ("active", exp, None)
    };
    let token = password::generate_token();

    let mut created = state
        .db
        .create_user(
            username,
            req.email.as_deref(),
            status,
            limit_bytes,
            expire_at,
            on_hold_secs,
            req.ip_limit,
            &token,
            &req.reset_strategy,
            Some(auth.admin.id),
        )
        .await?;
    let mut effective_inbounds = req.inbound_ids.clone();
    if !req.group_ids.is_empty() {
        let _ = state.db.replace_user_groups(created.id, &req.group_ids).await;
        if let Ok(group_ibs) = state.db.list_inbound_ids_for_groups(&req.group_ids).await {
            for ib_id in group_ibs {
                if !effective_inbounds.contains(&ib_id) {
                    effective_inbounds.push(ib_id);
                }
            }
        }
        created.group_ids = state.db.list_user_group_ids(created.id).await.unwrap_or_default();
    }
    if let Ok(cred_enc) = state.vault.encrypt(&created.id.to_string()) {
        let _ = state
            .db
            .replace_user_inbounds(created.id, &effective_inbounds, &cred_enc)
            .await;
    }
    sync_user_live_add(&state, created.id).await;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn bulk_user_action(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<BulkUserActionRequest>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    for id in req.ids {
        let user_opt = state.db.get_user_by_id(id).await?;
        if auth.admin.role == AdminRole::Reseller
            && user_opt.as_ref().and_then(|u| u.owner_admin_id) != Some(auth.admin.id)
        {
            return Err(ApiError::Forbidden("resellers can only manage their own users".to_owned()));
        }
        match req.action.as_str() {
            "enable" => {
                let _ = state.db.update_user_status(id, "active").await?;
                sync_user_live_add(&state, id).await;
            }
            "disable" => {
                let _ = state.db.update_user_status(id, "disabled").await?;
                if let Some(u) = user_opt {
                    sync_user_live_remove(&state, &u.username).await;
                }
            }
            "reset_traffic" => {
                let _ = state.db.reset_user_traffic(id).await?;
            }
            "delete" => {
                let _ = state.db.delete_subscription(id).await?;
                if let Some(u) = user_opt {
                    sync_user_live_remove(&state, &u.username).await;
                }
            }
            other => {
                return Err(ApiError::BadRequest(format!("unknown bulk action: {other}")));
            }
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_presets(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<PlanPresetRecord>>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    Ok(Json(state.db.list_plan_presets().await?))
}

pub async fn create_preset(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreatePlanPresetRequest>,
) -> Result<(StatusCode, Json<PlanPresetRecord>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::BadRequest("preset name is required".to_owned()));
    }
    let created = state.db.create_plan_preset(&req).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_preset(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if !state.db.delete_plan_preset(id).await? {
        return Err(ApiError::NotFound("preset not found".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_reseller_quotas(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<ResellerQuotaView>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    Ok(Json(state.db.list_reseller_quotas().await?))
}

pub async fn upsert_reseller_quota(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<UpsertResellerQuotaRequest>,
) -> Result<Json<ResellerQuotaView>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    Ok(Json(state.db.upsert_reseller_quota(&req).await?))
}

pub async fn list_notification_channels(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<NotificationChannelView>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    Ok(Json(state.db.list_notification_channels().await?))
}

pub async fn create_notification_channel(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateNotificationChannelRequest>,
) -> Result<(StatusCode, Json<NotificationChannelView>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::BadRequest("channel name is required".to_owned()));
    }
    if !matches!(
        req.channel_type.as_str(),
        "discord" | "telegram" | "slack" | "smtp" | "email" | "webhook"
    ) {
        return Err(ApiError::BadRequest(
            "supported channel types are discord, telegram, slack, smtp, email, and webhook".to_owned(),
        ));
    }
    let enc = state
        .vault
        .encrypt(&req.config_json)
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let created = state
        .db
        .create_notification_channel(&req.name, &req.channel_type, &enc, &req.events_json)
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_notification_channel(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if !state.db.delete_notification_channel(id).await? {
        return Err(ApiError::NotFound("notification channel not found".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn test_notification_channel(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let (ch_type, cfg_enc) = state
        .db
        .get_notification_channel_secret(id)
        .await?
        .ok_or_else(|| ApiError::NotFound("notification channel not found".to_owned()))?;
    let cfg_json = state
        .vault
        .decrypt(&cfg_enc)
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    dispatch_notification(
        &ch_type,
        &cfg_json,
        "Test Alert",
        &format!("Triggered by {}", auth.admin.username),
    )
    .await
    .map_err(ApiError::BadRequest)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct GeoIpApiResponse {
    status: String,
    query: Option<String>,
    #[serde(rename = "countryCode")]
    country_code: Option<String>,
    lat: Option<f64>,
    lon: Option<f64>,
}

struct GeoIpInfo {
    ip: String,
    country_code: String,
    lat: f64,
    lon: f64,
}

fn geoip_cooldown_map() -> &'static Mutex<HashMap<Uuid, Instant>> {
    static COOLDOWN: OnceLock<Mutex<HashMap<Uuid, Instant>>> = OnceLock::new();
    COOLDOWN.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_non_public_host(host: &str) -> bool {
    let trimmed = host.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
            }
            IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
    }
    false
}

async fn lookup_geoip(target: Option<&str>) -> Option<GeoIpInfo> {
    let client = reqwest::Client::builder()
        .timeout(StdDuration::from_secs(3))
        .build()
        .ok()?;
    let url = match target.map(str::trim).filter(|s| !s.is_empty() && !is_non_public_host(s)) {
        Some(host) => format!("http://ip-api.com/json/{host}?fields=status,query,countryCode,lat,lon"),
        None => "http://ip-api.com/json/?fields=status,query,countryCode,lat,lon".to_owned(),
    };
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: GeoIpApiResponse = resp.json().await.ok()?;
    if body.status != "success" {
        return None;
    }
    let ip = body.query?.trim().to_owned();
    let cc = body.country_code?.trim().to_ascii_uppercase();
    if ip.is_empty() || cc.len() != 2 {
        return None;
    }
    Some(GeoIpInfo {
        ip,
        country_code: cc,
        lat: body.lat?,
        lon: body.lon?,
    })
}

pub async fn list_nodes(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<Vec<NodeRecord>>, ApiError> {
    let mut nodes = state.db.list_nodes().await?;
    let tls_host = std::env::var("DIDVAN_TLS_HOST")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !is_non_public_host(s));

    for node in &mut nodes {
        let needs_ip = node.is_local && is_non_public_host(&node.address);
        let needs_geo = node.country_code.as_deref().map_or("", str::trim).is_empty()
            || node.lat.is_none()
            || node.lon.is_none();
        if !needs_ip && !needs_geo {
            continue;
        }
        {
            let cooldown = geoip_cooldown_map().lock().await;
            if let Some(last_attempt) = cooldown.get(&node.id)
                && last_attempt.elapsed() < StdDuration::from_secs(300)
            {
                continue;
            }
        }
        let target = if node.is_local {
            if is_non_public_host(&node.address) {
                tls_host.as_deref()
            } else {
                Some(node.address.as_str())
            }
        } else {
            Some(node.address.as_str())
        };
        if let Some(info) = lookup_geoip(target).await {
            let updated_addr = if needs_ip { Some(info.ip.as_str()) } else { None };
            let _ = state
                .db
                .update_node_geo(
                    node.id,
                    updated_addr,
                    Some(&info.country_code),
                    Some(info.lat),
                    Some(info.lon),
                )
                .await;
            if needs_ip {
                node.address = info.ip;
            }
            node.country_code = Some(info.country_code);
            node.lat = Some(info.lat);
            node.lon = Some(info.lon);
        } else {
            let mut cooldown = geoip_cooldown_map().lock().await;
            cooldown.insert(node.id, Instant::now());
            if needs_ip && let Some(host) = tls_host.as_deref() {
                let _ = state
                    .db
                    .update_node_geo(node.id, Some(host), None, None, None)
                    .await;
                host.clone_into(&mut node.address);
            }
        }
    }
    // Fallback: if a remote node has 0 reported traffic_up/down, aggregate its inbounds traffic_used_bytes
    if let Ok(inbounds) = state.db.list_inbounds().await {
        for node in &mut nodes {
            if node.traffic_up_bytes == 0 && node.traffic_down_bytes == 0 {
                let ib_sum: u64 = inbounds
                    .iter()
                    .filter(|ib| ib.node_id == node.id)
                    .map(|ib| ib.traffic_used_bytes.max(0) as u64)
                    .sum();
                if ib_sum > 0 {
                    node.traffic_down_bytes = ib_sum;
                }
            }
        }
    }
    Ok(Json(nodes))
}

#[derive(Debug, serde::Deserialize)]
pub struct UpdateNodeRequest {
    pub name: String,
    pub address: String,
    pub api_port: u16,
    #[serde(default)]
    pub tags: Vec<String>,
    pub country_code: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

pub async fn update_node(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateNodeRequest>,
) -> Result<Json<NodeRecord>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let name = req.name.trim();
    let address = req.address.trim();
    if name.is_empty() || address.is_empty() {
        return Err(ApiError::BadRequest("name and address are required".to_owned()));
    }
    let tags_json = serde_json::to_string(&req.tags).unwrap_or_else(|_| "[]".to_owned());
    let updated = state
        .db
        .update_node_fields(
            id,
            name,
            address,
            req.api_port,
            &tags_json,
            req.country_code.as_deref(),
            req.lat,
            req.lon,
        )
        .await?;
    if !updated {
        return Err(ApiError::NotFound("node not found".to_owned()));
    }
    let nodes = state.db.list_nodes().await?;
    let node = nodes
        .into_iter()
        .find(|n| n.id == id)
        .ok_or_else(|| ApiError::NotFound("node not found".to_owned()))?;
    Ok(Json(node))
}

pub async fn create_node(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut req): Json<CreateNodeRequest>,
) -> Result<(StatusCode, Json<NodeRecord>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.name.trim().is_empty() || req.address.trim().is_empty() {
        return Err(ApiError::BadRequest("node name and address are required".to_owned()));
    }
    let missing_cc = req
        .country_code
        .as_deref()
        .map_or("", str::trim)
        .is_empty();
    if (missing_cc || req.lat.is_none() || req.lon.is_none())
        && let Some(info) = lookup_geoip(Some(req.address.trim())).await
    {
        if missing_cc {
            req.country_code = Some(info.country_code);
        }
        if req.lat.is_none() {
            req.lat = Some(info.lat);
        }
        if req.lon.is_none() {
            req.lon = Some(info.lon);
        }
    }
    if let Some(cc) = req.country_code.as_mut() {
        let normalized = cc.trim().to_ascii_uppercase();
        if normalized.is_empty() {
            req.country_code = None;
        } else {
            *cc = normalized;
        }
    }
    let created = state.db.create_node(&req).await?;
    state.events.publish_alert(
        AlertSeverity::Info,
        "Node Registered",
        format!("Edge node '{}' ({}) added to fleet", created.name, created.address),
    );
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_node(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if !state.db.delete_node(id).await? {
        return Err(ApiError::NotFound(
            "node not found or local primary node cannot be deleted".to_owned(),
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn agent_heartbeat(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<AgentHeartbeatRequest>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let updated = state
        .db
        .touch_node_heartbeat(
            &req.node_name,
            req.active_connections,
            req.cpu_percent,
            req.memory_used_bytes,
        )
        .await?;
    if !updated {
        return Err(ApiError::NotFound("node not registered".to_owned()));
    }
    state.update_node_online_users(&req.node_name, req.online_users);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn agent_traffic_report(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<AgentTrafficReportRequest>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let mut node_up: u64 = 0;
    let mut node_down: u64 = 0;
    for item in req.users {
        node_up = node_up.saturating_add(item.bytes_up);
        node_down = node_down.saturating_add(item.bytes_down);
        if item.bytes_up == 0 && item.bytes_down == 0 {
            continue;
        }
        if let Ok(Some((user_id, status, limit, used))) = state
            .db
            .record_user_traffic_delta(&item.name, item.bytes_up, item.bytes_down)
            .await
            && status == "active"
            && limit > 0
            && used >= limit
        {
            let _ = state.db.update_user_status(user_id, "limited").await;
            let _ = state.zurvan.api.remove_user(&item.name).await;
            state.events.publish_alert(
                AlertSeverity::Warning,
                "Quota Exceeded",
                format!(
                    "User '{}' reached traffic cap via node '{}' and was suspended",
                    item.name, req.node_name
                ),
            );
        }
    }
    if node_up == 0 && node_down == 0 {
        for item in &req.inbounds {
            node_up = node_up.saturating_add(item.bytes_up);
            node_down = node_down.saturating_add(item.bytes_down);
        }
    }
    if node_up > 0 || node_down > 0 {
        let _ = state
            .db
            .record_node_traffic_delta(&req.node_name, node_up, node_down)
            .await;
    }
    for item in req.inbounds {
        if item.bytes_up == 0 && item.bytes_down == 0 {
            continue;
        }
        if let Ok(Some((inbound_id, is_enabled, limit, used))) = state
            .db
            .record_inbound_traffic_delta(&item.name, item.bytes_up, item.bytes_down)
            .await
            && is_enabled
            && limit > 0
            && used >= limit
        {
            let _ = state.db.set_inbound_enabled(inbound_id, false).await;
            state.events.publish_alert(
                AlertSeverity::Warning,
                "Inbound Traffic Cap Reached",
                format!(
                    "Inbound '{}' reached its total flow cap via node '{}' and was disabled",
                    item.name, req.node_name
                ),
            );
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn trace_route(
    State(state): State<AppState>,
    _auth: AuthContext,
    Json(req): Json<RouteTraceRequest>,
) -> Result<Json<RouteTraceResponse>, ApiError> {
    let rules = state.db.list_routing_rules().await?;
    let outbounds = state.db.list_outbounds().await?;
    let default_tag = outbounds
        .iter()
        .find(|o| o.is_default)
        .map_or_else(|| "direct".to_owned(), |o| o.tag.clone());

    let domain = req.domain.as_deref().unwrap_or("").trim().to_ascii_lowercase();
    let ip = req.ip.as_deref().unwrap_or("").trim();
    let proto = req.protocol.as_deref().unwrap_or("").trim().to_ascii_lowercase();

    for rule in rules.into_iter().filter(|r| r.is_enabled) {
        let m: Value = serde_json::from_str(&rule.match_json).unwrap_or(Value::Null);
        if !domain.is_empty()
            && let Some(suffixes) = m.get("domain_suffix").and_then(Value::as_array)
            && suffixes
                .iter()
                .filter_map(Value::as_str)
                .any(|s| domain.ends_with(&s.to_ascii_lowercase()))
        {
            return Ok(Json(RouteTraceResponse {
                matched_rule_name: Some(rule.name),
                matched_priority: Some(rule.priority),
                outbound_tag: rule.outbound_tag,
                reason: format!("Matched domain_suffix rule for '{domain}'"),
            }));
        }
        if !ip.is_empty()
            && let Some(cidrs) = m.get("ip_cidr").and_then(Value::as_array)
            && cidrs.iter().filter_map(Value::as_str).any(|c| {
                let prefix = c.split('/').next().unwrap_or("");
                !prefix.is_empty() && ip.starts_with(prefix.trim_end_matches('0').trim_end_matches('.'))
            })
        {
            return Ok(Json(RouteTraceResponse {
                matched_rule_name: Some(rule.name),
                matched_priority: Some(rule.priority),
                outbound_tag: rule.outbound_tag,
                reason: format!("Matched ip_cidr rule for '{ip}'"),
            }));
        }
        if !proto.is_empty()
            && let Some(protos) = m.get("protocol").and_then(Value::as_array)
            && protos
                .iter()
                .filter_map(Value::as_str)
                .any(|p| p.eq_ignore_ascii_case(&proto))
        {
            return Ok(Json(RouteTraceResponse {
                matched_rule_name: Some(rule.name),
                matched_priority: Some(rule.priority),
                outbound_tag: rule.outbound_tag,
                reason: format!("Matched sniffed protocol '{proto}'"),
            }));
        }
    }

    Ok(Json(RouteTraceResponse {
        matched_rule_name: None,
        matched_priority: None,
        outbound_tag: default_tag,
        reason: "No explicit rule matched; fell through to default final outbound".to_owned(),
    }))
}

pub async fn list_firewall_bans(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<FirewallBanRecord>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    Ok(Json(state.db.list_firewall_bans().await?))
}

fn validate_ip_or_cidr(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if let Some((ip_part, prefix_part)) = trimmed.split_once('/') {
        let ip: std::net::IpAddr = ip_part
            .parse()
            .map_err(|_| ApiError::BadRequest("invalid IP address in CIDR".to_owned()))?;
        let prefix: u8 = prefix_part
            .parse()
            .map_err(|_| ApiError::BadRequest("invalid CIDR prefix length".to_owned()))?;
        let max_prefix = if ip.is_ipv4() { 32 } else { 128 };
        if prefix > max_prefix {
            return Err(ApiError::BadRequest("CIDR prefix out of range".to_owned()));
        }
        Ok(format!("{ip}/{prefix}"))
    } else {
        let ip: std::net::IpAddr = trimmed
            .parse()
            .map_err(|_| ApiError::BadRequest("ip_address must be a valid IPv4/IPv6 address or CIDR".to_owned()))?;
        Ok(ip.to_string())
    }
}

pub async fn create_firewall_ban(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateFirewallBanRequest>,
) -> Result<(StatusCode, Json<FirewallBanRecord>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let normalized_ip = validate_ip_or_cidr(&req.ip_address)?;
    let expires_at = req
        .ttl_minutes
        .filter(|&m| m > 0)
        .map(|m| Utc::now() + Duration::minutes(i64::from(m)));
    let created = state
        .db
        .create_firewall_ban(&normalized_ip, &req.reason, expires_at)
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_firewall_ban(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if !state.db.delete_firewall_ban(id).await? {
        return Err(ApiError::NotFound("ban record not found".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn nftables_preview(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<NftablesPreviewResponse>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let inbounds = state.db.list_inbounds().await?;
    let bans = state.db.list_firewall_bans().await?;

    let mut script = String::from(
        "table inet didvan_guard {\n  chain input {\n    type filter hook input priority 0; policy accept;\n",
    );
    for ban in &bans {
        if let Ok(clean) = validate_ip_or_cidr(&ban.ip_address) {
            let family = if clean.contains(':') { "ip6" } else { "ip" };
            let _ = writeln!(script, "    {family} saddr {clean} drop");
        }
    }
    let mut port_count = 0usize;
    let mut hop_redirects: Vec<(String, u16)> = Vec::new();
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
        port_count += 1;
        if ib.protocol == "hysteria2"
            && let Ok(settings) = serde_json::from_str::<Value>(&ib.settings_json)
            && let Some(raw_hop) = settings
                .get("port_hopping")
                .or_else(|| settings.get("ports"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            for range in raw_hop.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if range.chars().all(|c| c.is_ascii_digit() || c == '-') {
                    let _ = writeln!(script, "    udp dport {range} accept");
                    hop_redirects.push((range.to_owned(), ib.port));
                }
            }
        }
    }
    script.push_str("  }\n}\n");
    if !hop_redirects.is_empty() {
        script.push_str(
            "\ntable inet didvan_hy2_hop {\n  chain prerouting {\n    type nat hook prerouting priority dstnat; policy accept;\n",
        );
        for (range, port) in hop_redirects {
            let _ = writeln!(script, "    udp dport {range} redirect to :{port}");
        }
        script.push_str("  }\n}\n");
    }

    Ok(Json(NftablesPreviewResponse { script, port_count }))
}

pub async fn update_user(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateUserRequest>,
) -> Result<Json<UserRecord>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let existing = state
        .db
        .get_user_by_id(id)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_owned()))?;
    if auth.admin.role == AdminRole::Reseller && existing.owner_admin_id != Some(auth.admin.id) {
        return Err(ApiError::Forbidden("resellers can only update their own users".to_owned()));
    }
    let limit_bytes = req
        .traffic_limit_gb
        .map(|gb| i64::try_from(gb.saturating_mul(1024 * 1024 * 1024)).unwrap_or(i64::MAX));
    if auth.admin.role == AdminRole::Reseller
        && let Some(new_limit) = limit_bytes
        && let Some(quota) = state.db.get_reseller_quota(auth.admin.id).await?
    {
        let (_, used_bytes) = state.db.get_reseller_usage(auth.admin.id).await?;
        let projected = used_bytes
            .saturating_sub(existing.traffic_limit_bytes)
            .saturating_add(new_limit);
        let max_bytes = quota.max_traffic_gb.saturating_mul(1024 * 1024 * 1024);
        if max_bytes > 0 && projected > max_bytes {
            return Err(ApiError::Forbidden(format!(
                "reseller traffic allocation exceeds quota ({} GB)",
                quota.max_traffic_gb
            )));
        }
    }
    let expire_at = req
        .expire_days
        .filter(|&d| d > 0)
        .map(|d| Utc::now() + Duration::days(i64::from(d)));
    let new_token = if req.rotate_token.unwrap_or(false) {
        Some(password::generate_token())
    } else {
        None
    };

    let mut updated = state
        .db
        .update_user_details(
            id,
            req.email.as_deref(),
            req.status.as_deref(),
            limit_bytes,
            expire_at,
            req.ip_limit,
            req.reset_strategy.as_deref(),
            new_token.as_deref(),
        )
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_owned()))?;

    let prev_group_ids = if req.group_ids.is_some() {
        state.db.list_user_group_ids(updated.id).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let prev_group_ibs = if req.group_ids.is_some() {
        state.db.list_inbound_ids_for_groups(&prev_group_ids).await.unwrap_or_default()
    } else {
        Vec::new()
    };

    if let Some(ref group_ids) = req.group_ids {
        let _ = state.db.replace_user_groups(updated.id, group_ids).await;
        updated.group_ids = state.db.list_user_group_ids(updated.id).await.unwrap_or_default();
    } else {
        updated.group_ids = state.db.list_user_group_ids(updated.id).await.unwrap_or_default();
    }

    if let Some(ref inbound_ids) = req.inbound_ids
        && let Ok(cred_enc) = state.vault.encrypt(&updated.id.to_string())
    {
        let mut effective = inbound_ids.clone();
        if let Ok(group_ibs) = state.db.list_inbound_ids_for_groups(&updated.group_ids).await {
            for ib_id in group_ibs {
                if !effective.contains(&ib_id) {
                    effective.push(ib_id);
                }
            }
        }
        let _ = state
            .db
            .replace_user_inbounds(updated.id, &effective, &cred_enc)
            .await;
    } else if req.group_ids.is_some()
        && let Ok(cred_enc) = state.vault.encrypt(&updated.id.to_string())
    {
        let next_group_ibs = state
            .db
            .list_inbound_ids_for_groups(&updated.group_ids)
            .await
            .unwrap_or_default();
        let to_add: Vec<Uuid> = next_group_ibs
            .iter()
            .copied()
            .filter(|ib| !prev_group_ibs.contains(ib))
            .collect();
        let to_remove: Vec<Uuid> = prev_group_ibs
            .iter()
            .copied()
            .filter(|ib| !next_group_ibs.contains(ib))
            .collect();
        let _ = state
            .db
            .sync_user_group_inbounds(updated.id, &cred_enc, &to_add, &to_remove)
            .await;
    }

    sync_user_live_remove(&state, &updated.username).await;
    if matches!(updated.status.as_str(), "active" | "on_hold") {
        sync_user_live_add(&state, updated.id).await;
    }

    Ok(Json(updated))
}

pub async fn user_inbound_bindings(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Uuid>>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let ids = state.db.list_user_inbound_ids(id).await?;
    Ok(Json(ids))
}

pub async fn traffic_rollups(
    State(state): State<AppState>,
    _auth: AuthContext,
    Query(query): Query<RollupQuery>,
) -> Result<Json<Vec<TrafficRollupPoint>>, ApiError> {
    let entity_type = query.entity_type.as_deref().unwrap_or("user");
    let resolution = query.resolution.as_deref().unwrap_or("hourly");
    let limit = query.limit.unwrap_or(48);
    let points = state
        .db
        .query_traffic_rollups(entity_type, resolution, limit)
        .await?;
    Ok(Json(points))
}

pub async fn traffic_summary(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<TrafficSummaryResponse>, ApiError> {
    let (total_up_bytes, total_down_bytes) = state.db.total_traffic_summary().await?;
    let online_map = state.online_users_snapshot();
    let online_users = online_map.len();
    let active_connections: usize = online_map.values().map(|&c| c as usize).sum();
    Ok(Json(TrafficSummaryResponse {
        total_up_bytes,
        total_down_bytes,
        total_bytes: total_up_bytes.saturating_add(total_down_bytes),
        online_users,
        active_connections,
    }))
}

pub async fn agent_sync(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<AgentSyncResponse>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let config_toml = synthesize_current_config(&state).await?;
    let config_hash = password::sha256_hex(&config_toml);
    Ok(Json(AgentSyncResponse {
        config_toml,
        config_hash,
    }))
}

pub async fn apply_firewall(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<FirewallApplyResponse>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let preview = nftables_preview(State(state), auth).await?.0;
    let output = tokio::process::Command::new("nft")
        .arg("-f")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn();

    let Ok(mut child) = output else {
        return Ok(Json(FirewallApplyResponse {
            applied: false,
            message: "nft binary not found on host; preview generated only".to_owned(),
            rules_preview: preview.script,
        }));
    };

    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(preview.script.as_bytes()).await;
    }

    match child.wait_with_output().await {
        Ok(res) if res.status.success() => Ok(Json(FirewallApplyResponse {
            applied: true,
            message: format!("Applied nftables ruleset ({} inbound ports)", preview.port_count),
            rules_preview: preview.script,
        })),
        Ok(res) => Ok(Json(FirewallApplyResponse {
            applied: false,
            message: format!(
                "nft exited with {}: {}",
                res.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&res.stderr).trim()
            ),
            rules_preview: preview.script,
        })),
        Err(err) => Ok(Json(FirewallApplyResponse {
            applied: false,
            message: format!("failed to run nft: {err}"),
            rules_preview: preview.script,
        })),
    }
}

pub async fn prometheus_metrics(State(state): State<AppState>) -> Response {
    let mut sys = System::new();
    sys.refresh_cpu_usage();
    sys.refresh_memory();

    let users_total = state.db.list_users().await.map_or(0, |v| v.len());
    let inbounds_total = state.db.list_inbounds().await.map_or(0, |v| v.len());
    let nodes = state.db.list_nodes().await.unwrap_or_default();
    let nodes_online = nodes.iter().filter(|n| n.status == "online").count();
    let active_bans = state.db.list_firewall_bans().await.map_or(0, |v| v.len());

    let mut out = String::new();
    let _ = writeln!(out, "# TYPE didvan_host_cpu_percent gauge");
    let _ = writeln!(out, "didvan_host_cpu_percent {:.2}", sys.global_cpu_usage());
    let _ = writeln!(out, "# TYPE didvan_host_memory_used_bytes gauge");
    let _ = writeln!(out, "didvan_host_memory_used_bytes {}", sys.used_memory());
    let _ = writeln!(out, "# TYPE didvan_users_total gauge");
    let _ = writeln!(out, "didvan_users_total {users_total}");
    let _ = writeln!(out, "# TYPE didvan_inbounds_total gauge");
    let _ = writeln!(out, "didvan_inbounds_total {inbounds_total}");
    let _ = writeln!(out, "# TYPE didvan_nodes_online gauge");
    let _ = writeln!(out, "didvan_nodes_online {nodes_online}");
    let _ = writeln!(out, "# TYPE didvan_active_bans gauge");
    let _ = writeln!(out, "didvan_active_bans {active_bans}");

    let mut resp = out.into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
    );
    resp
}


#[derive(Debug, Deserialize)]
pub struct AutoInstallNodeRequest {
    pub name: String,
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: u16,
    #[serde(default = "default_ssh_user")]
    pub ssh_username: String,
    pub ssh_password: String,
    #[serde(default = "default_agent_api_port")]
    pub api_port: u16,
    #[serde(default)]
    pub tags: Vec<String>,
    pub country_code: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub controller_url: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct AutoInstallNodeResponse {
    pub success: bool,
    pub node: NodeRecord,
    pub message: String,
    pub log: String,
}

fn default_ssh_port() -> u16 {
    22
}
fn default_ssh_user() -> String {
    "root".to_owned()
}
fn default_agent_api_port() -> u16 {
    9090
}

fn is_safe_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
}

fn is_safe_url(s: &str) -> bool {
    (s.starts_with("http://") || s.starts_with("https://"))
        && s.len() <= 256
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '.' | '-' | '_' | ':' | '/' | '?' | '=' | '&')
        })
}

pub async fn auto_install_node(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<AutoInstallNodeRequest>,
) -> Result<(StatusCode, Json<AutoInstallNodeResponse>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let name = req.name.trim().to_owned();
    let host = req.host.trim().to_owned();
    let ssh_user = req.ssh_username.trim().to_owned();
    let controller_url = req
        .controller_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches('/').to_owned())
        .ok_or_else(|| ApiError::BadRequest("controller_url is required".to_owned()))?;

    if !is_safe_token(&name) {
        return Err(ApiError::BadRequest(
            "Node name may only contain letters, digits, '-', '_', '.'".to_owned(),
        ));
    }
    if !is_safe_token(&host) {
        return Err(ApiError::BadRequest("Invalid server IP or hostname".to_owned()));
    }
    if !is_safe_token(&ssh_user) {
        return Err(ApiError::BadRequest("Invalid SSH username".to_owned()));
    }
    if req.ssh_password.is_empty() {
        return Err(ApiError::BadRequest("SSH password is required".to_owned()));
    }
    if req.ssh_port == 0 || req.api_port == 0 {
        return Err(ApiError::BadRequest("Ports must be between 1 and 65535".to_owned()));
    }
    if !is_safe_url(&controller_url) {
        return Err(ApiError::BadRequest("Invalid controller URL".to_owned()));
    }

    // Create a dedicated scoped API key for this edge node's didvan-agent
    let raw_secret = password::generate_token();
    let raw_token = format!("dv_live_{raw_secret}");
    let prefix: String = raw_token.chars().take(14).collect();
    let hash = password::sha256_hex(&raw_token);
    let key_name = format!("auto-node-{name}");
    let created_key = state
        .db
        .create_api_key(&key_name, &prefix, &hash, "full_admin", Some(auth.admin.id))
        .await?;

    // Build remote installer script (runs cleanly on Ubuntu/Debian amd64/arm64)
    let remote_script = format!(
        r#"set -euo pipefail
echo "[1/5] Checking architecture & tools..."
ARCH="$(uname -m)"
case "$ARCH" in
  x86_64|amd64) ASSET_ARCH="amd64" ;;
  aarch64|arm64) ASSET_ARCH="arm64" ;;
  *) echo "Unsupported architecture: $ARCH"; exit 1 ;;
esac
if ! command -v curl >/dev/null 2>&1 || ! command -v tar >/dev/null 2>&1; then
  if command -v apt-get >/dev/null 2>&1; then
    DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq curl tar ca-certificates >/dev/null
  fi
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "[2/5] Downloading latest Zurvan Core ($ASSET_ARCH)..."
Z_URL="$(curl -fsSL -H 'User-Agent: Didvan-Installer' 'https://api.github.com/repos/Zurvan-Core/Zurvan/releases/latest' | grep -oE 'https://github\.com/Zurvan-Core/Zurvan/releases/download/[^"]*/zurvan-linux-'"$ASSET_ARCH"'\.tar\.gz' | head -n 1 || true)"
if [ -z "$Z_URL" ]; then
  Z_URL="https://github.com/Zurvan-Core/Zurvan/releases/latest/download/zurvan-linux-$ASSET_ARCH.tar.gz"
fi
curl -fsSL -o "$TMP_DIR/zurvan.tar.gz" "$Z_URL"
tar -xzf "$TMP_DIR/zurvan.tar.gz" -C "$TMP_DIR"
Z_BIN="$(find "$TMP_DIR" -maxdepth 3 -type f -name 'zurvan' | head -n 1)"
[ -n "$Z_BIN" ] || {{ echo "zurvan binary not found in archive"; exit 1; }}
install -m 0755 "$Z_BIN" /usr/local/bin/zurvan

echo "[3/5] Downloading latest Didvan Agent ($ASSET_ARCH)..."
D_URL="https://github.com/Zurvan-Core/Didvan/releases/latest/download/didvan-linux-$ASSET_ARCH.tar.gz"
curl -fsSL -o "$TMP_DIR/didvan.tar.gz" "$D_URL"
mkdir -p "$TMP_DIR/didvan"
tar -xzf "$TMP_DIR/didvan.tar.gz" -C "$TMP_DIR/didvan"
A_BIN="$(find "$TMP_DIR/didvan" -maxdepth 3 -type f -name 'didvan-agent' | head -n 1)"
[ -n "$A_BIN" ] || {{ echo "didvan-agent binary not found in archive"; exit 1; }}
install -m 0755 "$A_BIN" /usr/local/bin/didvan-agent

echo "[4/5] Configuring systemd services..."
mkdir -p /etc/didvan-edge
if [ ! -f /etc/didvan-edge/zurvan.toml ]; then
  cat >/etc/didvan-edge/zurvan.toml <<'TOML'
[log]
level = "info"
format = "compact"

[api]
rest_listen = "127.0.0.1:{api_port}"
TOML
fi

cat >/etc/systemd/system/didvan-zurvan.service <<'UNIT'
[Unit]
Description=Zurvan Core (Managed by Didvan)
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=/usr/local/bin/zurvan run -c /etc/didvan-edge/zurvan.toml
Restart=on-failure
RestartSec=3
LimitNOFILE=1048576

[Install]
WantedBy=multi-user.target
UNIT

cat >/etc/systemd/system/didvan-agent.service <<'UNIT'
[Unit]
Description=Didvan Edge Node Agent
After=network-online.target didvan-zurvan.service
Wants=network-online.target

[Service]
Type=simple
ExecStart=/usr/local/bin/didvan-agent --controller-url {controller_url} --node-name {name} --api-key {raw_token} --zurvan-api-url http://127.0.0.1:{api_port} --zurvan-config-path /etc/didvan-edge/zurvan.toml
Restart=always
RestartSec=5
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
UNIT

chmod 0600 /etc/systemd/system/didvan-agent.service
systemctl daemon-reload
systemctl enable --now didvan-zurvan.service >/dev/null 2>&1 || systemctl restart didvan-zurvan.service
systemctl enable --now didvan-agent.service >/dev/null 2>&1 || systemctl restart didvan-agent.service
sleep 2

echo "[5/5] Verifying services..."
Z_STAT="$(systemctl is-active didvan-zurvan.service || true)"
A_STAT="$(systemctl is-active didvan-agent.service || true)"
echo "zurvan=$Z_STAT agent=$A_STAT"
if [ "$Z_STAT" != "active" ] || [ "$A_STAT" != "active" ]; then
  journalctl -u didvan-zurvan.service -u didvan-agent.service -n 15 --no-pager || true
  exit 1
fi
echo "OK: Edge node {name} installed and connected."
"#,
        api_port = req.api_port,
        controller_url = controller_url,
        name = name,
        raw_token = raw_token,
    );

    // Prepare temporary SSH_ASKPASS script (wiped immediately after command completes)
    let askpass_path = std::env::temp_dir().join(format!("dv-askpass-{}.sh", Uuid::new_v4()));
    let pass_file = std::env::temp_dir().join(format!("dv-pw-{}", Uuid::new_v4()));
    let write_res = async {
        tokio::fs::write(&pass_file, req.ssh_password.as_bytes()).await?;
        let askpass_body = format!("#!/bin/sh\ncat '{}'\n", pass_file.to_string_lossy());
        tokio::fs::write(&askpass_path, askpass_body).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&pass_file, std::fs::Permissions::from_mode(0o600)).await?;
            tokio::fs::set_permissions(&askpass_path, std::fs::Permissions::from_mode(0o700)).await?;
        }
        Ok::<(), std::io::Error>(())
    }
    .await;

    if let Err(e) = write_res {
        let _ = state.db.delete_api_key(created_key.id).await;
        let _ = tokio::fs::remove_file(&pass_file).await;
        let _ = tokio::fs::remove_file(&askpass_path).await;
        return Err(ApiError::Internal(format!("Failed to prepare SSH auth: {e}")));
    }

    let ssh_target = format!("{ssh_user}@{host}");
    let mut cmd = tokio::process::Command::new("ssh");
    cmd.args([
        "-p",
        &req.ssh_port.to_string(),
        "-o",
        "StrictHostKeyChecking=no",
        "-o",
        "UserKnownHostsFile=/dev/null",
        "-o",
        "ConnectTimeout=15",
        "-o",
        "NumberOfPasswordPrompts=1",
        "-o",
        "PreferredAuthentications=password,keyboard-interactive",
        &ssh_target,
        "bash -s",
    ])
    .env("SSH_ASKPASS", &askpass_path)
    .env("SSH_ASKPASS_REQUIRE", "force")
    .env("DISPLAY", "none:0")
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped());

    let ssh_exec = tokio::time::timeout(StdDuration::from_secs(180), async {
        let mut child = cmd.spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            use tokio::io::AsyncWriteExt;
            let _ = stdin.write_all(remote_script.as_bytes()).await;
            let _ = stdin.shutdown().await;
        }
        child.wait_with_output().await
    })
    .await;

    // Immediately shred temporary credential files
    let _ = tokio::fs::remove_file(&pass_file).await;
    let _ = tokio::fs::remove_file(&askpass_path).await;

    let output = match ssh_exec {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => {
            let _ = state.db.delete_api_key(created_key.id).await;
            return Err(ApiError::Internal(format!("SSH execution failed: {e}")));
        }
        Err(_) => {
            let _ = state.db.delete_api_key(created_key.id).await;
            return Err(ApiError::Internal("SSH installation timed out after 180s".to_owned()));
        }
    };

    let combined_log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .replace(&req.ssh_password, "***")
    .replace(&raw_token, "***");

    if !output.status.success() {
        let _ = state.db.delete_api_key(created_key.id).await;
        return Err(ApiError::Internal(format!(
            "Remote installation failed:\n{}",
            combined_log.chars().take(1500).collect::<String>()
        )));
    }

    // Register node in DB with GeoIP auto-fill
    let mut create_req = CreateNodeRequest {
        name: name.clone(),
        address: host.clone(),
        api_port: req.api_port,
        tags: req.tags,
        country_code: req.country_code,
        lat: req.lat,
        lon: req.lon,
    };
    let missing_cc = create_req
        .country_code
        .as_deref()
        .map_or("", str::trim)
        .is_empty();
    if (missing_cc || create_req.lat.is_none() || create_req.lon.is_none())
        && let Some(info) = lookup_geoip(Some(host.as_str())).await
    {
        if missing_cc {
            create_req.country_code = Some(info.country_code);
        }
        if create_req.lat.is_none() {
            create_req.lat = Some(info.lat);
        }
        if create_req.lon.is_none() {
            create_req.lon = Some(info.lon);
        }
    }
    if let Some(cc) = create_req.country_code.as_mut() {
        let norm = cc.trim().to_ascii_uppercase();
        if norm.is_empty() {
            create_req.country_code = None;
        } else {
            *cc = norm;
        }
    }

    let created = state.db.create_node(&create_req).await?;
    state.events.publish_alert(
        AlertSeverity::Info,
        "Edge Node Auto-Installed",
        format!("Node '{}' ({}) installed via SSH and joined fleet", created.name, created.address),
    );

    Ok((
        StatusCode::CREATED,
        Json(AutoInstallNodeResponse {
            success: true,
            node: created,
            message: format!("Edge node '{name}' installed and connected"),
            log: combined_log,
        }),
    ))
}
