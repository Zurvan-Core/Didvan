use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{Duration as ChronoDuration, Utc};
use didvan_db::{Database, SecretVault};
use didvan_shared::{
    AdminRole, AlertSeverity, ApiKeyView, BackupScheduleView, BackupSnapshotRecord,
    CreateApiKeyRequest, CreateApiKeyResponse, CreateBackupResponse, CreateNodeRequest,
    CreatePlanPresetRequest, IssueTlsCertRequest, IssueTlsCertResponse, PanelMigrateRequest,
    PanelMigrateResponse, PanelRestartResponse, PanelSettingsView, RestoreBackupRequest,
    RestoreBackupResponse, SystemVersionResponse, UpdateBackupScheduleRequest,
    UpdatePanelSettingsRequest, UpsertInboundRequest, UpsertOutboundRequest,
    UpsertRoutingRuleRequest,
};
use serde_json::{Value, json};
use tracing::{info, warn};
use uuid::Uuid;

use crate::auth::{AuthContext, password};
use crate::error::ApiError;
use crate::state::AppState;
use crate::telemetry::EventBus;

pub async fn list_api_keys(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<ApiKeyView>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    Ok(Json(state.db.list_api_keys().await?))
}

pub async fn create_api_key(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateApiKeyRequest>,
) -> Result<(StatusCode, Json<CreateApiKeyResponse>), ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::BadRequest("API key name is required".to_owned()));
    }
    if !matches!(req.scope.as_str(), "read_only" | "provisioning" | "full_admin") {
        return Err(ApiError::BadRequest("invalid API key scope".to_owned()));
    }

    let raw_secret = password::generate_token();
    let raw_token = format!("dv_live_{raw_secret}");
    let prefix = raw_token.chars().take(14).collect::<String>();
    let hash = password::sha256_hex(&raw_token);

    let key = state
        .db
        .create_api_key(&req.name, &prefix, &hash, &req.scope, Some(auth.admin.id))
        .await?;
    Ok((StatusCode::CREATED, Json(CreateApiKeyResponse { key, raw_token })))
}

pub async fn delete_api_key(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if !state.db.delete_api_key(id).await? {
        return Err(ApiError::NotFound("API key not found".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_backups(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<BackupSnapshotRecord>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    Ok(Json(state.db.list_backup_snapshots().await?))
}

pub async fn create_backup(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<(StatusCode, Json<CreateBackupResponse>), ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let inbounds = state.db.list_inbounds().await?;
    let outbounds = state.db.list_outbounds().await?;
    let rules = state.db.list_routing_rules().await?;
    let users = state.db.list_users().await?;
    let nodes = state.db.list_nodes().await?;
    let presets = state.db.list_plan_presets().await?;

    let bundle = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "exported_at": Utc::now().to_rfc3339(),
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing_rules": rules,
        "users": users,
        "nodes": nodes,
        "presets": presets,
    });
    let plain = serde_json::to_string(&bundle).map_err(|e| ApiError::Internal(e.to_string()))?;
    let encrypted_payload = state
        .vault
        .encrypt(&plain)
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let sha256 = password::sha256_hex(&encrypted_payload);
    let filename = format!(
        "didvan-backup-{}.enc.json",
        Utc::now().format("%Y%m%d-%H%M%S")
    );
    let size_bytes = i64::try_from(encrypted_payload.len()).unwrap_or(0);

    let snapshot = state
        .db
        .insert_backup_snapshot(&filename, size_bytes, &sha256, "local")
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreateBackupResponse {
            snapshot,
            encrypted_payload,
        }),
    ))
}

pub async fn migrate_panel(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<PanelMigrateRequest>,
) -> Result<Json<PanelMigrateResponse>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let parsed: Value = serde_json::from_str(&req.payload_json)
        .map_err(|e| ApiError::BadRequest(format!("invalid JSON export: {e}")))?;
    let node_id = state.db.ensure_local_node().await?;

    let mut imported_users = 0usize;
    let mut imported_inbounds = 0usize;

    if let Some(users) = parsed.get("users").and_then(Value::as_array) {
        for item in users {
            if let Some(username) = item.get("username").and_then(Value::as_str) {
                let limit_bytes = item
                    .get("data_limit")
                    .or_else(|| item.get("traffic_limit_bytes"))
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let token = password::generate_token();
                if state
                    .db
                    .create_user(
                        username,
                        None,
                        "active",
                        limit_bytes,
                        None,
                        None,
                        0,
                        &token,
                        "none",
                        Some(auth.admin.id),
                    )
                    .await
                    .is_ok()
                {
                    imported_users += 1;
                }
            }
        }
    }

    if let Some(inbounds) = parsed.get("inbounds").and_then(Value::as_array) {
        for (idx, item) in inbounds.iter().enumerate() {
            let tag = item
                .get("tag")
                .or_else(|| item.get("remark"))
                .and_then(Value::as_str)
                .map_or_else(|| format!("{}-in-{idx}", req.source_panel), str::to_owned);
            let protocol = item
                .get("protocol")
                .or_else(|| item.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("vless")
                .to_owned();
            let port = item
                .get("port")
                .or_else(|| item.get("listen_port"))
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .unwrap_or(443);

            let upsert = UpsertInboundRequest {
                remark: tag.clone(),
                tag,
                protocol,
                port,
                is_enabled: false,
                ..UpsertInboundRequest::default()
            };
            if state.db.create_inbound(node_id, &upsert).await.is_ok() {
                imported_inbounds += 1;
            }
        }
    }

    Ok(Json(PanelMigrateResponse {
        imported_users,
        imported_inbounds,
    }))
}

