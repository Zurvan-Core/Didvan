use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use didvan_shared::{
    ActiveConnectionView, AdminRole, AlertSeverity, CliCommandOutput, ConfigRevisionEntry,
    RealityCheckRequest, SelectorEntry, StructuredKeygenResponse, SwitchSelectorRequest,
    ZurvanDynamicUser, ZurvanReloadRequest, ZurvanStatsResponse, ZurvanStatusResponse,
};
use rand::RngCore;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct KeygenQuery {
    pub kind: Option<String>,
}

use crate::auth::AuthContext;
use crate::config_gen::bootstrap_default_zurvan_toml;
use crate::error::ApiError;
use crate::state::AppState;

pub async fn ensure_zurvan_config(config_path: &str, api_base_url: &str) -> Result<(), String> {
    if tokio::fs::try_exists(config_path).await.unwrap_or(false) {
        return Ok(());
    }
    if let Some(parent) = std::path::Path::new(config_path).parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("cannot create config dir: {e}"))?;
    }
    let default_toml = bootstrap_default_zurvan_toml(api_base_url);
    tokio::fs::write(config_path, default_toml)
        .await
        .map_err(|e| format!("cannot write default config '{config_path}': {e}"))?;
    Ok(())
}

pub async fn ensure_config_exists(state: &AppState) -> Result<(), ApiError> {
    if !state.db.list_inbounds().await?.is_empty()
        || state.db.get_setting("managed_config").await?.is_some()
    {
        return crate::sync::persist_users(state).await;
    }
    if !std::path::Path::new(state.zurvan.supervisor.config_path()).exists() {
        let config = bootstrap_default_zurvan_toml(state.zurvan.api.base_url());
        crate::sync::commit(state, crate::sync::stage_config(state, &config)?)?;
    }
    Ok(())
}

pub async fn status(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Json<ZurvanStatusResponse> {
    Json(state.zurvan.status().await)
}

async fn wait_until_ready(state: &AppState) -> Result<(), ApiError> {
    for _ in 0..30 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if state.zurvan.api.snapshot().await.is_ok() {
            if crate::sync::managed() {
                crate::sync::apply_local(state).await?;
            }
            return Ok(());
        }
    }
    state.zurvan.api.snapshot().await?;
    if crate::sync::managed() {
        crate::sync::apply_local(state).await?;
    }
    Ok(())
}

async fn collect_before_stop(state: &AppState) -> Result<(), ApiError> {
    if let Ok(snapshot) = state.zurvan.api.snapshot().await {
        state.db.apply_snapshot(None, &snapshot).await?;
    }
    Ok(())
}

pub async fn start_core(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<ZurvanStatusResponse>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if didvan_zurvan::external_core() {
        return Err(ApiError::Conflict(
            "Manage the external core in RustOps".into(),
        ));
    }
    let _lock = state.config_lock.lock().await;
    ensure_config_exists(&state).await?;
    state
        .zurvan
        .supervisor
        .start()
        .await
        .map_err(ApiError::BadRequest)?;
    wait_until_ready(&state).await?;
    let status = state.zurvan.status().await;
    if let Some(err) = status.last_error.as_deref()
        && status.supervisor_state == didvan_shared::SupervisorState::Crashed
    {
        return Err(ApiError::BadRequest(err.to_owned()));
    }
    state.events.publish_alert(
        AlertSeverity::Info,
        "Zurvan Core Started",
        format!("Started by {}", auth.admin.username),
    );
    Ok(Json(status))
}

pub async fn stop_core(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<ZurvanStatusResponse>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if didvan_zurvan::external_core() {
        return Err(ApiError::Conflict(
            "Manage the external core in RustOps".into(),
        ));
    }
    let _lock = state.config_lock.lock().await;
    collect_before_stop(&state).await?;
    state
        .zurvan
        .supervisor
        .stop()
        .await
        .map_err(ApiError::BadRequest)?;
    state.events.publish_alert(
        AlertSeverity::Warning,
        "Zurvan Core Stopped",
        format!("Stopped by {}", auth.admin.username),
    );
    Ok(Json(state.zurvan.status().await))
}

