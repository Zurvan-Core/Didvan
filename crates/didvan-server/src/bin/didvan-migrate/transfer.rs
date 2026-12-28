use super::{Result, Safe, source::Input};
use chrono::Utc;
use didvan_db::{Database, SecretVault};
use didvan_server::auth::password;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Connection, SqliteConnection};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::Path,
};

#[derive(Serialize, Deserialize)]
struct Seed {
    random: String,
    at: String,
    bootstrap_hash: String,
    source: String,
}

impl Seed {
    fn token(&self, kind: &str, key: i64) -> String {
        super::hash(format!("{}:{kind}:{key}", self.random))
    }
    fn id(&self, kind: &str, key: i64) -> String {
        let hash = Sha256::digest(self.token(kind, key));
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&hash[..16]);
        uuid::Builder::from_random_bytes(bytes)
            .into_uuid()
            .to_string()
    }
}

struct Row {
    table: &'static str,
    columns: &'static str,
    data: Value,
}

impl Row {
    async fn insert(&self, conn: &mut SqliteConnection, vault: &SecretVault) -> Result<()> {
        let mut data = self.data.clone();
        let mut args = Vec::new();
        for (i, key) in self.columns.split(',').enumerate() {
            if key.ends_with("_enc") {
                data[i] = json!(vault.encrypt(data[i].as_str().ok_or("secret")?).safe()?);
            }
            args.push(format!("json_extract(?1,'$[{i}]')"));
        }
        let sql = format!(
            "INSERT INTO {}({}) VALUES({})",
            self.table,
            self.columns,
            args.join(",")
        );
        sqlx::query(&sql)
            .bind(data.to_string())
            .execute(conn)
            .await
            .safe()?;
        Ok(())
    }
}

macro_rules! row {
    ($table:literal,$columns:literal,$($v:expr),+ $(,)?)=>{
        Row{table:$table,columns:$columns,data:json!([$($v),+])}
    }
}