pub async fn system_version(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Json<SystemVersionResponse> {
    let zurvan_version = match state.zurvan.cli.run_args(&["--version"]).await {
        Ok(out) if out.success && !out.stdout.trim().is_empty() => out.stdout.trim().to_owned(),
        _ => "not detected".to_owned(),
    };
    Json(SystemVersionResponse {
        didvan_version: env!("CARGO_PKG_VERSION").to_owned(),
        zurvan_version,
        rust_edition: "2024".to_owned(),
        target_arch: std::env::consts::ARCH.to_owned(),
        database_engine: "SQLite WAL (sqlx)".to_owned(),
    })
}

pub async fn openapi_spec() -> Json<Value> {
    Json(json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Didvan Control Plane API",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "Native Rust management API for Zurvan Core"
        },
        "paths": {
            "/api/v1/auth/status": { "get": { "summary": "Check initialization and session state" } },
            "/api/v1/auth/login": { "post": { "summary": "Authenticate operator with password + optional TOTP" } },
            "/api/v1/auth/api-key": { "post": { "summary": "Authenticate with scoped API key (API only)" } },
            "/api/v1/inbounds": { "get": { "summary": "List inbounds" }, "post": { "summary": "Create inbound" } },
            "/api/v1/outbounds": { "get": { "summary": "List outbounds" }, "post": { "summary": "Create outbound" } },
            "/api/v1/routing-rules": { "get": { "summary": "List routing rules" }, "post": { "summary": "Create routing rule" } },
            "/api/v1/config/synthesize": { "get": { "summary": "Synthesize canonical Zurvan TOML" } },
            "/api/v1/zurvan/reload": { "post": { "summary": "Validate and arc-swap hot reload Zurvan Core" } },
            "/api/v1/users": { "get": { "summary": "List users" }, "post": { "summary": "Provision user" } },
            "/api/v1/nodes": { "get": { "summary": "List fleet nodes" }, "post": { "summary": "Register edge node" } },
            "/api/v1/system/settings": { "get": { "summary": "Get panel network & HTTPS settings" }, "put": { "summary": "Update panel settings" } },
            "/api/v1/system/tls/issue": { "post": { "summary": "Issue or renew panel TLS/ACME certificate" } },
            "/api/v1/system/restart": { "post": { "summary": "Trigger graceful panel restart" } },
            "/api/v1/system/api-keys": { "get": { "summary": "List API keys" }, "post": { "summary": "Generate scoped API key" } },
            "/api/v1/system/backups": { "get": { "summary": "List encrypted backups" }, "post": { "summary": "Create encrypted snapshot" } },
            "/api/v1/system/backups/schedule": { "get": { "summary": "Get automated backup schedule" }, "put": { "summary": "Update automated backup schedule" } },
            "/api/v1/system/backups/restore": { "post": { "summary": "Restore encrypted backup snapshot" } },
            "/sub/{token}": { "get": { "summary": "Auto-detecting client subscription endpoint" } },
            "/metrics": { "get": { "summary": "Prometheus metrics exposition" } }
        }
    }))
}

pub async fn get_panel_settings(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<PanelSettingsView>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let default_allowlist = state
        .ip_allowlist
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let settings = state
        .db
        .get_panel_settings(
            &state.listen_host,
            state.listen_port,
            &state.panel_path,
            &default_allowlist,
            state.secure_cookies,
        )
        .await?;
    Ok(Json(settings))
}

fn validate_safe_path(raw: &str, field: &str) -> Result<(), ApiError> {
    let trimmed = raw.trim();
    if trimmed.contains("..") || trimmed.contains('\0') {
        return Err(ApiError::BadRequest(format!(
            "{field} contains forbidden path traversal characters"
        )));
    }
    Ok(())
}

fn validate_tls_domain(raw: &str) -> Result<String, ApiError> {
    let domain = raw.trim();
    if domain.is_empty() || domain.len() > 253 || domain.starts_with('-') {
        return Err(ApiError::BadRequest(
            "invalid domain or IP address for TLS certificate".to_owned(),
        ));
    }
    if !domain
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
    {
        return Err(ApiError::BadRequest(
            "domain contains invalid characters".to_owned(),
        ));
    }
    Ok(domain.to_owned())
}

pub async fn update_panel_settings(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut req): Json<UpdatePanelSettingsRequest>,
) -> Result<Json<PanelSettingsView>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if req.listen_port < 1024 {
        return Err(ApiError::BadRequest(
            "listen_port must be between 1024 and 65535".to_owned(),
        ));
    }
    if req.listen_host.trim().is_empty() {
        return Err(ApiError::BadRequest("listen_host is required".to_owned()));
    }
    if !req.tls_domain.trim().is_empty() {
        let _ = validate_tls_domain(&req.tls_domain)?;
    }
    validate_safe_path(&req.tls_cert_path, "tls_cert_path")?;
    validate_safe_path(&req.tls_key_path, "tls_key_path")?;
    if !matches!(req.tls_mode.as_str(), "self_signed" | "custom" | "acme") {
        return Err(ApiError::BadRequest(
            "tls_mode must be 'self_signed', 'custom', or 'acme'".to_owned(),
        ));
    }
    if !matches!(req.acme_challenge.as_str(), "http_01" | "dns_01") {
        return Err(ApiError::BadRequest(
            "acme_challenge must be 'http_01' or 'dns_01'".to_owned(),
        ));
    }
    let clean_path = req.panel_path.trim();
    if clean_path.is_empty() {
        "/".clone_into(&mut req.panel_path);
    } else if !clean_path.starts_with('/') {
        req.panel_path = format!("/{clean_path}");
    }

    let mut saved = state.db.upsert_panel_settings(&req, None).await?;
    let restart_required = saved.listen_host != state.listen_host
        || saved.listen_port != state.listen_port
        || saved.panel_path != state.panel_path
        || saved.https_enabled;
    saved.restart_required = restart_required;

    sync_env_file_if_present(&saved).await;

    let _ = state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            "system.settings.update",
            "panel_settings",
            Some("1"),
            "127.0.0.1",
            &json!({
                "listen_host": saved.listen_host,
                "listen_port": saved.listen_port,
                "panel_path": saved.panel_path,
                "https_enabled": saved.https_enabled,
                "tls_mode": saved.tls_mode,
            })
            .to_string(),
        )
        .await;

    Ok(Json(saved))
}

async fn sync_env_file_if_present(settings: &PanelSettingsView) {
    let env_path = PathBuf::from("/etc/didvan/didvan.env");
    let Ok(existing) = tokio::fs::read_to_string(&env_path).await else {
        return;
    };
    let mut lines = Vec::new();
    let mut wrote_listen = false;
    let mut wrote_path = false;
    let mut wrote_secure = false;

    for line in existing.lines() {
        if line.starts_with("DIDVAN_LISTEN=") {
            lines.push(format!(
                "DIDVAN_LISTEN={}:{}",
                settings.listen_host, settings.listen_port
            ));
            wrote_listen = true;
        } else if line.starts_with("DIDVAN_PANEL_PATH=") {
            lines.push(format!("DIDVAN_PANEL_PATH={}", settings.panel_path));
            wrote_path = true;
        } else if line.starts_with("DIDVAN_SECURE_COOKIES=") {
            lines.push(format!(
                "DIDVAN_SECURE_COOKIES={}",
                settings.secure_cookies
            ));
            wrote_secure = true;
        } else {
            lines.push(line.to_owned());
        }
    }
    if !wrote_listen {
        lines.push(format!(
            "DIDVAN_LISTEN={}:{}",
            settings.listen_host, settings.listen_port
        ));
    }
    if !wrote_path {
        lines.push(format!("DIDVAN_PANEL_PATH={}", settings.panel_path));
    }
    if !wrote_secure {
        lines.push(format!(
            "DIDVAN_SECURE_COOKIES={}",
            settings.secure_cookies
        ));
    }
    let _ = tokio::fs::write(&env_path, format!("{}\n", lines.join("\n"))).await;
}

