// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! The channel the desktop shell talks to.
//!
//! Not a TCP port, deliberately (docs/01): nothing is listening on the network,
//! and the operating system's own access control is what stands in the way. On
//! a machine where a browser is running arbitrary sites' JavaScript all day, a
//! `127.0.0.1` port is reachable from a page; a Unix socket on macOS and a
//! named pipe with an explicit DACL on Windows are not.
//!
//! Which of the two, and everything that differs between them, is
//! `fury_platform::ipc` — the transport is deliberately not visible from here,
//! so that this file is about the protocol and nothing else.
//!
//! The protocol is newline-delimited JSON, one request per line, one response
//! per line. No framing beyond that, no streaming, no subscriptions — the shell
//! polls, and a protocol it can be debugged with by `nc` is worth more here than
//! one that saves a few bytes.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

mod tasks;
mod workflows;
mod backup;
mod cookies;
mod activity;
mod page;
mod identity;
mod extensions;
#[path = "profile_write/agent.rs"]
mod profile_write;

use crate::launcher;
use crate::paths;
use crate::store::{Profile, Proxy, Store};

#[derive(Debug, Deserialize)]
struct Request {
    #[serde(default)]
    id: u64,
    method: String,
    #[serde(default)]
    params: serde_json::Value,
}

#[derive(Debug, Serialize)]
struct Response {
    id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    ok: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    err: Option<String>,
    /// A stable name for this failure, when it is one the interface should say
    /// in the operator's own language.
    ///
    /// The agent is written in Rust and has no idea which language the window
    /// is in, so an English sentence from here used to land verbatim in a
    /// Russian interface — see the refusal to launch a profile with no proxy,
    /// which is the one an operator meets first. `err` stays as the fallback:
    /// an untranslated sentence beats a bare code.
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

/// What a team launch is handed in place of this machine's vault.
struct TeamKeys {
    has_pending_cookies: bool,
    /// Wraps the bundle's data key. Derived by the shell from the organisation
    /// key; never the organisation key itself.
    profile_key: [u8; 32],
    /// What the browser encrypts cookies with. Carried, not derived, once the
    /// organisation key has been rotated -- see migration 0020.
    cookie_key: Option<[u8; 32]>,
    key_generation: Option<i32>,
    data_epoch: i64,
}

#[derive(Default)]
struct LaunchRequest {
    server: Option<crate::sync::Server>,
    lock_token: Option<String>,
    inline: Option<Profile>,
    team: Option<TeamKeys>,
    cdp: bool,
    background: bool,
    headless: bool,
}

struct AbortOnDrop(Option<tokio::task::JoinHandle<()>>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            h.abort();
        }
    }
}

impl LaunchRequest {
    fn is_team(params: &serde_json::Value) -> bool {
        ["server","profile","profile_key","lock_token"].iter().any(|key|params.get(key).is_some_and(|v|!v.is_null()))
    }

    fn from_params(params: &serde_json::Value) -> anyhow::Result<Self> {
        let server = params.get("server").filter(|v| !v.is_null()).cloned()
            .map(serde_json::from_value).transpose()?;
        let lock_token = params.get("lock_token").and_then(|v|v.as_str()).map(str::to_owned);
        let inline = params.get("profile").filter(|v| !v.is_null()).cloned()
            .map(serde_json::from_value).transpose()?;
        let team = key_param(params, "profile_key")?.map(|profile_key| -> anyhow::Result<TeamKeys> {
            Ok(TeamKeys {
                profile_key,
                cookie_key: key_param(params, "cookie_key")?,
                has_pending_cookies: params["has_pending_cookies"].as_bool().unwrap_or(false),
                key_generation: params.get("key_generation").filter(|v|!v.is_null())
                    .map(|v|v.as_i64().and_then(|g|i32::try_from(g).ok()).ok_or_else(||anyhow::anyhow!("ck.accessChanged"))).transpose()?,
                data_epoch: params.get("data_epoch").and_then(|v| v.as_i64()).unwrap_or(0),
            })
        }).transpose()?;
        let headless = match params.get("headless") {
            None => false, Some(serde_json::Value::Bool(value)) => *value,
            _ => return Err(Coded {code:"profile.badHeadless",message:"headless must be a boolean".into()}.into()),
        };
        Ok(Self {server,lock_token,inline,team,headless,
            cdp:params["cdp"].as_bool().unwrap_or(false), background:params["background"].as_bool().unwrap_or(false)})
    }
}

async fn launch_restrictions(
    server: Option<&crate::sync::Server>,
    profile_id: &str,
    lock_token: Option<&str>,
) -> anyhow::Result<fury_shared::rbac::LaunchRestrictions> {
    if let Some(server) = server {
        let grant = server
            .require_data_access(profile_id, lock_token.unwrap_or(""), fury_shared::api::ProfileDataAction::Launch)
            .await
            .map_err(|error| {
                let code = match error {
                    crate::sync::DataAccessError::Changed => "ck.accessChanged",
                    crate::sync::DataAccessError::Unavailable => "ck.accessUnavailable",
                };
                Coded { code, message: code.into() }
            })?;
        return grant.launch_restrictions.ok_or_else(|| {
            Coded { code: "ck.accessUnavailable", message: "ck.accessUnavailable".into() }.into()
        });
    }
    Ok(fury_shared::rbac::LaunchRestrictions::for_perms(
        fury_shared::rbac::PermSet::full_profile_work(),
    ))
}

/// A 32-byte key passed as 64 hex characters, or absent.
fn key_param(params: &serde_json::Value, name: &str) -> anyhow::Result<Option<[u8; 32]>> {
    let Some(v) = params.get(name).and_then(|v| v.as_str()) else {
        return Ok(None);
    };
    let bytes: Option<Vec<u8>> = (v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())).then(|| {
        (0..64)
            .step_by(2)
            .filter_map(|i| u8::from_str_radix(&v[i..i + 2], 16).ok())
            .collect()
    });
    bytes
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .map(Some)
        .ok_or_else(|| anyhow::anyhow!("{name} must be 64 hex characters"))
}

/// A failure with a name the interface can translate.
///
/// Carried through `anyhow` like any other error and recovered by downcast at
/// the edge, so nothing between here and the bail site has to learn about it.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct Coded {
    pub code: &'static str,
    pub message: String,
}

fn core_error(error: anyhow::Error) -> anyhow::Error {
    let code = error.chain().find_map(|e| match e.to_string().as_str() {
        "core.missing"=>Some("core.missing"),"core.invalid"=>Some("core.invalid"),
        "core.unsupported"=>Some("core.unsupported"),"core.busy"=>Some("core.busy"),
        "core.inUse"=>Some("core.inUse"),"core.referenced"=>Some("core.referenced"),
        "core.damaged"=>Some("core.damaged"),"core.upgradeRequired"=>Some("core.upgradeRequired"),
        "core.confirmRequired"=>Some("core.confirmRequired"),"core.recoveryExists"=>Some("core.recoveryExists"),
        "core.recoveryFailed"=>Some("core.recoveryFailed"),"core.trialFailed"=>Some("core.trialFailed"),
        "core.backupMissing"=>Some("core.backupMissing"),
        "core.engineMismatch"=>Some("core.engineMismatch"),"core.deviceUnsupported"=>Some("core.deviceUnsupported"),
        "core.teamUnsupported"=>Some("core.teamUnsupported"),"core.extensionsUnsupported"=>Some("core.extensionsUnsupported"),
        "core.mediaPolicyInvalid" => Some("core.mediaPolicyInvalid"),
        "core.mediaPolicyUnsupported" => Some("core.mediaPolicyUnsupported"),
        "core.protocolUnsupported"=>Some("core.protocolUnsupported"),
        "core.browserOperationFailed"=>Some("core.browserOperationFailed"),"core.browserClosed"=>Some("core.browserClosed"),"core.browserTimeout"=>Some("core.browserTimeout"),
        _=>None,
    });
    match code {Some(code)=>Coded{code,message:code.into()}.into(),None=>error}
}

fn proxy_pool_error(error: anyhow::Error) -> anyhow::Error {
    let code = match error.to_string().as_str() {
        "pool.invalidName" => Some("pool.invalidName"),
        "pool.invalidMembers" => Some("pool.invalidMembers"),
        "pool.duplicateMember" => Some("pool.duplicateMember"),
        "pool.invalidResourceKind" => Some("pool.invalidResourceKind"),
        "pool.proxyMissing" => Some("pool.proxyMissing"),
        "pool.duplicateName" => Some("pool.duplicateName"),
        "pool.missing" => Some("pool.missing"),
        "pool.leaseActivationFailed" => Some("pool.leaseActivationFailed"),
        "pool.leaseActive" => Some("pool.leaseActive"),
        "pool.profileBound" => Some("pool.profileBound"),
        "pool.manualProxyBound" => Some("pool.manualProxyBound"),
        "pool.confirmCloseRequired" => Some("pool.confirmCloseRequired"),
        _ => None,
    };
    match code {
        Some(code) => Coded {
            code,
            message: "The proxy pool could not be changed. Review its assignments and try again.".into(),
        }
        .into(),
        None => error,
    }
}

/// One profile a bulk action could not take, for the interface to name.
///
/// The code goes with the sentence. Warming and mirroring launch whatever is
/// not open yet, and a launch refused there was shown as the agent's English
/// text, beside the translated banner the Open button raises for the very same
/// refusal: two notices, one of them in the wrong language.
fn refusal(id: &str, e: &anyhow::Error) -> serde_json::Value {
    serde_json::json!({ "id": id, "reason": e.to_string(), "code": e.downcast_ref::<Coded>().map(|c| c.code) })
}

/// A profile that is open right now.
struct Running {
    _cookie_bridge: Option<crate::cookies::gecko_bridge::Registration>,
    run_id: String,
    headless: bool,
    gecko: bool,
    /// Shared OS lease prevents replacing this version while a browser uses it.
    _core_lease: Option<std::fs::File>,
    child: std::process::Child,
    /// Released only after the browser process is closed; a restart turns it
    /// into an explicit recovery item instead of making it available early.
    proxy_lease_id: Option<String>,
    /// Set when this launch came from a team server: what to push back to, and
    /// the version that was pulled, so the upload can refuse to clobber someone
    /// who saved in between.
    server: Option<(crate::sync::Server, i32)>,
    /// For a team profile: the key its bundle is wrapped under, derived by the
    /// shell from the organisation key. Absent for a profile that lives only
    /// here, which uses this machine's vault instead.
    profile_key: Option<[u8; 32]>,
    /// The organisation key generation `profile_key` comes from, as the shell
    /// checked it. Sent with the bundle so a server whose key has been
    /// replaced since refuses it instead of storing what nobody can open.
    key_generation: Option<i32>,
    data_epoch: i64,
    /// Proof that this machine is the one running the browser. The server
    /// requires it on upload, so it has to outlive the heartbeat that also
    /// uses it — the push happens after the browser is already gone.
    lock_token: Option<String>,
    /// Renews the lock while the browser runs. Aborted on stop — a lock kept
    /// alive after the browser closed is a profile nobody else can open.
    heartbeat: Option<tokio::task::JoinHandle<()>>,
    /// Present when this launch was allowed CDP. Kept so a cookie read on an
    /// already-open profile reuses the browser that is there rather than
    /// starting a second one on the same directory — two Chromiums on one
    /// user-data-dir is how a cookie jar gets corrupted.
    ws_endpoint: Option<String>,
    /// Fresh native loopback port for normal Gecko Quit; never exported.
    gecko_quit_port: Option<u16>,
    health: Option<crate::health::Snapshot>,
    task_run: Option<String>,
    tabs: crate::browse::tabs::State,
    /// Started in the background (MCP's `background: true`). The page tools
    /// then tell the page it has focus while they act on it; see browse.rs.
    background: bool,
    /// Must be aborted explicitly when the profile closes.
    ///
    /// Dropping a JoinHandle does not stop the task — tokio detaches it — so
    /// the first version leaked a listening relay per launch. Each one still
    /// forwarded to the customer's upstream, so a day of opening and closing
    /// profiles left a machine full of live exits nothing was using.
    relay: tokio::task::JoinHandle<()>,
}

fn request_browser_close(entry: &Running) -> bool {
    #[cfg(target_os = "linux")]
    if entry.gecko {
        return fury_platform::window::request_close(&entry.child);
    }
    fury_platform::ask_to_close(&entry.child)
}

pub(crate) struct PendingProxyLease {
    store: Store,
    pub(crate) id: String,
    armed: bool,
}

impl PendingProxyLease {
    pub(crate) fn new(store: &Store, id: String) -> Self {
        Self { store: store.clone(), id, armed: true }
    }

    pub(crate) fn transfer_to_running(&mut self) {
        self.armed = false;
    }

    pub(crate) async fn release_now(&mut self) -> anyhow::Result<()> {
        if !self.armed {
            return Ok(());
        }
        self.armed = false;
        self.store.release_proxy_lease(&self.id).await?;
        Ok(())
    }

    async fn retain_for_recovery(&mut self, owner_pid: Option<u32>) -> anyhow::Result<()> {
        self.armed = false;
        self.store.mark_proxy_lease_for_recovery(&self.id, owner_pid).await?;
        Ok(())
    }
}

impl Drop for PendingProxyLease {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let store = self.store.clone();
        let id = self.id.clone();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Err(error) = store.mark_proxy_lease_for_recovery(&id, None).await {
                    tracing::warn!(lease = %id, error = %error, "cancelled-start proxy lease remains reserved for recovery");
                }
            });
        }
    }
}

/// The backstop for an entry that leaves the map by any road but `stop`.
///
/// `stop` is the only teardown -- push, unlock, relay, heartbeat -- and it
/// aborts both tasks itself. But `profiles.list` used to drop dead entries out
/// of the map on its own, and a dropped JoinHandle detaches its task: a team
/// profile closed from its own window just before the shell refreshed its list
/// kept renewing its lock for as long as the agent lived, its session was never
/// pushed, and the row said "in use here" with a Close that did nothing and an
/// Open the server refused (tester, 12.10.2026). The reads no longer remove
/// anything; this makes the next mistake cost ninety seconds of lock rather
/// than the afternoon.
impl Drop for Running {
    fn drop(&mut self) {
        if let Some(beat) = self.heartbeat.take() {
            beat.abort();
        }
        self.relay.abort();
    }
}

pub struct Agent {
    store: Store,
    /// Launches hold a read lease until the browser is recorded. A route edit
    /// takes the write lease and refuses while a browser is still running.
    route_lock: tokio::sync::RwLock<()>,
    import_lock: tokio::sync::Mutex<()>,
    proxy_protocols: crate::proxy_import::ProtocolCache,
    source_requests: crate::proxy_source::Requests,
    health: Arc<crate::health::Hub>,
    devices: Arc<crate::devices::Hub>,
    backup_jobs: crate::backup::Jobs,
    backup_lock: Mutex<()>,
    running: Mutex<HashMap<String, Running>>,
    /// One lifecycle/data operation per profile, including launch and the full
    /// close/push phase after removal from `running`. See [`ProfileOperation`].
    profile_operations: Arc<std::sync::Mutex<HashMap<String, Arc<ProfileControl>>>>,
    activity: crate::activity::Hub,
    ai: crate::ai::Hub,
    /// Deliberately NOT a field holding the path. See [`Self::core`].
    /// Progress of a core download, if one was asked for. Shared rather than
    /// owned because the download outlives the IPC call that started it: 134 MB
    /// is minutes, and a call that blocks for minutes is a shell that looks
    /// hung. See core_download.rs.
    core_download: crate::core_download::Shared,
    /// The synchronised-windows group, empty when none is running. See mirror.rs.
    mirror: Arc<crate::mirror::Hub>,
    mirror_start: tokio::sync::Mutex<()>,
    mirror_start_epoch: std::sync::atomic::AtomicU64,
    /// Profiles being warmed — visiting a list of sites. See warm.rs.
    warmer: Arc<crate::warm::Warmer>,
    /// Farming plans: warm-ups on a schedule, over days. See farm.rs.
    farms: Arc<Mutex<crate::farm::Farms>>,
    workflow_lock: Mutex<()>,
    workflows: crate::workflow::Hub,
    /// A handle back to the Arc this agent lives in, for background work
    /// that outlives the IPC call that started it — a warm-up closing its
    /// browser through `stop`, so a team profile still pushes its bundle.
    me: std::sync::OnceLock<std::sync::Weak<Agent>>,
    /// The shell quit while profiles were open: go once the last one has
    /// closed (and pushed its bundle). See `agent.shutdown`.
    exit_when_idle: std::sync::atomic::AtomicBool,
    api_settings: tokio::sync::watch::Sender<crate::store::LocalApiSettings>,
    api_status: tokio::sync::watch::Sender<crate::http::ApiListenerStatus>,
    compatibility_status: std::sync::Mutex<crate::http::ApiListenerStatus>,
}

/// An operation's exclusive profile lease, released on every return/drop.
/// Multi-step exchanges reuse the same lease for normal launch and close.
struct ProfileOperation {
    set: Arc<std::sync::Mutex<HashMap<String, Arc<ProfileControl>>>>,
    id: String,
    control: Arc<ProfileControl>,
}

#[derive(Default)]
struct ProfileControl {
    activity: std::sync::Mutex<Option<(String,[u8;32])>>,
    cookie: std::sync::Mutex<Option<cookies::Progress>>,
    cancel: std::sync::atomic::AtomicBool,
}

fn profile_busy() -> anyhow::Error {
    Coded { code: "profile.operationBusy", message: "profile.operationBusy".into() }.into()
}

impl ProfileOperation {
    /// None when another lifecycle/data operation owns this profile.
    fn take(set: &Arc<std::sync::Mutex<HashMap<String, Arc<ProfileControl>>>>, id: &str) -> Option<Self> {
        let mut registry = set.lock().unwrap_or_else(|e| e.into_inner());
        if registry.contains_key(id) { return None; }
        let control = Arc::new(ProfileControl::default());
        registry.insert(id.into(), Arc::clone(&control));
        Some(Self { set: Arc::clone(set), id: id.to_string(), control })
    }

    fn require(set: &Arc<std::sync::Mutex<HashMap<String, Arc<ProfileControl>>>>, id: &str) -> anyhow::Result<Self> {
        Self::take(set, id).ok_or_else(profile_busy)
    }

    fn require_many(set: &Arc<std::sync::Mutex<HashMap<String, Arc<ProfileControl>>>>, ids: &[String]) -> anyhow::Result<Vec<Self>> {
        let ids: std::collections::BTreeSet<_> = ids.iter().cloned().collect();
        let mut taken = set.lock().unwrap_or_else(|e| e.into_inner());
        if ids.iter().any(|id| taken.contains_key(id)) {
            return Err(profile_busy());
        }
        Ok(ids.into_iter().map(|id| {
            let control = Arc::new(ProfileControl::default());
            taken.insert(id.clone(), Arc::clone(&control));
            Self { set: Arc::clone(set), id, control }
        }).collect())
    }
}

impl Drop for ProfileOperation {
    fn drop(&mut self) {
        self.set.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.id);
    }
}

/// What the exit checker can tell us about where a proxy comes out.
///
/// Every field optional and independently so: a checker that answers with an
/// address and no timezone is a real thing, and a struct that made them travel
/// together would force a caller to choose between using nothing and using a
/// guess.
#[derive(Debug, Default, Clone)]
pub struct ExitFacts {
    pub ip: Option<String>,
    pub country: Option<String>,
    pub timezone: Option<String>,
    /// "lat,lng" as reported. Kept as the checker wrote it so that whatever
    /// stores it and whatever reads it cannot disagree about rounding.
    pub location: Option<String>,
}

/// Split "lat,lng" into a pair, or nothing.
///
/// Refuses anything outside the real ranges rather than clamping. A clamped
/// coordinate is a coordinate somebody typed wrong, and answering a page with
/// latitude 90 because the input said 900 is worse than answering with an
/// error — a browser sitting exactly on the north pole is a browser nobody has.
pub fn parse_location(raw: &str) -> Option<(f64, f64)> {
    let (lat, lng) = raw.trim().split_once(',')?;
    let lat: f64 = lat.trim().parse().ok()?;
    let lng: f64 = lng.trim().parse().ok()?;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lng) {
        return None;
    }
    Some((lat, lng))
}

/// What to open on this launch.
///
/// The pages a profile is set to open on start open on EVERY launch. The
/// browser also restores its previous session (see launcher.rs) and pages
/// passed on top of a restored session are added to it, so a start page left
/// open at the last close comes back twice. That is the price, chosen
/// 10.11.2026: from 03.08 they opened on the first launch only, which made the
/// setting do nothing from the second launch on, editing the list included,
/// and was reported as "does not work". Telling which pages the session will
/// bring back means reading its file, and Chromium 157 is moving that file
/// under encryption (`Default/Sessions_Encrypted`).
///
/// With nothing configured, the start page opens on the first launch and
/// never again: it is proof that the disguise and the exit are working, wanted
/// once, and on the tenth launch it was a tab the operator closed by hand.
///
/// "Has it been opened before" is asked of the directory rather than of a flag
/// in the database, for the same reason `running` is: a flag can be wrong after
/// a crash, or after a bundle is unpacked from a colleague's machine, and the
/// native session files are what that engine will read a moment later.
fn start_urls_for(dir: &std::path::Path, configured: &[String], start_page: &str, gecko: bool) -> Vec<String> {
    if !configured.is_empty() {
        return configured.to_vec();
    }
    let opened = if gecko {
        dir.join("sessionstore.jsonlz4").is_file() || dir.join("sessionstore-backups").is_dir()
    } else {
        ["Sessions", "Sessions_Encrypted"].iter().any(|name| dir.join("Default").join(name).is_dir())
    };
    if opened {
        return Vec::new();
    }
    // The address carries this launch's token — see `Relay::start_url`.
    vec![start_page.to_string()]
}

impl Agent {
    pub async fn new() -> anyhow::Result<Arc<Self>> {
        paths::ensure_data_dir()?;
        #[cfg(not(test))]
        let store = Store::open(&paths::db_path()).await?;
        // Unit tests own an isolated, deterministic vault. Native acceptance
        // runs the production binary against the actual OS credential service.
        #[cfg(test)]
        let store = Store::open_for_tests(&paths::db_path()).await?;
        // A browser may outlive an agent crash. Preserve its reservation until
        // an operator confirms that the old process is closed.
        store.mark_proxy_leases_for_recovery().await?;
        let devices=Arc::new(crate::devices::Hub::default());
        if let Err(error)=devices.initialize(&store).await {
            tracing::warn!(error=%error,"saved devices remain protected until the vault is unlocked");
        }
        // Every installation starts with somewhere to put a profile.
        store.default_project().await?;
        let persisted_api_settings = match store.local_api_settings().await {
            Ok(settings) => settings,
            Err(error) => {
                tracing::warn!(error = %error, "local API settings could not be read; starting disabled");
                None
            }
        };
        let mut api_settings = persisted_api_settings
            .clone()
            .unwrap_or_else(crate::http::settings_from_environment);
        if api_settings.port == 0 {
            api_settings.enabled = false;
            api_settings.port = 35000;
        }
        if api_settings.compatibility_port < 1024 || api_settings.enabled && api_settings.port==api_settings.compatibility_port {
            api_settings.compatibility_enabled=false;
            api_settings.compatibility_port=50325;
        }
        if persisted_api_settings.is_none() && api_settings.enabled {
            crate::http::token()?;
        }
        let (api_settings, _) = tokio::sync::watch::channel(api_settings);
        let (api_status, _) = tokio::sync::watch::channel(crate::http::ApiListenerStatus::default());
        // Warm the keychain on its own thread. If the OS wants to ask about it,
        // it asks while the agent is already listening rather than instead of.
        store.vault_handle().prime();

        // Put the CDM where the browser looks, if this machine has one to give.
        //
        // Never fatal, and never blocking a launch: a machine with no Chrome
        // installed is a machine that gets a browser without DRM, which is a
        // detectable browser but a working one. Refusing to start over it would
        // trade a fingerprint problem for an outage.
        //
        // Done once at startup rather than per launch — it is a file copy of
        // about 19 MB, it is idempotent, and doing it while a user waits for a
        // profile to open would be felt.
        //
        // Not on macOS: there each profile gets it in its own directory at
        // launch (launcher::spawn), because writing into the signed core is
        // what made Gatekeeper call it damaged (widevine.rs).
        if let Some(core) = crate::core_binary().filter(|_| !cfg!(target_os = "macos")) {
            match crate::widevine::destination_for(&core) {
                Some(dest) => match crate::widevine::stage(&dest) {
                    Ok(s) => tracing::info!(
                        bytes = s.bytes,
                        from = %s.from.display(),
                        "staged the Widevine CDM from the Chrome on this machine"
                    ),
                    Err(e) => tracing::warn!(
                        error = %e,
                        "no Widevine CDM staged — DRM video will not play, and \
                         requestMediaKeySystemAccess will refuse where real Chrome accepts"
                    ),
                },
                None => tracing::warn!("could not work out where the CDM belongs for this core"),
            }
        }

        let agent = Arc::new(Self {
            store,
            route_lock: Default::default(),
            import_lock: Default::default(),
            proxy_protocols: Default::default(),
            source_requests: Default::default(),
            health: Default::default(),
            devices,
            backup_jobs: Default::default(),
            backup_lock: Default::default(),
            running: Mutex::new(HashMap::new()),
            profile_operations: Default::default(),
            activity: Default::default(),
            ai: Default::default(),
            core_download: Default::default(),
            mirror: crate::mirror::Hub::new(),
            mirror_start:Default::default(),
            mirror_start_epoch:Default::default(),
            warmer: crate::warm::Warmer::new(),
            farms: Arc::new(Mutex::new(crate::farm::Farms::load(paths::farms_file()))),
            workflow_lock: Mutex::new(()),
            workflows: Default::default(),
            exit_when_idle: std::sync::atomic::AtomicBool::new(false),
            api_settings,
            api_status,
            compatibility_status: std::sync::Mutex::new(Default::default()),
            me: std::sync::OnceLock::new(),
        });
        let _ = agent.me.set(Arc::downgrade(&agent));
        Ok(agent)
    }

