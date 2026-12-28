use didvan_shared::{AlertSeverity, SplitDnsConfig, ZurvanDynamicUser};
use serde_json::Value;
use uuid::Uuid;

use crate::config_gen::{
    default_split_dns, derive_live_credential, normalize_zurvan_protocol, synthesize_zurvan_toml,
};
use crate::error::ApiError;
use crate::state::AppState;

const DNS_SETTINGS_KEY: &str = "split_dns_config";

pub(crate) fn valid_dns_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn validate_reality(tls: &Value) -> Result<(), ApiError> {
    use crate::config_gen::{json_str, parse_csv_or_array, split_host_port};
    use base64::Engine;
    let key = json_str(tls, "private_key").unwrap_or_default();
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(key)
        .map_err(|_| ApiError::BadRequest("invalid REALITY key encoding".into()))?;
    let public = crate::share_uri::derive_x25519_public_b64url(key)
        .ok_or_else(|| ApiError::BadRequest("invalid REALITY key".into()))?;
    if raw.iter().all(|b| *b == 0) || json_str(tls, "public_key").is_some_and(|s| s != public) {
        return Err(ApiError::BadRequest(
            "invalid or inconsistent REALITY key pair".into(),
        ));
    }
    let names = parse_csv_or_array(tls, "server_names", "server_name");
    let ids = parse_csv_or_array(tls, "short_ids", "short_id");
    let (host, port) = split_host_port(json_str(tls, "dest").unwrap_or_default(), 443);
    if names.is_empty()
        || names.len() > 16
        || names
            .iter()
            .any(|name| !valid_dns_name(name) || name.parse::<std::net::IpAddr>().is_ok())
        || port == 0
        || (!valid_dns_name(&host) && host.parse::<std::net::IpAddr>().is_err())
    {
        return Err(ApiError::BadRequest(
            "REALITY requires a valid destination and server names".into(),
        ));
    }
    if ids.is_empty()
        || ids.len() > 256
        || ids.iter().any(|s| {
            s.len() > 16 || !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit())
        })
    {
        return Err(ApiError::BadRequest(
            "REALITY requires nonempty even-length hex short IDs up to 16 digits".into(),
        ));
    }
    Ok(())
}

pub fn validate_managed(protocol: &str, tls_json: &str) -> Result<(), ApiError> {
    let bad = || ApiError::BadRequest("invalid managed VLESS security settings".into());
    let tls: Value = serde_json::from_str(tls_json).map_err(|_| bad())?;
    if protocol != "vless"
        || !tls.is_object()
        || tls.get("allow_insecure").and_then(Value::as_bool) == Some(true)
    {
        return Err(bad());
    }
    let enabled = tls.get("enabled").map(Value::as_bool);
    let security = tls.get("security").map_or(Some(""), Value::as_str);
    match security {
        Some("reality") if enabled.is_none_or(|v| v == Some(true)) => validate_reality(&tls),
        Some("none" | "" | "tls")
            if !tls.get("private_key").is_some_and(Value::is_string)
                && !tls.get("public_key").is_some_and(Value::is_string)
                && enabled.is_none_or(|v| v == Some(security == Some("tls"))) =>
        {
            Ok(())
        }
        _ => Err(bad()),
    }
}

pub fn managed() -> bool {
    std::env::var_os("ZURVAN_LEDGER").is_some() || didvan_zurvan::external_core()
}

pub(crate) async fn node_inbounds(
    state: &AppState,
    node: Uuid,
    local: Uuid,
) -> Result<Vec<didvan_shared::InboundRecord>, ApiError> {
    let mut inbounds = state.db.list_inbounds().await?;
    if node == local {
        let excluded = state.db.local_excluded_inbounds().await?;
        inbounds.retain(|i| crate::split_pair::select(i, node, !excluded.contains(&i.id)));
    } else {
        let edges = state.db.edge_inbounds(node).await?;
        inbounds.retain(|i| {
            crate::split_pair::select(i, node, edges.contains(&i.id) && i.protocol == "vless")
        });
    }
    Ok(inbounds)
}

