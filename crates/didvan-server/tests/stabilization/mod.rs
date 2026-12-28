use super::{admin_session, authed_json, test_app_with_state};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

async fn rejected(source: &str, payload: Value, expected: StatusCode) -> Result {
    let (app, state) = test_app_with_state().await;
    let (cookie, login) = admin_session(&app).await?;
    let nodes = state.db.list_nodes().await?.len();
    authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "system/migrate",
        json!({"source_panel":source,"payload_json":payload.to_string()}),
        expected,
    )
    .await?;
    assert!(state.db.list_users().await?.is_empty());
    assert!(state.db.list_inbounds().await?.is_empty());
    assert_eq!(state.db.list_nodes().await?.len(), nodes);
    Ok(())
}

#[tokio::test]
async fn pasarguard_cannot_activate_a_disabled_user() -> Result {
    let data = json!({"users":[{"username":"fixture1","status":"disabled","data_limit":1000,
        "used_traffic":700,"expire":"2026-01-01T00:00:00Z","data_limit_reset_strategy":"year","note":"check"}]});
    rejected("pasarguard", data.clone(), StatusCode::BAD_REQUEST).await?;
    rejected("marzban", data, StatusCode::BAD_REQUEST).await
}

#[tokio::test]
async fn conflicting_quotas_in_either_order_cannot_partially_import() -> Result {
    for limits in [[900, 1000], [1000, 900]] {
        let data = json!({"users":[{"username":"account1","data_limit":limits[0]},
            {"username":"account1","data_limit":limits[1]}]});
        rejected("marzban", data.clone(), StatusCode::CONFLICT).await?;
        rejected("pasarguard", data, StatusCode::BAD_REQUEST).await?;
    }
    Ok(())
}

#[tokio::test]
async fn malformed_rows_and_unknown_sources_cannot_grant_access() -> Result {
    rejected(
        "unknown",
        json!({"users":[{"username":"test","data_limit":150}]}),
        StatusCode::BAD_REQUEST,
    )
    .await?;
    rejected(
        "3x-ui",
        json!({"users":[{"username":"test","data_limit":150},{"data_limit":200}]}),
        StatusCode::BAD_REQUEST,
    )
    .await?;
    rejected(
        "s-ui",
        json!({"users":[{"username":"test","data_limit":"bad"}]}),
        StatusCode::BAD_REQUEST,
    )
    .await
}

#[tokio::test]
async fn inbound_conflict_rolls_back_users_and_node() -> Result {
    let inbound = json!({"tag":"same","protocol":"vless","port":443});
    rejected(
        "marzban",
        json!({"users":[{"username":"normal","data_limit":10}],
        "inbounds":[inbound,inbound]}),
        StatusCode::CONFLICT,
    )
    .await
}

async fn scheduled_upload(put: StatusCode, corrupt: bool, success: bool) -> Result {
    use axum::body::Bytes;
    use std::sync::Arc;
    let (_app, state) = test_app_with_state().await;
    let dir = tempfile::tempdir()?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let stored = Arc::new(tokio::sync::OnceCell::<Bytes>::new());
    let writer = stored.clone();
    let reader = stored.clone();
    let receiver = axum::Router::new().route(
        "/backup/{filename}",
        axum::routing::put(move |body: Bytes| async move {
            let _ = writer.set(body);
            put
        })
        .get(move || async move {
            if corrupt {
                Bytes::from_static(b"bad")
            } else {
                reader.get().cloned().unwrap_or_default()
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, receiver).await });
    let config = didvan_shared::UpdateBackupScheduleRequest {
        enabled: true,
        interval_hours: 2,
        retention_count: 2,
        local_dir: dir.path().to_string_lossy().to_string(),
        s3_endpoint: format!("http://{addr}"),
        s3_bucket: "backup".into(),
        s3_access_key: None,
        s3_secret_key: None,
    };
    state.db.upsert_backup_schedule(&config, None, None).await?;
    let mut alerts = state.events.subscribe();
    didvan_server::routes::system::spawn_backup_scheduler(
        state.db.clone(),
        state.vault.clone(),
        state.events.clone(),
    );
    let status = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let status = state.db.get_backup_schedule().await?;
            if status.last_run_at.is_some() {
                return Ok::<_, didvan_db::DbError>(status.last_status);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await??;
    server.abort();
    let encrypted = std::fs::read(
        std::fs::read_dir(dir.path())?
            .next()
            .ok_or("missing backup")??
            .path(),
    )?;
    let plain = state.vault.decrypt(std::str::from_utf8(&encrypted)?)?;
    let bundle: Value = serde_json::from_str(&plain)?;
    assert!(bundle["users"].is_array());
    assert_eq!(stored.get().map(Bytes::as_ref), Some(encrypted.as_slice()));
    let event = tokio::time::timeout(Duration::from_secs(2), alerts.recv()).await??;
    assert!(
        matches!(event, didvan_shared::WsServerEvent::Alert(ref alert)
        if matches!(alert.severity,didvan_shared::AlertSeverity::Info) == success)
    );
    if success {
        assert_eq!(status, "ok");
    } else {
        assert!(
            status.starts_with("error:") && status.contains("offsite"),
            "{status}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn failed_upload_does_not_report_backup_success() -> Result {
    scheduled_upload(StatusCode::SERVICE_UNAVAILABLE, false, false).await
}

#[tokio::test]
async fn backup_requires_exact_remote_readback() -> Result {
    scheduled_upload(StatusCode::CREATED, true, false).await?;
    scheduled_upload(StatusCode::CREATED, false, true).await
}

#[tokio::test]
async fn minimal_import_stays_disabled_and_cannot_overwrite_existing_account() -> Result {
    let (app, state) = test_app_with_state().await;
    let (cookie, login) = admin_session(&app).await?;
    let request = |rows: Value| json!({"source_panel":"marzban","payload_json":json!({"users":rows}).to_string()});
    authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "system/migrate",
        request(json!([{"username":"existing","traffic_limit_bytes":150}])),
        StatusCode::OK,
    )
    .await?;
    let users = state.db.list_users().await?;
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].status, "disabled");
    assert_eq!(users[0].owner_admin_id, Some(login.admin.id));
    assert_eq!(users[0].traffic_limit_bytes, 150);
    authed_json(
        &app,
        &cookie,
        &login.csrf_token,
        Method::POST,
        "system/migrate",
        request(json!([{"username":"new","data_limit":10},{"username":"existing","data_limit":0}])),
        StatusCode::CONFLICT,
    )
    .await?;
    let after = state.db.list_users().await?;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, users[0].id);
    assert_eq!(after[0].traffic_limit_bytes, 150);
    Ok(())
}
