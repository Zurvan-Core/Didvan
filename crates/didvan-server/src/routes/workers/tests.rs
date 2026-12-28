use super::*;
use axum::{
    Router,
    http::{Method, Uri},
    routing::any,
};
use didvan_db::{Database, SecretVault};
use std::sync::Arc;

#[test]
fn accepts_only_known_hex_domain_ids() {
    assert!(domain_id(&"d".repeat(32)));
    assert!(domain_id(&"a".repeat(40)));
    assert!(!domain_id(&"c".repeat(39)));
    assert!(!domain_id(&format!("../{}", "a".repeat(37))));
}

#[test]
fn validate_relay_inputs_and_hide_credentials() {
    let mut req = Create {
        host: "edge.example.org".into(),
        origin: "origin.example.org".into(),
        path: "/service".into(),
        secret: "1".repeat(64),
    };
    assert!(validate(&req, "example.org").is_ok());
    for name in [
        "edge.other.org",
        "fakeexample.org",
        "origin.example.org",
        "edge.example.org/",
        "example.org",
        "*.example.org",
    ] {
        req.host = name.to_owned();
        assert!(validate(&req, "example.org").is_err());
    }
    req.host = "edge.example.org".into();
    for path in ["/", "/one/two", "/one?bad", "//test", "/a#x"] {
        req.path = path.to_owned();
        assert!(validate(&req, "example.org").is_err());
    }
    req.path = "/test".into();
    req.secret = "x".repeat(64);
    assert!(validate(&req, "example.org").is_err());
    let control = Control {
        account: "a".repeat(32),
        zone: "b".repeat(32),
        domain: "example.org".into(),
        token: "private-token".into(),
        workers: Vec::new(),
    };
    assert!(!control.view().to_string().contains("private-token"));
}

#[tokio::test]
async fn vault_roundtrip() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let db = Database::connect("sqlite::memory:").await?;
    let vault = SecretVault::generate_random();
    assert!(db.worker_control(&vault).await?.is_none());
    db.set_worker_control(&vault, "private-token").await?;
    assert_eq!(
        db.worker_control(&vault).await?.as_deref(),
        Some("private-token")
    );
    assert!(
        db.worker_control(&SecretVault::generate_random())
            .await
            .is_err()
    );
    Ok(())
}

#[derive(Default)]
struct Mock {
    writes: Vec<(Method, String, String)>,
    bindings: Value,
    domain: Value,
}

async fn handler(
    State(mock): State<Arc<Mutex<Mock>>>,
    method: Method,
    uri: Uri,
    body: String,
) -> Json<Value> {
    let mut data = mock.lock().await;
    let path = uri.path();
    if method != Method::GET {
        data.writes
            .push((method.clone(), path.to_owned(), body.clone()));
    }
    let result = match (&method, path) {
        (&Method::GET, "/workers/scripts") => json!([{"id":"didvan-test"}]),
        (&Method::GET, "/workers/scripts/didvan-test/settings") => {
            json!({"bindings":data.bindings})
        }
        (&Method::GET, "/zone/dns_records") if uri.query() == Some("name=taken.example.org") => {
            json!([{"type":"A"}])
        }
        (&Method::GET, "/zone/dns_records") => json!([]),
        (&Method::GET, "/workers/domains") => data.domain.clone(),
        (&Method::PUT, "/workers/domains") => {
            let mut domain: Value = serde_json::from_str(&body).unwrap_or_default();
            domain["id"] = json!("c".repeat(40));
            data.domain = json!([domain]);
            domain
        }
        (&Method::PUT, "/workers/scripts/didvan-test") => {
            let line = body
                .lines()
                .find(|line| line.starts_with('{') && line.contains("main_module"))
                .unwrap_or_default();
            let metadata: Value = serde_json::from_str(line).unwrap_or_default();
            data.bindings = metadata["bindings"].clone();
            json!({})
        }
        _ => json!({}),
    };
    Json(json!({"success":true,"result":result}))
}