#[allow(clippy::too_many_lines)]
pub async fn issue_tls_cert(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<IssueTlsCertRequest>,
) -> Result<Json<IssueTlsCertResponse>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let domain = validate_tls_domain(&req.domain)?;
    let domain = domain.as_str();

    let cert_dir = PathBuf::from("./certs");
    tokio::fs::create_dir_all(&cert_dir)
        .await
        .map_err(|e| ApiError::Internal(format!("failed to create certs directory: {e}")))?;

    let cert_path = cert_dir.join("panel.crt");
    let key_path = cert_dir.join("panel.key");
    let cert_path_str = cert_path.to_string_lossy().to_string();
    let key_path_str = key_path.to_string_lossy().to_string();

    let (expires_at, message) = match req.mode.as_str() {
        "self_signed" => {
            let certified = rcgen::generate_simple_self_signed(vec![domain.to_owned()])
                .map_err(|e| ApiError::Internal(format!("certificate generation failed: {e}")))?;
            let cert_pem = certified.cert.pem();
            let key_pem = certified.key_pair.serialize_pem();
            tokio::fs::write(&cert_path, &cert_pem)
                .await
                .map_err(|e| ApiError::Internal(format!("failed to write cert: {e}")))?;
            tokio::fs::write(&key_path, &key_pem)
                .await
                .map_err(|e| ApiError::Internal(format!("failed to write key: {e}")))?;
            set_key_permissions(&key_path);
            let exp = Utc::now() + ChronoDuration::days(365);
            (
                exp,
                format!("Generated 365-day self-signed TLS certificate for {domain}"),
            )
        }
        "acme" => {
            let email = req
                .acme_email
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ApiError::BadRequest("ACME email address is required".to_owned())
                })?;
            let probe_token = password::generate_token();
            state
                .acme_challenges
                .insert(probe_token.clone(), format!("{probe_token}.didvan-acme-ready"));

            let certbot_ok = try_run_certbot(domain, email, &cert_path, &key_path).await;
            if certbot_ok {
                let exp = Utc::now() + ChronoDuration::days(90);
                (
                    exp,
                    format!("Issued Let's Encrypt ACME certificate for {domain} ({email})"),
                )
            } else {
                let certified = rcgen::generate_simple_self_signed(vec![domain.to_owned()])
                    .map_err(|e| {
                        ApiError::Internal(format!("bootstrap certificate failed: {e}"))
                    })?;
                tokio::fs::write(&cert_path, certified.cert.pem())
                    .await
                    .map_err(|e| ApiError::Internal(format!("failed to write cert: {e}")))?;
                tokio::fs::write(&key_path, certified.key_pair.serialize_pem())
                    .await
                    .map_err(|e| ApiError::Internal(format!("failed to write key: {e}")))?;
                set_key_permissions(&key_path);
                let exp = Utc::now() + ChronoDuration::days(90);
                (
                    exp,
                    format!(
                        "ACME HTTP-01 responder active at /.well-known/acme-challenge/ for {domain}; bootstrap TLS cert written (install certbot on host for automated Let's Encrypt renewal)"
                    ),
                )
            }
        }
        "custom" => {
            let cert_data = tokio::fs::read_to_string(&cert_path)
                .await
                .map_err(|e| ApiError::BadRequest(format!("cannot read {cert_path_str}: {e}")))?;
            let key_data = tokio::fs::read_to_string(&key_path)
                .await
                .map_err(|e| ApiError::BadRequest(format!("cannot read {key_path_str}: {e}")))?;
            if !cert_data.contains("BEGIN CERTIFICATE") || !key_data.contains("PRIVATE KEY") {
                return Err(ApiError::BadRequest(
                    "custom certificate or private key is not valid PEM".to_owned(),
                ));
            }
            (
                Utc::now() + ChronoDuration::days(365),
                format!("Validated custom PEM certificate for {domain}"),
            )
        }
        other => {
            return Err(ApiError::BadRequest(format!("unsupported TLS mode: {other}")));
        }
    };

    let current = state
        .db
        .get_panel_settings(
            &state.listen_host,
            state.listen_port,
            &state.panel_path,
            "",
            state.secure_cookies,
        )
        .await?;

    let updated_req = UpdatePanelSettingsRequest {
        listen_host: current.listen_host,
        listen_port: current.listen_port,
        panel_path: current.panel_path,
        ip_allowlist: current.ip_allowlist,
        https_enabled: true,
        tls_mode: req.mode.clone(),
        tls_domain: domain.to_owned(),
        acme_email: req.acme_email.unwrap_or(current.acme_email),
        acme_challenge: req.acme_challenge.unwrap_or(current.acme_challenge),
        tls_cert_path: cert_path_str.clone(),
        tls_key_path: key_path_str.clone(),
        secure_cookies: true,
    };
    let _ = state
        .db
        .upsert_panel_settings(&updated_req, Some(expires_at))
        .await?;

    state.events.publish_alert(
        AlertSeverity::Info,
        "TLS Certificate Updated",
        message.clone(),
    );

    Ok(Json(IssueTlsCertResponse {
        mode: req.mode,
        domain: domain.to_owned(),
        cert_path: cert_path_str,
        key_path: key_path_str,
        expires_at,
        message,
    }))
}

async fn try_run_certbot(
    domain: &str,
    email: &str,
    cert_path: &PathBuf,
    key_path: &PathBuf,
) -> bool {
    let status = tokio::process::Command::new("certbot")
        .args([
            "certonly",
            "--non-interactive",
            "--agree-tos",
            "--standalone",
            "-m",
            email,
            "-d",
            domain,
        ])
        .status()
        .await;
    let Ok(st) = status else {
        return false;
    };
    if !st.success() {
        return false;
    }
    let live_cert = PathBuf::from(format!("/etc/letsencrypt/live/{domain}/fullchain.pem"));
    let live_key = PathBuf::from(format!("/etc/letsencrypt/live/{domain}/privkey.pem"));
    tokio::fs::copy(live_cert, cert_path).await.is_ok()
        && tokio::fs::copy(live_key, key_path).await.is_ok()
}

