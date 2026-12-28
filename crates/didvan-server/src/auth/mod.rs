pub mod password;
pub mod rate_limit;
pub mod totp;

use std::collections::BTreeMap;

use axum::extract::FromRequestParts;
use axum::http::Method;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum_extra::extract::CookieJar;
use chrono::Utc;
use didvan_db::AdminRecord;
use didvan_shared::AdminRole;
use subtle::ConstantTimeEq;

use crate::error::ApiError;
use crate::state::AppState;

pub const SESSION_COOKIE_NAME: &str = "didvan_session";
pub const CSRF_HEADER_NAME: &str = "x-csrf-token";
pub const API_KEY_HEADER_NAME: &str = "x-api-key";

#[derive(Debug, Clone)]
pub struct AuthContext {
    pub edge: Option<uuid::Uuid>,
    pub scope: Option<String>,
    pub admin: AdminRecord,
    pub csrf_token: String,
    pub token_hash: String,
}

fn parent_section(section: &str) -> &'static str {
    match section {
        "users" | "subscriptions" | "templates" | "presets" => "clients",
        "nodes" | "inbounds" | "groups" | "cores" | "hosts" | "workers" => "fleet",
        "zurvan" | "config" | "routing" => "core",
        "monitoring" => "monitoring",
        _ => "system",
    }
}

fn lookup_profile_level<'a>(perms: &'a BTreeMap<String, String>, section: &str) -> &'a str {
    perms
        .get(section)
        .or_else(|| perms.get(parent_section(section)))
        .map_or("none", String::as_str)
}

fn default_level_for_role(role: AdminRole, section: &str) -> &'static str {
    if role == AdminRole::SuperAdmin {
        return "write";
    }
    match (role, section) {
        (
            AdminRole::Admin,
            "users" | "subscriptions" | "inbounds" | "groups" | "nodes" | "monitoring" | "core",
        )
        | (AdminRole::Reseller, "users" | "subscriptions") => "write",
        (AdminRole::Reseller, "inbounds" | "groups")
        | (
            AdminRole::ReadOnly,
            "users" | "subscriptions" | "inbounds" | "groups" | "nodes" | "monitoring",
        ) => "read",
        _ => "none",
    }
}

impl AuthContext {
    pub fn require_role(&self, min_role: AdminRole) -> Result<(), ApiError> {
        if self.admin.role >= min_role {
            Ok(())
        } else {
            Err(ApiError::Forbidden(format!(
                "role '{}' lacks required permission",
                self.admin.role.as_str()
            )))
        }
    }

    pub async fn require_permission(
        &self,
        state: &AppState,
        section: &str,
        write: bool,
    ) -> Result<(), ApiError> {
        if self.admin.role == AdminRole::SuperAdmin {
            return Ok(());
        }
        if let Some(perms) = state.db.admin_permissions(self.admin.id).await? {
            let level = lookup_profile_level(&perms, section);
            let allowed = if write {
                level == "write"
            } else {
                matches!(level, "read" | "write")
            };
            if allowed && self.admin.role >= AdminRole::Admin {
                return Ok(());
            }
            return Err(ApiError::Forbidden("Restricted by operator profile".into()));
        }
        let fallback = default_level_for_role(self.admin.role, section);
        let allowed = if write {
            fallback == "write"
        } else {
            matches!(fallback, "read" | "write")
        };
        if allowed {
            Ok(())
        } else {
            Err(ApiError::Forbidden(format!(
                "role '{}' lacks required permission",
                self.admin.role.as_str()
            )))
        }
    }

    pub async fn effective_permissions(
        &self,
        state: &AppState,
    ) -> Result<BTreeMap<String, String>, ApiError> {
        let sections = [
            "users",
            "subscriptions",
            "hosts",
            "inbounds",
            "groups",
            "nodes",
            "cores",
            "templates",
            "core",
            "monitoring",
            "system",
        ];
        let mut out = BTreeMap::new();
        if self.admin.role == AdminRole::SuperAdmin {
            for s in sections {
                out.insert(s.to_owned(), "write".to_owned());
            }
            return Ok(out);
        }
        let profile = state.db.admin_permissions(self.admin.id).await?;
        for s in sections {
            let lvl = if let Some(ref perms) = profile {
                if self.admin.role >= AdminRole::Admin {
                    lookup_profile_level(perms, s)
                } else {
                    let base = default_level_for_role(self.admin.role, s);
                    let prof = lookup_profile_level(perms, s);
                    if base == "none" || prof == "none" {
                        "none"
                    } else if base == "read" || prof == "read" {
                        "read"
                    } else {
                        "write"
                    }
                }
            } else {
                default_level_for_role(self.admin.role, s)
            };
            out.insert(s.to_owned(), lvl.to_owned());
        }
        Ok(out)
    }
}

pub fn extract_raw_token(parts: &Parts, jar: &CookieJar) -> Option<(String, bool)> {
    let keys = parts.headers.get_all(API_KEY_HEADER_NAME);
    let auth = parts.headers.get_all(AUTHORIZATION);
    if keys.iter().count() + auth.iter().count() > 1 {
        return None;
    }
    if let Some(value) = keys.iter().next() {
        let key = value.to_str().ok()?.trim();
        return key.starts_with("dv_live_").then(|| (key.to_owned(), false));
    }
    if let Some(value) = auth.iter().next() {
        let (scheme, token) = value.to_str().ok()?.split_once(' ')?;
        return (scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty())
            .then(|| (token.trim().to_owned(), false));
    }
    if let Some(cookie) = jar.get(SESSION_COOKIE_NAME) {
        let v = cookie.value().trim();
        if !v.is_empty() {
            return Some((v.to_owned(), true));
        }
    }
    None
}

