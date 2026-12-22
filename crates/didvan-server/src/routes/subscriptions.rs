use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum_extra::extract::Host;
use chrono::{Duration, Utc};
use didvan_shared::{
    AdminRole, CreateSubscriptionRequest, PublicSubPortalData, ShareUriItem, SubscriptionProfile,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::{AuthContext, password};
use crate::error::ApiError;
use crate::share_uri::{build_share_uris, render_subscription};
use crate::state::AppState;
use crate::sync::{sync_user_live_add, sync_user_live_remove};

#[derive(Debug, Deserialize)]
pub struct SubFormatQuery {
    pub format: Option<String>,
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

const BROWSER_UA_MARKERS: &[&str] = &[
    "mozilla/",
    "safari/",
    "chrome/",
    "firefox/",
    "edg/",
    "opr/",
];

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
    let subs = state.db.list_subscriptions().await?;
    Ok(Json(subs))
}

pub async fn create_subscription(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<CreateSubscriptionRequest>,
) -> Result<(StatusCode, Json<SubscriptionProfile>), ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let username = req.username.trim();
    if username.len() < 2 || username.len() > 64 {
        return Err(ApiError::BadRequest(
            "username must be between 2 and 64 characters".to_owned(),
        ));
    }
    let limit_bytes = i64::try_from(req.traffic_limit_gb.saturating_mul(1024 * 1024 * 1024))
        .unwrap_or(i64::MAX);
    let expire_at = req
        .expire_days
        .filter(|&d| d > 0)
        .map(|d| Utc::now() + Duration::days(i64::from(d)));
    let token = password::generate_token();

    let created = state
        .db
        .create_subscription(
            username,
            req.email.as_deref(),
            limit_bytes,
            expire_at,
            req.ip_limit,
            &token,
            Some(auth.admin.id),
        )
        .await?;
    sync_user_live_add(&state, created.id).await;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_subscription(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::Reseller)?;
    let existing = state.db.get_user_by_id(id).await?;
    if !state.db.delete_subscription(id).await? {
        return Err(ApiError::NotFound("subscription not found".to_owned()));
    }
    if let Some(u) = existing {
        sync_user_live_remove(&state, &u.username).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

fn build_fleet_share_uris(
    host: &str,
    nodes: &[didvan_shared::NodeRecord],
    sub: &SubscriptionProfile,
    inbounds: &[didvan_shared::InboundRecord],
    bindings: &[didvan_shared::UserInboundBinding],
) -> Vec<ShareUriItem> {
    let mut uris = build_share_uris(host, None, sub, inbounds, bindings);
    for node in nodes {
        if node.is_local || node.status != "online" || is_non_public_host(&node.address) {
            continue;
        }
        let mut node_uris = build_share_uris(&node.address, Some(&node.address), sub, inbounds, bindings);
        let prefix = node.country_code.as_deref().map_or_else(
            || node.name.clone(),
            |cc| format!("{} · {}", cc.to_uppercase(), node.name),
        );
        for item in &mut node_uris {
            item.tag = format!("{prefix} / {}", item.tag);
            if let Some((base, frag)) = item.uri.rsplit_once('#') {
                item.uri = format!("{base}#{prefix}%20-%20{frag}");
            }
        }
        uris.extend(node_uris);
    }
    uris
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
    let inbounds = state.db.list_inbounds().await?;
    let bindings = state.db.list_all_user_inbound_bindings().await?;
    let nodes = state.db.list_nodes().await.unwrap_or_default();
    let host_str = req_host.as_ref().map(|h| h.0.as_str());
    let host = resolve_panel_host(host_str, &headers, &uri);
    Ok(Json(build_fleet_share_uris(&host, &nodes, &sub, &inbounds, &bindings)))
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
    let inbounds = state.db.list_inbounds().await?;
    let bindings = state.db.list_all_user_inbound_bindings().await?;
    let nodes = state.db.list_nodes().await.unwrap_or_default();
    let host_str = req_host.as_ref().map(|h| h.0.as_str());
    let host = resolve_panel_host(host_str, &headers, &uri);
    let scheme = panel_scheme(&headers);
    let full_host = host_str
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| host.clone(), ToOwned::to_owned);
    let uris = build_fleet_share_uris(&host, &nodes, &sub, &inbounds, &bindings);
    let reset_strategy = state
        .db
        .get_user_by_id(sub.id)
        .await
        .ok()
        .flatten()
        .map_or_else(|| "none".to_owned(), |u| u.reset_strategy);
    let online_remote = nodes
        .iter()
        .filter(|n| !n.is_local && n.status == "online" && !is_non_public_host(&n.address))
        .count();
    let online_nodes = u32::try_from(online_remote.saturating_add(1)).unwrap_or(u32::MAX);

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
    }))
}

