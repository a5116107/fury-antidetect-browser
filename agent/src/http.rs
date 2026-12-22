// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! The local automation API.
//!
//! Every competitor ships one on a fixed loopback port — AdsPower :50325,
//! Dolphin :3001, Octo :58888 — because it is what makes the product
//! scriptable from any language that can make an HTTP request. A Unix socket
//! speaking newline-delimited JSON is fine for the shell that ships beside it
//! and useless to a customer's Python.
//!
//! # Why this is dangerous, and what stops it
//!
//! `ipc.rs` says plainly why the shell uses a socket: on a machine where a
//! browser runs arbitrary sites' JavaScript all day, `127.0.0.1` is reachable
//! from a page. A profile visiting a hostile site could `fetch()` this port and
//! read the organisation's proxy list. Opening it without answering that would
//! undo the reason the socket was chosen.
//!
//! Four things answer it, and each is load-bearing:
//!
//! 1. **A bearer token**, generated on first run into a 0600 file. A page
//!    cannot read that file, so it cannot form an authorised request.
//! 2. **Any request carrying `Origin` is refused.** A browser attaches that
//!    header to every cross-origin `fetch` and `XMLHttpRequest`; a script does
//!    not. This is what actually keeps pages out, token or no token, and it
//!    holds even if a token leaks into a page's reach.
//! 3. **`Host` must be loopback.** Otherwise a name that resolves to 127.0.0.1
//!    lets a page treat this as same-origin — DNS rebinding, which defeats (2)
//!    by removing the cross-origin-ness.
//! 4. **Bound to 127.0.0.1**, so nothing off the machine can reach it at all.
//!
//! Off unless switched on. A port that exists because it shipped enabled is a
//! port on the machines of everyone who never wanted it.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
mod workspace;
mod compatibility;
pub(crate) use workspace::ApiAccess;

const MAX_API_CONNECTIONS: usize = 32;
const API_REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct ApiListenerStatus {
    pub state: String,
    pub error: Option<String>,
}

impl Default for ApiListenerStatus {
    fn default() -> Self {
        Self { state: "disabled".into(), error: None }
    }
}

pub fn settings_from_environment() -> crate::store::LocalApiSettings {
    std::env::var("FURY_API_PORT")
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .filter(|port| *port > 0)
        .map(|port| crate::store::LocalApiSettings { enabled: true, port, ..Default::default() })
        .unwrap_or_default()
}

// Freeze the authority of existing wildcard tokens. New capabilities require
// explicit scopes rather than silently enlarging an old credential.
const LEGACY_API_SCOPES: &[&str] = &[
    "status:read", "personas:read", "profiles:read", "profiles:write",
    "profiles:start", "profiles:stop", "proxies:read", "proxies:write",
    "proxies:import", "proxies:check", "proxies:rotate",
    "proxies:credentials:read", "tasks:read", "tasks:cancel", "health:read",
];
const DEVICE_API_SCOPES: &[&str] = &["devices:read", "devices:start", "devices:stop"];

pub fn validate_api_scopes(scopes: &[String]) -> anyhow::Result<()> {
    anyhow::ensure!(!scopes.is_empty() && scopes.len() <= LEGACY_API_SCOPES.len() + DEVICE_API_SCOPES.len() + workspace::SCOPES.len() + compatibility::SCOPES.len(), "api.scopesInvalid");
    let mut seen = std::collections::HashSet::new();
    for scope in scopes {
        anyhow::ensure!((LEGACY_API_SCOPES.contains(&scope.as_str()) || DEVICE_API_SCOPES.contains(&scope.as_str()) || workspace::SCOPES.contains(&scope.as_str()) || compatibility::SCOPES.contains(&scope.as_str()))
            && seen.insert(scope), "api.scopeInvalid");
    }
    Ok(())
}

pub fn new_api_token() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn api_token_hash(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

pub fn resource_etag(value: &serde_json::Value) -> String {
    use hmac::{Hmac, Mac};
    use rand::RngCore;
    // Keep full-resource conflict detection without publishing a password
    // guessing oracle. A restart rotates the validator epoch: clients refresh
    // before writing, rather than applying a snapshot from an earlier agent.
    static KEY: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    let key = KEY.get_or_init(|| {
        let mut key = [0; 32];
        rand::rngs::OsRng.fill_bytes(&mut key);
        key
    });
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).expect("HMAC accepts a 32-byte key");
    mac.update(b"fury-api-resource-etag-v1\0");
    mac.update(&serde_json::to_vec(value).expect("JSON values serialize"));
    let tag: String = mac.finalize().into_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    format!("\"{tag}\"")
}

