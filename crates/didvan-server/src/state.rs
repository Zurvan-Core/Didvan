use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use didvan_db::{Database, SecretVault};
use didvan_zurvan::ZurvanBridge;
use uuid::Uuid;

use crate::auth::rate_limit::RateLimiter;
use crate::telemetry::EventBus;

type OnlineUsers = Arc<DashMap<String, (Instant, std::collections::BTreeMap<String, usize>)>>;

#[derive(Debug)]
pub struct Lease {
    pub id: Uuid,
    until: i64,
    deadline: Instant,
    users: std::collections::HashMap<Uuid, Vec<String>>,
    profiles: std::collections::HashMap<Uuid, [u8; 32]>,
}

impl Lease {
    pub(crate) fn profile(ib: &didvan_shared::InboundRecord) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(ib.port.to_be_bytes());
        if crate::split_pair::pair(ib).is_some() {
            hash.update(ib.id.as_bytes());
            hash.update(
                ib.share_host_override
                    .as_deref()
                    .unwrap_or_default()
                    .as_bytes(),
            );
        }
        for value in [
            &ib.tag,
            &ib.protocol,
            &ib.listen,
            &ib.settings_json,
            &ib.tls_json,
            &ib.transport_json,
        ] {
            hash.update(value.len().to_be_bytes());
            hash.update(value.as_bytes());
        }
        hash.finalize().into()
    }

    pub fn new(
        doc: &didvan_shared::AgentSyncResponse,
        inbounds: &[didvan_shared::InboundRecord],
        ttl: Duration,
    ) -> Self {
        Self {
            id: doc.lease_id,
            until: doc.until,
            deadline: Instant::now() + ttl,
            users: doc
                .grants
                .values()
                .map(|g| {
                    (
                        g.account,
                        g.inbounds.iter().chain(g.rates.keys()).cloned().collect(),
                    )
                })
                .collect(),
            profiles: inbounds
                .iter()
                .filter(|ib| ib.is_enabled)
                .map(|ib| (ib.id, Self::profile(ib)))
                .collect(),
        }
    }

    pub fn active(&self) -> bool {
        Instant::now() < self.deadline && chrono::Utc::now().timestamp() < self.until
    }

    pub fn matches_inbounds(&self, expected: &[&didvan_shared::InboundRecord]) -> bool {
        self.active()
            && self.profiles.len() == expected.len()
            && expected
                .iter()
                .all(|ib| self.profiles.get(&ib.id) == Some(&Self::profile(ib)))
    }

    pub fn confirms(&self, ib: &didvan_shared::InboundRecord) -> bool {
        self.active() && ib.is_enabled && self.profiles.get(&ib.id) == Some(&Self::profile(ib))
    }

    pub fn permits(&self, user: Uuid, ib: &didvan_shared::InboundRecord) -> bool {
        self.active()
            && ib.is_enabled
            && self
                .users
                .get(&user)
                .is_some_and(|tags| tags.contains(&ib.tag))
            && self.profiles.get(&ib.id) == Some(&Self::profile(ib))
    }
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub(crate) tunnel_installer: Option<crate::assets::TunnelInstaller>,
    pub legacy_links: Option<Arc<crate::routes::legacy::LegacyLinks>>,
    pub started: Instant,
    pub recovery_probe: Arc<std::sync::Mutex<Option<Uuid>>>,
    pub last_exit: Arc<std::sync::Mutex<Option<String>>>,
    pub pending: Arc<DashMap<Uuid, Lease>>,
    pub applied: Arc<DashMap<Uuid, Lease>>,
    pub config_lock: Arc<tokio::sync::Mutex<()>>,
    pub(crate) fetch_writer: Arc<tokio::sync::Mutex<()>>,
    pub db: Database,
    pub vault: Arc<SecretVault>,
    pub zurvan: ZurvanBridge,
    pub events: EventBus,
    pub login_limiter: Arc<RateLimiter>,
    pub panel_path: String,
    pub ip_allowlist: Arc<Vec<IpAddr>>,
    pub secure_cookies: bool,
    pub listen_host: String,
    pub listen_port: u16,
    pub acme_challenges: Arc<DashMap<String, String>>,
    pub passkey_challenges: Arc<DashMap<String, (Option<Uuid>, Instant)>>,
    pub online_users_by_node: OnlineUsers,
}

impl AppState {
    pub fn new(
        db: Database,
        vault: SecretVault,
        zurvan: ZurvanBridge,
        events: EventBus,
        panel_path: String,
        ip_allowlist: Vec<IpAddr>,
        secure_cookies: bool,
    ) -> Self {
        Self {
            legacy_links: None,
            tunnel_installer: None,
            started: Instant::now(),
            last_exit: Arc::default(),
            recovery_probe: Arc::default(),
            pending: Arc::default(),
            applied: Arc::default(),
            config_lock: Arc::default(),
            fetch_writer: Arc::default(),
            db,
            vault: Arc::new(vault),
            zurvan,
            events,
            login_limiter: Arc::new(RateLimiter::new(10, Duration::from_secs(300))),
            panel_path,
            ip_allowlist: Arc::new(ip_allowlist),
            secure_cookies,
            listen_host: "0.0.0.0".to_owned(),
            listen_port: 8443,
            acme_challenges: Arc::new(DashMap::new()),
            passkey_challenges: Arc::new(DashMap::new()),
            online_users_by_node: Arc::new(DashMap::new()),
        }
    }

    pub fn update_node_online_users(
        &self,
        node_name: &str,
        users: std::collections::BTreeMap<String, usize>,
    ) {
        self.online_users_by_node
            .insert(node_name.to_owned(), (Instant::now(), users));
    }

    pub fn online_users_snapshot(&self) -> std::collections::BTreeMap<String, u32> {
        let now = Instant::now();
        let mut merged = std::collections::BTreeMap::new();
        for entry in self.online_users_by_node.iter() {
            let (ts, map) = entry.value();
            if now.duration_since(*ts) <= Duration::from_secs(60) {
                for (uname, count) in map {
                    if *count > 0 {
                        *merged.entry(uname.clone()).or_insert(0_u32) +=
                            u32::try_from(*count).unwrap_or(u32::MAX);
                    }
                }
            }
        }
        merged
    }

    #[must_use]
    pub fn with_listen(mut self, addr: SocketAddr) -> Self {
        self.listen_host = addr.ip().to_string();
        self.listen_port = addr.port();
        self
    }

    pub fn is_ip_allowed(&self, ip: IpAddr) -> bool {
        self.ip_allowlist.is_empty() || self.ip_allowlist.contains(&ip)
    }
}
