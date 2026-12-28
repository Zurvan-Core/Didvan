use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use didvan_db::{Database, SecretVault};
use didvan_server::build_router;
use didvan_server::state::AppState;
use didvan_server::telemetry::EventBus;
use didvan_shared::{AuthStatusResponse, LoginResponse, TotpEnrollResponse};
use didvan_zurvan::ZurvanBridge;
use tokio::sync::broadcast;
use tower::ServiceExt;

async fn test_app_with_state() -> (axum::Router, AppState) {
    let db = Database::connect("sqlite::memory:").await.ok();
    assert!(db.is_some());
    let Some(db) = db else { unreachable!() };
    let vault = SecretVault::generate_random();
    let (log_tx, _log_rx) = broadcast::channel(32);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap_or_else(|_| unreachable!());
    let addr = listener.local_addr().unwrap_or_else(|_| unreachable!());
    let stub = axum::Router::new()
        .route(
            "/health",
            axum::routing::get(|| async {
                axum::Json(
                    serde_json::json!({"status":"ok","version":"test","generation":1,
                "active_connections":0,"dynamic_users":0,"uptime_secs":0}),
                )
            }),
        )
        .route(
            "/api/v1/reconcile",
            axum::routing::post(|| async {
                axum::Json(serde_json::json!({"ok":true,"generation":2}))
            }),
        )
        .route(
            "/api/v1/users",
            axum::routing::post(|| async { axum::Json(serde_json::json!({"ok":true})) }),
        )
        .route(
            "/api/v1/users/{id}",
            axum::routing::delete(|| async { axum::Json(serde_json::json!({"removed":true})) }),
        );
    let dir = tempfile::tempdir().unwrap_or_else(|_| unreachable!());
    let config = dir.path().join("test.toml");
    tokio::spawn(async move {
        let _dir = dir;
        let _ = axum::serve(listener, stub).await;
    });
    let Ok(zurvan) = ZurvanBridge::new(
        "/nonexistent/zurvan",
        config.to_string_lossy(),
        format!("http://{addr}"),
        None,
        log_tx,
    ) else {
        unreachable!()
    };
    let state = AppState::new(
        db,
        vault,
        zurvan,
        EventBus::new(64),
        "/".to_owned(),
        Vec::new(),
        false,
    );
    (build_router(state.clone()), state)
}

async fn test_app() -> axum::Router {
    test_app_with_state().await.0
}

