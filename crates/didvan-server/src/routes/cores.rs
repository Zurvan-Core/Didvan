use crate::{auth::AuthContext, error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use didvan_db::cores::CoreProfile;
use uuid::Uuid;

pub async fn list(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<CoreProfile>>, ApiError> {
    auth.require_permission(&state, "cores", false).await?;
    Ok(Json(state.db.cores().await?))
}

pub async fn save(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut core): Json<CoreProfile>,
) -> Result<StatusCode, ApiError> {
    auth.require_permission(&state, "cores", true).await?;
    let _lock = state.config_lock.lock().await;
    let previous_nodes: Vec<Uuid> = state
        .db
        .cores()
        .await?
        .into_iter()
        .find(|c| c.id == core.id)
        .map(|c| c.node_ids)
        .unwrap_or_default();
    let nodes = state.db.list_nodes().await?;
    let inputs = state.db.list_inbounds().await?;
    core.node_ids.sort_unstable();
    core.node_ids.dedup();
    core.inbound_ids.sort_unstable();
    core.inbound_ids.dedup();
    if core.name.trim().is_empty()
        || core.name.len() > 128
        || core.inbound_ids.is_empty()
        || (!core.node_ids.is_empty() && !crate::sync::managed())
        || core
            .node_ids
            .iter()
            .any(|id| !nodes.iter().any(|n| !n.is_local && n.id == *id))
        || core.inbound_ids.iter().any(|id| {
            !inputs.iter().any(|i| {
                i.id == *id && i.protocol == "vless" && crate::split_pair::pair(i).is_none()
            })
        })
    {
        return Err(ApiError::BadRequest(
            "Choose a name, standard VLESS inbounds and managed edge nodes".into(),
        ));
    }
    if !state.db.save_core(&core).await? {
        return Err(ApiError::Conflict(
            "Name in use, node already assigned or stale revision".into(),
        ));
    }
    for node_id in previous_nodes.into_iter().chain(core.node_ids) {
        state.applied.remove(&node_id);
        state.pending.remove(&node_id);
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_permission(&state, "cores", true).await?;
    let _lock = state.config_lock.lock().await;
    if !state.db.delete_core(id).await? {
        return Err(ApiError::Conflict("Detach all nodes first".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn check_manual(state: &AppState, id: Uuid) -> Result<(), ApiError> {
    if state
        .db
        .cores()
        .await?
        .iter()
        .any(|c| c.node_ids.contains(&id))
    {
        return Err(ApiError::Conflict(
            "Edit the assigned core profile or detach this node first".into(),
        ));
    }
    Ok(())
}
