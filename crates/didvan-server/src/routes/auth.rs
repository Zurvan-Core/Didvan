use axum::Json;
use axum::extract::{ConnectInfo, Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum_extra::extract::CookieJar;
use axum_extra::extract::cookie::{Cookie, SameSite};
use chrono::{Duration, Utc};
use didvan_shared::{
    AdminRole, AdminView, AlertSeverity, ApiKeyLoginRequest, AuditLogEntry, AuthStatusResponse,
    CreateAdminRequest, LoginRequest, LoginResponse, SetupRequest, TotpEnrollResponse,
    TotpVerifyRequest,
};
use serde::Deserialize;
use std::net::SocketAddr;
use uuid::Uuid;

use crate::auth::{
    API_KEY_HEADER_NAME, AuthContext, SESSION_COOKIE_NAME, password, resolve_auth_from_api_key,
    resolve_auth_from_token, totp,
};
use crate::error::ApiError;
use crate::state::AppState;

const SESSION_TTL_HOURS: i64 = 24;

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub limit: Option<i64>,
}

pub(crate) fn client_ip_addr(
    headers: &HeaderMap,
    addr: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> std::net::IpAddr {
    let peer_ip = addr.map(|Extension(ConnectInfo(s))| s.ip());
    if peer_ip.is_none_or(|ip| ip.is_loopback())
        && let Some(forwarded) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
        && let Some(first) = forwarded.split(',').next()
        && let Ok(parsed) = first.trim().parse::<std::net::IpAddr>()
    {
        return parsed.to_canonical();
    }
    peer_ip.map_or_else(
        || std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        |ip| ip.to_canonical(),
    )
}

fn client_ip(headers: &HeaderMap, addr: Option<Extension<ConnectInfo<SocketAddr>>>) -> String {
    client_ip_addr(headers, addr).to_string()
}

fn alert_failed_login(state: &AppState, ip: &str, method: &str) {
    let attempts = state.login_limiter.attempt_count(ip);
    if attempts >= 3 {
        crate::accounting::publish_alert_with_cooldown(
            &state.events,
            &format!("admin_login_failed:{ip}"),
            std::time::Duration::from_secs(600),
            AlertSeverity::Critical,
            "Repeated Failed Admin Logins",
            format!("{attempts} failed admin {method} attempts detected from {ip}"),
        );
    }
}

fn user_agent(headers: &HeaderMap) -> String {
    headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .to_owned()
}

fn build_session_cookie(token: String, secure: bool) -> Cookie<'static> {
    let mut cookie = Cookie::new(SESSION_COOKIE_NAME, token);
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Strict);
    cookie.set_path("/");
    cookie.set_secure(secure);
    cookie
}

fn build_clear_cookie(secure: bool) -> Cookie<'static> {
    let mut cookie = Cookie::new(SESSION_COOKIE_NAME, "");
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Strict);
    cookie.set_path("/");
    cookie.set_secure(secure);
    cookie.make_removal();
    cookie
}

pub async fn auth_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Result<Json<AuthStatusResponse>, ApiError> {
    let count = state.db.count_admins().await?;
    let initialized = count > 0;

    let mut admin = None;
    let mut csrf_token = None;
    let header_token = headers
        .get(API_KEY_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.strip_prefix("Bearer "))
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });

    if let Some(raw) = header_token
        && let Some(ctx) = resolve_auth_from_token(&state, raw).await?
    {
        admin = Some(AdminView::from(&ctx.admin));
        csrf_token = if ctx.csrf_token.is_empty() {
            None
        } else {
            Some(ctx.csrf_token)
        };
    } else if let Some(cookie) = jar.get(SESSION_COOKIE_NAME)
        && let Some(ctx) = resolve_auth_from_token(&state, cookie.value()).await?
    {
        admin = Some(AdminView::from(&ctx.admin));
        csrf_token = Some(ctx.csrf_token);
    }

    Ok(Json(AuthStatusResponse {
        initialized,
        authenticated: admin.is_some(),
        admin,
        csrf_token,
        panel_path: state.panel_path.clone(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    }))
}