#[allow(clippy::too_many_lines)]
pub async fn policy(
    state: &AppState,
    node: Uuid,
    ledger: Uuid,
) -> Result<(didvan_shared::AgentSyncResponse, crate::state::Lease), ApiError> {
    let local = state.db.ensure_local_node().await?;
    let mut inbounds = node_inbounds(state, node, local).await?;
    if node != local
        && state
            .db
            .controls()
            .await?
            .iter()
            .any(|c| c.id == node && c.blocked())
    {
        inbounds.clear();
    }
    let logical = inbounds.clone();
    for ib in inbounds.iter_mut().filter(|ib| ib.is_enabled) {
        crate::split_pair::materialize(state, ib, node)?;
    }
    let allocations = state.db.allocations(node).await?;
    let mut outbounds = state.db.list_outbounds().await?;
    outbounds.retain(|ob| ob.node_ids.is_empty() || ob.node_ids.contains(&node));
    let mut rules = state.db.list_routing_rules().await?;
    rules.retain(|rl| rl.node_ids.is_empty() || rl.node_ids.contains(&node));
    let rule_sets = state.db.list_rule_sets().await?;
    let (users, bindings, rates) = if allocations.is_empty() {
        (Vec::new(), Vec::new(), Default::default())
    } else {
        let mut users = state.db.list_users().await?;
        users.retain(|u| allocations.contains_key(&u.id));
        let bindings = state.db.list_all_user_inbound_bindings().await?;
        (users, bindings, state.db.rates().await?)
    };
    let dns = match state.db.get_setting(DNS_SETTINGS_KEY).await? {
        Some(raw) => {
            serde_json::from_str::<SplitDnsConfig>(&raw).unwrap_or_else(|_| default_split_dns())
        }
        None => default_split_dns(),
    };
    let mut grants = std::collections::BTreeMap::new();
    for ib in inbounds.iter().filter(|i| i.is_enabled) {
        if managed() || node != local {
            validate_managed(&ib.protocol, &ib.tls_json)?;
        }
        for u in crate::config_gen::matching_users(ib, &users, &bindings) {
            let allocation = &allocations[&u.id];
            let entry = grants
                .entry(u.username.clone())
                .or_insert_with(|| didvan_shared::Grant {
                    rates: std::collections::BTreeMap::new(),
                    raw_limit: rates
                        .limits
                        .get(&u.id)
                        .map(|cap| allocation.raw_ceiling(*cap)),
                    account: u.id,
                    epoch: allocation.epoch,
                    limit: allocation.ceiling(u.traffic_limit_bytes),
                    expires: u.expire_at.map(|t| t.timestamp()),
                    inbounds: Vec::new(),
                });
            entry
                .rates
                .insert(ib.tag.clone(), rates.resolve(u.id, ib.id, node));
        }
    }
    for grant in grants.values_mut() {
        if grant.raw_limit.is_none() && grant.rates.values().all(|r| *r == 100) {
            grant.inbounds = grant.rates.keys().cloned().collect();
            grant.rates.clear();
        }
    }
    let config_toml = synthesize_zurvan_toml(
        &inbounds,
        &outbounds,
        &rules,
        &rule_sets,
        &dns,
        &users,
        &bindings,
        if didvan_zurvan::external_core() {
            "http://0.0.0.0:9090"
        } else {
            state.zurvan.api.base_url()
        },
        None,
    );
    let ttl = std::env::var("DIDVAN_LEASE_SECONDS")
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(60)
        .clamp(15, 120);
    let authorization = if node == local {
        ttl
    } else {
        std::env::var("DIDVAN_EDGE_LEASE_SECONDS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|v| (ttl..=3600).contains(v))
            .unwrap_or(ttl)
    };
    let doc = didvan_shared::AgentSyncResponse {
        previous_lease: Uuid::nil(),
        lease_id: Uuid::new_v4(),
        config_toml,
        ledger,
        grants,
        until: chrono::Utc::now().timestamp() + authorization,
    };
    let lease = crate::state::Lease::new(
        &doc,
        &logical,
        std::time::Duration::from_secs(ttl.unsigned_abs()),
    );
    Ok((doc, lease))
}

pub async fn synthesize_current_config(state: &AppState) -> Result<String, ApiError> {
    let id = state.db.ensure_local_node().await?;
    Ok(policy(state, id, Uuid::nil()).await?.0.config_toml)
}

pub async fn reserve_policy(
    state: &AppState,
    node: Uuid,
    parent: Option<Uuid>,
    doc: &mut didvan_shared::AgentSyncResponse,
) -> Result<(), ApiError> {
    let previous =
        parent.ok_or_else(|| ApiError::Conflict("upgrade core before renewal".into()))?;
    if !state
        .db
        .offer_policy(node, doc.ledger, previous, doc.lease_id)
        .await?
    {
        state.applied.remove(&node);
        state.pending.remove(&node);
        return Err(ApiError::Conflict(
            "controller and ledger policy history diverged".into(),
        ));
    }
    doc.previous_lease = previous;
    Ok(())
}

pub async fn renew_local(
    state: &AppState,
    ledger: Uuid,
    parent: Option<Uuid>,
) -> Result<i64, ApiError> {
    let id = state.db.ensure_local_node().await?;
    state.db.pin_ledger(id, ledger).await?;
    let (mut doc, lease) = policy(state, id, ledger).await?;
    doc.config_toml = state.zurvan.api.local_config(&doc.config_toml, true)?;
    reserve_policy(state, id, parent, &mut doc).await?;
    let gen_id = state.zurvan.api.apply_policy(&doc).await?;
    if !state.db.confirm_policy(id, doc.lease_id).await? {
        return Err(ApiError::Conflict("policy confirmation superseded".into()));
    }
    state.applied.insert(id, lease);
    Ok(i64::try_from(gen_id).unwrap_or(i64::MAX))
}

pub async fn apply_local(state: &AppState) -> Result<i64, ApiError> {
    let snapshot = state.zurvan.api.snapshot().await?;
    if !snapshot.durable {
        return Err(ApiError::Conflict("core has no persistent ledger".into()));
    }
    renew_local(state, snapshot.runtime_id, snapshot.applied_lease).await
}

fn io_error(err: &std::io::Error) -> ApiError {
    ApiError::Internal(format!("cannot persist core config: {err}"))
}

pub fn stage_config(state: &AppState, config: &str) -> Result<tempfile::NamedTempFile, ApiError> {
    use std::io::Write;
    let config = state.zurvan.api.local_config(config, managed())?;
    let path = std::path::Path::new(state.zurvan.supervisor.config_path());
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| io_error(&e))?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| io_error(&e))?;
    file.write_all(config.as_bytes())
        .map_err(|e| io_error(&e))?;
    file.as_file().sync_all().map_err(|e| io_error(&e))?;
    Ok(file)
}

