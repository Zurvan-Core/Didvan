use didvan_server::recovery::{Result, Safe, archive, bundle, directory, vault};
mod source;
mod transfer;

use clap::{Parser, ValueEnum};
use didvan_db::SecretVault;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Eq)]
enum Action {
    #[value(help = "Import normalized PasarGuard 5.6.0 JSON into a new Didvan SQLite directory")]
    Pasarguard,
    #[value(help = "Copy an offline Didvan controller and its matching ledgers")]
    Snapshot,
    #[value(help = "Verify a sealed offline snapshot and restore it to a new directory")]
    Restore,
    #[value(help = "Quarantine an unchanged output before cutover")]
    Rollback,
    #[value(help = "Unavailable until a second native engine passes round-trip checks")]
    ChangeEngine,
}

#[derive(Parser)]
#[command(
    version,
    about = "Offline migration. Omit --confirm to inspect the plan. Existing targets are never overwritten."
)]
struct Args {
    #[arg(value_enum)]
    action: Action,
    #[arg(long)]
    source: PathBuf,
    #[arg(long)]
    target: PathBuf,
    #[arg(long, help = "Exact confirmation digest printed by the reviewed plan")]
    confirm: Option<String>,
    #[arg(long, default_value_t = 200)]
    batch: usize,
    #[arg(long, help = "Stop after one committed PasarGuard batch")]
    once: bool,
}

fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

async fn execute(args: Args) -> Result<Value> {
    use Action::{ChangeEngine, Restore, Rollback, Snapshot};
    if args.action == ChangeEngine {
        return Err("unsupported_engine");
    }
    if !(1..=2000).contains(&args.batch) {
        return Err("batch");
    }
    if args.once && args.action != Action::Pasarguard {
        return Err("batch");
    }
    let (parent, target, work, source) = paths(&args)?;
    if args.action == Restore && source.is_file() {
        return archive::restore(&source, &target, args.confirm.as_deref()).await;
    }
    let mut locks = vec![];
    let mut plan = base_plan(args.action);
    let (input, files, bytes) = prepare_input(args.action, &source, &mut plan, &mut locks).await?;
    let kind = format!("{:?}", args.action);
    let binding = hash(
        serde_json::to_vec(&(
            "server-1",
            &kind,
            input.as_ref().map(|d| &d.bootstrap),
            &source,
            &target,
            &files,
            &plan,
        ))
        .safe()?,
    );
    plan["confirmation"] = json!(binding);
    plan["estimated_bytes"] = json!(bytes);
    plan["operation"] = json!(kind);
    if args.confirm.as_ref().is_some_and(|c| c != &binding) {
        return Err("stale");
    }
    if target.is_symlink() {
        return Err("target_exists");
    }
    if target.try_exists().safe()? {
        if args.action == Rollback || args.confirm.is_none() {
            return Err("target_exists");
        }
        let seal = bundle::unseal(&target, &vault()?)?;
        if seal.binding != binding || seal.files != bundle::check(&target, &mut locks).await? {
            return Err("target_changed");
        }
        plan["status"] = json!("verified");
        if input.is_some() {
            plan["written"] = plan["total"].clone();
        }
        return Ok(plan);
    }
    if args.confirm.is_none() {
        return Ok(plan);
    }
    let vault = vault()?;
    let guard = fs::File::open(&parent).safe()?;
    guard.try_lock().map_err(|_| "busy")?;
    if target.try_exists().safe()? {
        return Err("target_exists");
    }
    if args.action == Rollback {
        fs::rename(source, target).safe()?;
        guard.sync_all().safe()?;
        plan["status"] = json!("rolled_back");
        return Ok(plan);
    }
    prepare_directory(&work, &vault, &binding)?;
    if let Some(data) = input {
        let position = transfer::apply(&data, &work, &vault, args.batch, args.once).await?;
        plan["written"] = json!(position);
        if position < data.total() {
            plan["status"] = json!("paused");
            return Ok(plan);
        }
    } else {
        bundle::copy(&source, &work, &files)?;
    }
    let published = bundle::check(&work, &mut locks).await?;
    if matches!(args.action, Restore | Snapshot) && published != files {
        return Err("mismatch");
    }
    bundle::seal(
        &work,
        &vault,
        &bundle::Seal {
            binding,
            files: published,
            kind,
        },
    )?;
    fs::File::open(&work).safe()?.sync_all().safe()?;
    fs::rename(work, target).safe()?;
    guard.sync_all().safe()?;
    plan["status"] = json!("verified");
    Ok(plan)
}

