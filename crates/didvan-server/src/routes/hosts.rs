use crate::{auth::AuthContext, error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, Uri},
};
use axum_extra::extract::Host as ReqHost;
use chrono::Utc;
use didvan_db::hosts::{Catalog, Endpoint, Host, Profile};
use didvan_shared::{AdminRole, InboundRecord};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub fn valid_address(value: &str) -> bool {
    value.parse::<std::net::IpAddr>().is_ok()
        || (value.len() <= 253
            && value.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            }))
}

fn supported(_ib: &InboundRecord) -> bool {
    true
}

use didvan_shared::SubscriptionProfile;
use rand::seq::SliceRandom;
use serde_json::{Value, json};
use std::collections::HashSet;

pub async fn list(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Catalog>, ApiError> {
    auth.require_permission(&state, "hosts", false).await?;
    Ok(Json(state.db.host_catalog().await?))
}

fn clean(v: &str) -> bool {
    v.len() <= 512 && !v.chars().any(char::is_control)
}
fn valid_extra(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.is_empty()
        || (trimmed.len() <= 2048
            && serde_json::from_str::<Value>(trimmed).is_ok_and(|v| v.is_object()))
}

fn valid_range_expr(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return false;
    }
    if let Some((a, b)) = trimmed.split_once('-') {
        let (Ok(lo), Ok(hi)) = (a.parse::<u32>(), b.parse::<u32>()) else {
            return false;
        };
        lo > 0 && lo <= hi
    } else {
        trimmed.parse::<u32>().is_ok_and(|v| v > 0)
    }
}

fn valid_fragment(p: &Profile) -> bool {
    let pk = p.fragment_packets.trim();
    let ln = p.fragment_length.trim();
    let iv = p.fragment_interval.trim();
    if pk.is_empty() && ln.is_empty() && iv.is_empty() {
        return true;
    }
    let pk_ok = pk.is_empty() || pk == "tlshello" || valid_range_expr(pk);
    let ln_ok = ln.is_empty() || valid_range_expr(ln);
    let iv_ok = iv.is_empty() || valid_range_expr(iv);
    pk_ok && ln_ok && iv_ok
}

fn valid(p: &Profile) -> bool {
    clean(&p.machine)
        && clean(&p.uplink)
        && clean(&p.dns_provider)
        && clean(&p.certificate)
        && p.certificate_expires
            .is_none_or(|t| chrono::DateTime::from_timestamp(t, 0).is_some())
        && p.dependencies.len() <= 32
        && p.dependencies
            .iter()
            .all(|v| clean(v) && !v.trim().is_empty())
        && !p.remark.trim().is_empty()
        && clean(&p.remark)
        && p.port != Some(0)
        && p.download_port != Some(0)
        && !p.addresses.is_empty()
        && [&p.addresses, &p.sni, &p.http_hosts, &p.download_addresses]
            .iter()
            .all(|items| items.len() <= 64 && items.iter().all(|v| valid_address(v)))
        && (p.download_sni.trim().is_empty() || valid_address(p.download_sni.trim()))
        && p.statuses.iter().all(|s| {
            matches!(
                s.as_str(),
                "active" | "on_hold" | "disabled" | "expired" | "limited"
            )
        })
        && matches!(p.security.as_str(), "" | "tls" | "none")
        && p.alpn
            .iter()
            .all(|s| matches!(s.as_str(), "h3" | "h2" | "http/1.1"))
        && p.fingerprint.len() <= 32
        && p.fingerprint
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        && clean(&p.path)
        && (p.path.is_empty() || p.path.starts_with('/'))
        && clean(&p.service_name)
        && matches!(
            p.xhttp_mode.as_str(),
            "" | "auto" | "packet-up" | "stream-up" | "stream-one"
        )
        && valid_extra(&p.extra)
        && p.mux_concurrency.is_none_or(|c| (1..=128).contains(&c))
        && valid_fragment(p)
}