    pub async fn api_identity(&self) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({"node_id": self.store.api_node_id().await?, "version": env!("CARGO_PKG_VERSION"),
            "api_version": 1, "scope": "local"}))
    }

    #[cfg(test)]
    pub(crate) async fn close_for_tests(&self) {
        self.store.close_for_tests().await;
    }

    async fn task_list(&self) -> anyhow::Result<serde_json::Value> {
        use serde_json::json;
        let progress = self.warmer.status().await;
        let farms = self.farms.lock().await;
        let mut list = serde_json::to_value(&farms.list)?;
        for farm in list.as_array_mut().into_iter().flatten() {
            for run in farm["history"].as_array_mut().into_iter().flatten() {
                if run["state"] == "running" {
                    if let Some(p) = progress.iter().find(|p| p.run_id.as_deref() == run["id"].as_str()) {
                        run["done"] = json!(p.done);
                    }
                }
            }
        }
        Ok(json!({"now_ms": chrono::Utc::now().timestamp_millis(), "farms":list, "error":farms.error}))
    }

    fn api_device_view(device: &crate::devices::model::Device) -> serde_json::Value {
        serde_json::json!({"id":device.id,"name":device.name,"state":device.state,
            "ram_mib":device.ram_mib,"cores":device.cores,"width":device.width,"height":device.height,
            "etag":crate::http::resource_etag(&serde_json::json!({"id":device.id,"revision":device.revision}))})
    }

    pub async fn api_local_devices(&self) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::Value::Array(self.store.devices().await?.iter().map(Self::api_device_view).collect()))
    }

    pub async fn api_device_action(&self, id: &str, expected: &str, start: bool) -> anyhow::Result<(serde_json::Value, bool)> {
        use crate::devices::model::{Device, State};
        self.cancel_idle_exit();
        let _route = self.route_lock.write().await;
        if self.backup_jobs.running() { anyhow::bail!("api.deviceBusy"); }
        let record = self.store.device(id).await?.ok_or_else(|| anyhow::anyhow!("api.resourceNotFound"))?;
        if Self::api_device_view(&record)["etag"].as_str() != Some(expected) { anyhow::bail!("api.preconditionFailed"); }
        if record.state == if start { State::Running } else { State::Stopped } {
            return Ok((Self::api_device_view(&record), false));
        }
        if record.state == State::NeedsRecovery { anyhow::bail!("api.deviceRecoveryRequired"); }
        let result = self.devices.dispatch(&self.store, if start {"start"} else {"stop"},
            serde_json::json!({"id":id,"revision":record.revision,"confirmed":true})).await.map_err(crate::devices::coded)?;
        let device: Device = serde_json::from_value(result)?;
        Ok((Self::api_device_view(&device), true))
    }

    pub async fn api_local_tasks(&self) -> anyhow::Result<serde_json::Value> {
        let value = self.task_list().await?;
        let rows: Vec<_> = value["farms"].as_array().into_iter().flatten()
            .filter(|farm| farm["targets"].as_array().is_some_and(|targets|
                targets.iter().all(|target| target["origin"].as_str().is_none_or(|s| s == "local"))))
            .map(|farm| serde_json::json!({"id": farm["id"], "name": farm["spec"]["name"],
                "action": farm["spec"]["action"], "created_ms": farm["created_ms"],
                "paused": farm["paused"], "cancelled": farm["cancelled"],
                "review_required": farm["review_required"], "history": farm["history"]})).collect();
        Ok(serde_json::json!(rows))
    }

    pub fn local_api_settings_receiver(
        &self,
    ) -> tokio::sync::watch::Receiver<crate::store::LocalApiSettings> {
        self.api_settings.subscribe()
    }

    pub fn local_api_settings(&self) -> crate::store::LocalApiSettings {
        self.api_settings.borrow().clone()
    }

    pub fn local_api_status(&self) -> crate::http::ApiListenerStatus {
        self.api_status.borrow().clone()
    }

    pub(crate) fn set_local_api_status(&self, status: crate::http::ApiListenerStatus) {
        self.api_status.send_replace(status);
    }

    pub fn compatibility_api_status(&self) -> crate::http::ApiListenerStatus {
        self.compatibility_status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    pub(crate) fn set_compatibility_api_status(&self, status: crate::http::ApiListenerStatus) {
        *self
            .compatibility_status
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = status;
    }
    pub(crate) async fn api_compatibility_lifecycle(
        &self,
        id: &str,
        start: Option<bool>,
    ) -> anyhow::Result<serde_json::Value> {
        let operation = self.profile_operation(id).await?;
        self.api_require_local_profile(id).await?;
        if let Some(cdp) = start {
            if self.api_running_profile(id).await?.is_none() {
                self.launch_with_operation(
                    id, LaunchRequest { cdp, ..Default::default() }, true, &operation,
                )
                .await?;
            }
            self.api_running_profile(id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("api.profileNotRunning"))
        } else {
            self.stop_with_operation(id, &operation, None).await
        }
    }

    pub(crate) async fn api_running_profile(
        &self,
        id: &str,
    ) -> anyhow::Result<Option<serde_json::Value>> {
        self.api_require_local_profile(id).await?;
        let mut running = self.running.lock().await;
        let Some(entry) = running.get_mut(id) else {
            return Ok(None);
        };
        if entry.child.try_wait()?.is_some() {
            return Ok(None);
        }
        let mut data = serde_json::json!({"status":"Active","lifecycle":"running","running":true,
            "pid":entry.child.id(),"run_id":entry.run_id,"engine":if entry.gecko{"firefox"}else{"chromium"},
            "automation_protocol":if entry.gecko{"webdriver-bidi"}else{"cdp"},"ws":{},"webdriver":""});
        if let Some(ws) = &entry.ws_endpoint {
            if entry.gecko {
                data["bidi_endpoint"] = serde_json::json!(ws)
            } else {
                data["ws"] = serde_json::json!({"puppeteer":ws,"selenium":""});
            }
            if let Ok(url) = reqwest::Url::parse(ws) {
                data["debug_port"] =
                    serde_json::json!(url.port().map(|p| p.to_string()).unwrap_or_default());
            }
        }
        Ok(Some(data))
    }

    pub async fn authenticate_api_token(
        &self,
        presented: &str,
    ) -> anyhow::Result<Option<Vec<String>>> {
        if let Some(legacy) = crate::http::legacy_token()? {
            if crate::http::constant_time_eq(presented.as_bytes(), legacy.as_bytes()) {
                return Ok(Some(vec!["*".into()]));
            }
        }
        self.store
            .api_token_scopes(
                &crate::http::api_token_hash(presented),
                time::OffsetDateTime::now_utc().unix_timestamp(),
            )
            .await
    }

    pub(crate) async fn require_api_access(
        &self,
        token_hash: &str,
        required: &[String],
    ) -> anyhow::Result<()> {
        let stored = self
            .store
            .api_token_scopes(token_hash, time::OffsetDateTime::now_utc().unix_timestamp())
            .await?;
        let scopes = if let Some(scopes) = stored {
            scopes
        } else {
            let matches = crate::http::legacy_token()?.is_some_and(|token| {
                crate::http::constant_time_eq(
                    crate::http::api_token_hash(&token).as_bytes(),
                    token_hash.as_bytes(),
                )
            });
            if !matches {
                return Err(Coded {
                    code: "api.unauthenticated",
                    message: "api.unauthenticated".into(),
                }
                .into());
            }
            vec!["*".into()]
        };
        if !required
            .iter()
            .all(|scope| crate::http::scope_allowed(&scopes, scope))
        {
            return Err(Coded {
                code: "api.insufficientScope",
                message: "api.insufficientScope".into(),
            }
            .into());
        }
        Ok(())
    }

    pub(crate) async fn api_require_local_profile(&self, id: &str) -> anyhow::Result<()> {
        if self.store.profile(id).await?.is_none() || self.running.lock().await.get(id).is_some_and(|entry|entry.server.is_some()) {
            anyhow::bail!("api.resourceNotFound");
        }
        Ok(())
    }

    pub(crate) async fn record_api_token_use(&self, hash: &str) {
        if self
            .store
            .record_api_token_use(hash, time::OffsetDateTime::now_utc().unix_timestamp())
            .await
            .is_err()
        {
            tracing::warn!("local API usage metadata could not be recorded; the authorized request is unchanged");
        }
    }

    pub async fn claim_api_idempotency(
        &self,
        token_hash: &str,
        request_key: &str,
        payload_hash: &str,
    ) -> anyhow::Result<crate::store::ApiIdempotencyClaim> {
        self.store
            .claim_api_idempotency(
                token_hash,
                request_key,
                payload_hash,
                time::OffsetDateTime::now_utc().unix_timestamp(),
            )
            .await
    }

    pub async fn finish_api_idempotency(
        &self,
        token_hash: &str,
        request_key: &str,
        status: u16,
        body: &str,
    ) -> anyhow::Result<bool> {
        self.store
            .finish_api_idempotency(token_hash, request_key, status, body)
            .await
    }

    /// Explicit local synchronizer startup, with per-profile failure isolation.
    async fn start_mirror(
        &self,
        params: &serde_json::Value,
    ) -> anyhow::Result<serde_json::Value> {
        use serde_json::json;

        let result = async {
            anyhow::ensure!(
                params["acknowledge_cdp"].as_bool() == Some(true),
                "mir.consent"
            );
            let reconnect = params["reconnect_id"].as_str();
            let ids = crate::mirror::profile_ids(&params["profile_ids"], reconnect.is_some())?;
            anyhow::ensure!(
                reconnect.is_none_or(|id| ids.iter().any(|value| value == id)),
                "mir.invalid"
            );
            let _start = self
                .mirror_start
                .try_lock()
                .map_err(|_| anyhow::anyhow!("mir.busy"))?;
            let epoch = self
                .mirror_start_epoch
                .load(std::sync::atomic::Ordering::SeqCst);
            let profiles = self.store.profiles(None).await?;
            let current = self.mirror.status().await;
            anyhow::ensure!(
                reconnect.is_none_or(|id| current.members.iter().any(|m| m.profile_id == id)),
                "mir.changed"
            );
            let typing = params["typing"].as_bool().unwrap_or(false);
            anyhow::ensure!(!current.active || current.typing == typing, "mir.changed");
            self.mirror
                .typing
                .store(typing, std::sync::atomic::Ordering::SeqCst);

            let mut joined = Vec::new();
            let mut refused = Vec::new();
            for id in ids {
                if epoch != self.mirror_start_epoch.load(std::sync::atomic::Ordering::SeqCst) {
                    refused.push(json!({"id":id,"reason":"mir.cancelled","code":"mir.cancelled"}));
                    continue;
                }
                let Some(profile) = profiles.iter().find(|p| p.id == id) else {
                    refused.push(json!({"id":id,"reason":"mir.localOnly","code":"mir.localOnly"}));
                    continue;
                };
                if crate::gecko::is_pin(profile.overrides.core_version.as_deref()) {
                    refused.push(json!({"id":id,"reason":"core.syncUnsupported","code":"core.syncUnsupported"}));
                    continue;
                }
                let state = self
                    .running
                    .lock()
                    .await
                    .get(&id)
                    .map(|r| r.ws_endpoint.is_some());
                if state == Some(false) {
                    refused.push(
                        json!({"id":id,"reason":"open_without_cdp","code":"mir.openWithoutCdp"}),
                    );
                    continue;
                }

                if state.is_none() {
                    if let Err(e) = self.launch(&id, LaunchRequest { cdp: true, ..Default::default() }).await {
                        let mut failure = refusal(&id, &e);
                        failure["reason"] = json!("mir.launchFailed");
                        if failure.get("code").is_none() {
                            failure["code"] = json!("mir.launchFailed");
                        }
                        refused.push(failure);
                        continue;
                    }
                }
                if epoch != self.mirror_start_epoch.load(std::sync::atomic::Ordering::SeqCst) {
                    refused.push(json!({"id":id,"reason":"mir.cancelled","code":"mir.cancelled"}));
                    continue;
                }
                let ws = self
                    .running
                    .lock()
                    .await
                    .get(&id)
                    .and_then(|r| r.ws_endpoint.clone());
                if let Some(ws) = ws {
                    if reconnect == Some(id.as_str()) {
                        self.mirror.leave(&id).await;
                    }
                    match self.mirror.join(&id, &profile.name, &ws).await {
                        Ok(()) => joined.push(id),
                        Err(e) => {
                            let code = crate::mirror::error_code(&e);
                            refused.push(json!({"id":id,"reason":code,"code":code}));
                        }
                    }
                } else {
                    refused.push(json!({"id":id,"reason":"mir.connection","code":"mir.connection"}));
                }
            }
            Ok(json!({"joined":joined,"refused":refused,"status":self.mirror.status().await}))
        }
        .await;
        result.map_err(|e: anyhow::Error| {
            let code = match e.to_string().as_str() {
                "mir.consent" => "mir.consent",
                "mir.busy" => "mir.busy",
                _ => crate::mirror::error_code(&e),
            };
            Coded {
                code,
                message: "Review the selected local profiles and explicitly acknowledge the synchronizer's CDP access".into(),
            }
            .into()
        })
    }

    /// Start a warm-up on a browser that is running with its debugging port.
    ///
    /// Closing afterwards goes through the same path the Close button takes,
    /// so a team profile still pushes its bundle — the cookies it just
    /// collected are the point. A farming session closes even after an error:
    /// nobody is there to close it, and an open profile is one the next
    /// session leaves alone. One the operator stopped stays open; they stopped
    /// it to look.
    async fn start_warm(&self, id: &str, name: &str, ws: &str, plan: crate::warm::Plan) -> anyhow::Result<()> {
        let agent = self.me.get().and_then(|w| w.upgrade());
        let farms = Arc::clone(&self.farms);
        let pid = id.to_string();
        let close = plan.close_after;
        let farm_id = plan.farm_id.clone();
        let run_id = plan.run_id.clone();
        self.warmer
            .start(id, name, ws, plan, move |last| {
                Box::pin(async move {
                    let close = (close || (farm_id.is_some() && (last.stopped || last.error.is_some()))) && (!last.stopped || farm_id.is_some()) && (last.error.is_none() || farm_id.is_some());
                    let cleanup = if let (true, Some(agent)) = (close, agent) {agent.stop(&pid).await.is_ok()}else{!close};
                    if let (Some(fid),Some(run)) = (&farm_id,&run_id) {
                        if farms.lock().await.report(fid,&pid,run,&last,cleanup).is_err(){tracing::warn!("Task completion could not be saved");}
                    }
                })
            })
            .await
    }

    /// Profiles with a browser open on this machine right now.
    async fn open_ids(&self) -> std::collections::HashSet<String> {
        self.running.lock().await.keys().cloned().collect()
    }

    /// Where the browser is, looked up now rather than remembered.
    ///
    /// It used to be a field, filled once when the agent started, and that is
    /// exactly as wrong as it sounds the moment the agent installs a core
    /// itself. Reported 22.09.2026 and reproduced on the build box: the
    /// download finished, the install succeeded, `chrome.exe` was on disk --
    /// and the same agent went on answering `"core": null`, so the shell kept
    /// showing "the browser is not installed yet" over a browser that was, with
    /// no error anywhere, because nothing had failed.
    ///
    /// The bar was the visible half. The other two readers are worse: a profile
    /// would refuse to launch with "no core binary found", and `core.download`
    /// guards on this -- so the next press downloaded 146 MB again, installed it
    /// again, and changed nothing again. Only restarting the agent broke the
    /// loop, and the application never restarts it.
    ///
    /// Cheap enough to do per call: a few `exists()` on paths, and a legacy
    /// directory check that returns on its first condition once there is
    /// nothing to move.
    /// The core to launch: found, and the Chrome this agent claims to be.
    fn core(&self) -> Option<std::path::PathBuf> {
        crate::core_binary().filter(|exe| crate::core_outdated(exe).is_none())
    }

    async fn ensure_proxy_idle(&self, id: &str) -> anyhow::Result<()> {
        if self.devices.uses_proxy(id).await || self.store.devices().await?.iter().any(|d|d.proxy_id.as_deref()==Some(id) && (d.state.active()||d.state==crate::devices::model::State::NeedsRecovery)){
            return Err(Coded{code:"device.proxyInUse",message:"device.proxyInUse".into()}.into());
        }
        if self.store.proxy_has_active_lease(id).await? {
            return Err(Coded {
                code: "ux.runningProtected",
                message: "Close profiles and resolve any proxy recovery before editing or rotating this endpoint".into(),
            }.into());
        }
        let references=self.store.proxy_references(id).await?;
        let mut running=self.running.lock().await;
        for profile in references {
            if let Some(entry)=running.get_mut(&profile) {
                if entry.child.try_wait()?.is_none() {
                    return Err(Coded { code:"ux.runningProtected", message:"Close profiles using this proxy before editing or rotating it".into() }.into());
                }
            }
        }
        Ok(())
    }

    async fn upstream(&self, url: &str) -> anyhow::Result<crate::relay::Upstream> {
        self.store.front_proxy().await?.route(crate::parse_upstream(url)?)
    }

    /// Nothing open and nothing in flight that this process has to finish:
    /// no browser alive, no core download half done.
    fn cancel_idle_exit(&self) {
        let _opening=self.profile_operations.lock().unwrap_or_else(|e|e.into_inner());
        self.exit_when_idle.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    async fn profile_operation(&self, id: &str) -> anyhow::Result<ProfileOperation> {
        let operation = self.lock_profile_operation(id).await?;
        self.store.require_identity_ready(id).await.map_err(identity::problem)?;
        Ok(operation)
    }

    async fn lock_profile_operation(&self, id: &str) -> anyhow::Result<ProfileOperation> {
        // Register under the same gate that starts a backup job. Either the
        // backup has begun and this action stops here, or its worker observes
        // this profile lease before taking a snapshot.
        let _backup = self.backup_lock.lock().await;
        if self.backup_jobs.running() {
            return Err(Coded { code: "backup.alreadyRunning", message: "backup.alreadyRunning".into() }.into());
        }
        let operation = ProfileOperation::require(&self.profile_operations, id)?;
        self.cancel_idle_exit();
        Ok(operation)
    }

    async fn profile_operations_for(&self, ids: &[String]) -> anyhow::Result<Vec<ProfileOperation>> {
        let _backup = self.backup_lock.lock().await;
        if self.backup_jobs.running() {
            return Err(Coded { code: "backup.alreadyRunning", message: "backup.alreadyRunning".into() }.into());
        }
        let operations = ProfileOperation::require_many(&self.profile_operations, ids)?;
        for id in ids { self.store.require_identity_ready(id).await.map_err(identity::problem)?; }
        self.cancel_idle_exit();
        Ok(operations)
    }

    async fn require_data_closed(&self, id: &str) -> anyhow::Result<()> {
        if self.running.lock().await.contains_key(id) {
            return Err(Coded { code: "ex.closeFirst", message: "ex.closeFirst".into() }.into());
        }
        Ok(())
    }

    async fn idle(&self) -> bool {
        let none_open = {
            let mut running = self.running.lock().await;
            running.iter_mut().all(|(_, e)| matches!(e.child.try_wait(), Ok(Some(_))))
        };
        let no_launch=self.profile_operations.lock().unwrap_or_else(|e|e.into_inner()).is_empty();
        none_open && no_launch && !self.ai.active().await && !self.devices.active().await && !self.backup_jobs.running() && self.backup_lock.try_lock().is_ok() && !self.core_download.lock().await.running && !self.farms.lock().await.list.iter().any(|f|!f.paused&&!f.finished()&&f.targets.iter().any(|t|t.is_local()))
    }

    /// Notice browsers the operator closed from their own window.
    ///
    /// Until this existed the shell learned a profile had closed only when
    /// somebody pressed Close in the shell, or tried to launch it again — the
    /// list reported `running` straight from the supervisor map and nothing
    /// ever took a dead child out of it. So a profile closed by its own red
    /// button stayed "open" in the interface, could not be reopened, and its
    /// relay went on listening and forwarding to the customer's upstream.
    ///
    /// A poll rather than a wait per child: `stop` already does the whole
    /// teardown — SIGHUP, relay, heartbeat, lock, and the bundle push for a
    /// team profile — and reaching it from one place keeps a closed-by-hand
    /// profile and a closed-by-button profile on exactly the same path. Two
    /// seconds is far below what anyone notices and costs a `waitpid` per open
    /// profile.
    fn start_reaper(self: &Arc<Self>) {
        let agent = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let gone: Vec<String> = {
                    let mut running = agent.running.lock().await;
                    running
                        .iter_mut()
                        .filter_map(|(id, entry)| match entry.child.try_wait() {
                            Ok(Some(_)) => Some(id.clone()),
                            _ => None,
                        })
                        .collect()
                };
                for id in gone {
                    tracing::info!(profile = %id, "browser closed from its own window");
                    if let Err(e) = agent.stop(&id).await {
                        tracing::warn!(profile = %id, error = format!("{e:#}"), "could not tidy up after it");
                    }
                }
                // After the stops above, so a team profile's bundle has been
                // pushed before the process that pushes it goes.
                if agent.exit_when_idle.load(std::sync::atomic::Ordering::SeqCst) && agent.idle().await {
                    let opening=agent.profile_operations.lock().unwrap_or_else(|e|e.into_inner());
                    if opening.is_empty() && agent.exit_when_idle.load(std::sync::atomic::Ordering::SeqCst) {
                        tracing::info!("the last profile closed after the shell quit; exiting");
                        std::process::exit(0);
                    }
                }
            }
        });
    }

    /// Listen until the process is stopped.
    pub async fn serve(self: Arc<Self>) -> anyhow::Result<()> {
        self.start_reaper();
        // What earlier runs and earlier versions left in dock.noindex: one copy
        // per profile ever opened, each one listed by Finder's Open With.
        // Safe beside another agent: tidy keeps any copy a process runs from.
        #[cfg(target_os = "macos")]
        tokio::task::spawn_blocking(crate::dock::tidy);
        let endpoint = paths::ipc_endpoint();

        // Ask before binding. A Unix socket file left by a crash makes bind()
        // fail with "address in use" forever, and removing one that is still
        // live would be worse — so if something answers, another agent owns
        // this machine and this one should say so rather than take the address.
        //
        // The same check earns its keep on Windows for a different reason: a
        // pipe name is machine-wide, and `Stream::connect` refuses a pipe this
        // user does not own, so a squatted name is reported here as a refusal
        // rather than surfacing later as a shell that cannot talk to anything.
        if fury_platform::Stream::connect(&endpoint).await.is_ok() {
            anyhow::bail!("another fury-agent is already running on this machine ({endpoint})");
        }

        // The address is the whole authorisation story: anyone who can open it
        // can launch profiles and read proxy credentials. `bind` is what makes
        // it private — 0600 on the socket, an owner-only DACL on the pipe.
        let mut listener = fury_platform::Listener::bind(&endpoint)?;

        tracing::info!(agent = %endpoint, "agent listening");

        loop {
            // Out of descriptors is waited out, not returned. Returning it
            // ended the process, and with it every open profile's relay: a
            // tester's agent restarted 39 times in a day this way, 18.10.2026.
            let stream = match listener.accept().await {
                Ok(s) => s,
                Err(e) if fury_platform::is_out_of_descriptors(&e) => {
                    tracing::warn!(error = %e, "agent socket: out of file descriptors, waiting");
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let agent = Arc::clone(&self);
            tokio::spawn(async move {
                if let Err(e) = agent.handle_connection(stream).await {
                    tracing::debug!(error = %e, "connection ended");
                }
            });
        }
    }

    async fn handle_connection(
        self: Arc<Self>,
        stream: fury_platform::Stream,
    ) -> anyhow::Result<()> {
        let (read, mut write) = stream.into_split();
        let mut lines = BufReader::new(read).lines();

        while let Some(line) = lines.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            let response = match serde_json::from_str::<Request>(&line) {
                Ok(req) => {
                    let id = req.id;
                    let method = req.method.clone();
                    match self.dispatch_public(&req.method, req.params).await {
                        Ok(value) => Response { id, ok: Some(value), err: None, code: None },
                        Err(e) => {
                            // Launches and stops also go to the log. Their answer
                            // is the only record of why a profile did not open,
                            // and a shell that stopped waiting drops it: a
                            // tester's log showed a team launch pass the exit
                            // check and then nothing at all, 27.09.2026.
                            if method.starts_with("profile.") {
                                tracing::warn!(method = %method, error = format!("{e:#}"), "refused");
                            }
                            Response {
                            id,
                            ok: None,
                            err: Some(e.to_string()),
                            code: e.downcast_ref::<Coded>().map(|c| c.code),
                            }
                        }
                    }
                }
                Err(e) => Response {
                    id: 0,
                    ok: None,
                    err: Some(format!("malformed request: {e}")),
                    code: None,
                },
            };
            let mut bytes = serde_json::to_vec(&response)?;
            bytes.push(b'\n');
            write.write_all(&bytes).await?;
        }
        Ok(())
    }

    /// The same dispatch the socket uses, for the local HTTP API.
    ///
    /// Deliberately the same and not a parallel surface: two implementations of
    /// "launch a profile" is one of them being separately wrong, and the one
    /// nobody exercises is the one that rots.
    pub fn dispatch_public(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<serde_json::Value>> + Send + '_>> {
        // The dispatcher covers every native action and has a large future.
        // IPC, HTTP and in-process callers all use this same boxed boundary.
        let method = method.to_owned();
        Box::pin(async move { self.dispatch_action(&method, params).await })
    }

    pub async fn api_profiles_page(
        &self,
        spec: &crate::store::ApiPageSpec,
    ) -> anyhow::Result<crate::store::ApiPage<serde_json::Value>> {
        let page = self.store.api_profiles_page(spec).await?;
        let running: std::collections::HashSet<String> = self
            .running
            .lock()
            .await
            .iter_mut()
            .filter_map(|(id, entry)| {
                matches!(entry.child.try_wait(), Ok(None)).then(|| id.clone())
            })
            .collect();
        let rows = page
            .rows
            .into_iter()
            .map(|row| {
                let profile = row.profile;
                let mut value = serde_json::to_value(&profile).unwrap_or_default();
                value["running"] = serde_json::json!(running.contains(&profile.id));
                value["created_at"] = serde_json::json!(row.created_at);
                if profile.proxy.is_some() {
                    value["proxy"]["has_rotation"] = serde_json::json!(row.proxy_has_rotation);
                    value["proxy"]["has_credentials"] = serde_json::json!(row.proxy_has_credentials);
                }
                value
            })
            .collect();
        Ok(crate::store::ApiPage {
            rows,
            has_more: page.has_more,
        })
    }

    pub async fn api_proxies_page(
        &self,
        spec: &crate::store::ApiPageSpec,
    ) -> anyhow::Result<crate::store::ApiPage<serde_json::Value>> {
        let page = self.store.api_proxies_page(spec).await?;
        let signature = crate::proxy_import::front_signature(&self.store.front_proxy().await?);
        let ids: Vec<String> = page.rows.iter().map(|row| row.proxy.id.clone()).collect();
        let references = self.store.proxy_references_for(&ids).await?;
        let observation_keys: Vec<String> = ids.iter().map(|id| format!("proxy_check:{id}")).collect();
        let mut observations = self.store.local_values(&observation_keys).await?;
        let mut running = self.running.lock().await;
        let rows = page
            .rows
            .into_iter()
            .map(|row| {
                let proxy = row.proxy;
                let refs = references.get(&proxy.id).map(Vec::as_slice).unwrap_or_default();
                let running_count = refs
                    .iter()
                    .filter(|profile_id| {
                        running.get_mut(*profile_id).is_some_and(|entry| {
                            entry.child.try_wait().ok().flatten().is_none()
                        })
                    })
                    .count();
                let mut value = serde_json::to_value(&proxy).unwrap_or_default();
                value["has_credentials"] = serde_json::json!(row.has_credentials);
                value["has_rotation"] = serde_json::json!(row.has_rotation);
                value["has_custom_checker"] = serde_json::json!(row.has_custom_checker);
                if let Ok(parsed) = fury_shared::proxy_list::parse_line(&proxy.url()) {
                    value["session"] = serde_json::to_value(
                        fury_shared::proxy_session::describe(&parsed),
                    )
                    .unwrap_or(serde_json::Value::Null);
                }
                value["bound_count"] = serde_json::json!(refs.len());
                value["running_count"] = serde_json::json!(running_count);
                if let Some(mut observation) = observations.remove(&format!("proxy_check:{}", proxy.id)) {
                    let changed = observation.get("front_signature").and_then(|v| v.as_str())
                        != Some(signature.as_str());
                    observation.as_object_mut().map(|object| object.remove("front_signature"));
                    observation["route_changed"] = serde_json::json!(changed);
                    value["last_check"] = observation;
                }
                value
            })
            .collect();
        drop(running);
        Ok(crate::store::ApiPage {
            rows,
            has_more: page.has_more,
        })
    }

    async fn extension_is_gecko(&self, id: &str) -> anyhow::Result<bool> {
        anyhow::ensure!(uuid::Uuid::parse_str(id).is_ok(), "invalid profile id");
        Ok(self.store.profile(id).await?.is_some_and(|profile| {
            crate::gecko::is_pin(profile.overrides.core_version.as_deref())
        }) || std::fs::read_to_string(paths::profile_dir(id).join(".fury-engine"))
            .is_ok_and(|engine| engine.trim() == "gecko"))
    }

    async fn check_extension_target(&self, id: &str) -> anyhow::Result<()> {
        if self.extension_is_gecko(id).await? {
            return Err(core_error(anyhow::anyhow!("core.extensionsUnsupported")));
        }
        Ok(())
    }

    async fn dispatch_action(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> anyhow::Result<serde_json::Value> {
        use serde_json::json;

        if matches!(method, "status" | "profile.launch") || method.starts_with("devices.") || method.starts_with("ai.") {
            self.cancel_idle_exit();
        }
        match method {
            method if method.starts_with("ai.") => {
                let weak = self.me.get().cloned().ok_or_else(|| crate::ai::error("ai.failed"))?;
                let backend: Arc<crate::mcp::Backend> = Arc::new(move |method, params| {
                    let weak = weak.clone();
                    Box::pin(async move {
                        let agent = weak.upgrade().ok_or_else(|| crate::ai::error("ai.failed"))?;
                        agent.dispatch_public(method, params).await
                    })
                });
                self.ai.dispatch(self.store.clone(), backend, &method[3..], params).await
            }
            method if method.starts_with("devices.") => {
                let _route=if matches!(method,"devices.list"|"devices.call"){None}else{Some(self.route_lock.write().await)};
                if _route.is_some(){anyhow::ensure!(!self.backup_jobs.running(),"backup.alreadyRunning");}
                self.devices.dispatch(&self.store,&method[8..],params).await.map_err(crate::devices::coded)
            },
            method if method.starts_with("deviceHost.") => {
                let _route=if method=="deviceHost.save"{Some(self.route_lock.write().await)}else{None};
                if method=="deviceHost.save" && self.devices.active().await{return Err(Coded{code:"device.closeFirst",message:"device.closeFirst".into()}.into());}
                crate::device_host::dispatch(&self.store,&method[11..],params).await.map_err(crate::device_host::coded)
            },
            method if method.starts_with("workflows.") => self.workflow_dispatch(&method[10..],params).await,
            "backup.start" => self.start_backup(serde_json::from_value(params)?).await,
            "backup.status" => self.backup_status().await,
            "backup.history" => Ok(json!({"items":crate::backup::history(&self.store).await?,
                "restored":paths::data_dir().join(".restored-workspace.json").is_file()})),
            "backup.cancel" => Ok(json!({"cancelled":self.backup_jobs.cancel(&str_param(&params, "id")?)})),
            "network.front_proxy.get" => Ok(self.store.front_proxy().await?.view()),
            "network.front_proxy.system" => Ok(crate::front_proxy::system_settings()),
            "network.front_proxy.set" => {
                let change: crate::front_proxy::Update = serde_json::from_value(params)
                    .map_err(|_| anyhow::anyhow!("Invalid front proxy fields"))?;
                let _route_edit = self.route_lock.write().await;
                if self.devices.active().await{return Err(Coded{code:"device.frontInUse",message:"device.frontInUse".into()}.into());}
                let mut running = self.running.lock().await;
                for entry in running.values_mut() {
                    anyhow::ensure!(entry.child.try_wait()?.is_some(), "Close all browser profiles before changing the global front proxy");
                }
                let config = self.store.front_proxy().await?.updated(change)?;
                self.store.save_front_proxy(&config).await?;
                Ok(config.view())
            }
            "network.front_proxy.test" => {
                let change: crate::front_proxy::Update = serde_json::from_value(params)
                    .map_err(|_| anyhow::anyhow!("Invalid front proxy fields"))?;
                let config = self.store.front_proxy().await?.updated(change)?;
                crate::front_proxy::test(&config).await
            }
            // The shell's in-app update stops the agent before it replaces the
            // files: on macOS the bundle is swapped under a running agent,
            // which would go on serving the old code beside the new shell until
            // the machine restarts (Windows' installer kills it, hooks.nsh).
            //
            // Refused while a profile is open. The agent holds its lock and
            // relays, and the shell asks the person to close them first; this
            // is the same rule, kept here too so no caller can skip it.
            // `when_idle`: the shell is quitting (macOS kept showing Fury as
            // "running in background" for as long as the agent it started was
            // alive, 10.10.2026). Nothing open: exit now. Profiles open: they
            // keep their agent, which exits once the last of them has closed
            // and pushed its bundle (start_reaper). Anything that uses the
            // agent again in the meantime -- the shell reopening, a launch,
            // MCP -- calls `status` or `profile.launch` and cancels that.
            "agent.shutdown" if params.get("when_idle").and_then(|v| v.as_bool()) == Some(true) => {
                self.exit_when_idle.store(true, std::sync::atomic::Ordering::SeqCst);
                let idle=self.idle().await;
                // The sole reaper checks the flag again at exit. A returning
                // shell or launch cancels even the currently-idle case.
                Ok(json!({ "stopping": idle, "when_idle": true }))
            }

            "agent.shutdown" => {
                let _gate = self.backup_lock.lock().await;
                if self.ai.active().await { return Err(crate::ai::error("ai.stopFirst")); }
                if !self.profile_operations.lock().unwrap_or_else(|e|e.into_inner()).is_empty() {
                    return Err(profile_busy());
                }
                if self.devices.active().await{return Err(Coded{code:"device.closeFirst",message:"device.closeFirst".into()}.into());}
                if self.backup_jobs.running() {
                    let agent = self.me.get().and_then(|weak| weak.upgrade()).ok_or_else(|| anyhow::anyhow!("backup.failed"))?;
                    tokio::spawn(async move {
                        loop {
                            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                            let _gate = agent.backup_lock.lock().await;
                            if !agent.backup_jobs.running() && !agent.ai.active().await && agent.running.lock().await.is_empty() && !agent.devices.active().await
                                && agent.profile_operations.lock().unwrap_or_else(|e|e.into_inner()).is_empty() {
                                std::process::exit(0);
                            }
                        }
                    });
                    return Ok(json!({"stopping":false,"waiting_for_backup":true}));
                }
                let open = self.running.lock().await.len();
                if open > 0 {
                    anyhow::bail!("{open} profile(s) are open; close them first");
                }
                tracing::info!("shutting down on request");
                // Reuse the sole reaper's guarded exit. A new data operation
                // or returning client cancels it instead of racing an
                // unconditional process exit scheduled before that work began.
                self.exit_when_idle.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(json!({ "stopping": true }))
            }

            "localApi.settings.get" => {
                let mut result = serde_json::to_value(self.local_api_settings())?;
                result["listener"] = serde_json::to_value(self.local_api_status())?;
                result["compatibility_listener"] = serde_json::to_value(self.compatibility_api_status())?;
                result["legacy_token_active"] = json!(crate::http::legacy_token()?.is_some());
                Ok(result)
            }
            "localApi.settings.save" => {
                let mut fields = serde_json::to_value(self.local_api_settings())?;
                let patch=params.as_object().ok_or_else(||anyhow::anyhow!("api.objectBodyRequired"))?;
                anyhow::ensure!(patch.keys().all(|key|["enabled","port","compatibility_enabled","compatibility_port"].contains(&key.as_str())),"api.queryInvalid");
                for (key,value) in patch { fields[key]=value.clone(); }
                let settings: crate::store::LocalApiSettings = serde_json::from_value(fields)?;
                anyhow::ensure!((1024..=u16::MAX).contains(&settings.port) && (1024..=u16::MAX).contains(&settings.compatibility_port), "api.portInvalid");
                anyhow::ensure!(!settings.enabled || !settings.compatibility_enabled || settings.port!=settings.compatibility_port,"api.portsMustDiffer");
                self.store.save_local_api_settings(&settings).await?;
                self.api_settings.send_replace(settings.clone());
                Ok(serde_json::to_value(settings)?)
            }
            "localApi.connection.test" => {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Input { token: String, compatibility: bool }
                let input:Input=serde_json::from_value(params)?;
                crate::http::test_connection(self,&input.token,input.compatibility).await
            }
            "localApi.tokens.list" => Ok(serde_json::to_value(self.store.api_tokens().await?)?),
            "localApi.tokens.create" => {
                let name = str_param(&params, "name")?;
                let scopes: Vec<String> = serde_json::from_value(
                    params.get("scopes").cloned().unwrap_or(serde_json::Value::Null),
                )
                .map_err(|_| anyhow::anyhow!("api.scopesInvalid"))?;
                crate::http::validate_api_scopes(&scopes)?;
                let never_expires = params
                    .get("never_expires")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true);
                let expires_at = if never_expires {
                    None
                } else {
                    let days = params
                        .get("expires_in_days")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(90);
                    anyhow::ensure!((1..=3650).contains(&days), "api.expiryInvalid");
                    Some(
                        time::OffsetDateTime::now_utc().unix_timestamp()
                            + days * 24 * 60 * 60,
                    )
                };
                let token = crate::http::new_api_token();
                let summary = self
                    .store
                    .create_api_token(
                        &name,
                        &crate::http::api_token_hash(&token),
                        &scopes,
                        expires_at,
                    )
                    .await?;
                let mut result = serde_json::to_value(summary)?;
                result["token"] = json!(token);
                Ok(result)
            }
            "localApi.tokens.revoke" => {
                let id = str_param(&params, "id")?;
                Ok(json!({ "revoked": self.store.revoke_api_token(&id).await? }))
            }
            "localApi.legacyToken.rotate" => {
                Ok(json!({ "token": crate::http::rotate_legacy_token()? }))
            }
            "localApi.legacyToken.revoke" => {
                Ok(json!({ "revoked": crate::http::revoke_legacy_token()? }))
            }
            "status" => {
                let running = self.running.lock().await;
                Ok(json!({
                    "version": env!("CARGO_PKG_VERSION"),
                    "devices_active": self.devices.active().await,
                    "front_proxy_enabled": self.store.front_proxy().await.map(|c| c.enabled).unwrap_or(false),
                    "core": self.core().map(|p| p.display().to_string()),
                    // Installed but the wrong Chrome: what it is and what is
                    // needed, for the shell to say so in its own language.
                    "core_outdated": crate::core_binary()
                        .and_then(|exe| crate::core_outdated(&exe))
                        .map(|have| json!({ "have": have, "need": crate::CHROME_MAJOR })),
                    // The right Chrome, an older build of it. Not blocking:
                    // `have` is the release it came from, null when that was
                    // never recorded. See core_stale.
                    "core_stale": crate::core_binary()
                        .and_then(|exe| crate::core_stale(&exe))
                        .map(|have| json!({ "have": have, "need": crate::CORE_BUILD })),
                    // Why there is no core, when the reason is not "you have
                    // not installed one". The shell shows this verbatim: a
                    // stale FURY_CORE and a missing download need opposite
                    // actions, and "no browser found" describes both.
                    "core_problem": crate::core_lookup_problem(),
                    // Present always, not only while downloading: the shell
                    // needs to tell "never asked" from "finished" from "failed",
                    // and a field that appears and disappears makes that three
                    // states in two shapes.
                    "core_download": &*self.core_download.lock().await,
                    "core_dir": paths::core_dir().display().to_string(),
                    // So that "send me the log" is a path on the About screen
                    // rather than a question about where the application keeps
                    // its data on this operating system.
                    "log_file": paths::log_file().display().to_string(),
                    "running": running.keys().collect::<Vec<_>>(),
                    "data_dir": paths::data_dir().display().to_string(),
                }))
            }

            "personas.list" => Ok(serde_json::to_value(crate::personas::catalogue())?),

            "projects.list" => Ok(serde_json::to_value(self.store.projects().await?)?),
            "profileGroups.list" | "profileGroups.edit" => {
                let project = match params.get("project_id") {
                    None | Some(serde_json::Value::Null)=>None,
                    Some(serde_json::Value::String(id)) if !id.is_empty() && id.len()<=128=>Some(id.as_str()),
                    _=>return Err(Coded{code:"groups.invalid",message:"groups.invalid".into()}.into()),
                };
                let result = async {
                    if method == "profileGroups.list" {
                        self.store.profile_groups(project).await
                    } else {
                        anyhow::ensure!(params.to_string().len() <= 160 * 1024, "groups.invalid");
                        let edit: fury_shared::profile_groups::Edit = serde_json::from_value(
                            params.get("edit").cloned().ok_or_else(||anyhow::anyhow!("groups.invalid"))?
                        ).map_err(|_|anyhow::anyhow!("groups.invalid"))?;
                        self.store.edit_profile_groups(project, &edit).await
                    }
                }.await.map_err(|error| {
                    if error.to_string() == "identity.resetIncomplete" {
                        return identity::problem(error);
                    }
                    match fury_shared::profile_groups::error_code(&error.to_string()) {
                        Some(code)=>Coded { code, message:code.into() }.into(),
                        None=>error,
                    }
                })?;
                Ok(serde_json::to_value(result)?)
            }
            "projects.create" => {
                let name = str_param(&params, "name")?;
                let notes = params.get("notes").and_then(|v| v.as_str()).unwrap_or("");
                Ok(json!({ "id": self.store.create_project(&name, notes).await? }))
            }
            "projects.rename" => {
                let id = str_param(&params, "id")?;
                let name = str_param(&params, "name")?;
                let notes = params.get("notes").and_then(|v| v.as_str()).unwrap_or("");
                self.store.rename_project(&id, &name, notes).await?;
                Ok(json!({}))
            }
            "projects.delete" => {
                let _route = self.route_lock.try_write().map_err(|_| profile_busy())?;
                let id = str_param(&params, "id")?;
                let ids = self.store.profiles(Some(&id)).await?.into_iter().map(|p|p.id).collect::<Vec<_>>();
                let _operations = self.profile_operations_for(&ids).await?;
                self.store.delete_project(&id).await?;
                Ok(json!({}))
            }

            // Download the browser and install it, because a person pressed a
            // button. Returns at once: the download is minutes and the shell
            // watches `core_download` in `status`.
            //
            // Nothing schedules this. See core_download.rs for why that
            // sentence is the whole design.
            "core.download" => {
                // A missing core, or one older than this agent expects. The
                // second is what the "Update the browser" bar asks for, and
                // until 0.2.22 it was refused here with "a core is already
                // installed" -- which the bar swallowed, so the button did
                // nothing at all from 0.2.16 on (found 09.10.2026, by pressing
                // it). A current core is still refused: replacing a working
                // browser is not what any button here means.
                if let Some(exe) = self.core() {
                    if crate::core_stale(&exe).is_none() {
                        anyhow::bail!("the installed browser is already the build this version needs");
                    }
                    // Files of a running browser cannot be moved on Windows,
                    // and on macOS a profile would keep the old engine open.
                    if !self.running.lock().await.is_empty() {
                        return Err(Coded {
                            code: "err.closeProfilesFirst",
                            message: "close the open profiles first; the browser they run is the one being replaced".into(),
                        }
                        .into());
                    }
                }
                crate::core_download::start(Arc::clone(&self.core_download), None, None).await?;
                Ok(json!({ "started": true }))
            }
            // Same thing the shell shows in its bar, on its own, for the CLI
            // and for anybody polling without wanting the rest of `status`.
            "core.downloadStatus" => Ok(serde_json::to_value(&*self.core_download.lock().await)?),
            "core.versions" => crate::cores::inventory(&self.store).await.map_err(core_error),
            "core.installVersion" => {
                let version=str_param(&params,"version")?.to_owned();
                let path=params.get("path").and_then(|v|v.as_str()).filter(|p|!p.is_empty()).map(std::path::PathBuf::from);
                crate::core_download::start(Arc::clone(&self.core_download),Some(version),path).await.map_err(core_error)?;
                Ok(json!({"started":true}))
            }
            "core.cancelDownload" => {crate::core_download::cancel(&self.core_download).await?;Ok(json!({"cancelled":true}))}
            "core.removeVersion" => {let _route=self.route_lock.write().await;crate::cores::remove(&self.store,&str_param(&params,"version")?).await.map_err(core_error)?;Ok(json!({"removed":true}))}
            "core.profileStatus" => Ok(serde_json::to_value(crate::cores::profile::status(&str_param(&params,"id")?).map_err(core_error)?)?),
            "core.switchProfile" | "core.restoreProfile" | "core.keepProfile" => {
                let _route=self.route_lock.read().await;
                let id=str_param(&params,"id")?;
                if self.running.lock().await.get_mut(&id).is_some_and(|r|r.child.try_wait().is_ok_and(|s|s.is_none())) {
                    return Err(core_error(anyhow::anyhow!("core.inUse")));
                }
                let _operation = self.profile_operation(&id).await?;
                let ack=params.get("ack").and_then(|v|v.as_bool()).unwrap_or(false);
                match method {
                    "core.switchProfile"=>crate::cores::profile::switch(&self.store,&id,&str_param(&params,"version")?,ack).await,
                    "core.restoreProfile"=>crate::cores::profile::restore(&self.store,&id,ack).await,
                    _=>crate::cores::profile::keep(&id,ack),
                }.map_err(core_error)?;
                Ok(json!({"completed":true}))
            }

            "proxies.get" => {
                let id = str_param(&params, "id")?;
                Ok(serde_json::to_value(self.store.proxy(&id).await?)?)
            }
            "proxies.list" => {
                let signature=crate::proxy_import::front_signature(&self.store.front_proxy().await?);
                let mut rows=Vec::new();
                for p in self.store.proxies().await? {
                    let mut v=serde_json::to_value(&p)?;
                    if let Ok(parsed)=fury_shared::proxy_list::parse_line(&p.url()) {
                        v["session"]=serde_json::to_value(fury_shared::proxy_session::describe(&parsed))?;
                    }
                    let references=self.store.proxy_references(&p.id).await?;
                    v["bound_count"]=json!(references.len());
                    let mut running=self.running.lock().await;
                    let count=references.iter().filter(|id|running.get_mut(*id).is_some_and(|entry|entry.child.try_wait().ok().flatten().is_none())).count();
                    drop(running);
                    v["running_count"]=json!(count);
                    if let Ok(Some(mut last))=self.store.local_value(&format!("proxy_check:{}",p.id)).await {
                        let changed=last.get("front_signature").and_then(|v|v.as_str())!=Some(signature.as_str());
                        last.as_object_mut().map(|o|o.remove("front_signature"));
                        last["route_changed"]=json!(changed); v["last_check"]=last;
                    }
                    rows.push(v);
                }
                Ok(json!(rows))
            },
            // How big is it, and how much of that is throwaway.
            //
            // Profiles reach hundreds of megabytes and until now nothing showed
            // it, so the only way to reclaim anything was to delete the profile
            // and the account with it.
            "profiles.usage" => {
                let id = str_param(&params, "id")?;
                let u = crate::usage::measure(&paths::profile_dir(&id))?;
                Ok(serde_json::to_value(u)?)
            }

            // Removes the caches and nothing else. The list is
            // bundle::SKIP_CACHES — the same one the sync uses, chosen by
            // measuring real profiles, and deliberately NOT containing
            // `Service Worker` or `Network Action Predictor`.
            //
            // Refused while the browser is open. Chromium holds these
            // directories, and on Windows removing a tree with a live handle in
            // it fails halfway — a half-deleted cache is worse than a full one,
            // and the operator would have no way to tell it happened.
            "profiles.trim" => {
                let id = str_param(&params, "id")?;
                let _operation = self.profile_operation(&id).await?;
                if self.running.lock().await.contains_key(&id) {
                    anyhow::bail!("close the profile first — Chromium holds its cache open");
                }
                let t = crate::usage::trim(&paths::profile_dir(&id))?;
                Ok(serde_json::to_value(t)?)
            }

            // A .crx, by path. The agent reads it rather than the shell, for
            // the same reason install-core takes a path: whatever unpacks an
            // archive into a profile directory belongs on the side that owns
            // the profile directory.
            // Which Chromium-family browsers are on this machine, and what is
            // inside them. Discovery only — nothing is copied until asked.
            "import.browsers" => {
                Ok(serde_json::to_value(crate::import_browser::discover())?)
            }

            // Copy one of them into a profile that already exists.
            //
            // Deliberately NOT "create a profile and import into it". Profiles
            // are made one way — `profiles.upsert` — and a second creation path
            // is a second place deciding what a new profile looks like, which
            // is how one of them ends up without a persona or without a seed.
            // The shell creates it the ordinary way and then calls this.
            //
            // The result carries `cookies_skipped`, and the caller is expected
            // to SHOW it. Chrome's jar is encrypted with Chrome's own key from
            // the system keychain; copying it produces a file this core cannot
            // read, and Chromium's answer to an undecryptable jar is to discard
            // the rows rather than to complain. An import that quietly carried
            // it would report success and open signed out of everything.
            "import.profile" => {
                let _route = self.route_lock.try_read().map_err(|_| profile_busy())?;
                let id = str_param(&params, "profile_id")?;
                let _operation = self.profile_operation(&id).await?;
                let source = str_param(&params, "path")?;

                self.require_data_closed(&id).await?;
                if self.store.profile(&id).await?.is_none() {
                    anyhow::bail!("no profile {id}");
                }

                let report = crate::import_browser::import(
                    std::path::Path::new(&source),
                    &paths::profile_dir(&id).join("Default"),
                )?;
                Ok(serde_json::to_value(report)?)
            }

            // Other anti-detect browsers, through their APIs
            // (import_antidetect/). Reading only: the shell creates each
            // profile the ordinary way, as with `import.profile`, and hands
            // the cookies to `profile.cookies.import`. The token is a
            // parameter of each call and is kept nowhere.
            "import.vendor.list" | "import.vendor.profile" => {
                let vendor = crate::import_antidetect::Vendor::parse(&str_param(&params, "vendor")?)?;
                let access = crate::import_antidetect::Access {
                    token: params.get("token").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
                    base: params.get("base").and_then(|v| v.as_str()).map(str::to_string),
                };
                if method == "import.vendor.list" {
                    let profiles = crate::import_antidetect::list(vendor, &access).await?;
                    Ok(serde_json::to_value(profiles)?)
                } else {
                    let summary: crate::import_antidetect::Summary = serde_json::from_value(
                        params.get("profile").cloned().unwrap_or(serde_json::Value::Null),
                    )
                    .map_err(|e| anyhow::anyhow!("missing or malformed parameter \"profile\": {e}"))?;
                    let detail = crate::import_antidetect::profile(vendor, &access, &summary).await?;
                    Ok(serde_json::to_value(detail)?)
                }
            }

            // Named blocklists, shared between profiles. A profile names the
            // ones it wants; `profiles.upsert` carries the names.
            "blocklists.list" => {
                let dir = paths::blocklists_dir();
                let mut out = Vec::new();
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                    files.sort();
                    for f in files {
                        if f.extension().and_then(|e| e.to_str()) != Some("txt") {
                            continue;
                        }
                        let name = f.file_stem().unwrap_or_default().to_string_lossy().to_string();
                        // Parsed rather than counted by lines: what matters is
                        // how many domains it will actually block, and a list
                        // is mostly comments.
                        let parsed = std::fs::read_to_string(&f)
                            .map(|t| crate::blocklist::Blocklist::parse(&t))
                            .unwrap_or_default();
                        out.push(json!({
                            "name": name,
                            "domains": parsed.len(),
                            "allow_only": parsed.is_allow_only(),
                            "local": parsed.is_local(),
                        }));
                    }
                }
                Ok(json!(out))
            }

            "blocklists.upsert" => {
                let name = str_param(&params, "name")?;
                let text = str_param(&params, "text")?;
                let file = blocklist_path(&name)?;
                std::fs::create_dir_all(paths::blocklists_dir())?;
                // Parsed before it is written, so a list that turns out to
                // contain nothing usable says so now rather than at the next
                // launch.
                let parsed = crate::blocklist::Blocklist::parse(&text);
                std::fs::write(&file, text)?;
                Ok(json!({ "name": name, "domains": parsed.len(), "allow_only": parsed.is_allow_only(), "local": parsed.is_local() }))
            }

            // The text as written, for the editor. A list is a file the
            // operator pasted; giving back the parsed set would lose their
            // comments and their order.
            "blocklists.read" => {
                let name = str_param(&params, "name")?;
                let file = blocklist_path(&name)?;
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                Ok(json!({ "name": name, "text": text }))
            }

            // Saved templates for the batch dialog (5.6). Stored whole in one
            // file: the shape is the dialog's, and a table for a dozen named
            // presets would be a schema for a form.
            "templates.list" => Ok(read_templates()),
            "templates.save" => {
                let mut list = read_templates().as_array().cloned().unwrap_or_default();
                let tpl = params.get("template").cloned().unwrap_or(serde_json::Value::Null);
                let name = tpl.get("name").and_then(|v| v.as_str()).map(str::trim).unwrap_or("").to_string();
                let name = name.as_str();
                if name.is_empty() {
                    anyhow::bail!("a template needs a name");
                }
                // Same name replaces: "save" on a preset that exists is an edit.
                list.retain(|t| t.get("name").and_then(|v| v.as_str()).map(str::trim) != Some(name));
                list.push(tpl);
                list.sort_by(|a, b| {
                    a.get("name").and_then(|v| v.as_str()).unwrap_or("")
                        .to_lowercase()
                        .cmp(&b.get("name").and_then(|v| v.as_str()).unwrap_or("").to_lowercase())
                });
                write_templates(&list)?;
                Ok(json!({ "saved": name }))
            }
            "templates.delete" => {
                let name = str_param(&params, "name")?;
                let mut list = read_templates().as_array().cloned().unwrap_or_default();
                list.retain(|t| t.get("name").and_then(|v| v.as_str()) != Some(name.as_str()));
                write_templates(&list)?;
                Ok(json!({ "deleted": true }))
            }

            "blocklists.delete" => {
                let name = str_param(&params, "name")?;
                let file = blocklist_path(&name)?;
                if file.is_file() {
                    std::fs::remove_file(&file)?;
                }
                Ok(json!({ "deleted": true }))
            }

            "extensions.preview" => self.gecko_extension_request("extensions.preview", params).await,

            "extensions.install" => {
                let id = str_param(&params, "profile_id")?;
                if LaunchRequest::is_team(&params) || self.extension_is_gecko(&id).await? {
                    return self.gecko_extension_request("extensions.install", params).await;
                }
                let running = self.running.lock().await;
                self.check_extension_target(&id).await?;
                if running.contains_key(&id) {
                    return Err(Coded { code: "ext.restartHint", message: "Close this environment before changing extensions.".into() }.into());
                }
                let source = extension_source(&params)?;
                // Named by id, so installing the same extension twice replaces
                // it instead of accumulating directories that all claim the
                // same identity.
                let dir = paths::extensions_dir(&id).join(source.id());
                let installed = source.install(&dir)?;
                let mut out = serde_json::to_value(installed)?;
                out["key_source"] = json!(source.key_source());
                Ok(out)
            }

            "extensions.list" => {
                if LaunchRequest::is_team(&params) {
                    return self.gecko_extension_request("extensions.list",params).await;
                }
                let id = str_param(&params, "profile_id")?;
                Ok(serde_json::to_value(self.installed_extensions(&id).await?)?)
            }

            // Every extension in every profile on this machine, grouped by
            // extension id: the Extensions section asks "where is uBlock
            // installed", not "what does profile X have". Read from disk per
            // profile, like `extensions.list`, for the same reason it does.
            "extensions.list_all" => {
                // This machine's profiles, plus the team profiles the shell
                // names: (id, name) pairs, since only the shell knows them.
                let mut profiles: Vec<(String, String)> = self
                    .store
                    .profiles(None)
                    .await?
                    .into_iter()
                    .map(|p| (p.id, p.name))
                    .collect();
                if let Some(extra) = params.get("team").and_then(|v| v.as_array()) {
                    for t in extra {
                        if let (Some(id), Some(name)) = (t.get("id").and_then(|v| v.as_str()), t.get("name").and_then(|v| v.as_str())) {
                            // The id goes into a path; a team id is a UUID.
                            if !profiles.iter().any(|(p, _)| p == id) && uuid::Uuid::parse_str(id).is_ok() {
                                profiles.push((id.to_string(), name.to_string()));
                            }
                        }
                    }
                }
                let mut by_id: std::collections::BTreeMap<String, serde_json::Value> = Default::default();
                for (pid, pname) in &profiles {
                    // Caller-supplied team ids do not authorize native cache reads.
                    // The shell merges their fresh authenticated inventory instead.
                    if self.extension_is_gecko(pid).await? && self.store.profile(pid).await?.is_none() {
                        continue;
                    }
                    for x in self.installed_extensions(pid).await? {
                        let entry = by_id.entry(x.id.clone()).or_insert_with(|| {
                            json!({ "id": x.id, "name": x.name, "version": x.version, "profiles": [] })
                        });
                        // The newest version wins the label; the row shows one
                        // name for one id.
                        if entry["version"].as_str().map(|v| v < x.version.as_str()).unwrap_or(true) {
                            entry["version"] = json!(x.version);
                            entry["name"] = json!(x.name);
                        }
                        entry["profiles"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!({ "id": pid, "name": pname, "version": x.version }));
                    }
                }
                Ok(json!(by_id.into_values().collect::<Vec<_>>()))
            }

            // One .crx into many profiles. Each install is independent — a
            // profile that is open is skipped and named rather than failing the
            // batch, since the file on disk would change under a running
            // browser.
            "extensions.install_many" => {
                let ids: Vec<String> = params
                    .get("profile_ids")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let source = extension_source(&params)?;
                let running = self.running.lock().await;
                let mut installed = Vec::new();
                let mut skipped = Vec::new();
                let mut about: Option<crate::ext::Installed> = None;
                for id in ids {
                    if let Err(error) = self.check_extension_target(&id).await {
                        skipped.push(json!({ "id": id, "reason": error.to_string() }));
                        continue;
                    }
                    if running.contains_key(&id) {
                        skipped.push(json!({ "id": id, "reason": "open" }));
                        continue;
                    }
                    let dir = paths::extensions_dir(&id).join(source.id());
                    match source.install(&dir) {
                        Ok(x) => {
                            about.get_or_insert(x);
                            installed.push(id);
                        }
                        Err(e) => skipped.push(json!({ "id": id, "reason": e.to_string() })),
                    }
                }
                Ok(json!({
                    "extension": about.map(|x| json!({ "id": x.id, "name": x.name, "version": x.version })),
                    "installed": installed,
                    "skipped": skipped,
                    "key_source": source.key_source(),
                }))
            }

            // What the Extensions section offers by one click. The list is
            // shared/extensions/catalogue.json, baked into fury-shared.
            "extensions.catalogue" => Ok(serde_json::to_value(fury_shared::extensions::all())?),

            // Install by Web Store id into many profiles. The package is
            // fetched once per distinct proxy — through that proxy — and the
            // key inside it must derive the id that was asked for (webstore.rs
            // says why both). A profile that is open is skipped and named, as
            // in `install_many`.
            "extensions.install_from_store" => {
                let ext_id = str_param(&params, "ext_id")?;
                if !fury_shared::extensions::is_id(&ext_id) {
                    anyhow::bail!("{ext_id:?} is not an extension id");
                }
                let ids: Vec<String> = params
                    .get("profile_ids")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let proxies = self.store.proxies().await?;
                // A team profile is not in this machine's store, and its proxy
                // lives on the server. The shell takes the profile's lock --
                // the server's own check that this person may change it --
                // opens the proxy credentials with the organisation key, and
                // passes the proxy here, exactly as it does for a launch.
                let inline: std::collections::HashMap<String, crate::store::Proxy> = params
                    .get("proxies")
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|e| anyhow::anyhow!("proxies: {e}"))?
                    .unwrap_or_default();
                let running = self.running.lock().await;
                // Route → the package fetched along it, or why it could not be.
                let mut fetched: std::collections::HashMap<Option<String>, Result<Vec<u8>, String>> = Default::default();
                let mut installed = Vec::new();
                let mut skipped = Vec::new();
                let mut about: Option<crate::ext::Installed> = None;
                for id in ids {
                    if let Err(error) = self.check_extension_target(&id).await {
                        skipped.push(json!({ "id": id, "reason": error.to_string() }));
                        continue;
                    }
                    if running.contains_key(&id) {
                        skipped.push(json!({ "id": id, "reason": "open" }));
                        continue;
                    }
                    let route = if let Some(proxy) = inline.get(&id) {
                        Some(proxy.url())
                    } else {
                        let Some(profile) = self.store.profile(&id).await? else {
                            skipped.push(json!({ "id": id, "reason": "no such profile" }));
                            continue;
                        };
                        let route = profile
                            .proxy_id
                            .as_deref()
                            .and_then(|pid| proxies.iter().find(|p| p.id == pid))
                            .map(|p| p.url());
                        if profile.proxy_id.is_some() && route.is_none() {
                            skipped.push(json!({ "id": id, "reason": "proxy_missing" }));
                            continue;
                        }
                        route
                    };
                    if !fetched.contains_key(&route) {
                        let front = self.store.front_proxy().await?.upstream()?;
                        let got = match crate::webstore::fetch(&ext_id, route.as_deref(), front).await {
                            Ok(bytes) => match crate::ext::parse(&bytes) {
                                Ok(parsed) if parsed.id == ext_id => Ok(bytes),
                                Ok(parsed) => Err(format!("id_mismatch:{}", parsed.id)),
                                Err(e) => Err(e.to_string()),
                            },
                            Err(e) => Err(format!("fetch:{e:#}")),
                        };
                        fetched.insert(route.clone(), got);
                    }
                    match &fetched[&route] {
                        Err(reason) => skipped.push(json!({ "id": id, "reason": reason })),
                        Ok(bytes) => {
                            let dir = paths::extensions_dir(&id).join(&ext_id);
                            match crate::ext::install(bytes, &dir) {
                                Ok(x) => {
                                    about.get_or_insert(x);
                                    installed.push(id);
                                }
                                Err(e) => skipped.push(json!({ "id": id, "reason": e.to_string() })),
                            }
                        }
                    }
                }
                Ok(json!({
                    "extension": about.map(|x| json!({ "id": x.id, "name": x.name, "version": x.version })),
                    "installed": installed,
                    "skipped": skipped,
                    "routes": fetched.len(),
                }))
            }

            "extensions.remove" => {
                let profile = str_param(&params, "profile_id")?;
                anyhow::ensure!(uuid::Uuid::parse_str(&profile).is_ok(), "invalid profile id");
                let ext = str_param(&params, "id")?;
                if LaunchRequest::is_team(&params) || (self.extension_is_gecko(&profile).await? && !fury_shared::extensions::is_id(&ext)) {
                    return self.gecko_extension_request("extensions.remove",params).await;
                }
                let running = self.running.lock().await;
                if running.contains_key(&profile) {
                    return Err(Coded { code: "ext.restartHint", message: "Close this environment before changing extensions.".into() }.into());
                }
                // Joined from a component that has to look like an id, so a
                // caller cannot walk out of the directory with "../".
                if ext.len() != 32 || !ext.bytes().all(|c| (b'a'..=b'p').contains(&c)) {
                    anyhow::bail!("{ext:?} is not an extension id");
                }
                let dir = paths::extensions_dir(&profile).join(&ext);
                if dir.is_dir() {
                    std::fs::remove_dir_all(&dir)?;
                }
                Ok(json!({ "removed": true }))
            }

            // One profile's extension, signed in, into others: the extension
            // and its storage are copied, so the copies are logged in wherever
            // the source is. ext::copy_with_state says what was measured.
            //
            // Every browser involved must be closed: LevelDB copied from under
            // a running browser is a snapshot of half a write, and one copied
            // into a running browser is overwritten on its next flush.
            //
            // A team profile takes two more rules, both about the launch that
            // follows, which pulls the server's bundle and writes it over this
            // directory file by file (bundle::unpack):
            //   - it must already be on this machine (`held`). Otherwise that
            //     first pull writes the server's copy of the same LevelDB over
            //     ours, and two databases mixed file by file are one corrupt
            //     database.
            //   - it is marked unsynced at the version it holds. The next launch
            //     then keeps the local copy if nobody uploaded since, and if
            //     somebody did, moves ours aside whole and takes theirs whole --
            //     never the mix. The next close uploads the copy as usual.
            "extensions.copy_with_state" => {
                let from = str_param(&params, "from_profile_id")?;
                let ext_id = str_param(&params, "ext_id")?;
                let ids: Vec<String> = params
                    .get("profile_ids")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                // Ids go into paths: a local id is the store's, a team id must
                // look like the UUID it is.
                if uuid::Uuid::parse_str(&from).is_err() {
                    anyhow::bail!("{from:?} is not a profile id");
                }
                // False copies the extension without its storage (ext::copy):
                // the profile editor's "from another profile", for a persona
                // that must not share the source's login.
                let with_state = params.get("with_state").and_then(|v| v.as_bool()).unwrap_or(true);
                let running = self.running.lock().await;
                // The source's files do not change while it runs; its storage does.
                if with_state && running.contains_key(&from) {
                    anyhow::bail!("source_open");
                }
                let source = paths::profile_dir(&from);
                let mut installed = Vec::new();
                let mut skipped = Vec::new();
                let mut about: Option<crate::ext::Installed> = None;
                for id in ids {
                    if id == from {
                        continue;
                    }
                    if let Err(error) = self.check_extension_target(&id).await {
                        skipped.push(json!({ "id": id, "reason": error.to_string() }));
                        continue;
                    }
                    if running.contains_key(&id) {
                        skipped.push(json!({ "id": id, "reason": "open" }));
                        continue;
                    }
                    let team_held = if self.store.profile(&id).await?.is_some() {
                        None
                    } else {
                        match crate::unsynced::held(&id) {
                            Some(v) => Some(v),
                            None => {
                                skipped.push(json!({ "id": id, "reason": "not_here" }));
                                continue;
                            }
                        }
                    };
                    let team_base = if team_held.is_some() && with_state {
                        match crate::unsynced::base(&id) {
                            Ok(base) => base,
                            Err(error) => {
                                skipped.push(json!({ "id": id, "reason": error.to_string() }));
                                continue;
                            }
                        }
                    } else {
                        None
                    };
                    match crate::ext::copy(&source, &paths::profile_dir(&id), &ext_id, with_state) {
                        Ok(x) => {
                            // An existing marker already names the version this
                            // copy grew from; replacing it would forget a session
                            // that never reached the server.
                            if let Some(v) = team_held.filter(|_| with_state) {
                                if team_base.is_none() {
                                    crate::unsynced::mark(&id, v);
                                }
                            }
                            about.get_or_insert(x);
                            installed.push(id);
                        }
                        // Not installed in the source is the same answer for
                        // every target; the batch stops rather than repeating it.
                        Err(e) if e.to_string() == "not_installed" => anyhow::bail!("not_installed"),
                        Err(e) => skipped.push(json!({ "id": id, "reason": format!("{e:#}") })),
                    }
                }
                Ok(json!({
                    "extension": about.map(|x| json!({ "id": x.id, "name": x.name, "version": x.version })),
                    "installed": installed,
                    "skipped": skipped,
                }))
            }

            // Saved proxies whose secrets read back blank, and asking the
            // keychain again. See Vault::retry.
            "vault.status" | "vault.retry" => {
                let available = if method == "vault.retry" {
                    // Off the runtime: the keychain may put up a dialog and
                    // block until it is answered.
                    let vault = std::sync::Arc::clone(self.store.vault_handle());
                    tokio::task::spawn_blocking(move || vault.retry()).await?
                } else {
                    self.store.vault_available()
                };
                Ok(json!({ "available": available, "unreadable": self.store.unreadable_proxies().await? }))
            }

            "proxies.draft.get" | "proxies.draft.set" | "proxies.draft.clear" => {
                let scope=str_param(&params,"scope")?;
                let key=crate::proxy_import::draft_key(&scope)?;
                let _draft=self.import_lock.lock().await;
                if method=="proxies.draft.get" {return Ok(self.store.local_value(&key).await?.unwrap_or(serde_json::Value::Null));}
                if method=="proxies.draft.clear" {self.store.save_local_value(&key,None).await?;}
                else {
                    let value=params.get("draft").ok_or_else(||anyhow::anyhow!("Missing draft"))?;
                    crate::proxy_import::validate_draft(value)?;
                    self.store.save_local_value(&key,Some(value)).await?;
                }
                Ok(json!({"saved":true}))
            }
            "proxies.source" => {
                let action=params["action"].as_str().unwrap_or("");
                let result=async {
                    if matches!(action,"cancel"|"get"|"clear") {
                        return crate::proxy_source::handle(&self.store,&self.source_requests,&self.proxy_protocols,&params).await;
                    }
                    let _route=self.route_lock.read().await;
                    let _import=if action=="import" {Some(self.import_lock.lock().await)} else {None};
                    crate::proxy_source::handle(&self.store,&self.source_requests,&self.proxy_protocols,&params).await
                }.await;
                result.map_err(|e:anyhow::Error|Coded{code:crate::proxy_source::error_code(&e),message:"The supplier operation did not complete; saved proxies and the previous valid preview were preserved".into()}.into())
            }
            "proxyPools.list" => Ok(serde_json::to_value(self.store.proxy_pools().await?)?),
            "proxyPools.save" => {
                let _route = self.route_lock.write().await;
                let id = params.get("id").and_then(|value| value.as_str());
                let name = str_param(&params, "name")?;
                let members: Vec<crate::store::ProxyPoolMemberInput> = serde_json::from_value(
                    params.get("members").cloned().unwrap_or_else(|| json!([])),
                )?;
                let id = self.store.save_proxy_pool(id, &name, &members).await.map_err(proxy_pool_error)?;
                Ok(json!({ "id": id }))
            }
            "proxyPools.delete" => {
                let _route = self.route_lock.write().await;
                let id = str_param(&params, "id")?;
                let deleted = self.store.delete_proxy_pool(&id).await.map_err(proxy_pool_error)?;
                Ok(json!({ "deleted": deleted }))
            }
            "proxyPools.recoverLease" => {
                let _route = self.route_lock.write().await;
                let id = str_param(&params, "id")?;
                let confirmed = params.get("confirm_closed").and_then(|value| value.as_bool()) == Some(true);
                let released = self.store.release_recovered_proxy_lease(&id, confirmed).await.map_err(proxy_pool_error)?;
                Ok(json!({ "released": released }))
            }
            "proxies.upsert" => {
                let _edit=self.route_lock.write().await;
                let proxy: Proxy = serde_json::from_value(params.clone())?;
                if let Some(expected) = params.get("_api_if_match").and_then(|value| value.as_str()) {
                    let current = self.store.proxy(&proxy.id).await?
                        .ok_or_else(|| anyhow::anyhow!("api.resourceNotFound"))?;
                    let current = serde_json::to_value(current)?;
                    if crate::http::resource_etag(&current) != expected {
                        return Err(Coded { code: "api.versionConflict", message: "This proxy changed. Refresh it and review your edits.".into() }.into());
                    }
                }
                self.validate_local_proxy(&proxy).await?;
                let changed=if proxy.id.is_empty(){false}else{self.store.proxy(&proxy.id).await?.is_some_and(|old|old.url()!=proxy.url())};
                let id=self.store.upsert_proxy(&proxy).await?;
                self.store.save_local_value(&format!("proxy_check:{id}"),None).await?;
                if changed {self.store.record_exit(&id,None,None,None,None).await?;}
                Ok(json!({ "id": id }))
            }
            "proxies.renewSession" => {
                let _edit = self.route_lock.write().await;
                let id = str_param(&params, "id")?;
                let revision = str_param(&params, "expected_revision")?;
                anyhow::ensure!(revision.len()==64 && revision.bytes().all(|b| b.is_ascii_hexdigit()), "Invalid session revision");
                self.ensure_proxy_idle(&id).await?;
                let proxy = self.store.proxy(&id).await?.ok_or_else(||anyhow::anyhow!("Proxy not found"))?;
                let parsed = fury_shared::proxy_list::parse_line(&proxy.url())?;
                let info = fury_shared::proxy_session::describe(&parsed).ok_or_else(||anyhow::anyhow!("This proxy has no recognized session format"))?;
                if info.revision != revision {
                    return Err(Coded {code:"ps.changed",message:"The session changed. Refresh the proxy and review it before trying again".into()}.into());
                }
                let session = if info.format=="session" {
                    use rand::Rng;
                    format!("{:08}", rand::thread_rng().gen_range(0..100_000_000u32))
                } else { format!("{:08x}",rand::random::<u32>()) };
                let updated = self.store.replace_proxy_session(&id,&revision,&session).await?
                    .ok_or_else(|| Coded {code:"ps.changed",message:"The session changed or the generated identifier is already in use. Refresh and try again".into()})?;
                Ok(json!({"id":id,"session":updated}))
            }
            "proxies.previewImport" => {
                let text=str_param(&params,"text")?;
                let options=crate::proxy_import::Options::read(&params)?;
                let mut existing=std::collections::HashSet::new();
                if params.get("include_existing").and_then(|v|v.as_bool())!=Some(false) {
                    for p in self.store.proxies().await? {
                        if let Ok(p)=fury_shared::proxy_list::parse_line(&p.url()) {existing.insert(p.identity());}
                    }
                }
                crate::proxy_import::preview_with_existing(&text,&options.protocol,&existing)
            }
            "proxies.resolveImportKind" => {
                let text=str_param(&params,"text")?;
                let mut rows=fury_shared::proxy_list::parse_import(&text,"auto")?;
                anyhow::ensure!(rows.len()==1,"Identify exactly one proxy line");
                let mut p=rows.remove(0).1?;
                let _route=self.route_lock.read().await;
                let front=self.store.front_proxy().await?.upstream()?;
                match crate::proxy_import::resolve(&mut p,front.as_ref(),params["checker_url"].as_str()).await {
                    Ok(())=>Ok(json!({"kind":p.scheme})),
                    Err(error)=>Ok(json!({"kind":"auto","error_code":crate::proxy_import::identification_error(&error)})),
                }
            }
            "proxies.checkImport" => {
                let _route=self.route_lock.read().await;
                let text=str_param(&params,"text")?;
                let options=crate::proxy_import::Options::read(&params)?;
                let mut rows=fury_shared::proxy_list::parse_import(&text,&options.protocol)?;
                anyhow::ensure!(rows.len()==1,"Check exactly one proxy line at a time");
                let mut p=rows.remove(0).1?;
                let automatic=p.scheme=="auto";
                if automatic {p.scheme="socks5".into();}
                let front = self.store.front_proxy().await?.resolved()?;
                crate::proxy_import::check(&self.store,&front,&self.proxy_protocols,&p.url(),automatic,options.checker.as_deref(),None).await
            }
            "proxies.importMany" => {
                let _route=self.route_lock.read().await;
                let text=str_param(&params,"text")?;
                let options=crate::proxy_import::Options::read(&params)?;
                let _lease=self.import_lock.lock().await;
                crate::proxy_import::save(&self.store,&text,options).await
            }

            // Which protocol a pasted `host:port:user:pass` speaks. Talks only
            // to the address the operator just pasted, and without the
            // credentials — see `relay::sniff_kind`.
            "proxies.sniff" => {
                let host = str_param(&params, "host")?;
                let port = params
                    .get("port")
                    .and_then(|v| v.as_u64())
                    .and_then(|p| u16::try_from(p).ok())
                    .filter(|p| *p > 0)
                    .ok_or_else(|| anyhow::anyhow!("missing parameter \"port\""))?;
                let front = self.store.front_proxy().await?.upstream()?;
                let kind = crate::relay::sniff_kind(host.trim(), port, front.as_ref()).await;
                tracing::info!(kind, "sniffed a pasted proxy's protocol");
                Ok(json!({ "kind": kind }))
            }

            // Does this exit actually work, and where does it come out?
            //
            // The one place the agent talks to a third party, and only when
            // someone presses the button. It has to: the exit IP is by
            // definition something only the far end can report. The service is
            // configurable for exactly that reason — an operator who does not
            // want to tell ipinfo.io that this proxy exists can point
            // FURY_IP_CHECK at their own.
            "proxies.check" => {
                let _route=self.route_lock.read().await;
                let mut url = str_param(&params, "url")?;
                let stored = if url.is_empty() {
                    let id = str_param(&params, "id")?;
                    Some(self.store.proxy(&id).await?.ok_or_else(|| anyhow::anyhow!("no such proxy"))?)
                } else {
                    None
                };
                if let Some(proxy) = &stored {
                    url = proxy.url();
                }
                let checker_url=params.get("checker_url").and_then(|v|v.as_str()).filter(|s|!s.trim().is_empty())
                    .or_else(||stored.as_ref().and_then(|p|p.checker_url.as_deref()));
                // A typed form may pass an old ID for sealed credential lookup.
                // Only a check of the stored route may update its observation.
                let id=stored.as_ref().map(|p|p.id.as_str());
                let front = self.store.front_proxy().await?.resolved()?;
                let mut result=crate::proxy_import::check(&self.store,&front,&self.proxy_protocols,&url,false,checker_url,id).await?;
                result["checked_at"]=json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64);
                if let Some(id)=id {
                    let signature=crate::proxy_import::front_signature(&front);
                    let safe=crate::proxy_import::observation(&result,&signature);
                    self.store.save_local_value(&format!("proxy_check:{id}"),Some(&safe)).await?;
                }
                Ok(result)
            }

            // The check, step by step, with the first failure named. See
            // diagnose.rs for why "could not connect" was not enough.
            "proxies.diagnose" => {
                let _route=self.route_lock.read().await;
                // Either the URL as typed, or the id of a stored proxy — a row
                // in the profile list knows the id and not the password, and
                // the password belongs here, not in the interface.
                let stored = match params.get("id").and_then(|v| v.as_str()) {
                    Some(id) => self.store.proxies().await?.into_iter().find(|p| p.id == id),
                    None => None,
                };
                let url = match params.get("url").and_then(|v| v.as_str()).filter(|u| !u.trim().is_empty()) {
                    Some(u) => u.to_string(),
                    None => stored
                        .as_ref()
                        .map(|p| p.url())
                        .ok_or_else(|| anyhow::anyhow!("missing parameter \"url\" (or an \"id\" of a stored proxy)"))?,
                };
                let checker_owned = params
                    .get("checker_url")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| stored.as_ref().and_then(|p| p.checker_url.clone()));
                let front = self.store.front_proxy().await?.upstream()?;
                let report = crate::diagnose::run(&url, checker_owned.as_deref(), front).await;
                // Remember a good exit the same way `check` does.
                if report.ok && params.get("url").and_then(|v|v.as_str()).is_none_or(|u|u.trim().is_empty()) {
                    if let Some(id) = params.get("id").and_then(|v| v.as_str()) {
                        let _ = self
                            .store
                            .record_exit(
                                id,
                                report.exit.ip.as_deref(),
                                report.exit.country.as_deref(),
                                report.exit.timezone.as_deref(),
                                None,
                            )
                            .await;
                    }
                }
                Ok(serde_json::to_value(report)?)
            }

            // Ask the provider for a new exit.
            //
            // Rotating residential and mobile proxies are sold with a link that
            // does this, and an operator who has to leave the app to curl it
            // will forget to — then wonder why two profiles share an IP. The
            // request goes out *through* the proxy being rotated, because
            // providers key rotation to the session that asks.
            "proxies.rotate" => {
                let _rotate=self.route_lock.write().await;
                let id = str_param(&params, "id")?;
                self.ensure_proxy_idle(&id).await?;
                let proxy = self
                    .store
                    .proxy(&id)
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("no such proxy"))?;

                let rotate = proxy
                    .rotate_url
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        anyhow::anyhow!("this proxy has no rotation link")
                    })?;

                // Through a relay of our own, which stops when `_relay` goes at
                // the end of this arm: reqwest cannot reach a WireGuard peer, and
                // reads a password holding `#` or `/` as the end of the login.
                let (route, _relay) = crate::relay::loopback(self.upstream(&proxy.url()).await?).await?;
                let client = reqwest::Client::builder()
                    .proxy(reqwest::Proxy::all(&route)?)
                    .timeout(std::time::Duration::from_secs(30))
                    .build()?;

                // Codes, not sentences: the shell says them in the operator's
                // language (px.rotateRefused / px.rotateFailed). The request
                // error itself is not passed on, since reqwest can quote the
                // link, and the link carries the provider's API key.
                match client.get(rotate).send().await {
                    Ok(res) if res.status().is_success() => {
                        // The provider has rotated by now, whatever the store
                        // says: a failed write must not report the rotation as
                        // failed. The old exit is cleared so nothing shows it as
                        // current; launch resolves the exit again anyway.
                        if let Err(e) = self.store.record_exit(&id, None, None, None, None).await {
                            tracing::warn!(proxy = %id, error = %e, "rotated, but the old exit could not be cleared");
                        }
                        self.store.save_local_value(&format!("proxy_check:{id}"),None).await?;
                        Ok(json!({ "ok": true, "status": res.status().as_u16() }))
                    }
                    Ok(res) => Ok(json!({
                        "ok": false,
                        "status": res.status().as_u16(),
                        "error_code": "rotateRefused",
                        "error": format!("The provider refused the rotation (HTTP {})", res.status().as_u16()),
                    })),
                    Err(_) => Ok(json!({
                        "ok": false,
                        "error_code": "rotateFailed",
                        "error": "The rotation link could not be reached through this proxy",
                    })),
                }
            }

            "proxies.delete" => {
                let _edit=self.route_lock.write().await;
                let id=str_param(&params,"id")?;
                if let Some(expected) = params.get("_api_if_match").and_then(|value| value.as_str()) {
                    let current = self.store.proxy(&id).await?
                        .ok_or_else(|| anyhow::anyhow!("api.resourceNotFound"))?;
                    let current = serde_json::to_value(current)?;
                    if crate::http::resource_etag(&current) != expected {
                        return Err(Coded { code: "api.versionConflict", message: "This proxy changed. Refresh it before deleting.".into() }.into());
                    }
                }
                if !self.store.proxy_references(&id).await?.is_empty()
                    || !self.store.proxy_pool_references(&id).await?.is_empty()
                    || self.store.devices().await?.iter().any(|d|d.proxy_id.as_deref()==Some(&id))
                {
                    return Err(Coded { code:"ux.deleteProtected", message:"Remove this proxy from its profiles and pools before deleting it".into() }.into());
                }
                self.store.delete_proxy(&id).await?;
                self.store.save_local_value(&format!("proxy_check:{id}"),None).await?;
                Ok(json!({}))
            }

            "profiles.get" => {
                let id = str_param(&params, "id")?;
                Ok(serde_json::to_value(self.store.profile(&id).await?)?)
            }
            "profiles.list" => {
                // No project_id means every profile on this machine. That is
                // the Profiles view and the ordinary case; a project narrows it.
                let project = params.get("project_id").and_then(|v| v.as_str());
                let mut profiles = self.store.profiles(project).await?;
                // try_wait here as well as in the reaper: the shell asks for
                // this list the instant a window closes, and answering "open"
                // for two seconds is the difference between the interface
                // feeling alive and feeling stuck.
                //
                // Asked, never removed. Removing a dead entry here took it away
                // from the reaper, whose `stop` is what pushes a team profile's
                // session and releases its lock; see `impl Drop for Running`.
                let running: std::collections::HashSet<String> = self
                    .running
                    .lock()
                    .await
                    .iter_mut()
                    .filter_map(|(id, entry)| {
                        matches!(entry.child.try_wait(), Ok(None)).then(|| id.clone())
                    })
                    .collect();
                let rotating = self.store.rotating_proxy_ids().await?;
                // The list is the only place the shell learns what is open, so
                // the answer has to come from the supervisor rather than from a
                // flag in the database that a crash would leave stale.
                let out: Vec<serde_json::Value> = profiles
                    .drain(..)
                    .map(|p| {
                        let mut v = serde_json::to_value(&p).unwrap_or_default();
                        v["running"] = json!(running.contains(&p.id));
                        if let Some(proxy) = &p.proxy {
                            v["proxy"]["has_rotation"] = json!(rotating.contains(&proxy.id));
                        }
                        v
                    })
                    .collect();
                Ok(serde_json::to_value(out)?)
            }
            "profiles.patchMetadata" => {
                let _edit = self.route_lock.write().await;
                let id = str_param(&params, "id")?;
                self.store.require_identity_ready(&id).await.map_err(identity::problem)?;
                let body = params.get("edit").cloned().ok_or_else(||anyhow::anyhow!("Annotation edit is required"))?;
                anyhow::ensure!(body.to_string().len() <= 128 * 1024, "Annotation edit exceeds the size limit");
                let edit: fury_shared::profile_metadata::Edit = serde_json::from_value(body)?;
                let current = self.store.patch_profile_metadata(&id, &edit).await?
                    .ok_or_else(||Coded { code:"pw.changed", message:"Annotations changed or this profile was removed. Refresh and review the preview before applying again".into() })?;
                Ok(json!({"id":id,"current":current}))
            }
            "profiles.upsert" => {
                let id = self.save_local_profile(params, crate::store::ProfileRelations::default(), None).await?;
                Ok(json!({ "id": id }))
            }
            // Make many at once. The one-at-a-time dialog is fine for a first
            // profile and useless for the two hundredth, which is the number
            // people actually run.
            //
            // Every profile gets its OWN seed and its own persona roll. That is
            // the whole safety property: the seed drives the canvas, audio and
            // geometry noise, so two profiles sharing one would produce
            // byte-identical fingerprints and link the accounts to each other
            // permanently — the exact failure this product exists to prevent,
            // committed two hundred times in one click. `upsert_profile`
            // generates the seed when it sees zero; nothing here supplies one.
            //
            // Sharing a persona between profiles is fine and is not the same
            // thing. A persona describes a machine millions of people own.
            "profiles.createMany" => {
                let _route=self.route_lock.try_read().map_err(|_| profile_busy())?;
                let _operations = self.profile_operations_for(&[]).await?;
                let count = params.get("count").and_then(|v| v.as_u64()).unwrap_or(0);
                if !(1..=500).contains(&count) {
                    anyhow::bail!(
                        "count must be between 1 and 500 — 500 profiles is already more \
                         than a person can supervise, and a typo in this field should not \
                         fill the database"
                    );
                }
                let template: Profile = serde_json::from_value(
                    params.get("template").cloned().unwrap_or(serde_json::Value::Null),
                )
                .map_err(|e| anyhow::anyhow!("template is not a profile: {e}"))?;

                fury_shared::profile_startup::validate(&template.start_urls)
                    .map_err(|code|Coded{code,message:code.into()})?;

                // "Shop {n}" numbers from 1. Without a placeholder the names are
                // suffixed, because two hundred profiles called the same thing
                // is a list nobody can work in.
                let pattern = params
                    .get("name_pattern")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let pattern = if pattern.is_empty() {
                    if template.name.trim().is_empty() { "Profile {n}".to_string() }
                    else { format!("{} {{n}}", template.name.trim()) }
                } else if pattern.contains("{n}") {
                    pattern
                } else {
                    format!("{pattern} {{n}}")
                };

                // Absent means "spread them over this computer's OS's machines
                // by how common each is" — see catalogue::pick_weighted_on.
                let pick_persona = template.persona_id.trim().is_empty();

                let mut made = Vec::new();
                let mut failed = Vec::new();
                for i in 1..=count {
                    let mut p = template.clone();
                    p.id = String::new();
                    p.fp_seed = 0;
                    p.name = pattern.replace("{n}", &i.to_string());
                    if pick_persona {
                        p.persona_id = fury_shared::catalogue::pick_weighted_on(
                            rand::random(),
                            fury_shared::catalogue::host_os(),
                        )
                        .id;
                    }
                    if let Ok(persona) = crate::personas::load(&p.persona_id) {
                        p.overrides.settle_for_new_profile(&persona);
                    }
                    match self.store.upsert_profile(&p).await {
                        Ok(id) => made.push(id),
                        // Partial success is the normal outcome of a loop over a
                        // database, and reporting only the count would leave an
                        // operator guessing which of the two hundred to redo.
                        Err(e) => failed.push(json!({ "n": i, "error": e.to_string() })),
                    }
                }
                Ok(json!({ "created": made, "failed": failed }))
            }

            // Copy a profile's setup without copying its identity.
            //
            // The line this feature lives or dies on: a clone that copies the
            // seed is not a second account, it is the same machine twice. The
            // canvas, audio and client-rects noise all derive from the seed, so
            // two profiles sharing one are byte-identical to every detector that
            // reads a canvas — which is every one of them. The accounts are then
            // linked for as long as they exist, and nothing about the interface
            // would have suggested it.
            //
            // So the seed is regenerated, and the browser data is not copied
            // either: cookies and local storage ARE the logged-in account, and a
            // clone that carried them would be two windows on one account rather
            // than two accounts. What is copied is the setup a person spent time
            // on — persona, proxy, timezone, languages, tags, notes, start URLs.
            //
            // The proxy IS shared, deliberately. Two profiles behind one exit is
            // a normal household; the operator can reassign afterwards, and
            // silently leaving the copy with no proxy would produce a profile
            // that refuses to launch for a reason nobody wrote down.
            // A different fingerprint for the same profile. Everything a site
            // has tied to the old one — canvas hash, audio hash, geometry —
            // stops matching, which is the point, and also why this is refused
            // while the browser is open: half a session on each seed is the
            // one thing worse than either.
            // This machine as a persona. Launches the installed Chrome at the
            // probe, converts, validates, returns — sends nothing. See capture.rs.
            // Synchronised windows. See mirror.rs for the design; here only the
            // plumbing: which running browsers join, and how the ones that are
            // not running get started with the debugging port the mirror needs.
            "mirror.start" => self.start_mirror(&params).await,
            "mirror.layout" | "mirror.distribute" | "mirror.configure" => {
                let result=match method {
                    "mirror.layout"=>self.mirror.layout(&params).await,
                    "mirror.distribute"=>self.mirror.distribute(&params).await,
                    _=>self.mirror.configure(&params).await,
                };
                result.map_err(|e:anyhow::Error|Coded{code:crate::mirror::error_code(&e),message:"The synchronizer operation did not complete; review its current member state".into()}.into())
            }

            // Warming: visit a list of sites in a profile so it has been
            // somewhere. See warm.rs for what it does and does not do.
            "warm.start" => {
                let ids: Vec<String> = params
                    .get("profile_ids")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let plan: crate::warm::Plan = serde_json::from_value(
                    params.get("plan").cloned().unwrap_or(serde_json::Value::Null),
                )
                .map_err(|e| anyhow::anyhow!("plan: {e}"))?;
                let mut started = Vec::new();
                let mut refused = Vec::new();
                for id in ids {
                    let open_without_cdp = {
                        let running = self.running.lock().await;
                        running.get(&id).map(|r| r.ws_endpoint.is_none()).unwrap_or(false)
                    };
                    if open_without_cdp {
                        refused.push(json!({ "id": id, "reason": "open_without_cdp" }));
                        continue;
                    }
                    let is_running = self.running.lock().await.contains_key(&id);
                    if !is_running {
                        if let Err(e) = self.launch(&id, LaunchRequest { cdp: true, ..Default::default() }).await {
                            refused.push(refusal(&id, &e));
                            continue;
                        }
                    }
                    let ws = self.running.lock().await.get(&id).and_then(|r| r.ws_endpoint.clone());
                    // A team profile is not in the store; the shell that
                    // opened it passes its name.
                    let name = match params.get("names").and_then(|n| n.get(&id)).and_then(|v| v.as_str()) {
                        Some(n) => n.to_string(),
                        None => self.store.profiles(None).await?.into_iter().find(|p| p.id == id).map(|p| p.name).unwrap_or_else(|| id.clone()),
                    };
                    let Some(ws) = ws else {
                        refused.push(json!({ "id": id, "reason": "no debugging port after launch" }));
                        continue;
                    };
                    match self.start_warm(&id, &name, &ws, plan.clone()).await {
                        Ok(()) => started.push(id),
                        Err(e) => refused.push(refusal(&id, &e)),
                    }
                }
                Ok(json!({ "started": started, "refused": refused }))
            }

            "warm.status" => Ok(serde_json::to_value(self.warmer.status().await)?),

            "warm.stop" => {
                let id = str_param(&params, "id")?;
                Ok(json!({ "stopping": self.warmer.stop(&id).await }))
            }

            "warm.clear" => {
                self.warmer.clear_finished().await;
                Ok(json!({ "cleared": true }))
            }

            "warm.defaults" => Ok(json!({ "urls": crate::warm::DEFAULT_URLS })),

            // Bookmark sets: folders of links given to many profiles, written
            // into each at its next launch. See bookmarks.rs.
            "bookmarks.list" => {
                let book = crate::bookmarks::Book::load(paths::bookmarks_file());
                Ok(json!({ "sets": book.live() }))
            }
            "bookmarks.save" => {
                let set: crate::bookmarks::Set = serde_json::from_value(params.get("set").cloned().unwrap_or_default())
                    .map_err(|e| anyhow::anyhow!("bookmark set: {e}"))?;
                let mut book = crate::bookmarks::Book::load(paths::bookmarks_file());
                Ok(json!({ "id": book.save(set)? }))
            }
            "bookmarks.delete" => {
                let id = str_param(&params, "id")?;
                let mut book = crate::bookmarks::Book::load(paths::bookmarks_file());
                Ok(json!({ "deleted": book.delete(&id)? }))
            }

            // Farming: warm-ups on a schedule, over days. See farm.rs.
            "farm.reload" => {self.farms.lock().await.reload_after_error()?;Ok(json!({"reloaded":true}))}
            "farm.list" => {
                self.task_list().await
            }
            "farm.create" => {
                let _workflow_guard=if params["spec"]["action"]=="workflow" {Some(self.workflow_lock.lock().await)}else{None};
                let mut spec: crate::farm::Spec = serde_json::from_value(params.get("spec").cloned().unwrap_or_default())
                    .map_err(|e| anyhow::anyhow!("plan: {e}"))?;
                if let Some(request)=spec.workflow.take() {
                    let snapshot_id=spec.request_id.clone().ok_or_else(||crate::workflow::error("wf.request"))?;
                    let previous={let farms=self.farms.lock().await;spec.request_id.as_ref().and_then(|request_id|
                        farms.list.iter().find(|f|f.spec.request_id.as_ref()==Some(request_id)).and_then(|f|f.spec.workflow.clone()))};
                    if let Some(previous)=previous {
                        let snapshot=previous.resolve(&self.store).await?;
                        if previous.id!=request.id || previous.version!=request.version || previous.debug!=request.debug
                            || previous.debug && previous.draft_revision!=request.draft_revision
                            || snapshot.definition.bindings(&request.bindings)?!=snapshot.bindings {
                            return Err(Coded{code:"task.changed",message:"task.changed".into()}.into());
                        }
                        spec.workflow=Some(previous);
                    }else{
                        let pinned=crate::workflow::Library::load(&self.store).await?.pin(request)?;
                        uuid::Uuid::parse_str(&snapshot_id).map_err(|_|crate::workflow::error("wf.request"))?;
                        spec.workflow=Some(pinned);
                    }
                }
                if let Some(invocation)=&spec.workflow {
                    let snapshot=invocation.resolve(&self.store).await?;
                    if snapshot.definition.script.is_some() {
                        if params["targets"].as_array().is_none_or(|ts|ts.iter().any(|t|t["origin"]!="local")) {return Err(crate::workflow::error("script.localOnly"));}
                        crate::workflow::Library::load(&self.store).await?.authorize_script(&snapshot)?.runtime.verify().await?;
                    }
                }
                let mut targets: Vec<crate::farm::Target> =
                    serde_json::from_value(params.get("targets").cloned().unwrap_or_default())
                        .map_err(|e| anyhow::anyhow!("profiles: {e}"))?;
                // A local profile's clock is known here, and may have changed
                // since the shell's list was drawn.
                let local = self.store.profiles(None).await?;
                let proxies = self.store.proxies().await?;
                for t in targets.iter_mut().filter(|t| t.is_local()) {
                    if t.resource==crate::farm::Resource::Device {
                        let d=self.store.device(&t.id).await?.ok_or_else(||Coded{code:"task.deviceMissing",message:"task.deviceMissing".into()})?;
                        t.name=d.name;t.timezone=None;
                    }else if let Some(p) = local.iter().find(|p| p.id == t.id) {
                        if (spec.trigger.is_some()||spec.workflow.as_ref().is_some_and(|w|w.script_trust.is_some())) && crate::gecko::is_pin(p.overrides.core_version.as_deref()) {return Err(crate::workflow::error("script.chromiumOnly"));}
                        t.name = p.name.clone();
                        let exit = p.proxy.as_ref().and_then(|x| proxies.iter().find(|q| q.id == x.id)).and_then(|q| q.last_timezone.clone());
                        t.timezone = p.timezone.clone().or(exit).or(t.timezone.take());
                    } else {return Err(Coded{code:"task.profileMissing",message:"task.profileMissing".into()}.into());}
                }
                if let Some(invocation)=spec.workflow.take() {
                    spec.workflow=Some(if invocation.snapshot_id.is_some(){invocation}else{
                        invocation.persist(&self.store,spec.request_id.clone().unwrap()).await?
                    });
                }
                let result = self.farms.lock().await.create(spec, targets, chrono::Utc::now().timestamp_millis().max(0) as u64);
                if result.is_err() {self.cleanup_workflow_records().await?;}
                let id=result?;
                Ok(json!({ "id": id }))
            }
            "farm.delete" => {
                let id = str_param(&params, "id")?;
                let deleted=self.farms.lock().await.delete(&id)?;
                self.cleanup_workflow_records().await?;
                Ok(json!({ "deleted": deleted }))
            }
            "farm.pause" => {
                let id = str_param(&params, "id")?;
                let paused = params.get("paused").and_then(|v| v.as_bool()).unwrap_or(true);
                let mut farms = self.farms.lock().await;
                farms.expect_revision(&id, params["expected_revision"].as_u64())?;
                Ok(json!({ "found": farms.pause(&id, paused)? }))
            }
            "farm.due" => {
                let open = self.open_ids().await;
                Ok(serde_json::to_value(self.farms.lock().await.due(chrono::Utc::now(), &open))?)
            }
            "farm.claim" => {
                let (farm, profile) = (str_param(&params, "farm_id")?, str_param(&params, "profile_id")?);
                let open = self.open_ids().await;
                let plan = self.farms.lock().await.claim(&farm, &profile, chrono::Utc::now(), &open)?;
                Ok(serde_json::to_value(plan)?)
            }
            "farm.fail" => {
                let (farm, profile) = (str_param(&params, "farm_id")?, str_param(&params, "profile_id")?);
                let error = params.get("error").and_then(|v| v.as_str()).unwrap_or("could not start");
                let run=str_param(&params,"run_id")?;
                let code=if error=="task.serverChanged" {"task.serverChanged"}else{"task.launch"};
                self.farms.lock().await.fail(&farm, &profile, &run, code)?;
                Ok(json!({ "ok": true }))
            }
            "farm.execute" => {
                let (farm,profile,run)=(str_param(&params,"farm_id")?,str_param(&params,"profile_id")?,str_param(&params,"run_id")?);
                let work=self.farms.lock().await.work(&farm,&profile,&run)?;
                self.begin_task(work).await?;
                Ok(json!({"started":true}))
            }
            "farm.cancel" => {
                let id=str_param(&params,"id")?;
                let runs={let mut farms=self.farms.lock().await;
                    farms.expect_revision(&id,params["expected_revision"].as_u64())?;
                    farms.cancel(&id)?};
                for (pid,run) in runs {self.warmer.stop_run(&pid,&run).await;}
                Ok(json!({"cancelled":true}))
            }
            "farm.retry" => {
                let id=str_param(&params,"id")?;
                let runs:Vec<String>=serde_json::from_value(params["run_ids"].clone())?;
                self.farms.lock().await.retry(&id,&runs,params["ack"].as_bool()==Some(true),chrono::Utc::now().timestamp_millis().max(0) as u64)?;
                Ok(json!({"retried":true}))
            }
            "farm.acknowledge" => {
                let id=str_param(&params,"id")?;
                self.farms.lock().await.acknowledge(&id)?;Ok(json!({"acknowledged":true}))
            }
            "farm.stage_applied" => {
                let (farm, profile) = (str_param(&params, "farm_id")?, str_param(&params, "profile_id")?);
                self.farms.lock().await.stage_applied(&farm, &profile)?;
                Ok(json!({ "ok": true }))
            }

            "mirror.stop" => {
                self.mirror_start_epoch.fetch_add(1,std::sync::atomic::Ordering::SeqCst);
                let _start=self.mirror_start.lock().await;
                self.mirror.stop().await;
                Ok(json!({ "stopped": true }))
            }

            "mirror.status" => Ok(serde_json::to_value(self.mirror.status().await)?),

            "persona.capture" => {
                let captured = crate::capture::run().await.map_err(anyhow::Error::msg)?;
                Ok(serde_json::to_value(captured)?)
            }

            "profiles.identity" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Identity { id: String, #[serde(default)] action: String, request: Option<serde_json::Value> }
                let request: Identity = serde_json::from_value(params).map_err(|error| identity::problem(error.into()))?;
                self.identity_command(&request.id, &request.action, request.request.unwrap_or(serde_json::Value::Null), None).await
            }

            "profiles.clone" => {
                let _route=self.route_lock.try_read().map_err(|_| profile_busy())?;
                let id = str_param(&params, "id")?;
                let _operation = self.profile_operation(&id).await?;
                let source = self
                    .store
                    .profile(&id)
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("no such profile"))?;

                fury_shared::profile_startup::validate(&source.start_urls)
                    .map_err(|code|Coded{code,message:code.into()})?;

                let count = params.get("count").and_then(|v| v.as_u64()).unwrap_or(1);
                if !(1..=500).contains(&count) {
                    anyhow::bail!("count must be between 1 and 500");
                }

                let mut made = Vec::new();
                let mut failed = Vec::new();
                for i in 1..=count {
                    let mut p = source.clone();
                    p.id = String::new();
                    // Regenerated by upsert_profile. Explicit rather than
                    // inherited: this zero is the whole safety property.
                    p.fp_seed = 0;
                    p.last_opened_at = None;
                    p.name = match params.get("name").and_then(|v| v.as_str()) {
                        Some(pattern) if pattern.contains("{n}") => {
                            pattern.replace("{n}", &i.to_string())
                        }
                        Some(pattern) if count == 1 => pattern.to_string(),
                        Some(pattern) => format!("{pattern} {i}"),
                        None if count == 1 => format!("{} copy", source.name),
                        None => format!("{} copy {i}", source.name),
                    };
                    // A copy is a new machine, so it starts the way a new one
                    // does. A memory set on the source was copied above and stays.
                    if let Ok(persona) = crate::personas::load(&p.persona_id) {
                        p.overrides.settle_for_new_profile(&persona);
                    }
                    match self.store.upsert_profile(&p).await {
                        Ok(new_id) => made.push(new_id),
                        Err(e) => failed.push(json!({ "n": i, "error": e.to_string() })),
                    }
                }
                Ok(json!({ "created": made, "failed": failed }))
            }

            "profiles.move" => {
                let ids: Vec<String> = params
                    .get("ids")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .ok_or_else(|| anyhow::anyhow!("missing parameter \"ids\""))?;
                // Absent or null means "out of every project", which is a
                // destination like any other, not a missing argument.
                let project = params.get("project_id").and_then(|v| v.as_str());
                let _route = self.route_lock.try_read().map_err(|_| profile_busy())?;
                let _operations = self.profile_operations_for(&ids).await?;
                Ok(json!({ "moved": self.store.move_profiles(&ids, project).await? }))
            }
            "profiles.delete" => {
                let _route = self.route_lock.try_write().map_err(|_| profile_busy())?;
                let id = str_param(&params, "id")?;
                let _operation = self.profile_operation(&id).await?;
                self.require_data_closed(&id).await?;
                if let Some(expected) = params.get("_api_if_match").and_then(|value| value.as_str()) {
                    let current = self.store.profile(&id).await?
                        .ok_or_else(|| anyhow::anyhow!("api.resourceNotFound"))?;
                    let current = serde_json::to_value(current)?;
                    if crate::http::resource_etag(&current) != expected {
                        return Err(Coded { code: "api.versionConflict", message: "This profile changed. Refresh it before deleting.".into() }.into());
                    }
                }
                self.store.delete_profile(&id).await?;
                Ok(json!({}))
            }

            // What a profile will claim to be, before it exists.
            //
            // The competition builds a fingerprint from independent dropdowns —
            // pick a user agent here, a GPU renderer there — which lets anyone
            // assemble a machine that cannot exist: a macOS user agent with an
            // NVIDIA renderer, a 15px Windows scrollbar on a Mac. Those are not
            // weaker disguises, they are *signals*: no real device looks like
            // that, so the combination itself is the tell. Deriving from a
            // measured persona and showing the result before saving is the
            // difference between choosing a device and inventing one.
            "profile.preview" => {
                let base = crate::personas::load(&str_param(&params, "persona_id")?)?;
                let catalogue = crate::personas::all();
                let mut overrides: fury_shared::overrides::MachineOverrides = params
                    .get("overrides")
                    .filter(|v| !v.is_null())
                    .map(|v| serde_json::from_value(v.clone()))
                    .transpose()?
                    .unwrap_or_default();
                // The dialog of a profile not saved yet has to show what saving
                // it will store, not the persona's own value.
                let is_new = params.get("is_new").and_then(|v| v.as_bool()).unwrap_or(false);
                if is_new {
                    overrides.settle_for_new_profile(&base);
                }
                // What the pickers may offer for this machine, answered with the
                // preview so the dialog never lists a value for the wrong OS.
                let options = fury_shared::overrides::options_for(&base, &catalogue);
                // An override that makes an impossible machine is shown, not
                // hidden: the preview falls back to the persona as it is and
                // lists the problems, and Save stays disabled on them.
                let (persona, override_problems) = match overrides.apply(&base, &catalogue) {
                    Ok(p) => (p, Vec::new()),
                    Err(errs) => (base.clone(), errs),
                };
                let seed = params.get("fp_seed").and_then(|v|v.as_str().and_then(fury_shared::persona::seed::from_hex).or_else(||v.as_i64().map(|n|n as u64))).unwrap_or(1);
                let languages: Vec<String> = params
                    .get("languages")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_else(|| vec!["en-US".into(), "en".into()]);
                let mut ctx = fury_shared::persona::ProfileContext {
                    timezone: params
                        .get("timezone")
                        .and_then(|v| v.as_str())
                        .unwrap_or("UTC")
                        .to_string(),
                    // The preview is what the profile WILL claim, so it resolves
                    // the UI locale exactly as the launch does. A preview that
                    // showed a different locale from the launch would be worse
                    // than no preview: it is read as a check that passed.
                    ui_locale: fury_shared::locale::ui_locale_for(
                        languages.first().map(|s| s.as_str()),
                    ),
                    // The preview has no proxy to ask, so it cannot know where
                    // the profile will come out. Showing a position here would
                    // be showing one the launch may not use.
                    geolocation: None,
                    languages,
                    chrome_major: crate::CHROME_MAJOR,
                    chrome_full_version: crate::CHROME_FULL_VERSION.to_string(),
                };

                overrides.apply_context(&mut ctx);

                let mut problems: Vec<String> = persona
                    .validate()
                    .err()
                    .map(|errs| errs.iter().map(|e| e.to_string()).collect())
                    .unwrap_or_default();
                problems.extend(override_problems);

                let mut cfg = persona.derive_core_config(seed.max(1), &ctx);
                overrides.apply_config(&mut cfg);
                if crate::gecko::is_pin(overrides.core_version.as_deref()){
                    match crate::gecko::expected(&cfg){Ok(value)=>cfg=value,Err(_)=>problems.push("Choose a desktop persona for this Firefox engine".into())}
                }
                let get = |path: &str| -> serde_json::Value {
                    path.split('.')
                        .try_fold(&cfg, |n, part| n.get(part))
                        .cloned()
                        .unwrap_or(serde_json::Value::Null)
                };
                let real_screen = get("screen.size").as_str() == Some("real");

                // The raw value is what sites read and stays as it is; on
                // Windows it is not the release (7.0.0 is Windows 10 1809),
                // so the release is named beside it. "Windows 7.0.0" alone
                // read as a bug (13.10.2026).
                let client_hints = if crate::gecko::is_pin(overrides.core_version.as_deref()) {"—".to_string()}else{
                    let platform = get("clientHints.platform").as_str().unwrap_or("").to_string();
                    let version = get("clientHints.platformVersion").as_str().unwrap_or("").to_string();
                    let release = if platform == "Windows" {
                        fury_shared::persona::windows_release_name(&version)
                            .map(|r| format!(" ({r})"))
                            .unwrap_or_default()
                    } else {
                        String::new()
                    };
                    format!(
                        "{platform} {version}{release} · {} · {}-bit",
                        get("clientHints.architecture").as_str().unwrap_or(""),
                        get("clientHints.bitness").as_str().unwrap_or("")
                    )
                };
                Ok(json!({
                    "user_agent": get("navigator.userAgent"),
                    "platform": get("navigator.platform"),
                    "languages": get("navigator.languages"),
                    "timezone": get("locale.timezone"),
                    "hardware_concurrency": get("navigator.hardwareConcurrency"),
                    "device_memory": get("navigator.deviceMemory"),
                    // Null when the profile reports the monitor it runs on
                    // (overrides::MONITOR_KEYS): the panel says so instead of
                    // showing the persona's size, which nothing reports.
                    "screen": (!real_screen).then(|| format!(
                        "{}×{}",
                        get("screen.width").as_i64().unwrap_or(0),
                        get("screen.height").as_i64().unwrap_or(0)
                    )),
                    "gpu_vendor": get("gpu.webglParams.UNMASKED_VENDOR_WEBGL"),
                    "gpu_renderer": get("gpu.webglParams.UNMASKED_RENDERER_WEBGL"),
                    "client_hints_platform": get("clientHints.platform"),
                    // The rest of what a page can read, so the panel shows
                    // what the persona claims rather than a tenth of it. A
                    // competitor lists 25 rows here; ours were 10, and a
                    // reader concluded there were 10 things spoofed (docs/12,
                    // audit of 12.09.2026).
                    "chrome_version": if crate::gecko::is_pin(overrides.core_version.as_deref()){json!(crate::gecko::VERSION)}else{get("clientHints.fullVersion")},
                    "client_hints": client_hints,
                    "avail": (!real_screen).then(|| format!(
                        "{}×{}",
                        get("screen.availWidth").as_i64().unwrap_or(0),
                        get("screen.availHeight").as_i64().unwrap_or(0)
                    )),
                    "device_pixel_ratio": get("screen.devicePixelRatio"),
                    "color_depth": get("screen.colorDepth"),
                    "max_touch_points": get("navigator.maxTouchPoints"),
                    "webgpu": match (get("gpu.webgpu.vendor").as_str(), get("gpu.webgpu.architecture").as_str()) {
                        (Some(v), Some(a)) => serde_json::Value::String(format!("{v} · {a}")),
                        _ => serde_json::Value::Null,
                    },
                    "webgl_extensions": get("gpu.webglExtensions").as_array().map(|a| a.len()).unwrap_or(0),
                    "audio_sample_rate": get("audio.sampleRate"),
                    "voices": get("speech.voices").as_array().map(|a| a.len()),
                    "media_devices": match get("mediaDevices") {
                        serde_json::Value::Null => serde_json::Value::Null,
                        m => serde_json::Value::String(format!(
                            "{} mic · {} cam · {} out",
                            m.get("audioInputCount").and_then(|v| v.as_u64()).unwrap_or(0),
                            m.get("videoInputCount").and_then(|v| v.as_u64()).unwrap_or(0),
                            m.get("audioOutputCount").and_then(|v| v.as_u64()).unwrap_or(0)
                        )),
                    },
                    "ui_locale": get("locale.locale"),
                    "webrtc": get("webrtc.ipHandlingPolicy"),
                    "js_heap_gb": get("engine.jsHeapSizeLimit").as_f64().map(|b| (b / 1073741824.0 * 10.0).round() / 10.0),
                    "persona_source": persona.source,
                    "persona_weight": persona.weight,
                    "fonts": get("fonts").as_array().map(|a| a.len()).unwrap_or(0),
                    // Named individually rather than as one "noise: on": these
                    // are independent streams, and a profile with canvas noise
                    // off is a materially different thing from one with it on.
                    "noise": {
                        "canvas": !get("noise.canvasSeed").is_null(),
                        "audio": !get("noise.audioSeed").is_null(),
                        "client_rects": !get("noise.clientRectsSeed").is_null(),
                    },
                    "problems": problems,
                    "options": options,
                    "geolocation": get("geolocation"),
                    // The persona's own values, so a picker can say what
                    // "as the machine has it" means.
                    "base": {
                        "screen": [base.screen.width, base.screen.height],
                        "device_pixel_ratio": base.screen.device_pixel_ratio,
                        "cores": base.cpu.cores,
                        "memory_gb": if is_new { overrides.memory_gb.unwrap_or(base.memory_gb) } else { base.memory_gb },
                        "gpu": base.gpu.webgl_renderer,
                    },
                }))
            }

            "projects.export" => {
                // Hold the existing route/lifecycle boundary until the
                // snapshot is sealed; a launch must not race the idle check.
                let _snapshot = self.route_lock.try_write().map_err(|_| profile_busy())?;
                let id = str_param(&params, "id")?;
                let ids = self.store.profiles(Some(&id)).await?.into_iter().map(|p|p.id).collect::<Vec<_>>();
                let _operations = self.profile_operations_for(&ids).await?;
                let dest = std::path::PathBuf::from(str_param(&params, "path")?);
                let passphrase = str_param(&params, "passphrase")?;
                let with_data = params
                    .get("with_data")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);

                // Nothing may be open: a browser writes its cookie jar on its
                // own schedule, so exporting a running profile copies a
                // half-written database that restores as a logged-out account.
                {
                    let running = self.running.lock().await;
                    let live = self.store.profiles(Some(&id)).await?;
                    if live.iter().any(|p| running.contains_key(&p.id)) {
                        anyhow::bail!(
                            "close the profiles in this project first — a browser writes its \
                             cookies on its own schedule, and copying them while it runs \
                             produces a profile that restores logged out"
                        );
                    }
                }

                let bytes = crate::transfer::export_project(
                    &self.store, &id, &dest, &passphrase, with_data, paths::profile_dir,
                )
                .await?;
                Ok(json!({ "path": dest.display().to_string(), "bytes": bytes }))
            }

            "projects.import" => {
                let _restore = self.route_lock.try_write().map_err(|_| profile_busy())?;
                let _operations = self.profile_operations_for(&[]).await?;
                let src = std::path::PathBuf::from(str_param(&params, "path")?);
                let passphrase = str_param(&params, "passphrase")?;
                let (project_id, count) = crate::transfer::import_project(
                    &self.store, &src, &passphrase, paths::profile_dir,
                )
                .await?;
                Ok(json!({ "project_id": project_id, "profiles": count }))
            }

            // Seal a profile into a bundle, and open one back.
            //
            // Here before sync needs it, and reachable on its own, because the
            // encryption is the part that has to be right: a sync layer built
            // on top of an untested seal would be discovered wrong by a server
            // holding readable cookies.
            // Cookies out, and cookies in.
            //
            // Both go through the browser rather than through its SQLite file —
            // see cookies.rs for why the file is not readable out-of-browser on
            // Windows at all, and why a badly written row costs a whole site's
            // session rather than one cookie.
            //
            // A closed profile is opened for the exchange and closed again.
            // Deliberately the ordinary launch and the ordinary stop, not a
            // quiet side path: in team mode the launch pulls the bundle and
            // takes the lock, and the stop packs and pushes. An import that
            // spawned its own browser would skip all four, and the cookies
            // would be on this machine and nowhere else.
            "profile.cookies.status" | "profile.cookies.cancel" => {
                let id = str_param(&params, "id")?;
                let request = str_param(&params, "request_id")?;
                let actor = params.get("server").filter(|value|!value.is_null())
                    .map(|value|serde_json::from_value::<crate::sync::Server>(value.clone())).transpose()?;
                self.cookie_progress(&id, &request, actor.as_ref(), method.ends_with("cancel"))
            }
            "profile.sites" => self.site_activity(params).await,
            "profile.cookies.pending" => self.pending_cookie_command(params).await,
            "profile.cookies.export" | "profile.cookies.import" | "profile.cookies.manage" => {
                let id = str_param(&params, "id")?;
                let incoming = if method.ends_with("manage") {
                    cookies::Exchange::Manage(serde_json::from_value::<crate::cookies::manage::Request>(
                        params.get("operation").cloned().unwrap_or(serde_json::Value::Null)).map_err(|_|Coded{code:"ck.invalid",message:"ck.invalid".into()})?)
                } else if method.ends_with("import") {
                    cookies::Exchange::Import(serde_json::from_value::<Vec<serde_json::Value>>(
                        params.get("cookies").cloned().ok_or_else(|| anyhow::anyhow!("missing cookies"))?,
                    ).map_err(|_| anyhow::anyhow!("cookies must be a JSON array"))?)
                } else { cookies::Exchange::Export };
                let actor = params.get("server").filter(|value| !value.is_null())
                    .map(|value| serde_json::from_value::<crate::sync::Server>(value.clone())).transpose()?;
                let request = params.get("request_id").and_then(|value|value.as_str())
                    .map(uuid::Uuid::parse_str).transpose()?.unwrap_or_else(uuid::Uuid::now_v7).to_string();
                let agent = self.me.get().and_then(|weak| weak.upgrade())
                    .ok_or_else(|| anyhow::anyhow!("profile.operationUnavailable"))?;
                // The worker owns launch -> exchange -> normal close. A vanished
                // client drops only this waiter, never the mandatory cleanup.
                let start = !matches!(&incoming,cookies::Exchange::Manage(crate::cookies::manage::Request::SiteCapabilities{}));
                tokio::spawn(agent.exchange_cookies(id, incoming, actor, request, None, start)).await
                    .map_err(|_| Coded { code: "ck.outcomeUnknown", message: "ck.outcomeUnknown".into() })?
            }

            "profile.pack" => {
                let _route = self.route_lock.try_read().map_err(|_| profile_busy())?;
                let id = str_param(&params, "id")?;
                let _operation = self.profile_operation(&id).await?;
                {
                    let running = self.running.lock().await;
                    if running.contains_key(&id) {
                        anyhow::bail!(
                            "close the profile first — a browser writes its cookie jar on its \
                             own schedule, and a bundle taken mid-run restores logged out"
                        );
                    }
                }
                let sealed = crate::bundle::pack(
                    &paths::profile_dir(&id),
                    &crate::bundle::Sealer::Machine(self.store.vault()),
                )?;
                let out = paths::data_dir().join("bundles");
                std::fs::create_dir_all(&out)?;
                let path = out.join(format!("{id}.bundle"));
                std::fs::write(&path, &sealed.bytes)?;
                Ok(json!({
                    "path": path.display().to_string(),
                    "bytes": sealed.bytes.len(),
                    "sha256": sealed.sha256,
                    "wrapped_key": sealed.wrapped_key,
                }))
            }

            // Send a profile that lives on this machine to a team server.
            //
            // The half only the agent can do. A local profile's browser data is
            // sealed under the MACHINE key -- deliberately, nothing else needs
            // to open it -- and a copy on the server has to be sealed under the
            // key derived from the organisation key, or the colleague it was
            // uploaded for cannot open it. Both keys are here and in no other
            // process: the machine key never leaves the vault, and the shell
            // hands down the one profile subkey rather than the organisation
            // key it came from.
            //
            // The profile must be closed, for the same reason profile.pack
            // insists: a browser writes its cookie jar on its own schedule, and
            // a bundle taken mid-run restores logged out.
            "profile.uploadTo" => {
                let _route = self.route_lock.try_read().map_err(|_| profile_busy())?;
                let id = str_param(&params, "id")?;
                let _operation = self.profile_operation(&id).await?;
                let remote_id = str_param(&params, "remote_id")?;
                let key = key_param(&params, "key")?.ok_or_else(|| anyhow::anyhow!("missing key"))?;
                let lock_token = str_param(&params, "lock_token")?;
                let server = crate::sync::Server {
                    url: str_param(&params, "url")?,
                    token: str_param(&params, "token")?,
                };

                {
                    let running = self.running.lock().await;
                    if running.contains_key(&id) {
                        anyhow::bail!(
                            "close the profile first — a browser writes its cookie jar on its \
                             own schedule, and a bundle taken mid-run restores logged out"
                        );
                    }
                }

                // The cookies first. They are under this machine's key, and
                // packed as they are they would arrive unreadable, which the
                // colleague's browser answers by deleting them. See rekey.rs.
                //
                // Refused when it cannot be done, not sent anyway: a profile
                // that stays here intact can be sent tomorrow, and one that
                // arrived signed out has already been saved that way.
                let dir = paths::profile_dir(&id);
                let rekeyed = match crate::rekey::jar(&dir) {
                    Some(jar) if crate::rekey::census(&dir.join(&jar)).await?.machine_bound > 0 => {
                        let profile = self
                            .store
                            .profile(&id)
                            .await?
                            .ok_or_else(|| anyhow::anyhow!("no such profile"))?;
                        let (config, ui_locale) = quiet_config(&profile)?;
                        let pin=profile.overrides.core_version.clone();
                        let selection=tokio::task::spawn_blocking(move||crate::cores::select(pin.as_deref())).await?.map_err(core_error)?;
                        let binary=&selection.path;

                        let core = crate::rekey::Core {
                            binary,
                            config: &config,
                            ui_locale: &ui_locale,
                        };
                        crate::rekey::rekey(
                            &dir,
                            &core,
                            fury_shared::keys::os_crypt_key(&key, &remote_id),
                        )
                        .await
                        .map_err(|e| {
                            anyhow::anyhow!(
                                "the profile was not sent: its cookies could not be converted \
                                 for the team ({e:#}). Nothing was changed on this machine"
                            )
                        })?
                    }
                    _ => None,
                };
                let swaps = rekeyed.as_ref().map(|r| r.swaps(&dir)).unwrap_or_default();

                let sealed = crate::bundle::pack_with(
                    &dir,
                    &crate::bundle::Sealer::Shared {
                        key,
                        vault: Some(self.store.vault()),
                    },
                    &swaps,
                )?;

                // base_version 0: this profile has never been on that server,
                // so there is no version to be behind. A conflict here would
                // mean somebody else uploaded to the same fresh id, which is
                // worth failing on rather than overwriting.
                let version = server
                    .push_bundle(crate::sync::BundleUpload {
                        profile_id: &remote_id,
                        sealed: &sealed,
                        base_version: 0,
                        lock_token: &lock_token,
                        key_generation: None,
                        data_epoch: 0,
                        action: None,
                    })
                    .await?;

                Ok(json!({
                    "bytes": sealed.bytes.len(),
                    "version": version,
                    "cookies_converted": rekeyed.as_ref().map(|r| r.read - r.refused),
                    "cookies_refused": rekeyed.as_ref().map(|r| r.refused),
                }))
            }

            "profile.unpack" => {
                let _route = self.route_lock.try_read().map_err(|_| profile_busy())?;
                let id = str_param(&params, "id")?;
                let _operation = self.profile_operation(&id).await?;
                self.require_data_closed(&id).await?;
                let path = std::path::PathBuf::from(str_param(&params, "path")?);
                let wrapped_key = str_param(&params, "wrapped_key")?;
                let files = crate::bundle::unpack(
                    &std::fs::read(&path)?,
                    &wrapped_key,
                    &crate::bundle::Sealer::Machine(self.store.vault()),
                    &paths::profile_dir(&id),
                )?;
                Ok(json!({ "files": files }))
            }

            "profiles.trash" => {
                // Carries `running: false` explicitly. Nothing in the trash can
                // be open, but the shell reads one shape for both listings, and
                // a field that is merely usually absent is a field that breaks
                // something later.
                let rows = self.store.deleted_profiles().await?;
                let out: Vec<serde_json::Value> = rows
                    .into_iter()
                    .map(|p| {
                        let mut v = serde_json::to_value(&p).unwrap_or_default();
                        v["running"] = json!(false);
                        v
                    })
                    .collect();
                Ok(serde_json::to_value(out)?)
            }
            "profiles.restore" => {
                let _route = self.route_lock.try_read().map_err(|_| profile_busy())?;
                let id = str_param(&params, "id")?;
                let _operation = self.profile_operation(&id).await?;
                self.require_data_closed(&id).await?;
                self.store.restore_profile(&id).await?;
                Ok(json!({}))
            }
            "profiles.purge" => {
                let _route = self.route_lock.try_write().map_err(|_| profile_busy())?;
                let id = str_param(&params, "id")?;
                let _operation = self.profile_operation(&id).await?;
                self.require_data_closed(&id).await?;
                self.store.purge_profile(&id, &paths::profile_dir(&id)).await.map_err(proxy_pool_error)?;
                crate::cores::profile::purge(&id).map_err(core_error)?;
                Ok(json!({}))
            }

            "profile.launch" => {
                let mut request = LaunchRequest::from_params(&params)?;
                let cdp = request.cdp;
                let inline_team = request.inline.is_some();
                let id=str_param(&params,"id")?;
                let task=params["task_run"].as_str();
                if let Some(run)=task {
                    let fid=params["task_id"].as_str().unwrap_or("");
                    if !self.farms.lock().await.active(fid,&id,run){return Err(Coded{code:"task.changed",message:"task.changed".into()}.into());}
                }
                let watch=task.is_none()&&!inline_team&&self.farms.lock().await.watches_open(&id)
                    &&self.store.profile(&id).await?.is_some_and(|p|!crate::gecko::is_pin(p.overrides.core_version.as_deref()));
                request.cdp |= watch;
                let mut result=self.launch(&id,request).await?;
                if watch {
                    let generation=result["run_id"].as_str().unwrap_or("");
                    let starts=self.farms.lock().await.opened(&id,generation,chrono::Utc::now().timestamp_millis().max(0) as u64);
                    match starts {Ok(starts)=>{for work in starts{let _=self.begin_task(work).await;}},Err(_)=>{tracing::warn!("Open-trigger claim persistence failed; browser kept open without dispatch");}}
                    if !cdp {if let Some(object)=result.as_object_mut(){for key in ["debug_port","ws","ws_endpoint","bidi_endpoint"]{object.remove(key);}}}
                }
                if let Some(run)=task {
                    if let Some(r)=self.running.lock().await.get_mut(&id).filter(|r|result["pid"].as_u64()==Some(r.child.id() as u64)){r.task_run=Some(run.into());}
                }
                Ok(result)
            }
            "profile.stop" => self.stop(&str_param(&params, "id")?).await,
            "profile.focus" => self.focus(params).await,

            // The page of an open profile, for an assistant over MCP. See
            // browse.rs. Only a profile this agent opened with the debugging
            // port has one to drive; anything else is refused with a reason
            // the assistant can act on.
            "profile.health.settings.get" => Ok(serde_json::to_value(crate::health::settings(&self.store).await?)?),
            "profile.health.settings.save" => self.health.save_settings(&self.store, params).await,
            "profile.health.status" | "profile.health.history" | "profile.health.summary" | "profile.health.run" | "profile.health.cancel" | "profile.health.clear" => {
                let id = str_param(&params, "id")?;
                let scope = params["scope"].as_str().unwrap_or("local");
                let key = crate::health::scope(scope, &id)?;
                let (open, snapshot, ws) = {
                    let mut running = self.running.lock().await;
                    let alive = running.get_mut(&id).is_some_and(|r| matches!(r.child.try_wait(), Ok(None)));
                    let entry = running.get(&id).filter(|_| alive);
                    (entry.is_some(), entry.as_ref().and_then(|r| r.health.clone()).filter(|s| s.key == key), entry.and_then(|r| r.ws_endpoint.clone()))
                };
                match method {
                    "profile.health.status" => Ok(json!({"running":open,"available":snapshot.is_some()&&ws.is_some(),
                        "current_launch_id":snapshot.map(|s|s.launch_id),"settings_revision":crate::health::settings(&self.store).await?.revision,"report":self.health.current(&key).await})),
                    "profile.health.history" => Ok(serde_json::to_value(self.health.history(&self.store,&key).await?)?),
                    "profile.health.summary" => Ok(serde_json::to_value(self.health.summary(&self.store,&key).await?)?),
                    "profile.health.clear" => { self.health.clear(&self.store,&key,open).await?; Ok(json!({"cleared":true})) },
                    "profile.health.cancel" => Ok(json!({"cancelled":self.health.cancel(&key,params["run_id"].as_str()).await})),
                    _ => {
                        let snapshot = snapshot.ok_or_else(|| Coded { code:"hc.notOpen",message:"Start this environment in health-check mode first".into() })?;
                        let ws = ws.ok_or_else(||Coded{code:"hc.noCdp",message:"Restart explicitly in health-check mode to enable the local automation port".into()})?;
                        Ok(serde_json::to_value(self.health.start(self.store.clone(),snapshot,ws).await?)?)
                    }
                }
            }
            "page.navigate" | "page.read" | "page.click" | "page.type" | "page.screenshot" | "page.tabs" | "page.form" | "page.upload" | "page.network" | "page.console" | "page.har" => self.page_request(method, params).await.map_err(page::error),
            "credentials.fill" => self.page_request(method, params).await.map_err(page::error),

            "credentials.list" => {
                let profile_id = str_param(&params, "profile_id")?;
                Ok(serde_json::to_value(self.store.credentials(&profile_id).await?)?)
            }
            "credentials.get" => {
                let profile_id = str_param(&params, "profile_id")?;
                let id = str_param(&params, "id")?;
                let credential = self.store.credential(&profile_id, &id).await?;
                Ok(serde_json::to_value(credential)?)
            }
            "credentials.upsert" => {
                let c: crate::store::Credential = serde_json::from_value(params)?;
                let _operation = self.profile_operation(&c.profile_id).await?;
                Ok(json!({ "id": self.store.upsert_credential(&c).await? }))
            }
            "credentials.delete" => {
                let profile_id = str_param(&params, "profile_id")?;
                let id = str_param(&params, "id")?;
                anyhow::ensure!(!profile_id.trim().is_empty() && !id.trim().is_empty(), "api.invalidRequest");
                let _operation = self.profile_operation(&profile_id).await?;
                self.store.delete_credential(&profile_id, &id).await?;
                Ok(json!({ "deleted": true }))
            }

            // The code for one login, now.
            //
            // Generated here rather than in the shell, and the seed never
            // leaves this process: the webview is a browser engine, and a
            // secret that reaches it is a secret in a heap somebody can dump.
            // The shell receives six digits and how long they last.
            "credentials.code" => {
                let id = str_param(&params, "id")?;
                let profile_id = str_param(&params, "profile_id")?;
                let cred = self
                    .store
                    .credential(&profile_id, &id)
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("no such login"))?;
                let raw = cred
                    .totp
                    .as_deref()
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("this login has no two-factor seed"))?;
                let totp = fury_shared::totp::Totp::parse(raw)?;
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                Ok(json!({
                    "code": totp.code_at(now),
                    "seconds_remaining": totp.seconds_remaining(now),
                    // The next one as well. An operator watching two seconds
                    // tick down does not have to wait to know what to paste,
                    // and a code handed over with two seconds left is a login
                    // that fails for a reason nobody blames on the clock.
                    "next": totp.code_at(now + totp.seconds_remaining(now)),
                }))
            }

            other => anyhow::bail!("unknown method {other:?}"),
        }
    }

    /// Ask a proxy where its traffic comes out.
    ///
    /// The same request the operator's "where does it come out?" button makes,
    /// so a launch and a check can never disagree about an exit.
    ///
    /// `url` is absent for a profile opening with no proxy. The question is the
    /// same one and the answer is this machine — asked directly, because there
    /// is nothing in between.
    pub(crate) async fn resolve_exit(
        upstream: Option<crate::relay::Upstream>,
        checker_url: Option<&str>,
    ) -> anyhow::Result<ExitFacts> {
        let checker = crate::geoip::checker(checker_url);

        // Through the relay, as the profile's own traffic and the check go:
        // see `relay::via`. Held in `via` until the body is read.
        let timeout = std::time::Duration::from_secs(15);
        let via = match upstream {
            Some(u) => Some(crate::relay::via(u, timeout).await?),
            None => None,
        };
        let direct;
        let client = match &via {
            Some(v) => v.client(),
            // Explicit rather than merely absent: reqwest reads the system
            // proxy environment by default, and a profile told to go out
            // without a proxy must not pick one up from a shell variable.
            None => {
                direct = reqwest::Client::builder().timeout(timeout).no_proxy().build()?;
                &direct
            }
        };

        let res = client.get(&checker.endpoint).send().await.map_err(reqwest::Error::without_url)?;
        let status = res.status().as_u16();
        let text = crate::geoip::read_response(res).await?;
        // An answer with no IP is an error here, not empty facts: the caller
        // keeps the exit it remembered rather than recording blanks over it
        // (issue 39).
        let (body, _) = crate::geoip::exit_ip(status, &text)?;
        // `loc` is "lat,lng" and was being thrown away. It comes from the same
        // request as the timezone and describes the same place, which is exactly
        // the property geolocation needs: a profile whose clock follows Berlin
        // while its position follows the host machine is the contradiction the
        // timezone work existed to remove, one field over.
        //
        // Same overlay as `proxies.check` so a launch and a check can never
        // disagree about an exit. A database that will not open, or has no
        // record for this exit, does not throw away the checker's answer,
        // which is already in hand: the launch carries on with that and the
        // log says why the file was not used. (The check button, by contrast,
        // reports a failing file the operator named, because that is where
        // they are looking at the path.)
        let exit = crate::geoip::overlay(&body, &checker);
        if exit.db_error.is_some() {
            tracing::warn!(reason = "geoip_database_unavailable", "the GeoIP database was not used for this launch");
        }
        Ok(ExitFacts {
            ip: exit.ip,
            country: exit.country,
            timezone: exit.timezone,
            location: exit.location,
        })
    }

    async fn focus(&self, params: serde_json::Value) -> anyhow::Result<serde_json::Value> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Request { id: String, expected_run_id: Option<String>, server: Option<crate::sync::Server>, #[serde(default)] native: bool }
        let request: Request = serde_json::from_value(params)?;
        let _operation = self.profile_operation(&request.id).await?;
        let (run_id, server, token) = {
            let mut running = self.running.lock().await;
            let entry = running.get_mut(&request.id).ok_or_else(|| Coded {code: "focus.notRunning", message: "The environment is not running on this machine".into()})?;
            anyhow::ensure!(entry.child.try_wait()?.is_none(), Coded {code: "focus.notRunning", message: "The browser has closed".into()});
            anyhow::ensure!(request.expected_run_id.as_ref().is_none_or(|id| id == &entry.run_id), Coded {code: "focus.changed", message: "This environment run has changed".into()});
            let server = match (&request.server, &entry.server) {
                (None, None) => None,
                (Some(actor), Some((held, _))) if actor.url == held.url => Some(actor.clone()),
                _ => return Err(Coded {code: "focus.denied", message: "The selected workspace does not own this environment".into()}.into()),
            };
            (entry.run_id.clone(), server, entry.lock_token.clone())
        };
        if let Some(server) = server {
            server.require_data_access(&request.id, token.as_deref().unwrap_or(""), fury_shared::api::ProfileDataAction::Focus).await
                .map_err(|error| Coded {code: if matches!(error, crate::sync::DataAccessError::Changed) {"focus.denied"} else {"focus.unavailable"}, message: "Current environment launch authority was not confirmed".into()})?;
        }
        let mut running = self.running.lock().await;
        let entry = running.get_mut(&request.id).filter(|entry| entry.run_id == run_id).ok_or_else(|| Coded {code: "focus.changed", message: "This environment run has changed".into()})?;
        anyhow::ensure!(entry.child.try_wait()?.is_none(), Coded {code: "focus.notRunning", message: "The browser has closed".into()});
        if request.native && cfg!(windows) && !entry.headless {
            let target = fury_platform::window::native_target(&entry.child);
            return Ok(serde_json::json!({"run_id":run_id,"state":if target.is_some() {"awaiting_activation"} else {"no_window"},"running":true,
                "native_target":target.map(|target| serde_json::json!({"window":target.window,"pid":target.pid,"created":target.created}))}));
        }
        let state = if entry.headless { "headless" } else {
            use fury_platform::window::Activation;
            match fury_platform::window::activate(&entry.child) {
                Activation::Activated => "activated", Activation::AwaitingActivation => "awaiting_activation",
                Activation::NoWindow => "no_window", Activation::Unsupported => "unsupported",
            }
        };
        Ok(serde_json::json!({"run_id":run_id,"state":state,"running":true}))
    }

    async fn launch(
        &self,
        profile_id: &str,
        request: LaunchRequest,
    ) -> anyhow::Result<serde_json::Value> {
        let operation = self.profile_operation(profile_id).await?;
        self.launch_with_operation(profile_id, request, true, &operation).await
    }

    /// One pull/recovery path for normal launch and closed team extension review.
    async fn pull_profile_bundle(
        &self, profile: &Profile, srv: &crate::sync::Server,
        sealer: &crate::bundle::Sealer<'_>, lock_token: &str, verify_key: bool,
    ) -> anyhow::Result<i32> {
        // Check even when a held version would skip downloading/unpacking.
        // An unreadable marker must never be treated as a clean local copy.
        let local_base = crate::unsynced::base(&profile.id)?;
        let dir = paths::profile_dir(&profile.id);
        std::fs::create_dir_all(&dir)?;
        let mut pulled_version = 0;
        // Timed, both halves. A tester's launch took two minutes between the
        // exit check and "pulled bundle" while his server said it answered
        // in 0.1 s, and the log could not say whether the time went on the
        // wire or on writing the profile to disk. Now it says.
        let fetch_started = std::time::Instant::now();
        let held = crate::unsynced::held(&profile.id);
        let fetched = match srv.fetch_bundle(&profile.id, if verify_key {None} else {held}).await {
            Ok(fetched) => fetched,
            Err(error) => {
                // A permission change can first surface as a refused pull.
                // Preserve the stable authority error and existing data.
                launch_restrictions(Some(srv), &profile.id, Some(lock_token)).await?;
                return Err(error);
            }
        };
        let fetch_ms = fetch_started.elapsed().as_millis() as u64;
        use crate::sync::Fetched;
        if verify_key {
            if let Fetched::Bundle {wrapped,..} = &fetched {sealer.data_key(wrapped)?;}
        }
        match fetched {
            // The copy here is the server's current one, so there is
            // nothing to download and nothing to unpack. A server older
            // than the If-None-Match answer sends the bundle anyway, and
            // the version says the same thing; that saves the unpack.
            Fetched::Unchanged(version) => {
                tracing::info!(profile = %profile.name, version, fetch_ms, "this machine already holds the server's version");
                pulled_version = version;
            }
            Fetched::Bundle { version, bytes, .. } if held == Some(version) => {
                tracing::info!(
                    profile = %profile.name,
                    version,
                    bytes = bytes.len(),
                    fetch_ms,
                    "this machine already holds the server's version; downloaded anyway, because this server does not answer If-None-Match yet"
                );
                pulled_version = version;
            }
            Fetched::Bundle { bytes, wrapped, version } => {
                let size = bytes.len();
                // Not over a session this machine never managed to upload.
                // See unsynced.rs.
                use crate::unsynced::Pull;
                match crate::unsynced::decide(local_base, version) {
                    Pull::KeepLocal => tracing::warn!(
                        profile = %profile.name,
                        version,
                        "keeping this machine's copy: its last session never reached the \
                         server and nobody has uploaded since; it goes up when this one closes"
                    ),
                    pull => {
                        if pull == Pull::SetAsideThenUnpack {
                            let aside = crate::unsynced::set_aside(&profile.id)?;
                            tracing::warn!(
                                profile = %profile.name,
                                version,
                                kept = %aside.display(),
                                "this machine's last session never reached the server, and \
                                 someone uploaded since; theirs is used, ours is kept aside"
                            );
                        }
                        let unpack_started = std::time::Instant::now();
                        let files = crate::bundle::unpack(&bytes, &wrapped, sealer, &dir)?;
                        crate::unsynced::record_held(&profile.id, version);
                        tracing::info!(
                            profile = %profile.name,
                            version,
                            bytes = size,
                            files,
                            fetch_ms,
                            unpack_ms = unpack_started.elapsed().as_millis() as u64,
                            "pulled bundle"
                        );
                    }
                }
                pulled_version = version;
            }
            // A profile shared before it was ever opened has a row and no
            // bytes. Starting empty is correct; refusing would make the
            // first launch of every shared profile fail.
            Fetched::Nothing => tracing::info!(profile = %profile.name, fetch_ms, "no bundle on the server yet"),
        }
        // Bundles packed before 0.2.11 carry the packer's DevToolsActivePort
        // (bundle.rs, SKIP), and unpacking one put it back after the removal
        // above. Removed again for those.
        let _ = std::fs::remove_file(dir.join("DevToolsActivePort"));
        Ok(pulled_version)
    }

    fn reconcile_team_data_epoch(profile_id: &str, epoch: i64) -> anyhow::Result<()> {
        let seen = crate::unsynced::epoch(profile_id)?;
        if seen.is_some_and(|value| value > epoch) {
            return Err(Coded { code: "ck.accessChanged", message: "ck.accessChanged".into() }.into());
        }
        if seen.is_none() && epoch == 0 {
            // Epoch zero is the pre-reset generation. A client upgraded after
            // this profile already had local data has no marker yet, but that
            // is not evidence that a reset happened. Establish the baseline
            // without deleting the profile.
            crate::unsynced::record_epoch(profile_id, epoch)?;
            return Ok(());
        }
        if seen != Some(epoch) {
            // The server has committed a destructive reset. Erase the local
            // browser tree and recovery markers before any core can inspect
            // the directory. A missing directory is a valid first open.
            for path in crate::store::Store::identity_reset_paths(profile_id)? {
                crate::store::Store::erase_identity_root(&path)
                    .map_err(|_| Coded { code: "identity.resetIncomplete", message: "identity.resetIncomplete".into() })?;
            }
            crate::unsynced::record_epoch(profile_id, epoch)?;
        }
        Ok(())
    }

    async fn launch_with_operation(
        &self,
        profile_id: &str,
        request: LaunchRequest,
        apply_pending: bool,
        operation: &ProfileOperation,
    ) -> anyhow::Result<serde_json::Value> {
        let LaunchRequest { server, lock_token, inline, team, cdp, background, headless } = request;
        anyhow::ensure!(operation.id == profile_id, "profile.operationMismatch");
        self.cancel_idle_exit();
        let profile_key = team.as_ref().map(|t| t.profile_key);
        let key_generation = team.as_ref().and_then(|t| t.key_generation);
        let data_epoch = team.as_ref().map(|t| t.data_epoch).unwrap_or(0);
        // A team launch is one server, actor, profile and lease. Missing pieces
        // must never turn a remote profile into an unrestricted local launch.
        let team_launch = inline.is_some() || server.is_some() || team.is_some() || lock_token.is_some();
        if team_launch && (server.is_none() || team.is_none()
            || lock_token.as_deref().is_none_or(str::is_empty)
            || inline.as_ref().is_none_or(|profile| profile.id != profile_id))
        {
            return Err(Coded {code: "ck.accessChanged", message: "ck.accessChanged".into()}.into());
        }
        let restrictions = launch_restrictions(server.as_ref(), profile_id, lock_token.as_deref()).await?;
        if cdp && restrictions.deny_cdp {
            return Err(Coded {code: "err.cdpDenied", message: "err.cdpDenied".into()}.into());
        }
        // The lock is renewed from here, before the exit check and the bundle
        // pull, either of which can take longer than the lock lives. Aborted by
        // the guard if the launch fails, so a lock is never kept alive for a
        // browser that did not start. See sync::keep_alive.
        let mut heartbeat_guard = AbortOnDrop(match (server.as_ref(), lock_token.as_ref()) {
            (Some(srv), Some(token)) => Some(crate::sync::keep_alive(
                srv.clone(),
                profile_id.to_string(),
                token.clone(),
            )),
            _ => None,
        });
        // Held to the end of this function: by then the browser is in
        // `running`, or the launch failed and the profile is free again.
        let _route_lease = self.route_lock.read().await;
        let front_config = self.store.front_proxy().await?.resolved()?;
        let closed_unseen = {
            let mut running = self.running.lock().await;
            let closed_unseen = match running.get_mut(profile_id) {
                // try_wait rather than a stored flag: the browser may have been
                // closed from its own window, and reporting it as open would
                // leave the operator with a profile they cannot start.
                Some(existing) => {
                    if existing.child.try_wait()?.is_none() {
                        anyhow::bail!("this profile is already open");
                    }
                    true
                }
                None => false,
            };
            closed_unseen
        };
        // Closed from its own window and not yet reaped. The whole teardown,
        // not just the relay: this used to abort the relay and drop the entry,
        // so a team profile reopened within two seconds of closing never
        // pushed the session it had just finished.
        if closed_unseen {
            if let Err(e) = self.stop_with_operation(profile_id, operation, None).await {
                tracing::warn!(profile = %profile_id, error = format!("{e:#}"), "could not tidy up after it");
            }
        }

        // A team profile does not exist in this machine's store — it lives on
        // the server, and the shell has already fetched it, opened the proxy
        // credentials with the organisation key, and handed the result down.
        //
        // The shell does that unsealing, not the agent, and deliberately: the
        // organisation key opens every proxy and every profile in the team, and
        // this is the process that runs a browser executing other people's
        // JavaScript all day. It gets the one profile it was asked for.
        let from_server = inline.is_some();
        let mut profile = match inline {
            Some(p) => p,
            None => self
                .store
                .profile(profile_id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("no such profile"))?,
        };
        if team.is_some() {
            Self::reconcile_team_data_epoch(&profile.id, data_epoch)?;
        }
        fury_shared::profile_startup::validate(&profile.start_urls)
            .map_err(|code|Coded{code,message:code.into()})?;
        if !from_server && uuid::Uuid::parse_str(profile_id).is_ok() {
            crate::cores::profile::recover_interrupted(&self.store,profile_id).await.map_err(core_error)?;
            profile=self.store.profile(profile_id).await?.ok_or_else(||anyhow::anyhow!("no such profile"))?;
        }
        let pending_cookie = if apply_pending && (!from_server || team.as_ref().is_some_and(|t|t.has_pending_cookies)) {
            self.pending_cookie_for_launch(&profile,server.as_ref(),team.as_ref(),lock_token.as_deref()).await?
        } else { None };
        let pool_lease = if from_server {
            None
        } else if let Some(pool_id) = profile.proxy_pool_id.as_deref() {
            Some(self
                .store
                .lease_proxy_for_profile(pool_id, profile_id)
                .await
                .map_err(proxy_pool_error)?
                .ok_or_else(|| Coded {
                    code: "pool.exhausted",
                    message: "Every proxy in this pool is in use. Close another profile or add an available proxy.".into(),
                })?)
        } else {
            None
        };
        let proxy_lease_id = pool_lease.as_ref().map(|lease| lease.id.clone());
        let mut pending_pool_lease = proxy_lease_id
            .clone()
            .map(|id| PendingProxyLease::new(&self.store, id));
        let launch_result = async {
        if let Some(lease) = pool_lease.as_ref() {
            let proxy = self
                .store
                .proxy(&lease.proxy_id)
                .await
                .map_err(proxy_pool_error)?
                .ok_or_else(|| proxy_pool_error(anyhow::anyhow!("pool.proxyMissing")))?;
            profile.proxy_id = Some(proxy.id.clone());
            profile.proxy = Some(proxy);
        }

        // A profile with no proxy is refused, unless its owner has said in as
        // many words that this one may open without.
        //
        // The refusal is the default and stays the default — everything the
        // core does goes through the proxy, and without one it goes out through
        // this machine — but it was absolute, and that made the application
        // useless for the ordinary cases that have no account to protect:
        // reading documentation, testing a fingerprint, filling the profile in
        // before its proxy has been bought.
        //
        // `from_server` is checked as well as the flag. A team profile's row
        // lives on the server, which refuses to hand out a launch spec with no
        // proxy at all, and a flag arriving inline could otherwise be set by
        // anything that could reach this socket.
        let proxy = profile.proxy.as_ref();
        if proxy.is_none() && (from_server || (!profile.allow_no_proxy && !front_config.enabled)) {
            return Err(Coded {
                // Two codes for one sentence, because what to do next differs:
                // a profile of this machine's can be given the permission in
                // its own settings, and a team one cannot be given it at all.
                code: if from_server { "err.noProxyTeam" } else { "err.noProxy" },
                message: "this profile has no proxy. Everything the core does goes through one, \
                          so launching without it would send traffic from this machine's own \
                          address"
                    .into(),
            }
            .into());
        }

        let pin=profile.overrides.core_version.clone();
        let resource_policy = profile.overrides.resource_policy.clone().unwrap_or_default();
        let selection=tokio::task::spawn_blocking(move|| {
            let selection = crate::cores::select(pin.as_deref())?;
            crate::cores::validate_resource_policy(&selection.path, &resource_policy)?;
            Ok::<_, anyhow::Error>(selection)
        }).await?
            .map_err(core_error)?;
        let core=selection.path;
        let selected_version=selection.version;
        let is_gecko=crate::gecko::is_pin(Some(&selected_version));
        crate::gecko::check_profile(&paths::profile_dir(&profile.id),is_gecko).map_err(core_error)?;
        if is_gecko {
            crate::gecko::validate_restrictions(restrictions).map_err(core_error)?;
        }
        if from_server {
            // Before relay/exit work and removal of the previous run's files.
            crate::unsynced::base(profile_id)?;
        }

        // The persona as this profile presents it, with anything the operator
        // pinned by hand applied and the whole re-validated: an override that
        // makes an impossible machine is refused here exactly like a bad
        // catalogue entry, not launched.
        let persona = crate::personas::load(&profile.persona_id)?;
        let persona = profile
            .overrides
            .apply(&persona, &crate::personas::all())
            .map_err(|errs| {
                anyhow::anyhow!(
                    "the machine settings of this profile describe a machine that does not exist:\n  {}",
                    errs.join("\n  ")
                )
            })?;
        if let Err(errs) = persona.validate() {
            anyhow::bail!(
                "persona {} is inconsistent and would stand out:\n  {}",
                persona.id,
                errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n  ")
            );
        }

        let upstream = front_config.route(match proxy {
            // The persona's OS goes with it: through WireGuard the site's view
            // of this machine's TCP is ours to make, and it has to be the same
            // machine the User-Agent describes (`syn_shape`).
            Some(p) => crate::parse_upstream(&p.url())?
                .for_os(crate::syn_shape::Os::from_persona(&persona.os.name)),
            // Still through the relay: the blocklist, the start page and the
            // refusal to reach this machine's own services all live there, and
            // a browser pointed straight at the network would have none of them.
            None => {
                if !front_config.enabled { tracing::warn!(
                    profile = %profile.name,
                    "opening with no proxy: this profile is allowed to, and every site it \
                     visits sees this machine's own address"
                ); }
                crate::relay::Upstream::Direct
            }
        })?;
        // The profile's lists, unioned. Read at launch rather than held in
        // memory: a list edited between launches should take effect on the
        // next one without anything having to notice it changed.
        let blocked = {
            let mut all = load_blocklists(&profile.blocklists);
            // This machine's `@local` lists, whichever profile this is,
            // personal or team: what is reachable on the local network is a
            // fact about the machine, not about a profile. Only ever local
            // entries, so nothing here can loosen what follows.
            all.merge(load_local_lists());
            // The organisation's lists, by grant. Same parser, same merge rule
            // — a whitelist among them narrows, a blocklist subtracts — and
            // nothing the operator's own machine holds can loosen them.
            for l in &profile.inline_lists {
                all.merge(crate::blocklist::Blocklist::parse(&l.body));
            }
            std::sync::Arc::new(all)
        };
        // Kept for the exit lookup below, which has to leave the same way —
        // through WireGuard, the very same tunnel (`wg_stack::Shared`).
        let exit_upstream = (proxy.is_some() || front_config.enabled).then(|| upstream.clone());
        let cookie_bridge = is_gecko.then(crate::cookies::gecko_bridge::Bridge::new);
        let relay = crate::relay::Relay::new(upstream).blocking(blocked).cookie_bridge(cookie_bridge.clone());
        let start_page = relay.start_url();
        let (relay_port, relay_task) = relay.serve(0).await?;
        let mut relay_guard=AbortOnDrop(Some(relay_task));
        let relay_task=relay_guard.0.as_ref().unwrap();
        // The detect-suite probe, on the relay's own loopback address rather
        // than on `fury.invalid`, and the difference is not cosmetic: loopback
        // is a potentially trustworthy origin, so the page is a secure context
        // and `navigator.deviceMemory`, `navigator.gpu`, `enumerateDevices()`
        // and service workers all exist in it — every one is absent on plain
        // http, which is why the start page shows "?" for memory. The browser
        // still reaches the address through the relay (`<-loopback>` removed
        // the bypass) and the relay recognises its own port. Same token as the
        // start page; see `Relay::route`.
        let probe_url = format!(
            "http://127.0.0.1:{relay_port}/{}/probe/",
            start_page.trim_end_matches('/').rsplit('/').next().unwrap_or_default()
        );

        // A profile that pins neither its timezone nor its languages follows its
        // exit for both, and both come out of one lookup.
        //
        // Claiming UTC while leaving through Berlin is the cheapest thing a
        // detector checks: one subtraction between
        // Intl.DateTimeFormat().resolvedOptions().timeZone and the geolocation
        // of the address the request came from. Announcing `en-US,en` from that
        // same Berlin exit is the same check one field over — Accept-Language
        // against the exit country — and it used to be hardcoded here.
        //
        // Asked for once. The stored answer is used when there is one; a second
        // in front of a launch is worth less than an account, but two seconds
        // for two questions with one answer is waste.
        let want_timezone = profile.timezone.is_none();
        let want_languages = profile.languages.is_none();
        let mut exit_country = proxy.and_then(|p| p.last_country.clone());
        let mut exit_timezone = proxy.and_then(|p| p.last_timezone.clone());
        let mut exit_location = proxy.and_then(|p| p.last_location.clone());
        // The address this launch leaves from, for patch 0071's srflx
        // candidate. Never the stored one: a rotating proxy's last answer is a
        // different address by the next launch, and a srflx candidate that
        // disagrees with the address the site's own server sees is a
        // contradiction any page can check -- worse than no candidate, which is
        // what the profile falls back to when the lookup fails.
        let mut exit_ip: Option<String> = None;

        // The position joins the same lookup: one round trip answers where the
        // exit is, what time it is there and what language it speaks, and asking
        // separately would let the three drift apart.
        //
        // Asked on every launch through a proxy since 0071 (13.11.2026), for
        // the address above; before, a launch with all three stored skipped it.
        if proxy.is_some()
            || (want_timezone && exit_timezone.is_none())
            || (want_languages && exit_country.is_none())
            || exit_location.is_none()
        {
            // With no proxy the question is still worth asking, and the answer
            // is this machine. A profile that follows its exit and then claims
            // UTC from a Warsaw address is the contradiction all of this exists
            // to avoid, and it does not stop being one because the address is
            // the operator's own. The request goes out directly — which is
            // where every request from this profile is about to go anyway.
            let exit_started = std::time::Instant::now();
            let resolved = Self::resolve_exit(
                exit_upstream.clone(),
                proxy.and_then(|p| p.checker_url.as_deref()),
            )
            .await;
            let exit_ms = exit_started.elapsed().as_millis() as u64;
            match resolved {
                Ok(facts) => {
                    // Remembered against the proxy row, when there is one.
                    // Nothing to remember it against otherwise, and this
                    // machine's address is not a thing to cache: it changes
                    // with the network the laptop is on.
                    if let Some(px) = proxy {
                        let _ = self
                            .store
                            .record_exit(
                                &px.id,
                                facts.ip.as_deref(),
                                facts.country.as_deref(),
                                facts.timezone.as_deref(),
                                facts.location.as_deref(),
                            )
                            .await;
                    }
                    // Only overwrite with an answer. A checker that returns a
                    // timezone and no country must not blank a country we
                    // already had.
                    exit_ip = facts.ip.clone();
                    exit_country = facts.country.or(exit_country);
                    exit_timezone = facts.timezone.or(exit_timezone);
                    exit_location = facts.location.or(exit_location);
                }
                Err(e) => {
                    tracing::warn!(reason = crate::geoip::failure_code(&e), exit_ms, "could not resolve the proxy exit");
                }
            }
        }

        let timezone = profile.timezone.clone().unwrap_or_else(|| {
            // UTC only when the exit could not be reached at all. It is a guess,
            // and the log says so rather than letting a launch look like it
            // followed something.
            exit_timezone.clone().unwrap_or_else(|| {
                tracing::warn!(
                    profile = %profile.name,
                    "launching with UTC: this profile follows its exit and the exit did not answer"
                );
                "UTC".into()
            })
        });

        // What a Chrome installed in that country would say. Not our opinion of
        // it: `fury_shared::locale` is generated from Chromium's own shipped
        // locales and its own IDS_ACCEPT_LANGUAGES values, so a German exit
        // gets `de-DE,de,en-US,en` because that is the string Chrome ships for
        // a German install — including the English tail, which is why this does
        // not make the profile look like a monolingual German.
        let exit_locale = exit_country
            .as_deref()
            .and_then(fury_shared::locale::for_country);
        if want_languages && exit_locale.is_none() {
            tracing::warn!(
                profile = %profile.name,
                country = ?exit_country,
                "launching with en-US: this profile follows its exit and the exit country \
                 is unknown or has no locale row"
            );
        }
        let locale = exit_locale.unwrap_or(fury_shared::locale::FALLBACK);

        let languages = profile.languages.clone().unwrap_or_else(|| {
            locale.languages.iter().map(|s| (*s).to_string()).collect()
        });

        // The UI locale for --lang, which is how a real Chrome ends up with a
        // matching ICU default. A profile that pins its own languages picks the
        // UI locale from the first of them, so the two never disagree; see
        // `ui_locale_for`.
        let ui_locale = match &profile.languages {
            Some(langs) => fury_shared::locale::ui_locale_for(langs.first().map(|s| s.as_str())),
            None => locale.ui.to_string(),
        };

        let mut ctx = fury_shared::persona::ProfileContext {
            timezone,
            languages,
            ui_locale,
            // Same lookup as the timezone, so the two cannot disagree.
            geolocation: exit_location.as_deref().and_then(parse_location),
            chrome_major: fury_shared::overrides::browser_version(&selected_version).unwrap_or(crate::CHROME_MAJOR),
            chrome_full_version: selected_version.clone(),
        };
        // A pinned UI locale or position wins over the exit. The UI locale is
        // read back out of the context for `--lang` below, so the command line
        // and the config cannot disagree about it.
        profile.overrides.apply_context(&mut ctx);
        let ui_locale = ctx.ui_locale.clone();
        let mut config = persona.derive_core_config(profile.fp_seed as u64, &ctx);
        profile.overrides.apply_config(&mut config);
        add_webrtc_exit(&mut config, exit_ip.as_deref());
        // The window's name on the Windows taskbar (patch 0904). Not part of
        // the persona: it is what the operator calls the profile, and nothing
        // a page can read -- the window title is the browser's own.
        if let Some(name) = crate::dock::display_name(&profile.name) {
            config["window"] = serde_json::json!({ "profileName": name });
        }

        // Asked for, and allowed. A profile whose restrictions deny CDP passes
        // no flag, so waiting for a file the browser will never write would
        // stall every such launch for the length of the timeout.
        let wants_cdp = (cdp || pending_cookie.is_some()) && !restrictions.deny_cdp;

        let dir = paths::profile_dir(&profile.id);
        std::fs::create_dir_all(&dir)?;
        // Left behind by the previous run, and indistinguishable from this
        // one's once the browser is up.
        let _ = std::fs::remove_file(dir.join("DevToolsActivePort"));

        // Pull before launching, not after. A browser started on stale data and
        // then overwritten mid-session is worse than one that waited: the pages
        // it already loaded belong to the old cookie jar.
        let sealer = match profile_key {
            Some(key) => crate::bundle::Sealer::Shared {
                key,
                vault: Some(self.store.vault()),
            },
            None => crate::bundle::Sealer::Machine(self.store.vault()),
        };

        // The key the browser will encrypt this profile's cookies with, and the
        // guard that stops a wrong one destroying them.
        //
        // Only for a profile that has a key of its own — a team profile. A local
        // one keeps using the machine's keychain, which is what it does today
        // and which is correct for something that never leaves.
        //
        // The guard matters more than the key. Chromium does not skip a cookie
        // row it cannot decrypt: it deletes every row in that eTLD+1 group, and
        // `stop` then packs the emptied jar and pushes it. So a mismatch has to
        // be caught HERE, before the browser sees the directory, because after
        // that the damage is done and saved. Refusing to launch is the only
        // answer that leaves the data intact.
        let os_crypt_key = if is_gecko {None} else if let Some(team) = team.as_ref() {
            Some(team.cookie_key.unwrap_or_else(|| fury_shared::keys::os_crypt_key(&team.profile_key, &profile.id)))
        } else {
            self.store.local_cookie_key(&profile.id).await?
        };
        let key_marker = dir.join("Fury Key Id");
        if let Some(key) = os_crypt_key.as_ref() {
            let want = fury_shared::keys::key_fingerprint(key);
            if let Ok(found) = std::fs::read_to_string(&key_marker) {
                let found = found.trim();
                if !found.is_empty() && found != want {
                    // Coded, because this one lands in the Open banner: it
                    // reached a Russian window as the English sentence below.
                    return Err(Coded {
                        code: "err.cookieKeyChanged",
                        // Since 0.3.20 a rotation carries the cookie key over
                        // (migration 0020) and a retired organisation key is
                        // caught by the shell before it gets here, so what is
                        // left is a profile last opened before a rotation made
                        // by an older Fury, which did not.
                        message: "this profile's cookies were saved under a key that no longer \
                                  exists: the organisation key was replaced by a version of Fury \
                                  that did not carry the cookie key over. Opening the profile \
                                  would make the browser delete those cookies, so it was not opened"
                            .into(),
                    }
                    .into());
                }
            }
        }

        let pulled_version = if let Some(srv) = server.as_ref() {
            self.pull_profile_bundle(&profile, srv, &sealer, lock_token.as_deref().unwrap_or(""), false).await?
        } else { 0 };

        // The bookmark sets this profile has, onto its bookmarks bar. Never a
        // reason not to open the browser: a profile without its working links
        // is still a profile somebody needs open.
        if !is_gecko {match crate::bookmarks::apply(&dir, &crate::bookmarks::Book::load(paths::bookmarks_file()).sets, &profile.id) {
            Ok(true) => tracing::info!(profile = %profile.name, "wrote the profile's bookmark sets"),
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, profile = %profile.name, "could not write the profile's bookmark sets"),
        }}

        // Last time it was killed rather than closed (or the machine went
        // down): without this Chromium would not restore the tabs.
        if crate::launcher::forget_unclean_exit(&dir) {
            tracing::info!(profile = %profile.name, "last session ended uncleanly; its tabs will be restored");
        }

        // The profile's own pages on every launch, the start page on the first.
        if profile.overrides.core_version.is_some() && dir.join("Default").exists() {
            if let Ok(previous)=std::fs::read_to_string(dir.join("Last Version")) {
                if previous.trim()!=selected_version {
                    return Err(core_error(anyhow::anyhow!("core.upgradeRequired")));
                }
            }
        }
        let start_urls = start_urls_for(&dir, &profile.start_urls, &start_page, is_gecko);

        // Whatever has been installed for this profile. Read from disk rather
        // than from the database: the directory is what the browser will
        // actually be handed, and a row saying otherwise after a bundle arrived
        // from a colleague's machine would be a row that is wrong.
        let installed = crate::ext::installed(&paths::extensions_dir(&profile.id));
        if installed.iter().any(|e|e.id==crate::cookies::http_cache::id()) {
            return Err(Coded{code:"sc.helperConflict",message:"sc.helperConflict".into()}.into());
        }
        let mut extensions: Vec<std::path::PathBuf> =
            installed
                .into_iter()
                .map(|e| std::path::PathBuf::from(e.path))
                .collect();
        if !is_gecko && wants_cdp {extensions.push(crate::cookies::http_cache::install()?);}

        // Fetching a bundle or checking an exit can outlive the original grant.
        // Do not spawn under permissions or a lease replaced during that work.
        if launch_restrictions(server.as_ref(), profile_id, lock_token.as_deref()).await? != restrictions {
            return Err(Coded {code: "ck.accessChanged", message: "ck.accessChanged".into()}.into());
        }
        let mut child = launcher::spawn(&launcher::LaunchSpec {
            dock_name: Some((&profile.id, &profile.name)),
            core_binary: &core,
            user_data_dir: &dir,
            config: &config,
            relay_port,
            extensions: &extensions,
            // Current server restrictions for a team lease; local owners keep
            // their existing full-work permissions.
            restrictions,
            start_urls: &start_urls,
            os_crypt_key,
            ui_locale: &ui_locale,
            // Port 0 asks Chromium to pick one and write it to
            // DevToolsActivePort in the profile directory. Choosing a free port
            // here instead would race: something else can take it between the
            // check and the exec, and the failure lands as a browser that
            // started without CDP for no visible reason.
            debug_port: wants_cdp.then_some(0),
            background,
            headless,
        }).map_err(|error| core_error(error.into()))?;

        let pid = child.id();

        if let Some(lease_id) = proxy_lease_id.as_deref() {
            match self.store.activate_proxy_lease(lease_id, pid).await {
                Ok(true) => {}
                Ok(false) => {
                    let killed = child.kill().is_ok() && child.wait().is_ok();
                    relay_task.abort();
                    if !killed {
                        if let Some(guard) = pending_pool_lease.as_mut() {
                            let _ = guard.retain_for_recovery(Some(pid)).await;
                        }
                    }
                    return Err(proxy_pool_error(anyhow::anyhow!("pool.leaseActivationFailed")));
                }
                Err(error) => {
                    let killed = child.kill().is_ok() && child.wait().is_ok();
                    relay_task.abort();
                    if !killed {
                        if let Some(guard) = pending_pool_lease.as_mut() {
                            let _ = guard.retain_for_recovery(Some(pid)).await;
                        }
                    }
                    return Err(error);
                }
            }
        }

        // The address a script attaches to, if one was asked for.
        //
        // Read from the file rather than guessed: line one is the port, line two
        // is the browser's WebSocket path, and both are what Puppeteer's
        // connect_over_cdp wants. Absent within the bounded startup deadline
        // means the core did not open it — deny_cdp does exactly that — and the
        // answer carries no endpoint rather than a guessed one.
        let cdp_endpoint = if wants_cdp {
            if is_gecko{crate::gecko::endpoint(&dir).await}else{devtools_endpoint(&dir).await}
        } else {
            None
        };
        let gecko_quit_port = if is_gecko && wants_cdp { crate::gecko::quit_port(&dir).await } else { None };
        if is_gecko && wants_cdp && (cdp_endpoint.is_none() || gecko_quit_port.is_none()) {
            // A failed native listener must not return a dead or partly
            // managed browser as a successfully opened automation run.
            fury_platform::ask_to_close(&child);
            let killed = child.kill().is_ok() && child.wait().is_ok();
            relay_task.abort();
            if !killed {
                if let Some(guard) = pending_pool_lease.as_mut() {
                    let _ = guard.retain_for_recovery(Some(pid)).await;
                }
            }
            return Err(core_error(anyhow::anyhow!("core.browserOperationFailed")));
        }
        // Only for a profile this machine owns. A team profile's last-opened
        // time belongs to the server, which already records the launch in its
        // audit log when the lock is taken.
        if !from_server {
            if let Err(error) = self.store.touch_opened(&profile.id).await {
                let killed = child.kill().is_ok() && child.wait().is_ok();
                relay_task.abort();
                if !killed {
                    if let Some(guard) = pending_pool_lease.as_mut() {
                        let _ = guard.retain_for_recovery(Some(pid)).await;
                    }
                }
                return Err(error);
            }
        }

        // Already beating since the launch began; the running entry owns it now.
        let heartbeat = heartbeat_guard.0.take();
        let health_config=if is_gecko{crate::gecko::expected(&config)?}else{config.clone()};
        let health = crate::health::Snapshot::new(
            &profile.id, server.as_ref().map(|s| s.url.as_str()).unwrap_or("local"), &probe_url,
            &crate::geoip::checker(proxy.and_then(|p| p.checker_url.as_deref())).endpoint, &health_config,
            profile.fp_seed as u64,
            if is_gecko { "firefox" } else { "chromium" },
        ).ok();

        let run_id = uuid::Uuid::now_v7().to_string();
        self.running.lock().await.insert(
            profile.id.clone(),
            Running {
                _cookie_bridge: cdp_endpoint.as_ref().and_then(|(_,ws)| cookie_bridge.map(|bridge| crate::cookies::gecko_bridge::register(ws,bridge))),
                run_id: run_id.clone(), headless, gecko: is_gecko,
                child,
                _core_lease: Some(selection.lease),
                proxy_lease_id: proxy_lease_id.clone(),
                ws_endpoint: cdp_endpoint.as_ref().map(|(_, ws)| ws.clone()),
                gecko_quit_port,
                health,
                task_run: None,
                tabs: Default::default(),
                background,
                relay: relay_guard.0.take().unwrap(),
                server: server.map(|s| (s, pulled_version)),
                profile_key,
                key_generation,
                data_epoch,
                lock_token,
                heartbeat,
            },
        );
        if let Some(guard) = pending_pool_lease.as_mut() {
            guard.transfer_to_running();
        }

        if let Some(pending) = pending_cookie {
            if let Err(error) = self.apply_pending_cookie(&profile.id, pending, operation).await {
                let closed = self.stop_with_operation(&profile.id, operation, None).await
                    .map_err(|_|Coded{code:"ck.cleanupFailed",message:"ck.cleanupFailed".into()})?;
                if closed["forced"] == true {
                    return Err(Coded{code:"ck.cleanupFailed",message:"ck.cleanupFailed".into()}.into());
                }
                return Err(error);
            }
        }

        // Written only once the browser is actually up: a marker recorded for a
        // launch that failed would refuse the next, correct one.
        //
        // It goes inside the profile directory, so it travels in the bundle. A
        // colleague unpacking it finds the fingerprint of the key they are about
        // to derive — matching, when they hold the current organisation key, and
        // not matching when the key has been replaced since. The second case is
        // the one worth catching, and this is what catches it.
        if let Some(key) = os_crypt_key.as_ref() {
            let id = fury_shared::keys::key_fingerprint(key);
            if let Err(e) = std::fs::write(&key_marker, &id) {
                tracing::warn!(error = %e, "could not record the cookie key id");
            }
        }

        tracing::info!(profile = %profile.name, pid, relay_port, "launched");
        // The probe address travels with the launch result and is kept on the
        // running entry, so "what does a site see in this profile" can be
        // opened later without a second launch. See docs/16, 5.16.
        let _=std::fs::write(dir.join(".fury-engine"),if is_gecko{"gecko"}else{"chromium"});
        let mut out = serde_json::json!({ "pid": pid, "run_id": run_id, "relay_port": relay_port, "probe_url": probe_url,
            "engine":if is_gecko{"gecko"}else{"chromium"},"automation_protocol":if is_gecko{"webdriver-bidi"}else{"cdp"} });
        if let Some((port, ws)) = cdp_endpoint.filter(|_|cdp) {
            out["debug_port"] = serde_json::json!(port);
            out["ws_endpoint"] = serde_json::json!(ws);
            if is_gecko {out["bidi_endpoint"]=serde_json::json!(ws.clone());}
            // Both names, because the two libraries people actually use spell
            // it differently and neither accepts the other's.
            if !is_gecko{out["ws"] = serde_json::json!({ "puppeteer": ws, "selenium": ws });}
        }
        Ok(out)
        }.await;
        if launch_result.is_err() {
            if let Some(guard) = pending_pool_lease.as_mut() {
                if let Err(error) = guard.release_now().await {
                    tracing::warn!(lease = %guard.id, error = %error, "failed-start proxy lease cleanup is pending recovery");
                }
            }
        }
        launch_result
    }

    async fn stop(&self, profile_id: &str) -> anyhow::Result<serde_json::Value> {
        let operation = self.profile_operation(profile_id).await?;
        self.stop_with_operation(profile_id, &operation, None).await
    }

    async fn stop_with_operation(&self, profile_id: &str, operation: &ProfileOperation, extension: Option<&extensions::ExtensionChange<'_>>) -> anyhow::Result<serde_json::Value> {
        anyhow::ensure!(operation.id == profile_id, "profile.operationMismatch");
        // A browser that closes leaves the synchronised group; its socket is
        // about to die anyway, and a member with no browser is a target that
        // swallows every mirrored action.
        self.mirror.leave(profile_id).await;
        // Taken out of the map before the upload, which can take a while: the
        // list must stop reporting it as open the moment the browser is gone.
        let mut entry = {
            let mut running = self.running.lock().await;
            match running.remove(profile_id) {
                Some(e) => e,
                None => return Ok(serde_json::json!({ "stopped": false })),
            }
        };
        // Terminate, not kill. Chromium flushes its cookie jar on exit, and a
        // profile directory taken from a SIGKILLed browser holds the last write
        // it happened to manage rather than the session the operator just
        // finished.
        //
        // This used to apply only when there was a server to upload to, on the
        // reasoning that a local profile has nothing to push. It has something
        // to LOSE: the directory is the account. Measured — an import that
        // wrote two cookies over CDP and closed the profile exported zero
        // afterwards, because the browser never got to write them down. Local
        // profiles were quietly dropping the tail of every session.
        //
        // `ask_to_close` is a SIGHUP on macOS and a WM_CLOSE on Windows; see
        // fury_platform::process for why it is a function both platforms have
        // to implement rather than a `#[cfg(unix)]` one of them can skip.
        // Headless Chromium has no visible Windows window for WM_CLOSE.
        // Ask the engine itself to flush/exit before the OS fallback; merely
        // killing it after a wait loses newly imported, not-yet-committed data.
        let protocol_started = std::time::Instant::now();
        let protocol_close = if let Some(ws) = entry.ws_endpoint.as_deref() {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                if crate::bidi::is_endpoint(ws) {
                    let closed = async {
                        crate::bidi::end_for_shutdown(ws).await?;
                        crate::gecko::close(entry.gecko_quit_port.ok_or_else(|| anyhow::anyhow!("core.browserOperationFailed"))?, &paths::profile_dir(profile_id)).await
                    }.await;
                    closed.map(|_| "acknowledged").unwrap_or("request_failed")
                } else {
                    match crate::cookies::Cdp::connect(ws).await {
                        Ok(mut cdp) => cdp.call("Browser.close", serde_json::json!({})).await
                            .map(|_| "acknowledged").unwrap_or("request_failed"),
                        Err(_) => "connect_failed",
                    }
                }
            }).await.unwrap_or("request_timed_out")
        } else { "not_available" };
        // Fixed categories only: protocol errors can contain page addresses or
        // secrets. An accepted close is not yet evidence that the process left.
        let protocol_close_ms = protocol_started.elapsed().as_millis() as u64;
        let protocol_closed = protocol_close == "acknowledged";
        let mut asked = protocol_closed || request_browser_close(&entry);
        let close_started = std::time::Instant::now();
        // Bounded: a browser that will not close must not hold the UI.
        let mut exited = false;
        let mut close_probe_error = None;
        for attempt in 0..=50 {
            match entry.child.try_wait() {
                Ok(Some(_)) => { exited = true; break; }
                Ok(None) => {
                    // The last 200ms belongs to the same graceful-close
                    // budget. Observe its result before deciding to kill.
                    if attempt == 50 { break; }
                    // A non-debug launch returns before its browser window
                    // exists. Gecko can first expose a startup dialog which
                    // accepts WM_CLOSE, then replaces it with the real window.
                    // Retry OS delivery only when protocol shutdown failed.
                    // SIGHUP is graceful for Chromium, but terminates Gecko
                    // before its accepted native Quit can flush storage.
                    if !protocol_closed && attempt % 5 == 0 {
                        asked = request_browser_close(&entry) || asked;
                    }
                }
                Err(error) => { close_probe_error = Some(error.to_string()); break; }
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        // Said either way. A kill loses whatever the browser had not written
        // yet, and "closing took ten seconds and the cookies were gone" is a
        // report that needs this line to be explained rather than guessed at.
        let close_ms = close_started.elapsed().as_millis() as u64;
        let pid = entry.child.id();
        let confirmed_closed = exited || match entry.child.kill() {
            Ok(()) => entry.child.wait().is_ok(),
            Err(_) => matches!(entry.child.try_wait(), Ok(Some(_))),
        };
        if confirmed_closed {
            if exited {
                tracing::info!(profile = %profile_id, asked, close_ms, protocol_close, protocol_close_ms, "browser closed");
            } else {
                tracing::warn!(profile = %profile_id, asked, close_ms, protocol_close, protocol_close_ms, "the browser did not close when asked and was terminated; unsaved browser writes may be lost");
            }
        } else {
            tracing::error!(profile = %profile_id, pid, asked, close_ms, protocol_close, protocol_close_ms, probe_error = ?close_probe_error, "browser exit could not be confirmed; proxy lease remains reserved");
        }

        // Its copy of the core goes too, so Finder's Open With does not list a
        // Fury per profile (dock.rs). Not awaited: closing does not wait on it.
        // A few seconds late because the browser's helpers run from the same
        // copy and can outlive it briefly; tidy leaves a copy anything still
        // runs from, and the next close or start picks it up.
        #[cfg(target_os = "macos")]
        tokio::spawn(async {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            let _ = tokio::task::spawn_blocking(crate::dock::tidy).await;
        });

        // The lock stops being renewed the moment the browser is gone, not when
        // the next request happens to notice.
        if let Some(beat) = entry.heartbeat.take() {
            beat.abort();
        }

        // The relay goes with the browser whatever happens next -- including a
        // failed upload, which used to return before this line and leave a port
        // forwarding to the customer's proxy with nothing behind it.
        entry.relay.abort();

        if !confirmed_closed {
            if let Some(lease_id) = entry.proxy_lease_id.as_deref() {
                if let Err(error) = self.store.mark_proxy_lease_for_recovery(lease_id, Some(pid)).await {
                    tracing::warn!(lease = %lease_id, error = %error, "proxy lease could not be marked for recovery and remains reserved");
                }
            }
            self.running.lock().await.insert(profile_id.to_string(), entry);
            anyhow::bail!("The browser process did not confirm closure. Its proxy remains reserved; close it and resolve the recovery entry before reusing the endpoint.");
        }

        // The process is closed before the lease is returned. Do this before
        // any team upload, so a network failure cannot strand a healthy exit.
        if let Some(lease_id) = entry.proxy_lease_id.take() {
            match self.store.release_proxy_lease(&lease_id).await {
                Ok(true) => {}
                Ok(false) => tracing::warn!(lease = %lease_id, "the browser closed but its proxy lease was already absent"),
                Err(error) => {
                    tracing::warn!(lease = %lease_id, error = %error, "the browser closed but its proxy lease could not be released");
                    let _ = self.store.mark_proxy_lease_for_recovery(&lease_id, None).await;
                }
            }
        }

        if !exited {
            if let Some((server, base)) = entry.server.as_ref() {
                // A confirmed kill is not a confirmed data flush. Preserve
                // the previous server version and the local recovery marker.
                crate::unsynced::mark(profile_id, *base);
                if let Some(token) = entry.lock_token.as_deref() {
                    let _ = server.release_lock(profile_id, token).await;
                }
            }
            return Err(Coded { code: "ck.cleanupFailed", message: "ck.cleanupFailed".into() }.into());
        }
        let verification = extension.map(|change|change.verify(&paths::profile_dir(profile_id))).transpose();
        let mut pushed = serde_json::Value::Null;
        if let Some((srv, base)) = entry.server.take() {
            // A server launch always carries a lock; the pair is set together at
            // launch. Refusing here rather than uploading without one keeps the
            // impossible case from becoming an unauthenticated write.
            let token = entry.lock_token.take().ok_or_else(|| {
                anyhow::anyhow!("this profile was launched against a server without a lock")
            })?;
            let sealer = match entry.profile_key {
                Some(key) => crate::bundle::Sealer::Shared {
                    key,
                    vault: Some(self.store.vault()),
                },
                None => crate::bundle::Sealer::Machine(self.store.vault()),
            };
            // Timed and sized, both halves, as the pull is. A tester called
            // closing a team profile slow, 01.10.2026, and the log had nothing
            // to say about it: the pull was measured, the push never was.
            let pack_started = std::time::Instant::now();
            let pushed_result = async {
            if extension.is_some() {
                verification.as_ref().map_err(|error|anyhow::anyhow!(error.to_string()))?;
                let grant = srv.require_data_access(profile_id,&token,fury_shared::api::ProfileDataAction::ExtensionsManage)
                    .await.map_err(extensions::access_error)?;
                anyhow::ensure!(grant.extension_context.is_some_and(|context|context.bundle_version==base
                    && Some(context.key_generation)==entry.key_generation), "ck.accessChanged");
            }
            match crate::bundle::pack(&paths::profile_dir(profile_id), &sealer) {
                Ok(sealed) => {
                    let pack_ms = pack_started.elapsed().as_millis() as u64;
                    let push_started = std::time::Instant::now();
                    let result = srv
                        .push_bundle(crate::sync::BundleUpload {
                            profile_id,
                            sealed: &sealed,
                            base_version: base,
                            lock_token: &token,
                            key_generation: entry.key_generation,
                            data_epoch: entry.data_epoch,
                            action: extension.map(|_| fury_shared::api::ProfileDataAction::ExtensionsManage),
                        })
                        .await;
                    let push_ms = push_started.elapsed().as_millis() as u64;
                    match &result {
                        Ok(version) => tracing::info!(
                            profile = %profile_id,
                            version,
                            bytes = sealed.bytes.len(),
                            pack_ms,
                            push_ms,
                            "pushed bundle"
                        ),
                        Err(e) => tracing::warn!(
                            profile = %profile_id,
                            bytes = sealed.bytes.len(),
                            pack_ms,
                            push_ms,
                            error = format!("{e:#}"),
                            "push failed"
                        ),
                    }
                    result
                }
                Err(e) => Err(e),
            }
            }.await;

            // And hand the lock back, after the bundle and not before: the push
            // is what the lock authorises, so releasing first would be racing
            // ourselves for it.
            //
            // The unsent-session marker follows the outcome: set when this
            // machine is left holding work the server lacks, gone once they
            // agree. See unsynced.rs.
            match &pushed_result {
                Ok(version) => {
                    crate::unsynced::clear(profile_id);
                    crate::unsynced::record_held(profile_id, *version);
                }
                Err(_) => crate::unsynced::mark(profile_id, base),
            }

            // Also after a push that FAILED. It used to return first, and the
            // lock then sat on the server until it lapsed, ninety seconds after
            // the heartbeat stopped: every colleague saw the profile "in use"
            // for a browser closed a minute and a half ago, which is how a
            // tester described it on 27.09.2026. Holding it protects nothing --
            // it lapses anyway -- and the work stays on this machine either
            // way; the error below says so.
            if let Err(e) = srv.release_lock(profile_id, &token).await {
                tracing::warn!(profile = %profile_id, error = %e, "could not release the lock");
            }
            pushed = serde_json::json!(pushed_result?);
        }
        let verified = verification?;
        let mut result = serde_json::json!({ "stopped": true, "forced": !exited, "uploaded_version": pushed });
        if let Some(verified)=verified {result["extension"]=verified;}
        Ok(result)
    }
}

