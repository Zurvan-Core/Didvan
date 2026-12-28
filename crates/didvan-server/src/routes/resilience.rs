use super::{hosts, payload, subscriptions, subscriptions::RouteUse};
use crate::{auth::AuthContext, error::ApiError, state::AppState};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header},
};
use didvan_db::hosts::{Catalog, Host};
use didvan_shared::{AdminRole, InboundRecord, SubscriptionProfile};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const STAGE: &str = "host_rollout";
const FORMATS: [&str; 6] = ["raw", "base64", "singbox", "clash", "zurvan", "xray"];
fn invalid(message: &str) -> ApiError {
    ApiError::BadRequest(message.into())
}
fn db_error(err: sqlx::Error) -> ApiError {
    ApiError::Database(err.into())
}

pub(super) fn source<'a>(catalog: &'a Catalog, ib: &InboundRecord) -> Option<&'a Host> {
    let index = usize::try_from(ib.sub_sort_order.checked_sub(i32::MIN)?).ok()?;
    catalog
        .hosts
        .get(index)
        .filter(|h| h.inbound_id == Some(ib.id))
}

fn domains(host: &Host, ib: &InboundRecord) -> Option<HashSet<String>> {
    let p = &host.profile;
    let mut keys = HashSet::new();
    if p.machine.trim().is_empty()
        || p.uplink.trim().is_empty()
        || p.certificate_expires
            .is_some_and(|t| t <= chrono::Utc::now().timestamp())
    {
        return None;
    }
    if let Some(pair) = crate::split_pair::pair(ib) {
        keys.insert(format!("node:{}", pair.upload));
        keys.insert(format!("node:{}", pair.download));
        if p.download_addresses.is_empty() {
            let tr: Value = serde_json::from_str(&ib.transport_json).ok()?;
            let address = tr.pointer("/download_settings/server")?.as_str()?;
            keys.insert(format!(
                "address:{}",
                address.trim().trim_end_matches('.').to_ascii_lowercase()
            ));
        }
    } else {
        keys.insert(format!("node:{}", host.legacy_node_id.or(p.node_id)?));
        if crate::share_uri::is_split(&ib.transport_json) {
            return None;
        }
    }
    for (kind, values) in [
        ("machine", vec![&p.machine]),
        ("uplink", vec![&p.uplink]),
        ("dns", vec![&p.dns_provider]),
        ("certificate", vec![&p.certificate]),
        ("dep", p.dependencies.iter().collect()),
        (
            "address",
            p.addresses.iter().chain(&p.download_addresses).collect(),
        ),
    ] {
        for value in values {
            if value.trim().is_empty() {
                continue;
            }
            keys.insert(format!(
                "{kind}:{}",
                value.trim().trim_end_matches('.').to_ascii_lowercase()
            ));
        }
    }
    Some(keys)
}

fn pair_for(catalog: &Catalog, rows: &[InboundRecord], format: &str) -> Option<[Uuid; 2]> {
    let mut seen: Vec<(Uuid, HashSet<String>)> = Vec::new();
    for ib in rows.iter().filter(|i| payload::supports(i, format)) {
        let Some(host) = source(catalog, ib) else {
            continue;
        };
        let Some(keys) = domains(host, ib) else {
            continue;
        };
        if let Some((id, _)) = seen.iter().find(|(_, other)| keys.is_disjoint(other)) {
            return Some([*id, host.id]);
        }
        seen.push((host.id, keys));
    }
    None
}

pub(super) fn coverage(catalog: &Catalog, rows: &[InboundRecord]) -> Value {
    Value::Array(FORMATS.iter().map(|fmt|{
        let excluded:Vec<_>=rows.iter().filter(|i|!payload::supports(i,fmt)).map(|i|{
            let reason=if *fmt=="xray" {"requires VLESS Split-IP, Mux, or Fragment"} else if crate::share_uri::is_split(&i.transport_json) {"Split-IP"} else {"protocol or transport"};
            format!("{} · {reason}",i.remark)
        }).collect();
        json!({"format":fmt,"count":rows.len()-excluded.len(),"excluded":excluded,"pair":pair_for(catalog,rows,fmt)})
    }).collect())
}

