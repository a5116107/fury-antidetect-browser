// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Updates belong to this build's publisher, never an implicit upstream.
//! An unconfigured local build makes no update request. A configured build
//! uses one pinned HTTPS feed/key and Tauri's signed-version verification.
//! Verification precedes Agent shutdown; no unsigned installer fallback.

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri_plugin_updater::UpdaterExt;

#[derive(Serialize)]
pub struct UpdateCheck {
    pub current: &'static str,
    pub latest: Option<String>,
    pub notes: Option<String>,
    /// `unconfigured | unchecked | current | available | unreachable`
    pub status: &'static str,
}

fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn secure_url(url: &tauri::Url) -> bool {
    url.scheme() == "https" && url.host_str().is_some()
        && url.username().is_empty() && url.password().is_none()
        && url.fragment().is_none()
}

/// Only build-embedded configuration establishes the publisher's authority.
/// Keep the two empty values useful for source builds, but fail closed on
/// partially configured channels and all transport/signature downgrades.
fn channel_config(raw: Option<&serde_json::Value>) -> Result<Option<tauri_plugin_updater::Config>, crate::commands::ApiErr> {
    let Some(raw) = raw else { return Ok(None); };
    let invalid = || coded("update.channelInvalid", "The signed update channel is not configured securely.");
    let config: tauri_plugin_updater::Config = serde_json::from_value(raw.clone()).map_err(|_| invalid())?;
    if config.pubkey.trim().is_empty() && config.endpoints.is_empty() {
        return Ok(None);
    }
    if config.pubkey.trim().is_empty() || config.endpoints.is_empty()
        || config.endpoints.iter().any(|url| !secure_url(url) || url.query().is_some())
        || config.dangerous_insecure_transport_protocol || config.dangerous_accept_invalid_certs
        || config.dangerous_accept_invalid_hostnames || config.allow_downgrades
        || !config.require_signed_version
    {
        return Err(invalid());
    }
    Ok(Some(config))
}

fn updater(app: &tauri::AppHandle) -> Result<Option<tauri_plugin_updater::Updater>, crate::commands::ApiErr> {
    if channel_config(app.config().plugins.0.get("updater"))?.is_none() {
        return Ok(None);
    }
    app.updater_builder().timeout(std::time::Duration::from_secs(30))
        .configure_client(|client| client.https_only(true)).build()
        .map(Some).map_err(|_| coded("update.channelInvalid", "The signed update channel is not configured securely."))
}

