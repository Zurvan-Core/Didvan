use super::managed_tunnels::{Mapping, Tunnel, audit, load, validate_slots};
use crate::{auth::AuthContext, error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{ConnectInfo, Extension, State},
    http::HeaderMap,
};
use chrono::Utc;
use didvan_db::DbError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::SocketAddr;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    id: Uuid,
    proof: String,
    reverse: bool,
    transport: String,
    #[serde(default)]
    pool: u8,
    endpoints: Vec<SocketAddr>,
    maps: Vec<Mapping>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    name: String,
    ingress: bool,
    settings: Settings,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    cert: String,
    proposal: Option<Proposal>,
}

pub async fn enroll(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    auth: AuthContext,
    Json(body): Json<Request>,
) -> Result<Json<Value>, ApiError> {
    let ip = super::auth::client_ip_addr(&headers, peer);
    let node = super::ops::agent_node(&state, &auth, ip).await?.id;
    let _guard = state.config_lock.lock().await;
    let saved: Option<String> =
        sqlx::query_scalar("SELECT cert FROM tunnel_peers WHERE node_id=?1")
            .bind(node.to_string())
            .fetch_optional(state.db.pool())
            .await
            .map_err(DbError::from)?;
    if saved.as_ref().is_some_and(|cert| cert != &body.cert) {
        return Err(ApiError::Conflict("existing node identity differs".into()));
    }
    let Some(proposal) = body.proposal else {
        return Ok(Json(json!({"node":node,"state":"ready"})));
    };
    if saved.is_none() {
        return Ok(Json(json!({"node":node,"state":"pending"})));
    }
    let result = propose(&state, &auth, node, proposal).await?;
    Ok(Json(json!({"node":node,"state":result})))
}

async fn propose(
    state: &AppState,
    auth: &AuthContext,
    node: Uuid,
    p: Proposal,
) -> Result<&'static str, ApiError> {
    let id = p.settings.id;
    if id.is_nil()
        || p.settings.proof.len() != 64
        || !p.settings.proof.bytes().all(|c| c.is_ascii_hexdigit())
        || p.name.is_empty()
        || p.name.len() > 48
        || !p
            .name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(ApiError::BadRequest("invalid CLI profile".into()));
    }
    let db = state.db.pool();
    let seen:Option<(String,String,bool)>=sqlx::query_as("SELECT ingress,exit_node,EXISTS(SELECT 1 FROM tunnels WHERE id=?1) FROM tunnel_cli_history WHERE id=?1")
        .bind(id.to_string()).fetch_optional(db).await.map_err(DbError::from)?;
    if let Some((a, b, active)) = seen {
        if (if p.ingress { a } else { b }) != node.to_string() {
            return Err(ApiError::Conflict("profile belongs to another node".into()));
        }
        return Ok(if active { "accepted" } else { "deleted" });
    }
    let now = Utc::now().timestamp();
    let doc = json!(&p.settings).to_string();
    let mut t = Tunnel {
        id,
        revision: Uuid::new_v4(),
        name: p.name,
        ingress: node,
        exit: Uuid::nil(),
        enabled: true,
        reverse: p.settings.reverse,
        transport: p.settings.transport,
        pool: p.settings.pool,
        endpoints: p.settings.endpoints,
        maps: p.settings.maps,
        group: String::new(),
        priority: 0,
        compact: false,
    };
    t.validate()?;
    sqlx::query("DELETE FROM tunnel_proposals WHERE created<?1")
        .bind(now - 1800)
        .execute(db)
        .await
        .map_err(DbError::from)?;
    let first: Option<(String, bool, String, String)> =
        sqlx::query_as("SELECT node_id,ingress,name,doc FROM tunnel_proposals WHERE id=?1")
            .bind(id.to_string())
            .fetch_optional(db)
            .await
            .map_err(DbError::from)?;
    let Some((peer, side, name, original)) = first else {
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM tunnel_proposals WHERE node_id=?1")
                .bind(node.to_string())
                .fetch_one(db)
                .await
                .map_err(DbError::from)?;
        if count >= 64 {
            return Err(ApiError::TooManyRequests("too many pending tunnels".into()));
        }
        sqlx::query("INSERT INTO tunnel_proposals(id,node_id,ingress,name,doc,created) VALUES(?1,?2,?3,?4,?5,?6)")
            .bind(id.to_string()).bind(node.to_string()).bind(p.ingress).bind(t.name).bind(doc).bind(now)
            .execute(db).await.map_err(DbError::from)?;
        return Ok("pending");
    };
    let other = Uuid::parse_str(&peer)
        .map_err(|_| ApiError::Internal("invalid enrollment record".into()))?;
    if doc != original || (side == p.ingress) != (other == node) {
        return Err(ApiError::Conflict("node or settings mismatch".into()));
    }
    if other == node {
        return Ok("pending");
    }
    if p.ingress {
        t.exit = other;
    } else {
        t.ingress = other;
        t.exit = node;
    }
    if p.ingress != t.reverse {
        t.name = name;
    }
    t.validate()?;
    let rows = load(state, None).await?;
    if rows.iter().any(|r| r.id == id) {
        return Err(ApiError::Conflict("existing tunnel id".into()));
    }
    validate_slots(state, &t, &rows).await?;
    commit(state, auth, &t, now).await?;
    Ok("accepted")
}

async fn commit(
    state: &AppState,
    auth: &AuthContext,
    t: &Tunnel,
    now: i64,
) -> Result<(), ApiError> {
    let db = state.db.pool();
    let id = t.id;
    let mut tx = db.begin().await.map_err(DbError::from)?;
    sqlx::query("INSERT INTO tunnels (id,ingress,exit_node,doc) VALUES(?1,?2,?3,?4)")
        .bind(id.to_string())
        .bind(t.ingress.to_string())
        .bind(t.exit.to_string())
        .bind(json!(&t).to_string())
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    sqlx::query("INSERT INTO tunnel_cli_history(id,ingress,exit_node,created) VALUES(?1,?2,?3,?4)")
        .bind(id.to_string())
        .bind(t.ingress.to_string())
        .bind(t.exit.to_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    sqlx::query("DELETE FROM tunnel_proposals WHERE id=?1")
        .bind(id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    tx.commit().await.map_err(DbError::from)?;
    audit(state, auth, "tunnel.cli_enrolled", id).await?;
    Ok(())
}
