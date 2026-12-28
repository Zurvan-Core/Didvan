use super::{Result, Safe, archive, bundle};
use futures_util::{StreamExt, TryStreamExt, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

pub const MAX_LEDGER: u64 = 384 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transfer {
    pub ca_file: PathBuf,
    pub cert_file: PathBuf,
    pub key_file: PathBuf,
    pub peers: BTreeMap<Uuid, String>,
    pub local_ledger: Option<PathBuf>,
    #[serde(default)]
    pub activate_on_restore: bool,
}

pub fn endpoint(value: &str) -> Result<String> {
    let url = reqwest::Url::parse(value).map_err(|_| "ledger_url")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err("ledger_url");
    }
    Ok(url.origin().ascii_serialization())
}

pub fn pem(path: &Path, private: bool) -> Result<Vec<u8>> {
    let meta = path.symlink_metadata().map_err(|_| "ledger_tls")?;
    if !path.is_absolute() || !meta.is_file() || !(1..=65536).contains(&meta.len()) {
        return Err("ledger_tls");
    }
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err("key_permissions");
        }
    }
    fs::read(path).map_err(|_| "ledger_tls")
}

pub async fn identity(path: &Path, id: Uuid) -> Result<()> {
    let mut locks = vec![];
    let mut db = bundle::open(path, &mut locks).await?;
    let actual: String = sqlx::query_scalar("SELECT value FROM identity WHERE id=1")
        .fetch_one(&mut db)
        .await
        .safe()?;
    if actual != id.to_string() {
        return Err("ledger_identity");
    }
    Ok(())
}

#[derive(Debug)]
pub struct Fleet {
    client: reqwest::Client,
    urls: BTreeMap<String, String>,
    local: Option<PathBuf>,
    pub(super) activate: bool,
}

impl Transfer {
    pub fn connect(&self) -> Result<Fleet> {
        if self.peers.is_empty() || self.local_ledger.as_ref().is_some_and(|p| !p.is_absolute()) {
            return Err("ledger_config");
        }
        let mut urls = BTreeMap::new();
        let mut hosts = BTreeSet::new();
        for (id, url) in &self.peers {
            let origin = endpoint(url)?;
            if id.is_nil() || !hosts.insert(origin.clone()) {
                return Err("ledger_config");
            }
            urls.insert(id.to_string(), format!("{origin}/v1/ledgers/{id}"));
        }
        let mut credentials = pem(&self.cert_file, false)?;
        credentials.push(b'\n');
        credentials.extend(pem(&self.key_file, true)?);
        let identity = reqwest::Identity::from_pem(&credentials).map_err(|_| "ledger_tls")?;
        let root = reqwest::Certificate::from_pem(&pem(&self.ca_file, false)?)
            .map_err(|_| "ledger_tls")?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .https_only(true)
            .min_tls_version(reqwest::tls::Version::TLS_1_3)
            .tls_built_in_root_certs(false)
            .add_root_certificate(root)
            .identity(identity)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|_| "ledger_tls")?;
        Ok(Fleet {
            client,
            urls,
            local: self.local_ledger.clone(),
            activate: self.activate_on_restore,
        })
    }
}

impl Fleet {
    pub(super) fn routes(&self) -> &BTreeMap<String, String> {
        &self.urls
    }

