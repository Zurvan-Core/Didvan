use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum_extra::extract::Host;
use chrono::Utc;
use didvan_shared::{
    AdminRole, CreateSubscriptionRequest, PublicSubPortalData, ShareUriItem, SubscriptionProfile,
};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::AuthContext;
use crate::error::ApiError;
use crate::share_uri::{build_share_uris, render_subscription};
use crate::state::AppState;
use crate::sync::sync_user_live_remove;

#[derive(Debug, Deserialize)]
pub struct SubFormatQuery {
    pub format: Option<String>,
}

const SUB_SETTINGS_KEY: &str = "sub_settings";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SubSettings {
    pub profile_title: String,
    pub support_url: String,
    pub profile_web_page_url: String,
    pub announce: String,
    pub update_interval_hours: u8,
    pub shuffle_configs: bool,
}

impl Default for SubSettings {
    fn default() -> Self {
        Self {
            profile_title: String::new(),
            support_url: String::new(),
            profile_web_page_url: String::new(),
            announce: String::new(),
            update_interval_hours: 12,
            shuffle_configs: false,
        }
    }
}

pub async fn load_sub_settings(state: &AppState) -> SubSettings {
    state
        .db
        .get_setting(SUB_SETTINGS_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<SubSettings>(&raw).ok())
        .unwrap_or_default()
}

fn valid_sub_url(url: &str, allow_tg: bool) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return true;
    }
    trimmed.len() <= 256
        && !trimmed.chars().any(char::is_control)
        && (trimmed.starts_with("https://")
            || trimmed.starts_with("http://")
            || (allow_tg && trimmed.starts_with("tg://")))
}

pub async fn get_sub_settings(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<SubSettings>, ApiError> {
    auth.require_permission(&state, "subscriptions", false)
        .await?;
    Ok(Json(load_sub_settings(&state).await))
}

pub async fn save_sub_settings(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut req): Json<SubSettings>,
) -> Result<Json<SubSettings>, ApiError> {
    auth.require_permission(&state, "subscriptions", true)
        .await?;
    req.profile_title = req.profile_title.trim().to_owned();
    req.support_url = req.support_url.trim().to_owned();
    req.profile_web_page_url = req.profile_web_page_url.trim().to_owned();
    req.announce = req.announce.trim().to_owned();
    req.update_interval_hours = req.update_interval_hours.clamp(1, 168);
    if req.profile_title.len() > 128
        || req.profile_title.chars().any(char::is_control)
        || req.announce.len() > 256
        || req.announce.chars().any(char::is_control)
        || !valid_sub_url(&req.support_url, true)
        || !valid_sub_url(&req.profile_web_page_url, false)
    {
        return Err(ApiError::BadRequest(
            "Invalid subscription branding settings or URL".into(),
        ));
    }
    let encoded = serde_json::to_string(&req).map_err(|e| ApiError::Internal(e.to_string()))?;
    state.db.set_setting(SUB_SETTINGS_KEY, &encoded).await?;
    Ok(Json(req))
}

const CLIENT_UA_MARKERS: &[&str] = &[
    "v2ray",
    "clash",
    "mihomo",
    "sing-box",
    "sfa",
    "sfi",
    "sft",
    "hiddify",
    "nekobox",
    "nekoray",
    "shadowrocket",
    "quantumult",
    "stash",
    "loon",
    "surge",
    "karing",
    "streisand",
    "v2box",
    "foxray",
    "happ",
    "zurvan",
    "curl",
    "wget",
    "httpie",
    "go-http-client",
    "python-requests",
    "okhttp",
];

const BROWSER_UA_MARKERS: &[&str] = &["mozilla/", "safari/", "chrome/", "firefox/", "edg/", "opr/"];

pub fn is_browser_request(headers: &HeaderMap, query: &SubFormatQuery) -> bool {
    if query
        .format
        .as_deref()
        .is_some_and(|f| !f.trim().is_empty())
    {
        return false;
    }
    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !accept.contains("text/html") {
        return false;
    }
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if CLIENT_UA_MARKERS.iter().any(|m| ua.contains(m)) {
        return false;
    }
    BROWSER_UA_MARKERS.iter().any(|m| ua.contains(m))
}

fn detect_local_ipv4() -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("1.1.1.1:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    if !ip.is_loopback() && !ip.is_unspecified() {
        Some(ip.to_string())
    } else {
        None
    }
}

