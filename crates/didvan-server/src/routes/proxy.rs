use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum_extra::extract::Host;
use chrono::{Duration, Utc};
use didvan_shared::{
    AdminRole, AlertSeverity, CertificateView, CliCommandOutput, ConfigRevisionDetail,
    ConvertConfigRequest, CreateCertificateRequest, CreateRuleSetRequest, GeneratedConfigResponse,
    InboundGroupRecord, InboundPreviewResponse, InboundRecord, OutboundRecord, RoutingRuleRecord,
    RuleSetRecord, SetGroupUsersRequest, SplitDnsConfig, SubscriptionProfile,
    UpsertInboundGroupRequest, UpsertInboundRequest, UpsertOutboundRequest,
    UpsertRoutingRuleRequest,
};
use uuid::Uuid;

use crate::auth::AuthContext;
use crate::config_gen::{
    default_split_dns, normalize_zurvan_protocol, synthesize_single_inbound_toml,
};
use crate::error::ApiError;
use crate::share_uri::{build_single_share_uri, resolve_share_host};
use crate::state::AppState;
use crate::sync::{auto_sync_zurvan, synthesize_current_config};

const DNS_SETTINGS_KEY: &str = "split_dns_config";

pub async fn list_inbounds(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<InboundRecord>>, ApiError> {
    let mut items = state.db.list_inbounds().await?;
    if auth.admin.role < AdminRole::Admin || auth.scope.as_deref() == Some("provisioning") {
        for item in &mut items {
            "{}".clone_into(&mut item.settings_json);
            "{}".clone_into(&mut item.tls_json);
            let worker =
                serde_json::from_str::<serde_json::Value>(&item.transport_json).is_ok_and(|tr| {
                    tr["type"]
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("worker-ws"))
                });
            let split = crate::share_uri::is_split(&item.transport_json);
            item.transport_json = if split && auth.scope.as_deref() == Some("provisioning") {
                let mut marker = serde_json::json!({"type":"xhttp","split_ip":true});
                if let Some(pair) = crate::split_pair::pair(item) {
                    marker["upload_node_id"] = serde_json::json!(pair.upload);
                }
                marker.to_string()
            } else if worker && auth.scope.as_deref() == Some("provisioning") {
                r#"{"type":"worker-ws"}"#.to_owned()
            } else {
                "{}".to_owned()
            };
        }
    }
    Ok(Json(items))
}

pub(super) fn worker_host(host: &str) -> bool {
    let Some((_, suffix)) = host.rsplit_once('.') else {
        return false;
    };
    host.len() <= 253
        && suffix.len() >= 2
        && suffix.bytes().all(|c| c.is_ascii_lowercase())
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

fn validate_worker(req: &UpsertInboundRequest, tr: &serde_json::Value) -> Result<(), ApiError> {
    let bad = || {
        ApiError::BadRequest(
        "Worker requires scoped VLESS over TLS on 443, one path segment and matching public host, SNI and custom share address".into(),
    )
    };
    let tls: serde_json::Value = serde_json::from_str(&req.tls_json).map_err(|_| bad())?;
    let settings: serde_json::Value =
        serde_json::from_str(&req.settings_json).map_err(|_| bad())?;
    if !settings.as_object().is_some_and(serde_json::Map::is_empty) {
        return Err(ApiError::BadRequest(
            "Worker requires empty settings and explicit users".into(),
        ));
    }
    let host = req.share_host_override.as_deref().ok_or_else(bad)?;
    let segment = tr["path"]
        .as_str()
        .and_then(|path| path.strip_prefix('/'))
        .ok_or_else(bad)?;
    if req.protocol != "vless"
        || req.port != 443
        || tr["type"] != "worker-ws"
        || req.allow_all_users
        || req.share_address_strategy != "custom"
        || !worker_host(host)
        || tr["host"] != host
        || tls["server_name"] != host
        || tls["security"] != "tls"
        || tls["enabled"] != true
        || tls["allow_insecure"] == true
        || !tls["public_key"].is_null()
        || !(1..=96).contains(&segment.len())
        || !segment
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        || tr.get("max_early_data").is_some()
        || tr.get("early_data_header").is_some()
        || tr["accept_proxy_protocol"] == true
    {
        return Err(bad());
    }
    Ok(())
}

pub(super) async fn validate_managed_inbound(
    state: &AppState,
    req: &UpsertInboundRequest,
) -> Result<(), ApiError> {
    let tr: serde_json::Value = serde_json::from_str(if req.transport_json.trim().is_empty() {
        "{}"
    } else {
        &req.transport_json
    })
    .map_err(|_| ApiError::BadRequest("invalid transport JSON".into()))?;
    crate::split_pair::validate(state, &tr).await?;
    if tr.get("downloadSettings").is_some() || tr["extra"].get("downloadSettings").is_some() {
        return Err(ApiError::BadRequest(
            "Use download_settings on the inbound".into(),
        ));
    }
    if tr.get("download_settings").is_some() {
        crate::split_pair::validate_split(req, &tr)?;
    }
    if tr["type"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("worker-ws"))
    {
        validate_worker(req, &tr)?;
    }
    if crate::sync::managed() && req.is_enabled {
        crate::sync::validate_managed(&req.protocol, &req.tls_json)?;
    }
    Ok(())
}

async fn authorize_placement(
    state: &AppState,
    auth: &AuthContext,
    id: Option<Uuid>,
    transport: &str,
) -> Result<(), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if auth.admin.role == AdminRole::SuperAdmin {
        return Ok(());
    }
    let paired = serde_json::from_str::<serde_json::Value>(transport)
        .is_ok_and(|tr| tr.get("node_pair").is_some());
    if paired
        || (if let Some(id) = id {
            state
                .db
                .get_inbound(id)
                .await?
                .as_ref()
                .is_some_and(|ib| crate::split_pair::pair(ib).is_some())
        } else {
            false
        })
    {
        auth.require_role(AdminRole::SuperAdmin)?;
    }
    Ok(())
}

