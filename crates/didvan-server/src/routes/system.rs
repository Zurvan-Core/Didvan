use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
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
    if req.name.starts_with("edge:") && req.scope != "read_only" {
        return Err(ApiError::BadRequest("edge keys must use read_only".into()));
    }
    if !matches!(
        req.scope.as_str(),
        "read_only" | "provisioning" | "full_admin"
    ) {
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
    Ok((
        StatusCode::CREATED,
        Json(CreateApiKeyResponse { key, raw_token }),
    ))
}

pub async fn rotate_node_agent_key(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<CreateApiKeyResponse>), ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let node = state
        .db
        .list_nodes()
        .await?
        .into_iter()
        .find(|n| !n.is_local && n.id == id)
        .ok_or_else(|| ApiError::NotFound("remote node not found".to_owned()))?;
    let raw_secret = password::generate_token();
    let raw_token = format!("dv_live_{raw_secret}");
    let prefix = raw_token.chars().take(14).collect::<String>();
    let hash = password::sha256_hex(&raw_token);
    let key = state
        .db
        .rotate_edge_api_key(node.id, &prefix, &hash, Some(auth.admin.id))
        .await?;
    let details = json!({ "node_name": node.name, "key_prefix": prefix }).to_string();
    let _ = state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            "node.agent_key_rotated",
            "node",
            Some(&node.id.to_string()),
            "internal",
            &details,
        )
        .await;
    Ok((
        StatusCode::CREATED,
        Json(CreateApiKeyResponse { key, raw_token }),
    ))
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

async fn backup_bundle(db: &Database) -> Result<Value, ApiError> {
    let inbounds = db.list_inbounds().await?;
    let outbounds = db.list_outbounds().await?;
    let rules = db.list_routing_rules().await?;
    let users = db.list_users().await?;
    let nodes = db.list_nodes().await?;
    let hosts = db.host_catalog().await?;
    let presets = db.list_plan_presets().await?;
    let inbound_groups = db.list_inbound_groups().await?;
    let core_profiles = db.cores().await?;
    let access_profiles = db.access_profiles().await?;
    let client_templates = serde_json::from_str::<Vec<super::templates::Template>>(
        db.get_setting("client_templates")
            .await?
            .as_deref()
            .unwrap_or("[]"),
    )
    .map_err(|e| ApiError::Internal(e.to_string()))?;
    let local_excluded_inbounds = db.local_excluded_inbounds().await?;
    let sub_settings = serde_json::from_str::<super::subscriptions::SubSettings>(
        db.get_setting("sub_settings")
            .await?
            .as_deref()
            .unwrap_or("{}"),
    )
    .map_err(|e| ApiError::Internal(e.to_string()))?;

    let bundle = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "exported_at": Utc::now().to_rfc3339(),
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing_rules": rules,
        "users": users,
        "nodes": nodes,
        "hosts": hosts,
        "presets": presets,
        "inbound_groups": inbound_groups,
        "core_profiles": core_profiles,
        "access_profiles": access_profiles,
        "client_templates": client_templates,
        "local_excluded_inbounds": local_excluded_inbounds,
        "sub_settings": sub_settings,
    });
    Ok(bundle)
}