pub async fn restart_core(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<ZurvanStatusResponse>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if didvan_zurvan::external_core() {
        return Err(ApiError::Conflict(
            "Manage the external core in RustOps".into(),
        ));
    }
    let _lock = state.config_lock.lock().await;
    collect_before_stop(&state).await?;
    ensure_config_exists(&state).await?;
    state
        .zurvan
        .supervisor
        .restart()
        .await
        .map_err(ApiError::BadRequest)?;
    wait_until_ready(&state).await?;
    state.events.publish_alert(
        AlertSeverity::Info,
        "Zurvan Core Restarted",
        format!("Restarted by {}", auth.admin.username),
    );
    Ok(Json(state.zurvan.status().await))
}

pub async fn hot_reload(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<ZurvanReloadRequest>,
) -> Result<Json<CliCommandOutput>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let tmp = tempfile::NamedTempFile::new()
        .map_err(|e| ApiError::Internal(format!("temp config file error: {e}")))?;
    tokio::fs::write(tmp.path(), &req.config_toml)
        .await
        .map_err(|e| ApiError::Internal(format!("failed to write temp config: {e}")))?;

    let tmp_path = tmp.path().to_string_lossy().into_owned();
    let check_out = state.zurvan.cli.check_config(&tmp_path).await?;
    if !check_out.success {
        return Err(ApiError::BadRequest(format!(
            "config validation failed: {}",
            if check_out.stderr.is_empty() {
                check_out.stdout
            } else {
                check_out.stderr
            }
        )));
    }

    let _lock = state.config_lock.lock().await;
    let generation = crate::sync::reload(&state, &req.config_toml).await?;
    let summary = req
        .summary
        .unwrap_or_else(|| "Hot reload via Didvan".to_owned());
    let _ = state
        .db
        .insert_config_revision(generation, &req.config_toml, Some(auth.admin.id), &summary)
        .await;

    state.events.publish_alert(
        AlertSeverity::Info,
        "Zurvan Hot Reload Applied",
        format!(
            "Generation {generation} committed by {}",
            auth.admin.username
        ),
    );

    Ok(Json(check_out))
}

