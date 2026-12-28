use didvan_db::Database;
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

async fn seed_monthly(db: &Database) -> Result {
    db.create_user(
        "monthly1", None, "limited", 1000, None, None, 1, "dummy", "monthly", None,
    )
    .await?;
    sqlx::query("UPDATE users SET traffic_used_bytes=1000, raw_used=800 WHERE username='monthly1'")
        .execute(db.pool())
        .await?;
    Ok(())
}

async fn state(db: &Database) -> std::result::Result<(String, i64, i64), sqlx::Error> {
    sqlx::query_as("SELECT status,traffic_used_bytes,raw_used FROM users WHERE username='monthly1'")
        .fetch_one(db.pool())
        .await
}

#[tokio::test]
async fn first_tick_without_marker_preserves_exhausted_quota() -> Result {
    for warm in [false, true] {
        let db = Database::connect("sqlite::memory:").await?;
        if warm {
            db.run_scheduled_traffic_resets().await?;
        }
        seed_monthly(&db).await?;
        assert_eq!(db.run_scheduled_traffic_resets().await?, 0);
        assert!(db.get_setting("last_reset_monthly").await?.is_some());
        assert_eq!(state(&db).await?, ("limited".into(), 1000, 800));
    }
    Ok(())
}

#[tokio::test]
async fn marker_failure_rolls_back_and_retry_preserves_new_usage() -> Result {
    let db = Database::connect("sqlite::memory:").await?;
    seed_monthly(&db).await?;
    db.set_setting("last_reset_monthly", "2000-01").await?;
    sqlx::query("CREATE TRIGGER reject_month_marker BEFORE INSERT ON settings WHEN NEW.key='last_reset_monthly' BEGIN SELECT RAISE(ABORT,'simulated marker write failure'); END").execute(db.pool()).await?;
    assert!(db.run_scheduled_traffic_resets().await.is_err());
    assert_eq!(state(&db).await?, ("limited".into(), 1000, 800));
    assert_eq!(
        db.get_setting("last_reset_monthly").await?.as_deref(),
        Some("2000-01")
    );
    sqlx::query("DROP TRIGGER reject_month_marker")
        .execute(db.pool())
        .await?;
    assert_eq!(db.run_scheduled_traffic_resets().await?, 1);
    assert_eq!(state(&db).await?, ("active".into(), 0, 0));
    sqlx::query("UPDATE users SET traffic_used_bytes=37,raw_used=31")
        .execute(db.pool())
        .await?;
    assert_eq!(db.run_scheduled_traffic_resets().await?, 0);
    assert_eq!(state(&db).await?, ("active".into(), 37, 31));
    Ok(())
}

#[tokio::test]
async fn clock_regression_cannot_reopen_quota() -> Result {
    let db = Database::connect("sqlite::memory:").await?;
    seed_monthly(&db).await?;
    db.set_setting("last_reset_monthly", "2099-12").await?;
    assert_eq!(db.run_scheduled_traffic_resets().await?, 0);
    assert_eq!(state(&db).await?, ("limited".into(), 1000, 800));
    assert_eq!(
        db.get_setting("last_reset_monthly").await?.as_deref(),
        Some("2099-12")
    );
    Ok(())
}

#[tokio::test]
async fn failed_inbound_reset_rolls_back_user_and_period_together() -> Result {
    let db = Database::connect("sqlite::memory:").await?;
    seed_monthly(&db).await?;
    db.set_setting("last_reset_monthly", "2000-01").await?;
    let node = db.ensure_local_node().await?;
    db.create_inbound(
        node,
        &didvan_shared::UpsertInboundRequest {
            tag: "monthly".into(),
            traffic_reset_strategy: "monthly".into(),
            ..Default::default()
        },
    )
    .await?;
    sqlx::query("CREATE TRIGGER reject_inbound BEFORE UPDATE OF traffic_used_bytes ON inbounds BEGIN SELECT RAISE(ABORT,'simulated inbound write failure'); END").execute(db.pool()).await?;
    assert!(db.run_scheduled_traffic_resets().await.is_err());
    assert_eq!(state(&db).await?, ("limited".into(), 1000, 800));
    assert_eq!(
        db.get_setting("last_reset_monthly").await?.as_deref(),
        Some("2000-01")
    );
    Ok(())
}

#[tokio::test]
async fn imported_deadline_is_atomic_and_manual_reset_reanchors_it() -> Result {
    let db = Database::connect("sqlite::memory:").await?;
    seed_monthly(&db).await?;
    sqlx::query("UPDATE users SET reset_strategy='none'")
        .execute(db.pool())
        .await?;
    sqlx::query("INSERT INTO imported_resets SELECT id,365,1 FROM users")
        .execute(db.pool())
        .await?;
    let user = db.list_users().await?[0].id;
    sqlx::query("CREATE TRIGGER block_deadline BEFORE UPDATE ON imported_resets BEGIN SELECT RAISE(ABORT,'deadline locked'); END").execute(db.pool()).await?;
    assert!(db.run_scheduled_traffic_resets().await.is_err());
    assert_eq!(state(&db).await?, ("limited".into(), 1000, 800));
    assert!(db.reset_user_traffic(user).await.is_err());
    assert_eq!(state(&db).await?, ("limited".into(), 1000, 800));
    sqlx::query("DROP TRIGGER block_deadline")
        .execute(db.pool())
        .await?;
    let before = chrono::Utc::now().timestamp();
    db.reset_user_traffic(user).await?;
    let next: i64 = sqlx::query_scalar("SELECT next_at FROM imported_resets")
        .fetch_one(db.pool())
        .await?;
    assert!((before + 365 * 86400..=chrono::Utc::now().timestamp() + 365 * 86400).contains(&next));
    sqlx::query("UPDATE users SET traffic_used_bytes=37,raw_used=31")
        .execute(db.pool())
        .await?;
    assert_eq!(db.run_scheduled_traffic_resets().await?, 0);
    assert_eq!(state(&db).await?, ("active".into(), 37, 31));
    sqlx::query("UPDATE users SET reset_strategy='weekly'")
        .execute(db.pool())
        .await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM imported_resets")
            .fetch_one(db.pool())
            .await?,
        0
    );
    Ok(())
}