pub async fn save(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(catalog): Json<Catalog>,
) -> Result<Json<Catalog>, ApiError> {
    auth.require_permission(&state, "hosts", true).await?;
    let _lock = state.config_lock.lock().await;
    validate_catalog(&state, &catalog).await?;
    super::resilience::require_no_rollout(&state, catalog.version).await?;
    if !state.db.save_catalog(&catalog).await? {
        return Err(conflict());
    }
    Ok(Json(state.db.host_catalog().await?))
}

pub(super) async fn validate_catalog(state: &AppState, catalog: &Catalog) -> Result<(), ApiError> {
    let old = state.db.host_catalog().await?;
    if old.version != catalog.version {
        return Err(conflict());
    }
    let mut ids = HashSet::new();
    let inbounds = state.db.list_inbounds().await?;
    let nodes = state.db.list_nodes().await?;
    for host in &catalog.hosts {
        if !ids.insert(host.id) {
            return Err(ApiError::BadRequest("Duplicate host ID".into()));
        }
        let prior = old.hosts.iter().find(|h| h.id == host.id);
        if prior == Some(host) {
            continue;
        }
        if host.legacy_node_id.is_some()
            && host.legacy_node_id != prior.and_then(|h| h.legacy_node_id)
        {
            return Err(ApiError::BadRequest(
                "Node restrictions are reserved for imported hosts".into(),
            ));
        }
        let ib = inbounds
            .iter()
            .find(|ib| Some(ib.id) == host.inbound_id && supported(ib))
            .ok_or_else(|| ApiError::BadRequest("Select an existing standard inbound".into()))?;
        if host.profile.node_id.is_some_and(|id| {
            !nodes.iter().any(|n| n.id == id)
                || host.legacy_node_id.is_some_and(|prev| prev != id)
                || crate::split_pair::pair(ib).is_some_and(|pair| pair.upload != id)
        }) {
            return Err(ApiError::BadRequest(
                "Unknown or conflicting host node".into(),
            ));
        }
        if crate::share_uri::is_split(&ib.transport_json) && !valid_split_profile(&host.profile) {
            return Err(ApiError::BadRequest(
                "Split-IP requires secure XHTTP, stream-up or packet-up and valid XMUX settings without generic mux".into(),
            ));
        }
        if !valid(&host.profile) {
            return Err(ApiError::BadRequest("Invalid host settings".into()));
        }
        if !host.profile.security.is_empty()
            && serde_json::from_str::<Value>(&ib.tls_json)
                .is_ok_and(|v| v["security"] == "reality" || v.get("public_key").is_some())
        {
            return Err(ApiError::BadRequest(
                "Reality requires inherited security".into(),
            ));
        }
    }
    Ok(())
}

fn conflict() -> ApiError {
    ApiError::Conflict("Hosts changed. Refresh and retry".into())
}

#[derive(Deserialize)]
pub struct Changes {
    previous: Vec<Endpoint>,
    hosts: Vec<Endpoint>,
}

