pub mod accounting;
pub mod assets;
pub mod auth;
pub mod config_gen;
pub mod error;
pub mod recovery;
pub mod routes;
pub mod share_uri;
mod split_pair;
pub mod state;
pub mod sync;
pub mod telemetry;
pub mod wg;

use std::net::SocketAddr;

use axum::Router;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{
    CONTENT_SECURITY_POLICY, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tower_http::compression::CompressionLayer;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use crate::state::AppState;

async fn ip_allowlist_middleware(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if !state.ip_allowlist.is_empty()
        && let Some(ConnectInfo(addr)) = request.extensions().get::<ConnectInfo<SocketAddr>>()
        && !state.is_ip_allowed(addr.ip())
    {
        return (StatusCode::FORBIDDEN, "IP address not in panel allowlist").into_response();
    }
    next.run(request).await
}

pub fn build_router(state: AppState) -> Router {
    let api = routes::api_router();
    let prefix = state.panel_path.trim_end_matches('/').to_owned();

    let mut panel_router = Router::new().nest("/api/v1", api.clone());
    if !prefix.is_empty() && prefix != "/" {
        panel_router = panel_router.nest(&format!("{prefix}/api/v1"), api);
    }
    let panel_router =
        panel_router
            .fallback(assets::serve_spa)
            .layer(middleware::from_fn_with_state(
                state.clone(),
                ip_allowlist_middleware,
            ));

    let probe = state.clone();
    let live = state.db.clone();
    let mut root_router = Router::new()
        .route(
            "/live",
            get(move || async move {
                if live.count_admins().await.is_ok() {
                    StatusCode::NO_CONTENT
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                }
            }),
        )
        .route(
            "/health",
            get(move || async move {
                if probe.db.count_admins().await.is_err() {
                    return StatusCode::SERVICE_UNAVAILABLE;
                }
                if didvan_zurvan::external_core() {
                    let Ok(snapshot) = probe.zurvan.api.snapshot().await else {
                        return StatusCode::SERVICE_UNAVAILABLE;
                    };
                    if !snapshot.durable
                        || !probe.applied.iter().any(|entry| {
                            entry.active() && Some(entry.value().id) == snapshot.applied_lease
                        })
                    {
                        return StatusCode::SERVICE_UNAVAILABLE;
                    }
                }
                StatusCode::OK
            }),
        )
        .route("/metrics", get(routes::ops::prometheus_metrics))
        .route(
            "/sub/{token}",
            get(routes::subscriptions::public_sub_endpoint),
        )
        .route(
            "/api/v1/public/sub/{token}",
            get(routes::subscriptions::public_portal_data),
        )
        .route("/assets/{*path}", get(assets::serve_public_asset))
        .route("/logo.svg", get(assets::serve_public_asset))
        .route("/logo.png", get(assets::serve_public_asset))
        .route("/logo-192.png", get(assets::serve_public_asset))
        .route("/manifest.webmanifest", get(assets::serve_public_asset))
        .route(
            "/.well-known/acme-challenge/{token}",
            get(routes::system::acme_challenge_handler),
        );
    if state.legacy_links.is_some() {
        root_router = root_router
            .route("/sub/{token}/", get(routes::legacy::download))
            .route("/sub/{token}/{format}", get(routes::legacy::download))
            .route("/sub/{token}/{format}/", get(routes::legacy::download));
    }
    if prefix != "/portal" && !prefix.starts_with("/portal/") {
        root_router = root_router.route(
            "/portal/{token}",
            get(|| async { assets::serve_public_sub_html() }),
        );
    }
    if !prefix.is_empty() && prefix != "/" {
        root_router = root_router.route(
            &format!("{prefix}/api/v1/public/sub/{{token}}"),
            get(routes::subscriptions::public_portal_data),
        );
    }

    root_router
        .merge(panel_router)
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http().make_span_with(|request: &Request| {
            tracing::debug_span!("http", method = %request.method())
        }))
        .layer(SetResponseHeaderLayer::overriding(
            X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; worker-src 'self' blob:; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' https://fonts.gstatic.com data:; img-src 'self' data: blob:; connect-src 'self' ws: wss:; frame-ancestors 'none'; base-uri 'self'",
            ),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=()"),
        ))
        .with_state(state)
}