#[tokio::test]
async fn setup_login_totp_rbac_and_zurvan_status_flow() {
    let app = test_app().await;

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/status")
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let status: AuthStatusResponse =
        serde_json::from_slice(&body).unwrap_or_else(|_| unreachable!());
    assert!(!status.initialized);
    assert!(!status.authenticated);

    let setup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"zeth","password":"SuperSecretPassword123!"}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(setup_resp.status(), StatusCode::OK);

    let set_cookie = setup_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .to_owned();
    assert!(set_cookie.starts_with("didvan_session="));

    let setup_bytes = axum::body::to_bytes(setup_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let login_res: LoginResponse =
        serde_json::from_slice(&setup_bytes).unwrap_or_else(|_| unreachable!());
    assert_eq!(login_res.admin.username, "zeth");
    assert_ne!(login_res.csrf_token, "");

    let enroll_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/2fa/enroll")
                .header(header::COOKIE, &set_cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(enroll_resp.status(), StatusCode::OK);
    let enroll_bytes = axum::body::to_bytes(enroll_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let enrolled: TotpEnrollResponse =
        serde_json::from_slice(&enroll_bytes).unwrap_or_else(|_| unreachable!());
    assert_eq!(enrolled.recovery_codes.len(), 8);

    let zurvan_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/zurvan/status")
                .header(header::COOKIE, &set_cookie)
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(zurvan_resp.status(), StatusCode::OK);

    let audit_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/audit-logs")
                .header(header::COOKIE, &set_cookie)
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(audit_resp.status(), StatusCode::OK);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn phases_7_to_14_inbounds_certs_routing_synth_and_public_sub() {
    let app = test_app().await;

    let setup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"zeth","password":"SuperSecretPassword123!"}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(setup_resp.status(), StatusCode::OK);
    let cookie = setup_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .to_owned();
    let setup_bytes = axum::body::to_bytes(setup_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let login_res: LoginResponse =
        serde_json::from_slice(&setup_bytes).unwrap_or_else(|_| unreachable!());

    let ib_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/inbounds")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(
                    r#"{"tag":"vless-main","allow_all_users":true,"protocol":"vless","listen":"0.0.0.0","port":443,"settings_json":"{\"flow\":\"xtls-rprx-vision\"}","tls_json":"{\"server_name\":\"www.cloudflare.com\"}","transport_json":"{}","sniff_enabled":true,"is_enabled":true}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(ib_resp.status(), StatusCode::CREATED);

    let conflict_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/inbounds")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(
                    r#"{"tag":"vless-dup","protocol":"vless","listen":"0.0.0.0","port":443,"settings_json":"{}","tls_json":"{}","transport_json":"{}","sniff_enabled":true,"is_enabled":true}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);

    let cert_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/certificates")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(
                    r#"{"domain":"edge.didvan.local","provider":"self_signed","auto_renew":false}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(cert_resp.status(), StatusCode::CREATED);

    let synth_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/config/synthesize")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(synth_resp.status(), StatusCode::OK);
    let synth_bytes = axum::body::to_bytes(synth_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let synth_str = String::from_utf8_lossy(&synth_bytes);
    assert!(synth_str.contains("vless-main"));

    let sub_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/subscriptions")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(
                    r#"{"username":"alice","traffic_limit_gb":50,"expire_days":30,"ip_limit":2}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(sub_resp.status(), StatusCode::CREATED);
    let sub_bytes = axum::body::to_bytes(sub_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let sub: didvan_shared::SubscriptionProfile =
        serde_json::from_slice(&sub_bytes).unwrap_or_else(|_| unreachable!());

    let inbound: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(ib_resp.into_body(), usize::MAX)
            .await
            .unwrap_or_else(|_| unreachable!()),
    )
    .unwrap_or_else(|_| unreachable!());
    let saved=app.clone().oneshot(Request::put("/api/v1/hosts")
        .header(header::CONTENT_TYPE,"application/json").header(header::COOKIE,&cookie)
        .header("x-csrf-token",&login_res.csrf_token)
        .body(Body::from(serde_json::json!({"version":0,"hosts":[{"id":uuid::Uuid::new_v4(),"inbound_id":inbound["id"],"profile":{"remark":"test","addresses":["a.test"]}}]}).to_string())).unwrap_or_else(|_|unreachable!())).await.unwrap_or_else(|_|unreachable!());
    assert_eq!(saved.status(), StatusCode::OK);
    let public_sub = app
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{}", sub.sub_token))
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(public_sub.status(), StatusCode::OK);
    assert!(public_sub.headers().contains_key("subscription-userinfo"));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn phases_15_to_24_users_fleet_route_trace_firewall_and_metrics() {
    let app = test_app().await;

    let setup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"zeth","password":"SuperSecretPassword123!"}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(setup_resp.status(), StatusCode::OK);
    let cookie = setup_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .to_owned();
    let setup_bytes = axum::body::to_bytes(setup_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let login_res: LoginResponse =
        serde_json::from_slice(&setup_bytes).unwrap_or_else(|_| unreachable!());

    let inbound = app.clone().oneshot(
        Request::builder().method(Method::POST).uri("/api/v1/inbounds")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, &cookie)
            .header("x-csrf-token", &login_res.csrf_token)
            .body(Body::from(r#"{"tag":"local","protocol":"vless","listen":"127.0.0.1","port":9443,"settings_json":"{}","tls_json":"{}","transport_json":"{}","sniff_enabled":false,"is_enabled":true}"#))
            .unwrap_or_else(|_| unreachable!())
    ).await.unwrap_or_else(|_| unreachable!());
    assert_eq!(inbound.status(), StatusCode::CREATED);
    let user_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(
                    r#"{"username":"bob","traffic_limit_gb":100,"on_hold_days":30,"ip_limit":2,"reset_strategy":"monthly"}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(user_resp.status(), StatusCode::CREATED);

    let node_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/nodes")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(
                    r#"{"name":"eu-fra-01","address":"198.51.100.10","api_port":9090,"tags":["EU-Edge"],"country_code":"DE","lat":50.11,"lon":8.68}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(node_resp.status(), StatusCode::CREATED);

    let unauth_hb = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/agent/heartbeat")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"node_name":"eu-fra-01","active_connections":12,"cpu_percent":14.5,"memory_used_bytes":25600000}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(unauth_hb.status(), StatusCode::UNAUTHORIZED);

    let hb_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/agent/heartbeat")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(
                    r#"{"node_name":"eu-fra-01","active_connections":12,"cpu_percent":14.5,"memory_used_bytes":25600000}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(hb_resp.status(), StatusCode::FORBIDDEN);

    let trace_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/diagnostics/route-trace")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(r#"{"domain":"example.com"}"#))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(trace_resp.status(), StatusCode::OK);

    let ban_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/firewall/bans")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(
                    r#"{"ip_address":"203.0.113.99","reason":"scanner","ttl_minutes":60}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(ban_resp.status(), StatusCode::CREATED);

    let metrics_resp = app
        .oneshot(
            Request::builder()
                .uri("/metrics")
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(metrics_resp.status(), StatusCode::OK);
    let metrics_bytes = axum::body::to_bytes(metrics_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let metrics_text = String::from_utf8_lossy(&metrics_bytes);
    assert!(metrics_text.contains("didvan_users_total 1"));
    assert!(metrics_text.contains("didvan_active_bans 1"));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn phases_25_to_30_api_keys_openapi_encrypted_backup_and_migrator() {
    let app = test_app().await;

    let setup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"zeth","password":"SuperSecretPassword123!"}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(setup_resp.status(), StatusCode::OK);
    let cookie = setup_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .to_owned();
    let setup_bytes = axum::body::to_bytes(setup_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let login_res: LoginResponse =
        serde_json::from_slice(&setup_bytes).unwrap_or_else(|_| unreachable!());

    let version = app
        .clone()
        .oneshot(
            Request::get("/api/v1/system/version")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(version.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(version.into_body(), 8192)
        .await
        .unwrap_or_else(|_| unreachable!());
    let info: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| unreachable!());
    assert!(info["panel_uptime_secs"].is_u64());

    let key_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/system/api-keys")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(r#"{"name":"shop-bot","scope":"provisioning"}"#))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(key_resp.status(), StatusCode::CREATED);
    let key_bytes = axum::body::to_bytes(key_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let key_res: didvan_shared::CreateApiKeyResponse =
        serde_json::from_slice(&key_bytes).unwrap_or_else(|_| unreachable!());
    assert!(key_res.raw_token.starts_with("dv_live_"));

    let backup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/system/backups")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(backup_resp.status(), StatusCode::CREATED);
    let backup_bytes = axum::body::to_bytes(backup_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let backup: didvan_shared::CreateBackupResponse =
        serde_json::from_slice(&backup_bytes).unwrap_or_else(|_| unreachable!());
    assert!(backup.encrypted_payload.starts_with("v1:"));

    let mig_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/system/migrate")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &login_res.csrf_token)
                .body(Body::from(
                    r#"{"source_panel":"marzban","payload_json":"{\"users\":[{\"username\":\"migrated_user\",\"data_limit\":1073741824}],\"inbounds\":[{\"tag\":\"migrated-vless\",\"protocol\":\"vless\",\"port\":8443}]}"}"#,
                ))
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(mig_resp.status(), StatusCode::OK);
    let mig_bytes = axum::body::to_bytes(mig_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let mig: didvan_shared::PanelMigrateResponse =
        serde_json::from_slice(&mig_bytes).unwrap_or_else(|_| unreachable!());
    assert_eq!(mig.imported_users, 1);
    assert_eq!(mig.imported_inbounds, 1);

    let openapi_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/openapi.json")
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(openapi_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn public_sub_browser_and_client_negotiation_with_custom_panel_path() {
    let db = Database::connect("sqlite::memory:").await.ok();
    assert!(db.is_some());
    let Some(db) = db else { unreachable!() };
    let created = db
        .create_subscription(
            "alice",
            None,
            10 * 1024 * 1024 * 1024,
            None,
            3,
            "tok_browser_test_123",
            None,
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(created.sub_token, "tok_browser_test_123");

    let local = db
        .ensure_local_node()
        .await
        .unwrap_or_else(|_| unreachable!());
    let request=serde_json::from_value(serde_json::json!({"tag":"test","protocol":"vless","listen":"127.0.0.1","port":443,"sniff_enabled":false,"is_enabled":true,"allow_all_users":true,"settings_json":"{}","tls_json":"{}","transport_json":"{}"})).unwrap_or_else(|_|unreachable!());
    let ib = db
        .create_inbound(local, &request)
        .await
        .unwrap_or_else(|_| unreachable!());
    let catalog=serde_json::from_value(serde_json::json!({"version":0,"hosts":[{"id":uuid::Uuid::new_v4(),"inbound_id":ib.id,"profile":{"remark":"test","addresses":["a.test"]}}]})).unwrap_or_else(|_|unreachable!());
    assert!(db.save_catalog(&catalog).await.is_ok_and(|v| v));
    let vault = SecretVault::generate_random();
    let (log_tx, _log_rx) = broadcast::channel(32);
    let Ok(zurvan) = ZurvanBridge::new(
        "/nonexistent/zurvan",
        "/tmp/didvan-test-config.toml",
        "http://127.0.0.1:19998",
        None,
        log_tx,
    ) else {
        unreachable!()
    };
    let state = AppState::new(
        db,
        vault,
        zurvan,
        EventBus::new(64),
        "/secret-admin".to_owned(),
        vec![std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 1))],
        false,
    );
    let app = build_router(state);

    let browser_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sub/tok_browser_test_123")
                .header(header::ACCEPT, "text/html,application/xhtml+xml,*/*;q=0.8")
                .header(
                    header::USER_AGENT,
                    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
                )
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(browser_resp.status(), StatusCode::OK);
    let ct = browser_resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("text/html"));
    let html_bytes = axum::body::to_bytes(browser_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let html = String::from_utf8_lossy(&html_bytes);
    assert!(html.contains("__DIDVAN_PUBLIC_SUB__=true"));

    let client_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sub/tok_browser_test_123")
                .header(header::ACCEPT, "*/*")
                .header(header::USER_AGENT, "v2rayN/6.45")
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(client_resp.status(), StatusCode::OK);
    assert!(client_resp.headers().contains_key("subscription-userinfo"));
    let client_ct = client_resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(client_ct.contains("text/plain"));

    let explicit_fmt_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sub/tok_browser_test_123?format=base64")
                .header(header::ACCEPT, "text/html")
                .header(header::USER_AGENT, "Mozilla/5.0 Chrome/131.0.0.0")
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(explicit_fmt_resp.status(), StatusCode::OK);
    assert!(
        explicit_fmt_resp
            .headers()
            .contains_key("subscription-userinfo")
    );

    let portal_api_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/public/sub/tok_browser_test_123")
                .body(Body::empty())
                .unwrap_or_else(|_| unreachable!()),
        )
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(portal_api_resp.status(), StatusCode::OK);
    let portal_bytes = axum::body::to_bytes(portal_api_resp.into_body(), usize::MAX)
        .await
        .unwrap_or_else(|_| unreachable!());
    let portal: didvan_shared::PublicSubPortalData =
        serde_json::from_slice(&portal_bytes).unwrap_or_else(|_| unreachable!());
    assert_eq!(portal.username, "alice");
    assert_eq!(portal.ip_limit, 3);
    assert_eq!(portal.reset_strategy, "none");
    assert_eq!(portal.online_nodes, 1);
    assert!(portal.sub_url.ends_with("/sub/tok_browser_test_123"));
}

async fn admin_session(
    app: &axum::Router,
) -> Result<(String, LoginResponse), Box<dyn std::error::Error>> {
    use serde_json::json;
    let setup = app
        .clone()
        .oneshot(
            Request::post("/api/v1/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"username":"tester","password":"SuperSecretPassword123!"}).to_string(),
                ))?,
        )
        .await?;
    let cookie = setup.headers()[header::SET_COOKIE]
        .to_str()?
        .split(';')
        .next()
        .unwrap_or_default()
        .to_owned();
    let login: LoginResponse =
        serde_json::from_slice(&axum::body::to_bytes(setup.into_body(), usize::MAX).await?)?;
    Ok((cookie, login))
}

async fn download(
    app: &axum::Router,
    token: &str,
    format: &str,
) -> Result<axum::response::Response, Box<dyn std::error::Error>> {
    Ok(app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}?format={format}"))
                .header(header::HOST, "panel.example")
                .body(Body::empty())?,
        )
        .await?)
}

async fn empty_routes(app: &axum::Router, token: &str) -> Result<(), Box<dyn std::error::Error>> {
    for fmt in ["raw", "base64", "clash", "singbox", "zurvan", "xray"] {
        let response = download(app, token, fmt).await?;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE, "{fmt}");
        assert_eq!(response.headers()[header::RETRY_AFTER], "15");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
    Ok(())
}

#[tokio::test]
async fn node_edits_and_subscription_hosts() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let app = test_app().await;
    let (cookie, login) = admin_session(&app).await?;
    let call = async |method: Method,
                      path: &str,
                      data: Value,
                      status: StatusCode|
           -> Result<Value, Box<dyn std::error::Error>> {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(format!("/api/v1/{path}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, &cookie)
                    .header("x-csrf-token", &login.csrf_token)
                    .body(Body::from(data.to_string()))?,
            )
            .await?;
        let actual = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        assert_eq!(actual, status, "{body:?}");
        Ok(if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body)?
        })
    };
    let mut payload = json!({"name":"edge","address":"192.0.2.1","api_port":9090,"tags":[],"country_code":"DE","lat":50.0,"lon":8.0});
    let edge = call(Method::POST, "nodes", payload.clone(), StatusCode::CREATED).await?;
    let path = format!("nodes/{}", edge["id"].as_str().ok_or("missing id")?);
    payload["api_port"] = json!(0);
    call(Method::PUT, &path, payload.clone(), StatusCode::BAD_REQUEST).await?;
    payload["api_port"] = json!(9091);
    payload["name"] = json!("renamed");
    call(Method::PUT, &path, payload.clone(), StatusCode::NO_CONTENT).await?;
    let nodes = call(Method::GET, "nodes", Value::Null, StatusCode::OK).await?;
    assert_eq!(nodes[1]["id"], edge["id"]);
    assert_eq!(nodes[1]["name"], "renamed");
    assert_eq!(nodes[1]["api_port"], 9091);
    let local = nodes[0]["id"].as_str().ok_or("missing local")?;
    payload["name"] = json!("forbidden");
    call(
        Method::PUT,
        &format!("nodes/{local}"),
        payload,
        StatusCode::CONFLICT,
    )
    .await?;
    let ib=call(Method::POST,"inbounds",json!({"tag":"test","protocol":"vless","listen":"0.0.0.0","port":443,"settings_json":"{}","tls_json":"{}","transport_json":"{}","sniff_enabled":false,"allow_all_users":true,"is_enabled":true}),StatusCode::CREATED).await?;
    let inbound_path = format!("inbounds/{}", ib["id"].as_str().ok_or("missing id")?);
    let mut renamed = ib.clone();
    renamed["tag"] = json!("public-name");
    renamed["remark"] = json!("public-name");
    call(
        Method::PUT,
        &inbound_path,
        renamed.clone(),
        StatusCode::NO_CONTENT,
    )
    .await?;
    renamed["tag"] = json!("new-listener");
    call(Method::PUT, &inbound_path, renamed, StatusCode::CONFLICT).await?;
    let saved = call(Method::GET, "inbounds", Value::Null, StatusCode::OK).await?;
    assert_eq!(saved[0]["tag"], "test");
    assert_eq!(saved[0]["remark"], "public-name");
    let route = format!(
        "hosts/{local}/{}",
        ib["id"].as_str().ok_or("missing inbound")?
    );
    let sub = call(
        Method::POST,
        "subscriptions",
        json!({"username":"alice","traffic_limit_gb":50,"expire_days":30,"ip_limit":2}),
        StatusCode::CREATED,
    )
    .await?;
    let links = format!(
        "subscriptions/{}/uris",
        sub["sub_token"].as_str().ok_or("missing token")?
    );
    let hosts = json!([{"label":"First","address":"a.example.com","port":8443},{"label":"Second","address":"b.example.com","port":null}]);
    let body = json!({"hosts":hosts,"previous":[]});
    call(Method::PUT, &route, body.clone(), StatusCode::NO_CONTENT).await?;
    call(Method::PUT, &route, body, StatusCode::CONFLICT).await?;
    let uris = call(Method::GET, &links, Value::Null, StatusCode::OK).await?;
    assert!(uris[0]["uri"].to_string().contains("a.example.com:8443"));
    assert!(uris[1]["uri"].to_string().contains("b.example.com:443"));
    let token = sub["sub_token"].as_str().ok_or("missing token")?;
    for fmt in ["raw", "base64", "clash", "singbox", "zurvan"] {
        assert_eq!(
            download(&app, token, fmt).await?.status(),
            StatusCode::OK,
            "{fmt}"
        );
    }
    assert_eq!(
        download(&app, token, "xray").await?.status(),
        StatusCode::NOT_ACCEPTABLE
    );
    call(
        Method::PUT,
        &route,
        json!({"previous":hosts,"hosts":[]}),
        StatusCode::NO_CONTENT,
    )
    .await?;
    let restored = call(Method::GET, &links, Value::Null, StatusCode::OK).await?;
    assert_eq!(restored.as_array().map(Vec::len), Some(0));
    empty_routes(&app, token).await
}

#[tokio::test]
async fn catalog_publication_and_concurrency() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let app = test_app().await;
    let (cookie, login) = admin_session(&app).await?;
    let call = async |method: Method,
                      path: &str,
                      data: Value,
                      status: StatusCode|
           -> Result<Value, Box<dyn std::error::Error>> {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(format!("/api/v1/{path}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, &cookie)
                    .header("x-csrf-token", &login.csrf_token)
                    .body(Body::from(data.to_string()))?,
            )
            .await?;
        let actual = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        assert_eq!(actual, status, "{body:?}");
        Ok(if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body)?
        })
    };
    let ib=call(Method::POST,"inbounds",json!({"tag":"test","protocol":"vless","listen":"0.0.0.0","port":443,"settings_json":"{}","tls_json":"{}","transport_json":"{\"type\":\"ws\"}","sniff_enabled":false,"allow_all_users":true,"is_enabled":true}),StatusCode::CREATED).await?;
    let sub = call(
        Method::POST,
        "subscriptions",
        json!({"username":"alice","traffic_limit_gb":50,"expire_days":30,"ip_limit":2}),
        StatusCode::CREATED,
    )
    .await?;
    let links = format!(
        "subscriptions/{}/uris",
        sub["sub_token"].as_str().ok_or("missing token")?
    );
    let mut data = json!({"version":0,"hosts":[{"id":uuid::Uuid::new_v4(),"inbound_id":ib["id"],"profile":{"remark":"A","addresses":["a.example","b.example"],"port":8443,"path":"/test","security":"tls","sni":["one.example"]}},{"id":uuid::Uuid::new_v4(),"inbound_id":ib["id"],"profile":{"remark":"B","addresses":["c.example"],"statuses":["on_hold"]}}]});
    let mut next = call(Method::PUT, "hosts", data.clone(), StatusCode::OK).await?;
    call(Method::PUT, "hosts", data.clone(), StatusCode::CONFLICT).await?;
    let uris = call(Method::GET, &links, Value::Null, StatusCode::OK).await?;
    assert_eq!(uris.as_array().map(Vec::len), Some(1));
    let uri = uris[0]["uri"].as_str().ok_or("missing uri")?;
    assert!(uri.contains("a.example:8443") || uri.contains("b.example:8443"));
    assert!(uri.contains("sni=one.example") && uri.contains("path=%2Ftest"));
    let template = uuid::Uuid::new_v4();
    call(Method::PUT,"client-templates",json!([{"id":template,"name":"Mobile","format":"singbox","label":"{INDEX} {NAME} {USERNAME}","port":8080,"interval":6,"shuffle":false}]),StatusCode::OK).await?;
    let token = sub["sub_token"].as_str().ok_or("missing token")?;
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}?format=profile-{template}"))
                .header(header::HOST, "panel.example")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["profile-update-interval"], "6");
    let config: Value =
        serde_json::from_slice(&axum::body::to_bytes(response.into_body(), usize::MAX).await?)?;
    assert_eq!(config["inbounds"][0]["listen_port"], 8080);
    assert_eq!(config["outbounds"][0]["tag"], "1 A alice");
    next["hosts"][0]["profile"]["disabled"] = json!(true);
    data = call(Method::PUT, "hosts", next, StatusCode::OK).await?;
    assert_eq!(
        call(Method::GET, &links, Value::Null, StatusCode::OK).await?,
        json!([])
    );
    data["hosts"][0]["profile"]["addresses"] = json!(["bad/path"]);
    call(Method::PUT, "hosts", data, StatusCode::BAD_REQUEST).await?;
    Ok(())
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn pasarguard_parity_preview_rbac_bulk_probe_and_backup()
-> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let app = test_app().await;
    let (cookie, login) = admin_session(&app).await?;
    let call = async |method: Method,
                      path: &str,
                      data: Value,
                      status: StatusCode|
           -> Result<Value, Box<dyn std::error::Error>> {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(format!("/api/v1/{path}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, &cookie)
                    .header("x-csrf-token", &login.csrf_token)
                    .body(Body::from(data.to_string()))?,
            )
            .await?;
        let actual = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        assert_eq!(actual, status, "{body:?}");
        Ok(if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body)?
        })
    };

    let ib = call(
        Method::POST,
        "inbounds",
        json!({"tag":"eu-xhttp","protocol":"vless","listen":"0.0.0.0","port":443,"settings_json":"{}","tls_json":"{\"security\":\"tls\",\"enabled\":true}","transport_json":"{\"type\":\"xhttp\",\"path\":\"/edge\"}","sniff_enabled":false,"allow_all_users":true,"is_enabled":true}),
        StatusCode::CREATED,
    )
    .await?;
    let sub = call(
        Method::POST,
        "subscriptions",
        json!({"username":"bob","traffic_limit_gb":20,"expire_days":15,"ip_limit":2}),
        StatusCode::CREATED,
    )
    .await?;
    let user_id = sub["id"].as_str().ok_or("missing user id")?;
    let active_host_id = uuid::Uuid::new_v4();
    let disabled_host_id = uuid::Uuid::new_v4();
    let expired_host_id = uuid::Uuid::new_v4();
    call(
        Method::PUT,
        "hosts",
        json!({
            "version": 0,
            "hosts": [
                {
                    "id": active_host_id,
                    "inbound_id": ib["id"],
                    "profile": {
                        "remark": "EU · {USERNAME} · {DATA_LEFT}",
                        "addresses": ["eu1.example.com", "eu2.example.com"],
                        "port": 8443,
                        "allow_insecure": true,
                        "xhttp_mode": "packet-up",
                        "statuses": ["active"]
                    }
                },
                {
                    "id": disabled_host_id,
                    "inbound_id": ib["id"],
                    "profile": {
                        "remark": "Disabled Host",
                        "addresses": ["off.example.com"],
                        "disabled": true
                    }
                },
                {
                    "id": expired_host_id,
                    "inbound_id": ib["id"],
                    "profile": {
                        "remark": "Renew Notice · {USERNAME}",
                        "addresses": ["renew.example.com"],
                        "statuses": ["expired"]
                    }
                }
            ]
        }),
        StatusCode::OK,
    )
    .await?;

    let preview = call(
        Method::GET,
        &format!("hosts/preview/{user_id}"),
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    assert_eq!(preview["effective_status"], "active");
    assert_eq!(preview["published"].as_array().map(Vec::len), Some(1));
    let published_uri = preview["published"][0]["uri"]
        .as_str()
        .ok_or("missing uri")?;
    assert!(published_uri.contains("mode=packet-up"));
    assert!(published_uri.contains("allowInsecure=1"));
    let excluded = preview["excluded"].as_array().ok_or("missing excluded")?;
    assert_eq!(excluded.len(), 2);
    assert!(excluded.iter().any(|e| e["reason"] == "disabled_host"));
    assert!(excluded.iter().any(|e| e["reason"] == "status_mismatch"));

    call(
        Method::PUT,
        &format!("users/{user_id}"),
        json!({"status":"expired"}),
        StatusCode::OK,
    )
    .await?;
    let token = sub["sub_token"].as_str().ok_or("missing token")?;
    let exp_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}?format=raw"))
                .header(header::HOST, "panel.example")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(exp_resp.status(), StatusCode::OK);
    let exp_body = String::from_utf8(
        axum::body::to_bytes(exp_resp.into_body(), usize::MAX)
            .await?
            .to_vec(),
    )?;
    assert!(exp_body.contains("renew.example.com"));
    assert!(!exp_body.contains("eu1.example.com"));

    call(
        Method::POST,
        "users/bulk",
        json!({"ids":[user_id],"action":"extend_expire","delta_days":30}),
        StatusCode::NO_CONTENT,
    )
    .await?;
    call(
        Method::POST,
        "users/bulk",
        json!({"ids":[user_id],"action":"add_data","delta_gb":10}),
        StatusCode::NO_CONTENT,
    )
    .await?;
    let old_token = token.to_owned();
    call(
        Method::POST,
        "users/bulk",
        json!({"ids":[user_id],"action":"revoke_sub"}),
        StatusCode::NO_CONTENT,
    )
    .await?;
    let users = call(Method::GET, "users", Value::Null, StatusCode::OK).await?;
    let bob = users
        .as_array()
        .and_then(|arr| arr.iter().find(|u| u["username"] == "bob"))
        .ok_or("missing bob")?;
    assert_eq!(bob["status"], "active");
    assert_eq!(bob["traffic_limit_bytes"], 30_i64 << 30);
    assert_ne!(bob["sub_token"].as_str(), Some(old_token.as_str()));

    let operator = call(
        Method::POST,
        "admins",
        json!({"username":"hostops","password":"Password123!","role":"admin"}),
        StatusCode::CREATED,
    )
    .await?;
    let profile_id = uuid::Uuid::new_v4();
    call(
        Method::PUT,
        "access-profiles",
        json!({
            "id": profile_id,
            "name": "Host Editor",
            "permissions": {"hosts": "read", "monitoring": "read"},
            "admins": [operator["id"]]
        }),
        StatusCode::NO_CONTENT,
    )
    .await?;
    let op_login = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"username":"hostops","password":"Password123!"}).to_string(),
                ))?,
        )
        .await?;
    assert_eq!(op_login.status(), StatusCode::OK);
    let op_cookie = op_login
        .headers()
        .get(header::SET_COOKIE)
        .ok_or("missing op cookie")?
        .to_str()?
        .split(';')
        .next()
        .ok_or("bad cookie")?
        .to_owned();
    let op_login_body: Value =
        serde_json::from_slice(&axum::body::to_bytes(op_login.into_body(), usize::MAX).await?)?;
    let op_csrf = op_login_body["csrf_token"].as_str().ok_or("missing csrf")?;

    let op_hosts = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/hosts")
                .header(header::COOKIE, &op_cookie)
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(op_hosts.status(), StatusCode::OK);

    let op_hosts_write = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/hosts")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &op_cookie)
                .header("x-csrf-token", op_csrf)
                .body(Body::from(json!({"version":1,"hosts":[]}).to_string()))?,
        )
        .await?;
    assert_eq!(op_hosts_write.status(), StatusCode::FORBIDDEN);

    let perms = call(Method::GET, "auth/permissions", Value::Null, StatusCode::OK).await?;
    assert_eq!(perms["is_super_admin"], true);

    let probes = call(Method::POST, "nodes/probe", Value::Null, StatusCode::OK).await?;
    assert!(!probes.as_array().is_none_or(Vec::is_empty));

    let logs = call(Method::GET, "zurvan/logs", Value::Null, StatusCode::OK).await?;
    assert!(logs.is_array());
    let geo = call(Method::GET, "zurvan/geofiles", Value::Null, StatusCode::OK).await?;
    assert!(geo["rule_sets"].is_array());

    call(
        Method::POST,
        "inbound-groups",
        json!({"name":"VIP","description":"VIP group","is_disabled":false,"inbound_ids":[ib["id"]]}),
        StatusCode::CREATED,
    )
    .await?;
    let backup = call(
        Method::POST,
        "system/backups",
        Value::Null,
        StatusCode::CREATED,
    )
    .await?;
    assert!(
        backup["encrypted_payload"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );
    Ok(())
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn local_node_assignment_split_ip_hosts_and_sub_branding()
-> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let app = test_app().await;
    let (cookie, login) = admin_session(&app).await?;
    let call = async |method: Method,
                      path: &str,
                      data: Value,
                      status: StatusCode|
           -> Result<Value, Box<dyn std::error::Error>> {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(format!("/api/v1/{path}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, &cookie)
                    .header("x-csrf-token", &login.csrf_token)
                    .body(Body::from(data.to_string()))?,
            )
            .await?;
        let actual = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        assert_eq!(actual, status, "{path}: {}", String::from_utf8_lossy(&body));
        Ok(if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body)?
        })
    };

    let inbound = call(
        Method::POST,
        "inbounds",
        json!({
            "tag": "split-host-test",
            "remark": "Split Test",
            "protocol": "vless",
            "listen": "0.0.0.0",
            "port": 18443,
            "sniff_enabled": false,
            "is_enabled": true,
            "allow_all_users": true,
            "share_address_strategy": "custom",
            "share_host_override": "198.51.100.10",
            "settings_json": "{\"encryption\":\"none\",\"decryption\":\"none\"}",
            "tls_json": json!({
                "security": "tls",
                "enabled": true,
                "certificate_path": "/tmp/cert.pem",
                "key_path": "/tmp/key.pem",
                "server_names": ["www.microsoft.com"],
                "alpn": ["h2"],
                "fingerprint": "chrome"
            }).to_string(),
            "transport_json": json!({
                "type": "xhttp",
                "path": "/splitpath",
                "mode": "stream-up",
                "download_settings": {
                    "server": "198.51.100.20",
                    "server_name": "www.microsoft.com"
                }
            }).to_string()
        }),
        StatusCode::CREATED,
    )
    .await?;

    let inbound_id = inbound["id"].as_str().ok_or("missing split id")?;
    let user = call(
        Method::POST,
        "users",
        json!({"username":"splituser","traffic_limit_bytes":0,"ip_limit":0,"reset_strategy":"no_reset","inbound_ids":[inbound_id]}),
        StatusCode::CREATED,
    )
    .await?;
    let token = user["sub_token"].as_str().ok_or("missing token")?;

    let initial_assignments = call(
        Method::GET,
        "nodes/assignments",
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    let local_id = initial_assignments["nodes"]
        .as_array()
        .and_then(|arr| arr.iter().find(|n| n["is_local"] == true))
        .and_then(|n| n["node_id"].as_str())
        .ok_or("missing local node id")?
        .to_owned();

    call(
        Method::PATCH,
        "nodes/assignments",
        json!([{"node_id": local_id, "inbound_id": inbound_id, "enabled": false}]),
        StatusCode::NO_CONTENT,
    )
    .await?;
    let assignments = call(
        Method::GET,
        "nodes/assignments",
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    let local_row = assignments["nodes"]
        .as_array()
        .and_then(|arr| arr.iter().find(|n| n["is_local"] == true))
        .ok_or("missing local row")?;
    assert!(
        !local_row["inbound_ids"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|v| v == inbound_id))
    );
    call(
        Method::PATCH,
        "nodes/assignments",
        json!([{"node_id": local_id, "inbound_id": inbound_id, "enabled": true}]),
        StatusCode::NO_CONTENT,
    )
    .await?;

    let host_id = uuid::Uuid::new_v4();
    let catalog = call(Method::GET, "hosts", Value::Null, StatusCode::OK).await?;
    call(
        Method::PUT,
        "hosts",
        json!({
            "version": catalog["version"],
            "hosts": [{
                "id": host_id,
                "inbound_id": inbound_id,
                "legacy_node_id": null,
                "profile": {
                    "remark": "Split Custom · {USERNAME}",
                    "addresses": ["203.0.113.10"],
                    "port": 20443,
                    "download_addresses": ["203.0.113.20"],
                    "download_sni": "cdn.example.com",
                    "download_port": 24443
                }
            }]
        }),
        StatusCode::OK,
    )
    .await?;

    call(
        Method::PUT,
        "subscriptions/settings",
        json!({
            "profile_title": "دیدوان VIP",
            "support_url": "https://t.me/didvan_support",
            "profile_web_page_url": "https://didvan.example",
            "announce": "خوش آمدید",
            "update_interval_hours": 6,
            "shuffle_configs": true
        }),
        StatusCode::OK,
    )
    .await?;

    let xray_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}?format=xray"))
                .header(header::HOST, "panel.example")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(xray_resp.status(), StatusCode::OK);
    assert!(
        xray_resp
            .headers()
            .get("profile-title")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("base64:"))
    );
    assert_eq!(
        xray_resp
            .headers()
            .get("support-url")
            .and_then(|v| v.to_str().ok()),
        Some("https://t.me/didvan_support")
    );
    assert_eq!(
        xray_resp
            .headers()
            .get("profile-update-interval")
            .and_then(|v| v.to_str().ok()),
        Some("6")
    );
    let xray_body: Value =
        serde_json::from_slice(&axum::body::to_bytes(xray_resp.into_body(), usize::MAX).await?)?;
    assert_eq!(xray_body["remarks"], "Split Custom · splituser");
    assert_eq!(
        xray_body["outbounds"][0]["settings"]["address"],
        "203.0.113.10"
    );
    assert_eq!(xray_body["outbounds"][0]["settings"]["port"], 20443);
    assert_eq!(
        xray_body["outbounds"][0]["streamSettings"]["xhttpSettings"]["downloadSettings"]["address"],
        "203.0.113.20"
    );
    assert_eq!(
        xray_body["outbounds"][0]["streamSettings"]["xhttpSettings"]["downloadSettings"]["port"],
        24443
    );
    assert_eq!(
        xray_body["outbounds"][0]["streamSettings"]["xhttpSettings"]["downloadSettings"]["tlsSettings"]
            ["serverName"],
        "cdn.example.com"
    );

    let no_host_ib = call(
        Method::POST,
        "inbounds",
        json!({
            "tag": "no-host-inbound",
            "remark": "Hidden Without Host",
            "protocol": "vless",
            "listen": "0.0.0.0",
            "port": 19443,
            "sniff_enabled": false,
            "is_enabled": true,
            "allow_all_users": true,
            "settings_json": "{}",
            "tls_json": "{\"security\":\"none\",\"enabled\":false}",
            "transport_json": "{\"type\":\"tcp\"}"
        }),
        StatusCode::CREATED,
    )
    .await?;
    assert!(no_host_ib["id"].is_string());

    let catalog2 = call(Method::GET, "hosts", Value::Null, StatusCode::OK).await?;
    call(
        Method::PUT,
        "hosts",
        json!({
            "version": catalog2["version"],
            "hosts": [{
                "id": host_id,
                "inbound_id": inbound_id,
                "legacy_node_id": null,
                "profile": {
                    "remark": "ExactLabelOnly",
                    "addresses": ["203.0.113.10"],
                    "port": 20443
                }
            }]
        }),
        StatusCode::OK,
    )
    .await?;
    let raw_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sub/{token}?format=raw"))
                .header(header::HOST, "panel.example")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(raw_resp.status(), StatusCode::OK);
    let raw_body = String::from_utf8(
        axum::body::to_bytes(raw_resp.into_body(), usize::MAX)
            .await?
            .to_vec(),
    )?;
    assert_eq!(raw_body.lines().count(), 1, "{raw_body}");
    assert!(raw_body.trim().ends_with("#ExactLabelOnly"), "{raw_body}");
    assert!(!raw_body.contains("splituser"), "{raw_body}");
    assert!(!raw_body.contains("Hidden"), "{raw_body}");
    Ok(())
}

