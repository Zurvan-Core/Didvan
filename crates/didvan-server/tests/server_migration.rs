use didvan_db::Database;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;
const KEY: &str = "test-key-only-32-characters-or-more-1234567";
fn run(action: &str, source: &Path, target: &Path, confirm: &str, once: bool) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_didvan-migrate"));
    cmd.env_clear()
        .env("DIDVAN_MASTER_KEY", KEY)
        .env("DIDVAN_INIT_USERNAME", "bootstrap")
        .env("DIDVAN_INIT_PASSWORD", "OfflineMigrationTest123!")
        .arg(action)
        .arg("--source")
        .arg(source)
        .arg("--target")
        .arg(target)
        .args(["--batch", "1"]);
    if !confirm.is_empty() {
        cmd.args(["--confirm", confirm]);
    }
    if once {
        cmd.arg("--once");
    }
    let out = cmd.output().unwrap_or_else(|_| unreachable!());
    for bytes in [&out.stdout, &out.stderr] {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains("private-marker") && !text.contains("OfflineMigrationTest123!"));
    }
    let report: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    assert_eq!(
        out.status.success(),
        report.get("error").is_none(),
        "{report}"
    );
    report
}
fn sample() -> Value {
    serde_json::from_str(include_str!("fixtures/pasarguard-normalized.json"))
        .unwrap_or_else(|_| unreachable!())
}
fn token(plan: &Value) -> &str {
    plan["confirmation"].as_str().unwrap_or_default()
}
#[tokio::test]
async fn durable_checkpoint_reopens_on_second_process_and_preserves_ownership() -> Result {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("input.json");
    let target = dir.path().join("new");
    let data = sample();
    std::fs::write(&source, data.to_string())?;
    let plan = run("pasarguard", &source, &target, "", false);
    assert_eq!(plan["status"], "planned", "{plan}");
    assert_eq!(token(&plan).len(), 64);
    assert!(!target.exists());
    assert_eq!(
        run("pasarguard", &source, &target, "invalid", false)["error"],
        "stale"
    );
    let part = run("pasarguard", &source, &target, token(&plan), true);
    assert_eq!(part["status"], "paused", "{part}");
    assert_eq!(part["written"], 1);
    assert!(!target.exists());
    std::fs::write(&source, format!("{data} "))?;
    assert_eq!(
        run("pasarguard", &source, &target, token(&plan), false)["error"],
        "stale"
    );
    std::fs::write(&source, data.to_string())?;
    let done = run("pasarguard", &source, &target, token(&plan), false);
    assert_eq!(done["status"], "verified", "{done}");
    assert_eq!(
        run("pasarguard", &source, &target, token(&plan), false)["status"],
        "verified"
    );
    let db = Database::connect(&format!("sqlite://{}/didvan.db", target.display())).await?;
    db.recover_provisioning(false).await?;
    let access: Vec<(String,String,i64,i64,i64)> = sqlx::query_as("SELECT a.username,u.status,u.traffic_used_bytes,u.raw_used,q.baseline FROM users u JOIN admins a ON a.id=u.owner_admin_id JOIN quota_epochs q ON q.user_id=u.id ORDER BY u.username").fetch_all(db.pool()).await?;
    assert_eq!(
        access,
        vec![
            ("oldowner".into(), "disabled".into(), 700, 700, 700),
            ("oldowner".into(), "limited".into(), 1000, 1000, 1000)
        ]
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM user_groups")
            .fetch_one(db.pool())
            .await?,
        2
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT next_at FROM imported_resets")
            .fetch_one(db.pool())
            .await?,
        chrono::DateTime::parse_from_rfc3339("2027-01-09T00:00:00Z")?.timestamp()
    );
    sqlx::query("UPDATE imported_resets SET next_at=100")
        .execute(db.pool())
        .await?;
    assert_eq!(db.run_scheduled_traffic_resets().await?, 1);
    assert_eq!(db.run_scheduled_traffic_resets().await?, 0);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT traffic_used_bytes FROM users WHERE username='offline'"
        )
        .fetch_one(db.pool())
        .await?,
        700
    );
    db.pool().close().await;
    assert!(
        run("pasarguard", &source, &target, token(&plan), false)
            .get("error")
            .is_some()
    );
    Ok(())
}
#[test]
fn rejects_ambiguous_source_and_unsupported_target() -> Result {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("input.json");
    let target = dir.path().join("new");
    for variant in [
        "duplicate",
        "missing",
        "unknown",
        "imprecise",
        "date",
        "revoked",
    ] {
        let mut data = sample();
        match variant {
            "duplicate" => data["users"][1]["username"] = json!("offline"),
            "missing" => data["users"][0]["admin_id"] = json!(1000),
            "unknown" => data["unknown_table"] = json!([{"token":"private-marker"}]),
            "imprecise" => data["users"][0]["used_traffic"] = json!(-1),
            "date" => data["users"][0]["expire"] = json!("2026-01-01 01:00:00"),
            _ => data["users"][0]["sub_revoked_at"] = json!("2026-12-01T00:00:00Z"),
        }
        std::fs::write(&source, data.to_string())?;
        let plan = run("pasarguard", &source, &target, "", false);
        assert!(plan.get("error").is_some(), "{variant} {plan}");
        assert!(!target.exists());
    }
    assert_eq!(
        run("change-engine", &source, &target, "", false)["error"],
        "unsupported_engine"
    );
    Ok(())
}
#[tokio::test]
async fn coordinated_restore_verifies_ledger_and_detects_tampering() -> Result {
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("controller");
    let backup = dir.path().join("backup");
    let restored = dir.path().join("restored");
    std::fs::create_dir_all(src.join("ledgers"))?;
    let db = Database::connect(&format!("sqlite://{}/didvan.db", src.display())).await?;
    let node = db.ensure_local_node().await?;
    let ledger = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO node_ledgers(node_id,ledger) VALUES(?,?)")
        .bind(node.to_string())
        .bind(&ledger)
        .execute(db.pool())
        .await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(db.pool())
        .await?;
    db.pool().close().await;
    assert!(
        run("snapshot", &src, &backup, "", false)
            .get("error")
            .is_some()
    );
    let file = src.join("ledgers").join(format!("{ledger}.db"));
    std::fs::File::create(&file)?;
    let conn = sqlx::SqlitePool::connect(&format!("sqlite://{}", file.display())).await?;
    sqlx::raw_sql("CREATE TABLE identity(id INTEGER PRIMARY KEY,value TEXT);CREATE TABLE usage(account TEXT,epoch TEXT,tag TEXT,up INTEGER,down INTEGER,pending INTEGER);CREATE TABLE charges(account TEXT,epoch TEXT,up INTEGER,down INTEGER,fraction INTEGER,reserved INTEGER);CREATE TABLE offline(singleton INTEGER,ledger TEXT,until INTEGER);INSERT INTO identity VALUES(2,'00000000-0000-0000-0000-000000000000');").execute(&conn).await?;
    sqlx::query("INSERT INTO identity VALUES(1,?)")
        .bind(&ledger)
        .execute(&conn)
        .await?;
    sqlx::query("INSERT INTO charges VALUES('user','epoch',1,2,0,0)")
        .execute(&conn)
        .await?;
    assert_eq!(
        run("snapshot", &src, &backup, "", false)["error"],
        "counter_mismatch"
    );
    sqlx::query("DELETE FROM charges").execute(&conn).await?;
    conn.close().await;
    let lock = std::fs::File::open(&file)?;
    lock.try_lock()?;
    assert!(
        run("snapshot", &src, &backup, "", false)
            .get("error")
            .is_some()
    );
    drop(lock);
    let (second, second_file) = add_metered_node(&src, &file).await?;
    let snap = run("snapshot", &src, &backup, "", false);
    assert_eq!(snap["status"], "planned", "{snap}");
    assert_eq!(snap["ledgers"], 2);
    assert_eq!(
        run("snapshot", &src, &backup, token(&snap), false)["status"],
        "verified"
    );
    let plan = run("restore", &backup, &restored, "", false);
    assert_eq!(plan["status"], "planned", "{plan}");
    assert_eq!(
        run("restore", &backup, &restored, token(&plan), false)["status"],
        "verified"
    );
    assert_eq!(
        std::fs::read(&file)?,
        std::fs::read(restored.join("ledgers").join(format!("{ledger}.db")))?
    );
    assert_eq!(
        std::fs::read(&second_file)?,
        std::fs::read(restored.join("ledgers").join(format!("{second}.db")))?
    );
    std::fs::write(
        backup.join("ledgers").join(format!("{ledger}.db")),
        b"corrupt",
    )?;
    assert!(
        run("restore", &backup, &dir.path().join("bad"), "", false)
            .get("error")
            .is_some()
    );
    Ok(())
}

