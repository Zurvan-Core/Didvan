use didvan_shared::{AgentTrafficDelta, TrafficSnapshot};
use sqlx::SqliteConnection;

use crate::{Database, DbError};

async fn advance(
    conn: &mut SqliteConnection,
    runtime: &str,
    kind: &str,
    item: &AgentTrafficDelta,
) -> Result<(u64, u64), DbError> {
    let invalid = |_| DbError::InvalidData("traffic counter exceeds SQLite range".into());
    let up = i64::try_from(item.bytes_up).map_err(invalid)?;
    let down = i64::try_from(item.bytes_down).map_err(invalid)?;
    let (a, b): (i64, i64) = sqlx::query_as(
        "SELECT up, down FROM traffic_watermarks WHERE runtime_id=? AND kind=? AND name=?",
    )
    .bind(runtime)
    .bind(kind)
    .bind(&item.name)
    .fetch_optional(&mut *conn)
    .await?
    .unwrap_or_default();
    if up <= a && down <= b {
        return Ok((0, 0));
    }
    sqlx::query("INSERT OR REPLACE INTO traffic_watermarks VALUES (?, ?, ?, ?, ?)")
        .bind(runtime)
        .bind(kind)
        .bind(&item.name)
        .bind(up.max(a))
        .bind(down.max(b))
        .execute(&mut *conn)
        .await?;
    Ok((up.abs_diff(up.min(a)), down.abs_diff(down.min(b))))
}

