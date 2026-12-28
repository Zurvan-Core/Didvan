pub mod activity;
pub mod controls;
pub mod cores;
pub mod fleet;
pub mod hosts;
pub mod management;
pub mod ops;
pub mod proxy;
pub mod rating;
mod snapshot;
pub mod system;
pub mod vault;
pub mod workers;

use std::str::FromStr;

use chrono::{DateTime, Utc};
use didvan_shared::{AdminRole, AdminView, AuditLogEntry, ConfigRevisionEntry};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use thiserror::Error;
use uuid::Uuid;

pub use vault::{SecretVault, VaultError};

#[derive(Debug, Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("vault error: {0}")]
    Vault(#[from] VaultError),
    #[error("invalid stored data: {0}")]
    InvalidData(String),
    #[error("record not found")]
    NotFound,
}

#[derive(Debug, Clone)]
pub struct AdminRecord {
    pub id: Uuid,
    pub username: String,
    pub password_hash: String,
    pub role: AdminRole,
    pub totp_secret_enc: Option<String>,
    pub totp_enabled: bool,
    pub recovery_codes_enc: Option<String>,
    pub is_active: bool,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<&AdminRecord> for AdminView {
    fn from(value: &AdminRecord) -> Self {
        Self {
            id: value.id,
            username: value.username.clone(),
            role: value.role,
            totp_enabled: value.totp_enabled,
            is_active: value.is_active,
            last_login_at: value.last_login_at,
            created_at: value.created_at,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SessionRecord {
    pub id: Uuid,
    pub admin_id: Uuid,
    pub token_hash: String,
    pub csrf_token: String,
    pub ip_address: String,
    pub user_agent: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    pub fn writer_lock(url: &str, wait: bool) -> Result<Option<std::fs::File>, DbError> {
        let options = SqliteConnectOptions::from_str(url)?;
        if options.get_filename() == std::path::Path::new(":memory:") {
            return Ok(None);
        }
        let lock = std::fs::File::options()
            .create(true)
            .append(true)
            .open(options.get_filename())
            .map_err(sqlx::Error::Io)?;
        if wait {
            lock.lock().map_err(sqlx::Error::Io)?;
        } else {
            lock.try_lock()
                .map_err(|e| DbError::InvalidData(format!("controller writer unavailable: {e}")))?;
        }
        Ok(Some(lock))
    }

    pub async fn connect(database_url: &str) -> Result<Self, DbError> {
        let options = SqliteConnectOptions::from_str(database_url)?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .foreign_keys(true)
            .busy_timeout(std::time::Duration::from_secs(5));

        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(options)
            .await?;

        sqlx::migrate!("./migrations").run(&pool).await?;

        Ok(Self { pool })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub async fn get_setting_raw(&self, key: &str) -> Result<Option<String>, DbError> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value_json FROM settings WHERE key = ?1")
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(v,)| v))
    }

    pub async fn set_setting_raw(&self, key: &str, value: &str) -> Result<(), DbError> {
        let now = chrono::Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)              ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn update_node_fields(
        &self,
        id: uuid::Uuid,
        name: &str,
        address: &str,
        api_port: u16,
        tags_json: &str,
        country_code: Option<&str>,
        lat: Option<f64>,
        lon: Option<f64>,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE nodes SET name = ?1, address = ?2, api_port = ?3, tags_json = ?4,              country_code = COALESCE(?5, country_code), lat = COALESCE(?6, lat), lon = COALESCE(?7, lon)              WHERE id = ?8",
        )
        .bind(name)
        .bind(address)
        .bind(i32::from(api_port))
        .bind(tags_json)
        .bind(country_code)
        .bind(lat)
        .bind(lon)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_smart_tunnels_raw(
        &self,
    ) -> Result<
        Vec<(
            String,
            String,
            String,
            String,
            String,
            i64,
            i64,
            String,
            String,
            Option<i64>,
            Option<String>,
            Option<String>,
            String,
            Option<String>,
            String,
            String,
        )>,
        DbError,
    > {
        let rows = sqlx::query_as(
            "SELECT id, name, source_node_id, target_node_id, method, listen_port, target_port,              transport, status, latency_ms, last_error, diagnostic_hint, config_preview,              last_tested_at, created_at, updated_at FROM smart_tunnels ORDER BY created_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_smart_tunnel(
        &self,
        id: &str,
        name: &str,
        source_node_id: &str,
        target_node_id: &str,
        method: &str,
        listen_port: i32,
        target_port: i32,
        transport: &str,
        status: &str,
        latency_ms: Option<i64>,
        last_error: Option<&str>,
        diagnostic_hint: Option<&str>,
        config_preview: &str,
        now_ts: &str,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO smart_tunnels (id, name, source_node_id, target_node_id, method,              listen_port, target_port, transport, status, latency_ms, last_error, diagnostic_hint,              config_preview, last_tested_at, created_at, updated_at)              VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14, ?14)",
        )
        .bind(id)
        .bind(name)
        .bind(source_node_id)
        .bind(target_node_id)
        .bind(method)
        .bind(listen_port)
        .bind(target_port)
        .bind(transport)
        .bind(status)
        .bind(latency_ms)
        .bind(last_error)
        .bind(diagnostic_hint)
        .bind(config_preview)
        .bind(now_ts)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn update_smart_tunnel_status(
        &self,
        id: &str,
        status: &str,
        latency_ms: Option<i64>,
        last_error: Option<&str>,
        diagnostic_hint: Option<&str>,
        now_ts: &str,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE smart_tunnels SET status = ?1, latency_ms = ?2, last_error = ?3,              diagnostic_hint = ?4, last_tested_at = ?5, updated_at = ?5 WHERE id = ?6",
        )
        .bind(status)
        .bind(latency_ms)
        .bind(last_error)
        .bind(diagnostic_hint)
        .bind(now_ts)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_smart_tunnel(&self, id: &str) -> Result<(), DbError> {
        sqlx::query("DELETE FROM smart_tunnels WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn upsert_smart_rule_set(
        &self,
        tag: &str,
        local_path: &str,
        rule_count: i64,
        now_ts: &str,
    ) -> Result<(), DbError> {
        let existing: Option<(String,)> = sqlx::query_as("SELECT id FROM rule_sets WHERE tag = ?1")
            .bind(tag)
            .fetch_optional(&self.pool)
            .await?;
        if existing.is_some() {
            sqlx::query(
                "UPDATE rule_sets SET local_path = ?1, format = 'zrs', rule_count = ?2, updated_at = ?3 WHERE tag = ?4",
            )
            .bind(local_path)
            .bind(rule_count)
            .bind(now_ts)
            .bind(tag)
            .execute(&self.pool)
            .await?;
        } else {
            let id = uuid::Uuid::new_v4().to_string();
            sqlx::query(
                "INSERT INTO rule_sets (id, tag, source_type, source_url, local_path, format, rule_count, updated_at)                  VALUES (?1, ?2, 'local', NULL, ?3, 'zrs', ?4, ?5)",
            )
            .bind(id)
            .bind(tag)
            .bind(local_path)
            .bind(rule_count)
            .bind(now_ts)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    pub async fn upsert_smart_routing_rule(
        &self,
        node_id: uuid::Uuid,
        priority: i32,
        name: &str,
        match_json: &str,
        outbound_tag: &str,
        is_enabled: bool,
        now_ts: &str,
    ) -> Result<(), DbError> {
        let enabled_i: i32 = if is_enabled { 1 } else { 0 };
        let existing: Option<(String,)> =
            sqlx::query_as("SELECT id FROM routing_rules WHERE name = ?1")
                .bind(name)
                .fetch_optional(&self.pool)
                .await?;
        if let Some((id,)) = existing {
            sqlx::query(
                "UPDATE routing_rules SET priority = ?1, match_json = ?2, outbound_tag = ?3, is_enabled = ?4 WHERE id = ?5",
            )
            .bind(priority)
            .bind(match_json)
            .bind(outbound_tag)
            .bind(enabled_i)
            .bind(id)
            .execute(&self.pool)
            .await?;
        } else {
            let id = uuid::Uuid::new_v4().to_string();
            sqlx::query(
                "INSERT INTO routing_rules (id, node_id, priority, name, match_json, outbound_tag, is_enabled, created_at)                  VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .bind(id)
            .bind(node_id.to_string())
            .bind(priority)
            .bind(name)
            .bind(match_json)
            .bind(outbound_tag)
            .bind(enabled_i)
            .bind(now_ts)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    pub async fn list_raw_traffic_rollups(
        &self,
        entity_type: Option<&str>,
        resolution: &str,
        cutoff_ts: Option<&str>,
    ) -> Result<Vec<(String, String, String, i64, i64)>, DbError> {
        let rows: Vec<(String, String, String, i64, i64)> = match (entity_type, cutoff_ts) {
            (Some(et), Some(cutoff)) => {
                sqlx::query_as(
                    "SELECT entity_type, entity_id, bucket_ts, bytes_up, bytes_down FROM traffic_rollups                      WHERE entity_type = ?1 AND resolution = ?2 AND bucket_ts >= ?3                      ORDER BY bucket_ts ASC",
                )
                .bind(et)
                .bind(resolution)
                .bind(cutoff)
                .fetch_all(&self.pool)
                .await?
            }
            (Some(et), None) => {
                sqlx::query_as(
                    "SELECT entity_type, entity_id, bucket_ts, bytes_up, bytes_down FROM traffic_rollups                      WHERE entity_type = ?1 AND resolution = ?2                      ORDER BY bucket_ts ASC",
                )
                .bind(et)
                .bind(resolution)
                .fetch_all(&self.pool)
                .await?
            }
            (None, Some(cutoff)) => {
                sqlx::query_as(
                    "SELECT entity_type, entity_id, bucket_ts, bytes_up, bytes_down FROM traffic_rollups                      WHERE resolution = ?1 AND bucket_ts >= ?2                      ORDER BY bucket_ts ASC",
                )
                .bind(resolution)
                .bind(cutoff)
                .fetch_all(&self.pool)
                .await?
            }
            (None, None) => {
                sqlx::query_as(
                    "SELECT entity_type, entity_id, bucket_ts, bytes_up, bytes_down FROM traffic_rollups                      WHERE resolution = ?1                      ORDER BY bucket_ts ASC",
                )
                .bind(resolution)
                .fetch_all(&self.pool)
                .await?
            }
        };
        Ok(rows)
    }

    pub async fn count_admins(&self) -> Result<i64, DbError> {
        let row = sqlx::query("SELECT COUNT(*) as cnt FROM admins")
            .fetch_one(&self.pool)
            .await?;
        let count: i64 = row.try_get("cnt")?;
        Ok(count)
    }

    pub async fn create_admin(
        &self,
        username: &str,
        password_hash: &str,
        role: AdminRole,
    ) -> Result<AdminRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        sqlx::query(
            "INSERT INTO admins (id, username, password_hash, role, totp_enabled, is_active, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 0, 1, ?5, ?6)",
        )
        .bind(id.to_string())
        .bind(username)
        .bind(password_hash)
        .bind(role.as_str())
        .bind(&now_str)
        .bind(&now_str)
        .execute(&self.pool)
        .await?;

        Ok(AdminRecord {
            id,
            username: username.to_owned(),
            password_hash: password_hash.to_owned(),
            role,
            totp_secret_enc: None,
            totp_enabled: false,
            recovery_codes_enc: None,
            is_active: true,
            last_login_at: None,
            created_at: now,
            updated_at: now,
        })
    }

    pub async fn get_admin_by_username(
        &self,
        username: &str,
    ) -> Result<Option<AdminRecord>, DbError> {
        let row = sqlx::query(
            "SELECT id, username, password_hash, role, totp_secret_enc, totp_enabled, \
             recovery_codes_enc, is_active, last_login_at, created_at, updated_at \
             FROM admins WHERE username = ?1",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;

        row.map(|r| parse_admin_row(&r)).transpose()
    }

    pub async fn get_admin_by_id(&self, id: Uuid) -> Result<Option<AdminRecord>, DbError> {
        let row = sqlx::query(
            "SELECT id, username, password_hash, role, totp_secret_enc, totp_enabled, \
             recovery_codes_enc, is_active, last_login_at, created_at, updated_at \
             FROM admins WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        row.map(|r| parse_admin_row(&r)).transpose()
    }

    pub async fn list_admins(&self) -> Result<Vec<AdminRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, username, password_hash, role, totp_secret_enc, totp_enabled, \
             recovery_codes_enc, is_active, last_login_at, created_at, updated_at \
             FROM admins ORDER BY created_at ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(parse_admin_row).collect()
    }

    pub async fn delete_admin(&self, id: Uuid) -> Result<bool, DbError> {
        let result = sqlx::query("DELETE FROM admins WHERE id = ?1")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn update_admin_password(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<bool, DbError> {
        let now = Utc::now().to_rfc3339();
        let result = sqlx::query(
            "UPDATE admins SET password_hash = ?1, updated_at = ?2 WHERE username = ?3",
        )
        .bind(password_hash)
        .bind(&now)
        .bind(username)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn touch_admin_login(&self, id: Uuid) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query("UPDATE admins SET last_login_at = ?1, updated_at = ?1 WHERE id = ?2")
            .bind(&now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_admin_totp_pending(
        &self,
        id: Uuid,
        secret_enc: &str,
        recovery_codes_enc: &str,
    ) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "UPDATE admins SET totp_secret_enc = ?1, recovery_codes_enc = ?2, totp_enabled = 0, updated_at = ?3 WHERE id = ?4",
        )
        .bind(secret_enc)
        .bind(recovery_codes_enc)
        .bind(&now)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn enable_admin_totp(&self, id: Uuid) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query("UPDATE admins SET totp_enabled = 1, updated_at = ?1 WHERE id = ?2")
            .bind(&now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn disable_admin_totp(&self, id: Uuid) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "UPDATE admins SET totp_enabled = 0, totp_secret_enc = NULL, recovery_codes_enc = NULL, updated_at = ?1 WHERE id = ?2",
        )
        .bind(&now)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn create_session(
        &self,
        admin_id: Uuid,
        token_hash: &str,
        csrf_token: &str,
        ip_address: &str,
        user_agent: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<SessionRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO admin_sessions (id, admin_id, token_hash, csrf_token, ip_address, user_agent, expires_at, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(id.to_string())
        .bind(admin_id.to_string())
        .bind(token_hash)
        .bind(csrf_token)
        .bind(ip_address)
        .bind(user_agent)
        .bind(expires_at.to_rfc3339())
        .bind(now.to_rfc3339())
        .execute(&self.pool)
        .await?;

        Ok(SessionRecord {
            id,
            admin_id,
            token_hash: token_hash.to_owned(),
            csrf_token: csrf_token.to_owned(),
            ip_address: ip_address.to_owned(),
            user_agent: user_agent.to_owned(),
            expires_at,
            created_at: now,
        })
    }

    pub async fn get_session_by_token_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<SessionRecord>, DbError> {
        let row = sqlx::query(
            "SELECT id, admin_id, token_hash, csrf_token, ip_address, user_agent, expires_at, created_at \
             FROM admin_sessions WHERE token_hash = ?1",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?;

        row.map(|r| parse_session_row(&r)).transpose()
    }

    pub async fn delete_session_by_token_hash(&self, token_hash: &str) -> Result<(), DbError> {
        sqlx::query("DELETE FROM admin_sessions WHERE token_hash = ?1")
            .bind(token_hash)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn purge_expired_sessions(&self) -> Result<u64, DbError> {
        let now = Utc::now().to_rfc3339();
        let res = sqlx::query("DELETE FROM admin_sessions WHERE expires_at < ?1")
            .bind(&now)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_audit_log(
        &self,
        admin_id: Option<Uuid>,
        admin_username: Option<&str>,
        action: &str,
        target_type: &str,
        target_id: Option<&str>,
        ip_address: &str,
        details_json: &str,
    ) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO audit_logs (admin_id, admin_username, action, target_type, target_id, ip_address, details_json, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(admin_id.map(|v| v.to_string()))
        .bind(admin_username)
        .bind(action)
        .bind(target_type)
        .bind(target_id)
        .bind(ip_address)
        .bind(details_json)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_audit_logs(&self, limit: i64) -> Result<Vec<AuditLogEntry>, DbError> {
        let rows = sqlx::query(
            "SELECT id, admin_id, admin_username, action, target_type, target_id, ip_address, details_json, created_at \
             FROM audit_logs ORDER BY id DESC LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(parse_audit_row).collect()
    }

    pub async fn insert_config_revision(
        &self,
        generation: i64,
        config_toml: &str,
        author_admin_id: Option<Uuid>,
        summary: &str,
    ) -> Result<i64, DbError> {
        let now = Utc::now().to_rfc3339();
        let res = sqlx::query(
            "INSERT INTO config_revisions (node_id, generation, config_toml, author_admin_id, summary, created_at) \
             VALUES (NULL, ?1, ?2, ?3, ?4, ?5)",
        )
        .bind(generation)
        .bind(config_toml)
        .bind(author_admin_id.map(|v| v.to_string()))
        .bind(summary)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(res.last_insert_rowid())
    }

    pub async fn list_config_revisions(
        &self,
        limit: i64,
    ) -> Result<Vec<ConfigRevisionEntry>, DbError> {
        let rows = sqlx::query(
            "SELECT id, generation, summary, author_admin_id, created_at \
             FROM config_revisions ORDER BY id DESC LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(parse_revision_row).collect()
    }

    pub async fn get_setting(&self, key: &str) -> Result<Option<String>, DbError> {
        let row = sqlx::query("SELECT value_json FROM settings WHERE key = ?1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        match row {
            Some(r) => Ok(Some(r.try_get("value_json")?)),
            None => Ok(None),
        }
    }

    pub async fn set_setting(&self, key: &str, value_json: &str) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value_json)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

fn parse_uuid(value: &str) -> Result<Uuid, DbError> {
    Uuid::parse_str(value).map_err(|e| DbError::InvalidData(e.to_string()))
}

fn parse_dt(value: &str) -> Result<DateTime<Utc>, DbError> {
    DateTime::parse_from_rfc3339(value)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| DbError::InvalidData(e.to_string()))
}

fn parse_admin_row(row: &sqlx::sqlite::SqliteRow) -> Result<AdminRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let role_str: String = row.try_get("role")?;
    let role = AdminRole::parse(&role_str)
        .ok_or_else(|| DbError::InvalidData(format!("unknown role: {role_str}")))?;
    let last_login_str: Option<String> = row.try_get("last_login_at")?;
    let created_str: String = row.try_get("created_at")?;
    let updated_str: String = row.try_get("updated_at")?;
    let totp_enabled_i: i64 = row.try_get("totp_enabled")?;
    let is_active_i: i64 = row.try_get("is_active")?;

    Ok(AdminRecord {
        id: parse_uuid(&id_str)?,
        username: row.try_get("username")?,
        password_hash: row.try_get("password_hash")?,
        role,
        totp_secret_enc: row.try_get("totp_secret_enc")?,
        totp_enabled: totp_enabled_i != 0,
        recovery_codes_enc: row.try_get("recovery_codes_enc")?,
        is_active: is_active_i != 0,
        last_login_at: last_login_str.as_deref().map(parse_dt).transpose()?,
        created_at: parse_dt(&created_str)?,
        updated_at: parse_dt(&updated_str)?,
    })
}

fn parse_session_row(row: &sqlx::sqlite::SqliteRow) -> Result<SessionRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let admin_id_str: String = row.try_get("admin_id")?;
    let expires_str: String = row.try_get("expires_at")?;
    let created_str: String = row.try_get("created_at")?;

    Ok(SessionRecord {
        id: parse_uuid(&id_str)?,
        admin_id: parse_uuid(&admin_id_str)?,
        token_hash: row.try_get("token_hash")?,
        csrf_token: row.try_get("csrf_token")?,
        ip_address: row.try_get("ip_address")?,
        user_agent: row.try_get("user_agent")?,
        expires_at: parse_dt(&expires_str)?,
        created_at: parse_dt(&created_str)?,
    })
}

fn parse_audit_row(row: &sqlx::sqlite::SqliteRow) -> Result<AuditLogEntry, DbError> {
    let admin_id_str: Option<String> = row.try_get("admin_id")?;
    let created_str: String = row.try_get("created_at")?;

    Ok(AuditLogEntry {
        id: row.try_get("id")?,
        admin_id: admin_id_str.as_deref().map(parse_uuid).transpose()?,
        admin_username: row.try_get("admin_username")?,
        action: row.try_get("action")?,
        target_type: row.try_get("target_type")?,
        target_id: row.try_get("target_id")?,
        ip_address: row.try_get("ip_address")?,
        details_json: row.try_get("details_json")?,
        created_at: parse_dt(&created_str)?,
    })
}

fn parse_revision_row(row: &sqlx::sqlite::SqliteRow) -> Result<ConfigRevisionEntry, DbError> {
    let author_str: Option<String> = row.try_get("author_admin_id")?;
    let created_str: String = row.try_get("created_at")?;

    Ok(ConfigRevisionEntry {
        id: row.try_get("id")?,
        generation: row.try_get("generation")?,
        summary: row.try_get("summary")?,
        author_admin_id: author_str.as_deref().map(parse_uuid).transpose()?,
        created_at: parse_dt(&created_str)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_wal_migrations_and_crud() -> Result<(), DbError> {
        let db = Database::connect("sqlite::memory:").await?;
        assert_eq!(db.count_admins().await?, 0);

        let admin = db
            .create_admin("root", "hashed_pw", AdminRole::SuperAdmin)
            .await?;
        assert_eq!(db.count_admins().await?, 1);

        let fetched = db.get_admin_by_username("root").await?;
        assert!(fetched.is_some());

        let session = db
            .create_session(
                admin.id,
                "token_hash_abc",
                "csrf_xyz",
                "127.0.0.1",
                "test-agent",
                Utc::now() + chrono::Duration::hours(1),
            )
            .await?;
        assert_eq!(session.admin_id, admin.id);

        let found_sess = db.get_session_by_token_hash("token_hash_abc").await?;
        assert!(found_sess.is_some());

        db.insert_audit_log(
            Some(admin.id),
            Some("root"),
            "auth.setup",
            "admin",
            Some(&admin.id.to_string()),
            "127.0.0.1",
            "{}",
        )
        .await?;
        let logs = db.list_audit_logs(10).await?;
        assert_eq!(logs.len(), 1);
        Ok(())
    }
}
