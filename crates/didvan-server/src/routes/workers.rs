use std::time::Duration;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use didvan_shared::AdminRole;
use reqwest::{
    Client, RequestBuilder,
    multipart::{Form, Part},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use uuid::Uuid;

use super::proxy::worker_host;
use crate::{auth::AuthContext, error::ApiError, state::AppState};

static WRITE: Mutex<()> = Mutex::const_new(());
const MODULE: &str = include_str!("../../../../worker/ingress.mjs");
type Result<T> = std::result::Result<T, ApiError>;

#[derive(Serialize, Deserialize)]
struct Control {
    account: String,
    zone: String,
    domain: String,
    token: String,
    workers: Vec<Worker>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Worker {
    id: Uuid,
    name: String,
    host: String,
    origin: String,
    path: String,
    status: Status,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Pending,
    Missing,
    Unbound,
    Disabled,
    Enabled,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Connection {
    account: String,
    zone: String,
    token: String,
    authorized: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    host: String,
    origin: String,
    path: String,
    #[serde(default)]
    secret: String,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum Action {
    Check,
    Setup,
    Attach,
    Enable,
    Disable,
}

fn session(auth: &AuthContext) -> Result<()> {
    auth.require_role(AdminRole::SuperAdmin)?;
    if auth.scope.is_some() {
        return Err(ApiError::Forbidden("Sign in as a super admin".into()));
    }
    Ok(())
}

fn invalid(message: &str) -> ApiError {
    ApiError::BadRequest(message.into())
}
fn conflict(message: &str) -> ApiError {
    ApiError::Conflict(message.into())
}
fn malformed() -> ApiError {
    ApiError::Internal("Unexpected Cloudflare response".into())
}
fn control_error() -> ApiError {
    ApiError::Internal("Cannot read Worker settings".into())
}
fn hex(value: &str, n: usize) -> bool {
    value.len() == n && value.bytes().all(|c| c.is_ascii_hexdigit())
}

fn domain_id(id: &str) -> bool {
    hex(id, 32) || hex(id, 40) || Uuid::parse_str(id).is_ok()
}

fn unquote(value: &str) -> &str {
    let v = value.trim();
    for q in ['"', '\''] {
        if let Some(inner) = v.strip_prefix(q).and_then(|s| s.strip_suffix(q)) {
            return inner.trim();
        }
    }
    v
}

fn api_token(raw: &str) -> Result<&str> {
    let mut value = unquote(raw);
    if let Some((header, body)) = value.split_once(':')
        && header.trim().eq_ignore_ascii_case("authorization")
    {
        value = unquote(body);
    }
    if let Some((scheme, body)) = value.split_once(char::is_whitespace)
        && scheme.eq_ignore_ascii_case("bearer")
    {
        value = unquote(body);
    }
    if value.starts_with("cfk_")
        || (value.len() != 40
            && (37..=45).contains(&value.len())
            && value.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(invalid(
            "Global API Key detected. Create a scoped Cloudflare API Token.",
        ));
    }
    if hex(value, 32) {
        return Err(invalid(
            "This looks like an ID. Paste the API Token value shown when you created it.",
        ));
    }
    if !(16..=512).contains(&value.len())
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
    {
        return Err(invalid(
            "Paste the complete Cloudflare API Token without commands or spaces.",
        ));
    }
    Ok(value)
}

fn validate(req: &Create, domain: &str) -> Result<()> {
    if !worker_host(&req.host)
        || !req.host.ends_with(&format!(".{domain}"))
        || !worker_host(&req.origin)
        || req.host == req.origin
    {
        return Err(invalid(
            "Use a new subdomain in this zone and a separate origin hostname",
        ));
    }
    let segment = req.path.strip_prefix('/').unwrap_or_default();
    if !(1..=96).contains(&segment.len())
        || !segment
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(invalid("Use a single path such as /service"));
    }
    if !hex(&req.secret, 64) {
        return Err(invalid(
            "Origin secret must contain 64 hexadecimal characters",
        ));
    }
    Ok(())
}

impl Control {
    async fn load(state: &AppState) -> Result<Option<Self>> {
        state
            .db
            .worker_control(&state.vault)
            .await?
            .map(|s| serde_json::from_str(&s).map_err(|_| control_error()))
            .transpose()
    }
    async fn current(state: &AppState) -> Result<Self> {
        Self::load(state)
            .await?
            .ok_or_else(|| invalid("Connect Cloudflare first"))
    }
    async fn save(&self, state: &AppState) -> Result<()> {
        state
            .db
            .set_worker_control(
                &state.vault,
                &serde_json::to_string(self).map_err(|_| control_error())?,
            )
            .await?;
        Ok(())
    }
    fn view(&self) -> Value {
        json!({"account":self.account,"zone":self.zone,"domain":self.domain,"workers":self.workers,"setup_origin":setup::origin()})
    }
    fn position(&self, id: Uuid) -> Result<usize> {
        self.workers
            .iter()
            .position(|w| w.id == id)
            .ok_or_else(|| ApiError::NotFound("Unknown Worker".into()))
    }
}

struct Cloud<'a> {
    client: Client,
    token: &'a str,
    zone: String,
    base: String,
}

fn header_error(error: &Value) -> ApiError {
    if error["error_chain"]
        .as_array()
        .is_some_and(|chain| chain.iter().any(|e| e["code"] == 6111))
    {
        invalid(
            "Cloudflare 6003 / 6111. Invalid authorization format. Paste the API Token value, not the Global API Key or an ID.",
        )
    } else {
        invalid(
            "Cloudflare 6003. Cloudflare rejected the request headers. Check the API Token format.",
        )
    }
}

async fn send(req: RequestBuilder) -> Result<Value> {
    let res = req.send().await.map_err(|_| {
        ApiError::Internal("Cloudflare unavailable. Check status before retrying".into())
    })?;
    let status = res.status();
    if status == StatusCode::NO_CONTENT {
        return Ok(Value::Null);
    }
    let bytes = res.bytes().await.map_err(|_| {
        invalid(&format!(
            "Cloudflare HTTP {}. Expected a JSON response",
            status.as_u16()
        ))
    })?;
    if status.is_success() && bytes.is_empty() {
        return Ok(Value::Null);
    }
    let doc: Value = serde_json::from_slice(&bytes).map_err(|_| {
        tracing::warn!(
            status = status.as_u16(),
            "Cloudflare returned non-JSON body"
        );
        invalid(&format!(
            "Cloudflare HTTP {}. Expected a JSON response",
            status.as_u16()
        ))
    })?;
    if status.is_success() && doc["success"] == true {
        return Ok(doc.get("result").cloned().unwrap_or(Value::Null));
    }
    let code = doc["errors"][0]["code"].as_i64().unwrap_or_default();
    if code == 6003 {
        return Err(header_error(&doc["errors"][0]));
    }
    let message = format!("Cloudflare HTTP {} (code {code})", status.as_u16());
    Err(match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => invalid(&format!(
            "{message}. Check account, zone and token permissions"
        )),
        StatusCode::TOO_MANY_REQUESTS => ApiError::TooManyRequests(message),
        _ => invalid(&message),
    })
}

impl<'a> Cloud<'a> {
    fn new(account: &str, zone: &str, token: &'a str) -> Result<Self> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| malformed())?;
        let root = "https://api.cloudflare.com/client/v4";
        Ok(Self {
            client,
            token,
            zone: format!("{root}/zones/{zone}"),
            base: format!("{root}/accounts/{account}/workers"),
        })
    }
    async fn get(&self, url: &str) -> Result<Value> {
        send(self.client.get(url).bearer_auth(self.token)).await
    }
    async fn scripts(&self) -> Result<Value> {
        let scripts = self.get(&format!("{}/scripts", self.base)).await?;
        if scripts.is_null() {
            return Ok(json!([]));
        }
        if !scripts.is_array() {
            return Err(malformed());
        }
        Ok(scripts)
    }
    async fn free_dns(&self, host: &str) -> Result<()> {
        let records = self
            .get(&format!("{}/dns_records?name={host}", self.zone))
            .await?;
        let items = if records.is_null() {
            &[][..]
        } else {
            records.as_array().ok_or_else(malformed)?.as_slice()
        };
        if !items.is_empty() {
            return Err(conflict(
                "DNS record already exists. Choose an unused hostname",
            ));
        }
        Ok(())
    }
    async fn domain(&self, w: &Worker) -> Result<Option<String>> {
        let list = self
            .get(&format!("{}/domains?hostname={}", self.base, w.host))
            .await?;
        let entries = if list.is_null() {
            &[][..]
        } else {
            list.as_array().ok_or_else(malformed)?.as_slice()
        };
        for entry in entries {
            if entry["hostname"] == w.host {
                if entry["service"] != w.name || entry["environment"] != "production" {
                    return Err(conflict("Domain belongs to a different Worker"));
                }
                let id = entry["id"]
                    .as_str()
                    .filter(|v| domain_id(v))
                    .ok_or_else(malformed)?;
                return Ok(Some(id.into()));
            }
        }
        Ok(None)
    }
    async fn upload(&self, w: &Worker, enabled: bool, secret: Option<&str>) -> Result<()> {
        let mut metadata = json!({
            "main_module":"ingress.mjs","compatibility_date":"2026-12-17",
            "bindings":[
                {"type":"plain_text","name":"DIDVAN_ID","text":w.id},
                {"type":"plain_text","name":"PUBLIC_HOST","text":w.host},
                {"type":"plain_text","name":"ORIGIN_HOST","text":w.origin},
                {"type":"plain_text","name":"WS_PATH","text":w.path},
                {"type":"plain_text","name":"ENABLED","text":enabled.to_string()}
            ]
        });
        if let Some(value) = secret {
            metadata["bindings"]
                .as_array_mut()
                .ok_or_else(malformed)?
                .push(json!({"type":"secret_text","name":"ORIGIN_TOKEN","text":value}));
        } else {
            metadata["keep_bindings"] = json!(["secret_text"]);
        }
        let form = Form::new()
            .part(
                "metadata",
                Part::text(metadata.to_string())
                    .mime_str("application/json")
                    .map_err(|_| malformed())?,
            )
            .part(
                "ingress.mjs",
                Part::text(MODULE)
                    .file_name("ingress.mjs")
                    .mime_str("application/javascript+module")
                    .map_err(|_| malformed())?,
            );
        send(
            self.client
                .put(format!("{}/scripts/{}", self.base, w.name))
                .bearer_auth(self.token)
                .multipart(form),
        )
        .await?;
        Ok(())
    }
    async fn attach(&self, w: &Worker, zone: &str) -> Result<()> {
        send(
            self.client
                .post(format!("{}/scripts/{}/subdomain", self.base, w.name))
                .bearer_auth(self.token)
                .json(&json!({"enabled":false,"previews_enabled":false})),
        )
        .await?;
        if self.domain(w).await?.is_none() {
            self.free_dns(&w.host).await?;
            send(self.client.put(format!("{}/domains",self.base)).bearer_auth(self.token)
                .json(&json!({"hostname":w.host,"zone_id":zone,"service":w.name,"environment":"production"}))).await?;
        }
        Ok(())
    }
    async fn inspect(&self, w: &Worker) -> Result<Status> {
        let scripts = self.scripts().await?;
        if !scripts
            .as_array()
            .ok_or_else(malformed)?
            .iter()
            .any(|s| s["id"] == w.name)
        {
            return Ok(Status::Missing);
        }
        let settings = self
            .get(&format!("{}/scripts/{}/settings", self.base, w.name))
            .await?;
        let bindings = settings["bindings"].as_array().ok_or_else(malformed)?;
        let value = |name: &str| {
            bindings
                .iter()
                .find(|b| b["name"] == name && b["type"] == "plain_text")
                .and_then(|b| b["text"].as_str())
        };
        if value("DIDVAN_ID") != Some(w.id.to_string().as_str())
            || value("PUBLIC_HOST") != Some(&w.host)
            || value("ORIGIN_HOST") != Some(&w.origin)
            || value("WS_PATH") != Some(&w.path)
        {
            return Err(conflict(
                "Worker bindings changed outside Didvan. No changes made",
            ));
        }
        if self.domain(w).await?.is_none() {
            return Ok(Status::Unbound);
        }
        match value("ENABLED") {
            Some("true") => Ok(Status::Enabled),
            Some("false") => Ok(Status::Disabled),
            _ => Err(malformed()),
        }
    }
    async fn remove(&self, w: &Worker) -> Result<()> {
        let status = self.inspect(w).await?;
        if let Some(domain) = self.domain(w).await? {
            if status == Status::Missing {
                return Err(conflict("Check orphan domain in Cloudflare"));
            }
            send(
                self.client
                    .delete(format!("{}/domains/{domain}", self.base))
                    .bearer_auth(self.token),
            )
            .await?;
        }
        if status != Status::Missing {
            send(
                self.client
                    .delete(format!("{}/scripts/{}", self.base, w.name))
                    .bearer_auth(self.token),
            )
            .await?;
        }
        Ok(())
    }
}

async fn audit(state: &AppState, auth: &AuthContext, action: &str, target: &str) -> Result<()> {
    state
        .db
        .insert_audit_log(
            Some(auth.admin.id),
            Some(&auth.admin.username),
            action,
            "worker",
            Some(target),
            "",
            "{}",
        )
        .await?;
    Ok(())
}

pub(super) async fn list(State(state): State<AppState>, auth: AuthContext) -> Result<Json<Value>> {
    session(&auth)?;
    Ok(Json(
        Control::load(&state)
            .await?
            .map_or(Value::Null, |c| c.view()),
    ))
}

pub(super) async fn connect(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut req): Json<Connection>,
) -> Result<StatusCode> {
    session(&auth)?;
    let _guard = WRITE.lock().await;
    if !req.authorized {
        return Err(invalid("Written Cloudflare authorization is required."));
    }
    req.account = req.account.trim().to_ascii_lowercase();
    req.zone = req.zone.trim().to_ascii_lowercase();
    if !hex(&req.account, 32) || !hex(&req.zone, 32) {
        return Err(invalid(
            "Account ID and Zone ID must each have 32 hexadecimal characters.",
        ));
    }
    req.token = api_token(&req.token)?.to_owned();
    let old = Control::load(&state).await?;
    if old
        .as_ref()
        .is_some_and(|c| !c.workers.is_empty() && (req.account != c.account || req.zone != c.zone))
    {
        return Err(conflict(
            "Remove managed Workers before switching account or zone",
        ));
    }
    let cloud = Cloud::new(&req.account, &req.zone, &req.token)?;
    let zone = cloud.get(&cloud.zone).await?;
    if zone["account"]["id"] != req.account || zone["status"] != "active" {
        return Err(invalid("Select an active zone in this account"));
    }
    let domain = zone["name"]
        .as_str()
        .filter(|s| worker_host(s))
        .ok_or_else(malformed)?
        .to_owned();
    cloud.scripts().await?;
    cloud
        .get(&format!("{}/dns_records?per_page=5", cloud.zone))
        .await?;
    audit(&state, &auth, "worker.connect", &domain).await?;
    Control {
        account: req.account,
        zone: req.zone,
        domain,
        token: req.token,
        workers: old.map(|c| c.workers).unwrap_or_default(),
    }
    .save(&state)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn create(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(mut req): Json<Create>,
) -> Result<StatusCode> {
    session(&auth)?;
    let _guard = WRITE.lock().await;
    let mut c = Control::current(&state).await?;
    if req.secret.is_empty() {
        req.secret = setup::token(&req.origin)?;
    }
    validate(&req, &c.domain)?;
    if c.workers
        .iter()
        .any(|w| w.host == req.host || w.host == req.origin || w.origin == req.host)
    {
        return Err(conflict("Hostname already in use"));
    }
    let cloud = Cloud::new(&c.account, &c.zone, &c.token)?;
    let id = Uuid::new_v4();
    let w = Worker {
        id,
        name: format!("didvan-{}", id.simple()),
        host: req.host,
        origin: req.origin,
        path: req.path,
        status: Status::Pending,
    };
    cloud.free_dns(&w.host).await?;
    if cloud.domain(&w).await?.is_some() {
        return Err(conflict("Worker domain already in use"));
    }
    audit(&state, &auth, "worker.create", &w.host).await?;
    c.workers.push(w.clone());
    c.save(&state).await?;
    cloud.upload(&w, false, Some(&req.secret)).await?;
    cloud.attach(&w, &c.zone).await?;
    let pos = c.position(id)?;
    c.workers[pos].status = Status::Disabled;
    c.save(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn manage(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
    Json(action): Json<Action>,
) -> Result<StatusCode> {
    session(&auth)?;
    let _guard = WRITE.lock().await;
    let mut c = Control::current(&state).await?;
    let pos = c.position(id)?;
    let w = &mut c.workers[pos];
    let cloud = Cloud::new(&c.account, &c.zone, &c.token)?;
    let status = cloud.inspect(w).await?;
    if !matches!(action, Action::Check) {
        audit(
            &state,
            &auth,
            &format!("worker.{}", format!("{action:?}").to_lowercase()),
            &w.host,
        )
        .await?;
    }
    w.status = match action {
        Action::Check => status,
        Action::Setup if status == Status::Disabled => {
            setup::prepare(&state, &auth, &cloud, w).await?;
            status
        }
        Action::Attach if status == Status::Unbound => {
            cloud.attach(w, &c.zone).await?;
            cloud.inspect(w).await?
        }
        Action::Enable if status == Status::Disabled => {
            cloud.upload(w, true, None).await?;
            Status::Enabled
        }
        Action::Disable if status == Status::Enabled => {
            cloud.upload(w, false, None).await?;
            Status::Disabled
        }
        _ => return Err(conflict("Worker state changed. Check status and retry")),
    };
    c.save(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn remove(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    session(&auth)?;
    let _guard = WRITE.lock().await;
    let mut c = Control::current(&state).await?;
    let pos = c.position(id)?;
    let w = &c.workers[pos];
    audit(&state, &auth, "worker.remove", &w.host).await?;
    Cloud::new(&c.account, &c.zone, &c.token)?.remove(w).await?;
    c.workers.remove(pos);
    c.save(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

mod setup;
pub(super) use setup::sync_inbound;

#[cfg(test)]
mod tests;
