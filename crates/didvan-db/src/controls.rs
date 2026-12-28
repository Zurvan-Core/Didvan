use crate::{Database, DbError, parse_uuid};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

#[derive(Debug, Serialize)]
pub struct Control {
    pub id: Uuid,
    pub paused: bool,
    pub cap: i64,
    pub used: i64,
    pub monthly: bool,
}

impl Control {
    #[must_use]
    pub fn blocked(&self) -> bool {
        self.paused || (self.cap > 0 && self.used >= self.cap)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Pause,
    Resume,
    Reset,
    Sync,
    Quota { cap: i64, monthly: bool },
}

impl Database {
    pub async fn controls(&self) -> Result<Vec<Control>, DbError> {
        sqlx::query("SELECT id,paused,traffic_cap,reset_monthly,CASE WHEN reset_monthly=1 AND cap_month<>strftime('%Y-%m','now') THEN 0 ELSE max(0,traffic_up_bytes+traffic_down_bytes-traffic_base) END AS used FROM nodes WHERE is_local=0")
 .fetch_all(self.pool()).await?.iter().map(|r|Ok(Control{id:parse_uuid(r.try_get("id")?)?,paused:r.try_get("paused")?,used:r.try_get("used")?,cap:r.try_get("traffic_cap")?,monthly:r.try_get("reset_monthly")?})).collect()
    }

    pub async fn control_nodes(
        &self,
        ids: &[Uuid],
        action: &Action,
        actor: &str,
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        let detail =
            serde_json::to_string(action).map_err(|e| DbError::InvalidData(e.to_string()))?;
        for id in ids {
            let target = id.to_string();
            let query=match action{
 Action::Pause|Action::Resume=>sqlx::query("UPDATE nodes SET paused=? WHERE id=? AND is_local=0").bind(matches!(action,Action::Pause)),
 Action::Reset=>sqlx::query("UPDATE nodes SET traffic_base=traffic_up_bytes+traffic_down_bytes,cap_month=strftime('%Y-%m','now') WHERE id=? AND is_local=0"),
 Action::Quota{cap,monthly}=>sqlx::query("UPDATE nodes SET traffic_cap=?,reset_monthly=?,cap_month=strftime('%Y-%m','now') WHERE id=? AND is_local=0").bind(*cap).bind(*monthly),
 Action::Sync=>sqlx::query("UPDATE nodes SET paused=paused WHERE id=? AND is_local=0"),
 };
            if query.bind(&target).execute(&mut *tx).await?.rows_affected() != 1 {
                return Err(DbError::NotFound);
            }
            sqlx::query("INSERT INTO node_events(node_id,action,actor) VALUES(?,?,?)")
                .bind(&target)
                .bind(&detail)
                .bind(actor)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM node_events WHERE node_id=?1 AND seq NOT IN (SELECT seq FROM node_events WHERE node_id=?1 ORDER BY seq DESC LIMIT 100)").bind(&target).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn control_history(&self, id: Uuid) -> Result<Vec<serde_json::Value>, DbError> {
        sqlx::query("SELECT at,action,actor FROM node_events WHERE node_id=? ORDER BY seq DESC LIMIT 30").bind(id.to_string()).fetch_all(self.pool()).await?.iter().map(|r|{
 let action:Action=serde_json::from_str(r.try_get("action")?).map_err(|e|DbError::InvalidData(e.to_string()))?;
 Ok(serde_json::json!({"at":r.try_get::<String,_>("at")?,"actor":r.try_get::<String,_>("actor")?,"change":action}))
 }).collect()
    }
}