fn sha256_hex(value: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(value)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn legacy_token() -> anyhow::Result<Option<String>> {
    match std::fs::read_to_string(token_path()) {
        Ok(value) => {
            let value = value.trim().to_owned();
            Ok((!value.is_empty()).then_some(value))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn rotate_legacy_token() -> anyhow::Result<String> {
    use std::io::Write;
    let path = token_path();
    let token = new_api_token();
    let staged = path.with_file_name(format!("api-token-next-{}", uuid::Uuid::now_v7()));
    {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&staged)?;
        file.write_all(token.as_bytes())?;
        file.sync_all()?;
    }
    if let Err(error) = fury_platform::perms::owner_only_file(&staged) {
        let _ = std::fs::remove_file(&staged);
        return Err(error.into());
    }
    if let Err(error) = std::fs::rename(&staged, &path) {
        let _ = std::fs::remove_file(&staged);
        return Err(error.into());
    }
    Ok(token)
}

pub fn revoke_legacy_token() -> anyhow::Result<bool> {
    match std::fs::remove_file(token_path()) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Where the token lives. Mode 0600, beside the database.
pub fn token_path() -> std::path::PathBuf {
    crate::paths::data_dir().join("api-token")
}

/// The token, created on first use.
pub fn token() -> anyhow::Result<String> {
    if let Some(existing) = legacy_token()? {
        return Ok(existing);
    }
    let path = token_path();
    let token = new_api_token();
    std::fs::write(&path, &token)?;
    // The whole authorisation story, in one file — so it is restricted to this
    // user explicitly rather than left to inherit whatever the directory had.
    fury_platform::perms::owner_only_file(&path)?;
    Ok(token)
}

pub async fn serve(
    agent: Arc<crate::ipc::Agent>,
    settings: tokio::sync::watch::Receiver<crate::store::LocalApiSettings>,
) -> anyhow::Result<()> {
    let connections = Arc::new(Semaphore::new(MAX_API_CONNECTIONS));
    tokio::try_join!(serve_listener(agent.clone(),settings.clone(),connections.clone(),false),serve_listener(agent,settings,connections,true))?;
    Ok(())
}

async fn serve_listener(
    agent: Arc<crate::ipc::Agent>,
    mut settings: tokio::sync::watch::Receiver<crate::store::LocalApiSettings>,
    connections: Arc<Semaphore>,
    compatibility: bool,
) -> anyhow::Result<()> {
    loop {
        let config = settings.borrow().clone();
        let (enabled, port) = if compatibility {
            (config.compatibility_enabled, config.compatibility_port)
        } else {
            (config.enabled, config.port)
        };
        if !enabled {
            set_listener_status(&agent, compatibility, ApiListenerStatus::default());
            if settings.changed().await.is_err() {
                return Ok(());
            }
            continue;
        }

        let listener = match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => listener,
            Err(error) => {
                tracing::warn!(port, compatibility, error = %error, "local API could not bind its loopback port");
                set_listener_status(
                    &agent,
                    compatibility,
                    ApiListenerStatus {
                        state: "error".into(),
                        error: Some("bind_failed".into()),
                    },
                );
                if settings.changed().await.is_err() {
                    return Ok(());
                }
                continue;
            }
        };
        tracing::info!(port, compatibility, "local automation API listening");
        set_listener_status(
            &agent,
            compatibility,
            ApiListenerStatus {
                state: "listening".into(),
                error: None,
            },
        );

        loop {
            tokio::select! {
                changed = settings.changed() => {
                    if changed.is_err() {
                        return Ok(());
                    }
                    break;
                }
                accepted = listener.accept() => {
                    let (mut stream, _) = match accepted {
                        Ok(accepted) => accepted,
                        Err(error) => {
                            tracing::warn!(error = %error, "local API accept failed");
                            set_listener_status(&agent,compatibility,ApiListenerStatus {
                                state: "error".into(),
                                error: Some("listener_failed".into()),
                            });
                            break;
                        }
                    };
                    let Some(permit) = acquire_connection(&mut stream, &connections).await? else {
                        continue;
                    };
                    let agent = Arc::clone(&agent);
                    tokio::spawn(async move {
                        let _permit = permit;
                        if let Err(error) = handle_for_listener(stream, agent, compatibility).await {
                            tracing::debug!(error = %error, "api connection ended");
                        }
                    });
                }
            }
        }
    }
}

fn set_listener_status(agent: &crate::ipc::Agent, compatibility: bool, status: ApiListenerStatus) {
    if compatibility {
        agent.set_compatibility_api_status(status)
    } else {
        agent.set_local_api_status(status)
    }
}

pub async fn test_connection(
    agent: &crate::ipc::Agent,
    token: &str,
    compatibility: bool,
) -> anyhow::Result<serde_json::Value> {
    anyhow::ensure!(
        token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()),
        "api.tokenInvalid"
    );
    let settings = agent.local_api_settings();
    let (enabled, port, status, path) = if compatibility {
        (
            settings.compatibility_enabled,
            settings.compatibility_port,
            agent.compatibility_api_status(),
            "/status",
        )
    } else {
        (
            settings.enabled,
            settings.port,
            agent.local_api_status(),
            "/v1/status",
        )
    };
    anyhow::ensure!(
        enabled && status.state == "listening",
        "api.listenerNotReady"
    );
    let start = std::time::Instant::now();
    let response = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()?
        .get(format!("http://127.0.0.1:{port}{path}"))
        .bearer_auth(token)
        .send()
        .await?;
    let http_status = response.status().as_u16();
    anyhow::ensure!(
        response.content_length().is_some_and(|n| n <= 65536),
        "api.connectionInvalid"
    );
    let data: serde_json::Value = response.json().await?;
    Ok(
        serde_json::json!({"connected":http_status==200 && if compatibility {data["code"]==0}else{data["ok"]==true},
        "status":http_status,"elapsed_ms":start.elapsed().as_millis()}),
    )
}
async fn acquire_connection(
    stream: &mut TcpStream,
    connections: &Arc<Semaphore>,
) -> anyhow::Result<Option<tokio::sync::OwnedSemaphorePermit>> {
    match Arc::clone(connections).try_acquire_owned() {
        Ok(permit) => Ok(Some(permit)),
        Err(_) => {
            let request_id = uuid::Uuid::now_v7().to_string();
            let _ = respond_problem(stream, 503, "busy", &request_id, "").await;
            Ok(None)
        }
    }
}

struct Request {
    method: String,
    path: String,
    query: String,
    body: String,
    content_type: Option<String>,
    origin: Option<String>,
    host: Option<String>,
    auth: Option<String>,
    if_match: Option<String>,
    idempotency_key: Option<String>,
}

#[derive(Debug, Clone)]
enum ApiAction {
    Workspace(workspace::Resource),
    Compatibility(compatibility::Resource),
    Identity,
    DevicesList,
    DeviceStart(String),
    DeviceStop(String),
    TasksList,
    TaskCancel(String),
    ProfileHealth(String),
    Status,
    PersonasList,
    ProfilesList,
    ProfileGet(String),
    ProfileCreate,
    ProfilePatch(String),
    ProfileDelete(String),
    ProfileStart(String),
    ProfileStop(String),
    LegacyProfileStart,
    LegacyProfileStop,
    ProxiesList,
    ProxyGet(String),
    ProxyCreate,
    ProxyPatch(String),
    ProxyDelete(String),
    ProxyCredentials(String),
    ProxyImportPreview,
    ProxyImportCommit,
    ProxyCheck(String),
    ProxyRotate(String),
}

struct ApiEndpoint {
    action: ApiAction,
    scope: &'static str,
    requires_idempotency: bool,
    requires_if_match: bool,
}

fn endpoint(action: ApiAction, scope: &'static str, method: &str) -> ApiEndpoint {
    let requires_if_match = matches!(
        &action,
        ApiAction::DeviceStart(_) | ApiAction::DeviceStop(_) | ApiAction::ProfilePatch(_) | ApiAction::ProfileDelete(_)
            | ApiAction::ProxyPatch(_) | ApiAction::ProxyDelete(_) | ApiAction::Compatibility(compatibility::Resource::Update)
    );
    let requires_idempotency = method == "POST" && !matches!(&action, ApiAction::ProxyImportPreview);
    ApiEndpoint {
        action,
        scope,
        requires_idempotency,
        requires_if_match,
    }
}

fn valid_path_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn resolve_endpoint(method: &str, path: &str) -> Option<ApiEndpoint> {
    if let Some(resource) = workspace::resolve(method,path) {
        return Some(endpoint(ApiAction::Workspace(resource), "workspace", method));
    }
    let exact = match (method, path) {
        ("GET", "/v1/identity") => Some(endpoint(ApiAction::Identity, "status:read", method)),
        ("GET", "/v1/devices") => Some(endpoint(ApiAction::DevicesList, "devices:read", method)),
        ("GET", "/v1/tasks") => Some(endpoint(ApiAction::TasksList, "tasks:read", method)),
        ("GET", "/v1/status") => Some(endpoint(ApiAction::Status, "status:read", method)),
        ("GET", "/v1/personas") => Some(endpoint(ApiAction::PersonasList, "personas:read", method)),
        ("GET", "/v1/profiles") => Some(endpoint(ApiAction::ProfilesList, "profiles:read", method)),
        ("POST", "/v1/profiles") => Some(endpoint(ApiAction::ProfileCreate, "profiles:write", method)),
        ("GET", "/v1/proxies") => Some(endpoint(ApiAction::ProxiesList, "proxies:read", method)),
        ("POST", "/v1/proxies") => Some(endpoint(ApiAction::ProxyCreate, "proxies:write", method)),
        ("POST", "/v1/profiles/start") => Some(endpoint(ApiAction::LegacyProfileStart, "profiles:start", method)),
        ("POST", "/v1/profiles/stop") => Some(endpoint(ApiAction::LegacyProfileStop, "profiles:stop", method)),
        ("POST", "/v1/proxies/import/preview") => Some(endpoint(ApiAction::ProxyImportPreview, "proxies:import", method)),
        ("POST", "/v1/proxies/import/commit") => Some(endpoint(ApiAction::ProxyImportCommit, "proxies:import", method)),
        _ => None,
    };
    if exact.is_some() {
        return exact;
    }

    let parts: Vec<_> = path.strip_prefix("/v1/")?.split('/').collect();
    match parts.as_slice() {
        ["devices", id, "start"] if valid_path_id(id) && method == "POST" => {
            Some(endpoint(ApiAction::DeviceStart((*id).into()), "devices:start", method))
        }
        ["devices", id, "stop"] if valid_path_id(id) && method == "POST" => {
            Some(endpoint(ApiAction::DeviceStop((*id).into()), "devices:stop", method))
        }
        ["tasks", id, "cancel"] if valid_path_id(id) && method == "POST" => {
            Some(endpoint(ApiAction::TaskCancel((*id).into()), "tasks:cancel", method))
        }
        ["profiles", id, "health"] if valid_path_id(id) && method == "GET" => {
            Some(endpoint(ApiAction::ProfileHealth((*id).into()), "health:read", method))
        }
        ["profiles", id] if valid_path_id(id) => match method {
            "GET" => Some(endpoint(ApiAction::ProfileGet((*id).into()), "profiles:read", method)),
            "PATCH" => Some(endpoint(ApiAction::ProfilePatch((*id).into()), "profiles:write", method)),
            "DELETE" => Some(endpoint(ApiAction::ProfileDelete((*id).into()), "profiles:write", method)),
            _ => None,
        },
        ["profiles", id, "start"] if valid_path_id(id) && method == "POST" => {
            Some(endpoint(ApiAction::ProfileStart((*id).into()), "profiles:start", method))
        }
        ["profiles", id, "stop"] if valid_path_id(id) && method == "POST" => {
            Some(endpoint(ApiAction::ProfileStop((*id).into()), "profiles:stop", method))
        }
        ["proxies", id] if valid_path_id(id) => match method {
            "GET" => Some(endpoint(ApiAction::ProxyGet((*id).into()), "proxies:read", method)),
            "PATCH" => Some(endpoint(ApiAction::ProxyPatch((*id).into()), "proxies:write", method)),
            "DELETE" => Some(endpoint(ApiAction::ProxyDelete((*id).into()), "proxies:write", method)),
            _ => None,
        },
        ["proxies", id, "credentials"] if valid_path_id(id) && method == "GET" => {
            Some(endpoint(ApiAction::ProxyCredentials((*id).into()), "proxies:credentials:read", method))
        }
        ["proxies", id, "check"] if valid_path_id(id) && method == "POST" => {
            Some(endpoint(ApiAction::ProxyCheck((*id).into()), "proxies:check", method))
        }
        ["proxies", id, "rotate"] if valid_path_id(id) && method == "POST" => {
            Some(endpoint(ApiAction::ProxyRotate((*id).into()), "proxies:rotate", method))
        }
        _ => None,
    }
}

#[derive(Debug, Clone)]
struct ApiListQuery {
    limit: usize,
    cursor: Option<ListCursor>,
    sort: String,
    order: String,
    filters: BTreeMap<String, String>,
    filter_hash: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ListCursor {
    collection: String,
    sort: String,
    order: String,
    filter_hash: String,
    value: String,
    id: String,
}

fn parse_list_query(raw: &str, collection: &str) -> anyhow::Result<ApiListQuery> {
    let mut values = BTreeMap::new();
    for (key, value) in form_urlencoded::parse(raw.as_bytes()) {
        anyhow::ensure!(values.insert(key.into_owned(), value.into_owned()).is_none(), "api.queryInvalid");
    }

    let limit = values.remove("limit").map(|value| value.parse::<usize>()).transpose()
        .map_err(|_| anyhow::anyhow!("api.queryInvalid"))?.unwrap_or(50);
    anyhow::ensure!((1..=200).contains(&limit), "api.queryInvalid");
    let sort = values.remove("sort").unwrap_or_else(|| "id".into());
    let order = values.remove("order").unwrap_or_else(|| "asc".into());
    let cursor_raw = values.remove("cursor").filter(|value| !value.is_empty());
    let allowed_sort: &[&str] = match collection {
        "profiles" => &["id", "name", "status"],
        "proxies" => &["id", "name", "kind", "country"],
        "personas" | "tasks" => &["id", "name"],
        "devices" => &["id", "name", "state"],
        _ => &[],
    };
    anyhow::ensure!(allowed_sort.contains(&sort.as_str()) && ["asc", "desc"].contains(&order.as_str()), "api.queryInvalid");

    let mut filters = BTreeMap::new();
    for (key, value) in values {
        match key.as_str() {
            "project_id" | "status" if collection == "profiles" => { filters.insert(key, value); }
            "state" if collection == "devices" => { filters.insert(key, value); }
            "kind" | "country" if collection == "proxies" => { filters.insert(key, value); }
            "search" if matches!(collection, "profiles" | "proxies" | "personas" | "tasks" | "devices") => { filters.insert(key, value); }
            _ => anyhow::bail!("api.queryInvalid"),
        }
    }
    anyhow::ensure!(filters.values().all(|value| value.len() <= 256), "api.queryInvalid");
    let filter_hash = sha256_hex(serde_json::to_string(&filters)?.as_bytes());
    let cursor = cursor_raw.map(|raw| {
        use base64::Engine;
        anyhow::ensure!(raw.len() <= 1024, "api.cursorInvalid");
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(raw.as_bytes()).map_err(|_| anyhow::anyhow!("api.cursorInvalid"))?;
        let cursor: ListCursor = serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("api.cursorInvalid"))?;
        anyhow::ensure!(cursor.collection == collection && cursor.sort == sort && cursor.order == order
            && cursor.filter_hash == filter_hash && valid_path_id(&cursor.id), "api.cursorInvalid");
        Ok(cursor)
    }).transpose()?;

    Ok(ApiListQuery { limit, cursor, sort, order, filters, filter_hash })
}

fn list_sort_value(item: &serde_json::Value, collection: &str, sort: &str) -> String {
    let key = match (collection, sort) {
        (_, "id") => "id",
        (_, "name") => "name",
        ("profiles", "status") => "status",
        ("devices", "state") => "state",
        ("proxies", "kind") => "kind",
        ("proxies", "country") => "last_country",
        _ => "id",
    };
    item.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_owned()
}

fn list_sort_key(item: &serde_json::Value, collection: &str, sort: &str) -> String {
    list_sort_value(item, collection, sort).to_lowercase()
}

fn list_id(item: &serde_json::Value) -> &str {
    item.get("id").and_then(serde_json::Value::as_str).unwrap_or_default()
}

fn list_matches(item: &serde_json::Value, collection: &str, filters: &BTreeMap<String, String>) -> bool {
    for (key, expected) in filters {
        let expected_lower = expected.to_lowercase();
        match key.as_str() {
            "project_id" if collection == "profiles" => {
                if item.get(key).and_then(serde_json::Value::as_str).unwrap_or_default() != expected.as_str() { return false; }
            }
            "status" if collection == "profiles" => {
                if item.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_lowercase() != expected_lower { return false; }
            }
            "state" if collection == "devices" => {
                if item.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_lowercase() != expected_lower { return false; }
            }
            "kind" if collection == "proxies" => {
                if item.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_lowercase() != expected_lower { return false; }
            }
            "country" if collection == "proxies" => {
                if item.get("last_country").and_then(serde_json::Value::as_str).unwrap_or_default().to_lowercase() != expected_lower { return false; }
            }
            "search" => {
                let fields: &[&str] = match collection {
                    "profiles" => &["id", "name", "notes", "status"],
                    "proxies" => &["id", "name", "host"],
                    _ => &["id", "name"],
                };
                if !fields.iter().any(|field| item.get(*field).and_then(serde_json::Value::as_str)
                    .is_some_and(|value| value.to_lowercase().contains(&expected_lower))) { return false; }
            }
            _ => return false,
        }
    }
    true
}

fn page_list(
    value: serde_json::Value,
    collection: &str,
    query: &ApiListQuery,
) -> anyhow::Result<(Vec<serde_json::Value>, serde_json::Value)> {
    let mut rows = value.as_array().cloned().ok_or_else(|| anyhow::anyhow!("api.invalidListResponse"))?;
    rows.retain(|item| list_matches(item, collection, &query.filters));
    rows.sort_by(|left, right| {
        let ordering = (list_sort_key(left, collection, &query.sort), list_id(left))
            .cmp(&(list_sort_key(right, collection, &query.sort), list_id(right)));
        if query.order == "desc" { ordering.reverse() } else { ordering }
    });
    if let Some(cursor) = &query.cursor {
        rows.retain(|item| {
            let ordering = (list_sort_key(item, collection, &query.sort), list_id(item))
                .cmp(&(cursor.value.to_lowercase(), cursor.id.as_str()));
            if query.order == "desc" { ordering.is_lt() } else { ordering.is_gt() }
        });
    }

    let has_more = rows.len() > query.limit;
    rows.truncate(query.limit);
    page_response(rows, has_more, collection, query)
}

fn store_page_spec(query: &ApiListQuery, collection: &str) -> crate::store::ApiPageSpec {
    crate::store::ApiPageSpec {
        limit: query.limit,
        sort: query.sort.clone(),
        descending: query.order == "desc",
        search: query.filters.get("search").cloned(),
        project_id: if collection == "profiles" { query.filters.get("project_id").cloned() } else { None },
        status: if collection == "profiles" { query.filters.get("status").cloned() } else { None },
        kind: if collection == "proxies" { query.filters.get("kind").cloned() } else { None },
        country: if collection == "proxies" { query.filters.get("country").cloned() } else { None },
        cursor: query.cursor.as_ref().map(|cursor| (cursor.value.clone(), cursor.id.clone())),
        group: None, offset: None,
    }
}

fn page_response(
    mut rows: Vec<serde_json::Value>,
    has_more: bool,
    collection: &str,
    query: &ApiListQuery,
) -> anyhow::Result<(Vec<serde_json::Value>, serde_json::Value)> {
    let next_cursor = if has_more {
        rows.last().map(|last| {
            use base64::Engine;
            let cursor = ListCursor {
                collection: collection.into(),
                sort: query.sort.clone(),
                order: query.order.clone(),
                filter_hash: query.filter_hash.clone(),
                value: list_sort_value(last, collection, &query.sort),
                id: list_id(last).to_owned(),
            };
            serde_json::to_vec(&cursor).map(|bytes| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
        }).transpose()?
    } else {
        None
    };
    rows.truncate(query.limit);
    Ok((rows, serde_json::json!({ "limit": query.limit, "next_cursor": next_cursor })))
}

fn redact_api_secrets(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Array(rows) => rows.iter_mut().for_each(redact_api_secrets),
        serde_json::Value::Object(fields) => {
            let proxy = fields.contains_key("kind") && fields.contains_key("host") && fields.contains_key("port");
            if proxy {
                let has_credentials = ["username", "password"].iter().any(|key| fields.get(*key)
                    .and_then(serde_json::Value::as_str).is_some_and(|value| !value.is_empty()))
                    || fields.get("has_credentials").and_then(serde_json::Value::as_bool) == Some(true);
                let has_rotation = fields.get("rotate_url").and_then(serde_json::Value::as_str)
                    .is_some_and(|value| !value.is_empty())
                    || fields.get("has_rotation").and_then(serde_json::Value::as_bool) == Some(true);
                let has_custom_checker = fields.get("checker_url").and_then(serde_json::Value::as_str)
                    .is_some_and(|value| !value.is_empty())
                    || fields.get("has_custom_checker").and_then(serde_json::Value::as_bool) == Some(true);
                for key in ["username", "password", "rotate_url", "checker_url"] { fields.remove(key); }
                fields.insert("has_credentials".into(), has_credentials.into());
                fields.insert("has_rotation".into(), has_rotation.into());
                fields.insert("has_custom_checker".into(), has_custom_checker.into());
            }
            fields.values_mut().for_each(redact_api_secrets);
        }
        _ => {}
    }
}

struct ApiResult {
    status: u16,
    body: serde_json::Value,
    etag: Option<String>,
}

fn api_success(data: serde_json::Value) -> ApiResult {
    ApiResult { status: 200, body: serde_json::json!({ "ok": true, "data": data }), etag: None }
}

async fn get_resource(agent: &crate::ipc::Agent, method: &str, id: &str) -> anyhow::Result<serde_json::Value> {
    let value = agent.dispatch_public(method, serde_json::json!({ "id": id })).await?;
    if value.is_null() { anyhow::bail!("api.resourceNotFound"); }
    Ok(value)
}

fn merge_patch(target: &mut serde_json::Value, patch: serde_json::Value) -> anyhow::Result<()> {
    let patch = patch.as_object().ok_or_else(|| anyhow::anyhow!("api.objectBodyRequired"))?;
    let target = target.as_object_mut().ok_or_else(|| anyhow::anyhow!("api.resourceNotFound"))?;
    for (key, value) in patch {
        if value.is_null() {
            target.remove(key);
        } else if value.is_object() {
            let entry = target.entry(key.clone()).or_insert_with(|| serde_json::json!({}));
            if !entry.is_object() { *entry = serde_json::json!({}); }
            merge_patch(entry, value.clone())?;
        } else {
            target.insert(key.clone(), value.clone());
        }
    }
    Ok(())
}

fn resource_params(body: &serde_json::Value, id: &str, etag: &str) -> anyhow::Result<serde_json::Value> {
    let mut value = body.clone();
    let fields = value.as_object_mut().ok_or_else(|| anyhow::anyhow!("api.objectBodyRequired"))?;
    fields.insert("id".into(), id.into());
    fields.insert("_api_if_match".into(), etag.into());
    Ok(value)
}

async fn execute_endpoint(
    agent: &crate::ipc::Agent,
    action: &ApiAction,
    body: serde_json::Value,
    list_query: Option<ApiListQuery>,
    if_match: Option<&str>,
) -> anyhow::Result<ApiResult> {
    match action {
        ApiAction::Workspace(_) | ApiAction::Compatibility(_) => anyhow::bail!("api.workspaceActionInvalid"),
        ApiAction::Identity => Ok(api_success(agent.api_identity().await?)),
        ApiAction::DevicesList => {
            let query = list_query.as_ref().ok_or_else(|| anyhow::anyhow!("api.queryInvalid"))?;
            let (rows, pagination) = page_list(agent.api_local_devices().await?, "devices", query)?;
            Ok(ApiResult {status:200, body:serde_json::json!({"ok":true,"data":rows,"pagination":pagination}), etag:None})
        }
        ApiAction::DeviceStart(id) | ApiAction::DeviceStop(id) => {
            anyhow::ensure!(body.as_object().is_some_and(|fields|fields.is_empty()), "api.deviceParameters");
            let (value, submitted) = agent.api_device_action(id, if_match.ok_or_else(||anyhow::anyhow!("api.preconditionRequired"))?, matches!(action,ApiAction::DeviceStart(_))).await?;
            Ok(ApiResult {status:if submitted{202}else{200}, body:serde_json::json!({"ok":true,"data":value}), etag:None})
        }
        ApiAction::TasksList => {
            let query = list_query.as_ref().ok_or_else(|| anyhow::anyhow!("api.queryInvalid"))?;
            let value = agent.api_local_tasks().await?;
            let (rows, pagination) = page_list(value, "tasks", query)?;
            Ok(ApiResult { status: 200, body: serde_json::json!({ "ok": true, "data": rows, "pagination": pagination }), etag: None })
        }
        ApiAction::TaskCancel(id) => {
            // A local token grants no authority over team tasks that require
            // a current server role/session. Never forward those blindly.
            let tasks = agent.api_local_tasks().await?;
            anyhow::ensure!(tasks.as_array().is_some_and(|rows| rows.iter().any(|row| row["id"] == *id)), "api.resourceNotFound");
            Ok(api_success(agent.dispatch_public("farm.cancel", serde_json::json!({"id": id})).await?))
        }
        ApiAction::ProfileHealth(id) => {
            get_resource(agent, "profiles.get", id).await?;
            let value = agent.dispatch_public("profile.health.history", serde_json::json!({"id": id, "scope": "local"})).await?;
            // Only observed verdicts; omit configured URLs, raw network facts
            // and launch data. An empty history remains explicitly untested.
            let reports: Vec<_> = value.as_array().into_iter().flatten().map(|report| {
                let checks: Vec<_> = report["checks"].as_array().into_iter().flatten().map(|check|
                    serde_json::json!({"key":check["key"],"verdict":check["verdict"],"code":check["code"]})
                ).collect();
                serde_json::json!({"id":report["id"],"profile_id":report["profile_id"],"state":report["state"],
                    "verdict":report["verdict"],"started_at":report["started_at"],"finished_at":report["finished_at"],"checks":checks})
            }).collect();
            Ok(api_success(serde_json::json!(reports)))
        }
        ApiAction::Status => Ok(api_success(agent.dispatch_public("status", serde_json::json!({})).await?)),
        ApiAction::PersonasList => {
            let query = list_query.as_ref().ok_or_else(|| anyhow::anyhow!("api.queryInvalid"))?;
            let value = agent.dispatch_public("personas.list", serde_json::json!({})).await?;
            let (rows, pagination) = page_list(value, "personas", query)?;
            Ok(ApiResult { status: 200, body: serde_json::json!({ "ok": true, "data": rows, "pagination": pagination }), etag: None })
        }
        ApiAction::ProfilesList => {
            let query = list_query.as_ref().ok_or_else(|| anyhow::anyhow!("api.queryInvalid"))?;
            let page = agent.api_profiles_page(&store_page_spec(query, "profiles")).await?;
            let (mut rows, pagination) = page_response(page.rows, page.has_more, "profiles", query)?;
            for row in &mut rows { redact_api_secrets(row); }
            Ok(ApiResult { status: 200, body: serde_json::json!({ "ok": true, "data": rows, "pagination": pagination }), etag: None })
        }
        ApiAction::ProfileGet(id) => {
            let mut value = get_resource(agent, "profiles.get", id).await?;
            let etag = resource_etag(&value);
            redact_api_secrets(&mut value);
            Ok(ApiResult { status: 200, body: serde_json::json!({ "ok": true, "data": value }), etag: Some(etag) })
        }
        ApiAction::ProfileCreate => {
            let mut value = body;
            let fields = value.as_object_mut().ok_or_else(|| anyhow::anyhow!("api.objectBodyRequired"))?;
            match fields.get("id") {
                Some(serde_json::Value::String(id)) if id.is_empty() => {}
                Some(_) => anyhow::bail!("api.createIdNotAllowed"),
                None => { fields.insert("id".into(), serde_json::Value::String(String::new())); }
            }
            let created = agent.dispatch_public("profiles.upsert", value).await?;
            let id = created.get("id").and_then(serde_json::Value::as_str).ok_or_else(|| anyhow::anyhow!("api.invalidWriteResponse"))?;
            let mut value = get_resource(agent, "profiles.get", id).await?;
            redact_api_secrets(&mut value);
            Ok(ApiResult { status: 201, body: serde_json::json!({ "ok": true, "data": value }), etag: None })
        }
        ApiAction::ProfilePatch(id) => {
            let etag = if_match.ok_or_else(|| anyhow::anyhow!("api.preconditionRequired"))?;
            let mut current = get_resource(agent, "profiles.get", id).await?;
            if resource_etag(&current) != etag { anyhow::bail!("api.versionConflict"); }
            merge_patch(&mut current, body)?;
            let params = resource_params(&current, id, etag)?;
            agent.dispatch_public("profiles.upsert", params).await?;
            let mut value = get_resource(agent, "profiles.get", id).await?;
            let next_etag = resource_etag(&value);
            redact_api_secrets(&mut value);
            Ok(ApiResult { status: 200, body: serde_json::json!({ "ok": true, "data": value }), etag: Some(next_etag) })
        }
        ApiAction::ProfileDelete(id) => {
            let etag = if_match.ok_or_else(|| anyhow::anyhow!("api.preconditionRequired"))?;
            let mut params = serde_json::json!({ "id": id });
            params["_api_if_match"] = serde_json::json!(etag);
            agent.dispatch_public("profiles.delete", params).await?;
            Ok(api_success(serde_json::json!({ "id": id, "deleted": true })))
        }
        ApiAction::ProfileStart(id) => Ok(api_success(agent.dispatch_public("profile.launch", serde_json::json!({ "id": id })).await?)),
        ApiAction::ProfileStop(id) => Ok(api_success(agent.dispatch_public("profile.stop", serde_json::json!({ "id": id })).await?)),
        ApiAction::LegacyProfileStart | ApiAction::LegacyProfileStop => {
            let id = body.get("id").and_then(serde_json::Value::as_str).filter(|id| valid_path_id(id))
                .ok_or_else(|| anyhow::anyhow!("api.profileIdRequired"))?;
            let method = if matches!(action, ApiAction::LegacyProfileStart) { "profile.launch" } else { "profile.stop" };
            Ok(api_success(agent.dispatch_public(method, serde_json::json!({ "id": id })).await?))
        }
        ApiAction::ProxiesList => {
            let query = list_query.as_ref().ok_or_else(|| anyhow::anyhow!("api.queryInvalid"))?;
            let page = agent.api_proxies_page(&store_page_spec(query, "proxies")).await?;
            let (mut rows, pagination) = page_response(page.rows, page.has_more, "proxies", query)?;
            for row in &mut rows { redact_api_secrets(row); }
            Ok(ApiResult { status: 200, body: serde_json::json!({ "ok": true, "data": rows, "pagination": pagination }), etag: None })
        }
        ApiAction::ProxyGet(id) => {
            let mut value = get_resource(agent, "proxies.get", id).await?;
            let etag = resource_etag(&value);
            redact_api_secrets(&mut value);
            Ok(ApiResult { status: 200, body: serde_json::json!({ "ok": true, "data": value }), etag: Some(etag) })
        }
        ApiAction::ProxyCredentials(id) => {
            let value = get_resource(agent, "proxies.get", id).await?;
            Ok(api_success(serde_json::json!({
                "username": value.get("username").cloned().unwrap_or(serde_json::Value::Null),
                "password": value.get("password").cloned().unwrap_or(serde_json::Value::Null),
                "rotate_url": value.get("rotate_url").cloned().unwrap_or(serde_json::Value::Null),
                "checker_url": value.get("checker_url").cloned().unwrap_or(serde_json::Value::Null),
            })))
        }
        ApiAction::ProxyCreate => {
            let mut value = body;
            let fields = value.as_object_mut().ok_or_else(|| anyhow::anyhow!("api.objectBodyRequired"))?;
            match fields.get("id") {
                Some(serde_json::Value::String(id)) if id.is_empty() => {}
                Some(_) => anyhow::bail!("api.createIdNotAllowed"),
                None => { fields.insert("id".into(), serde_json::Value::String(String::new())); }
            }
            let created = agent.dispatch_public("proxies.upsert", value).await?;
            let id = created.get("id").and_then(serde_json::Value::as_str).ok_or_else(|| anyhow::anyhow!("api.invalidWriteResponse"))?;
            let mut value = get_resource(agent, "proxies.get", id).await?;
            redact_api_secrets(&mut value);
            Ok(ApiResult { status: 201, body: serde_json::json!({ "ok": true, "data": value }), etag: None })
        }
        ApiAction::ProxyPatch(id) => {
            let etag = if_match.ok_or_else(|| anyhow::anyhow!("api.preconditionRequired"))?;
            let mut current = get_resource(agent, "proxies.get", id).await?;
            if resource_etag(&current) != etag { anyhow::bail!("api.versionConflict"); }
            merge_patch(&mut current, body)?;
            let params = resource_params(&current, id, etag)?;
            agent.dispatch_public("proxies.upsert", params).await?;
            let mut value = get_resource(agent, "proxies.get", id).await?;
            let next_etag = resource_etag(&value);
            redact_api_secrets(&mut value);
            Ok(ApiResult { status: 200, body: serde_json::json!({ "ok": true, "data": value }), etag: Some(next_etag) })
        }
        ApiAction::ProxyDelete(id) => {
            let etag = if_match.ok_or_else(|| anyhow::anyhow!("api.preconditionRequired"))?;
            let mut params = serde_json::json!({ "id": id });
            params["_api_if_match"] = serde_json::json!(etag);
            agent.dispatch_public("proxies.delete", params).await?;
            Ok(api_success(serde_json::json!({ "id": id, "deleted": true })))
        }
        ApiAction::ProxyImportPreview => {
            let mut value = agent.dispatch_public("proxies.previewImport", body).await?;
            redact_api_secrets(&mut value);
            Ok(api_success(value))
        }
        ApiAction::ProxyImportCommit => {
            let mut value = agent.dispatch_public("proxies.importMany", body).await?;
            redact_api_secrets(&mut value);
            Ok(api_success(value))
        }
        ApiAction::ProxyCheck(id) => Ok(api_success(agent.dispatch_public("proxies.check", serde_json::json!({ "id": id, "url": "" })).await?)),
        ApiAction::ProxyRotate(id) => Ok(api_success(agent.dispatch_public("proxies.rotate", serde_json::json!({ "id": id })).await?)),
    }
}

fn problem_body(status: u16, code: &str, request_id: &str, instance: &str) -> serde_json::Value {
    let title = match status {
        400 => "Invalid request",
        401 => "Authentication required",
        403 => "Permission denied",
        404 => "Resource not found",
        408 => "Request timeout",
        409 => "Resource conflict",
        413 => "Request body too large",
        415 => "Unsupported media type",
        422 => "Request could not be processed",
        428 => "Precondition required",
        431 => "Request headers too large",
        500 => "Internal error",
        502 => "Upstream request failed",
        503 => "Service busy",
        _ => "Request failed",
    };
    serde_json::json!({
        "type": format!("urn:fury:problem:{code}"),
        "title": title,
        "status": status,
        "detail": "The request could not be completed. Check the code and request state, then retry if appropriate.",
        "instance": instance,
        "code": code,
        "request_id": request_id,
    })
}

fn status_for_code(code: &str) -> u16 {
    match code {
        "api.unauthenticated" => 401,
        "api.insufficientScope" | "activity.accessChanged" | "focus.denied" => 403,
        "activity.missing" | "groups.missing" => 404,
        "activity.startTeam" | "api.startRequired" | "activity.snapshotExpired" | "activity.snapshotLimit" | "activity.historyBusy"
        | "focus.notRunning" | "focus.changed" | "groups.changed" | "groups.scopeMismatch" | "groups.duplicateName"
        | "sc.changed" | "sc.expired" | "sc.needsReview" | "sc.pageRequired" | "sc.busy" | "ck.changed" | "ck.partitionUnknown"
        | "ce.changed" | "ce.expired" | "ci.changed" | "ci.expired" | "ck.cancelled" | "activity.cancelled" => 409,
        "focus.unavailable" => 503,
        "core.protocolUnsupported" | "core.teamUnsupported" | "core.mediaPolicyUnsupported" | "sc.unsupported" | "sc.geckoCookies" | "sc.geckoCache" => 422,
        "core.mediaPolicyInvalid" => 400,
        "api.compatibilityInvalid" | "api.portsMustDiffer" | "api.tokenInvalid" | "api.listenerNotReady" | "api.workspaceInputInvalid" | "api.workspaceActionInvalid" | "api.cookieRevealSeparate" | "api.requestIdInvalid" => 400,
        "api.resourceNotFound" => 404,
        "api.credentialConflict" => 409,
        "ck.vaultRequired" => 503,
        "ck.accessChanged" => 403,
        "ck.accessUnavailable" => 503,
        "ck.cleanupFailed" | "ck.outcomeUnknown" | "ck.alreadyHandled" => 409,
        "api.preconditionFailed" => 412,
        "api.deviceBusy" | "api.deviceRecoveryRequired" | "device.busy" | "device.changed" | "device.recoveryRequired" | "device.notRunning" => 409,
        "api.runChanged" | "api.profileNotRunning" | "api.versionConflict" | "ux.deleteProtected" | "ux.closeProfileBeforeBinding" | "ps.changed" | "profile.operationBusy" | "backup.alreadyRunning" | "ex.closeFirst" => 409,
        "api.preconditionRequired" => 428,
        "api.contentTypeInvalid" => 415,
        "pd.startUrlsInvalid" | "api.queryInvalid" | "api.cursorInvalid" | "api.jsonInvalid" | "api.objectBodyRequired"
        | "api.createIdNotAllowed" | "api.profileIdRequired" | "api.idempotencyKeyInvalid"
        | "api.idempotencyKeyRequired" | "api.getBodyNotSupported" | "api.queryNotSupported" => 400,
        "api.invalidListResponse" | "api.invalidWriteResponse" => 500,
        "identity.missing" => 404,
        "identity.ownerChanged" => 403,
        "identity.running" | "identity.changed" | "identity.dataChanged" | "identity.expired" | "identity.resetIncomplete" => 409,
        "identity.unconfirmed" => 503,
        value if value.starts_with("pool.") => 409,
        _ => 422,
    }
}

fn operation_problem(error: &anyhow::Error) -> (u16, String) {
    if let Some(coded) = error.downcast_ref::<crate::ipc::Coded>() {
        return (status_for_code(coded.code), coded.code.into());
    }
    let text = error.to_string();
    if text.starts_with("api.") || text.starts_with("identity.") {
        let code = text.split_whitespace().next().unwrap_or("api.operationFailed").to_owned();
        return (status_for_code(&code), code);
    }
    if error.is::<reqwest::Error>() { return (502, "upstream_failed".into()); }
    if error.is::<sqlx::Error>() || error.is::<std::io::Error>() { return (500, "internal_error".into()); }
    if error.is::<serde_json::Error>() { return (422, "invalid_resource".into()); }
    (400, "invalid_request".into())
}

fn read_problem(error: &anyhow::Error) -> (u16, &'static str) {
    match error.to_string().as_str() {
        "request head too large" => (431, "request_headers_too_large"),
        "request body too large" => (413, "request_body_too_large"),
        _ => (400, "invalid_http_request"),
    }
}

fn host_is_loopback(host: &str) -> bool {
    let host = host.trim();
    let (name, port) = if let Some(rest) = host.strip_prefix('[') {
        let Some((name, suffix)) = rest.split_once(']') else { return false; };
        let port = if suffix.is_empty() { None } else {
            let Some(port) = suffix.strip_prefix(':') else { return false; };
            Some(port)
        };
        (format!("[{name}]"), port)
    } else {
        let (name, port) = host.split_once(':').map_or((host, None), |(name, port)| (name, Some(port)));
        (name.to_owned(), port)
    };
    let valid_port = port.is_none_or(|port| port.parse::<u16>().is_ok_and(|port| port > 0));
    valid_port && matches!(name.as_str(), "127.0.0.1" | "localhost" | "[::1]")
}

fn parse_body(request: &Request) -> anyhow::Result<serde_json::Value> {
    if request.body.is_empty() { return Ok(serde_json::json!({})); }
    if request.content_type.as_deref().and_then(|value| value.split(';').next())
        .is_none_or(|value| !value.trim().eq_ignore_ascii_case("application/json")) {
        anyhow::bail!("api.contentTypeInvalid");
    }
    if !request.body.trim_start().starts_with('{') {
        serde_json::from_str::<serde_json::Value>(&request.body).map_err(|_|anyhow::anyhow!("api.jsonInvalid"))?;
        anyhow::bail!("api.objectBodyRequired");
    }
    struct ObjectBody;
    impl<'de> serde::de::Visitor<'de> for ObjectBody {
        type Value=serde_json::Value;
        fn expecting(&self,formatter:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
            formatter.write_str("one JSON object with unique top-level fields")
        }
        fn visit_map<A:serde::de::MapAccess<'de>>(self,mut map:A)->Result<Self::Value,A::Error> {
            let mut fields=serde_json::Map::new();
            while let Some(key)=map.next_key::<String>()? {
                // Decode the name before comparing: escaped aliases must not
                // silently replace a caller's first set of deletion targets.
                if fields.contains_key(&key) {return Err(serde::de::Error::custom("duplicate JSON object field"))}
                fields.insert(key,map.next_value::<serde_json::Value>()?);
            }
            Ok(serde_json::Value::Object(fields))
        }
    }
    let mut deserializer=serde_json::Deserializer::from_str(&request.body);
    let value=serde::Deserializer::deserialize_map(&mut deserializer,ObjectBody).map_err(|_|anyhow::anyhow!("api.jsonInvalid"))?;
    deserializer.end().map_err(|_|anyhow::anyhow!("api.jsonInvalid"))?;
    Ok(value)
}

fn valid_idempotency_key(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && value.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

fn request_idempotency(request: &Request, required: bool) -> anyhow::Result<Option<&str>> {
    if !required { return Ok(None); }
    let key = request.idempotency_key.as_deref().ok_or_else(||anyhow::anyhow!("api.idempotencyKeyRequired"))?;
    anyhow::ensure!(valid_idempotency_key(key), "api.idempotencyKeyInvalid");
    Ok(Some(key))
}

pub(crate) fn scope_allowed(scopes: &[String], required_scope: &str) -> bool {
    scopes
        .iter()
        .any(|scope| scope == required_scope || scope == "*" && LEGACY_API_SCOPES.contains(&required_scope))
}

#[cfg(test)]
async fn handle(stream: TcpStream, agent: Arc<crate::ipc::Agent>) -> anyhow::Result<()> {
    handle_for_listener(stream,agent,false).await
}

async fn handle_for_listener(mut stream: TcpStream, agent: Arc<crate::ipc::Agent>, compatibility:bool) -> anyhow::Result<()> {
    let request_id = uuid::Uuid::now_v7().to_string();
    let request = tokio::time::timeout(API_REQUEST_READ_TIMEOUT, read_request(&mut stream)).await;
    let request = match request {
        Ok(Ok(request)) => request,
        Ok(Err(error)) => {
            let (status, code) = read_problem(&error);
            return respond_problem(&mut stream, status, code, &request_id, "").await;
        }
        Err(_) => return respond_problem(&mut stream, 408, "request_timeout", &request_id, "").await,
    };
    let Some(request) = request else { return Ok(()); };

    // Reject browser-originated requests before looking up a bearer token.
    if request.origin.is_some() {
        return respond_problem(&mut stream, 403, "origin_present", &request_id, &request.path).await;
    }
    if !request.host.as_deref().is_some_and(host_is_loopback) {
        return respond_problem(&mut stream, 403, "bad_host", &request_id, &request.path).await;
    }

    let presented = request.auth.as_deref().and_then(|value| {
        let (scheme, credential) = value.split_once(' ')?;
        scheme.eq_ignore_ascii_case("Bearer").then_some(credential.trim())
    }).unwrap_or("");
    let scopes = match agent.authenticate_api_token(presented).await {
        Ok(Some(scopes)) => scopes,
        Ok(None) => return respond_problem(&mut stream, 401, "unauthenticated", &request_id, &request.path).await,
        Err(_) => return respond_problem(&mut stream, 500, "internal_error", &request_id, &request.path).await,
    };

    let resolved=if compatibility {compatibility::resolve(&request.method,&request.path)}else{resolve_endpoint(&request.method,&request.path)};
    let Some(endpoint) = resolved else {
        return respond_problem(&mut stream, 404, "not_found", &request_id, &request.path).await;
    };
    if !matches!(endpoint.action,ApiAction::Workspace(_)) && !scope_allowed(&scopes, endpoint.scope) {
        return respond_problem(&mut stream, 403, "insufficient_scope", &request_id, &request.path).await;
    }
    if endpoint.requires_if_match && request.if_match.as_deref().is_none_or(str::is_empty) {
        return respond_problem(&mut stream, 428, "precondition_required", &request_id, &request.path).await;
    }
    let idempotency_key = match request_idempotency(&request,endpoint.requires_idempotency && !matches!(endpoint.action,ApiAction::Workspace(_) | ApiAction::Compatibility(compatibility::Resource::NewIdentity | compatibility::Resource::DeleteCache))) {
        Ok(key)=>key,Err(error)=>{let (status,code)=operation_problem(&error);return respond_problem(&mut stream,status,&code,&request_id,&request.path).await;}
    };

    if request.method == "GET" && !request.body.is_empty() {
        return respond_problem(&mut stream, 400, "api.getBodyNotSupported", &request_id, &request.path).await;
    }
    let body = match parse_body(&request) {
        Ok(body) => body,
        Err(error) => {
            let (status, code) = operation_problem(&error);
            return respond_problem(&mut stream, status, &code, &request_id, &request.path).await;
        }
    };
    let list_query = if matches!(endpoint.action, ApiAction::ProfilesList | ApiAction::ProxiesList | ApiAction::PersonasList | ApiAction::TasksList | ApiAction::DevicesList) {
        let collection = match endpoint.action {
            ApiAction::ProfilesList => "profiles",
            ApiAction::ProxiesList => "proxies",
            ApiAction::TasksList => "tasks",
            ApiAction::DevicesList => "devices",
            _ => "personas",
        };
        match parse_list_query(&request.query, collection) {
            Ok(query) => Some(query),
            Err(error) => {
                let (status, code) = operation_problem(&error);
                return respond_problem(&mut stream, status, &code, &request_id, &request.path).await;
            }
        }
    } else {
        if !request.query.is_empty() && !matches!(endpoint.action,ApiAction::Workspace(_) | ApiAction::Compatibility(_)) {
            return respond_problem(&mut stream, 400, "api.queryNotSupported", &request_id, &request.path).await;
        }
        None
    };

    let token_hash = api_token_hash(presented);
    let compatibility_command=if let ApiAction::Compatibility(resource)=&endpoint.action {
        match compatibility::Command::parse(resource,body.clone(),&request.query) {
            Ok(command)=>Some(command),Err(error)=>{let(status,code)=operation_problem(&error);return respond_problem(&mut stream,status,&code,&request_id,&request.path).await;}
        }
    }else{None};
    let workspace = if let ApiAction::Workspace(resource) = &endpoint.action {
        let command=match workspace::Command::parse(resource,body.clone(),&request.query) {
            Ok(command)=>command,Err(error)=>{let (status,code)=operation_problem(&error);return respond_problem(&mut stream,status,&code,&request_id,&request.path).await;}
        };
        let options=command.scope_options();
        let Some(scope)=options.into_iter().find(|required|scope_allowed(&scopes,required)) else {
            return respond_problem(&mut stream,403,"insufficient_scope",&request_id,&request.path).await;
        };
        let mut required=vec![scope];
        if let Some(extra)=command.extra_scope() {
            if !scope_allowed(&scopes,extra) {return respond_problem(&mut stream,403,"insufficient_scope",&request_id,&request.path).await;}
            required.push(extra);
        }
        Some((command,ApiAccess::new(&token_hash,required)))
    } else {None};
    if compatibility_command.as_ref().is_some_and(|command| command.required_scopes().iter().any(|required| !scope_allowed(&scopes,required))) {
        return respond_problem(&mut stream,403,"insufficient_scope",&request_id,&request.path).await;
    }
    let compatibility_access=compatibility_command.as_ref().map(|command| {
        let mut required=vec![endpoint.scope];
        required.extend(command.required_scopes());
        ApiAccess::new(&token_hash,required)
    });
    let idempotency_key=if let Some(command)=&compatibility_command {
        match request_idempotency(&request,command.mutates()) {
            Ok(key)=>key,Err(error)=>{let(status,code)=operation_problem(&error);return respond_problem(&mut stream,status,&code,&request_id,&request.path).await;}
        }
    }else if let Some((command,_))=&workspace {
        match request_idempotency(&request,command.mutates()) {
            Ok(key)=>key,Err(error)=>{let (status,code)=operation_problem(&error);return respond_problem(&mut stream,status,&code,&request_id,&request.path).await;}
        }
    }else{idempotency_key};
    let payload_hash = if idempotency_key.is_some() {
        let mut payload = serde_json::json!({
            "method": request.method,
            "path": request.path,
            "query": request.query,
            "body": body,
        });
        if endpoint.requires_if_match { payload["if_match"] = serde_json::json!(request.if_match); }
        let bytes = serde_json::to_vec(&payload)?;
        if compatibility_command.as_ref().is_some_and(compatibility::Command::private_digest) {
            match agent.api_write_digest(&bytes) {
                Ok(digest) => digest,
                Err(error) => { let (status, code) = operation_problem(&error); return respond_problem(&mut stream,status,&code,&request_id,&request.path).await; }
            }
        } else { sha256_hex(&bytes) }
    } else { String::new() };

    agent.record_api_token_use(&token_hash).await;
    if let Some(key) = idempotency_key {
        let claim = match agent.claim_api_idempotency(&token_hash, key, &payload_hash).await {
            Ok(claim) => claim,
            Err(_) => return respond_problem(&mut stream, 500, "internal_error", &request_id, &request.path).await,
        };
        match claim {
            crate::store::ApiIdempotencyClaim::New => {}
            crate::store::ApiIdempotencyClaim::Replay { status, mut body } => {
                if let Some(command)=&compatibility_command {
                    let receipt=serde_json::from_str(&body)?;
                    match command.replay(&agent,receipt,scope_allowed(&scopes,"profiles:automation")).await {
                        Ok(value)=>body=serde_json::to_string(&value)?,
                        Err(error)=>{let(status,code)=operation_problem(&error);return respond_problem(&mut stream,status,&code,&request_id,&request.path).await;}
                    }
                }
                if let Some(access)=&compatibility_access {
                    if let Err(error)=access.check(&agent).await {
                        let(status,code)=operation_problem(&error);
                        return respond_problem(&mut stream,status,&code,&request_id,&request.path).await;
                    }
                }
                return respond_raw(&mut stream, status, "application/json", body.as_bytes(), None).await;
            }
            crate::store::ApiIdempotencyClaim::Conflict => {
                return respond_problem(&mut stream, 409, "idempotency_conflict", &request_id, &request.path).await;
            }
            crate::store::ApiIdempotencyClaim::Pending => {
                return respond_problem(&mut stream, 409, "idempotency_in_progress", &request_id, &request.path).await;
            }
        }
    }

    let result = if let Some(command)=compatibility_command {Box::pin(command.execute(&agent,&token_hash,scope_allowed(&scopes,"profiles:automation"),request.if_match.as_deref())).await}
        else if let Some((command,access))=workspace {Box::pin(command.execute(&agent,access)).await}
        else {execute_endpoint(&agent, &endpoint.action, body, list_query, request.if_match.as_deref()).await};
    let result=if let Some(access)=compatibility_access {
        access.check(&agent).await.and(result)
    }else{result};
    match result {
        Ok(mut result) => {
            if matches!(endpoint.action, ApiAction::Identity) {
                // Self introspection, not token management or scope escalation.
                result.body["data"]["scopes"] = serde_json::json!(scopes);
            }
            if compatibility { result.body=serde_json::json!({"code":0,"msg":"success","data":result.body["data"],"request_id":request_id}); }
            redact_api_secrets(&mut result.body);
            let serialized = serde_json::to_string(&result.body)?;
            if let Some(key) = idempotency_key {
                let receipt=if matches!(endpoint.action,ApiAction::Compatibility(compatibility::Resource::Start)) {
                    let mut body=result.body.clone();
                    if let Some(data)=body["data"].as_object_mut() {data.remove("ws");data.remove("bidi_endpoint");}
                    serde_json::to_string(&body)?
                }else{serialized.clone()};
                if !matches!(agent.finish_api_idempotency(&token_hash, key, result.status, &receipt).await, Ok(true)) {
                    return respond_problem(&mut stream, 500, "idempotency_receipt_failed", &request_id, &request.path).await;
                }
            }
            respond_raw(&mut stream, result.status, "application/json", serialized.as_bytes(), result.etag.as_deref()).await
        }
        Err(error) => {
            let (status, code) = operation_problem(&error);
            let body = response_problem(status, &code, &request_id, &request.path);
            let serialized = serde_json::to_string(&body)?;
            if let Some(key) = idempotency_key {
                if !matches!(agent.finish_api_idempotency(&token_hash, key, status, &serialized).await, Ok(true)) {
                    return respond_problem(&mut stream, 500, "idempotency_receipt_failed", &request_id, &request.path).await;
                }
            }
            respond_raw(&mut stream, status, "application/problem+json", serialized.as_bytes(), None).await
        }
    }
}

async fn read_request(stream: &mut TcpStream) -> anyhow::Result<Option<Request>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];

    // Headers first. Bounded, because an unbounded read from an unauthenticated
    // socket is a way to exhaust this process's memory from a page that cannot
    // even authenticate.
    let head_end = loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 16 * 1024 {
            anyhow::bail!("request head too large");
        }
    };

    let head = String::from_utf8(buf[..head_end].to_vec()).map_err(|_| anyhow::anyhow!("invalid request head"))?;
    let mut lines = head.lines();
    let start = lines.next().unwrap_or_default();
    let parts = start.split_whitespace().collect::<Vec<_>>();
    anyhow::ensure!(parts.len() == 3 && parts[2] == "HTTP/1.1" && parts[1].starts_with('/'), "invalid request line");
    let method = parts[0].to_string();
    let target = parts[1];
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = path.to_string();
    let query = query.to_string();

    let mut headers = std::collections::HashMap::new();
    for line in lines {
        if line.is_empty() { continue; }
        anyhow::ensure!(!line.starts_with(' ') && !line.starts_with('\t'), "invalid header");
        let (name, value) = line.split_once(':').ok_or_else(|| anyhow::anyhow!("invalid header"))?;
        let name = name.trim().to_ascii_lowercase();
        anyhow::ensure!(!name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'), "invalid header");
        anyhow::ensure!(headers.insert(name, value.trim().to_string()).is_none(), "duplicate header");
    }
    anyhow::ensure!(!headers.contains_key("transfer-encoding"), "transfer encoding unsupported");
    let length = headers.get("content-length").map(|value| value.parse::<usize>())
        .transpose().map_err(|_| anyhow::anyhow!("invalid content length"))?.unwrap_or(0);
    if length > 1024 * 1024 {
        anyhow::bail!("request body too large");
    }

    let mut body = buf[head_end..].to_vec();
    anyhow::ensure!(body.len() <= length, "extra request bytes");
    while body.len() < length {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            anyhow::bail!("request body truncated");
        }
        body.extend_from_slice(&chunk[..n]);
        anyhow::ensure!(body.len() <= length, "extra request bytes");
    }

    Ok(Some(Request {
        method,
        path,
        query,
        body: String::from_utf8(body).map_err(|_| anyhow::anyhow!("invalid request body"))?,
        content_type: headers.remove("content-type"),
        origin: headers.remove("origin"),
        host: headers.remove("host"),
        auth: headers.remove("authorization"),
        if_match: headers.remove("if-match"),
        idempotency_key: headers.remove("idempotency-key"),
    }))
}

