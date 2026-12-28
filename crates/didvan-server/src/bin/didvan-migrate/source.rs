use super::{Result, Safe, hash};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[serde(skip)]
    pub digest: String,
    #[serde(skip)]
    pub bootstrap: String,
    #[serde(skip)]
    pub deadlines: BTreeMap<i64, (i64, i64)>,
    pub legacy_subscriptions: Option<LegacySubscriptions>,
    original_sha256: Option<String>,
    source_panel: String,
    schema_version: String,
    engine: String,
    pub admins: Vec<Admin>,
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub groups: Vec<Group>,
    pub users: Vec<User>,
    #[serde(default)]
    pub users_groups_association: Vec<Membership>,
    #[serde(default)]
    pub inbounds: Vec<Inbound>,
    #[serde(default)]
    pub inbounds_groups_association: Vec<Link>,
    #[serde(default)]
    pub hosts: Vec<Host>,
    #[serde(default)]
    pub certificates: Vec<Certificate>,
    #[serde(default)]
    pub client_templates: Vec<Template>,
    #[serde(default)]
    user_usage_logs: Vec<Usage>,
    #[serde(skip)]
    pub grants: Vec<(i64, i64, Uuid)>,
}

macro_rules! record {
    ($name:ident {$($field:ident:$kind:ty),*})=>{
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {$(pub $field:$kind),*}
    }
}
record!(LegacySubscriptions {
    issued_through: DateTime<Utc>,
    key_sha256: String
});
record!(Admin {
    id: i64,
    username: String
});
record!(Node {
    id: i64,
    name: String,
    address: String,
    api_port: u16,
    port: u16
});
record!(Group {
    id: i64,
    name: String,
    is_disabled: bool
});
record!(Membership {
    user_id: i64,
    groups_id: i64
});
record!(Link {
    inbound_id: i64,
    group_id: i64
});
record!(Inbound {
    id: i64,
    node_id: i64,
    tag: String,
    port: u16,
    protocol: String
});
record!(Host {
    id: i64,
    inbound_id: i64,
    priority: i64,
    profile: didvan_db::hosts::Profile
});
record!(Certificate{domain:String,cert_pem:String,key_pem:String,expires_at:DateTime<Utc>});
record!(Usage{user_id:i64,reset_at:DateTime<Utc>});
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub id: Uuid,
    pub name: String,
    pub format: String,
    pub label: String,
    pub interval: u8,
    pub shuffle: bool,
    pub port: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub admin_id: i64,
    pub status: String,
    pub used_traffic: i64,
    pub raw_used: Option<i64>,
    pub data_limit: Value,
    pub expire: Value,
    pub created_at: Option<DateTime<Utc>>,
    pub data_limit_reset_strategy: String,
    pub on_hold_expire_duration: Option<i64>,
    pub sub_revoked_at: Value,
    pub proxy_settings: BTreeMap<String, Vless>,
}
record!(Vless { id: Uuid });

impl User {
    pub fn valid_from(&self, links: &LegacySubscriptions) -> Result<i64> {
        let created = self.created_at.ok_or("link_history")?;
        let revoked: Option<DateTime<Utc>> =
            serde_json::from_value(self.sub_revoked_at.clone()).map_err(|_| "link_history")?;
        let latest = revoked.map_or(created, |r| r.max(created));
        let start = latest.timestamp() + i64::from(latest.timestamp_subsec_nanos() > 0);
        if self.id <= 0 || start > links.issued_through.timestamp() {
            return Err("link_history");
        }
        Ok(start)
    }

    pub fn expiry(&self) -> Result<Option<DateTime<Utc>>> {
        serde_json::from_value(self.expire.clone()).map_err(|_| "expiry")
    }
    pub fn quota(&self) -> Result<i64> {
        if self.data_limit.is_null() {
            Ok(0)
        } else {
            self.data_limit.as_i64().filter(|v| *v >= 0).ok_or("quota")
        }
    }
}

fn label(name: &str) -> bool {
    name.trim() == name
        && !name.is_empty()
        && name.len() <= 256
        && !name.chars().any(char::is_control)
}
fn unique<'a>(iter: impl Iterator<Item = (i64, &'a str)>) -> Result<BTreeSet<i64>> {
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for (id, name) in iter {
        if id <= 0 || !label(name) || !ids.insert(id) || !names.insert(name) {
            return Err("duplicate_or_invalid_identity");
        }
    }
    Ok(ids)
}