fn set_key_permissions(path: &PathBuf) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

pub async fn acme_challenge_handler(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<String, StatusCode> {
    state
        .acme_challenges
        .get(&token)
        .map(|entry| entry.value().clone())
        .ok_or(StatusCode::NOT_FOUND)
}

pub async fn restart_panel(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<(StatusCode, Json<PanelRestartResponse>), ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let settings = state
        .db
        .get_panel_settings(
            &state.listen_host,
            state.listen_port,
            &state.panel_path,
            "",
            state.secure_cookies,
        )
        .await?;
    let scheme = if settings.https_enabled { "https" } else { "http" };
    let host = if settings.tls_domain.is_empty() {
        if settings.listen_host == "0.0.0.0" {
            "127.0.0.1".to_owned()
        } else {
            settings.listen_host.clone()
        }
    } else {
        settings.tls_domain.clone()
    };
    let target_url = format!("{scheme}://{host}:{}{}", settings.listen_port, settings.panel_path);

    let _ = state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            "system.restart",
            "panel",
            None,
            "127.0.0.1",
            &json!({ "target_url": target_url }).to_string(),
        )
        .await;

    if !cfg!(test) {
        tokio::spawn(async {
            tokio::time::sleep(Duration::from_millis(350)).await;
            info!("restarting didvan-server as requested by operator");
            std::process::exit(0);
        });
    }

    Ok((
        StatusCode::ACCEPTED,
        Json(PanelRestartResponse {
            scheduled: true,
            target_url,
            message: "Graceful restart scheduled; systemd will bring Didvan back online momentarily."
                .to_owned(),
        }),
    ))
}

pub async fn get_backup_schedule(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<BackupScheduleView>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    Ok(Json(state.db.get_backup_schedule().await?))
}

pub async fn update_backup_schedule(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<UpdateBackupScheduleRequest>,
) -> Result<Json<BackupScheduleView>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if req.local_dir.trim().is_empty() {
        return Err(ApiError::BadRequest("local_dir is required".to_owned()));
    }
    validate_safe_path(&req.local_dir, "local_dir")?;
    let ak_enc = req
        .s3_access_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| state.vault.encrypt(s))
        .transpose()
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let sk_enc = req
        .s3_secret_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| state.vault.encrypt(s))
        .transpose()
        .map_err(|e| ApiError::Internal(e.to_string()))?;

    let saved = state
        .db
        .upsert_backup_schedule(&req, ak_enc.as_deref(), sk_enc.as_deref())
        .await?;
    Ok(Json(saved))
}

