use crate::{Database, DbError, parse_uuid};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Default, serde::Serialize)]
pub struct Rates {
    pub nodes: BTreeMap<Uuid, u16>,
    pub inbounds: BTreeMap<Uuid, u16>,
    pub users: BTreeMap<Uuid, u16>,
    pub limits: BTreeMap<Uuid, i64>,
    pub raw: BTreeMap<Uuid, i64>,
}

impl Rates {
    pub fn resolve(&self, user: Uuid, inbound: Uuid, node: Uuid) -> u16 {
        self.users
            .get(&user)
            .or_else(|| self.inbounds.get(&inbound))
            .or_else(|| self.nodes.get(&node))
            .copied()
            .unwrap_or(100)
    }
}

impl Database {
    pub async fn rates(&self) -> Result<Rates, DbError> {
        let mut rates = Rates::default();
        for (kind, id, rate, cap, used) in
            sqlx::query_as::<_, (i64, String, Option<i64>, Option<i64>, i64)>(
                "SELECT 0,id,rate_pct,NULL,0 FROM nodes WHERE rate_pct IS NOT NULL UNION ALL
             SELECT 1,id,rate_pct,NULL,0 FROM inbounds WHERE rate_pct IS NOT NULL UNION ALL
             SELECT 2,id,rate_pct,raw_limit,raw_used FROM users",
            )
            .fetch_all(self.pool())
            .await?
        {
            let key = parse_uuid(&id)?;
            if kind == 2 {
                rates.raw.insert(key, used);
                if let Some(cap) = cap {
                    rates.limits.insert(key, cap);
                }
            }
            if let Some(value) = rate {
                let map = match kind {
                    0 => &mut rates.nodes,
                    1 => &mut rates.inbounds,
                    _ => &mut rates.users,
                };
                map.insert(
                    key,
                    u16::try_from(value).map_err(|_| DbError::InvalidData("bad rate".into()))?,
                );
            }
        }
        Ok(rates)
    }

    pub async fn set_rate(
        &self,
        kind: &str,
        id: Uuid,
        rate: Option<u16>,
        cap: Option<i64>,
    ) -> Result<(), DbError> {
        let sql = match kind {
            "nodes" => "UPDATE nodes SET rate_pct=?1 WHERE id=?2",
            "inbounds" => "UPDATE inbounds SET rate_pct=?1 WHERE id=?2",
            "users" => "UPDATE users SET rate_pct=?1,raw_limit=?3 WHERE id=?2",
            _ => return Err(DbError::NotFound),
        };
        let mut q = sqlx::query(sql)
            .bind(rate.map(i64::from))
            .bind(id.to_string());
        if kind == "users" {
            q = q.bind(cap);
        }
        if q.execute(self.pool()).await?.rows_affected() != 1 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }
}

#[test]
fn explicit_zero_overrides_both_fallbacks() {
    let mut rates = Rates::default();
    let (u, i, n) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    assert_eq!(rates.resolve(u, i, n), 100);
    rates.nodes.insert(n, 150);
    assert_eq!(rates.resolve(u, i, n), 150);
    rates.inbounds.insert(i, 50);
    assert_eq!(rates.resolve(u, i, n), 50);
    rates.users.insert(u, 0);
    assert_eq!(rates.resolve(u, i, n), 0);
}
