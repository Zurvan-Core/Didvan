use super::{
    AppState, AuthContext, Cloud, Result, Uuid, Value, Worker, conflict, hex, invalid, json,
    worker_host,
};
use crate::{routes::proxy::validate_managed_inbound, sync::sync_locked};
use didvan_shared::{InboundRecord, UpsertInboundRequest};
use rcgen::{BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, KeyPair};
use std::path::PathBuf;
use tokio::sync::MutexGuard;

pub(super) fn origin() -> Option<String> {
    std::env::var("DIDVAN_WORKER_ORIGIN")
        .ok()
        .filter(|v| worker_host(v))
}

pub(super) fn token(host: &str) -> Result<String> {
    if origin().as_deref() != Some(host) {
        return Err(invalid(
            "Choose the configured local origin for automatic setup",
        ));
    }
    std::env::var("ZURVAN_WORKER_TOKEN")
        .ok()
        .filter(|v| hex(v, 64))
        .ok_or_else(|| invalid("Configure the local Worker secret first"))
}

fn issue(w: &Worker, pem: &str) -> std::result::Result<(String, String), rcgen::Error> {
    let signer = KeyPair::from_pem(pem)?;
    let mut ca = CertificateParams::new(Vec::<String>::new())?;
    ca.distinguished_name = DistinguishedName::new();
    ca.distinguished_name
        .push(DnType::CommonName, "Didvan Worker Origin");
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    let issuer = ca.self_signed(&signer)?;
    let leaf = CertificateParams::new(vec![w.origin.clone(), w.host.clone()])?;
    let key = KeyPair::generate()?;
    Ok((
        leaf.signed_by(&key, &issuer, &signer)?.pem(),
        key.serialize_pem(),
    ))
}

fn certificate(w: &Worker) -> Result<tempfile::TempDir> {
    let err = || invalid("Check the Worker signing key and shared certificate directory");
    let dir = std::env::var("DIDVAN_WORKER_CERT_DIR")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
        .ok_or_else(err)?;
    let pem = std::fs::read_to_string("/run/didvan-worker-ca.key").map_err(|_| err())?;
    let (leaf_pem, key) = issue(w, &pem).map_err(|_| err())?;
    let pair = tempfile::Builder::new()
        .prefix("worker-")
        .tempdir_in(dir)
        .map_err(|_| err())?;
    let crt = pair.path().join("tls.crt");
    let private = pair.path().join("tls.key");
    std::fs::write(&crt, leaf_pem).map_err(|_| err())?;
    std::fs::write(&private, key).map_err(|_| err())?;
    Ok(pair)
}

fn snapshot(row: &InboundRecord) -> Result<UpsertInboundRequest> {
    serde_json::to_value(row)
        .and_then(serde_json::from_value)
        .map_err(|_| invalid("Cannot read the existing inbound"))
}

pub(in crate::routes) async fn sync_inbound(
    state: &AppState,
    admin: Uuid,
    id: Uuid,
    previous: Option<&InboundRecord>,
    req: &UpsertInboundRequest,
    lock: &MutexGuard<'_, ()>,
) -> Result<()> {
    let action = if previous.is_some() {
        "updated"
    } else {
        "created"
    };
    let summary = format!("Inbound {action}: {}", req.tag);
    let result = sync_locked(state, Some(admin), &summary, lock).await;
    if result.is_ok()
        || !req.is_enabled
        || !serde_json::from_str::<Value>(&req.transport_json)
            .is_ok_and(|tr| tr["type"] == "worker-ws")
    {
        return result;
    }
    if let Some(old) = previous {
        state.db.update_inbound(id, &snapshot(old)?).await?;
    } else {
        state.db.delete_inbound(id).await?;
    }
    sync_locked(
        state,
        Some(admin),
        "Restore previous Worker inbound configuration",
        lock,
    )
    .await?;
    Err(conflict(
        "Core rejected the Worker inbound. Previous settings restored. Check the shared certificate and core secret",
    ))
}

fn matches_worker(row: &InboundRecord, w: &Worker) -> bool {
    row.port == 443
        && row.protocol == "vless"
        && !row.allow_all_users
        && serde_json::from_str::<Value>(&row.transport_json).is_ok_and(|tr| {
            tr["type"] == "worker-ws"
                && tr["host"] == w.host
                && tr["path"] == w.path
                && tr.get("node_pair").is_none()
        })
}

pub(super) async fn prepare(
    state: &AppState,
    auth: &AuthContext,
    cloud: &Cloud<'_>,
    w: &Worker,
) -> Result<()> {
    let secret = token(&w.origin)?;
    let lock = state.config_lock.lock().await;
    let local = state.db.ensure_local_node().await?;
    if state.db.has_port_conflict(443, None).await? {
        return Err(conflict("Port 443 already has an active inbound"));
    }
    let rows = state.db.list_inbounds().await?;
    let mut matching = rows
        .iter()
        .filter(|i| i.node_id == local && matches_worker(i, w));
    let previous = matching.next();
    if matching.next().is_some() {
        return Err(conflict("Multiple matching inbounds. Keep only one"));
    }
    let mut req = if let Some(old) = previous {
        snapshot(old)?
    } else {
        UpsertInboundRequest {
            tag: format!("worker-{}", w.id.simple()),
            remark: w.host.clone(),
            share_address_strategy: "custom".into(),
            share_host_override: Some(w.host.clone()),
            transport_json: json!({"type":"worker-ws","host":w.host,"path":w.path}).to_string(),
            sniff_enabled: false,
            allow_all_users: false,
            ..Default::default()
        }
    };
    req.is_enabled = true;
    "0.0.0.0".clone_into(&mut req.listen);
    let pair = certificate(w)?;
    let crt = pair.path().join("tls.crt");
    let key = pair.path().join("tls.key");
    req.tls_json = json!({"security":"tls","enabled":true,"server_name":w.host,
        "certificate_path":crt,"key_path":key,"alpn":["http/1.1"],"allow_insecure":false})
    .to_string();
    validate_managed_inbound(state, &req).await?;
    cloud.upload(w, false, Some(&secret)).await?;
    let id = if let Some(old) = previous {
        if !state.db.update_inbound(old.id, &req).await? {
            return Err(conflict("Inbound changed. Refresh and retry"));
        }
        old.id
    } else {
        state.db.create_inbound(local, &req).await?.id
    };
    sync_inbound(state, auth.admin.id, id, previous, &req, &lock).await?;
    let _ = pair.keep();
    Ok(())
}
