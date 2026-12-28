use std::{net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, Method, Uri, header},
    response::Response,
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use didvan_db::DbError;
use didvan_shared::AdminRole;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;

use super::subscriptions::{LinkOrigin, SubFormatQuery, effective_status, render_download};
use crate::{auth::AuthContext, error::ApiError, state::AppState};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    listen: Option<SocketAddr>,
    key_file: PathBuf,
    bases: Vec<String>,
}

pub struct LegacyLinks {
    signer: Hmac<Sha256>,
    fingerprint: String,
    bases: Vec<(String, String)>,
}

impl std::fmt::Debug for LegacyLinks {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("LegacyLinks")
    }
}

impl LegacyLinks {
    fn identity(&self, token: &str) -> Option<(i64, i64)> {
        if token.len() > 128 {
            return None;
        }
        let (payload, signature) = token.split_once('.')?;
        let mut mac = self.signer.clone();
        mac.update(payload.as_bytes());
        mac.verify_slice(&URL_SAFE_NO_PAD.decode(signature).ok()?)
            .ok()?;
        let bytes = URL_SAFE_NO_PAD.decode(payload).ok()?;
        let mut fields = std::str::from_utf8(&bytes).ok()?.split(',');
        if !matches!(fields.next()?, "v3" | "v2") {
            return None;
        }
        let id = fields.next()?.parse().ok()?;
        let issued = fields.next()?.parse().ok()?;
        (fields.next().is_none() && id > 0 && issued <= Utc::now().timestamp() + 1)
            .then_some((id, issued))
    }

    fn parse<'a>(
        &self,
        uri: &'a Uri,
        headers: &HeaderMap,
    ) -> Option<(&'a str, Option<&'static str>)> {
        let host = headers.get(header::HOST)?.to_str().ok()?;
        let path = uri.path().strip_suffix('/').unwrap_or(uri.path());
        let (prefix, tail) = path.rsplit_once('/')?;
        let (prefix, token, format) = if tail.contains('.') {
            (prefix, tail, None)
        } else {
            let (base, token) = prefix.rsplit_once('/')?;
            let format = match tail {
                "links" => "raw",
                "links_base64" => "base64",
                "sing_box" => "singbox",
                "clash" | "clash_meta" => "clash",
                "xray" => "xray",
                _ => return None,
            };
            (base, token, Some(format))
        };
        self.bases
            .iter()
            .any(|(authority, path)| host.eq_ignore_ascii_case(authority) && path == prefix)
            .then_some((token, format))
    }
}

fn base(value: &str) -> Option<(String, String)> {
    let uri = value.parse::<Uri>().ok()?;
    let authority = uri.authority()?.as_str();
    let path = uri.path().trim_end_matches('/');
    if uri.scheme_str() != Some("https")
        || authority.contains(['@', '*'])
        || uri.query().is_some()
        || path.is_empty()
        || path.split('/').skip(1).any(|s| {
            s.is_empty()
                || matches!(s, "." | "..")
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        })
    {
        return None;
    }
    Some((authority.to_owned(), path.to_owned()))
}

pub async fn configure(state: &mut AppState, path: PathBuf) -> Option<()> {
    let cfg: Config = serde_json::from_slice(&tokio::fs::read(path).await.ok()?).ok()?;
    let bases: Vec<_> = cfg.bases.iter().map(|s| base(s)).collect::<Option<_>>()?;
    if bases.is_empty()
        || bases.len() > 128
        || !cfg.key_file.is_absolute()
        || (cfg.listen.is_none() && bases.iter().any(|(_, path)| path != "/sub"))
    {
        return None;
    }
    let metadata = tokio::fs::metadata(&cfg.key_file).await.ok()?;
    if !metadata.is_file() || !(32..=1024).contains(&metadata.len()) {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return None;
        }
    }
    let key = tokio::fs::read(&cfg.key_file).await.ok()?;
    let fingerprint = format!("{:x}", Sha256::digest(&key));
    let matches: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM legacy_subscriptions WHERE key_sha256=?)")
            .bind(&fingerprint)
            .fetch_one(state.db.pool())
            .await
            .ok()?;
    if !matches
        || key.len() < 32
        || key.len() > 1024
        || key.contains(&b'\n')
        || key.contains(&b'\r')
    {
        return None;
    }
    state.legacy_links = Some(Arc::new(LegacyLinks {
        signer: Hmac::new_from_slice(&key).ok()?,
        fingerprint,
        bases,
    }));
    if let Some(addr) = cfg.listen {
        if !addr.ip().is_loopback() || addr.port() == 0 {
            return None;
        }
        let listener = TcpListener::bind(addr).await.ok()?;
        let router = Router::new().fallback_service(get(download).with_state(state.clone()));
        tokio::spawn(async move {
            if axum::serve(listener, router).await.is_err() {
                tracing::error!("legacy subscription listener stopped");
            }
        });
    }
    Some(())
}

