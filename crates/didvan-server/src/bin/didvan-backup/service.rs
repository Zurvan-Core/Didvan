use super::{Manager, Result, Safe, valid_digest};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Request, State},
    http::{StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use didvan_server::assets::serve_public_asset;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use subtle::ConstantTimeEq;

type Shared = Arc<Manager>;
type Reply = std::result::Result<Json<Value>, (StatusCode, Json<Value>)>;
fn reply(result: Result<Value>) -> Reply {
    result.map(Json).map_err(|code| {
        (
            if code == "busy" {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            },
            Json(json!({"error":code})),
        )
    })
}

async fn authorize(State(token): State<Arc<String>>, req: Request, next: Next) -> Response {
    let supplied = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or_default();
    if !bool::from(token.as_bytes().ct_eq(supplied.as_bytes())) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut res = next.run(req).await;
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    res
}

#[derive(Deserialize)]
struct Schedule {
    interval_minutes: i64,
    keep: usize,
}
async fn schedule(State(m): State<Shared>, Json(data): Json<Schedule>) -> Reply {
    reply(m.schedule(data.keep, data.interval_minutes))
}

async fn action(
    State(m): State<Shared>,
    Path((name, op)): Path<(String, String)>,
    Json(data): Json<Value>,
) -> Reply {
    let job =
        tokio::spawn(async move { m.operation(&op, &name, data["confirmation"].as_str()).await });
    reply(job.await.unwrap_or(Err("storage")))
}

async fn download(State(m): State<Shared>, Path(name): Path<String>) -> Response {
    let Ok(path) = m.path(&name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::fs::File::open(path).await {
        Ok(file) => (
            [(header::CONTENT_TYPE, "application/octet-stream")],
            Body::from_stream(tokio_util::io::ReaderStream::new(file)),
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn receive(State(m): State<Shared>, Path(hash): Path<String>, body: Body) -> Reply {
    reply(
        m.receive(Some(&hash), body)
            .await
            .map(|_| json!({"status":"received"})),
    )
}

async fn readback(state: State<Shared>, Path(hash): Path<String>) -> Response {
    if !valid_digest(&hash) {
        return StatusCode::NOT_FOUND.into_response();
    }
    download(state, Path(format!("received-{hash}.gzb"))).await
}

async fn index() -> Response {
    let mut response = serve_public_asset(Uri::from_static("/backup.html")).await;
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY,header::HeaderValue::from_static("default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'"));
    response
}

pub(super) async fn run(m: Shared) -> Result<Value> {
    let addr = m.cfg.listen.ok_or("listen")?;
    if !addr.ip().is_loopback() || addr.port() == 0 {
        return Err("listen");
    }
    let token = m
        .keys
        .access_token(m.cfg.admin_token_file.as_ref().ok_or("admin_token")?)?;
    let mut app = Router::new()
        .route("/health", get(|| async { StatusCode::NO_CONTENT }))
        .route("/", get(index))
        .route("/assets/{*path}", get(serve_public_asset))
        .route("/logo.svg", get(serve_public_asset));
    if let Some(path) = &m.cfg.receiver_token_file {
        let receiver = m.keys.access_token(path)?;
        if receiver == token {
            return Err("separate_keys");
        }
        app = app.merge(
            Router::new()
                .route("/inbox/{hash}", put(receive).get(readback))
                .layer(middleware::from_fn_with_state(
                    Arc::new(receiver),
                    authorize,
                )),
        );
    }
    let api =
        Router::new()
            .route(
                "/status",
                get(|State(m): State<Shared>| async move { reply(m.summary()) }),
            )
            .route("/schedule", put(schedule))
            .route(
                "/create",
                post(|State(m): State<Shared>| async move { reply(m.create(false).await) }),
            )
            .route(
                "/import",
                put(|State(m): State<Shared>, body: Body| async move {
                    reply(m.receive(None, body).await)
                }),
            )
            .route("/files/{name}", get(download))
            .route("/files/{name}/{op}", post(action))
            .layer(middleware::from_fn_with_state(Arc::new(token), authorize));
    let app = app.nest("/api", api).with_state(m.clone());
    let listener = tokio::net::TcpListener::bind(addr).await.safe()?;
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(3)).await;
            if let Err(e) = m.create(true).await
                && e != "busy"
            {
                eprintln!("Didvan scheduler ({e})");
            }
        }
    });
    axum::serve(listener, app).await.safe()?;
    Ok(Value::Null)
}