/// A config the core will start with, for a browser that loads no page.
///
/// The profile's own persona and seed, so it is a config the core has already
/// accepted, with nothing asked of the proxy: the timezone and languages a
/// launch takes from the exit are fixed here, because no site will see them.
pub(crate) fn quiet_config(profile: &Profile) -> anyhow::Result<(serde_json::Value, String)> {
    let persona = crate::personas::load(&profile.persona_id)?;
    let persona = profile
        .overrides
        .apply(&persona, &crate::personas::all())
        .map_err(|errs| {
            anyhow::anyhow!(
                "the machine settings of this profile describe a machine that does not exist:\n  {}",
                errs.join("\n  ")
            )
        })?;
    let mut ctx = fury_shared::persona::ProfileContext {
        timezone: "UTC".into(),
        languages: vec!["en-US".into(), "en".into()],
        ui_locale: "en-US".into(),
        geolocation: None,
        chrome_major: crate::CHROME_MAJOR,
        chrome_full_version: crate::CHROME_FULL_VERSION.to_string(),
    };
    profile.overrides.apply_context(&mut ctx);
    let ui_locale = ctx.ui_locale.clone();
    let mut config = persona.derive_core_config(profile.fp_seed as u64, &ctx);
    profile.overrides.apply_config(&mut config);
    Ok((config, ui_locale))
}

