use crate::{Database, DbError, parse_uuid};
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
pub struct AccessProfile {
    pub id: Uuid,
    pub name: String,
    pub permissions: BTreeMap<String, String>,
    pub admins: Vec<Uuid>,
}
impl Database {
    pub async fn access_profiles(&self) -> Result<Vec<AccessProfile>, DbError> {
        sqlx::query("SELECT id,name,permissions,(SELECT json_group_array(admin_id) FROM operator_profiles WHERE profile_id=p.id) admins FROM access_profiles p ORDER BY name").fetch_all(self.pool()).await?.iter().map(|r|Ok(AccessProfile{
 id:parse_uuid(r.try_get("id")?)?,name:r.try_get("name")?,
 permissions:serde_json::from_str(r.try_get("permissions")?).map_err(|e|DbError::InvalidData(e.to_string()))?,
 admins:serde_json::from_str(r.try_get("admins")?).map_err(|e|DbError::InvalidData(e.to_string()))?,
 })).collect()
    }

    pub async fn permission(&self, id: Uuid, section: &str) -> Result<Option<String>, DbError> {
        Ok(sqlx::query_scalar("SELECT coalesce(json_extract(permissions, '$.'||?), 'none') FROM operator_profiles o JOIN access_profiles p ON p.id=o.profile_id WHERE admin_id=?").bind(section).bind(id.to_string()).fetch_optional(self.pool()).await?)
    }

    pub async fn admin_permissions(
        &self,
        id: Uuid,
    ) -> Result<Option<BTreeMap<String, String>>, DbError> {
        let raw: Option<String> = sqlx::query_scalar(
            "SELECT p.permissions FROM operator_profiles o JOIN access_profiles p ON p.id=o.profile_id WHERE o.admin_id=?",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool())
        .await?;
        raw.map(|s| {
            serde_json::from_str::<BTreeMap<String, String>>(&s)
                .map_err(|e| DbError::InvalidData(e.to_string()))
        })
        .transpose()
    }

    pub async fn save_access(&self, profile: &AccessProfile) -> Result<bool, DbError> {
        let mut tx = self.pool().begin().await?;
        let key = profile.id.to_string();
        sqlx::query("INSERT INTO access_profiles(id,name,permissions) VALUES(?,?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name,permissions=excluded.permissions").bind(&key).bind(profile.name.trim()).bind(serde_json::to_string(&profile.permissions).map_err(|e|DbError::InvalidData(e.to_string()))?).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM operator_profiles WHERE profile_id=?")
            .bind(&key)
            .execute(&mut *tx)
            .await?;
        for admin in &profile.admins {
            let inserted=sqlx::query("INSERT OR IGNORE INTO operator_profiles SELECT id,? FROM admins WHERE id=? AND role<>'super_admin'").bind(&key).bind(admin.to_string()).execute(&mut *tx).await?;
            if inserted.rows_affected() != 1 {
                return Ok(false);
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn delete_access(&self, id: Uuid) -> Result<bool, DbError> {
        Ok(sqlx::query("DELETE FROM access_profiles WHERE id=?1 AND NOT EXISTS(SELECT 1 FROM operator_profiles WHERE profile_id=?1)").bind(id.to_string()).execute(self.pool()).await?.rows_affected()==1)
    }

    pub async fn next_plans(&self) -> Result<BTreeMap<String, String>, DbError> {
        Ok(
            sqlx::query_as::<_, (String, String)>("SELECT user_id,preset_id FROM next_plans")
                .fetch_all(self.pool())
                .await?
                .into_iter()
                .collect(),
        )
    }

    pub async fn stage_plans(
        &self,
        ids: &[Uuid],
        preset: Option<Uuid>,
        now: bool,
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        for id in ids {
            if let Some(plan) = preset {
                sqlx::query("INSERT INTO next_plans(user_id,preset_id,apply_now) VALUES(?,?,?) ON CONFLICT(user_id) DO UPDATE SET preset_id=excluded.preset_id,apply_now=excluded.apply_now").bind(id.to_string()).bind(plan.to_string()).bind(now).execute(&mut *tx).await?;
            } else {
                sqlx::query("DELETE FROM next_plans WHERE user_id=?")
                    .bind(id.to_string())
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn change_owner(&self, ids: &[Uuid], owner: Uuid) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        for id in ids {
            sqlx::query("UPDATE users SET owner_admin_id=? WHERE id=?")
                .bind(owner.to_string())
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn apply_plans(&self) -> Result<u64, DbError> {
        let mut tx = self.pool().begin().await?;
        let rows=sqlx::query("SELECT q.user_id,p.traffic_limit_gb,p.expire_days,p.ip_limit,p.reset_strategy FROM next_plans q JOIN plan_presets p ON p.id=q.preset_id JOIN users u ON u.id=q.user_id WHERE (u.status IN ('limited','expired') OR (q.apply_now=1 AND u.status='active')) AND NOT EXISTS(SELECT 1 FROM admins a WHERE a.id=u.owner_admin_id AND a.role='reseller') AND u.raw_limit IS NULL AND u.staged=0").fetch_all(&mut *tx).await?;
        let mut count = 0;
        for row in rows {
            let user: String = row.try_get("user_id")?;
            let days: i32 = row.try_get("expire_days")?;
            let gb: i64 = row.try_get("traffic_limit_gb")?;
            let Some(bytes) = gb.checked_mul(1 << 30) else {
                continue;
            };
            if days < 0 || gb < 0 {
                continue;
            }
            let now = Utc::now();
            let until = if days == 0 {
                None
            } else {
                let Some(time) = now.checked_add_signed(Duration::days(i64::from(days))) else {
                    continue;
                };
                Some(time.to_rfc3339())
            };
            sqlx::query("UPDATE users SET status='active',traffic_limit_bytes=?,traffic_used_bytes=0,raw_used=0,ip_limit=?,expire_at=?,reset_strategy=?,updated_at=? WHERE id=?")
 .bind(bytes).bind(row.try_get::<i32,_>("ip_limit")?).bind(until).bind(row.try_get::<String,_>("reset_strategy")?).bind(now.to_rfc3339()).bind(&user).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM next_plans WHERE user_id=?")
                .bind(&user)
                .execute(&mut *tx)
                .await?;
            count += 1;
        }
        tx.commit().await?;
        Ok(count)
    }
}