fn is_non_public_host(h: &str) -> bool {
    h.is_empty() || matches!(h, "127.0.0.1" | "localhost" | "0.0.0.0" | "::1" | "[::1]")
}

fn strip_port(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some((v6, _)) = rest.split_once(']')
    {
        return v6;
    }
    if trimmed.parse::<std::net::Ipv6Addr>().is_ok() {
        return trimmed;
    }
    trimmed.split(':').next().unwrap_or(trimmed)
}

pub fn resolve_panel_host(host_hdr: Option<&str>, headers: &HeaderMap, uri: &Uri) -> String {
    let candidates = [
        headers
            .get("x-forwarded-host")
            .and_then(|v| v.to_str().ok())
            .map(strip_port),
        host_hdr.map(strip_port),
        headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(strip_port),
        uri.host(),
    ];
    for cand in candidates.into_iter().flatten() {
        if !is_non_public_host(cand) {
            return cand.to_owned();
        }
    }
    if let Ok(tls_host) = std::env::var("DIDVAN_TLS_HOST") {
        let clean = strip_port(&tls_host);
        if !is_non_public_host(clean) {
            return clean.to_owned();
        }
    }
    if let Some(ip) = detect_local_ipv4() {
        return ip;
    }
    "127.0.0.1".to_owned()
}

fn panel_scheme(headers: &HeaderMap) -> &'static str {
    if let Some(proto) = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        && proto.eq_ignore_ascii_case("https")
    {
        return "https";
    }
    if std::env::var("DIDVAN_TLS_CERT").is_ok_and(|p| !p.trim().is_empty()) {
        return "https";
    }
    "http"
}

pub async fn list_subscriptions(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<SubscriptionProfile>>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let mut subs = state.db.list_subscriptions().await?;
    if auth.admin.role == AdminRole::Reseller {
        let own = state.db.list_users_by_owner(auth.admin.id).await?;
        let ids: std::collections::HashSet<_> = own.iter().map(|u| u.id).collect();
        subs.retain(|s| ids.contains(&s.id));
    }
    Ok(Json(subs))
}

