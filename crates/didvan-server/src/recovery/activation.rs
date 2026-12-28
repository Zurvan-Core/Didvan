use super::{Result, Safe, bundle, ledgers::MAX_LEDGER};
use futures_util::TryStreamExt;
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Default, Debug)]
pub struct Activation(Option<Swap>);

#[derive(Debug)]
struct Swap {
    tx: Uuid,
    hash: String,
    original: String,
    previous: PathBuf,
    next: tempfile::NamedTempFile,
    installed: bool,
    _locks: Vec<File>,
}

fn clean(path: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut side = path.as_os_str().to_owned();
        side.push(suffix);
        if !matches!(fs::symlink_metadata(side),Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
            return Err("uncheckpointed");
        }
    }
    Ok(())
}

async fn checkpoint(path: &Path, id: Uuid) -> Result<()> {
    let mut wal = false;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut side = path.as_os_str().to_owned();
        side.push(suffix);
        match fs::symlink_metadata(side) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(m) if m.is_file() && suffix == "-wal" => wal = true,
            Ok(m) if m.is_file() && suffix == "-shm" && wal => {}
            _ => return Err("uncheckpointed"),
        }
    }
    if wal {
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .pragma("trusted_schema", "OFF");
        let mut db = SqliteConnection::connect_with(&opts).await.safe()?;
        let actual: String = sqlx::query_scalar("SELECT value FROM identity WHERE id=1")
            .fetch_one(&mut db)
            .await
            .safe()?;
        if actual != id.to_string() {
            return Err("ledger_identity");
        }
        let result: (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)")
            .fetch_one(&mut db)
            .await
            .safe()?;
        db.close().await.safe()?;
        if result != (0, 0, 0) {
            return Err("uncheckpointed");
        }
    }
    Ok(())
}

async fn checked(
    path: &Path,
    id: Uuid,
    locks: &mut Vec<File>,
    live: bool,
) -> Result<SqliteConnection> {
    bundle::lock(path, locks)?;
    if live {
        checkpoint(path, id).await?;
    }
    clean(path)?;
    let mut db = bundle::open_locked(path).await?;
    let actual: String = sqlx::query_scalar("SELECT value FROM identity WHERE id=1")
        .fetch_one(&mut db)
        .await
        .safe()?;
    if actual != id.to_string() {
        return Err("ledger_identity");
    }
    let dirty:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM usage WHERE pending<>0 OR up<0 OR down<0) OR EXISTS(SELECT 1 FROM charges WHERE reserved<>0 OR up<0 OR down<0) OR EXISTS(SELECT 1 FROM offline WHERE until>unixepoch())").fetch_one(&mut db).await.safe()?;
    if dirty {
        return Err("unsettled");
    }
    Ok(db)
}

type Counter = (i64, String, String, String, i64, i64, i64);

async fn compare(current: &mut SqliteConnection, restored: &mut SqliteConnection) -> Result<()> {
    let query="SELECT 0,account,epoch,tag,up,down,0 FROM usage WHERE up<>0 OR down<>0
        UNION ALL SELECT 1,account,epoch,'',up,down,fraction FROM charges WHERE up<>0 OR down<>0 OR fraction<>0 ORDER BY 1,2,3,4";
    let mut left = sqlx::query_as::<_, Counter>(query).fetch(current);
    let mut right = sqlx::query_as::<_, Counter>(query).fetch(restored);
    loop {
        match (
            left.try_next().await.safe()?,
            right.try_next().await.safe()?,
        ) {
            (None, None) => return Ok(()),
            (Some(a), Some(b)) if a == b => {}
            _ => return Err("ledger_drift"),
        }
    }
}