async fn eligible(
    state: &AppState,
    sub: &SubscriptionProfile,
    status: &str,
    catalog: &Catalog,
    purpose: RouteUse,
) -> Result<Vec<InboundRecord>, ApiError> {
    let (mut rows, _) = subscriptions::routes_for(state, sub, status, catalog, purpose).await?;
    let bindings = state.db.user_inbound_bindings(sub.id).await?;
    rows.retain(|i| {
        i.is_enabled && crate::config_gen::is_user_allowed_on_inbound(i, sub.id, &bindings)
    });
    Ok(rows)
}

pub(super) async fn preflight(state: &AppState, token: &str, status: &str) -> Result<(), ApiError> {
    let catalog = state.db.host_catalog().await?;
    let sub = state
        .db
        .get_subscription_by_token(token)
        .await?
        .ok_or_else(|| invalid("Missing order"))?;
    let rows = eligible(state, &sub, status, &catalog, RouteUse::Order).await?;
    let formats = std::env::var("DIDVAN_ORDER_FORMATS").unwrap_or_else(|_| "raw".into());
    let bindings = state.db.user_inbound_bindings(sub.id).await?;
    for fmt in formats.split(',').map(str::trim) {
        let usable: Vec<_> = rows
            .iter()
            .filter(|r| payload::supports(r, fmt))
            .cloned()
            .collect();
        if !FORMATS.contains(&fmt)
            || pair_for(&catalog, &usable, fmt).is_none()
            || !payload::valid(
                fmt,
                &subscriptions::render_payload(fmt, "localhost", &sub, &usable, &bindings).1,
                usable.len(),
            )
        {
            return Err(ApiError::Conflict(format!(
                "Two confirmed independent routes required for {fmt}"
            )));
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Stage {
    id: Uuid,
    users: Vec<Uuid>,
    candidate: Catalog,
    expires: i64,
}

async fn current(state: &AppState, version: i64) -> Result<Option<Stage>, ApiError> {
    let Some(value) = state.db.get_setting(STAGE).await? else {
        return Ok(None);
    };
    let active: Option<Stage> =
        serde_json::from_str(&value).map_err(|e| ApiError::Internal(e.to_string()))?;
    Ok(active
        .filter(|s| s.candidate.version == version && s.expires > chrono::Utc::now().timestamp()))
}
pub(super) async fn require_no_rollout(state: &AppState, version: i64) -> Result<(), ApiError> {
    if current(state, version).await?.is_some() {
        return Err(ApiError::Conflict(
            "Promote or discard the active pilot before editing hosts".into(),
        ));
    }
    Ok(())
}

pub(super) async fn catalog_for(state: &AppState, user: Uuid) -> Result<Catalog, ApiError> {
    let stable = state.db.host_catalog().await?;
    if let Some(stage) = current(state, stable.version).await?
        && stage.users.contains(&user)
    {
        return Ok(stage.candidate);
    }
    Ok(stable)
}
#[derive(Deserialize)]
pub(super) struct Draft {
    catalog: Catalog,
    #[serde(default)]
    users: Vec<Uuid>,
}

async fn user(state: &AppState, id: Uuid) -> Result<SubscriptionProfile, ApiError> {
    let rec = state
        .db
        .get_user_by_id(id)
        .await?
        .ok_or_else(|| invalid("Unknown user"))?;
    let sub = state
        .db
        .get_subscription_by_token(&rec.sub_token)
        .await?
        .ok_or_else(|| invalid("Unknown subscription"))?;
    if !matches!(subscriptions::effective_status(&sub), "active" | "on_hold") {
        return Err(invalid("Inactive subscription"));
    }
    Ok(sub)
}

async fn allocations_by_user(state: &AppState) -> Result<HashMap<Uuid, HashSet<Uuid>>, ApiError> {
    let allocations: Vec<(String, String)> =
        sqlx::query_as("SELECT user_id,node_id FROM user_allocations")
            .fetch_all(state.db.pool())
            .await
            .map_err(db_error)?;
    let mut assigned: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();
    for (id, node) in allocations {
        if let (Ok(id), Ok(node)) = (Uuid::parse_str(&id), Uuid::parse_str(&node)) {
            assigned.entry(id).or_default().insert(node);
        }
    }
    Ok(assigned)
}

pub(super) async fn review(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(draft): Json<Draft>,
) -> Result<Json<Value>, ApiError> {
    auth.require_permission(&state, "hosts", false).await?;
    hosts::validate_catalog(&state, &draft.catalog).await?;
    let old = state.db.host_catalog().await?;
    let mut removed = 0;
    let mut degraded = 0;
    let mut formats = Value::Null;
    let bindings = state.db.list_all_user_inbound_bindings().await?;
    let all: HashMap<_, _> = state
        .db
        .list_inbounds()
        .await?
        .into_iter()
        .map(|ib| (ib.id, ib))
        .collect();
    let assigned = allocations_by_user(&state).await?;
    let local = state.db.ensure_local_node().await?;
    let mut mapping = HashMap::new();
    for n in state.db.list_nodes().await? {
        mapping.insert(
            n.id,
            crate::sync::node_inbounds(&state, n.id, local)
                .await?
                .into_iter()
                .map(|i| i.id)
                .collect::<HashSet<_>>(),
        );
    }
    let mut by_user: HashMap<Uuid, Vec<_>> = HashMap::new();
    for b in bindings {
        by_user.entry(b.user_id).or_default().push(b);
    }
    for u in state.db.list_users().await? {
        if !matches!(u.status.as_str(), "active" | "on_hold")
            || u.expire_at.is_some_and(|t| t <= chrono::Utc::now())
            || (u.traffic_limit_bytes > 0 && u.traffic_used_bytes >= u.traffic_limit_bytes)
        {
            continue;
        }
        let Some(nodes) = assigned.get(&u.id) else {
            continue;
        };
        let count = |catalog: &Catalog| {
            catalog
                .hosts
                .iter()
                .filter(|h| {
                    !h.profile.disabled
                        && (h.profile.statuses.is_empty() || h.profile.statuses.contains(&u.status))
                        && h.inbound_id.and_then(|id| all.get(&id)).is_some_and(|ib| {
                            ib.is_enabled
                                && crate::config_gen::is_user_allowed_on_inbound(
                                    ib,
                                    u.id,
                                    by_user.get(&u.id).map_or(&[], Vec::as_slice),
                                )
                                && nodes.iter().any(|n| {
                                    h.legacy_node_id
                                        .or(h.profile.node_id)
                                        .is_none_or(|id| id == *n)
                                        && mapping.get(n).is_some_and(|set| set.contains(&ib.id))
                                        && crate::split_pair::pair(ib)
                                            .is_none_or(|pair| pair.upload == *n)
                                })
                        })
                })
                .count()
        };
        let before = count(&old);
        let after = count(&draft.catalog);
        if before > 0 && after == 0 {
            removed += 1;
        }
        if before >= 2 && after < 2 {
            degraded += 1;
        }
    }
    if let Some(id) = draft.users.first() {
        let sub = user(&state, *id).await?;
        let rows = eligible(
            &state,
            &sub,
            subscriptions::effective_status(&sub),
            &draft.catalog,
            RouteUse::Publish,
        )
        .await?;
        formats = coverage(&draft.catalog, &rows);
    }
    Ok(Json(
        json!({"removed":removed,"degraded":degraded,"formats":formats}),
    ))
}

pub(super) async fn stage(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(draft): Json<Draft>,
) -> Result<Json<Value>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let _guard = state.config_lock.lock().await;
    hosts::validate_catalog(&state, &draft.catalog).await?;
    if current(&state, draft.catalog.version).await?.is_some() {
        return Err(ApiError::Conflict("Another rollout is active".into()));
    }
    if draft.users.is_empty() || draft.users.len() > 50 {
        return Err(invalid("Select 1–50 pilot users"));
    }
    for id in &draft.users {
        let sub = user(&state, *id).await?;
        let rows = eligible(
            &state,
            &sub,
            subscriptions::effective_status(&sub),
            &draft.catalog,
            RouteUse::Publish,
        )
        .await?;
        if rows.is_empty() {
            return Err(invalid("Pilot would lose all routes"));
        }
    }
    let id = Uuid::new_v4();
    let pilot = Stage {
        id,
        users: draft.users,
        candidate: draft.catalog,
        expires: chrono::Utc::now().timestamp() + 86400,
    };
    state
        .db
        .set_setting(
            STAGE,
            &serde_json::to_string(&pilot).map_err(|e| ApiError::Internal(e.to_string()))?,
        )
        .await?;
    Ok(Json(json!({"id":id})))
}

#[derive(Deserialize)]
pub(super) struct Decision {
    id: Uuid,
    promote: bool,
}
pub(super) async fn finish(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(action): Json<Decision>,
) -> Result<Json<Catalog>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let _guard = state.config_lock.lock().await;
    let stable = state.db.host_catalog().await?;
    let pilot = current(&state, stable.version)
        .await?
        .filter(|s| s.id == action.id)
        .ok_or_else(|| ApiError::Conflict("Stale rollout".into()))?;
    if action.promote {
        hosts::validate_catalog(&state, &pilot.candidate).await?;
        if !state.db.save_catalog(&pilot.candidate).await? {
            return Err(ApiError::Conflict("Stale catalog".into()));
        }
    }
    state.db.set_setting(STAGE, "null").await?;
    Ok(Json(state.db.host_catalog().await?))
}

#[derive(Deserialize)]
struct Observer {
    network: String,
    user: Uuid,
    key_hash: String,
}
fn observer(headers: &HeaderMap) -> Result<Observer, ApiError> {
    use subtle::ConstantTimeEq;
    let denied = || ApiError::Unauthorized("Unknown observer".into());
    let key = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .filter(|s| s.len() >= 32)
        .ok_or_else(denied)?;
    let hash = crate::auth::password::sha256_hex(key);
    let list = std::env::var("DIDVAN_PROBES").map_err(|_| denied())?;
    serde_json::from_str::<Vec<Observer>>(&list)
        .map_err(|_| denied())?
        .into_iter()
        .find(|o| o.key_hash.as_bytes().ct_eq(hash.as_bytes()).into())
        .ok_or_else(denied)
}
#[derive(Serialize, Deserialize)]
struct Expected {
    entries: HashSet<(String, Uuid)>,
    recovery: Option<Uuid>,
    local_hosts: HashSet<Uuid>,
}

pub(super) async fn plan(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<([(header::HeaderName, &'static str); 1], Json<Value>), ApiError> {
    let probe = observer(&headers)?;
    let sub = user(&state, probe.user).await?;
    if sub.traffic_limit_bytes <= 0
        || sub.status != "active"
        || state.db.device_limit(sub.id).await? > 0
    {
        return Err(invalid(
            "Use a capped, active probe account without device binding",
        ));
    }
    let _guard = state.config_lock.lock().await;
    let local = state.db.ensure_local_node().await?;
    let base = state.db.host_catalog().await?;
    let mut catalogs = vec![(format!("v{}", base.version), base)];
    if let Some(stage) = current(&state, catalogs[0].1.version).await? {
        catalogs.push((stage.id.to_string(), stage.candidate));
    }
    let bindings = state.db.user_inbound_bindings(sub.id).await?;
    let mut expected = Expected {
        entries: HashSet::new(),
        recovery: state.recovery_probe.lock().ok().and_then(|v| *v),
        local_hosts: HashSet::new(),
    };
    let mut items = Vec::new();
    for (revision, catalog) in catalogs {
        let rows = eligible(&state, &sub, "active", &catalog, RouteUse::Probe).await?;
        for ib in &rows {
            let Some(host) = source(&catalog, ib) else {
                continue;
            };
            let (_, body) = crate::share_uri::render_subscription(
                "zurvan",
                "localhost",
                None,
                &sub,
                std::slice::from_ref(ib),
                std::iter::empty(),
                &bindings,
            );
            if revision.starts_with('v')
                && (ib.node_id == local
                    || crate::split_pair::pair(ib).is_some_and(|p| p.download == local))
            {
                expected.local_hosts.insert(host.id);
            }
            expected.entries.insert((revision.clone(), host.id));
            items.push(json!({"host":host.id,"revision":revision,"config":body}));
        }
    }
    if expected.entries.is_empty() || expected.entries.len() > 128 {
        return Err(invalid("Expected 1–128 test profiles"));
    }
    let run = Uuid::new_v4();
    sqlx::query("DELETE FROM probe_runs WHERE expires<unixepoch()")
        .execute(state.db.pool())
        .await
        .map_err(db_error)?;
    sqlx::query("INSERT INTO probe_runs VALUES(?,?,?,unixepoch()+900)")
        .bind(run.to_string())
        .bind(&probe.network)
        .bind(json!(expected).to_string())
        .execute(state.db.pool())
        .await
        .map_err(db_error)?;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(json!({"run":run,"items":items})),
    ))
}

#[derive(Deserialize)]
pub(super) struct Report {
    run: Uuid,
    items: Vec<Reading>,
}
#[derive(Deserialize)]
struct Reading {
    host: Uuid,
    revision: String,
    targets: u8,
    latency: Option<u32>,
    down_bps: Option<u32>,
    up_bps: Option<u32>,
    failure: Option<String>,
}

async fn regression(
    state: &AppState,
    revision: &str,
    stable: &str,
    network: &str,
) -> Result<bool, ApiError> {
    let slow:bool=sqlx::query_scalar("WITH pairs AS (
        SELECT a.run,a.observed,avg(a.passed) AS ok_a,avg(b.passed) AS ok_b,avg(a.latency) AS ms_a,avg(b.latency) AS ms_b
        FROM route_samples a JOIN route_samples b ON a.run=b.run AND a.network=b.network
        WHERE a.revision=? AND b.revision=? AND a.network=? AND a.observed>unixepoch()-3600
        GROUP BY a.run ORDER BY a.observed DESC,max(a.rowid) DESC LIMIT 10)
        SELECT count(*)>=5 AND (avg(ok_a)+0.10<avg(ok_b) OR coalesce(avg(ms_a)>avg(ms_b)*1.5+100,0)) FROM pairs")
        .bind(revision).bind(stable).bind(network).fetch_one(state.db.pool()).await.map_err(db_error)?;
    Ok(slow)
}

pub(super) async fn report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(batch): Json<Report>,
) -> Result<Json<Value>, ApiError> {
    let probe = observer(&headers)?;
    let _guard = state.config_lock.lock().await;
    let stable = state.db.host_catalog().await?;
    let version = format!("v{}", stable.version);
    let mut tx = state.db.pool().begin().await.map_err(db_error)?;
    let raw:Option<String>=sqlx::query_scalar("DELETE FROM probe_runs WHERE id=? AND network=? AND expires>=unixepoch() RETURNING expected")
        .bind(batch.run.to_string()).bind(&probe.network).fetch_optional(&mut *tx).await.map_err(db_error)?;
    let mut expected: Expected = serde_json::from_str(
        &raw.ok_or_else(|| ApiError::Conflict("Expired or duplicate report".into()))?,
    )
    .map_err(|_| invalid("Bad run"))?;
    if batch.items.len() != expected.entries.len() {
        return Err(invalid("Incomplete report"));
    }

    let mut verified = false;
    for item in batch.items {
        verified |= item.targets > 0
            && item.revision == version
            && expected.local_hosts.contains(&item.host);
        if !expected.entries.remove(&(item.revision.clone(), item.host))
            || item.targets > 2
            || (item.targets == 0
                && !matches!(
                    item.failure.as_deref(),
                    Some("startup" | "timeout" | "transport" | "response")
                ))
            || (item.targets > 0
                && (item.failure.is_some()
                    || item.latency.is_none()
                    || item.down_bps.unwrap_or_default() == 0
                    || item.up_bps.unwrap_or_default() == 0))
        {
            return Err(invalid("Invalid route result"));
        }
        sqlx::query("INSERT INTO route_samples VALUES(?,?,?,?,unixepoch(),?,?,?,?,?,?)")
            .bind(batch.run.to_string())
            .bind(&probe.network)
            .bind(item.revision)
            .bind(item.host.to_string())
            .bind(item.targets > 0)
            .bind(item.targets)
            .bind(item.latency)
            .bind(item.down_bps)
            .bind(item.up_bps)
            .bind(item.failure)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
    }
    sqlx::query("DELETE FROM route_samples WHERE observed<unixepoch()-604800")
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    if verified
        && let Ok(mut gate) = state.recovery_probe.lock()
        && *gate == expected.recovery
    {
        *gate = None;
    }
    let mut reverted = false;
    if let Some(stage) = current(&state, stable.version).await?
        && regression(
            &state,
            &stage.id.to_string(),
            &format!("v{}", stable.version),
            &probe.network,
        )
        .await?
    {
        state.db.set_setting(STAGE, "null").await?;
        state.events.publish_alert(
            didvan_shared::AlertSeverity::Warning,
            "Host rollout reverted",
            format!("{} • {}", stage.id, probe.network),
        );
        reverted = true;
    }
    Ok(Json(json!({"reverted":reverted})))
}

pub(super) async fn summary(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Value>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    auth.require_permission(&state, "monitoring", false).await?;
    let catalog = state.db.host_catalog().await?;
    let active = current(&state, catalog.version).await?;
    let names: HashMap<_, _> = catalog
        .hosts
        .iter()
        .chain(active.iter().flat_map(|s| s.candidate.hosts.iter()))
        .map(|h| (h.id.to_string(), h.profile.remark.clone()))
        .collect();
    let mut data = Vec::new();
    let rows=sqlx::query("WITH samples AS (
        SELECT *, lag(passed) OVER w AS prev,
            min(CASE WHEN passed=1 THEN observed END) OVER (w ROWS BETWEEN CURRENT ROW AND UNBOUNDED FOLLOWING) AS recovered
        FROM route_samples WHERE observed>=unixepoch()-604800
        WINDOW w AS (PARTITION BY host,revision,network ORDER BY observed,rowid))
        SELECT host,revision,network,count(*) AS n,avg(passed)*100 AS week,
        avg(CASE WHEN observed>=unixepoch()-86400 THEN passed END)*100 AS day,
        avg(latency) AS ms,avg(down_bps) AS down,avg(up_bps) AS up,
        sum(CASE WHEN prev=1 AND passed=0 THEN 1 ELSE 0 END) AS drops,
        sum(CASE WHEN targets=1 THEN 1 ELSE 0 END) AS partial,
        max(observed) AS latest,
        (SELECT failure FROM route_samples r WHERE r.host=a.host AND r.revision=a.revision AND r.network=a.network AND failure IS NOT NULL AND observed>=unixepoch()-604800 ORDER BY observed DESC,rowid DESC LIMIT 1) AS error,
        avg(CASE WHEN passed=0 AND coalesce(prev,1)=1 THEN recovered-observed END) AS recovery
        FROM samples a GROUP BY host,revision,network ORDER BY latest DESC LIMIT 500")
        .fetch_all(state.db.pool()).await.map_err(db_error)?;
    for row in rows {
        let id: String = row.get("host");
        data.push(json!({"host":id,"name":names.get(&id),"network":row.get::<String,_>("network"),"revision":row.get::<String,_>("revision"),
            "n":row.get::<i64,_>("n"),"day":row.get::<Option<f64>,_>("day"),"week":row.get::<f64,_>("week"),
            "ms":row.get::<Option<f64>,_>("ms"),"down":row.get::<Option<f64>,_>("down"),"up":row.get::<Option<f64>,_>("up"),
            "drops":row.get::<i64,_>("drops"),"partial":row.get::<i64,_>("partial"),"latest":row.get::<i64,_>("latest"),
            "error":row.get::<Option<String>,_>("error"),"recovery":row.get::<Option<f64>,_>("recovery")}));
    }
    let pairs=sqlx::query("SELECT a.host AS primary_id,b.host AS backup_id,a.network,a.revision,count(*) AS n,
        sum(1-b.passed) AS both_failed,100*avg(b.passed) AS rescued FROM route_samples a JOIN route_samples b ON
        a.network=b.network AND a.revision=b.revision AND a.run=b.run AND a.host<>b.host
        WHERE a.observed>=unixepoch()-604800 AND a.passed=0 GROUP BY a.host,b.host,a.network,a.revision LIMIT 100")
        .fetch_all(state.db.pool()).await.map_err(db_error)?.iter().map(|r|json!({
            "primary":names.get(&r.get::<String,_>("primary_id")),"backup":names.get(&r.get::<String,_>("backup_id")),
            "network":r.get::<String,_>("network"),"revision":r.get::<String,_>("revision"),
            "n":r.get::<i64,_>("n"),"both_failed":r.get::<i64,_>("both_failed"),"rescued":r.get::<f64,_>("rescued")})).collect::<Vec<_>>();
    let mut nodes = Vec::new();
    for row in sqlx::query("SELECT id,name,unixepoch()-last_snapshot_at AS age FROM nodes")
        .fetch_all(state.db.pool())
        .await
        .map_err(db_error)?
    {
        let id = Uuid::parse_str(row.get("id")).map_err(|_| invalid("Bad node"))?;
        nodes.push(json!({"name":row.get::<String,_>("name"),"age":row.get::<Option<i64>,_>("age"),"confirmed":state.applied.get(&id).is_some_and(|l|l.active())}));
    }
    let recovering = state
        .recovery_probe
        .lock()
        .map_or(true, |gate| gate.is_some());
    let exit = state.last_exit.lock().ok().and_then(|s| s.clone());
    Ok(Json(
        json!({"recovering":recovering,"panel_uptime":state.started.elapsed().as_secs(),"last_exit":exit,"nodes":nodes,
        "version":catalog.version,"stage":active.map(|s|json!({"id":s.id,"users":s.users.len(),"expires":s.expires})),
        "rows":data,"pairs":pairs}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::share_uri::tests::base_inbound;

    #[test]
    fn coverage_requires_disjoint_nodes_dependencies_and_client_support()
    -> Result<(), serde_json::Error> {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let mut rows = [base_inbound("vless", 443), base_inbound("vless", 8443)];
        rows[0].sub_sort_order = i32::MIN;
        rows[1].sub_sort_order = i32::MIN + 1;
        let mut catalog: Catalog = serde_json::from_value(json!({"version":0,"hosts":[
            {"id":Uuid::new_v4(),"inbound_id":rows[0].id,"profile":{"addresses":["a.test"],"machine":"m1","node_id":a,"uplink":"isp1","dns_provider":"first"}},
            {"id":Uuid::new_v4(),"inbound_id":rows[1].id,"profile":{"addresses":["b.test"],"machine":"m2","node_id":b,"uplink":"isp2","dns_provider":"second"}}
        ]}))?;
        assert!(pair_for(&catalog, &rows, "raw").is_some());
        assert!(pair_for(&catalog, &rows, "xray").is_none());
        catalog.hosts[1].profile.node_id = Some(a);
        assert!(pair_for(&catalog, &rows, "raw").is_none());
        catalog.hosts[1].profile.node_id = Some(b);
        catalog.hosts[1].profile.dns_provider = " FIRST ".into();
        assert!(pair_for(&catalog, &rows, "raw").is_none());
        catalog.hosts[1].profile.dns_provider = "second".into();
        catalog.hosts[1].profile.certificate_expires = Some(1);
        assert!(pair_for(&catalog, &rows, "raw").is_none());
        catalog.hosts[1].profile.certificate_expires = None;
        let split = |download: Uuid| {
            json!({"type":"xhttp","node_pair":{"upload":a,"download":download},"download_settings":{"server":"c.test"}}).to_string()
        };
        rows[0].transport_json = split(b);
        assert!(pair_for(&catalog, &rows, "raw").is_none());
        rows[0].transport_json = split(Uuid::new_v4());
        assert!(pair_for(&catalog, &rows, "raw").is_some());
        assert!(pair_for(&catalog, &rows, "clash").is_none());
        assert!(pair_for(&catalog, &rows, "singbox").is_none());
        Ok(())
    }
}
