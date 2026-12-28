use super::{Result, Safe, archive, bundle, prepare, valid_digest};
use axum::{
    Extension, Router,
    body::Body,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use axum_server::{
    accept::Accept,
    tls_rustls::{RustlsAcceptor, RustlsConfig},
};
use didvan_server::recovery::activation::Activation;
use didvan_server::recovery::ledgers::{MAX_LEDGER, identity, pem};
use futures_util::StreamExt;
use rustls::{
    RootCertStore, ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::WebPkiClientVerifier,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, Write},
    net::SocketAddr,
    path::PathBuf,
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use tokio::net::TcpStream;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    listen: SocketAddr,
    ledger_id: Uuid,
    ledger_file: PathBuf,
    incoming: PathBuf,
    ca_file: PathBuf,
    cert_file: PathBuf,
    key_file: PathBuf,
    reader_cert: PathBuf,
    writer_cert: PathBuf,
    #[serde(default)]
    allow_activation: bool,
    #[serde(skip)]
    activation: tokio::sync::Mutex<Activation>,
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Reader,
    Writer,
}

#[derive(Clone)]
struct Gate {
    tls: RustlsAcceptor,
    reader: Arc<CertificateDer<'static>>,
    writer: Arc<CertificateDer<'static>>,
}

impl Accept<TcpStream, Router> for Gate {
    type Stream = <RustlsAcceptor as Accept<TcpStream, Router>>::Stream;
    type Service = Router;
    type Future = Pin<Box<dyn Future<Output = io::Result<(Self::Stream, Router)>> + Send>>;
    fn accept(&self, stream: TcpStream, service: Router) -> Self::Future {
        let pending = self.tls.accept(stream, service);
        let gate = self.clone();
        Box::pin(async move {
            let (socket, router) = pending.await?;
            let cert = socket
                .get_ref()
                .1
                .peer_certificates()
                .and_then(|list| list.first());
            let role = if cert == Some(gate.reader.as_ref()) {
                Role::Reader
            } else if cert == Some(gate.writer.as_ref()) {
                Role::Writer
            } else {
                return Err(io::ErrorKind::PermissionDenied.into());
            };
            Ok((socket, router.layer(Extension(role))))
        })
    }
}

fn certificate(file: &std::path::Path) -> Result<CertificateDer<'static>> {
    CertificateDer::from_pem_slice(&pem(file, false)?).map_err(|_| "ledger_tls")
}

impl Node {
    fn gate(&self) -> Result<Gate> {
        let reader = Arc::new(certificate(&self.reader_cert)?);
        let writer = Arc::new(certificate(&self.writer_cert)?);
        if reader == writer {
            return Err("ledger_roles");
        }
        let mut roots = RootCertStore::empty();
        roots
            .add(certificate(&self.ca_file)?)
            .map_err(|_| "ledger_tls")?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let clients =
            WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .build()
                .map_err(|_| "ledger_tls")?;
        let chain = CertificateDer::pem_slice_iter(&pem(&self.cert_file, false)?)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| "ledger_tls")?;
        let key =
            PrivateKeyDer::from_pem_slice(&pem(&self.key_file, true)?).map_err(|_| "ledger_tls")?;
        let config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| "ledger_tls")?
            .with_client_cert_verifier(clients)
            .with_single_cert(chain, key)
            .map_err(|_| "ledger_tls")?;
        Ok(Gate {
            tls: RustlsAcceptor::new(RustlsConfig::from_config(Arc::new(config))),
            reader,
            writer,
        })
    }

    fn lock(&self) -> Result<File> {
        let file = File::open(&self.incoming).safe()?;
        file.try_lock().map_err(|_| "busy")?;
        Ok(file)
    }

    async fn export(&self) -> Result<Response> {
        let _lock = self.lock()?;
        let work = tempfile::tempdir_in(&self.incoming).safe()?;
        let path = work.path().join("snapshot.db");
        archive::snapshot(&self.ledger_file, &path).await?;
        let len = fs::metadata(&path).safe()?.len();
        if len > MAX_LEDGER {
            return Err("ledger_limit");
        }
        identity(&path, self.ledger_id).await?;
        let digest = bundle::digest(&path)?;
        let file = tokio::fs::File::open(&path).await.safe()?;
        Ok((
            [
                ("x-ledger-sha256", digest),
                ("content-length", len.to_string()),
                ("cache-control", "no-store".to_owned()),
            ],
            Body::from_stream(tokio_util::io::ReaderStream::new(file)),
        )
            .into_response())
    }

    async fn stage(&self, digest: &str, body: Body) -> Result<()> {
        let lock = self.lock()?;
        let mut tmp = tempfile::NamedTempFile::new_in(&self.incoming).safe()?;
        let mut stream = body.into_data_stream();
        let mut size = 0;
        while let Some(chunk) = stream.next().await {
            let data = chunk.safe()?;
            size += data.len() as u64;
            if size > MAX_LEDGER {
                return Err("ledger_limit");
            }
            tmp.write_all(&data).safe()?;
        }
        tmp.as_file().sync_all().safe()?;
        if bundle::digest(tmp.path())? != digest {
            return Err("ledger_digest");
        }
        identity(tmp.path(), self.ledger_id).await?;
        let destination = self.incoming.join(format!("{digest}.db"));
        if destination.try_exists().safe()? {
            if !destination.symlink_metadata().safe()?.is_file()
                || bundle::digest(&destination)? != digest
            {
                return Err("conflict");
            }
        } else {
            tmp.persist_noclobber(destination).safe()?;
        }
        lock.sync_all().safe()
    }
}

