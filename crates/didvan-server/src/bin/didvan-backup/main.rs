mod edge;
use didvan_server::recovery::ledgers::{Fleet, Transfer};
mod service;
mod transport;

use chrono::Utc;
use clap::{Parser, Subcommand};
use didvan_server::recovery::{Result, Safe, archive, bundle, directory};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(about = "Independent Didvan backup and recovery")]
struct Args {
    #[arg(long, global = true, default_value = "backup.json")]
    config: PathBuf,
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    LedgerServe,
    Serve,
    Status,
    Create,
    Verify {
        file: String,
    },
    Send {
        file: String,
    },
    Restore {
        file: String,
        #[arg(long)]
        confirm: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remote {
    url: String,
    token_file: PathBuf,
    ca_file: Option<PathBuf>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    source: Option<PathBuf>,
    #[serde(default)]
    runtime_files: std::collections::BTreeMap<String, PathBuf>,
    store: PathBuf,
    restore_root: PathBuf,
    keep: usize,
    #[serde(default)]
    interval_minutes: i64,
    listen: Option<SocketAddr>,
    admin_token_file: Option<PathBuf>,
    receiver_token_file: Option<PathBuf>,
    remote: Option<Remote>,
    ledger_transfer: Option<Transfer>,
    #[serde(default)]
    settle_wait_seconds: u64,
    alert_url: Option<String>,
}
#[derive(Default, Serialize, Deserialize)]
struct Status {
    keep: usize,
    interval_minutes: i64,
    last_local: Option<i64>,
    last_remote: Option<i64>,
    last_check: Option<i64>,
    next_run: Option<i64>,
    error: Option<String>,
}

struct Manager {
    cfg: Config,
    keys: archive::Keys,
    client: reqwest::Client,
    fleet: Option<Fleet>,
}

fn settlement_delay(code: &str, elapsed: u64, window: u64) -> Option<std::time::Duration> {
    if !matches!(code, "unsettled" | "counter_mismatch" | "ledger") || elapsed >= window {
        return None;
    }
    Some(std::time::Duration::from_secs((window - elapsed).min(4)))
}

fn policy(keep: usize, minutes: i64) -> Result<()> {
    if !(1..=1000).contains(&keep) || !(0..=525_600).contains(&minutes) {
        return Err("schedule");
    }
    Ok(())
}
fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
fn valid_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".gzb") else {
        return false;
    };
    if let Some(hash) = stem.strip_prefix("received-") {
        return valid_digest(hash);
    }
    stem.strip_prefix("didvan-")
        .and_then(|s| s.split_once('-'))
        .is_some_and(|(ts, id)| {
            ts.parse::<u64>().is_ok() && Uuid::parse_str(id).is_ok_and(|v| v.to_string() == id)
        })
}

fn prepare(path: &Path) -> Result<()> {
    if !path.is_absolute() || path.is_symlink() {
        return Err("config");
    }
    if !path.try_exists().safe()? {
        directory(path)?;
    }
    if !path.is_dir() {
        return Err("config");
    }
    Ok(())
}

