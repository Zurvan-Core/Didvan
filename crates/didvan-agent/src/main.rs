use std::time::Duration;

use clap::Parser;
use didvan_shared::{AgentHeartbeatRequest, AgentSyncResponse, AgentTrafficReportRequest};
use sysinfo::System;
use tracing::{info, warn};

#[derive(Debug, Parser)]
#[command(
    name = "didvan-agent",
    version,
    about = "Didvan edge node daemon for Zurvan"
)]
struct AgentArgs {
    #[arg(
        long,
        env = "DIDVAN_CONTROLLER_URL",
        default_value = "http://127.0.0.1:8443"
    )]
    controller_url: String,
    #[arg(long, env = "DIDVAN_CONTROLLER_CA_FILE")]
    controller_ca_file: Option<std::path::PathBuf>,
    #[arg(long, env = "DIDVAN_NODE_NAME", default_value = "edge-node")]
    node_name: String,
    #[arg(long, env = "DIDVAN_API_KEY")]
    api_key: Option<String>,
    #[arg(
        long,
        env = "DIDVAN_ZURVAN_API_URL",
        default_value = "http://127.0.0.1:9090"
    )]
    zurvan_api_url: String,
    #[arg(long, env = "DIDVAN_ZURVAN_TOKEN")]
    zurvan_token: Option<String>,
    #[arg(long, env = "DIDVAN_ZURVAN_CONFIG", default_value = "./zurvan.toml")]
    zurvan_config_path: String,
    #[arg(long, env = "DIDVAN_HEARTBEAT_SECS", default_value_t = 15)]
    heartbeat_secs: u64,
}

fn endpoints(input: &str) -> Option<Vec<String>> {
    let urls: Vec<_> = input
        .split(',')
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .collect();
    (urls.len() <= 8
        && urls.iter().all(|s| {
            reqwest::Url::parse(s).is_ok_and(|url| {
                url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
                    && (url.scheme() == "https"
                        || (url.scheme() == "http"
                            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
            })
        }))
    .then_some(urls)
}

fn controller_client(ca: Option<&std::path::Path>) -> Result<reqwest::Client, ()> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::none());
    if let Some(path) = ca {
        let bytes = std::fs::read(path).map_err(|_| ())?;
        let root = reqwest::Certificate::from_pem(&bytes).map_err(|_| ())?;
        builder = builder
            .tls_built_in_root_certs(false)
            .add_root_certificate(root);
    }
    builder.build().map_err(|_| ())
}

fn retryable(err: &reqwest::Error) -> bool {
    err.is_connect() || err.is_timeout() || err.status().is_some_and(|s| s.is_server_error())
}

fn readiness() -> tokio::sync::watch::Sender<Option<std::time::Instant>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (tx, mut rx) = tokio::sync::watch::channel::<Option<std::time::Instant>>(None);
    if std::env::var("DIDVAN_EDGE_READINESS").as_deref() == Ok("1") {
        tokio::spawn(async move {
            if rx.changed().await.is_err() {
                return;
            }
            let address = if std::env::var("DIDVAN_EDGE_LOCAL_ONLY").as_deref() == Ok("1") {
                "127.0.0.1:19090"
            } else {
                "0.0.0.0:19090"
            };
            let listener = tokio::net::TcpListener::bind(address)
                .await
                .unwrap_or_else(|_| std::process::exit(1));
            while let Ok((mut client, _)) = listener.accept().await {
                let mut buf = [0; 512];
                if !matches!(tokio::time::timeout(Duration::from_secs(1),client.read(&mut buf)).await,Ok(Ok(n)) if buf[..n].starts_with(b"GET /health HTTP/"))
                {
                    continue;
                }
                let fresh = rx
                    .borrow()
                    .is_some_and(|deadline| deadline > std::time::Instant::now());
                let listening = match std::env::var("DIDVAN_EDGE_PORT") {
                    Err(_) => true,
                    Ok(port) => {
                        matches!(port.parse::<u16>(), Ok(1..=65535))
                            && tokio::net::TcpStream::connect(format!("127.0.0.1:{port}"))
                                .await
                                .is_ok()
                    }
                };
                let status = if fresh && listening {
                    "200 OK"
                } else {
                    "503 Unavailable"
                };
                let response =
                    format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                let _ = tokio::time::timeout(
                    Duration::from_secs(1),
                    client.write_all(response.as_bytes()),
                )
                .await;
            }
        });
    }
    tx
}