pub async fn replace(
    State(state): State<AppState>,
    auth: AuthContext,
    Path((node, inbound)): Path<(Uuid, Uuid)>,
    Json(changes): Json<Changes>,
) -> Result<StatusCode, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let _lock = state.config_lock.lock().await;
    let ib = state
        .db
        .get_inbound(inbound)
        .await?
        .ok_or_else(|| ApiError::NotFound("Inbound not found".into()))?;
    let target = state
        .db
        .list_nodes()
        .await?
        .into_iter()
        .find(|n| n.id == node)
        .ok_or_else(|| ApiError::NotFound("Node not found".into()))?;
    if !changes.hosts.is_empty()
        && (!supported(&ib)
            || (!target.is_local && !state.db.edge_inbounds(node).await?.contains(&inbound)))
    {
        return Err(ApiError::BadRequest(
            "Choose an assigned standard inbound".into(),
        ));
    }
    let mut catalog = state.db.host_catalog().await?;
    super::resilience::require_no_rollout(&state, catalog.version).await?;
    let matches = |h: &Host| h.inbound_id == Some(inbound) && h.legacy_node_id == Some(node);
    let convert = |e: &Endpoint| Profile {
        remark: format!("{} · {}", ib.tag, e.label),
        addresses: vec![e.address.clone()],
        port: e.port,
        ..Profile::default()
    };
    if !catalog
        .hosts
        .iter()
        .filter(|h| matches(h))
        .map(|h| h.profile.clone())
        .eq(changes.previous.iter().map(convert))
    {
        return Err(conflict());
    }
    catalog.hosts.retain(|h| !matches(h));
    let mut labels = HashSet::new();
    for e in &changes.hosts {
        let profile = convert(e);
        if changes.hosts.len() > 32
            || e.label.trim().is_empty()
            || !labels.insert(e.label.to_lowercase())
            || !valid(&profile)
        {
            return Err(ApiError::BadRequest("Invalid legacy host".into()));
        }
        catalog.hosts.push(Host {
            id: Uuid::new_v4(),
            inbound_id: Some(inbound),
            legacy_node_id: Some(node),
            profile,
        });
    }
    if !state.db.save_catalog(&catalog).await? {
        return Err(conflict());
    }
    Ok(StatusCode::NO_CONTENT)
}

