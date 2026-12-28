use super::{Manager, Result, Safe, archive, bundle, valid_digest};
use axum::body::Body;
use chrono::Utc;
use futures_util::StreamExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;

pub(super) fn validate(url: &str) -> Result<()> {
    let parsed = reqwest::Url::parse(url).map_err(|_| "endpoint")?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
        || parsed.host_str().is_none()
        || !(parsed.scheme() == "https"
            || (parsed.scheme() == "http" && parsed.host_str() == Some("127.0.0.1")))
    {
        return Err("endpoint");
    }
    Ok(())
}

pub(super) fn client(url: &str, ca: Option<&std::path::Path>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(std::time::Duration::from_secs(120));
    if let Some(path) = ca {
        if !url.starts_with("https://") || !path.is_absolute() {
            return Err("tls_config");
        }
        let bytes = std::fs::read(path).map_err(|_| "tls_ca")?;
        let root = reqwest::Certificate::from_pem(&bytes).map_err(|_| "tls_ca")?;
        builder = builder
            .tls_built_in_root_certs(false)
            .add_root_certificate(root);
    }
    builder.build().map_err(|_| "tls_config")
}

impl Manager {
    pub(super) async fn send(&self, name: &str) -> Result<Value> {
        let remote = self.cfg.remote.as_ref().ok_or("remote")?;
        let token = self.keys.access_token(&remote.token_file)?;
        let path = self.path(name)?;
        let info = archive::inspect(&path, &self.cfg.restore_root, &self.keys).await?;
        let digest = info["sha256"].as_str().ok_or("archive")?;
        let url = format!("{}/inbox/{digest}", remote.url.trim_end_matches('/'));
        let result = self
            .client
            .put(&url)
            .bearer_auth(&token)
            .header(
                reqwest::header::CONTENT_LENGTH,
                info["bytes"].as_u64().ok_or("archive")?,
            )
            .body(tokio::fs::File::open(path).await.safe()?)
            .send()
            .await
            .map_err(|_| "upload")?;
        if !result.status().is_success() {
            return Err("upload");
        }
        let mut readback = self
            .client
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "readback")?;
        if !readback.status().is_success() {
            return Err("readback");
        }
        let mut hash = Sha256::new();
        let mut count = 0_u64;
        while let Some(data) = readback.chunk().await.map_err(|_| "readback")? {
            count += data.len() as u64;
            if count > archive::MAX {
                return Err("readback");
            }
            hash.update(data);
        }
        if format!("{:x}", hash.finalize()) != digest {
            return Err("readback");
        }
        Ok(json!({"status":"sent","bytes":count,"sha256":digest}))
    }

    pub(super) async fn receive(&self, claimed: Option<&str>, body: Body) -> Result<Value> {
        let _guard = self.lock()?;
        if claimed.is_some_and(|s| !valid_digest(s)) {
            return Err("digest");
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&self.cfg.store).safe()?;
        let mut stream = body.into_data_stream();
        let mut n = 0_u64;
        let mut hash = Sha256::new();
        while let Some(chunk) =
            tokio::time::timeout(std::time::Duration::from_secs(30), stream.next())
                .await
                .map_err(|_| "timeout")?
        {
            let bytes = chunk.safe()?;
            n += bytes.len() as u64;
            if n > archive::MAX {
                return Err("limit");
            }
            tmp.write_all(&bytes).safe()?;
            hash.update(bytes);
        }
        let digest = format!("{:x}", hash.finalize());
        if claimed.is_some_and(|s| s != digest) {
            return Err("digest");
        }
        tmp.as_file().sync_all().safe()?;
        let mut report = archive::inspect(tmp.path(), &self.cfg.restore_root, &self.keys).await?;
        let name = format!("received-{digest}.gzb");
        let target = self.cfg.store.join(&name);
        if target.try_exists().safe()? {
            if bundle::digest(&self.path(&name)?)? != digest {
                return Err("conflict");
            }
        } else {
            tmp.persist_noclobber(target).safe()?;
        }
        let mut status = self.status()?;
        status.last_local = Some(Utc::now().timestamp());
        status.last_check = status.last_local;
        self.save(&status)?;
        self.prune(status.keep, true)?;
        report["file"] = json!(name);
        Ok(report)
    }
}

#[test]
fn private_ca_requires_https_and_a_valid_certificate() {
    let bad_ca = std::path::Path::new("/missing/test-ca.pem");
    assert!(client("https://backup.test", Some(bad_ca)).is_err());
    assert!(client("http://127.0.0.1", Some(bad_ca)).is_err());
    assert!(client("https://backup.test", None).is_ok());
}
