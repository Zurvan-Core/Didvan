use super::{Result, Safe, directory};
use didvan_db::SecretVault;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::Path,
};
use uuid::Uuid;

pub fn ledger_count(files: &Files) -> usize {
    files
        .keys()
        .filter(|name| name.starts_with("ledgers/"))
        .count()
}

pub(super) fn runtime_file(name: &str) -> bool {
    matches!(
        name,
        "links.json" | "fullchain.pem" | "privkey.pem" | "zurvan.toml" | "settings.json"
    )
}

fn runtime(root: &Path, files: &mut Files) -> Result<()> {
    let dir = root.join("runtime");
    if dir.is_symlink() {
        return Err("runtime");
    }
    if dir.try_exists().safe()? {
        for entry in fs::read_dir(dir).safe()? {
            let entry = entry.safe()?;
            let name = entry.file_name();
            let name = name.to_str().ok_or("runtime")?;
            if !runtime_file(name) || !entry.file_type().safe()?.is_file() {
                return Err("runtime");
            }
            files.insert(format!("runtime/{name}"), digest(&entry.path())?);
        }
    }
    Ok(())
}

pub type Files = BTreeMap<String, String>;
#[derive(Debug, Serialize, Deserialize)]
pub struct Seal {
    pub binding: String,
    pub kind: String,
    pub files: Files,
}

pub fn write(path: &Path, data: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("target")?).safe()?;
    tmp.write_all(data).safe()?;
    tmp.as_file().sync_all().safe()?;
    tmp.persist(path).safe()?;
    Ok(())
}

pub fn seal(root: &Path, vault: &SecretVault, value: &Seal) -> Result<()> {
    write(
        &root.join("manifest.enc"),
        vault
            .encrypt(&serde_json::to_string(value).safe()?)
            .safe()?
            .as_bytes(),
    )
}

pub fn unseal(root: &Path, vault: &SecretVault) -> Result<Seal> {
    let doc = fs::read_to_string(root.join("manifest.enc")).map_err(|_| "missing_manifest")?;
    serde_json::from_str(&vault.decrypt(&doc).map_err(|_| "invalid_snapshot")?)
        .map_err(|_| "invalid_snapshot")
}

pub fn digest(file: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut File::open(file).safe()?, &mut hash).safe()?;
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) async fn open(path: &Path, locks: &mut Vec<File>) -> Result<SqliteConnection> {
    lock(path, locks)?;
    open_locked(path).await
}

pub(super) fn lock(path: &Path, locks: &mut Vec<File>) -> Result<()> {
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err("missing_database");
    }
    let file = File::open(path).safe()?;
    file.try_lock().map_err(|_| "busy")?;
    locks.push(file);
    Ok(())
}

pub(super) async fn open_locked(path: &Path) -> Result<SqliteConnection> {
    for suffix in ["-wal", "-journal"] {
        let mut side = path.as_os_str().to_owned();
        side.push(suffix);
        if Path::new(&side).try_exists().safe()? && fs::metadata(side).safe()?.len() > 0 {
            return Err("uncheckpointed");
        }
    }
    let opts = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .immutable(true)
        .pragma("trusted_schema", "OFF");
    let mut db = SqliteConnection::connect_with(&opts).await.safe()?;
    if sqlx::query_scalar::<_, String>("PRAGMA integrity_check(1)")
        .fetch_one(&mut db)
        .await
        .safe()?
        != "ok"
        || sqlx::query("PRAGMA foreign_key_check")
            .fetch_optional(&mut db)
            .await
            .safe()?
            .is_some()
    {
        return Err("integrity");
    }
    Ok(db)
}

pub(super) fn check_ledger_directory(root: &Path, files: &Files) -> Result<()> {
    let dir = root.join("ledgers");
    if dir.is_symlink() {
        return Err("ledger");
    }
    if dir.try_exists().safe()? {
        for entry in fs::read_dir(dir).safe()? {
            let item = entry.safe()?;
            let filename = item.file_name();
            let name = filename.to_str().ok_or("ledger")?;
            let database = name
                .strip_suffix("-shm")
                .or_else(|| name.strip_suffix("-wal"))
                .unwrap_or(name);
            if !item.file_type().safe()?.is_file()
                || !files.contains_key(&format!("ledgers/{database}"))
            {
                return Err("extra_ledger");
            }
        }
    }
    Ok(())
}

