use crate::{Database, DbError};
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

impl Database {
    pub async fn device_limit(&self, id: Uuid) -> Result<i64, DbError> {
        Ok(
            sqlx::query_scalar("SELECT device_limit FROM users WHERE id=?")
                .bind(id.to_string())
                .fetch_one(self.pool())
                .await?,
        )
    }

    pub async fn registered_device_count(&self, id: Uuid) -> Result<u32, DbError> {
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM subscription_devices WHERE user_id = ?1")
                .bind(id.to_string())
                .fetch_one(self.pool())
                .await?;
        Ok(u32::try_from(count).unwrap_or(0))
    }

    pub async fn record_fetch(
        &self,
        id: Uuid,
        device: Option<&str>,
        format: &str,
        client: &str,
    ) -> Result<bool, DbError> {
        let mut tx = self.pool().begin().await?;
        let user = id.to_string();
        sqlx::query("INSERT INTO subscription_fetches(user_id,format,client) VALUES(?,?,?)")
            .bind(&user)
            .bind(format)
            .bind(client)
            .execute(&mut *tx)
            .await?;
        let limit: i64 = sqlx::query_scalar("SELECT device_limit FROM users WHERE id=?")
            .bind(&user)
            .fetch_one(&mut *tx)
            .await?;
        if limit > 0 {
            let Some(digest) = device else {
                return Ok(false);
            };
            let result=sqlx::query("INSERT INTO subscription_devices(user_id,digest) SELECT ?1,?2 WHERE EXISTS(SELECT 1 FROM subscription_devices WHERE user_id=?1 AND digest=?2) OR (SELECT COUNT(*) FROM subscription_devices WHERE user_id=?1)<?3 ON CONFLICT(user_id,digest) DO UPDATE SET last_seen=CURRENT_TIMESTAMP").bind(&user).bind(digest).bind(limit).execute(&mut *tx).await?;
            if result.rows_affected() != 1 {
                return Ok(false);
            }
        }
        sqlx::query("DELETE FROM subscription_fetches WHERE user_id=?1 AND seq NOT IN (SELECT seq FROM subscription_fetches WHERE user_id=?1 ORDER BY seq DESC LIMIT 30)").bind(&user).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn edit_devices(
        &self,
        id: Uuid,
        limit: Option<u16>,
        remove: Option<&str>,
    ) -> Result<(), DbError> {
        let user = id.to_string();
        let mut tx = self.pool().begin().await?;
        if let Some(value) = limit {
            sqlx::query("UPDATE users SET device_limit=? WHERE id=?")
                .bind(i64::from(value))
                .bind(&user)
                .execute(&mut *tx)
                .await?;
        }
        if let Some(digest) = remove {
            sqlx::query(
                "DELETE FROM subscription_devices WHERE user_id=? AND (digest=?2 OR ?2='all')",
            )
            .bind(&user)
            .bind(digest)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn subscription_activity(&self, id: Uuid) -> Result<Value, DbError> {
        let limit = self.device_limit(id).await?;
        let devices:Vec<(String,String)>=sqlx::query_as("SELECT digest,last_seen FROM subscription_devices WHERE user_id=? ORDER BY last_seen DESC").bind(id.to_string()).fetch_all(self.pool()).await?;
        let history: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT at,format,client FROM subscription_fetches WHERE user_id=? ORDER BY seq DESC",
        )
        .bind(id.to_string())
        .fetch_all(self.pool())
        .await?;
        Ok(json!({"limit":limit,"devices":devices,"history":history}))
    }

    pub async fn sample_node(
        &self,
        id: Uuid,
        agent: Option<&str>,
        core: Option<&str>,
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("INSERT OR REPLACE INTO node_samples(node_id,bucket,traffic,connections,agent,core) SELECT id,unixepoch()/3600,traffic_up_bytes+traffic_down_bytes,active_connections,substr(?,1,64),substr(?,1,64) FROM nodes WHERE id=?").bind(agent).bind(core).bind(id.to_string()).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM node_samples WHERE node_id=? AND bucket<unixepoch()/3600-168")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn samples(&self, id: Uuid) -> Result<Vec<Value>, DbError> {
        sqlx::query("SELECT * FROM node_samples WHERE node_id=? ORDER BY bucket").bind(id.to_string()).fetch_all(self.pool()).await?.iter().map(|r|Ok(json!({
 "hour":r.try_get::<i64,_>("bucket")?,"total":r.try_get::<i64,_>("traffic")?,"connections":r.try_get::<i64,_>("connections")?,
 "agent":r.try_get::<Option<String>,_>("agent")?,"core":r.try_get::<Option<String>,_>("core")?
 }))).collect()
    }
}