pub async fn my_permissions(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<serde_json::Value>, ApiError> {
    let permissions = auth.effective_permissions(&state).await?;
    Ok(Json(serde_json::json!({
        "is_super_admin": auth.admin.role == AdminRole::SuperAdmin,
        "role": auth.admin.role.as_str(),
        "permissions": permissions,
    })))
}

pub async fn setup_super_admin(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<SetupRequest>,
) -> Result<(CookieJar, Json<LoginResponse>), ApiError> {
    let existing = state.db.count_admins().await?;
    if existing > 0 {
        return Err(ApiError::Conflict(
            "panel is already initialized".to_owned(),
        ));
    }
    let username = req.username.trim();
    if username.len() < 3 || username.len() > 48 {
        return Err(ApiError::BadRequest(
            "username must be between 3 and 48 characters".to_owned(),
        ));
    }

    let hash = password::hash_password(&req.password)?;
    let admin = state
        .db
        .create_admin(username, &hash, AdminRole::SuperAdmin)
        .await?;

    let raw_token = password::generate_token();
    let token_hash = password::sha256_hex(&raw_token);
    let csrf_token = password::generate_token();
    let ip = client_ip(&headers, peer);
    let ua = user_agent(&headers);
    let expires_at = Utc::now() + Duration::hours(SESSION_TTL_HOURS);

    state
        .db
        .create_session(admin.id, &token_hash, &csrf_token, &ip, &ua, expires_at)
        .await?;
    state.db.touch_admin_login(admin.id).await?;
    state
        .db
        .insert_audit_log(
            Some(admin.id),
            Some(&admin.username),
            "auth.setup",
            "admin",
            Some(&admin.id.to_string()),
            &ip,
            "{}",
        )
        .await?;

    state.events.publish_alert(
        AlertSeverity::Info,
        "Panel Initialized",
        format!("SuperAdmin '{}' completed initial setup", admin.username),
    );

    let jar = jar.add(build_session_cookie(raw_token, state.secure_cookies));
    Ok((
        jar,
        Json(LoginResponse {
            admin: AdminView::from(&admin),
            csrf_token,
            requires_totp: false,
        }),
    ))
}

pub async fn login(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<LoginRequest>,
) -> Result<(CookieJar, Json<LoginResponse>), ApiError> {
    let ip = client_ip(&headers, peer);
    if !state.login_limiter.check_and_record(&ip) {
        alert_failed_login(&state, &ip, "password login");
        return Err(ApiError::TooManyRequests(
            "too many failed login attempts; try again later".to_owned(),
        ));
    }

    let Some(admin) = state.db.get_admin_by_username(req.username.trim()).await? else {
        alert_failed_login(&state, &ip, "password login");
        return Err(ApiError::Unauthorized("invalid credentials".to_owned()));
    };
    if !admin.is_active || !password::verify_password(&req.password, &admin.password_hash) {
        let _ = state
            .db
            .insert_audit_log(
                Some(admin.id),
                Some(&admin.username),
                "auth.login_failed",
                "admin",
                Some(&admin.id.to_string()),
                &ip,
                "{}",
            )
            .await;
        alert_failed_login(&state, &ip, "password login");
        return Err(ApiError::Unauthorized("invalid credentials".to_owned()));
    }

    if admin.totp_enabled {
        let Some(code) = req.totp_code.as_deref() else {
            return Err(ApiError::Unauthorized("totp_required".to_owned()));
        };
        let secret_enc = admin
            .totp_secret_enc
            .as_deref()
            .ok_or_else(|| ApiError::Internal("totp secret missing".to_owned()))?;
        let secret = state
            .vault
            .decrypt(secret_enc)
            .map_err(|e| ApiError::Internal(e.to_string()))?;

        let mut verified = totp::verify_totp(&secret, code);
        if !verified
            && let Some(rec_enc) = admin.recovery_codes_enc.as_deref()
            && let Ok(rec_json) = state.vault.decrypt(rec_enc)
            && let Ok(codes) = serde_json::from_str::<Vec<String>>(&rec_json)
        {
            verified = codes.iter().any(|c| c.eq_ignore_ascii_case(code.trim()));
        }
        if !verified {
            alert_failed_login(&state, &ip, "2FA login");
            return Err(ApiError::Unauthorized("invalid 2FA code".to_owned()));
        }
    }

    state.login_limiter.reset(&ip);
    let raw_token = password::generate_token();
    let token_hash = password::sha256_hex(&raw_token);
    let csrf_token = password::generate_token();
    let ua = user_agent(&headers);
    let expires_at = Utc::now() + Duration::hours(SESSION_TTL_HOURS);

    state
        .db
        .create_session(admin.id, &token_hash, &csrf_token, &ip, &ua, expires_at)
        .await?;
    state.db.touch_admin_login(admin.id).await?;
    state
        .db
        .insert_audit_log(
            Some(admin.id),
            Some(&admin.username),
            "auth.login",
            "admin",
            Some(&admin.id.to_string()),
            &ip,
            "{}",
        )
        .await?;

    let jar = jar.add(build_session_cookie(raw_token, state.secure_cookies));
    Ok((
        jar,
        Json(LoginResponse {
            admin: AdminView::from(&admin),
            csrf_token,
            requires_totp: false,
        }),
    ))
}

pub async fn login_with_api_key(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<ApiKeyLoginRequest>,
) -> Result<(CookieJar, Json<LoginResponse>), ApiError> {
    let ip = client_ip(&headers, peer);
    if !state.login_limiter.check_and_record(&ip) {
        alert_failed_login(&state, &ip, "API key login");
        return Err(ApiError::TooManyRequests(
            "too many failed login attempts; try again later".to_owned(),
        ));
    }

    let raw_key = req.api_key.trim();
    if raw_key.is_empty() {
        alert_failed_login(&state, &ip, "API key login");
        return Err(ApiError::Unauthorized("invalid API key".to_owned()));
    }

    let Some(ctx) = resolve_auth_from_api_key(&state, raw_key).await? else {
        alert_failed_login(&state, &ip, "API key login");
        return Err(ApiError::Unauthorized("invalid API key".to_owned()));
    };

    if ctx.scope.as_deref() != Some("full_admin") || ctx.edge.is_some() {
        alert_failed_login(&state, &ip, "API key login");
        return Err(ApiError::Forbidden(
            "scoped keys cannot start panel sessions".into(),
        ));
    }
    let Some(owner) = state.db.get_admin_by_id(ctx.admin.id).await? else {
        return Err(ApiError::Unauthorized(
            "API key owner account not found".to_owned(),
        ));
    };

    state.login_limiter.reset(&ip);
    let raw_token = password::generate_token();
    let token_hash = password::sha256_hex(&raw_token);
    let csrf_token = password::generate_token();
    let ua = user_agent(&headers);
    let expires_at = Utc::now() + Duration::hours(SESSION_TTL_HOURS);

    state
        .db
        .create_session(owner.id, &token_hash, &csrf_token, &ip, &ua, expires_at)
        .await?;
    state.db.touch_admin_login(owner.id).await?;
    state
        .db
        .insert_audit_log(
            Some(owner.id),
            Some(&owner.username),
            "auth.api_key_login",
            "admin",
            Some(&owner.id.to_string()),
            &ip,
            "{}",
        )
        .await?;

    let jar = jar.add(build_session_cookie(raw_token, state.secure_cookies));
    Ok((
        jar,
        Json(LoginResponse {
            admin: AdminView::from(&ctx.admin),
            csrf_token,
            requires_totp: false,
        }),
    ))
}

pub async fn logout(
    State(state): State<AppState>,
    auth: AuthContext,
    jar: CookieJar,
) -> Result<(CookieJar, StatusCode), ApiError> {
    state
        .db
        .delete_session_by_token_hash(&auth.token_hash)
        .await?;
    let jar = jar.add(build_clear_cookie(state.secure_cookies));
    Ok((jar, StatusCode::NO_CONTENT))
}

pub async fn me(auth: AuthContext) -> Json<AdminView> {
    Json(AdminView::from(&auth.admin))
}

pub async fn totp_enroll(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<TotpEnrollResponse>, ApiError> {
    let secret = totp::generate_secret_base32();
    let recovery_codes = totp::generate_recovery_codes(8);
    let secret_enc = state
        .vault
        .encrypt(&secret)
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let recovery_json =
        serde_json::to_string(&recovery_codes).map_err(|e| ApiError::Internal(e.to_string()))?;
    let recovery_enc = state
        .vault
        .encrypt(&recovery_json)
        .map_err(|e| ApiError::Internal(e.to_string()))?;

    state
        .db
        .set_admin_totp_pending(auth.admin.id, &secret_enc, &recovery_enc)
        .await?;

    let otpauth_uri = totp::build_otpauth_uri("Didvan", &auth.admin.username, &secret);
    Ok(Json(TotpEnrollResponse {
        secret_base32: secret,
        otpauth_uri,
        recovery_codes,
    }))
}

pub async fn totp_verify(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(req): Json<TotpVerifyRequest>,
) -> Result<StatusCode, ApiError> {
    let secret_enc = auth
        .admin
        .totp_secret_enc
        .as_deref()
        .ok_or_else(|| ApiError::BadRequest("no pending TOTP enrollment".to_owned()))?;
    let secret = state
        .vault
        .decrypt(secret_enc)
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    if !totp::verify_totp(&secret, &req.code) {
        return Err(ApiError::BadRequest("invalid verification code".to_owned()));
    }
    state.db.enable_admin_totp(auth.admin.id).await?;
    let ip = client_ip(&headers, peer);
    state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            "auth.totp_enabled",
            "admin",
            Some(&auth.admin.id.to_string()),
            &ip,
            "{}",
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn totp_disable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    auth: AuthContext,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    state.db.disable_admin_totp(auth.admin.id).await?;
    let ip = client_ip(&headers, peer);
    state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            "auth.totp_disabled",
            "admin",
            Some(&auth.admin.id.to_string()),
            &ip,
            "{}",
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_admins(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<AdminView>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let admins = state.db.list_admins().await?;
    Ok(Json(admins.iter().map(AdminView::from).collect()))
}

pub async fn create_admin(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(req): Json<CreateAdminRequest>,
) -> Result<(StatusCode, Json<AdminView>), ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let username = req.username.trim();
    if username.len() < 3 || username.len() > 48 {
        return Err(ApiError::BadRequest(
            "username must be between 3 and 48 characters".to_owned(),
        ));
    }
    let hash = password::hash_password(&req.password)?;
    let created = state.db.create_admin(username, &hash, req.role).await?;
    let ip = client_ip(&headers, peer);
    state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            "admin.create",
            "admin",
            Some(&created.id.to_string()),
            &ip,
            &format!("{{\"role\":\"{}\"}}", created.role.as_str()),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(AdminView::from(&created))))
}

