mod validation;

pub(crate) use validation::{valid_tuning, validate_split};

use didvan_shared::InboundRecord;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::config_gen::{json_str, parse_csv_or_array};
use crate::error::ApiError;
use crate::state::{AppState, Lease};

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pair {
    pub upload: Uuid,
    pub download: Uuid,
}

impl Pair {
    pub fn contains(self, node: Uuid) -> bool {
        self.upload == node || self.download == node
    }
}

fn invalid() -> ApiError {
    ApiError::BadRequest("Split-IP requires two different registered nodes in managed mode".into())
}

pub(crate) fn pair(ib: &InboundRecord) -> Option<Pair> {
    let tr = serde_json::from_str::<Value>(&ib.transport_json).ok()?;
    serde_json::from_value(tr.get("node_pair")?.clone()).ok()
}

pub(crate) async fn validate(state: &AppState, tr: &Value) -> Result<(), ApiError> {
    if json_str(tr, "type").is_some_and(|t| t.eq_ignore_ascii_case("xhttp-pair")) {
        return Err(invalid());
    }
    let Some(value) = tr.get("node_pair") else {
        return Ok(());
    };
    let spec: Pair = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
    if !crate::sync::managed()
        || tr["type"] != "xhttp"
        || !tr["download_settings"].is_object()
        || spec.upload == spec.download
        || state
            .db
            .list_nodes()
            .await?
            .iter()
            .filter(|n| spec.contains(n.id))
            .count()
            != 2
    {
        return Err(invalid());
    }
    Ok(())
}

pub(crate) fn select(ib: &InboundRecord, node: Uuid, default: bool) -> bool {
    pair(ib).map_or(default, |p| p.contains(node))
}

pub(crate) fn download_port(tr: &Value) -> Option<u16> {
    tr["download_settings"]["port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
}

pub(crate) fn materialize(
    state: &AppState,
    ib: &mut InboundRecord,
    node: Uuid,
) -> Result<(), ApiError> {
    let Some(spec) = pair(ib) else {
        return Ok(());
    };
    let mut tr = serde_json::from_str::<Value>(&ib.transport_json).map_err(|_| invalid())?;
    let token = state
        .vault
        .pair_token(&Lease::profile(ib))
        .map_err(didvan_db::DbError::from)?;
    let incoming = node == spec.download;
    let role = if incoming { "download" } else { "upload" };
    let mut tls: Value = serde_json::from_str(&ib.tls_json).map_err(|_| invalid())?;
    let download_tls = tls.as_object_mut().ok_or_else(invalid)?.remove("download");
    if incoming {
        let name = parse_csv_or_array(&tls, "server_names", "server_name")
            .into_iter()
            .next()
            .ok_or_else(invalid)?;
        tr["owner"] = json!({"server":ib.share_host_override,"port":ib.port,"server_name":name});
        if tls["security"] == "reality" {
            tr["owner"]["public_key"] = json!(
                json_str(&tls, "private_key")
                    .and_then(crate::share_uri::derive_x25519_public_b64url)
                    .ok_or_else(invalid)?
            );
            tr["owner"]["short_id"] = json!(
                parse_csv_or_array(&tls, "short_ids", "short_id")
                    .first()
                    .ok_or_else(invalid)?
            );
        }
        if let Some(other) = download_tls {
            tls = other;
        }
        if let Some(port) = download_port(&tr) {
            ib.port = port;
        }
        if let Some(path) = tr["download_settings"].get("path").cloned()
            && path != tr["path"]
        {
            tr["owner"]["path"] = tr["path"].clone();
            tr["path"] = path;
        }
        if !matches!(ib.listen.as_str(), "0.0.0.0" | "::") {
            json_str(&tr["download_settings"], "server")
                .ok_or_else(invalid)?
                .clone_into(&mut ib.listen);
        }
    }
    ib.tls_json = tls.to_string();
    tr["type"] = json!("xhttp-pair");
    tr["role"] = json!(role);
    tr["token"] = json!(token);
    ib.transport_json = tr.to_string();
    "{}".clone_into(&mut ib.settings_json);
    Ok(())
}