async fn record_user_history(
    conn: &mut SqliteConnection,
    user_id: uuid::Uuid,
    up: u64,
    down: u64,
) -> Result<(), DbError> {
    if up == 0 && down == 0 {
        return Ok(());
    }
    let bucket_hour = chrono::Utc::now().timestamp().div_euclid(3600);
    let up_i = i64::try_from(up).unwrap_or(i64::MAX);
    let down_i = i64::try_from(down).unwrap_or(i64::MAX);
    sqlx::query(
        "INSERT INTO user_traffic_history (user_id, bucket_hour, bytes_up, bytes_down) \
         VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(user_id, bucket_hour) DO UPDATE SET \
         bytes_up = bytes_up + excluded.bytes_up, bytes_down = bytes_down + excluded.bytes_down",
    )
    .bind(user_id.to_string())
    .bind(bucket_hour)
    .bind(up_i)
    .bind(down_i)
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM user_traffic_history WHERE bucket_hour < ?1")
        .bind(bucket_hour - 840)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

impl Database {
    pub async fn apply_snapshot(
        &self,
        node: Option<&str>,
        snapshot: &TrafficSnapshot,
    ) -> Result<Vec<String>, DbError> {
        let (disabled, _) = self.apply_snapshot_detailed(node, snapshot).await?;
        Ok(disabled)
    }

    pub async fn apply_snapshot_detailed(
        &self,
        node: Option<&str>,
        snapshot: &TrafficSnapshot,
    ) -> Result<(Vec<String>, Vec<String>), DbError> {
        let runtime = snapshot.runtime_id.to_string();
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let mut disabled = Vec::new();
        let mut newly_limited = Vec::new();
        let mut total = (0_u64, 0_u64);
        let actual = snapshot.raw_users.as_deref().unwrap_or(&snapshot.users);
        if actual.len() != snapshot.users.len() {
            return Err(DbError::InvalidData("incomplete raw traffic report".into()));
        }
        let mut raw = std::collections::HashMap::new();
        for item in actual {
            if raw.insert(&item.name, item).is_some() {
                return Err(DbError::InvalidData("duplicate traffic account".into()));
            }
        }
        for item in &snapshot.users {
            let source = raw
                .remove(&item.name)
                .ok_or_else(|| DbError::InvalidData("missing raw account".into()))?;
            let (rx, tx_bytes) = advance(&mut tx, &runtime, "raw", source).await?;
            let resolved = if snapshot.durable {
                let (account, epoch) = item
                    .name
                    .split_once('/')
                    .ok_or_else(|| DbError::InvalidData("bad ledger account".into()))?;
                sqlx::query("INSERT INTO pending_bytes VALUES(?,?,?) ON CONFLICT(ledger,account) DO UPDATE SET bytes=excluded.bytes")
                    .bind(&runtime).bind(&item.name).bind(item.unsettled).execute(&mut *tx).await?;
                sqlx::query_scalar::<_,String>("SELECT username FROM users JOIN quota_epochs ON users.id=quota_epochs.user_id JOIN user_allocations AS a ON a.user_id=users.id JOIN node_ledgers AS l ON a.node_id=l.node_id WHERE users.id=? AND quota_epochs.epoch=replace(?,'-','') AND l.ledger=?")
                    .bind(account).bind(epoch).bind(&runtime).fetch_optional(&mut *tx).await?
            } else {
                Some(item.name.clone())
            };
            let (up, down) = advance(&mut tx, &runtime, "user", item).await?;
            if (up, down, rx, tx_bytes) == (0, 0, 0, 0) {
                continue;
            }
            total.0 = total.0.saturating_add(rx);
            total.1 = total.1.saturating_add(tx_bytes);
            let Some(name) = resolved else { continue };
            if let Some((id, status, limit, used)) = Self::record_user_traffic_delta(
                &mut tx,
                &name,
                up,
                down,
                rx.saturating_add(tx_bytes),
            )
            .await?
            {
                record_user_history(&mut tx, id, up, down).await?;
                if status == "active" && limit > 0 && used >= limit {
                    sqlx::query("UPDATE users SET status='limited' WHERE id=?")
                        .bind(id.to_string())
                        .execute(&mut *tx)
                        .await?;
                    newly_limited.push(name);
                }
            }
        }
        for item in &snapshot.inbounds {
            let (up, down) = advance(&mut tx, &runtime, "inbound", item).await?;
            if (up, down) == (0, 0) {
                continue;
            }
            if let Some((id, true, limit, used)) =
                Self::record_inbound_traffic_delta(&mut tx, &item.name, up, down).await?
                && limit > 0
                && used >= limit
            {
                sqlx::query("UPDATE inbounds SET is_enabled=0 WHERE id=?")
                    .bind(id.to_string())
                    .execute(&mut *tx)
                    .await?;
                disabled.push(item.name.clone());
            }
        }
        if total != (0, 0) {
            let result = sqlx::query(
                "UPDATE nodes SET traffic_base=CASE WHEN reset_monthly=1 AND cap_month<>strftime('%Y-%m','now') THEN traffic_up_bytes+traffic_down_bytes ELSE traffic_base END,
                 cap_month=strftime('%Y-%m','now'), traffic_up_bytes=traffic_up_bytes+?1, traffic_down_bytes=traffic_down_bytes+?2
                 WHERE (?3 IS NULL AND is_local=1) OR (name=?3 AND is_local=0)",
            )
            .bind(i64::try_from(total.0).map_err(|_| DbError::InvalidData("upload overflow".into()))?)
            .bind(i64::try_from(total.1).map_err(|_| DbError::InvalidData("download overflow".into()))?)
            .bind(node)
            .execute(&mut *tx).await?;
            if result.rows_affected() != 1 {
                return Err(DbError::NotFound);
            }
        }
        sqlx::query("UPDATE nodes SET last_snapshot_at=unixepoch() WHERE (?1 IS NULL AND is_local=1) OR (name=?1 AND is_local=0)")
            .bind(node).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok((disabled, newly_limited))
    }

    pub async fn pending_revocations(&self) -> Result<Vec<String>, DbError> {
        Ok(
            sqlx::query_scalar("SELECT username FROM pending_revocations")
                .fetch_all(self.pool())
                .await?,
        )
    }

    pub async fn acknowledge_revocation(&self, name: &str) -> Result<(), DbError> {
        sqlx::query("DELETE FROM pending_revocations WHERE username=?")
            .bind(name)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[tokio::test]
    async fn counters_and_revocations_survive_replay_and_rollback() -> Result<(), DbError> {
        let db = Database::connect("sqlite::memory:").await?;
        db.ensure_local_node().await?;
        let user = db
            .create_user(
                "test",
                None,
                "active",
                100,
                None,
                None,
                0,
                "test-token",
                "no_reset",
                None,
            )
            .await?;
        let mut sample = TrafficSnapshot {
            raw_users: None,
            applied_lease: None,
            durable: false,
            runtime_id: Uuid::new_v4(),
            users: vec![AgentTrafficDelta {
                unsettled: 0,
                name: "test".into(),
                bytes_up: 60,
                bytes_down: 10,
            }],
            inbounds: vec![],
        };
        db.set_rate("users", user.id, Some(50), Some(200)).await?;
        let mut raw = sample.users.clone();
        raw[0].bytes_up = 130;
        sample.raw_users = Some(raw);
        assert!(db.apply_snapshot(Some("unknown"), &sample).await.is_err());
        assert_eq!(
            db.get_user_by_id(user.id)
                .await?
                .ok_or(DbError::NotFound)?
                .traffic_used_bytes,
            0
        );
        db.apply_snapshot(None, &sample).await?;
        db.apply_snapshot(None, &sample).await?;
        let rates = db.rates().await?;
        assert_eq!(rates.raw[&user.id], 140);
        assert_eq!(rates.users[&user.id], 50);
        assert_eq!(rates.limits[&user.id], 200);
        sample.users[0].bytes_up = 20;
        sample.users[0].bytes_down = 15;
        db.apply_snapshot(None, &sample).await?;
        assert_eq!(
            db.get_user_by_id(user.id)
                .await?
                .ok_or(DbError::NotFound)?
                .traffic_used_bytes,
            75
        );
        sample.runtime_id = Uuid::new_v4();
        db.apply_snapshot(None, &sample).await?;
        let current = db.get_user_by_id(user.id).await?.ok_or(DbError::NotFound)?;
        assert_eq!(current.traffic_used_bytes, 110);
        assert_eq!(current.status, "limited");
        assert_eq!(db.pending_revocations().await?, ["test"]);
        db.acknowledge_revocation("test").await?;
        assert_eq!(db.pending_revocations().await?, Vec::<String>::new());
        Ok(())
    }
}