fn base_plan(action: Action) -> Value {
    use Action::Rollback;
    let mut plan = json!({"status":"planned","rules":"server-1","target_engine":"SQLite","live_downtime_seconds":0});
    plan["version"] = json!(env!("CARGO_PKG_VERSION"));
    plan["rollback"] = json!(if action == Rollback {
        "quarantine unchanged output"
    } else {
        "original remains untouched"
    });
    plan["write_to_source"] = json!(action == Rollback);
    plan["target_schema_sha256"] = json!(schema_hash());
    plan
}

async fn prepare_input(
    action: Action,
    source: &Path,
    plan: &mut Value,
    locks: &mut Vec<fs::File>,
) -> Result<(Option<source::Input>, bundle::Files, u64)> {
    use Action::{Pasarguard, Restore, Rollback};
    Ok(if action == Pasarguard {
        let input = source::Input::read(source, plan)?;
        let bytes = fs::metadata(source).safe()?.len();
        let files = std::collections::BTreeMap::from([("source".to_owned(), input.digest.clone())]);
        (Some(input), files, bytes.saturating_mul(4) + 2_097_152)
    } else {
        let files = bundle::check(source, locks).await?;
        if matches!(action, Restore | Rollback) {
            let seal = bundle::unseal(source, &vault()?)?;
            if seal.files != files || action == Restore && seal.kind != "Snapshot" {
                return Err("invalid_snapshot");
            }
        }
        let mut bytes = 0;
        for key in files.keys() {
            bytes += fs::metadata(source.join(key)).safe()?.len();
        }
        plan["ledgers"] = json!(bundle::ledger_count(&files));
        plan["requires_stopped_services"] = json!(true);
        plan["live_downtime_seconds"] = Value::Null;
        (None, files, bytes)
    })
}

fn paths(args: &Args) -> Result<(PathBuf, PathBuf, PathBuf, PathBuf)> {
    let target = std::path::absolute(&args.target).safe()?;
    let parent = target.parent().ok_or("target")?.canonicalize().safe()?;
    let name = target
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("target")?;
    let target = parent.join(name);
    let work = parent.join(format!(".{name}.partial"));
    let source = args.source.canonicalize().safe()?;
    if source.starts_with(&target)
        || target.starts_with(&source)
        || source.starts_with(&work)
        || work.starts_with(&source)
    {
        return Err("target");
    }
    Ok((parent, target, work, source))
}

fn schema_hash() -> String {
    let schema = sqlx::migrate!("../didvan-db/migrations");
    let mut digest = Sha256::new();
    for migration in schema.iter() {
        digest.update(&migration.checksum);
    }
    format!("{:x}", digest.finalize())
}

fn prepare_directory(work: &Path, vault: &SecretVault, binding: &str) -> Result<()> {
    if work.is_symlink() {
        return Err("target");
    }
    if !work.try_exists().safe()? {
        directory(work)?;
    }
    let marker = work.join("binding");
    if marker.try_exists().safe()? {
        if vault
            .decrypt(&fs::read_to_string(&marker).safe()?)
            .map_err(|_| "stale")?
            != binding
        {
            return Err("stale");
        }
    } else {
        if fs::read_dir(work).safe()?.next().is_some() {
            return Err("untracked");
        }
        bundle::write(&marker, vault.encrypt(binding).safe()?.as_bytes())?;
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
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