pub async fn create_subscription(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateSubscriptionRequest>,
) -> Result<(StatusCode, Json<SubscriptionProfile>), ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let (_, Json(user)) = super::ops::create_user(
        State(state.clone()),
        auth,
        Json(didvan_shared::CreateUserRequest {
            rate_pct: None,
            raw_limit: None,
            node_ids: Vec::new(),
            operation_id: None,
            lifetime_seconds: None,
            username: req.username,
            email: req.email,
            traffic_limit_gb: Some(req.traffic_limit_gb),
            traffic_limit_bytes: None,
            expire_days: req.expire_days,
            expire_at: None,
            ip_limit: req.ip_limit,
            on_hold_days: None,
            reset_strategy: "no_reset".into(),
            inbound_ids: Vec::new(),
            group_ids: Vec::new(),
            note: None,
        }),
    )
    .await?;
    let created = state
        .db
        .get_subscription_by_token(&user.sub_token)
        .await?
        .ok_or_else(|| ApiError::NotFound("subscription not found".into()))?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_subscription(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let _lock = state.config_lock.lock().await;
    let existing = state.db.get_user_by_id(id).await?;
    if auth.admin.role == AdminRole::Reseller
        && existing.as_ref().and_then(|u| u.owner_admin_id) != Some(auth.admin.id)
    {
        return Err(ApiError::Forbidden(
            "subscription belongs to another owner".into(),
        ));
    }
    if let Some(user) = &existing {
        crate::recovery::journal::record(&state, id, &user.sub_token).await?;
    }
    if !state.db.delete_subscription(id).await? {
        return Err(ApiError::NotFound("subscription not found".to_owned()));
    }
    if let Some(u) = existing {
        sync_user_live_remove(&state, &u.username).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn effective_status(sub: &SubscriptionProfile) -> &'static str {
    if sub.status == "disabled" {
        return "disabled";
    }
    if sub.status == "expired" || sub.expire_at.is_some_and(|t| t <= Utc::now()) {
        return "expired";
    }
    if sub.status == "limited"
        || (sub.traffic_limit_bytes > 0 && sub.traffic_used_bytes >= sub.traffic_limit_bytes)
    {
        return "limited";
    }
    if sub.status == "on_hold" {
        return "on_hold";
    }
    "active"
}

pub(crate) async fn resolve_subscription_inbounds(
    state: &AppState,
    sub: &SubscriptionProfile,
    status: &str,
) -> Result<(Vec<didvan_shared::InboundRecord>, u32), ApiError> {
    if !matches!(status, "active" | "on_hold") {
        let catalog = state.db.host_catalog().await?;
        let all = state.db.list_inbounds().await?;
        let notices = super::hosts::expand_status_notices(&all, &catalog, sub, status);
        return Ok((notices, 0));
    }
    visible_inbounds(state, sub, status).await
}

async fn visible_inbounds(
    state: &AppState,
    sub: &didvan_shared::SubscriptionProfile,
    status: &str,
) -> Result<(Vec<didvan_shared::InboundRecord>, u32), ApiError> {
    let catalog = super::resilience::catalog_for(state, sub.id).await?;
    routes_for(state, sub, status, &catalog, RouteUse::Publish).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RouteUse {
    Publish,
    Order,
    Probe,
}

pub(super) async fn routes_for(
    state: &AppState,
    sub: &SubscriptionProfile,
    status: &str,
    catalog: &didvan_db::hosts::Catalog,
    purpose: RouteUse,
) -> Result<(Vec<didvan_shared::InboundRecord>, u32), ApiError> {
    let id = sub.id;
    let mut seen = std::collections::HashSet::new();
    let mut all = state.db.list_inbounds().await?;
    let assigned = state.db.user_nodes(id).await?;
    let controls = state.db.controls().await?;
    let mut nodes = state.db.list_nodes().await?;
    nodes.retain(|n| !controls.iter().any(|c| c.id == n.id && c.blocked()));
    let recovering = purpose != RouteUse::Probe
        && state
            .recovery_probe
            .lock()
            .map_or(true, |gate| gate.is_some());
    let local_live = !recovering
        && (didvan_zurvan::external_core()
            || state.zurvan.supervisor.snapshot().await.pid.is_some());
    all.retain(|ib| {
        crate::split_pair::pair(ib).is_none_or(|pair| {
            nodes.iter().any(|n| {
                n.id == pair.download
                    && if n.is_local {
                        local_live
                    } else {
                        n.status == "online"
                    }
            }) && state
                .applied
                .get(&pair.download)
                .is_some_and(|l| l.confirms(ib))
        })
    });
    let local_excluded = state.db.local_excluded_inbounds().await?;
    let mut visible = Vec::new();
    let mut count = 0;
    let allowed = |lease: &crate::state::Lease, ib: &didvan_shared::InboundRecord| {
        if purpose == RouteUse::Order {
            lease.confirms(ib)
        } else {
            lease.permits(id, ib)
        }
    };
    for node in nodes.into_iter().filter(|n| assigned.contains(&n.id)) {
        let before = visible.len();
        let mut node_confirmed = false;
        if node.is_local {
            if recovering {
                continue;
            }
            let local_allowed = |ib: &didvan_shared::InboundRecord| {
                crate::split_pair::pair(ib)
                    .map_or(!local_excluded.contains(&ib.id), |p| p.upload == node.id)
            };
            if !crate::sync::managed() {
                node_confirmed = true;
                visible.extend(all.iter().filter(|ib| local_allowed(ib)).cloned());
            } else if local_live && let Some(lease) = state.applied.get(&node.id) {
                node_confirmed = true;
                visible.extend(
                    all.iter()
                        .filter(|ib| local_allowed(ib) && allowed(&lease, ib))
                        .cloned(),
                );
            }
        } else if node.status == "online" && !is_non_public_host(&node.address) {
            let ids = state.db.edge_inbounds(node.id).await?;
            let Some(lease) = state.applied.get(&node.id) else {
                continue;
            };
            node_confirmed = true;
            for ib in all.iter().filter(|i| {
                crate::split_pair::pair(i).map_or(ids.contains(&i.id), |p| p.upload == node.id)
                    && allowed(&lease, i)
            }) {
                let mut remote = ib.clone();
                remote.tag = format!("{} · {}", node.name, ib.tag);
                "custom".clone_into(&mut remote.share_address_strategy);
                if !crate::share_uri::is_split(&remote.transport_json) {
                    remote.share_host_override = Some(node.address.clone());
                }
                visible.push(remote);
            }
        }
        super::hosts::expand(
            &mut visible,
            before,
            node.id,
            catalog,
            sub,
            status,
            &mut seen,
        );
        if node_confirmed || visible.len() > before {
            count += 1;
        }
    }
    visible.sort_by_key(|i| i.sub_sort_order);
    Ok((visible, count))
}

pub async fn subscription_uris(
    State(state): State<AppState>,
    auth: AuthContext,
    req_host: Option<Host>,
    headers: HeaderMap,
    uri: Uri,
    Path(token): Path<String>,
) -> Result<Json<Vec<ShareUriItem>>, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let sub = state
        .db
        .get_subscription_by_token(&token)
        .await?
        .ok_or_else(|| ApiError::NotFound("subscription not found".to_owned()))?;
    let status = effective_status(&sub);
    if auth.admin.role == AdminRole::Reseller
        && state
            .db
            .get_user_by_id(sub.id)
            .await?
            .and_then(|u| u.owner_admin_id)
            != Some(auth.admin.id)
    {
        return Err(ApiError::Forbidden(
            "subscription belongs to another owner".into(),
        ));
    }
    let (inbounds, _) = resolve_subscription_inbounds(&state, &sub, status).await?;
    if !matches!(status, "active" | "on_hold") && inbounds.is_empty() {
        return Err(ApiError::NotFound("subscription not available".into()));
    }
    let bindings = state.db.user_inbound_bindings(sub.id).await?;
    let host_str = req_host.as_ref().map(|h| h.0.as_str());
    let host = resolve_panel_host(host_str, &headers, &uri);
    Ok(Json(build_share_uris(
        &host, None, &sub, &inbounds, &bindings,
    )))
}

pub async fn public_portal_data(
    State(state): State<AppState>,
    req_host: Option<Host>,
    headers: HeaderMap,
    uri: Uri,
    Path(token): Path<String>,
) -> Result<Json<PublicSubPortalData>, ApiError> {
    let sub = state
        .db
        .get_subscription_by_token(&token)
        .await?
        .ok_or_else(|| ApiError::NotFound("subscription not found".to_owned()))?;
    let status = effective_status(&sub);
    if !matches!(status, "active" | "on_hold") {
        return Err(ApiError::NotFound("subscription not available".into()));
    }
    let (inbounds, online_nodes) = visible_inbounds(&state, &sub, status).await?;
    let bindings = state.db.user_inbound_bindings(sub.id).await?;
    let host_str = req_host.as_ref().map(|h| h.0.as_str());
    let host = resolve_panel_host(host_str, &headers, &uri);
    let scheme = panel_scheme(&headers);
    let full_host = host_str
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || crate::share_uri::authority_host(&host),
            crate::share_uri::authority_host,
        );
    let raw_dev_limit = state.db.device_limit(sub.id).await?;
    let device_limit = i32::try_from(raw_dev_limit).unwrap_or(0);
    let registered_devices = if device_limit > 0 {
        state.db.registered_device_count(sub.id).await?
    } else {
        0
    };
    let uris = if device_limit > 0 {
        Vec::new()
    } else {
        build_share_uris(&host, None, &sub, &inbounds, &bindings)
    };
    let sub_settings = load_sub_settings(&state).await;
    let reset_strategy = state
        .db
        .get_user_by_id(sub.id)
        .await
        .ok()
        .flatten()
        .map_or_else(|| "none".to_owned(), |u| u.reset_strategy);
    Ok(Json(PublicSubPortalData {
        username: sub.username,
        status: sub.status,
        traffic_limit_bytes: sub.traffic_limit_bytes,
        traffic_used_bytes: sub.traffic_used_bytes,
        expire_at: sub.expire_at,
        ip_limit: sub.ip_limit,
        reset_strategy,
        online_nodes,
        sub_url: format!("{scheme}://{full_host}/sub/{token}"),
        uris,
        profile_title: sub_settings.profile_title,
        support_url: sub_settings.support_url,
        profile_web_page_url: sub_settings.profile_web_page_url,
        announce: sub_settings.announce,
        device_limit,
        registered_devices,
    }))
}