fn object(raw: &str) -> Value {
    serde_json::from_str::<Value>(raw)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn format_gb_label(bytes: i64) -> String {
    if bytes <= 0 {
        return "Unlimited".to_owned();
    }
    let gb = bytes as f64 / 1_073_741_824.0;
    if gb >= 100.0 {
        format!("{gb:.0} GB")
    } else {
        format!("{gb:.1} GB")
    }
}

fn format_days_left(sub: &SubscriptionProfile) -> String {
    match sub.expire_at {
        Some(dt) => {
            let secs = (dt - Utc::now()).num_seconds();
            if secs <= 0 {
                "0d".to_owned()
            } else {
                format!("{}d", (secs + 86_399) / 86_400)
            }
        }
        None => "∞".to_owned(),
    }
}

fn format_remark(
    template: &str,
    ib: &InboundRecord,
    tr: &Value,
    sub: &SubscriptionProfile,
    status: &str,
) -> String {
    let left = if sub.traffic_limit_bytes <= 0 {
        "Unlimited".to_owned()
    } else {
        format_gb_label(
            sub.traffic_limit_bytes
                .saturating_sub(sub.traffic_used_bytes)
                .max(0),
        )
    };
    let transport = tr.get("type").and_then(Value::as_str).unwrap_or("tcp");
    template
        .replace("{USERNAME}", &sub.username)
        .replace("{DATA_LIMIT}", &format_gb_label(sub.traffic_limit_bytes))
        .replace("{DATA_LEFT}", &left)
        .replace("{DAYS_LEFT}", &format_days_left(sub))
        .replace("{PROTOCOL}", &ib.protocol)
        .replace("{TRANSPORT}", transport)
        .replace("{STATUS}", status)
}

fn valid_split_profile(p: &Profile) -> bool {
    let extra = object(&p.extra);
    !p.mux_enabled
        && !p.allow_insecure
        && p.security != "none"
        && matches!(p.xhttp_mode.as_str(), "" | "stream-up" | "packet-up")
        && p.alpn.first().is_none_or(|first| first == "h2")
        && crate::split_pair::valid_tuning(&extra)
        && extra.get("downloadSettings").is_none()
        && extra.get("download_settings").is_none()
}

fn merge_xhttp_options(tr: &mut Value, extra: &Value) {
    if let Some(fields) = extra.as_object() {
        for (key, value) in fields {
            match key.as_str() {
                "xmux" => tr["xmux"] = value.clone(),
                "xPaddingBytes" | "x_padding_bytes" => tr["xPaddingBytes"] = value.clone(),
                _ => tr["extra"][key] = value.clone(),
            }
        }
    }
}

fn apply_with_address(
    ib: &InboundRecord,
    p: &Profile,
    sub: &SubscriptionProfile,
    status: &str,
    index: usize,
    address: &str,
) -> InboundRecord {
    let mut item = ib.clone();
    let mut rng = rand::thread_rng();
    item.share_host_override = Some(address.to_owned());
    "custom".clone_into(&mut item.share_address_strategy);
    item.port = p.port.unwrap_or(ib.port);
    item.sub_sort_order = i32::MIN.saturating_add(i32::try_from(index).unwrap_or(i32::MAX));
    let mut tls = object(&ib.tls_json);
    let mut tr = object(&ib.transport_json);
    item.remark = format_remark(&p.remark, ib, &tr, sub, status);
    if let Some(sni) = p.sni.choose(&mut rng) {
        tls["server_names"] = json!([sni]);
        tls["server_name"] = json!(sni);
    }
    let is_reality = tls["security"] == "reality" || tls.get("public_key").is_some();
    if !p.security.is_empty() && !is_reality {
        tls["security"] = json!(p.security);
        tls["enabled"] = json!(p.security == "tls");
    }
    if p.allow_insecure && !is_reality {
        tls["allow_insecure"] = json!(true);
    }
    if !p.fingerprint.is_empty() {
        tls["fingerprint"] = json!(p.fingerprint);
    }
    if !p.alpn.is_empty() {
        tls["alpn"] = json!(p.alpn);
    }
    if !p.path.is_empty() {
        tr["path"] = json!(p.path);
    }
    if !p.service_name.is_empty() {
        tr["service_name"] = json!(p.service_name);
    }
    if !p.xhttp_mode.is_empty() {
        tr["mode"] = json!(p.xhttp_mode);
    }
    if tr.get("download_settings").is_some_and(Value::is_object) {
        if let Some(dl_addr) = p.download_addresses.choose(&mut rng) {
            tr["download_settings"]["server"] = json!(dl_addr);
        }
        if !p.download_sni.trim().is_empty() {
            tr["download_settings"]["server_name"] = json!(p.download_sni.trim());
        }
        if let Some(dl_port) = p.download_port {
            tr["download_settings"]["port"] = json!(dl_port);
        }
    }
    if !p.extra.trim().is_empty()
        && let Ok(extra_val) = serde_json::from_str::<Value>(p.extra.trim())
        && extra_val.is_object()
    {
        if tr["type"] == "xhttp" {
            merge_xhttp_options(&mut tr, &extra_val);
        } else {
            tr["extra"] = extra_val;
        }
    }
    if p.use_sni_as_host {
        let sni = crate::config_gen::parse_csv_or_array(&tls, "server_names", "server_name");
        tr["host"] = json!(sni.first().map_or(address, String::as_str));
    } else if let Some(host) = p.http_hosts.choose(&mut rng) {
        tr["host"] = json!(host);
    }
    if p.mux_enabled {
        tr["mux"] = json!({
            "enabled": true,
            "concurrency": p.mux_concurrency.unwrap_or(8),
        });
    }
    let fp_pk = p.fragment_packets.trim();
    let fp_ln = p.fragment_length.trim();
    let fp_iv = p.fragment_interval.trim();
    if !fp_pk.is_empty() || !fp_ln.is_empty() || !fp_iv.is_empty() {
        tr["fragment"] = json!({
            "packets": if fp_pk.is_empty() { "tlshello" } else { fp_pk },
            "length": if fp_ln.is_empty() { "100-200" } else { fp_ln },
            "interval": if fp_iv.is_empty() { "10-20" } else { fp_iv },
        });
    }
    item.tls_json = tls.to_string();
    item.transport_json = tr.to_string();
    item
}

fn apply(
    ib: &InboundRecord,
    p: &Profile,
    sub: &SubscriptionProfile,
    status: &str,
    index: usize,
) -> InboundRecord {
    let mut rng = rand::thread_rng();
    let Some(address) = p.addresses.choose(&mut rng) else {
        let mut item = ib.clone();
        item.is_enabled = false;
        return item;
    };
    apply_with_address(ib, p, sub, status, index, address)
}

pub fn expand(
    visible: &mut Vec<InboundRecord>,
    before: usize,
    node: Uuid,
    catalog: &Catalog,
    sub: &SubscriptionProfile,
    status: &str,
    seen: &mut HashSet<Uuid>,
) {
    for ib in visible.split_off(before) {
        if supported(&ib) {
            for (index, h) in catalog.hosts.iter().enumerate().filter(|(_, h)| {
                h.inbound_id == Some(ib.id)
                    && h.legacy_node_id.is_none_or(|id| id == node)
                    && h.profile.node_id.is_none_or(|id| id == node)
            }) {
                let p = &h.profile;
                if !p.disabled
                    && (p.statuses.is_empty() || p.statuses.iter().any(|s| s == status))
                    && seen.insert(h.id)
                {
                    let mut item = apply(&ib, p, sub, status, index);
                    item.node_id = node;
                    visible.push(item);
                }
            }
        }
    }
}

pub fn expand_status_notices(
    inbounds: &[InboundRecord],
    catalog: &Catalog,
    sub: &SubscriptionProfile,
    status: &str,
) -> Vec<InboundRecord> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (index, h) in catalog.hosts.iter().enumerate() {
        let p = &h.profile;
        if p.disabled || p.statuses.is_empty() || !p.statuses.iter().any(|s| s == status) {
            continue;
        }
        let Some(ib_id) = h.inbound_id else {
            continue;
        };
        let Some(ib) = inbounds.iter().find(|i| i.id == ib_id && supported(i)) else {
            continue;
        };
        if seen.insert(h.id) {
            let mut item = apply(ib, p, sub, status, index);
            item.is_enabled = true;
            item.allow_all_users = true;
            out.push(item);
        }
    }
    out
}