#[tokio::test]
async fn vless_profile_templates_and_certificate_survive_without_enabling_the_inbound() -> Result {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("input.json");
    let target = dir.path().join("new");
    let mut data = sample();
    let credential = uuid::Uuid::new_v4().to_string();
    data["users"][0]["proxy_settings"] = json!({"vless":{"id":credential}});
    data["inbounds"] = json!([{"id":11,"node_id":4,"tag":"example","port":443,"protocol":"vless"}]);
    data["inbounds_groups_association"] = json!([{"inbound_id":11,"group_id":1}]);
    data["hosts"] = json!([{"id":1,"inbound_id":11,"priority":1,"profile":{"addresses":["example.invalid"],"remark":"example"}}]);
    data["client_templates"] = json!([{"id":uuid::Uuid::new_v4(),"name":"test","format":"raw","label":"{NAME}","interval":4,"port":443,"shuffle":false}]);
    let cert = rcgen::generate_simple_self_signed(vec!["example.invalid".into()])?;
    let mismatch = rcgen::generate_simple_self_signed(vec!["example.invalid".into()])?;
    data["certificates"] = json!([{"domain":"example.invalid","expires_at":"2030-01-01T00:00:00Z","cert_pem":cert.cert.pem(),"key_pem":mismatch.key_pair.serialize_pem()}]);
    std::fs::write(&source, data.to_string())?;
    assert_eq!(
        run("pasarguard", &source, &target, "", false)["error"],
        "certificate"
    );
    data["certificates"][0]["key_pem"] = json!(cert.key_pair.serialize_pem());
    std::fs::write(&source, data.to_string())?;
    let plan = run("pasarguard", &source, &target, "", false);
    let result = run("pasarguard", &source, &target, token(&plan), false);
    assert_eq!(result["status"], "verified", "{result}");
    assert!(!result.to_string().contains(&credential));
    let db = Database::connect(&format!("sqlite://{}/didvan.db", target.display())).await?;
    let vault = didvan_db::SecretVault::from_passphrase(KEY, b"didvan-vault-v1!")?;
    let (id, encrypted): (String, String) =
        sqlx::query_as("SELECT user_id,credential_enc FROM user_inbounds WHERE direct_access=0")
            .fetch_one(db.pool())
            .await?;
    assert_eq!(id, credential);
    assert_eq!(vault.decrypt(&encrypted)?, credential);
    assert_eq!(db.host_catalog().await?.hosts.len(), 1);
    let key: String = sqlx::query_scalar("SELECT key_pem_enc FROM certificates")
        .fetch_one(db.pool())
        .await?;
    assert_eq!(vault.decrypt(&key)?, cert.key_pair.serialize_pem());
    let ib = db.list_inbounds().await?;
    assert!(!ib[0].is_enabled && !ib[0].allow_all_users);
    assert!(db.get_setting("client_templates").await?.is_some());
    Ok(())
}