async fn export(
    State(node): State<Arc<Node>>,
    Extension(role): Extension<Role>,
    Path(id): Path<Uuid>,
) -> Response {
    if role != Role::Reader || node.ledger_id != id {
        return StatusCode::FORBIDDEN.into_response();
    }
    node.export()
        .await
        .unwrap_or_else(|_| StatusCode::CONFLICT.into_response())
}

async fn receive(
    State(node): State<Arc<Node>>,
    Extension(role): Extension<Role>,
    Path((id, digest)): Path<(Uuid, String)>,
    body: Body,
) -> Response {
    if role != Role::Writer || node.ledger_id != id {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !valid_digest(&digest) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match tokio::time::timeout(Duration::from_secs(120), node.stage(&digest, body)).await {
        Ok(Ok(())) => (StatusCode::NO_CONTENT, [("x-ledger-sha256", digest)]).into_response(),
        _ => StatusCode::CONFLICT.into_response(),
    }
}

async fn activate(
    State(node): State<Arc<Node>>,
    Extension(role): Extension<Role>,
    Path((id, digest, tx, op)): Path<(Uuid, String, Uuid, String)>,
) -> Response {
    if role != Role::Writer || node.ledger_id != id || !node.allow_activation {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !valid_digest(&digest) || !matches!(op.as_str(), "prepare" | "install" | "abort" | "finish")
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mut state = node.activation.lock().await;
    match state
        .change(&node.ledger_file, &node.incoming, id, &digest, tx, &op)
        .await
    {
        Ok(()) => (StatusCode::NO_CONTENT, [("x-ledger-sha256", digest)]).into_response(),
        Err(reason) => {
            eprintln!("ledger {tx} {op} refused: {reason}");
            (StatusCode::CONFLICT, reason).into_response()
        }
    }
}

pub(super) async fn serve(raw: &[u8]) -> Result<Value> {
    let node: Node = serde_json::from_slice(raw).map_err(|_| "ledger_config")?;
    let addr = node.listen;
    if addr.port() == 0
        || node.ledger_id.is_nil()
        || !node.ledger_file.is_absolute()
        || node.ledger_file.is_symlink()
        || node.ledger_file.starts_with(&node.incoming)
    {
        return Err("ledger_config");
    }
    let gate = node.gate()?;
    prepare(&node.incoming)?;
    let router = Router::new()
        .route("/v1/ledgers/{id}", get(export))
        .route("/v1/ledgers/{id}/{digest}", put(receive))
        .route("/v1/ledgers/{id}/{digest}/{tx}/{op}", post(activate))
        .with_state(Arc::new(node));
    axum_server::bind(addr)
        .acceptor(gate)
        .serve(router.into_make_service())
        .await
        .safe()?;
    Ok(Value::Null)
}