fn unavailable() -> ApiError {
    ApiError::NotFound("subscription not found".into())
}

pub(crate) async fn download(
    State(state): State<AppState>,
    method: Method,
    mut headers: HeaderMap,
    uri: Uri,
    Query(mut query): Query<SubFormatQuery>,
) -> Result<Response, ApiError> {
    let links = state.legacy_links.as_ref().ok_or_else(unavailable)?;
    let (token, format) = links.parse(&uri, &headers).ok_or_else(unavailable)?;
    let (id, issued) = links.identity(token).ok_or_else(unavailable)?;
    if let Some(f) = format {
        query.format = Some(f.into());
    }
    let current: String = sqlx::query_scalar(
        "SELECT u.sub_token FROM legacy_subscriptions l JOIN users u ON u.id=l.user_id
        WHERE l.source_id=? AND l.key_sha256=? AND ? BETWEEN l.valid_from AND l.valid_through AND l.revoked_at IS NULL",
    )
    .bind(id)
    .bind(&links.fingerprint)
    .bind(issued)
    .fetch_optional(state.db.pool())
    .await
    .map_err(DbError::from)?
    .ok_or_else(unavailable)?;
    let sub = state
        .db
        .get_subscription_by_token(&current)
        .await?
        .ok_or_else(unavailable)?;
    if !matches!(effective_status(&sub), "active" | "on_hold") {
        return Err(unavailable());
    }
    headers.remove("x-forwarded-host");
    let response =
        render_download(&state, &headers, &uri, &query, &sub, LinkOrigin::PasarGuard).await?;
    if response.status().is_success() {
        let count = i64::from(method == Method::GET);
        let result = sqlx::query(
            "UPDATE legacy_subscriptions SET downloads=downloads+?1,
            last_used_at=CASE WHEN ?1=1 THEN unixepoch() ELSE last_used_at END
            WHERE source_id=?2 AND user_id=?3 AND revoked_at IS NULL AND EXISTS (SELECT 1 FROM users WHERE id=?3 AND sub_token=?4 AND status IN ('active','on_hold')
            AND (expire_at IS NULL OR unixepoch(expire_at)>unixepoch()) AND (traffic_limit_bytes=0 OR traffic_used_bytes<traffic_limit_bytes))",
        )
        .bind(count)
        .bind(id)
        .bind(sub.id.to_string())
        .bind(&current)
        .execute(state.db.pool())
        .await
        .map_err(DbError::from)?;
        if result.rows_affected() != 1 {
            return Err(unavailable());
        }
    }
    Ok(response)
}

pub async fn stats(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Value>, ApiError> {
    auth.require_role(AdminRole::SuperAdmin)?;
    let (remaining, downloads, users_30d, last): (i64, i64, i64, Option<i64>) = sqlx::query_as(
        "SELECT count(*) FILTER(WHERE revoked_at IS NULL),coalesce(sum(downloads),0),
        count(*) FILTER(WHERE revoked_at IS NULL AND last_used_at>=unixepoch('now','-30 days')),max(last_used_at) FROM legacy_subscriptions"
    )
    .fetch_one(state.db.pool())
    .await
    .map_err(DbError::from)?;
    Ok(Json(json!({
        "enabled": state.legacy_links.is_some(),
        "remaining": remaining,
        "downloads": downloads,
        "users_30d": users_30d,
        "last_used_at": last,
    })))
}