async fn authed_json(
    app: &axum::Router,
    cookie: &str,
    csrf: &str,
    method: Method,
    path: &str,
    data: serde_json::Value,
    expected: StatusCode,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let mut req = Request::builder()
        .method(method)
        .uri(format!("/api/v1/{path}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, cookie)
        .header("x-csrf-token", csrf);
    if data.is_null() {
        req = req.header(header::ACCEPT, "application/json");
    }
    let body = if data.is_null() {
        Body::empty()
    } else {
        Body::from(data.to_string())
    };
    let resp = app.clone().oneshot(req.body(body)?).await?;
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await?;
    assert_eq!(
        status,
        expected,
        "{path}: {}",
        String::from_utf8_lossy(&bytes)
    );
    Ok(if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes)?
    })
}

async fn seed_open_inbound(
    app: &axum::Router,
    cookie: &str,
    csrf: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let ib = authed_json(
        app,
        cookie,
        csrf,
        Method::POST,
        "inbounds",
        serde_json::json!({
            "tag": format!("ib-{}", uuid::Uuid::new_v4().simple()),
            "remark": "Test Open Inbound",
            "protocol": "vless",
            "listen": "0.0.0.0",
            "port": 443,
            "sniff_enabled": true,
            "is_enabled": true,
            "allow_all_users": true,
            "settings_json": "{}",
            "tls_json": "{\"security\":\"none\",\"enabled\":false}",
            "transport_json": "{\"type\":\"tcp\"}"
        }),
        StatusCode::CREATED,
    )
    .await?;
    Ok(ib["id"].as_str().ok_or("missing ib id")?.to_owned())
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn user_note_and_node_allowed_ips_backup_restore_roundtrip()
-> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let (app, _) = test_app_with_state().await;
    let (cookie, login) = admin_session(&app).await?;
    let _ib_id = seed_open_inbound(&app, &cookie, &login.csrf_token).await?;
    let user = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "users",
        json!({
            "username": "noted_client",
            "traffic_limit_gb": 20,
            "expire_days": 15,
            "ip_limit": 2,
            "reset_strategy": "no_reset",
            "note": "VIP customer\nInvoice #42"
        }),
        StatusCode::CREATED,
    )
    .await?;
    assert_eq!(user["note"], "VIP customer\nInvoice #42");
    let expected_expire = user["expire_at"]
        .as_str()
        .ok_or("missing expire_at")?
        .to_owned();

    let node = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "nodes",
        json!({
            "name": "pinned-edge",
            "address": "198.51.100.10",
            "api_port": 9090,
            "tags": ["EU"],
            "country_code": "DE",
            "lat": 50.11,
            "lon": 8.68,
            "allowed_ips": ["198.51.100.10", "203.0.113.0/24", "198.51.100.10"]
        }),
        StatusCode::CREATED,
    )
    .await?;
    assert_eq!(
        node["allowed_ips"],
        json!(["198.51.100.10", "203.0.113.0/24"])
    );

    let backup = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "system/backups",
        Value::Null,
        StatusCode::CREATED,
    )
    .await?;
    let encrypted = backup["encrypted_payload"]
        .as_str()
        .ok_or("missing encrypted_payload")?
        .to_owned();

    let r_node_id = node["id"].as_str().ok_or("missing node id")?;
    let r_user_id = user["id"].as_str().ok_or("missing user id")?;
    let _ = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::DELETE,
        &format!("nodes/{r_node_id}"),
        Value::Null,
        StatusCode::NO_CONTENT,
    )
    .await?;
    let _ = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::DELETE,
        &format!("subscriptions/{r_user_id}"),
        Value::Null,
        StatusCode::NO_CONTENT,
    )
    .await?;
    let _ = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "system/backups/restore",
        json!({ "encrypted_payload": encrypted }),
        StatusCode::OK,
    )
    .await?;
    let users = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::GET,
        "users",
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    let restored_user = users
        .as_array()
        .and_then(|arr| arr.iter().find(|u| u["username"] == "noted_client"))
        .ok_or("restored user missing")?;
    assert_eq!(restored_user["note"], "VIP customer\nInvoice #42");
    assert_eq!(restored_user["expire_at"], expected_expire);

    let nodes = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::GET,
        "nodes",
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    let restored_node = nodes
        .as_array()
        .and_then(|arr| arr.iter().find(|n| n["name"] == "pinned-edge"))
        .ok_or("restored node missing")?;
    assert_eq!(
        restored_node["allowed_ips"],
        json!(["198.51.100.10", "203.0.113.0/24"])
    );
    Ok(())
}