#[derive(Debug, Serialize)]
pub struct PreviewPublishedItem {
    pub host_id: Option<Uuid>,
    pub inbound_id: Uuid,
    pub inbound_tag: String,
    pub remark: String,
    pub protocol: String,
    pub address: String,
    pub port: u16,
    pub uri: String,
}

#[derive(Debug, Serialize)]
pub struct PreviewExcludedItem {
    pub host_id: Option<Uuid>,
    pub inbound_id: Option<Uuid>,
    pub inbound_tag: String,
    pub remark: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
pub struct PreviewQuery {
    pub format: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct HostPreviewResponse {
    pub user_id: Uuid,
    pub username: String,
    pub effective_status: String,
    pub online_nodes: u32,
    pub selected_format: String,
    pub content_type: String,
    pub rendered_payload: String,
    pub response_headers: std::collections::BTreeMap<String, String>,
    pub formats: Value,
    pub published: Vec<PreviewPublishedItem>,
    pub excluded: Vec<PreviewExcludedItem>,
}

#[allow(clippy::too_many_arguments)]
fn build_excluded_preview(
    catalog: &Catalog,
    published_host_ids: &HashSet<Uuid>,
    incompatible_host_ids: &HashSet<Uuid>,
    all_inbounds: &[InboundRecord],
    bindings: &[didvan_shared::UserInboundBinding],
    assigned_nodes: &[Uuid],
    user_id: Uuid,
    eff_status: &str,
) -> Vec<PreviewExcludedItem> {
    let mut excluded = Vec::new();
    for h in &catalog.hosts {
        if published_host_ids.contains(&h.id) {
            continue;
        }
        let ib = h
            .inbound_id
            .and_then(|id| all_inbounds.iter().find(|i| i.id == id));
        let tag = ib.map_or_else(|| "—".to_owned(), |i| i.tag.clone());
        let reason = if incompatible_host_ids.contains(&h.id) {
            "incompatible_with_format"
        } else if h.profile.disabled {
            "disabled_host"
        } else if ib.is_none() {
            "missing_inbound"
        } else if !h.profile.statuses.is_empty()
            && !h.profile.statuses.iter().any(|s| s == eff_status)
        {
            "status_mismatch"
        } else if !matches!(eff_status, "active" | "on_hold") {
            "user_inactive"
        } else if let Some(ib_ref) = ib {
            if !ib_ref.is_enabled {
                "inbound_disabled"
            } else if !crate::config_gen::is_user_allowed_on_inbound(ib_ref, user_id, bindings) {
                "user_not_permitted"
            } else if h
                .legacy_node_id
                .is_some_and(|nid| !assigned_nodes.contains(&nid))
            {
                "legacy_node_mismatch"
            } else {
                "node_offline_or_unconfirmed"
            }
        } else {
            "missing_inbound"
        };
        excluded.push(PreviewExcludedItem {
            host_id: Some(h.id),
            inbound_id: h.inbound_id,
            inbound_tag: tag,
            remark: h.profile.remark.clone(),
            reason: reason.to_owned(),
        });
    }
    excluded
}

#[allow(clippy::too_many_lines)]
pub async fn preview(
    State(state): State<AppState>,
    auth: AuthContext,
    req_host: Option<ReqHost>,
    headers: HeaderMap,
    uri: Uri,
    Path(user_id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
) -> Result<Json<HostPreviewResponse>, ApiError> {
    auth.require_permission(&state, "hosts", false).await?;
    let selected_format = query
        .format
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("raw")
        .to_ascii_lowercase();
    if !matches!(
        selected_format.as_str(),
        "raw" | "base64" | "xray" | "singbox" | "clash" | "zurvan"
    ) {
        return Err(ApiError::BadRequest(
            "format must be one of raw, base64, xray, singbox, clash, or zurvan".to_owned(),
        ));
    }
    let user = state
        .db
        .get_user_by_id(user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("User not found".into()))?;
    let sub = state
        .db
        .get_subscription_by_token(&user.sub_token)
        .await?
        .ok_or_else(|| ApiError::NotFound("Subscription not found".into()))?;
    let eff_status = super::subscriptions::effective_status(&sub);
    let catalog = super::resilience::catalog_for(&state, sub.id).await?;
    let all_inbounds = state.db.list_inbounds().await?;
    let bindings = state.db.list_all_user_inbound_bindings().await?;
    let panel_host = super::subscriptions::resolve_panel_host(
        req_host.as_ref().map(|h| h.0.as_str()),
        &headers,
        &uri,
    );
    let (mut effective_inbounds, online_nodes) =
        super::subscriptions::resolve_subscription_inbounds(&state, &sub, eff_status).await?;
    if matches!(eff_status, "active" | "on_hold") {
        effective_inbounds.retain(|ib| {
            ib.is_enabled && crate::config_gen::is_user_allowed_on_inbound(ib, sub.id, &bindings)
        });
    }
    effective_inbounds.sort_by_key(|i| i.sub_sort_order);
    let formats = super::resilience::coverage(&catalog, &effective_inbounds);
    let mut format_inbounds = Vec::new();
    let mut incompatible_host_ids = HashSet::new();
    for ib in &effective_inbounds {
        if super::payload::supports(ib, &selected_format) {
            format_inbounds.push(ib.clone());
        } else if let Some(h) = super::resilience::source(&catalog, ib) {
            incompatible_host_ids.insert(h.id);
        }
    }
    let (content_type, rendered_payload) = if format_inbounds.is_empty() {
        ("text/plain; charset=utf-8", String::new())
    } else {
        super::subscriptions::render_payload(
            &selected_format,
            &panel_host,
            &sub,
            &format_inbounds,
            &bindings,
        )
    };
    let sub_settings = super::subscriptions::load_sub_settings(&state).await;
    let response_headers = super::subscriptions::build_sub_headers(
        &sub,
        content_type,
        sub_settings.update_interval_hours,
        &sub_settings,
    );
    let uris =
        crate::share_uri::build_share_uris(&panel_host, None, &sub, &format_inbounds, &bindings);
    let mut published = Vec::new();
    for (ib, item) in format_inbounds.iter().zip(uris.iter()) {
        let host_id = super::resilience::source(&catalog, ib).map(|h| h.id);
        published.push(PreviewPublishedItem {
            host_id,
            inbound_id: ib.id,
            inbound_tag: ib.tag.clone(),
            remark: if ib.remark.trim().is_empty() {
                item.tag.clone()
            } else {
                ib.remark.clone()
            },
            protocol: ib.protocol.clone(),
            address: ib
                .share_host_override
                .clone()
                .unwrap_or_else(|| panel_host.clone()),
            port: ib.port,
            uri: item.uri.clone(),
        });
    }
    let published_host_ids: HashSet<Uuid> = published.iter().filter_map(|p| p.host_id).collect();
    let assigned_nodes = state.db.user_nodes(sub.id).await?;
    let excluded = build_excluded_preview(
        &catalog,
        &published_host_ids,
        &incompatible_host_ids,
        &all_inbounds,
        &bindings,
        &assigned_nodes,
        sub.id,
        eff_status,
    );
    Ok(Json(HostPreviewResponse {
        user_id: sub.id,
        username: sub.username,
        effective_status: eff_status.to_owned(),
        online_nodes,
        selected_format,
        content_type: content_type.to_owned(),
        rendered_payload,
        response_headers,
        formats,
        published,
        excluded,
    }))
}

#[cfg(test)]
mod split_tests {
    use super::*;
    use crate::share_uri::tests::base_inbound;

    #[test]
    fn split_host_tuning_overrides_upload_only_and_preserves_download() {
        let mut ib = base_inbound("vless", 443);
        ib.transport_json = json!({
            "type":"xhttp","mode":"stream-up","path":"/upload","xPaddingBytes":"150-900",
            "xmux":{"maxConnections":1},"extra":{"noGRPCHeader":true},
            "download_settings":{"server":"192.0.2.2","path":"/download","port":8443,
                "xmux":{"maxConcurrency":"4-8"},"xPaddingBytes":"200-300"}
        })
        .to_string();
        let sub = SubscriptionProfile {
            id: Uuid::new_v4(),
            username: "demo".into(),
            email: None,
            status: "active".into(),
            traffic_limit_bytes: 0,
            traffic_used_bytes: 0,
            expire_at: None,
            ip_limit: 0,
            sub_token: String::new(),
            created_at: Utc::now(),
        };
        let profile = Profile {
            extra: json!({"xmux":{"maxConcurrency":"2-5"},"xPaddingBytes":"120-600"}).to_string(),
            download_port: Some(9443),
            ..Profile::default()
        };
        let item = apply_with_address(&ib, &profile, &sub, "active", 0, "192.0.2.1");
        let tr = object(&item.transport_json);
        assert_eq!(tr["xPaddingBytes"], "120-600");
        assert_eq!(tr["xmux"], json!({"maxConcurrency":"2-5"}));
        assert_eq!(tr["extra"]["noGRPCHeader"], true);
        let dl = &tr["download_settings"];
        assert_eq!(dl["port"], 9443);
        assert_eq!(dl["xmux"]["maxConcurrency"], "4-8");
        assert_eq!(dl["path"], "/download");
        assert_eq!(dl["xPaddingBytes"], "200-300");
    }
}
