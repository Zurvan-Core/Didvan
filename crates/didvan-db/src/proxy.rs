use chrono::{DateTime, Utc};
use didvan_shared::{
    CertificateView, ConfigRevisionDetail, InboundGroupRecord, InboundRecord, OutboundRecord,
    RoutingRuleRecord, RuleSetRecord, SubscriptionProfile, UpsertInboundGroupRequest,
    UpsertInboundRequest, UpsertOutboundRequest, UpsertRoutingRuleRequest,
};
use sqlx::Row;
use uuid::Uuid;

use crate::{Database, DbError, parse_dt, parse_uuid};

impl Database {
    pub async fn ensure_local_node(&self) -> Result<Uuid, DbError> {
        let mut conn = self.pool().acquire().await?;
        if let Some(id) = Self::local_node_id(&mut conn).await? {
            return Ok(id);
        }
        let mut tx = sqlx::Connection::begin_with(&mut *conn, "BEGIN IMMEDIATE").await?;
        let id = Self::ensure_local_node_on(&mut tx).await?;
        tx.commit().await?;
        Ok(id)
    }

    async fn local_node_id(conn: &mut sqlx::SqliteConnection) -> Result<Option<Uuid>, DbError> {
        let id: Option<String> =
            sqlx::query_scalar("SELECT id FROM nodes WHERE is_local = 1 LIMIT 1")
                .fetch_optional(conn)
                .await?;
        id.as_deref().map(parse_uuid).transpose()
    }

    pub(crate) async fn ensure_local_node_on(
        conn: &mut sqlx::SqliteConnection,
    ) -> Result<Uuid, DbError> {
        if let Some(id) = Self::local_node_id(conn).await? {
            return Ok(id);
        }

        let id = Uuid::new_v4();
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO nodes (id, name, address, api_port, is_local, status, tags_json, created_at) \
             VALUES (?1, 'local-primary', '127.0.0.1', 9090, 1, 'online', '[\"primary\"]', ?2)",
        )
        .bind(id.to_string())
        .bind(&now)
        .execute(&mut *conn)
        .await?;

        let direct_id = Uuid::new_v4();
        let block_id = Uuid::new_v4();
        sqlx::query(
            "INSERT OR IGNORE INTO outbounds (id, node_id, tag, protocol, settings_json, is_default, created_at, updated_at) \
             VALUES (?1, ?2, 'direct', 'direct', '{}', 1, ?3, ?3), (?4, ?2, 'block', 'block', '{}', 0, ?3, ?3)",
        )
        .bind(direct_id.to_string())
        .bind(id.to_string())
        .bind(&now)
        .bind(block_id.to_string())
        .execute(&mut *conn)
        .await?;