/// Where Chromium wrote the port it chose, and the browser's WebSocket path.
///
/// Polled rather than waited on once: the file appears a moment after the
/// process does, and how long that takes depends on whether the profile
/// directory is cold.
pub(crate) async fn devtools_endpoint(profile_dir: &std::path::Path) -> Option<(u16, String)> {
    let path = profile_dir.join("DevToolsActivePort");
    // Twenty seconds, because that is what a cold start costs: a fresh profile
    // directory, a first run, and a machine doing other things. Measured at
    // about six on a warm one, and the first version waited one and a half and
    // reported no endpoint for a browser that was about to publish one.
    //
    // The file survives a previous run, so a stale one would be read as this
    // run's. Removed before the browser starts — see `launch`.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut lines = text.lines();
        let (Some(port), Some(ws_path)) = (lines.next(), lines.next()) else {
            continue;
        };
        let Ok(port @ 1..) = port.trim().parse::<u16>() else {
            continue;
        };
        let ws_path = ws_path.trim();
        let Some(id) = ws_path.strip_prefix("/devtools/browser/") else { continue; };
        if id.is_empty() || id.len() > 256 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
            continue;
        }
        // Chromium can fall back to IPv6 when the chosen IPv4 port is still
        // busy. The port file carries no address: verify the real WebSocket,
        // rather than returning a fabricated IPv4 endpoint or trusting a
        // different TCP service that happens to own the same port.
        for host in ["127.0.0.1", "[::1]"] {
            let endpoint = format!("ws://{host}:{port}{ws_path}");
            let limit = deadline.min(tokio::time::Instant::now() + std::time::Duration::from_millis(500));
            if let Ok(Ok(_)) = tokio::time::timeout_at(limit, crate::cookies::Cdp::connect(&endpoint)).await {
                return Some((port, endpoint));
            }
        }
    }
    None
}

