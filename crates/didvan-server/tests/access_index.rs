use didvan_db::Database;
use didvan_server::config_gen::{is_user_allowed_on_inbound, matching_users};
use didvan_shared::UpsertInboundRequest;
use uuid::Uuid;

#[tokio::test]
async fn indexed_access_matches_explicit_and_worker_rules() -> Result<(), Box<dyn std::error::Error>>
{
    let db = Database::connect("sqlite::memory:").await?;
    let node = db.ensure_local_node().await?;
    let mut ib = db
        .create_inbound(
            node,
            &UpsertInboundRequest {
                tag: "split".into(),
                port: 18443,
                ..Default::default()
            },
        )
        .await?;
    for name in ["explicit", "disabled", "worker", "other", "unbound"] {
        let u = db
            .create_user(name, None, "active", 0, None, None, 1, name, "none", None)
            .await?;
        if name != "unbound" {
            db.bind_user_inbounds(u.id, &[ib.id], name).await?;
        }
    }
    let users = db.list_users().await?;
    let mut bindings = db.list_all_user_inbound_bindings().await?;
    for b in &mut bindings {
        let user = users
            .iter()
            .find(|u| u.id == b.user_id)
            .ok_or("missing user")?;
        match user.username.as_str() {
            "disabled" => b.enabled = false,
            "worker" | "other" => {
                b.inbound_id = Uuid::new_v4();
                b.worker = user.username == "worker";
            }
            _ => (),
        }
    }
    for allow in [true, false] {
        ib.allow_all_users = allow;
        let expected: Vec<_> = users
            .iter()
            .filter(|u| is_user_allowed_on_inbound(&ib, u.id, &bindings))
            .map(|u| u.id)
            .collect();
        assert_eq!(expected.len(), if allow { 3 } else { 1 });
        let actual: Vec<_> = matching_users(&ib, &users, &bindings)
            .iter()
            .map(|u| u.id)
            .collect();
        assert_eq!(actual, expected);
    }
    ib.allow_all_users = true;
    ib.transport_json = r#"{"type":"xhttp-pair","role":"download"}"#.into();
    assert!(matching_users(&ib, &users, &bindings).is_empty());
    Ok(())
}
