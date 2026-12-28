use std::collections::HashSet;
use std::net::IpAddr;
use std::path::PathBuf;

use axum::Json;
use axum::extract::State;
use chrono::Utc;
use didvan_shared::AdminRole;
use serde::{Deserialize, Serialize};

use crate::auth::AuthContext;
use crate::error::ApiError;
use crate::state::AppState;

const REPO_RAW_BASE: &str =
    "https://raw.githubusercontent.com/Chocolate4U/Iran-v2ray-rules/release";

#[derive(Debug, Serialize)]
pub struct SmartRuleSetInfo {
    pub tag: String,
    pub installed: bool,
    pub rule_count: i64,
    pub updated_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SmartRoutingStatus {
    pub enabled: bool,
    pub block_ads: bool,
    pub block_security: bool,
    pub block_ir_domains: bool,
    pub block_ir_ips: bool,
    pub repo_url: String,
    pub rule_sets: Vec<SmartRuleSetInfo>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateSmartRoutingRequest {
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub block_ads: bool,
    #[serde(default = "default_true")]
    pub block_security: bool,
    #[serde(default)]
    pub block_ir_domains: bool,
    #[serde(default)]
    pub block_ir_ips: bool,
    #[serde(default)]
    pub refresh_rules: bool,
}

fn default_true() -> bool {
    true
}

fn rulesets_dir() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        let p = cwd.join("rulesets");
        if std::fs::create_dir_all(&p).is_ok() {
            return p;
        }
    }
    let fallback = std::env::temp_dir().join("didvan-rulesets");
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

fn normalize_v2ray_rules(raw: &str) -> (String, i64) {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty()
            || s.starts_with('#')
            || s.starts_with("regexp:")
            || s.starts_with("keyword:")
        {
            continue;
        }
        let val = if let Some(rest) = s.strip_prefix("full:") {
            rest.trim().to_owned()
        } else if let Some(rest) = s.strip_prefix("domain:") {
            format!(".{}", rest.trim().trim_start_matches('.'))
        } else if s.contains('/')
            && s.split('/')
                .next()
                .and_then(|ip| ip.parse::<IpAddr>().ok())
                .is_some()
        {
            s.to_owned()
        } else if s.parse::<IpAddr>().is_ok() {
            s.to_owned()
        } else {
            format!(".{}", s.trim_start_matches('.'))
        };
        if !val.is_empty() && seen.insert(val.clone()) {
            out.push(val);
        }
    }
    let count = out.len() as i64;
    (out.join("\n") + "\n", count)
}

async fn download_and_compile_set(
    state: &AppState,
    client: &reqwest::Client,
    dir: &PathBuf,
    tag: &str,
    files: &[&str],
) -> Result<(String, i64), ApiError> {
    let mut combined = String::new();
    for fname in files {
        let url = format!("{REPO_RAW_BASE}/{fname}");
        let text = client
            .get(&url)
            .send()
            .await
            .map_err(|e| ApiError::Internal(format!("Failed to download {fname}: {e}")))?
            .error_for_status()
            .map_err(|e| ApiError::Internal(format!("GitHub HTTP error for {fname}: {e}")))?
            .text()
            .await
            .map_err(|e| ApiError::Internal(format!("Failed to read {fname}: {e}")))?;
        combined.push_str(&text);
        combined.push('\n');
    }
    let (normalized, count) = normalize_v2ray_rules(&combined);
    let raw_dir = dir.join("raw");
    let _ = tokio::fs::create_dir_all(&raw_dir).await;
    let txt_path = raw_dir.join(format!("{tag}.clean.txt"));
    let zrs_path = dir.join(format!("{tag}.zrs"));
    tokio::fs::write(&txt_path, normalized)
        .await
        .map_err(|e| ApiError::Internal(format!("Failed to write {tag} rules: {e}")))?;

    let compile_res = state
        .zurvan
        .cli
        .compile_rules(&txt_path.to_string_lossy(), &zrs_path.to_string_lossy())
        .await
        .map_err(|e| ApiError::Internal(format!("zurvan compile-rules failed for {tag}: {e}")))?;
    if !compile_res.success {
        return Err(ApiError::Internal(format!(
            "zurvan compile-rules error for {tag}: {}",
            compile_res.stderr.trim()
        )));
    }
    Ok((zrs_path.to_string_lossy().into_owned(), count))
}

