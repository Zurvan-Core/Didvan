use std::time::Duration;

use didvan_shared::{ZurvanDynamicUser, ZurvanHealthInfo, ZurvanStatsResponse, ZurvanTrafficStat};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use serde::Deserialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApiClientError {
    #[error("http request error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("zurvan api returned status {status}: {body}")]
    Status { status: u16, body: String },
    #[error("invalid auth token header")]
    InvalidToken,
    #[error("invalid core configuration or API address")]
    InvalidConfig,
    #[error("core did not acknowledge the operation")]
    NotApplied,
}

#[derive(Debug, Clone)]
pub struct ZurvanApiClient {
    base_url: String,
    http: reqwest::Client,
    token: Option<HeaderValue>,
}

#[derive(Debug, Deserialize)]
struct ApiUsersEnvelope {
    #[serde(default)]
    users: Vec<ZurvanDynamicUser>,
}

#[derive(Debug, Deserialize)]
struct ReloadEnvelope {
    generation: u64,
}

#[derive(Debug, Deserialize)]
pub struct ZurvanConnectionsEnvelope {
    #[serde(default, rename = "downloadTotal")]
    pub download_total: u64,
    #[serde(default, rename = "uploadTotal")]
    pub upload_total: u64,
    #[serde(default)]
    pub connections: Vec<serde_json::Value>,
}

impl ZurvanApiClient {
    pub fn new(
        base_url: impl Into<String>,
        auth_token: Option<&str>,
    ) -> Result<Self, ApiClientError> {
        let mut headers = HeaderMap::new();
        if let Some(token) = auth_token
            && !token.is_empty()
        {
            let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|_| ApiClientError::InvalidToken)?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }

        let token = headers.get(AUTHORIZATION).cloned();
        let http = reqwest::Client::builder()
            .default_headers(headers)
            .timeout(Duration::from_secs(5))
            .build()?;

        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            http,
            token,
        })
    }

    pub fn local_config(&self, input: &str, managed: bool) -> Result<String, ApiClientError> {
        let mut table = input
            .parse::<toml::Table>()
            .map_err(|_| ApiClientError::InvalidConfig)?;
        let url = reqwest::Url::parse(&self.base_url).map_err(|_| ApiClientError::InvalidConfig)?;
        let host = url.host().ok_or(ApiClientError::InvalidConfig)?;
        let port = url
            .port_or_known_default()
            .ok_or(ApiClientError::InvalidConfig)?;
        let api = table
            .entry("api")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            .as_table_mut()
            .ok_or(ApiClientError::InvalidConfig)?;
        api.insert(
            "rest_listen".into(),
            toml::Value::String(if managed && crate::external_core() {
                "0.0.0.0:9090".to_owned()
            } else {
                format!("{host}:{port}")
            }),
        );
        if managed {
            api.insert("require_ledger".into(), toml::Value::Boolean(true));
        }
        if let Some(value) = self.token.as_ref() {
            let token = value
                .to_str()
                .map_err(|_| ApiClientError::InvalidToken)?
                .strip_prefix("Bearer ")
                .ok_or(ApiClientError::InvalidToken)?;
            api.insert("secret".into(), toml::Value::String(token.into()));
        }
        toml::to_string(&table).map_err(|_| ApiClientError::InvalidConfig)
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub async fn health(&self) -> Result<ZurvanHealthInfo, ApiClientError> {
        let url = format!("{}/health", self.base_url);
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApiClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        Ok(resp.json::<ZurvanHealthInfo>().await?)
    }

    pub async fn apply_policy(
        &self,
        policy: &didvan_shared::AgentSyncResponse,
    ) -> Result<u64, ApiClientError> {
        let url = format!("{}/api/v1/managed", self.base_url);
        Ok(self
            .http
            .post(url)
            .json(policy)
            .send()
            .await?
            .error_for_status()?
            .json::<ReloadEnvelope>()
            .await?
            .generation)
    }

    pub async fn trigger_reload(&self, config_toml: &str) -> Result<u64, ApiClientError> {
        let url = format!("{}/api/v1/reconcile", self.base_url);
        let resp = self
            .http
            .post(&url)
            .header("content-type", "text/plain; charset=utf-8")
            .body(config_toml.to_owned())
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApiClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        Ok(resp.json::<ReloadEnvelope>().await?.generation)
    }

    pub async fn list_users(&self) -> Result<Vec<ZurvanDynamicUser>, ApiClientError> {
        let url = format!("{}/api/v1/users", self.base_url);
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApiClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        let body = resp.text().await?;
        if let Ok(list) = serde_json::from_str::<Vec<ZurvanDynamicUser>>(&body) {
            return Ok(list);
        }
        let env: ApiUsersEnvelope =
            serde_json::from_str(&body).unwrap_or(ApiUsersEnvelope { users: Vec::new() });
        Ok(env.users)
    }

    pub async fn add_user(&self, user: &ZurvanDynamicUser) -> Result<(), ApiClientError> {
        let url = format!("{}/api/v1/users", self.base_url);
        let resp = self.http.post(&url).json(user).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApiClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        let reply = resp.json::<serde_json::Value>().await?;
        if reply.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
            return Err(ApiClientError::NotApplied);
        }
        Ok(())
    }

    pub async fn remove_user(&self, id: &str) -> Result<(), ApiClientError> {
        let mut url = reqwest::Url::parse(&format!("{}/api/v1/users", self.base_url))
            .map_err(|_| ApiClientError::InvalidConfig)?;
        url.path_segments_mut()
            .map_err(|()| ApiClientError::InvalidConfig)?
            .push(id);
        let resp = self.http.delete(url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApiClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        let reply = resp.json::<serde_json::Value>().await?;
        if reply
            .get("removed")
            .and_then(serde_json::Value::as_bool)
            .is_none()
        {
            return Err(ApiClientError::NotApplied);
        }
        Ok(())
    }

    pub async fn snapshot(&self) -> Result<didvan_shared::TrafficSnapshot, ApiClientError> {
        let url = format!("{}/api/v1/stats/snapshot", self.base_url);
        Ok(self
            .http
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn query_stats(&self, reset: bool) -> Result<ZurvanStatsResponse, ApiClientError> {
        let suffix = if reset { "?reset=true" } else { "" };
        let users_url = format!("{}/api/v1/stats/users{suffix}", self.base_url);
        let inbounds_url = format!("{}/api/v1/stats/inbounds{suffix}", self.base_url);

        let users = self
            .http
            .get(users_url)
            .send()
            .await?
            .error_for_status()?
            .json::<Vec<ZurvanTrafficStat>>()
            .await?;
        let inbounds = self
            .http
            .get(inbounds_url)
            .send()
            .await?
            .error_for_status()?
            .json::<Vec<ZurvanTrafficStat>>()
            .await?;

        Ok(ZurvanStatsResponse { users, inbounds })
    }

    pub async fn list_connections(&self) -> Result<ZurvanConnectionsEnvelope, ApiClientError> {
        let url = format!("{}/connections", self.base_url);
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApiClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        Ok(resp.json::<ZurvanConnectionsEnvelope>().await?)
    }

    pub async fn list_selectors(&self) -> Result<Vec<(String, String)>, ApiClientError> {
        let url = format!("{}/proxies", self.base_url);
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApiClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        let val = resp.json::<serde_json::Value>().await?;
        let mut out = Vec::new();
        if let Some(map) = val.get("proxies").and_then(serde_json::Value::as_object) {
            for (k, v) in map {
                if let Some(now) = v.get("now").and_then(serde_json::Value::as_str) {
                    out.push((k.clone(), now.to_owned()));
                }
            }
        }
        Ok(out)
    }

    pub async fn switch_selector(&self, group: &str, target: &str) -> Result<(), ApiClientError> {
        let url = format!("{}/proxies/{group}", self.base_url);
        let resp = self
            .http
            .put(&url)
            .json(&serde_json::json!({ "name": target }))
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApiClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        Ok(())
    }

    pub async fn kill_session(&self, session_id: u64) -> Result<(), ApiClientError> {
        let url = format!("{}/connections/{session_id}", self.base_url);
        let resp = self.http.delete(&url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApiClientError::Status {
                status: status.as_u16(),
                body,
            });
        }
        let reply = resp.json::<serde_json::Value>().await?;
        if reply.get("killed").and_then(serde_json::Value::as_bool) != Some(true) {
            return Err(ApiClientError::NotApplied);
        }
        Ok(())
    }
}