fn subscription_format<'a>(query: &'a SubFormatQuery, headers: &HeaderMap) -> &'a str {
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    query.format.as_deref().unwrap_or_else(|| {
        if ua.contains("clash") || ua.contains("mihomo") {
            "clash"
        } else if ua.contains("sing-box") || ua.contains("sfa") || ua.contains("sfi") {
            "singbox"
        } else if ua.contains("zurvan") {
            "zurvan"
        } else {
            "base64"
        }
    })
}

async fn resolve_template(
    state: &AppState,
    raw_format: &str,
) -> Result<Option<super::templates::Template>, ApiError> {
    if let Some(key) = raw_format.strip_prefix("profile-") {
        let tpl = super::templates::read(state)
            .await?
            .into_iter()
            .find(|t| t.id.to_string() == key)
            .ok_or_else(|| ApiError::NotFound("Client template unavailable".into()))?;
        Ok(Some(tpl))
    } else {
        Ok(None)
    }
}

pub(super) fn render_payload(
    format: &str,
    host: &str,
    sub: &SubscriptionProfile,
    inbounds: &[didvan_shared::InboundRecord],
    bindings: &[didvan_shared::UserInboundBinding],
) -> (&'static str, String) {
    if format == "base64" || format == "raw" {
        use base64::Engine;
        let raw = build_share_uris(host, None, sub, inbounds, bindings)
            .into_iter()
            .map(|u| u.uri)
            .collect::<Vec<_>>()
            .join("\n");
        if format == "raw" {
            ("text/plain; charset=utf-8", raw)
        } else {
            (
                "text/plain; charset=utf-8",
                base64::engine::general_purpose::STANDARD.encode(raw.as_bytes()),
            )
        }
    } else {
        render_subscription(
            format,
            host,
            None,
            sub,
            inbounds,
            std::iter::empty(),
            bindings,
        )
    }
}

