use crate::{auth::AuthContext, error::ApiError, state::AppState};
use axum::{Json, extract::State};
use didvan_shared::InboundRecord;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
pub struct Template {
    pub id: Uuid,
    name: String,
    pub format: String,
    label: String,
    pub interval: u8,
    shuffle: bool,
    port: u16,
}

impl Template {
    pub fn prepare(&self, list: &mut [InboundRecord], username: &str) {
        if self.shuffle && matches!(self.format.as_str(), "base64" | "raw") {
            list.shuffle(&mut rand::thread_rng());
        }
        for (index, ib) in list.iter_mut().enumerate() {
            if self.shuffle && matches!(self.format.as_str(), "base64" | "raw") {
                ib.sub_sort_order = i32::try_from(index).unwrap_or(i32::MAX);
            }
            let name = if ib.remark.trim().is_empty() {
                &ib.tag
            } else {
                &ib.remark
            };
            ib.remark = self
                .label
                .replace("{USERNAME}", username)
                .replace("{INDEX}", &(index + 1).to_string())
                .replace("{NAME}", name);
        }
    }

    pub fn render(&self, body: String) -> Result<String, ApiError> {
        match self.format.as_str() {
            "clash" => {
                Ok(body.replacen("mixed-port: 7890", &format!("mixed-port: {}", self.port), 1))
            }
            "singbox" if self.port > 0 => {
                let mut value: serde_json::Value =
                    serde_json::from_str(&body).map_err(|e| ApiError::BadRequest(e.to_string()))?;
                value["inbounds"] = serde_json::json!([{"type":"mixed","tag":"mixed-in","listen":"127.0.0.1","listen_port":self.port}]);
                Ok(value.to_string())
            }
            "zurvan" => Ok(body.replacen(
                "listen_port = 10808",
                &format!("listen_port = {}", self.port),
                1,
            )),
            _ => Ok(body),
        }
    }
}

pub async fn read(state: &AppState) -> Result<Vec<Template>, ApiError> {
    let raw = state.db.get_setting("client_templates").await?;
    serde_json::from_str(raw.as_deref().unwrap_or("[]"))
        .map_err(|e| ApiError::BadRequest(e.to_string()))
}
pub async fn list(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Json<Vec<Template>>, ApiError> {
    auth.require_permission(&state, "templates", false).await?;
    Ok(Json(read(&state).await?))
}
pub async fn save(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(rows): Json<Vec<Template>>,
) -> Result<Json<Vec<Template>>, ApiError> {
    auth.require_permission(&state, "templates", true).await?;
    let mut ids = HashSet::new();
    if rows.len() > 100
        || rows.iter().any(|t| {
            !ids.insert(t.id)
                || t.name.trim().is_empty()
                || t.name.len() > 128
                || t.label.len() > 256
                || t.label.contains(char::is_control)
                || !t.label.contains("{NAME}")
                || !(1..=168).contains(&t.interval)
                || !matches!(
                    t.format.as_str(),
                    "singbox" | "raw" | "base64" | "clash" | "zurvan" | "xray"
                )
                || (t.port == 0 && matches!(t.format.as_str(), "clash" | "zurvan"))
        })
    {
        return Err(ApiError::BadRequest("Invalid client template".into()));
    }
    let raw = serde_json::to_string(&rows).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    state.db.set_setting("client_templates", &raw).await?;
    Ok(Json(rows))
}
