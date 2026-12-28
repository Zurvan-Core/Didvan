use chrono::{DateTime, Utc};
use didvan_shared::{
    ApiKeyView, BackupScheduleView, BackupSnapshotRecord, PanelSettingsView,
    UpdateBackupScheduleRequest, UpdatePanelSettingsRequest,
};
use sqlx::Row;
use uuid::Uuid;

use crate::{Database, DbError, parse_dt, parse_uuid};

#[derive(Debug, Clone)]
pub struct ApiKeyAuthRecord {
    pub id: Uuid,
    pub name: String,
    pub scope: String,
    pub created_by: Option<Uuid>,
}

pub struct LegacyUser {
    pub username: String,
    pub limit_bytes: i64,
    pub token: String,
}

impl std::fmt::Debug for LegacyUser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LegacyUser").finish_non_exhaustive()
    }
}

impl Database {
    pub async fn import_legacy(
        &self,
        owner: Uuid,
        users: &[LegacyUser],
        inbounds: &[didvan_shared::UpsertInboundRequest],
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin_with("BEGIN IMMEDIATE").await?;
        let node = Self::ensure_local_node_on(&mut tx).await?;
        for user in users {
            Self::create_user_on(
                &mut tx,
                &user.username,
                None,
                "disabled",
                user.limit_bytes,
                None,
                None,
                0,
                &user.token,
                "none",
                Some(owner),
            )
            .await?;
        }
        for inbound in inbounds {
            Self::create_inbound_on(&mut tx, node, inbound).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn list_api_keys(&self) -> Result<Vec<ApiKeyView>, DbError> {
        let rows = sqlx::query(
            "SELECT id, name, key_prefix, scope, last_used_at, created_at FROM api_keys ORDER BY created_at DESC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_api_key_row).collect()
    }

    pub async fn create_api_key(
        &self,
        name: &str,
        key_prefix: &str,
        key_hash: &str,
        scope: &str,
        created_by: Option<Uuid>,
    ) -> Result<ApiKeyView, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO api_keys (id, name, key_prefix, key_hash, scope, created_by, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(id.to_string())
        .bind(name.trim())
        .bind(key_prefix)
        .bind(key_hash)
        .bind(scope)
        .bind(created_by.map(|u| u.to_string()))
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(ApiKeyView {
            id,
            name: name.trim().to_owned(),
            key_prefix: key_prefix.to_owned(),
            scope: scope.to_owned(),
            last_used_at: None,
            created_at: now,
        })
    }

    pub async fn delete_api_key(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM api_keys WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn rotate_edge_api_key(
        &self,
        node_id: Uuid,
        key_prefix: &str,
        key_hash: &str,
        created_by: Option<Uuid>,
    ) -> Result<ApiKeyView, DbError> {
        let exact_name = format!("edge:{node_id}");
        let prefix_pattern = format!("edge:{node_id}:%");
        let id = Uuid::new_v4();
        let now = Utc::now();
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM api_keys WHERE name = ?1 OR name LIKE ?2")
            .bind(&exact_name)
            .bind(&prefix_pattern)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO api_keys (id, name, key_prefix, key_hash, scope, created_by, created_at) \
             VALUES (?1, ?2, ?3, ?4, 'read_only', ?5, ?6)",
        )
        .bind(id.to_string())
        .bind(&exact_name)
        .bind(key_prefix)
        .bind(key_hash)
        .bind(created_by.map(|u| u.to_string()))
        .bind(now.to_rfc3339())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(ApiKeyView {
            id,
            name: exact_name,
            key_prefix: key_prefix.to_owned(),
            scope: "read_only".to_owned(),
            last_used_at: None,
            created_at: now,
        })
    }

    pub async fn get_api_key_by_hash(
        &self,
        key_hash: &str,
    ) -> Result<Option<ApiKeyAuthRecord>, DbError> {
        let row =
            sqlx::query("SELECT id, name, scope, created_by FROM api_keys WHERE key_hash = ?1")
                .bind(key_hash)
                .fetch_optional(self.pool())
                .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let id_str: String = row.try_get("id")?;
        let created_by_str: Option<String> = row.try_get("created_by")?;
        let created_by = created_by_str.as_deref().map(parse_uuid).transpose()?;
        Ok(Some(ApiKeyAuthRecord {
            id: parse_uuid(&id_str)?,
            name: row.try_get("name")?,
            scope: row.try_get("scope")?,
            created_by,
        }))
    }

    pub async fn touch_api_key_used(&self, id: Uuid) -> Result<(), DbError> {
        sqlx::query("UPDATE api_keys SET last_used_at = ?1 WHERE id = ?2")
            .bind(Utc::now().to_rfc3339())
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn list_backup_snapshots(&self) -> Result<Vec<BackupSnapshotRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, filename, size_bytes, sha256, destination, created_at \
             FROM backup_snapshots ORDER BY created_at DESC LIMIT 30",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_backup_row).collect()
    }

    pub async fn insert_backup_snapshot(
        &self,
        filename: &str,
        size_bytes: i64,
        sha256: &str,
        destination: &str,
    ) -> Result<BackupSnapshotRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO backup_snapshots (id, filename, size_bytes, sha256, destination, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(id.to_string())
        .bind(filename)
        .bind(size_bytes)
        .bind(sha256)
        .bind(destination)
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(BackupSnapshotRecord {
            id,
            filename: filename.to_owned(),
            size_bytes,
            sha256: sha256.to_owned(),
            destination: destination.to_owned(),
            created_at: now,
        })
    }

    pub async fn get_panel_settings(
        &self,
        default_host: &str,
        default_port: u16,
        default_path: &str,
        default_allowlist: &str,
        default_secure_cookies: bool,
    ) -> Result<PanelSettingsView, DbError> {
        let row = sqlx::query(
            "SELECT listen_host, listen_port, panel_path, ip_allowlist, https_enabled, tls_mode, \
             tls_domain, acme_email, acme_challenge, tls_cert_path, tls_key_path, tls_expires_at, \
             secure_cookies, updated_at FROM panel_settings WHERE id = 1",
        )
        .fetch_optional(self.pool())
        .await?;

        if let Some(row) = row {
            return parse_panel_settings_row(&row);
        }

        Ok(PanelSettingsView {
            listen_host: default_host.to_owned(),
            listen_port: default_port,
            panel_path: default_path.to_owned(),
            ip_allowlist: default_allowlist.to_owned(),
            https_enabled: false,
            tls_mode: "self_signed".to_owned(),
            tls_domain: String::new(),
            acme_email: String::new(),
            acme_challenge: "http_01".to_owned(),
            tls_cert_path: String::new(),
            tls_key_path: String::new(),
            tls_expires_at: None,
            secure_cookies: default_secure_cookies,
            restart_required: false,
            updated_at: Utc::now(),
        })
    }

    pub async fn upsert_panel_settings(
        &self,
        req: &UpdatePanelSettingsRequest,
        tls_expires_at: Option<DateTime<Utc>>,
    ) -> Result<PanelSettingsView, DbError> {
        let now = Utc::now();
        let existing_exp = if tls_expires_at.is_some() {
            tls_expires_at
        } else {
            sqlx::query("SELECT tls_expires_at FROM panel_settings WHERE id = 1")
                .fetch_optional(self.pool())
                .await?
                .and_then(|r| {
                    r.try_get::<Option<String>, _>("tls_expires_at")
                        .ok()
                        .flatten()
                })
                .and_then(|s| parse_dt(&s).ok())
        };

        sqlx::query(
            "INSERT INTO panel_settings (id, listen_host, listen_port, panel_path, ip_allowlist, \
             https_enabled, tls_mode, tls_domain, acme_email, acme_challenge, tls_cert_path, \
             tls_key_path, tls_expires_at, secure_cookies, updated_at) \
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14) \
             ON CONFLICT(id) DO UPDATE SET \
             listen_host = excluded.listen_host, \
             listen_port = excluded.listen_port, \
             panel_path = excluded.panel_path, \
             ip_allowlist = excluded.ip_allowlist, \
             https_enabled = excluded.https_enabled, \
             tls_mode = excluded.tls_mode, \
             tls_domain = excluded.tls_domain, \
             acme_email = excluded.acme_email, \
             acme_challenge = excluded.acme_challenge, \
             tls_cert_path = excluded.tls_cert_path, \
             tls_key_path = excluded.tls_key_path, \
             tls_expires_at = excluded.tls_expires_at, \
             secure_cookies = excluded.secure_cookies, \
             updated_at = excluded.updated_at",
        )
        .bind(req.listen_host.trim())
        .bind(i64::from(req.listen_port))
        .bind(req.panel_path.trim())
        .bind(req.ip_allowlist.trim())
        .bind(i64::from(req.https_enabled))
        .bind(req.tls_mode.trim())
        .bind(req.tls_domain.trim())
        .bind(req.acme_email.trim())
        .bind(req.acme_challenge.trim())
        .bind(req.tls_cert_path.trim())
        .bind(req.tls_key_path.trim())
        .bind(existing_exp.map(|d| d.to_rfc3339()))
        .bind(i64::from(req.secure_cookies))
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(PanelSettingsView {
            listen_host: req.listen_host.trim().to_owned(),
            listen_port: req.listen_port,
            panel_path: req.panel_path.trim().to_owned(),
            ip_allowlist: req.ip_allowlist.trim().to_owned(),
            https_enabled: req.https_enabled,
            tls_mode: req.tls_mode.trim().to_owned(),
            tls_domain: req.tls_domain.trim().to_owned(),
            acme_email: req.acme_email.trim().to_owned(),
            acme_challenge: req.acme_challenge.trim().to_owned(),
            tls_cert_path: req.tls_cert_path.trim().to_owned(),
            tls_key_path: req.tls_key_path.trim().to_owned(),
            tls_expires_at: existing_exp,
            secure_cookies: req.secure_cookies,
            restart_required: false,
            updated_at: now,
        })
    }

    pub async fn get_backup_schedule(&self) -> Result<BackupScheduleView, DbError> {
        let row = sqlx::query(
            "SELECT enabled, interval_hours, retention_count, local_dir, s3_endpoint, s3_bucket, \
             s3_access_key_enc, last_run_at, last_status, updated_at FROM backup_schedule WHERE id = 1",
        )
        .fetch_optional(self.pool())
        .await?;

        if let Some(row) = row {
            let enabled_i: i64 = row.try_get("enabled")?;
            let access_enc: Option<String> = row.try_get("s3_access_key_enc")?;
            let last_str: Option<String> = row.try_get("last_run_at")?;
            let updated_str: String = row.try_get("updated_at")?;
            return Ok(BackupScheduleView {
                enabled: enabled_i != 0,
                interval_hours: row.try_get("interval_hours")?,
                retention_count: row.try_get("retention_count")?,
                local_dir: row.try_get("local_dir")?,
                s3_endpoint: row.try_get("s3_endpoint")?,
                s3_bucket: row.try_get("s3_bucket")?,
                has_s3_credentials: access_enc.is_some_and(|s| !s.is_empty()),
                last_run_at: last_str.as_deref().map(parse_dt).transpose()?,
                last_status: row.try_get("last_status")?,
                updated_at: parse_dt(&updated_str)?,
            });
        }

        Ok(BackupScheduleView {
            enabled: false,
            interval_hours: 24,
            retention_count: 14,
            local_dir: "./backups".to_owned(),
            s3_endpoint: String::new(),
            s3_bucket: String::new(),
            has_s3_credentials: false,
            last_run_at: None,
            last_status: "idle".to_owned(),
            updated_at: Utc::now(),
        })
    }

    pub async fn upsert_backup_schedule(
        &self,
        req: &UpdateBackupScheduleRequest,
        access_key_enc: Option<&str>,
        secret_key_enc: Option<&str>,
    ) -> Result<BackupScheduleView, DbError> {
        let now = Utc::now();
        let existing = sqlx::query(
            "SELECT s3_access_key_enc, s3_secret_key_enc, last_run_at, last_status FROM backup_schedule WHERE id = 1",
        )
        .fetch_optional(self.pool())
        .await?;

        let (prev_access_key, prev_secret_key, prev_run, prev_status) = if let Some(r) = existing {
            (
                r.try_get::<Option<String>, _>("s3_access_key_enc")?,
                r.try_get::<Option<String>, _>("s3_secret_key_enc")?,
                r.try_get::<Option<String>, _>("last_run_at")?,
                r.try_get::<String, _>("last_status")?,
            )
        } else {
            (None, None, None, "idle".to_owned())
        };

        let final_access_key = access_key_enc.map(str::to_owned).or(prev_access_key);
        let final_secret_key = secret_key_enc.map(str::to_owned).or(prev_secret_key);

        sqlx::query(
            "INSERT INTO backup_schedule (id, enabled, interval_hours, retention_count, local_dir, \
             s3_endpoint, s3_bucket, s3_access_key_enc, s3_secret_key_enc, last_run_at, last_status, updated_at) \
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT(id) DO UPDATE SET \
             enabled = excluded.enabled, \
             interval_hours = excluded.interval_hours, \
             retention_count = excluded.retention_count, \
             local_dir = excluded.local_dir, \
             s3_endpoint = excluded.s3_endpoint, \
             s3_bucket = excluded.s3_bucket, \
             s3_access_key_enc = excluded.s3_access_key_enc, \
             s3_secret_key_enc = excluded.s3_secret_key_enc, \
             updated_at = excluded.updated_at",
        )
        .bind(i64::from(req.enabled))
        .bind(req.interval_hours.clamp(1, 720))
        .bind(req.retention_count.clamp(1, 365))
        .bind(req.local_dir.trim())
        .bind(req.s3_endpoint.trim())
        .bind(req.s3_bucket.trim())
        .bind(final_access_key.as_deref())
        .bind(final_secret_key.as_deref())
        .bind(prev_run.as_deref())
        .bind(&prev_status)
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(BackupScheduleView {
            enabled: req.enabled,
            interval_hours: req.interval_hours.clamp(1, 720),
            retention_count: req.retention_count.clamp(1, 365),
            local_dir: req.local_dir.trim().to_owned(),
            s3_endpoint: req.s3_endpoint.trim().to_owned(),
            s3_bucket: req.s3_bucket.trim().to_owned(),
            has_s3_credentials: final_access_key.is_some_and(|s| !s.is_empty()),
            last_run_at: prev_run.as_deref().map(parse_dt).transpose()?,
            last_status: prev_status,
            updated_at: now,
        })
    }

    pub async fn record_backup_schedule_run(&self, status: &str) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "UPDATE backup_schedule SET last_run_at = ?1, last_status = ?2, updated_at = ?1 WHERE id = 1",
        )
        .bind(&now)
        .bind(status)
        .execute(self.pool())
        .await?;
        Ok(())
    }
}

fn parse_panel_settings_row(row: &sqlx::sqlite::SqliteRow) -> Result<PanelSettingsView, DbError> {
    let port_i: i64 = row.try_get("listen_port")?;
    let https_i: i64 = row.try_get("https_enabled")?;
    let secure_i: i64 = row.try_get("secure_cookies")?;
    let exp_str: Option<String> = row.try_get("tls_expires_at")?;
    let updated_str: String = row.try_get("updated_at")?;
    Ok(PanelSettingsView {
        listen_host: row.try_get("listen_host")?,
        listen_port: u16::try_from(port_i).unwrap_or(8443),
        panel_path: row.try_get("panel_path")?,
        ip_allowlist: row.try_get("ip_allowlist")?,
        https_enabled: https_i != 0,
        tls_mode: row.try_get("tls_mode")?,
        tls_domain: row.try_get("tls_domain")?,
        acme_email: row.try_get("acme_email")?,
        acme_challenge: row.try_get("acme_challenge")?,
        tls_cert_path: row.try_get("tls_cert_path")?,
        tls_key_path: row.try_get("tls_key_path")?,
        tls_expires_at: exp_str.as_deref().map(parse_dt).transpose()?,
        secure_cookies: secure_i != 0,
        restart_required: false,
        updated_at: parse_dt(&updated_str)?,
    })
}

fn parse_api_key_row(row: &sqlx::sqlite::SqliteRow) -> Result<ApiKeyView, DbError> {
    let id_str: String = row.try_get("id")?;
    let last_str: Option<String> = row.try_get("last_used_at")?;
    let created_str: String = row.try_get("created_at")?;
    Ok(ApiKeyView {
        id: parse_uuid(&id_str)?,
        name: row.try_get("name")?,
        key_prefix: row.try_get("key_prefix")?,
        scope: row.try_get("scope")?,
        last_used_at: last_str.as_deref().map(parse_dt).transpose()?,
        created_at: parse_dt(&created_str)?,
    })
}

fn parse_backup_row(row: &sqlx::sqlite::SqliteRow) -> Result<BackupSnapshotRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let created_str: String = row.try_get("created_at")?;
    Ok(BackupSnapshotRecord {
        id: parse_uuid(&id_str)?,
        filename: row.try_get("filename")?,
        size_bytes: row.try_get("size_bytes")?,
        sha256: row.try_get("sha256")?,
        destination: row.try_get("destination")?,
        created_at: parse_dt(&created_str)?,
    })
}
