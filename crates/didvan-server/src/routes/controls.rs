use crate::{auth::AuthContext, error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use didvan_db::controls::{Action, Control};
use didvan_shared::NodeRecord;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Edit {
    ids: Vec<Uuid>,
    change: Action,
}

#[derive(Debug, Serialize)]
pub struct NodeProbeResult {
    pub id: Uuid,
    pub name: String,
    pub address: String,
    pub api_port: u16,
    pub is_local: bool,
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub status: String,
    pub error: Option<String>,
}

pub async fn list(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<Control>>, ApiError> {
    auth.require_permission(&state, "nodes", false).await?;
    Ok(Json(state.db.controls().await?))
}

pub async fn edit(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(edit): Json<Edit>,
) -> Result<StatusCode, ApiError> {
    auth.require_permission(&state, "nodes", true).await?;
    let _lock = state.config_lock.lock().await;
    let mut ids = edit.ids;
    ids.sort_unstable();
    ids.dedup();
    let nodes = state.db.controls().await?;
    if ids.is_empty()
        || ids.iter().any(|id| !nodes.iter().any(|n| n.id == *id))
        || matches!(edit.change,Action::Quota{cap,..} if !(0..=9_007_199_254_740_991).contains(&cap))
    {
        return Err(ApiError::BadRequest(
            "Choose remote nodes and a valid byte limit".into(),
        ));
    }
    state
        .db
        .control_nodes(&ids, &edit.change, &auth.admin.username)
        .await?;
    for id in ids {
        if matches!(edit.change, Action::Sync | Action::Pause) {
            state.applied.remove(&id);
            state.pending.remove(&id);
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn detail(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    auth.require_permission(&state, "nodes", false).await?;
    let node = state
        .db
        .list_nodes()
        .await?
        .into_iter()
        .find(|n| n.id == id)
        .ok_or_else(|| ApiError::NotFound("Node not found".into()))?;
    let history = state.db.control_history(id).await?;
    let samples = state.db.samples(id).await?;
    let users = state
        .online_users_by_node
        .get(&node.name)
        .filter(|v| v.0.elapsed().as_secs() < 60)
        .map(|v| v.1.clone())
        .unwrap_or_default();
    Ok(Json(
        json!({"history":history,"users":users,"samples":samples}),
    ))
}

async fn run_probe(state: &AppState, node: &NodeRecord) -> NodeProbeResult {
    let start = Instant::now();
    if node.is_local {
        return match tokio::time::timeout(Duration::from_secs(3), state.zurvan.api.health()).await {
            Ok(Ok(_)) => NodeProbeResult {
                id: node.id,
                name: node.name.clone(),
                address: node.address.clone(),
                api_port: node.api_port,
                is_local: true,
                reachable: true,
                latency_ms: Some(u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)),
                status: node.status.clone(),
                error: None,
            },
            Ok(Err(e)) => NodeProbeResult {
                id: node.id,
                name: node.name.clone(),
                address: node.address.clone(),
                api_port: node.api_port,
                is_local: true,
                reachable: false,
                latency_ms: None,
                status: node.status.clone(),
                error: Some(e.to_string()),
            },
            Err(_) => NodeProbeResult {
                id: node.id,
                name: node.name.clone(),
                address: node.address.clone(),
                api_port: node.api_port,
                is_local: true,
                reachable: false,
                latency_ms: None,
                status: node.status.clone(),
                error: Some("Timed out after 3s".to_owned()),
            },
        };
    }
    let addr = if node.address.contains(':') && !node.address.starts_with('[') {
        format!("[{}]:{}", node.address.trim(), node.api_port)
    } else {
        format!("{}:{}", node.address.trim(), node.api_port)
    };
    match tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::TcpStream::connect(&addr),
    )
    .await
    {
        Ok(Ok(_)) => NodeProbeResult {
            id: node.id,
            name: node.name.clone(),
            address: node.address.clone(),
            api_port: node.api_port,
            is_local: false,
            reachable: true,
            latency_ms: Some(u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)),
            status: node.status.clone(),
            error: None,
        },
        Ok(Err(e)) => NodeProbeResult {
            id: node.id,
            name: node.name.clone(),
            address: node.address.clone(),
            api_port: node.api_port,
            is_local: false,
            reachable: false,
            latency_ms: None,
            status: node.status.clone(),
            error: Some(e.to_string()),
        },
        Err(_) => NodeProbeResult {
            id: node.id,
            name: node.name.clone(),
            address: node.address.clone(),
            api_port: node.api_port,
            is_local: false,
            reachable: false,
            latency_ms: None,
            status: node.status.clone(),
            error: Some("Timed out after 3s".to_owned()),
        },
    }
}

pub async fn probe_node(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<Json<NodeProbeResult>, ApiError> {
    auth.require_permission(&state, "nodes", false).await?;
    let node = state
        .db
        .list_nodes()
        .await?
        .into_iter()
        .find(|n| n.id == id)
        .ok_or_else(|| ApiError::NotFound("Node not found".into()))?;
    Ok(Json(run_probe(&state, &node).await))
}

pub async fn probe_all_nodes(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<NodeProbeResult>>, ApiError> {
    auth.require_permission(&state, "nodes", false).await?;
    let nodes = state.db.list_nodes().await?;
    let mut results = Vec::with_capacity(nodes.len());
    for node in &nodes {
        results.push(run_probe(&state, node).await);
    }
    Ok(Json(results))
}