#[tauri::command]
pub async fn check_update(app: tauri::AppHandle, network: Option<bool>) -> Result<UpdateCheck, crate::commands::ApiErr> {
    let observation = |status, latest, notes| UpdateCheck { current: current(), latest, notes, status };
    let Some(updater) = updater(&app)? else { return Ok(observation("unconfigured", None, None)); };
    // About may inspect readiness even when the operator disabled all checks.
    if network == Some(false) { return Ok(observation("unchecked", None, None)); }
    match updater.check().await {
        Ok(Some(update)) if secure_url(&update.download_url) => Ok(observation("available", Some(update.version),
            update.body.map(|notes| notes.chars().take(16_384).collect()))),
        Ok(None) => Ok(observation("current", None, None)),
        _ => Ok(observation("unreachable", None, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn fixture() -> Value {
        serde_json::from_str(include_str!("update-test-fixture.json")).unwrap()
    }

    fn owner_config() -> Value {
        json!({"pubkey":fixture()["public_key"],"endpoints":["https://updates.example.invalid/latest.json"],"requireSignedVersion":true})
    }

    fn offline_updater(raw: &Value) -> tauri_plugin_updater::Updater {
        assert!(channel_config(Some(raw)).unwrap().is_some());
        let mut context=tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().plugins.0.insert("updater".into(),raw.clone());
        let app=tauri::test::mock_builder().plugin(tauri_plugin_updater::Builder::new().build()).build(context).unwrap();
        app.updater_builder()
            .target("regression").executable_path("fury-update-regression")
            .configure_client(|_| panic!("Offline signature regression must make no request"))
            .build().unwrap()
    }

    fn release() -> Value {
        let fixture=fixture();
        json!({"version":fixture["version"],"platforms":{"regression":{"url":"https://updates.example.invalid/fixture.txt","signature":fixture["signature"]}}})
    }

    #[test]
    fn local_builds_have_no_implicit_release_owner() {
        let config: Value=serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let raw=&config["plugins"]["updater"];
        assert!(raw["endpoints"].as_array().unwrap().is_empty(),"Local custom builds must not fetch another publisher's releases");
        assert_eq!(raw["pubkey"],"","Local custom builds must not trust another publisher's signing key");
        assert!(channel_config(Some(raw)).unwrap().is_none());
        assert!(channel_config(None).unwrap().is_none());
    }

    #[tokio::test]
    async fn duplicate_install_preserves_active_progress_and_failure_allows_retry() {
        let first = run_install(async {
            set_stage("downloading");
            assert!(!installing(), "The Agent must still be available during download");
            let duplicate = run_install(async {
                Err(coded("unexpected", "Duplicate operation ran"))
            }).await.unwrap_err();
            assert_eq!(duplicate.code.as_deref(), Some("update.inProgress"));
            let progress = update_progress();
            assert_eq!(progress.stage, "downloading");
            assert!(progress.error.is_none());
            Err(coded("update_failed", "First attempt failed"))
        }).await.unwrap_err();
        assert_eq!(first.message, "First attempt failed");
        assert_eq!(update_progress().stage, "failed");
        assert_eq!(update_progress().error.as_deref(), Some("First attempt failed"));
        run_install(async {
            let retry = update_progress();
            assert_eq!(retry.stage, "checking");
            assert!(retry.error.is_none());
            Ok(())
        }).await.unwrap();
    }

    #[test]
    fn a_channel_needs_both_an_explicit_endpoint_and_key() {
        for field in ["endpoints","pubkey"] {
            let mut raw=owner_config();
            raw[field]=if field=="endpoints"{json!([])}else{json!("")};
            assert!(channel_config(Some(&raw)).is_err(),"Missing {field}");
        }
        assert!(channel_config(Some(&owner_config())).unwrap().is_some());
    }

    #[test]
    fn transport_and_signature_downgrades_are_rejected() {
        for field in ["dangerousInsecureTransportProtocol","dangerousAcceptInvalidCerts","dangerousAcceptInvalidHostnames","allowDowngrades"] {
            let mut raw=owner_config();raw[field]=json!(true);
            assert!(channel_config(Some(&raw)).is_err(),"Rejected {field}");
        }
        let mut raw=owner_config();raw["requireSignedVersion"]=json!(false);
        assert!(channel_config(Some(&raw)).is_err());
    }

    #[test]
    fn endpoint_credentials_queries_fragments_and_insecure_schemes_fail_closed() {
        for endpoint in ["http://127.0.0.1/latest.json","file:///tmp/latest.json","https://user:secret@updates.example.invalid/latest.json", "https://updates.example.invalid/latest.json#fragment","https://updates.example.invalid/latest.json?token=fixture"] {
            let mut raw=owner_config();raw["endpoints"]=json!([endpoint]);
            assert!(channel_config(Some(&raw)).is_err(),"Rejected endpoint");
        }
        assert!(!secure_url(&"http://127.0.0.1/installer".parse().unwrap()));
        assert!(!secure_url(&"https://user:secret@updates.example.invalid/installer".parse().unwrap()));
        assert!(secure_url(&"https://updates.example.invalid/installer".parse().unwrap()));
    }

    #[test]
    fn the_locked_updater_verifies_real_version_bound_cli_signatures() {
        let updater=offline_updater(&owner_config());
        let update=updater.restore_update(release()).unwrap().unwrap();
        update.verify(fixture()["payload"].as_str().unwrap().as_bytes()).unwrap();
    }

    #[test]
    fn the_locked_updater_rejects_tampered_artifacts() {
        let updater=offline_updater(&owner_config());
        let update=updater.restore_update(release()).unwrap().unwrap();
        let mut bytes=fixture()["payload"].as_str().unwrap().as_bytes().to_vec();bytes[0]^=1;
        assert!(update.verify(&bytes).is_err());
    }

    #[test]
    fn another_publishers_key_cannot_verify_the_artifact() {
        let mut raw=owner_config();raw["pubkey"]=fixture()["other_public_key"].clone();
        let updater=offline_updater(&raw);
        let update=updater.restore_update(release()).unwrap().unwrap();
        assert!(update.verify(fixture()["payload"].as_str().unwrap().as_bytes()).is_err());
    }

    #[test]
    fn inflated_manifest_versions_cannot_relabel_a_genuinely_signed_artifact() {
        let updater=offline_updater(&owner_config());
        let mut release=release();release["version"]=json!("999.1.1");
        let update=updater.restore_update(release).unwrap().unwrap();
        assert!(matches!(update.verify(fixture()["payload"].as_str().unwrap().as_bytes()),Err(tauri_plugin_updater::Error::SignedVersionMismatch{..})));
    }

    #[test]
    fn legacy_signatures_without_a_signed_version_do_not_pass() {
        let updater=offline_updater(&owner_config());
        let mut release=release();release["platforms"]["regression"]["signature"]=fixture()["unversioned_signature"].clone();
        let update=updater.restore_update(release).unwrap().unwrap();
        assert!(matches!(update.verify(fixture()["payload"].as_str().unwrap().as_bytes()),Err(tauri_plugin_updater::Error::MissingSignedVersion)));
    }

    #[test]
    fn actual_semver_rejects_invalid_equal_and_older_releases() {
        let updater=offline_updater(&owner_config());
        let current=updater.restore_update(release()).unwrap().unwrap().current_version;
        for version in [current.as_str(),"0.0.0"] {
            let mut release=release();release["version"]=json!(version);
            assert!(updater.restore_update(release).unwrap().is_none());
        }
        let mut release=release();release["version"]=json!("banana");
        assert!(updater.restore_update(release).is_err());
    }
}

/// Open an explicit help, attribution or project link in the operator's browser.
///
/// Tauri needs this because an <a target="_blank"> inside the application window
/// has nowhere to go: the window is not a browser and has no tab to open. The
/// link in Settings -> About looked like a link, and did nothing at all, until
/// somebody pressed it and said so.
///
/// No plugin for fifteen lines, and no shell either. `open` and rundll32 take
/// the URL as an argument rather than as part of a command line a shell will
/// re-parse, so there is no quoting to get wrong and nothing to inject into.
///
/// The scheme is checked because the argument arrives from a network response.
/// Untrusted `file:` or `javascript:` URLs are never handed to the OS.
#[tauri::command]
pub async fn open_url(url: String) -> Result<(), crate::commands::ApiErr> {
    // mailto: as well, for "send the invitation by email" (Users): it opens a
    // draft in the mail client and runs nothing, which is the property the
    // check is for.
    if !url.starts_with("https://") && !url.starts_with("mailto:") {
        return Err(crate::commands::ApiErr::local(format!(
            "refusing to open {url}: only https and mailto links"
        )));
    }

    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open").arg(&url).spawn();

    #[cfg(windows)]
    let spawned = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let spawned = std::process::Command::new("xdg-open").arg(&url).spawn();

    spawned
        .map(|_| ())
        .map_err(|e| crate::commands::ApiErr::local(format!("could not open a browser: {e}")))
}

/// Where an install is, for the bar to show. Polled, like the core download.
#[derive(Clone, Default, Serialize)]
pub struct InstallProgress {
    /// `"idle" | "checking" | "stopping" | "downloading" | "installing" | "restarting" | "failed"`
    pub stage: &'static str,
    pub received: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

static PROGRESS: Mutex<InstallProgress> =
    Mutex::new(InstallProgress { stage: "idle", received: 0, total: None, error: None });

/// Set from the moment the agent is asked to stop until this process restarts
/// (or the install fails). While it is set `agent::ensure_running` starts
/// nothing: the window goes on polling during an install, and on 28.10.2026 a
/// poll 0.4 s after the agent stopped started it again, from the old bundle the
/// updater had just moved to a temporary folder. The new version would then
/// have talked to the old agent, the one thing stopping it was for.
static INSTALLING: AtomicBool = AtomicBool::new(false);

pub fn installing() -> bool {
    INSTALLING.load(Ordering::SeqCst)
}

fn set_stage(stage: &'static str) {
    if let Ok(mut p) = PROGRESS.lock() {
        p.stage = stage;
    }
}

#[tauri::command]
pub fn update_progress() -> InstallProgress {
    PROGRESS.lock().map(|p| p.clone()).unwrap_or_default()
}

/// A failure the bar names in the person's language; the message is the
/// fallback.
fn coded(code: &str, message: impl Into<String>) -> crate::commands::ApiErr {
    let mut e = crate::commands::ApiErr::local(message);
    e.code = Some(code.to_string());
    e
}

/// Download, verify, install and restart. See the module notes.
///
/// Channel errors, active-environment guards and verification failures leave
/// the installed application and data intact. There is no download fallback.
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle) -> Result<(), crate::commands::ApiErr> {
    run_install(install(&app)).await
}

async fn run_install(
    operation: impl std::future::Future<Output = Result<(), crate::commands::ApiErr>>,
) -> Result<(), crate::commands::ApiErr> {
    // A WebView reload drops its button lock. Never queue a second install or
    // let its rejection replace the first command's progress. INSTALLING alone
    // starts too late (after verification) and must stay false during download.
    static ATTEMPT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let busy = || coded("update.inProgress", "An update is already in progress.");
    let _attempt = ATTEMPT.try_lock().map_err(|_| busy())?;
    if installing() {
        return Err(busy());
    }
    if let Ok(mut progress) = PROGRESS.lock() {
        *progress = InstallProgress { stage: "checking", ..Default::default() };
    }
    let result = operation.await;
    if let Err(e) = &result {
        if let Ok(mut p) = PROGRESS.lock() {
            p.stage = "failed";
            p.error = Some(e.message.clone());
        }
    }
    result
}

async fn install(app: &tauri::AppHandle) -> Result<(), crate::commands::ApiErr> {
    let updater = updater(app)?.ok_or_else(|| coded("update.channelUnconfigured", "This local build has no signed update channel."))?;

    // Open profiles first: stopping the agent under them would drop their
    // locks and relays, and the installer on Windows kills it outright.
    {
        let status = crate::agent::call::<serde_json::Value>("status", serde_json::json!({})).await
            .map_err(|_| coded("update.stateUnavailable", "Environment state is not confirmed; the current version was kept."))?;
        let open = status["running"].as_array().ok_or_else(|| coded("update.stateUnavailable", "Environment state is not confirmed; the current version was kept."))?.len();
        if status["devices_active"].as_bool()==Some(true){return Err(coded("device.closeFirst","device.closeFirst"));}
        if open > 0 {
            return Err(coded("profiles_open", format!("{open} profile(s) are open; close them first")));
        }
    }

    let update = updater.check().await
        .map_err(|_| coded("update_failed", "The signed update channel could not be reached."))?
        .ok_or_else(|| coded("update.notAvailable", "No newer signed release is available on this channel."))?;
    if !secure_url(&update.download_url) {
        return Err(coded("update.channelInvalid", "The signed update channel is not configured securely."));
    }

    // Downloaded and checked against the release key before anything else is
    // touched: a build that fails here leaves the agent running and the
    // application as it was. Measured on a test bundle offered a tampered
    // archive: refused, the bundle unchanged byte for byte.
    set_stage("downloading");
    let bytes = update
        .download(
            |chunk, total| {
                if let Ok(mut p) = PROGRESS.lock() {
                    p.received += chunk as u64;
                    p.total = total;
                }
            },
            || {},
        )
        .await
        .map_err(|_| coded("update_failed", "The update could not be downloaded and verified."))?;

    // The agent runs from inside the application: on macOS the bundle is
    // replaced under it, and it would go on serving the old code until the
    // machine restarts. An agent older than 0.3.0 does not know the method;
    // that is not a reason to stop (Windows' installer kills it anyway).
    set_stage("stopping");
    INSTALLING.store(true, Ordering::SeqCst);
    match crate::agent::call::<serde_json::Value>("agent.shutdown", serde_json::json!({})).await {
        Ok(_) => {
            for _ in 0..30 {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                if fury_platform::Stream::connect(&crate::agent::ipc_endpoint()).await.is_err() {
                    break;
                }
            }
        }
        Err(crate::agent::AgentError::Refused{message,code:Some(code)})=>{
            INSTALLING.store(false,Ordering::SeqCst);
            return Err(coded(&code,message));
        },
        Err(e) => eprintln!("agent did not stop before the update: {e}"),
    }

    set_stage("installing");
    if let Err(e) = update.install(bytes) {
        // Nothing replaced: bring the agent back for the version still here.
        INSTALLING.store(false, Ordering::SeqCst);
        let _ = crate::agent::ensure_running().await;
        return Err(coded("update_failed", e.to_string()));
    }

    // On Windows the installer has already taken over and this process is on
    // its way out; on macOS the new bundle is in place and this restarts into
    // it, and the new shell starts the new agent.
    //
    // request_restart, not restart. Called off the main thread, restart()
    // asks for the exit and then sleeps forever in this tokio worker. On
    // 28.10.2026 (0.4.16 -> 0.4.17) that worker was the last one to have held
    // the runtime's I/O and timer driver: the other nine were parked on a
    // condvar, none on the driver, and the exit handler's block_on on the main
    // thread waited for a socket and a 1.5 s timeout that nothing would ever
    // drive. The bar sat on "stopping" with the new bundle already installed.
    // request_restart returns, and this worker goes back to the runtime.
    set_stage("restarting");
    app.request_restart();
    Ok(())
}