async fn check_listener_ports(
    state: &AppState,
    req: &UpsertInboundRequest,
    exclude: Option<Uuid>,
) -> Result<(), ApiError> {
    if !req.is_enabled {
        return Ok(());
    }
    let download = serde_json::from_str::<serde_json::Value>(&req.transport_json)
        .ok()
        .filter(|tr| tr.get("node_pair").is_some())
        .and_then(|tr| crate::split_pair::download_port(&tr))
        .filter(|port| *port != req.port);
    for port in std::iter::once(req.port).chain(download) {
        if state.db.has_port_conflict(port, exclude).await? {
            return Err(ApiError::Conflict(format!(
                "port {port} is already assigned to an enabled inbound"
            )));
        }
    }
    Ok(())
}

pub async fn create_inbound(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut req): Json<UpsertInboundRequest>,
) -> Result<(StatusCode, Json<InboundRecord>), ApiError> {
    let placement = state.config_lock.lock().await;
    authorize_placement(&state, &auth, None, &req.transport_json).await?;
    validate_managed_inbound(&state, &req).await?;
    if req.tag.trim().is_empty() || req.port == 0 {
        return Err(ApiError::BadRequest(
            "tag and non-zero port are required".to_owned(),
        ));
    }
    check_listener_ports(&state, &req, None).await?;
    ensure_inbound_tls_files(&mut req).await?;
    let node_id = state.db.ensure_local_node().await?;
    let created = state.db.create_inbound(node_id, &req).await?;
    super::workers::sync_inbound(&state, auth.admin.id, created.id, None, &req, &placement).await?;
    drop(placement);
    state.events.publish_alert(
        AlertSeverity::Info,
        "Inbound Created",
        format!(
            "{} ({}) on port {}",
            created.tag, created.protocol, created.port
        ),
    );
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn update_inbound(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(mut req): Json<UpsertInboundRequest>,
) -> Result<StatusCode, ApiError> {
    let placement = state.config_lock.lock().await;
    authorize_placement(&state, &auth, Some(id), &req.transport_json).await?;
    let current = state
        .db
        .get_inbound(id)
        .await?
        .ok_or_else(|| ApiError::NotFound("inbound not found".into()))?;
    if current.is_enabled && req.is_enabled && current.port == req.port && req.tag != current.tag {
        if req.tag == req.remark {
            req.tag.clone_from(&current.tag);
        } else {
            return Err(ApiError::Conflict(
                "Keep the active inbound tag and edit its remark instead".into(),
            ));
        }
    }
    validate_managed_inbound(&state, &req).await?;
    check_listener_ports(&state, &req, Some(id)).await?;
    ensure_inbound_tls_files(&mut req).await?;
    let updated = state.db.update_inbound(id, &req).await?;
    if !updated {
        return Err(ApiError::NotFound("inbound not found".to_owned()));
    }
    super::workers::sync_inbound(&state, auth.admin.id, id, Some(&current), &req, &placement)
        .await?;
    drop(placement);
    Ok(StatusCode::NO_CONTENT)
}

#[allow(clippy::too_many_lines)]
pub async fn preview_inbound(
    State(state): State<AppState>,
    _auth: AuthContext,
    req_host: Option<Host>,
    headers: HeaderMap,
    uri: Uri,
    Json(req): Json<UpsertInboundRequest>,
) -> Result<Json<InboundPreviewResponse>, ApiError> {
    validate_managed_inbound(&state, &req).await?;
    let now = Utc::now();
    let sample_id = Uuid::nil();
    let temp_ib = InboundRecord {
        id: sample_id,
        node_id: sample_id,
        tag: if req.tag.trim().is_empty() {
            format!("in-{}", req.port)
        } else {
            req.tag.trim().to_owned()
        },
        remark: if req.remark.trim().is_empty() {
            req.tag.trim().to_owned()
        } else {
            req.remark.trim().to_owned()
        },
        protocol: req.protocol.clone(),
        listen: req.listen.clone(),
        port: req.port,
        share_address_strategy: req.share_address_strategy.clone(),
        share_host_override: req.share_host_override.clone(),
        sub_sort_order: req.sub_sort_order,
        traffic_limit_bytes: req.traffic_limit_bytes,
        traffic_used_bytes: 0,
        traffic_reset_strategy: req.traffic_reset_strategy.clone(),
        expire_at: req.expire_at,
        settings_json: req.settings_json.clone(),
        tls_json: req.tls_json.clone(),
        transport_json: req.transport_json.clone(),
        sniff_enabled: req.sniff_enabled,
        sniff_override_destination: req.sniff_override_destination,
        sniff_protocols_json: req.sniff_protocols_json.clone(),
        sockopt_json: req.sockopt_json.clone(),
        finalmask_json: req.finalmask_json.clone(),
        fallbacks_json: req.fallbacks_json.clone(),
        allow_all_users: req.allow_all_users,
        is_enabled: req.is_enabled,
        created_at: now,
        updated_at: now,
    };

    let mut warnings = Vec::new();
    let proto = normalize_zurvan_protocol(&temp_ib.protocol);
    let tls_val: serde_json::Value =
        serde_json::from_str(&temp_ib.tls_json).unwrap_or(serde_json::Value::Null);
    if tls_val.get("security").and_then(serde_json::Value::as_str) == Some("reality")
        && tls_val
            .get("public_key")
            .and_then(serde_json::Value::as_str)
            .is_none_or(|s| s.trim().is_empty())
    {
        warnings.push("REALITY public key is empty; generate keys on the Security tab.".to_owned());
    }
    if proto == "shadowsocks"
        && let Ok(s_val) = serde_json::from_str::<serde_json::Value>(&temp_ib.settings_json)
        && s_val
            .get("method")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|m| m.starts_with("2022-"))
        && s_val
            .get("password")
            .and_then(serde_json::Value::as_str)
            .is_none_or(|p| p.trim().is_empty())
    {
        warnings.push("Shadowsocks 2022 requires a base64 server iPSK.".to_owned());
    }

    let host_str = req_host.as_ref().map(|h| h.0.as_str());
    let panel_host = crate::routes::subscriptions::resolve_panel_host(host_str, &headers, &uri);
    let host = resolve_share_host(&temp_ib, &panel_host, None);
    let sample_sub = SubscriptionProfile {
        id: Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888),
        username: "client".to_owned(),
        email: None,
        status: "active".to_owned(),
        traffic_limit_bytes: 0,
        traffic_used_bytes: 0,
        expire_at: None,
        ip_limit: 0,
        sub_token: "sample-token-secret".to_owned(),
        created_at: now,
    };
    let sample_share_uri = build_single_share_uri(host, &sample_sub, &temp_ib).uri;
    let zurvan_toml = synthesize_single_inbound_toml(&temp_ib, &[], &[]);
    let valid = warnings.is_empty() && req.port > 0;
    let validation_error = if req.port == 0 {
        Some("Port must be between 1 and 65535.".to_owned())
    } else {
        None
    };

    let _ = &state;
    Ok(Json(InboundPreviewResponse {
        zurvan_toml,
        sample_share_uri,
        warnings,
        valid,
        validation_error,
    }))
}