impl Swap {
    async fn prepare(live: &Path, incoming: &Path, id: Uuid, hash: &str, tx: Uuid) -> Result<Self> {
        let parent = live.parent().ok_or("target")?;
        let mut locks = vec![];
        let lock = File::open(incoming).safe()?;
        lock.try_lock().map_err(|_| "busy")?;
        locks.push(lock);
        let pending = incoming.join("pending.json");
        if pending.try_exists().safe()? {
            return Err("ledger_pending");
        }
        let mut current = checked(live, id, &mut locks, true).await?;
        let staged = incoming.join(format!("{hash}.db"));
        if !staged
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= MAX_LEDGER)
        {
            return Err("ledger_digest");
        }
        let mut next = tempfile::NamedTempFile::new_in(parent).safe()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if next.as_file().metadata().safe()?.uid() != live.symlink_metadata().safe()?.uid() {
                return Err("ledger_owner");
            }
        }
        std::io::copy(&mut File::open(staged).safe()?, &mut next).safe()?;
        next.as_file().sync_all().safe()?;
        if bundle::digest(next.path())? != hash {
            return Err("ledger_digest");
        }
        let mut restored = checked(next.path(), id, &mut locks, false).await?;
        compare(&mut current, &mut restored).await?;
        let original = bundle::digest(live)?;
        let previous = parent.join(format!(".didvan-{tx}.previous"));
        let receipt = serde_json::json!({"attempt":tx,"ledger_id":id,"sha256":hash,"previous_sha256":original});
        bundle::write(&pending, &serde_json::to_vec(&receipt).safe()?)?;
        Ok(Self {
            tx,
            hash: hash.to_owned(),
            original,
            previous,
            next,
            installed: false,
            _locks: locks,
        })
    }

    fn install(&mut self, live: &Path, incoming: &Path) -> Result<()> {
        if self.installed {
            return Ok(());
        }
        clean(live)?;
        if bundle::digest(live)? != self.original || bundle::digest(self.next.path())? != self.hash
        {
            return Err("ledger_drift");
        }
        File::open(incoming).safe()?.sync_all().safe()?;
        let dir = File::open(live.parent().ok_or("target")?).safe()?;
        fs::hard_link(live, &self.previous).safe()?;
        dir.sync_all().safe()?;
        fs::rename(self.next.path(), live).safe()?;
        self.installed = true;
        dir.sync_all().safe()?;
        if bundle::digest(live)? != self.hash {
            return Err("ledger_digest");
        }
        Ok(())
    }
}