/// One list file, with the name checked rather than trusted.
///
/// The name comes from a caller and is joined onto a path, so anything that
/// could climb out of the directory is refused here rather than sanitised —
/// sanitising invents a name the caller did not ask for.
fn blocklist_path(name: &str) -> anyhow::Result<std::path::PathBuf> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    if !ok {
        anyhow::bail!("a blocklist name may only be letters, digits, - and _");
    }
    Ok(paths::blocklists_dir().join(format!("{name}.txt")))
}

fn read_templates() -> serde_json::Value {
    std::fs::read_to_string(paths::templates_file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!([]))
}

fn write_templates(list: &[serde_json::Value]) -> anyhow::Result<()> {
    paths::ensure_data_dir()?;
    let path = paths::templates_file();
    // Written beside and renamed over: a crash mid-write leaves the old file,
    // not half of the new one.
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(list)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Every named list, unioned into one. A name that no longer exists is skipped
/// rather than fatal: deleting a list must not make the profiles that referred
/// to it unlaunchable.
fn load_blocklists(names: &[String]) -> crate::blocklist::Blocklist {
    // One file at a time, then merged — not concatenated. An `@allow-only`
    // directive applies to the file it is in; pasted together, it would turn
    // the next file's blocked domains into permitted ones.
    let mut all = crate::blocklist::Blocklist::default();
    for name in names {
        if let Ok(path) = blocklist_path(name) {
            if let Ok(body) = std::fs::read_to_string(&path) {
                all.merge(crate::blocklist::Blocklist::parse(&body));
            }
        }
    }
    all
}

/// Every `@local` list in this machine's list directory, unioned. Applied to
/// every launch on this machine, so nobody has to tick one on each profile and
/// a team profile, which has no lists of its own here, gets them too.
fn load_local_lists() -> crate::blocklist::Blocklist {
    let mut all = crate::blocklist::Blocklist::default();
    let Ok(entries) = std::fs::read_dir(paths::blocklists_dir()) else { return all };
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().and_then(|e| e.to_str()) != Some("txt") {
            continue;
        }
        if let Ok(body) = std::fs::read_to_string(&path) {
            let list = crate::blocklist::Blocklist::parse(&body);
            if list.is_local() {
                all.merge(list);
            }
        }
    }
    all
}

