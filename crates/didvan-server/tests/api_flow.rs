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

async fn test_app() -> axum::Router {
    let db = Database::connect("sqlite::memory:").await.ok();
    assert!(db.is_some());
    let Some(db) = db else {
        unreachable!()
    };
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
        "/".to_owned(),
        Vec::new(),
        false,
    );
    build_router(state)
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
                    r#"{"tag":"vless-main","protocol":"vless","listen":"0.0.0.0","port":18443,"settings_json":"{\"flow\":\"xtls-rprx-vision\"}","tls_json":"{\"server_name\":\"www.cloudflare.com\"}","transport_json":"{}","sniff_enabled":true,"is_enabled":true}"#,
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
                    r#"{"tag":"vless-dup","protocol":"vless","listen":"0.0.0.0","port":18443,"settings_json":"{}","tls_json":"{}","transport_json":"{}","sniff_enabled":true,"is_enabled":true}"#,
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
    assert_eq!(hb_resp.status(), StatusCode::NO_CONTENT);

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
    let Some(db) = db else {
        unreachable!()
    };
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
    assert!(explicit_fmt_resp.headers().contains_key("subscription-userinfo"));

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
