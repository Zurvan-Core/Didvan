use crate::{
    auth::{AuthContext, password},
    error::ApiError,
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Update {
    limit: Option<u16>,
    remove: Option<String>,
}

pub async fn activity(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    auth.require_permission(&state, "subscriptions", false)
        .await?;
    if auth.admin.role == didvan_shared::AdminRole::Reseller
        && state
            .db
            .get_user_by_id(id)
            .await?
            .and_then(|u| u.owner_admin_id)
            != Some(auth.admin.id)
    {
        return Err(ApiError::Forbidden("user belongs to another owner".into()));
    }
    Ok(Json(state.db.subscription_activity(id).await?))
}
pub async fn update(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(edit): Json<Update>,
) -> Result<Json<Value>, ApiError> {
    auth.require_permission(&state, "subscriptions", true)
        .await?;
    if auth.admin.role == didvan_shared::AdminRole::Reseller
        && state
            .db
            .get_user_by_id(id)
            .await?
            .and_then(|u| u.owner_admin_id)
            != Some(auth.admin.id)
    {
        return Err(ApiError::Forbidden("user belongs to another owner".into()));
    }
    if edit.limit.is_some_and(|v| v > 1000) {
        return Err(ApiError::BadRequest("Maximum 1000 devices".into()));
    }
    state
        .db
        .edit_devices(id, edit.limit, edit.remove.as_deref())
        .await?;
    Ok(Json(state.db.subscription_activity(id).await?))
}

pub async fn record(
    state: &AppState,
    id: Uuid,
    headers: &HeaderMap,
    format: &str,
) -> Result<(), ApiError> {
    let digest = headers
        .get("x-hwid")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.len() <= 256)
        .map(|v| password::sha256_hex(&format!("{id}:{v}")));
    let ua = headers
        .get("user-agent")
        .and_then(|s| s.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let client = [
        "clash",
        "mihomo",
        "sing-box",
        "v2ray",
        "hiddify",
        "nekobox",
        "shadowrocket",
        "streisand",
        "happ",
        "karing",
        "v2box",
        "foxray",
        "loon",
        "surge",
        "stash",
        "curl",
        "zurvan",
    ]
    .into_iter()
    .find(|name| ua.contains(name))
    .unwrap_or("other");
    let kind = match format {
        "clash" | "singbox" | "zurvan" | "xray" | "raw" => format,
        _ => "base64",
    };
    let _writer = state.fetch_writer.lock().await;
    if !state
        .db
        .record_fetch(id, digest.as_deref(), kind, client)
        .await?
    {
        return Err(ApiError::Forbidden(
            "Device ID required or device limit reached".into(),
        ));
    }
    Ok(())
}