impl Input {
    pub fn read(path: &Path, report: &mut Value) -> Result<Self> {
        if !path.is_file() || fs::metadata(path).safe()?.len() > 64 * 1024 * 1024 {
            return Err("limit");
        }
        let bytes = fs::read(path).safe()?;
        let mut data: Self =
            serde_json::from_slice(&bytes).map_err(|_| "unsupported_fields_or_types")?;
        if data.source_panel != "PasarGuard"
            || data.schema_version != "5.6.0"
            || !matches!(
                data.engine.as_str(),
                "SQLite" | "MySQL" | "MariaDB" | "PostgreSQL"
            )
        {
            return Err("source");
        }
        data.digest = hash(&bytes);
        data.bootstrap = env::var("DIDVAN_INIT_USERNAME").map_err(|_| "bootstrap")?;
        if !label(&data.bootstrap) || data.admins.iter().any(|a| a.username == data.bootstrap) {
            return Err("bootstrap");
        }
        if data.users.is_empty() || data.total() > 100_000 {
            return Err("limit");
        }
        if let Some(links) = &data.legacy_subscriptions {
            if links.key_sha256.len() != 64
                || !links
                    .key_sha256
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                || links.issued_through.timestamp() > Utc::now().timestamp() + 1
            {
                return Err("link_history");
            }
            for user in &data.users {
                user.valid_from(links)?;
            }
        }
        data.validate()?;
        if let Some(original) = &data.original_sha256 {
            if original.len() != 64 || !original.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err("source");
            }
            report["original_sha256"] = json!(original);
        }
        report["source_sha256"] = json!(data.digest);
        report["source_engine"] = json!(data.engine);
        report["source_schema"] = json!(data.schema_version);
        report["total"] = json!(data.total());
        report["mapping"] = json!({"admins_disabled":data.admins.len(),"nodes_paused":data.nodes.len(),"groups":data.groups.len(),
          "users":data.users.len(),"legacy_subscriptions":data.legacy_subscriptions.as_ref().map_or(0, |_| data.users.len()),"memberships":data.users_groups_association.len(),"reset_schedules":data.deadlines.len(),
          "inbounds_disabled":data.inbounds.len(),"group_links":data.inbounds_groups_association.len(),
          "credentials":data.grants.len(),"hosts":data.hosts.len(),"templates":data.client_templates.len(),"certificates":data.certificates.len()});
        Ok(data)
    }

    pub fn total(&self) -> usize {
        self.users.len()
            + self.admins.len()
            + self.nodes.len()
            + self.groups.len()
            + self.users_groups_association.len()
            + self.inbounds.len()
            + self.inbounds_groups_association.len()
            + self.hosts.len()
            + self.certificates.len()
            + usize::from(!self.client_templates.is_empty())
            + self.grants.len()
    }

    fn validate(&mut self) -> Result<()> {
        let admins = unique(self.admins.iter().map(|x| (x.id, x.username.as_str())))?;
        let nodes = unique(self.nodes.iter().map(|x| (x.id, x.name.as_str())))?;
        let groups = unique(self.groups.iter().map(|x| (x.id, x.name.as_str())))?;
        let users = unique(self.users.iter().map(|x| (x.id, x.username.as_str())))?;
        let inbounds = unique(self.inbounds.iter().map(|x| (x.id, x.tag.as_str())))?;
        let credentials = self.accounts(&admins, &users)?;
        self.validate_links(&nodes, &groups, &users, &inbounds, &credentials)?;
        self.validate_profiles(&inbounds)
    }

    fn accounts(
        &mut self,
        admins: &BTreeSet<i64>,
        users: &BTreeSet<i64>,
    ) -> Result<BTreeMap<i64, Uuid>> {
        let mut latest = BTreeMap::new();
        for row in &self.user_usage_logs {
            if !users.contains(&row.user_id) {
                return Err("usage_reference");
            }
            let at = latest.entry(row.user_id).or_insert(row.reset_at);
            *at = (*at).max(row.reset_at);
        }
        let mut secrets = BTreeSet::new();
        let mut credentials = BTreeMap::new();
        for u in &self.users {
            let quota = u.quota()?;
            if !admins.contains(&u.admin_id)
                || u.used_traffic < 0
                || u.raw_used.is_some_and(|v| v < 0)
                || (self.legacy_subscriptions.is_none() && !u.sub_revoked_at.is_null())
            {
                return Err("user_review");
            }
            let expire = u.expiry()?;
            match u.status.as_str() {
                "disabled" => {}
                "limited" if quota > 0 && u.used_traffic >= quota => {}
                "expired" if expire.is_some() => {}
                "active" if quota == 0 || u.used_traffic < quota => {}
                "on_hold"
                    if u.on_hold_expire_duration.is_some_and(|n| n > 0) && expire.is_none() => {}
                _ => return Err("status"),
            }
            if !u.proxy_settings.is_empty() {
                let id = u.proxy_settings.get("vless").ok_or("protocol")?.id;
                if u.proxy_settings.len() != 1 || id.is_nil() || !secrets.insert(id) {
                    return Err("credential");
                }
                credentials.insert(u.id, id);
            }
            let days = match u.data_limit_reset_strategy.as_str() {
                "no_reset" => continue,
                "day" => 1,
                "week" => 7,
                "month" => 30,
                "year" => 365,
                _ => return Err("reset"),
            };
            let at = latest
                .get(&u.id)
                .copied()
                .or(u.created_at)
                .ok_or("reset_anchor")?;
            if at.timestamp() <= 0 || u.created_at.is_some_and(|c| at < c) {
                return Err("reset_anchor");
            }
            self.deadlines
                .insert(u.id, (days, at.timestamp() + days * 86400));
        }
        Ok(credentials)
    }

    fn validate_links(
        &mut self,
        nodes: &BTreeSet<i64>,
        groups: &BTreeSet<i64>,
        users: &BTreeSet<i64>,
        inbounds: &BTreeSet<i64>,
        credentials: &BTreeMap<i64, Uuid>,
    ) -> Result<()> {
        if self
            .nodes
            .iter()
            .any(|n| !label(&n.address) || n.port == 0 || n.api_port == 0)
        {
            return Err("node");
        }
        let mut ports = BTreeSet::new();
        for entry in &self.inbounds {
            if !nodes.contains(&entry.node_id)
                || entry.protocol != "vless"
                || entry.port == 0
                || !ports.insert((entry.node_id, entry.port))
            {
                return Err("inbound");
            }
        }
        let mut links = BTreeMap::<i64, BTreeSet<i64>>::new();
        for link in &self.inbounds_groups_association {
            if !groups.contains(&link.group_id)
                || !inbounds.contains(&link.inbound_id)
                || !links
                    .entry(link.group_id)
                    .or_default()
                    .insert(link.inbound_id)
            {
                return Err("group_link");
            }
        }
        let mut members = BTreeSet::new();
        let mut grants = BTreeSet::new();
        for m in &self.users_groups_association {
            if !users.contains(&m.user_id)
                || !groups.contains(&m.groups_id)
                || !members.insert((m.user_id, m.groups_id))
            {
                return Err("membership");
            }
            if let Some(tags) = links.get(&m.groups_id) {
                for tag in tags {
                    if grants.insert((m.user_id, *tag)) {
                        if grants.len() > 100_000 {
                            return Err("limit");
                        }
                        self.grants.push((
                            m.user_id,
                            *tag,
                            *credentials.get(&m.user_id).ok_or("missing_credential")?,
                        ));
                    }
                }
            }
        }
        if credentials.len()
            != self
                .grants
                .iter()
                .map(|g| g.0)
                .collect::<BTreeSet<_>>()
                .len()
        {
            return Err("unbound_credential");
        }
        Ok(())
    }

    fn validate_profiles(&self, inbounds: &BTreeSet<i64>) -> Result<()> {
        let mut host_ids = BTreeSet::new();
        for host in &self.hosts {
            if !inbounds.contains(&host.inbound_id)
                || host.id <= 0
                || !host_ids.insert(host.id)
                || host.profile.node_id.is_some()
                || host.profile.addresses.is_empty()
            {
                return Err("host");
            }
        }
        let mut domains = BTreeSet::new();
        for cert in &self.certificates {
            use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
            let chain = CertificateDer::pem_slice_iter(cert.cert_pem.as_bytes())
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|_| "certificate")?;
            let key = PrivateKeyDer::from_pem_slice(cert.key_pem.as_bytes())
                .map_err(|_| "certificate")?;
            rustls::sign::CertifiedKey::from_der(
                chain,
                key,
                &rustls::crypto::aws_lc_rs::default_provider(),
            )
            .and_then(|pair| pair.keys_match())
            .map_err(|_| "certificate")?;
            if !label(&cert.domain) || !domains.insert(&cert.domain) {
                return Err("certificate");
            }
        }
        let mut templates = BTreeSet::new();
        for template in &self.client_templates {
            if !templates.insert(template.id)
                || !label(&template.name)
                || template.interval == 0
                || !matches!(
                    template.format.as_str(),
                    "raw" | "base64" | "clash" | "singbox" | "zurvan"
                )
            {
                return Err("template");
            }
        }
        Ok(())
    }
}