pub fn commit(state: &AppState, file: tempfile::NamedTempFile) -> Result<(), ApiError> {
    file.persist(state.zurvan.supervisor.config_path())
        .map_err(|e| io_error(&e.error))?;
    Ok(())
}

pub async fn persist_users(state: &AppState) -> Result<(), ApiError> {
    let config = synthesize_current_config(state).await?;
    commit(state, stage_config(state, &config)?)
}

pub async fn reload(state: &AppState, config: &str) -> Result<i64, ApiError> {
    let file = stage_config(state, config)?;
    if managed() {
        let generated = synthesize_current_config(state).await?;
        if generated != config {
            return Err(ApiError::Conflict(
                "edit the managed resources instead of injecting a raw config".into(),
            ));
        }
        let generation = apply_local(state).await?;
        commit(state, file)?;
        return Ok(generation);
    }
    let generation = state.zurvan.api.trigger_reload(config).await?;
    commit(state, file)?;
    Ok(i64::try_from(generation).unwrap_or(i64::MAX))
}

pub async fn auto_sync_zurvan(
    state: &AppState,
    author_admin_id: Option<Uuid>,
    summary: &str,
) -> Result<(), ApiError> {
    let lock = state.config_lock.lock().await;
    sync_locked(state, author_admin_id, summary, &lock).await
}

pub(crate) async fn sync_locked(
    state: &AppState,
    author_admin_id: Option<Uuid>,
    summary: &str,
    _lock: &tokio::sync::MutexGuard<'_, ()>,
) -> Result<(), ApiError> {
    state.db.set_setting("managed_config", "true").await?;
    let config_toml = synthesize_current_config(state).await?;
    let generation = reload(state, &config_toml).await?;
    state
        .db
        .insert_config_revision(generation, &config_toml, author_admin_id, summary)
        .await?;
    let _ = sync_hy2_port_hopping_nft(state).await;
    state.events.publish_alert(
        AlertSeverity::Info,
        "Zurvan Config Synced",
        format!("{summary} (gen {generation})"),
    );
    Ok(())
}