pub async fn create_backup(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<(StatusCode, Json<CreateBackupResponse>), ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let bundle = backup_bundle(&state.db).await?;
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyExport {
    #[serde(default)]
    users: Vec<LegacyAccount>,
    #[serde(default)]
    inbounds: Vec<LegacyInbound>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyAccount {
    username: String,
    #[serde(alias = "traffic_limit_bytes")]
    data_limit: i64,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyInbound {
    #[serde(alias = "remark")]
    tag: String,
    #[serde(alias = "type")]
    protocol: String,
    #[serde(alias = "listen_port")]
    port: u16,
}

pub async fn migrate_panel(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<PanelMigrateRequest>,
) -> Result<Json<PanelMigrateResponse>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if !matches!(req.source_panel.as_str(), "marzban" | "3x-ui" | "s-ui") {
        return Err(ApiError::BadRequest(
            "Unsupported source. PasarGuard requires a separate migration review.".into(),
        ));
    }
    let export: LegacyExport = serde_json::from_str(&req.payload_json)
        .map_err(|_| ApiError::BadRequest("Invalid or unsupported legacy export fields".into()))?;
    if export.users.is_empty() && export.inbounds.is_empty() {
        return Err(ApiError::BadRequest("Empty legacy export".into()));
    }
    let mut users = Vec::with_capacity(export.users.len());
    for (index, user) in export.users.into_iter().enumerate() {
        if user.username.trim().is_empty() || user.data_limit < 0 {
            return Err(ApiError::BadRequest(format!(
                "Invalid user at row {}",
                index + 1
            )));
        }
        users.push(didvan_db::system::LegacyUser {
            username: user.username,
            limit_bytes: user.data_limit,
            token: password::generate_token(),
        });
    }
    let mut inbounds = Vec::with_capacity(export.inbounds.len());
    for (index, inbound) in export.inbounds.into_iter().enumerate() {
        if inbound.tag.trim().is_empty() || inbound.protocol.trim().is_empty() || inbound.port == 0
        {
            return Err(ApiError::BadRequest(format!(
                "Invalid inbound at row {}",
                index + 1
            )));
        }
        inbounds.push(UpsertInboundRequest {
            tag: inbound.tag,
            protocol: inbound.protocol,
            port: inbound.port,
            is_enabled: false,
            allow_all_users: false,
            ..UpsertInboundRequest::default()
        });
    }
    match state
        .db
        .import_legacy(auth.admin.id, &users, &inbounds)
        .await
    {
        Ok(()) => Ok(Json(PanelMigrateResponse {
            imported_users: users.len(),
            imported_inbounds: inbounds.len(),
        })),
        Err(didvan_db::DbError::Sqlx(sqlx::Error::Database(err))) if err.is_unique_violation() => {
            Err(ApiError::Conflict(
                "Duplicate legacy record. No changes were saved.".into(),
            ))
        }
        Err(err) => Err(err.into()),
    }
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
        panel_uptime_secs: state.started.elapsed().as_secs(),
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
            "description": "Memory-safe Rust management API for zurvan"
        },
        "externalDocs": {
            "description": "Official Didvan & zurvan Documentation",
            "url": "https://github.com/Zurvan-Core/Didvan/tree/master/docs"
        },
        "paths": {
            "/api/v1/auth/status": { "get": { "summary": "Check initialization and session state" } },
            "/api/v1/auth/login": { "post": { "summary": "Authenticate operator with password + optional TOTP" } },
            "/api/v1/auth/api-key": { "post": { "summary": "Authenticate with scoped API key (API only)" } },
            "/api/v1/inbounds": { "get": { "summary": "List inbounds" }, "post": { "summary": "Create inbound" } },
            "/api/v1/outbounds": { "get": { "summary": "List outbounds" }, "post": { "summary": "Create outbound" } },
            "/api/v1/routing-rules": { "get": { "summary": "List routing rules" }, "post": { "summary": "Create routing rule" } },
            "/api/v1/config/synthesize": { "get": { "summary": "Synthesize canonical zurvan TOML" } },
            "/api/v1/zurvan/reload": { "post": { "summary": "Validate and arc-swap hot reload zurvan" } },
            "/api/v1/users": { "get": { "summary": "List users" }, "post": { "summary": "Provision user" } },
            "/api/v1/nodes/{id}": { "put": { "summary": "Edit a remote node" }, "delete": { "summary": "Remove a remote node" } },
            "/api/v1/hosts": { "get": { "summary": "List ordered host profiles" }, "put": { "summary": "Save versioned host profiles" } },
            "/api/v1/hosts/{node}/{inbound}": { "put": { "summary": "Replace subscription hosts using previous and hosts arrays" } },
            "/api/v1/nodes": { "get": { "summary": "List fleet nodes" }, "post": { "summary": "Register edge node" } },
            "/api/v1/system/legacy-subscriptions": { "get": { "summary": "Legacy subscription usage for super admins" } },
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
            lines.push(format!("DIDVAN_SECURE_COOKIES={}", settings.secure_cookies));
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
        lines.push(format!("DIDVAN_SECURE_COOKIES={}", settings.secure_cookies));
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
                .ok_or_else(|| ApiError::BadRequest("ACME email address is required".to_owned()))?;
            let probe_token = password::generate_token();
            state.acme_challenges.insert(
                probe_token.clone(),
                format!("{probe_token}.didvan-acme-ready"),
            );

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
            let has_certificate = cert_data.contains("BEGIN CERTIFICATE");
            let has_private_key = key_data.contains("PRIVATE KEY");
            if !has_certificate || !has_private_key {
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
            return Err(ApiError::BadRequest(format!(
                "unsupported TLS mode: {other}"
            )));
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
    let scheme = if settings.https_enabled {
        "https"
    } else {
        "http"
    };
    let host = if settings.tls_domain.is_empty() {
        if settings.listen_host == "0.0.0.0" {
            "127.0.0.1".to_owned()
        } else {
            settings.listen_host.clone()
        }
    } else {
        settings.tls_domain.clone()
    };
    let target_url = format!(
        "{scheme}://{host}:{}{}",
        settings.listen_port, settings.panel_path
    );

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
            message:
                "Graceful restart scheduled; systemd will bring Didvan back online momentarily."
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
    if crate::sync::managed() {
        return Err(ApiError::Conflict(
            "partial configuration imports cannot restore managed access, usage or revocations. Restore a consistent database and ledgers offline".into(),
        ));
    }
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
    let guard = state.config_lock.lock().await;
    let mut remap = std::collections::HashMap::new();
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
            let mut merged = serde_json::to_value(UpsertInboundRequest::default())
                .map_err(|e| ApiError::BadRequest(e.to_string()))?;
            if let (Some(base), Some(fields)) = (merged.as_object_mut(), item.as_object()) {
                base.extend(fields.clone());
            }
            let upsert: UpsertInboundRequest = serde_json::from_value(merged)
                .map_err(|e| ApiError::BadRequest(format!("Invalid inbound {tag}: {e}")))?;
            if let Ok(saved) = state.db.create_inbound(node_id, &upsert).await {
                remap.insert(item["id"].as_str().unwrap_or_default().to_owned(), saved.id);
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
                node_ids: item
                    .get("node_ids")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default(),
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
                node_ids: item
                    .get("node_ids")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default(),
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
            let note = item.get("note").and_then(Value::as_str).unwrap_or("");
            let expire_at = item
                .get("expire_at")
                .and_then(Value::as_str)
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            if let Ok(created) = state
                .db
                .create_user(
                    username,
                    email,
                    status,
                    limit_bytes,
                    expire_at,
                    None,
                    ip_limit,
                    &sub_token,
                    reset_strategy,
                    Some(auth.admin.id),
                )
                .await
            {
                if !note.is_empty() {
                    let _ = state.db.set_user_note(created.id, note).await;
                }
                restored_users += 1;
            }
        }
    }

    if let Some(items) = parsed.get("nodes").and_then(Value::as_array) {
        for item in items {
            if item
                .get("is_local")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                remap.insert(item["id"].as_str().unwrap_or_default().to_owned(), node_id);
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
            let allowed_ips: Vec<String> = item
                .get("allowed_ips")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .or_else(|| {
                    item.get("allowed_ips_json")
                        .and_then(Value::as_str)
                        .and_then(|s| serde_json::from_str(s).ok())
                })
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
                allowed_ips,
            };
            if let Ok(saved) = state.db.create_node(&req_node).await {
                remap.insert(item["id"].as_str().unwrap_or_default().to_owned(), saved.id);
                restored_nodes += 1;
            }
        }
    }

    if let Some(raw) = parsed.get("hosts") {
        let saved: didvan_db::hosts::Catalog =
            serde_json::from_value(raw.clone()).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        let mut current = state.db.host_catalog().await?;
        for mut host in saved.hosts {
            if current.hosts.iter().any(|h| h.id == host.id) {
                continue;
            }
            host.inbound_id = host
                .inbound_id
                .and_then(|id| remap.get(&id.to_string()).copied());
            if let Some(old) = host.legacy_node_id {
                host.legacy_node_id = Some(
                    remap
                        .get(&old.to_string())
                        .copied()
                        .unwrap_or_else(Uuid::nil),
                );
            }
            if let Some(old) = host.profile.node_id {
                host.profile.node_id = Some(
                    remap
                        .get(&old.to_string())
                        .copied()
                        .unwrap_or_else(Uuid::nil),
                );
            }
            current.hosts.push(host);
        }
        if !state.db.save_catalog(&current).await? {
            return Err(ApiError::Conflict("Host catalog changed".into()));
        }
    }
    if let Some(items) = parsed.get("inbound_groups").and_then(Value::as_array) {
        for item in items {
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let description = item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let is_disabled = item
                .get("is_disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let inbound_ids: Vec<Uuid> = item
                .get("inbound_ids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(|old_id| remap.get(old_id).copied())
                .collect();
            let req_group = didvan_shared::UpsertInboundGroupRequest {
                name: name.to_owned(),
                description,
                inbound_ids,
                user_ids: Some(Vec::new()),
                is_disabled: Some(is_disabled),
            };
            let _ = state.db.create_inbound_group(&req_group).await;
        }
    }
    if let Some(items) = parsed.get("core_profiles").and_then(Value::as_array) {
        for item in items {
            let Ok(mut core) =
                serde_json::from_value::<didvan_db::cores::CoreProfile>(item.clone())
            else {
                continue;
            };
            core.revision = 0;
            core.inbound_ids = core
                .inbound_ids
                .into_iter()
                .filter_map(|id| remap.get(&id.to_string()).copied())
                .collect();
            core.node_ids = core
                .node_ids
                .into_iter()
                .filter_map(|id| remap.get(&id.to_string()).copied())
                .collect();
            if !core.inbound_ids.is_empty() {
                let _ = state.db.save_core(&core).await;
            }
        }
    }
    if let Some(items) = parsed.get("access_profiles").and_then(Value::as_array) {
        for item in items {
            let Ok(mut profile) =
                serde_json::from_value::<didvan_db::management::AccessProfile>(item.clone())
            else {
                continue;
            };
            profile.admins.clear();
            let _ = state.db.save_access(&profile).await;
        }
    }
    if let Some(raw_tpl) = parsed.get("client_templates")
        && let Ok(tpls) = serde_json::from_value::<Vec<super::templates::Template>>(raw_tpl.clone())
        && !tpls.is_empty()
        && let Ok(encoded) = serde_json::to_string(&tpls)
    {
        let _ = state.db.set_setting("client_templates", &encoded).await;
    }
    if let Some(items) = parsed
        .get("local_excluded_inbounds")
        .and_then(Value::as_array)
    {
        let remapped: Vec<Uuid> = items
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|old_id| remap.get(old_id).copied())
            .collect();
        if !remapped.is_empty() {
            let _ = state.db.set_local_excluded_inbounds(&remapped).await;
        }
    }
    if let Some(raw_sub) = parsed.get("sub_settings")
        && let Ok(sub_cfg) =
            serde_json::from_value::<super::subscriptions::SubSettings>(raw_sub.clone())
        && let Ok(encoded) = serde_json::to_string(&sub_cfg)
    {
        let _ = state.db.set_setting("sub_settings", &encoded).await;
    }
    drop(guard);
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

            let status = match run_scheduled_backup(&db, &vault, &sched).await {
                Ok(()) => "ok".to_owned(),
                Err(err) => {
                    warn!(error = %err, "scheduled backup failed");
                    events.publish_alert(AlertSeverity::Critical, "Scheduled Backup Failed", &err);
                    format!("error: {err}")
                }
            };
            if let Err(err) = db.record_backup_schedule_run(&status).await {
                warn!(error = %err, "failed to record backup status");
                events.publish_alert(
                    AlertSeverity::Critical,
                    "Backup Status Unavailable",
                    "Could not persist the last backup result",
                );
            } else if status == "ok" {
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
    let bundle = backup_bundle(db).await.map_err(|e| e.to_string())?;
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

    let offsite = verify_offsite_backup(sched, &filename, encrypted, &sha256).await;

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

    offsite
}

async fn verify_offsite_backup(
    sched: &BackupScheduleView,
    filename: &str,
    encrypted: String,
    sha256: &str,
) -> Result<(), String> {
    let endpoint = sched.s3_endpoint.trim();
    let bucket = sched.s3_bucket.trim().trim_matches('/');
    if endpoint.is_empty() && sched.s3_bucket.trim().is_empty() {
        return Ok(());
    }
    if bucket.is_empty() || !(endpoint.starts_with("https://") || endpoint.starts_with("http://")) {
        return Err("offsite destination is incomplete".into());
    }
    let url = format!("{}/{bucket}/{filename}", endpoint.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "offsite client initialization failed")?;
    let payload = axum::body::Bytes::from(encrypted);
    let response = client
        .put(&url)
        .header("content-type", "application/json")
        .header("x-didvan-sha256", sha256)
        .body(payload.clone())
        .send()
        .await
        .map_err(|_| "offsite upload failed")?;
    if !response.status().is_success() {
        return Err(format!("offsite upload returned {}", response.status()));
    }
    let mut remote = client
        .get(&url)
        .send()
        .await
        .map_err(|_| "offsite readback failed")?;
    if remote.status() != StatusCode::OK {
        return Err(format!("offsite readback returned {}", remote.status()));
    }
    let mut remaining = payload.as_ref();
    while let Some(chunk) = remote
        .chunk()
        .await
        .map_err(|_| "offsite readback failed")?
    {
        remaining = remaining
            .strip_prefix(chunk.as_ref())
            .ok_or("offsite content mismatch")?;
    }
    if !remaining.is_empty() {
        return Err("offsite content truncated".into());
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

#[cfg(test)]
mod backup_tests {
    use super::*;

    #[tokio::test]
    async fn scheduled_and_manual_bundle_preserves_client_settings() -> Result<(), ApiError> {
        let db = Database::connect("sqlite::memory:").await?;
        let templates = json!([{"id":Uuid::new_v4(),"name":"primary","format":"raw",
            "label":"test","interval":6,"shuffle":false,"port":10808}]);
        db.set_setting("client_templates", &templates.to_string())
            .await?;
        db.set_setting("sub_settings", r#"{"profile_title":"example"}"#)
            .await?;
        let bundle = backup_bundle(&db).await?;
        assert_eq!(bundle["client_templates"], templates);
        assert_eq!(bundle["sub_settings"]["profile_title"], "example");
        for key in [
            "inbound_groups",
            "local_excluded_inbounds",
            "core_profiles",
            "access_profiles",
        ] {
            assert!(bundle[key].is_array());
        }
        assert!(bundle["hosts"]["hosts"].is_array());
        Ok(())
    }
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

static ZURVAN_RELEASES_CACHE: std::sync::OnceLock<
    tokio::sync::Mutex<Option<(std::time::Instant, String, Vec<ZurvanReleaseItem>)>>,
> = std::sync::OnceLock::new();

fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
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
        let tag = rel
            .get("tag_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        if tag.is_empty() || rel.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let name = rel
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&tag)
            .to_owned();
        let published_at = rel
            .get("published_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        let prerelease = rel
            .get("prerelease")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mut best_asset = (String::new(), String::new());
        if let Some(assets) = rel.get("assets").and_then(|v| v.as_array()) {
            for a in assets {
                let aname = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let alow = aname.to_ascii_lowercase();
                let aurl = a
                    .get("browser_download_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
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
    axum::extract::Query(query): axum::extract::Query<ZurvanReleasesQuery>,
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
    let update_available = match (
        parse_semver_tuple(&core_version),
        latest_tag.as_deref().and_then(parse_semver_tuple),
    ) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    };

    Json(ZurvanReleasesResponse {
        panel_version: env!("CARGO_PKG_VERSION").to_owned(),
        panel_uptime_secs: state.started.elapsed().as_secs(),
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