impl Activation {
    pub async fn change(
        &mut self,
        live: &Path,
        incoming: &Path,
        id: Uuid,
        hash: &str,
        tx: Uuid,
        op: &str,
    ) -> Result<()> {
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) || tx.is_nil() {
            return Err("ledger_digest");
        }
        let pending = incoming.join("pending.json");
        let done = incoming.join("activated.json");
        if self.0.is_none() {
            match op {
                "prepare" => {
                    self.0 = Some(Swap::prepare(live, incoming, id, hash, tx).await?);
                    return Ok(());
                }
                "abort" if !pending.try_exists().safe()? => return Ok(()),
                "finish" if !pending.try_exists().safe()? => {
                    let data: serde_json::Value =
                        serde_json::from_slice(&fs::read(&done).safe()?).safe()?;
                    if data["attempt"] == tx.to_string() && data["sha256"] == hash {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        let swap = self
            .0
            .as_mut()
            .filter(|s| s.tx == tx && s.hash == hash)
            .ok_or("ledger_pending")?;
        match op {
            "prepare" => return Ok(()),
            "install" => return swap.install(live, incoming),
            "abort" => {
                if swap.installed {
                    clean(live)?;
                    if bundle::digest(live)? != hash
                        || bundle::digest(&swap.previous)? != swap.original
                    {
                        return Err("ledger_drift");
                    }
                    fs::rename(&swap.previous, live).safe()?;
                    swap.installed = false;
                }
                File::open(live.parent().ok_or("target")?)
                    .safe()?
                    .sync_all()
                    .safe()?;
                fs::remove_file(pending).safe()?;
            }
            "finish" if swap.installed && bundle::digest(live)? == hash => {
                fs::rename(pending, done).safe()?;
            }
            _ => return Err("ledger_pending"),
        }
        self.0 = None;
        File::open(incoming).safe()?.sync_all().safe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

    async fn fixture(path: &Path, id: Uuid, delta: i64) -> TestResult {
        let mut db = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true),
        )
        .await?;
        sqlx::raw_sql("CREATE TABLE identity(id INTEGER PRIMARY KEY,value TEXT);CREATE TABLE usage(account TEXT,epoch TEXT,tag TEXT,up INTEGER,down INTEGER,pending INTEGER);CREATE TABLE charges(account TEXT,epoch TEXT,up INTEGER,down INTEGER,fraction INTEGER,reserved INTEGER);CREATE TABLE offline(until INTEGER);INSERT INTO usage VALUES('a','1','x',1,2,0);INSERT INTO charges VALUES('a','1',1,2,0,0)").execute(&mut db).await?;
        sqlx::query("INSERT INTO identity VALUES(1,?),(2,?)")
            .bind(id.to_string())
            .bind(Uuid::new_v4().to_string())
            .execute(&mut db)
            .await?;
        sqlx::query("UPDATE charges SET fraction=?")
            .bind(delta)
            .execute(&mut db)
            .await?;
        db.close().await?;
        Ok(())
    }

    #[tokio::test]
    async fn repeated_finish_preserves_copy_and_receipt_after_restart() -> TestResult {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let live = root.join("live");
        let id = Uuid::new_v4();
        let tx = Uuid::new_v4();
        fixture(&live, id, 0).await?;
        let original = bundle::digest(&live)?;
        let staged = root.join("stage");
        fixture(&staged, id, 0).await?;
        let hash = bundle::digest(&staged)?;
        fs::rename(staged, root.join(format!("{hash}.db")))?;
        let mut state = Activation::default();
        for op in ["prepare", "install", "finish"] {
            state.change(&live, root, id, &hash, tx, op).await?;
        }
        let mut restarted = Activation::default();
        restarted
            .change(&live, root, id, &hash, tx, "finish")
            .await?;
        assert!(
            restarted
                .change(&live, root, id, &hash, Uuid::new_v4(), "finish")
                .await
                .is_err()
        );
        assert_eq!(bundle::digest(&live)?, hash);
        assert_eq!(
            bundle::digest(&root.join(format!(".didvan-{tx}.previous")))?,
            original
        );
        assert!(!root.join("pending.json").exists());
        File::open(&live)?.try_lock()?;
        Ok(())
    }

    #[tokio::test]
    async fn refuses_unsettled_or_modified_data_and_interrupted_attempts() -> TestResult {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let live = root.join("live");
        let id = Uuid::new_v4();
        let tx = Uuid::new_v4();
        fixture(&live, id, 0).await?;
        let mut state = Activation::default();
        for statement in [
            "UPDATE usage SET pending=1",
            "UPDATE charges SET reserved=1",
            "INSERT INTO offline VALUES(unixepoch()+500)",
        ] {
            let path = root.join("stage");
            fixture(&path, id, 0).await?;
            let mut db =
                SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
                    .await?;
            sqlx::query(statement).execute(&mut db).await?;
            db.close().await?;
            let hash = bundle::digest(&path)?;
            fs::rename(path, root.join(format!("{hash}.db")))?;
            assert_eq!(
                state.change(&live, root, id, &hash, tx, "prepare").await,
                Err("unsettled")
            );
        }
        let hash = "0".repeat(64);
        fs::copy(&live, root.join(format!("{hash}.db")))?;
        assert_eq!(
            state.change(&live, root, id, &hash, tx, "prepare").await,
            Err("ledger_digest")
        );
        let hash = bundle::digest(&live)?;
        fs::copy(&live, root.join(format!("{hash}.db")))?;
        state.change(&live, root, id, &hash, tx, "prepare").await?;
        drop(state);
        let mut restarted = Activation::default();
        assert_eq!(
            restarted
                .change(&live, root, id, &hash, Uuid::new_v4(), "prepare")
                .await,
            Err("ledger_pending")
        );
        assert!(!root.join("activated.json").exists());
        Ok(())
    }

    #[tokio::test]
    async fn activation_holds_both_locks_and_undoes_only_its_own_swap() -> TestResult {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let live = root.join("live");
        let id = Uuid::new_v4();
        let tx = Uuid::new_v4();
        fixture(&live, id, 0).await?;
        let original = bundle::digest(&live)?;
        let staged = root.join("stage");
        fixture(&staged, id, 0).await?;
        let hash = bundle::digest(&staged)?;
        fs::rename(staged, root.join(format!("{hash}.db")))?;
        let mut state = Activation::default();
        state.change(&live, root, id, &hash, tx, "prepare").await?;
        assert!(File::open(&live)?.try_lock().is_err());
        assert_eq!(bundle::digest(&live)?, original);
        state.change(&live, root, id, &hash, tx, "install").await?;
        assert_eq!(bundle::digest(&live)?, hash);
        assert!(File::open(&live)?.try_lock().is_err());
        assert!(
            state
                .change(&live, root, id, &hash, Uuid::new_v4(), "abort")
                .await
                .is_err()
        );
        state.change(&live, root, id, &hash, tx, "abort").await?;
        assert_eq!(bundle::digest(&live)?, original);
        File::open(&live)?.try_lock()?;
        assert!(!root.join("activated.json").exists());
        Ok(())
    }

    #[tokio::test]
    async fn activation_refuses_busy_stale_and_dirty_ledgers() -> TestResult {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let live = root.join("live");
        let id = Uuid::new_v4();
        let tx = Uuid::new_v4();
        fixture(&live, id, 1).await?;
        let staged = root.join("stage");
        fixture(&staged, id, 0).await?;
        let hash = bundle::digest(&staged)?;
        fs::rename(staged, root.join(format!("{hash}.db")))?;
        let mut state = Activation::default();
        let file = File::open(&live)?;
        file.try_lock()?;
        assert_eq!(
            state.change(&live, root, id, &hash, tx, "prepare").await,
            Err("busy")
        );
        drop(file);
        assert_eq!(
            state.change(&live, root, id, &hash, tx, "prepare").await,
            Err("ledger_drift")
        );
        fs::write(root.join("live-shm"), b"")?;
        assert_eq!(
            state.change(&live, root, id, &hash, tx, "prepare").await,
            Err("uncheckpointed")
        );
        Ok(())
    }
}