#[allow(clippy::too_many_lines)]
fn records(src: &Input, seed: &Seed) -> Result<Vec<Vec<Row>>> {
    let id = |kind: &str, n| seed.id(kind, n);
    let at = &seed.at;
    let mut out = Vec::with_capacity(src.total() + 1);
    let mut users = BTreeMap::new();
    out.push(vec![row!(
        "admins",
        "id,username,password_hash,role,is_active,created_at,updated_at",
        id("admin", 0),
        src.bootstrap,
        seed.bootstrap_hash,
        "super_admin",
        1,
        at,
        at
    )]);
    for a in &src.admins {
        out.push(vec![row!(
            "admins",
            "id,username,password_hash,role,is_active,created_at,updated_at",
            id("admin", a.id),
            a.username,
            "!",
            "read_only",
            0,
            at,
            at
        )]);
    }
    for n in &src.nodes {
        out.push(vec![row!(
            "nodes",
            "id,name,address,api_port,is_local,paused,status,created_at",
            id("node", n.id),
            n.name,
            n.address,
            n.api_port,
            0,
            1,
            "offline",
            at
        )]);
    }
    for g in &src.groups {
        out.push(vec![row!(
            "inbound_groups",
            "id,name,is_disabled,created_at,updated_at",
            id("group", g.id),
            g.name,
            i64::from(g.is_disabled),
            at,
            at
        )]);
    }
    for u in &src.users {
        let uid = u
            .proxy_settings
            .get("vless")
            .map_or_else(|| id("account", u.id), |v| v.id.to_string());
        let expiry = u.expiry()?.map(|t| t.to_rfc3339());
        let creation = u.created_at.map_or_else(|| at.clone(), |t| t.to_rfc3339());
        let mut group = vec![row!(
            "users",
            "id,username,owner_admin_id,status,traffic_limit_bytes,traffic_used_bytes,raw_used,expire_at,on_hold_duration_secs,sub_token,reset_strategy,created_at,updated_at,staged",
            uid,
            u.username,
            id("admin", u.admin_id),
            u.status,
            u.quota()?,
            u.used_traffic,
            u.raw_used.unwrap_or(u.used_traffic),
            expiry,
            u.on_hold_expire_duration,
            seed.token("subscription", u.id),
            "none",
            creation,
            at,
            0
        )];
        if let Some((days, next)) = src.deadlines.get(&u.id) {
            group.push(row!(
                "imported_resets",
                "user_id,interval_days,next_at",
                uid,
                days,
                next
            ));
        }
        if let Some(links) = &src.legacy_subscriptions {
            group.push(row!(
                "legacy_subscriptions",
                "source_id,user_id,key_sha256,valid_from,valid_through,revoked_at,downloads,last_used_at",
                u.id,
                uid,
                links.key_sha256,
                u.valid_from(links)?,
                links.issued_through.timestamp(),
                Value::Null,
                0,
                Value::Null
            ));
        }
        users.insert(u.id, uid);
        out.push(group);
    }
    for m in &src.users_groups_association {
        out.push(vec![row!(
            "user_groups",
            "user_id,group_id",
            users[&m.user_id],
            id("group", m.groups_id)
        )]);
    }
    for ib in &src.inbounds {
        out.push(vec![row!(
            "inbounds",
            "id,node_id,tag,port,protocol,is_enabled,allow_all_users,created_at,updated_at",
            id("inbound", ib.id),
            id("node", ib.node_id),
            ib.tag,
            ib.port,
            ib.protocol,
            0,
            0,
            at,
            at
        )]);
    }
    for link in &src.inbounds_groups_association {
        out.push(vec![row!(
            "inbound_group_members",
            "group_id,inbound_id",
            id("group", link.group_id),
            id("inbound", link.inbound_id)
        )]);
    }
    for (user, ib, key) in &src.grants {
        out.push(vec![row!(
            "user_inbounds",
            "user_id,inbound_id,credential_kind,credential_enc,enabled,direct_access,created_at",
            users[user],
            id("inbound", *ib),
            "uuid",
            key.to_string(),
            1,
            0,
            at
        )]);
    }
    for h in &src.hosts {
        out.push(vec![row!(
            "host_profiles",
            "id,inbound_id,priority,profile",
            id("host", h.id),
            id("inbound", h.inbound_id),
            h.priority,
            serde_json::to_string(&h.profile).safe()?
        )]);
    }
    for (i, c) in src.certificates.iter().enumerate() {
        out.push(vec![row!(
            "certificates",
            "id,domain,provider,cert_pem_enc,key_pem_enc,expires_at,auto_renew,created_at",
            id("certificate", i64::try_from(i).safe()?),
            c.domain,
            "imported",
            c.cert_pem,
            c.key_pem,
            c.expires_at.to_rfc3339(),
            0,
            at
        )]);
    }
    if !src.client_templates.is_empty() {
        out.push(vec![row!(
            "settings",
            "key,value_json,updated_at",
            "client_templates",
            serde_json::to_string(&src.client_templates).safe()?,
            at
        )]);
    }
    Ok(out)
}

async fn verify(conn: &mut SqliteConnection, vault: &SecretVault, rows: &[Vec<Row>]) -> Result<()> {
    let mut expected = BTreeMap::new();
    for row in rows.iter().flatten() {
        let (_, values) = expected
            .entry(row.table)
            .or_insert_with(|| (row.columns, BTreeSet::new()));
        if !values.insert(row.data.to_string()) {
            return Err("duplicate");
        }
    }
    for table in [
        "admins",
        "nodes",
        "users",
        "inbound_groups",
        "user_groups",
        "inbounds",
        "inbound_group_members",
        "user_inbounds",
        "host_profiles",
        "certificates",
        "settings",
        "imported_resets",
        "legacy_subscriptions",
        "admin_sessions",
        "operator_profiles",
        "api_keys",
    ] {
        let Some((columns, mut set)) = expected.remove(table) else {
            if sqlx::query_scalar::<_, i64>(&format!("SELECT count(*) FROM {table}"))
                .fetch_one(&mut *conn)
                .await
                .safe()?
                != 0
            {
                return Err("mismatch");
            }
            continue;
        };
        let sql = format!("SELECT json_array({columns}) FROM {table}");
        for record in sqlx::query_scalar::<_, String>(&sql)
            .fetch_all(&mut *conn)
            .await
            .safe()?
        {
            let mut values: Value = serde_json::from_str(&record).safe()?;
            for (i, key) in columns.split(',').enumerate() {
                if key.ends_with("_enc") {
                    values[i] = json!(
                        vault
                            .decrypt(values[i].as_str().ok_or("mismatch")?)
                            .map_err(|_| "mismatch")?
                    );
                }
            }
            if !set.remove(&values.to_string()) {
                return Err("mismatch");
            }
        }
        if !set.is_empty() {
            return Err("mismatch");
        }
    }
    let bad:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users u LEFT JOIN quota_epochs q ON q.user_id=u.id WHERE q.baseline IS NOT u.traffic_used_bytes) OR EXISTS(SELECT 1 FROM pragma_foreign_key_check)").fetch_one(conn).await.safe()?;
    if bad {
        return Err("mismatch");
    }
    Ok(())
}

