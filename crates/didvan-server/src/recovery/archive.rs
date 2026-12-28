use super::ledgers::Fleet;
use super::{Result, Safe, bundle, directory, journal, vault};
use crate::auth::password::sha256_hex;
use didvan_db::SecretVault;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};
use uuid::Uuid;

const BLOCK: usize = 768 * 1024;
pub const MAX: u64 = 512 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Header {
    format: String,
    files: BTreeMap<String, u64>,
    seal: String,
}

fn secret(path: &Path) -> Result<String> {
    let metadata = path.symlink_metadata().safe()?;
    if !metadata.is_file() || !(32..=4096).contains(&metadata.len()) {
        return Err("key_file");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("key_permissions");
        }
    }
    let key = fs::read_to_string(path)
        .safe()?
        .trim_end_matches(['\r', '\n'])
        .to_owned();
    if key.len() < 32 || key.chars().any(char::is_control) {
        return Err("key_file");
    }
    Ok(key)
}

pub struct Keys {
    pub master: SecretVault,
    recovery: String,
}

impl Keys {
    pub fn load() -> Result<Self> {
        let recovery = secret(Path::new(
            &env::var_os("DIDVAN_RECOVERY_KEY_FILE").ok_or("recovery_key")?,
        ))?;
        if env::var("DIDVAN_MASTER_KEY").is_ok_and(|s| s == recovery) {
            return Err("separate_keys");
        }
        Ok(Self {
            master: vault()?,
            recovery,
        })
    }

    pub fn access_token(&self, path: &Path) -> Result<String> {
        let value = secret(path)?;
        if value == self.recovery
            || env::var("DIDVAN_MASTER_KEY").is_ok_and(|s| s == value)
            || !value.bytes().all(|c| c.is_ascii_graphic())
        {
            return Err("separate_keys");
        }
        Ok(value)
    }

    fn envelope(&self, salt: &[u8]) -> Result<SecretVault> {
        SecretVault::from_passphrase(&self.recovery, salt).safe()
    }
}

fn staging(parent: &Path) -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix(".didvan-check-")
        .tempdir_in(parent)
        .safe()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).safe()?;
    }
    Ok(dir)
}

fn allowed(name: &str) -> bool {
    name == "didvan.db"
        || name
            .strip_prefix("runtime/")
            .is_some_and(bundle::runtime_file)
        || name
            .strip_prefix("ledgers/")
            .and_then(|s| s.strip_suffix(".db"))
            .is_some_and(|id| Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id))
}

fn put(out: &mut File, vault: &SecretVault, data: &[u8]) -> Result<()> {
    if data.len() > BLOCK {
        return Err("limit");
    }
    let value = vault.encrypt_bytes(data).safe()?;
    out.write_all(&u32::try_from(value.len()).safe()?.to_be_bytes())
        .safe()?;
    out.write_all(value.as_bytes()).safe()
}

fn get(input: &mut impl Read, vault: &SecretVault) -> Result<Vec<u8>> {
    let mut size = [0; 4];
    input.read_exact(&mut size).safe()?;
    let size = usize::try_from(u32::from_be_bytes(size)).safe()?;
    if size > BLOCK * 2 {
        return Err("invalid_archive");
    }
    let mut value = vec![0; size];
    input.read_exact(&mut value).safe()?;
    vault
        .decrypt_bytes(std::str::from_utf8(&value).safe()?)
        .map_err(|_| "invalid_archive")
}