#[tokio::test]
async fn user_traffic_history_ranges_and_pruning() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let (app, state) = test_app_with_state().await;
    let (cookie, login) = admin_session(&app).await?;
    let _ib_id = seed_open_inbound(&app, &cookie, &login.csrf_token).await?;
    let user = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "users",
        json!({
            "username": "hist_user",
            "traffic_limit_gb": 50,
            "ip_limit": 1,
            "reset_strategy": "no_reset"
        }),
        StatusCode::CREATED,
    )
    .await?;
    let uid = uuid::Uuid::parse_str(user["id"].as_str().ok_or("missing id")?)?;
    let stale_hour = chrono::Utc::now().timestamp().div_euclid(3600) - 900;
    sqlx::query(
        "INSERT INTO user_traffic_history (user_id, bucket_hour, bytes_up, bytes_down) VALUES (?1, ?2, 111, 222)",
    )
    .bind(uid.to_string())
    .bind(stale_hour)
    .execute(state.db.pool())
    .await?;

    let snap = didvan_shared::TrafficSnapshot {
        runtime_id: uuid::Uuid::new_v4(),
        durable: false,
        applied_lease: None,
        raw_users: None,
        users: vec![didvan_shared::AgentTrafficDelta {
            name: "hist_user".to_owned(),
            bytes_up: 1024,
            bytes_down: 4096,
            unsettled: 0,
        }],
        inbounds: vec![],
    };
    let _ = state.db.apply_snapshot_detailed(None, &snap).await?;

    let stale_left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM user_traffic_history WHERE user_id = ?1 AND bucket_hour = ?2",
    )
    .bind(uid.to_string())
    .bind(stale_hour)
    .fetch_one(state.db.pool())
    .await?;
    assert_eq!(stale_left, 0);

    for (range, expected_len) in [("24h", 24usize), ("7d", 7), ("30d", 30)] {
        let pts = authed_json(
            &app,
            &cookie,
            &login.csrf_token,
            Method::GET,
            &format!("users/{uid}/traffic?range={range}"),
            Value::Null,
            StatusCode::OK,
        )
        .await?;
        let arr = pts.as_array().ok_or("expected array")?;
        assert_eq!(arr.len(), expected_len, "range={range}");
        let up_sum: i64 = arr.iter().filter_map(|p| p["bytes_up"].as_i64()).sum();
        let down_sum: i64 = arr.iter().filter_map(|p| p["bytes_down"].as_i64()).sum();
        assert_eq!(up_sum, 1024);
        assert_eq!(down_sum, 4096);
    }

    let _ = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::GET,
        &format!("users/{uid}/traffic?range=99d"),
        Value::Null,
        StatusCode::BAD_REQUEST,
    )
    .await?;
    Ok(())
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn node_ip_pinning_audit_log_and_agent_key_rotation() -> Result<(), Box<dyn std::error::Error>>
{
    use serde_json::{Value, json};
    let (app, state) = test_app_with_state().await;
    let (cookie, login) = admin_session(&app).await?;
    let pinned = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "nodes",
        json!({
            "name": "edge-pinned",
            "address": "198.51.100.5",
            "api_port": 9090,
            "tags": [],
            "country_code": "FI",
            "lat": 60.17,
            "lon": 24.94,
            "allowed_ips": ["198.51.100.0/24"]
        }),
        StatusCode::CREATED,
    )
    .await?;
    let pinned_id = pinned["id"].as_str().ok_or("missing pinned id")?;

    let open_node = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "nodes",
        json!({
            "name": "edge-open",
            "address": "203.0.113.5",
            "api_port": 9090,
            "tags": [],
            "country_code": "NL",
            "lat": 52.37,
            "lon": 4.89,
            "allowed_ips": []
        }),
        StatusCode::CREATED,
    )
    .await?;
    let open_id = open_node["id"].as_str().ok_or("missing open id")?;

    let key1 = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        &format!("nodes/{pinned_id}/agent-key/rotate"),
        Value::Null,
        StatusCode::CREATED,
    )
    .await?;
    let tok1 = key1["raw_token"].as_str().ok_or("missing tok1")?.to_owned();

    let key2 = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        &format!("nodes/{pinned_id}/agent-key/rotate"),
        Value::Null,
        StatusCode::CREATED,
    )
    .await?;
    let tok2 = key2["raw_token"].as_str().ok_or("missing tok2")?.to_owned();
    assert_ne!(tok1, tok2);

    let ledger = uuid::Uuid::new_v4();
    let prev = uuid::Uuid::nil();
    let sync_uri = format!("/api/v1/agent/sync?previous_lease={prev}&ledger={ledger}");

    let old_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&sync_uri)
                .header("x-api-key", &tok1)
                .header("x-forwarded-for", "198.51.100.42")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(old_resp.status(), StatusCode::UNAUTHORIZED);

    let blocked_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&sync_uri)
                .header("x-api-key", &tok2)
                .header("x-forwarded-for", "203.0.113.9")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(blocked_resp.status(), StatusCode::FORBIDDEN);

    let allowed_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&sync_uri)
                .header("x-api-key", &tok2)
                .header("x-forwarded-for", "198.51.100.42")
                .body(Body::empty())?,
        )
        .await?;
    assert!(!matches!(
        allowed_resp.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ));

    let open_key = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        &format!("nodes/{open_id}/agent-key/rotate"),
        Value::Null,
        StatusCode::CREATED,
    )
    .await?;
    let open_tok = open_key["raw_token"].as_str().ok_or("missing open tok")?;
    let open_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&sync_uri)
                .header("x-api-key", open_tok)
                .header("x-forwarded-for", "203.0.113.9")
                .body(Body::empty())?,
        )
        .await?;
    assert!(!matches!(
        open_resp.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ));

    let rejected_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE action = 'agent.ip_rejected' AND target_id = ?1",
    )
    .bind(pinned_id)
    .fetch_one(state.db.pool())
    .await?;
    assert_eq!(rejected_count, 1);
    let rotated_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE action = 'node.agent_key_rotated' AND target_id = ?1",
    )
    .bind(pinned_id)
    .fetch_one(state.db.pool())
    .await?;
    assert_eq!(rotated_count, 2);
    Ok(())
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn host_mux_fragment_and_multiformat_preview_debugger()
-> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let (app, _) = test_app_with_state().await;
    let (cookie, login) = admin_session(&app).await?;
    let ib = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "inbounds",
        json!({
            "tag": "vless-tls-main",
            "remark": "VLESS TLS Main",
            "protocol": "vless",
            "listen": "0.0.0.0",
            "port": 443,
            "sniff_enabled": true,
            "is_enabled": true,
            "allow_all_users": true,
            "settings_json": "{}",
            "tls_json": "{\"security\":\"tls\",\"enabled\":true,\"server_names\":[\"sni.example.com\"]}",
            "transport_json": "{\"type\":\"ws\",\"path\":\"/ws\"}"
        }),
        StatusCode::CREATED,
    )
    .await?;
    let ib_id = ib["id"].as_str().ok_or("missing ib id")?;
    let user = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "users",
        json!({
            "username": "mux_user",
            "traffic_limit_gb": 10,
            "ip_limit": 0,
            "reset_strategy": "no_reset",
            "inbound_ids": [ib_id]
        }),
        StatusCode::CREATED,
    )
    .await?;
    let uid = user["id"].as_str().ok_or("missing user id")?;
    let catalog = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::GET,
        "hosts",
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    let _ = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::PUT,
        "hosts",
        json!({
            "version": catalog["version"],
            "hosts": [{
                "id": uuid::Uuid::new_v4(),
                "inbound_id": ib_id,
                "legacy_node_id": null,
                "profile": {
                    "remark": "MuxFrag · {USERNAME}",
                    "addresses": ["198.51.100.20"],
                    "port": 8443,
                    "mux_enabled": true,
                    "mux_concurrency": 16,
                    "fragment_packets": "tlshello",
                    "fragment_length": "50-100",
                    "fragment_interval": "10-20"
                }
            }]
        }),
        StatusCode::OK,
    )
    .await?;
    let _ = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::PUT,
        "subscriptions/settings",
        json!({
            "profile_title": "Didvan Debug",
            "support_url": "https://t.me/debug_support",
            "profile_web_page_url": "https://debug.example",
            "announce": "Maintenance Friday",
            "update_interval_hours": 4,
            "shuffle_configs": false
        }),
        StatusCode::OK,
    )
    .await?;

    let xray_prev = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::GET,
        &format!("hosts/preview/{uid}?format=xray"),
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    assert_eq!(xray_prev["selected_format"], "xray");
    assert_eq!(
        xray_prev["response_headers"]["support-url"],
        "https://t.me/debug_support"
    );
    assert_eq!(
        xray_prev["response_headers"]["profile-update-interval"],
        "4"
    );
    assert!(
        xray_prev["response_headers"]["profile-title"]
            .as_str()
            .is_some_and(|s| s.starts_with("base64:"))
    );
    assert!(
        xray_prev["response_headers"]["announce"]
            .as_str()
            .is_some_and(|s| s.starts_with("base64:"))
    );
    let xray_doc: Value = serde_json::from_str(
        xray_prev["rendered_payload"]
            .as_str()
            .ok_or("missing xray payload")?,
    )?;
    assert_eq!(xray_doc["outbounds"][0]["mux"]["enabled"], true);
    assert_eq!(xray_doc["outbounds"][0]["mux"]["concurrency"], 16);
    assert_eq!(
        xray_doc["outbounds"][0]["streamSettings"]["sockopt"]["dialerProxy"],
        "fragment"
    );
    assert_eq!(
        xray_doc["outbounds"][1]["settings"]["fragment"]["packets"],
        "tlshello"
    );
    assert_eq!(
        xray_doc["outbounds"][1]["settings"]["fragment"]["length"],
        "50-100"
    );

    let sb_prev = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::GET,
        &format!("hosts/preview/{uid}?format=singbox"),
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    let sb_doc: Value = serde_json::from_str(
        sb_prev["rendered_payload"]
            .as_str()
            .ok_or("missing singbox payload")?,
    )?;
    assert_eq!(sb_doc["outbounds"][0]["tls"]["fragment"], true);
    assert_eq!(sb_doc["outbounds"][0]["multiplex"]["enabled"], true);
    assert_eq!(sb_doc["outbounds"][0]["multiplex"]["max_streams"], 16);

    let raw_prev = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::GET,
        &format!("hosts/preview/{uid}?format=raw"),
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    assert!(
        raw_prev["rendered_payload"]
            .as_str()
            .is_some_and(|s| s.contains("fragment=50-100%2C10-20%2Ctlshello"))
    );

    let _ = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::GET,
        &format!("hosts/preview/{uid}?format=nope"),
        Value::Null,
        StatusCode::BAD_REQUEST,
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn public_portal_sub_settings_hwid_and_failed_login_alert_cooldown()
-> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let (app, state) = test_app_with_state().await;
    let (cookie, login) = admin_session(&app).await?;
    let _ib_id = seed_open_inbound(&app, &cookie, &login.csrf_token).await?;
    let _ = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::PUT,
        "subscriptions/settings",
        json!({
            "profile_title": "Brand Portal",
            "support_url": "https://t.me/brand_support",
            "profile_web_page_url": "https://brand.example",
            "announce": "Welcome notice",
            "update_interval_hours": 12,
            "shuffle_configs": false
        }),
        StatusCode::OK,
    )
    .await?;
    let user = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "users",
        json!({
            "username": "hwid_portal",
            "traffic_limit_gb": 5,
            "ip_limit": 2,
            "reset_strategy": "no_reset"
        }),
        StatusCode::CREATED,
    )
    .await?;
    let uid = user["id"].as_str().ok_or("missing uid")?;
    let token = user["sub_token"].as_str().ok_or("missing token")?;
    let _ = authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::PUT,
        &format!("subscriptions/{uid}/activity"),
        json!({ "limit": 2 }),
        StatusCode::OK,
    )
    .await?;

    let portal_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/public/sub/{token}"))
                .header(header::HOST, "brand.example")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(portal_resp.status(), StatusCode::OK);
    let portal: Value =
        serde_json::from_slice(&axum::body::to_bytes(portal_resp.into_body(), usize::MAX).await?)?;
    assert_eq!(portal["profile_title"], "Brand Portal");
    assert_eq!(portal["support_url"], "https://t.me/brand_support");
    assert_eq!(portal["profile_web_page_url"], "https://brand.example");
    assert_eq!(portal["announce"], "Welcome notice");
    assert_eq!(portal["device_limit"], 2);
    assert_eq!(portal["registered_devices"], 0);
    assert_eq!(portal["uris"], json!([]));

    let mut rx = state.events.subscribe();
    for _ in 0..4 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-forwarded-for", "198.51.100.77")
                    .body(Body::from(
                        json!({"username":"tester","password":"wrong-password"}).to_string(),
                    ))?,
            )
            .await?;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    let mut login_alerts = 0usize;
    while let Ok(ev) = rx.try_recv() {
        if let didvan_shared::WsServerEvent::Alert(a) = ev
            && a.title == "Repeated Failed Admin Logins"
        {
            login_alerts += 1;
        }
    }
    assert_eq!(login_alerts, 1);
    Ok(())
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn routing_outbound_node_scopes_updates_trace_and_nested_toml()
-> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let (app, _state) = test_app_with_state().await;
    let (cookie, login) = admin_session(&app).await?;
    let csrf = login.csrf_token.as_str();

    let node_json = authed_json(
        &app,
        &cookie,
        csrf,
        Method::POST,
        "nodes",
        json!({
            "name": "de-edge-01",
            "address": "198.51.100.10",
            "api_port": 9090,
            "tags": ["eu"]
        }),
        StatusCode::CREATED,
    )
    .await?;
    let edge_node_id = node_json["id"]
        .as_str()
        .ok_or("missing node id")?
        .to_owned();

    let ob_json = authed_json(
        &app,
        &cookie,
        csrf,
        Method::POST,
        "outbounds",
        json!({
            "tag": "de-vless-exit",
            "protocol": "vless",
            "settings_json": json!({
                "server": "198.51.100.20",
                "server_port": 443,
                "uuid": "7c1b3e9a-2d4f-4a6b-9c8e-1f2a3b4c5d6e",
                "tls": {
                    "enabled": true,
                    "server_name": "www.cloudflare.com",
                    "reality": {
                        "enabled": true,
                        "public_key": "pub-key-sample",
                        "short_id": "a1b2c3d4"
                    }
                }
            }).to_string(),
            "is_default": false,
            "node_ids": [edge_node_id]
        }),
        StatusCode::CREATED,
    )
    .await?;
    let ob_id = ob_json["id"].as_str().ok_or("missing ob id")?.to_owned();
    assert_eq!(ob_json["node_ids"], json!([edge_node_id]));

    let ob_updated = authed_json(
        &app,
        &cookie,
        csrf,
        Method::PUT,
        &format!("outbounds/{ob_id}"),
        json!({
            "tag": "de-vless-exit",
            "protocol": "vless",
            "settings_json": ob_json["settings_json"],
            "is_default": false,
            "node_ids": []
        }),
        StatusCode::OK,
    )
    .await?;
    assert_eq!(ob_updated["node_ids"], json!([]));

    let rule_json = authed_json(
        &app,
        &cookie,
        csrf,
        Method::POST,
        "routing-rules",
        json!({
            "priority": 10,
            "name": "Scoped AI Rule",
            "match_json": json!({
                "inbound": ["vless-reality-443"],
                "domain": ["chatgpt.com"]
            }).to_string(),
            "outbound_tag": "de-vless-exit",
            "is_enabled": true,
            "node_ids": [edge_node_id]
        }),
        StatusCode::CREATED,
    )
    .await?;
    let rule_id = rule_json["id"]
        .as_str()
        .ok_or("missing rule id")?
        .to_owned();

    let hit_json = authed_json(
        &app,
        &cookie,
        csrf,
        Method::POST,
        "diagnostics/route-trace",
        json!({
            "domain": "chatgpt.com",
            "node_id": edge_node_id,
            "inbound": "vless-reality-443"
        }),
        StatusCode::OK,
    )
    .await?;
    assert_eq!(hit_json["outbound_tag"], "de-vless-exit");
    assert_eq!(hit_json["matched_priority"], 10);

    let miss_json = authed_json(
        &app,
        &cookie,
        csrf,
        Method::POST,
        "diagnostics/route-trace",
        json!({
            "domain": "chatgpt.com",
            "node_id": edge_node_id,
            "inbound": "other-inbound"
        }),
        StatusCode::OK,
    )
    .await?;
    assert_eq!(miss_json["outbound_tag"], "direct");

    let rule_updated = authed_json(
        &app,
        &cookie,
        csrf,
        Method::PUT,
        &format!("routing-rules/{rule_id}"),
        json!({
            "priority": 25,
            "name": "Scoped AI Rule Updated",
            "match_json": rule_json["match_json"],
            "outbound_tag": "de-vless-exit",
            "is_enabled": true,
            "node_ids": []
        }),
        StatusCode::OK,
    )
    .await?;
    assert_eq!(rule_updated["priority"], 25);

    let synth_json = authed_json(
        &app,
        &cookie,
        csrf,
        Method::GET,
        "config/synthesize",
        Value::Null,
        StatusCode::OK,
    )
    .await?;
    let toml_text = synth_json["config_toml"].as_str().unwrap_or_default();
    assert!(toml_text.contains("[outbounds.tls]"));
    assert!(toml_text.contains("[outbounds.tls.reality]"));
    assert!(toml_text.contains("public_key = \"pub-key-sample\""));
    Ok(())
}