pub async fn delete_admin(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    auth: AuthContext,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if auth.admin.id == id {
        return Err(ApiError::BadRequest(
            "cannot delete your own account".to_owned(),
        ));
    }
    let deleted = state.db.delete_admin(id).await?;
    if !deleted {
        return Err(ApiError::NotFound("admin not found".to_owned()));
    }
    let ip = client_ip(&headers, peer);
    state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            "admin.delete",
            "admin",
            Some(&id.to_string()),
            &ip,
            "{}",
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_audit_logs(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<AuditQuery>,
) -> Result<Json<Vec<AuditLogEntry>>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let logs = state.db.list_audit_logs(limit).await?;
    Ok(Json(logs))
}

pub async fn list_passkeys(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<didvan_shared::PasskeyCredentialView>>, ApiError> {
    let items = state.db.list_passkeys(auth.admin.id).await?;
    Ok(Json(items))
}

pub async fn create_passkey(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<didvan_shared::CreatePasskeyRequest>,
) -> Result<(StatusCode, Json<didvan_shared::PasskeyCredentialView>), ApiError> {
    use base64::Engine;
    let cred_id = req.credential_id.trim();
    let label = req.label.trim();
    if cred_id.is_empty() || label.is_empty() {
        return Err(ApiError::BadRequest(
            "credential_id and label are required".to_owned(),
        ));
    }
    let pk_bytes = base64::engine::general_purpose::STANDARD
        .decode(req.public_key_b64.trim())
        .map_err(|_| ApiError::BadRequest("invalid base64 public_key_b64".to_owned()))?;
    let created = state
        .db
        .create_passkey(auth.admin.id, cred_id, &pk_bytes, label)
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_passkey(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    if !state.db.delete_passkey(auth.admin.id, id).await? {
        return Err(ApiError::NotFound("passkey not found".to_owned()));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Serialize)]
pub struct PasskeyRegisterStartResponse {
    pub challenge: String,
    pub user_id: String,
    pub username: String,
    pub exclude_credentials: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct PasskeyRegisterFinishRequest {
    pub label: String,
    pub credential_id: String,
    pub client_data_json_b64: String,
    pub public_key_spki_b64: String,
}

#[derive(Debug, Deserialize)]
pub struct PasskeyLoginStartRequest {
    pub username: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct PasskeyLoginStartResponse {
    pub challenge: String,
    pub allow_credentials: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct PasskeyLoginFinishRequest {
    pub credential_id: String,
    pub client_data_json_b64: String,
    pub authenticator_data_b64: String,
    pub signature_b64: String,
}

fn decode_b64_flex(raw: &str) -> Result<Vec<u8>, ApiError> {
    use base64::Engine;
    let trimmed = raw.trim();
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(trimmed)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(trimmed))
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(trimmed))
        .or_else(|_| base64::engine::general_purpose::STANDARD.decode(trimmed))
        .map_err(|_| ApiError::BadRequest("invalid base64 payload".to_owned()))
}

fn verify_passkey_signature(
    spki_der: &[u8],
    auth_data: &[u8],
    client_data_json: &[u8],
    signature: &[u8],
) -> Result<(), ApiError> {
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1, ED25519, UnparsedPublicKey};
    use sha2::{Digest, Sha256};

    let client_hash = Sha256::digest(client_data_json);
    let mut signed_data = Vec::with_capacity(auth_data.len() + client_hash.len());
    signed_data.extend_from_slice(auth_data);
    signed_data.extend_from_slice(&client_hash);

    if spki_der.len() == 91 && spki_der[26] == 0x04 {
        let key = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, &spki_der[26..]);
        key.verify(&signed_data, signature).map_err(|_| {
            ApiError::Unauthorized("passkey ES256 signature verification failed".to_owned())
        })
    } else if spki_der.len() == 44 {
        let key = UnparsedPublicKey::new(&ED25519, &spki_der[12..]);
        key.verify(&signed_data, signature).map_err(|_| {
            ApiError::Unauthorized("passkey Ed25519 signature verification failed".to_owned())
        })
    } else if spki_der.len() == 65 && spki_der[0] == 0x04 {
        let key = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, spki_der);
        key.verify(&signed_data, signature).map_err(|_| {
            ApiError::Unauthorized("passkey ES256 signature verification failed".to_owned())
        })
    } else {
        Err(ApiError::BadRequest(
            "unsupported passkey public key format (expected P-256 ES256 or Ed25519 SPKI)"
                .to_owned(),
        ))
    }
}