async fn build_status(state: &AppState) -> Result<SmartRoutingStatus, ApiError> {
    let rsets = state.db.list_rule_sets().await?;
    let rules = state.db.list_routing_rules().await?;

    let tags = [
        "iran-ads",
        "iran-security",
        "iran-ir-domains",
        "iran-ir-ips",
    ];
    let mut rule_sets = Vec::new();
    for t in tags {
        if let Some(rs) = rsets.iter().find(|r| r.tag == t) {
            let exists = std::path::Path::new(&rs.local_path).is_file();
            rule_sets.push(SmartRuleSetInfo {
                tag: t.to_owned(),
                installed: exists,
                rule_count: rs.rule_count,
                updated_at: Some(rs.updated_at.to_rfc3339()),
            });
        } else {
            rule_sets.push(SmartRuleSetInfo {
                tag: t.to_owned(),
                installed: false,
                rule_count: 0,
                updated_at: None,
            });
        }
    }

    let is_rule_on = |tag: &str| -> bool {
        rules
            .iter()
            .any(|r| r.is_enabled && r.match_json.contains(&format!("\"{tag}\"")))
    };

    let block_ads = is_rule_on("iran-ads");
    let block_security = is_rule_on("iran-security");
    let block_ir_domains = is_rule_on("iran-ir-domains");
    let block_ir_ips = is_rule_on("iran-ir-ips");
    let enabled = block_ads || block_security || block_ir_domains || block_ir_ips;

    Ok(SmartRoutingStatus {
        enabled,
        block_ads,
        block_security,
        block_ir_domains,
        block_ir_ips,
        repo_url: "https://github.com/Chocolate4U/Iran-v2ray-rules".to_owned(),
        rule_sets,
    })
}

pub async fn get_smart_iran_routing(
    State(state): State<AppState>,
    _auth: AuthContext,
) -> Result<Json<SmartRoutingStatus>, ApiError> {
    Ok(Json(build_status(&state).await?))
}

pub async fn update_smart_iran_routing(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(req): Json<UpdateSmartRoutingRequest>,
) -> Result<Json<SmartRoutingStatus>, ApiError> {
    auth.require_role(AdminRole::Admin)?;
    let dir = rulesets_dir();
    let existing_sets = state.db.list_rule_sets().await?;

    let specs: &[(&str, &[&str], i32, &str, bool)] = &[
        (
            "iran-security",
            &["malware.txt", "phishing.txt", "cryptominers.txt"],
            11,
            "Iran-v2ray-rules: Block Malware/Phishing/Miners",
            req.enabled && req.block_security,
        ),
        (
            "iran-ads",
            &["category-ads-all.txt"],
            12,
            "Iran-v2ray-rules: Block Ads (category-ads-all)",
            req.enabled && req.block_ads,
        ),
        (
            "iran-ir-domains",
            &["category-ir.txt"],
            15,
            "Iran-v2ray-rules: Iran Domestic Domains (Optional Block)",
            req.enabled && req.block_ir_domains,
        ),
        (
            "iran-ir-ips",
            &["ir.txt"],
            16,
            "Iran-v2ray-rules: Iran Domestic IPs (Optional Block)",
            req.enabled && req.block_ir_ips,
        ),
    ];

    let need_download = req.refresh_rules
        || (req.enabled
            && specs.iter().any(|(tag, _, _, _, _)| {
                existing_sets
                    .iter()
                    .find(|r| r.tag == *tag)
                    .map_or(true, |r| !std::path::Path::new(&r.local_path).is_file())
            }));

    let now_str = Utc::now().to_rfc3339();
    if need_download {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(45))
            .user_agent("Didvan-Panel")
            .build()
            .map_err(|e| ApiError::Internal(format!("HTTP client error: {e}")))?;

        for (tag, files, _, _, _) in specs {
            let (zrs_path, count) =
                download_and_compile_set(&state, &client, &dir, tag, files).await?;
            state
                .db
                .upsert_smart_rule_set(tag, &zrs_path, count, &now_str)
                .await?;
        }
    }

    // Find local/primary node
    let nodes = state.db.list_nodes().await?;
    let node_id = nodes
        .iter()
        .find(|n| n.is_local)
        .or_else(|| nodes.first())
        .map(|n| n.id)
        .ok_or_else(|| ApiError::BadRequest("No node found for routing rules".to_owned()))?;

    for (tag, _, prio, name, is_on) in specs {
        let match_json = format!("{{\"rule_set\": [\"{tag}\"]}}");
        state
            .db
            .upsert_smart_routing_rule(node_id, *prio, name, &match_json, "block", *is_on, &now_str)
            .await?;
    }

    // Re-synthesize and reload Zurvan Core
    crate::sync::auto_sync_zurvan(
        &state,
        Some(auth.admin.id),
        "Update smart Iran routing rules",
    )
    .await?;

    Ok(Json(build_status(&state).await?))
}