#[tokio::test]
async fn lifecycle_with_cloudflare_stub() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mock = Arc::new(Mutex::new(Mock {
        domain: json!([]),
        ..Mock::default()
    }));
    let router = Router::new()
        .fallback(any(handler))
        .with_state(mock.clone());
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = socket.local_addr()?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(socket, router).await;
    });
    let cloud = Cloud {
        client: Client::builder().no_proxy().build()?,
        token: "private-token",
        base: format!("http://{addr}/workers"),
        zone: format!("http://{addr}/zone"),
    };
    let w = Worker {
        id: Uuid::new_v4(),
        name: "didvan-test".into(),
        host: "edge.example.org".into(),
        origin: "origin.example.org".into(),
        path: "/service".into(),
        status: Status::Pending,
    };
    assert!(cloud.free_dns("taken.example.org").await.is_err());
    let secret = "d".repeat(64);
    cloud.upload(&w, false, Some(&secret)).await?;
    assert_eq!(cloud.inspect(&w).await?, Status::Unbound);
    cloud.attach(&w, "test-zone").await?;
    assert_eq!(cloud.inspect(&w).await?, Status::Disabled);
    cloud.upload(&w, true, None).await?;
    assert_eq!(cloud.inspect(&w).await?, Status::Enabled);
    let mut other = w.clone();
    other.id = Uuid::new_v4();
    assert!(cloud.remove(&other).await.is_err());
    assert_eq!(mock.lock().await.writes.len(), 4);
    cloud.remove(&w).await?;
    let data = mock.lock().await;
    let writes = &data.writes;
    assert_eq!(writes.len(), 6);
    assert!(writes[0].2.contains(MODULE));
    assert!(writes[0].2.contains(&secret));
    assert!(writes[3].2.contains("keep_bindings"));
    assert!(!writes[3].2.contains(&secret));
    assert_eq!(writes[4].1, format!("/workers/domains/{}", "c".repeat(40)));
    assert_eq!(writes[5].0, Method::DELETE);
    server.abort();
    Ok(())
}

#[test]
fn normalizes_one_bearer_prefix_and_rejects_non_tokens() -> Result<()> {
    for token in [
        "cfut_sample_token_for_tests",
        "cfat_example_token_1234",
        &"a".repeat(40),
    ] {
        for input in [
            token.to_owned(),
            format!("  {token}  "),
            format!("Bearer {token}"),
            format!("'Authorization: bearer {token}'"),
            format!("Bearer \"{token}\""),
        ] {
            assert_eq!(api_token(&input)?, token);
        }
    }
    for value in [
        "svg",
        "cfk_example_secret_key",
        &"a".repeat(32),
        &"c".repeat(37),
        "Bearer Bearer wrong_token",
        "token\r\nAuthorization: other",
        "X-Auth-Key: key",
        "curl -H 'Authorization: Bearer abcdef'",
    ] {
        assert!(api_token(value).is_err());
    }
    Ok(())
}

#[test]
fn reports_header_cause_without_echoing_provider_text() {
    let bad =
        json!({"code":6003,"message":"sensitive","error_chain":[{"code":6111,"message":"secret"}]});
    let message = header_error(&bad).to_string();
    assert!(message.contains("6111"));
    assert!(!message.contains("secret") && !message.contains("sensitive"));
    assert!(
        !header_error(&json!({"code":6003}))
            .to_string()
            .contains("6111")
    );
}

#[tokio::test]
async fn tolerates_null_lists_and_40_char_domain_ids()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let mock = Arc::new(Mutex::new(Mock {
        domain: Value::Null,
        ..Mock::default()
    }));
    let router = Router::new()
        .fallback(any(
            |State(mock): State<Arc<Mutex<Mock>>>, method: Method, uri: Uri, body: String| async move {
                let mut data = mock.lock().await;
                let result = match (&method, uri.path()) {
                    (&Method::GET, "/workers/domains") => data.domain.clone(),
                    (&Method::PUT, "/workers/domains") => {
                        let mut d: Value = serde_json::from_str(&body).unwrap_or_default();
                        d["id"] = json!("e".repeat(40));
                        data.domain = json!([d]);
                        d
                    }
                    _ => Value::Null,
                };
                Json(json!({"success":true,"result":result}))
            },
        ))
        .with_state(mock);
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = socket.local_addr()?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(socket, router).await;
    });
    let cloud = Cloud {
        client: Client::builder().no_proxy().build()?,
        token: "private-token",
        base: format!("http://{addr}/workers"),
        zone: format!("http://{addr}/zone"),
    };
    let w = Worker {
        id: Uuid::new_v4(),
        name: "didvan-null".into(),
        host: "edge.example.org".into(),
        origin: "origin.example.org".into(),
        path: "/service".into(),
        status: Status::Pending,
    };
    assert_eq!(cloud.scripts().await?, json!([]));
    cloud.free_dns(&w.host).await?;
    assert_eq!(cloud.domain(&w).await?, None);
    cloud.attach(&w, "test-zone").await?;
    assert_eq!(cloud.domain(&w).await?, Some("e".repeat(40)));
    server.abort();
    Ok(())
}