fn pack(root: &Path, files: &bundle::Files, out: &mut File, keys: &Keys) -> Result<()> {
    let salt = Uuid::new_v4();
    let recovery = keys.envelope(salt.as_bytes())?;
    out.write_all(salt.as_bytes()).safe()?;
    let mut sizes = BTreeMap::new();
    let mut total = 0_u64;
    for name in files.keys() {
        let len = fs::metadata(root.join(name)).safe()?.len();
        total = total.checked_add(len).ok_or("limit")?;
        if total > MAX * 3 / 4 {
            return Err("limit");
        }
        sizes.insert(name.clone(), len);
    }
    let seal = keys
        .master
        .encrypt(&serde_json::to_string(files).safe()?)
        .safe()?;
    let header = Header {
        format: "didvan-sqlite-1".into(),
        files: sizes,
        seal,
    };
    put(out, &recovery, &serde_json::to_vec(&header).safe()?)?;
    let mut block = vec![0; BLOCK];
    for (name, len) in header.files {
        let mut file = File::open(root.join(name)).safe()?;
        let mut left = usize::try_from(len).safe()?;
        while left > 0 {
            let n = left.min(BLOCK);
            file.read_exact(&mut block[..n]).safe()?;
            put(out, &recovery, &block[..n])?;
            left -= n;
        }
    }
    out.sync_all().safe()
}

async fn extract(path: &Path, root: &Path, keys: &Keys) -> Result<bundle::Files> {
    let meta = path.symlink_metadata().safe()?;
    if !meta.is_file() || meta.len() > MAX {
        return Err("limit");
    }
    let mut input = BufReader::new(File::open(path).safe()?);
    let mut salt = [0; 16];
    input.read_exact(&mut salt).safe()?;
    let recovery = keys.envelope(&salt)?;
    let header: Header = serde_json::from_slice(&get(&mut input, &recovery)?).safe()?;
    let expected: bundle::Files = serde_json::from_str(
        &keys
            .master
            .decrypt(&header.seal)
            .map_err(|_| "master_key")?,
    )
    .safe()?;
    if header.format != "didvan-sqlite-1"
        || !expected.keys().eq(header.files.keys())
        || !expected.contains_key("didvan.db")
    {
        return Err("invalid_archive");
    }
    directory(&root.join("ledgers"))?;
    let runtime = root.join("runtime");
    if header.files.keys().any(|key| key.starts_with("runtime/")) {
        directory(&runtime)?;
    }
    for (name, len) in header.files {
        if !allowed(&name) || len == 0 || len > MAX {
            return Err("invalid_archive");
        }
        let mut out = File::create_new(root.join(name)).safe()?;
        let mut left = usize::try_from(len).safe()?;
        while left > 0 {
            let data = get(&mut input, &recovery)?;
            if data.len() != left.min(BLOCK) {
                return Err("invalid_archive");
            }
            out.write_all(&data).safe()?;
            left -= data.len();
        }
        out.sync_all().safe()?;
    }
    if input.read(&mut [0]).safe()? != 0 || bundle::check(root, &mut vec![]).await? != expected {
        return Err("mismatch");
    }
    File::open(root.join("ledgers")).safe()?.sync_all().safe()?;
    if runtime.exists() {
        File::open(runtime).safe()?.sync_all().safe()?;
    }
    Ok(expected)
}

async fn connect(path: &Path, readonly: bool) -> Result<SqliteConnection> {
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err("missing_database");
    }
    let opts = SqliteConnectOptions::new()
        .filename(path)
        .read_only(readonly)
        .pragma("trusted_schema", "OFF");
    SqliteConnection::connect_with(&opts).await.safe()
}

pub async fn snapshot(path: &Path, out: &Path) -> Result<()> {
    let mut db = connect(path, true).await?;
    sqlx::query("VACUUM INTO ?")
        .bind(out.to_str().ok_or("path")?)
        .execute(&mut db)
        .await
        .safe()?;
    db.close().await.safe()
}

fn attach_files(root: &Path, runtime: &BTreeMap<String, PathBuf>, keys: &Keys) -> Result<()> {
    if runtime.is_empty() {
        return Ok(());
    }
    let folder = root.join("runtime");
    directory(&folder)?;
    for (name, path) in runtime {
        if !bundle::runtime_file(name)
            || !path.is_absolute()
            || !path
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && (1..=16_777_216).contains(&m.len()))
        {
            return Err("runtime");
        }
        let bytes = fs::read(path).safe()?;
        let text = std::str::from_utf8(&bytes).map_err(|_| "runtime")?;
        if text.contains(&keys.recovery) || text.contains(&env::var("DIDVAN_MASTER_KEY").safe()?) {
            return Err("runtime_secret");
        }
        bundle::write(&folder.join(name), &bytes)?;
    }
    Ok(())
}