async fn ensure_inbound_tls_files(req: &mut UpsertInboundRequest) -> Result<(), ApiError> {
    let Ok(mut tls) = serde_json::from_str::<serde_json::Value>(&req.tls_json) else {
        return Ok(());
    };
    let Some(obj) = tls.as_object_mut() else {
        return Ok(());
    };
    let security = obj
        .get("security")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    if security != "tls" {
        return Ok(());
    }
    let has_cert = obj
        .get("certificate_path")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    let has_key = obj
        .get("key_path")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    if has_cert && has_key {
        return Ok(());
    }

    let env_cert = std::env::var("DIDVAN_TLS_CERT")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let env_key = std::env::var("DIDVAN_TLS_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let panel_cert = env_cert.unwrap_or_else(|| "/etc/didvan/certs/panel.crt".to_owned());
    let panel_key = env_key.unwrap_or_else(|| "/etc/didvan/certs/panel.key".to_owned());
    if tokio::fs::try_exists(&panel_cert).await.unwrap_or(false)
        && tokio::fs::try_exists(&panel_key).await.unwrap_or(false)
    {
        obj.insert(
            "certificate_path".to_owned(),
            serde_json::Value::String(panel_cert),
        );
        obj.insert("key_path".to_owned(), serde_json::Value::String(panel_key));
        obj.insert("allow_insecure".to_owned(), serde_json::Value::Bool(false));
        req.tls_json = serde_json::to_string(&tls).unwrap_or_else(|_| req.tls_json.clone());
        return Ok(());
    }

    let sni = obj
        .get("server_name")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("localhost")
        .to_owned();
    let safe_tag: String = req
        .tag
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cert_dir = if tokio::fs::try_exists("/var/lib/didvan")
        .await
        .unwrap_or(false)
    {
        std::path::PathBuf::from("/var/lib/didvan/certs")
    } else {
        std::path::PathBuf::from("./certs")
    };
    tokio::fs::create_dir_all(&cert_dir)
        .await
        .map_err(|e| ApiError::Internal(format!("failed to create inbound certs dir: {e}")))?;
    let cert_path = cert_dir.join(format!("inbound-{safe_tag}.crt"));
    let key_path = cert_dir.join(format!("inbound-{safe_tag}.key"));
    let certified = rcgen::generate_simple_self_signed(vec![sni])
        .map_err(|e| ApiError::Internal(format!("failed to generate inbound TLS cert: {e}")))?;
    tokio::fs::write(&cert_path, certified.cert.pem())
        .await
        .map_err(|e| ApiError::Internal(format!("failed to write inbound TLS cert: {e}")))?;
    tokio::fs::write(&key_path, certified.key_pair.serialize_pem())
        .await
        .map_err(|e| ApiError::Internal(format!("failed to write inbound TLS key: {e}")))?;

    obj.insert(
        "certificate_path".to_owned(),
        serde_json::Value::String(cert_path.to_string_lossy().into_owned()),
    );
    obj.insert(
        "key_path".to_owned(),
        serde_json::Value::String(key_path.to_string_lossy().into_owned()),
    );
    obj.insert("allow_insecure".to_owned(), serde_json::Value::Bool(true));
    req.tls_json = serde_json::to_string(&tls).unwrap_or_else(|_| req.tls_json.clone());
    Ok(())
}

pub async fn delete_inbound(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let placement = state.config_lock.lock().await;
    authorize_placement(&state, &auth, Some(id), "{}").await?;
    if !state.db.delete_inbound(id).await? {
        return Err(ApiError::NotFound("inbound not found".to_owned()));
    }
    drop(placement);
    auto_sync_zurvan(&state, Some(auth.admin.id), "Inbound deleted").await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_outbounds(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<OutboundRecord>>, ApiError> {
    let _ = state.db.ensure_local_node().await?;
    let mut items = state.db.list_outbounds().await?;
    if auth.admin.role < AdminRole::Admin {
        for item in &mut items {
            "{}".clone_into(&mut item.settings_json);
        }
    }
    Ok(Json(items))
}

pub async fn create_outbound(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<UpsertOutboundRequest>,
) -> Result<(StatusCode, Json<OutboundRecord>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.tag.trim().is_empty() {
        return Err(ApiError::BadRequest("outbound tag is required".to_owned()));
    }
    serde_json::from_str::<serde_json::Value>(&req.settings_json)
        .map_err(|_| ApiError::BadRequest("settings_json must be valid JSON".to_owned()))?;
    let node_id = state.db.ensure_local_node().await?;
    let created = state.db.create_outbound(node_id, &req).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn update_outbound(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(req): Json<UpsertOutboundRequest>,
) -> Result<Json<OutboundRecord>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.tag.trim().is_empty() {
        return Err(ApiError::BadRequest("outbound tag is required".to_owned()));
    }
    serde_json::from_str::<serde_json::Value>(&req.settings_json)
        .map_err(|_| ApiError::BadRequest("settings_json must be valid JSON".to_owned()))?;
    let updated = state
        .db
        .update_outbound(id, &req)
        .await?
        .ok_or_else(|| ApiError::NotFound("outbound not found".to_owned()))?;
    Ok(Json(updated))
}

pub async fn delete_outbound(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if !state.db.delete_outbound(id).await? {
        return Err(ApiError::NotFound("outbound not found".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_certificates(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<Vec<CertificateView>>, ApiError> {
    let items = state.db.list_certificates().await?;
    Ok(Json(items))
}

pub async fn create_certificate(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateCertificateRequest>,
) -> Result<(StatusCode, Json<CertificateView>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let domain = req.domain.trim();
    if domain.is_empty() {
        return Err(ApiError::BadRequest("domain is required".to_owned()));
    }

    let (cert_pem, key_pem, expires_at) = if req.provider == "self_signed" {
        let certified = rcgen::generate_simple_self_signed(vec![domain.to_owned()])
            .map_err(|e| ApiError::Internal(format!("rcgen failed: {e}")))?;
        (
            certified.cert.pem(),
            certified.key_pair.serialize_pem(),
            Utc::now() + Duration::days(365),
        )
    } else {
        let cert = req
            .cert_pem
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                ApiError::BadRequest("cert_pem is required for custom/ACME import".to_owned())
            })?;
        let key = req
            .key_pem
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                ApiError::BadRequest("key_pem is required for custom/ACME import".to_owned())
            })?;
        (
            cert.to_owned(),
            key.to_owned(),
            Utc::now() + Duration::days(90),
        )
    };

    let cert_enc = state
        .vault
        .encrypt(&cert_pem)
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let key_enc = state
        .vault
        .encrypt(&key_pem)
        .map_err(|e| ApiError::Internal(e.to_string()))?;

    let created = state
        .db
        .create_certificate(
            domain,
            &req.provider,
            &cert_enc,
            &key_enc,
            expires_at,
            req.auto_renew,
        )
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_certificate(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if !state.db.delete_certificate(id).await? {
        return Err(ApiError::NotFound("certificate not found".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_rule_sets(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<Vec<RuleSetRecord>>, ApiError> {
    let items = state.db.list_rule_sets().await?;
    Ok(Json(items))
}

pub async fn create_rule_set(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateRuleSetRequest>,
) -> Result<(StatusCode, Json<RuleSetRecord>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let tag = req.tag.trim();
    if tag.is_empty() {
        return Err(ApiError::BadRequest("rule-set tag is required".to_owned()));
    }

    let safe_tag: String = tag
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let dir = std::env::temp_dir().join("didvan-rulesets");
    let _ = tokio::fs::create_dir_all(&dir).await;
    let output_path = dir.join(format!("{safe_tag}.zrs"));
    let mut rule_count = 0_i64;

    if let Some(raw) = req.raw_rules.as_deref().filter(|s| !s.trim().is_empty()) {
        rule_count = i64::try_from(raw.lines().map(str::trim).filter(|l| !l.is_empty()).count())
            .unwrap_or(0);
        let input_path = dir.join(format!("{safe_tag}.txt"));
        tokio::fs::write(&input_path, raw)
            .await
            .map_err(|e| ApiError::Internal(format!("failed to write rule-set input: {e}")))?;
        let in_str = input_path.to_string_lossy().into_owned();
        let out_str = output_path.to_string_lossy().into_owned();
        let _ = state.zurvan.cli.compile_rules(&in_str, &out_str).await;
    }

    let created = state
        .db
        .create_rule_set(
            tag,
            &req.source_type,
            req.source_url.as_deref(),
            &output_path.to_string_lossy(),
            &req.format,
            rule_count,
        )
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_rule_set(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if !state.db.delete_rule_set(id).await? {
        return Err(ApiError::NotFound("rule-set not found".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_routing_rules(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<Vec<RoutingRuleRecord>>, ApiError> {
    let items = state.db.list_routing_rules().await?;
    Ok(Json(items))
}

pub async fn create_routing_rule(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<UpsertRoutingRuleRequest>,
) -> Result<(StatusCode, Json<RoutingRuleRecord>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.name.trim().is_empty() || req.outbound_tag.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "name and outbound_tag are required".to_owned(),
        ));
    }
    serde_json::from_str::<serde_json::Value>(&req.match_json)
        .map_err(|_| ApiError::BadRequest("match_json must be valid JSON".to_owned()))?;
    let node_id = state.db.ensure_local_node().await?;
    let created = state.db.create_routing_rule(node_id, &req).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn update_routing_rule(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(req): Json<UpsertRoutingRuleRequest>,
) -> Result<Json<RoutingRuleRecord>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.name.trim().is_empty() || req.outbound_tag.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "name and outbound_tag are required".to_owned(),
        ));
    }
    serde_json::from_str::<serde_json::Value>(&req.match_json)
        .map_err(|_| ApiError::BadRequest("match_json must be valid JSON".to_owned()))?;
    let updated = state
        .db
        .update_routing_rule(id, &req)
        .await?
        .ok_or_else(|| ApiError::NotFound("routing rule not found".to_owned()))?;
    Ok(Json(updated))
}

pub async fn delete_routing_rule(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if !state.db.delete_routing_rule(id).await? {
        return Err(ApiError::NotFound("routing rule not found".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_dns_config(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<SplitDnsConfig>, ApiError> {
    let cfg = match state.db.get_setting(DNS_SETTINGS_KEY).await? {
        Some(raw) => {
            serde_json::from_str::<SplitDnsConfig>(&raw).unwrap_or_else(|_| default_split_dns())
        }
        None => default_split_dns(),
    };
    Ok(Json(cfg))
}

pub async fn update_dns_config(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(cfg): Json<SplitDnsConfig>,
) -> Result<Json<SplitDnsConfig>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let raw = serde_json::to_string(&cfg).map_err(|e| ApiError::Internal(e.to_string()))?;
    state.db.set_setting(DNS_SETTINGS_KEY, &raw).await?;
    Ok(Json(cfg))
}

pub async fn synthesize_config(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<GeneratedConfigResponse>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let inbounds = state.db.list_inbounds().await?;
    let outbounds = state.db.list_outbounds().await?;
    let rules = state.db.list_routing_rules().await?;
    let config_toml = synthesize_current_config(&state).await?;
    Ok(Json(GeneratedConfigResponse {
        config_toml,
        inbound_count: inbounds.iter().filter(|i| i.is_enabled).count(),
        outbound_count: outbounds.len(),
        rule_count: rules.iter().filter(|r| r.is_enabled).count(),
    }))
}

pub async fn get_revision_detail(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<i64>,
) -> Result<Json<ConfigRevisionDetail>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let rev = state
        .db
        .get_config_revision(id)
        .await?
        .ok_or_else(|| ApiError::NotFound("config revision not found".to_owned()))?;
    Ok(Json(rev))
}

pub async fn convert_legacy_config(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<ConvertConfigRequest>,
) -> Result<Json<CliCommandOutput>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.raw_config.trim().is_empty() {
        return Err(ApiError::BadRequest("raw_config is empty".to_owned()));
    }
    let ext = match req.source_format.as_str() {
        "yaml" | "clash" => "yaml",
        _ => "json",
    };
    let dir = tempfile::tempdir().map_err(|e| ApiError::Internal(e.to_string()))?;
    let in_path = dir.path().join(format!("import.{ext}"));
    let out_path = dir.path().join("converted.toml");
    tokio::fs::write(&in_path, &req.raw_config)
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?;

    let mut out = state
        .zurvan
        .cli
        .convert_config(&in_path.to_string_lossy(), &out_path.to_string_lossy())
        .await?;

    if out.success
        && let Ok(converted) = tokio::fs::read_to_string(&out_path).await
    {
        out.stdout = converted;
    }
    Ok(Json(out))
}

pub async fn list_inbound_groups(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<InboundGroupRecord>>, ApiError> {
    let mut items = state.db.list_inbound_groups().await?;
    if auth.admin.role < AdminRole::Admin {
        for item in &mut items {
            item.user_ids.clear();
            item.user_count = 0;
            item.traffic_used_bytes = 0;
        }
    }
    Ok(Json(items))
}

pub async fn create_inbound_group(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<UpsertInboundGroupRequest>,
) -> Result<(StatusCode, Json<InboundGroupRecord>), ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::BadRequest("group name is required".to_owned()));
    }
    let mut created = state.db.create_inbound_group(&req).await?;
    if let Some(ref user_ids) = req.user_ids
        && !user_ids.is_empty()
    {
        let affected = state.db.replace_group_users(created.id, user_ids).await?;
        for uid in &affected {
            if let Ok(cred_enc) = state.vault.encrypt(&uid.to_string()) {
                let _ = state
                    .db
                    .sync_user_group_inbounds(*uid, &cred_enc, &created.inbound_ids, &[])
                    .await;
            }
        }
        auto_sync_zurvan(
            &state,
            Some(auth.admin.id),
            &format!("group created: {}", created.name),
        )
        .await?;
        if let Some(fresh) = state
            .db
            .list_inbound_groups()
            .await?
            .into_iter()
            .find(|g| g.id == created.id)
        {
            created = fresh;
        }
    }
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn update_inbound_group(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(req): Json<UpsertInboundGroupRequest>,
) -> Result<Json<InboundGroupRecord>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::BadRequest("group name is required".to_owned()));
    }
    let prev_groups = state.db.list_inbound_groups().await?;
    let prev = prev_groups
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| ApiError::NotFound("inbound group not found".to_owned()))?;

    let mut updated = state
        .db
        .update_inbound_group(id, &req)
        .await?
        .ok_or_else(|| ApiError::NotFound("inbound group not found".to_owned()))?;

    let added_inbounds: Vec<Uuid> = updated
        .inbound_ids
        .iter()
        .copied()
        .filter(|ib| !prev.inbound_ids.contains(ib))
        .collect();
    let removed_inbounds: Vec<Uuid> = prev
        .inbound_ids
        .iter()
        .copied()
        .filter(|ib| !updated.inbound_ids.contains(ib))
        .collect();

    let (affected_users, current_users) = if let Some(ref next_users) = req.user_ids {
        let affected = state.db.replace_group_users(id, next_users).await?;
        let current = state.db.list_group_user_ids(id).await?;
        (affected, current)
    } else {
        (prev.user_ids.clone(), prev.user_ids.clone())
    };

    for uid in &affected_users {
        let was_member = prev.user_ids.contains(uid);
        let is_member = current_users.contains(uid);
        let (to_add, to_remove): (&[Uuid], &[Uuid]) = match (was_member, is_member) {
            (false, true) => (&updated.inbound_ids, &[]),
            (true, false) => (&[], &prev.inbound_ids),
            (true, true) => (&added_inbounds, &removed_inbounds),
            (false, false) => continue,
        };
        if to_add.is_empty() && to_remove.is_empty() {
            continue;
        }
        if let Ok(cred_enc) = state.vault.encrypt(&uid.to_string()) {
            let _ = state
                .db
                .sync_user_group_inbounds(*uid, &cred_enc, to_add, to_remove)
                .await;
        }
    }

    if !affected_users.is_empty() {
        auto_sync_zurvan(
            &state,
            Some(auth.admin.id),
            &format!("group updated: {}", updated.name),
        )
        .await?;
    }

    if let Some(fresh) = state
        .db
        .list_inbound_groups()
        .await?
        .into_iter()
        .find(|g| g.id == id)
    {
        updated = fresh;
    }
    Ok(Json(updated))
}

pub async fn set_inbound_group_users(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(req): Json<SetGroupUsersRequest>,
) -> Result<Json<InboundGroupRecord>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let groups = state.db.list_inbound_groups().await?;
    let prev = groups
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| ApiError::NotFound("inbound group not found".to_owned()))?;

    let affected = state.db.replace_group_users(id, &req.user_ids).await?;
    let current = state.db.list_group_user_ids(id).await?;

    for uid in &affected {
        let was_member = prev.user_ids.contains(uid);
        let is_member = current.contains(uid);
        if was_member == is_member {
            continue;
        }
        let (to_add, to_remove): (&[Uuid], &[Uuid]) = if is_member {
            (&prev.inbound_ids, &[])
        } else {
            (&[], &prev.inbound_ids)
        };
        if let Ok(cred_enc) = state.vault.encrypt(&uid.to_string()) {
            let _ = state
                .db
                .sync_user_group_inbounds(*uid, &cred_enc, to_add, to_remove)
                .await;
        }
    }

    auto_sync_zurvan(
        &state,
        Some(auth.admin.id),
        &format!("group clients updated: {}", prev.name),
    )
    .await?;
    let fresh = state
        .db
        .list_inbound_groups()
        .await?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| ApiError::NotFound("inbound group not found".to_owned()))?;
    Ok(Json(fresh))
}

pub async fn delete_inbound_group(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let groups = state.db.list_inbound_groups().await?;
    let prev = groups
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| ApiError::NotFound("inbound group not found".to_owned()))?;
    if !state.db.delete_inbound_group(id).await? {
        return Err(ApiError::NotFound("inbound group not found".to_owned()));
    }
    for uid in &prev.user_ids {
        if let Ok(cred_enc) = state.vault.encrypt(&uid.to_string()) {
            let _ = state
                .db
                .sync_user_group_inbounds(*uid, &cred_enc, &[], &prev.inbound_ids)
                .await;
        }
    }
    if !prev.user_ids.is_empty() {
        auto_sync_zurvan(
            &state,
            Some(auth.admin.id),
            &format!("group deleted: {}", prev.name),
        )
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod worker_tests {
    use super::*;

    #[test]
    fn restrict_worker_ingress() {
        let host = "edge.example.invalid";
        let tr = serde_json::json!({"type": "worker-ws", "path": "/service", "host": host});
        let mut req = UpsertInboundRequest {
            protocol: "vless".into(),
            share_address_strategy: "custom".into(),
            share_host_override: Some(host.into()),
            port: 443,
            allow_all_users: false,
            tls_json: serde_json::json!({"security": "tls", "enabled": true, "server_name":host})
                .to_string(),
            transport_json: tr.to_string(),
            ..Default::default()
        };
        assert!(validate_worker(&req, &tr).is_ok());
        req.settings_json = r#"{"uuid":"unscoped"}"#.to_owned();
        assert!(validate_worker(&req, &tr).is_err());
        req.settings_json = "{}".to_owned();
        req.allow_all_users = true;
        assert!(validate_worker(&req, &tr).is_err());
        req.allow_all_users = false;
        req.port = 80;
        assert!(validate_worker(&req, &tr).is_err());
        req.port = 443;
        for (field, value) in [
            ("path", serde_json::json!("/s?a=1")),
            ("host", serde_json::json!("different.example.invalid")),
            ("max_early_data", serde_json::json!(512)),
        ] {
            let mut changed = tr.clone();
            changed[field] = value;
            assert!(validate_worker(&req, &changed).is_err());
        }
        req.tls_json = "{}".to_owned();
        assert!(validate_worker(&req, &tr).is_err());
        for invalid in [
            "localhost",
            "127.0.0.1",
            "localhost.",
            "edge..test",
            "user@example.test",
        ] {
            assert!(!worker_host(invalid));
        }
    }
}