        Ok(id)
    }

    pub async fn list_inbounds(&self) -> Result<Vec<InboundRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, node_id, tag, remark, protocol, listen, port, \
             share_address_strategy, share_host_override, sub_sort_order, \
             traffic_limit_bytes, traffic_used_bytes, traffic_reset_strategy, expire_at, \
             settings_json, tls_json, transport_json, sniff_enabled, \
             sniff_override_destination, sniff_protocols_json, sockopt_json, \
             finalmask_json, fallbacks_json, allow_all_users, is_enabled, created_at, updated_at \
             FROM inbounds ORDER BY sub_sort_order ASC, created_at ASC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_inbound_row).collect()
    }

    pub async fn get_inbound(&self, id: Uuid) -> Result<Option<InboundRecord>, DbError> {
        let row = sqlx::query(
            "SELECT id, node_id, tag, remark, protocol, listen, port, \
             share_address_strategy, share_host_override, sub_sort_order, \
             traffic_limit_bytes, traffic_used_bytes, traffic_reset_strategy, expire_at, \
             settings_json, tls_json, transport_json, sniff_enabled, \
             sniff_override_destination, sniff_protocols_json, sockopt_json, \
             finalmask_json, fallbacks_json, allow_all_users, is_enabled, created_at, updated_at \
             FROM inbounds WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool())
        .await?;
        row.as_ref().map(parse_inbound_row).transpose()
    }

    pub(crate) async fn record_inbound_traffic_delta(
        conn: &mut sqlx::SqliteConnection,
        tag: &str,
        bytes_up: u64,
        bytes_down: u64,
    ) -> Result<Option<(Uuid, bool, i64, i64)>, DbError> {
        let delta = i64::try_from(bytes_up.saturating_add(bytes_down)).unwrap_or(i64::MAX);
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let res = sqlx::query(
            "UPDATE inbounds SET traffic_used_bytes = traffic_used_bytes + ?1, updated_at = ?2 \
             WHERE tag = ?3",
        )
        .bind(delta)
        .bind(&now_str)
        .bind(tag)
        .execute(&mut *conn)
        .await?;
        if res.rows_affected() == 0 {
            return Ok(None);
        }
        let hour_bucket = now.format("%Y-%m-%dT%H:00:00Z").to_string();
        let day_bucket = now.format("%Y-%m-%d").to_string();
        let up_i = i64::try_from(bytes_up).unwrap_or(i64::MAX);
        let down_i = i64::try_from(bytes_down).unwrap_or(i64::MAX);
        for (res_name, bucket) in [("hourly", &hour_bucket), ("daily", &day_bucket)] {
            sqlx::query(
                "INSERT INTO traffic_rollups (entity_type, entity_id, bucket_ts, resolution, bytes_up, bytes_down) \
                 VALUES ('inbound', ?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(entity_type, entity_id, bucket_ts, resolution) DO UPDATE \
                 SET bytes_up = bytes_up + excluded.bytes_up, bytes_down = bytes_down + excluded.bytes_down",
            )
            .bind(tag)
            .bind(bucket)
            .bind(res_name)
            .bind(up_i)
            .bind(down_i)
            .execute(&mut *conn)
            .await?;
        }
        let row = sqlx::query(
            "SELECT id, is_enabled, traffic_limit_bytes, traffic_used_bytes FROM inbounds WHERE tag = ?1 LIMIT 1",
        )
        .bind(tag)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let id_str: String = row.try_get("id")?;
        let enabled_i: i64 = row.try_get("is_enabled")?;
        let limit: i64 = row.try_get("traffic_limit_bytes")?;
        let used: i64 = row.try_get("traffic_used_bytes")?;
        Ok(Some((parse_uuid(&id_str)?, enabled_i != 0, limit, used)))
    }

    pub async fn set_inbound_enabled(&self, id: Uuid, enabled: bool) -> Result<bool, DbError> {
        let now = Utc::now().to_rfc3339();
        let res = sqlx::query("UPDATE inbounds SET is_enabled = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(i64::from(enabled))
            .bind(&now)
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn has_port_conflict(
        &self,
        port: u16,
        exclude_id: Option<Uuid>,
    ) -> Result<bool, DbError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM inbounds WHERE is_enabled = 1 AND (?2 IS NULL OR id != ?2) \
             AND (port = ?1 OR CASE WHEN json_valid(transport_json) THEN \
             json_type(transport_json, '$.node_pair') = 'object' AND \
             json_extract(transport_json, '$.download_settings.port') = ?1 ELSE 0 END))",
        )
        .bind(i64::from(port))
        .bind(exclude_id.map(|id| id.to_string()))
        .fetch_one(self.pool())
        .await?)
    }

    pub async fn create_inbound(
        &self,
        node_id: Uuid,
        req: &UpsertInboundRequest,
    ) -> Result<InboundRecord, DbError> {
        let mut conn = self.pool().acquire().await?;
        Self::create_inbound_on(&mut conn, node_id, req).await
    }

    pub(crate) async fn create_inbound_on(
        conn: &mut sqlx::SqliteConnection,
        node_id: Uuid,
        req: &UpsertInboundRequest,
    ) -> Result<InboundRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let expire_str = req.expire_at.map(|dt| dt.to_rfc3339());
        let remark = if req.remark.trim().is_empty() {
            req.tag.trim().to_owned()
        } else {
            req.remark.trim().to_owned()
        };
        sqlx::query(
            "INSERT INTO inbounds (id, node_id, tag, remark, protocol, listen, port, \
             share_address_strategy, share_host_override, sub_sort_order, \
             traffic_limit_bytes, traffic_used_bytes, traffic_reset_strategy, expire_at, \
             settings_json, tls_json, transport_json, sniff_enabled, \
             sniff_override_destination, sniff_protocols_json, sockopt_json, \
             finalmask_json, fallbacks_json, allow_all_users, is_enabled, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?25)",
        )
        .bind(id.to_string())
        .bind(node_id.to_string())
        .bind(req.tag.trim())
        .bind(&remark)
        .bind(req.protocol.trim())
        .bind(req.listen.trim())
        .bind(i64::from(req.port))
        .bind(req.share_address_strategy.trim())
        .bind(req.share_host_override.as_deref().map(str::trim).filter(|s| !s.is_empty()))
        .bind(i64::from(req.sub_sort_order))
        .bind(req.traffic_limit_bytes)
        .bind(req.traffic_reset_strategy.trim())
        .bind(expire_str.as_deref())
        .bind(&req.settings_json)
        .bind(&req.tls_json)
        .bind(&req.transport_json)
        .bind(i64::from(req.sniff_enabled))
        .bind(i64::from(req.sniff_override_destination))
        .bind(&req.sniff_protocols_json)
        .bind(&req.sockopt_json)
        .bind(&req.finalmask_json)
        .bind(&req.fallbacks_json)
        .bind(i64::from(req.allow_all_users))
        .bind(i64::from(req.is_enabled))
        .bind(&now_str)
        .execute(&mut *conn)
        .await?;

        Ok(InboundRecord {
            id,
            node_id,
            tag: req.tag.trim().to_owned(),
            remark,
            protocol: req.protocol.trim().to_owned(),
            listen: req.listen.trim().to_owned(),
            port: req.port,
            share_address_strategy: req.share_address_strategy.trim().to_owned(),
            share_host_override: req
                .share_host_override
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
            sub_sort_order: req.sub_sort_order,
            traffic_limit_bytes: req.traffic_limit_bytes,
            traffic_used_bytes: 0,
            traffic_reset_strategy: req.traffic_reset_strategy.trim().to_owned(),
            expire_at: req.expire_at,
            settings_json: req.settings_json.clone(),
            tls_json: req.tls_json.clone(),
            transport_json: req.transport_json.clone(),
            sniff_enabled: req.sniff_enabled,
            sniff_override_destination: req.sniff_override_destination,
            sniff_protocols_json: req.sniff_protocols_json.clone(),
            sockopt_json: req.sockopt_json.clone(),
            finalmask_json: req.finalmask_json.clone(),
            fallbacks_json: req.fallbacks_json.clone(),
            allow_all_users: req.allow_all_users,
            is_enabled: req.is_enabled,
            created_at: now,
            updated_at: now,
        })
    }

    pub async fn update_inbound(
        &self,
        id: Uuid,
        req: &UpsertInboundRequest,
    ) -> Result<bool, DbError> {
        let now = Utc::now().to_rfc3339();
        let expire_str = req.expire_at.map(|dt| dt.to_rfc3339());
        let remark = if req.remark.trim().is_empty() {
            req.tag.trim().to_owned()
        } else {
            req.remark.trim().to_owned()
        };
        let res = sqlx::query(
            "UPDATE inbounds SET tag = ?1, remark = ?2, protocol = ?3, listen = ?4, port = ?5, \
             share_address_strategy = ?6, share_host_override = ?7, sub_sort_order = ?8, \
             traffic_limit_bytes = ?9, traffic_reset_strategy = ?10, expire_at = ?11, \
             settings_json = ?12, tls_json = ?13, transport_json = ?14, sniff_enabled = ?15, \
             sniff_override_destination = ?16, sniff_protocols_json = ?17, sockopt_json = ?18, \
             finalmask_json = ?19, fallbacks_json = ?20, allow_all_users = ?21, is_enabled = ?22, \
             updated_at = ?23 WHERE id = ?24",
        )
        .bind(req.tag.trim())
        .bind(&remark)
        .bind(req.protocol.trim())
        .bind(req.listen.trim())
        .bind(i64::from(req.port))
        .bind(req.share_address_strategy.trim())
        .bind(
            req.share_host_override
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        )
        .bind(i64::from(req.sub_sort_order))
        .bind(req.traffic_limit_bytes)
        .bind(req.traffic_reset_strategy.trim())
        .bind(expire_str.as_deref())
        .bind(&req.settings_json)
        .bind(&req.tls_json)
        .bind(&req.transport_json)
        .bind(i64::from(req.sniff_enabled))
        .bind(i64::from(req.sniff_override_destination))
        .bind(&req.sniff_protocols_json)
        .bind(&req.sockopt_json)
        .bind(&req.finalmask_json)
        .bind(&req.fallbacks_json)
        .bind(i64::from(req.allow_all_users))
        .bind(i64::from(req.is_enabled))
        .bind(&now)
        .bind(id.to_string())
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn delete_inbound(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM inbounds WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_outbounds(&self) -> Result<Vec<OutboundRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, node_id, node_ids_json, tag, protocol, settings_json, is_default, created_at, updated_at \
             FROM outbounds ORDER BY is_default DESC, created_at ASC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_outbound_row).collect()
    }

    pub async fn create_outbound(
        &self,
        node_id: Uuid,
        req: &UpsertOutboundRequest,
    ) -> Result<OutboundRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let node_ids_json = serde_json::to_string(&req.node_ids)
            .map_err(|e| DbError::InvalidData(e.to_string()))?;
        if req.is_default {
            sqlx::query("UPDATE outbounds SET is_default = 0")
                .execute(self.pool())
                .await?;
        }
        sqlx::query(
            "INSERT INTO outbounds (id, node_id, node_ids_json, tag, protocol, settings_json, is_default, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        )
        .bind(id.to_string())
        .bind(node_id.to_string())
        .bind(&node_ids_json)
        .bind(req.tag.trim())
        .bind(req.protocol.trim())
        .bind(&req.settings_json)
        .bind(i64::from(req.is_default))
        .bind(&now_str)
        .execute(self.pool())
        .await?;

        Ok(OutboundRecord {
            id,
            node_id,
            node_ids: req.node_ids.clone(),
            tag: req.tag.trim().to_owned(),
            protocol: req.protocol.trim().to_owned(),
            settings_json: req.settings_json.clone(),
            is_default: req.is_default,
            created_at: now,
            updated_at: now,
        })
    }

    pub async fn update_outbound(
        &self,
        id: Uuid,
        req: &UpsertOutboundRequest,
    ) -> Result<Option<OutboundRecord>, DbError> {
        let existing = sqlx::query(
            "SELECT id, node_id, node_ids_json, tag, protocol, settings_json, is_default, created_at, updated_at \
             FROM outbounds WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool())
        .await?;
        let Some(row) = existing else {
            return Ok(None);
        };
        let current = parse_outbound_row(&row)?;
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let node_ids_json = serde_json::to_string(&req.node_ids)
            .map_err(|e| DbError::InvalidData(e.to_string()))?;
        if req.is_default {
            sqlx::query("UPDATE outbounds SET is_default = 0 WHERE id != ?1")
                .bind(id.to_string())
                .execute(self.pool())
                .await?;
        }
        sqlx::query(
            "UPDATE outbounds \
             SET node_ids_json = ?2, tag = ?3, protocol = ?4, settings_json = ?5, is_default = ?6, updated_at = ?7 \
             WHERE id = ?1",
        )
        .bind(id.to_string())
        .bind(&node_ids_json)
        .bind(req.tag.trim())
        .bind(req.protocol.trim())
        .bind(&req.settings_json)
        .bind(i64::from(req.is_default))
        .bind(&now_str)
        .execute(self.pool())
        .await?;

        Ok(Some(OutboundRecord {
            id,
            node_id: current.node_id,
            node_ids: req.node_ids.clone(),
            tag: req.tag.trim().to_owned(),
            protocol: req.protocol.trim().to_owned(),
            settings_json: req.settings_json.clone(),
            is_default: req.is_default,
            created_at: current.created_at,
            updated_at: now,
        }))
    }

    pub async fn delete_outbound(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM outbounds WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_certificates(&self) -> Result<Vec<CertificateView>, DbError> {
        let rows = sqlx::query(
            "SELECT id, domain, provider, expires_at, auto_renew, created_at \
             FROM certificates ORDER BY created_at DESC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_cert_row).collect()
    }

    pub async fn create_certificate(
        &self,
        domain: &str,
        provider: &str,
        cert_pem_enc: &str,
        key_pem_enc: &str,
        expires_at: DateTime<Utc>,
        auto_renew: bool,
    ) -> Result<CertificateView, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO certificates (id, domain, provider, cert_pem_enc, key_pem_enc, expires_at, auto_renew, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(id.to_string())
        .bind(domain.trim())
        .bind(provider.trim())
        .bind(cert_pem_enc)
        .bind(key_pem_enc)
        .bind(expires_at.to_rfc3339())
        .bind(i64::from(auto_renew))
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(CertificateView {
            id,
            domain: domain.trim().to_owned(),
            provider: provider.trim().to_owned(),
            expires_at,
            auto_renew,
            created_at: now,
        })
    }

    pub async fn delete_certificate(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM certificates WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_rule_sets(&self) -> Result<Vec<RuleSetRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, tag, source_type, source_url, local_path, format, rule_count, updated_at \
             FROM rule_sets ORDER BY tag ASC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_rule_set_row).collect()
    }

    pub async fn create_rule_set(
        &self,
        tag: &str,
        source_type: &str,
        source_url: Option<&str>,
        local_path: &str,
        format: &str,
        rule_count: i64,
    ) -> Result<RuleSetRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO rule_sets (id, tag, source_type, source_url, local_path, format, rule_count, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(id.to_string())
        .bind(tag.trim())
        .bind(source_type.trim())
        .bind(source_url)
        .bind(local_path)
        .bind(format)
        .bind(rule_count)
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(RuleSetRecord {
            id,
            tag: tag.trim().to_owned(),
            source_type: source_type.trim().to_owned(),
            source_url: source_url.map(str::to_owned),
            local_path: local_path.to_owned(),
            format: format.to_owned(),
            rule_count,
            updated_at: now,
        })
    }

    pub async fn delete_rule_set(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM rule_sets WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_routing_rules(&self) -> Result<Vec<RoutingRuleRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, node_id, node_ids_json, priority, name, match_json, outbound_tag, is_enabled, created_at \
             FROM routing_rules ORDER BY priority ASC, created_at ASC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_routing_rule_row).collect()
    }

    pub async fn create_routing_rule(
        &self,
        node_id: Uuid,
        req: &UpsertRoutingRuleRequest,
    ) -> Result<RoutingRuleRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let node_ids_json = serde_json::to_string(&req.node_ids)
            .map_err(|e| DbError::InvalidData(e.to_string()))?;
        sqlx::query(
            "INSERT INTO routing_rules (id, node_id, node_ids_json, priority, name, match_json, outbound_tag, is_enabled, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .bind(id.to_string())
        .bind(node_id.to_string())
        .bind(&node_ids_json)
        .bind(i64::from(req.priority))
        .bind(req.name.trim())
        .bind(&req.match_json)
        .bind(req.outbound_tag.trim())
        .bind(i64::from(req.is_enabled))
        .bind(now.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(RoutingRuleRecord {
            id,
            node_id,
            node_ids: req.node_ids.clone(),
            priority: req.priority,
            name: req.name.trim().to_owned(),
            match_json: req.match_json.clone(),
            outbound_tag: req.outbound_tag.trim().to_owned(),
            is_enabled: req.is_enabled,
            created_at: now,
        })
    }

    pub async fn update_routing_rule(
        &self,
        id: Uuid,
        req: &UpsertRoutingRuleRequest,
    ) -> Result<Option<RoutingRuleRecord>, DbError> {
        let existing = sqlx::query(
            "SELECT id, node_id, node_ids_json, priority, name, match_json, outbound_tag, is_enabled, created_at \
             FROM routing_rules WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool())
        .await?;
        let Some(row) = existing else {
            return Ok(None);
        };
        let current = parse_routing_rule_row(&row)?;
        let node_ids_json = serde_json::to_string(&req.node_ids)
            .map_err(|e| DbError::InvalidData(e.to_string()))?;
        sqlx::query(
            "UPDATE routing_rules \
             SET node_ids_json = ?2, priority = ?3, name = ?4, match_json = ?5, outbound_tag = ?6, is_enabled = ?7 \
             WHERE id = ?1",
        )
        .bind(id.to_string())
        .bind(&node_ids_json)
        .bind(i64::from(req.priority))
        .bind(req.name.trim())
        .bind(&req.match_json)
        .bind(req.outbound_tag.trim())
        .bind(i64::from(req.is_enabled))
        .execute(self.pool())
        .await?;

        Ok(Some(RoutingRuleRecord {
            id,
            node_id: current.node_id,
            node_ids: req.node_ids.clone(),
            priority: req.priority,
            name: req.name.trim().to_owned(),
            match_json: req.match_json.clone(),
            outbound_tag: req.outbound_tag.trim().to_owned(),
            is_enabled: req.is_enabled,
            created_at: current.created_at,
        }))
    }

    pub async fn delete_routing_rule(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM routing_rules WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn get_config_revision(
        &self,
        id: i64,
    ) -> Result<Option<ConfigRevisionDetail>, DbError> {
        let row = sqlx::query(
            "SELECT id, generation, summary, config_toml, author_admin_id, created_at \
             FROM config_revisions WHERE id = ?1",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await?;

        let Some(r) = row else {
            return Ok(None);
        };
        let author_str: Option<String> = r.try_get("author_admin_id")?;
        let created_str: String = r.try_get("created_at")?;
        Ok(Some(ConfigRevisionDetail {
            id: r.try_get("id")?,
            generation: r.try_get("generation")?,
            summary: r.try_get("summary")?,
            config_toml: r.try_get("config_toml")?,
            author_admin_id: author_str.as_deref().map(parse_uuid).transpose()?,
            created_at: parse_dt(&created_str)?,
        }))
    }

    pub async fn list_subscriptions(&self) -> Result<Vec<SubscriptionProfile>, DbError> {
        let rows = sqlx::query(
            "SELECT id, username, email, status, traffic_limit_bytes, traffic_used_bytes, \
             expire_at, ip_limit, sub_token, created_at FROM users ORDER BY created_at DESC",
        )
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(parse_sub_row).collect()
    }

    pub async fn get_subscription_by_token(
        &self,
        token: &str,
    ) -> Result<Option<SubscriptionProfile>, DbError> {
        let row = sqlx::query(
            "SELECT id, username, email, status, traffic_limit_bytes, traffic_used_bytes, \
             expire_at, ip_limit, sub_token, created_at FROM users WHERE sub_token = ?1",
        )
        .bind(token)
        .fetch_optional(self.pool())
        .await?;
        row.map(|r| parse_sub_row(&r)).transpose()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_subscription(
        &self,
        username: &str,
        email: Option<&str>,
        traffic_limit_bytes: i64,
        expire_at: Option<DateTime<Utc>>,
        ip_limit: i32,
        sub_token: &str,
        owner_admin_id: Option<Uuid>,
    ) -> Result<SubscriptionProfile, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        sqlx::query(
            "INSERT INTO users (id, username, email, status, traffic_limit_bytes, traffic_used_bytes, \
             expire_at, ip_limit, sub_token, reset_strategy, owner_admin_id, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 'active', ?4, 0, ?5, ?6, ?7, 'none', ?8, ?9, ?9)",
        )
        .bind(id.to_string())
        .bind(username.trim())
        .bind(email)
        .bind(traffic_limit_bytes)
        .bind(expire_at.map(|dt| dt.to_rfc3339()))
        .bind(i64::from(ip_limit))
        .bind(sub_token)
        .bind(owner_admin_id.map(|u| u.to_string()))
        .bind(&now_str)
        .execute(self.pool())
        .await?;

        Ok(SubscriptionProfile {
            id,
            username: username.trim().to_owned(),
            email: email.map(str::to_owned),
            status: "active".to_owned(),
            traffic_limit_bytes,
            traffic_used_bytes: 0,
            expire_at,
            ip_limit,
            sub_token: sub_token.to_owned(),
            created_at: now,
        })
    }

    pub async fn delete_subscription(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM users WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn list_inbound_groups(&self) -> Result<Vec<InboundGroupRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, name, description, created_at, updated_at, is_disabled              FROM inbound_groups ORDER BY name ASC",
        )
        .fetch_all(self.pool())
        .await?;

        let member_rows = sqlx::query(
            "SELECT group_id, inbound_id FROM inbound_group_members ORDER BY inbound_id ASC",
        )
        .fetch_all(self.pool())
        .await?;

        let user_rows = sqlx::query(
            "SELECT ug.group_id, ug.user_id, u.traffic_used_bytes \
             FROM user_groups ug \
             INNER JOIN users u ON u.id = ug.user_id \
             ORDER BY ug.user_id ASC",
        )
        .fetch_all(self.pool())
        .await?;

        let mut members_by_group: std::collections::HashMap<String, Vec<Uuid>> =
            std::collections::HashMap::new();
        for mr in member_rows {
            let group_id: String = mr.try_get("group_id")?;
            let inbound_id_str: String = mr.try_get("inbound_id")?;
            let inbound_id = parse_uuid(&inbound_id_str)?;
            members_by_group
                .entry(group_id)
                .or_default()
                .push(inbound_id);
        }

        let mut users_by_group: std::collections::HashMap<String, (Vec<Uuid>, i64)> =
            std::collections::HashMap::new();
        for ur in user_rows {
            let group_id: String = ur.try_get("group_id")?;
            let user_id_str: String = ur.try_get("user_id")?;
            let traffic: i64 = ur.try_get("traffic_used_bytes")?;
            let entry = users_by_group
                .entry(group_id)
                .or_insert_with(|| (Vec::new(), 0));
            entry.0.push(parse_uuid(&user_id_str)?);
            entry.1 += traffic;
        }

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let id_str: String = row.try_get("id")?;
            let created_str: String = row.try_get("created_at")?;
            let updated_str: String = row.try_get("updated_at")?;
            let inbound_ids = members_by_group.remove(&id_str).unwrap_or_default();
            let (user_ids, traffic_used_bytes) = users_by_group.remove(&id_str).unwrap_or_default();
            let user_count = i64::try_from(user_ids.len()).unwrap_or(0);
            out.push(InboundGroupRecord {
                id: parse_uuid(&id_str)?,
                name: row.try_get("name")?,
                description: row.try_get("description")?,
                is_disabled: row.try_get("is_disabled")?,
                inbound_ids,
                user_ids,
                user_count,
                traffic_used_bytes,
                created_at: parse_dt(&created_str)?,
                updated_at: parse_dt(&updated_str)?,
            });
        }
        Ok(out)
    }

    pub async fn create_inbound_group(
        &self,
        req: &UpsertInboundGroupRequest,
    ) -> Result<InboundGroupRecord, DbError> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let name = req.name.trim().to_owned();
        let description = req.description.trim().to_owned();

        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "INSERT INTO inbound_groups (id, name, description, created_at, updated_at, is_disabled)              VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
        )
        .bind(id.to_string())
        .bind(&name)
        .bind(&description)
        .bind(&now_str)
        .bind(req.is_disabled.unwrap_or(false))
        .execute(&mut *tx)
        .await?;

        let mut unique_ids = Vec::new();
        for inbound_id in &req.inbound_ids {
            if !unique_ids.contains(inbound_id) {
                unique_ids.push(*inbound_id);
                sqlx::query(
                    "INSERT OR IGNORE INTO inbound_group_members (group_id, inbound_id)                      VALUES (?1, ?2)",
                )
                .bind(id.to_string())
                .bind(inbound_id.to_string())
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;

        Ok(InboundGroupRecord {
            id,
            name,
            description,
            is_disabled: req.is_disabled.unwrap_or(false),
            inbound_ids: unique_ids,
            user_ids: Vec::new(),
            user_count: 0,
            traffic_used_bytes: 0,
            created_at: now,
            updated_at: now,
        })
    }

    pub async fn update_inbound_group(
        &self,
        id: Uuid,
        req: &UpsertInboundGroupRequest,
    ) -> Result<Option<InboundGroupRecord>, DbError> {
        let existing =
            sqlx::query("SELECT created_at, is_disabled FROM inbound_groups WHERE id = ?1")
                .bind(id.to_string())
                .fetch_optional(self.pool())
                .await?;
        let Some(row) = existing else {
            return Ok(None);
        };
        let created_str: String = row.try_get("created_at")?;
        let created_at = parse_dt(&created_str)?;
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let name = req.name.trim().to_owned();
        let description = req.description.trim().to_owned();

        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "UPDATE inbound_groups SET name = ?1, description = ?2, updated_at = ?3, is_disabled = ?5 WHERE id = ?4",
        )
        .bind(&name)
        .bind(&description)
        .bind(&now_str)
        .bind(id.to_string())
        .bind(req.is_disabled.unwrap_or(row.try_get("is_disabled")?))
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM inbound_group_members WHERE group_id = ?1")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;

        let mut unique_ids = Vec::new();
        for inbound_id in &req.inbound_ids {
            if !unique_ids.contains(inbound_id) {
                unique_ids.push(*inbound_id);
                sqlx::query(
                    "INSERT OR IGNORE INTO inbound_group_members (group_id, inbound_id)                      VALUES (?1, ?2)",
                )
                .bind(id.to_string())
                .bind(inbound_id.to_string())
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;

        Ok(Some(InboundGroupRecord {
            id,
            name,
            description,
            is_disabled: req.is_disabled.unwrap_or(row.try_get("is_disabled")?),
            inbound_ids: unique_ids,
            user_ids: Vec::new(),
            user_count: 0,
            traffic_used_bytes: 0,
            created_at,
            updated_at: now,
        }))
    }

    pub async fn delete_inbound_group(&self, id: Uuid) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM inbound_groups WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }
}

fn parse_inbound_row(row: &sqlx::sqlite::SqliteRow) -> Result<InboundRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let node_str: String = row.try_get("node_id")?;
    let port_i: i64 = row.try_get("port")?;
    let sort_i: i64 = row.try_get("sub_sort_order")?;
    let sniff_i: i64 = row.try_get("sniff_enabled")?;
    let sniff_ov_i: i64 = row.try_get("sniff_override_destination")?;
    let allow_all_i: i64 = row.try_get("allow_all_users")?;
    let enabled_i: i64 = row.try_get("is_enabled")?;
    let expire_str: Option<String> = row.try_get("expire_at")?;
    let created_str: String = row.try_get("created_at")?;
    let updated_str: String = row.try_get("updated_at")?;
    let tag: String = row.try_get("tag")?;
    let raw_remark: String = row.try_get("remark")?;
    let remark = if raw_remark.trim().is_empty() {
        tag.clone()
    } else {
        raw_remark
    };

    Ok(InboundRecord {
        id: parse_uuid(&id_str)?,
        node_id: parse_uuid(&node_str)?,
        tag,
        remark,
        protocol: row.try_get("protocol")?,
        listen: row.try_get("listen")?,
        port: u16::try_from(port_i).unwrap_or(443),
        share_address_strategy: row.try_get("share_address_strategy")?,
        share_host_override: row.try_get("share_host_override")?,
        sub_sort_order: i32::try_from(sort_i).unwrap_or(1),
        traffic_limit_bytes: row.try_get("traffic_limit_bytes")?,
        traffic_used_bytes: row.try_get("traffic_used_bytes")?,
        traffic_reset_strategy: row.try_get("traffic_reset_strategy")?,
        expire_at: expire_str.as_deref().map(parse_dt).transpose()?,
        settings_json: row.try_get("settings_json")?,
        tls_json: row.try_get("tls_json")?,
        transport_json: row.try_get("transport_json")?,
        sniff_enabled: sniff_i != 0,
        sniff_override_destination: sniff_ov_i != 0,
        sniff_protocols_json: row.try_get("sniff_protocols_json")?,
        sockopt_json: row.try_get("sockopt_json")?,
        finalmask_json: row.try_get("finalmask_json")?,
        fallbacks_json: row.try_get("fallbacks_json")?,
        allow_all_users: allow_all_i != 0,
        is_enabled: enabled_i != 0,
        created_at: parse_dt(&created_str)?,
        updated_at: parse_dt(&updated_str)?,
    })
}

fn parse_node_ids_json(raw: &str) -> Vec<Uuid> {
    serde_json::from_str::<Vec<Uuid>>(raw).unwrap_or_default()
}

fn parse_outbound_row(row: &sqlx::sqlite::SqliteRow) -> Result<OutboundRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let node_str: String = row.try_get("node_id")?;
    let node_ids_raw: String = row
        .try_get("node_ids_json")
        .unwrap_or_else(|_| "[]".to_owned());
    let default_i: i64 = row.try_get("is_default")?;
    let created_str: String = row.try_get("created_at")?;
    let updated_str: String = row.try_get("updated_at")?;

    Ok(OutboundRecord {
        id: parse_uuid(&id_str)?,
        node_id: parse_uuid(&node_str)?,
        node_ids: parse_node_ids_json(&node_ids_raw),
        tag: row.try_get("tag")?,
        protocol: row.try_get("protocol")?,
        settings_json: row.try_get("settings_json")?,
        is_default: default_i != 0,
        created_at: parse_dt(&created_str)?,
        updated_at: parse_dt(&updated_str)?,
    })
}