async fn capture(
    source: &Path,
    root: &Path,
    keys: &Keys,
    runtime: &BTreeMap<String, PathBuf>,
    fleet: Option<&Fleet>,
) -> Result<bundle::Files> {
    let controller = root.join("didvan.db");
    snapshot(&source.join("didvan.db"), &controller).await?;
    let mut db = connect(&controller, true).await?;
    let schema = sqlx::migrate!("../didvan-db/migrations");
    let revisions: Vec<(i64, Vec<u8>)> = sqlx::query_as(
        "SELECT version,checksum FROM _sqlx_migrations WHERE success=1 ORDER BY version",
    )
    .fetch_all(&mut db)
    .await
    .map_err(|_| "schema")?;
    if !schema
        .iter()
        .map(|m| (m.version, m.checksum.as_ref()))
        .eq(revisions.iter().map(|(id, hash)| (*id, hash.as_slice())))
    {
        return Err("schema");
    }

    let seed: Option<String> = sqlx::query_scalar("SELECT seed FROM migration_job")
        .fetch_optional(&mut db)
        .await
        .safe()?;
    if let Some(value) = seed {
        keys.master.decrypt(&value).map_err(|_| "master_key")?;
    }
    let certs: Vec<String> = sqlx::query_scalar(
        "SELECT key_pem_enc FROM certificates UNION ALL SELECT cert_pem_enc FROM certificates",
    )
    .fetch_all(&mut db)
    .await
    .safe()?;
    for value in certs {
        keys.master.decrypt(&value).map_err(|_| "master_key")?;
    }
    attach_files(root, runtime, keys)?;
    if source.join("ledgers").is_symlink() {
        return Err("ledger");
    }
    directory(&root.join("ledgers"))?;
    if let Some(peers) = fleet {
        let local = peers.validate(&mut db).await?;
        db.close().await.safe()?;
        peers.collect(source, root, local.as_deref()).await?;
    } else {
        let ids: Vec<String> = sqlx::query_scalar("SELECT ledger FROM node_ledgers")
            .fetch_all(&mut db)
            .await
            .safe()?;
        db.close().await.safe()?;
        for id in ids {
            let key = format!("ledgers/{id}.db");
            if !allowed(&key) {
                return Err("ledger");
            }
            snapshot(&source.join(&key), &root.join(&key)).await?;
        }
    }
    let files = bundle::check(root, &mut vec![]).await?;
    bundle::check_ledger_directory(source, &files)?;
    Ok(files)
}

pub async fn create(
    source: &Path,
    store: &Path,
    keys: &Keys,
    runtime: &BTreeMap<String, PathBuf>,
    fleet: Option<&Fleet>,
) -> Result<Value> {
    let work = staging(store)?;
    let files = capture(source, work.path(), keys, runtime, fleet).await?;
    let mut tmp = tempfile::NamedTempFile::new_in(store).safe()?;
    pack(work.path(), &files, tmp.as_file_mut(), keys)?;
    drop(work);
    let mut report = inspect(tmp.path(), store, keys).await?;
    let name = format!(
        "didvan-{}-{}.gzb",
        chrono::Utc::now().timestamp_millis(),
        Uuid::new_v4()
    );
    tmp.persist_noclobber(store.join(&name)).safe()?;
    File::open(store).safe()?.sync_all().safe()?;
    report["fetched_ledgers"] = json!(fleet.map_or(0, |f| f.routes().len()));
    report["file"] = json!(name);
    report["status"] = json!("created");
    Ok(report)
}

pub async fn inspect(source: &Path, stage: &Path, keys: &Keys) -> Result<Value> {
    recover(source, stage, None, None, keys, None).await
}

