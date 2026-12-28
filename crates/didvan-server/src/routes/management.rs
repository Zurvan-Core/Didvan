use crate::{auth::AuthContext, error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use didvan_db::management::AccessProfile;
use didvan_shared::AdminRole;
use serde::Deserialize;
use std::collections::BTreeMap;
use uuid::Uuid;

pub async fn profiles(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<AccessProfile>>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    Ok(Json(state.db.access_profiles().await?))
}
pub async fn save(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(profile): Json<AccessProfile>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if profile.name.trim().is_empty()
        || profile.name.len() > 100
        || profile
            .permissions
            .values()
            .any(|v| !matches!(v.as_str(), "none" | "read" | "write"))
    {
        return Err(ApiError::BadRequest("Invalid permission profile".into()));
    }
    if !state.db.save_access(&profile).await? {
        return Err(ApiError::Conflict(
            "Choose non-root operators without another profile".into(),
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if !state.db.delete_access(id).await? {
        return Err(ApiError::Conflict("Detach accounts first".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Users {
    ids: Vec<Uuid>,
    preset: Option<Uuid>,
    owner: Option<Uuid>,
    #[serde(default)]
    now: bool,
}
pub async fn plans(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<BTreeMap<String, String>>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    Ok(Json(state.db.next_plans().await?))
}

pub async fn assign(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut edit): Json<Users>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let _lock = state.config_lock.lock().await;
    edit.ids.sort_unstable();
    edit.ids.dedup();
    let users = state.db.list_users().await?;
    let targets: Vec<_> = users.iter().filter(|u| edit.ids.contains(&u.id)).collect();
    if edit.ids.is_empty() || targets.len() != edit.ids.len() {
        return Err(ApiError::BadRequest("Select valid clients".into()));
    }
    if let Some(owner) = edit.owner {
        let admin = state
            .db
            .get_admin_by_id(owner)
            .await?
            .filter(|a| a.is_active && a.role >= AdminRole::Reseller)
            .ok_or_else(|| ApiError::BadRequest("Choose an active owner".into()))?;
        if admin.role == AdminRole::Reseller {
            let plans = state.db.next_plans().await?;
            if targets
                .iter()
                .any(|u| plans.contains_key(&u.id.to_string()))
            {
                return Err(ApiError::Conflict(
                    "Clear queued plans before reseller transfer".into(),
                ));
            }
            if let Some(quota) = state.db.get_reseller_quota(owner).await? {
                let assigned: Vec<_> = users
                    .iter()
                    .filter(|u| u.owner_admin_id == Some(owner) || edit.ids.contains(&u.id))
                    .collect();
                let total = assigned
                    .iter()
                    .fold(0_i64, |sum, u| sum.saturating_add(u.traffic_limit_bytes));
                if (quota.max_users > 0
                    && i64::try_from(assigned.len()).unwrap_or(i64::MAX)
                        > i64::from(quota.max_users))
                    || (quota.max_traffic_gb > 0
                        && (assigned.iter().any(|u| u.traffic_limit_bytes == 0)
                            || total > quota.max_traffic_gb.saturating_mul(1 << 30)))
                {
                    return Err(ApiError::Conflict("Reseller capacity exceeded".into()));
                }
            }
        }
        state.db.change_owner(&edit.ids, owner).await?;
    } else {
        if let Some(id) = edit.preset {
            let rates = state.db.rates().await?;
            let admins = state.db.list_admins().await?;
            if !state.db.list_plan_presets().await?.iter().any(|p| {
                p.id == id
                    && p.expire_days >= 0
                    && p.traffic_limit_gb >= 0
                    && p.traffic_limit_gb.checked_mul(1 << 30).is_some()
            }) || targets.iter().any(|u| {
                (edit.now && !matches!(u.status.as_str(), "active" | "expired" | "limited"))
                    || rates.limits.contains_key(&u.id)
                    || admins
                        .iter()
                        .any(|a| Some(a.id) == u.owner_admin_id && a.role == AdminRole::Reseller)
            }) {
                return Err(ApiError::BadRequest(
                    "Use valid presets for clients without reseller or raw caps".into(),
                ));
            }
        }
        state
            .db
            .stage_plans(&edit.ids, edit.preset, edit.now)
            .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}
