use crate::{Database, DbError, parse_uuid};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
pub struct CoreProfile {
    pub id: Uuid,
    pub name: String,
    pub revision: i64,
    pub inbound_ids: Vec<Uuid>,
    pub node_ids: Vec<Uuid>,
}

impl Database {
    pub async fn cores(&self) -> Result<Vec<CoreProfile>, DbError> {
        let rows=sqlx::query("SELECT id,name,revision,(SELECT json_group_array(inbound_id) FROM core_members WHERE core_id=c.id) inputs,(SELECT json_group_array(node_id) FROM core_targets WHERE core_id=c.id) targets FROM core_profiles c ORDER BY name").fetch_all(self.pool()).await?;
        let decode = |s: &str| {
            serde_json::from_str::<Vec<Uuid>>(s).map_err(|e| DbError::InvalidData(e.to_string()))
        };
        rows.iter()
            .map(|r| {
                Ok(CoreProfile {
                    id: parse_uuid(r.try_get("id")?)?,
                    name: r.try_get("name")?,
                    revision: r.try_get("revision")?,
                    inbound_ids: decode(r.try_get("inputs")?)?,
                    node_ids: decode(r.try_get("targets")?)?,
                })
            })
            .collect()
    }

    pub async fn save_core(&self, core: &CoreProfile) -> Result<bool, DbError> {
        let mut tx = self.pool().begin().await?;
        let key = core.id.to_string();
        let changed = if core.revision == 0 {
            sqlx::query("INSERT OR IGNORE INTO core_profiles(name,id,revision) VALUES(?,?,1)")
                .bind(core.name.trim())
                .bind(&key)
                .execute(&mut *tx)
                .await?
        } else {
            sqlx::query("UPDATE OR IGNORE core_profiles SET name=?,revision=revision+1 WHERE id=? AND revision=?").bind(core.name.trim()).bind(&key).bind(core.revision).execute(&mut *tx).await?
        };
        if changed.rows_affected() != 1 {
            return Ok(false);
        }
        sqlx::query("DELETE FROM core_members WHERE core_id=?")
            .bind(&key)
            .execute(&mut *tx)
            .await?;
        for inbound in &core.inbound_ids {
            sqlx::query("INSERT INTO core_members VALUES(?,?)")
                .bind(&key)
                .bind(inbound.to_string())
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("DELETE FROM core_targets WHERE core_id=?")
            .bind(&key)
            .execute(&mut *tx)
            .await?;
        for node in &core.node_ids {
            let target = node.to_string();
            let inserted =
                sqlx::query("INSERT OR IGNORE INTO core_targets(node_id,core_id) VALUES(?,?)")
                    .bind(&target)
                    .bind(&key)
                    .execute(&mut *tx)
                    .await?;
            if inserted.rows_affected() != 1 {
                return Ok(false);
            }
            sqlx::query("DELETE FROM edge_inbounds WHERE node_id=?")
                .bind(&target)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO edge_inbounds SELECT ?,inbound_id FROM core_members WHERE core_id=?",
            )
            .bind(&target)
            .bind(&key)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn delete_core(&self, id: Uuid) -> Result<bool, DbError> {
        let result=sqlx::query("DELETE FROM core_profiles WHERE id=?1 AND NOT EXISTS(SELECT 1 FROM core_targets WHERE core_id=?1)").bind(id.to_string()).execute(self.pool()).await?;
        Ok(result.rows_affected() == 1)
    }
}