pub(super) fn build_sub_headers(
    sub: &SubscriptionProfile,
    content_type: &str,
    interval: u8,
    settings: &SubSettings,
) -> std::collections::BTreeMap<String, String> {
    use base64::Engine;
    let mut headers = std::collections::BTreeMap::new();
    let expire_ts = sub.expire_at.map_or(0, |dt| dt.timestamp());
    headers.insert("content-type".to_owned(), content_type.to_owned());
    headers.insert(
        "subscription-userinfo".to_owned(),
        format!(
            "upload=0; download={}; total={}; expire={expire_ts}",
            sub.traffic_used_bytes, sub.traffic_limit_bytes
        ),
    );
    headers.insert("profile-update-interval".to_owned(), interval.to_string());
    if !settings.profile_title.is_empty() {
        headers.insert(
            "profile-title".to_owned(),
            format!(
                "base64:{}",
                base64::engine::general_purpose::STANDARD.encode(settings.profile_title.as_bytes())
            ),
        );
    }
    if !settings.support_url.is_empty() {
        headers.insert("support-url".to_owned(), settings.support_url.clone());
    }
    if !settings.profile_web_page_url.is_empty() {
        headers.insert(
            "profile-web-page-url".to_owned(),
            settings.profile_web_page_url.clone(),
        );
    }
    if !settings.announce.is_empty() {
        headers.insert(
            "announce".to_owned(),
            format!(
                "base64:{}",
                base64::engine::general_purpose::STANDARD.encode(settings.announce.as_bytes())
            ),
        );
    }
    headers
}

fn build_sub_response(
    sub: &SubscriptionProfile,
    content_type: &str,
    body: String,
    interval: u8,
    settings: &SubSettings,
) -> Response {
    let mut resp = body.into_response();
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    for (name, value) in build_sub_headers(sub, content_type, interval, settings) {
        if let (Ok(k), Ok(v)) = (
            header::HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(&value),
        ) {
            resp.headers_mut().insert(k, v);
        }
    }
    resp
}