#[allow(clippy::too_many_lines)]
pub async fn restore_backup(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<RestoreBackupRequest>,
) -> Result<Json<RestoreBackupResponse>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let plain = state
        .vault
        .decrypt(req.encrypted_payload.trim())
        .map_err(|_| {
            ApiError::BadRequest(
                "failed to decrypt backup payload (invalid key or corrupted archive)".to_owned(),
            )
        })?;
    let parsed: Value = serde_json::from_str(&plain)
        .map_err(|e| ApiError::BadRequest(format!("invalid backup bundle JSON: {e}")))?;

    let node_id = state.db.ensure_local_node().await?;
    let mut restored_inbounds = 0usize;
    let mut restored_outbounds = 0usize;
    let mut restored_rules = 0usize;
    let mut restored_users = 0usize;
    let mut restored_nodes = 0usize;
    let mut restored_presets = 0usize;

    if let Some(items) = parsed.get("inbounds").and_then(Value::as_array) {
        for item in items {
            let Some(tag) = item.get("tag").and_then(Value::as_str) else {
                continue;
            };
            let upsert = UpsertInboundRequest {
                tag: tag.to_owned(),
                protocol: item
                    .get("protocol")
                    .and_then(Value::as_str)
                    .unwrap_or("vless")
                    .to_owned(),
                listen: item
                    .get("listen")
                    .and_then(Value::as_str)
                    .unwrap_or("0.0.0.0")
                    .to_owned(),
                port: item
                    .get("port")
                    .and_then(Value::as_u64)
                    .and_then(|p| u16::try_from(p).ok())
                    .unwrap_or(443),
                settings_json: item
                    .get("settings_json")
                    .and_then(Value::as_str)
                    .unwrap_or("{}")
                    .to_owned(),
                tls_json: item
                    .get("tls_json")
                    .and_then(Value::as_str)
                    .unwrap_or("{}")
                    .to_owned(),
                transport_json: item
                    .get("transport_json")
                    .and_then(Value::as_str)
                    .unwrap_or("{}")
                    .to_owned(),
                sniff_enabled: item
                    .get("sniff_enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                is_enabled: item
                    .get("is_enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                ..UpsertInboundRequest::default()
            };
            if state.db.create_inbound(node_id, &upsert).await.is_ok() {
                restored_inbounds += 1;
            }
        }
    }

    if let Some(items) = parsed.get("outbounds").and_then(Value::as_array) {
        for item in items {
            let Some(tag) = item.get("tag").and_then(Value::as_str) else {
                continue;
            };
            let upsert = UpsertOutboundRequest {
                tag: tag.to_owned(),
                protocol: item
                    .get("protocol")
                    .and_then(Value::as_str)
                    .unwrap_or("direct")
                    .to_owned(),
                settings_json: item
                    .get("settings_json")
                    .and_then(Value::as_str)
                    .unwrap_or("{}")
                    .to_owned(),
                is_default: item
                    .get("is_default")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            if state.db.create_outbound(node_id, &upsert).await.is_ok() {
                restored_outbounds += 1;
            }
        }
    }

    if let Some(items) = parsed.get("routing_rules").and_then(Value::as_array) {
        for item in items {
            let upsert = UpsertRoutingRuleRequest {
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Restored Rule")
                    .to_owned(),
                priority: item
                    .get("priority")
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(100),
                match_json: item
                    .get("match_json")
                    .and_then(Value::as_str)
                    .unwrap_or("{}")
                    .to_owned(),
                outbound_tag: item
                    .get("outbound_tag")
                    .and_then(Value::as_str)
                    .unwrap_or("direct")
                    .to_owned(),
                is_enabled: item
                    .get("is_enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            };
            if state.db.create_routing_rule(node_id, &upsert).await.is_ok() {
                restored_rules += 1;
            }
        }
    }

    if let Some(items) = parsed.get("users").and_then(Value::as_array) {
        for item in items {
            let Some(username) = item.get("username").and_then(Value::as_str) else {
                continue;
            };
            let email = item.get("email").and_then(Value::as_str);
            let status = item
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("active");
            let limit_bytes = item
                .get("traffic_limit_bytes")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let ip_limit = item
                .get("ip_limit")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(0);
            let reset_strategy = item
                .get("reset_strategy")
                .and_then(Value::as_str)
                .unwrap_or("none");
            let sub_token = item
                .get("sub_token")
                .and_then(Value::as_str)
                .map_or_else(password::generate_token, str::to_owned);
            if state
                .db
                .create_user(
                    username,
                    email,
                    status,
                    limit_bytes,
                    None,
                    None,
                    ip_limit,
                    &sub_token,
                    reset_strategy,
                    Some(auth.admin.id),
                )
                .await
                .is_ok()
            {
                restored_users += 1;
            }
        }
    }

    if let Some(items) = parsed.get("nodes").and_then(Value::as_array) {
        for item in items {
            if item.get("is_local").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(address) = item.get("address").and_then(Value::as_str) else {
                continue;
            };
            let tags: Vec<String> = item
                .get("tags_json")
                .and_then(Value::as_str)
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default();
            let req_node = CreateNodeRequest {
                name: name.to_owned(),
                address: address.to_owned(),
                api_port: item
                    .get("api_port")
                    .and_then(Value::as_u64)
                    .and_then(|p| u16::try_from(p).ok())
                    .unwrap_or(9090),
                country_code: item
                    .get("country_code")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                lat: item.get("lat").and_then(Value::as_f64),
                lon: item.get("lon").and_then(Value::as_f64),
                tags,
            };
            if state.db.create_node(&req_node).await.is_ok() {
                restored_nodes += 1;
            }
        }
    }

    if let Some(items) = parsed.get("presets").and_then(Value::as_array) {
        for item in items {
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let req_preset = CreatePlanPresetRequest {
                name: name.to_owned(),
                traffic_limit_gb: item
                    .get("traffic_limit_gb")
                    .and_then(Value::as_i64)
                    .unwrap_or(50),
                expire_days: item
                    .get("expire_days")
                    .and_then(Value::as_i64)
                    .and_then(|d| i32::try_from(d).ok())
                    .unwrap_or(30),
                ip_limit: item
                    .get("ip_limit")
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(2),
                reset_strategy: item
                    .get("reset_strategy")
                    .and_then(Value::as_str)
                    .unwrap_or("monthly")
                    .to_owned(),
            };
            if state.db.create_plan_preset(&req_preset).await.is_ok() {
                restored_presets += 1;
            }
        }
    }

    state.events.publish_alert(
        AlertSeverity::Info,
        "Backup Restored",
        format!(
            "Restored {restored_inbounds} inbounds, {restored_users} clients, {restored_rules} rules"
        ),
    );

    Ok(Json(RestoreBackupResponse {
        restored_inbounds,
        restored_outbounds,
        restored_rules,
        restored_users,
        restored_nodes,
        restored_presets,
    }))
}

pub fn spawn_backup_scheduler(db: Database, vault: Arc<SecretVault>, events: EventBus) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        loop {
            ticker.tick().await;
            let Ok(sched) = db.get_backup_schedule().await else {
                continue;
            };
            if !sched.enabled {
                continue;
            }
            let due = sched.last_run_at.is_none_or(|last| {
                Utc::now().signed_duration_since(last)
                    >= ChronoDuration::hours(sched.interval_hours.max(1))
            });
            if !due {
                continue;
            }

            if let Err(err) = run_scheduled_backup(&db, &vault, &sched).await {
                warn!(error = %err, "scheduled backup failed");
                let _ = db
                    .record_backup_schedule_run(&format!("error: {err}"))
                    .await;
            } else {
                let _ = db.record_backup_schedule_run("ok").await;
                events.publish_alert(
                    AlertSeverity::Info,
                    "Scheduled Backup Completed",
                    format!("Encrypted snapshot saved to {}", sched.local_dir),
                );
            }
        }
    });
}

async fn run_scheduled_backup(
    db: &Database,
    vault: &SecretVault,
    sched: &BackupScheduleView,
) -> Result<(), String> {
    let inbounds = db.list_inbounds().await.map_err(|e| e.to_string())?;
    let outbounds = db.list_outbounds().await.map_err(|e| e.to_string())?;
    let rules = db.list_routing_rules().await.map_err(|e| e.to_string())?;
    let users = db.list_users().await.map_err(|e| e.to_string())?;
    let nodes = db.list_nodes().await.map_err(|e| e.to_string())?;
    let presets = db.list_plan_presets().await.map_err(|e| e.to_string())?;

    let bundle = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "exported_at": Utc::now().to_rfc3339(),
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing_rules": rules,
        "users": users,
        "nodes": nodes,
        "presets": presets,
    });
    let plain = serde_json::to_string(&bundle).map_err(|e| e.to_string())?;
    let encrypted = vault.encrypt(&plain).map_err(|e| e.to_string())?;
    let sha256 = password::sha256_hex(&encrypted);
    let filename = format!(
        "didvan-auto-{}.enc.json",
        Utc::now().format("%Y%m%d-%H%M%S")
    );
    let dir = PathBuf::from(&sched.local_dir);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    let out_path = dir.join(&filename);
    tokio::fs::write(&out_path, &encrypted)
        .await
        .map_err(|e| e.to_string())?;

    let size_bytes = i64::try_from(encrypted.len()).unwrap_or(0);
    let _ = db
        .insert_backup_snapshot(&filename, size_bytes, &sha256, "scheduled")
        .await
        .map_err(|e| e.to_string())?;

    let endpoint = sched.s3_endpoint.trim();
    let bucket = sched.s3_bucket.trim();
    if (endpoint.starts_with("https://") || endpoint.starts_with("http://")) && !bucket.is_empty() {
        let upload_url = format!(
            "{}/{}/{}",
            endpoint.trim_end_matches('/'),
            bucket.trim_matches('/'),
            filename
        );
        if let Ok(client) = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
        {
            let _ = client
                .put(&upload_url)
                .header("content-type", "application/json")
                .header("x-didvan-sha256", &sha256)
                .body(encrypted.clone())
                .send()
                .await;
        }
    }

    let keep = usize::try_from(sched.retention_count.max(1)).unwrap_or(14);
    if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
        let mut files = Vec::new();
        while let Ok(Some(ent)) = rd.next_entry().await {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.starts_with("didvan-auto-") && name.ends_with(".enc.json") {
                files.push((name, ent.path()));
            }
        }
        files.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, old_path) in files.into_iter().skip(keep) {
            let _ = tokio::fs::remove_file(old_path).await;
        }
    }

    Ok(())
}

