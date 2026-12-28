use crate::{Database, DbError, parse_uuid};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug)]
pub struct Allocation {
    pub epoch: Uuid,
    baseline: i64,
    part: i64,
    parts: i64,
}

impl Allocation {
    pub fn raw_ceiling(&self, total: i64) -> i64 {
        total / self.parts + i64::from(self.part < total % self.parts)
    }

    pub fn ceiling(&self, total: i64) -> Option<i64> {
        if total == 0 {
            return None;
        }
        let available = (total - self.baseline).max(0);
        Some(available / self.parts + i64::from(self.part < available % self.parts))
    }
}

impl Database {
    pub async fn pin_ledger(&self, node: Uuid, ledger: Uuid) -> Result<(), DbError> {
        sqlx::query("INSERT OR IGNORE INTO node_ledgers(node_id,ledger) VALUES(?,?)")
            .bind(node.to_string())
            .bind(ledger.to_string())
            .execute(self.pool())
            .await?;
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM node_ledgers WHERE node_id=? AND ledger=?)",
        )
        .bind(node.to_string())
        .bind(ledger.to_string())
        .fetch_one(self.pool())
        .await?;
        if !valid {
            return Err(DbError::InvalidData(
                "ledger mismatch, reconcile usage before changing the node ledger".into(),
            ));
        }
        Ok(())
    }

    pub async fn offer_policy(
        &self,
        node: Uuid,
        ledger: Uuid,
        parent: Uuid,
        next: Uuid,
    ) -> Result<bool, DbError> {
        let changed = sqlx::query(
            "UPDATE node_ledgers SET confirmed=?3, offered=?4
             WHERE node_id=?1 AND ledger=?2 AND (confirmed=?3 OR offered=?3)",
        )
        .bind(node.to_string())
        .bind(ledger.to_string())
        .bind(parent.to_string())
        .bind(next.to_string())
        .execute(self.pool())
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    pub async fn confirm_policy(&self, node: Uuid, lease: Uuid) -> Result<bool, DbError> {
        let changed = sqlx::query(
            "UPDATE node_ledgers SET confirmed=offered, offered=NULL
             WHERE node_id=?1 AND offered=?2",
        )
        .bind(node.to_string())
        .bind(lease.to_string())
        .execute(self.pool())
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    pub async fn edit_edge_inbounds(&self, changes: &[(Uuid, Uuid, bool)]) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        for (node, inbound, enabled) in changes {
            let query = if *enabled {
                "INSERT INTO edge_inbounds(node_id,inbound_id) VALUES(?,?) ON CONFLICT DO NOTHING"
            } else {
                "DELETE FROM edge_inbounds WHERE node_id=? AND inbound_id=?"
            };
            sqlx::query(query)
                .bind(node.to_string())
                .bind(inbound.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_edge_inbounds(&self, node: Uuid, ids: &[Uuid]) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM edge_inbounds WHERE node_id=?")
            .bind(node.to_string())
            .execute(&mut *tx)
            .await?;
        for id in ids {
            sqlx::query("INSERT INTO edge_inbounds VALUES(?,?)")
                .bind(node.to_string())
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn edge_inbounds(&self, node: Uuid) -> Result<Vec<Uuid>, DbError> {
        sqlx::query_scalar::<_, String>("SELECT inbound_id FROM edge_inbounds WHERE node_id=?")
            .bind(node.to_string())
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(|id| parse_uuid(id))
            .collect()
    }

    pub async fn local_excluded_inbounds(&self) -> Result<Vec<Uuid>, DbError> {
        sqlx::query_scalar::<_, String>("SELECT inbound_id FROM local_excluded_inbounds")
            .fetch_all(self.pool())
            .await?
            .iter()
            .map(|id| parse_uuid(id))
            .collect()
    }

    pub async fn edit_local_inbounds(&self, changes: &[(Uuid, bool)]) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        for (inbound, enabled) in changes {
            let query = if *enabled {
                "DELETE FROM local_excluded_inbounds WHERE inbound_id=?"
            } else {
                "INSERT INTO local_excluded_inbounds(inbound_id) VALUES(?) ON CONFLICT DO NOTHING"
            };
            sqlx::query(query)
                .bind(inbound.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_local_excluded_inbounds(&self, excluded_ids: &[Uuid]) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM local_excluded_inbounds")
            .execute(&mut *tx)
            .await?;
        for id in excluded_ids {
            sqlx::query(
                "INSERT INTO local_excluded_inbounds(inbound_id) VALUES(?) ON CONFLICT DO NOTHING",
            )
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn allocate_user(&self, user: Uuid, nodes: &[Uuid]) -> Result<(), DbError> {
        let count = i64::try_from(nodes.len())
            .map_err(|_| DbError::InvalidData("too many nodes".into()))?;
        if count == 0 {
            return Err(DbError::InvalidData("empty allocation".into()));
        }
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM user_allocations WHERE user_id=?")
            .bind(user.to_string())
            .execute(&mut *tx)
            .await?;
        for (i, node) in (0_i64..).zip(nodes) {
            sqlx::query("INSERT INTO user_allocations VALUES(?,?,?,?)")
                .bind(user.to_string())
                .bind(node.to_string())
                .bind(i)
                .bind(count)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn allocations(&self, node: Uuid) -> Result<BTreeMap<Uuid, Allocation>, DbError> {
        sqlx::query_as::<_,(String,String,i64,i64,i64)>("SELECT user_id,epoch,baseline,part,parts FROM user_allocations JOIN quota_epochs USING(user_id) WHERE node_id=?")
         .bind(node.to_string()).fetch_all(self.pool()).await?.into_iter().map(|(user,epoch,baseline,part,parts)|Ok((parse_uuid(&user)?,Allocation{epoch:parse_uuid(&epoch)?,baseline,part,parts}))).collect()
    }

    pub async fn user_nodes(&self, user: Uuid) -> Result<Vec<Uuid>, DbError> {
        sqlx::query_scalar::<_, String>(
            "SELECT node_id FROM user_allocations WHERE user_id=? ORDER BY part",
        )
        .bind(user.to_string())
        .fetch_all(self.pool())
        .await?
        .iter()
        .map(|id| parse_uuid(id))
        .collect()
    }
}

impl Database {
    pub async fn provisioning_result(
        &self,
        owner: Uuid,
        operation: Uuid,
    ) -> Result<Option<(String, Option<String>)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT payload,user_id FROM provisioning_requests WHERE owner=? AND operation=?",
        )
        .bind(owner.to_string())
        .bind(operation.to_string())
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn activate_user(
        &self,
        user: Uuid,
        status: &str,
        owner: Uuid,
        operation: Option<Uuid>,
        payload: &str,
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        if let Some(op) = operation {
            sqlx::query("INSERT INTO provisioning_requests VALUES(?,?,?,?)")
                .bind(owner.to_string())
                .bind(op.to_string())
                .bind(payload)
                .bind(user.to_string())
                .execute(&mut *tx)
                .await?;
        }
        let res =
            sqlx::query("UPDATE users SET status=?,updated_at=?,staged=0 WHERE id=? AND staged=1")
                .bind(status)
                .bind(chrono::Utc::now().to_rfc3339())
                .bind(user.to_string())
                .execute(&mut *tx)
                .await?;
        if res.rows_affected() != 1 {
            return Err(DbError::NotFound);
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn recover_provisioning(&self, managed: bool) -> Result<(), DbError> {
        if sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM migration_job WHERE complete=0)",
        )
        .fetch_one(self.pool())
        .await?
        {
            return Err(DbError::InvalidData("incomplete server migration".into()));
        }
        if !managed {
            let pinned: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM node_ledgers JOIN nodes ON nodes.id=node_id WHERE is_local=1)",
            )
            .fetch_one(self.pool()).await?;
            if pinned {
                return Err(DbError::InvalidData(
                    "this database requires ZURVAN_LEDGER".into(),
                ));
            }
        }
        sqlx::query("DELETE FROM users WHERE staged=1")
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn abort_provisioning(&self, user: Uuid) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM provisioning_requests WHERE user_id=?")
            .bind(user.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM users WHERE id=?")
            .bind(user.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use didvan_shared::{CreateNodeRequest, UpsertInboundRequest};

    #[tokio::test]
    async fn edge_edits_are_atomic_and_preserve_unrelated_listeners() -> Result<(), DbError> {
        let db = Database::connect("sqlite::memory:").await?;
        let local = db.ensure_local_node().await?;
        let edge = db
            .create_node(&CreateNodeRequest {
                name: "test-edge".into(),
                address: "127.0.0.2".into(),
                api_port: 9090,
                tags: vec![],
                country_code: None,
                lat: None,
                lon: None,
                allowed_ips: vec![],
            })
            .await?
            .id;
        let listener = |tag: &str, port| UpsertInboundRequest {
            tag: tag.to_string(),
            port,
            protocol: "vless".into(),
            ..Default::default()
        };
        let a = db.create_inbound(local, &listener("a", 12345)).await?.id;
        let b = db.create_inbound(local, &listener("b", 12346)).await?.id;
        db.edit_edge_inbounds(&[(edge, a, true), (edge, b, true)])
            .await?;
        db.edit_edge_inbounds(&[(edge, b, true), (edge, a, false)])
            .await?;
        assert_eq!(db.edge_inbounds(edge).await?, vec![b]);
        assert!(
            db.edit_edge_inbounds(&[(edge, b, false), (Uuid::nil(), a, true)])
                .await
                .is_err()
        );
        assert_eq!(db.edge_inbounds(edge).await?, vec![b]);
        Ok(())
    }
}
