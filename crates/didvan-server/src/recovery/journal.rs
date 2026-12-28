use super::{Result, Safe, bundle};
use crate::{
    auth::password::{generate_token, sha256_hex},
    error::ApiError,
    state::AppState,
};
use didvan_db::SecretVault;
use serde::{Deserialize, Serialize};
use sqlx::{Connection, SqliteConnection};
use std::{
    collections::BTreeSet,
    env,
    fs::{self, File},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
struct History {
    stream: Uuid,
    revoked: BTreeSet<String>,
}

fn location() -> Option<PathBuf> {
    env::var_os("DIDVAN_REVOCATION_LOG").map(PathBuf::from)
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn lock(path: &Path) -> Result<File> {
    if !path.is_absolute() || path.is_symlink() {
        return Err("journal_path");
    }
    let lock_path = sidecar(path, ".lock");
    if lock_path.is_symlink() {
        return Err("journal_path");
    }
    let guard = File::options()
        .create(true)
        .append(true)
        .open(lock_path)
        .safe()?;
    guard.try_lock().map_err(|_| "journal_busy")?;
    Ok(guard)
}

impl History {
    fn read(path: &Path, vault: &SecretVault) -> Result<Self> {
        if !path.is_file() || fs::metadata(path).safe()?.len() > 64 * 1024 * 1024 {
            return Err("journal");
        }
        let content = fs::read_to_string(path).safe()?;
        let head = sidecar(path, ".head");
        if !head
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() < 4096)
            || vault
                .decrypt(&fs::read_to_string(head).safe()?)
                .map_err(|_| "journal")?
                != sha256_hex(&content)
        {
            return Err("journal_head");
        }
        serde_json::from_str(&vault.decrypt(&content).map_err(|_| "journal")?)
            .map_err(|_| "journal")
    }
    fn save(&self, path: &Path, vault: &SecretVault, guard: &File) -> Result<()> {
        let encrypted = vault.encrypt(&serde_json::to_string(self).safe()?).safe()?;
        if encrypted.len() > 64 * 1024 * 1024 {
            return Err("journal_full");
        }
        let checkpoint = vault.encrypt(&sha256_hex(&encrypted)).safe()?;
        bundle::write(path, encrypted.as_bytes())?;
        bundle::write(&sidecar(path, ".head"), checkpoint.as_bytes())?;
        guard.sync_all().safe()?;
        File::open(path.parent().ok_or("journal_path")?)
            .safe()?
            .sync_all()
            .safe()
    }
    fn matches(&self, binding: &(String, i64)) -> bool {
        self.stream.to_string() == binding.0
            && i64::try_from(self.revoked.len()).is_ok_and(|n| n >= binding.1)
    }
}

async fn binding(db: &mut SqliteConnection) -> Result<Option<(String, i64)>> {
    sqlx::query_as("SELECT stream,generation FROM recovery_binding WHERE id=1")
        .fetch_optional(db)
        .await
        .safe()
}

pub async fn attach(state: &AppState) -> Result<()> {
    let mut db = state.db.pool().acquire().await.safe()?;
    let bound = binding(&mut db).await?;
    let Some(path) = location() else {
        return if bound.is_none() {
            Ok(())
        } else {
            Err("journal_required")
        };
    };
    let guard = lock(&path)?;
    if let Some(b) = bound {
        let history = History::read(&path, &state.vault)?;
        if !history.matches(&b) {
            return Err("journal_mismatch");
        }
        if i64::try_from(history.revoked.len()).safe()? > b.1 {
            drop(guard);
            let plan = review(&mut db, &state.vault).await?;
            if !plan.trusted {
                return Err("journal_mismatch");
            }
            apply(&mut db, &plan).await?;
        }
    } else {
        if path.try_exists().safe()? || sidecar(&path, ".head").try_exists().safe()? {
            return Err("journal_exists");
        }
        let history = History {
            stream: Uuid::new_v4(),
            revoked: BTreeSet::new(),
        };
        history.save(&path, &state.vault, &guard)?;
        sqlx::query("INSERT INTO recovery_binding VALUES (1,?,0)")
            .bind(history.stream.to_string())
            .execute(&mut *db)
            .await
            .safe()?;
    }
    Ok(())
}

pub async fn record(state: &AppState, id: Uuid, token: &str) -> std::result::Result<(), ApiError> {
    let Some(path) = location() else {
        return Ok(());
    };
    let failed = |_| ApiError::Internal("Independent revocation log unavailable".into());
    let guard = lock(&path).map_err(failed)?;
    let mut history = History::read(&path, &state.vault).map_err(failed)?;
    let mut db = state.db.pool().acquire().await.safe().map_err(failed)?;
    if !binding(&mut db)
        .await
        .map_err(failed)?
        .is_some_and(|b| history.matches(&b))
    {
        return Err(failed("journal"));
    }
    history.revoked.insert(sha256_hex(&format!("{id}:{token}")));
    history.save(&path, &state.vault, &guard).map_err(failed)?;
    sqlx::query("UPDATE recovery_binding SET generation=? WHERE id=1")
        .bind(
            i64::try_from(history.revoked.len())
                .safe()
                .map_err(failed)?,
        )
        .execute(&mut *db)
        .await
        .safe()
        .map_err(failed)?;
    Ok(())
}

pub(super) struct Review {
    pub locked: Vec<String>,
    pub fingerprint: String,
    pub trusted: bool,
    generation: i64,
    _lock: Option<File>,
}

pub(super) async fn review(db: &mut SqliteConnection, vault: &SecretVault) -> Result<Review> {
    let bound = binding(db).await?;
    let mut guard = None;
    let mut trusted = None;
    if let (Some(b), Some(path)) = (bound, location()) {
        guard = lock(&path).ok();
        if guard.is_some() {
            trusted = History::read(&path, vault).ok().filter(|h| h.matches(&b));
        }
    }
    let users: Vec<(String, String)> = sqlx::query_as("SELECT id,sub_token FROM users ORDER BY id")
        .fetch_all(db)
        .await
        .safe()?;
    let locked = users
        .into_iter()
        .filter_map(|(id, token)| {
            trusted
                .as_ref()
                .is_none_or(|h| h.revoked.contains(&sha256_hex(&format!("{id}:{token}"))))
                .then_some(id)
        })
        .collect();
    Ok(Review {
        locked,
        fingerprint: sha256_hex(&serde_json::to_string(&trusted).safe()?),
        trusted: trusted.is_some(),
        generation: i64::try_from(trusted.as_ref().map_or(0, |h| h.revoked.len())).safe()?,
        _lock: guard,
    })
}

pub(super) async fn apply(db: &mut SqliteConnection, review: &Review) -> Result<()> {
    let mut tx = db.begin().await.safe()?;
    sqlx::query("DELETE FROM admin_sessions")
        .execute(&mut *tx)
        .await
        .safe()?;
    if review.trusted {
        sqlx::query("UPDATE recovery_binding SET generation=? WHERE id=1")
            .bind(review.generation)
            .execute(&mut *tx)
            .await
            .safe()?;
    } else {
        sqlx::query("DELETE FROM recovery_binding")
            .execute(&mut *tx)
            .await
            .safe()?;
    }
    for id in &review.locked {
        sqlx::query("UPDATE users SET status='disabled',sub_token=? WHERE id=?")
            .bind(generate_token())
            .bind(id)
            .execute(&mut *tx)
            .await
            .safe()?;
    }
    tx.commit().await.safe()
}
