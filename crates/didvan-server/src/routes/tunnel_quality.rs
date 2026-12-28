use super::{
    AdminRole, ApiError, AppState, AuthContext, ConnectInfo, DbError, Deserialize, Extension,
    HashMap, HeaderMap, Json, Path, Report, Serialize, SocketAddr, State, Status, Tunnel, Utc,
    Uuid, Value, audit, json, load,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    every: u32,
    min_kbps: u64,
    max_cpu: u64,
    max_rss: u64,
    max_ms: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            every: 0,
            min_kbps: 0,
            max_cpu: 90,
            max_rss: 256,
            max_ms: 350,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Reading {
    at: i64,
    transport: String,
    pool: u8,
    kbps: u64,
    rtt_us: u64,
    cpu: Option<u64>,
    rss: Option<u64>,
    survey: bool,
    checked: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Profile {
    mode: String,
    pool: u8,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Quality {
    limits: Limits,
    history: Vec<Reading>,
    next: i64,
    probe: i64,
    trial: Option<Trial>,
    winner: Option<Profile>,
    outcome: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Trial {
    revision: Uuid,
    started: i64,
    since: i64,
    profiles: Vec<Profile>,
    cursor: usize,
    speeds: Vec<u64>,
    scores: Vec<u64>,
}
impl Trial {
    fn new(t: &Tunnel, now: i64) -> Self {
        let mut profiles = Vec::new();
        let mut add = |mode: &str, pool| {
            profiles.push(Profile {
                mode: mode.into(),
                pool,
            });
        };
        if t.transport == "auto" {
            add("quic", 0);
        }
        if t.maps.iter().any(|m| m.udp) {
            add("h2", 0);
            add("wss", 0);
        } else {
            add("tcp", 2);
            add("tcpmux", 2);
            add("h2", 2);
            add("wss", 2);
            if !t.compact {
                add("tcp", 8);
                add("tcpmux", 8);
                add("h2", 8);
                add("wss", 8);
            }
        }
        Self {
            revision: Uuid::new_v4(),
            started: now,
            since: now,
            profiles,
            cursor: 0,
            speeds: vec![],
            scores: vec![],
        }
    }
    fn finish_step(&mut self, now: i64) -> bool {
        self.speeds.sort_unstable();
        let rate = if self.speeds.len() == 3 {
            self.speeds[1]
        } else {
            0
        };
        self.scores.push(rate);
        self.speeds.clear();
        self.cursor += 1;
        self.revision = Uuid::new_v4();
        self.since = now;
        self.cursor == self.profiles.len()
    }
    fn best(&self) -> Option<Profile> {
        let mut best = 0;
        let mut choice = None;
        for (profile, rate) in self.profiles.iter().zip(&self.scores) {
            if *rate > best + best / 10 {
                best = *rate;
                choice = Some(profile.clone());
            }
        }
        choice
    }
}
impl Quality {
    fn record(&mut self, r: &Report, t: &Tunnel, now: i64, trial: Option<&Profile>) {
        let (mode, pool) = trial.map_or_else(
            || {
                (
                    serde_json::to_value(&r.status)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default(),
                    t.pool,
                )
            },
            |p| (p.mode.clone(), p.pool),
        );
        self.history.push(Reading {
            at: now,
            transport: mode,
            pool,
            kbps: r.kbps.min(1_000_000_000),
            rtt_us: r.rtt_us,
            cpu: r.agent_cpu_milli,
            rss: r.rss_kib,
            survey: trial.is_some(),
            checked: r.checked,
        });
        if self.history.len() > 96 {
            self.history.remove(0);
        }
    }
    fn advance(&mut self, t: &mut Tunnel, reports: &[Report], now: i64, manual: i64) -> bool {
        let mut changed = false;
        if let Some(mut trial) = self.trial.take() {
            let found = reports
                .iter()
                .find(|r| r.id == t.id && r.revision == trial.revision);
            if now - trial.started > 480
                || found.is_some_and(|r| matches!(r.status, Status::Denied))
            {
                self.outcome = "expired".into();
                self.probe = 0;
                return true;
            }
            if let Some(r) = found.filter(|r| r.online()) {
                if self.probe > 0 && r.checked == self.probe as u64 {
                    self.record(r, t, now, trial.profiles.get(trial.cursor));
                    trial.speeds.push(r.kbps.min(1_000_000_000));
                    self.probe = 0;
                    changed = true;
                }
                if self.probe == 0 && trial.speeds.len() < 3 && r.checked < now as u64 {
                    self.probe = now;
                    changed = true;
                }
            }
            if trial.speeds.len() >= 3 || now - trial.since >= 45 {
                self.probe = 0;
                changed = true;
                if trial.finish_step(now) {
                    self.winner = trial.best();
                    if let Some(ref best) = self.winner {
                        t.transport.clone_from(&best.mode);
                        t.pool = best.pool;
                        t.revision = Uuid::new_v4();
                        self.outcome = "selected".into();
                    } else {
                        self.outcome = "failed".into();
                    }
                    return true;
                }
            }
            self.trial = Some(trial);
        } else {
            if let Some(r) = reports
                .iter()
                .find(|r| r.id == t.id && r.revision == t.revision && r.online())
            {
                let wanted = manual.max(self.probe);
                if wanted > 0
                    && r.checked == wanted as u64
                    && self.history.last().is_none_or(|h| h.checked != r.checked)
                {
                    self.record(r, t, now, None);
                    self.probe = 0;
                    self.next = now + i64::from(self.limits.every) * 60;
                    changed = true;
                }
                if self.limits.every > 0
                    && now >= self.next
                    && self.probe == 0
                    && manual == 0
                    && r.active == 0
                {
                    self.probe = now;
                    self.next = now + i64::from(self.limits.every) * 60;
                    changed = true;
                }
            }
            if self.probe != 0 && now - self.probe >= 60 {
                self.probe = 0;
                changed = true;
            }
        }
        changed
    }
}

fn decode(doc: &str) -> Result<Quality, ApiError> {
    serde_json::from_str(doc).map_err(|_| ApiError::Internal("invalid tunnel history".into()))
}
type Records = HashMap<String, (String, String)>;
pub(super) async fn records(state: &AppState, node: Option<Uuid>) -> Result<Records, ApiError> {
    let list=sqlx::query_as::<_,(String,String,String)>("SELECT q.tunnel_id,q.revision,q.doc FROM tunnel_insights q JOIN tunnels t ON t.id=q.tunnel_id WHERE ?1 IS NULL OR t.ingress=?1 OR t.exit_node=?1")
        .bind(node.map(|n|n.to_string())).fetch_all(state.db.pool()).await.map_err(DbError::from)?;
    Ok(list.into_iter().map(|(k, r, d)| (k, (r, d))).collect())
}
fn snapshot(t: &Tunnel, rows: &Records) -> Result<Quality, ApiError> {
    let Some((rev, doc)) = rows.get(&t.id.to_string()) else {
        return Ok(Quality::default());
    };
    let mut q = decode(doc)?;
    if t.revision.to_string() != *rev {
        q.probe = 0;
        q.trial = None;
        q.winner = None;
        q.outcome.clear();
    }
    Ok(q)
}
pub(super) async fn apply(
    state: &AppState,
    t: &mut Tunnel,
    rows: &Records,
    reports: &[Report],
    ingress: bool,
    manual: i64,
    capable: bool,
) -> Result<(i64, bool), ApiError> {
    let id = t.id.to_string();
    if !rows.contains_key(&id) && manual == 0 {
        return Ok((0, false));
    }
    let original = t.revision;
    let now = Utc::now().timestamp();
    let mut q = snapshot(t, rows)?;
    if q.trial.is_some() && !capable {
        q.trial = None;
        q.outcome = "expired".into();
        q.probe = 0;
        sqlx::query("UPDATE tunnel_insights SET doc=?1 WHERE tunnel_id=?2 AND doc=?3")
            .bind(json!(q).to_string())
            .bind(id)
            .bind(rows.get(&t.id.to_string()).map(|e| &e.1))
            .execute(state.db.pool())
            .await
            .map_err(DbError::from)?;
        return Ok((0, false));
    }
    if ingress && q.advance(t, reports, now, manual) {
        let mut tx = state.db.pool().begin().await.map_err(DbError::from)?;
        let changed=sqlx::query("INSERT INTO tunnel_insights(tunnel_id,revision,doc) SELECT id,?2,?3 FROM tunnels WHERE id=?1 AND json_extract(doc,'$.revision')=?4 ON CONFLICT(tunnel_id) DO UPDATE SET revision=excluded.revision,doc=excluded.doc WHERE tunnel_insights.doc=?5")
           .bind(&id).bind(t.revision.to_string()).bind(json!(q).to_string()).bind(original.to_string()).bind(rows.get(&id).map(|p|&p.1))
           .execute(&mut *tx).await.map_err(DbError::from)?;
        if changed.rows_affected() != 1 {
            return Err(ApiError::Conflict("tunnel policy changed".into()));
        }
        if original != t.revision {
            t.validate()?;
            sqlx::query(
                "UPDATE tunnels SET doc=?1 WHERE id=?2 AND json_extract(doc,'$.revision')=?3",
            )
            .bind(json!(t).to_string())
            .bind(&id)
            .bind(original.to_string())
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
        }
        tx.commit().await.map_err(DbError::from)?;
    }
    if let Some(trial) = &q.trial {
        if now - trial.started > 480 {
            return Ok((0, false));
        }
        let p = trial
            .profiles
            .get(trial.cursor)
            .ok_or_else(|| ApiError::Internal("invalid profile".into()))?;
        t.transport.clone_from(&p.mode);
        t.pool = p.pool;
        t.revision = trial.revision;
        return Ok((q.probe, true));
    }
    Ok((q.probe.max(manual), false))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    action: String,
    revision: Uuid,
    limits: Option<Limits>,
}
pub async fn configure(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(body): Json<Settings>,
) -> Result<Json<Value>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let _guard = state.config_lock.lock().await;
    let t = load(&state, None)
        .await?
        .into_iter()
        .find(|t| t.id == id && t.revision == body.revision)
        .ok_or_else(|| ApiError::Conflict("refresh tunnel first".into()))?;
    let docs = records(&state, Some(t.ingress)).await?;
    let mut q = snapshot(&t, &docs)?;
    let now = Utc::now().timestamp();
    match body.action.as_str() {
        "limits" => {
            let limits = body
                .limits
                .ok_or_else(|| ApiError::BadRequest("missing thresholds".into()))?;
            if !matches!(limits.every, 0 | 1 | 5 | 15 | 60)
                || limits.min_kbps > 1_000_000_000
                || limits.max_cpu > 10000
                || limits.max_rss > 1_000_000
                || limits.max_ms > 60_000
            {
                return Err(ApiError::BadRequest("invalid thresholds".into()));
            }
            q.limits = limits;
            if q.trial.is_none() {
                q.next = 0;
                q.probe = 0;
            }
        }
        "survey"
            if t.enabled && q.trial.is_none() && t.group.is_empty() && t.transport != "quic" =>
        {
            let peers:Vec<String>=sqlx::query_scalar("SELECT reports FROM tunnel_peers WHERE node_id IN (?1,?2) AND seen>?3 AND protocol>=5")
                .bind(t.ingress.to_string()).bind(t.exit.to_string()).bind(now-20).fetch_all(state.db.pool()).await.map_err(DbError::from)?;
            if peers.len() != 2
                || !peers.iter().all(|raw| {
                    serde_json::from_str::<Vec<Report>>(raw).is_ok_and(|list| {
                        list.iter().any(|r| {
                            r.id == id && r.revision == t.revision && r.online() && r.active == 0
                        })
                    })
                })
            {
                return Err(ApiError::Conflict("two idle 0.7 agents required".into()));
            }
            q.trial = Some(Trial::new(&t, now));
            q.probe = 0;
            q.winner = None;
            q.outcome = "running".into();
        }
        "cancel" if q.trial.is_some() => {
            q.trial = None;
            q.outcome = "cancelled".into();
            q.probe = 0;
        }
        "clear" if q.trial.is_none() => q.history.clear(),
        _ => return Err(ApiError::Conflict("action unavailable".into())),
    }
    let changed=sqlx::query("INSERT INTO tunnel_insights(tunnel_id,revision,doc) VALUES(?1,?2,?3) ON CONFLICT(tunnel_id) DO UPDATE SET revision=excluded.revision,doc=excluded.doc WHERE tunnel_insights.doc=?4")
        .bind(id.to_string()).bind(t.revision.to_string()).bind(json!(q).to_string()).bind(docs.get(&id.to_string()).map(|e|&e.1)).execute(state.db.pool()).await.map_err(DbError::from)?;
    if changed.rows_affected() != 1 {
        return Err(ApiError::Conflict("quality changed, refresh".into()));
    }
    audit(&state, &auth, &format!("tunnel.{}", body.action), id).await?;
    Ok(Json(json!(q)))
}
pub(super) async fn summary(
    state: &AppState,
    tunnels: &[Tunnel],
    peers: &[Value],
) -> Result<Value, ApiError> {
    let docs = records(state, None).await?;
    let mut out = json!({});
    let now = Utc::now().timestamp();
    for t in tunnels {
        let mut q = snapshot(t, &docs)?;
        let mut alerts = Vec::new();
        if t.enabled && q.trial.is_none() {
            for node in [t.ingress, t.exit] {
                let r = peers
                    .iter()
                    .find(|p| p["node"] == node.to_string() && p["online"] == true)
                    .and_then(|p| p["reports"].as_array())
                    .and_then(|list| {
                        list.iter().find(|r| {
                            r["id"] == t.id.to_string() && r["revision"] == t.revision.to_string()
                        })
                    });
                let Some(r) = r else {
                    alerts.push("offline");
                    continue;
                };
                if r["status"] == "waiting" || r["status"] == "denied" {
                    alerts.push("offline");
                }
                let limits = &q.limits;
                if limits.max_cpu > 0
                    && r["agent_cpu_milli"].as_u64().unwrap_or_default() > limits.max_cpu * 10
                {
                    alerts.push("cpu");
                }
                if limits.max_rss > 0
                    && r["rss_kib"].as_u64().unwrap_or_default() > limits.max_rss * 1024
                {
                    alerts.push("memory");
                }
                if limits.max_ms > 0
                    && r["rtt_us"].as_u64().unwrap_or_default() > limits.max_ms * 1000
                {
                    alerts.push("latency");
                }
            }
            if let Some(last) = q.history.iter().rev().find(|h| !h.survey)
                && now - last.at <= i64::from(q.limits.every.max(5)) * 120
                && (last.kbps == 0 || last.kbps < q.limits.min_kbps)
            {
                alerts.push("speed");
            }
        }
        alerts.sort_unstable();
        alerts.dedup();
        let count = q.history.len();
        if count > 8 {
            q.history.drain(..count - 8);
        }
        let mut doc = json!(q);
        doc["alerts"] = json!(alerts);
        doc["count"] = json!(count);
        out[t.id.to_string()] = doc;
    }
    Ok(out)
}
pub async fn history(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let raw: Option<String> =
        sqlx::query_scalar("SELECT doc FROM tunnel_insights WHERE tunnel_id=?1")
            .bind(id.to_string())
            .fetch_optional(state.db.pool())
            .await
            .map_err(DbError::from)?;
    Ok(Json(match raw {
        Some(doc) => json!(decode(&doc)?.history),
        None => json!([]),
    }))
}

#[derive(Debug, Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Slot {
    current: String,
    latest: String,
    previous: Option<String>,
    target: Option<String>,
    request: Option<Uuid>,
    result: String,
    expires: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    cert: String,
    current: String,
    latest: String,
    previous: Option<String>,
    request: Option<Uuid>,
    result: String,
}
pub async fn inventory(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    auth: AuthContext,
    Json(body): Json<Inventory>,
) -> Result<Json<Value>, ApiError> {
    let ip = super::super::auth::client_ip_addr(&headers, peer);
    let id = super::super::ops::agent_node(&state, &auth, ip).await?.id;
    let _guard = state.config_lock.lock().await;
    let raw:Option<Option<String>>=sqlx::query_scalar("SELECT r.doc FROM tunnel_peers p LEFT JOIN tunnel_releases r ON p.node_id=r.node_id WHERE p.node_id=?1 AND p.cert=?2").bind(id.to_string()).bind(&body.cert).fetch_optional(state.db.pool()).await.map_err(DbError::from)?;
    let Some(doc) = raw else {
        return Err(ApiError::Conflict("pin mismatch".into()));
    };
    if body.latest != "0.7.0"
        || body.previous.as_ref().is_some_and(|p| p != "0.6.0")
        || !(body.current == body.latest || Some(&body.current) == body.previous.as_ref())
        || !matches!(body.result.as_str(), "" | "restored" | "failed" | "applied")
    {
        return Err(ApiError::BadRequest("invalid local slots".into()));
    }
    let mut slot: Slot = doc
        .and_then(|d| serde_json::from_str(&d).ok())
        .unwrap_or_default();
    let now = Utc::now().timestamp();
    slot.current = body.current;
    slot.latest = body.latest;
    slot.previous = body.previous;
    if slot.request.is_some()
        && (slot.request == body.request
            || slot.expires <= now
            || slot.target.as_ref() == Some(&slot.current))
    {
        slot.result = if slot.request == body.request {
            body.result
        } else if slot.expires <= now {
            "expired".into()
        } else {
            "applied".into()
        };
        slot.request = None;
        slot.target = None;
    }
    sqlx::query("INSERT INTO tunnel_releases(node_id,seen,doc) VALUES(?1,?2,?3) ON CONFLICT(node_id) DO UPDATE SET seen=excluded.seen,doc=excluded.doc")
        .bind(id.to_string()).bind(now).bind(json!(slot).to_string()).execute(state.db.pool()).await.map_err(DbError::from)?;
    Ok(Json(json!({"request":slot.request,"target":slot.target})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    target: String,
    current: String,
}
pub async fn select(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(body): Json<Selection>,
) -> Result<Json<Value>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let _guard = state.config_lock.lock().await;
    let now = Utc::now().timestamp();
    let doc: Option<String> =
        sqlx::query_scalar("SELECT doc FROM tunnel_releases WHERE node_id=?1 AND seen>?2")
            .bind(id.to_string())
            .bind(now - 150)
            .fetch_optional(state.db.pool())
            .await
            .map_err(DbError::from)?;
    let mut slot: Slot = doc
        .and_then(|d| serde_json::from_str(&d).ok())
        .ok_or_else(|| ApiError::Conflict("local updater offline".into()))?;
    if slot.current != body.current
        || slot.current == body.target
        || slot.request.is_some()
        || !(body.target == slot.latest || Some(&body.target) == slot.previous.as_ref())
    {
        return Err(ApiError::Conflict("not staged or already queued".into()));
    }
    slot.target = Some(body.target);
    slot.request = Some(Uuid::new_v4());
    slot.expires = now + 180;
    slot.result = "pending".into();
    sqlx::query("UPDATE tunnel_releases SET doc=?1 WHERE node_id=?2")
        .bind(json!(slot).to_string())
        .bind(id.to_string())
        .execute(state.db.pool())
        .await
        .map_err(DbError::from)?;
    audit(&state, &auth, "tunnel.release", id).await?;
    Ok(Json(json!(slot)))
}
pub(super) async fn slots(state: &AppState) -> Result<Value, ApiError> {
    let rows: Vec<(String, i64, String)> =
        sqlx::query_as("SELECT node_id,seen,doc FROM tunnel_releases")
            .fetch_all(state.db.pool())
            .await
            .map_err(DbError::from)?;
    let mut data = json!({});
    for (node, seen, doc) in rows {
        if let Ok(mut slot) = serde_json::from_str::<Value>(&doc) {
            slot["online"] = json!(Utc::now().timestamp() - seen < 150);
            data[node] = slot;
        }
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::{Quality, Trial, Tunnel, Uuid, decode};
    use serde_json::json;
    #[test]
    fn bounded_survey_and_tie_break() -> Result<(), Box<dyn std::error::Error>> {
        let mut t: Tunnel = serde_json::from_value(
            json!({"ingress":Uuid::new_v4(),"exit":Uuid::new_v4(),"name":"demo","reverse":true,"transport":"auto","enabled":true,"endpoints":["127.0.0.1:8123"],"maps":[{"listen":1111,"target":2222,"udp":false}]}),
        )?;
        let mut test = Trial::new(&t, 10);
        assert_eq!(test.profiles.len(), 9);
        test.speeds = vec![200, 1, 100];
        assert!(!test.finish_step(15));
        test.speeds = vec![103, 109, 9000];
        assert!(!test.finish_step(20));
        assert_eq!(test.best().map(|p| p.mode), Some("quic".to_owned()));
        test.speeds = vec![0, 120, 125];
        assert!(!test.finish_step(25));
        assert_eq!(test.best().map(|p| p.mode), Some("tcpmux".to_owned()));
        t.compact = true;
        assert_eq!(Trial::new(&t, 10).profiles.len(), 5);
        t.maps[0].udp = true;
        assert_eq!(Trial::new(&t, 10).profiles.len(), 3);
        let mut q = Quality {
            trial: Some(Trial::new(&t, 10)),
            ..Quality::default()
        };
        assert!(q.advance(&mut t, &[], 500, 0));
        assert!(q.trial.is_none());
        assert_eq!(q.outcome, "expired");
        assert!(decode("invalid").is_err());
        Ok(())
    }
}
