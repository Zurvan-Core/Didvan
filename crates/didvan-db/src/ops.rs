use chrono::{DateTime, Utc};
use didvan_shared::{
    CreateNodeRequest, CreatePlanPresetRequest, FirewallBanRecord, NodeRecord,
    NotificationChannelView, PlanPresetRecord, ResellerQuotaView, UpsertResellerQuotaRequest,
    UserRecord,
};
use sqlx::Row;
use uuid::Uuid;

use crate::{Database, DbError, parse_dt, parse_uuid};

impl Database {
    pub async fn username_exists(&self, username: &str) -> Result<bool, DbError> {
        Ok(
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE username=?)")
                .bind(username)
                .fetch_one(self.pool())
                .await?,
        )
    }

    pub async fn list_users(&self) -> Result<Vec<UserRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, username, email, status, traffic_limit_bytes, traffic_used_bytes, \
             expire_at, on_hold_duration_secs, ip_limit, sub_token, reset_strategy, \
             owner_admin_id, note, created_at, updated_at FROM users ORDER BY created_at DESC",
        )
        .fetch_all(self.pool())
        .await?;
        let mut users: Vec<UserRecord> =
            rows.iter().map(parse_user_row).collect::<Result<_, _>>()?;
        self.attach_user_groups(&mut users).await?;
        Ok(users)
    }

    pub async fn list_users_by_owner(
        &self,
        owner_admin_id: Uuid,
    ) -> Result<Vec<UserRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, username, email, status, traffic_limit_bytes, traffic_used_bytes, \
             expire_at, on_hold_duration_secs, ip_limit, sub_token, reset_strategy, \
             owner_admin_id, note, created_at, updated_at FROM users WHERE owner_admin_id = ?1 ORDER BY created_at DESC",
        )
        .bind(owner_admin_id.to_string())
        .fetch_all(self.pool())
        .await?;
        let mut users: Vec<UserRecord> =
            rows.iter().map(parse_user_row).collect::<Result<_, _>>()?;
        self.attach_user_groups(&mut users).await?;
        Ok(users)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_user(
        &self,
        username: &str,
        email: Option<&str>,
        status: &str,
        traffic_limit_bytes: i64,
        expire_at: Option<DateTime<Utc>>,
        on_hold_duration_secs: Option<i64>,
        ip_limit: i32,
        sub_token: &str,
        reset_strategy: &str,
        owner_admin_id: Option<Uuid>,
    ) -> Result<UserRecord, DbError> {
        let mut conn = self.pool().acquire().await?;
        Self::create_user_on(
            &mut conn,
            username,
            email,
            status,
            traffic_limit_bytes,
            expire_at,
            on_hold_duration_secs,
            ip_limit,
            sub_token,
            reset_strategy,
            owner_admin_id,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn create_user_on(
        conn: &mut sqlx::SqliteConnection,
        username: &str,
        email: Option<&str>,
        status: &str,
        traffic_limit_bytes: i64,
        expire_at: Option<DateTime<Utc>>,
        on_hold_duration_secs: Option<i64>,
        ip_limit: i32,
        sub_token: &str,
        reset_strategy: &str,
        owner_admin_id: Option<Uuid>,
    ) -> Result<UserRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        sqlx::query(
            "INSERT INTO users (id, username, email, status, traffic_limit_bytes, traffic_used_bytes, \
             expire_at, on_hold_duration_secs, ip_limit, sub_token, reset_strategy, owner_admin_id, \
             created_at, updated_at, staged) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, ?13)",
        )
        .bind(id.to_string())
        .bind(username.trim())
        .bind(email)
        .bind(status)
        .bind(traffic_limit_bytes)
        .bind(expire_at.map(|d| d.to_rfc3339()))
        .bind(on_hold_duration_secs)
        .bind(i64::from(ip_limit))
        .bind(sub_token)
        .bind(reset_strategy)
        .bind(owner_admin_id.map(|u| u.to_string()))
        .bind(&now_str)
        .bind(status=="provisioning")
        .execute(&mut *conn)
        .await?;

        Ok(UserRecord {
            id,
            username: username.trim().to_owned(),
            email: email.map(str::to_owned),
            status: status.to_owned(),
            traffic_limit_bytes,
            traffic_used_bytes: 0,
            expire_at,
            on_hold_duration_secs,
            ip_limit,
            sub_token: sub_token.to_owned(),
            reset_strategy: reset_strategy.to_owned(),
            owner_admin_id,
            online: false,
            active_connections: 0,
            group_ids: Vec::new(),
            note: String::new(),
            created_at: now,
            updated_at: now,
        })
    }

    pub async fn bind_user_inbounds(
        &self,
        user_id: Uuid,
        inbound_ids: &[Uuid],
        credential_enc: &str,
    ) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        for inbound_id in inbound_ids {
            let _ = sqlx::query(
                "INSERT OR IGNORE INTO user_inbounds (user_id, inbound_id, credential_enc, credential_kind, extra_json, enabled, created_at, direct_access) \
                 VALUES (?1, ?2, ?3, 'uuid', '{}', 1, ?4, 1)",
            )
            .bind(user_id.to_string())
            .bind(inbound_id.to_string())
            .bind(credential_enc)
            .bind(&now)
            .execute(self.pool())
            .await?;
        }
        Ok(())
    }

    pub async fn upsert_user_inbound_binding(
        &self,
        user_id: Uuid,
        inbound_id: Uuid,
        credential_kind: &str,
        credential_enc: &str,
        extra_json: &str,
    ) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO user_inbounds (user_id, inbound_id, credential_enc, credential_kind, extra_json, enabled, created_at, direct_access) \
             VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, 1) \
             ON CONFLICT(user_id, inbound_id) DO UPDATE SET \
             credential_enc = excluded.credential_enc, credential_kind = excluded.credential_kind, \
             extra_json = excluded.extra_json, enabled = 1, direct_access = 1",
        )
        .bind(user_id.to_string())
        .bind(inbound_id.to_string())
        .bind(credential_enc)
        .bind(credential_kind)
        .bind(extra_json)
        .bind(&now)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn list_all_user_inbound_bindings(
        &self,
    ) -> Result<Vec<didvan_shared::UserInboundBinding>, DbError> {
        self.inbound_bindings(None).await
    }

    pub async fn user_inbound_bindings(
        &self,
        user: Uuid,
    ) -> Result<Vec<didvan_shared::UserInboundBinding>, DbError> {
        self.inbound_bindings(Some(user)).await
    }

    async fn inbound_bindings(
        &self,
        user: Option<Uuid>,
    ) -> Result<Vec<didvan_shared::UserInboundBinding>, DbError> {
        let sql = "SELECT b.user_id, b.inbound_id, b.credential_kind, b.credential_enc, b.extra_json, \
             (b.enabled AND (b.direct_access OR EXISTS (SELECT 1 FROM user_groups ug \
             JOIN inbound_groups g ON ug.group_id=g.id AND NOT g.is_disabled \
             JOIN inbound_group_members gm ON gm.group_id=g.id WHERE ug.user_id=b.user_id AND gm.inbound_id=b.inbound_id))) AS enabled, \
             CASE WHEN json_valid(i.transport_json) THEN \
             COALESCE(lower(json_extract(i.transport_json, '$.type')) = 'worker-ws', 0) ELSE 0 END AS worker \
             FROM user_inbounds b JOIN inbounds i ON i.id = b.inbound_id";
        let rows = if let Some(id) = user {
            sqlx::query(&format!("{sql} WHERE b.user_id = ?1"))
                .bind(id.to_string())
                .fetch_all(self.pool())
                .await?
        } else {
            sqlx::query(sql).fetch_all(self.pool()).await?
        };
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let user_str: String = row.try_get("user_id")?;
            let inbound_str: String = row.try_get("inbound_id")?;
            let enabled_i: i64 = row.try_get("enabled")?;
            out.push(didvan_shared::UserInboundBinding {
                worker: row.try_get("worker")?,
                user_id: parse_uuid(&user_str)?,
                inbound_id: parse_uuid(&inbound_str)?,
                credential_kind: row.try_get("credential_kind")?,
                credential_enc: row.try_get("credential_enc")?,
                extra_json: row.try_get("extra_json")?,
                enabled: enabled_i != 0,
            });
        }
        Ok(out)
    }

    pub async fn get_user_by_id(
        &self,
        id: Uuid,
    ) -> Result<Option<didvan_shared::UserRecord>, DbError> {
        let row = sqlx::query(
            "SELECT id, username, email, status, traffic_limit_bytes, traffic_used_bytes, \
             expire_at, on_hold_duration_secs, ip_limit, sub_token, reset_strategy, \
             owner_admin_id, note, created_at, updated_at FROM users WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool())
        .await?;
        let mut user = row.as_ref().map(parse_user_row).transpose()?;
        if let Some(ref mut u) = user {
            u.group_ids = self.list_user_group_ids(u.id).await?;
        }
        Ok(user)
    }

    async fn attach_user_groups(&self, users: &mut [UserRecord]) -> Result<(), DbError> {
        if users.is_empty() {
            return Ok(());
        }
        let rows = sqlx::query("SELECT user_id, group_id FROM user_groups ORDER BY group_id ASC")
            .fetch_all(self.pool())
            .await?;
        let mut by_user: std::collections::HashMap<Uuid, Vec<Uuid>> =
            std::collections::HashMap::new();
        for row in rows {
            let uid_s: String = row.try_get("user_id")?;
            let gid_s: String = row.try_get("group_id")?;
            by_user
                .entry(parse_uuid(&uid_s)?)
                .or_default()
                .push(parse_uuid(&gid_s)?);
        }
        for u in users.iter_mut() {
            if let Some(gids) = by_user.remove(&u.id) {
                u.group_ids = gids;
            }
        }
        Ok(())
    }

    pub async fn list_user_group_ids(&self, user_id: Uuid) -> Result<Vec<Uuid>, DbError> {
        let rows = sqlx::query(
            "SELECT group_id FROM user_groups WHERE user_id = ?1 ORDER BY group_id ASC",
        )
        .bind(user_id.to_string())
        .fetch_all(self.pool())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let s: String = row.try_get("group_id")?;
            out.push(parse_uuid(&s)?);
        }
        Ok(out)
    }

    pub async fn list_group_user_ids(&self, group_id: Uuid) -> Result<Vec<Uuid>, DbError> {
        let rows =
            sqlx::query("SELECT user_id FROM user_groups WHERE group_id = ?1 ORDER BY user_id ASC")
                .bind(group_id.to_string())
                .fetch_all(self.pool())
                .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let s: String = row.try_get("user_id")?;
            out.push(parse_uuid(&s)?);
        }
        Ok(out)
    }

    pub async fn replace_user_groups(
        &self,
        user_id: Uuid,
        group_ids: &[Uuid],
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM user_groups WHERE user_id = ?1")
            .bind(user_id.to_string())
            .execute(&mut *tx)
            .await?;
        let mut seen = Vec::new();
        for gid in group_ids {
            if !seen.contains(gid) {
                seen.push(*gid);
                sqlx::query(
                    "INSERT OR IGNORE INTO user_groups (user_id, group_id) VALUES (?1, ?2)",
                )
                .bind(user_id.to_string())
                .bind(gid.to_string())
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn replace_group_users(
        &self,
        group_id: Uuid,
        user_ids: &[Uuid],
    ) -> Result<Vec<Uuid>, DbError> {
        let prev = self.list_group_user_ids(group_id).await?;
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM user_groups WHERE group_id = ?1")
            .bind(group_id.to_string())
            .execute(&mut *tx)
            .await?;
        let mut seen = Vec::new();
        for uid in user_ids {
            if !seen.contains(uid) {
                seen.push(*uid);
                sqlx::query(
                    "INSERT OR IGNORE INTO user_groups (user_id, group_id) VALUES (?1, ?2)",
                )
                .bind(uid.to_string())
                .bind(group_id.to_string())
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        let mut affected = prev;
        for uid in &seen {
            if !affected.contains(uid) {
                affected.push(*uid);
            }
        }
        Ok(affected)
    }

    pub async fn list_inbound_ids_for_groups(
        &self,
        group_ids: &[Uuid],
    ) -> Result<Vec<Uuid>, DbError> {
        let mut out = Vec::new();
        for gid in group_ids {
            let rows =
                sqlx::query("SELECT inbound_id FROM inbound_group_members WHERE group_id = ?1")
                    .bind(gid.to_string())
                    .fetch_all(self.pool())
                    .await?;
            for row in rows {
                let s: String = row.try_get("inbound_id")?;
                let id = parse_uuid(&s)?;
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        Ok(out)
    }

    pub async fn sync_user_group_inbounds(
        &self,
        user_id: Uuid,
        fallback_credential_enc: &str,
        add_inbound_ids: &[Uuid],
        remove_inbound_ids: &[Uuid],
    ) -> Result<(), DbError> {
        let active_group_ids = self.list_user_group_ids(user_id).await?;
        let covered_by_groups = self.list_inbound_ids_for_groups(&active_group_ids).await?;
        let existing_cred_row =
            sqlx::query("SELECT credential_enc FROM user_inbounds WHERE user_id = ?1 LIMIT 1")
                .bind(user_id.to_string())
                .fetch_optional(self.pool())
                .await?;
        let cred_enc = existing_cred_row
            .and_then(|r| r.try_get::<String, _>("credential_enc").ok())
            .unwrap_or_else(|| fallback_credential_enc.to_owned());
        let now = Utc::now().to_rfc3339();

        for ib_id in add_inbound_ids {
            let existing =
                sqlx::query("SELECT 1 FROM user_inbounds WHERE user_id = ?1 AND inbound_id = ?2")
                    .bind(user_id.to_string())
                    .bind(ib_id.to_string())
                    .fetch_optional(self.pool())
                    .await?;
            if existing.is_some() {
                sqlx::query(
                    "UPDATE user_inbounds SET enabled = 1 WHERE user_id = ?1 AND inbound_id = ?2",
                )
                .bind(user_id.to_string())
                .bind(ib_id.to_string())
                .execute(self.pool())
                .await?;
            } else {
                sqlx::query(
                    "INSERT INTO user_inbounds (user_id, inbound_id, credential_enc, credential_kind, extra_json, enabled, created_at) \
                     VALUES (?1, ?2, ?3, 'uuid', '{}', 1, ?4)",
                )
                .bind(user_id.to_string())
                .bind(ib_id.to_string())
                .bind(&cred_enc)
                .bind(&now)
                .execute(self.pool())
                .await?;
            }
        }

        for ib_id in remove_inbound_ids {
            if covered_by_groups.contains(ib_id) || add_inbound_ids.contains(ib_id) {
                continue;
            }
            sqlx::query(
                "UPDATE user_inbounds SET enabled = 0 WHERE direct_access=0 AND user_id = ?1 AND inbound_id = ?2",
            )
            .bind(user_id.to_string())
            .bind(ib_id.to_string())
            .execute(self.pool())
            .await?;
        }
        Ok(())
    }

    pub async fn list_user_inbound_ids(&self, user_id: Uuid) -> Result<Vec<Uuid>, DbError> {
        sqlx::query_scalar::<_, String>("SELECT inbound_id FROM user_inbounds b WHERE user_id=?1 AND enabled=1 AND (direct_access=1 OR EXISTS (SELECT 1 FROM user_groups ug JOIN inbound_groups g ON ug.group_id=g.id AND NOT g.is_disabled JOIN inbound_group_members gm ON gm.group_id=g.id WHERE ug.user_id=b.user_id AND gm.inbound_id=b.inbound_id))")
            .bind(user_id.to_string()).fetch_all(self.pool()).await?.iter().map(|id|parse_uuid(id)).collect()
    }

    pub async fn list_direct_inbound_ids(&self, user_id: Uuid) -> Result<Vec<Uuid>, DbError> {
        let rows = sqlx::query(
            "SELECT inbound_id FROM user_inbounds WHERE user_id = ?1 AND enabled = 1 AND direct_access=1",
        )
        .bind(user_id.to_string())
        .fetch_all(self.pool())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let s: String = row.try_get("inbound_id")?;
            out.push(parse_uuid(&s)?);
        }
        Ok(out)
    }

    pub async fn replace_user_inbounds(
        &self,
        user_id: Uuid,
        inbound_ids: &[Uuid],
        credential_enc: &str,
        direct: &[Uuid],
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM user_inbounds WHERE user_id = ?1")
            .bind(user_id.to_string())
            .execute(&mut *tx)
            .await?;
        let now = Utc::now().to_rfc3339();
        let all_rows = sqlx::query("SELECT id FROM inbounds")
            .fetch_all(&mut *tx)
            .await?;
        for row in all_rows {
            let ib_str: String = row.try_get("id")?;
            let ib_id = parse_uuid(&ib_str)?;
            let enabled = i64::from(inbound_ids.contains(&ib_id));
            let _ = sqlx::query(
                "INSERT OR REPLACE INTO user_inbounds (user_id, inbound_id, credential_enc, credential_kind, extra_json, enabled, created_at, direct_access) \
                 VALUES (?1, ?2, ?3, 'uuid', '{}', ?4, ?5, ?6)",
            )
            .bind(user_id.to_string())
            .bind(ib_id.to_string())
            .bind(credential_enc)
            .bind(enabled)
            .bind(&now)
            .bind(direct.contains(&ib_id))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_user_details(
        &self,
        id: Uuid,
        email: Option<&str>,
        status: Option<&str>,
        traffic_limit_bytes: Option<i64>,
        expire_at: Option<DateTime<Utc>>,
        ip_limit: Option<i32>,
        reset_strategy: Option<&str>,
        new_sub_token: Option<&str>,
        rate_pct: Option<u16>,
        add_raw_bytes: Option<i64>,
    ) -> Result<Option<didvan_shared::UserRecord>, DbError> {
        let Some(existing) = self.get_user_by_id(id).await? else {
            return Ok(None);
        };
        let now = Utc::now().to_rfc3339();
        let next_email = email.map(ToOwned::to_owned).or(existing.email);
        let next_status = status.unwrap_or(&existing.status);
        let next_limit = traffic_limit_bytes.unwrap_or(existing.traffic_limit_bytes);
        let next_expire = expire_at.map(|dt| dt.to_rfc3339());
        let next_ip_limit = ip_limit.unwrap_or(existing.ip_limit);
        let next_reset = reset_strategy.unwrap_or(&existing.reset_strategy);
        let next_token = new_sub_token.unwrap_or(&existing.sub_token);

        let top_up = add_raw_bytes.filter(|_| {
            next_limit != existing.traffic_limit_bytes || expire_at != existing.expire_at
        });
        sqlx::query(
            "UPDATE users SET email = ?1, status = ?2, traffic_limit_bytes = ?3, \
             expire_at = ?4, ip_limit = ?5, reset_strategy = ?6, sub_token = ?7, \
             updated_at = ?8, rate_pct = COALESCE(?10, rate_pct),
             raw_limit = CASE WHEN ?11 IS NULL THEN raw_limit
               ELSE MAX(COALESCE(raw_limit,0),raw_used)+?11 END WHERE id = ?9",
        )
        .bind(next_email.as_deref())
        .bind(next_status)
        .bind(next_limit)
        .bind(next_expire.as_deref())
        .bind(i64::from(next_ip_limit))
        .bind(next_reset)
        .bind(next_token)
        .bind(&now)
        .bind(id.to_string())
        .bind(rate_pct.map(i64::from))
        .bind(top_up)
        .execute(self.pool())
        .await?;

        self.get_user_by_id(id).await
    }

    pub async fn set_user_note(&self, id: Uuid, note: &str) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query("UPDATE users SET note = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(note)
            .bind(&now)
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn query_user_traffic_history(
        &self,
        user_id: Uuid,
        range: &str,
    ) -> Result<Vec<didvan_shared::TrafficRollupPoint>, DbError> {
        let now_hour = Utc::now().timestamp().div_euclid(3600);
        if range == "24h" {
            let start_hour = now_hour - 23;
            let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
                "SELECT bucket_hour, bytes_up, bytes_down FROM user_traffic_history \
                 WHERE user_id = ?1 AND bucket_hour >= ?2 ORDER BY bucket_hour ASC",
            )
            .bind(user_id.to_string())
            .bind(start_hour)
            .fetch_all(self.pool())
            .await?;
            let map: std::collections::HashMap<i64, (i64, i64)> =
                rows.into_iter().map(|(h, u, d)| (h, (u, d))).collect();
            let mut out = Vec::with_capacity(24);
            for offset in 0_i64..24 {
                let h = start_hour + offset;
                let (bytes_up, bytes_down) = map.get(&h).copied().unwrap_or((0, 0));
                let bucket_ts = chrono::DateTime::from_timestamp(h * 3600, 0)
                    .map_or_else(|| Utc::now().to_rfc3339(), |dt| dt.to_rfc3339());
                out.push(didvan_shared::TrafficRollupPoint {
                    bucket_ts,
                    bytes_up,
                    bytes_down,
                });
            }
            return Ok(out);
        }
        let days: i64 = if range == "30d" { 30 } else { 7 };
        let now_day = now_hour.div_euclid(24);
        let start_day = now_day - (days - 1);
        let start_hour = start_day * 24;
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT bucket_hour, bytes_up, bytes_down FROM user_traffic_history \
             WHERE user_id = ?1 AND bucket_hour >= ?2 ORDER BY bucket_hour ASC",
        )
        .bind(user_id.to_string())
        .bind(start_hour)
        .fetch_all(self.pool())
        .await?;
        let mut by_day: std::collections::HashMap<i64, (i64, i64)> =
            std::collections::HashMap::new();
        for (h, u, d) in rows {
            let day = h.div_euclid(24);
            let entry = by_day.entry(day).or_insert((0, 0));
            entry.0 = entry.0.saturating_add(u);
            entry.1 = entry.1.saturating_add(d);
        }
        let mut out = Vec::with_capacity(usize::try_from(days).unwrap_or(7));
        for offset in 0..days {
            let d = start_day + offset;
            let (bytes_up, bytes_down) = by_day.get(&d).copied().unwrap_or((0, 0));
            let bucket_ts = chrono::DateTime::from_timestamp(d * 86_400, 0)
                .map_or_else(|| Utc::now().to_rfc3339(), |dt| dt.to_rfc3339());
            out.push(didvan_shared::TrafficRollupPoint {
                bucket_ts,
                bytes_up,
                bytes_down,
            });
        }
        Ok(out)
    }

    pub async fn query_traffic_rollups(
        &self,
        entity_type: &str,
        resolution: &str,
        limit: i64,
    ) -> Result<Vec<didvan_shared::TrafficRollupPoint>, DbError> {
        let rows = sqlx::query(
            "SELECT bucket_ts, SUM(bytes_up) as up_sum, SUM(bytes_down) as down_sum \
             FROM traffic_rollups WHERE entity_type = ?1 AND resolution = ?2 \
             GROUP BY bucket_ts ORDER BY bucket_ts DESC LIMIT ?3",
        )
        .bind(entity_type)
        .bind(resolution)
        .bind(limit.clamp(1, 240))
        .fetch_all(self.pool())
        .await?;
        let mut points: Vec<didvan_shared::TrafficRollupPoint> = rows
            .into_iter()
            .filter_map(|r| {
                Some(didvan_shared::TrafficRollupPoint {
                    bucket_ts: r.try_get("bucket_ts").ok()?,
                    bytes_up: r.try_get("up_sum").ok()?,
                    bytes_down: r.try_get("down_sum").ok()?,
                })
            })
            .collect();
        points.reverse();
        Ok(points)
    }

    pub async fn run_scheduled_traffic_resets(&self) -> Result<u64, DbError> {
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let day_key = now.format("%Y-%m-%d").to_string();
        let week_key = now
            .date_naive()
            .week(chrono::Weekday::Mon)
            .first_day()
            .format("%Y-W%W")
            .to_string();
        let month_key = now.format("%Y-%m").to_string();
        let mut reset_total = 0_u64;

        for (strategy, setting_key, current_period) in [
            ("daily", "last_reset_daily", day_key),
            ("weekly", "last_reset_weekly", week_key),
            ("monthly", "last_reset_monthly", month_key),
        ] {
            let last: Option<String> =
                sqlx::query_scalar("SELECT value_json FROM settings WHERE key = ?")
                    .bind(setting_key)
                    .fetch_optional(&mut *tx)
                    .await?;
            if last
                .as_ref()
                .is_some_and(|previous| previous >= &current_period)
            {
                continue;
            }
            sqlx::query(
                "INSERT INTO settings (key, value_json, updated_at) VALUES (?, ?, ?)
                 ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json, updated_at=excluded.updated_at",
            )
            .bind(setting_key)
            .bind(&current_period)
            .bind(&now_str)
            .execute(&mut *tx)
            .await?;
            if last.is_none() {
                continue;
            }
            let u_res = sqlx::query(
                "UPDATE users SET traffic_used_bytes = 0, raw_used=0, \
                 status = CASE WHEN status = 'limited' THEN 'active' ELSE status END, \
                 updated_at = ?1 WHERE reset_strategy = ?2",
            )
            .bind(&now_str)
            .bind(strategy)
            .execute(&mut *tx)
            .await?;
            let i_res = sqlx::query(
                "UPDATE inbounds SET traffic_used_bytes = 0, updated_at = ?1 \
                 WHERE traffic_reset_strategy = ?2",
            )
            .bind(&now_str)
            .bind(strategy)
            .execute(&mut *tx)
            .await?;
            reset_total = reset_total
                .saturating_add(u_res.rows_affected())
                .saturating_add(i_res.rows_affected());
        }
        let imported = sqlx::query(
            "UPDATE users SET traffic_used_bytes=0,raw_used=0,
             status=CASE WHEN status='limited' THEN 'active' ELSE status END, updated_at=?
             WHERE id IN (SELECT user_id FROM imported_resets WHERE next_at<=?)",
        )
        .bind(&now_str)
        .bind(now.timestamp())
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE imported_resets SET next_at=?+interval_days*86400 WHERE next_at<=?")
            .bind(now.timestamp())
            .bind(now.timestamp())
            .execute(&mut *tx)
            .await?;
        reset_total = reset_total.saturating_add(imported.rows_affected());
        tx.commit().await?;
        Ok(reset_total)
    }

    pub async fn expire_overdue_inbounds(&self) -> Result<Vec<String>, DbError> {
        let now = Utc::now().to_rfc3339();
        let rows = sqlx::query(
            "SELECT id, tag FROM inbounds WHERE is_enabled = 1 AND expire_at IS NOT NULL AND expire_at <= ?1",
        )
        .bind(&now)
        .fetch_all(self.pool())
        .await?;
        let mut tags = Vec::with_capacity(rows.len());
        for row in rows {
            let id: String = row.try_get("id")?;
            let tag: String = row.try_get("tag")?;
            sqlx::query("UPDATE inbounds SET is_enabled = 0, updated_at = ?1 WHERE id = ?2")
                .bind(&now)
                .bind(&id)
                .execute(self.pool())
                .await?;
            tags.push(tag);
        }
        Ok(tags)
    }

    pub async fn list_passkeys(
        &self,
        admin_id: Uuid,
    ) -> Result<Vec<didvan_shared::PasskeyCredentialView>, DbError> {
        let rows = sqlx::query(
            "SELECT id, credential_id, label, sign_count, created_at \
             FROM webauthn_credentials WHERE admin_id = ?1 ORDER BY created_at DESC",
        )
        .bind(admin_id.to_string())
        .fetch_all(self.pool())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let id_str: String = row.try_get("id")?;
            let created_str: String = row.try_get("created_at")?;
            out.push(didvan_shared::PasskeyCredentialView {
                id: parse_uuid(&id_str)?,
                credential_id: row.try_get("credential_id")?,
                label: row.try_get("label")?,
                sign_count: row.try_get("sign_count")?,
                created_at: parse_dt(&created_str)?,
            });
        }
        Ok(out)
    }

    pub async fn create_passkey(
        &self,
        admin_id: Uuid,
        credential_id: &str,
        public_key: &[u8],
        label: &str,
    ) -> Result<didvan_shared::PasskeyCredentialView, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        sqlx::query(
            "INSERT INTO webauthn_credentials (id, admin_id, credential_id, public_key, sign_count, label, created_at) \
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
        )
        .bind(id.to_string())
        .bind(admin_id.to_string())
        .bind(credential_id)
        .bind(public_key)
        .bind(label)
        .bind(&now_str)
        .execute(self.pool())
        .await?;
        Ok(didvan_shared::PasskeyCredentialView {
            id,
            credential_id: credential_id.to_owned(),
            label: label.to_owned(),
            sign_count: 0,
            created_at: now,
        })
    }

    pub async fn delete_passkey(&self, admin_id: Uuid, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM webauthn_credentials WHERE id = ?1 AND admin_id = ?2")
            .bind(id.to_string())
            .bind(admin_id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn get_passkey_by_credential_id(
        &self,
        credential_id: &str,
    ) -> Result<Option<(Uuid, Uuid, Vec<u8>, i64)>, DbError> {
        let row = sqlx::query(
            "SELECT id, admin_id, public_key, sign_count FROM webauthn_credentials WHERE credential_id = ?1 LIMIT 1",
        )
        .bind(credential_id)
        .fetch_optional(self.pool())
        .await?;
        let Some(r) = row else {
            return Ok(None);
        };
        let id_str: String = r.try_get("id")?;
        let admin_str: String = r.try_get("admin_id")?;
        Ok(Some((
            parse_uuid(&id_str)?,
            parse_uuid(&admin_str)?,
            r.try_get("public_key")?,
            r.try_get("sign_count")?,
        )))
    }

    pub async fn list_passkey_credential_ids(
        &self,
        admin_id: Option<Uuid>,
    ) -> Result<Vec<String>, DbError> {
        let rows = if let Some(aid) = admin_id {
            sqlx::query("SELECT credential_id FROM webauthn_credentials WHERE admin_id = ?1")
                .bind(aid.to_string())
                .fetch_all(self.pool())
                .await?
        } else {
            sqlx::query("SELECT credential_id FROM webauthn_credentials")
                .fetch_all(self.pool())
                .await?
        };
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(row.try_get("credential_id")?);
        }
        Ok(out)
    }

    pub async fn update_passkey_sign_count(
        &self,
        id: Uuid,
        sign_count: i64,
    ) -> Result<(), DbError> {
        sqlx::query("UPDATE webauthn_credentials SET sign_count = ?1 WHERE id = ?2")
            .bind(sign_count)
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn update_user_status(&self, id: Uuid, status: &str) -> Result<bool, DbError> {
        let now = Utc::now().to_rfc3339();
        let res = sqlx::query("UPDATE users SET status = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(status)
            .bind(&now)
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn reset_user_traffic(&self, id: Uuid) -> Result<bool, DbError> {
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let now = Utc::now();
        let res = sqlx::query(
            "UPDATE users SET traffic_used_bytes = 0, raw_used=0, status = CASE WHEN status = 'limited' THEN 'active' ELSE status END, updated_at = ?1 WHERE id = ?2",
        )
        .bind(now.to_rfc3339())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE imported_resets SET next_at=?+interval_days*86400 WHERE user_id=?")
            .bind(now.timestamp())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(res.rows_affected() > 0)
    }

    pub(crate) async fn record_user_traffic_delta(
        conn: &mut sqlx::SqliteConnection,
        username: &str,
        bytes_up: u64,
        bytes_down: u64,
        actual: u64,
    ) -> Result<Option<(Uuid, String, i64, i64)>, DbError> {
        let delta = i64::try_from(bytes_up.saturating_add(bytes_down)).unwrap_or(i64::MAX);
        let now = Utc::now();
        let now_str = now.to_rfc3339();

        let hold_row = sqlx::query(
            "SELECT id, status, on_hold_duration_secs FROM users WHERE username = ?1 LIMIT 1",
        )
        .bind(username)
        .fetch_optional(&mut *conn)
        .await?;
        if let Some(hr) = hold_row {
            let st: String = hr.try_get("status")?;
            let hold_secs: Option<i64> = hr.try_get("on_hold_duration_secs")?;
            if st == "on_hold" && actual > 0 {
                let id_s: String = hr.try_get("id")?;
                let exp = hold_secs
                    .filter(|&s| s > 0)
                    .map(|s| (now + chrono::Duration::seconds(s)).to_rfc3339());
                sqlx::query(
                    "UPDATE users SET status = 'active', expire_at = COALESCE(expire_at, ?1), updated_at = ?2 WHERE id = ?3",
                )
                .bind(exp.as_deref())
                .bind(&now_str)
                .bind(&id_s)
                .execute(&mut *conn)
                .await?;
            }
        }

        sqlx::query(
            "UPDATE users SET traffic_used_bytes = traffic_used_bytes + ?1, raw_used=raw_used+?4, updated_at = ?2 WHERE username = ?3",
        )
        .bind(delta)
        .bind(&now_str)
        .bind(username)
        .bind(i64::try_from(actual).map_err(|_|DbError::InvalidData("raw traffic overflow".into()))?)
        .execute(&mut *conn)
        .await?;

        let hour_bucket = now.format("%Y-%m-%dT%H:00:00Z").to_string();
        let day_bucket = now.format("%Y-%m-%d").to_string();
        let up_i = i64::try_from(bytes_up).unwrap_or(i64::MAX);
        let down_i = i64::try_from(bytes_down).unwrap_or(i64::MAX);
        for (res_name, bucket) in [("hourly", &hour_bucket), ("daily", &day_bucket)] {
            sqlx::query(
                "INSERT INTO traffic_rollups (entity_type, entity_id, bucket_ts, resolution, bytes_up, bytes_down) \
                 VALUES ('user', ?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(entity_type, entity_id, bucket_ts, resolution) DO UPDATE \
                 SET bytes_up = bytes_up + excluded.bytes_up, bytes_down = bytes_down + excluded.bytes_down",
            )
            .bind(username)
            .bind(bucket)
            .bind(res_name)
            .bind(up_i)
            .bind(down_i)
            .execute(&mut *conn)
            .await?;
        }

        let row = sqlx::query(
            "SELECT id, status, traffic_limit_bytes, traffic_used_bytes FROM users WHERE username = ?1",
        )
        .bind(username)
        .fetch_optional(&mut *conn)
        .await?;

        let Some(r) = row else {
            return Ok(None);
        };
        let id_str: String = r.try_get("id")?;
        Ok(Some((
            parse_uuid(&id_str)?,
            r.try_get("status")?,
            r.try_get("traffic_limit_bytes")?,
            r.try_get("traffic_used_bytes")?,
        )))
    }

    pub async fn expire_overdue_users(&self) -> Result<Vec<String>, DbError> {
        let now = Utc::now().to_rfc3339();
        let rows = sqlx::query(
            "SELECT username FROM users WHERE status = 'active' AND expire_at IS NOT NULL AND expire_at < ?1",
        )
        .bind(&now)
        .fetch_all(self.pool())
        .await?;
        let mut expired = Vec::with_capacity(rows.len());
        for row in rows {
            if let Ok(name) = row.try_get::<String, _>("username") {
                expired.push(name);
            }
        }
        if !expired.is_empty() {
            sqlx::query(
                "UPDATE users SET status = 'expired', updated_at = ?1 WHERE status = 'active' AND expire_at IS NOT NULL AND expire_at < ?1",
            )
            .bind(&now)
            .execute(self.pool())
            .await?;
        }
        Ok(expired)
    }

    pub async fn list_plan_presets(&self) -> Result<Vec<PlanPresetRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, name, traffic_limit_gb, expire_days, ip_limit, reset_strategy, created_at \
             FROM plan_presets ORDER BY created_at DESC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_preset_row).collect()
    }

    pub async fn create_plan_preset(
        &self,
        req: &CreatePlanPresetRequest,
    ) -> Result<PlanPresetRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO plan_presets (id, name, traffic_limit_gb, expire_days, ip_limit, reset_strategy, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(id.to_string())
        .bind(req.name.trim())
        .bind(req.traffic_limit_gb)
        .bind(i64::from(req.expire_days))
        .bind(i64::from(req.ip_limit))
        .bind(&req.reset_strategy)
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(PlanPresetRecord {
            id,
            name: req.name.trim().to_owned(),
            traffic_limit_gb: req.traffic_limit_gb,
            expire_days: req.expire_days,
            ip_limit: req.ip_limit,
            reset_strategy: req.reset_strategy.clone(),
            created_at: now,
        })
    }

    pub async fn delete_plan_preset(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM plan_presets WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_reseller_quotas(&self) -> Result<Vec<ResellerQuotaView>, DbError> {
        let rows = sqlx::query(
            "SELECT admin_id, max_users, max_traffic_gb, credit_balance, updated_at FROM reseller_quotas",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_reseller_row).collect()
    }

    pub async fn get_reseller_quota(
        &self,
        admin_id: Uuid,
    ) -> Result<Option<ResellerQuotaView>, DbError> {
        let row = sqlx::query(
            "SELECT admin_id, max_users, max_traffic_gb, credit_balance, updated_at \
             FROM reseller_quotas WHERE admin_id = ?1",
        )
        .bind(admin_id.to_string())
        .fetch_optional(self.pool())
        .await?;
        row.as_ref().map(parse_reseller_row).transpose()
    }

    pub async fn get_reseller_usage(&self, admin_id: Uuid) -> Result<(i32, i64), DbError> {
        let row = sqlx::query(
            "SELECT COUNT(*) AS cnt, COALESCE(SUM(traffic_limit_bytes), 0) AS total_bytes \
             FROM users WHERE owner_admin_id = ?1",
        )
        .bind(admin_id.to_string())
        .fetch_one(self.pool())
        .await?;
        let cnt: i64 = row.try_get("cnt")?;
        let total_bytes: i64 = row.try_get("total_bytes")?;
        Ok((i32::try_from(cnt).unwrap_or(i32::MAX), total_bytes))
    }

    pub async fn upsert_reseller_quota(
        &self,
        req: &UpsertResellerQuotaRequest,
    ) -> Result<ResellerQuotaView, DbError> {
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO reseller_quotas (admin_id, max_users, max_traffic_gb, credit_balance, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(admin_id) DO UPDATE SET max_users = excluded.max_users, \
             max_traffic_gb = excluded.max_traffic_gb, credit_balance = excluded.credit_balance, \
             updated_at = excluded.updated_at",
        )
        .bind(req.admin_id.to_string())
        .bind(i64::from(req.max_users))
        .bind(req.max_traffic_gb)
        .bind(req.credit_balance)
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(ResellerQuotaView {
            admin_id: req.admin_id,
            max_users: req.max_users,
            max_traffic_gb: req.max_traffic_gb,
            credit_balance: req.credit_balance,
            updated_at: now,
        })
    }

    pub async fn list_notification_channels(
        &self,
    ) -> Result<Vec<NotificationChannelView>, DbError> {
        let rows = sqlx::query(
            "SELECT id, name, channel_type, events_json, is_enabled, created_at \
             FROM notification_channels ORDER BY created_at DESC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_channel_row).collect()
    }

    pub async fn get_notification_channel_secret(
        &self,
        id: Uuid,
    ) -> Result<Option<(String, String)>, DbError> {
        let row =
            sqlx::query("SELECT channel_type, config_enc FROM notification_channels WHERE id = ?1")
                .bind(id.to_string())
                .fetch_optional(self.pool())
                .await?;
        let Some(r) = row else {
            return Ok(None);
        };
        Ok(Some((r.try_get("channel_type")?, r.try_get("config_enc")?)))
    }

    pub async fn list_enabled_notification_channels_with_secrets(
        &self,
    ) -> Result<Vec<(String, String, String)>, DbError> {
        let rows = sqlx::query(
            "SELECT channel_type, config_enc, events_json FROM notification_channels WHERE is_enabled = 1",
        )
        .fetch_all(self.pool())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push((
                row.try_get("channel_type")?,
                row.try_get("config_enc")?,
                row.try_get("events_json")?,
            ));
        }
        Ok(out)
    }

    pub async fn create_notification_channel(
        &self,
        name: &str,
        channel_type: &str,
        config_enc: &str,
        events_json: &str,
    ) -> Result<NotificationChannelView, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO notification_channels (id, name, channel_type, config_enc, events_json, is_enabled, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
        )
        .bind(id.to_string())
        .bind(name.trim())
        .bind(channel_type.trim())
        .bind(config_enc)
        .bind(events_json)
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(NotificationChannelView {
            id,
            name: name.trim().to_owned(),
            channel_type: channel_type.trim().to_owned(),
            events_json: events_json.to_owned(),
            is_enabled: true,
            created_at: now,
        })
    }

    pub async fn delete_notification_channel(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM notification_channels WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_nodes(&self) -> Result<Vec<NodeRecord>, DbError> {
        let _ = self.ensure_local_node().await?;
        let rows = sqlx::query(
            "SELECT id, name, address, api_port, is_local, status, tags_json, country_code, \
             lat, lon, active_connections, cpu_percent, memory_used_bytes, \
             traffic_up_bytes, traffic_down_bytes, allowed_ips_json, last_seen_at, created_at \
             FROM nodes ORDER BY is_local DESC, created_at ASC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_node_row).collect()
    }

    pub async fn create_node(&self, req: &CreateNodeRequest) -> Result<NodeRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let tags_json = serde_json::to_string(&req.tags).unwrap_or_else(|_| "[]".to_owned());
        let allowed_ips_json =
            serde_json::to_string(&req.allowed_ips).unwrap_or_else(|_| "[]".to_owned());
        sqlx::query(
            "INSERT INTO nodes (id, name, address, api_port, is_local, status, tags_json, country_code, lat, lon, allowed_ips_json, created_at) \
             VALUES (?1, ?2, ?3, ?4, 0, 'provisioning', ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .bind(id.to_string())
        .bind(req.name.trim())
        .bind(req.address.trim())
        .bind(i64::from(req.api_port))
        .bind(&tags_json)
        .bind(req.country_code.as_deref())
        .bind(req.lat)
        .bind(req.lon)
        .bind(&allowed_ips_json)
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(NodeRecord {
            id,
            name: req.name.trim().to_owned(),
            address: req.address.trim().to_owned(),
            api_port: req.api_port,
            is_local: false,
            status: "provisioning".to_owned(),
            tags_json,
            country_code: req.country_code.clone(),
            lat: req.lat,
            lon: req.lon,
            active_connections: 0,
            cpu_percent: 0.0,
            memory_used_bytes: 0,
            traffic_up_bytes: 0,
            traffic_down_bytes: 0,
            allowed_ips: req.allowed_ips.clone(),
            last_seen_at: None,
            created_at: now,
        })
    }

    pub async fn touch_node_heartbeat(
        &self,
        name: &str,
        active_connections: usize,
        cpu_percent: f32,
        memory_used_bytes: u64,
    ) -> Result<bool, DbError> {
        let now = Utc::now().to_rfc3339();
        let conn_i = i64::try_from(active_connections).unwrap_or(0);
        let mem_i = i64::try_from(memory_used_bytes).unwrap_or(0);
        let res = sqlx::query(
            "UPDATE nodes SET status = 'online', active_connections = ?1, cpu_percent = ?2, \
             memory_used_bytes = ?3, last_seen_at = ?4 WHERE name = ?5",
        )
        .bind(conn_i)
        .bind(f64::from(cpu_percent))
        .bind(mem_i)
        .bind(&now)
        .bind(name)
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn touch_local_node_connections(
        &self,
        active_connections: usize,
    ) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        let conn_i = i64::try_from(active_connections).unwrap_or(0);
        sqlx::query(
            "UPDATE nodes SET status = 'online', active_connections = ?1, last_seen_at = ?2 WHERE is_local = 1",
        )
        .bind(conn_i)
        .bind(&now)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn record_node_traffic_delta(
        &self,
        node_name: &str,
        bytes_up: u64,
        bytes_down: u64,
    ) -> Result<(), DbError> {
        if bytes_up == 0 && bytes_down == 0 {
            return Ok(());
        }
        let up_i = i64::try_from(bytes_up).unwrap_or(i64::MAX);
        let down_i = i64::try_from(bytes_down).unwrap_or(i64::MAX);
        sqlx::query(
            "UPDATE nodes SET traffic_up_bytes = traffic_up_bytes + ?1, traffic_down_bytes = traffic_down_bytes + ?2 WHERE name = ?3",
        )
        .bind(up_i)
        .bind(down_i)
        .bind(node_name)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn record_local_node_traffic_delta(
        &self,
        bytes_up: u64,
        bytes_down: u64,
    ) -> Result<(), DbError> {
        if bytes_up == 0 && bytes_down == 0 {
            return Ok(());
        }
        let up_i = i64::try_from(bytes_up).unwrap_or(i64::MAX);
        let down_i = i64::try_from(bytes_down).unwrap_or(i64::MAX);
        sqlx::query(
            "UPDATE nodes SET traffic_up_bytes = traffic_up_bytes + ?1, traffic_down_bytes = traffic_down_bytes + ?2 WHERE is_local = 1",
        )
        .bind(up_i)
        .bind(down_i)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn total_traffic_summary(&self) -> Result<(u64, u64), DbError> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(bytes_up), 0) AS up_sum, COALESCE(SUM(bytes_down), 0) AS down_sum              FROM traffic_rollups WHERE entity_type = 'user' AND resolution = 'daily'",
        )
        .fetch_one(self.pool())
        .await?;
        let up_i: i64 = row.try_get("up_sum").unwrap_or(0);
        let down_i: i64 = row.try_get("down_sum").unwrap_or(0);
        Ok((
            u64::try_from(up_i).unwrap_or(0),
            u64::try_from(down_i).unwrap_or(0),
        ))
    }

    pub async fn mark_stale_nodes_offline(
        &self,
        threshold_secs: i64,
    ) -> Result<Vec<String>, DbError> {
        let cutoff = (Utc::now() - chrono::Duration::seconds(threshold_secs)).to_rfc3339();
        let rows = sqlx::query(
            "SELECT id, name FROM nodes WHERE is_local = 0 AND status = 'online' \
             AND last_seen_at IS NOT NULL AND last_seen_at < ?1",
        )
        .bind(&cutoff)
        .fetch_all(self.pool())
        .await?;
        let mut offline_names = Vec::with_capacity(rows.len());
        for row in rows {
            let id_str: String = row.try_get("id")?;
            let name: String = row.try_get("name")?;
            let _ = sqlx::query(
                "UPDATE nodes SET status = 'offline', active_connections = 0 WHERE id = ?1",
            )
            .bind(&id_str)
            .execute(self.pool())
            .await;
            offline_names.push(name);
        }
        Ok(offline_names)
    }

    pub async fn delete_node(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM nodes WHERE id = ?1 AND is_local = 0")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn update_node_geo(
        &self,
        id: Uuid,
        address: Option<&str>,
        country_code: Option<&str>,
        lat: Option<f64>,
        lon: Option<f64>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE nodes SET \
             address = COALESCE(?1, address), \
             country_code = COALESCE(?2, country_code), \
             lat = COALESCE(?3, lat), \
             lon = COALESCE(?4, lon) \
             WHERE id = ?5",
        )
        .bind(address)
        .bind(country_code)
        .bind(lat)
        .bind(lon)
        .bind(id.to_string())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn list_firewall_bans(&self) -> Result<Vec<FirewallBanRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, ip_address, reason, expires_at, created_at FROM firewall_bans ORDER BY created_at DESC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_ban_row).collect()
    }

    pub async fn create_firewall_ban(
        &self,
        ip_address: &str,
        reason: &str,
        expires_at: Option<DateTime<Utc>>,
    ) -> Result<FirewallBanRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO firewall_bans (id, ip_address, reason, expires_at, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .bind(id.to_string())
        .bind(ip_address.trim())
        .bind(reason.trim())
        .bind(expires_at.map(|d| d.to_rfc3339()))
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(FirewallBanRecord {
            id,
            ip_address: ip_address.trim().to_owned(),
            reason: reason.trim().to_owned(),
            expires_at,
            created_at: now,
        })
    }

    pub async fn delete_firewall_ban(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM firewall_bans WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn purge_expired_firewall_bans(&self) -> Result<u64, DbError> {
        let now = Utc::now().to_rfc3339();
        let res = sqlx::query(
            "DELETE FROM firewall_bans WHERE expires_at IS NOT NULL AND expires_at <= ?1",
        )
        .bind(&now)
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected())
    }
}

fn parse_user_row(row: &sqlx::sqlite::SqliteRow) -> Result<UserRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let expire_str: Option<String> = row.try_get("expire_at")?;
    let owner_str: Option<String> = row.try_get("owner_admin_id")?;
    let created_str: String = row.try_get("created_at")?;
    let updated_str: String = row.try_get("updated_at")?;
    let ip_limit_i: i64 = row.try_get("ip_limit")?;

    Ok(UserRecord {
        id: parse_uuid(&id_str)?,
        username: row.try_get("username")?,
        email: row.try_get("email")?,
        status: row.try_get("status")?,
        traffic_limit_bytes: row.try_get("traffic_limit_bytes")?,
        traffic_used_bytes: row.try_get("traffic_used_bytes")?,
        expire_at: expire_str.as_deref().map(parse_dt).transpose()?,
        on_hold_duration_secs: row.try_get("on_hold_duration_secs")?,
        ip_limit: i32::try_from(ip_limit_i).unwrap_or(0),
        sub_token: row.try_get("sub_token")?,
        reset_strategy: row.try_get("reset_strategy")?,
        owner_admin_id: owner_str.as_deref().map(parse_uuid).transpose()?,
        online: false,
        active_connections: 0,
        group_ids: Vec::new(),
        note: row.try_get::<String, _>("note").unwrap_or_default(),
        created_at: parse_dt(&created_str)?,
        updated_at: parse_dt(&updated_str)?,
    })
}

fn parse_preset_row(row: &sqlx::sqlite::SqliteRow) -> Result<PlanPresetRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let created_str: String = row.try_get("created_at")?;
    let exp_i: i64 = row.try_get("expire_days")?;
    let ip_i: i64 = row.try_get("ip_limit")?;
    Ok(PlanPresetRecord {
        id: parse_uuid(&id_str)?,
        name: row.try_get("name")?,
        traffic_limit_gb: row.try_get("traffic_limit_gb")?,
        expire_days: i32::try_from(exp_i).unwrap_or(30),
        ip_limit: i32::try_from(ip_i).unwrap_or(2),
        reset_strategy: row.try_get("reset_strategy")?,
        created_at: parse_dt(&created_str)?,
    })
}

fn parse_reseller_row(row: &sqlx::sqlite::SqliteRow) -> Result<ResellerQuotaView, DbError> {
    let id_str: String = row.try_get("admin_id")?;
    let updated_str: String = row.try_get("updated_at")?;
    let max_u: i64 = row.try_get("max_users")?;
    Ok(ResellerQuotaView {
        admin_id: parse_uuid(&id_str)?,
        max_users: i32::try_from(max_u).unwrap_or(100),
        max_traffic_gb: row.try_get("max_traffic_gb")?,
        credit_balance: row.try_get("credit_balance")?,
        updated_at: parse_dt(&updated_str)?,
    })
}

fn parse_channel_row(row: &sqlx::sqlite::SqliteRow) -> Result<NotificationChannelView, DbError> {
    let id_str: String = row.try_get("id")?;
    let created_str: String = row.try_get("created_at")?;
    let enabled_i: i64 = row.try_get("is_enabled")?;
    Ok(NotificationChannelView {
        id: parse_uuid(&id_str)?,
        name: row.try_get("name")?,
        channel_type: row.try_get("channel_type")?,
        events_json: row.try_get("events_json")?,
        is_enabled: enabled_i != 0,
        created_at: parse_dt(&created_str)?,
    })
}

fn parse_node_row(row: &sqlx::sqlite::SqliteRow) -> Result<NodeRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let created_str: String = row.try_get("created_at")?;
    let seen_str: Option<String> = row.try_get("last_seen_at")?;
    let port_i: i64 = row.try_get("api_port")?;
    let local_i: i64 = row.try_get("is_local")?;
    let conn_i: i64 = row.try_get("active_connections").unwrap_or(0);
    let cpu_f: f64 = row.try_get("cpu_percent").unwrap_or(0.0);
    let mem_i: i64 = row.try_get("memory_used_bytes").unwrap_or(0);
    let up_i: i64 = row.try_get("traffic_up_bytes").unwrap_or(0);
    let down_i: i64 = row.try_get("traffic_down_bytes").unwrap_or(0);
    let allowed_raw: String = row
        .try_get("allowed_ips_json")
        .unwrap_or_else(|_| "[]".to_owned());
    let allowed_ips: Vec<String> = serde_json::from_str(&allowed_raw).unwrap_or_default();
    Ok(NodeRecord {
        id: parse_uuid(&id_str)?,
        name: row.try_get("name")?,
        address: row.try_get("address")?,
        api_port: u16::try_from(port_i).unwrap_or(9090),
        is_local: local_i != 0,
        status: row.try_get("status")?,
        tags_json: row.try_get("tags_json")?,
        country_code: row.try_get("country_code")?,
        lat: row.try_get("lat")?,
        lon: row.try_get("lon")?,
        active_connections: usize::try_from(conn_i).unwrap_or(0),
        cpu_percent: cpu_f as f32,
        memory_used_bytes: u64::try_from(mem_i).unwrap_or(0),
        traffic_up_bytes: u64::try_from(up_i).unwrap_or(0),
        traffic_down_bytes: u64::try_from(down_i).unwrap_or(0),
        allowed_ips,
        last_seen_at: seen_str.as_deref().map(parse_dt).transpose()?,
        created_at: parse_dt(&created_str)?,
    })
}

fn parse_ban_row(row: &sqlx::sqlite::SqliteRow) -> Result<FirewallBanRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let created_str: String = row.try_get("created_at")?;
    let exp_str: Option<String> = row.try_get("expires_at")?;
    Ok(FirewallBanRecord {
        id: parse_uuid(&id_str)?,
        ip_address: row.try_get("ip_address")?,
        reason: row.try_get("reason")?,
        expires_at: exp_str.as_deref().map(parse_dt).transpose()?,
        created_at: parse_dt(&created_str)?,
    })
}