fn parse_cert_row(row: &sqlx::sqlite::SqliteRow) -> Result<CertificateView, DbError> {
    let id_str: String = row.try_get("id")?;
    let expires_str: String = row.try_get("expires_at")?;
    let created_str: String = row.try_get("created_at")?;
    let auto_i: i64 = row.try_get("auto_renew")?;

    Ok(CertificateView {
        id: parse_uuid(&id_str)?,
        domain: row.try_get("domain")?,
        provider: row.try_get("provider")?,
        expires_at: parse_dt(&expires_str)?,
        auto_renew: auto_i != 0,
        created_at: parse_dt(&created_str)?,
    })
}

fn parse_rule_set_row(row: &sqlx::sqlite::SqliteRow) -> Result<RuleSetRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let updated_str: String = row.try_get("updated_at")?;

    Ok(RuleSetRecord {
        id: parse_uuid(&id_str)?,
        tag: row.try_get("tag")?,
        source_type: row.try_get("source_type")?,
        source_url: row.try_get("source_url")?,
        local_path: row.try_get("local_path")?,
        format: row.try_get("format")?,
        rule_count: row.try_get("rule_count")?,
        updated_at: parse_dt(&updated_str)?,
    })
}

fn parse_routing_rule_row(row: &sqlx::sqlite::SqliteRow) -> Result<RoutingRuleRecord, DbError> {
    let id_str: String = row.try_get("id")?;
    let node_str: String = row.try_get("node_id")?;
    let node_ids_raw: String = row
        .try_get("node_ids_json")
        .unwrap_or_else(|_| "[]".to_owned());
    let prio_i: i64 = row.try_get("priority")?;
    let enabled_i: i64 = row.try_get("is_enabled")?;
    let created_str: String = row.try_get("created_at")?;

    Ok(RoutingRuleRecord {
        id: parse_uuid(&id_str)?,
        node_id: parse_uuid(&node_str)?,
        node_ids: parse_node_ids_json(&node_ids_raw),
        priority: i32::try_from(prio_i).unwrap_or(100),
        name: row.try_get("name")?,
        match_json: row.try_get("match_json")?,
        outbound_tag: row.try_get("outbound_tag")?,
        is_enabled: enabled_i != 0,
        created_at: parse_dt(&created_str)?,
    })
}