#[test]
fn rollback_moves_only_verified_output_and_keeps_source() -> Result {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("input.json");
    let target = dir.path().join("new");
    let quarantine = dir.path().join("quarantine");
    std::fs::write(&source, sample().to_string())?;
    let plan = run("pasarguard", &source, &target, "", false);
    assert_eq!(
        run("pasarguard", &source, &target, token(&plan), false)["status"],
        "verified"
    );
    let revert = run("rollback", &target, &quarantine, "", false);
    assert_eq!(
        run("rollback", &target, &quarantine, token(&revert), false)["status"],
        "rolled_back"
    );
    assert!(quarantine.join("didvan.db").exists() && !target.exists() && source.is_file());
    Ok(())
}

#[tokio::test]
async fn partial_database_cannot_be_used_as_a_controller_or_backed_up() -> Result {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("input.json");
    let target = dir.path().join("new");
    std::fs::write(&source, sample().to_string())?;
    let plan = run("pasarguard", &source, &target, "", false);
    assert_eq!(
        run("pasarguard", &source, &target, token(&plan), true)["status"],
        "paused"
    );
    let work = dir.path().join(".new.partial");
    let db = Database::connect(&format!("sqlite://{}/didvan.db", work.display())).await?;
    assert!(db.recover_provisioning(false).await.is_err());
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(db.pool())
        .await?;
    db.pool().close().await;
    assert_eq!(
        run("snapshot", &work, &dir.path().join("backup"), "", false)["error"],
        "incomplete"
    );
    Ok(())
}