pub async fn doctor(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<CliCommandOutput>, ApiError> {
    let out = state.zurvan.cli.doctor().await?;
    Ok(Json(out))
}

pub async fn keygen(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<CliCommandOutput>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let out = state.zurvan.cli.keygen().await?;
    Ok(Json(out))
}

pub async fn keygen_structured(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<KeygenQuery>,
) -> Result<Json<StructuredKeygenResponse>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let kind = query.kind.as_deref().unwrap_or("all");
    let mut resp = StructuredKeygenResponse {
        uuid: None,
        x25519_private: None,
        x25519_public: None,
        wg_private: None,
        wg_public: None,
        reality_short_id: None,
        vless_decryption: None,
        vless_encryption: None,
        vless_xorpub_dec: None,
        vless_xorpub_enc: None,
        ss2022_128_psk: None,
        ss2022_256_psk: None,
        dnstt_private: None,
        dnstt_public: None,
        raw_stdout: String::new(),
    };

    if state.zurvan.cli.is_available()
        && let Ok(out) = state.zurvan.cli.keygen_kind(kind).await
    {
        resp.raw_stdout.clone_from(&out.stdout);
        for raw_line in out.stdout.lines() {
            let Some((k, v)) = raw_line.split_once(':') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            if val.is_empty() {
                continue;
            }
            match key.as_str() {
                "uuid" => resp.uuid = Some(val),
                "x25519_private" => resp.x25519_private = Some(val),
                "x25519_public" => resp.x25519_public = Some(val),
                "wg_private" => resp.wg_private = Some(val),
                "wg_public" => resp.wg_public = Some(val),
                "reality_short_id" => resp.reality_short_id = Some(val),
                "vless_decryption" => resp.vless_decryption = Some(val),
                "vless_encryption" => resp.vless_encryption = Some(val),
                "vless_xorpub_dec" => resp.vless_xorpub_dec = Some(val),
                "vless_xorpub_enc" => resp.vless_xorpub_enc = Some(val),
                "ss2022_128_psk" => resp.ss2022_128_psk = Some(val),
                "ss2022_256_psk" => resp.ss2022_256_psk = Some(val),
                "dnstt_private" => resp.dnstt_private = Some(val),
                "dnstt_public" => resp.dnstt_public = Some(val),
                _ => {}
            }
        }
    }

    if resp.uuid.is_none() {
        resp.uuid = Some(uuid::Uuid::new_v4().to_string());
    }
    if resp.reality_short_id.is_none() {
        let mut sid = [0_u8; 8];
        rand::rngs::OsRng.fill_bytes(&mut sid);
        resp.reality_short_id = Some(data_encoding::HEXLOWER.encode(&sid));
    }
    if resp.ss2022_128_psk.is_none() {
        let mut k16 = [0_u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut k16);
        resp.ss2022_128_psk = Some(STANDARD.encode(k16));
    }
    if resp.ss2022_256_psk.is_none() {
        let mut k32 = [0_u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut k32);
        resp.ss2022_256_psk = Some(STANDARD.encode(k32));
    }
    if resp.vless_decryption.is_none()
        && let (Some(priv_k), Some(pub_k)) = (
            resp.x25519_private.as_deref(),
            resp.x25519_public.as_deref(),
        )
    {
        resp.vless_decryption = Some(format!("mlkem768x25519plus.native.600s.{priv_k}"));
        resp.vless_encryption = Some(format!("mlkem768x25519plus.native.0rtt.{pub_k}"));
        resp.vless_xorpub_dec = Some(format!("mlkem768x25519plus.xorpub.600s.{priv_k}"));
        resp.vless_xorpub_enc = Some(format!("mlkem768x25519plus.xorpub.0rtt.{pub_k}"));
    }
    if resp.vless_decryption.is_none() {
        let mut raw_priv = [0_u8; 32];
        let mut raw_pub = [0_u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut raw_priv);
        rand::rngs::OsRng.fill_bytes(&mut raw_pub);
        let p1 = URL_SAFE_NO_PAD.encode(raw_priv);
        let p2 = URL_SAFE_NO_PAD.encode(raw_pub);
        resp.vless_decryption = Some(format!("mlkem768x25519plus.native.600s.{p1}"));
        resp.vless_encryption = Some(format!("mlkem768x25519plus.native.0rtt.{p2}"));
        resp.vless_xorpub_dec = Some(format!("mlkem768x25519plus.xorpub.600s.{p1}"));
        resp.vless_xorpub_enc = Some(format!("mlkem768x25519plus.xorpub.0rtt.{p2}"));
    }

    Ok(Json(resp))
}

pub async fn reality_check(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<RealityCheckRequest>,
) -> Result<Json<CliCommandOutput>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let target = req.target.trim();
    if target.is_empty() || target.len() > 255 || target.contains(char::is_whitespace) {
        return Err(ApiError::BadRequest("invalid reality target".to_owned()));
    }
    let out = state.zurvan.cli.reality_check(target).await?;
    Ok(Json(out))
}

pub async fn list_users(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<ZurvanDynamicUser>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let users = state.zurvan.api.list_users().await?;
    Ok(Json(users))
}

pub async fn add_user(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(user): Json<ZurvanDynamicUser>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let _lock = state.config_lock.lock().await;
    if !state.db.list_inbounds().await?.is_empty() {
        return Err(ApiError::Conflict("use the managed users API".into()));
    }
    state.zurvan.api.add_user(&user).await?;
    Ok(StatusCode::CREATED)
}