fn response_problem(status:u16,code:&str,request_id:&str,instance:&str)->serde_json::Value {
    if instance=="/status" || instance.starts_with("/api/") {
        serde_json::json!({"code":-1,"msg":code,"data":{},"error_code":code,"status":status,"request_id":request_id})
    }else{problem_body(status,code,request_id,instance)}
}

async fn respond_problem(
    stream: &mut TcpStream,
    status: u16,
    code: &str,
    request_id: &str,
    instance: &str,
) -> anyhow::Result<()> {
    let body = serde_json::to_vec(&response_problem(status, code, request_id, instance))?;
    respond_raw(stream, status, "application/problem+json", &body, None).await
}

async fn respond_raw(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    etag: Option<&str>,
) -> anyhow::Result<()> {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        409 => "Conflict",
        412 => "Precondition Failed",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Content",
        428 => "Precondition Required",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n",
        body.len()
    );
    if let Some(etag) = etag { head.push_str(&format!("ETag: {etag}\r\n")); }
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(())
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use tokio::io::AsyncReadExt;

    mod compatibility_writes {
        include!("http/compatibility_write_tests.rs");
    }
    mod compatibility_cache {
        include!("http/compatibility_cache_tests.rs");
    }

    #[test]
    fn compatibility_create_update_require_profile_write_version_and_new_credential_grant() {
        for path in ["/api/v1/user/create", "/api/v1/user/update"] {
            let route = compatibility::resolve("POST", path).expect("Planned atomic profile adapter exists");
            assert_eq!(route.scope, "profiles:write");
            assert!(route.requires_idempotency);
            assert_eq!(route.requires_if_match, path.ends_with("/update"));
            assert!(compatibility::resolve("GET", path).is_none());
        }
        validate_api_scopes(&["credentials:write".into()]).unwrap();
        assert!(!scope_allowed(&["*".into()], "credentials:write"));
    }

    #[test]
    fn compatibility_delete_route_requires_profile_write_and_explicit_input() {
        let route = compatibility::resolve("POST", "/api/v1/user/delete")
            .expect("The planned batch delete adapter exists");
        assert_eq!(route.scope, "profiles:write");
        assert!(route.requires_idempotency);
        assert!(compatibility::resolve("GET", "/api/v1/user/delete").is_none());
    }

    #[test]
    fn json_object_body_rejects_duplicate_and_escaped_duplicate_fields() {
        for body in [r#"{"user_ids":["first"],"user_ids":["second"]}"#,r#"{"user_ids":["first"],"user_\u0069ds":["second"]}"#] {
            let request=Request{method:"POST".into(),path:"/api/v1/user/delete".into(),query:String::new(),body:body.into(),
                content_type:Some("application/json".into()),origin:None,host:None,auth:None,if_match:None,idempotency_key:None};
            assert!(parse_body(&request).is_err(),"Duplicate field spelling must not silently choose a different deletion target");
        }
    }

    #[test]
    fn compatibility_delete_rejects_ambiguous_batches_before_any_execution() {
        use compatibility::{Command, Resource};
        for input in [
            serde_json::json!({}),
            serde_json::json!({"user_ids":null}),
            serde_json::json!({"user_ids":"all"}),
            serde_json::json!({"user_ids":[]}),
            serde_json::json!({"user_ids":["a","a"]}),
            serde_json::json!({"user_ids":[1]}),
            serde_json::json!({"user_ids":[""]}),
            serde_json::json!({"user_ids":["bad/id"]}),
            serde_json::json!({"user_ids":["a"],"force":true}),
            serde_json::json!({"user_ids":["a"],"server":{"url":"remote"}}),
            serde_json::json!({"user_ids":vec!["a";101]}),
        ] {
            assert!(Command::parse(&Resource::Delete, input, "").is_err());
        }
        assert!(Command::parse(
            &Resource::Delete,
            serde_json::json!({"user_ids":["a"]}),
            "force=1"
        )
        .is_err());
        let command = Command::parse(
            &Resource::Delete,
            serde_json::json!({"user_ids":["a","b"]}),
            "",
        )
        .unwrap();
        assert!(command.mutates());
        assert!(!command.automation());
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn compatibility_delete_uses_native_trash_precise_results_and_restore_safe_replay() {
        let _env = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-compat-delete");
        let agent = crate::ipc::Agent::new().await.unwrap();
        let db = sqlx::SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new().filename(crate::paths::db_path()),
        )
        .await
        .unwrap();
        use futures_util::FutureExt;
        let result=std::panic::AssertUnwindSafe(async {
            let reader=create_token(&agent,"reader",&["profiles:read"]).await;
            let writer=create_token(&agent,"writer",&["profiles:write"]).await;
            let persona=agent.dispatch_public("personas.list",serde_json::json!({})).await.unwrap()[0]["id"].as_str().unwrap().to_owned();
            let mut ids=Vec::new();
            for name in ["Native trash target","Keep sibling","Injected failure"] {
                ids.push(agent.dispatch_public("profiles.upsert",profile_input(name,&persona,None)).await.unwrap()["id"].as_str().unwrap().to_owned());
            }
            let original=agent.dispatch_public("profiles.get",serde_json::json!({"id":ids[0]})).await.unwrap();
            let dir=crate::paths::profile_dir(&ids[0]);std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("retained.txt"),b"RETAINED_BROWSER_DATA").unwrap();
            let input=serde_json::json!({"user_ids":[ids[0],"missing-local-id",ids[2]]});
            let headers=[("Idempotency-Key","delete-once")];
            assert!(request(agent.clone(),"POST","/api/v1/user/delete",&reader,Some(input.clone()),&headers).await.starts_with("HTTP/1.1 403"));
            assert!(request(agent.clone(),"POST","/api/v1/user/delete",&writer,Some(input.clone()),&[]).await.starts_with("HTTP/1.1 400"));
            // Fail one real SQLite soft-delete; the adapter must not leak the
            // database message, silently skip it or destroy the sibling record.
            sqlx::query("CREATE TRIGGER fixture_delete_failure BEFORE UPDATE OF deleted_at ON profiles WHEN OLD.name='Injected failure' BEGIN SELECT RAISE(ABORT,'PRIVATE_DELETE_FAILURE'); END").execute(&db).await.unwrap();
            let first=request(agent.clone(),"POST","/api/v1/user/delete",&writer,Some(input.clone()),&headers).await;
            assert!(first.starts_with("HTTP/1.1 200"));
            let receipt=response_body(&first);
            assert_eq!(receipt["data"]["state"],"partial");assert_eq!(receipt["data"]["deleted"],1);
            assert_eq!(receipt["data"]["results"][0]["state"],"deleted");
            assert_eq!(receipt["data"]["results"][1]["status"],404);
            assert_eq!(receipt["data"]["results"][2]["status"],500);
            assert_eq!(receipt["data"]["results"][2]["code"],"internal_error");
            assert!(!first.contains("PRIVATE_DELETE_FAILURE"));
            assert_eq!(std::fs::read(dir.join("retained.txt")).unwrap(),b"RETAINED_BROWSER_DATA");
            assert!(agent.dispatch_public("profiles.get",serde_json::json!({"id":ids[0]})).await.unwrap().is_null());
            let trash=agent.dispatch_public("profiles.trash",serde_json::json!({})).await.unwrap();
            assert_eq!(trash.as_array().unwrap().len(),1);assert_eq!(trash[0]["id"],ids[0]);
            assert!(!agent.dispatch_public("profiles.get",serde_json::json!({"id":ids[1]})).await.unwrap().is_null());
            assert!(!agent.dispatch_public("profiles.get",serde_json::json!({"id":ids[2]})).await.unwrap().is_null());
            assert_eq!(response_body(&request(agent.clone(),"POST","/api/v1/user/delete",&writer,Some(input.clone()),&headers).await),receipt);
            sqlx::query("DROP TRIGGER fixture_delete_failure").execute(&db).await.unwrap();
            agent.dispatch_public("profiles.restore",serde_json::json!({"id":ids[0]})).await.unwrap();
            assert_eq!(agent.dispatch_public("profiles.get",serde_json::json!({"id":ids[0]})).await.unwrap(),original);
            assert_eq!(response_body(&request(agent.clone(),"POST","/api/v1/user/delete",&writer,Some(input.clone()),&headers).await),receipt,"An old receipt never deletes a restored environment again");
            assert!(!agent.dispatch_public("profiles.get",serde_json::json!({"id":ids[0]})).await.unwrap().is_null());
            assert!(request(agent.clone(),"POST","/api/v1/user/delete",&writer,Some(serde_json::json!({"user_ids":[ids[1]]})),&headers).await.starts_with("HTTP/1.1 409"));
            let legacy=rotate_legacy_token().unwrap();
            let access=ApiAccess::new(&api_token_hash(&legacy),vec!["profiles:write"]);access.check(&agent).await.unwrap();
            assert_eq!(ApiAccess::new(&api_token_hash(&legacy),vec!["cookies:write"]).check(&agent).await.unwrap_err().downcast_ref::<crate::ipc::Coded>().unwrap().code,"api.insufficientScope");
            let fresh=[("Idempotency-Key","legacy-delete")];
            let data=response_body(&request(agent.clone(),"POST","/api/v1/user/delete",&legacy,Some(serde_json::json!({"user_ids":[ids[1]]})),&fresh).await);
            assert_eq!(data["data"]["state"],"applied");
            rotate_legacy_token().unwrap();
            assert_eq!(access.check(&agent).await.unwrap_err().downcast_ref::<crate::ipc::Coded>().unwrap().code,"api.unauthenticated");
        }).catch_unwind().await;
        db.close().await;
        agent.close_for_tests().await;
        if let Err(error) = result {
            std::panic::resume_unwind(error)
        }
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn compatibility_delete_rechecks_authority_and_coalesces_simultaneous_receipts() {
        let _env = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-compat-delete-auth");
        let agent = crate::ipc::Agent::new().await.unwrap();
        use futures_util::FutureExt;
        let result = std::panic::AssertUnwindSafe(async {
            let token = agent
                .dispatch_public(
                    "localApi.tokens.create",
                    serde_json::json!({"name":"writer","scopes":["profiles:write"]}),
                )
                .await
                .unwrap();
            let secret = token["token"].as_str().unwrap();
            let persona = agent
                .dispatch_public("personas.list", serde_json::json!({}))
                .await
                .unwrap()[0]["id"]
                .as_str()
                .unwrap()
                .to_owned();
            let id = agent
                .dispatch_public(
                    "profiles.upsert",
                    profile_input("Parallel trash", &persona, None),
                )
                .await
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned();
            let input = serde_json::json!({"user_ids":[id]});
            let headers = [("Idempotency-Key", "parallel-delete")];
            let (a, b) = tokio::join!(
                request(
                    agent.clone(),
                    "POST",
                    "/api/v1/user/delete",
                    secret,
                    Some(input.clone()),
                    &headers
                ),
                request(
                    agent.clone(),
                    "POST",
                    "/api/v1/user/delete",
                    secret,
                    Some(input.clone()),
                    &headers
                )
            );
            assert!([&a, &b]
                .iter()
                .all(|r| r.starts_with("HTTP/1.1 200") || r.starts_with("HTTP/1.1 409")));
            let receipt = response_body(
                &request(
                    agent.clone(),
                    "POST",
                    "/api/v1/user/delete",
                    secret,
                    Some(input.clone()),
                    &headers,
                )
                .await,
            );
            assert_eq!(receipt["data"]["deleted"], 1);
            agent
                .dispatch_public("profiles.restore", serde_json::json!({"id":id}))
                .await
                .unwrap();
            agent
                .dispatch_public(
                    "localApi.tokens.revoke",
                    serde_json::json!({"id":token["id"]}),
                )
                .await
                .unwrap();
            let command =
                compatibility::Command::parse(&compatibility::Resource::Delete, input.clone(), "")
                    .unwrap();
            assert_eq!(
                command
                    .execute(&agent, &api_token_hash(secret), false, None)
                    .await
                    .err()
                    .unwrap()
                    .downcast_ref::<crate::ipc::Coded>()
                    .unwrap()
                    .code,
                "api.unauthenticated"
            );
            assert!(request(
                agent.clone(),
                "POST",
                "/api/v1/user/delete",
                secret,
                Some(input),
                &headers
            )
            .await
            .starts_with("HTTP/1.1 401"));
            assert!(!agent
                .dispatch_public("profiles.get", serde_json::json!({"id":id}))
                .await
                .unwrap()
                .is_null());
        })
        .catch_unwind()
        .await;
        agent.close_for_tests().await;
        if let Err(error) = result {
            std::panic::resume_unwind(error)
        }
    }

    #[test]
    fn compatibility_cookie_reads_need_export_grant_and_never_mutate() {
        let route = compatibility::resolve("GET", "/api/v1/browser/cookies").expect("Cookie compatibility route");
        assert_eq!(route.scope, "cookies:export");
        assert!(!scope_allowed(&["*".into()], route.scope));
        assert!(!scope_allowed(&["profiles:read".into(), "cookies:read".into()], route.scope));
        for raw in ["user_id=fixture", "user_id=fixture&urls=https%3A%2F%2Fshop.example.test%2Fcart%2F"] {
            let command = compatibility::Command::parse(&compatibility::Resource::Cookies, serde_json::json!({}), raw).unwrap();
            assert!(!command.mutates(), "Plaintext cookies must never enter durable replay storage");
            assert!(!command.automation());
        }
        for raw in ["", "user_id=fixture&urls=", "user_id=fixture&urls=https%3A%2F%2Fuser%3Asecret%40example.test", "user_id=fixture&urls=file%3A%2F%2F%2Ftmp%2Fcookie", "user_id=fixture&urls=https%3A%2F%2Fexample.test%2F%0A", "user_id=fixture&urls=https%3A%2F%2Fexample.test,,https%3A%2F%2Fpeer.test", "user_id=fixture&urls=https%3A%2F%2Fexample.test&urls=https%3A%2F%2Fpeer.test", "user_id=fixture&start_if_closed=true", "user_id=fixture&token=secret"] {
            assert!(compatibility::Command::parse(&compatibility::Resource::Cookies, serde_json::json!({}), raw).is_err());
        }
        let long = "https://shop.example.test/".to_owned() + &"a".repeat(1700);
        let raw = form_urlencoded::Serializer::new(String::new()).append_pair("user_id", "fixture").append_pair("urls", &long).finish();
        assert!(compatibility::Command::parse(&compatibility::Resource::Cookies, serde_json::json!({}), &raw).is_ok(), "A valid URL is not silently restricted to the old generic 1KiB query-value limit");
        let raw = form_urlencoded::Serializer::new(String::new()).append_pair("user_id", "fixture").append_pair("urls", &vec![long;8].join(",")).finish();
        assert!(compatibility::Command::parse(&compatibility::Resource::Cookies, serde_json::json!({}), &raw).is_err(), "The total URL query remains bounded below the HTTP head limit");
        assert!(compatibility::resolve("POST", "/api/v1/browser/cookies").is_none());
    }

    #[test]
    fn compatibility_routes_are_finite_and_automation_is_a_new_grant() {
        for (method, path, scope) in [
            ("GET", "/status", "status:read"),
            ("GET", "/api/v1/status", "status:read"),
            ("GET", "/api/v1/browser/start", "profiles:start"),
            ("GET", "/api/v1/browser/stop", "profiles:stop"),
            ("GET", "/api/v1/browser/active", "profiles:read"),
            ("GET", "/api/v1/user/list", "profiles:read"),
            ("GET", "/api/v1/group/list", "profile-groups:read"),
            ("POST", "/api/v1/group/create", "profile-groups:write"),
            ("POST", "/api/v1/user/delete", "profiles:write"),
        ] {
            assert_eq!(compatibility::resolve(method, path).unwrap().scope, scope);
            assert!(resolve_endpoint(method, path).is_none());
        }
        assert_eq!(compatibility::resolve("POST", "/api/v2/browser-profile/delete-cache").unwrap().scope,"sites:clear");
        assert!(compatibility::resolve("GET", "/api/v2/browser-profile/delete-cache").is_none());
        assert!(compatibility::resolve("GET", "/v1/status").is_none());
        assert!(!scope_allowed(&["*".into()], "profiles:automation"));
        validate_api_scopes(&["profiles:automation".into()]).unwrap();
        for raw in [
            "page=0",
            "page_size=201",
            "page=2&page=3",
            "group_id=%2Fbad",
            "user_sort=broken",
            "launch_args=[]",
        ] {
            assert!(
                compatibility::Command::parse(
                    &compatibility::Resource::Profiles,
                    serde_json::json!({}),
                    raw
                )
                .is_err(),
                "{raw}"
            );
        }
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn compatibility_groups_pages_and_writes_share_native_services() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-compat-groups");
        let agent = crate::ipc::Agent::new().await.unwrap();
        use futures_util::FutureExt;
        let result=std::panic::AssertUnwindSafe(async {
        let created=agent.dispatch_public("localApi.tokens.create",serde_json::json!({"name":"compat","scopes":["status:read","profiles:read","profile-groups:read","profile-groups:write"]})).await.unwrap();
        let token=created["token"].as_str().unwrap();
        let legacy=rotate_legacy_token().unwrap();
        assert!(get(agent.clone(),"/api/v1/group/list",&legacy).await.starts_with("HTTP/1.1 403"));
        let before=response_body(&get(agent.clone(),"/api/v1/group/list",token).await);
        let body=serde_json::json!({"group_name":"Research","expected_revision":before["data"]["revision"]});
        assert!(request(agent.clone(),"POST","/api/v1/group/create",token,Some(body.clone()),&[]).await.starts_with("HTTP/1.1 400"));
        let headers=[("Idempotency-Key","compat-group")];
        let reply=request(agent.clone(),"POST","/api/v1/group/create",token,Some(body.clone()),&headers).await;
        assert!(reply.starts_with("HTTP/1.1 200"),"{reply}");
        let group=response_body(&reply);
        assert_eq!(group["code"],0);
        assert_eq!(response_body(&request(agent.clone(),"POST","/api/v1/group/create",token,Some(body.clone()),&headers).await),group);
        assert!(request(agent.clone(),"POST","/api/v1/group/create",token,Some(serde_json::json!({"group_name":"Other","expected_revision":0})),&headers).await.starts_with("HTTP/1.1 409"));
        let native=agent.dispatch_public("profileGroups.list",serde_json::json!({})).await.unwrap();
        assert_eq!(native["groups"][0]["id"],group["data"]["group_id"]);
        let persona=agent.dispatch_public("personas.list",serde_json::json!({})).await.unwrap()[0]["id"].as_str().unwrap().to_owned();
        let mut ids=Vec::new();
        for name in ["Charlie","Bravo","Alpha"] {ids.push(agent.dispatch_public("profiles.upsert",profile_input(name,&persona,None)).await.unwrap()["id"].as_str().unwrap().to_owned());}
        agent.dispatch_public("profileGroups.edit",serde_json::json!({"edit":{"expected_revision":agent.dispatch_public("profileGroups.list",serde_json::json!({})).await.unwrap()["revision"],"change":{"action":"assign","profile_ids":[ids[0]],"group_id":group["data"]["group_id"]}}})).await.unwrap();
        let url=format!("/api/v1/user/list?group_id={}&page_size=1",group["data"]["group_id"].as_str().unwrap());
        let rows=response_body(&get(agent.clone(),&url,token).await);
        assert_eq!(rows["data"]["list"][0]["user_id"],ids[0]);
        for group_id in ["0",""] {let rows=response_body(&get(agent.clone(),&format!("/api/v1/user/list?group_id={group_id}&page_size=2"),token).await);assert_eq!(rows["data"]["list"].as_array().unwrap().len(),2);assert!(rows["data"]["list"].as_array().unwrap().iter().all(|row|row["user_id"]!=ids[0]));}
        let a=response_body(&get(agent.clone(),"/api/v1/user/list?page_size=1",token).await);
        let b=response_body(&get(agent.clone(),"/api/v1/user/list?page_size=1&page=2",token).await);
        assert_ne!(a["data"]["list"][0]["user_id"],b["data"]["list"][0]["user_id"]);
        assert!(a["data"]["list"][0]["created_time"].as_i64().unwrap()>0);
        assert_eq!(response_body(&get(agent.clone(),"/api/v1/status",token).await)["code"],0);
        assert!(request(agent.clone(),"GET","/status",token,None,&[("Origin","https://fixture.invalid")]).await.starts_with("HTTP/1.1 403"));
        assert!(request(agent.clone(),"GET","/status",token,None,&[("Host","fixture.invalid")]).await.starts_with("HTTP/1.1 403"));
        agent.dispatch_public("localApi.tokens.revoke",serde_json::json!({"id":created["id"]})).await.unwrap();
        assert!(get(agent.clone(),"/status",token).await.starts_with("HTTP/1.1 401"));
        }).catch_unwind().await;
        agent.close_for_tests().await;
        if let Err(error) = result {
            std::panic::resume_unwind(error)
        }
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn compatibility_replay_rechecks_revocation_expiry_and_scope_after_admission() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-compat-replay-authority");
        let agent = crate::ipc::Agent::new().await.unwrap();
        let db = sqlx::SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new().filename(crate::paths::db_path()),
        )
        .await
        .unwrap();
        use futures_util::FutureExt;
        let result = std::panic::AssertUnwindSafe(async {
            let mut observed = Vec::new();
            for (label, trigger, expected) in [
                ("revoked", "CREATE TRIGGER fixture_replay_authority AFTER UPDATE OF last_used_at ON api_tokens WHEN NEW.name='revoked' BEGIN UPDATE api_tokens SET revoked_at=1 WHERE id=NEW.id; END", 401),
                ("expired", "CREATE TRIGGER fixture_replay_authority AFTER UPDATE OF last_used_at ON api_tokens WHEN NEW.name='expired' BEGIN UPDATE api_tokens SET expires_at=1 WHERE id=NEW.id; END", 401),
                ("scope-changed", "CREATE TRIGGER fixture_replay_authority AFTER UPDATE OF last_used_at ON api_tokens WHEN NEW.name='scope-changed' BEGIN UPDATE api_tokens SET scopes='[\"profiles:read\"]' WHERE id=NEW.id; END", 403),
                ("extra-scope-changed", "CREATE TRIGGER fixture_replay_authority AFTER UPDATE OF last_used_at ON api_tokens WHEN NEW.name='extra-scope-changed' BEGIN UPDATE api_tokens SET scopes='[\"profiles:start\"]' WHERE id=NEW.id; END", 403),
            ] {
                let lifecycle = label == "extra-scope-changed";
                let scopes = if lifecycle { vec!["profiles:start", "profiles:automation"] } else { vec!["profile-groups:write"] };
                let credential = agent.dispatch_public("localApi.tokens.create", serde_json::json!({
                    "name":label,"scopes":scopes
                })).await.unwrap();
                let token = credential["token"].as_str().unwrap();
                let revision = agent.dispatch_public("profileGroups.list", serde_json::json!({})).await.unwrap()["revision"].clone();
                let (method, path, input, first_status) = if lifecycle {
                    ("GET", "/api/v1/browser/start?user_id=missing-fixture", None, 404)
                } else {
                    ("POST", "/api/v1/group/create", Some(serde_json::json!({"group_name":label,"expected_revision":revision})), 200)
                };
                let headers = [("Idempotency-Key", label)];
                let first = request(agent.clone(), method, path, token, input.clone(), &headers).await;
                assert!(first.starts_with(&format!("HTTP/1.1 {first_status}")), "{}", first.lines().next().unwrap());
                assert_eq!(response_body(&request(agent.clone(), method, path, token,
                    input.clone(), &headers).await), response_body(&first), "Ordinary replay still returns the exact receipt");
                let saved = agent.dispatch_public("profileGroups.list", serde_json::json!({})).await.unwrap();
                let hash = api_token_hash(token);
                let durable: String = sqlx::query_scalar("SELECT response_body FROM api_idempotency WHERE token_hash=? AND request_key=?")
                    .bind(&hash).bind(label).fetch_one(&db).await.unwrap();
                sqlx::query("UPDATE api_tokens SET last_used_at=NULL WHERE token_hash=?").bind(&hash).execute(&db).await.unwrap();
                // Observation happens after initial HTTP authentication and
                // before replay. No scheduler timing or production hook.
                sqlx::query(trigger).execute(&db).await.unwrap();
                let replay = request(agent.clone(), method, path, token, input, &headers).await;
                sqlx::query("DROP TRIGGER fixture_replay_authority").execute(&db).await.unwrap();
                assert!(agent.authenticate_api_token(token).await.unwrap()
                    .is_none_or(|scopes| !scope_allowed(&scopes, if lifecycle {"profiles:automation"} else {"profile-groups:write"})), "The fixture changed real current authority");
                assert_eq!(agent.dispatch_public("profileGroups.list", serde_json::json!({})).await.unwrap(), saved);
                let retained: String = sqlx::query_scalar("SELECT response_body FROM api_idempotency WHERE token_hash=? AND request_key=?")
                    .bind(&hash).bind(label).fetch_one(&db).await.unwrap();
                assert_eq!(retained, durable, "Denied replay preserves the original receipt and never repeats its write");
                observed.push((label, expected, replay));
            }
            for (label, expected, response) in observed {
                assert!(response.starts_with(&format!("HTTP/1.1 {expected}")), "{label}: replay must recheck current authority, got {}", response.lines().next().unwrap());
                assert_ne!(response_body(&response)["code"], 0, "A denied receipt is not compatibility success");
            }
        }).catch_unwind().await;
        db.close().await;
        agent.close_for_tests().await;
        if let Err(error) = result {
            std::panic::resume_unwind(error)
        }
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn compatibility_get_mutations_and_automation_never_inherit_read_authority() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-compat-lifecycle");
        let agent = crate::ipc::Agent::new().await.unwrap();
        use futures_util::FutureExt;
        let result = std::panic::AssertUnwindSafe(async {
            let make = |scope: &str| serde_json::json!({"name":scope,"scopes":[scope]});
            let reader = agent
                .dispatch_public("localApi.tokens.create", make("profiles:read"))
                .await
                .unwrap()["token"]
                .as_str()
                .unwrap()
                .to_owned();
            let starter = agent
                .dispatch_public("localApi.tokens.create", make("profiles:start"))
                .await
                .unwrap()["token"]
                .as_str()
                .unwrap()
                .to_owned();
            let stopper = agent
                .dispatch_public("localApi.tokens.create", make("profiles:stop"))
                .await
                .unwrap()["token"]
                .as_str()
                .unwrap()
                .to_owned();
            let persona = agent
                .dispatch_public("personas.list", serde_json::json!({}))
                .await
                .unwrap()[0]["id"]
                .as_str()
                .unwrap()
                .to_owned();
            let id = agent
                .dispatch_public("profiles.upsert", profile_input("Fixture", &persona, None))
                .await
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned();
            let start = format!("/api/v1/browser/start?user_id={id}");
            let stop = format!("/api/v1/browser/stop?user_id={id}");
            assert!(get(agent.clone(), &start, &reader)
                .await
                .starts_with("HTTP/1.1 403"));
            assert!(get(agent.clone(), &start, &starter)
                .await
                .starts_with("HTTP/1.1 403"));
            assert!(get(agent.clone(), &format!("{start}&cdp=0"), &starter)
                .await
                .starts_with("HTTP/1.1 400"));
            assert!(get(agent.clone(), &stop, &stopper)
                .await
                .starts_with("HTTP/1.1 400"));
            let headers = [("Idempotency-Key", "compat-stop")];
            let stopped = request(agent.clone(), "GET", &stop, &stopper, None, &headers).await;
            assert_eq!(response_body(&stopped)["data"]["stopped"], false);
            assert_eq!(
                response_body(
                    &request(agent.clone(), "GET", &stop, &stopper, None, &headers).await
                ),
                response_body(&stopped)
            );
            let active = response_body(
                &get(
                    agent.clone(),
                    &format!("/api/v1/browser/active?user_id={id}"),
                    &reader,
                )
                .await,
            );
            assert_eq!(active["data"]["status"], "Inactive");
            assert!(
                get(agent.clone(), &format!("{start}&launch_args=[]"), &starter)
                    .await
                    .starts_with("HTTP/1.1 400")
            );
        })
        .catch_unwind()
        .await;
        agent.close_for_tests().await;
        if let Err(error) = result {
            std::panic::resume_unwind(error)
        }
    }

    #[test]
    fn compatibility_settings_are_opt_in_for_existing_installations() {
        let old: crate::store::LocalApiSettings =
            serde_json::from_value(serde_json::json!({"enabled":true,"port":35000})).unwrap();
        let value = serde_json::to_value(old).unwrap();
        assert_eq!(value["compatibility_enabled"], false);
        assert_eq!(value["compatibility_port"], 50325);
    }

    struct TestHome {
        _directory: crate::tmp::TempDir,
        previous_home: Option<OsString>,
        previous_core: Option<OsString>,
        previous_api_port: Option<OsString>,
    }

    impl TestHome {
        fn new(tag: &str) -> Self {
            let directory = crate::tmp::TempDir::new(tag);
            let previous_home = std::env::var_os("FURY_HOME");
            let previous_core = std::env::var_os("FURY_CORE");
            let previous_api_port = std::env::var_os("FURY_API_PORT");
            // SAFETY: each test holds crate::ENV for the lifetime of this value.
            unsafe {
                std::env::set_var("FURY_HOME", &*directory);
                std::env::remove_var("FURY_CORE");
                std::env::remove_var("FURY_API_PORT");
            }
            Self {
                _directory: directory,
                previous_home,
                previous_core,
                previous_api_port,
            }
        }
    }

    impl Drop for TestHome {
        fn drop(&mut self) {
            // SAFETY: the test still holds crate::ENV while this guard drops.
            unsafe {
                match self.previous_home.take() {
                    Some(value) => std::env::set_var("FURY_HOME", value),
                    None => std::env::remove_var("FURY_HOME"),
                }
                match self.previous_core.take() {
                    Some(value) => std::env::set_var("FURY_CORE", value),
                    None => std::env::remove_var("FURY_CORE"),
                }
                match self.previous_api_port.take() {
                    Some(value) => std::env::set_var("FURY_API_PORT", value),
                    None => std::env::remove_var("FURY_API_PORT"),
                }
            }
        }
    }

    async fn get(
        agent: std::sync::Arc<crate::ipc::Agent>,
        path: &str,
        token: &str,
    ) -> String {
        request(agent, "GET", path, token, None, &[]).await
    }

    async fn request(
        agent: std::sync::Arc<crate::ipc::Agent>,
        method: &str,
        path: &str,
        token: &str,
        body: Option<serde_json::Value>,
        headers: &[(&str, &str)],
    ) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let client = TcpStream::connect(address).await.unwrap();
        let (server, _) = listener.accept().await.unwrap();
        let compatibility=path=="/status" || path.starts_with("/api/");
        let task = tokio::spawn(handle_for_listener(server, agent, compatibility));
        let mut client = client;
        let body = body.map(|body| serde_json::to_string(&body).unwrap()).unwrap_or_default();
        let host = headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("host"))
            .map(|(_, value)| (*value).to_owned()).unwrap_or_else(|| format!("127.0.0.1:{}", address.port()));
        let mut raw = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n"
        );
        if !body.is_empty() {
            raw.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body.len()));
        }
        for (name, value) in headers {
            if !name.eq_ignore_ascii_case("host") { raw.push_str(&format!("{name}: {value}\r\n")); }
        }
        raw.push_str("\r\n");
        raw.push_str(&body);
        client.write_all(raw.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        task.await.unwrap().unwrap();
        String::from_utf8(response).unwrap()
    }

    fn response_body(response: &str) -> serde_json::Value {
        serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    fn response_header<'a>(response: &'a str, name: &str) -> Option<&'a str> {
        response.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    fn profile_input(name: &str, persona_id: &str, proxy_id: Option<&str>) -> serde_json::Value {
        serde_json::json!({
            "id": "", "project_id": null, "name": name, "notes": "", "tags": [],
            "status": "", "persona_id": persona_id, "fp_seed": 0, "proxy": null,
            "proxy_id": proxy_id, "proxy_pool_id": null, "timezone": null,
            "languages": null, "overrides": {}, "blocklists": [], "start_urls": [],
            "allow_no_proxy": false, "last_opened_at": null
        })
    }

    async fn create_token(
        agent: &std::sync::Arc<crate::ipc::Agent>,
        name: &str,
        scopes: &[&str],
    ) -> String {
        let scopes = scopes.iter().map(|scope| (*scope).to_owned()).collect::<Vec<_>>();
        agent.dispatch_public("localApi.tokens.create", serde_json::json!({
            "name": name, "scopes": scopes, "expires_in_days": 90
        })).await.unwrap()["token"].as_str().unwrap().to_owned()
    }

    #[test]
    fn identity_reset_http_requires_new_scope_separate_consent_owner_and_preserves_replay_data() {
        let _guard = crate::ENV.lock().unwrap_or_else(|error|error.into_inner());
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let _home=TestHome::new("http-identity-reset");
            let agent=crate::ipc::Agent::new().await.unwrap();
            use futures_util::FutureExt;
            let result=std::panic::AssertUnwindSafe(async {
                let writer=create_token(&agent,"old writer", &["profiles:write"]).await;
                let first=create_token(&agent,"reset first", &["profiles:reset"]).await;
                let second=create_token(&agent,"reset second", &["profiles:reset"]).await;
                let legacy=rotate_legacy_token().unwrap();
                assert!(!scope_allowed(&["*".into()],"profiles:reset"));
                let persona=agent.dispatch_public("personas.list",serde_json::json!({})).await.unwrap()[0]["id"].as_str().unwrap().to_owned();
                let id=agent.dispatch_public("profiles.upsert",profile_input("Reset fixture",&persona,None)).await.unwrap()["id"].as_str().unwrap().to_owned();
                let dir=crate::paths::profile_dir(&id);
                std::fs::create_dir_all(&dir).unwrap();std::fs::write(dir.join("cookie-data"),b"OLD OWNED DATA").unwrap();
                let native=format!("/v1/profiles/{id}/identity");
                let compatibility="/api/v2/browser-profile/new-identity";
                let preview=serde_json::json!({"action":"preview","request_id":uuid::Uuid::now_v7().to_string()});
                let headers=[("Idempotency-Key","reset-preview")];
                for token in [&writer,&legacy] {
                    assert!(request(agent.clone(),"POST",&native,token,Some(preview.clone()),&headers).await.starts_with("HTTP/1.1 403"));
                }
                assert!(request(agent.clone(),"POST",&native,&first,Some(preview.clone()),&[]).await.starts_with("HTTP/1.1 400"));
                let missing=request(agent.clone(),"POST",compatibility,&first,Some(serde_json::json!({"profile_id":id})),&[("Idempotency-Key","no-reset-consent")]).await;
                assert_eq!(response_body(&missing)["error_code"],"identity.resetConfirmationRequired");
                let reply=request(agent.clone(),"POST",&native,&first,Some(preview.clone()),&headers).await;
                assert!(reply.starts_with("HTTP/1.1 200"),"{reply}");
                let plan=response_body(&reply)["data"].clone();
                assert_eq!(plan["reset"]["phase"],"prepared");
                let status=serde_json::json!({"profile_id":id,"action":"status"});
                let status_reply=request(agent.clone(),"POST",compatibility,&first,Some(status.clone()),&[]).await;
                assert!(status_reply.starts_with("HTTP/1.1 200"),"{status_reply}");
                assert_eq!(response_body(&status_reply)["data"]["records"][0]["reset"]["phase"],"prepared");
                assert_eq!(std::fs::read(dir.join("cookie-data")).unwrap(),b"OLD OWNED DATA");
                let body=serde_json::json!({"profile_id":id,"action":"confirm","confirmation":{
                    "operation_id":plan["plan"]["operation_id"],"expected_version":plan["plan"]["expected_version"],
                    "data_version":plan["reset"]["version"],"ack":true,"erase_data":true}});
                let cross=request(agent.clone(),"POST",compatibility,&second,Some(body.clone()),&[("Idempotency-Key","cross-token")]).await;
                assert!(cross.starts_with("HTTP/1.1 403"),"{cross}");
                assert_eq!(response_body(&cross)["error_code"],"identity.ownerChanged");
                let other=response_body(&request(agent.clone(),"POST",&native,&second,Some(serde_json::json!({"action":"status"})),&[]).await);
                assert_eq!(other["data"]["records"],serde_json::json!([]));
                let mut no_ack=body.clone();no_ack["confirmation"]["erase_data"]=serde_json::json!(false);
                assert_eq!(response_body(&request(agent.clone(),"POST",compatibility,&first,Some(no_ack),&[("Idempotency-Key","deny-erasure")]).await)["error_code"],"identity.resetConfirmationRequired");
                let applied=request(agent.clone(),"POST",compatibility,&first,Some(body.clone()),&[("Idempotency-Key","confirm-reset")]).await;
                assert!(applied.starts_with("HTTP/1.1 200"),"{applied}");
                assert_eq!(response_body(&applied)["data"]["mode"],"reset");assert!(!dir.exists());
                let status_reply=request(agent.clone(),"POST",compatibility,&first,Some(status),&[]).await;
                assert_eq!(response_body(&status_reply)["data"]["records"][0]["reset"]["phase"],"applied");
                std::fs::create_dir_all(&dir).unwrap();std::fs::write(dir.join("new-login"),b"KEEP NEW DATA").unwrap();
                let replay=request(agent.clone(),"POST",compatibility,&first,Some(body.clone()),&[("Idempotency-Key","confirm-reset")]).await;
                assert_eq!(response_body(&replay),response_body(&applied));
                let mut native_confirm=body.clone();native_confirm.as_object_mut().unwrap().remove("profile_id");
                let replay_native=request(agent.clone(),"POST",&native,&first,Some(native_confirm),&[("Idempotency-Key","native-same-operation")]).await;
                assert_eq!(response_body(&replay_native)["data"],response_body(&applied)["data"]);
                assert_eq!(std::fs::read(dir.join("new-login")).unwrap(),b"KEEP NEW DATA");
                let tokens=agent.dispatch_public("localApi.tokens.list",serde_json::json!({})).await.unwrap();
                let token_id=tokens.as_array().unwrap().iter().find(|value|value["name"]=="reset first").unwrap()["id"].clone();
                agent.dispatch_public("localApi.tokens.revoke",serde_json::json!({"id":token_id})).await.unwrap();
                assert!(request(agent.clone(),"POST",&native,&first,Some(preview),&headers).await.starts_with("HTTP/1.1 401"));
            }).catch_unwind().await;
            agent.close_for_tests().await;
            if let Err(error)=result { std::panic::resume_unwind(error); }
        });
    }

    async fn get_listener(port: u16, path: &str, token: &str) -> String {
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client
            .write_all(
                format!(
                    "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        String::from_utf8(response).unwrap()
    }

    #[test]
    fn tokens_compare_without_leaking_where_they_differ() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }

    #[test]
    fn scoped_tokens_have_256_bits_of_entropy_and_a_separate_hash() {
        let token = new_api_token();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let hash = api_token_hash(&token);
        assert_eq!(hash.len(), 64);
        assert_ne!(hash, token);
        assert!(constant_time_eq(hash.as_bytes(), api_token_hash(&token).as_bytes()));
    }

    #[test]
    fn etags_preserve_secret_and_visible_conflicts_without_exposing_bare_hashes() {
        let resource = serde_json::json!({
            "id": "proxy-id", "name": "Residential", "kind": "http",
            "host": "proxy.example", "port": 8080,
            "username": "account", "password": "guessable-one",
            "rotate_url": "https://rotate.example/?token=guessable-rotation",
            "checker_url": "https://check.example/?key=guessable-checker"
        });
        let secret_changed = serde_json::json!({
            "id": "proxy-id", "name": "Residential", "kind": "http",
            "host": "proxy.example", "port": 8080,
            "username": "account", "password": "guessable-two",
            "rotate_url": "https://rotate.example/?token=other-rotation",
            "checker_url": "https://check.example/?key=other-checker"
        });
        assert_ne!(resource_etag(&resource), resource_etag(&secret_changed));
        assert_eq!(resource_etag(&resource), resource_etag(&resource));
        assert_ne!(resource_etag(&resource), format!("\"{}\"", sha256_hex(&serde_json::to_vec(&resource).unwrap())));
        let visible_changed = serde_json::json!({
            "id": "proxy-id", "name": "Residential renamed", "kind": "http",
            "host": "proxy.example", "port": 8080,
            "username": "account", "password": "guessable-one",
            "rotate_url": "https://rotate.example/?token=guessable-rotation",
            "checker_url": "https://check.example/?key=guessable-checker"
        });
        assert_ne!(resource_etag(&resource), resource_etag(&visible_changed));

        let profile = serde_json::json!({"id":"profile-id","proxy":resource});
        let changed_nested_secret = serde_json::json!({"id":"profile-id","proxy":secret_changed});
        assert_ne!(resource_etag(&profile), resource_etag(&changed_nested_secret));
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn rotating_and_revoking_the_legacy_token_takes_effect_immediately() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-api-legacy-token");
        let first = rotate_legacy_token().unwrap();
        assert_eq!(legacy_token().unwrap().as_deref(), Some(first.as_str()));
        let second = rotate_legacy_token().unwrap();
        assert_ne!(first, second);
        assert_eq!(legacy_token().unwrap().as_deref(), Some(second.as_str()));
        assert!(revoke_legacy_token().unwrap());
        assert!(legacy_token().unwrap().is_none());
        assert!(!revoke_legacy_token().unwrap());
    }

    #[test]
    fn a_loopback_host_is_accepted_and_a_rebound_name_is_not() {
        // The check as `handle` performs it. A name that resolves to 127.0.0.1
        // would otherwise make this same-origin for a page, which is the whole
        // of DNS rebinding.
        assert!(host_is_loopback("127.0.0.1:35000"));
        assert!(host_is_loopback("localhost:35000"));
        assert!(host_is_loopback("127.0.0.1"));
        assert!(host_is_loopback("[::1]:35000"));
        assert!(!host_is_loopback("api.attacker.example:35000"));
        assert!(!host_is_loopback("fury.local:35000"));
        assert!(!host_is_loopback("localhost:70000"));
        assert!(!host_is_loopback("[::1]attacker"));
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn saturated_api_connections_receive_busy_without_stealing_a_slot() {
        let slots = Arc::new(Semaphore::new(1));
        let held = Arc::clone(&slots).try_acquire_owned().unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (mut server, _) = listener.accept().await.unwrap();

        assert!(acquire_connection(&mut server, &slots)
            .await
            .unwrap()
            .is_none());
        drop(server);
        let mut client = client;
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        assert!(response.starts_with(b"HTTP/1.1 503 Service Unavailable"));
        assert_eq!(slots.available_permits(), 0);
        drop(held);
        assert_eq!(slots.available_permits(), 1);
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn local_api_closes_a_slow_request_with_a_timeout_response() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-api-timeout");
        let agent = crate::ipc::Agent::new().await.unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let client = TcpStream::connect(address).await.unwrap();
        let (server_stream, _) = listener.accept().await.unwrap();
        let request = tokio::spawn(handle(server_stream, agent.clone()));
        let mut response = Vec::new();
        let completed = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            client.into_split().0.read_to_end(&mut response),
        )
        .await;
        assert!(
            completed.is_ok(),
            "a stalled client must not retain the request handler"
        );
        assert!(response.starts_with(b"HTTP/1.1 408 Request Timeout"));
        request.abort();
        let _ = request.await;
        agent.close_for_tests().await;
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn proxy_and_profile_lists_never_return_proxy_secrets() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-api-redaction");
        let agent = crate::ipc::Agent::new().await.unwrap();
        let proxy_id = agent
            .dispatch_public(
                "proxies.upsert",
                serde_json::json!({
                    "id": "", "name": "Fixture proxy", "kind": "http",
                    "host": "proxy.example", "port": 8080,
                    "username": "fixture-user", "password": "fixture-password",
                    "rotate_url": "https://rotate.example/change?token=fixture-rotation-secret",
                    "checker_url": null, "last_ip": null, "last_country": null,
                    "last_timezone": null, "last_location": null
                }),
            )
            .await
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let personas = agent
            .dispatch_public("personas.list", serde_json::json!({}))
            .await
            .unwrap();
        let persona_id = personas[0]["id"].as_str().unwrap();
        agent
            .dispatch_public(
                "profiles.upsert",
                serde_json::json!({
                    "id": "", "project_id": null, "name": "Fixture profile",
                    "notes": "", "tags": [], "status": "", "persona_id": persona_id,
                    "fp_seed": 0, "proxy": null, "proxy_id": proxy_id,
                    "proxy_pool_id": null, "timezone": null, "languages": null,
                    "overrides": {}, "blocklists": [], "start_urls": [],
                    "allow_no_proxy": false, "last_opened_at": null
                }),
            )
            .await
            .unwrap();
        std::fs::write(token_path(), "fixture-token").unwrap();

        for path in ["/v1/proxies", "/v1/profiles"] {
            let response = get(std::sync::Arc::clone(&agent), path, "fixture-token").await;
            assert!(response.contains("Fixture proxy"), "{path}: {response}");
            assert!(!response.contains("fixture-password"), "{path} leaked a password");
            assert!(!response.contains("fixture-rotation-secret"), "{path} leaked a credential URL");
        }
        agent.close_for_tests().await;
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn scoped_api_tokens_enforce_permissions_and_revoke_without_restart() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-api-scoped-token");
        let agent = crate::ipc::Agent::new().await.unwrap();
        use futures_util::FutureExt;
        let result = std::panic::AssertUnwindSafe(async {
            let created = agent
                .dispatch_public(
                    "localApi.tokens.create",
                    serde_json::json!({
                        "name": "status only", "scopes": ["status:read"],
                        "expires_in_days": 90
                    }),
                )
                .await
                .unwrap();
            let secret = created["token"].as_str().unwrap().to_owned();
            let id = created["id"].as_str().unwrap().to_owned();
            assert_eq!(created["scopes"][0], "status:read");
            assert!(
                created.get("last_used_at").is_some(),
                "Token metadata needs explicit unknown usage, not an invented timestamp"
            );

            let listed = agent
                .dispatch_public("localApi.tokens.list", serde_json::json!({}))
                .await
                .unwrap();
            assert!(!listed.to_string().contains(&secret));
            assert_eq!(listed[0]["last_used_at"], serde_json::Value::Null);
            assert!(get(agent.clone(), "/v1/profiles", &secret)
                .await
                .starts_with("HTTP/1.1 403"));
            assert!(get(agent.clone(), "/not-a-route", &secret)
                .await
                .starts_with("HTTP/1.1 404"));
            assert!(get(agent.clone(), "/v1/status?unknown=1", &secret)
                .await
                .starts_with("HTTP/1.1 400"));
            assert!(request(
                agent.clone(),
                "GET",
                "/v1/status",
                &secret,
                None,
                &[("Origin", "https://fixture.invalid")]
            )
            .await
            .starts_with("HTTP/1.1 403"));
            assert_eq!(
                agent
                    .dispatch_public("localApi.tokens.list", serde_json::json!({}))
                    .await
                    .unwrap()[0]["last_used_at"],
                serde_json::Value::Null
            );
            assert!(get(std::sync::Arc::clone(&agent), "/v1/status", &secret)
                .await
                .starts_with("HTTP/1.1 200 OK"));
            let used = agent
                .dispatch_public("localApi.tokens.list", serde_json::json!({}))
                .await
                .unwrap()[0]["last_used_at"]
                .as_i64()
                .unwrap();
            assert!(used >= created["created_at"].as_i64().unwrap());
            assert_eq!(
                response_body(&get(agent.clone(), "/status", &secret).await)["code"],
                0
            );
            let denied = get(std::sync::Arc::clone(&agent), "/v1/profiles", &secret).await;
            assert!(denied.starts_with("HTTP/1.1 403 Forbidden"));
            assert!(denied.contains("insufficient_scope"));

            let origin_denied = request(
                std::sync::Arc::clone(&agent),
                "GET",
                "/v1/status",
                &secret,
                None,
                &[("Origin", "https://example.test")],
            )
            .await;
            assert!(origin_denied.starts_with("HTTP/1.1 403 Forbidden"));
            assert_eq!(response_body(&origin_denied)["code"], "origin_present");
            let rebound_host_denied = request(
                std::sync::Arc::clone(&agent),
                "GET",
                "/v1/status",
                &secret,
                None,
                &[("Host", "api.attacker.example")],
            )
            .await;
            assert!(rebound_host_denied.starts_with("HTTP/1.1 403 Forbidden"));
            assert_eq!(response_body(&rebound_host_denied)["code"], "bad_host");

            agent
                .dispatch_public("localApi.tokens.revoke", serde_json::json!({ "id": id }))
                .await
                .unwrap();
            assert!(get(agent.clone(), "/v1/status", &secret)
                .await
                .starts_with("HTTP/1.1 401 Unauthorized"));
            assert_eq!(
                agent
                    .dispatch_public("localApi.tokens.list", serde_json::json!({}))
                    .await
                    .unwrap()[0]["last_used_at"],
                used
            );
        })
        .catch_unwind()
        .await;
        agent.close_for_tests().await;
        if let Err(error) = result {
            std::panic::resume_unwind(error)
        }
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn v1_rest_crud_uses_keyset_pages_etags_and_idempotent_create() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-api-rest-contract");
        let agent = crate::ipc::Agent::new().await.unwrap();
        let token = rotate_legacy_token().unwrap();
        let persona_id = agent.dispatch_public("personas.list", serde_json::json!({})).await.unwrap()[0]["id"]
            .as_str().unwrap().to_owned();

        let mut ids = Vec::new();
        for name in ["Alpha", "Bravo", "Charlie"] {
            let created = agent.dispatch_public("profiles.upsert", profile_input(name, &persona_id, None)).await.unwrap();
            ids.push(created["id"].as_str().unwrap().to_owned());
        }

        let profile_page = agent.api_profiles_page(&store_page_spec(
            &parse_list_query("limit=2&sort=name", "profiles").unwrap(),
            "profiles",
        )).await.unwrap();
        assert_eq!(profile_page.rows.len(), 2);
        assert!(profile_page.has_more);

        let page_one = request(
            std::sync::Arc::clone(&agent), "GET", "/v1/profiles?limit=2&sort=name", &token, None, &[],
        ).await;
        assert!(page_one.starts_with("HTTP/1.1 200 OK"));
        let first = response_body(&page_one);
        assert_eq!(first["data"].as_array().unwrap().len(), 2);
        let cursor = first["pagination"]["next_cursor"].as_str().unwrap();
        let page_two = request(
            std::sync::Arc::clone(&agent), "GET", &format!("/v1/profiles?limit=2&sort=name&cursor={cursor}"), &token, None, &[],
        ).await;
        let second = response_body(&page_two);
        assert_eq!(second["data"].as_array().unwrap().len(), 1);
        let first_ids = first["data"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap()).collect::<Vec<_>>();
        assert!(!first_ids.contains(&second["data"][0]["id"].as_str().unwrap()));
        let mismatched_cursor = request(
            std::sync::Arc::clone(&agent), "GET",
            &format!("/v1/profiles?limit=2&sort=name&search=Alpha&cursor={cursor}"), &token, None, &[],
        ).await;
        assert!(mismatched_cursor.starts_with("HTTP/1.1 400 Bad Request"));
        assert!(response_body(&mismatched_cursor).get("request_id").is_some());

        let mut create = profile_input("Delta", &persona_id, None);
        create.as_object_mut().unwrap().remove("id");
        let created = request(
            std::sync::Arc::clone(&agent), "POST", "/v1/profiles", &token, Some(create.clone()),
            &[("Idempotency-Key", "profile-create-1")],
        ).await;
        assert!(created.starts_with("HTTP/1.1 201 Created"));
        let created_body = response_body(&created);
        let created_id = created_body["data"]["id"].as_str().unwrap().to_owned();
        let replay = request(
            std::sync::Arc::clone(&agent), "POST", "/v1/profiles", &token, Some(create.clone()),
            &[("Idempotency-Key", "profile-create-1")],
        ).await;
        assert!(replay.starts_with("HTTP/1.1 201 Created"));
        assert_eq!(response_body(&replay), created_body);
        create["name"] = serde_json::json!("Changed payload");
        let conflict = request(
            std::sync::Arc::clone(&agent), "POST", "/v1/profiles", &token, Some(create),
            &[("Idempotency-Key", "profile-create-1")],
        ).await;
        assert!(conflict.starts_with("HTTP/1.1 409 Conflict"));
        assert_eq!(response_body(&conflict)["code"], "idempotency_conflict");

        let detail = get(std::sync::Arc::clone(&agent), &format!("/v1/profiles/{created_id}"), &token).await;
        let etag = response_header(&detail, "ETag").unwrap().to_owned();
        let missing_match = request(
            std::sync::Arc::clone(&agent), "PATCH", &format!("/v1/profiles/{created_id}"), &token,
            Some(serde_json::json!({ "name": "Renamed" })), &[],
        ).await;
        assert!(missing_match.starts_with("HTTP/1.1 428 Precondition Required"));

        let updated = request(
            std::sync::Arc::clone(&agent), "PATCH", &format!("/v1/profiles/{created_id}"), &token,
            Some(serde_json::json!({ "name": "Renamed" })), &[("If-Match", &etag)],
        ).await;
        assert!(updated.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(response_body(&updated)["data"]["name"], "Renamed");
        let stale = request(
            std::sync::Arc::clone(&agent), "PATCH", &format!("/v1/profiles/{created_id}"), &token,
            Some(serde_json::json!({ "name": "Stale write" })), &[("If-Match", &etag)],
        ).await;
        assert!(stale.starts_with("HTTP/1.1 409 Conflict"));
        assert_eq!(response_body(&stale)["code"], "api.versionConflict");
        let after = get(agent.clone(), &format!("/v1/profiles/{created_id}"), &token).await;
        assert_eq!(response_body(&after)["data"]["name"], "Renamed");
        assert_eq!(ids.len(), 3);
        agent.close_for_tests().await;
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn proxy_credentials_are_separate_and_proxy_routes_keep_secrets_redacted() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-api-proxy-credentials");
        let agent = crate::ipc::Agent::new().await.unwrap();
        let proxy_id = agent.dispatch_public("proxies.upsert", serde_json::json!({
            "id": "", "name": "Credential fixture", "kind": "http", "host": "proxy.example", "port": 8080,
            "username": "fixture-user", "password": "fixture-password",
            "rotate_url": "https://rotate.example/change?token=fixture-rotation-secret", "checker_url": null,
            "last_ip": null, "last_country": null, "last_timezone": null, "last_location": null
        })).await.unwrap()["id"].as_str().unwrap().to_owned();
        agent.dispatch_public("proxies.upsert", serde_json::json!({
            "id": "", "name": "Other fixture", "kind": "http", "host": "other.example", "port": 8081,
            "username": null, "password": null, "rotate_url": null, "checker_url": null,
            "last_ip": null, "last_country": null, "last_timezone": null, "last_location": null
        })).await.unwrap();
        let persona_id = agent.dispatch_public("personas.list", serde_json::json!({})).await.unwrap()[0]["id"]
            .as_str().unwrap().to_owned();
        let profile = agent.dispatch_public("profiles.upsert", profile_input("Bound fixture", &persona_id, Some(&proxy_id))).await.unwrap();
        let profile_id = profile["id"].as_str().unwrap().to_owned();

        let read_token = create_token(&agent, "proxy read", &["proxies:read", "profiles:read"]).await;
        let credential_token = create_token(&agent, "credential read", &["proxies:credentials:read"]).await;
        let write_token = create_token(&agent, "proxy write", &["proxies:write"]).await;

        let first_page = request(
            std::sync::Arc::clone(&agent), "GET", "/v1/proxies?limit=1&sort=name", &read_token, None, &[],
        ).await;
        assert!(first_page.starts_with("HTTP/1.1 200 OK"));
        let first_page_body = response_body(&first_page);
        assert_eq!(first_page_body["data"].as_array().unwrap().len(), 1);
        let cursor = first_page_body["pagination"]["next_cursor"].as_str().unwrap();
        let second_page = request(
            std::sync::Arc::clone(&agent), "GET", &format!("/v1/proxies?limit=1&sort=name&cursor={cursor}"), &read_token, None, &[],
        ).await;
        let second_page_body = response_body(&second_page);
        assert_eq!(second_page_body["data"].as_array().unwrap().len(), 1);
        assert_ne!(first_page_body["data"][0]["id"], second_page_body["data"][0]["id"]);
        assert!(second_page_body["pagination"]["next_cursor"].is_null());
        let filtered = request(
            std::sync::Arc::clone(&agent), "GET", "/v1/proxies?kind=http&search=credential", &read_token, None, &[],
        ).await;
        assert_eq!(response_body(&filtered)["data"].as_array().unwrap().len(), 1);

        let proxy = get(std::sync::Arc::clone(&agent), &format!("/v1/proxies/{proxy_id}"), &read_token).await;
        assert!(proxy.starts_with("HTTP/1.1 200 OK"));
        assert!(response_header(&proxy, "ETag").is_some());
        assert!(!proxy.contains("fixture-password"));
        assert!(!proxy.contains("fixture-rotation-secret"));
        let profile = get(std::sync::Arc::clone(&agent), &format!("/v1/profiles/{profile_id}"), &read_token).await;
        assert!(!profile.contains("fixture-password"));
        assert!(!profile.contains("fixture-rotation-secret"));

        let denied = get(std::sync::Arc::clone(&agent), &format!("/v1/proxies/{proxy_id}/credentials"), &read_token).await;
        assert!(denied.starts_with("HTTP/1.1 403 Forbidden"));
        let credentials = get(std::sync::Arc::clone(&agent), &format!("/v1/proxies/{proxy_id}/credentials"), &credential_token).await;
        assert!(credentials.starts_with("HTTP/1.1 200 OK"));
        let credentials_body = response_body(&credentials);
        assert_eq!(credentials_body["data"]["username"], "fixture-user");
        assert_eq!(credentials_body["data"]["password"], "fixture-password");
        assert!(credentials_body["data"]["rotate_url"].as_str().unwrap().contains("fixture-rotation-secret"));

        let proxy_etag = response_header(&proxy, "ETag").unwrap().to_owned();
        let mut changed_secret = get_resource(&agent, "proxies.get", &proxy_id).await.unwrap();
        changed_secret["password"] = serde_json::json!("replacement-fixture-password");
        agent.dispatch_public("proxies.upsert", changed_secret).await.unwrap();
        let stale_secret = request(
            std::sync::Arc::clone(&agent), "PATCH", &format!("/v1/proxies/{proxy_id}"), &write_token,
            Some(serde_json::json!({ "name": "Stale secret write" })), &[("If-Match", &proxy_etag)],
        ).await;
        assert!(stale_secret.starts_with("HTTP/1.1 409 Conflict"));
        let refreshed = get(std::sync::Arc::clone(&agent), &format!("/v1/proxies/{proxy_id}"), &read_token).await;
        let proxy_etag = response_header(&refreshed, "ETag").unwrap().to_owned();
        assert!(!refreshed.contains("replacement-fixture-password"));
        let updated = request(
            std::sync::Arc::clone(&agent), "PATCH", &format!("/v1/proxies/{proxy_id}"), &write_token,
            Some(serde_json::json!({ "name": "Renamed proxy" })), &[("If-Match", &proxy_etag)],
        ).await;
        assert!(updated.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(response_body(&updated)["data"]["name"], "Renamed proxy");
        let updated_etag = response_header(&updated, "ETag").unwrap();
        let delete = request(
            std::sync::Arc::clone(&agent), "DELETE", &format!("/v1/proxies/{proxy_id}"), &write_token,
            None, &[("If-Match", updated_etag)],
        ).await;
        assert!(delete.starts_with("HTTP/1.1 409 Conflict"));
        assert_eq!(response_body(&delete)["code"], "ux.deleteProtected");

        let denied_check = request(
            agent.clone(), "POST", &format!("/v1/proxies/{proxy_id}/check"), &read_token, None,
            &[("Idempotency-Key", "check-denied")],
        ).await;
        assert!(denied_check.starts_with("HTTP/1.1 403 Forbidden"));
        agent.close_for_tests().await;
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn proxy_import_routes_require_import_scope_and_commit_replays_once() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-api-proxy-import");
        let agent = crate::ipc::Agent::new().await.unwrap();
        let token = create_token(&agent, "proxy import", &["proxies:import"]).await;
        let preview = request(
            std::sync::Arc::clone(&agent), "POST", "/v1/proxies/import/preview", &token,
            Some(serde_json::json!({ "text": "http://import.example:8080", "protocol": "http" })), &[],
        ).await;
        assert!(preview.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(response_body(&preview)["data"]["rows"][0]["status"], "valid");

        let payload = serde_json::json!({ "text": "http://import.example:8080", "protocol": "http" });
        let committed = request(
            std::sync::Arc::clone(&agent), "POST", "/v1/proxies/import/commit", &token,
            Some(payload.clone()), &[("Idempotency-Key", "proxy-import-1")],
        ).await;
        assert!(committed.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(response_body(&committed)["data"]["saved"].as_array().unwrap().len(), 1);
        let replay = request(
            std::sync::Arc::clone(&agent), "POST", "/v1/proxies/import/commit", &token,
            Some(payload), &[("Idempotency-Key", "proxy-import-1")],
        ).await;
        assert_eq!(response_body(&replay), response_body(&committed));
        assert_eq!(agent.dispatch_public("proxies.list", serde_json::json!({})).await.unwrap().as_array().unwrap().len(), 1);

        let committed_body = response_body(&committed);
        let saved_id = committed_body["data"]["saved"][0]["id"].as_str().unwrap().to_owned();
        for (method, path) in [
            ("GET", "/v1/profiles".to_owned()),
            ("POST", format!("/v1/proxies/{saved_id}/check")),
            ("POST", format!("/v1/proxies/{saved_id}/rotate")),
            ("POST", format!("/v1/profiles/{saved_id}/start")),
            ("POST", format!("/v1/profiles/{saved_id}/stop")),
        ] {
            let headers: &[(&str, &str)] = if method == "POST" { &[("Idempotency-Key", "scope-denied")] } else { &[] };
            let denied = request(std::sync::Arc::clone(&agent), method, &path, &token, None, headers).await;
            assert!(denied.starts_with("HTTP/1.1 403 Forbidden"));
            assert_eq!(response_body(&denied)["code"], "insufficient_scope");
        }
        agent.close_for_tests().await;
    }

    #[test]
    fn profile_data_errors_preserve_permission_conflict_and_availability_statuses() {
        for (code, status) in [
            ("ck.accessChanged", 403), ("ck.accessUnavailable", 503),
            ("ck.cleanupFailed", 409), ("ck.outcomeUnknown", 409),
            ("ck.alreadyHandled", 409), ("profile.operationBusy", 409),
            ("backup.alreadyRunning", 409), ("ex.closeFirst", 409),
        ] {
            let error = anyhow::Error::from(crate::ipc::Coded { code, message: "COOKIE_SECRET".into() });
            assert_eq!(operation_problem(&error), (status, code.into()));
            assert!(!problem_body(status, code, "request", "/fixture").to_string().contains("COOKIE_SECRET"));
        }
    }

    #[test]
    fn scope_allowlist_covers_only_the_v1_surface() {
        let scopes = [
            "status:read", "personas:read", "profiles:read", "profiles:write", "profiles:start",
            "profiles:stop", "proxies:read", "proxies:write", "proxies:import", "proxies:check",
            "proxies:rotate", "proxies:credentials:read",
        ].map(str::to_owned);
        assert!(validate_api_scopes(&scopes).is_ok());
        assert!(validate_api_scopes(&["tasks:write".into()]).is_err());
        assert!(validate_api_scopes(&["proxies:read".into(), "proxies:read".into()]).is_err());
    }

    #[test]
    fn legacy_wildcard_does_not_gain_workspace_data_authority() {
        for scope in ["cookies:read", "cookies:export", "cookies:write", "sites:read",
            "sites:clear", "profile-groups:write", "profiles:focus", "future:capability"] {
            assert!(!scope_allowed(&["*".into()], scope), "Old wildcard gained {scope}");
            assert!(scope_allowed(&[scope.into()], scope), "Explicit authority remains scoped");
        }
        for scope in ["profiles:read", "profiles:start", "proxies:credentials:read", "tasks:read", "health:read"] {
            assert!(scope_allowed(&["*".into()], scope), "Preserve old authority {scope}");
        }
    }

    #[test]
    fn workspace_routes_and_explicit_scopes_are_registered_without_legacy_expansion() {
        for (method, path) in [
            ("GET", "/v1/profile-groups"), ("POST", "/v1/profile-groups"),
            ("GET", "/v1/profiles/p1/cookies"), ("POST", "/v1/profiles/p1/cookies"),
            ("GET", "/v1/profiles/p1/cookies/operation"), ("POST", "/v1/profiles/p1/cookies/operation"),
            ("POST", "/v1/profiles/p1/sites"), ("POST", "/v1/profiles/p1/site-cleanups"),
            ("POST", "/v1/profiles/p1/focus"),
        ] { assert!(resolve_endpoint(method,path).is_some(), "Missing domain API {method} {path}"); }
        for scope in ["cookies:read","cookies:export","cookies:write","sites:read","sites:clear","profile-groups:read","profile-groups:write","profiles:focus"] {
            assert!(validate_api_scopes(&[scope.into()]).is_ok(), "Scope not registered: {scope}");
            assert!(!scope_allowed(&["*".into()],scope), "Old wildcard expanded: {scope}");
        }
    }

    #[test]
    fn workspace_commands_reject_untrusted_context_and_never_persist_secret_reads() {
        use workspace::{Command,Resource};
        for body in [
            serde_json::json!({"operation":{"action":"list"},"server":{"token":"PRIVATE"}}),
            serde_json::json!({"operation":{"action":"create","cookie":{},"reveal":true}}),
            serde_json::json!({"operation":{"action":"site_plan","input":{"origin":"https://a.test/","cookies":true,"local_storage":false}}}),
        ] {assert!(Command::parse(&Resource::Cookies{id:"p1".into(),list:false},body,"").is_err());}
        assert!(Command::parse(&Resource::Focus("p1".into()),serde_json::json!({"native":true}),"").is_err());
        assert!(Command::parse(&Resource::Cookies{id:"p1".into(),list:true},serde_json::json!({}),"limit=1&limit=2").is_err());
        assert!(Command::parse(&Resource::Cookies{id:"p1".into(),list:true},serde_json::json!({}),"reveal=1").is_err());
        let read=Command::parse(&Resource::Cookies{id:"p1".into(),list:false},serde_json::json!({"operation":{"action":"export_read","scope":{"kind":"all"},"format":"json","token":{"expires_at":1,"version":"v","signature":"s"},"ack":true}}),"").unwrap();
        assert!(!read.mutates(),"Exported plaintext must never enter durable HTTP replay storage");
        assert_eq!(read.scope_options(),["cookies:export"]);
        let sites=Command::parse(&Resource::Sites("p1".into()),serde_json::json!({"action":"page","snapshot":"s","kind":"visits","full_url":true}),"").unwrap();
        assert!(!sites.mutates(),"Full browsing addresses are not durable HTTP receipts");
        let write=Command::parse(&Resource::Cookies{id:"p1".into(),list:false},serde_json::json!({"operation":{"action":"delete","targets":[]}}),"").unwrap();
        assert!(write.mutates()); assert_eq!(write.scope_options(),["cookies:write"]);
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn workspace_api_groups_use_the_native_revision_and_preserve_narrow_authority() {
        let _env=crate::ENV.lock().unwrap_or_else(|e|e.into_inner());
        let _home=TestHome::new("workspace-api-groups"); let agent=crate::ipc::Agent::new().await.unwrap();
        let read=agent.dispatch_public("localApi.tokens.create",serde_json::json!({"name":"Group reader","scopes":["profile-groups:read"]})).await.unwrap()["token"].as_str().unwrap().to_owned();
        let write=agent.dispatch_public("localApi.tokens.create",serde_json::json!({"name":"Group writer","scopes":["profile-groups:write","profiles:write"]})).await.unwrap()["token"].as_str().unwrap().to_owned();
        let old=token().unwrap();
        assert!(get(agent.clone(),"/v1/profile-groups",&old).await.starts_with("HTTP/1.1 403"));
        assert!(get(agent.clone(),"/v1/profile-groups",&write).await.starts_with("HTTP/1.1 403"));
        let mut snap=response_body(&get(agent.clone(),"/v1/profile-groups",&read).await)["data"].clone();
        async fn edit(agent:Arc<crate::ipc::Agent>,token:&str,rev:i64,key:&str,change:serde_json::Value)->String {
            request(agent,"POST","/v1/profile-groups",token,Some(serde_json::json!({"edit":{"expected_revision":rev,"change":change}})),&[("Idempotency-Key",key)]).await
        }
        let change=serde_json::json!({"action":"create","name":"API Group A"});
        let first=edit(agent.clone(),&write,snap["revision"].as_i64().unwrap(),"group-create",change.clone()).await;
        assert!(first.starts_with("HTTP/1.1 200"));let created=response_body(&first)["data"].clone();
        assert_eq!(created["groups"].as_array().unwrap().len(),1);assert_eq!(created["members"],serde_json::json!([]));
        let replay=edit(agent.clone(),&write,snap["revision"].as_i64().unwrap(),"group-create",change).await;
        assert_eq!(response_body(&first),response_body(&replay));
        assert!(edit(agent.clone(),&write,snap["revision"].as_i64().unwrap(),"group-create",serde_json::json!({"action":"create","name":"different"})).await.starts_with("HTTP/1.1 409"));
        assert!(edit(agent.clone(),&write,snap["revision"].as_i64().unwrap(),"stale",serde_json::json!({"action":"create","name":"Stale"})).await.starts_with("HTTP/1.1 409"));
        let id=created["groups"][0]["id"].as_str().unwrap().to_owned();
        snap=response_body(&get(agent.clone(),"/v1/profile-groups",&read).await)["data"].clone();
        let second=edit(agent.clone(),&write,snap["revision"].as_i64().unwrap(),"group-second",serde_json::json!({"action":"create","name":"API Group B"})).await;
        assert!(second.starts_with("HTTP/1.1 200"));let second=response_body(&second)["data"].clone();
        assert_eq!(second["groups"].as_array().unwrap().len(),1,"A write-only token never receives the other group's metadata");
        let id2=second["groups"][0]["id"].as_str().unwrap().to_owned();
        let persona=agent.dispatch_public("personas.list",serde_json::json!({})).await.unwrap()[0]["id"].as_str().unwrap().to_owned();
        let profile=agent.dispatch_public("profiles.upsert",profile_input("Grouped via API",&persona,None)).await.unwrap()["id"].as_str().unwrap().to_owned();
        for (key,change) in [
            ("rename",serde_json::json!({"action":"rename","id":id,"name":"Renamed"})),
            ("assign",serde_json::json!({"action":"assign","profile_ids":[profile],"group_id":id})),
            ("reorder-profiles",serde_json::json!({"action":"reorder_profiles","profile_ids":[profile],"group_id":id,"previous_id":null,"next_id":null})),
            ("reorder-group",serde_json::json!({"action":"reorder_group","id":id2,"previous_id":null,"next_id":id})),
            ("delete",serde_json::json!({"action":"delete","id":id})),
        ] {
            snap=response_body(&get(agent.clone(),"/v1/profile-groups",&read).await)["data"].clone();
            assert!(edit(agent.clone(),&write,snap["revision"].as_i64().unwrap(),key,change).await.starts_with("HTTP/1.1 200"),"Native group action {key}");
        }
        let native=agent.dispatch_public("profileGroups.list",serde_json::json!({})).await.unwrap();
        assert_eq!(native["groups"].as_array().unwrap().len(),1);
        assert!(native["members"].as_array().unwrap().iter().any(|m|m["profile_id"]==profile && m["group_id"].is_null()));
        assert_eq!(agent.dispatch_public("profiles.get",serde_json::json!({"id":profile})).await.unwrap()["name"],"Grouped via API");
        agent.close_for_tests().await;
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn workspace_token_context_is_opaque_owner_bound_and_rechecks_revocation() {
        let _env=crate::ENV.lock().unwrap_or_else(|e|e.into_inner());let _home=TestHome::new("workspace-api-access");
        let agent=crate::ipc::Agent::new().await.unwrap();
        let a=agent.dispatch_public("localApi.tokens.create",serde_json::json!({"name":"A","scopes":["cookies:read","cookies:write"]})).await.unwrap();
        let b=agent.dispatch_public("localApi.tokens.create",serde_json::json!({"name":"B","scopes":["cookies:read"]})).await.unwrap();
        let access=ApiAccess::new(&api_token_hash(a["token"].as_str().unwrap()),vec!["cookies:read"]);
        let writer=ApiAccess::new(&api_token_hash(a["token"].as_str().unwrap()),vec!["cookies:write"]);
        let other=ApiAccess::new(&api_token_hash(b["token"].as_str().unwrap()),vec!["cookies:read"]);
        assert_eq!(access.owner(),writer.owner());assert_ne!(access.owner(),other.owner());access.check(&agent).await.unwrap();
        let forbidden=ApiAccess::new(&api_token_hash(b["token"].as_str().unwrap()),vec!["cookies:write"]);
        assert_eq!(forbidden.check(&agent).await.unwrap_err().downcast_ref::<crate::ipc::Coded>().unwrap().code,"api.insufficientScope");
        agent.dispatch_public("localApi.tokens.revoke",serde_json::json!({"id":a["id"]})).await.unwrap();
        assert_eq!(access.check(&agent).await.unwrap_err().downcast_ref::<crate::ipc::Coded>().unwrap().code,"api.unauthenticated");
        assert!(other.check(&agent).await.is_ok());agent.close_for_tests().await;
    }

    #[test]
    fn mobile_devices_have_only_scoped_list_and_versioned_start_stop() {
        assert!(!scope_allowed(&["*".into()], "devices:read"), "Old broad tokens do not gain new device authority");
        assert!(scope_allowed(&["*".into()], "profiles:read"));
        assert!(validate_api_scopes(&["devices:read".into(), "devices:start".into(), "devices:stop".into()]).is_ok());
        let read = resolve_endpoint("GET", "/v1/devices").expect("Minimal device list route");
        assert_eq!(read.scope, "devices:read");
        assert!(!read.requires_idempotency && !read.requires_if_match);
        for action in ["start", "stop"] {
            let route = resolve_endpoint("POST", &format!("/v1/devices/device-1/{action}")).expect("Device lifecycle route");
            assert_eq!(route.scope, format!("devices:{action}"));
            assert!(route.requires_idempotency && route.requires_if_match);
        }
        for (method,path) in [("POST","/v1/devices"),("DELETE","/v1/devices/device-1"),
            ("POST","/v1/devices/device-1/call"),("GET","/v1/devices/device-1/screen"),
            ("POST","/v1/devices/device-1/install"),("POST","/v1/devices/device-1/recover")] {
            assert!(resolve_endpoint(method,path).is_none(), "Desktop-only action: {method} {path}");
        }
        assert!(parse_list_query("search=device&state=running&sort=state", "devices").is_ok());
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn mobile_device_api_redacts_versions_scopes_and_idempotent_noops() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e|e.into_inner());
        let _home = TestHome::new("http-mobile-devices");
        let agent = Box::pin(crate::ipc::Agent::new()).await.unwrap();
        let store = crate::store::Store::open_for_tests(&crate::paths::db_path()).await.unwrap();
        let proxy = Box::pin(agent.dispatch_public("proxies.upsert",serde_json::json!({"id":"","name":"Private route","kind":"http","host":"private-exit.invalid","port":3000,
            "username":"PRIVATE_USER","password":"PRIVATE_PASSWORD","last_country":null,"last_ip":null,"last_timezone":null,"last_location":null,"rotate_url":null,"checker_url":null}))).await.unwrap();
        let mut device = crate::devices::model::Device {
            id:uuid::Uuid::now_v7().to_string(),name:"Phone device".into(),node:crate::device_host::Config{distribution:String::new(),sdk_root:"/PRIVATE_SDK".into()},
            ram_mib:2048,cores:1,width:720,height:1280,density:320,proxy_id:Some(proxy["id"].as_str().unwrap().into()),pool_id:None,
            dns_url:"https://PRIVATE_DNS.invalid/query".into(),dns_ca_pem:None,state:crate::devices::model::State::Stopped,
            generation:"PRIVATE_GENERATION".into(),revision:uuid::Uuid::now_v7().to_string(),created_at:0,updated_at:0,last_error:Some("PRIVATE_INTERNAL_ERROR".into()),
        };
        store.save_device(&device,None).await.unwrap();
        let credential = Box::pin(agent.dispatch_public("localApi.tokens.create",serde_json::json!({"name":"Device reader","scopes":["status:read","devices:read"]}))).await.unwrap();
        let reader=credential["token"].as_str().unwrap();
        let stop=Box::pin(create_token(&agent,"Device stop",&["devices:stop"])).await;
        let start=Box::pin(create_token(&agent,"Device start",&["devices:start"])).await;
        let legacy=Box::pin(create_token(&agent,"Old browser reader",&["profiles:read"])).await;
        let response=Box::pin(get(agent.clone(),"/v1/devices?limit=1&search=Phone&state=stopped",reader)).await;
        let rows=response_body(&response)["data"].as_array().unwrap().clone();
        assert_eq!(rows.len(),1);
        let keys:std::collections::HashSet<_>=rows[0].as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys,std::collections::HashSet::from(["id","name","state","ram_mib","cores","width","height","etag"]));
        for private in ["PRIVATE_","private-exit.invalid",device.proxy_id.as_deref().unwrap(),&device.revision] {assert!(!response.contains(private),"Private device field escaped summary");}
        assert!(Box::pin(get(agent.clone(),"/v1/devices",&legacy)).await.starts_with("HTTP/1.1 403"));
        assert!(Box::pin(get(agent.clone(),"/v1/devices",&start)).await.starts_with("HTTP/1.1 403"));
        let etag=rows[0]["etag"].as_str().unwrap();
        let path=format!("/v1/devices/{}/stop",device.id);
        assert!(Box::pin(request(agent.clone(),"POST",&path,reader,None,&[("If-Match",etag),("Idempotency-Key","read-no-write")])).await.starts_with("HTTP/1.1 403"));
        assert!(Box::pin(request(agent.clone(),"POST",&path,&start,None,&[("If-Match",etag),("Idempotency-Key","start-no-stop")])).await.starts_with("HTTP/1.1 403"));
        assert!(Box::pin(request(agent.clone(),"POST",&path,&stop,None,&[("Idempotency-Key","missing-version")])).await.starts_with("HTTP/1.1 428"));
        assert!(Box::pin(request(agent.clone(),"POST",&path,&stop,None,&[("If-Match",etag)])).await.starts_with("HTTP/1.1 400"));
        assert!(Box::pin(request(agent.clone(),"POST",&path,&stop,Some(serde_json::json!({"command":"shell"})),&[("If-Match",etag),("Idempotency-Key","no-hidden-command")])).await.starts_with("HTTP/1.1 422"));
        let headers=[("If-Match",etag),("Idempotency-Key","stopped-noop")];
        let first=Box::pin(request(agent.clone(),"POST",&path,&stop,None,&headers)).await;
        assert!(first.starts_with("HTTP/1.1 200"));
        assert_eq!(response_body(&first)["data"]["state"],"stopped");
        assert_eq!(store.device(&device.id).await.unwrap().unwrap().revision,device.revision);
        let old=device.revision.clone();device.name="Changed after first noop".into();device.changed();store.save_device(&device,Some(&old)).await.unwrap();
        let replay=Box::pin(request(agent.clone(),"POST",&path,&stop,None,&headers)).await;
        assert_eq!(response_body(&first),response_body(&replay),"A replay observes its own acknowledged action, not a new device command");
        let fresh=response_body(&Box::pin(get(agent.clone(),"/v1/devices",reader)).await)["data"][0]["etag"].as_str().unwrap().to_owned();
        assert!(Box::pin(request(agent.clone(),"POST",&path,&stop,None,&[("If-Match",&fresh),("Idempotency-Key","stopped-noop")])).await.starts_with("HTTP/1.1 409"),"Version is part of device idempotency identity");
        assert!(Box::pin(request(agent.clone(),"POST",&path,&stop,None,&[("If-Match",etag),("Idempotency-Key","stale-version")])).await.starts_with("HTTP/1.1 412"));
        Box::pin(agent.dispatch_public("localApi.tokens.revoke",serde_json::json!({"id":credential["id"]}))).await.unwrap();
        assert!(Box::pin(get(agent.clone(),"/v1/devices",reader)).await.starts_with("HTTP/1.1 401"));
        store.close_for_tests().await;
        agent.close_for_tests().await;
    }

    #[test]
    fn every_v1_route_has_a_narrow_scope_and_the_required_write_headers() {
        let routes = [
            ("GET", "/v1/status", "status:read"),
            ("GET", "/v1/personas", "personas:read"),
            ("GET", "/v1/profiles", "profiles:read"),
            ("POST", "/v1/profiles", "profiles:write"),
            ("GET", "/v1/profiles/profile-1", "profiles:read"),
            ("PATCH", "/v1/profiles/profile-1", "profiles:write"),
            ("DELETE", "/v1/profiles/profile-1", "profiles:write"),
            ("POST", "/v1/profiles/profile-1/start", "profiles:start"),
            ("POST", "/v1/profiles/profile-1/stop", "profiles:stop"),
            ("POST", "/v1/profiles/start", "profiles:start"),
            ("POST", "/v1/profiles/stop", "profiles:stop"),
            ("GET", "/v1/proxies", "proxies:read"),
            ("POST", "/v1/proxies", "proxies:write"),
            ("GET", "/v1/proxies/proxy-1", "proxies:read"),
            ("PATCH", "/v1/proxies/proxy-1", "proxies:write"),
            ("DELETE", "/v1/proxies/proxy-1", "proxies:write"),
            ("GET", "/v1/proxies/proxy-1/credentials", "proxies:credentials:read"),
            ("POST", "/v1/proxies/import/preview", "proxies:import"),
            ("POST", "/v1/proxies/import/commit", "proxies:import"),
            ("POST", "/v1/proxies/proxy-1/check", "proxies:check"),
            ("POST", "/v1/proxies/proxy-1/rotate", "proxies:rotate"),
        ];
        assert_eq!(routes.len(), 21);
        for (method, path, expected_scope) in routes {
            let route = resolve_endpoint(method, path)
                .unwrap_or_else(|| panic!("missing route {method} {path}"));
            assert_eq!(route.scope, expected_scope, "{method} {path}");
            assert!(scope_allowed(&[expected_scope.to_owned()], route.scope), "allow {path}");
            let wrong_scope = if expected_scope == "status:read" { "proxies:read" } else { "status:read" };
            assert!(!scope_allowed(&[wrong_scope.into()], route.scope), "deny {path}");
            assert_eq!(route.requires_idempotency, method == "POST" && path != "/v1/proxies/import/preview", "Idempotency-Key {path}");
            assert_eq!(route.requires_if_match, matches!(method, "PATCH" | "DELETE"), "If-Match {path}");
        }
        assert!(scope_allowed(&["*".into()], "proxies:credentials:read"));
        assert!(resolve_endpoint("GET", "/v1/profiles/profile-1/launch").is_none());
        assert!(resolve_endpoint("PUT", "/v1/profiles/profile-1").is_none());
    }

    #[test]
    fn mobile_routes_are_narrow_and_do_not_expose_ipc_or_device_commands() {
        for (method, path, scope) in [
            ("GET", "/v1/identity", "status:read"),
            ("GET", "/v1/tasks", "tasks:read"),
            ("POST", "/v1/tasks/task-1/cancel", "tasks:cancel"),
            ("GET", "/v1/profiles/profile-1/health", "health:read"),
        ] {
            let route = resolve_endpoint(method, path).expect("mobile API route exists");
            assert_eq!(route.scope, scope);
            assert_eq!(route.requires_idempotency, method == "POST");
            assert!(!scope_allowed(&["profiles:read".into()], scope));
        }
        for path in ["/v1/ipc", "/v1/adb", "/v1/tasks/a/execute", "/v1/profiles/a/health/run"] {
            assert!(resolve_endpoint("POST", path).is_none());
        }
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn mobile_identity_tasks_and_health_obey_scopes_and_revoke() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-mobile-contract");
        let agent = Box::pin(crate::ipc::Agent::new()).await.unwrap();
        let created = Box::pin(agent.dispatch_public("localApi.tokens.create", serde_json::json!({
            "name":"Mobile reader", "scopes":["status:read","profiles:read","tasks:read","health:read"]
        }))).await.unwrap();
        let token = created["token"].as_str().unwrap();
        let first = Box::pin(get(agent.clone(), "/v1/identity", token)).await;
        let identity = response_body(&first);
        assert_eq!(identity["data"]["scope"], "local");
        assert_eq!(identity["data"]["scopes"].as_array().unwrap().len(), 4);
        assert_eq!(identity["data"]["node_id"], response_body(&Box::pin(get(agent.clone(), "/v1/identity", token)).await)["data"]["node_id"]);
        assert!(!first.contains(token));
        assert!(!first.contains("data_dir"));
        let personas = crate::personas::catalogue();
        let persona = &personas[0].id;
        let profile = Box::pin(agent.dispatch_public("profiles.upsert", profile_input("Mobile fixture", persona, None))).await.unwrap();
        let pid = profile["id"].as_str().unwrap();
        let task = Box::pin(agent.dispatch_public("farm.create", serde_json::json!({
            "spec":{"name":"Local mobile task", "action":"health", "urls":[], "days":1,
                "sites_per_day":[1,1],"once_at_ms":chrono::Utc::now().timestamp_millis() + 3_600_000},
            "targets":[{"id":pid,"name":"fixture","origin":"local"}]
        }))).await.unwrap();
        let tid = task["id"].as_str().unwrap();
        let list = Box::pin(get(agent.clone(), "/v1/tasks?limit=1", token)).await;
        assert_eq!(response_body(&list)["data"][0]["id"], tid);
        assert!(!list.contains("bindings"));
        assert!(!list.contains("targets"));
        assert!(!list.contains("urls"));
        let team_task = Box::pin(agent.dispatch_public("farm.create", serde_json::json!({
            "spec":{"name":"Team-only mobile fixture", "action":"health", "urls":[], "days":1,
                "sites_per_day":[1,1],"once_at_ms":chrono::Utc::now().timestamp_millis() + 3_600_000},
            "targets":[{"id":"team-fixture","name":"Team fixture","origin":"team","server":"https://team.invalid"}]
        }))).await.unwrap();
        let team_id = team_task["id"].as_str().unwrap();
        let local_only = Box::pin(get(agent.clone(), "/v1/tasks", token)).await;
        assert_eq!(response_body(&local_only)["data"].as_array().unwrap().len(), 1);
        assert!(!local_only.contains(team_id));
        assert!(!local_only.contains("team.invalid"));
        let health = Box::pin(get(agent.clone(), &format!("/v1/profiles/{pid}/health"), token)).await;
        assert_eq!(response_body(&health)["data"], serde_json::json!([]));
        let path = format!("/v1/tasks/{tid}/cancel");
        assert!(Box::pin(request(agent.clone(), "POST", &path, token, None, &[("Idempotency-Key","mobile-no-cancel")])).await.starts_with("HTTP/1.1 403"));
        let writer = Box::pin(create_token(&agent,"Mobile operator",&["tasks:cancel"])).await;
        let team_cancel = Box::pin(request(agent.clone(),"POST",&format!("/v1/tasks/{team_id}/cancel"),&writer,None,
            &[("Idempotency-Key","mobile-team-denied")])).await;
        assert!(team_cancel.starts_with("HTTP/1.1 404"));
        assert_eq!(agent.api_local_tasks().await.unwrap().as_array().unwrap().len(), 1);
        let cancelled = Box::pin(request(agent.clone(),"POST",&path,&writer,None,&[("Idempotency-Key","mobile-cancel")])).await;
        assert_eq!(response_body(&cancelled)["data"]["cancelled"], true);
        let replay = Box::pin(request(agent.clone(),"POST",&path,&writer,None,&[("Idempotency-Key","mobile-cancel")])).await;
        assert_eq!(response_body(&replay),response_body(&cancelled));
        Box::pin(agent.dispatch_public("localApi.tokens.revoke",serde_json::json!({"id":created["id"]}))).await.unwrap();
        assert!(Box::pin(get(agent.clone(),"/v1/identity",token)).await.starts_with("HTTP/1.1 401"));
        assert!(Box::pin(get(agent.clone(),"/v1/tasks",&writer)).await.starts_with("HTTP/1.1 403"));
        agent.close_for_tests().await;
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn local_api_listener_tracks_settings_and_reports_bind_conflicts() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _home = TestHome::new("http-api-listener-control");
        let agent = crate::ipc::Agent::new().await.unwrap();
        let token = agent
            .dispatch_public(
                "localApi.tokens.create",
                serde_json::json!({
                    "name": "listener test", "scopes": ["status:read"],
                    "expires_in_days": 1
                }),
            )
            .await
            .unwrap()["token"]
            .as_str()
            .unwrap()
            .to_owned();
        let free = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);

        let service = tokio::spawn(serve(
            std::sync::Arc::clone(&agent),
            agent.local_api_settings_receiver(),
        ));
        agent
            .dispatch_public(
                "localApi.settings.save",
                serde_json::json!({ "enabled": true, "port": port }),
            )
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while agent.local_api_status().state != "listening" {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert!(get_listener(port, "/v1/status", &token)
            .await
            .starts_with("HTTP/1.1 200 OK"));

        agent
            .dispatch_public(
                "localApi.settings.save",
                serde_json::json!({ "enabled": false, "port": port }),
            )
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while agent.local_api_status().state != "disabled" {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());

        let blocker = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let blocked_port = blocker.local_addr().unwrap().port();
        agent
            .dispatch_public(
                "localApi.settings.save",
                serde_json::json!({ "enabled": true, "port": blocked_port }),
            )
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while agent.local_api_status().state != "error" {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(agent.local_api_status().error.as_deref(), Some("bind_failed"));
        drop(blocker);
        agent
            .dispatch_public(
                "localApi.settings.save",
                serde_json::json!({ "enabled": false, "port": blocked_port }),
            )
            .await
            .unwrap();
        let blocker=TcpListener::bind(("127.0.0.1",0)).await.unwrap();
        let compatibility_port=blocker.local_addr().unwrap().port();
        agent.dispatch_public("localApi.settings.save",serde_json::json!({"compatibility_enabled":true,"compatibility_port":compatibility_port})).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2),async {
            while agent.compatibility_api_status().state!="error" {tokio::time::sleep(Duration::from_millis(10)).await;}
        }).await.unwrap();
        assert_eq!(agent.compatibility_api_status().error.as_deref(),Some("bind_failed"));
        assert!(agent.dispatch_public("localApi.settings.save",serde_json::json!({"enabled":true,"port":compatibility_port})).await.is_err());
        assert!(!agent.local_api_settings().enabled);
        drop(blocker);
        agent.dispatch_public("localApi.settings.save",serde_json::json!({"enabled":false,"port":port})).await.unwrap();
        assert!(agent.local_api_settings().compatibility_enabled,"Old settings clients preserve the new switch");
        tokio::time::timeout(Duration::from_secs(2),async {
            while agent.compatibility_api_status().state!="listening" {tokio::time::sleep(Duration::from_millis(10)).await;}
        }).await.unwrap();
        assert_eq!(response_body(&get_listener(compatibility_port,"/status",&token).await)["code"],0);
        assert!(get_listener(compatibility_port,"/v1/status",&token).await.starts_with("HTTP/1.1 404"));
        assert_eq!(test_connection(&agent,&token,true).await.unwrap()["connected"],true);
        agent.dispatch_public("localApi.settings.save",serde_json::json!({"compatibility_enabled":false})).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2),async {
            while agent.compatibility_api_status().state!="disabled" {tokio::time::sleep(Duration::from_millis(10)).await;}
        }).await.unwrap();
        assert!(TcpStream::connect(("127.0.0.1",compatibility_port)).await.is_err());
        service.abort();
        let _ = service.await;
        agent.close_for_tests().await;
    }
}