async fn add_metered_node(
    src: &Path,
    file: &Path,
) -> std::result::Result<(String, std::path::PathBuf), Box<dyn std::error::Error>> {
    let second = uuid::Uuid::new_v4().to_string();
    let second_file = src.join("ledgers").join(format!("{second}.db"));
    std::fs::copy(file, &second_file)?;
    let edge = sqlx::SqlitePool::connect(&format!("sqlite://{}", second_file.display())).await?;
    sqlx::query("UPDATE identity SET value=? WHERE id=1")
        .bind(&second)
        .execute(&edge)
        .await?;
    sqlx::raw_sql("INSERT INTO usage VALUES('acct','epoch','tag',7,11,0); INSERT INTO charges VALUES('acct','epoch',14,22,0,0)").execute(&edge).await?;
    edge.close().await;
    let db = Database::connect(&format!("sqlite://{}/didvan.db", src.display())).await?;
    let node_id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO nodes(id,name,address,api_port,created_at) VALUES(?,'other','example.invalid',443,'2026-01-01T00:00:00Z')").bind(&node_id).execute(db.pool()).await?;
    sqlx::query("INSERT INTO node_ledgers(node_id,ledger) VALUES(?,?)")
        .bind(&node_id)
        .bind(&second)
        .execute(db.pool())
        .await?;
    sqlx::query("INSERT INTO traffic_watermarks VALUES(?1,'user','acct/epoch',14,22),(?1,'raw','acct/epoch',7,11)").bind(&second).execute(db.pool()).await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(db.pool())
        .await?;
    db.pool().close().await;
    Ok((second, second_file))
}