#[tokio::main]
#[allow(clippy::too_many_lines)]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = AgentArgs::parse();
    let urls = endpoints(&args.controller_url).unwrap_or_default();
    if urls.is_empty()
        || (args.controller_ca_file.is_some()
            && urls.iter().any(|url| !url.starts_with("https://")))
        || args.api_key.as_deref().is_none_or(str::is_empty)
        || args
            .zurvan_token
            .as_deref()
            .is_none_or(|t| t.trim().len() < 32)
        || !(5..=30).contains(&args.heartbeat_secs)
    {
        tracing::error!(
            "use a node key, private core token, HTTPS controller or loopback, and heartbeat interval of 5 to 30 seconds"
        );
        std::process::exit(1);
    }
    let core = match didvan_zurvan::ZurvanApiClient::new(
        &args.zurvan_api_url,
        args.zurvan_token.as_deref(),
    ) {
        Ok(api) => api,
        Err(err) => {
            tracing::error!(%err, "invalid local API configuration");
            std::process::exit(1);
        }
    };
    let client = controller_client(args.controller_ca_file.as_deref()).unwrap_or_else(|()| {
        tracing::error!("failed to configure controller TLS trust");
        std::process::exit(1)
    });

    let ready = readiness();
    let mut sys = System::new();
    let mut last_config = String::new();
    let mut ticker = tokio::time::interval(Duration::from_secs(args.heartbeat_secs.max(5)));
    info!(node = %args.node_name, controllers = urls.len(), "didvan-agent started");

    let mut preferred = 0;
    let mut attempts = 0;
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        if attempts == 0 || attempts >= urls.len() {
            ticker.tick().await;
            attempts = 0;
        }
        let retry = attempts + 1;
        attempts = 0;
        let base = &urls[preferred];
        let heartbeat_url = format!("{base}/api/v1/agent/heartbeat");
        let sync_url = format!("{base}/api/v1/agent/sync");
        let traffic_url = format!("{base}/api/v1/agent/traffic/snapshot");

        sys.refresh_cpu_usage();
        sys.refresh_memory();

        let (ledger, previous_lease) = match core.snapshot().await {
            Ok(snapshot) => {
                if !snapshot.durable {
                    warn!("durable core required");
                    continue;
                }
                let Some(parent) = snapshot.applied_lease else {
                    warn!("matching managed core version required");
                    continue;
                };
                let id = snapshot.runtime_id;
                let report = AgentTrafficReportRequest {
                    node_name: args.node_name.clone(),
                    snapshot,
                };
                let mut request = client.post(&traffic_url).json(&report);
                if let Some(key) = args.api_key.as_deref().filter(|s| !s.trim().is_empty()) {
                    request = request.bearer_auth(key.trim());
                }
                let report_result = request
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status);
                if report_result
                    .as_ref()
                    .is_ok_and(|r| !r.status().is_success())
                {
                    continue;
                }
                if let Err(err) = report_result {
                    if retryable(&err) {
                        preferred = (preferred + 1) % urls.len();
                        attempts = retry;
                    }
                    warn!(%err, "snapshot rejected, withholding renewal");
                    continue;
                }
                (id, parent)
            }
            Err(err) => {
                warn!(%err, "cannot read cumulative traffic snapshot");
                continue;
            }
        };

        let mut sync_req = client
            .get(&sync_url)
            .query(&[("ledger", ledger), ("previous_lease", previous_lease)]);
        if let Some(key) = args.api_key.as_deref().filter(|s| !s.trim().is_empty()) {
            sync_req = sync_req.bearer_auth(key.trim());
        }
        let response = sync_req
            .send()
            .await
            .and_then(reqwest::Response::error_for_status);
        if response.as_ref().is_err_and(retryable) {
            preferred = (preferred + 1) % urls.len();
            attempts = retry;
            continue;
        }
        if let Ok(resp) = response
            && resp.status().is_success()
            && let Ok(mut sync_data) = resp.json::<AgentSyncResponse>().await
            && sync_data.ledger == ledger
            && sync_data.previous_lease == previous_lease
        {
            let path = std::path::Path::new(&args.zurvan_config_path);
            let dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| std::path::Path::new("."));
            let result = async {
                use std::io::Write;
                let config = core
                    .local_config(&sync_data.config_toml, true)
                    .map_err(std::io::Error::other)?;
                sync_data.config_toml = config;
                core.apply_policy(&sync_data)
                    .await
                    .map_err(std::io::Error::other)?;
                if last_config != sync_data.config_toml {
                    let mut file = tempfile::NamedTempFile::new_in(dir)?;
                    file.write_all(sync_data.config_toml.as_bytes())?;
                    file.as_file().sync_all()?;
                    file.persist(path).map_err(|e| e.error)?;
                    std::fs::File::open(dir)?.sync_all()?;
                    last_config.clone_from(&sync_data.config_toml);
                }
                Ok::<_, std::io::Error>(())
            }
            .await;
            match result {
                Ok(()) => {
                    let (active_connections, online_users, version) = match core.health().await {
                        Ok(health) => (
                            health.active_connections,
                            health.online_users,
                            health.version,
                        ),
                        Err(err) => {
                            warn!(%err, "local core unavailable");
                            continue;
                        }
                    };

                    let payload = AgentHeartbeatRequest {
                        agent_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
                        core_version: Some(version),
                        applied_lease: Some(sync_data.lease_id),
                        node_name: args.node_name.clone(),
                        active_connections,
                        cpu_percent: sys.global_cpu_usage(),
                        memory_used_bytes: sys.used_memory(),
                        online_users,
                    };
                    let mut req = client.post(&heartbeat_url).json(&payload);
                    if let Some(key) = args.api_key.as_deref().filter(|s| !s.trim().is_empty()) {
                        req = req.bearer_auth(key.trim());
                    }
                    let ack = req
                        .send()
                        .await
                        .and_then(reqwest::Response::error_for_status);
                    if ack.as_ref().is_ok_and(|r| r.status().is_success()) {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default();
                        let until = Duration::from_secs(sync_data.until.unsigned_abs());
                        let validity = until
                            .saturating_sub(now)
                            .min(Duration::from_secs(args.heartbeat_secs * 3));
                        ready.send_replace(Some(std::time::Instant::now() + validity));
                    }
                    if let Err(err) = ack {
                        if retryable(&err) {
                            preferred = (preferred + 1) % urls.len();
                            attempts = retry;
                        }
                        warn!(error = %err, "controller heartbeat failed; retrying next interval");
                    }
                }
                Err(err) => warn!(%err, "configuration sync failed, will retry"),
            }
        } else {
            warn!("no valid node policy, lease will expire");
        }
    }
}

#[test]
fn rejects_unsafe_controller_lists() {
    assert!(endpoints("https://a,http://127.0.0.1:8").is_some());
    for bad in [
        "https://a,http://b",
        "https://a,",
        "https://user@a",
        "https://a?secret",
        "https://a#f",
    ] {
        assert!(endpoints(bad).is_none());
    }
}

#[test]
fn rejects_missing_private_controller_ca() {
    assert!(controller_client(Some(std::path::Path::new("/missing/test-ca.pem"))).is_err());
    assert!(controller_client(None).is_ok());
}