pub async fn passkey_register_start(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<PasskeyRegisterStartResponse>, ApiError> {
    let challenge = password::generate_token();
    state.passkey_challenges.insert(
        challenge.clone(),
        (Some(auth.admin.id), std::time::Instant::now()),
    );
    let exclude_credentials = state
        .db
        .list_passkey_credential_ids(Some(auth.admin.id))
        .await?;
    Ok(Json(PasskeyRegisterStartResponse {
        challenge,
        user_id: auth.admin.id.to_string(),
        username: auth.admin.username,
        exclude_credentials,
    }))
}

pub async fn passkey_register_finish(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(req): Json<PasskeyRegisterFinishRequest>,
) -> Result<(StatusCode, Json<didvan_shared::PasskeyCredentialView>), ApiError> {
    let client_data_bytes = decode_b64_flex(&req.client_data_json_b64)?;
    let client_data: serde_json::Value = serde_json::from_slice(&client_data_bytes)
        .map_err(|_| ApiError::BadRequest("invalid clientDataJSON".to_owned()))?;
    if client_data.get("type").and_then(serde_json::Value::as_str) != Some("webauthn.create") {
        return Err(ApiError::BadRequest(
            "unexpected WebAuthn ceremony type".to_owned(),
        ));
    }
    let challenge = client_data
        .get("challenge")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ApiError::BadRequest("missing challenge in clientDataJSON".to_owned()))?;
    let Some((_, (expected_admin, created_at))) = state.passkey_challenges.remove(challenge) else {
        return Err(ApiError::BadRequest(
            "invalid or expired passkey challenge".to_owned(),
        ));
    };
    if expected_admin != Some(auth.admin.id)
        || created_at.elapsed() > std::time::Duration::from_secs(300)
    {
        return Err(ApiError::BadRequest("passkey challenge expired".to_owned()));
    }
    let pk_bytes = decode_b64_flex(&req.public_key_spki_b64)?;
    let label = if req.label.trim().is_empty() {
        "Security Key"
    } else {
        req.label.trim()
    };
    let created = state
        .db
        .create_passkey(auth.admin.id, req.credential_id.trim(), &pk_bytes, label)
        .await?;
    let ip = client_ip(&headers, peer);
    let _ = state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            "auth.passkey_registered",
            "admin",
            Some(&created.id.to_string()),
            &ip,
            &format!("{{\"label\":\"{}\"}}", label.replace('"', "")),
        )
        .await;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn passkey_login_start(
    State(state): State<AppState>,
    Json(req): Json<PasskeyLoginStartRequest>,
) -> Result<Json<PasskeyLoginStartResponse>, ApiError> {
    let admin_id = if let Some(username) = req
        .username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        state
            .db
            .get_admin_by_username(username)
            .await?
            .map(|a| a.id)
    } else {
        None
    };
    let allow_credentials = state.db.list_passkey_credential_ids(admin_id).await?;
    let challenge = password::generate_token();
    state
        .passkey_challenges
        .insert(challenge.clone(), (admin_id, std::time::Instant::now()));
    Ok(Json(PasskeyLoginStartResponse {
        challenge,
        allow_credentials,
    }))
}