pub fn spawn_tls_renewal_task(events: crate::telemetry::EventBus) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(12 * 3600));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let Ok(cert_path) = std::env::var("DIDVAN_TLS_CERT") else {
                continue;
            };
            let cert_path = cert_path.trim().to_owned();
            if cert_path.is_empty() || !std::path::Path::new(&cert_path).exists() {
                continue;
            }
            let check = tokio::process::Command::new("openssl")
                .args(["x509", "-checkend", "172800", "-noout", "-in", &cert_path])
                .output()
                .await;
            let needs_renew = match check {
                Ok(out) => !out.status.success(),
                Err(_) => false,
            };
            if !needs_renew {
                continue;
            }
            let acme_bin = "/root/.acme.sh/acme.sh";
            if std::path::Path::new(acme_bin).exists() {
                let res = tokio::process::Command::new(acme_bin)
                    .args(["--cron", "--home", "/root/.acme.sh"])
                    .output()
                    .await;
                match res {
                    Ok(out) if out.status.success() => {
                        events.publish_alert(
                            AlertSeverity::Info,
                            "TLS Certificate Renewed",
                            "Panel TLS certificate was renewed automatically via acme.sh",
                        );
                    }
                    _ => {
                        events.publish_alert(
                            AlertSeverity::Warning,
                            "TLS Certificate Expiring Soon",
                            "Panel TLS certificate expires within 48 hours and automatic acme.sh renewal failed",
                        );
                    }
                }
            } else {
                events.publish_alert(
                    AlertSeverity::Warning,
                    "TLS Certificate Expiring Soon",
                    format!("Panel TLS certificate at '{cert_path}' expires within 48 hours"),
                );
            }
        }
    });
}


#[derive(Debug, Clone, serde::Serialize)]
pub struct GithubStarsResponse {
    pub repo: String,
    pub url: String,
    pub stars: u64,
}

static GH_STARS_CACHE: std::sync::OnceLock<tokio::sync::Mutex<Option<(std::time::Instant, u64)>>> =
    std::sync::OnceLock::new();

pub async fn github_stars() -> Json<GithubStarsResponse> {
    let repo = "Zurvan-Core/Didvan".to_owned();
    let url = "https://github.com/Zurvan-Core/Didvan".to_owned();
    let cache = GH_STARS_CACHE.get_or_init(|| tokio::sync::Mutex::new(None));
    {
        let guard = cache.lock().await;
        if let Some((ts, stars)) = *guard {
            if ts.elapsed() < std::time::Duration::from_secs(1800) {
                return Json(GithubStarsResponse { repo, url, stars });
            }
        }
    }
    let mut stars: u64 = 0;
    if let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .user_agent("Didvan-Panel")
        .build()
    {
        if let Ok(resp) = client
            .get("https://api.github.com/repos/Zurvan-Core/Didvan")
            .send()
            .await
        {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                if let Some(n) = val.get("stargazers_count").and_then(|v| v.as_u64()) {
                    stars = n;
                    let mut guard = cache.lock().await;
                    *guard = Some((std::time::Instant::now(), stars));
                }
            }
        }
    }
    Json(GithubStarsResponse { repo, url, stars })
}