/// Patch 0071: the exit address a page's srflx candidate carries, and the mDNS
/// name of its host candidate.
///
/// IPv4 only, because a srflx candidate is what an IPv4 NAT answers; an IPv6
/// exit, or none, leaves the profile gathering no candidates, as before 0071.
/// The name is new on every launch and the same for every frame of one, which
/// is how a stock Chrome's mDNS responder behaves.
fn add_webrtc_exit(config: &mut serde_json::Value, exit_ip: Option<&str>) {
    let Some(ip) = exit_ip.filter(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok()) else {
        return;
    };
    let Some(webrtc) = config.get_mut("webrtc").and_then(|v| v.as_object_mut()) else {
        return;
    };
    let name = uuid::Builder::from_random_bytes(rand::random()).into_uuid();
    webrtc.insert("publicIp".into(), serde_json::json!(ip));
    webrtc.insert("hostName".into(), serde_json::json!(format!("{name}.local")));
}

/// What `extensions.install` and `extensions.install_many` were handed: a .crx
/// or a .zip as base64 (`crx_b64`, the name it had when only a .crx was taken,
/// or `package_b64`), a folder as `files` -- `[{ "path", "b64" }]`, each path
/// relative to the folder chosen -- or a `path` on this machine.
///
/// Bytes rather than paths because the desktop has no native file dialog: a
/// file or folder chosen in the webview is bytes in JavaScript, not a path the
/// agent could open, and an extension is a few megabytes, which the pipe
/// carries without ceremony.
fn extension_source(params: &serde_json::Value) -> anyhow::Result<crate::ext::Source> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let bytes = match params.get("package_b64").or_else(|| params.get("crx_b64")).and_then(|v| v.as_str()) {
        Some(text) => Some(b64.decode(text).map_err(|e| anyhow::anyhow!("the package is not base64: {e}"))?),
        None => match params.get("path").and_then(|v| v.as_str()) {
            Some(path) => Some(std::fs::read(path).map_err(|e| anyhow::anyhow!("reading {path}: {e}"))?),
            None => None,
        },
    };
    let files = match params.get("files").and_then(|v| v.as_array()) {
        Some(list) => Some(
            list.iter()
                .map(|f| {
                    let path = f.get("path").and_then(|v| v.as_str()).ok_or_else(|| anyhow::anyhow!("a file without a path"))?;
                    let data = f.get("b64").and_then(|v| v.as_str()).ok_or_else(|| anyhow::anyhow!("a file without contents"))?;
                    let data = b64.decode(data).map_err(|e| anyhow::anyhow!("{path} is not base64: {e}"))?;
                    Ok((path.to_string(), data))
                })
                .collect::<anyhow::Result<Vec<_>>>()?,
        ),
        None => None,
    };
    crate::ext::Source::new(bytes, files, &paths::extension_keys_file())
}

