use std::net::{IpAddr, SocketAddr};

use clap::Parser;
use didvan_db::{Database, SecretVault};
use didvan_shared::AdminRole;
use didvan_zurvan::ZurvanBridge;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tracing::{error, info, warn};

use didvan_server::accounting::{spawn_accounting_task, spawn_notification_dispatcher};
use didvan_server::auth::password;
use didvan_server::build_router;
use didvan_server::routes::system::{spawn_backup_scheduler, spawn_tls_renewal_task};
use didvan_server::routes::zurvan::ensure_config_exists;
use didvan_server::state::AppState;
use didvan_server::telemetry::{EventBus, spawn_telemetry_tasks};

#[derive(Debug, Parser)]
#[command(
    name = "didvan-server",
    version,
    about = "Didvan proxy management panel for Zurvan"
)]
struct ServerArgs {
    #[arg(long, env = "DIDVAN_LISTEN", default_value = "0.0.0.0:8443")]
    listen: SocketAddr,
    #[arg(
        long,
        env = "DIDVAN_DATABASE_URL",
        default_value = "sqlite://didvan.db"
    )]
    database_url: String,
    #[arg(
        long,
        env = "DIDVAN_MASTER_KEY",
        default_value = "didvan-dev-master-key-change-me"
    )]
    master_key: String,
    #[arg(long, env = "DIDVAN_PANEL_PATH", default_value = "/")]
    panel_path: String,
    #[arg(long, env = "DIDVAN_ZURVAN_BIN", default_value = "zurvan")]
    zurvan_bin: String,
    #[arg(long, env = "DIDVAN_ZURVAN_CONFIG", default_value = "./zurvan.toml")]
    zurvan_config: String,
    #[arg(
        long,
        env = "DIDVAN_ZURVAN_API",
        default_value = "http://127.0.0.1:9090"
    )]
    zurvan_api: String,
    #[arg(long, env = "DIDVAN_ZURVAN_TOKEN")]
    zurvan_token: Option<String>,
    #[arg(long, env = "DIDVAN_SECURE_COOKIES", default_value_t = false)]
    secure_cookies: bool,
    #[arg(long, env = "DIDVAN_TLS_CERT")]
    tls_cert: Option<String>,
    #[arg(long, env = "DIDVAN_TLS_KEY")]
    tls_key: Option<String>,
    #[arg(long, env = "DIDVAN_IP_ALLOWLIST", value_delimiter = ',')]
    ip_allowlist: Vec<IpAddr>,
    #[arg(long, default_value_t = false)]
    init_only: bool,
    #[arg(long, default_value_t = false)]
    reset_password: bool,
    #[arg(long, env = "DIDVAN_INIT_USERNAME")]
    init_username: Option<String>,
    #[arg(long, env = "DIDVAN_INIT_PASSWORD")]
    init_password: Option<String>,
}

