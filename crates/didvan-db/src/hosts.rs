use crate::{Database, DbError, parse_uuid};
use didvan_shared::CreateNodeRequest;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Endpoint {
    pub label: String,
    pub address: String,
    pub port: Option<u16>,
}

impl Database {
    pub async fn update_remote_node(
        &self,
        id: Uuid,
        req: &CreateNodeRequest,
    ) -> Result<bool, DbError> {
        let tags =
            serde_json::to_string(&req.tags).map_err(|e| DbError::InvalidData(e.to_string()))?;
        let allowed_ips = serde_json::to_string(&req.allowed_ips)
            .map_err(|e| DbError::InvalidData(e.to_string()))?;
        let result=sqlx::query("UPDATE OR IGNORE nodes SET name=?, address=?, api_port=?, tags_json=?, allowed_ips_json=?, country_code=?, lat=?, lon=? WHERE id=? AND is_local=0")
            .bind(req.name.trim()).bind(req.address.trim()).bind(i64::from(req.api_port)).bind(tags).bind(allowed_ips)
            .bind(&req.country_code).bind(req.lat).bind(req.lon).bind(id.to_string()).execute(self.pool()).await?;
        Ok(result.rows_affected() == 1)
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub node_id: Option<Uuid>,
    pub machine: String,
    pub uplink: String,
    pub dns_provider: String,
    pub certificate: String,
    pub certificate_expires: Option<i64>,
    pub dependencies: Vec<String>,
    pub remark: String,
    pub addresses: Vec<String>,
    pub port: Option<u16>,
    pub disabled: bool,
    pub statuses: Vec<String>,
    pub sni: Vec<String>,
    pub http_hosts: Vec<String>,
    pub path: String,
    pub security: String,
    pub fingerprint: String,
    pub alpn: Vec<String>,
    pub use_sni_as_host: bool,
    pub service_name: String,
    pub allow_insecure: bool,
    pub xhttp_mode: String,
    pub extra: String,
    pub random_user_agent: bool,
    pub download_addresses: Vec<String>,
    pub download_sni: String,
    pub download_port: Option<u16>,
    pub mux_enabled: bool,
    pub mux_concurrency: Option<u16>,
    pub fragment_packets: String,
    pub fragment_length: String,
    pub fragment_interval: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Host {
    pub id: Uuid,
    pub inbound_id: Option<Uuid>,
    pub legacy_node_id: Option<Uuid>,
    pub profile: Profile,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub version: i64,
    pub hosts: Vec<Host>,
}

impl Database {
    pub async fn host_catalog(&self) -> Result<Catalog, DbError> {
        let mut tx = self.pool().begin().await?;
        let version = sqlx::query_scalar("SELECT version FROM host_revision")
            .fetch_one(&mut *tx)
            .await?;
        let rows = sqlx::query(
            "SELECT id,inbound_id,legacy_node_id,profile FROM host_profiles ORDER BY priority,id",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let hosts = rows
            .iter()
            .map(|r| {
                Ok(Host {
                    id: parse_uuid(r.try_get("id")?)?,
                    inbound_id: r
                        .try_get::<Option<&str>, _>("inbound_id")?
                        .map(parse_uuid)
                        .transpose()?,
                    legacy_node_id: r
                        .try_get::<Option<&str>, _>("legacy_node_id")?
                        .map(parse_uuid)
                        .transpose()?,
                    profile: serde_json::from_str(r.try_get("profile")?)
                        .map_err(|e| DbError::InvalidData(e.to_string()))?,
                })
            })
            .collect::<Result<Vec<_>, DbError>>()?;
        Ok(Catalog { version, hosts })
    }

    pub async fn save_catalog(&self, catalog: &Catalog) -> Result<bool, DbError> {
        let mut tx = self.pool().begin().await?;
        let updated = sqlx::query("UPDATE host_revision SET version=version+1 WHERE version=?")
            .bind(catalog.version)
            .execute(&mut *tx)
            .await?;
        if updated.rows_affected() != 1 {
            return Ok(false);
        }
        sqlx::query("DELETE FROM host_profiles")
            .execute(&mut *tx)
            .await?;
        for (index, h) in catalog.hosts.iter().enumerate() {
            sqlx::query("INSERT INTO host_profiles(id,inbound_id,legacy_node_id,priority,profile) VALUES(?,?,?,?,?)")
                .bind(h.id.to_string()).bind(h.inbound_id.map(|x|x.to_string())).bind(h.legacy_node_id.map(|x|x.to_string()))
                .bind(i64::try_from(index).unwrap_or(i64::MAX)).bind(serde_json::to_string(&h.profile).map_err(|e| DbError::InvalidData(e.to_string()))?)
                .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(true)
    }
}