pub async fn restore(source: &Path, target: &Path, confirmation: Option<&str>) -> Result<Value> {
    let keys = Keys::load()?;
    recover(
        source,
        target.parent().ok_or("target")?,
        Some(target),
        confirmation,
        &keys,
        None,
    )
    .await
}

pub async fn recover(
    source: &Path,
    stage: &Path,
    target: Option<&Path>,
    confirmation: Option<&str>,
    keys: &Keys,
    fleet: Option<&Fleet>,
) -> Result<Value> {
    let start = Instant::now();
    if target.is_some_and(|p| p.is_symlink() || p.exists()) {
        return Err("target_exists");
    }
    let work = staging(stage)?;
    let files = extract(source, work.path(), keys).await?;
    let mut db = connect(&work.path().join("didvan.db"), false).await?;
    if let Some(peers) = fleet {
        peers.validate(&mut db).await?;
    }
    let review = journal::review(&mut db, &keys.master).await?;
    let (users,links,certificates):(i64,i64,i64)=sqlx::query_as("SELECT (SELECT COUNT(*) FROM users),(SELECT COUNT(*) FROM legacy_subscriptions WHERE revoked_at IS NULL),(SELECT COUNT(*) FROM certificates)").fetch_one(&mut db).await.safe()?;
    let checksum = bundle::digest(source)?;
    let plan = ("recovery-1", target, &files, &checksum, &review.fingerprint);
    let binding = sha256_hex(&match fleet {
        Some(peers) if peers.activate => {
            serde_json::to_string(&(plan, peers.routes(), "activate-v1")).safe()?
        }
        Some(peers) => serde_json::to_string(&(plan, peers.routes())).safe()?,
        None => serde_json::to_string(&plan).safe()?,
    });
    if confirmation.is_some_and(|v| v != binding) {
        return Err("stale");
    }
    journal::apply(&mut db, &review).await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&mut db)
        .await
        .safe()?;
    db.close().await.safe()?;
    let checked = bundle::check(work.path(), &mut vec![]).await?;
    let mut report = json!({"status":"checked","engine":"SQLite","users":users,"ledgers":bundle::ledger_count(&files),"runtime_files":files.keys().filter(|name|name.starts_with("runtime/")).count(),
        "links":links,"certificates":certificates,"locked":review.locked.len(),"journal":review.trusted,
        "sha256":checksum,"bytes":fs::metadata(source).safe()?.len()});
    if let Some(to) = target {
        if let Some(peers) = fleet {
            report["ledger_targets"] = json!(peers.routes());
            report["activate_on_restore"] = json!(peers.activate);
            if peers.activate && !review.trusted {
                return Err("ledger_journal");
            }
        }
        report["confirmation"] = json!(binding);
        report["status"] = json!("planned");
        if confirmation.is_some() {
            let guard = File::open(stage).safe()?;
            guard.try_lock().map_err(|_| "busy")?;
            if to.is_symlink() || to.try_exists().safe()? {
                return Err("target_exists");
            }
            if let Some(peers) = fleet {
                report["staged_ledgers"] = peers.distribute(work.path(), &checked).await?;
            }
            bundle::seal(
                work.path(),
                &keys.master,
                &bundle::Seal {
                    binding,
                    files: checked.clone(),
                    kind: "Restore".into(),
                },
            )?;
            File::open(work.path()).safe()?.sync_all().safe()?;
            if let Some(peers) = fleet.filter(|p| p.activate) {
                let tx = peers.publish(&checked, work.path(), to, &guard).await?;
                report["activation_id"] = json!(tx);
                report["activated_ledgers"] = report["staged_ledgers"].clone();
            } else {
                fs::rename(work.path(), to).safe()?;
                guard.sync_all().safe()?;
            }
            report["status"] = json!("verified");
        }
    }
    report["duration_ms"] = json!(start.elapsed().as_millis());
    Ok(report)
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keys")
    }
}