fn controller_owner(args: &ServerArgs) -> Option<std::fs::File> {
    if didvan_server::sync::managed()
        && !args.init_only
        && !args.reset_password
        && (args.master_key == "didvan-dev-master-key-change-me"
            || args.master_key.len() < 32
            || args.zurvan_token.as_deref().is_none_or(|t| t.len() < 32))
    {
        error!("managed operation requires private master and core secrets of at least 32 bytes");
        std::process::exit(1);
    }
    let standby = std::env::var("DIDVAN_HA_STANDBY").as_deref() == Ok("1")
        && !args.init_only
        && !args.reset_password;
    Database::writer_lock(&args.database_url, standby).unwrap_or_else(|err| {
        error!(%err, "cannot acquire exclusive controller ownership");
        std::process::exit(1);
    })
}

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,didvan_server=debug")),
        )
        .init();

    let args = ServerArgs::parse();

    let _writer = controller_owner(&args);
    let db = match Database::connect(&args.database_url).await {
        Ok(db) => db,
        Err(err) => {
            error!(error = %err, "failed to initialize database");
            std::process::exit(1);
        }
    };

    if args.init_only {
        if let Err(err) = bootstrap_admin(
            &db,
            args.init_username.as_deref(),
            args.init_password.as_deref(),
        )
        .await
        {
            error!(error = %err, "failed to initialize admin account");
            std::process::exit(1);
        }
        return;
    }

    if args.reset_password {
        if let Err(err) = reset_admin_password(
            &db,
            args.init_username.as_deref(),
            args.init_password.as_deref(),
        )
        .await
        {
            error!(error = %err, "failed to reset admin password");
            std::process::exit(1);
        }
        return;
    }

    if let Err(err) = db
        .recover_provisioning(didvan_server::sync::managed())
        .await
    {
        error!(error = %err, "failed to recover interrupted provisioning");
        std::process::exit(1);
    }
    if args.init_username.is_some()
        && args.init_password.is_some()
        && let Err(err) = bootstrap_admin(
            &db,
            args.init_username.as_deref(),
            args.init_password.as_deref(),
        )
        .await
    {
        error!(error = %err, "failed to initialize admin account");
        std::process::exit(1);
    }

    if args.master_key == "didvan-dev-master-key-change-me" {
        warn!(
            "DIDVAN_MASTER_KEY is set to the development default; set a strong 32-byte key in production"
        );
    }

    let vault = match SecretVault::from_passphrase(&args.master_key, b"didvan-vault-v1!") {
        Ok(v) => v,
        Err(err) => {
            error!(error = %err, "failed to initialize secret vault");
            std::process::exit(1);
        }
    };

    let (log_tx, log_rx) = broadcast::channel(512);
    let zurvan = match ZurvanBridge::new(
        args.zurvan_bin,
        args.zurvan_config,
        args.zurvan_api,
        args.zurvan_token.as_deref(),
        log_tx,
    ) {
        Ok(z) => z,
        Err(err) => {
            error!(error = %err, "failed to initialize zurvan bridge");
            std::process::exit(1);
        }
    };

    let events = EventBus::new(512);
    spawn_telemetry_tasks(events.clone(), zurvan.clone(), log_rx);

    let zurvan_shutdown = zurvan.clone();

    let mut state = AppState::new(
        db.clone(),
        vault,
        zurvan.clone(),
        events.clone(),
        args.panel_path,
        args.ip_allowlist,
        args.secure_cookies,
    )
    .with_listen(args.listen);

    if let Some(path) = std::env::var_os("DIDVAN_TUNNEL_INSTALLER") {
        let expected = std::env::var("DIDVAN_TUNNEL_INSTALLER_SHA256").unwrap_or_default();
        if let Err(err) = state.load_tunnel_installer(std::path::Path::new(&path), &expected) {
            warn!(%err, "tunnel installer download disabled");
        }
    }
    configure_recovery(&mut state).await;
    if !didvan_zurvan::external_core() {
        spawn_zurvan_autostart(state.clone());
        didvan_server::routes::zurvan::watch_core(state.clone());
    }
    spawn_accounting_task(state.clone());

    spawn_notification_dispatcher(db.clone(), state.vault.clone(), events.clone());
    spawn_backup_scheduler(db, state.vault.clone(), events.clone());
    spawn_tls_renewal_task(events);

    let app = build_router(state);
    if let (Some(cert_path), Some(key_path)) = (args.tls_cert.as_deref(), args.tls_key.as_deref()) {
        serve_https(args.listen, cert_path, key_path, app, &zurvan_shutdown).await;
    } else {
        serve_http(args.listen, app, &zurvan_shutdown).await;
    }
}

async fn serve_http(listen: SocketAddr, app: axum::Router, zurvan: &ZurvanBridge) {
    let listener = match TcpListener::bind(listen).await {
        Ok(l) => l,
        Err(err) => {
            let _ = zurvan.supervisor.stop().await;
            error!(listen = %listen, error = %err, "failed to bind tcp listener");
            std::process::exit(1);
        }
    };

    info!(listen = %listen, protocol = "http", "Didvan server listening");
    if let Err(err) = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    {
        let _ = zurvan.supervisor.stop().await;
        error!(error = %err, "server error");
        std::process::exit(1);
    }
    let _ = zurvan.supervisor.stop().await;
}

