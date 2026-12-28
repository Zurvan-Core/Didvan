use std::collections::HashMap;
use std::fmt::Write;
use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;
use std::time::{Duration as StdDuration, Instant};

use axum::Json;
use axum::extract::{ConnectInfo, Extension, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{Duration, Utc};
use didvan_shared::{
    AdminRole, AgentHeartbeatRequest, AgentSyncResponse, AgentTrafficReportRequest, AlertSeverity,
    BulkUserActionRequest, CreateFirewallBanRequest, CreateNodeRequest,
    CreateNotificationChannelRequest, CreatePlanPresetRequest, CreateUserRequest,
    FirewallApplyResponse, FirewallBanRecord, NftablesPreviewResponse, NodeRecord,
    NotificationChannelView, PlanPresetRecord, ResellerQuotaView, RouteTraceRequest,
    RouteTraceResponse, TrafficRollupPoint, TrafficSummaryResponse, UpdateUserRequest,
    UpsertResellerQuotaRequest, UserRecord,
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
use crate::sync::{sync_user_live_add, sync_user_live_remove};

#[derive(Debug, Deserialize)]
pub struct RollupQuery {
    pub entity_type: Option<String>,
    pub resolution: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct UserQuery {
    username: Option<String>,
}

pub async fn list_users(
    Query(query): Query<UserQuery>,
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<UserRecord>>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let mut users = if auth.admin.role == AdminRole::Reseller {
        state.db.list_users_by_owner(auth.admin.id).await?
    } else {
        state.db.list_users().await?
    };
    if let Some(name) = query.username {
        users.retain(|u| u.username == name);
    }
    let online_map = state.online_users_snapshot();
    for u in &mut users {
        if let Some(&conns) = online_map.get(&u.username) {
            u.online = conns > 0;
            u.active_connections = conns;
        }
    }
    Ok(Json(users))
}

fn exact_limit(gb: Option<u64>, bytes: Option<u64>) -> Result<Option<i64>, ApiError> {
    let bad = || ApiError::BadRequest("specify one valid traffic limit in GiB or bytes".into());
    let value = match (gb, bytes) {
        (Some(_), Some(_)) => return Err(bad()),
        (Some(g), None) => g.checked_mul(1 << 30).ok_or_else(bad)?,
        (None, Some(b)) => b,
        _ => return Ok(None),
    };
    Ok(Some(i64::try_from(value).map_err(|_| bad())?))
}

fn expiry(
    days: Option<u32>,
    at: Option<chrono::DateTime<Utc>>,
) -> Result<Option<chrono::DateTime<Utc>>, ApiError> {
    let bad = || ApiError::BadRequest("specify one valid future expiry".into());
    if let Some(at) = at {
        if days.is_some() || at <= Utc::now() {
            return Err(bad());
        }
        return Ok(Some(at));
    }
    days.filter(|d| *d > 0)
        .map(|d| {
            Utc::now()
                .checked_add_signed(Duration::try_days(i64::from(d)).ok_or_else(bad)?)
                .ok_or_else(bad)
        })
        .transpose()
}

async fn replay(
    state: &AppState,
    owner: Uuid,
    req: &CreateUserRequest,
    payload: &str,
) -> Result<Option<UserRecord>, ApiError> {
    let Some(op) = req.operation_id else {
        return Ok(None);
    };
    let Some((original, user)) = state.db.provisioning_result(owner, op).await? else {
        return Ok(None);
    };
    if original != payload {
        return Err(ApiError::Conflict("operation payload changed".into()));
    }
    let id = user
        .and_then(|s| Uuid::parse_str(&s).ok())
        .ok_or_else(|| ApiError::Conflict("original user was deleted".into()))?;
    let result = state
        .db
        .get_user_by_id(id)
        .await?
        .filter(|u| u.owner_admin_id == Some(owner))
        .ok_or_else(|| ApiError::Conflict("original user is unavailable".into()))?;
    Ok(Some(result))
}

async fn check_reseller_budget(
    state: &AppState,
    auth: &AuthContext,
    limit_bytes: i64,
) -> Result<(), ApiError> {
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
        if max_bytes > 0 && (limit_bytes == 0 || used_bytes.saturating_add(limit_bytes) > max_bytes)
        {
            return Err(ApiError::Forbidden(format!(
                "reseller traffic allocation exceeds quota ({} GB)",
                quota.max_traffic_gb
            )));
        }
    }
    Ok(())
}

type UserTiming = (&'static str, Option<chrono::DateTime<Utc>>, Option<i64>);

fn user_timing(req: &CreateUserRequest) -> Result<UserTiming, ApiError> {
    let exact = if let Some(sec) = req.lifetime_seconds {
        if sec <= 0
            || req.expire_at.is_some()
            || req.expire_days.is_some()
            || req.on_hold_days.is_some()
        {
            return Err(ApiError::BadRequest(
                "invalid or conflicting lifetime".into(),
            ));
        }
        Some(
            Duration::try_seconds(sec)
                .and_then(|d| Utc::now().checked_add_signed(d))
                .ok_or_else(|| ApiError::BadRequest("lifetime overflow".into()))?,
        )
    } else {
        req.expire_at
    };
    let (status, expire_at, on_hold_secs) = if let Some(hold_days) =
        req.on_hold_days.filter(|&d| d > 0)
    {
        if req.expire_at.is_some() || req.expire_days.unwrap_or(0) > 0 || hold_days > 3_650_000 {
            return Err(ApiError::BadRequest(
                "invalid on-hold duration or conflicting expiry".into(),
            ));
        }
        ("on_hold", None, Some(i64::from(hold_days) * 86_400))
    } else {
        ("active", expiry(req.expire_days, exact)?, None)
    };
    Ok((status, expire_at, on_hold_secs))
}

async fn bind_user(
    state: &AppState,
    auth: &AuthContext,
    req: &CreateUserRequest,
    created: &mut UserRecord,
) -> Result<(), ApiError> {
    let mut effective = req.inbound_ids.clone();
    if !req.group_ids.is_empty() {
        state
            .db
            .replace_user_groups(created.id, &req.group_ids)
            .await?;
        effective.extend(state.db.list_inbound_ids_for_groups(&req.group_ids).await?);
        created.group_ids = state.db.list_user_group_ids(created.id).await?;
    }
    let local = state.db.ensure_local_node().await?;
    let mut ids = req.node_ids.clone();
    if !effective.is_empty() {
        let routes = state.db.list_inbounds().await?;
        let owners: Vec<Uuid> = routes
            .iter()
            .filter(|ib| effective.contains(&ib.id))
            .filter_map(crate::split_pair::pair)
            .map(|p| p.upload)
            .collect();
        if ids.is_empty() {
            if owners.iter().any(|id| *id != local) {
                if owners.len() != effective.len() {
                    return Err(ApiError::BadRequest(
                        "Select owner nodes explicitly for mixed Split-IP plans".into(),
                    ));
                }
                ids = owners;
            }
        } else if owners.iter().any(|id| !ids.contains(id)) {
            return Err(ApiError::BadRequest(
                "Select the upload owner for every paired inbound".into(),
            ));
        }
    }
    if !ids.is_empty() {
        if !crate::sync::managed() || auth.admin.role == AdminRole::Reseller {
            return Err(ApiError::Forbidden(
                "node assignment requires managed mode and administrative access".into(),
            ));
        }
        ids.sort_unstable();
        ids.dedup();
        state.db.allocate_user(created.id, &ids).await?;
    }
    if !effective.is_empty() || !req.group_ids.is_empty() {
        let enc = state
            .vault
            .encrypt(&created.id.to_string())
            .map_err(didvan_db::DbError::from)?;
        state
            .db
            .replace_user_inbounds(created.id, &effective, &enc, &req.inbound_ids)
            .await?;
    }
    Ok(())
}

fn validate_subscription_rate(
    auth: &AuthContext,
    owner: Option<Uuid>,
    rate: Option<u16>,
    cap: Option<i64>,
) -> Result<(), ApiError> {
    if rate.is_none() && cap.is_none() {
        return Ok(());
    }
    if auth.scope.as_deref() == Some("provisioning") {
        auth.require_role(AdminRole::Admin)?;
        if owner != Some(auth.admin.id) {
            return Err(ApiError::Forbidden(
                "Subscription belongs to another owner".into(),
            ));
        }
    } else {
        auth.require_role(AdminRole::SuperAdmin)?;
    }
    validate_rate(rate, cap)
}

fn validate_rate(rate: Option<u16>, cap: Option<i64>) -> Result<(), ApiError> {
    if !crate::sync::managed() || rate.is_some_and(|r| r > 1000) || cap.is_some_and(|v| v <= 0) {
        return Err(ApiError::BadRequest(
            "Managed core, 0–1000 percent and positive raw cap required".into(),
        ));
    }
    Ok(())
}

pub async fn traffic_rates(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<didvan_db::rating::Rates>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    Ok(Json(state.db.rates().await?))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateChange {
    kind: String,
    id: Uuid,
    rate_pct: Option<u16>,
    raw_limit: Option<i64>,
}

pub async fn set_rate(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(change): Json<RateChange>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    validate_rate(change.rate_pct, change.raw_limit)?;
    if change.kind != "users" && change.raw_limit.is_some() {
        return Err(ApiError::BadRequest("raw cap is per subscription".into()));
    }
    let _lock = state.config_lock.lock().await;
    state
        .db
        .set_rate(&change.kind, change.id, change.rate_pct, change.raw_limit)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_user_note(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > 500
        || trimmed
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(ApiError::BadRequest(
            "note must be at most 500 characters without control bytes".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

pub async fn create_user(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateUserRequest>,
) -> Result<(StatusCode, Json<UserRecord>), ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    validate_subscription_rate(&auth, Some(auth.admin.id), req.rate_pct, req.raw_limit)?;
    let username = req.username.trim();
    if username.len() < 2
        || username.len() > 64
        || username == ".."
        || username.chars().any(char::is_control)
    {
        return Err(ApiError::BadRequest(
            "username must be between 2 and 64 characters".to_owned(),
        ));
    }
    let limit_bytes = exact_limit(req.traffic_limit_gb, req.traffic_limit_bytes)?
        .ok_or_else(|| ApiError::BadRequest("traffic limit required".into()))?;
    let _lock = state.config_lock.lock().await;
    let payload = password::sha256_hex(
        &serde_json::to_string(&req).map_err(|e| ApiError::Internal(e.to_string()))?,
    );
    if let Some(result) = replay(&state, auth.admin.id, &req, &payload).await? {
        return Ok((StatusCode::OK, Json(result)));
    }
    if state.db.username_exists(username).await? {
        return Err(ApiError::Conflict("username already exists".into()));
    }
    check_reseller_budget(&state, &auth, limit_bytes).await?;
    let (status, expire_at, on_hold_secs) = user_timing(&req)?;
    state.zurvan.api.health().await?;
    crate::sync::drain_revocations(&state).await?;
    let token = password::generate_token();

    let mut created = state
        .db
        .create_user(
            username,
            req.email.as_deref(),
            "provisioning",
            limit_bytes,
            expire_at,
            on_hold_secs,
            req.ip_limit,
            &token,
            &req.reset_strategy,
            Some(auth.admin.id),
        )
        .await?;
    let note = match req.note.as_deref() {
        Some(raw) => validate_user_note(raw)?,
        None => String::new(),
    };
    let result = async {
        if !note.is_empty() {
            state.db.set_user_note(created.id, &note).await?;
            created.note.clone_from(&note);
        }
        bind_user(&state, &auth, &req, &mut created).await?;
        if auth.scope.as_deref() == Some("provisioning") {
            super::resilience::preflight(&state, &created.sub_token, status).await?;
        }
        if req.rate_pct.is_some() || req.raw_limit.is_some() {
            state
                .db
                .set_rate("users", created.id, req.rate_pct, req.raw_limit)
                .await?;
        }
        state
            .db
            .activate_user(
                created.id,
                status,
                auth.admin.id,
                req.operation_id,
                &payload,
            )
            .await?;
        status.clone_into(&mut created.status);
        sync_user_live_add(&state, created.id).await?;
        Ok::<(), ApiError>(())
    }
    .await;
    if let Err(err) = result {
        crate::sync::rollback_creation(&state, created.id, username).await?;
        return Err(err);
    }
    Ok((StatusCode::CREATED, Json(created)))
}

async fn apply_bulk_quota_or_expiry(
    state: &AppState,
    auth: &AuthContext,
    user: &UserRecord,
    req: &BulkUserActionRequest,
) -> Result<(), ApiError> {
    let id = user.id;
    if req.action == "add_data" {
        let delta_gb = req
            .delta_gb
            .ok_or_else(|| ApiError::BadRequest("delta_gb required".into()))?;
        let delta_bytes = delta_gb
            .checked_mul(1 << 30)
            .ok_or_else(|| ApiError::BadRequest("traffic delta out of range".into()))?;
        let next_limit = user.traffic_limit_bytes.saturating_add(delta_bytes).max(0);
        if auth.admin.role == AdminRole::Reseller
            && delta_bytes > 0
            && let Some(quota) = state.db.get_reseller_quota(auth.admin.id).await?
        {
            let (_, used_bytes) = state.db.get_reseller_usage(auth.admin.id).await?;
            let max_bytes = quota.max_traffic_gb.saturating_mul(1 << 30);
            if max_bytes > 0 && used_bytes.saturating_add(delta_bytes) > max_bytes {
                return Err(ApiError::Forbidden(
                    "reseller traffic quota exceeded".into(),
                ));
            }
        }
        let reactivate =
            user.status == "limited" && (next_limit == 0 || user.traffic_used_bytes < next_limit);
        let _ = state
            .db
            .update_user_details(
                id,
                None,
                reactivate.then_some("active"),
                Some(next_limit),
                user.expire_at,
                None,
                None,
                None,
                None,
                None,
            )
            .await?;
        if reactivate {
            sync_user_live_add(state, id).await?;
        } else if crate::sync::managed() {
            let _ = crate::sync::apply_local(state).await;
        }
        return Ok(());
    }
    let days = req
        .delta_days
        .ok_or_else(|| ApiError::BadRequest("delta_days required".into()))?;
    let now = Utc::now();
    let base = if days >= 0 {
        user.expire_at.map_or(now, |dt| dt.max(now))
    } else {
        user.expire_at.unwrap_or(now)
    };
    let next_expire = base + Duration::days(i64::from(days));
    let reactivate = user.status == "expired" && next_expire > now;
    let _ = state
        .db
        .update_user_details(
            id,
            None,
            reactivate.then_some("active"),
            None,
            Some(next_expire),
            None,
            None,
            None,
            None,
            None,
        )
        .await?;
    if reactivate {
        sync_user_live_add(state, id).await?;
    } else if crate::sync::managed() {
        let _ = crate::sync::apply_local(state).await;
    }
    Ok(())
}

async fn apply_bulk_single(
    state: &AppState,
    auth: &AuthContext,
    user: &UserRecord,
    req: &BulkUserActionRequest,
) -> Result<(), ApiError> {
    let id = user.id;
    if matches!(req.action.as_str(), "delete" | "disable" | "revoke_sub") {
        crate::recovery::journal::record(state, id, &user.sub_token).await?;
    }
    match req.action.as_str() {
        "enable" => {
            let _ = state.db.update_user_status(id, "active").await?;
            if let Err(err) = sync_user_live_add(state, id).await {
                state.db.update_user_status(id, "disabled").await?;
                crate::sync::drain_revocations(state).await?;
                return Err(err);
            }
        }
        "disable" => {
            let _ = state.db.update_user_status(id, "disabled").await?;
            sync_user_live_remove(state, &user.username).await?;
        }
        "reset_traffic" => {
            state.db.reset_user_traffic(id).await?;
            if user.status == "limited" {
                sync_user_live_add(state, id).await?;
            }
        }
        "delete" => {
            let _ = state.db.delete_subscription(id).await?;
            sync_user_live_remove(state, &user.username).await?;
        }
        "revoke_sub" => {
            let token = password::generate_token();
            let _ = state
                .db
                .update_user_details(
                    id,
                    None,
                    None,
                    None,
                    user.expire_at,
                    None,
                    None,
                    Some(&token),
                    None,
                    None,
                )
                .await?;
            if matches!(user.status.as_str(), "active" | "on_hold") {
                if !crate::sync::managed() {
                    let _ = state.zurvan.api.remove_user(&user.username).await;
                }
                sync_user_live_add(state, id).await?;
            }
        }
        "add_data" | "extend_expire" => {
            apply_bulk_quota_or_expiry(state, auth, user, req).await?;
        }
        "assign_groups" => {
            let group_ids = req
                .group_ids
                .clone()
                .ok_or_else(|| ApiError::BadRequest("group_ids required".into()))?;
            let mut updated = user.clone();
            let patch = UpdateUserRequest {
                email: None,
                status: None,
                traffic_limit_gb: None,
                traffic_limit_bytes: None,
                expire_days: None,
                expire_at: None,
                clear_expiry: None,
                ip_limit: None,
                reset_strategy: None,
                rotate_token: None,
                inbound_ids: None,
                group_ids: Some(group_ids),
                rate_pct: None,
                add_raw_bytes: None,
                note: None,
            };
            update_bindings(state, &mut updated, &patch).await?;
            if matches!(user.status.as_str(), "active" | "on_hold") {
                if !crate::sync::managed() {
                    let _ = state.zurvan.api.remove_user(&user.username).await;
                }
                sync_user_live_add(state, id).await?;
            }
        }
        other => {
            return Err(ApiError::BadRequest(format!(
                "unknown bulk action: {other}"
            )));
        }
    }
    Ok(())
}

pub async fn bulk_user_action(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<BulkUserActionRequest>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let _lock = state.config_lock.lock().await;
    let mut users = Vec::new();
    for id in &req.ids {
        let user = state
            .db
            .get_user_by_id(*id)
            .await?
            .ok_or_else(|| ApiError::NotFound("user not found".into()))?;
        if auth.admin.role == AdminRole::Reseller && user.owner_admin_id != Some(auth.admin.id) {
            return Err(ApiError::Forbidden(
                "resellers can only manage their own users".into(),
            ));
        }
        users.push(user);
    }
    for user in &users {
        apply_bulk_single(&state, &auth, user, &req).await?;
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
            "supported channel types are discord, telegram, slack, smtp, email, and webhook"
                .to_owned(),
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
        return Err(ApiError::NotFound(
            "notification channel not found".to_owned(),
        ));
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
    let url = match target
        .map(str::trim)
        .filter(|s| !s.is_empty() && !is_non_public_host(s))
    {
        Some(host) => {
            format!("http://ip-api.com/json/{host}?fields=status,query,countryCode,lat,lon")
        }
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
        let needs_geo = node
            .country_code
            .as_deref()
            .map_or("", str::trim)
            .is_empty()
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
            let updated_addr = if needs_ip {
                Some(info.ip.as_str())
            } else {
                None
            };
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
    Ok(Json(nodes))
}

pub async fn create_node(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut req): Json<CreateNodeRequest>,
) -> Result<(StatusCode, Json<NodeRecord>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    prepare_node(&mut req).await?;
    let created = state.db.create_node(&req).await?;
    state.events.publish_alert(
        AlertSeverity::Info,
        "Node Registered",
        format!(
            "Edge node '{}' ({}) added to fleet",
            created.name, created.address
        ),
    );
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn update_node(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(mut req): Json<CreateNodeRequest>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    prepare_node(&mut req).await?;
    let _lock = state.config_lock.lock().await;
    if !state.db.update_remote_node(id, &req).await? {
        return Err(ApiError::Conflict(
            "Name in use or remote node unavailable".into(),
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn prepare_node(req: &mut CreateNodeRequest) -> Result<(), ApiError> {
    if req.api_port == 0
        || !super::hosts::valid_address(req.address.trim())
        || req.lat.is_some_and(|v| !(-90.0..=90.0).contains(&v))
        || req.lon.is_some_and(|v| !(-180.0..=180.0).contains(&v))
    {
        return Err(ApiError::BadRequest(
            "Invalid node address, port or coordinates".into(),
        ));
    }
    if req.name.trim().is_empty() || req.address.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "node name and address are required".to_owned(),
        ));
    }
    let mut normalized_ips = Vec::new();
    for raw in &req.allowed_ips {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let valid = validate_ip_or_cidr(trimmed)?;
        if !normalized_ips.contains(&valid) {
            normalized_ips.push(valid);
        }
    }
    if normalized_ips.len() > 64 {
        return Err(ApiError::BadRequest(
            "allowed_ips supports at most 64 IP/CIDR entries".to_owned(),
        ));
    }
    req.allowed_ips = normalized_ips;
    let missing_cc = req.country_code.as_deref().map_or("", str::trim).is_empty();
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
    Ok(())
}

pub async fn delete_node(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let _lock = state.config_lock.lock().await;
    if state
        .db
        .list_inbounds()
        .await?
        .iter()
        .any(|ib| crate::split_pair::pair(ib).is_some_and(|p| p.contains(id)))
    {
        return Err(ApiError::Conflict(
            "Remove the Split-IP pairing before deleting this node".into(),
        ));
    }
    if !state.db.delete_node(id).await? {
        return Err(ApiError::NotFound(
            "node not found or local primary node cannot be deleted".to_owned(),
        ));
    }
    state.pending.remove(&id);
    state.applied.remove(&id);
    Ok(StatusCode::NO_CONTENT)
}

fn ip_in_allowlist(caller: IpAddr, rules: &[String]) -> bool {
    let caller = caller.to_canonical();
    rules.iter().any(|rule| {
        let trimmed = rule.trim();
        if let Some((ip_part, prefix_part)) = trimmed.split_once('/') {
            let (Ok(net_ip), Ok(prefix)) = (ip_part.parse::<IpAddr>(), prefix_part.parse::<u8>())
            else {
                return false;
            };
            let net_ip = net_ip.to_canonical();
            match (caller, net_ip) {
                (IpAddr::V4(c), IpAddr::V4(n)) if prefix <= 32 => {
                    if prefix == 0 {
                        true
                    } else {
                        let mask = !0_u32 << (32 - prefix);
                        (u32::from(c) & mask) == (u32::from(n) & mask)
                    }
                }
                (IpAddr::V6(c), IpAddr::V6(n)) if prefix <= 128 => {
                    if prefix == 0 {
                        true
                    } else {
                        let mask = !0_u128 << (128 - prefix);
                        (u128::from(c) & mask) == (u128::from(n) & mask)
                    }
                }
                _ => false,
            }
        } else {
            trimmed
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.to_canonical() == caller)
        }
    })
}

pub(super) async fn agent_node(
    state: &AppState,
    auth: &AuthContext,
    caller_ip: IpAddr,
) -> Result<NodeRecord, ApiError> {
    let id = auth
        .edge
        .ok_or_else(|| ApiError::Forbidden("node-specific credential required".into()))?;
    let node = state
        .db
        .list_nodes()
        .await?
        .into_iter()
        .find(|n| !n.is_local && n.id == id)
        .ok_or_else(|| ApiError::Forbidden("unknown node".into()))?;
    if !node.allowed_ips.is_empty() && !ip_in_allowlist(caller_ip, &node.allowed_ips) {
        let details = serde_json::json!({ "node_name": node.name }).to_string();
        let _ = state
            .db
            .insert_audit_log(
                Some(auth.admin.id),
                Some(&auth.admin.username),
                "agent.ip_rejected",
                "node",
                Some(&node.id.to_string()),
                &caller_ip.to_string(),
                &details,
            )
            .await;
        return Err(ApiError::Forbidden(
            "agent source IP is not in node allowlist".into(),
        ));
    }
    Ok(node)
}

pub async fn node_assignments(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Value>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let _lock = state.config_lock.lock().await;
    let inbounds = state.db.list_inbounds().await?;
    let local_excluded = state.db.local_excluded_inbounds().await?;
    let mut rows = Vec::new();
    for node in state.db.list_nodes().await? {
        let edges = if node.is_local {
            Vec::new()
        } else {
            state.db.edge_inbounds(node.id).await?
        };
        let ids: Vec<_> = inbounds
            .iter()
            .filter(|ib| {
                let assigned = if node.is_local {
                    !local_excluded.contains(&ib.id)
                } else {
                    edges.contains(&ib.id)
                };
                crate::split_pair::select(ib, node.id, assigned)
            })
            .map(|ib| ib.id)
            .collect();
        let enabled: Vec<_> = inbounds
            .iter()
            .filter(|ib| {
                ib.is_enabled && ids.contains(&ib.id) && (node.is_local || ib.protocol == "vless")
            })
            .collect();
        let lease = state.applied.get(&node.id);
        let status = match lease.as_deref() {
            Some(l) if l.matches_inbounds(&enabled) => "applied",
            Some(l) if l.active() => "pending",
            _ => "unconfirmed",
        };
        drop(lease);
        if auth.scope.as_deref() == Some("provisioning") {
            let ids: Vec<_> = enabled
                .iter()
                .filter(|ib| crate::split_pair::pair(ib).is_none_or(|p| p.upload == node.id))
                .map(|ib| ib.id)
                .collect();
            rows.push(serde_json::json!({
                "node_id": node.id, "name": node.name, "is_local": node.is_local,
                "inbound_ids": ids, "status": status
            }));
            continue;
        }
        let users: Vec<_> = state.db.allocations(node.id).await?.into_keys().collect();
        rows.push(serde_json::json!({
            "node_id": node.id, "name": node.name, "is_local": node.is_local,
            "inbound_ids": ids, "user_ids": users, "status": status
        }));
    }
    Ok(Json(serde_json::json!({
        "managed": crate::sync::managed(), "nodes": rows
    })))
}

#[derive(Debug, Deserialize)]
pub struct AssignmentChange {
    node_id: Uuid,
    inbound_id: Uuid,
    enabled: bool,
}

pub async fn edit_assignments(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(changes): Json<Vec<AssignmentChange>>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let lock = state.config_lock.lock().await;
    let nodes = state.db.list_nodes().await?;
    let inbounds = state.db.list_inbounds().await?;
    let mut seen = std::collections::HashSet::new();
    let mut remote_edits = Vec::new();
    let mut local_edits = Vec::new();
    for change in changes {
        let Some(target) = nodes.iter().find(|n| n.id == change.node_id) else {
            return Err(ApiError::BadRequest("Unknown node in assignment".into()));
        };
        if !seen.insert((change.node_id, change.inbound_id)) {
            return Err(ApiError::BadRequest(
                "Duplicate node and inbound pair".into(),
            ));
        }
        let Some(ib) = inbounds
            .iter()
            .find(|ib| ib.id == change.inbound_id && crate::split_pair::pair(ib).is_none())
        else {
            return Err(ApiError::BadRequest(
                "Expected non-paired inbound for node assignment".into(),
            ));
        };
        if target.is_local {
            local_edits.push((change.inbound_id, change.enabled));
        } else {
            if !crate::sync::managed() {
                return Err(ApiError::Conflict("Managed mode required".into()));
            }
            super::cores::check_manual(&state, change.node_id).await?;
            if change.enabled && ib.protocol != "vless" {
                return Err(ApiError::BadRequest(
                    "Expected unique remote node and VLESS inbound pairs".into(),
                ));
            }
            remote_edits.push((change.node_id, change.inbound_id, change.enabled));
        }
    }
    if !remote_edits.is_empty() {
        state.db.edit_edge_inbounds(&remote_edits).await?;
    }
    if !local_edits.is_empty() {
        state.db.edit_local_inbounds(&local_edits).await?;
    }
    drop(lock);
    if !local_edits.is_empty() {
        let _ = crate::sync::auto_sync_zurvan(&state, None, "Local node inbound assignment").await;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn set_edge_inbounds(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(ids): Json<Vec<Uuid>>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let lock = state.config_lock.lock().await;
    let target = state
        .db
        .list_nodes()
        .await?
        .into_iter()
        .find(|n| n.id == id)
        .ok_or_else(|| ApiError::NotFound("node not found".into()))?;
    let inbounds = state.db.list_inbounds().await?;
    if target.is_local {
        if ids.iter().any(|ib_id| {
            !inbounds
                .iter()
                .any(|i| i.id == *ib_id && crate::split_pair::pair(i).is_none())
        }) {
            return Err(ApiError::BadRequest(
                "invalid inbound for local node".into(),
            ));
        }
        let excluded: Vec<Uuid> = inbounds
            .iter()
            .filter(|i| crate::split_pair::pair(i).is_none() && !ids.contains(&i.id))
            .map(|i| i.id)
            .collect();
        state.db.set_local_excluded_inbounds(&excluded).await?;
        drop(lock);
        let _ = crate::sync::auto_sync_zurvan(&state, None, "Local node inbound assignment").await;
        return Ok(StatusCode::NO_CONTENT);
    }
    if ids.iter().any(|ib_id| {
        !inbounds.iter().any(|i| {
            i.id == *ib_id && crate::split_pair::pair(i).is_none() && i.protocol == "vless"
        })
    }) {
        return Err(ApiError::BadRequest(
            "managed edge requires VLESS inbounds".into(),
        ));
    }
    super::cores::check_manual(&state, id).await?;
    state.db.set_edge_inbounds(id, &ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn agent_heartbeat(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    auth: AuthContext,
    Json(req): Json<AgentHeartbeatRequest>,
) -> Result<StatusCode, ApiError> {
    let caller_ip = super::auth::client_ip_addr(&headers, peer);
    let node = agent_node(&state, &auth, caller_ip).await?;
    if req.node_name != node.name {
        return Err(ApiError::Forbidden("wrong node".into()));
    }
    let _lock = state.config_lock.lock().await;
    let (_, lease) = state
        .pending
        .remove_if(&node.id, |_, lease| {
            req.applied_lease == Some(lease.id) && lease.active()
        })
        .ok_or_else(|| ApiError::Conflict("missing or stale policy acknowledgement".into()))?;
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
    if !state.db.confirm_policy(node.id, lease.id).await? {
        return Err(ApiError::Conflict("policy confirmation superseded".into()));
    }
    state.applied.insert(node.id, lease);
    if let Err(err) = state
        .db
        .sample_node(
            node.id,
            req.agent_version.as_deref(),
            req.core_version.as_deref(),
        )
        .await
    {
        tracing::warn!(%err, "node sampling failed");
    }
    state.update_node_online_users(&req.node_name, req.online_users);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn agent_traffic_report(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    auth: AuthContext,
    Json(req): Json<AgentTrafficReportRequest>,
) -> Result<StatusCode, ApiError> {
    let caller_ip = super::auth::client_ip_addr(&headers, peer);
    let node = agent_node(&state, &auth, caller_ip).await?;
    if req.node_name != node.name {
        return Err(ApiError::Forbidden("wrong node".into()));
    }
    if !req.snapshot.durable {
        return Err(ApiError::Conflict("durable ledger required".into()));
    }
    state
        .db
        .pin_ledger(node.id, req.snapshot.runtime_id)
        .await?;
    let (disabled, newly_limited) = {
        let _lock = state.config_lock.lock().await;
        let result = state
            .db
            .apply_snapshot_detailed(Some(&req.node_name), &req.snapshot)
            .await?;
        if let Err(err) = crate::sync::drain_revocations(&state).await {
            tracing::warn!(%err, "local revocation queued after remote accounting");
        }
        result
    };
    for username in newly_limited {
        crate::accounting::publish_alert_with_cooldown(
            &state.events,
            &format!("user_limited:{username}"),
            StdDuration::from_secs(1800),
            AlertSeverity::Warning,
            "User Quota Exhausted",
            format!("User '{username}' reached traffic limit and was marked limited"),
        );
    }
    crate::accounting::check_node_quota_alerts(&state.db, &state.events).await;
    if !disabled.is_empty() {
        crate::sync::auto_sync_zurvan(&state, None, "Remote inbound quota").await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

fn match_rule_reason(
    rule: &didvan_shared::RoutingRuleRecord,
    domain: &str,
    ip: &str,
    proto: &str,
    inbound: &str,
    port: Option<u16>,
) -> Option<String> {
    let m: Value = serde_json::from_str(&rule.match_json).unwrap_or(Value::Null);
    let inbound_list: Vec<&str> = m
        .get("inbound")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if !inbound_list.is_empty() && !inbound.is_empty() && !inbound_list.contains(&inbound) {
        return None;
    }
    let has_criteria = [
        "domain",
        "domain_suffix",
        "domain_keyword",
        "ip_cidr",
        "protocol",
        "port",
        "rule_set",
    ]
    .iter()
    .any(|key| {
        m.get(*key)
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty())
    });
    if !has_criteria {
        return (!inbound_list.is_empty()
            && !inbound.is_empty()
            && inbound_list.contains(&inbound))
        .then(|| format!("Matched inbound scope '{inbound}'"));
    }
    if !domain.is_empty()
        && m.get("domain")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .any(|d| domain == d.to_ascii_lowercase())
            })
    {
        return Some(format!("Matched exact domain '{domain}'"));
    }
    if !domain.is_empty()
        && m.get("domain_suffix")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter().filter_map(Value::as_str).any(|s| {
                    let norm = s.to_ascii_lowercase();
                    domain == norm.trim_start_matches('.') || domain.ends_with(&norm)
                })
            })
    {
        return Some(format!("Matched domain_suffix rule for '{domain}'"));
    }
    if !domain.is_empty()
        && m.get("domain_keyword")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .any(|k| !k.is_empty() && domain.contains(&k.to_ascii_lowercase()))
            })
    {
        return Some(format!("Matched domain_keyword rule for '{domain}'"));
    }
    if !ip.is_empty()
        && m.get("ip_cidr")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter().filter_map(Value::as_str).any(|c| {
                    let prefix = c.split('/').next().unwrap_or("");
                    !prefix.is_empty()
                        && ip.starts_with(prefix.trim_end_matches('0').trim_end_matches('.'))
                })
            })
    {
        return Some(format!("Matched ip_cidr rule for '{ip}'"));
    }
    if let Some(target_port) = port
        && m.get("port").and_then(Value::as_array).is_some_and(|arr| {
            arr.iter().any(|p| {
                p.as_u64() == Some(u64::from(target_port))
                    || p.as_str().and_then(|s| s.parse::<u16>().ok()) == Some(target_port)
            })
        })
    {
        return Some(format!("Matched destination port {target_port}"));
    }
    if !proto.is_empty()
        && m.get("protocol")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .any(|p| p.eq_ignore_ascii_case(proto))
            })
    {
        return Some(format!("Matched sniffed protocol '{proto}'"));
    }
    if !domain.is_empty()
        && let Some(matched_tag) = m.get("rule_set").and_then(Value::as_array).and_then(|arr| {
            arr.iter().filter_map(Value::as_str).find(|tag| {
                let t = tag.to_ascii_lowercase();
                let is_ir = std::path::Path::new(domain)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("ir"));
                (t.contains("ir") && is_ir)
                    || (t.contains("openai")
                        && (domain.contains("openai.com")
                            || domain.contains("chatgpt.com")
                            || domain.contains("claude.ai")))
                    || (t.contains("ads")
                        && (domain.contains("doubleclick")
                            || domain.contains("adservice")
                            || domain.contains("ads.")))
            })
        })
    {
        return Some(format!("Matched rule_set '{matched_tag}' for '{domain}'"));
    }
    None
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
        .find(|o| {
            o.is_default
                && req
                    .node_id
                    .is_none_or(|nid| o.node_ids.is_empty() || o.node_ids.contains(&nid))
        })
        .or_else(|| outbounds.iter().find(|o| o.is_default))
        .map_or_else(|| "direct".to_owned(), |o| o.tag.clone());

    let domain = req
        .domain
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let ip = req.ip.as_deref().unwrap_or("").trim();
    let proto = req
        .protocol
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let inbound = req.inbound.as_deref().unwrap_or("").trim();

    for rule in rules.into_iter().filter(|r| r.is_enabled) {
        if req
            .node_id
            .is_some_and(|nid| !rule.node_ids.is_empty() && !rule.node_ids.contains(&nid))
        {
            continue;
        }
        if let Some(reason) = match_rule_reason(&rule, &domain, ip, &proto, inbound, req.port) {
            return Ok(Json(RouteTraceResponse {
                matched_rule_name: Some(rule.name),
                matched_priority: Some(rule.priority),
                outbound_tag: rule.outbound_tag,
                reason,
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
        let ip: std::net::IpAddr = trimmed.parse().map_err(|_| {
            ApiError::BadRequest("ip_address must be a valid IPv4/IPv6 address or CIDR".to_owned())
        })?;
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

async fn update_bindings(
    state: &AppState,
    updated: &mut UserRecord,
    req: &UpdateUserRequest,
) -> Result<(), ApiError> {
    let previous_groups = if req.group_ids.is_some() {
        state.db.list_user_group_ids(updated.id).await?
    } else {
        Vec::new()
    };
    let old_inbounds = if req.group_ids.is_some() {
        state
            .db
            .list_inbound_ids_for_groups(&previous_groups)
            .await?
    } else {
        Vec::new()
    };

    if let Some(ref group_ids) = req.group_ids {
        state.db.replace_user_groups(updated.id, group_ids).await?;
    }
    updated.group_ids = state.db.list_user_group_ids(updated.id).await?;

    if let Some(ref inbound_ids) = req.inbound_ids {
        let cred_enc = state
            .vault
            .encrypt(&updated.id.to_string())
            .map_err(didvan_db::DbError::from)?;
        let mut effective = inbound_ids.clone();
        {
            let group_ibs = state
                .db
                .list_inbound_ids_for_groups(&updated.group_ids)
                .await?;
            for ib_id in group_ibs {
                if !effective.contains(&ib_id) {
                    effective.push(ib_id);
                }
            }
        }
        state
            .db
            .replace_user_inbounds(updated.id, &effective, &cred_enc, inbound_ids)
            .await?;
    } else if req.group_ids.is_some() {
        let cred_enc = state
            .vault
            .encrypt(&updated.id.to_string())
            .map_err(didvan_db::DbError::from)?;
        let next_group_ibs = state
            .db
            .list_inbound_ids_for_groups(&updated.group_ids)
            .await?;
        let to_add: Vec<Uuid> = next_group_ibs
            .iter()
            .copied()
            .filter(|ib| !old_inbounds.contains(ib))
            .collect();
        let to_remove: Vec<Uuid> = old_inbounds
            .iter()
            .copied()
            .filter(|ib| !next_group_ibs.contains(ib))
            .collect();
        state
            .db
            .sync_user_group_inbounds(updated.id, &cred_enc, &to_add, &to_remove)
            .await?;
    }

    Ok(())
}

fn validate_status(req: &UpdateUserRequest) -> Result<(), ApiError> {
    if req
        .status
        .as_deref()
        .is_some_and(|s| !matches!(s, "on_hold" | "active" | "disabled" | "expired" | "limited"))
    {
        return Err(ApiError::BadRequest("invalid user status".into()));
    }
    Ok(())
}

fn updated_expiry(
    req: &UpdateUserRequest,
    existing: &UserRecord,
) -> Result<Option<chrono::DateTime<Utc>>, ApiError> {
    if req.clear_expiry.unwrap_or(false) {
        if req.expire_at.is_some() || req.expire_days.is_some() {
            return Err(ApiError::BadRequest(
                "conflicting expiry instructions".into(),
            ));
        }
        return Ok(None);
    }
    Ok(expiry(req.expire_days, req.expire_at)?.or(existing.expire_at))
}

async fn reconcile_updated_user(
    state: &AppState,
    existing: &UserRecord,
    updated: &mut UserRecord,
    req: &UpdateUserRequest,
    token_rotated: bool,
) -> Result<(), ApiError> {
    if matches!(updated.status.as_str(), "active" | "on_hold") {
        if updated.expire_at.is_some_and(|t| t <= Utc::now()) {
            updated.status = "expired".into();
        } else if updated.traffic_limit_bytes > 0
            && updated.traffic_used_bytes >= updated.traffic_limit_bytes
        {
            updated.status = "limited".into();
        }
    }
    if !matches!(updated.status.as_str(), "active" | "on_hold") {
        state
            .db
            .update_user_status(updated.id, &updated.status)
            .await?;
        sync_user_live_remove(state, &updated.username).await?;
    } else if req.inbound_ids.is_some()
        || req.group_ids.is_some()
        || token_rotated
        || !matches!(existing.status.as_str(), "active" | "on_hold")
        || existing.expire_at.is_some_and(|t| t <= Utc::now())
        || (existing.traffic_limit_bytes > 0
            && existing.traffic_used_bytes >= existing.traffic_limit_bytes)
    {
        if !crate::sync::managed() {
            state.zurvan.api.remove_user(&updated.username).await?;
        }
        if let Err(err) = sync_user_live_add(state, updated.id).await {
            state.db.update_user_status(updated.id, "disabled").await?;
            crate::sync::drain_revocations(state).await?;
            return Err(err);
        }
    } else {
        if crate::sync::managed() {
            crate::sync::apply_local(state).await?;
        }
        crate::sync::persist_users(state).await?;
    }
    Ok(())
}

pub async fn update_user(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateUserRequest>,
) -> Result<Json<UserRecord>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let _lock = state.config_lock.lock().await;
    let existing = state
        .db
        .get_user_by_id(id)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_owned()))?;
    if auth.admin.role == AdminRole::Reseller && existing.owner_admin_id != Some(auth.admin.id) {
        return Err(ApiError::Forbidden(
            "resellers can only update their own users".to_owned(),
        ));
    }
    validate_subscription_rate(
        &auth,
        existing.owner_admin_id,
        req.rate_pct,
        req.add_raw_bytes,
    )?;
    let limit_bytes = exact_limit(req.traffic_limit_gb, req.traffic_limit_bytes)?;
    if auth.admin.role == AdminRole::Reseller
        && let Some(new_limit) = limit_bytes
        && let Some(quota) = state.db.get_reseller_quota(auth.admin.id).await?
    {
        let (_, used_bytes) = state.db.get_reseller_usage(auth.admin.id).await?;
        let projected = used_bytes
            .saturating_sub(existing.traffic_limit_bytes)
            .saturating_add(new_limit);
        let max_bytes = quota.max_traffic_gb.saturating_mul(1024 * 1024 * 1024);
        if max_bytes > 0 && (new_limit == 0 || projected > max_bytes) {
            return Err(ApiError::Forbidden(format!(
                "reseller traffic allocation exceeds quota ({} GB)",
                quota.max_traffic_gb
            )));
        }
    }
    validate_status(&req)?;
    let expire_at = updated_expiry(&req, &existing)?;
    let new_token = req
        .rotate_token
        .unwrap_or(false)
        .then(password::generate_token);
    let validated_note = match req.note.as_deref() {
        Some(raw) => Some(validate_user_note(raw)?),
        None => None,
    };
    if new_token.is_some()
        || req
            .status
            .as_deref()
            .is_some_and(|s| !matches!(s, "active" | "on_hold"))
    {
        crate::recovery::journal::record(&state, id, &existing.sub_token).await?;
    }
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
            req.rate_pct,
            req.add_raw_bytes,
        )
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_owned()))?;
    if let Some(note) = validated_note {
        state.db.set_user_note(updated.id, &note).await?;
        updated.note = note;
    }
    update_bindings(&state, &mut updated, &req).await?;
    reconcile_updated_user(&state, &existing, &mut updated, &req, new_token.is_some()).await?;
    Ok(Json(updated))
}

#[derive(Debug, Deserialize)]
pub struct BindingFilter {
    #[serde(default)]
    direct: bool,
}

pub async fn user_inbound_bindings(
    Query(filter): Query<BindingFilter>,
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Uuid>>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    if auth.admin.role == AdminRole::Reseller
        && state
            .db
            .get_user_by_id(id)
            .await?
            .and_then(|u| u.owner_admin_id)
            != Some(auth.admin.id)
    {
        return Err(ApiError::Forbidden("user belongs to another owner".into()));
    }
    let ids = if filter.direct {
        state.db.list_direct_inbound_ids(id).await?
    } else {
        state.db.list_user_inbound_ids(id).await?
    };
    Ok(Json(ids))
}

#[derive(Debug, Deserialize)]
pub struct UserTrafficQuery {
    pub range: Option<String>,
}

pub async fn user_traffic_history(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Query(query): Query<UserTrafficQuery>,
) -> Result<Json<Vec<TrafficRollupPoint>>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let user = state
        .db
        .get_user_by_id(id)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_owned()))?;
    if auth.admin.role == AdminRole::Reseller && user.owner_admin_id != Some(auth.admin.id) {
        return Err(ApiError::Forbidden("user belongs to another owner".into()));
    }
    let range = query.range.as_deref().unwrap_or("24h");
    if !matches!(range, "24h" | "7d" | "30d") {
        return Err(ApiError::BadRequest(
            "range must be one of 24h, 7d, or 30d".to_owned(),
        ));
    }
    let points = state.db.query_user_traffic_history(id, range).await?;
    Ok(Json(points))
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

#[derive(Debug, Deserialize)]
pub struct LedgerQuery {
    previous_lease: Uuid,
    ledger: Uuid,
}

pub async fn agent_sync(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    auth: AuthContext,
    Query(query): Query<LedgerQuery>,
) -> Result<Json<AgentSyncResponse>, ApiError> {
    let caller_ip = super::auth::client_ip_addr(&headers, peer);
    let node = agent_node(&state, &auth, caller_ip).await?;
    let _lock = state.config_lock.lock().await;
    state.db.pin_ledger(node.id, query.ledger).await?;
    let (mut doc, lease) = crate::sync::policy(&state, node.id, query.ledger).await?;
    crate::sync::reserve_policy(&state, node.id, Some(query.previous_lease), &mut doc).await?;
    state.pending.insert(node.id, lease);
    Ok(Json(doc))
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
            message: format!(
                "Applied nftables ruleset ({} inbound ports)",
                preview.port_count
            ),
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