#[tokio::test]
async fn imported_links_require_snapshot_and_revocations_and_die_on_rotation() -> Result {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("input.json");
    let target = dir.path().join("new");
    let mut data = sample();
    data["legacy_subscriptions"] = json!({
        "issued_through":"2026-03-01T00:00:00Z",
        "key_sha256":"a".repeat(64)
    });
    let plan = |data: &Value| -> std::io::Result<Value> {
        std::fs::write(&source, data.to_string())?;
        Ok(run("pasarguard", &source, &target, "", false))
    };
    assert_eq!(plan(&data)?["error"], "link_history");
    data["users"][0]["created_at"] = json!("2026-01-01T00:00:00Z");
    data["users"][0]["sub_revoked_at"] = json!("2026-04-01T00:00:00Z");
    assert_eq!(plan(&data)?["error"], "link_history");
    data["users"][0]["sub_revoked_at"] = json!("2026-01-01T00:00:00.001Z");
    let reviewed = plan(&data)?;
    assert_eq!(reviewed["mapping"]["legacy_subscriptions"], 2, "{reviewed}");
    let done = run("pasarguard", &source, &target, token(&reviewed), false);
    assert_eq!(done["status"], "verified", "{done}");
    let db = Database::connect(&format!("sqlite://{}", target.join("didvan.db").display())).await?;
    let times: (i64, i64) = sqlx::query_as(
        "SELECT valid_from,valid_through FROM legacy_subscriptions WHERE source_id=1",
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!(times, (1_767_225_601, 1_772_323_200));
    sqlx::query("UPDATE users SET sub_token='replacement' WHERE username='offline'")
        .execute(db.pool())
        .await?;
    let remaining: Vec<i64> =
        sqlx::query_scalar("SELECT source_id FROM legacy_subscriptions WHERE revoked_at IS NULL")
            .fetch_all(db.pool())
            .await?;
    assert_eq!(remaining, vec![2]);
    Ok(())
}

#[tokio::test]
async fn independent_backup_checks_live_databases_and_restores_only_after_review() -> Result {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let source = root.join("source");
    let store = root.join("store");
    let target = root.join("clean");
    std::fs::create_dir(&store)?;
    let key = root.join("key");
    let secret = "independent-recovery-password-1234567890";
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    std::io::Write::write_all(&mut tmp, secret.as_bytes())?;
    tmp.persist(&key)?;
    let (_live_db, second) = backup_fixture(root, &source).await?;
    let config = root.join("backup.json");
    std::fs::write(
        &config,
        json!({"source":source,"store":store,"restore_root":root.join("restores"),"keep":2})
            .to_string(),
    )?;
    let call = |binary: &str,
                args: &[&str]|
     -> std::result::Result<Value, Box<dyn std::error::Error>> {
        let out = Command::new(binary)
            .env_clear()
            .env("DIDVAN_MASTER_KEY", KEY)
            .env("DIDVAN_RECOVERY_KEY_FILE", &key)
            .args(args)
            .output()?;
        for bytes in [&out.stdout, &out.stderr] {
            let text = String::from_utf8_lossy(bytes);
            assert!(
                !text.contains("private-marker") && !text.contains(secret) && !text.contains(KEY)
            );
        }
        let doc: Value = serde_json::from_slice(&out.stdout)?;
        assert_eq!(out.status.success(), doc.get("error").is_none(), "{doc}");
        Ok(doc)
    };
    let backup = Path::new(env!("CARGO_BIN_EXE_didvan-backup"));
    let create = || {
        call(
            backup.to_str().unwrap_or_default(),
            &["create", "--config", config.to_str().unwrap_or_default()],
        )
    };
    let orphan = source.join("ledgers/orphan.db");
    std::fs::write(&orphan, b"orphan")?;
    assert_eq!(create()?["error"], "extra_ledger");
    std::fs::remove_file(orphan)?;
    let result = create()?;
    assert_eq!(result["ledgers"], 2, "{result}");
    let archive = store.join(result["file"].as_str().ok_or("missing archive")?);
    let bytes = std::fs::read(&archive)?;
    assert!(!String::from_utf8_lossy(&bytes).contains("private-marker"));
    let restore = |confirmation: &str| {
        let mut args = vec![
            "restore",
            "--source",
            archive.to_str().unwrap_or_default(),
            "--target",
            target.to_str().unwrap_or_default(),
        ];
        if !confirmation.is_empty() {
            args.extend(["--confirm", confirmation]);
        }
        call(env!("CARGO_BIN_EXE_didvan-migrate"), &args)
    };
    std::fs::write(&key, "wrong-independent-recovery-password-123456")?;
    assert!(restore("")?.get("error").is_some());
    std::fs::write(&key, secret)?;
    std::fs::write(&archive, &bytes[..bytes.len() - 1])?;
    assert!(restore("")?.get("error").is_some());
    std::fs::write(&archive, &bytes)?;
    let report = restore("")?;
    assert_eq!(report["locked"], 2, "{report}");
    assert!(!target.exists());
    assert_eq!(restore("bad")?["error"], "stale");
    assert_eq!(restore(token(&report))?["status"], "verified");
    assert!(restore(token(&report))?.get("error").is_some());
    verify_recovered_accounts(&target).await?;
    let changed = sqlx::SqlitePool::connect(&format!("sqlite://{}", second.display())).await?;
    sqlx::query("UPDATE charges SET up=up+1")
        .execute(&changed)
        .await?;
    assert_eq!(create()?["error"], "counter_mismatch");
    assert_eq!(std::fs::read(&archive)?, bytes);
    Ok(())
}

async fn backup_fixture(
    root: &Path,
    source: &Path,
) -> std::result::Result<(Database, std::path::PathBuf), Box<dyn std::error::Error>> {
    let input = root.join("input.json");
    std::fs::write(&input, sample().to_string())?;
    let plan = run("pasarguard", &input, source, "", false);
    assert_eq!(
        run("pasarguard", &input, source, token(&plan), false)["status"],
        "verified"
    );
    std::fs::create_dir(source.join("ledgers"))?;
    let db = Database::connect(&format!("sqlite://{}/didvan.db", source.display())).await?;
    let local = db.ensure_local_node().await?;
    let ledger = uuid::Uuid::new_v4().to_string();
    let file = source.join("ledgers").join(format!("{ledger}.db"));
    std::fs::File::create(&file)?;
    let edge = sqlx::SqlitePool::connect(&format!("sqlite://{}", file.display())).await?;
    sqlx::raw_sql("CREATE TABLE identity(id INTEGER PRIMARY KEY,value TEXT);CREATE TABLE usage(account TEXT,epoch TEXT,tag TEXT,up INTEGER,down INTEGER,pending INTEGER);CREATE TABLE charges(account TEXT,epoch TEXT,up INTEGER,down INTEGER,fraction INTEGER,reserved INTEGER);CREATE TABLE offline(singleton INTEGER,ledger TEXT,until INTEGER);INSERT INTO identity VALUES(2,'00000000-0000-0000-0000-000000000000');").execute(&edge).await?;
    sqlx::query("INSERT INTO identity VALUES(1,?)")
        .bind(&ledger)
        .execute(&edge)
        .await?;
    edge.close().await;
    sqlx::query("INSERT INTO node_ledgers(node_id,ledger) VALUES(?,?)")
        .bind(local.to_string())
        .bind(&ledger)
        .execute(db.pool())
        .await?;
    let (_, second) = add_metered_node(source, &file).await?;
    db.set_setting("test", "private-marker").await?;
    Ok((db, second))
}

async fn verify_recovered_accounts(target: &Path) -> Result {
    let restored = Database::connect(&format!("sqlite://{}/didvan.db", target.display())).await?;
    assert_eq!(
        restored.get_setting("test").await?.as_deref(),
        Some("private-marker")
    );
    let row: (i64, i64, String) = sqlx::query_as(
        "SELECT traffic_used_bytes,traffic_limit_bytes,status FROM users WHERE username='offline'",
    )
    .fetch_one(restored.pool())
    .await?;
    assert_eq!(row, (700, 1000, "disabled".to_owned()));
    assert_eq!(
        std::fs::read_dir(target.join("ledgers"))?
            .filter_map(std::result::Result::ok)
            .filter(|e| e.path().extension().is_some_and(|s| s == "db"))
            .count(),
        2
    );
    Ok(())
}