pub async fn public_sub_endpoint(
    State(state): State<AppState>,
    req_host: Option<Host>,
    headers: HeaderMap,
    uri: Uri,
    Path(token): Path<String>,
    Query(query): Query<SubFormatQuery>,
) -> Result<Response, ApiError> {
    if is_browser_request(&headers, &query) {
        return Ok(crate::assets::serve_public_sub_html());
    }
    let sub = state
        .db
        .get_subscription_by_token(&token)
        .await?
        .ok_or_else(|| ApiError::NotFound("subscription not found".to_owned()))?;
    let inbounds = state.db.list_inbounds().await?;
    let bindings = state.db.list_all_user_inbound_bindings().await?;
    let nodes = state.db.list_nodes().await.unwrap_or_default();
    let host_str = req_host.as_ref().map(|h| h.0.as_str());
    let host = resolve_panel_host(host_str, &headers, &uri);

    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let format = query.format.as_deref().unwrap_or_else(|| {
        if ua.contains("clash") || ua.contains("mihomo") {
            "clash"
        } else if ua.contains("sing-box") || ua.contains("sfa") || ua.contains("sfi") {
            "singbox"
        } else if ua.contains("zurvan") {
            "zurvan"
        } else {
            "base64"
        }
    });

    // If user is currently under an active Smart IP Limit restriction and policy shows sub notice:
    if let Some(rem_mins) = crate::accounting::ip_limit_ban_remaining_mins(&sub.username) {
        let policy = match state.db.get_setting_raw("ip_limit_policy").await {
            Ok(Some(raw)) => serde_json::from_str::<crate::routes::system::IpLimitPolicy>(&raw)
                .unwrap_or_default(),
            _ => crate::routes::system::IpLimitPolicy::default(),
        };
        if policy.action == "sub_notice" || policy.action == "both" {
            use base64::Engine;
            let msg = policy
                .sub_notice_text
                .replace("{minutes}", &rem_mins.to_string());
            let encoded_frag: String = msg
                .bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect();
            let notice_uri = format!(
                "vless://00000000-0000-0000-0000-000000000000@127.0.0.1:443?type=tcp#{encoded_frag}"
            );
            let notice_body = if format == "raw" {
                notice_uri
            } else {
                base64::engine::general_purpose::STANDARD.encode(notice_uri.as_bytes())
            };
            let mut r = notice_body.into_response();
            if let Ok(v) = HeaderValue::from_str("text/plain; charset=utf-8") {
                r.headers_mut().insert(header::CONTENT_TYPE, v);
            }
            return Ok(r);
        }
    }

    let (content_type, body) = if format == "base64" || format == "raw" {
        use base64::Engine;
        let all_uris = build_fleet_share_uris(&host, &nodes, &sub, &inbounds, &bindings);
        let raw = all_uris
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
        render_subscription(format, &host, None, &sub, &inbounds, &bindings)
    };
    let expire_ts = sub.expire_at.map_or(0, |dt| dt.timestamp());
    let userinfo = format!(
        "upload=0; download={}; total={}; expire={expire_ts}",
        sub.traffic_used_bytes, sub.traffic_limit_bytes
    );

    let mut resp = body.into_response();
    if let Ok(ct) = HeaderValue::from_str(content_type) {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    if let Ok(ui) = HeaderValue::from_str(&userinfo) {
        resp.headers_mut().insert("subscription-userinfo", ui);
    }
    resp.headers_mut()
        .insert("profile-update-interval", HeaderValue::from_static("12"));
    Ok(resp)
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
            Some("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36"),
        );
        assert!(is_browser_request(&h, &SubFormatQuery { format: None }));
    }

    #[test]
    fn explicit_format_query_always_returns_subscription_payload() {
        let h = req_headers(
            Some("text/html,application/xhtml+xml"),
            Some("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15"),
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
        assert!(!is_browser_request(&no_html, &SubFormatQuery { format: None }));
    }
}