    pub(super) async fn validate(&self, db: &mut sqlx::SqliteConnection) -> Result<Option<String>> {
        let rows: Vec<(String, bool)> = sqlx::query_as(
            "SELECT l.ledger, n.is_local FROM node_ledgers l JOIN nodes n ON n.id=l.node_id",
        )
        .fetch_all(&mut *db)
        .await
        .safe()?;
        let unbound:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM nodes n LEFT JOIN node_ledgers l ON n.id=l.node_id WHERE n.is_local=0 AND l.ledger IS NULL)").fetch_one(&mut *db).await.safe()?;
        let remote: BTreeSet<_> = rows
            .iter()
            .filter(|(_, local)| !local)
            .map(|(id, _)| id)
            .collect();
        if unbound || !remote.into_iter().eq(self.urls.keys()) {
            return Err("ledger_inventory");
        }
        let local = rows.into_iter().find(|(_, local)| *local).map(|(id, _)| id);
        if self.local.is_some() && local.is_none() {
            return Err("ledger_inventory");
        }
        Ok(local)
    }

    pub(super) async fn collect(
        &self,
        source: &Path,
        root: &Path,
        local: Option<&str>,
    ) -> Result<()> {
        if let Some(id) = local {
            if !Uuid::parse_str(id).is_ok_and(|value| value.to_string() == id) {
                return Err("ledger_identity");
            }
            let key = format!("ledgers/{id}.db");
            let input = self.local.clone().unwrap_or_else(|| source.join(&key));
            archive::snapshot(&input, &root.join(&key)).await?;
        }
        let mut remaining = MAX_LEDGER;
        let mut replies = stream::iter(self.urls.clone())
            .map(|(id, url)| async move {
                let response = self
                    .client
                    .get(url)
                    .send()
                    .await
                    .map_err(|_| "ledger_fetch")?;
                Ok::<_, &'static str>((id, response))
            })
            .buffer_unordered(4);
        while let Some((id, mut res)) = replies.try_next().await? {
            if res.status() != reqwest::StatusCode::OK {
                return Err("ledger_fetch");
            }
            let length = res
                .content_length()
                .filter(|s| *s > 0 && *s <= remaining)
                .ok_or("ledger_limit")?;
            remaining -= length;
            let hash = res
                .headers()
                .get("x-ledger-sha256")
                .and_then(|v| v.to_str().ok())
                .ok_or("ledger_digest")?
                .to_owned();
            let path = root.join(format!("ledgers/{id}.db"));
            let mut file = tokio::fs::File::create_new(&path).await.safe()?;
            let mut received = 0;
            while let Some(chunk) = res.chunk().await.map_err(|_| "ledger_fetch")? {
                received += chunk.len() as u64;
                if received > length {
                    return Err("ledger_limit");
                }
                file.write_all(&chunk).await.safe()?;
            }
            file.flush().await.safe()?;
            drop(file);
            if received != length || bundle::digest(&path)? != hash {
                return Err("ledger_digest");
            }
        }
        Ok(())
    }

    pub(super) async fn distribute(&self, root: &Path, files: &bundle::Files) -> Result<Value> {
        let receipts: BTreeMap<_, _> = stream::iter(self.urls.clone())
            .map(|(id, url)| async move {
                let key = format!("ledgers/{id}.db");
                let digest = files.get(&key).ok_or("ledger_inventory")?;
                let file = tokio::fs::File::open(root.join(key)).await.safe()?;
                let size = file.metadata().await.safe()?.len();
                let res = self
                    .client
                    .put(format!("{url}/{digest}"))
                    .header(reqwest::header::CONTENT_LENGTH, size)
                    .body(file)
                    .send()
                    .await
                    .map_err(|_| "ledger_delivery")?;
                if res.status() != reqwest::StatusCode::NO_CONTENT
                    || res
                        .headers()
                        .get("x-ledger-sha256")
                        .is_none_or(|value| value.as_bytes() != digest.as_bytes())
                {
                    return Err("ledger_delivery");
                }
                Ok((id, json!({"sha256":digest,"bytes":size})))
            })
            .buffer_unordered(4)
            .try_collect()
            .await?;
        Ok(json!(receipts))
    }

    async fn phase(&self, files: &bundle::Files, tx: Uuid, op: &str) -> bool {
        let replies: Vec<_> = stream::iter(self.urls.clone())
            .map(|(id, url)| async move {
                let Some(digest) = files.get(&format!("ledgers/{id}.db")) else {
                    return false;
                };
                let response = self
                    .client
                    .post(format!("{url}/{digest}/{tx}/{op}"))
                    .send()
                    .await;
                response.is_ok_and(|r| {
                    r.status() == reqwest::StatusCode::NO_CONTENT
                        && r.headers()
                            .get("x-ledger-sha256")
                            .is_some_and(|v| v.as_bytes() == digest.as_bytes())
                })
            })
            .buffer_unordered(4)
            .collect()
            .await;
        replies.into_iter().all(|ok| ok)
    }

    pub(super) async fn publish(
        &self,
        files: &bundle::Files,
        work: &Path,
        to: &Path,
        guard: &fs::File,
    ) -> Result<Uuid> {
        let tx = Uuid::new_v4();
        let change = async {
            for op in ["prepare", "install"] {
                if !self.phase(files, tx, op).await {
                    return Err("ledger_activation");
                }
            }
            if to.is_symlink() || to.try_exists().safe()? {
                return Err("target_exists");
            }
            fs::rename(work, to).safe()
        }
        .await;
        if let Err(reason) = change {
            if !self.phase(files, tx, "abort").await {
                return Err("ledger_rollback_pending");
            }
            return Err(reason);
        }
        guard.sync_all().map_err(|_| "ledger_release_pending")?;
        for _ in 0..2 {
            if self.phase(files, tx, "finish").await {
                return Ok(tx);
            }
        }
        Err("ledger_release_pending")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, extract::Path as Params, http::StatusCode, routing::post};
    use std::sync::Arc;
    use tokio::sync::Mutex;

    #[tokio::test]
    async fn failed_install_aborts_every_peer_without_publication()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let records = log.clone();
        let server = Router::new().route(
            "/{node}/{hash}/{tx}/{op}",
            post(
                move |Params((node, hash, tx, op)): Params<(String, String, Uuid, String)>| {
                    let records = records.clone();
                    async move {
                        let fail = node == "second" && op == "install";
                        records.lock().await.push((node, tx, op));
                        let status = if fail {
                            StatusCode::CONFLICT
                        } else {
                            StatusCode::NO_CONTENT
                        };
                        (status, [("x-ledger-sha256", hash)])
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let job = tokio::spawn(async move { axum::serve(listener, server).await });
        let nodes = ["first", "second"];
        let urls = nodes
            .into_iter()
            .map(|name| (name.to_owned(), format!("http://{addr}/{name}")))
            .collect();
        let files = nodes
            .into_iter()
            .map(|name| (format!("ledgers/{name}.db"), "0".repeat(64)))
            .collect();
        let fleet = Fleet {
            client: reqwest::Client::builder().no_proxy().build()?,
            urls,
            local: None,
            activate: true,
        };
        let root = tempfile::tempdir()?;
        let guard = fs::File::open(root.path())?;
        let work = tempfile::tempdir_in(root.path())?;
        let to = root.path().join("published");
        let result = fleet.publish(&files, work.path(), &to, &guard).await;
        job.abort();
        assert_eq!(result, Err("ledger_activation"));
        assert!(!to.exists());
        let events = log.lock().await;
        assert_eq!(
            events
                .iter()
                .map(|(_, id, _)| id)
                .collect::<BTreeSet<_>>()
                .len(),
            1
        );
        for node in nodes {
            let ops = events
                .iter()
                .filter(|(name, _, _)| name == node)
                .map(|(_, _, op)| op.as_str())
                .collect::<Vec<_>>();
            assert_eq!(ops, ["prepare", "install", "abort"]);
        }
        Ok(())
    }
}