pub(super) async fn apply(
    src: &Input,
    root: &Path,
    vault: &SecretVault,
    batch: usize,
    once: bool,
) -> Result<usize> {
    let file = root.join("didvan.db");
    if file.is_symlink() || file.to_string_lossy().contains(['?', '#', '%']) {
        return Err("path");
    }
    let url = format!("sqlite://{}", file.to_str().ok_or("path")?);
    let _guard = Database::writer_lock(&url, false).map_err(|_| "busy")?;
    let db = Database::connect(&url).await.safe()?;
    let mut conn = db.pool().acquire().await.safe()?;
    let saved: Option<(String, i64)> =
        sqlx::query_as("SELECT seed,position FROM migration_job WHERE id=1")
            .fetch_optional(&mut *conn)
            .await
            .safe()?;
    let (seed, mut pos) = if let Some((data, index)) = saved {
        let seed: Seed =
            serde_json::from_str(&vault.decrypt(&data).map_err(|_| "stale")?).safe()?;
        if seed.source != src.digest {
            return Err("stale");
        }
        (seed, usize::try_from(index).safe()?)
    } else {
        let secret = env::var("DIDVAN_INIT_PASSWORD").map_err(|_| "bootstrap")?;
        if secret.len() < 16 {
            return Err("bootstrap");
        }
        let seed = Seed {
            random: password::generate_token(),
            at: Utc::now().to_rfc3339(),
            bootstrap_hash: password::hash_password(&secret).safe()?,
            source: src.digest.clone(),
        };
        let encrypted = vault
            .encrypt(&serde_json::to_string(&seed).safe()?)
            .safe()?;
        sqlx::query("INSERT INTO migration_job(id,seed,position) VALUES(1,?,0)")
            .bind(encrypted)
            .execute(&mut *conn)
            .await
            .safe()?;
        (seed, 0)
    };
    let rows = records(src, &seed)?;
    if pos > rows.len() {
        return Err("stale");
    }
    verify(&mut conn, vault, &rows[..pos]).await?;
    while pos < rows.len() {
        let end = (pos + batch + usize::from(pos == 0)).min(rows.len());
        let mut tx = conn.begin().await.safe()?;
        for row in rows[pos..end].iter().flatten() {
            row.insert(&mut tx, vault).await?;
        }
        let changed =
            sqlx::query("UPDATE migration_job SET position=?,complete=? WHERE id=1 AND position=?")
                .bind(i64::try_from(end).safe()?)
                .bind(end == rows.len())
                .bind(i64::try_from(pos).safe()?)
                .execute(&mut *tx)
                .await
                .safe()?;
        if changed.rows_affected() != 1 {
            return Err("stale");
        }
        if end == rows.len() {
            verify(&mut tx, vault, &rows).await?;
        }
        tx.commit().await.safe()?;
        pos = end;
        if once {
            break;
        }
    }
    let busy: i64 = sqlx::query_scalar("PRAGMA wal_checkpoint(TRUNCATE)")
        .fetch_one(&mut *conn)
        .await
        .safe()?;
    if busy != 0 {
        return Err("uncheckpointed");
    }
    drop(conn);
    db.pool().close().await;
    Ok(pos - 1)
}