mod stabilization;

#[tokio::test]
async fn existing_and_managed_routes_have_separate_contracts()
-> Result<(), Box<dyn std::error::Error>> {
    let app = test_app().await;
    let (cookie, _) = admin_session(&app).await?;
    for (route, key) in [
        ("tunnels", None),
        ("managed-tunnels", Some("peers")),
        ("traffic/quality-control", Some("summary")),
        ("routing/smart-iran", Some("rule_sets")),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/v1/{route}"))
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())?,
            )
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{route}");
        let bytes = axum::body::to_bytes(response.into_body(), 1_048_576).await?;
        let body: serde_json::Value = serde_json::from_slice(&bytes)?;
        match key {
            Some(name) => assert!(body.get(name).is_some(), "{route}"),
            None => assert!(body.is_array(), "{route}"),
        }
    }
    Ok(())
}

#[tokio::test]
async fn installer_download_is_scoped_and_pinned() -> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    let (_, mut state) = test_app_with_state().await;
    state.panel_path = "/control".into();
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("installer");
    let payload = b"fixture only";
    let digest = format!("{:x}", Sha256::digest(payload));
    std::fs::write(&file, payload)?;
    let get = |path| Request::get(path).body(Body::empty());
    let path = "/control/tht-install.sh";
    assert!(state.load_tunnel_installer(&file, &"0".repeat(64)).is_err());
    let missing = build_router(state.clone()).oneshot(get(path)?).await?;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    state.load_tunnel_installer(&file, &digest)?;
    std::fs::write(&file, b"changed")?;
    let app = build_router(state);
    let response = app.clone().oneshot(get("/tht-install.sh")?).await?;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = app.oneshot(get(path)?).await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let received = axum::body::to_bytes(response.into_body(), 1024).await?;
    assert_eq!(received.as_ref(), payload);
    Ok(())
}