fn scope_to_role(scope: &str) -> AdminRole {
    match scope {
        "full_admin" => AdminRole::SuperAdmin,
        "provisioning" => AdminRole::Admin,
        _ => AdminRole::ReadOnly,
    }
}

pub async fn resolve_auth_from_api_key(
    state: &AppState,
    raw_key: &str,
) -> Result<Option<AuthContext>, ApiError> {
    let key_hash = password::sha256_hex(raw_key.trim());
    let Some(key_rec) = state.db.get_api_key_by_hash(&key_hash).await? else {
        return Ok(None);
    };
    let _ = state.db.touch_api_key_used(key_rec.id).await;
    let scope_role = scope_to_role(&key_rec.scope);
    let edge = key_rec
        .name
        .strip_prefix("edge:")
        .and_then(|rest| rest.split(':').next())
        .and_then(|id| uuid::Uuid::parse_str(id).ok());
    let Some(owner_id) = key_rec.created_by else {
        return Ok(None);
    };
    let Some(mut admin) = state.db.get_admin_by_id(owner_id).await? else {
        return Ok(None);
    };
    if !admin.is_active || (key_rec.name.starts_with("edge:") && edge.is_none()) {
        return Ok(None);
    }
    admin.role = admin.role.min(scope_role);

    Ok(Some(AuthContext {
        admin,
        csrf_token: String::new(),
        token_hash: key_hash,
        edge,
        scope: Some(key_rec.scope),
    }))
}

pub async fn resolve_auth_from_token(
    state: &AppState,
    raw_token: &str,
) -> Result<Option<AuthContext>, ApiError> {
    if raw_token.starts_with("dv_live_") {
        return resolve_auth_from_api_key(state, raw_token).await;
    }
    let token_hash = password::sha256_hex(raw_token);
    let Some(session) = state.db.get_session_by_token_hash(&token_hash).await? else {
        return Ok(None);
    };
    if session.expires_at < Utc::now() {
        let _ = state.db.delete_session_by_token_hash(&token_hash).await;
        return Ok(None);
    }
    let Some(admin) = state.db.get_admin_by_id(session.admin_id).await? else {
        return Ok(None);
    };
    if !admin.is_active {
        return Ok(None);
    }
    Ok(Some(AuthContext {
        admin,
        csrf_token: session.csrf_token,
        token_hash,
        edge: None,
        scope: None,
    }))
}

impl FromRequestParts<AppState> for AuthContext {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let jar = CookieJar::from_headers(&parts.headers);
        let (raw_token, used_cookie) = extract_raw_token(parts, &jar)
            .ok_or_else(|| ApiError::Unauthorized("authentication required".to_owned()))?;
        let ctx = resolve_auth_from_token(state, &raw_token)
            .await?
            .ok_or_else(|| ApiError::Unauthorized("session invalid or expired".to_owned()))?;

        let path = parts.uri.path();
        let route = path
            .split_once("/api/v1/")
            .map_or(path.trim_start_matches('/'), |(_, r)| r);
        if ctx.edge.is_some()
            && !matches!(
                route,
                "agent/tunnels"
                    | "agent/tunnels/releases"
                    | "agent/tunnels/enroll"
                    | "agent/sync"
                    | "agent/heartbeat"
                    | "agent/traffic/snapshot"
            )
        {
            return Err(ApiError::Forbidden(
                "node credential is restricted to agent APIs".into(),
            ));
        }
        if ctx.scope.as_deref() == Some("provisioning")
            && !(route == "users"
                || route.starts_with("users/")
                || (parts.method == Method::GET
                    && matches!(route, "inbounds" | "zurvan/status" | "nodes/assignments")))
        {
            return Err(ApiError::Forbidden(
                "provisioning scope required route".into(),
            ));
        }
        let is_mutating = !matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS);
        if ctx.edge.is_none() && ctx.admin.role != AdminRole::SuperAdmin {
            let resource = route.split('/').next().unwrap_or_default();
            let section = match resource {
                "auth" => None,
                "users" | "presets" | "next-plans" => Some("users"),
                "subscriptions" => Some("subscriptions"),
                "client-templates" => Some("templates"),
                "hosts" => Some("hosts"),
                "nodes" => Some("nodes"),
                "inbounds" => Some("inbounds"),
                "inbound-groups" => Some("groups"),
                "cores" => Some("cores"),
                "workers" => Some("workers"),
                "zurvan" | "config" | "routing" | "dns" | "rule-sets" | "outbounds"
                | "routing-rules" | "certificates" => Some("core"),
                "traffic" | "diagnostics" | "audit-logs" => Some("monitoring"),
                _ => Some("system"),
            };
            if let Some(section) = section
                && let Some(perms) = state.db.admin_permissions(ctx.admin.id).await?
            {
                let level = lookup_profile_level(&perms, section);
                if level != "write" && (is_mutating || level != "read") {
                    return Err(ApiError::Forbidden("Restricted by operator profile".into()));
                }
            }
        }
        if is_mutating && ctx.scope.as_deref() == Some("read_only") && ctx.edge.is_none() {
            return Err(ApiError::Forbidden("read-only credential".into()));
        }
        if is_mutating && used_cookie {
            let header_csrf = parts
                .headers
                .get(CSRF_HEADER_NAME)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if header_csrf.len() != ctx.csrf_token.len()
                || !bool::from(header_csrf.as_bytes().ct_eq(ctx.csrf_token.as_bytes()))
            {
                return Err(ApiError::Forbidden("invalid CSRF token".to_owned()));
            }
        }

        Ok(ctx)
    }
}