impl Manager {
    fn new(cfg: Config) -> Result<Self> {
        policy(cfg.keep, cfg.interval_minutes)?;
        if cfg.settle_wait_seconds > 300 {
            return Err("settle_wait");
        }
        if cfg.source.is_none() && cfg.interval_minutes != 0 {
            return Err("source");
        }
        prepare(&cfg.store)?;
        prepare(&cfg.restore_root)?;
        let store = cfg.store.canonicalize().safe()?;
        let root = cfg.restore_root.canonicalize().safe()?;
        if store == root
            || cfg
                .source
                .as_ref()
                .is_some_and(|p| !p.is_absolute() || p == &store || p == &root)
        {
            return Err("config");
        }
        if let Some(remote) = &cfg.remote {
            transport::validate(&remote.url)?;
        }
        if let Some(alert) = &cfg.alert_url {
            transport::validate(alert)?;
        }
        let keys = archive::Keys::load()?;
        let client = match &cfg.remote {
            Some(remote) => transport::client(&remote.url, remote.ca_file.as_deref())?,
            None => transport::client("", None)?,
        };
        let fleet = cfg
            .ledger_transfer
            .as_ref()
            .map(Transfer::connect)
            .transpose()?;
        Ok(Self {
            cfg,
            keys,
            client,
            fleet,
        })
    }
    fn lock(&self) -> Result<File> {
        let guard = File::open(&self.cfg.store).safe()?;
        guard.try_lock().map_err(|_| "busy")?;
        Ok(guard)
    }
    fn status(&self) -> Result<Status> {
        let path = self.cfg.store.join("schedule.json");
        if !path.try_exists().safe()? {
            return Ok(Status {
                keep: self.cfg.keep,
                interval_minutes: self.cfg.interval_minutes,
                ..Status::default()
            });
        }
        let s: Status = serde_json::from_slice(&fs::read(path).safe()?).map_err(|_| "schedule")?;
        policy(s.keep, s.interval_minutes)?;
        Ok(s)
    }
    fn save(&self, s: &Status) -> Result<()> {
        bundle::write(
            &self.cfg.store.join("schedule.json"),
            &serde_json::to_vec(s).safe()?,
        )?;
        File::open(&self.cfg.store).safe()?.sync_all().safe()
    }
    fn files(&self) -> Result<Vec<(u128, String, u64)>> {
        let mut files = vec![];
        for item in fs::read_dir(&self.cfg.store).safe()? {
            let item = item.safe()?;
            let name = item.file_name().to_string_lossy().to_string();
            if !valid_name(&name) || !item.file_type().safe()?.is_file() {
                continue;
            }
            let meta = item.metadata().safe()?;
            let at = meta
                .modified()
                .safe()?
                .duration_since(std::time::UNIX_EPOCH)
                .safe()?
                .as_millis();
            files.push((at, name, meta.len()));
        }
        files.sort_unstable_by(|a, b| b.cmp(a));
        Ok(files)
    }
    fn summary(&self) -> Result<Value> {
        let mut result = serde_json::to_value(self.status()?).safe()?;
        result["files"] = json!(
            self.files()?
                .into_iter()
                .map(|(at, file, bytes)| json!({"created":at,"file":file,"bytes":bytes}))
                .collect::<Vec<_>>()
        );
        result["remote"] = json!(self.cfg.remote.is_some());
        result["source"] = json!(self.cfg.source.is_some());
        result["ledger_peers"] = json!(
            self.cfg
                .ledger_transfer
                .as_ref()
                .map_or(0, |t| t.peers.len())
        );
        result["receiver"] = json!(self.cfg.receiver_token_file.is_some());
        Ok(result)
    }
    fn schedule(&self, keep: usize, minutes: i64) -> Result<Value> {
        let _guard = self.lock()?;
        policy(keep, minutes)?;
        if self.cfg.source.is_none() && minutes != 0 {
            return Err("source");
        }
        let mut status = self.status()?;
        status.keep = keep;
        status.interval_minutes = minutes;
        status.next_run = None;
        self.save(&status)?;
        self.summary()
    }
    fn prune(&self, keep: usize, received: bool) -> Result<()> {
        for (_, name, _) in self
            .files()?
            .into_iter()
            .filter(|(_, name, _)| name.starts_with("received-") == received)
            .skip(keep)
        {
            fs::remove_file(self.cfg.store.join(name)).safe()?;
        }
        File::open(&self.cfg.store).safe()?.sync_all().safe()
    }
    fn path(&self, name: &str) -> Result<PathBuf> {
        let path = self.cfg.store.join(name);
        if !valid_name(name)
            || !path
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= archive::MAX)
        {
            return Err("archive");
        }
        Ok(path)
    }
    async fn finish(&self, mut status: Status, result: Result<Value>) -> Result<Value> {
        if let Err(code) = result {
            status.error = Some(code.to_owned());
            eprintln!("Didvan backup failed ({code})");
            self.save(&status)?;
            if let Some(url) = &self.cfg.alert_url {
                let delivered = transport::client(url, None)?
                    .post(url)
                    .timeout(std::time::Duration::from_secs(10))
                    .json(
                        &json!({"event":"backup_failed","code":code,"time":Utc::now().timestamp()}),
                    )
                    .send()
                    .await;
                if !delivered.is_ok_and(|r| r.status().is_success()) {
                    eprintln!("Didvan backup alert delivery failed");
                }
            }
        } else {
            status.error = None;
            self.save(&status)?;
        }
        result
    }
    async fn capture(&self, source: &Path) -> Result<Value> {
        let start = tokio::time::Instant::now();
        let mut retries = 0_u64;
        loop {
            let code = match archive::create(
                source,
                &self.cfg.store,
                &self.keys,
                &self.cfg.runtime_files,
                self.fleet.as_ref(),
            )
            .await
            {
                Ok(mut report) => {
                    report["settlement_retries"] = json!(retries);
                    return Ok(report);
                }
                Err(error) => error,
            };
            let Some(delay) = settlement_delay(
                code,
                start.elapsed().as_secs(),
                self.cfg.settle_wait_seconds,
            ) else {
                return Err(code);
            };
            retries += 1;
            tokio::time::sleep(delay).await;
        }
    }

    async fn create(&self, scheduled: bool) -> Result<Value> {
        let _guard = self.lock()?;
        let mut status = self.status()?;
        let now = Utc::now().timestamp();
        if scheduled && (status.interval_minutes == 0 || status.next_run.is_some_and(|v| v > now)) {
            return Ok(Value::Null);
        }
        if status.interval_minutes > 0 {
            status.next_run = Some(now + status.interval_minutes * 60);
        }
        let result = async {
            let source = self.cfg.source.as_ref().ok_or("source")?;
            let report = self.capture(source).await?;
            status.last_local = Some(Utc::now().timestamp());
            status.last_check = status.last_local;
            self.save(&status)?;
            self.prune(status.keep, false)?;
            if self.cfg.remote.is_some() {
                self.send(report["file"].as_str().ok_or("archive")?).await?;
                status.last_remote = Some(Utc::now().timestamp());
            }
            Ok(report)
        }
        .await;
        self.finish(status, result).await
    }
    async fn operation(&self, op: &str, name: &str, confirmation: Option<&str>) -> Result<Value> {
        let _guard = self.lock()?;
        let mut status = self.status()?;
        let path = self.path(name)?;
        let target = self.cfg.restore_root.join(name.trim_end_matches(".gzb"));
        let result = match op {
            "verify" => archive::inspect(&path, &self.cfg.restore_root, &self.keys).await,
            "plan" => {
                archive::recover(
                    &path,
                    &self.cfg.restore_root,
                    Some(&target),
                    None,
                    &self.keys,
                    self.fleet.as_ref(),
                )
                .await
            }
            "restore" if confirmation.is_some() => {
                archive::recover(
                    &path,
                    &self.cfg.restore_root,
                    Some(&target),
                    confirmation,
                    &self.keys,
                    self.fleet.as_ref(),
                )
                .await
            }
            "send" => self.send(name).await,
            _ => return Err("action"),
        };
        if result.is_ok() {
            if op == "send" {
                status.last_remote = Some(Utc::now().timestamp());
            } else {
                status.last_check = Some(Utc::now().timestamp());
            }
        }
        if op == "send" {
            self.finish(status, result).await
        } else {
            self.save(&status)?;
            result
        }
    }
}
async fn execute(args: Args) -> Result<Value> {
    let raw = fs::read(args.config).safe()?;
    if matches!(args.action, Action::LedgerServe) {
        return edge::serve(&raw).await;
    }
    let cfg: Config = serde_json::from_slice(&raw).map_err(|_| "config")?;
    let m = Arc::new(Manager::new(cfg)?);
    match args.action {
        Action::LedgerServe => Err("config"),
        Action::Serve => service::run(m).await,
        Action::Create => m.create(false).await,
        Action::Status => m.summary(),
        Action::Verify { file } => m.operation("verify", &file, None).await,
        Action::Send { file } => m.operation("send", &file, None).await,
        Action::Restore { file, confirm } => {
            m.operation(
                if confirm.is_some() { "restore" } else { "plan" },
                &file,
                confirm.as_deref(),
            )
            .await
        }
    }
}
#[tokio::main]
async fn main() -> ExitCode {
    match execute(Args::parse()).await {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("{}", json!({"error":error}));
            ExitCode::FAILURE
        }
    }
}

#[test]
fn ledger_mode_is_separate_from_controller_secrets() {
    assert!(
        Args::try_parse_from(["didvan-backup", "ledger-serve", "--config", "node.json"]).is_ok()
    );
}

#[test]
fn refuses_plaintext_or_ambiguous_ledger_endpoints() {
    for url in [
        "http://127.0.0.1:7001",
        "https://user@edge",
        "https://edge/file",
        "https://edge?token=x",
        "https://edge/#x",
    ] {
        assert!(didvan_server::recovery::ledgers::endpoint(url).is_err());
    }
    assert!(didvan_server::recovery::ledgers::endpoint("https://edge:7444").is_ok());
}

#[test]
fn settlement_window_is_bounded_and_only_for_transient_consistency_errors() {
    assert!(settlement_delay("unsettled", 0, 10).is_some());
    assert!(settlement_delay("counter_mismatch", 3, 10).is_some());
    assert!(settlement_delay("ledger", 4, 10).is_some());
    assert!(settlement_delay("ledger_fetch", 0, 10).is_none());
    assert!(settlement_delay("ledger_identity", 0, 10).is_none());
    assert!(settlement_delay("unsettled", 10, 10).is_none());
    assert!(settlement_delay("unsettled", 0, 0).is_none());
}