async fn serve_https(
    listen: SocketAddr,
    cert_path: &str,
    key_path: &str,
    app: axum::Router,
    zurvan: &ZurvanBridge,
) {
    let tls_config = match axum_server::tls_rustls::RustlsConfig::from_pem_file(cert_path, key_path)
        .await
    {
        Ok(cfg) => cfg,
        Err(err) => {
            let _ = zurvan.supervisor.stop().await;
            error!(cert = %cert_path, key = %key_path, error = %err, "failed to load TLS certificate or key");
            std::process::exit(1);
        }
    };

    let handle = axum_server::Handle::new();
    let shutdown_handle = handle.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        shutdown_handle.graceful_shutdown(Some(std::time::Duration::from_secs(10)));
    });

    info!(listen = %listen, protocol = "https", cert = %cert_path, "Didvan server listening");
    if let Err(err) = axum_server::bind_rustls(listen, tls_config)
        .handle(handle)
        .serve(app.into_make_service_with_connect_info::<SocketAddr>())
        .await
    {
        let _ = zurvan.supervisor.stop().await;
        error!(error = %err, "HTTPS server error");
        std::process::exit(1);
    }
    let _ = zurvan.supervisor.stop().await;
}

fn spawn_zurvan_autostart(state: AppState) {
    tokio::spawn(async move {
        let _lock = state.config_lock.lock().await;
        let zurvan = &state.zurvan;
        if let Err(err) = ensure_config_exists(&state).await {
            warn!(error = %err, "failed to bootstrap zurvan config before auto-start");
            return;
        }
        if let Err(err) = zurvan.supervisor.start().await {
            warn!(error = %err, "zurvan core auto-start failed");
        } else {
            info!("zurvan core auto-started");
        }
    });
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    info!("shutdown signal received, stopping Didvan server");
}

async fn bootstrap_admin(
    db: &Database,
    username: Option<&str>,
    raw_password: Option<&str>,
) -> Result<(), String> {
    let existing = db.count_admins().await.map_err(|e| e.to_string())?;
    if existing > 0 {
        return Ok(());
    }
    let user = username
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing --init-username".to_owned())?;
    let pass = raw_password
        .filter(|s| s.len() >= 8)
        .ok_or_else(|| "missing --init-password (min 8 chars)".to_owned())?;
    let hash = password::hash_password(pass).map_err(|e| format!("{e:?}"))?;
    let _ = db
        .create_admin(user, &hash, AdminRole::SuperAdmin)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

async fn reset_admin_password(
    db: &Database,
    username: Option<&str>,
    raw_password: Option<&str>,
) -> Result<(), String> {
    let pass = raw_password
        .filter(|s| s.len() >= 8)
        .ok_or_else(|| "missing --init-password (min 8 chars)".to_owned())?;
    let target_user = if let Some(u) = username.map(str::trim).filter(|s| !s.is_empty()) {
        u.to_owned()
    } else {
        let admins = db.list_admins().await.map_err(|e| e.to_string())?;
        admins
            .into_iter()
            .find(|a| a.role == AdminRole::SuperAdmin)
            .map(|a| a.username)
            .ok_or_else(|| "no SuperAdmin account found".to_owned())?
    };
    let hash = password::hash_password(pass).map_err(|e| format!("{e:?}"))?;
    let updated = db
        .update_admin_password(&target_user, &hash)
        .await
        .map_err(|e| e.to_string())?;
    if !updated {
        return Err(format!("admin '{target_user}' not found"));
    }
    println!("{target_user}");
    Ok(())
}

async fn configure_recovery(state: &mut AppState) {
    if didvan_server::recovery::journal::attach(state)
        .await
        .is_err()
    {
        error!("could not bind independent revocation log");
        std::process::exit(1);
    }
    if let Some(path) = std::env::var_os("DIDVAN_LINKS_CONFIG")
        && didvan_server::routes::legacy::configure(state, path.into())
            .await
            .is_none()
    {
        error!("could not activate legacy subscription settings, key, mappings or listener");
        std::process::exit(1);
    }
}
