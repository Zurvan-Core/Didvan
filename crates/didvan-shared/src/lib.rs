use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AdminRole {
    ReadOnly,
    Reseller,
    Admin,
    SuperAdmin,
}

impl AdminRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Reseller => "reseller",
            Self::Admin => "admin",
            Self::SuperAdmin => "super_admin",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "read_only" => Some(Self::ReadOnly),
            "reseller" => Some(Self::Reseller),
            "admin" => Some(Self::Admin),
            "super_admin" => Some(Self::SuperAdmin),
            _ => None,
        }
    }

    pub fn can_manage_admins(self) -> bool {
        matches!(self, Self::SuperAdmin)
    }

    pub fn can_mutate_core(self) -> bool {
        matches!(self, Self::Admin | Self::SuperAdmin)
    }

    pub fn can_manage_users(self) -> bool {
        matches!(self, Self::Reseller | Self::Admin | Self::SuperAdmin)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AdminView {
    pub id: Uuid,
    pub username: String,
    pub role: AdminRole,
    pub totp_enabled: bool,
    pub is_active: bool,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AuthStatusResponse {
    pub initialized: bool,
    pub authenticated: bool,
    pub admin: Option<AdminView>,
    pub csrf_token: Option<String>,
    pub panel_path: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SetupRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    pub totp_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApiKeyLoginRequest {
    pub api_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LoginResponse {
    pub admin: AdminView,
    pub csrf_token: String,
    pub requires_totp: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TotpEnrollResponse {
    pub secret_base32: String,
    pub otpauth_uri: String,
    pub recovery_codes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TotpVerifyRequest {
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateAdminRequest {
    pub username: String,
    pub password: String,
    pub role: AdminRole,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AuditLogEntry {
    pub id: i64,
    pub admin_id: Option<Uuid>,
    pub admin_username: Option<String>,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<String>,
    pub ip_address: String,
    pub details_json: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SupervisorState {
    Stopped,
    Starting,
    Running,
    Crashed,
    NotInstalled,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ZurvanHealthInfo {
    pub status: String,
    pub version: String,
    pub uptime_secs: u64,
    pub active_connections: usize,
    pub dynamic_users: usize,
    pub generation: u64,
    #[serde(default)]
    pub online_users: std::collections::BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ZurvanStatusResponse {
    pub supervisor_state: SupervisorState,
    pub binary_path: String,
    pub config_path: String,
    pub api_url: String,
    pub pid: Option<u32>,
    pub restart_count: u64,
    pub last_error: Option<String>,
    pub health: Option<ZurvanHealthInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ZurvanDynamicUser {
    pub id: String,
    pub inbound_tag: String,
    pub credential: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ZurvanTrafficStat {
    pub name: String,
    pub bytes_up: u64,
    pub bytes_down: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ZurvanStatsResponse {
    pub users: Vec<ZurvanTrafficStat>,
    pub inbounds: Vec<ZurvanTrafficStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ZurvanReloadRequest {
    pub config_toml: String,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CliCommandOutput {
    pub success: bool,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RealityCheckRequest {
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ConfigRevisionEntry {
    pub id: i64,
    pub generation: i64,
    pub summary: String,
    pub author_admin_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HostMetricsSnapshot {
    pub timestamp: DateTime<Utc>,
    pub cpu_usage_percent: f32,
    pub cpu_brand: String,
    pub cpu_physical_cores: usize,
    pub cpu_logical_cores: usize,
    pub cpu_freq_mhz: u64,
    pub cpu_arch: String,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub load_one: f64,
    pub load_five: f64,
    pub load_fifteen: f64,
    pub net_rx_bytes_per_sec: u64,
    pub net_tx_bytes_per_sec: u64,
    pub uptime_secs: u64,
    pub open_fds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ZurvanMetricsSnapshot {
    pub timestamp: DateTime<Utc>,
    pub supervisor_state: SupervisorState,
    pub active_connections: usize,
    pub dynamic_users: usize,
    pub generation: u64,
    pub total_bytes_up: u64,
    pub total_bytes_down: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StreamLogEntry {
    pub timestamp: DateTime<Utc>,
    pub level: String,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AlertSeverity {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AlertEvent {
    pub timestamp: DateTime<Utc>,
    pub severity: AlertSeverity,
    pub title: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
#[ts(export)]
pub enum WsServerEvent {
    HostMetrics(HostMetricsSnapshot),
    ZurvanMetrics(ZurvanMetricsSnapshot),
    Log(StreamLogEntry),
    Alert(AlertEvent),
    Heartbeat { timestamp: DateTime<Utc> },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum WsClientCommand {
    Subscribe { topics: Vec<String> },
    Ping,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
}

fn default_share_address_strategy() -> String {
    "panel_host".to_owned()
}

fn default_sub_sort_order() -> i32 {
    1
}

fn default_traffic_reset_strategy() -> String {
    "never".to_owned()
}

fn default_sniff_protocols_json() -> String {
    r#"["http","tls","quic"]"#.to_owned()
}

fn default_empty_object_json() -> String {
    "{}".to_owned()
}

fn default_empty_array_json() -> String {
    "[]".to_owned()
}

const fn default_true_bool() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InboundRecord {
    pub id: Uuid,
    pub node_id: Uuid,
    pub tag: String,
    pub remark: String,
    pub protocol: String,
    pub listen: String,
    pub port: u16,
    pub share_address_strategy: String,
    pub share_host_override: Option<String>,
    pub sub_sort_order: i32,
    pub traffic_limit_bytes: i64,
    pub traffic_used_bytes: i64,
    pub traffic_reset_strategy: String,
    pub expire_at: Option<DateTime<Utc>>,
    pub settings_json: String,
    pub tls_json: String,
    pub transport_json: String,
    pub sniff_enabled: bool,
    pub sniff_override_destination: bool,
    pub sniff_protocols_json: String,
    pub sockopt_json: String,
    pub finalmask_json: String,
    pub fallbacks_json: String,
    pub allow_all_users: bool,
    pub is_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpsertInboundRequest {
    pub tag: String,
    #[serde(default)]
    pub remark: String,
    pub protocol: String,
    pub listen: String,
    pub port: u16,
    #[serde(default = "default_share_address_strategy")]
    pub share_address_strategy: String,
    #[serde(default)]
    pub share_host_override: Option<String>,
    #[serde(default = "default_sub_sort_order")]
    pub sub_sort_order: i32,
    #[serde(default)]
    pub traffic_limit_bytes: i64,
    #[serde(default = "default_traffic_reset_strategy")]
    pub traffic_reset_strategy: String,
    #[serde(default)]
    pub expire_at: Option<DateTime<Utc>>,
    pub settings_json: String,
    pub tls_json: String,
    pub transport_json: String,
    pub sniff_enabled: bool,
    #[serde(default)]
    pub sniff_override_destination: bool,
    #[serde(default = "default_sniff_protocols_json")]
    pub sniff_protocols_json: String,
    #[serde(default = "default_empty_object_json")]
    pub sockopt_json: String,
    #[serde(default = "default_empty_object_json")]
    pub finalmask_json: String,
    #[serde(default = "default_empty_array_json")]
    pub fallbacks_json: String,
    #[serde(default = "default_true_bool")]
    pub allow_all_users: bool,
    pub is_enabled: bool,
}

impl Default for UpsertInboundRequest {
    fn default() -> Self {
        Self {
            tag: String::new(),
            remark: String::new(),
            protocol: "vless".to_owned(),
            listen: "0.0.0.0".to_owned(),
            port: 443,
            share_address_strategy: default_share_address_strategy(),
            share_host_override: None,
            sub_sort_order: default_sub_sort_order(),
            traffic_limit_bytes: 0,
            traffic_reset_strategy: default_traffic_reset_strategy(),
            expire_at: None,
            settings_json: default_empty_object_json(),
            tls_json: default_empty_object_json(),
            transport_json: default_empty_object_json(),
            sniff_enabled: true,
            sniff_override_destination: false,
            sniff_protocols_json: default_sniff_protocols_json(),
            sockopt_json: default_empty_object_json(),
            finalmask_json: default_empty_object_json(),
            fallbacks_json: default_empty_array_json(),
            allow_all_users: true,
            is_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserInboundBinding {
    #[serde(skip)]
    #[ts(skip)]
    pub worker: bool,
    pub user_id: Uuid,
    pub inbound_id: Uuid,
    pub credential_kind: String,
    pub credential_enc: String,
    pub extra_json: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StructuredKeygenResponse {
    pub uuid: Option<String>,
    pub x25519_private: Option<String>,
    pub x25519_public: Option<String>,
    pub wg_private: Option<String>,
    pub wg_public: Option<String>,
    pub reality_short_id: Option<String>,
    pub vless_decryption: Option<String>,
    pub vless_encryption: Option<String>,
    pub vless_xorpub_dec: Option<String>,
    pub vless_xorpub_enc: Option<String>,
    pub ss2022_128_psk: Option<String>,
    pub ss2022_256_psk: Option<String>,
    pub dnstt_private: Option<String>,
    pub dnstt_public: Option<String>,
    pub raw_stdout: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InboundPreviewResponse {
    pub zurvan_toml: String,
    pub sample_share_uri: String,
    pub warnings: Vec<String>,
    pub valid: bool,
    pub validation_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OutboundRecord {
    pub id: Uuid,
    pub node_id: Uuid,
    #[serde(default)]
    pub node_ids: Vec<Uuid>,
    pub tag: String,
    pub protocol: String,
    pub settings_json: String,
    pub is_default: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpsertOutboundRequest {
    pub tag: String,
    pub protocol: String,
    pub settings_json: String,
    pub is_default: bool,
    #[serde(default)]
    pub node_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CertificateView {
    pub id: Uuid,
    pub domain: String,
    pub provider: String,
    pub expires_at: DateTime<Utc>,
    pub auto_renew: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateCertificateRequest {
    pub domain: String,
    pub provider: String,
    pub cert_pem: Option<String>,
    pub key_pem: Option<String>,
    pub auto_renew: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleSetRecord {
    pub id: Uuid,
    pub tag: String,
    pub source_type: String,
    pub source_url: Option<String>,
    pub local_path: String,
    pub format: String,
    pub rule_count: i64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateRuleSetRequest {
    pub tag: String,
    pub source_type: String,
    pub source_url: Option<String>,
    pub format: String,
    pub raw_rules: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RoutingRuleRecord {
    pub id: Uuid,
    pub node_id: Uuid,
    #[serde(default)]
    pub node_ids: Vec<Uuid>,
    pub priority: i32,
    pub name: String,
    pub match_json: String,
    pub outbound_tag: String,
    pub is_enabled: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpsertRoutingRuleRequest {
    pub priority: i32,
    pub name: String,
    pub match_json: String,
    pub outbound_tag: String,
    pub is_enabled: bool,
    #[serde(default)]
    pub node_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DnsServerEntry {
    pub tag: String,
    pub address: String,
    pub detour: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SplitDnsConfig {
    pub servers: Vec<DnsServerEntry>,
    pub fakeip_enabled: bool,
    pub fakeip_inet4_range: String,
    pub fakeip_inet6_range: String,
    pub cache_capacity: u32,
    pub edns_client_subnet: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GeneratedConfigResponse {
    pub config_toml: String,
    pub inbound_count: usize,
    pub outbound_count: usize,
    pub rule_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ConfigRevisionDetail {
    pub id: i64,
    pub generation: i64,
    pub summary: String,
    pub config_toml: String,
    pub author_admin_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ConvertConfigRequest {
    pub source_format: String,
    pub raw_config: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SubscriptionProfile {
    pub id: Uuid,
    pub username: String,
    pub email: Option<String>,
    pub status: String,
    pub traffic_limit_bytes: i64,
    pub traffic_used_bytes: i64,
    pub expire_at: Option<DateTime<Utc>>,
    pub ip_limit: i32,
    pub sub_token: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateSubscriptionRequest {
    pub username: String,
    pub email: Option<String>,
    pub traffic_limit_gb: u64,
    pub expire_days: Option<u32>,
    pub ip_limit: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ShareUriItem {
    pub tag: String,
    pub protocol: String,
    pub uri: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PublicSubPortalData {
    pub username: String,
    pub status: String,
    pub traffic_limit_bytes: i64,
    pub traffic_used_bytes: i64,
    pub expire_at: Option<DateTime<Utc>>,
    pub ip_limit: i32,
    pub reset_strategy: String,
    pub online_nodes: u32,
    pub sub_url: String,
    pub uris: Vec<ShareUriItem>,
    #[serde(default)]
    pub profile_title: String,
    #[serde(default)]
    pub support_url: String,
    #[serde(default)]
    pub profile_web_page_url: String,
    #[serde(default)]
    pub announce: String,
    #[serde(default)]
    pub device_limit: i32,
    #[serde(default)]
    pub registered_devices: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UserRecord {
    pub id: Uuid,
    pub username: String,
    pub email: Option<String>,
    pub status: String,
    pub traffic_limit_bytes: i64,
    pub traffic_used_bytes: i64,
    pub expire_at: Option<DateTime<Utc>>,
    pub on_hold_duration_secs: Option<i64>,
    pub ip_limit: i32,
    pub sub_token: String,
    pub reset_strategy: String,
    pub owner_admin_id: Option<Uuid>,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub active_connections: u32,
    #[serde(default)]
    pub group_ids: Vec<Uuid>,
    #[serde(default)]
    pub note: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateUserRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_pct: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_limit: Option<i64>,
    pub operation_id: Option<Uuid>,
    pub lifetime_seconds: Option<i64>,
    #[serde(default)]
    pub node_ids: Vec<Uuid>,
    pub expire_at: Option<DateTime<Utc>>,
    pub traffic_limit_bytes: Option<u64>,
    pub username: String,
    pub email: Option<String>,
    pub traffic_limit_gb: Option<u64>,
    pub expire_days: Option<u32>,
    pub on_hold_days: Option<u32>,
    pub ip_limit: i32,
    pub reset_strategy: String,
    #[serde(default)]
    pub inbound_ids: Vec<Uuid>,
    #[serde(default)]
    pub group_ids: Vec<Uuid>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateUserRequest {
    pub rate_pct: Option<u16>,
    pub add_raw_bytes: Option<i64>,
    pub expire_at: Option<DateTime<Utc>>,
    pub clear_expiry: Option<bool>,
    pub traffic_limit_bytes: Option<u64>,
    pub email: Option<String>,
    pub status: Option<String>,
    pub traffic_limit_gb: Option<u64>,
    pub expire_days: Option<u32>,
    pub ip_limit: Option<i32>,
    pub reset_strategy: Option<String>,
    pub inbound_ids: Option<Vec<Uuid>>,
    pub group_ids: Option<Vec<Uuid>>,
    pub rotate_token: Option<bool>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TrafficRollupPoint {
    pub bucket_ts: String,
    pub bytes_up: i64,
    pub bytes_down: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActiveConnectionView {
    pub id: u64,
    pub inbound: String,
    pub destination: String,
    pub upload: u64,
    pub download: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SelectorEntry {
    pub group: String,
    pub current: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SwitchSelectorRequest {
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PasskeyCredentialView {
    pub id: Uuid,
    pub credential_id: String,
    pub label: String,
    pub sign_count: i64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreatePasskeyRequest {
    pub credential_id: String,
    pub public_key_b64: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Grant {
    #[serde(default)]
    pub rates: std::collections::BTreeMap<String, u16>,
    #[serde(default)]
    pub raw_limit: Option<i64>,
    pub account: Uuid,
    pub epoch: Uuid,
    pub limit: Option<i64>,
    pub expires: Option<i64>,
    pub inbounds: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentSyncResponse {
    pub previous_lease: Uuid,
    pub lease_id: Uuid,
    pub config_toml: String,
    pub ledger: Uuid,
    pub until: i64,
    pub grants: std::collections::BTreeMap<String, Grant>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FirewallApplyResponse {
    pub applied: bool,
    pub message: String,
    pub rules_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BulkUserActionRequest {
    pub ids: Vec<Uuid>,
    pub action: String,
    #[serde(default)]
    #[ts(optional)]
    pub delta_gb: Option<i64>,
    #[serde(default)]
    #[ts(optional)]
    pub delta_days: Option<i32>,
    #[serde(default)]
    #[ts(optional)]
    pub group_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PlanPresetRecord {
    pub id: Uuid,
    pub name: String,
    pub traffic_limit_gb: i64,
    pub expire_days: i32,
    pub ip_limit: i32,
    pub reset_strategy: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreatePlanPresetRequest {
    pub name: String,
    pub traffic_limit_gb: i64,
    pub expire_days: i32,
    pub ip_limit: i32,
    pub reset_strategy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ResellerQuotaView {
    pub admin_id: Uuid,
    pub max_users: i32,
    pub max_traffic_gb: i64,
    pub credit_balance: f64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpsertResellerQuotaRequest {
    pub admin_id: Uuid,
    pub max_users: i32,
    pub max_traffic_gb: i64,
    pub credit_balance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NotificationChannelView {
    pub id: Uuid,
    pub name: String,
    pub channel_type: String,
    pub events_json: String,
    pub is_enabled: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateNotificationChannelRequest {
    pub name: String,
    pub channel_type: String,
    pub config_json: String,
    pub events_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NodeRecord {
    pub id: Uuid,
    pub name: String,
    pub address: String,
    pub api_port: u16,
    pub is_local: bool,
    pub status: String,
    pub tags_json: String,
    pub country_code: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    #[serde(default)]
    pub active_connections: usize,
    #[serde(default)]
    pub cpu_percent: f32,
    #[serde(default)]
    pub memory_used_bytes: u64,
    #[serde(default)]
    pub traffic_up_bytes: u64,
    #[serde(default)]
    pub traffic_down_bytes: u64,
    #[serde(default)]
    pub allowed_ips: Vec<String>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateNodeRequest {
    pub name: String,
    pub address: String,
    pub api_port: u16,
    pub tags: Vec<String>,
    pub country_code: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    #[serde(default)]
    pub allowed_ips: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentHeartbeatRequest {
    #[serde(default)]
    pub agent_version: Option<String>,
    #[serde(default)]
    pub core_version: Option<String>,
    #[serde(default)]
    pub applied_lease: Option<Uuid>,
    pub node_name: String,
    pub active_connections: usize,
    pub cpu_percent: f32,
    pub memory_used_bytes: u64,
    #[serde(default)]
    pub online_users: std::collections::BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TrafficSummaryResponse {
    pub total_up_bytes: u64,
    pub total_down_bytes: u64,
    pub total_bytes: u64,
    pub online_users: usize,
    pub active_connections: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentTrafficDelta {
    #[serde(default)]
    pub unsettled: i64,
    pub name: String,
    pub bytes_up: u64,
    pub bytes_down: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentTrafficReportRequest {
    pub node_name: String,
    pub snapshot: TrafficSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TrafficSnapshot {
    #[serde(default)]
    pub raw_users: Option<Vec<AgentTrafficDelta>>,
    #[serde(default)]
    pub applied_lease: Option<Uuid>,
    #[serde(default)]
    pub durable: bool,
    pub runtime_id: Uuid,
    #[serde(default)]
    pub users: Vec<AgentTrafficDelta>,
    #[serde(default)]
    pub inbounds: Vec<AgentTrafficDelta>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RouteTraceRequest {
    pub domain: Option<String>,
    pub ip: Option<String>,
    pub protocol: Option<String>,
    #[serde(default)]
    pub node_id: Option<Uuid>,
    #[serde(default)]
    pub inbound: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RouteTraceResponse {
    pub matched_rule_name: Option<String>,
    pub matched_priority: Option<i32>,
    pub outbound_tag: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FirewallBanRecord {
    pub id: Uuid,
    pub ip_address: String,
    pub reason: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateFirewallBanRequest {
    pub ip_address: String,
    pub reason: String,
    pub ttl_minutes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NftablesPreviewResponse {
    pub script: String,
    pub port_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApiKeyView {
    pub id: Uuid,
    pub name: String,
    pub key_prefix: String,
    pub scope: String,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateApiKeyRequest {
    pub name: String,
    pub scope: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateApiKeyResponse {
    pub key: ApiKeyView,
    pub raw_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BackupSnapshotRecord {
    pub id: Uuid,
    pub filename: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub destination: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CreateBackupResponse {
    pub snapshot: BackupSnapshotRecord,
    pub encrypted_payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PanelMigrateRequest {
    pub source_panel: String,
    pub payload_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PanelMigrateResponse {
    pub imported_users: usize,
    pub imported_inbounds: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SystemVersionResponse {
    #[serde(default)]
    #[ts(type = "number")]
    pub panel_uptime_secs: u64,
    pub didvan_version: String,
    pub zurvan_version: String,
    pub rust_edition: String,
    pub target_arch: String,
    pub database_engine: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PanelSettingsView {
    pub listen_host: String,
    pub listen_port: u16,
    pub panel_path: String,
    pub ip_allowlist: String,
    pub https_enabled: bool,
    pub tls_mode: String,
    pub tls_domain: String,
    pub acme_email: String,
    pub acme_challenge: String,
    pub tls_cert_path: String,
    pub tls_key_path: String,
    pub tls_expires_at: Option<DateTime<Utc>>,
    pub secure_cookies: bool,
    pub restart_required: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdatePanelSettingsRequest {
    pub listen_host: String,
    pub listen_port: u16,
    pub panel_path: String,
    pub ip_allowlist: String,
    pub https_enabled: bool,
    pub tls_mode: String,
    pub tls_domain: String,
    pub acme_email: String,
    pub acme_challenge: String,
    pub tls_cert_path: String,
    pub tls_key_path: String,
    pub secure_cookies: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IssueTlsCertRequest {
    pub mode: String,
    pub domain: String,
    pub acme_email: Option<String>,
    pub acme_challenge: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IssueTlsCertResponse {
    pub mode: String,
    pub domain: String,
    pub cert_path: String,
    pub key_path: String,
    pub expires_at: DateTime<Utc>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PanelRestartResponse {
    pub scheduled: bool,
    pub target_url: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BackupScheduleView {
    pub enabled: bool,
    pub interval_hours: i64,
    pub retention_count: i64,
    pub local_dir: String,
    pub s3_endpoint: String,
    pub s3_bucket: String,
    pub has_s3_credentials: bool,
    pub last_run_at: Option<DateTime<Utc>>,
    pub last_status: String,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpdateBackupScheduleRequest {
    pub enabled: bool,
    pub interval_hours: i64,
    pub retention_count: i64,
    pub local_dir: String,
    pub s3_endpoint: String,
    pub s3_bucket: String,
    pub s3_access_key: Option<String>,
    pub s3_secret_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RestoreBackupRequest {
    pub encrypted_payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RestoreBackupResponse {
    pub restored_inbounds: usize,
    pub restored_outbounds: usize,
    pub restored_rules: usize,
    pub restored_users: usize,
    pub restored_nodes: usize,
    pub restored_presets: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct InboundGroupRecord {
    #[serde(default)]
    pub is_disabled: bool,
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub inbound_ids: Vec<Uuid>,
    #[serde(default)]
    pub user_ids: Vec<Uuid>,
    #[serde(default)]
    pub user_count: i64,
    #[serde(default)]
    pub traffic_used_bytes: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpsertInboundGroupRequest {
    pub is_disabled: Option<bool>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub inbound_ids: Vec<Uuid>,
    pub user_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SetGroupUsersRequest {
    #[serde(default)]
    pub user_ids: Vec<Uuid>,
}

impl std::fmt::Debug for AgentSyncResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSyncResponse")
            .field("until", &self.until)
            .finish_non_exhaustive()
    }
}