pub async fn remove_user(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let _lock = state.config_lock.lock().await;
    if !state.db.list_inbounds().await?.is_empty() {
        return Err(ApiError::Conflict("use the managed users API".into()));
    }
    state.zurvan.api.remove_user(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn stats(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<ZurvanStatsResponse>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let traffic = state.zurvan.api.query_stats(false).await?;
    Ok(Json(traffic))
}

pub async fn kill_session(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(session_id): Path<u64>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    state.zurvan.api.kill_session(session_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_connections(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<ActiveConnectionView>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let env = state.zurvan.api.list_connections().await;
    let items = match env {
        Ok(e) => e
            .connections
            .into_iter()
            .filter_map(|v| {
                Some(ActiveConnectionView {
                    id: v.get("id")?.as_u64()?,
                    inbound: v
                        .get("inbound")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    destination: v
                        .get("destination")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    upload: v
                        .get("upload")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0),
                    download: v
                        .get("download")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0),
                })
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    Ok(Json(items))
}

pub async fn list_selectors(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<Vec<SelectorEntry>>, ApiError> {
    let items = state
        .zurvan
        .api
        .list_selectors()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(group, current)| SelectorEntry { group, current })
        .collect();
    Ok(Json(items))
}

pub async fn switch_selector(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(group): Path<String>,
    Json(req): Json<SwitchSelectorRequest>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    state
        .zurvan
        .api
        .switch_selector(&group, req.target.trim())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_revisions(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<ConfigRevisionEntry>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let revisions = state.db.list_config_revisions(50).await?;
    Ok(Json(revisions))
}

#[derive(Debug, Deserialize)]
pub struct LogQuery {
    pub level: Option<String>,
    pub limit: Option<usize>,
}

pub async fn recent_logs(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<LogQuery>,
) -> Result<Json<Vec<didvan_shared::StreamLogEntry>>, ApiError> {
    auth.require_permission(&state, "monitoring", false).await?;
    let limit = query.limit.unwrap_or(150);
    Ok(Json(
        state.events.recent_logs(query.level.as_deref(), limit),
    ))
}

#[derive(Debug, serde::Serialize)]
pub struct GeoFileEntry {
    pub tag: String,
    pub format: String,
    pub source_type: String,
    pub source_url: Option<String>,
    pub local_path: String,
    pub rule_count: i64,
    pub exists: bool,
    pub size_bytes: u64,
    pub updated_at: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct NodeVersionEntry {
    pub node_id: uuid::Uuid,
    pub node_name: String,
    pub status: String,
    pub agent_version: Option<String>,
    pub core_version: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct GeoFilesResponse {
    pub local_core_version: String,
    pub binary_path: String,
    pub rule_sets: Vec<GeoFileEntry>,
    pub node_versions: Vec<NodeVersionEntry>,
}

pub async fn geofiles_status(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<GeoFilesResponse>, ApiError> {
    auth.require_permission(&state, "core", false).await?;
    let status = state.zurvan.status().await;
    let local_core_version = if let Some(health) = status.health {
        health.version
    } else {
        match state.zurvan.cli.run_args(&["--version"]).await {
            Ok(out) if out.success && !out.stdout.trim().is_empty() => out.stdout.trim().to_owned(),
            _ => "not detected".to_owned(),
        }
    };
    let sets = state.db.list_rule_sets().await?;
    let mut rule_sets = Vec::with_capacity(sets.len());
    for rs in sets {
        let meta = tokio::fs::metadata(&rs.local_path).await.ok();
        let exists = meta.is_some();
        let size_bytes = meta.as_ref().map_or(0, std::fs::Metadata::len);
        let updated_at = meta
            .and_then(|m| m.modified().ok())
            .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339());
        rule_sets.push(GeoFileEntry {
            tag: rs.tag,
            format: rs.format,
            source_type: rs.source_type,
            source_url: rs.source_url,
            local_path: rs.local_path,
            rule_count: rs.rule_count,
            exists,
            size_bytes,
            updated_at,
        });
    }
    let nodes = state.db.list_nodes().await?;
    let mut node_versions = Vec::new();
    for node in nodes.into_iter().filter(|n| !n.is_local) {
        let samples = state.db.samples(node.id).await.unwrap_or_default();
        let latest = samples.last();
        node_versions.push(NodeVersionEntry {
            node_id: node.id,
            node_name: node.name,
            status: node.status,
            agent_version: latest
                .and_then(|v| v.get("agent"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            core_version: latest
                .and_then(|v| v.get("core"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
        });
    }
    Ok(Json(GeoFilesResponse {
        local_core_version,
        binary_path: status.binary_path,
        rule_sets,
        node_versions,
    }))
}

#[derive(Debug, serde::Serialize)]
pub struct RefreshGeoFilesResponse {
    pub refreshed: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
}

pub async fn refresh_geofiles(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<RefreshGeoFilesResponse>, ApiError> {
    auth.require_permission(&state, "core", true).await?;
    let sets = state.db.list_rule_sets().await?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let mut refreshed = 0usize;
    let mut skipped = 0usize;
    let mut errors = Vec::new();
    for rs in sets {
        let Some(url_str) = rs
            .source_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            skipped += 1;
            continue;
        };
        let Ok(url) = reqwest::Url::parse(url_str) else {
            errors.push(format!("{}: invalid URL", rs.tag));
            continue;
        };
        if !matches!(url.scheme(), "https" | "http") {
            errors.push(format!("{}: unsupported scheme", rs.tag));
            continue;
        }
        let host_ok = url.host_str().is_some_and(|h| {
            let lower = h.to_ascii_lowercase();
            let tld = lower.rsplit('.').next().unwrap_or("");
            if lower == "localhost" || matches!(tld, "localhost" | "local" | "internal") {
                return false;
            }
            match lower
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
            {
                Ok(std::net::IpAddr::V4(v4)) => {
                    !v4.is_loopback() && !v4.is_private() && !v4.is_link_local()
                }
                Ok(std::net::IpAddr::V6(v6)) => !v6.is_loopback(),
                Err(_) => true,
            }
        });
        if !host_ok {
            errors.push(format!("{}: private or local URL blocked", rs.tag));
            continue;
        }
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(bytes) if bytes.len() <= 20 * 1024 * 1024 => {
                    if let Some(parent) = std::path::Path::new(&rs.local_path).parent() {
                        let _ = tokio::fs::create_dir_all(parent).await;
                    }
                    if let Err(e) = tokio::fs::write(&rs.local_path, &bytes).await {
                        errors.push(format!("{}: {e}", rs.tag));
                    } else {
                        refreshed += 1;
                    }
                }
                Ok(_) => errors.push(format!("{}: file exceeds 20 MiB limit", rs.tag)),
                Err(e) => errors.push(format!("{}: {e}", rs.tag)),
            },
            Ok(resp) => errors.push(format!("{}: HTTP {}", rs.tag, resp.status())),
            Err(e) => errors.push(format!("{}: {e}", rs.tag)),
        }
    }
    Ok(Json(RefreshGeoFilesResponse {
        refreshed,
        skipped,
        errors,
    }))
}

pub fn watch_core(state: AppState) {
    use didvan_shared::SupervisorState;
    use std::time::{Duration, Instant};
    if didvan_zurvan::external_core() {
        return;
    }
    tokio::spawn(async move {
        let mut attempts = 0;
        let mut next = Instant::now();
        let mut running = None;
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let info = state.zurvan.supervisor.snapshot().await;
            match info.state {
                SupervisorState::Running => {
                    let since = running.get_or_insert_with(Instant::now);
                    if since.elapsed() >= Duration::from_secs(120)
                        && state.zurvan.api.health().await.is_ok()
                    {
                        attempts = 0;
                        next = Instant::now();
                    }
                    continue;
                }
                SupervisorState::Crashed => running = None,
                _ => {
                    running = None;
                    attempts = 0;
                    next = Instant::now();
                    continue;
                }
            }
            if attempts >= 5 || Instant::now() < next {
                continue;
            }
            let _guard = state.config_lock.lock().await;
            if state.zurvan.supervisor.snapshot().await.state != SupervisorState::Crashed {
                continue;
            }
            if let Ok(id) = state.db.ensure_local_node().await {
                state.applied.remove(&id);
            }
            if std::env::var("DIDVAN_REQUIRE_RECOVERY_PROBE").as_deref() == Ok("1")
                && let Ok(mut gate) = state.recovery_probe.lock()
            {
                *gate = Some(uuid::Uuid::new_v4());
            }
            if let Ok(mut exit) = state.last_exit.lock() {
                *exit = info.last_error.as_deref().map(|s| {
                    s.split_once(": ")
                        .map_or(s, |v| v.0)
                        .chars()
                        .take(100)
                        .collect()
                });
            }
            let result = async {
                ensure_config_exists(&state).await?;
                state
                    .zurvan
                    .supervisor
                    .restart()
                    .await
                    .map_err(ApiError::Internal)?;
                wait_until_ready(&state).await
            }
            .await;
            attempts += 1;
            next = Instant::now() + Duration::from_secs(5 << (attempts - 1));
            if let Err(err) = result {
                tracing::warn!(%err,"core recovery failed");
            }
            state.events.publish_alert(
                AlertSeverity::Warning,
                "Core recovery",
                format!(
                    "Restart attempt {attempts}/5. Verify the data path before restoring service."
                ),
            );
        }
    });
}
