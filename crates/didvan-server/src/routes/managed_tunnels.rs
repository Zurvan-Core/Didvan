#[path = "tunnel_quality.rs"]
pub(super) mod quality;
use crate::{auth::AuthContext, error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{ConnectInfo, Extension, Path, State},
    http::{HeaderMap, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::Utc;
use didvan_db::DbError;
use didvan_shared::AdminRole;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mapping {
    listen: u16,
    target: u16,
    udp: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    backups: Vec<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    balance: bool,
}
impl Mapping {
    fn valid_pool(&self, link: u16, reverse: bool) -> bool {
        self.backups.len() <= 3
            && (!self.udp || self.backups.is_empty())
            && (!self.balance || !self.backups.is_empty())
            && self.backups.iter().enumerate().all(|(i, p)| {
                *p != 0
                    && *p != self.target
                    && (reverse || *p != link)
                    && !self.backups[..i].contains(p)
            })
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tunnel {
    #[serde(default)]
    pub(super) id: Uuid,
    #[serde(default)]
    pub(super) revision: Uuid,
    pub(super) name: String,
    pub(super) ingress: Uuid,
    pub(super) exit: Uuid,
    pub(super) enabled: bool,
    pub(super) reverse: bool,
    pub(super) transport: String,
    pub(super) endpoints: Vec<SocketAddr>,
    pub(super) maps: Vec<Mapping>,
    #[serde(default)]
    pub(super) group: String,
    #[serde(default)]
    pub(super) priority: u8,
    #[serde(default)]
    pub(super) compact: bool,
    #[serde(default)]
    pub(super) pool: u8,
}
impl Tunnel {
    fn needs_v4(&self) -> bool {
        self.pool != 0 || matches!(self.transport.as_str(), "tcp" | "tcpmux")
    }

    fn ports(&self) -> Vec<(Uuid, u16, bool)> {
        let mut ports: Vec<_> = self
            .maps
            .iter()
            .map(|m| (self.ingress, m.listen, m.udp))
            .collect();
        if let Some(addr) = self.endpoints.first() {
            let node = if self.reverse {
                self.ingress
            } else {
                self.exit
            };
            for udp in [false, true] {
                if self.transport == "auto" || udp == (self.transport == "quic") {
                    ports.push((node, addr.port(), udp));
                }
            }
        }
        ports
    }
    pub(super) fn validate(&self) -> Result<(), ApiError> {
        let bad = || ApiError::BadRequest("invalid tunnel, endpoints or port mappings".into());
        let Some(first) = self.endpoints.first() else {
            return Err(bad());
        };
        let ports = self.ports();
        if self.group.len() > 40
            || !self
                .group
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || self.ingress == self.exit
            || self.name.trim().is_empty()
            || self.name.len() > 128
            || !matches!(
                self.transport.as_str(),
                "auto" | "h2" | "quic" | "wss" | "tcp" | "tcpmux"
            )
            || self.pool > 8
            || (self.pool != 0 && matches!(self.transport.as_str(), "auto" | "quic"))
            || ((self.pool > 1 || matches!(self.transport.as_str(), "tcp" | "tcpmux"))
                && self.maps.iter().any(|m| m.udp))
            || self.endpoints.len() > 4
            || first.port() == 0
            || self.endpoints.iter().any(|e| {
                e.port() != first.port()
                    || e.is_ipv4() != first.is_ipv4()
                    || e.ip().is_unspecified()
                    || e.ip().is_multicast()
            })
            || !(1..=32).contains(&self.maps.len())
            || self.maps.iter().any(|m| {
                !m.valid_pool(first.port(), self.reverse)
                    || m.target == 0
                    || m.listen == 0
                    || (m.udp && !self.group.is_empty())
                    || (if self.reverse { m.listen } else { m.target }) == first.port()
            })
            || ports.iter().collect::<HashSet<_>>().len() != ports.len()
        {
            return Err(bad());
        }
        Ok(())
    }
}
pub(super) async fn load(state: &AppState, node: Option<Uuid>) -> Result<Vec<Tunnel>, ApiError> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT doc FROM tunnels WHERE ?1 IS NULL OR ingress=?1 OR exit_node=?1 ORDER BY rowid",
    )
    .bind(node.map(|x| x.to_string()))
    .fetch_all(state.db.pool())
    .await
    .map_err(DbError::from)?;
    rows.iter()
        .map(|s| {
            serde_json::from_str(s).map_err(|_| ApiError::Internal("invalid tunnel record".into()))
        })
        .collect()
}
pub(super) async fn audit(
    state: &AppState,
    auth: &AuthContext,
    action: &str,
    id: Uuid,
) -> Result<(), ApiError> {
    state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            action,
            "tunnel",
            Some(&id.to_string()),
            "internal",
            "{}",
        )
        .await?;
    Ok(())
}
pub(super) async fn validate_slots(
    state: &AppState,
    t: &Tunnel,
    rows: &[Tunnel],
) -> Result<(), ApiError> {
    let nodes = state.db.list_nodes().await?;
    for id in [t.ingress, t.exit] {
        if !nodes.iter().any(|n| !n.is_local && n.id == id) {
            return Err(ApiError::BadRequest("select two remote nodes".into()));
        }
        if rows
            .iter()
            .filter(|r| r.id != t.id && (r.ingress == id || r.exit == id))
            .count()
            >= 64
        {
            return Err(ApiError::Conflict("node tunnel limit".into()));
        }
    }
    if t.enabled {
        if t.needs_v4() {
            let older:i64=sqlx::query_scalar("SELECT COUNT(*) FROM tunnel_peers WHERE node_id IN (?1,?2) AND protocol<4 AND seen>?3")
                .bind(t.ingress.to_string()).bind(t.exit.to_string()).bind(Utc::now().timestamp()-20)
                .fetch_one(state.db.pool()).await.map_err(DbError::from)?;
            if older > 0 {
                return Err(ApiError::Conflict(
                    "upgrade both tunnel agents to 0.6.0 or later".into(),
                ));
            }
        }
        for other in rows.iter().filter(|r| r.enabled && r.id != t.id) {
            let shared =
                !t.group.is_empty() && t.group == other.group && t.ingress == other.ingress;
            if shared
                && (t.exit == other.exit
                    || !t
                        .maps
                        .iter()
                        .map(|m| m.listen)
                        .eq(other.maps.iter().map(|m| m.listen)))
            {
                return Err(ApiError::Conflict(
                    "group members need distinct exits and identical ordered TCP listen ports"
                        .into(),
                ));
            }
            let used = other.ports();
            for (i, p) in t.ports().iter().enumerate() {
                if let Some(j) = used.iter().position(|q| q == p)
                    && !(shared && i < t.maps.len() && j < other.maps.len())
                {
                    return Err(ApiError::Conflict("another tunnel uses this port".into()));
                }
            }
        }
    }
    Ok(())
}
pub async fn save(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut t): Json<Tunnel>,
) -> Result<Json<Tunnel>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    t.validate()?;
    let _guard = state.config_lock.lock().await;
    let rows = load(&state, None).await?;
    if !t.id.is_nil()
        && !rows
            .iter()
            .any(|a| a.id == t.id && a.revision == t.revision)
    {
        return Err(ApiError::Conflict(
            "tunnel changed, refresh before saving".into(),
        ));
    }
    validate_slots(&state, &t, &rows).await?;
    if t.id.is_nil() {
        t.id = Uuid::new_v4();
    }
    t.revision = Uuid::new_v4();
    sqlx::query("INSERT INTO tunnels (id,ingress,exit_node,doc) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET ingress=excluded.ingress,exit_node=excluded.exit_node,doc=excluded.doc")
        .bind(t.id.to_string()).bind(t.ingress.to_string()).bind(t.exit.to_string()).bind(json!(t).to_string())
        .execute(state.db.pool()).await.map_err(DbError::from)?;
    audit(&state, &auth, "tunnel.saved", t.id).await?;
    Ok(Json(t))
}
pub async fn remove(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let _guard = state.config_lock.lock().await;
    sqlx::query("DELETE FROM tunnels WHERE id=?1")
        .bind(id.to_string())
        .execute(state.db.pool())
        .await
        .map_err(DbError::from)?;
    audit(&state, &auth, "tunnel.deleted", id).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn forget(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let _guard = state.config_lock.lock().await;
    if load(&state, Some(id)).await?.iter().any(|t| t.enabled) {
        return Err(ApiError::Conflict(
            "disable tunnels on this node first".into(),
        ));
    }
    sqlx::query("DELETE FROM tunnel_peers WHERE node_id=?1")
        .bind(id.to_string())
        .execute(state.db.pool())
        .await
        .map_err(DbError::from)?;
    audit(&state, &auth, "tunnel.identity_reset", id).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn list(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Value>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let rows: Vec<(String, String, i64, i64)> =
        sqlx::query_as("SELECT node_id,reports,seen,protocol FROM tunnel_peers")
            .fetch_all(state.db.pool())
            .await
            .map_err(DbError::from)?;
    let peers: Vec<_> = rows
        .into_iter()
        .map(|(node_id, raw, seen,protocol)| {
            let reports: Vec<Report> = serde_json::from_str(&raw).unwrap_or_default();
            json!({"node":node_id,"protocol":protocol,"online":Utc::now().timestamp()-seen<20,"reports":reports})
        })
        .collect();
    let cli: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM tunnel_cli_history WHERE id IN (SELECT id FROM tunnels)",
    )
    .fetch_all(state.db.pool())
    .await
    .map_err(DbError::from)?;
    let readings: HashMap<_, _> = checks(&state, None)
        .await?
        .into_iter()
        .map(|(key, (probe, doc))| {
            let obs: Observation = serde_json::from_str(&doc).unwrap_or_default();
            (key, json!({"probe":probe,"watch":obs}))
        })
        .collect();
    let tunnels = load(&state, None).await?;
    let insights = quality::summary(&state, &tunnels, &peers).await?;
    let releases = quality::slots(&state).await?;
    let installer_sha256 = state
        .tunnel_installer
        .as_ref()
        .map(|kit| kit.digest.as_str());
    Ok(Json(
        json!({"installer_sha256":installer_sha256,"insights":insights,"releases":releases,"peers":peers,"cli":cli,"tunnels":tunnels,"checks":readings,"now":Utc::now().timestamp()}),
    ))
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Denied,
    Waiting,
    Quic,
    H2,
    Wss,
    Tcp,
    Tcpmux,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    id: Uuid,
    revision: Uuid,
    status: Status,
    #[serde(default)]
    active: u64,
    #[serde(default)]
    sent: u64,
    #[serde(default)]
    received: u64,
    #[serde(default)]
    errors: u64,
    #[serde(default)]
    connections: u64,
    #[serde(default)]
    rtt_us: u64,
    #[serde(default)]
    dial_errors: u64,
    #[serde(default)]
    failovers: u64,
    #[serde(default)]
    cooling: usize,
    #[serde(default)]
    checked: u64,
    #[serde(default)]
    kbps: u64,
    #[serde(default)]
    p95_us: u64,
    #[serde(default)]
    switches: u64,
    #[serde(default)]
    drops: u64,
    #[serde(default)]
    selected: bool,
    #[serde(default)]
    compact: bool,
    lanes: Option<u64>,
    peak_lanes: Option<u64>,
    tx_bps: Option<u64>,
    rx_bps: Option<u64>,
    agent_cpu_milli: Option<u64>,
    rss_kib: Option<u64>,
    fds: Option<u64>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heartbeat {
    cert: String,
    reports: Vec<Report>,
}
pub async fn sync(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    auth: AuthContext,
    Json(h): Json<Heartbeat>,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    let version = match headers
        .get("x-tunnel-version")
        .and_then(|v| v.to_str().ok())
    {
        Some("3") if headers.get("x-tunnel-agent").is_some_and(|v| v == "0.7.0") => 5i64,
        Some("4") => 4i64,
        Some("3") if headers.get("x-tunnel-features").is_some_and(|v| v == "4") => 4,
        Some("3") => 3i64,
        Some("2") => 2,
        _ => 1,
    };
    let ip = super::auth::client_ip_addr(&headers, peer);
    let id = super::ops::agent_node(&state, &auth, ip).await?.id;
    let cert = STANDARD
        .decode(&h.cert)
        .map_err(|_| ApiError::BadRequest("bad certificate".into()))?;
    if h.reports.len() > 64
        || cert.len() > 2048
        || rustls::RootCertStore::empty().add(cert.into()).is_err()
    {
        return Err(ApiError::BadRequest("invalid identity or report".into()));
    }
    let result=sqlx::query("INSERT INTO tunnel_peers(node_id,cert,reports,seen,protocol) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(node_id) DO UPDATE SET reports=excluded.reports,seen=excluded.seen,protocol=excluded.protocol WHERE tunnel_peers.cert=excluded.cert")
        .bind(id.to_string()).bind(&h.cert).bind(json!(h.reports).to_string()).bind(Utc::now().timestamp()).bind(version)
        .execute(state.db.pool()).await.map_err(|_|ApiError::Conflict("identity already assigned".into()))?;
    if result.rows_affected() != 1 {
        return Err(ApiError::Conflict("pinned identity mismatch".into()));
    }
    let certs:HashMap<String,(String,i64)>=sqlx::query_as::<_,(String,String,i64)>("SELECT node_id,cert,protocol FROM tunnel_peers WHERE node_id IN (SELECT ingress FROM tunnels WHERE exit_node=?1 UNION SELECT exit_node FROM tunnels WHERE ingress=?1)")
        .bind(id.to_string()).fetch_all(state.db.pool()).await.map_err(DbError::from)?.into_iter().map(|(node,cert,v)|(node,(cert,v))).collect();
    let records = if version >= 3 {
        checks(&state, Some(id)).await?
    } else {
        HashMap::new()
    };
    let quality_docs = quality::records(&state, Some(id)).await?;
    let mut plans = Vec::new();
    for mut t in load(&state, Some(id)).await?.into_iter().filter(|t| {
        t.enabled
            && (version >= 2 || t.maps.iter().all(|m| m.backups.is_empty()))
            && (version >= 3
                || (t.group.is_empty()
                    && !t.compact
                    && t.transport != "wss"
                    && (t.transport == "quic" || t.maps.iter().all(|m| !m.udp))))
    }) {
        let ingress = t.ingress == id;
        let other = if ingress { t.exit } else { t.ingress };
        if let Some((cert, peer_version)) = certs.get(&other.to_string()) {
            if t.needs_v4() && (version < 4 || *peer_version < 4) {
                continue;
            }
            let manual = if ingress && version >= 3 {
                monitor(&state, &t, &records, &h.reports).await?
            } else {
                0
            };
            let (probe, survey) = quality::apply(
                &state,
                &mut t,
                &quality_docs,
                &h.reports,
                ingress,
                manual,
                version >= 5 && *peer_version >= 5,
            )
            .await?;
            let mut plan = json!({"id":t.id,"revision":t.revision,"ingress":ingress,"peer_cert":cert,"maps":t.maps,"reverse":t.reverse,"transport":t.transport,"endpoints":t.endpoints});
            if version >= 3 {
                plan["group"] = json!(t.group);
                plan["priority"] = json!(t.priority);
                plan["compact"] = json!(t.compact);
                if version >= 4 {
                    plan["pool"] = json!(t.pool);
                }
                if ingress {
                    plan["probe"] = json!(probe);
                }
            }
            if survey {
                plan["survey"] = json!(true);
            }
            plans.push(plan);
        }
    }
    Ok((
        [(
            "x-tunnel-version",
            match version {
                5 => "5",
                4 => "4",
                3 => "3",
                _ => "2",
            },
        )],
        Json(plans),
    ))
}
const DURATION: i64 = 72 * 3600;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Observation {
    start: i64,
    stop: i64,
    last: i64,
    covered: i64,
    healthy: i64,
    samples: u64,
    peak_rtt_us: u64,
    peak_active: u64,
    start_rss: u64,
    peak_rss: u64,
    end_rss: u64,
    peak_fd: u64,
    #[serde(default)]
    peak_bps: u64,
    #[serde(default)]
    peak_lanes: u64,
    #[serde(default)]
    peak_cpu_milli: u64,
    end_fd: u64,
    offline_events: u64,
    last_up: bool,
    last_drops: u64,
}

impl Observation {
    fn open(&self, now: i64) -> bool {
        self.start > 0 && self.stop == 0 && now < self.start + DURATION
    }
    fn sample(&mut self, now: i64, r: &Report) -> bool {
        if !self.open(now)
            || now <= self.last
            || (self.last != 0
                && now - self.last < 10
                && r.drops == self.last_drops
                && self.last_up == r.online())
        {
            return false;
        }
        let up = r.online();
        if self.last != 0 {
            let elapsed = now - self.last;
            if elapsed <= 20 {
                self.covered += elapsed;
                if up && self.last_up && self.last_drops == r.drops {
                    self.healthy += elapsed;
                }
            }
            let observed = r.drops.saturating_sub(self.last_drops);
            let broken = self.last_up && (!up || elapsed > 20 || r.drops < self.last_drops);
            self.offline_events = self
                .offline_events
                .saturating_add(observed.max(u64::from(broken)));
        }
        self.last_drops = r.drops;
        self.samples += 1;
        self.last = now;
        self.last_up = up;
        self.peak_rtt_us = self.peak_rtt_us.max(r.rtt_us);
        self.peak_active = self.peak_active.max(r.active);
        self.peak_bps = self.peak_bps.max(
            r.tx_bps
                .unwrap_or_default()
                .saturating_add(r.rx_bps.unwrap_or_default()),
        );
        self.peak_lanes = self.peak_lanes.max(r.peak_lanes.unwrap_or_default());
        self.peak_cpu_milli = self
            .peak_cpu_milli
            .max(r.agent_cpu_milli.unwrap_or_default());
        if let Some(v) = r.rss_kib {
            if self.start_rss == 0 {
                self.start_rss = v;
            }
            self.peak_rss = self.peak_rss.max(v);
            self.end_rss = v;
        }
        if let Some(v) = r.fds {
            self.peak_fd = self.peak_fd.max(v);
            self.end_fd = v;
        }
        true
    }
}

impl Report {
    fn online(&self) -> bool {
        matches!(
            self.status,
            Status::Quic | Status::H2 | Status::Wss | Status::Tcp | Status::Tcpmux
        )
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    action: String,
    revision: Uuid,
}

pub async fn action(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(body): Json<Action>,
) -> Result<Json<Value>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let _guard = state.config_lock.lock().await;
    let tunnel = load(&state, None)
        .await?
        .into_iter()
        .find(|t| t.id == id && t.revision == body.revision && t.enabled)
        .ok_or_else(|| ApiError::Conflict("enable and refresh the tunnel".into()))?;
    let now = Utc::now().timestamp();
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tunnel_peers WHERE node_id IN (?1,?2) AND protocol>=3 AND seen>?3",
    )
    .bind(tunnel.ingress.to_string())
    .bind(tunnel.exit.to_string())
    .bind(now - 20)
    .fetch_one(state.db.pool())
    .await
    .map_err(DbError::from)?;
    if count != 2 && body.action != "stop" {
        return Err(ApiError::Conflict(
            "both agents must be online and at version 0.3 or later".into(),
        ));
    }
    let rev = tunnel.revision.to_string();
    let mut tx = state.db.pool().begin().await.map_err(DbError::from)?;
    sqlx::query("INSERT INTO tunnel_checks(tunnel_id,revision) VALUES(?1,?2) ON CONFLICT(tunnel_id) DO UPDATE SET revision=excluded.revision,probe=0,observation='{}' WHERE tunnel_checks.revision<>excluded.revision")
        .bind(id.to_string()).bind(&rev).execute(&mut *tx).await.map_err(DbError::from)?;
    let (mut probe, doc): (i64, String) =
        sqlx::query_as("SELECT probe,observation FROM tunnel_checks WHERE tunnel_id=?1")
            .bind(id.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(DbError::from)?;
    let mut obs: Observation = serde_json::from_str(&doc).unwrap_or_default();
    match body.action.as_str() {
        "probe" if now - probe >= 30 => probe = now,
        "start" if !obs.open(now) => {
            obs = Observation {
                start: now,
                ..Observation::default()
            }
        }
        "stop" if obs.open(now) => obs.stop = now,
        _ => {
            return Err(ApiError::Conflict(
                "action unavailable or test already requested within 30 seconds".into(),
            ));
        }
    }
    sqlx::query("UPDATE tunnel_checks SET probe=?1,observation=?2 WHERE tunnel_id=?3")
        .bind(probe)
        .bind(json!(obs).to_string())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    tx.commit().await.map_err(DbError::from)?;
    audit(&state, &auth, &format!("tunnel.{}", body.action), id).await?;
    Ok(Json(json!({"probe":probe,"watch":obs})))
}

type Checks = HashMap<String, (i64, String)>;
async fn checks(state: &AppState, node: Option<Uuid>) -> Result<Checks, ApiError> {
    let rows:Vec<(String,i64,String)>=sqlx::query_as("SELECT c.tunnel_id,c.probe,c.observation FROM tunnel_checks c JOIN tunnels t ON t.id=c.tunnel_id WHERE (?1 IS NULL OR t.ingress=?1) AND c.revision=json_extract(t.doc,'$.revision')")
        .bind(node.map(|n|n.to_string())).fetch_all(state.db.pool()).await.map_err(DbError::from)?;
    Ok(rows
        .into_iter()
        .map(|(id, probe, doc)| (id, (probe, doc)))
        .collect())
}

async fn monitor(
    state: &AppState,
    t: &Tunnel,
    records: &Checks,
    reports: &[Report],
) -> Result<i64, ApiError> {
    let Some((probe, doc)) = records.get(&t.id.to_string()) else {
        return Ok(0);
    };
    let now = Utc::now().timestamp();
    let mut obs: Observation = serde_json::from_str(doc).unwrap_or_default();
    if let Some(r) = reports
        .iter()
        .find(|r| r.id == t.id && r.revision == t.revision)
        && obs.sample(now, r)
    {
        sqlx::query("UPDATE tunnel_checks SET observation=?1 WHERE tunnel_id=?2 AND revision=?3 AND observation=?4")
            .bind(json!(obs).to_string()).bind(t.id.to_string()).bind(t.revision.to_string()).bind(doc)
            .execute(state.db.pool()).await.map_err(DbError::from)?;
    }
    Ok(if *probe > 0 && (0..60).contains(&(now - *probe)) {
        *probe
    } else {
        0
    })
}

pub async fn metrics(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    use std::fmt::Write;
    if auth.scope.as_deref() == Some("read_only") && auth.edge.is_none() {
        auth.require_permission(&state, "monitoring", false).await?;
    } else {
        auth.require_role(AdminRole::SuperAdmin)?;
    }
    let now = Utc::now().timestamp();
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT node_id,reports FROM tunnel_peers WHERE seen>?1")
            .bind(now - 20)
            .fetch_all(state.db.pool())
            .await
            .map_err(DbError::from)?;
    let mut reports = HashMap::new();
    for (node, raw) in rows {
        for r in serde_json::from_str::<Vec<Report>>(&raw).unwrap_or_default() {
            reports.insert((node.clone(), r.id, r.revision), r);
        }
    }
    let mut families = std::collections::BTreeMap::<&str, String>::new();
    for t in load(&state, None).await?.into_iter().filter(|t| t.enabled) {
        for (role, node) in [("ingress", t.ingress), ("exit", t.exit)] {
            let sample = reports.get(&(node.to_string(), t.id, t.revision));
            let mut metric = |key: &'static str, v: u64| {
                let _ = writeln!(
                    families.entry(key).or_default(),
                    "zurvan_{key}{{tunnel=\"{}\",role=\"{role}\"}} {v}",
                    t.id
                );
            };
            metric("link_up", u64::from(sample.is_some_and(Report::online)));
            let Some(r) = sample else { continue };
            metric("active", r.active);
            for (key, sample) in [
                ("pool_connections", r.lanes),
                ("pool_peak_connections", r.peak_lanes),
                ("transmit_bits_per_second", r.tx_bps),
                ("receive_bits_per_second", r.rx_bps),
                ("agent_cpu_millicores", r.agent_cpu_milli),
            ] {
                if let Some(v) = sample {
                    metric(key, v);
                }
            }
            metric("sent_bytes_total", r.sent);
            metric("received_bytes_total", r.received);
            metric("errors_total", r.errors);
            metric("service_failovers_total", r.failovers);
            metric("switches_total", r.switches);
            metric("disconnects_total", r.drops);
            metric("rtt_microseconds", r.rtt_us);
            metric("p95_microseconds", r.p95_us);
            if let Some(kib) = r.rss_kib {
                metric("agent_rss_bytes", kib.saturating_mul(1024));
            }
            if let Some(fds) = r.fds {
                metric("agent_fds", fds);
            }
            if r.checked != 0 {
                metric("test_kbps", r.kbps);
                metric("test_timestamp_seconds", r.checked);
            }
        }
    }
    let mut out = String::new();
    for (key, samples) in families {
        let kind = if key.ends_with("_total") {
            "counter"
        } else {
            "gauge"
        };
        let _ = writeln!(out, "# TYPE zurvan_{key} {kind}");
        out.push_str(&samples);
    }
    Ok((
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        out,
    ))
}

pub async fn batch(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(batch): Json<Vec<Tunnel>>,
) -> Result<Json<Vec<Tunnel>>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if !(1..=32).contains(&batch.len()) {
        return Err(ApiError::BadRequest("import 1 to 32 tunnels".into()));
    }
    let _guard = state.config_lock.lock().await;
    let mut all = load(&state, None).await?;
    let start = all.len();
    for mut item in batch {
        if !item.id.is_nil() || !item.revision.is_nil() || item.enabled || !item.group.is_empty() {
            return Err(ApiError::BadRequest(
                "only new disabled drafts allowed".into(),
            ));
        }
        item.validate()?;
        if all.iter().any(|t| {
            t.ingress == item.ingress
                && (t.name == item.name || t.ports().iter().any(|p| item.ports().contains(p)))
        }) {
            return Err(ApiError::Conflict("duplicate import or port".into()));
        }
        item.enabled = true;
        validate_slots(&state, &item, &all).await?;
        item.enabled = false;
        item.id = Uuid::new_v4();
        item.revision = Uuid::new_v4();
        all.push(item);
    }
    let items = all.split_off(start);
    let mut tx = state.db.pool().begin().await.map_err(DbError::from)?;
    for item in &items {
        sqlx::query("INSERT INTO tunnels(id,ingress,exit_node,doc) VALUES(?1,?2,?3,?4)")
            .bind(item.id.to_string())
            .bind(item.ingress.to_string())
            .bind(item.exit.to_string())
            .bind(json!(item).to_string())
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
    }
    tx.commit().await.map_err(DbError::from)?;
    for item in &items {
        audit(&state, &auth, "tunnel.import", item.id).await?;
    }
    Ok(Json(items))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_interruptions_and_missing_samples() -> Result<(), serde_json::Error> {
        let mut r: Report =
            serde_json::from_value(json!({"id":Uuid::nil(),"revision":Uuid::nil(),"status":"h2"}))?;
        let mut obs = Observation {
            start: 100,
            ..Observation::default()
        };
        assert!(obs.sample(100, &r));
        assert!(!obs.sample(105, &r));
        r.drops = 1;
        assert!(obs.sample(106, &r));
        assert_eq!(obs.offline_events, 1);
        assert!(obs.sample(119, &r));
        assert!(obs.sample(169, &r));
        assert_eq!((obs.covered, obs.healthy, obs.offline_events), (19, 13, 2));
        assert!(!obs.sample(100 + DURATION, &r));
        Ok(())
    }
}