fn str_param(params: &serde_json::Value, name: &str) -> anyhow::Result<String> {
    params
        .get(name)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("missing parameter {name:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_epoch_zero_preserves_existing_team_data_then_new_epoch_erases_it() {
        let _env = crate::ENV.lock().unwrap_or_else(|error| error.into_inner());
        let home = crate::tmp::TempDir::new("team-data-epoch");
        let previous = std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME", &*home);
        struct RestoreHome(Option<std::ffi::OsString>);
        impl Drop for RestoreHome {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(value) => std::env::set_var("FURY_HOME", value),
                    None => std::env::remove_var("FURY_HOME"),
                }
            }
        }
        let _restore = RestoreHome(previous);

        let unopened = uuid::Uuid::now_v7().to_string();
        Agent::reconcile_team_data_epoch(&unopened, 0).unwrap();
        assert_eq!(crate::unsynced::epoch(&unopened).unwrap(), Some(0));
        assert!(!paths::profile_dir(&unopened).exists(), "the epoch baseline does not create a browser tree");

        let id = uuid::Uuid::now_v7().to_string();
        let profile = paths::profile_dir(&id);
        std::fs::create_dir_all(profile.join("Default")).unwrap();
        let cookies = profile.join("Default/Cookies");
        std::fs::write(&cookies, b"existing team session").unwrap();

        Agent::reconcile_team_data_epoch(&id, 0).unwrap();
        assert_eq!(std::fs::read(&cookies).unwrap(), b"existing team session");
        assert_eq!(crate::unsynced::epoch(&id).unwrap(), Some(0));

        Agent::reconcile_team_data_epoch(&id, 1).unwrap();
        assert!(!profile.exists(), "a committed reset erases the old browser tree");
        assert_eq!(crate::unsynced::epoch(&id).unwrap(), Some(1));

        std::fs::create_dir_all(&profile).unwrap();
        let fresh = profile.join("new-login");
        std::fs::write(&fresh, b"new-generation data").unwrap();
        Agent::reconcile_team_data_epoch(&id, 1).unwrap();
        assert_eq!(std::fs::read(&fresh).unwrap(), b"new-generation data");
        assert!(Agent::reconcile_team_data_epoch(&id, 0).is_err());
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn credential_tab_reads_require_the_current_team_launch_lease() {
        use std::io::Write as _;
        use std::process::{Command, Stdio};
        use std::sync::{Arc, atomic::{AtomicU16, AtomicUsize, Ordering}};
        use futures_util::{SinkExt, StreamExt};
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        use tokio_tungstenite::tungstenite::Message;

        let _guard = crate::ENV.lock().unwrap_or_else(|error| error.into_inner());
        let home = crate::tmp::TempDir::new("credential-tabs-authority");
        struct RestoreHome(Option<std::ffi::OsString>);
        impl Drop for RestoreHome {
            fn drop(&mut self) {
                match &self.0 {
                    Some(value) => std::env::set_var("FURY_HOME", value),
                    None => std::env::remove_var("FURY_HOME"),
                }
            }
        }
        let _restore = RestoreHome(std::env::var_os("FURY_HOME"));
        std::env::set_var("FURY_HOME", &*home);
        let agent = Arc::new(Agent::new().await.unwrap());
        let authority = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", authority.local_addr().unwrap());
        let browser = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ws = format!("ws://{}/never-authorized", browser.local_addr().unwrap());
        let status = Arc::new(AtomicU16::new(403));
        let calls = Arc::new(AtomicUsize::new(0));
        let browser_calls = Arc::new(AtomicUsize::new(0));
        let (reply_status, seen) = (status.clone(), calls.clone());
        let browser_seen = browser_calls.clone();
        let browser_server = tokio::spawn(async move {
            let (stream, _) = browser.accept().await.unwrap();
            browser_seen.fetch_add(1, Ordering::SeqCst);
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let Some(Ok(Message::Text(text))) = socket.next().await else {
                panic!("credential metadata request did not reach the CDP fixture");
            };
            let request: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(request["method"], "Target.getTargets");
            socket.send(Message::Text(serde_json::json!({
                "id": request["id"],
                "result": {"targetInfos": [
                    {"targetId":"site-page","type":"page","title":"Login fixture","url":"https://example.invalid/login"},
                    {"targetId":"worker","type":"service_worker","title":"Worker fixture","url":"https://example.invalid/sw.js"},
                    {"targetId":"devtools","type":"page","title":"DevTools fixture","url":"devtools://devtools/bundled/inspector.html"}
                ]}
            }).to_string())).await.unwrap();
        });
        let server = tokio::spawn(async move {
            loop {
                let mut stream = BufReader::new(authority.accept().await.unwrap().0);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                assert_eq!(line.trim(), "POST /v1/profiles/aaaaaaaa-0000-0000-0000-000000000001/data-access HTTP/1.1");
                let mut length = 0;
                loop {
                    line.clear();
                    stream.read_line(&mut line).await.unwrap();
                    if line == "\r\n" { break; }
                    if let Some((key, value)) = line.split_once(':') {
                        if key.eq_ignore_ascii_case("content-length") { length = value.trim().parse().unwrap(); }
                    }
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).await.unwrap();
                assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                    serde_json::json!({"action":"launch","lock_token":"fixture-lease"}));
                seen.fetch_add(1, Ordering::SeqCst);
                let status = reply_status.load(Ordering::SeqCst);
                let body = if status == 200 {
                    serde_json::json!({
                        "profile_id":"aaaaaaaa-0000-0000-0000-000000000001",
                        "action":"launch",
                        "launch_restrictions":fury_shared::rbac::LaunchRestrictions::for_perms(
                            fury_shared::rbac::PermSet::operator()
                        )
                    }).to_string()
                } else { "{}".into() };
                let reply = format!("HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                stream.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
        });
        #[cfg(windows)]
        let mut command = {
            use std::os::windows::process::CommandExt;
            let mut command = Command::new("cmd.exe");
            command.args(["/D", "/Q", "/C", "set /p fixture_exit="]).creation_flags(0x08000000);
            command
        };
        #[cfg(unix)]
        let mut command = {
            let mut command = Command::new("sh");
            command.args(["-c", "read fixture_exit"]);
            command
        };
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let mut release = child.stdin.take().unwrap();
        agent.running.lock().await.insert("aaaaaaaa-0000-0000-0000-000000000001".into(), Running {
            _cookie_bridge: None, run_id: uuid::Uuid::now_v7().to_string(), headless: true,
            gecko: false, child, _core_lease: None, proxy_lease_id: None,
            server: Some((crate::sync::Server { url, token: "fixture-session".into() }, 0)),
            profile_key: None, key_generation: None, data_epoch: 0, lock_token: Some("fixture-lease".into()),
            heartbeat: None, ws_endpoint: Some(ws), gecko_quit_port: None, health: None,
            task_run: None, tabs: Default::default(), background: true, relay: tokio::spawn(async {}),
        });
        let verification_browser_calls = browser_calls.clone();
        let checking = agent.clone();
        let verification = tokio::spawn(async move {
            for denied in [403, 409] {
                status.store(denied, Ordering::SeqCst);
                let error = tokio::time::timeout(std::time::Duration::from_secs(2), checking.page_request(
                    "credentials.fill", serde_json::json!({"id":"aaaaaaaa-0000-0000-0000-000000000001","command":{"action":"tabs"}}),
                )).await.expect("Team authority is checked before any browser connection").unwrap_err();
                assert_eq!(error.downcast_ref::<Coded>().map(|error| error.code), Some("ck.accessChanged"));
                assert_eq!(checking.running.lock().await.len(), 1, "Rejected metadata reads leave the existing run open");
            }
            let error = checking.page_request("page.tabs", serde_json::json!({"id":"aaaaaaaa-0000-0000-0000-000000000001","command":{"action":"list"}})).await.unwrap_err();
            assert_eq!(error.to_string(), "page.localOnly", "The general tab-management boundary stays local-only");
            assert_eq!(verification_browser_calls.load(Ordering::SeqCst), 0, "Denied reads never connect to CDP");
            status.store(200, Ordering::SeqCst);
            let tabs = tokio::time::timeout(std::time::Duration::from_secs(2), checking.page_request(
                "credentials.fill", serde_json::json!({"id":"aaaaaaaa-0000-0000-0000-000000000001","command":{"action":"tabs"}}),
            )).await.expect("An authorized metadata read reaches its local CDP fixture").unwrap();
            assert_eq!(tabs["engine"], "chromium");
            assert!(uuid::Uuid::parse_str(tabs["run_id"].as_str().unwrap()).is_ok());
            assert_eq!(tabs["tabs"], serde_json::json!([{
                "id":"site-page","title":"Login fixture","url":"https://example.invalid/login"
            }]), "Worker and DevTools targets are not exposed as website tabs");
            assert_eq!(verification_browser_calls.load(Ordering::SeqCst), 1);
            assert_eq!(calls.load(Ordering::SeqCst), 3, "Every credential-only read checks its current lease once");
        }).await;
        let _ = release.write_all(b"done\n");
        drop(release);
        let mut running = agent.running.lock().await.remove("aaaaaaaa-0000-0000-0000-000000000001").unwrap();
        running.child.wait().unwrap();
        running.relay.abort();
        drop(running);
        server.abort();
        let stopped = server.await;
        if verification.is_err() {
            browser_server.abort();
        }
        let browser_result = browser_server.await;
        agent.store.close_for_tests().await;
        drop(agent);
        home.close().await;
        assert!(stopped.unwrap_err().is_cancelled());
        verification.unwrap();
        browser_result.unwrap();
        assert_eq!(browser_calls.load(Ordering::SeqCst), 1, "Only the authorized metadata read connects to the browser");
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn damaged_recovery_stops_pulls_and_state_copies_before_mutation() {
        use serde_json::json;
        let _env = crate::ENV.lock().unwrap_or_else(|error| error.into_inner());
        let home = crate::tmp::TempDir::new("unsynced-ipc");
        struct RestoreHome(Option<std::ffi::OsString>);
        impl Drop for RestoreHome {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(value) => std::env::set_var("FURY_HOME", value),
                    None => std::env::remove_var("FURY_HOME"),
                }
            }
        }
        let _restore = RestoreHome(std::env::var_os("FURY_HOME"));
        std::env::set_var("FURY_HOME", &*home);
        let agent = Agent::new().await.unwrap();
        let id = uuid::Uuid::now_v7().to_string();
        let profile: Profile = serde_json::from_value(json!({
            "id": id, "name": "Unsent session", "notes": "", "tags": [],
            "persona_id": crate::personas::all().into_iter().next().unwrap().id,
            "fp_seed": 1, "start_urls": []
        })).unwrap();
        let root = paths::profile_dir(&id);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("retained"), b"UNSENT SESSION").unwrap();
        std::fs::write(root.join("DevToolsActivePort"), b"RETAINED ENDPOINT").unwrap();
        let marker = root.with_extension("unsynced.json");
        let damaged = b"{\"base_version\":";
        std::fs::write(&marker, damaged).unwrap();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let server = crate::sync::Server {
            url: format!("http://{}", listener.local_addr().unwrap()), token: "fixture".into(),
        };
        let sealer = crate::bundle::Sealer::Shared { key: [1; 32], vault: None };
        for held in [None, Some(7)] {
            if let Some(version) = held { crate::unsynced::record_held(&id, version); }
            for verify_key in [false, true] {
                let error = agent.pull_profile_bundle(&profile, &server, &sealer, "fixture", verify_key)
                    .await.unwrap_err();
                assert_eq!(error.downcast_ref::<Coded>().unwrap().code, "core.sessionRecoveryInvalid");
                assert_eq!(std::fs::read(&marker).unwrap(), damaged);
                assert_eq!(crate::unsynced::held(&id), held);
                assert_eq!(std::fs::read(root.join("retained")).unwrap(), b"UNSENT SESSION");
                assert_eq!(std::fs::read(root.join("DevToolsActivePort")).unwrap(), b"RETAINED ENDPOINT");
                assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock,
                    "No fetch is sent for a damaged recovery marker, including held-version shortcuts");
            }
        }
        let mut absent = profile.clone();
        absent.id = uuid::Uuid::now_v7().to_string();
        let absent_root = paths::profile_dir(&absent.id);
        std::fs::write(absent_root.with_extension("unsynced.json"), damaged).unwrap();
        assert!(agent.pull_profile_bundle(&absent, &server, &sealer, "fixture", false).await.is_err());
        assert!(!absent_root.exists(), "Reject before creating an absent profile directory");

        let source_id = uuid::Uuid::now_v7().to_string();
        let source = paths::profile_dir(&source_id);
        let extension = "a".repeat(32);
        let package = std::path::Path::new(paths::EXTENSIONS_DIR).join(&extension);
        let state = std::path::Path::new("Default/Local Extension Settings").join(&extension).join("000001.log");
        for (dir, version, value) in [(&source, "2", b"SOURCE LOGIN".as_slice()),
            (&root, "1", b"ORIGINAL LOGIN".as_slice())] {
            std::fs::create_dir_all(dir.join(&package)).unwrap();
            std::fs::write(dir.join(&package).join("manifest.json"),
                serde_json::to_vec(&json!({"manifest_version":3,"name":"Fixture","version":version})).unwrap()).unwrap();
            std::fs::create_dir_all(dir.join(&state).parent().unwrap()).unwrap();
            std::fs::write(dir.join(&state), value).unwrap();
        }
        let original_package = std::fs::read(root.join(&package).join("manifest.json")).unwrap();
        let mut local = profile.clone();
        local.id = uuid::Uuid::now_v7().to_string();
        agent.store.upsert_profile(&local).await.unwrap();
        let result = agent.dispatch_public("extensions.copy_with_state", json!({
            "from_profile_id":source_id, "ext_id":extension, "profile_ids":[id, local.id], "with_state":true
        })).await.unwrap();
        assert_eq!(result["installed"], json!([local.id]));
        assert_eq!(result["skipped"], json!([{"id":id,"reason":"core.sessionRecoveryInvalid"}]));
        assert_eq!(std::fs::read(root.join(&state)).unwrap(), b"ORIGINAL LOGIN");
        assert_eq!(std::fs::read(root.join(&package).join("manifest.json")).unwrap(), original_package);
        assert_eq!(std::fs::read(&marker).unwrap(), damaged);
        assert_eq!(std::fs::read(paths::profile_dir(&local.id).join(&state)).unwrap(), b"SOURCE LOGIN");
        crate::unsynced::mark(&id, 7);
        let repaired = std::fs::read(&marker).unwrap();
        let result = agent.dispatch_public("extensions.copy_with_state", json!({
            "from_profile_id":source_id, "ext_id":extension, "profile_ids":[id], "with_state":true
        })).await.unwrap();
        assert_eq!(result["installed"], json!([id]));
        assert_eq!(result["skipped"], json!([]));
        assert_eq!(std::fs::read(&marker).unwrap(), repaired, "Keep the original recovery base");
        assert_eq!(std::fs::read(root.join(&state)).unwrap(), b"SOURCE LOGIN");
        assert_eq!(std::fs::read(root.join("retained")).unwrap(), b"UNSENT SESSION");
        agent.store.close_for_tests().await;
        drop(agent);
        let path = home.to_owned();
        home.close().await;
        assert!(!path.exists(), "Recovery fixtures are reclaimed after SQLite closes");
    }

    #[tokio::test]
    async fn devtools_endpoint_finds_an_ipv6_only_browser_listener() {
        let home = crate::tmp::TempDir::new("devtools-ipv6");
        let listener = tokio::net::TcpListener::bind("[::1]:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        std::fs::write(home.join("DevToolsActivePort"), format!("{port}\n/devtools/browser/ipv6-fixture\n")).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            tokio_tungstenite::accept_async(stream).await.unwrap()
        });
        let result = tokio::time::timeout(std::time::Duration::from_secs(3), devtools_endpoint(&home)).await.unwrap();
        assert_eq!(result, Some((port, format!("ws://[::1]:{port}/devtools/browser/ipv6-fixture"))));
        server.abort();
        let _ = server.await;
        home.close().await;
    }

    #[tokio::test]
    async fn devtools_endpoint_keeps_ipv4_and_waits_for_complete_valid_file() {
        let home = crate::tmp::TempDir::new("devtools-ipv4");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let path = home.join("DevToolsActivePort");
        let reader_path = home.to_path_buf();
        let reader = tokio::spawn(async move { devtools_endpoint(&reader_path).await });
        for value in ["0\n/devtools/browser/fixture\n".to_owned(), format!("{port}\n"),
            format!("{port}\n//external.invalid/devtools/browser/fixture\n"),
            format!("{port}\n/devtools/browser/fixture?redirect=external\n")] {
            std::fs::write(&path, value).unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            assert!(!reader.is_finished(), "Invalid or incomplete port files are never returned as endpoints");
        }
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            tokio_tungstenite::accept_async(stream).await.unwrap()
        });
        std::fs::write(path, format!("{port}\n/devtools/browser/fixture\n")).unwrap();
        assert_eq!(tokio::time::timeout(std::time::Duration::from_secs(3), reader).await.unwrap().unwrap(),
            Some((port, format!("ws://127.0.0.1:{port}/devtools/browser/fixture"))));
        server.await.unwrap();
        home.close().await;
    }

    #[tokio::test]
    async fn devtools_endpoint_does_not_mistake_a_wrong_ipv4_service_for_the_ipv6_browser() {
        use tokio::io::AsyncWriteExt;
        let home = crate::tmp::TempDir::new("devtools-wrong-service");
        let ipv6 = tokio::net::TcpListener::bind("[::1]:0").await.unwrap();
        let port = ipv6.local_addr().unwrap().port();
        let ipv4 = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await.unwrap();
        std::fs::write(home.join("DevToolsActivePort"), format!("{port}\n/devtools/browser/fixture\n")).unwrap();
        let wrong = tokio::spawn(async move {
            let (mut stream, _) = ipv4.accept().await.unwrap();
            stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await.unwrap();
        });
        let browser = tokio::spawn(async move {
            let (stream, _) = ipv6.accept().await.unwrap();
            tokio_tungstenite::accept_async(stream).await.unwrap()
        });
        assert_eq!(tokio::time::timeout(std::time::Duration::from_secs(3), devtools_endpoint(&home)).await.unwrap(),
            Some((port, format!("ws://[::1]:{port}/devtools/browser/fixture"))));
        wrong.await.unwrap();
        browser.await.unwrap();
        home.close().await;
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn team_gecko_cache_does_not_grant_local_or_global_inventory_access() {
        let _guard=crate::ENV.lock().unwrap_or_else(|e|e.into_inner());
        let home=crate::tmp::TempDir::new("team-gecko-inventory");
        let old=std::env::var_os("FURY_HOME");
        unsafe {std::env::set_var("FURY_HOME",&*home)};
        let agent=Agent::new().await.unwrap();
        let id=uuid::Uuid::now_v7().to_string();
        let root=paths::profile_dir(&id);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(".fury-engine"),b"gecko").unwrap();
        std::fs::write(root.join("extensions.json"),serde_json::to_vec(&serde_json::json!({"addons":[{
            "id":"cached@example.test","type":"extension","location":"app-profile","version":"1",
            "defaultLocale":{"name":"Team cache must stay private"}
        }]})).unwrap()).unwrap();
        assert_eq!(crate::ext::gecko::installed(&root).unwrap().len(),1);
        let local=agent.dispatch_public("extensions.list",serde_json::json!({"profile_id":id})).await;
        let global=agent.dispatch_public("extensions.list_all",serde_json::json!({"team":[{"id":id,"name":"Caller supplied"}]})).await;
        agent.store.close_for_tests().await;drop(agent);
        unsafe {match old {Some(value)=>std::env::set_var("FURY_HOME",value),None=>std::env::remove_var("FURY_HOME")}};
        home.close().await;
        assert!(local.is_err_and(|error|error.to_string()=="ck.accessChanged"),"Cached team metadata must require current server authority");
        assert_eq!(global.unwrap(),serde_json::json!([]),"Caller-supplied team ids cannot expose cached native extensions");
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn normal_close_observes_exit_during_the_last_wait() {
        use std::io::BufRead as _;
        use std::process::{Command, Stdio};
        use std::time::Duration;
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("close-last-wait");
        let old_home = std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME", &*home);
        let agent = Agent::new().await.unwrap();
        std::fs::write(home.join("retained-data"), b"UNCHANGED").unwrap();
        let mut observations = Vec::new();
        for waits in [0u64, 1, 49, 50] {
            #[cfg(windows)]
            let mut command = {
                use std::os::windows::process::CommandExt;
                let mut command = Command::new("cmd.exe");
                command
                    .args([
                        "/D",
                        "/Q",
                        "/C",
                        "echo READY & set /p fixture_exit= & exit /b 0",
                    ])
                    .creation_flags(0x08000000);
                command
            };
            #[cfg(unix)]
            let mut command = {
                let mut command = Command::new("sh");
                command.args([
                    "-c",
                    "trap '' HUP; printf 'READY\\n'; read fixture_exit; exit 0",
                ]);
                command
            };
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let release = child.stdin.take().unwrap();
            let mut ready = String::new();
            std::io::BufReader::new(child.stdout.take().unwrap())
                .read_line(&mut ready)
                .unwrap();
            assert_eq!(ready.trim(), "READY");
            #[cfg(windows)]
            let identity = {
                use std::os::windows::io::AsHandle;
                child.as_handle().try_clone_to_owned().unwrap()
            };
            #[cfg(unix)]
            let identity = child.id();
            let profile = format!("close-last-wait-{waits}");
            agent.running.lock().await.insert(
                profile.clone(),
                Running {
                    _cookie_bridge: None,
                    run_id: uuid::Uuid::now_v7().to_string(),
                    headless: true,
                    gecko: false,
                    child,
                    _core_lease: None,
                    proxy_lease_id: None,
                    server: None,
                    profile_key: None,
                    key_generation: None,
                    data_epoch: 0,
                    lock_token: None,
                    heartbeat: None,
                    ws_endpoint: None,
                    gecko_quit_port: None,
                    health: None,
                    task_run: None,
                    tabs: Default::default(),
                    background: false,
                    relay: tokio::spawn(async {}),
                },
            );
            let operation = agent.profile_operation(&profile).await.unwrap();
            tokio::time::pause();
            let started = tokio::time::Instant::now();
            let mut stopped = Box::pin(agent.stop_with_operation(&profile, &operation, None));
            // Tokio rounds sleep deadlines to milliseconds. Let the product
            // poll on its own schedule, then release the child between polls.
            let early = if waits == 0 {
                None
            } else {
                let release_after = Duration::from_millis((waits - 1) * 201 + 5);
                tokio::select! {
                    result = &mut stopped => Some(result),
                    _ = tokio::time::sleep(release_after) => None,
                }
            };
            drop(release);
            // Observe the same OS process without reaping it on behalf of stop.
            // Its stdin also closes on assertion failure, so the fixture exits.
            #[cfg(windows)]
            let independently_exited = {
                use std::os::windows::io::AsRawHandle;
                #[link(name = "kernel32")]
                extern "system" {
                    fn WaitForSingleObject(handle: *mut std::ffi::c_void, milliseconds: u32)
                        -> u32;
                }
                unsafe { WaitForSingleObject(identity.as_raw_handle(), 2000) == 0 }
            };
            #[cfg(unix)]
            let independently_exited = {
                let deadline = std::time::Instant::now() + Duration::from_secs(2);
                loop {
                    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
                    let status = unsafe {
                        libc::waitid(
                            libc::P_PID,
                            identity as libc::id_t,
                            &mut info,
                            libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
                        )
                    };
                    if status != 0 || info.si_signo == libc::SIGCHLD {
                        break status == 0;
                    }
                    if std::time::Instant::now() >= deadline {
                        break false;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            let unexpected_early_exit = early.is_some();
            let result = match early {
                Some(result) => result,
                None => stopped.await,
            }
            .map(|value| (value["stopped"].as_bool(), value["forced"].as_bool()))
            .map_err(|error| error.to_string());
            let elapsed = started.elapsed();
            tokio::time::resume();
            observations.push((
                waits,
                unexpected_early_exit,
                independently_exited,
                elapsed,
                result,
            ));
        }
        let retained = std::fs::read(home.join("retained-data")).unwrap();
        let supervised = agent.running.lock().await.len();
        agent.store.close_for_tests().await;
        drop(agent);
        match old_home {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        };
        let path = home.to_owned();
        home.close().await;
        assert!(
            !path.exists(),
            "The exited fixture and SQLite leave no scratch"
        );
        assert_eq!(retained, b"UNCHANGED");
        assert_eq!(supervised, 0);
        for (waits, early, independently_exited, elapsed, result) in observations {
            assert!(
                !early,
                "The child is held alive until its fixture releases it"
            );
            assert!(
                independently_exited,
                "The OS confirmed exit after {waits} waits"
            );
            assert_eq!(
                result,
                Ok((Some(true), Some(false))),
                "Normal exit after wait {waits} is not a forced close"
            );
            assert!(
                elapsed <= Duration::from_millis(waits * 201 + 2),
                "No additional wait at boundary {waits}: {elapsed:?}"
            );
        }
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn acknowledged_close_with_a_live_process_still_reports_unflushed_failure() {
        use futures_util::{SinkExt,StreamExt};
        use serde_json::{json,Value};
        use tokio_tungstenite::tungstenite::Message;
        let _guard=crate::ENV.lock().unwrap_or_else(|e|e.into_inner());
        let home=crate::tmp::TempDir::new("acknowledged-close-pending");
        let old_home=std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME",&*home);
        let agent=Agent::new().await.unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint=format!("ws://{}/devtools/browser/fixture",listener.local_addr().unwrap());
        let answer=tokio::spawn(async move {
            let (stream,_)=listener.accept().await.unwrap();
            let mut socket=tokio_tungstenite::accept_async(stream).await.unwrap();
            let Some(Ok(Message::Text(text)))=socket.next().await else {panic!("Missing browser-close command")};
            let request:Value=serde_json::from_str(&text).unwrap();
            assert_eq!(request["method"],"Browser.close");
            socket.send(Message::Text(json!({"id":request["id"],"result":{}}).to_string())).await.unwrap();
        });
        #[cfg(windows)]
        let child={
            use std::os::windows::process::CommandExt;
            std::process::Command::new("ping.exe").args(["-n","300","127.0.0.1"])
                .creation_flags(0x08000000).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap()
        };
        #[cfg(unix)]
        let child=std::process::Command::new("sh").args(["-c","trap '' HUP; exec sleep 300"])
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let profile="close-pending-fixture";
        std::fs::write(home.join("retained-data"),b"UNCHANGED").unwrap();
        agent.running.lock().await.insert(profile.into(),Running {
            _cookie_bridge: None,
            run_id:uuid::Uuid::now_v7().to_string(),headless:false,gecko:false,child,
            _core_lease:None,proxy_lease_id:None,server:None,profile_key:None,key_generation:None,data_epoch:0,
            lock_token:None,heartbeat:None,ws_endpoint:Some(endpoint),gecko_quit_port:None,health:None,task_run:None,
            tabs:Default::default(),background:false,relay:tokio::spawn(async {}),
        });
        let start=std::time::Instant::now();
        let result=agent.stop(profile).await;
        answer.await.unwrap();
        assert_eq!(result.unwrap_err().downcast_ref::<Coded>().map(|error|error.code),Some("ck.cleanupFailed"));
        assert!(start.elapsed()>=std::time::Duration::from_secs(10));
        assert!(start.elapsed()<std::time::Duration::from_secs(15));
        assert!(!agent.running.lock().await.contains_key(profile),"Only confirmed process exit leaves supervision");
        assert_eq!(std::fs::read(home.join("retained-data")).unwrap(),b"UNCHANGED");
        agent.store.close_for_tests().await;drop(agent);
        match old_home {Some(value)=>std::env::set_var("FURY_HOME",value),None=>std::env::remove_var("FURY_HOME")};
        let path=home.to_owned();home.close().await;assert!(!path.exists());
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn launch_rejects_non_boolean_headless_before_resolving_a_profile() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("launch-mode");
        let old_home = std::env::var_os("FURY_HOME");
        unsafe { std::env::set_var("FURY_HOME", &*home) };
        let agent = super::Agent::new().await.unwrap();
        let result = agent.dispatch_public("profile.launch", serde_json::json!({
            "id": "missing", "headless": "true"
        })).await;
        agent.store.close_for_tests().await;
        drop(agent);
        unsafe {
            match old_home {
                Some(value) => std::env::set_var("FURY_HOME", value),
                None => std::env::remove_var("FURY_HOME"),
            }
        }
        let error = format!("{:#}", result.expect_err("headless must be a boolean"));
        assert!(error.contains("headless must be a boolean"), "{error}");
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn proxy_pool_ipc_round_trips_assignments_and_requires_recovery_confirmation() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("proxy-pool-ipc");
        let old_home = std::env::var_os("FURY_HOME");
        unsafe { std::env::set_var("FURY_HOME", &*home) };
        let agent = super::Agent::new().await.expect("an agent in a scratch home");
        let proxy_id = agent.store.upsert_proxy(&crate::store::Proxy {
            id: String::new(), name: "sample endpoint".into(), kind: "http".into(),
            host: "proxy.example".into(), port: 8080, username: Some("private-user".into()),
            password: Some("private-password".into()), last_country: None, last_ip: None,
            last_timezone: None, last_location: None, rotate_url: None, checker_url: None,
        }).await.unwrap();
        let saved = agent.dispatch_public("proxyPools.save", serde_json::json!({
            "name": "Sample pool",
            "members": [{ "proxy_id": proxy_id, "resource_kind": "fixed" }]
        })).await.unwrap();
        let pool_id = saved["id"].as_str().unwrap().to_owned();
        let listed = agent.dispatch_public("proxyPools.list", serde_json::json!({})).await.unwrap();
        assert_eq!(listed[0]["name"], "Sample pool");
        let safe_json = listed.to_string();
        assert!(!safe_json.contains("private-user") && !safe_json.contains("private-password"));

        let project_id = agent.store.default_project().await.unwrap();
        let persona_id = crate::personas::all().into_iter().next().unwrap().id;
        let saved_profile = agent.dispatch_public("profiles.upsert", serde_json::json!({
            "id": "", "project_id": project_id, "name": "Pool profile", "notes": "",
            "status": "", "tags": [], "blocklists": [], "persona_id": persona_id,
            "fp_seed": 0, "proxy_id": null, "proxy_pool_id": pool_id,
            "timezone": null, "languages": null, "overrides": {}, "start_urls": [],
            "allow_no_proxy": false
        })).await.unwrap();
        let profile_id = saved_profile["id"].as_str().unwrap().to_owned();
        let profiles = agent.dispatch_public("profiles.list", serde_json::json!({})).await.unwrap();
        assert_eq!(profiles[0]["proxy_pool_id"], pool_id);
        assert_eq!(profiles[0]["proxy_pool_name"], "Sample pool");
        let mut old_client_update = profiles[0].clone();
        old_client_update.as_object_mut().unwrap().remove("proxy_pool_id");
        old_client_update["name"] = serde_json::json!("Pool profile renamed");
        agent.dispatch_public("profiles.upsert", old_client_update).await.unwrap();
        let profiles = agent.dispatch_public("profiles.list", serde_json::json!({})).await.unwrap();
        assert_eq!(profiles[0]["proxy_pool_id"], pool_id, "an older client edit erased the pool assignment");
        assert_eq!(profiles[0]["name"], "Pool profile renamed");

        let bound_error = agent.dispatch_public("proxyPools.delete", serde_json::json!({"id": pool_id})).await.unwrap_err();
        assert_eq!(bound_error.downcast_ref::<super::Coded>().map(|error| error.code), Some("pool.profileBound"));
        let lease = agent.store.lease_proxy_for_profile(&pool_id, &profile_id).await.unwrap().unwrap();
        assert!(agent.store.activate_proxy_lease(&lease.id, 1234).await.unwrap());
        assert!(agent.store.mark_proxy_lease_for_recovery(&lease.id, None).await.unwrap());
        let recovery_error = agent.dispatch_public("proxyPools.recoverLease", serde_json::json!({ "id": lease.id, "confirm_closed": false })).await.unwrap_err();
        assert_eq!(recovery_error.downcast_ref::<super::Coded>().map(|error| error.code), Some("pool.confirmCloseRequired"));
        let recovered = agent.dispatch_public("proxyPools.recoverLease", serde_json::json!({ "id": lease.id, "confirm_closed": true })).await.unwrap();
        assert_eq!(recovered["released"], true);

        agent.store.close_for_tests().await;
        drop(agent);
        match old_home {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        }
        let path = home.to_owned();
        home.close().await;
        assert!(!path.exists(), "Pool IPC scratch is reclaimed after closing SQLite");
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn stopping_a_closed_local_profile_releases_its_pool_endpoint() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("proxy-pool-stop");
        let old_home = std::env::var_os("FURY_HOME");
        unsafe { std::env::set_var("FURY_HOME", &*home) };
        let agent = super::Agent::new().await.expect("an agent in a scratch home");
        let proxy_id = agent.store.upsert_proxy(&crate::store::Proxy {
            id: String::new(), name: "stop endpoint".into(), kind: "http".into(),
            host: "proxy.example".into(), port: 8080, username: None, password: None,
            last_country: None, last_ip: None, last_timezone: None, last_location: None,
            rotate_url: None, checker_url: None,
        }).await.unwrap();
        let pool_id = agent.store.save_proxy_pool(None, "stop pool", &[crate::store::ProxyPoolMemberInput {
            proxy_id, resource_kind: "fixed".into(),
        }]).await.unwrap();
        let profile_id = "stop-profile";
        let project = agent.store.default_project().await.unwrap();
        let profile = crate::store::Profile {
            id: profile_id.into(), project_id: Some(project), project_name: None, name: "stop".into(),
            notes: String::new(), tags: Vec::new(), status: String::new(), blocklists: Vec::new(),
            inline_lists: Vec::new(), persona_id: crate::personas::all().into_iter().next().unwrap().id,
            fp_seed: 1, allow_no_proxy: false, proxy: None, proxy_id: None,
            proxy_pool_id: Some(pool_id.clone()), proxy_pool_name: None, timezone: None, languages: None,
            overrides: Default::default(), start_urls: Vec::new(), last_opened_at: None,
        };
        agent.store.upsert_profile(&profile).await.unwrap();
        let lease = agent.store.lease_proxy_for_profile(&pool_id, profile_id).await.unwrap().unwrap();
        assert!(agent.store.activate_proxy_lease(&lease.id, std::process::id()).await.unwrap());

        let mut command = if cfg!(windows) {
            let mut cmd = std::process::Command::new("cmd.exe");
            cmd.args(["/C", "exit"]);
            cmd
        } else {
            let mut cmd = std::process::Command::new("sh");
            cmd.args(["-c", "exit 0"]);
            cmd
        };
        let mut child = command.spawn().unwrap();
        child.wait().unwrap();
        agent.running.lock().await.insert(profile_id.into(), super::Running {
            run_id: "test-run".into(), headless: false, gecko: false,
            child, proxy_lease_id: Some(lease.id.clone()), server: None, profile_key: None,
            key_generation: None, data_epoch: 0, lock_token: None, heartbeat: None,
            _cookie_bridge: None, _core_lease: None, ws_endpoint: None, gecko_quit_port: None, health: None, task_run: None, tabs: Default::default(), background: false, relay: tokio::spawn(async {}),
        });
        let stopped = agent.stop(profile_id).await.unwrap();
        assert_eq!(stopped["stopped"], true);
        assert!(agent.store.lease_proxy_for_profile(&pool_id, profile_id).await.unwrap().is_some());
        agent.store.close_for_tests().await;
        drop(agent);
        match old_home {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        }
        let path = home.to_owned();
        home.close().await;
        assert!(!path.exists(), "Stopped-profile scratch is reclaimed after closing SQLite");
    }


    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn a_failed_pool_profile_start_releases_its_reservation_before_returning() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("proxy-pool-failed-start");
        let old_home = std::env::var_os("FURY_HOME");
        unsafe { std::env::set_var("FURY_HOME", &*home) };
        let previous_core = std::env::var_os("FURY_CORE");
        unsafe { std::env::set_var("FURY_CORE", home.join("missing-core.exe")) };
        let agent = super::Agent::new().await.expect("an agent in a scratch home");
        let proxy_id = agent.store.upsert_proxy(&crate::store::Proxy {
            id: String::new(), name: "failed start endpoint".into(), kind: "http".into(),
            host: "proxy.example".into(), port: 8080, username: None, password: None,
            last_country: None, last_ip: None, last_timezone: None, last_location: None,
            rotate_url: None, checker_url: None,
        }).await.unwrap();
        let pool_id = agent.store.save_proxy_pool(None, "failed start pool", &[crate::store::ProxyPoolMemberInput {
            proxy_id, resource_kind: "fixed".into(),
        }]).await.unwrap();
        let project = agent.store.default_project().await.unwrap();
        let profile = crate::store::Profile {
            id: String::new(), project_id: Some(project), project_name: None, name: "failed start".into(),
            notes: String::new(), tags: Vec::new(), status: String::new(), blocklists: Vec::new(),
            inline_lists: Vec::new(), persona_id: crate::personas::all().into_iter().next().unwrap().id,
            fp_seed: 1, allow_no_proxy: false, proxy: None, proxy_id: None,
            proxy_pool_id: Some(pool_id.clone()), proxy_pool_name: None, timezone: None, languages: None,
            overrides: Default::default(), start_urls: Vec::new(), last_opened_at: None,
        };
        let profile_id = agent.store.upsert_profile(&profile).await.unwrap();
        let start = agent.launch(&profile_id, LaunchRequest::default()).await;
        assert!(start.is_err(), "a missing browser core must stop this test launch");
        let lease = agent.store.lease_proxy_for_profile(&pool_id, &profile_id).await.unwrap();
        assert!(lease.is_some(), "the failed launch returned before freeing its reservation");
        agent.store.close_for_tests().await;
        drop(agent);
        unsafe {
            match old_home {
                Some(value) => std::env::set_var("FURY_HOME", value),
                None => std::env::remove_var("FURY_HOME"),
            }
            match previous_core {
                Some(value) => std::env::set_var("FURY_CORE", value),
                None => std::env::remove_var("FURY_CORE"),
            }
        }
        let path = home.to_owned();
        home.close().await;
        assert!(!path.exists(), "Failed-launch scratch is reclaimed after closing SQLite");
    }

    #[test]
    fn a_launch_with_an_ipv4_exit_gives_webrtc_its_address_and_a_fresh_name() {
        let base = serde_json::json!({ "webrtc": { "ipHandlingPolicy": "disable_non_proxied_udp" } });

        let mut a = base.clone();
        add_webrtc_exit(&mut a, Some("203.0.113.7"));
        assert_eq!(a["webrtc"]["publicIp"], "203.0.113.7");
        let name = a["webrtc"]["hostName"].as_str().unwrap().to_string();
        let uuid = name.strip_suffix(".local").expect("an mDNS name ends in .local");
        assert_eq!(uuid::Uuid::parse_str(uuid).unwrap().get_version_num(), 4, "{name}");
        assert_eq!(uuid, uuid.to_lowercase(), "Chrome writes it in lower case");
        assert_eq!(a["webrtc"]["ipHandlingPolicy"], "disable_non_proxied_udp", "the policy stays");

        let mut b = base.clone();
        add_webrtc_exit(&mut b, Some("203.0.113.7"));
        assert_ne!(b["webrtc"]["hostName"], a["webrtc"]["hostName"], "a new name per launch");

        // No answer, or an IPv6 exit: nothing is added, and the profile gathers
        // no candidates as before.
        for exit in [None, Some("2001:db8::1"), Some("not an address")] {
            let mut c = base.clone();
            add_webrtc_exit(&mut c, exit);
            assert_eq!(c, base, "{exit:?}");
        }
    }

    #[test]
    fn a_coordinate_is_taken_or_refused_but_never_repaired() {
        assert_eq!(parse_location("60.1695,24.9354"), Some((60.1695, 24.9354)));
        // ipinfo sends it with no space; other checkers pad it. Both are the
        // same place and both must parse, because a profile that silently
        // reports the host machine's position because of a space is exactly the
        // failure this whole field exists to prevent.
        assert_eq!(parse_location("  -33.87, 151.21 "), Some((-33.87, 151.21)));
        assert_eq!(parse_location("0,0"), Some((0.0, 0.0)));

        // Refused rather than clamped or reordered. A checker that answers with
        // a longitude where the latitude goes is a checker we do not understand,
        // and using half of what it said is how a profile ends up somewhere its
        // address is not.
        assert_eq!(parse_location("900,10"), None);
        assert_eq!(parse_location("24.9354,60.1695,7"), None);
        assert_eq!(parse_location("60.1695"), None);
        assert_eq!(parse_location("Helsinki"), None);
        assert_eq!(parse_location(""), None);
    }

    #[test]
    fn start_urls_open_on_every_launch_and_the_start_page_once() {
        let tmp = crate::tmp::TempDir::new("start-urls");

        // First launch: what the profile asks for.
        assert_eq!(
            start_urls_for(&tmp, &["https://shop.example/".to_string()], "http://fury.invalid/t/", false),
            vec!["https://shop.example/".to_string()]
        );
        // First launch with nothing configured: the page that proves the
        // disguise and the exit are working.
        assert_eq!(start_urls_for(&tmp, &[], "http://fury.invalid/t/", false), vec!["http://fury.invalid/t/".to_string()]);

        // Once the browser has been here: the pages the profile is set to open
        // still open, the start page does not.
        std::fs::create_dir_all(tmp.join("Default").join("Sessions")).unwrap();
        assert_eq!(
            start_urls_for(&tmp, &["https://shop.example/".to_string()], "http://fury.invalid/t/", false),
            vec!["https://shop.example/".to_string()]
        );
        assert!(start_urls_for(&tmp, &[], "http://fury.invalid/t/", false).is_empty());
    }

    #[test]
    fn startup_page_uses_each_engines_native_session_markers() {
        for (gecko, marker, directory) in [
            (true, "sessionstore.jsonlz4", false),
            (true, "sessionstore-backups", true),
            (false, "Default/Sessions", true),
            (false, "Default/Sessions_Encrypted", true),
        ] {
            let root = crate::tmp::TempDir::new("native-session");
            assert_eq!(start_urls_for(&root, &[], "http://fury.invalid/first/", gecko), ["http://fury.invalid/first/"]);
            if directory {
                std::fs::create_dir_all(root.join(marker)).unwrap();
            } else {
                std::fs::write(root.join(marker), b"owned native session marker").unwrap();
            }
            assert!(start_urls_for(&root, &[], "http://fury.invalid/new-token/", gecko).is_empty());
            assert_eq!(start_urls_for(&root, &["https://shop.example/".into()], "http://fury.invalid/new-token/", gecko), ["https://shop.example/"]);
            assert_eq!(start_urls_for(&root, &[], "http://fury.invalid/other-engine/", !gecko), ["http://fury.invalid/other-engine/"]);
        }
    }

    #[test]
    fn a_missing_parameter_is_named() {
        let err = str_param(&serde_json::json!({}), "project_id").unwrap_err();
        assert!(err.to_string().contains("project_id"));
    }

    #[test]
    fn responses_omit_the_half_that_did_not_happen() {
        // The shell distinguishes success from failure by which key is present,
        // so serialising both would make every error look like a success.
        let ok = Response { id: 1, ok: Some(serde_json::json!({})), err: None, code: None };
        let text = serde_json::to_string(&ok).unwrap();
        assert!(text.contains("\"ok\""));
        assert!(!text.contains("\"err\""));

        let bad = Response { id: 2, ok: None, err: Some("no".into()), code: None };
        let text = serde_json::to_string(&bad).unwrap();
        assert!(text.contains("\"err\""));
        assert!(!text.contains("\"ok\""));
        // An uncoded failure carries no code at all, rather than a null the
        // shell would have to tell from an absent one.
        assert!(!text.contains("\"code\""));
    }

    /// The shell translates on `code` and falls back to `err`. A refusal that
    /// dropped its code on the way out would be an English sentence in a
    /// Russian window — which is exactly what the no-proxy refusal was.
    #[test]
    fn a_coded_refusal_carries_its_name_to_the_shell() {
        let e: anyhow::Error = Coded {
            code: "err.noProxy",
            message: "this profile has no proxy".into(),
        }
        .into();
        let r = Response {
            id: 3,
            ok: None,
            err: Some(e.to_string()),
            code: e.downcast_ref::<Coded>().map(|c| c.code),
        };
        let text = serde_json::to_string(&r).unwrap();
        assert!(text.contains("err.noProxy"), "{text}");
        assert!(text.contains("this profile has no proxy"), "{text}");
    }

    /// The same, for a profile a bulk action could not take: warming one with
    /// no proxy showed the English sentence beside the translated banner.
    #[test]
    fn a_bulk_refusal_keeps_its_code() {
        let e: anyhow::Error = Coded {
            code: "err.noProxy",
            message: "this profile has no proxy".into(),
        }
        .into();
        let r = refusal("p1", &e);
        assert_eq!(r["code"], "err.noProxy");
        assert_eq!(r["reason"], "this profile has no proxy");
        assert!(refusal("p1", &anyhow::anyhow!("plain"))["code"].is_null());
    }
}

#[cfg(test)]
mod blocklist_name_tests {
    /// The name is joined onto a path, so it is checked rather than trusted.
    /// Sanitising would be worse than refusing: it invents a file name the
    /// caller did not ask for and then writes to it.
    #[test]
    fn a_name_that_could_climb_out_of_the_directory_is_refused() {
        for bad in ["../secrets", "a/b", "..", "", "with space", "quote\"", "a".repeat(65).as_str()] {
            assert!(super::blocklist_path(bad).is_err(), "accepted {bad:?}");
        }
        for good in ["easylist", "my_list", "ads-2026", "A1"] {
            let p = super::blocklist_path(good).expect(good);
            assert_eq!(p.extension().unwrap(), "txt");
            assert!(p.parent().unwrap().ends_with("blocklists"), "{p:?}");
        }
    }

    /// Deleting a list must not make the profiles that named it unlaunchable.
    #[test]
    fn a_name_that_no_longer_exists_is_skipped_rather_than_fatal() {
        let list = super::load_blocklists(&[
            "definitely-not-there".to_string(),
            "../../etc/hosts".to_string(),
        ]);
        assert!(list.is_empty());
    }
}

#[cfg(test)]
mod exit_check_tests {
    /// The exit check must not work when the proxy does not.
    ///
    /// It asks a third party where the traffic comes out, and the only thing
    /// that makes that acceptable is that the question travels through the
    /// proxy: the third party sees the exit's address, never the operator's.
    /// The way that stops being true is a client built without the proxy — a
    /// one-line mistake that leaves every check working, faster, and reporting
    /// the host machine's own country as if it were the exit's.
    ///
    /// So the test is the negative one. A dead proxy must produce a failure; a
    /// check that succeeds through a port with nothing behind it went direct.
    /// The shell quitting with a profile open must not take the profile's
    /// agent with it: the agent waits for the browser, a shell or launch that
    /// comes back cancels the wait, and once the browser is gone it is idle.
    /// A long-lived child stands in for the browser; the reaper's exit is not
    /// run here. Explicitly finish and wait for that child rather than assuming
    /// a fixed delay means the OS has scheduled and reaped it.
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn quitting_the_shell_waits_for_open_profiles() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("quit-test");
        let old_home = std::env::var_os("FURY_HOME");
        // SAFETY: the mutex above is what makes this single-threaded.
        unsafe { std::env::set_var("FURY_HOME", &*home) };
        let agent = super::Agent::new().await.expect("an agent in a scratch home");
        let mut sleeper = if cfg!(windows) {
            let mut cmd = std::process::Command::new("ping.exe");
            cmd.args(["-n", "60", "127.0.0.1"]);
            cmd
        } else {
            let mut cmd = std::process::Command::new("sleep");
            cmd.arg("60");
            cmd
        };
        #[cfg(windows)] {
            use std::os::windows::process::CommandExt;
            sleeper.creation_flags(0x08000000);
        }
        let child = sleeper.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        agent.running.lock().await.insert(
            "p1".into(),
            super::Running {
                run_id: "test-run".into(), headless: false, gecko: false,
                child,
                _core_lease: None,
                proxy_lease_id: None,
                server: None,
                profile_key: None,
                key_generation: None,
                data_epoch: 0,
                lock_token: None,
                heartbeat: None,
                ws_endpoint: None,
                gecko_quit_port: None,
                health: None,
                task_run: None,
                tabs: Default::default(),
                background: false,
                _cookie_bridge: None, relay: tokio::spawn(async {}),
            },
        );
        let flag = || agent.exit_when_idle.load(std::sync::atomic::Ordering::SeqCst);

        let r = agent.dispatch_public("agent.shutdown", serde_json::json!({ "when_idle": true })).await.unwrap();
        assert_eq!(r["stopping"], false, "{r}");
        assert!(flag(), "an open profile should make the agent wait, not go");
        assert!(!agent.idle().await);

        agent.dispatch_public("status", serde_json::json!({})).await.unwrap();
        assert!(!flag(), "the shell coming back must cancel the wait");

        agent.dispatch_public("agent.shutdown", serde_json::json!({ "when_idle": true })).await.unwrap();
        {
            let mut running = agent.running.lock().await;
            let child = &mut running.get_mut("p1").unwrap().child;
            child.kill().expect("finish the owned browser fixture");
            child.wait().expect("observe the browser fixture's actual exit");
        }
        assert!(flag());
        assert!(agent.idle().await, "the browser is gone; the reaper may let the agent go");
        agent.store.close_for_tests().await;
        drop(agent);
        match old_home {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        }
        let path = home.to_owned();
        home.close().await;
        assert!(!path.exists(), "Shell-quit scratch is reclaimed after closing SQLite");
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn an_idle_shell_exit_is_cancellable_by_a_returning_client() {
        let _guard=crate::ENV.lock().unwrap_or_else(|e|e.into_inner());
        let home=crate::tmp::TempDir::new("idle-shell-reopen");
        let old=std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME",&*home);
        let agent=super::Agent::new().await.unwrap();
        let answer=agent.dispatch_public("agent.shutdown",serde_json::json!({"when_idle":true})).await.unwrap();
        assert_eq!(answer["stopping"],true);
        assert!(agent.exit_when_idle.load(std::sync::atomic::Ordering::SeqCst));
        agent.dispatch_public("status",serde_json::json!({})).await.unwrap();
        assert!(!agent.exit_when_idle.load(std::sync::atomic::Ordering::SeqCst));
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert!(agent.dispatch_public("status",serde_json::json!({})).await.is_ok());
        agent.store.close_for_tests().await;
        match old {Some(value)=>std::env::set_var("FURY_HOME",value),None=>std::env::remove_var("FURY_HOME")};
    }

    /// 8 GB is where a new Windows profile on a 16 GB machine starts. The other
    /// half is the one that matters more: a profile that already exists keeps the
    /// machine it has, because a warmed account must not change under its owner.
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn only_a_new_windows_profile_starts_on_8_gb() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("memory-test");
        let old_home = std::env::var_os("FURY_HOME");
        // SAFETY: the mutex above is what makes this single-threaded.
        unsafe { std::env::set_var("FURY_HOME", &*home) };
        let agent = super::Agent::new().await.expect("an agent in a scratch home");
        let of = |os: &str| -> &'static str {
            let found = crate::personas::all().into_iter().find(|p| p.os.name == os && p.memory_gb == 16);
            Box::leak(found.expect("a machine on 16 GB").id.into_boxed_str())
        };
        let (windows, mac) = (of("Windows"), of("macOS"));
        let row = |id: &str, name: &str, persona: &str, overrides: serde_json::Value| {
            serde_json::json!({
                "id": id, "project_id": null, "name": name, "notes": "", "tags": [], "status": "",
                "persona_id": persona, "fp_seed": 0, "proxy": null, "proxy_id": null,
                "timezone": null, "languages": null, "overrides": overrides,
                "start_urls": [], "allow_no_proxy": false, "last_opened_at": null,
            })
        };
        let make = |name: &'static str, persona: &'static str, overrides: serde_json::Value| {
            let body = row("", name, persona, overrides);
            let agent = &agent;
            async move {
                agent.dispatch_public("profiles.upsert", body).await.unwrap()["id"].as_str().unwrap().to_string()
            }
        };
        let memory = |id: String| {
            let agent = &agent;
            async move {
                let all = agent.dispatch_public("profiles.list", serde_json::json!({})).await.unwrap();
                let found = all.as_array().unwrap().iter().find(|p| p["id"] == id.as_str()).cloned();
                found.unwrap()["overrides"]["memory_gb"].as_u64()
            }
        };

        let fresh = make("new", windows, serde_json::json!({})).await;
        assert_eq!(memory(fresh.clone()).await, Some(8));
        let chosen = make("chosen", windows, serde_json::json!({ "memory_gb": 16 })).await;
        assert_eq!(memory(chosen).await, Some(16), "a value somebody picked stays");
        let mac = make("mac", mac, serde_json::json!({})).await;
        assert_eq!(memory(mac).await, None, "macOS is left alone");

        // What every profile made before this looks like: no override at all.
        let row_old = row(&fresh, "old", windows, serde_json::json!({}));
        agent.dispatch_public("profiles.upsert", row_old.clone()).await.unwrap();
        assert_eq!(memory(fresh.clone()).await, None, "an edit must not hand it a new machine");
        agent.dispatch_public("profiles.upsert", row_old).await.unwrap();
        assert_eq!(memory(fresh.clone()).await, None);

        let copies = agent
            .dispatch_public("profiles.clone", serde_json::json!({ "id": fresh, "count": 1 }))
            .await
            .unwrap();
        let copy = copies["created"][0].as_str().unwrap().to_string();
        assert_eq!(memory(copy).await, Some(8), "a copy is a new machine");
        assert_eq!(memory(fresh).await, None, "and its source does not move");

        let many = agent
            .dispatch_public(
                "profiles.createMany",
                serde_json::json!({ "count": 2, "name_pattern": "m {n}", "template": row("", "m", windows, serde_json::json!({})) }),
            )
            .await
            .unwrap();
        for id in many["created"].as_array().unwrap() {
            assert_eq!(memory(id.as_str().unwrap().to_string()).await, Some(8));
        }

        let preview = |is_new: bool| {
            let agent = &agent;
            async move {
                let spec = serde_json::json!({ "persona_id": windows, "fp_seed": 1, "is_new": is_new, "overrides": {} });
                agent.dispatch_public("profile.preview", spec).await.unwrap()["base"]["memory_gb"].as_u64()
            }
        };
        assert_eq!(preview(true).await, Some(8), "the dialog says what saving will store");
        assert_eq!(preview(false).await, Some(16));
        agent.store.close_for_tests().await;
        drop(agent);
        match old_home {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        }
        let path = home.to_owned();
        home.close().await;
        assert!(!path.exists(), "Memory-policy scratch is reclaimed after closing SQLite");
    }

    #[tokio::test]
    async fn a_dead_proxy_means_no_answer_rather_than_a_direct_one() {
        // Port 9 discards. Nothing is listening for SOCKS5 there.
        let err = super::Agent::resolve_exit(Some(crate::parse_upstream("socks5://127.0.0.1:9").unwrap()), None)
            .await
            .expect_err("the exit check answered through a proxy that does not exist");
        let msg = err.to_string();
        assert!(
            msg.contains("error")
                || msg.contains("connect")
                || msg.contains("refused")
                || msg.contains("timed out"),
            "failed for an unclear reason: {msg}"
        );
    }
}