pub async fn passkey_login_finish(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    jar: CookieJar,
    headers: HeaderMap,
    Json(req): Json<PasskeyLoginFinishRequest>,
) -> Result<(CookieJar, Json<LoginResponse>), ApiError> {
    let ip = client_ip(&headers, peer);
    if !state.login_limiter.check_and_record(&ip) {
        alert_failed_login(&state, &ip, "passkey login");
        return Err(ApiError::TooManyRequests(
            "too many failed login attempts; try again later".to_owned(),
        ));
    }

    let client_data_bytes = decode_b64_flex(&req.client_data_json_b64)?;
    let auth_data_bytes = decode_b64_flex(&req.authenticator_data_b64)?;
    let sig_bytes = decode_b64_flex(&req.signature_b64)?;

    let client_data: serde_json::Value = serde_json::from_slice(&client_data_bytes)
        .map_err(|_| ApiError::BadRequest("invalid clientDataJSON".to_owned()))?;
    if client_data.get("type").and_then(serde_json::Value::as_str) != Some("webauthn.get") {
        return Err(ApiError::BadRequest(
            "unexpected WebAuthn ceremony type".to_owned(),
        ));
    }
    let challenge = client_data
        .get("challenge")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ApiError::BadRequest("missing challenge in clientDataJSON".to_owned()))?;
    let Some((_, (_, created_at))) = state.passkey_challenges.remove(challenge) else {
        alert_failed_login(&state, &ip, "passkey login");
        return Err(ApiError::Unauthorized(
            "invalid or expired passkey challenge".to_owned(),
        ));
    };
    if created_at.elapsed() > std::time::Duration::from_secs(300) {
        alert_failed_login(&state, &ip, "passkey login");
        return Err(ApiError::Unauthorized(
            "passkey challenge expired".to_owned(),
        ));
    }

    let Some((passkey_id, admin_id, public_key, old_sign_count)) = state
        .db
        .get_passkey_by_credential_id(req.credential_id.trim())
        .await?
    else {
        alert_failed_login(&state, &ip, "passkey login");
        return Err(ApiError::Unauthorized(
            "unknown passkey credential".to_owned(),
        ));
    };

    if let Err(err) = verify_passkey_signature(
        &public_key,
        &auth_data_bytes,
        &client_data_bytes,
        &sig_bytes,
    ) {
        alert_failed_login(&state, &ip, "passkey login");
        return Err(err);
    }

    let new_sign_count = if auth_data_bytes.len() >= 37 {
        let counter = u32::from_be_bytes([
            auth_data_bytes[33],
            auth_data_bytes[34],
            auth_data_bytes[35],
            auth_data_bytes[36],
        ]);
        i64::from(counter).max(old_sign_count + 1)
    } else {
        old_sign_count + 1
    };
    let _ = state
        .db
        .update_passkey_sign_count(passkey_id, new_sign_count)
        .await;

    let Some(admin) = state.db.get_admin_by_id(admin_id).await? else {
        return Err(ApiError::Unauthorized("admin account not found".to_owned()));
    };
    if !admin.is_active {
        return Err(ApiError::Forbidden("admin account is disabled".to_owned()));
    }

    state.login_limiter.reset(&ip);
    let raw_token = password::generate_token();
    let token_hash = password::sha256_hex(&raw_token);
    let csrf_token = password::generate_token();
    let ua = user_agent(&headers);
    let expires_at = Utc::now() + Duration::hours(SESSION_TTL_HOURS);

    state
        .db
        .create_session(admin.id, &token_hash, &csrf_token, &ip, &ua, expires_at)
        .await?;
    state.db.touch_admin_login(admin.id).await?;
    let _ = state
        .db
        .insert_audit_log(
            Some(admin.id),
            Some(&admin.username),
            "auth.passkey_login",
            "admin",
            Some(&passkey_id.to_string()),
            &ip,
            "{}",
        )
        .await;

    let jar = jar.add(build_session_cookie(raw_token, state.secure_cookies));
    Ok((
        jar,
        Json(LoginResponse {
            admin: AdminView::from(&admin),
            csrf_token,
            requires_totp: false,
        }),
    ))
}