pub async fn check(root: &Path, locks: &mut Vec<File>) -> Result<Files> {
    let mut db = open(&root.join("didvan.db"), locks).await?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='migration_job')",
    )
    .fetch_one(&mut db)
    .await
    .safe()?
        && sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM migration_job WHERE complete=0)",
        )
        .fetch_one(&mut db)
        .await
        .safe()?
    {
        return Err("incomplete");
    }
    let ids: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT ledger,confirmed,offered FROM node_ledgers")
            .fetch_all(&mut db)
            .await
            .safe()?;
    let pending:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pending_bytes WHERE bytes<>0) OR EXISTS(SELECT 1 FROM users WHERE staged=1)").fetch_one(&mut db).await.safe()?;
    if pending {
        return Err("unsettled");
    }
    let mut files = Files::from([("didvan.db".to_owned(), digest(&root.join("didvan.db"))?)]);
    if root.join("ledgers").is_symlink() {
        return Err("ledger");
    }
    for (ledger, confirmed, offered) in ids {
        if Uuid::parse_str(&ledger).map_err(|_| "ledger")?.to_string() != ledger
            || offered.is_some()
        {
            return Err("ledger");
        }
        let key = format!("ledgers/{ledger}.db");
        let mut edge = open(&root.join(&key), locks).await?;
        let identity: Vec<(i64, String)> =
            sqlx::query_as("SELECT id,value FROM identity WHERE id IN (1,2) ORDER BY id")
                .fetch_all(&mut edge)
                .await
                .safe()?;
        if identity != [(1, ledger.clone()), (2, confirmed)] {
            return Err("ledger");
        }
        let unsettled:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM usage WHERE pending<>0 OR up<0 OR down<0) OR EXISTS(SELECT 1 FROM charges WHERE reserved<>0 OR up<0 OR down<0) OR EXISTS(SELECT 1 FROM offline WHERE until>unixepoch())").fetch_one(&mut edge).await.safe()?;
        if unsettled {
            return Err("unsettled");
        }
        let actual:Vec<(String,String,i64,i64)>=sqlx::query_as(
          "SELECT 'user',account||'/'||epoch,up,down FROM charges WHERE up<>0 OR down<>0
           UNION ALL SELECT 'raw',account||'/'||epoch,sum(up),sum(down) FROM usage GROUP BY account,epoch HAVING sum(up)>0 OR sum(down)>0 ORDER BY 1,2")
          .fetch_all(&mut edge).await.safe()?;
        let expected:Vec<(String,String,i64,i64)>=sqlx::query_as(
          "SELECT kind,name,up,down FROM traffic_watermarks WHERE runtime_id=? AND kind IN ('user','raw') AND (up<>0 OR down<>0) ORDER BY 1,2")
          .bind(&ledger).fetch_all(&mut db).await.safe()?;
        if expected != actual {
            return Err("counter_mismatch");
        }
        files.insert(key.clone(), digest(&root.join(key))?);
    }
    check_ledger_directory(root, &files)?;
    runtime(root, &mut files)?;
    Ok(files)
}

pub fn copy(from: &Path, to: &Path, files: &Files) -> Result<()> {
    let ledgers = to.join("ledgers");
    if ledgers.is_symlink() {
        return Err("target");
    }
    if !ledgers.exists() {
        directory(&ledgers)?;
    }
    let folder = to.join("runtime");
    if folder.is_symlink() {
        return Err("target");
    }
    if files.keys().any(|key| key.starts_with("runtime/")) && !folder.try_exists().safe()? {
        directory(&folder)?;
    }
    for (key, expected) in files {
        let path = to.join(key);
        if path.is_symlink() {
            return Err("target");
        }
        if path.is_file() && digest(&path)? == *expected {
            continue;
        }
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("target")?).safe()?;
        std::io::copy(&mut File::open(from.join(key)).safe()?, tmp.as_file_mut()).safe()?;
        tmp.as_file().sync_all().safe()?;
        if digest(tmp.path())? != *expected {
            return Err("changed");
        }
        tmp.persist(path).safe()?;
    }
    if folder.exists() {
        File::open(folder).safe()?.sync_all().safe()?;
    }
    File::open(ledgers).safe()?.sync_all().safe()
}