async fn sync_hy2_port_hopping_nft(state: &AppState) -> Result<(), ()> {
    use std::fmt::Write;
    let inbounds = state.db.list_inbounds().await.map_err(|_| ())?;
    let mut redirects: Vec<(String, u16)> = Vec::new();
    for ib in inbounds
        .iter()
        .filter(|i| i.is_enabled && i.protocol == "hysteria2")
    {
        if let Ok(settings) = serde_json::from_str::<Value>(&ib.settings_json)
            && let Some(raw_hop) = settings
                .get("port_hopping")
                .or_else(|| settings.get("ports"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            for range in raw_hop.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if range.chars().all(|c| c.is_ascii_digit() || c == '-') {
                    redirects.push((range.to_owned(), ib.port));
                }
            }
        }
    }
    if redirects.is_empty() {
        return Ok(());
    }
    let mut script = String::from(
        "table inet didvan_hy2_hop\ndelete table inet didvan_hy2_hop\ntable inet didvan_hy2_hop {\n  chain prerouting {\n    type nat hook prerouting priority dstnat; policy accept;\n",
    );
    for (range, port) in redirects {
        let _ = writeln!(script, "    udp dport {range} redirect to :{port}");
    }
    script.push_str("  }\n}\n");

    let mut child = tokio::process::Command::new("nft")
        .arg("-f")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| ())?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(script.as_bytes()).await;
    }
    let _ = child.wait().await;
    Ok(())
}

pub async fn sync_user_live_add(state: &AppState, user_id: Uuid) -> Result<(), ApiError> {
    let user = state
        .db
        .get_user_by_id(user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".into()))?;
    if managed() {
        for node in state.db.user_nodes(user_id).await? {
            let (doc, _) = policy(state, node, Uuid::nil()).await?;
            if !doc.grants.contains_key(&user.username) {
                return Err(ApiError::BadRequest(
                    "no eligible enabled inbound on selected node".into(),
                ));
            }
        }
        apply_local(state).await?;
        persist_users(state).await?;
        state.db.acknowledge_revocation(&user.username).await?;
        return Ok(());
    }
    let inbounds = state.db.list_inbounds().await?;
    let bindings = state.db.user_inbound_bindings(user.id).await?;
    let mut assigned = false;
    for ib in inbounds.iter().filter(|i| i.is_enabled) {
        if crate::config_gen::matching_users(ib, std::slice::from_ref(&user), &bindings).is_empty()
        {
            continue;
        }
        assigned = true;
        let proto = normalize_zurvan_protocol(&ib.protocol);
        let settings: Value = serde_json::from_str(&ib.settings_json).unwrap_or(Value::Null);
        let credential =
            derive_live_credential(proto, &settings, &ib.tag, user.id, &user.sub_token);
        let dyn_user = ZurvanDynamicUser {
            id: user.username.clone(),
            inbound_tag: ib.tag.clone(),
            credential,
        };
        state.zurvan.api.add_user(&dyn_user).await?;
    }
    if !assigned {
        return Err(ApiError::BadRequest(
            "no eligible enabled inbound for this user".into(),
        ));
    }
    persist_users(state).await?;
    state.db.acknowledge_revocation(&user.username).await?;
    Ok(())
}

pub async fn sync_user_live_remove(state: &AppState, username: &str) -> Result<(), ApiError> {
    let snapshot = persist_users(state).await;
    state.zurvan.api.remove_user(username).await?;
    if managed() {
        apply_local(state).await?;
    }
    snapshot?;
    state.db.acknowledge_revocation(username).await?;
    Ok(())
}

pub async fn drain_revocations(state: &AppState) -> Result<(), ApiError> {
    let pending = state.db.pending_revocations().await?;
    if !pending.is_empty() {
        let snapshot = persist_users(state).await;
        if managed() {
            apply_local(state).await?;
        }
        for name in pending {
            state.zurvan.api.remove_user(&name).await?;
            if snapshot.is_ok() {
                state.db.acknowledge_revocation(&name).await?;
                state.events.publish_alert(
                    AlertSeverity::Warning,
                    "Access Revoked",
                    format!("Revoked access for {name}"),
                );
            }
        }
        snapshot?;
    }
    Ok(())
}

pub async fn rollback_creation(state: &AppState, id: Uuid, name: &str) -> Result<(), ApiError> {
    state.db.abort_provisioning(id).await?;
    sync_user_live_remove(state, name).await
}