pub async fn public_sub_endpoint(
    State(state): State<AppState>,
    method: axum::http::Method,
    headers: HeaderMap,
    uri: Uri,
    Path(token): Path<String>,
    Query(query): Query<SubFormatQuery>,
) -> Result<Response, ApiError> {
    if state.legacy_links.is_some() && token.contains('.') {
        return super::legacy::download(State(state), method, headers, uri, Query(query)).await;
    }
    if is_browser_request(&headers, &query) {
        return Ok(crate::assets::serve_public_sub_html());
    }
    let sub = state
        .db
        .get_subscription_by_token(&token)
        .await?
        .ok_or_else(|| ApiError::NotFound("subscription not found".to_owned()))?;
    render_download(&state, &headers, &uri, &query, &sub, LinkOrigin::Native).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LinkOrigin {
    Native,
    PasarGuard,
}

pub(super) async fn render_download(
    state: &AppState,
    headers: &HeaderMap,
    uri: &Uri,
    query: &SubFormatQuery,
    sub: &SubscriptionProfile,
    origin: LinkOrigin,
) -> Result<Response, ApiError> {
    let status = effective_status(sub);
    let active_user = matches!(status, "active" | "on_hold");
    let (mut inbounds, _) = resolve_subscription_inbounds(state, sub, status).await?;
    if !active_user && inbounds.is_empty() {
        return Err(ApiError::NotFound("subscription not available".into()));
    }
    let bindings = state.db.user_inbound_bindings(sub.id).await?;
    let host = resolve_panel_host(None, headers, uri);
    let raw_format = subscription_format(query, headers);
    let template = resolve_template(state, raw_format).await?;
    let format = template.as_ref().map_or(raw_format, |t| t.format.as_str());
    if active_user {
        inbounds.retain(|ib| {
            ib.is_enabled && crate::config_gen::is_user_allowed_on_inbound(ib, sub.id, &bindings)
        });
    }
    let unavailable = || {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            [
                (header::RETRY_AFTER, "15"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            "No confirmed route available",
        )
            .into_response()
    };
    if inbounds.is_empty() {
        return Ok(unavailable());
    }
    inbounds.retain(|ib| {
        (origin == LinkOrigin::Native || ib.protocol == "vless")
            && super::payload::supports(ib, format)
    });
    if inbounds.is_empty() {
        return Ok((
            StatusCode::NOT_ACCEPTABLE,
            [(header::CACHE_CONTROL, "no-store")],
            "No route compatible with this client format",
        )
            .into_response());
    }
    let sub_settings = load_sub_settings(state).await;
    if let Some(t) = &template {
        inbounds.sort_by_key(|ib| ib.sub_sort_order);
        t.prepare(&mut inbounds, &sub.username);
    }
    if sub_settings.shuffle_configs && inbounds.len() > 1 && matches!(format, "base64" | "raw") {
        let mut rng = rand::thread_rng();
        inbounds.shuffle(&mut rng);
        for (idx, ib) in inbounds.iter_mut().enumerate() {
            ib.sub_sort_order = i32::try_from(idx).unwrap_or(i32::MAX);
        }
    }
    let (content_type, raw_body) = render_payload(format, &host, sub, &inbounds, &bindings);
    let interval = template
        .as_ref()
        .map_or(sub_settings.update_interval_hours, |t| t.interval);
    let body = if let Some(t) = &template {
        t.render(raw_body)?
    } else {
        raw_body
    };
    if !super::payload::valid(format, &body, inbounds.len()) {
        return Ok(unavailable());
    }
    super::devices::record(state, sub.id, headers, format).await?;
    Ok(build_sub_response(
        sub,
        content_type,
        body,
        interval,
        &sub_settings,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req_headers(accept: Option<&str>, ua: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(a) = accept
            && let Ok(v) = HeaderValue::from_str(a)
        {
            h.insert(header::ACCEPT, v);
        }
        if let Some(u) = ua
            && let Ok(v) = HeaderValue::from_str(u)
        {
            h.insert(header::USER_AGENT, v);
        }
        h
    }

    #[test]
    fn browser_ua_with_html_accept_renders_web_page() {
        let h = req_headers(
            Some("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
            Some(
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
            ),
        );
        assert!(is_browser_request(&h, &SubFormatQuery { format: None }));
    }

    #[test]
    fn explicit_format_query_always_returns_subscription_payload() {
        let h = req_headers(
            Some("text/html,application/xhtml+xml"),
            Some(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15",
            ),
        );
        assert!(!is_browser_request(
            &h,
            &SubFormatQuery {
                format: Some("base64".to_owned()),
            },
        ));
        assert!(!is_browser_request(
            &h,
            &SubFormatQuery {
                format: Some("clash".to_owned()),
            },
        ));
    }

    #[test]
    fn proxy_clients_and_cli_tools_never_get_html() {
        let clients = [
            "v2rayN/6.45",
            "ClashMeta/1.18.0",
            "mihomo/1.19.0",
            "sing-box 1.11.0",
            "SFA/1.10.0",
            "HiddifyNext/2.0.5",
            "Shadowrocket/2091 CFNetwork/1404",
            "Streisand/1.6",
            "Zurvan/0.1.0",
            "curl/8.9.1",
            "Mozilla/5.0 HiddifyNext/2.0.5",
        ];
        for ua in clients {
            let h = req_headers(Some("text/html,*/*"), Some(ua));
            assert!(
                !is_browser_request(&h, &SubFormatQuery { format: None }),
                "client UA should not receive HTML: {ua}"
            );
        }
        let no_html = req_headers(Some("*/*"), Some("Mozilla/5.0 Chrome/131.0.0.0"));
        assert!(!is_browser_request(
            &no_html,
            &SubFormatQuery { format: None }
        ));
    }
}