#[cfg(test)]
mod double_launch_tests {
    /// A second launch of a profile whose first launch has not finished is
    /// refused, not run beside it.
    ///
    /// "Already open" was checked at the start of a launch and the profile
    /// entered the open set only once its browser had spawned, seconds later:
    /// the exit check, a bundle pull and the clone all lie between. Two
    /// launches in that window both passed, and started two browsers on one
    /// user-data-dir -- how a cookie jar is corrupted -- each re-making the
    /// profile's Dock copy under it (a tester found two in one folder,
    /// 20.11.2026). Here the first launch hangs in its exit check, on a proxy
    /// that accepts and never answers, and the second is asked meanwhile.
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn a_launch_in_flight_refuses_a_second_one() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("double-launch");
        let previous_home = std::env::var_os("FURY_HOME");
        let previous_core = std::env::var_os("FURY_CORE");
        #[cfg(target_os = "linux")]
        let core = {
            use std::os::unix::fs::PermissionsExt;
            let core = home.join("chrome");
            std::fs::write(&core, format!(
                "#!/bin/sh\nprintf 'Fury {}\\n'\n", crate::CHROME_FULL_VERSION
            )).unwrap();
            std::fs::set_permissions(&core, std::fs::Permissions::from_mode(0o700)).unwrap();
            core
        };
        #[cfg(not(target_os = "linux"))]
        let core = std::env::current_exe().unwrap();
        // SAFETY: the mutex above is what makes this single-threaded.
        unsafe {
            std::env::set_var("FURY_HOME", &*home);
            // Linux verifies the version before checking the proxy. The
            // test runner itself has no Chromium version, so use a bounded
            // version fixture; the actual browser launch is never reached.
            std::env::set_var("FURY_CORE", core);
        }
        let agent = super::Agent::new().await.expect("an agent in a scratch home");

        // A proxy that takes the connection and says nothing.
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = silent.local_addr().unwrap().port();
        let hold = tokio::spawn(async move {
            let mut kept = Vec::new();
            while let Ok((s, _)) = silent.accept().await {
                kept.push(s);
            }
        });
        let persona = crate::personas::all().into_iter().next().expect("a persona").id;
        let profile: super::Profile = serde_json::from_value(serde_json::json!({
            "id": "p-double", "project_id": null, "name": "double", "notes": "", "tags": [],
            "persona_id": persona, "fp_seed": 1, "proxy_id": "px",
            "proxy": {
                "id": "px", "name": "px", "kind": "socks5", "host": "127.0.0.1", "port": port,
                "username": null, "password": null, "last_country": null, "last_ip": null,
                "last_timezone": null, "last_location": null, "rotate_url": null, "checker_url": null
            },
            "timezone": null, "languages": null, "start_urls": [], "last_opened_at": null
        }))
        .unwrap();
        agent.store.upsert_proxy(profile.proxy.as_ref().unwrap()).await.unwrap();
        agent.store.upsert_profile(&profile).await.unwrap();
        let launch = || agent.launch("p-double", super::LaunchRequest::default());

        // Boxed, so that dropping it below drops the launch and not a pin.
        let mut first = Box::pin(launch());
        // Far enough in to be waiting on the proxy.
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(500), &mut first).await.is_err(),
            "the first launch should still be waiting on the silent proxy"
        );
        let second = tokio::time::timeout(std::time::Duration::from_secs(2), launch())
            .await
            .expect("the second launch must answer at once, not wait on the proxy too");
        let error = second.expect_err("a second launch of a profile being opened");
        assert_eq!(error.downcast_ref::<super::Coded>().unwrap().code, "profile.operationBusy");
        for method in ["profile.stop", "profiles.identity", "profiles.trim", "profile.pack", "profile.cookies.export", "agent.shutdown"] {
            let error = agent.dispatch_public(method, serde_json::json!({"id":"p-double"})).await.unwrap_err();
            assert_eq!(error.downcast_ref::<super::Coded>().unwrap().code, "profile.operationBusy", "Concurrent {method}");
        }
        for method in ["profiles.upsert", "profiles.clone", "profiles.move", "profiles.delete", "profiles.restore", "profiles.purge",
            "import.profile", "profile.unpack", "profile.uploadTo", "projects.import", "projects.export", "core.switchProfile"] {
            let params = match method {
                "profiles.upsert" => serde_json::to_value(&profile).unwrap(),
                "profiles.move" => serde_json::json!({"ids":["p-double","p-double"],"project_id":null}),
                "import.profile" => serde_json::json!({"profile_id":"p-double","path":"not-read"}),
                _ => serde_json::json!({"id":"p-double"}),
            };
            let result = tokio::time::timeout(std::time::Duration::from_millis(200), agent.dispatch_public(method, params)).await
                .unwrap_or_else(|_| panic!("{method} waited on another data operation"));
            assert_eq!(result.unwrap_err().downcast_ref::<super::Coded>().unwrap().code, "profile.operationBusy", "Concurrent {method}");
        }

        // A launch that goes away -- here dropped, in life failed -- frees the
        // profile: the next one gets as far as the proxy again.
        drop(first);
        let third = tokio::time::timeout(std::time::Duration::from_millis(500), launch()).await;
        assert!(
            third.is_err(),
            "after the first launch is gone, a new one must be let through: {:?}",
            third.map(|r| r.map_err(|e| format!("{e:#}")))
        );

        hold.abort();
        agent.store.close_for_tests().await;
        // SAFETY: as above.
        for (name, previous) in [("FURY_HOME", previous_home), ("FURY_CORE", previous_core)] {
            match previous {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }
}