fn parse_sub_row(row: &sqlx::sqlite::SqliteRow) -> Result<SubscriptionProfile, DbError> {
    let id_str: String = row.try_get("id")?;
    let expire_str: Option<String> = row.try_get("expire_at")?;
    let created_str: String = row.try_get("created_at")?;
    let ip_limit_i: i64 = row.try_get("ip_limit")?;

    Ok(SubscriptionProfile {
        id: parse_uuid(&id_str)?,
        username: row.try_get("username")?,
        email: row.try_get("email")?,
        status: row.try_get("status")?,
        traffic_limit_bytes: row.try_get("traffic_limit_bytes")?,
        traffic_used_bytes: row.try_get("traffic_used_bytes")?,
        expire_at: expire_str.as_deref().map(parse_dt).transpose()?,
        ip_limit: i32::try_from(ip_limit_i).unwrap_or(0),
        sub_token: row.try_get("sub_token")?,
        created_at: parse_dt(&created_str)?,
    })
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[tokio::test]
    async fn split_download_port_is_reserved_while_enabled() -> Result<(), DbError> {
        let db = Database::connect("sqlite::memory:").await?;
        let node = db.ensure_local_node().await?;
        let mut req = UpsertInboundRequest {
            tag: "paired".to_owned(),
            transport_json: r#"{"type":"xhttp","node_pair":{},"download_settings":{"port":8443}}"#
                .to_owned(),
            ..Default::default()
        };
        let ib = db.create_inbound(node, &req).await?;
        assert!(db.has_port_conflict(443, None).await?);
        assert!(db.has_port_conflict(8443, None).await?);
        assert!(!db.has_port_conflict(8443, Some(ib.id)).await?);
        req.is_enabled = false;
        db.update_inbound(ib.id, &req).await?;
        assert!(!db.has_port_conflict(8443, None).await?);
        Ok(())
    }
}
