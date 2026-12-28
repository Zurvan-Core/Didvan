pub mod cli;
pub mod client;
pub mod supervisor;

use didvan_shared::{StreamLogEntry, ZurvanStatusResponse};
use tokio::sync::broadcast;

pub use cli::{CliError, ZurvanCli};
pub use client::{ApiClientError, ZurvanApiClient};
pub use supervisor::{SupervisorSnapshot, ZurvanSupervisor};

#[derive(Debug, Clone)]
pub struct ZurvanBridge {
    pub supervisor: ZurvanSupervisor,
    pub api: ZurvanApiClient,
    pub cli: ZurvanCli,
}

pub fn external_core() -> bool {
    std::env::var("DIDVAN_EXTERNAL_CORE").as_deref() == Ok("1")
}

impl ZurvanBridge {
    pub fn new(
        binary_path: impl Into<String>,
        config_path: impl Into<String>,
        api_url: impl Into<String>,
        api_token: Option<&str>,
        log_tx: broadcast::Sender<StreamLogEntry>,
    ) -> Result<Self, ApiClientError> {
        let binary = binary_path.into();
        let supervisor = ZurvanSupervisor::new(binary.clone(), config_path, log_tx);
        let api = ZurvanApiClient::new(api_url, api_token)?;
        let cli = ZurvanCli::new(binary);
        Ok(Self {
            supervisor,
            api,
            cli,
        })
    }

    pub async fn status(&self) -> ZurvanStatusResponse {
        let snap = self.supervisor.snapshot().await;
        let health = self.api.health().await.ok();
        ZurvanStatusResponse {
            supervisor_state: if external_core() {
                if health.is_some() {
                    didvan_shared::SupervisorState::Running
                } else {
                    didvan_shared::SupervisorState::Stopped
                }
            } else {
                snap.state
            },
            binary_path: self.supervisor.binary_path().to_owned(),
            config_path: self.supervisor.config_path().to_owned(),
            api_url: self.api.base_url().to_owned(),
            pid: snap.pid,
            restart_count: snap.restart_count,
            last_error: snap.last_error,
            health,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bridge_status_reports_gracefully_when_offline() -> Result<(), ApiClientError> {
        let (tx, _rx) = broadcast::channel(16);
        let bridge = ZurvanBridge::new(
            "/nonexistent/zurvan-bin",
            "/tmp/zurvan-test.toml",
            "http://127.0.0.1:19999",
            None,
            tx,
        )?;
        let status = bridge.status().await;
        assert_eq!(
            status.supervisor_state,
            didvan_shared::SupervisorState::NotInstalled
        );
        assert!(status.health.is_none());
        Ok(())
    }
}