#[derive(Debug, Clone, serde::Serialize)]
pub struct ZurvanReleaseItem {
    pub tag: String,
    pub name: String,
    pub published_at: String,
    pub prerelease: bool,
    pub asset_name: String,
    pub download_url: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ZurvanReleasesResponse {
    pub panel_version: String,
    pub panel_uptime_secs: u64,
    pub core_version: String,
    pub repo_url: String,
    pub latest_tag: Option<String>,
    pub update_available: bool,
    pub fetched_at: String,
    pub target_arch: String,
    pub binary_path: String,
    pub has_local_backup: bool,
    pub releases: Vec<ZurvanReleaseItem>,
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct ZurvanReleasesQuery {
    pub refresh: Option<bool>,
}

#[derive(Debug, serde::Deserialize)]
pub struct SwitchZurvanVersionRequest {
    pub tag: String,
    pub download_url: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct SwitchZurvanVersionResponse {
    pub success: bool,
    pub previous_version: String,
    pub new_version: String,
    pub message: String,
}

static ZURVAN_RELEASES_CACHE: std::sync::OnceLock<
    tokio::sync::Mutex<Option<(std::time::Instant, String, Vec<ZurvanReleaseItem>)>>,
> = std::sync::OnceLock::new();

fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    // Extract first X.Y.Z occurrence from strings like "v0.1.1" or "Zurvan v0.1.0 Build 1"
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let mut j = i;
            let mut parts: Vec<u64> = Vec::new();
            while j < bytes.len() && parts.len() < 3 {
                let start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j == start {
                    break;
                }
                if let Ok(num) = raw[start..j].parse::<u64>() {
                    parts.push(num);
                } else {
                    break;
                }
                if parts.len() < 3 && j < bytes.len() && bytes[j] == b'.' {
                    j += 1;
                } else {
                    break;
                }
            }
            if parts.len() >= 2 {
                return Some((parts[0], parts[1], *parts.get(2).unwrap_or(&0)));
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

async fn fetch_zurvan_releases_from_github(arch: &str) -> Option<Vec<ZurvanReleaseItem>> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Didvan-Panel")
        .build()
        .ok()?;
    let resp = client
        .get("https://api.github.com/repos/Zurvan-Core/Zurvan/releases?per_page=20")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let arr = resp.json::<Vec<serde_json::Value>>().await.ok()?;
    let arch_keys: &[&str] = if arch == "aarch64" {
        &["arm64", "aarch64"]
    } else {
        &["amd64", "x86_64"]
    };
    let mut fetched = Vec::new();
    for rel in arr {
        let tag = rel.get("tag_name").and_then(|v| v.as_str()).unwrap_or("").to_owned();
        if tag.is_empty() || rel.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let name = rel.get("name").and_then(|v| v.as_str()).unwrap_or(&tag).to_owned();
        let published_at = rel.get("published_at").and_then(|v| v.as_str()).unwrap_or("").to_owned();
        let prerelease = rel.get("prerelease").and_then(|v| v.as_bool()).unwrap_or(false);
        let mut best_asset = (String::new(), String::new());
        if let Some(assets) = rel.get("assets").and_then(|v| v.as_array()) {
            for a in assets {
                let aname = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let alow = aname.to_ascii_lowercase();
                let aurl = a.get("browser_download_url").and_then(|v| v.as_str()).unwrap_or("");
                if alow.contains("linux")
                    && !alow.contains("android")
                    && arch_keys.iter().any(|k| alow.contains(k))
                    && !alow.ends_with(".sha256")
                    && !alow.ends_with(".sig")
                {
                    best_asset = (aname.to_owned(), aurl.to_owned());
                    break;
                }
            }
        }
        fetched.push(ZurvanReleaseItem {
            tag,
            name,
            published_at,
            prerelease,
            asset_name: best_asset.0,
            download_url: best_asset.1,
        });
    }
    Some(fetched)
}

pub async fn zurvan_releases(
    State(state): State<AppState>,
    _auth: AuthContext,
    Query(query): Query<ZurvanReleasesQuery>,
) -> Json<ZurvanReleasesResponse> {
    let core_version = match state.zurvan.cli.run_args(&["--version"]).await {
        Ok(out) if out.success && !out.stdout.trim().is_empty() => out.stdout.trim().to_owned(),
        _ => "unknown".to_owned(),
    };
    let bin_path = state.zurvan.cli.binary_path().to_owned();
    let backup_path = format!("{bin_path}.bak-prev");
    let has_local_backup = std::path::Path::new(&backup_path).is_file();
    let arch = std::env::consts::ARCH;
    let force_refresh = query.refresh.unwrap_or(false);

    let cache = ZURVAN_RELEASES_CACHE.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut cached_pair: Option<(String, Vec<ZurvanReleaseItem>)> = None;
    let mut stale_pair: Option<(String, Vec<ZurvanReleaseItem>)> = None;
    {
        let guard = cache.lock().await;
        if let Some((ts, ref fetched_at, ref list)) = *guard {
            stale_pair = Some((fetched_at.clone(), list.clone()));
            if !force_refresh && ts.elapsed() < std::time::Duration::from_secs(600) {
                cached_pair = Some((fetched_at.clone(), list.clone()));
            }
        }
    }

    let (fetched_at, releases) = match cached_pair {
        Some(pair) => pair,
        None => match fetch_zurvan_releases_from_github(arch).await {
            Some(list) => {
                let now_iso = Utc::now().to_rfc3339();
                let mut guard = cache.lock().await;
                *guard = Some((std::time::Instant::now(), now_iso.clone(), list.clone()));
                (now_iso, list)
            }
            None => stale_pair.unwrap_or_else(|| (Utc::now().to_rfc3339(), Vec::new())),
        },
    };

    let latest_rel = releases
        .iter()
        .find(|r| !r.prerelease && !r.download_url.is_empty())
        .or_else(|| releases.iter().find(|r| !r.download_url.is_empty()));
    let latest_tag = latest_rel.map(|r| r.tag.clone());
    let update_available = match (parse_semver_tuple(&core_version), latest_tag.as_deref().and_then(parse_semver_tuple)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    };

    Json(ZurvanReleasesResponse {
        panel_version: env!("CARGO_PKG_VERSION").to_owned(),
        panel_uptime_secs: state.started_at.elapsed().as_secs(),
        core_version,
        repo_url: "https://github.com/Zurvan-Core/Zurvan".to_owned(),
        latest_tag,
        update_available,
        fetched_at,
        target_arch: arch.to_owned(),
        binary_path: bin_path,
        has_local_backup,
        releases,
    })
}

pub async fn zurvan_switch(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<SwitchZurvanVersionRequest>,
) -> Result<Json<SwitchZurvanVersionResponse>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let bin_path = state.zurvan.cli.binary_path().to_owned();
    let backup_path = format!("{bin_path}.bak-prev");
    let previous_version = match state.zurvan.cli.run_args(&["--version"]).await {
        Ok(out) if out.success && !out.stdout.trim().is_empty() => out.stdout.trim().to_owned(),
        _ => "unknown".to_owned(),
    };

    let tmp_bin = std::env::temp_dir().join(format!("zurvan-switch-{}", uuid::Uuid::new_v4()));

    if req.tag == "local-backup" {
        if !std::path::Path::new(&backup_path).is_file() {
            return Err(ApiError::BadRequest("No local backup binary found".to_owned()));
        }
        tokio::fs::copy(&backup_path, &tmp_bin)
            .await
            .map_err(|e| ApiError::Internal(format!("Failed to stage backup: {e}")))?;
    } else {
        let mut resolved_url = req
            .download_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(ToOwned::to_owned);
        if resolved_url.is_none() {
            let arch = std::env::consts::ARCH;
            let cache = ZURVAN_RELEASES_CACHE.get_or_init(|| tokio::sync::Mutex::new(None));
            {
                let guard = cache.lock().await;
                if let Some((_, _, ref list)) = *guard {
                    if let Some(item) = list.iter().find(|r| r.tag == req.tag && !r.download_url.is_empty()) {
                        resolved_url = Some(item.download_url.clone());
                    }
                }
            }
            if resolved_url.is_none() {
                if let Some(list) = fetch_zurvan_releases_from_github(arch).await {
                    let now_iso = Utc::now().to_rfc3339();
                    if let Some(item) = list.iter().find(|r| r.tag == req.tag && !r.download_url.is_empty()) {
                        resolved_url = Some(item.download_url.clone());
                    }
                    let mut guard = cache.lock().await;
                    *guard = Some((std::time::Instant::now(), now_iso, list));
                }
            }
        }
        let url = resolved_url
            .ok_or_else(|| ApiError::BadRequest("No compatible Linux release asset found on GitHub for this tag".to_owned()))?;
        if !url.starts_with("https://github.com/Zurvan-Core/Zurvan/releases/download/") {
            return Err(ApiError::BadRequest("Download URL must be an official Zurvan-Core/Zurvan GitHub release".to_owned()));
        }
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(90))
            .user_agent("Didvan-Panel")
            .build()
            .map_err(|e| ApiError::Internal(format!("HTTP client error: {e}")))?;
        let bytes = client
            .get(&url)
            .send()
            .await
            .map_err(|e| ApiError::Internal(format!("Download failed: {e}")))?
            .error_for_status()
            .map_err(|e| ApiError::Internal(format!("Release download HTTP error: {e}")))?
            .bytes()
            .await
            .map_err(|e| ApiError::Internal(format!("Failed to read release body: {e}")))?;

        let lower = url.to_ascii_lowercase();
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            let tmp_tar = std::env::temp_dir().join(format!("zurvan-dl-{}.tar.gz", uuid::Uuid::new_v4()));
            let tmp_dir = std::env::temp_dir().join(format!("zurvan-ext-{}", uuid::Uuid::new_v4()));
            let _ = tokio::fs::create_dir_all(&tmp_dir).await;
            tokio::fs::write(&tmp_tar, &bytes)
                .await
                .map_err(|e| ApiError::Internal(format!("Failed to write archive: {e}")))?;
            let status = tokio::process::Command::new("tar")
                .args(["-xzf", &tmp_tar.to_string_lossy(), "-C", &tmp_dir.to_string_lossy()])
                .status()
                .await
                .map_err(|e| ApiError::Internal(format!("Failed to extract tar.gz: {e}")))?;
            let _ = tokio::fs::remove_file(&tmp_tar).await;
            if !status.success() {
                let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                return Err(ApiError::Internal("tar extraction failed".to_owned()));
            }
            // Prefer exact `zurvan` binary name inside extracted archive
            let exact_out = tokio::process::Command::new("find")
                .args([tmp_dir.to_string_lossy().as_ref(), "-type", "f", "-name", "zurvan"])
                .output()
                .await
                .map_err(|e| ApiError::Internal(format!("Failed to locate extracted binary: {e}")))?;
            let mut found = String::from_utf8_lossy(&exact_out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_owned();
            if found.is_empty() {
                let find_out = tokio::process::Command::new("find")
                    .args([tmp_dir.to_string_lossy().as_ref(), "-type", "f", "-name", "zurvan*"])
                    .output()
                    .await
                    .map_err(|e| ApiError::Internal(format!("Failed to locate extracted binary: {e}")))?;
                found = String::from_utf8_lossy(&find_out.stdout)
                    .lines()
                    .find(|l| !l.ends_with(".service") && !l.ends_with(".toml") && !l.ends_with(".txt"))
                    .unwrap_or("")
                    .trim()
                    .to_owned();
            }
            if found.is_empty() {
                let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                return Err(ApiError::Internal("No zurvan binary found inside archive".to_owned()));
            }
            tokio::fs::copy(&found, &tmp_bin)
                .await
                .map_err(|e| ApiError::Internal(format!("Failed to stage binary: {e}")))?;
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        } else {
            tokio::fs::write(&tmp_bin, &bytes)
                .await
                .map_err(|e| ApiError::Internal(format!("Failed to write binary: {e}")))?;
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(&tmp_bin, std::fs::Permissions::from_mode(0o755)).await;
    }

    // Verify downloaded binary executes cleanly
    let ver_out = tokio::process::Command::new(&tmp_bin)
        .arg("--version")
        .output()
        .await
        .map_err(|e| ApiError::Internal(format!("Downloaded binary failed verification: {e}")))?;
    if !ver_out.status.success() {
        let _ = tokio::fs::remove_file(&tmp_bin).await;
        return Err(ApiError::Internal("Downloaded binary returned non-zero on --version".to_owned()));
    }
    let new_version = String::from_utf8_lossy(&ver_out.stdout).trim().to_owned();

    // Backup current binary and swap atomically
    let _ = tokio::fs::copy(&bin_path, &backup_path).await;
    let staged_next = format!("{bin_path}.next");
    if let Err(e) = tokio::fs::copy(&tmp_bin, &staged_next).await {
        let _ = tokio::fs::remove_file(&tmp_bin).await;
        return Err(ApiError::Internal(format!(
            "Cannot write to {bin_path} ({e}). Ensure systemd ReadWritePaths includes the zurvan binary directory."
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(&staged_next, std::fs::Permissions::from_mode(0o755)).await;
    }
    let _ = tokio::fs::remove_file(&tmp_bin).await;
    tokio::fs::rename(&staged_next, &bin_path)
        .await
        .map_err(|e| ApiError::Internal(format!("Atomic swap failed: {e}")))?;

    // Restart Zurvan Core; if restart fails, roll back automatically
    if let Err(e) = state.zurvan.supervisor.restart().await {
        if std::path::Path::new(&backup_path).is_file() {
            let _ = tokio::fs::copy(&backup_path, &staged_next).await;
            let _ = tokio::fs::rename(&staged_next, &bin_path).await;
            let _ = state.zurvan.supervisor.restart().await;
        }
        return Err(ApiError::Internal(format!("Core restart failed after swap, rolled back to previous version: {e}")));
    }

    Ok(Json(SwitchZurvanVersionResponse {
        success: true,
        previous_version,
        new_version: new_version.clone(),
        message: format!("Switched Zurvan Core to {new_version} and restarted core"),
    }))
}


#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct IpLimitPolicy {
    pub enabled: bool,
    pub default_ip_limit: i32,
    pub min_active_traffic_mb: u64,
    pub detection_window_secs: u64,
    pub action: String, // "temp_ban" | "sub_notice" | "both"
    pub ban_minutes: u64,
    pub cooldown_minutes: u64,
    pub sub_notice_text: String,
}

impl Default for IpLimitPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            default_ip_limit: 0,
            min_active_traffic_mb: 100,
            detection_window_secs: 180,
            action: "both".to_owned(),
            ban_minutes: 5,
            cooldown_minutes: 10,
            sub_notice_text: "⚠️ محدودیت تعداد کاربر (IP Limit) — تا {minutes} دقیقه دیگر به‌صورت خودکار آزاد می‌شود".to_owned(),
        }
    }
}

pub async fn get_ip_limit_policy(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<IpLimitPolicy>, ApiError> {
    let policy = match state.db.get_setting_raw("ip_limit_policy").await? {
        Some(raw) => serde_json::from_str::<IpLimitPolicy>(&raw).unwrap_or_default(),
        None => IpLimitPolicy::default(),
    };
    Ok(Json(policy))
}

pub async fn update_ip_limit_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut req): Json<IpLimitPolicy>,
) -> Result<Json<IpLimitPolicy>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.default_ip_limit < 0 {
        req.default_ip_limit = 0;
    }
    if req.min_active_traffic_mb == 0 {
        req.min_active_traffic_mb = 10;
    }
    if req.detection_window_secs < 30 {
        req.detection_window_secs = 30;
    }
    if req.ban_minutes == 0 {
        req.ban_minutes = 1;
    }
    if !matches!(req.action.as_str(), "temp_ban" | "sub_notice" | "both") {
        req.action = "both".to_owned();
    }
    let json_str = serde_json::to_string(&req)
        .map_err(|e| ApiError::Internal(format!("Failed to serialize policy: {e}")))?;
    state.db.set_setting_raw("ip_limit_policy", &json_str).await?;
    Ok(Json(req))
}
