// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Everything the webview is allowed to ask for.
//!
//! All server traffic happens here rather than in JavaScript, for two reasons
//! that both only appear once the app is packaged:
//!
//!  1. **No cross-origin problem.** In development the page is served by Vite,
//!     which proxies `/v1` to the server. A bundled app loads from
//!     `tauri://localhost`, so the same call would be cross-origin and every
//!     self-hosted server would need CORS configured before the product worked
//!     at all. Making the request from Rust removes the question.
//!
//!  2. **The token never enters the webview.** See `session.rs`.
//!
//! The commands deliberately mirror the server's own error shape — status plus
//! its JSON body — so the messages an operator reads are built in one place
//! (`api.ts`) whether the call went through Rust or, in browser development
//! mode, through fetch.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use fury_shared::api::{ProfileSummary, ProjectSummary};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::session::Session;
use crate::crypto;
use crate::settings::{self, Settings};

pub struct AppState {
    pub http: reqwest::Client,
    pub settings: Mutex<Settings>,
    pub config_dir: PathBuf,
    pub session: Session,

    /// Lock tokens held by this process, by profile id.
    ///
    /// Kept here for the same reason as the session token. A lock token
    /// authorises a bundle upload that overwrites whatever a force-released
    /// holder had — handing it to the webview would undo the one property this
    /// whole layer exists to establish. The agent will take these over when it
    /// lands; until then they are what lets `unlock` prove it is the holder.
    pub locks: Mutex<HashMap<String, String>>,

    /// Server-issued, short-lived one-shot credential grants. The bearer
    /// tokens stay in this process; the Agent separately owns the exact
    /// browser field grant. Entries are removed before consumption.
    pub team_autofill: tokio::sync::Mutex<HashMap<String, TeamAutofillGrant>>,

    /// The organisation key, unwrapped at sign-in and held only in memory.
    ///
    /// Never written to disk and never handed to the webview — it opens every
    /// proxy credential and every profile bundle in the organisation, so it
    /// lives exactly as long as the process and no longer. Signing out drops
    /// it; so does quitting. That is the intended cost of the design.
    pub org_key: Mutex<Option<[u8; 32]>>,

    /// An account recovery under way (docs/25): the code as typed, held in
    /// memory only, to open the private key once the server has let the
    /// attempt through. The attempt's handle is also in settings, so a 24-hour
    /// wait survives a restart; the code never is.
    pub recovery: Mutex<Option<Recovering>>,
    pub sso: Mutex<Option<crate::oidc::Pending>>,
    /// Serializes a source transfer/save/ack; ordinary reads stay independent.
    pub proxy_source_import: tokio::sync::Mutex<()>,
    pub switching: std::sync::Arc<Mutex<std::collections::HashSet<String>>>,
}

pub(crate) struct TeamAutofillGrant {
    grant_id: String,
    profile_id: String,
    token: String,
    lock_token: String,
    credential_id: String,
    revision: String,
    site: String,
    run_id: String,
    tab_id: String,
    expires: std::time::Instant,
}

const TEAM_AUTOFILL_TTL: std::time::Duration = std::time::Duration::from_secs(30);
const TEAM_AUTOFILL_MAX_PER_PROFILE: usize = 20;
const TEAM_AUTOFILL_MAX_TOTAL: usize = 200;

fn has_exact_keys(value: &serde_json::Value, expected: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == expected.len() && expected.iter().all(|key| object.contains_key(*key))
    })
}

fn team_credential_fields(request: &serde_json::Value) -> R<(String, String, String)> {
    let fields = request.get("team_credential").and_then(|v| v.as_object())
        .ok_or_else(|| ApiErr::coded("cred.fillArguments", "cred.fillArguments"))?;
    if !has_exact_keys(&serde_json::Value::Object(fields.clone()), &["id", "revision", "site"]) {
        return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
    }
    let id = fields.get("id").and_then(|v| v.as_str()).unwrap_or_default();
    let revision = fields.get("revision").and_then(|v| v.as_str()).unwrap_or_default();
    let site = fields.get("site").and_then(|v| v.as_str()).unwrap_or_default();
    uuid::Uuid::parse_str(id).map_err(|_| ApiErr::coded("cred.fillArguments", "cred.fillArguments"))?;
    uuid::Uuid::parse_str(revision).map_err(|_| ApiErr::coded("cred.fillArguments", "cred.fillArguments"))?;
    let parsed_site = reqwest::Url::parse(site)
        .map_err(|_| ApiErr::coded("cred.fillSite", "cred.fillSite"))?;
    if site.is_empty()
        || site.len() > 8192
        || !matches!(parsed_site.scheme(), "http" | "https")
        || parsed_site.host_str().is_none()
        || !parsed_site.username().is_empty()
        || parsed_site.password().is_some()
    {
        return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
    }
    Ok((id.to_owned(), revision.to_owned(), site.to_owned()))
}

fn team_fill_envelope(request: &serde_json::Value) -> R<(String, String, String, String)> {
    if !has_exact_keys(
        request,
        &["id", "tab_id", "expected_run_id", "command", "team_credential"],
    ) {
        return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
    }
    let profile_id = request.get("id").and_then(|v| v.as_str()).unwrap_or_default();
    let tab_id = request.get("tab_id").and_then(|v| v.as_str()).unwrap_or_default();
    let run_id = request.get("expected_run_id").and_then(|v| v.as_str()).unwrap_or_default();
    uuid::Uuid::parse_str(profile_id)
        .map_err(|_| ApiErr::coded("cred.fillArguments", "cred.fillArguments"))?;
    uuid::Uuid::parse_str(run_id)
        .map_err(|_| ApiErr::coded("cred.fillArguments", "cred.fillArguments"))?;
    if tab_id.trim().is_empty() || tab_id.len() > 256 || tab_id.chars().any(char::is_control) {
        return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
    }

    let command = request.get("command").and_then(|v| v.as_object())
        .ok_or_else(|| ApiErr::coded("cred.fillArguments", "cred.fillArguments"))?;
    let action = command.get("action").and_then(|v| v.as_str()).unwrap_or_default();
    let keys = match action {
        "prepare" => &["action", "credential_id"][..],
        "use" => &["action", "grant_id", "request_id", "confirmed"][..],
        "revoke" => &["action", "grant_id"][..],
        _ => return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments")),
    };
    if !has_exact_keys(&serde_json::Value::Object(command.clone()), keys) {
        return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
    }
    match action {
        "prepare" => {
            let credential_id = command.get("credential_id").and_then(|v| v.as_str()).unwrap_or_default();
            if uuid::Uuid::parse_str(credential_id).is_err() {
                return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
            }
        }
        "use" => {
            let grant_id = command.get("grant_id").and_then(|v| v.as_str()).unwrap_or_default();
            let request_id = command.get("request_id").and_then(|v| v.as_str()).unwrap_or_default();
            if uuid::Uuid::parse_str(grant_id).is_err()
                || uuid::Uuid::parse_str(request_id).is_err()
                || command.get("confirmed").and_then(|v| v.as_bool()) != Some(true)
            {
                return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
            }
        }
        "revoke" => {
            let grant_id = command.get("grant_id").and_then(|v| v.as_str()).unwrap_or_default();
            if uuid::Uuid::parse_str(grant_id).is_err() {
                return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
            }
        }
        _ => unreachable!("team action was checked above"),
    }
    Ok((profile_id.to_owned(), tab_id.to_owned(), run_id.to_owned(), action.to_owned()))
}

fn valid_team_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_team_password(password: &str) -> bool {
    !password.is_empty() && password.len() <= 100_000 && !password.contains(['\r', '\n'])
}

struct TeamCredentialFillContext {
    profile_id: String,
    tab_id: String,
    run_id: String,
    credential_id: String,
    revision: String,
    site: String,
}

fn team_grant_matches(
    grant: &TeamAutofillGrant,
    context: &TeamCredentialFillContext,
    lock_token: &str,
) -> bool {
    grant.profile_id == context.profile_id
        && grant.credential_id == context.credential_id
        && grant.revision == context.revision
        && grant.site == context.site
        && grant.run_id == context.run_id
        && grant.tab_id == context.tab_id
        && grant.lock_token == lock_token
}

async fn revoke_team_autofill_token(
    state: &AppState,
    profile_id: &str,
    credential_id: &str,
    token: &str,
) -> R<()> {
    state.call::<serde_json::Value>(
        reqwest::Method::POST,
        &format!("/v1/profiles/{profile_id}/credentials/{credential_id}/autofill"),
        Body::Json(serde_json::json!({"action":"revoke","token":token})),
        true,
    ).await.map(|_| ())
}

fn agent_team_revoke_request(grant: &TeamAutofillGrant) -> serde_json::Value {
    serde_json::json!({
        "id": grant.profile_id,
        "tab_id": grant.tab_id,
        "expected_run_id": grant.run_id,
        "command": {"action":"revoke", "grant_id":grant.grant_id},
        "team_credential": {
            "id": grant.credential_id,
            "revision": grant.revision,
            "site": grant.site,
        },
    })
}

async fn revoke_agent_team_grant(grant: &TeamAutofillGrant) -> R<()> {
    crate::agent::call::<serde_json::Value>(
        "credentials.fill",
        agent_team_revoke_request(grant),
    )
        .await
        .map(|_| ())
        .map_err(Into::into)
}

async fn remove_team_autofill_for_profile(
    state: &AppState,
    profile_id: Option<&str>,
) -> Vec<TeamAutofillGrant> {
    let mut grants = state.team_autofill.lock().await;
    let keys = grants
        .iter()
        .filter(|(_, grant)| profile_id.is_none_or(|id| id == grant.profile_id))
        .map(|(key, _)| key.clone())
        .collect::<Vec<_>>();
    keys.into_iter().filter_map(|key| grants.remove(&key)).collect()
}

async fn revoke_team_autofill_for_profile(state: &AppState, profile_id: Option<&str>) {
    for grant in remove_team_autofill_for_profile(state, profile_id).await {
        let _ = revoke_agent_team_grant(&grant).await;
        let _ = revoke_team_autofill_token(
            state,
            &grant.profile_id,
            &grant.credential_id,
            &grant.token,
        ).await;
    }
}

async fn clear_team_autofill_agents_after_session_loss(state: &AppState) {
    for grant in remove_team_autofill_for_profile(state, None).await {
        let _ = revoke_agent_team_grant(&grant).await;
    }
}

async fn remove_expired_team_autofill(state: &AppState) -> Vec<TeamAutofillGrant> {
    let now = std::time::Instant::now();
    let mut grants = state.team_autofill.lock().await;
    let keys = grants
        .iter()
        .filter(|(_, grant)| grant.expires <= now)
        .map(|(key, _)| key.clone())
        .collect::<Vec<_>>();
    keys.into_iter().filter_map(|key| grants.remove(&key)).collect()
}

async fn team_autofill_has_capacity(state: &AppState, profile_id: &str) -> bool {
    let grants = state.team_autofill.lock().await;
    grants.len() < TEAM_AUTOFILL_MAX_TOTAL
        && grants.values().filter(|grant| grant.profile_id == profile_id).count()
            < TEAM_AUTOFILL_MAX_PER_PROFILE
}

async fn insert_team_autofill(
    state: &AppState,
    grant: TeamAutofillGrant,
) -> Result<(), Box<TeamAutofillGrant>> {
    let mut grants = state.team_autofill.lock().await;
    let per_profile = grants.values().filter(|existing| existing.profile_id == grant.profile_id).count();
    if grants.len() >= TEAM_AUTOFILL_MAX_TOTAL
        || per_profile >= TEAM_AUTOFILL_MAX_PER_PROFILE
        || grants.contains_key(&grant.grant_id)
    {
        return Err(Box::new(grant));
    }
    grants.insert(grant.grant_id.clone(), grant);
    Ok(())
}

fn team_grant_fields_match(
    grant: &TeamAutofillGrant,
    context: &TeamCredentialFillContext,
) -> bool {
    grant.profile_id == context.profile_id
        && grant.credential_id == context.credential_id
        && grant.revision == context.revision
        && grant.site == context.site
        && grant.run_id == context.run_id
        && grant.tab_id == context.tab_id
}

async fn discard_team_autofill_grant(state: &AppState, grant: &TeamAutofillGrant) {
    let _ = revoke_agent_team_grant(grant).await;
    let _ = revoke_team_autofill_token(
        state,
        &grant.profile_id,
        &grant.credential_id,
        &grant.token,
    )
    .await;
}

#[cfg(test)]
mod team_autofill_contract_tests {
    use super::*;

    #[test]
    fn credential_tabs_use_the_fill_channel_for_local_and_team_runs() {
        const CHILD: &str = "FURY_TEST_CREDENTIAL_TABS";
        if std::env::var_os(CHILD).is_none() {
            // Isolate the real IPC endpoint without changing this process's
            // environment or contacting the operator's running Agent.
            let root = std::env::temp_dir().join(format!("fury-credential-tabs-{}", uuid::Uuid::now_v7()));
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "commands::team_autofill_contract_tests::credential_tabs_use_the_fill_channel_for_local_and_team_runs", "--nocapture"])
                .env(CHILD, "1")
                .env("FURY_HOME", &root)
                .env_remove("FURY_SOCKET")
                .output()
                .unwrap();
            assert!(!root.exists(), "The windowless bridge test creates no data directory");
            assert!(output.status.success(), "{}{}",
                String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            return;
        }

        use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
        use tauri::Manager;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let root = PathBuf::from(std::env::var_os("FURY_HOME").expect("An isolated child owns the endpoint"));
        assert!(root.starts_with(std::env::temp_dir()) && !root.exists());
        let app = tauri::test::mock_builder()
            .manage(AppState {
                http: reqwest::Client::new(),
                settings: Mutex::new(Settings::default()),
                config_dir: root,
                session: Session::new(),
                locks: Default::default(),
                team_autofill: Default::default(),
                org_key: Default::default(),
                recovery: Default::default(),
                sso: Default::default(),
                proxy_source_import: Default::default(),
                switching: Default::default(),
            })
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let endpoint = crate::agent::ipc_endpoint();
            let mut listener = fury_platform::Listener::bind(&endpoint).unwrap();
            let calls = Arc::new(AtomicUsize::new(0));
            let seen = calls.clone();
            let expected = serde_json::json!({"run_id":uuid::Uuid::now_v7().to_string(),"tabs":[{"id":"tab-1","title":"Login fixture","url":"https://example.invalid/login"}]});
            let response = expected.clone();
            let server = tokio::spawn(async move {
                loop {
                    let mut stream = BufReader::new(listener.accept().await.unwrap());
                    let mut line = String::new();
                    stream.read_line(&mut line).await.unwrap();
                    let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                    seen.fetch_add(1, Ordering::SeqCst);
                    let id = request["params"]["id"].as_str().unwrap();
                    assert!(matches!(id, "local-profile" | "team-profile"));
                    let reply = if request["method"] == "credentials.fill" {
                        assert_eq!(request["params"], serde_json::json!({"id":id,"command":{"action":"tabs"}}));
                        serde_json::json!({"id":1,"ok":response})
                    } else {
                        assert_eq!(request["method"], "page.tabs");
                        assert_eq!(request["params"], serde_json::json!({"id":id,"command":{"action":"list"}}));
                        if id == "local-profile" {
                            serde_json::json!({"id":1,"ok":response})
                        } else {
                            serde_json::json!({"id":1,"err":"Team tab management is not available","code":"page.localOnly"})
                        }
                    };
                    let mut bytes = serde_json::to_vec(&reply).unwrap();
                    bytes.push(b'\n');
                    stream.get_mut().write_all(&bytes).await.unwrap();
                }
            });
            let outcome = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                for origin in ["local", "team"] {
                    let request = serde_json::json!({"id":format!("{origin}-profile"),"command":{"action":"tabs"}});
                    let actual = fill_credential(app.state(), request, Some(origin.into())).await;
                    assert_eq!(actual.unwrap(), expected, "Both origins use the credential-only read path");
                }
                for invalid in [
                    serde_json::json!({"id":"profile-1","command":{"action":"tabs"},"tab_id":"tab-1"}),
                    serde_json::json!({"id":"profile-1","command":{"action":"tabs","confirmed":true}}),
                    serde_json::json!({"id":"profile-1","command":{"action":"tabs"},"team_credential":{}}),
                    serde_json::json!({"id":" ","command":{"action":"tabs"}}),
                    serde_json::json!({"id":1,"command":{"action":"tabs"}}),
                    serde_json::json!({"command":{"action":"tabs"}}),
                ] {
                    let error = fill_credential(app.state(), invalid, Some("team".into())).await.unwrap_err();
                    assert_eq!(error.code.as_deref(), Some("cred.fillArguments"));
                }
                assert_eq!(calls.load(Ordering::SeqCst), 2, "Invalid requests never reach the Agent");
            }).await;
            server.abort();
            let stopped = server.await;
            assert!(stopped.unwrap_err().is_cancelled(), "The fixture listener was live until teardown");
            assert!(outcome.is_ok(), "Credential tab forwarding completes within its bound");
        });
    }

    #[test]
    fn team_fill_consumes_one_sealed_password_through_the_native_agent_bridge() {
        if std::env::var_os("FURY_TEST_TEAM_FILL_RUNTIME").is_some() {
            real_team_fill_consumer();
            return;
        }
        const CHILD: &str = "FURY_TEST_TEAM_CREDENTIAL_FILL";
        const TEST_NAME: &str = "commands::team_autofill_contract_tests::team_fill_consumes_one_sealed_password_through_the_native_agent_bridge";
        if std::env::var_os(CHILD).is_none() {
            // Keep the fixture endpoint and keychain namespace away from the
            // running desktop Agent and the operator's signed-in sessions.
            let root = std::env::temp_dir().join(format!(
                "fury-team-credential-fill-{}",
                uuid::Uuid::now_v7()
            ));
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST_NAME, "--nocapture"])
                .env(CHILD, "1")
                .env("FURY_HOME", &root)
                .env_remove("FURY_SOCKET")
                .output()
                .unwrap();
            assert!(
                !root.exists(),
                "The isolated credential bridge test leaves no profile data directory"
            );
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        use tauri::Manager;
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

        let root = PathBuf::from(
            std::env::var_os("FURY_HOME").expect("The subprocess owns the fixture namespace"),
        );
        assert!(root.starts_with(std::env::temp_dir()) && !root.exists());
        let profile_id = uuid::Uuid::now_v7().to_string();
        let credential_id = uuid::Uuid::now_v7().to_string();
        let revision = uuid::Uuid::now_v7().to_string();
        let run_id = uuid::Uuid::now_v7().to_string();
        let grant_id = uuid::Uuid::now_v7().to_string();
        let lock_token = "b".repeat(64);
        let server_token = "a".repeat(64);
        let site = "https://example.invalid/login";
        let username = "team-fixture-user";
        let password = "TEAM_FILL_PASSWORD_FIXTURE_2026";
        let org_key = [0x5a; 32];
        let (payload_enc, wrapped_dek) = crypto::seal_credential(
            &org_key,
            &serde_json::json!({"username":username, "password":password}),
        )
        .unwrap();
        let hex = |bytes: &[u8]| {
            bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        let payload_enc = hex(&payload_enc);
        let wrapped_dek = hex(&wrapped_dek);

        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let http_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let server_url = format!("http://{}", http_listener.local_addr().unwrap());
            let expected_path = format!("/v1/profiles/{profile_id}/credentials/{credential_id}/autofill");
            let fixture_payload_enc = payload_enc.clone();
            let fixture_wrapped_dek = wrapped_dek.clone();
            let fixture_revision = revision.clone();
            let fixture_site = site.to_owned();
            let fixture_token = server_token.clone();
            let fixture_lock = lock_token.clone();
            let http_server = tokio::spawn(async move {
                for expected_action in ["issue", "consume"] {
                    let (socket, _) = http_listener.accept().await?;
                    let mut request = BufReader::new(socket);
                    let mut line = String::new();
                    request.read_line(&mut line).await?;
                    anyhow::ensure!(line.starts_with(&format!("POST {expected_path} HTTP/1.")), "Team service received the expected autofill route");
                    let mut content_length = None;
                    let mut authorization = None;
                    loop {
                        line.clear();
                        request.read_line(&mut line).await?;
                        if line == "\r\n" || line.is_empty() { break; }
                        if let Some((name, value)) = line.trim_end().split_once(':') {
                            if name.eq_ignore_ascii_case("content-length") {
                                content_length = value.trim().parse::<usize>().ok();
                            } else if name.eq_ignore_ascii_case("authorization") {
                                authorization = Some(value.trim().to_owned());
                            }
                        }
                    }
                    anyhow::ensure!(authorization.as_deref() == Some("Bearer fixture-session-token"), "The current team session authenticates both requests");
                    let mut body = vec![0; content_length.ok_or_else(|| anyhow::anyhow!("The fixture request has a bounded JSON body"))?];
                    request.read_exact(&mut body).await?;
                    let body: serde_json::Value = serde_json::from_slice(&body)?;
                    anyhow::ensure!(body["action"] == expected_action, "The service sees issue then consume exactly once");
                    anyhow::ensure!(body["lock_token"] == fixture_lock, "The service request is bound to the active environment lease");
                    let response = match expected_action {
                        "issue" => {
                            anyhow::ensure!(body["expected_revision"] == fixture_revision, "Issue is bound to the listed credential revision");
                            serde_json::json!({"token":fixture_token,"revision":fixture_revision,"site":fixture_site,"expires_in_ms":25_000})
                        }
                        "consume" => {
                            anyhow::ensure!(body["token"] == fixture_token, "Consume presents the issued one-shot token");
                            serde_json::json!({"revision":fixture_revision,"site":fixture_site,"payload_enc":fixture_payload_enc,"wrapped_dek":fixture_wrapped_dek})
                        }
                        _ => unreachable!(),
                    };
                    let response = serde_json::to_vec(&response)?;
                    let header = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", response.len());
                    request.get_mut().write_all(header.as_bytes()).await?;
                    request.get_mut().write_all(&response).await?;
                }
                Ok::<(), anyhow::Error>(())
            });

            let mut agent_listener = fury_platform::Listener::bind(&crate::agent::ipc_endpoint()).unwrap();
            let fixture_grant = grant_id.clone();
            let fixture_password = password.to_owned();
            let fixture_profile = profile_id.clone();
            let fixture_credential = credential_id.clone();
            let fixture_revision_for_agent = revision.clone();
            let fixture_run = run_id.clone();
            let agent_server = tokio::spawn(async move {
                for expected_action in ["prepare", "use"] {
                    let mut stream = BufReader::new(agent_listener.accept().await?);
                    let mut line = String::new();
                    stream.read_line(&mut line).await?;
                    let request: serde_json::Value = serde_json::from_str(&line)?;
                    anyhow::ensure!(request["method"] == "credentials.fill", "The desktop uses the restricted credential IPC method");
                    anyhow::ensure!(request["params"]["id"] == fixture_profile, "The Agent request keeps the exact profile");
                    anyhow::ensure!(request["params"]["tab_id"] == "team-tab-fixture", "The Agent request keeps the exact tab");
                    anyhow::ensure!(request["params"]["expected_run_id"] == fixture_run, "The Agent request keeps the current run");
                    anyhow::ensure!(request["params"]["team_credential"]["id"] == fixture_credential, "The Agent request keeps the exact team credential");
                    anyhow::ensure!(request["params"]["team_credential"]["revision"] == fixture_revision_for_agent, "The Agent request keeps the sealed revision");
                    anyhow::ensure!(request["params"]["command"]["action"] == expected_action, "The Agent sees prepare before use");
                    let response = if expected_action == "prepare" {
                        anyhow::ensure!(request["params"]["team_credential"].get("password").is_none(), "Preparation sends metadata only");
                        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as u64;
                        serde_json::json!({"status":"pending","grant_id":fixture_grant,"origin":"https://example.invalid","field":"password","frame":"top","expires_at_ms":now_ms+20_000})
                    } else {
                        anyhow::ensure!(request["params"]["team_credential"]["password"] == fixture_password, "Only the trusted Agent IPC receives the decrypted fixture password");
                        serde_json::json!({"status":"filled","grant_id":fixture_grant})
                    };
                    let mut wire = serde_json::to_vec(&serde_json::json!({"id":request["id"],"ok":response}))?;
                    wire.push(b'\n');
                    stream.get_mut().write_all(&wire).await?;
                }
                Ok::<(), anyhow::Error>(())
            });

            let session = Session::new();
            session.bind(&server_url);
            let app = tauri::test::mock_builder()
                .manage(AppState {
                    http: reqwest::Client::new(),
                    settings: Mutex::new(Settings { server_url: Some(server_url), ..Settings::default() }),
                    config_dir: root.clone(),
                    session,
                    locks: Mutex::new(HashMap::from([(profile_id.clone(), lock_token)])),
                    team_autofill: Default::default(),
                    org_key: Mutex::new(Some(org_key)),
                    recovery: Default::default(),
                    sso: Default::default(),
                    proxy_source_import: Default::default(),
                    switching: Default::default(),
                })
                .build(tauri::test::mock_context(tauri::test::noop_assets()))
                .unwrap();
            struct ClearFixtureSession<'a>(&'a Session);
            impl Drop for ClearFixtureSession<'_> {
                fn drop(&mut self) { self.0.clear(); }
            }
            let state: tauri::State<'_, AppState> = app.state();
            state.session.store("fixture-session-token");
            let _clear_session = ClearFixtureSession(&state.session);

            let context = serde_json::json!({
                "id":profile_id,
                "tab_id":"team-tab-fixture",
                "expected_run_id":run_id,
                "team_credential":{"id":credential_id,"revision":revision,"site":site}
            });
            let mut prepare = context.clone();
            prepare["command"] = serde_json::json!({"action":"prepare","credential_id":credential_id});
            let outcome: anyhow::Result<()> = async {
                let preview = fill_credential(app.state(), prepare, Some("team".into())).await
                    .map_err(|error| anyhow::anyhow!("Team prepare returned {:?}", error.code))?;
                anyhow::ensure!(preview["status"] == "pending" && preview["grant_id"] == grant_id, "Prepare returns the agent-owned candidate");
                anyhow::ensure!(preview["expires_at_ms"].as_u64().is_some_and(|expiry| expiry <= std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64 + 25_000), "The effective confirmation deadline is capped by the service token");
                anyhow::ensure!(!preview.to_string().contains(password) && !preview.to_string().contains(username), "The preview contains no credential secrets");

                let mut use_request = context.clone();
                use_request["command"] = serde_json::json!({"action":"use","grant_id":grant_id,"request_id":uuid::Uuid::now_v7().to_string(),"confirmed":true});
                let mut unconfirmed = use_request.clone();
                unconfirmed["command"]["confirmed"] = serde_json::json!(false);
                let denied = fill_credential(app.state(), unconfirmed, Some("team".into())).await;
                anyhow::ensure!(denied.is_err(), "The desktop command rejects missing native confirmation before consumption");

                let filled = fill_credential(app.state(), use_request.clone(), Some("team".into())).await
                    .map_err(|error| anyhow::anyhow!("Team use returned {:?}", error.code))?;
                anyhow::ensure!(filled["status"] == "filled" && filled["grant_id"] == grant_id, "The one-shot result contains status only");
                anyhow::ensure!(!filled.to_string().contains(password) && !filled.to_string().contains(username), "The fill receipt contains no credential secrets");
                let replay = fill_credential(app.state(), use_request, Some("team".into())).await;
                anyhow::ensure!(replay.is_err_and(|error| error.code.as_deref() == Some("cred.fillSpent")), "A consumed desktop grant cannot be replayed");
                Ok(())
            }.await;

            if !http_server.is_finished() { http_server.abort(); }
            if !agent_server.is_finished() { agent_server.abort(); }
            let http_result = http_server.await;
            let agent_result = agent_server.await;
            assert!(outcome.is_ok(), "{}", outcome.unwrap_err());
            assert!(matches!(http_result, Ok(Ok(()))), "The isolated team API observed exactly issue then one consume");
            assert!(matches!(agent_result, Ok(Ok(()))), "The isolated Agent observed metadata-only prepare and one password use");
            assert!(!root.exists(), "The integration test created no profile data directory");
        });
    }
    // The existing team verifier invokes this test-only consumer against its
    // real private service, Agent and browsers. No native window is created.
    fn real_team_fill_consumer() {
        use std::io::{BufRead, Write};
        use tauri::Manager;

        let home = PathBuf::from(
            std::env::var_os("FURY_HOME").expect("An explicit fixture home is required"),
        );
        let home = home.canonicalize().unwrap();
        assert!(home.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        assert!(home.ancestors().any(|path| path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("fury-profile-team-"))));
        let input = std::io::stdin();
        let mut lines = input.lock().lines();
        let config: serde_json::Value =
            serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        let server = config["server"].as_str().unwrap();
        let url = reqwest::Url::parse(server).unwrap();
        assert_eq!(url.scheme(), "http");
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        let locks: HashMap<String, String> =
            serde_json::from_value(config["locks"].clone()).unwrap();
        let session = Session::new();
        session.bind(server);
        let app = tauri::test::mock_builder()
            .manage(AppState {
                http: reqwest::Client::builder()
                    .no_proxy()
                    .timeout(std::time::Duration::from_secs(15))
                    .build()
                    .unwrap(),
                settings: Mutex::new(Settings {
                    server_url: Some(server.into()),
                    remember_org_key: false,
                    ..Default::default()
                }),
                config_dir: home.join("credential-consumer-config"),
                session,
                locks: Mutex::new(locks),
                team_autofill: Default::default(),
                org_key: Mutex::new(Some([0x5a; 32])),
                recovery: Default::default(),
                sso: Default::default(),
                proxy_source_import: Default::default(),
                switching: Default::default(),
            })
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let state: State<'_, AppState> = app.state();
        struct ClearFixtureSession<'a>(&'a Session);
        impl Drop for ClearFixtureSession<'_> {
            fn drop(&mut self) {
                self.0.clear();
            }
        }
        state.session.store(config["token"].as_str().unwrap());
        let _clear_session = ClearFixtureSession(&state.session);
        let respond = |value: serde_json::Value| {
            println!("FURY_TEAM_FILL_RESPONSE {value}");
            std::io::stdout().flush().unwrap();
        };
        respond(serde_json::json!({"ok":{"ready":true}}));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        for line in lines.take(128) {
            let request: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
            let action = request["action"].as_str().unwrap_or_default();
            let result: R<serde_json::Value> = runtime.block_on(async {
                match action {
                    "save" => {
                        save_credential(
                            app.state(),
                            request["credential"].clone(),
                            Some("team".into()),
                        )
                        .await
                    }
                    "list" => {
                        credentials(
                            app.state(),
                            request["profile_id"].as_str().unwrap().into(),
                            Some("team".into()),
                        )
                        .await
                    }
                    "fill" => {
                        fill_credential(
                            app.state(),
                            request["request"].clone(),
                            Some("team".into()),
                        )
                        .await
                    }
                    _ => Err(ApiErr::coded(
                        "fixture.invalidAction",
                        "Unknown test action",
                    )),
                }
            });
            // Keep credential plaintext inside the same native process even
            // in tests; the external driver needs only public list metadata.
            respond(match result {
                Ok(mut value) => {
                    if action == "list" {
                        if let Some(rows) = value.as_array_mut() {
                            for row in rows {
                                for field in ["username", "password", "totp", "notes"] {
                                    row[field] = serde_json::Value::Null;
                                }
                            }
                        }
                    }
                    serde_json::json!({"ok":value})
                }
                Err(error) => serde_json::json!({"err":{"code":error.code,"status":error.status}}),
            });
        }
        runtime.block_on(revoke_team_autofill_for_profile(&state, None));
    }
    fn ids() -> (String, String, String, String) {
        (
            uuid::Uuid::now_v7().to_string(),
            uuid::Uuid::now_v7().to_string(),
            uuid::Uuid::now_v7().to_string(),
            uuid::Uuid::now_v7().to_string(),
        )
    }

    #[test]
    fn team_fill_envelopes_accept_only_the_exact_action_contract() {
        let (profile, credential, revision, run) = ids();
        let base = serde_json::json!({
            "id": profile,
            "tab_id": "tab-1",
            "expected_run_id": run,
            "team_credential": {
                "id": credential,
                "revision": revision,
                "site": "https://example.invalid/login"
            }
        });

        let mut prepare = base.clone();
        prepare["command"] = serde_json::json!({"action":"prepare", "credential_id":credential});
        assert_eq!(team_fill_envelope(&prepare).unwrap().3, "prepare");
        assert_eq!(
            team_credential_fields(&prepare).unwrap(),
            (credential.clone(), revision.clone(), "https://example.invalid/login".into())
        );

        let mut use_request = base.clone();
        use_request["command"] = serde_json::json!({
            "action":"use",
            "grant_id":uuid::Uuid::now_v7().to_string(),
            "request_id":uuid::Uuid::now_v7().to_string(),
            "confirmed":true
        });
        assert_eq!(team_fill_envelope(&use_request).unwrap().3, "use");

        let mut revoke = base.clone();
        revoke["command"] = serde_json::json!({"action":"revoke", "grant_id":uuid::Uuid::now_v7().to_string()});
        assert_eq!(team_fill_envelope(&revoke).unwrap().3, "revoke");

        let mut extra_command_key = prepare.clone();
        extra_command_key["command"]["password"] = serde_json::json!("not-a-secret");
        assert_eq!(
            team_fill_envelope(&extra_command_key).unwrap_err().code.as_deref(),
            Some("cred.fillArguments")
        );

        let mut extra_credential_key = prepare;
        extra_credential_key["team_credential"]["password"] = serde_json::json!("not-a-secret");
        assert_eq!(
            team_credential_fields(&extra_credential_key).unwrap_err().code.as_deref(),
            Some("cred.fillArguments")
        );
    }

    #[test]
    fn a_team_grant_is_bound_to_profile_record_revision_site_run_tab_and_lease() {
        let (profile, credential, revision, run) = ids();
        let context = TeamCredentialFillContext {
            profile_id: profile.clone(),
            tab_id: "tab-1".into(),
            run_id: run.clone(),
            credential_id: credential.clone(),
            revision: revision.clone(),
            site: "https://example.invalid/login".into(),
        };
        let grant = TeamAutofillGrant {
            grant_id: uuid::Uuid::now_v7().to_string(),
            profile_id: profile.clone(),
            token: "a".repeat(64),
            lock_token: "b".repeat(64),
            credential_id: credential.clone(),
            revision: revision.clone(),
            site: "https://example.invalid/login".into(),
            run_id: run.clone(),
            tab_id: "tab-1".into(),
            expires: std::time::Instant::now() + TEAM_AUTOFILL_TTL,
        };
        assert!(team_grant_matches(&grant, &context, &"b".repeat(64)));
        assert!(!team_grant_matches(&grant, &context, &"c".repeat(64)));
        let mut changed = context;
        changed.revision = uuid::Uuid::now_v7().to_string();
        assert!(!team_grant_fields_match(&grant, &changed));
    }
}

pub struct Recovering {
    pub email: String,
    pub raw: [u8; 32],
}

/// A failed call, in the same shape the browser transport produces.
///
/// `status` is 0 for failures that never reached the server, which the UI
/// distinguishes because "your session expired" and "this machine cannot reach
/// the server" send an operator to completely different places.
#[derive(Debug, Serialize)]
pub struct ApiErr {
    pub status: u16,
    pub body: serde_json::Value,
    pub message: String,
    /// A stable name for the failures this process produces itself, so the
    /// interface can say them in the operator's language. The message stays as
    /// the fallback: an untranslated sentence beats a bare code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

impl From<crate::agent::AgentError> for ApiErr {
    fn from(e: crate::agent::AgentError) -> Self {
        // Status 0 is "never reached a server", which is exactly what an agent
        // failure is from the interface's point of view.
        match e {
            crate::agent::AgentError::NotRunning => ApiErr::coded(
                "err.agentDown",
                "The local service is reconnecting automatically. Saved environments are kept.",
            ),
            // A refusal the agent gave a name to keeps it, so the window can
            // say it in the operator's language instead of passing on an
            // English sentence written in Rust.
            crate::agent::AgentError::Refused { message, code } => {
                ApiErr { code, ..ApiErr::local(message) }
            }
            other => ApiErr::local(other.to_string()),
        }
    }
}

impl ApiErr {
    pub(crate) fn local(message: impl Into<String>) -> Self {
        Self {
            status: 0,
            body: serde_json::Value::Null,
            message: message.into(),
            code: None,
        }
    }

    pub(crate) fn coded(code: &'static str, message: impl Into<String>) -> Self {
        Self { code: Some(code.to_string()), ..Self::local(message) }
    }
}

type R<T> = Result<T, ApiErr>;

// ---------------------------------------------------------------------------
// transport
// ---------------------------------------------------------------------------

pub(crate) enum Body {
    None,
    Json(serde_json::Value),
}

impl AppState {
    pub(crate) fn server_url(&self) -> R<String> {
        self.settings
            .lock()
            .unwrap()
            .server_url
            .clone()
            .ok_or_else(|| ApiErr::local("No server configured yet."))
    }

    /// Whether the server is holding no organisation key for this account.
    ///
    /// Its own request rather than `call`, and the reason is the timeout. This
    /// is asked from `shell_state`, which is the first thing the window calls
    /// and the thing it waits on before drawing anything — so a server that has
    /// gone away would hold the splash screen for the client's full twenty
    /// seconds before the person could reach the button that says "work without
    /// an account". Five, and an unanswered question is treated as "no", which
    /// leaves the screen saying the thing that is true either way.
    async fn key_withheld(&self) -> bool {
        let (Ok(base), Some(token)) = (self.server_url(), self.session.token()) else {
            return false;
        };
        let res = self
            .http
            .get(format!("{base}/v1/me"))
            .bearer_auth(token)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await;
        let Ok(res) = res else { return false };
        // The same treatment `call` gives a dead session: drop it here rather
        // than let every later request rediscover it.
        if res.status() == reqwest::StatusCode::UNAUTHORIZED {
            self.session.clear();
            clear_team_autofill_agents_after_session_loss(self).await;
            return false;
        }
        let Ok(body) = res.json::<serde_json::Value>().await else {
            return false;
        };
        // Absent — an older server — is not "withheld". Being wrong in that
        // direction offers a password that works; the other direction tells
        // somebody to wait for a colleague who has nothing to do.
        body.get("has_org_key").and_then(|v| v.as_bool()) == Some(false)
    }

    /// The organisation key, from memory or from the keychain.
    ///
    /// Lazy: the first command that needs it pays for the keychain read, and
    /// nothing on the startup path does.
    pub(crate) fn org_key(&self) -> Option<[u8; 32]> {
        if let Some(key) = *self.org_key.lock().unwrap() {
            return Some(key);
        }
        if !self.settings.lock().unwrap().remember_org_key {
            return None;
        }
        let found = self.session.load_org_key()?;
        *self.org_key.lock().unwrap() = Some(found);
        Some(found)
    }

    fn machine_id(&self) -> String {
        self.settings.lock().unwrap().machine_id.clone()
    }

    /// One request. Locks are taken and released before any `.await`, because a
    /// guard held across a suspension point would make the future non-Send and,
    /// worse, could deadlock two commands issued from the same click.
    pub(crate) async fn call<T: serde::de::DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Body,
        authenticated: bool,
    ) -> R<T> {
        let base = self.server_url()?;
        let token = if authenticated {
            match self.session.token() {
                Some(t) => Some(t),
                // Fail here rather than sending an anonymous request: the server
                // would answer 401 and the UI would report an expired session,
                // when in fact we never had one.
                None => return Err(unauthenticated()),
            }
        } else {
            None
        };

        self.call_to(&base,token.as_deref(),method,path,body).await
    }

    /// Uses the same transport with a destination/session captured before a
    /// multi-step import. Signing into another team cannot redirect its writes.
    pub(crate) async fn call_to<T: serde::de::DeserializeOwned>(
        &self, base: &str, token: Option<&str>, method: reqwest::Method,
        path: &str, body: Body,
    ) -> R<T> {
        let mut req = self.http.request(method, format!("{base}{path}"));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Body::Json(v) = body {
            req = req.json(&v);
        }

        let res = req.send().await.map_err(|e| {
            ApiErr::local(if e.is_connect() || e.is_timeout() {
                format!("Cannot reach {base}. Check the address and your network.")
            } else {
                format!("Request failed: {e}")
            })
        })?;

        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);

        if !status.is_success() {
            // A dead session is dropped immediately. Keeping it would produce a
            // wall of identical failures on every subsequent poll.
            if status == reqwest::StatusCode::UNAUTHORIZED && self.session.token().as_deref() == token {
                self.session.clear();
                clear_team_autofill_agents_after_session_loss(self).await;
            }
            // A policy refusal names its reason; the interface has a sentence
            // for it. Everything else stays a status the interface describes.
            let code = if parsed.get("error").and_then(|v| v.as_str()) == Some("refused") {
                match parsed.get("reason").and_then(|v| v.as_str()) {
                    Some("ip_not_allowed") => Some("err.ipNotAllowed"),
                    Some("step_up_required") => Some("err.stepUpRequired"),
                    Some("totp_enrolment_required") => Some("err.totpEnrolmentRequired"),
                    Some("proxy_not_yours") => Some("err.proxyNotYours"),
                    Some("persona_not_yours") => Some("err.personaNotYours"),
                    // Recovery and owner hand-over (server recovery.rs, docs/25).
                    Some("wrong_password") => Some("err.wrongPassword"),
                    Some("totp_required") => Some("err.totpRequired"),
                    Some("wrong_code") => Some("err.wrongCode"),
                    Some("too_many_attempts") => Some("err.recoveryTooMany"),
                    Some("recovery_closed") => Some("err.recoveryClosed"),
                    Some("recovery_not_ready") => Some("err.recoveryNotReady"),
                    Some("wrong_answer") => Some("err.recoveryKeyWrong"),
                    Some("not_an_admin") => Some("err.notAnAdmin"),
                    Some("not_let_in") => Some("err.notLetIn"),
                    _ => None,
                }
            } else {
                None
            };
            return Err(ApiErr {
                status: status.as_u16(),
                body: parsed,
                message: format!("Request failed ({status})."),
                code: code.map(str::to_string),
            });
        }

        // 204 and other empty successes still have to satisfy T, which is `()`
        // for those endpoints.
        if text.trim().is_empty() {
            return serde_json::from_str("null").map_err(|e| ApiErr::local(e.to_string()));
        }
        serde_json::from_value(parsed).map_err(|e| {
            ApiErr::local(format!(
                "The server answered in a shape this version does not understand: {e}"
            ))
        })
    }
}

fn unauthenticated() -> ApiErr {
    ApiErr {
        status: 401,
        body: serde_json::json!({ "error": "unauthenticated" }),
        message: "Not signed in.".into(),
        code: Some("err.notSignedIn".to_string()),
    }
}

// ---------------------------------------------------------------------------
// settings & session
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct Shell {
    /// The agent's `core_download` block, passed through verbatim. None until
    /// the agent has answered once; a shell that has never asked and a download
    /// that has never started look the same to the user and should.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_download: Option<serde_json::Value>,
    pub server_url: Option<String>,
    pub machine_name: String,
    pub signed_in: bool,
    /// Lets the UI say "desktop" where the browser build has to stay vague.
    pub native: bool,
    /// `"local"` or `"team"`.
    ///
    /// Local is the default and the whole product for one person: no account,
    /// no server, no database. A sign-in screen appears only once there is a
    /// server to sign in to — asking for a password with nothing to check it
    /// against was the shape of the first version and it was wrong.
    pub mode: &'static str,
    /// Whether the local daemon answered. Nothing can be launched without it.
    pub agent_ready: bool,
    pub front_proxy_enabled: bool,
    /// Whether a browser is installed. Separate from `agent_ready` because the
    /// application is one download and the browser is another, and somebody who
    /// took the first and not the second has an app that works up to the moment
    /// they press Launch.
    pub core_ready: bool,
    /// The agent's own sentence about why not, when it has one.
    pub core_problem: Option<String>,
    /// A core is installed but it is a different Chrome from the one this
    /// version claims to be: `{ have, need }`. core_ready is false with it.
    pub core_outdated: Option<serde_json::Value>,
    /// The right Chrome, an older Fury build of it: `{ have, need }`, with
    /// `have` null when the release was never recorded. core_ready stays true.
    pub core_stale: Option<serde_json::Value>,
    /// This build, for the About panel and for any bug report that follows it.
    pub version: &'static str,

    /// Whether this process holds the organisation key.
    ///
    /// A session survives a restart — the token is in the keychain — and the
    /// key deliberately does not: it lives in memory for exactly as long as the
    /// process. So "signed in" and "able to decrypt" are different states, and
    /// the second one has to be visible, or the application comes back looking
    /// signed in and quietly unable to open anything.
    pub org_key_ready: bool,
    /// Who signed in last, so unlocking asks for one field instead of two.
    pub last_email: Option<String>,
    /// The server this installation was last pointed at, whether or not it is
    /// pointed at one now. What makes "work without an account" a door rather
    /// than a trapdoor: the way back is one button that already knows the
    /// address, instead of a first-run screen asking for it.
    pub last_server: Option<String>,
    /// Signed in, holding no key, and there is no key on the server to hold.
    ///
    /// The other half of `org_key_ready`, and the reason it is not enough on its
    /// own: "this process has no key" covers two people. One turned off
    /// remembering it and needs to type a password. The other enrolled with an
    /// invitation and has not been handed the key yet — for them a password is
    /// not a slower way in, it is no way in at all, and the screen offered them
    /// one anyway. They typed it, it was right, and they arrived back at the
    /// same box. Reported from the machine somebody was trying to join on.
    pub awaiting_key: bool,
}

/// Does this action go to the local store, or to the server?
///
/// The question used to be "what mode is the shell in", which was the same
/// question while the list showed one world at a time. It is not the same
/// question any more: connected to a server, the list carries both, and a row
/// from this machine must be launched, edited and deleted here no matter what
/// the shell is connected to.
///
/// `origin` comes back from the interface, on the row the person clicked. When
/// it is absent -- an older caller, or an action that is not about one
/// particular profile -- the mode decides, which is exactly the previous
/// behaviour.
fn local_for(state: &AppState, origin: Option<&str>) -> bool {
    local_for_mode(mode_of(state), origin)
}

fn local_for_mode(mode: &str, origin: Option<&str>) -> bool {
    match origin {
        Some("local") => true,
        Some("team") | Some("shared") => false,
        _ => mode == "local",
    }
}

fn mode_of(state: &AppState) -> &'static str {
    if state.settings.lock().unwrap().server_url.is_some() {
        "team"
    } else {
        "local"
    }
}

/// Ask the agent to fetch the browser and install it.
///
/// Returns as soon as the download has started; progress arrives in
/// `shell_state`, which the window already polls. A command that waited would
/// hold the UI for the length of a 134 MB download.
#[tauri::command]
pub async fn download_core(_state: State<'_, AppState>) -> Result<(), ApiErr> {
    crate::agent::ensure_running().await.map_err(ApiErr::from)?;
    crate::agent::call::<serde_json::Value>("core.download", serde_json::json!({}))
        .await
        .map(|_| ())
        .map_err(ApiErr::from)
}

/// Native IPC only. No arbitrary method or download URL enters this boundary.
#[tauri::command]
pub async fn device_host(action:String, config:Option<serde_json::Value>) -> R<serde_json::Value> {
    let method=match action.as_str(){"get"=>"deviceHost.get","nodes"=>"deviceHost.nodes",
        "check"=>"deviceHost.check","save"=>"deviceHost.save",_=>return Err(ApiErr::coded("deviceHost.invalid","deviceHost.invalid"))};
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call(method,config.unwrap_or(serde_json::json!({}))).await?)
}

#[tauri::command]
pub async fn devices(action:String,params:serde_json::Value)->R<serde_json::Value>{
    if !["list","create","start","stop","recover","delete","call"].contains(&action.as_str()){
        return Err(ApiErr::coded("device.invalid","device.invalid"));
    }
    if action=="call" && !["status","screenshot","tap","swipe","key","rotate","text"].contains(&params["command"]["action"].as_str().unwrap_or("")){
        return Err(ApiErr::coded("device.invalid","device.invalid"));
    }
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call(&format!("devices.{action}"),params).await?)
}

#[tauri::command]
pub async fn device_install(app:tauri::AppHandle,id:String,generation:String)->R<Option<serde_json::Value>>{
    use tokio::io::{AsyncReadExt,AsyncSeekExt};use sha2::{Digest,Sha256};use base64::Engine;
    let Some(path)=crate::file_picker::choose(app,crate::file_picker::Kind::AndroidApk,None).await? else{return Ok(None);};
    let mut file=tokio::fs::File::open(path).await.map_err(|_|ApiErr::coded("device.apkInvalid","device.apkInvalid"))?;
    let meta=file.metadata().await.map_err(|_|ApiErr::coded("device.apkInvalid","device.apkInvalid"))?;
    if !meta.is_file() || !(1..=512*1024*1024).contains(&meta.len()){return Err(ApiErr::coded("device.apkInvalid","device.apkInvalid"));}
    let mut buffer=vec![0;1024*1024];let mut hash=Sha256::new();
    loop{let n=file.read(&mut buffer).await.map_err(|e|ApiErr::local(e.to_string()))?;if n==0{break;}hash.update(&buffer[..n]);}
    file.seek(std::io::SeekFrom::Start(0)).await.map_err(|e|ApiErr::local(e.to_string()))?;
    let send=|command:serde_json::Value|{let params=serde_json::json!({"id":id,"generation":generation,"command":command});async move{crate::agent::call("devices.call",params).await}};
    let result=async{
        send(serde_json::json!({"action":"install_begin","size":meta.len(),"sha256":format!("{:x}",hash.finalize())})).await?;
        loop{let n=file.read(&mut buffer).await.map_err(|e|ApiErr::local(e.to_string()))?;if n==0{break;}
            send(serde_json::json!({"action":"install_chunk","data":base64::engine::general_purpose::STANDARD.encode(&buffer[..n])})).await?;
        }
        Ok::<_,ApiErr>(Some(send(serde_json::json!({"action":"install_finish"})).await?))
    }.await;
    if result.is_err(){let _=send(serde_json::json!({"action":"install_cancel"})).await;}
    result
}

#[tauri::command]
pub async fn core_versions(action: String, version: Option<String>, path: Option<String>) -> R<serde_json::Value> {
    let method=match action.as_str(){
        "list"=>"core.versions","install"=>"core.installVersion","remove"=>"core.removeVersion",
        "status"=>"core.downloadStatus","cancel"=>"core.cancelDownload",
        _=>return Err(ApiErr::coded("core.invalid","core.invalid")),
    };
    Ok(crate::agent::call(method,serde_json::json!({"version":version,"path":path})).await?)
}

#[tauri::command]
pub async fn profile_core(action:String,id:String,version:Option<String>,ack:Option<bool>) -> R<serde_json::Value> {
    let method=match action.as_str(){"status"=>"core.profileStatus","switch"=>"core.switchProfile","restore"=>"core.restoreProfile","keep"=>"core.keepProfile",_=>return Err(ApiErr::coded("core.invalid","core.invalid"))};
    Ok(crate::agent::call(method,serde_json::json!({"id":id,"version":version,"ack":ack.unwrap_or(false)})).await?)
}

#[tauri::command]
pub async fn choose_core_archive(app: tauri::AppHandle) -> R<Option<String>> {
    crate::file_picker::choose(app, crate::file_picker::Kind::CoreArchive, None).await
}

#[tauri::command]
pub async fn shell_state(state: State<'_, AppState>) -> Result<Shell, ApiErr> {
    let mode = mode_of(&state);
    // Started on demand rather than announced as missing: telling someone to
    // open a terminal would make the desktop app useless to the people it is
    // for.
    let mut agent_ready = crate::agent::ensure_running().await.is_ok();

    // Asked once, here, rather than discovered on the first launch attempt.
    // A missing core is a five-minute fix and a confusing failure, and the
    // order those happen in is the whole difference.
    let mut core_download = None;
    let mut front_proxy_enabled = false;
    let mut core_outdated = None;
    let mut core_stale = None;
    let (core_ready, core_problem) = if agent_ready {
        match crate::agent::call::<serde_json::Value>("status", serde_json::json!({})).await {
            Ok(v) => (
                {
                    // Carried through untouched. The shell decides what to draw
                    // from it, and a struct here would be a third place that has
                    // to learn about every new field.
                    core_download = v.get("core_download").cloned();
                    front_proxy_enabled = v.get("front_proxy_enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                    core_outdated = v.get("core_outdated").filter(|o| !o.is_null()).cloned();
                    core_stale = v.get("core_stale").filter(|o| !o.is_null()).cloned();
                    v.get("core").map(|c| !c.is_null()).unwrap_or(false)
                },
                v.get("core_problem")
                    .and_then(|p| p.as_str())
                    .map(str::to_string),
            ),
            // The agent answered the socket and not this call. Not worth a
            // second warning bar — agent_ready is already false-ish territory.
            Err(_) => { agent_ready = false; (true, None) },
        }
    } else {
        (true, None)
    };

    // Both settings fields in one lock, released before the struct is built.
    //
    // Two `settings.lock()` calls inside a single struct literal deadlocked:
    // the temporaries a struct literal creates live until the end of the whole
    // expression, so the first guard was still held when the second asked for
    // the same non-reentrant mutex. The application started, drew its window,
    // and never left the splash — the first call it makes never returned.
    let (server_url, last_email, last_server) = {
        let s = state.settings.lock().unwrap();
        (s.server_url.clone(), s.last_email.clone(), s.last_server.clone())
    };
    let org_key_ready = state.org_key().is_some();

    // Asked of the server only in the one state where the answer changes what
    // the screen says: signed in, and holding nothing. Everywhere else it is
    // decided locally and this poll — which runs every five seconds — makes no
    // request at all.
    let awaiting_key =
        !org_key_ready && state.session.is_signed_in() && state.key_withheld().await;

    Ok(Shell {
        server_url,
        machine_name: settings::machine_name(),
        // Read after the call above, which drops the session if the server says
        // it is dead.
        signed_in: state.session.is_signed_in(),
        native: true,
        mode,
        agent_ready,
        front_proxy_enabled,
        core_download,
        core_ready,
        core_problem,
        core_outdated,
        core_stale,
        version: env!("CARGO_PKG_VERSION"),
        org_key_ready,
        last_email,
        last_server,
        awaiting_key,
    })
}

/// Forgets the server and returns to working locally.
///
/// The session is revoked on the way out — leaving a live one behind on a
/// server the operator has walked away from is the same defect as a sign-out
/// that does not sign out.
#[tauri::command]
pub async fn disconnect_server(state: State<'_, AppState>) -> Result<Shell, ApiErr> {
    if state.session.is_signed_in() {
        let _ = logout(state.clone()).await;
    }
    {
        let mut s = state.settings.lock().unwrap();
        s.server_url = None;
        s.save(&state.config_dir)
            .map_err(|e| ApiErr::local(format!("Could not save settings: {e}")))?;
    }
    shell_state(state).await
}

/// Points this installation at a server, after checking something is there.
///
/// The check is what makes the setup screen worth having: a typo'd host
/// otherwise surfaces as a failed sign-in, which reads as "wrong password".
#[tauri::command]
pub async fn set_server(state: State<'_, AppState>, url: String) -> R<Shell> {
    let normalised = settings::normalise_server_url(&url).map_err(ApiErr::local)?;

    // /v1/me with no token. A Fury server answers exactly 401 with
    // {"error":"unauthenticated"} — see server/src/error.rs. Checking for that
    // pair rather than "some JSON with an error key" matters: half the APIs on
    // the internet return an error object, and accepting one of those here would
    // save an address that fails much later, during sign-in, where it reads as a
    // wrong password.
    let probe = state
        .http
        .get(format!("{normalised}/v1/me"))
        .send()
        .await
        .map_err(|e| {
            ApiErr::local(if e.is_connect() || e.is_timeout() {
                format!("Nothing answered at {normalised}.")
            } else {
                format!("Could not reach {normalised}: {e}")
            })
        })?;

    let status = probe.status();
    let body: Option<serde_json::Value> = probe
        .text()
        .await
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());

    let looks_like_fury = status == reqwest::StatusCode::UNAUTHORIZED
        && body
            .as_ref()
            .and_then(|v| v.get("error"))
            .and_then(serde_json::Value::as_str)
            == Some("unauthenticated");

    if !looks_like_fury {
        return Err(ApiErr::local(format!(
            "{normalised} answered ({status}) but does not look like a Fury server."
        )));
    }

    {
        let mut s = state.settings.lock().unwrap();
        s.server_url = Some(normalised.clone());
        s.last_server = Some(normalised.clone());
        s.save(&state.config_dir)
            .map_err(|e| ApiErr::local(format!("Could not save settings: {e}")))?;
    }
    // Rebinding also swaps in whatever token was stored for this server.
    state.session.bind(&normalised);

    shell_state(state).await
}

#[derive(Serialize, Deserialize)]
pub struct Me {
    pub user_id: String,
    pub email: String,
    pub org_id: String,
    pub role: String,
    /// Absent from servers before 0.4.2, which is itself the answer: older.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_version: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct LoginOk {
    #[serde(default)]
    token: String,
    wrapped_private_key: String,
    kdf_salt: String,
    wrapped_ork: Option<String>,
    #[serde(default)]
    ork_generation: Option<i32>,
    /// The organisation requires a second factor and this account has none
    /// yet. The sign-in went through; the interface leads to enrolment.
    #[serde(default)]
    must_enrol_totp: bool,
}

/// What a sign-in attempt came back with: an identity, or a request for the
/// code first.
#[derive(Serialize)]
pub struct LoginOutcome {
    pub me: Option<Me>,
    /// Present when the server wants a TOTP code before it issues a session.
    /// Hand it back with the code through `login_totp`.
    pub challenge: Option<String>,
    pub must_enrol_totp: bool,
}

#[tauri::command]
pub async fn login(state: State<'_, AppState>, email: String, password: String) -> R<LoginOutcome> {
    let (machine_name, machine_id) = {
        let s = state.settings.lock().unwrap();
        (settings::machine_name(), s.machine_id.clone())
    };
    let body = serde_json::json!({
        "email": email,
        "password": password,
        "machine_name": machine_name,
        // What the server measures "a new device" against: settings.rs mints
        // it once per installation.
        "machine_id": machine_id,
    });

    let raw: serde_json::Value = state
        .call(reqwest::Method::POST, "/v1/auth/login", Body::Json(body), false)
        .await?;

    // Half a sign-in: the password was right and the organisation wants a code.
    if raw.get("second_factor").and_then(|v| v.as_str()) == Some("totp") {
        return Ok(LoginOutcome {
            me: None,
            challenge: raw.get("challenge").and_then(|v| v.as_str()).map(str::to_string),
            must_enrol_totp: false,
        });
    }
    let ok: LoginOk = serde_json::from_value(raw).map_err(|e| ApiErr::local(format!("unexpected login reply: {e}")))?;
    let must_enrol = ok.must_enrol_totp;
    let me = finish_login(&state, ok, &email, &password).await?;
    Ok(LoginOutcome { me: Some(me), challenge: None, must_enrol_totp: must_enrol })
}

/// The second half of a sign-in: the code for the challenge `login` returned.
/// The password comes again because the organisation key is unwrapped from it,
/// and it existed in this process only for the duration of the first call.
#[tauri::command]
pub async fn login_totp(state: State<'_, AppState>, email: String, password: String, challenge: String, code: String) -> R<LoginOutcome> {
    let body = serde_json::json!({ "challenge": challenge, "code": code });
    let ok: LoginOk = state
        .call(reqwest::Method::POST, "/v1/auth/login/totp", Body::Json(body), false)
        .await?;
    let me = finish_login(&state, ok, &email, &password).await?;
    Ok(LoginOutcome { me: Some(me), challenge: None, must_enrol_totp: false })
}

pub(crate) async fn finish_login(state: &State<'_, AppState>, ok: LoginOk, email: &str, password: &str) -> R<Me> {
    let base = state.server_url()?;
    let token = if ok.token.is_empty() {state.session.token().ok_or_else(unauthenticated)?} else {ok.token.clone()};
    // Resolve the organization using this exact reply's token, before keeping
    // it or opening key material. The previous account is not its identity.
    let identity: Me = state.call_to(&base, Some(&token), reqwest::Method::GET, "/v1/me", Body::None).await?;
    // Never backwards for the same organization on the same server. Before the token
    // is kept: a sign-in that is refused must not leave a session behind.
    {
        let seen = state.settings.lock().unwrap().seen_generation_for(&identity.org_id);
        if let Some(g) = ok.ork_generation {
            if g < seen {
                return Err(ApiErr::coded(
                    "err.staleOrgKey",
                    format!(
                        "This server offered organisation key generation {g}, but this machine \
                         has already used {seen}. Refusing — a key that goes backwards is one \
                         somebody else may still hold."
                    ),
                ));
            }
        }
    }

    if !ok.token.is_empty() {state.session.store(&ok.token);}

    // Unwrap the organisation key while the password is still in hand — it is
    // the only moment it exists in this process. A failure here is not fatal to
    // signing in: someone whose key has not been handed over yet still has an
    // account, and should be able to see the team rather than a login error.
    {
        let mut settings = state.settings.lock().unwrap();
        settings.bind_generation_org(&base, &identity.org_id);
        settings.last_email = Some(email.to_string());
        let _ = settings.save(&state.config_dir);
    }

    // Waiting to be let in: the one state where the verification code is
    // shown, and the password is in hand to open our own key for it. Costs a
    // second key derivation, so only here.
    if ok.wrapped_ork.is_none() {
        match crypto::own_public_key(password, &ok.kdf_salt, &ok.wrapped_private_key) {
            Ok(key) => {
                let mut s = state.settings.lock().unwrap();
                if let Some(server) = s.server_url.clone() {
                    s.own_public_key = Some(settings::OwnPublicKey { server, email: email.to_string(), key });
                    let _ = s.save(&state.config_dir);
                }
            }
            Err(e) => tracing::warn!(error = %e, "could not open our own key for the verification code"),
        }
    }

    match crypto::unlock_org_key(password, &ok.kdf_salt, &ok.wrapped_private_key, ok.wrapped_ork.as_deref()) {
        Ok(key) => {
            *state.org_key.lock().unwrap() = key;
            if let Some(k) = key.as_ref() {
                if state.settings.lock().unwrap().remember_org_key {
                    state.session.store_org_key(k);
                }
            }
            if let Some(g) = ok.ork_generation {
                let mut s = state.settings.lock().unwrap();
                if s.accept_generation(g) {
                    let _ = s.save(&state.config_dir);
                }
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "signed in without the organisation key");
            *state.org_key.lock().unwrap() = None;
        }
    }

    Ok(identity)
}

// ---- account recovery and owner hand-over (docs/25) ------------------------
//
// The server cannot reset a password: the private key is wrapped under it and
// a new one would open nothing. A recovery code is a second lock on the same
// key, made here and shown once. Everything that touches the code or the key
// runs in this file and nothing of either reaches the webview, except the
// printed code itself at the one moment the person has to write it down.

/// Has this account a recovery key, and is anyone trying to use it.
#[tauri::command]
pub async fn recovery_status(state: State<'_, AppState>) -> R<serde_json::Value> {
    let v: serde_json::Value = state.call(reqwest::Method::GET, "/v1/me/recovery", Body::None, true).await?;
    Ok(serde_json::json!({ "has_key": v["has_key"], "created_at": v["created_at"], "pending": v["pending"] }))
}

/// Make or replace the recovery key. Returns the printed code, once.
#[tauri::command]
pub async fn recovery_create(state: State<'_, AppState>, password: String, totp_code: Option<String>) -> R<String> {
    let v: serde_json::Value = state.call(reqwest::Method::GET, "/v1/me/recovery", Body::None, true).await?;
    let field = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let secret = crypto::open_own_private_key(&password, &field("kdf_salt"), &field("wrapped_private_key"), &field("public_key"))
        .map_err(|_| ApiErr::coded("err.wrongPassword", "That is not the password of this account."))?;
    let (printed, mut material) = crypto::new_recovery(&secret).map_err(|e| ApiErr::local(e.to_string()))?;
    material["password"] = serde_json::json!(password);
    material["totp_code"] = serde_json::json!(totp_code.filter(|c| !c.trim().is_empty()));
    let _: serde_json::Value = state.call(reqwest::Method::POST, "/v1/me/recovery", Body::Json(material), true).await?;
    Ok(printed)
}

/// End a recovery attempt: one's own from a live session, or a team member's
/// as owner or admin.
#[tauri::command]
pub async fn recovery_cancel(state: State<'_, AppState>, id: String) -> R<serde_json::Value> {
    state.call(reqwest::Method::POST, &format!("/v1/recovery/{id}/cancel"), Body::Json(serde_json::json!({})), true).await
}

/// The team's open recovery attempts, for the owner and admins.
#[tauri::command]
pub async fn org_recoveries(state: State<'_, AppState>) -> R<serde_json::Value> {
    state.call(reqwest::Method::GET, "/v1/org/recovery", Body::None, true).await
}

/// Make an admin the owner of the team; the caller becomes an admin.
#[tauri::command]
pub async fn hand_over_ownership(state: State<'_, AppState>, user_id: String, password: String, totp_code: Option<String>) -> R<serde_json::Value> {
    state
        .call(
            reqwest::Method::POST,
            "/v1/org/owner",
            Body::Json(serde_json::json!({
                "user_id": user_id,
                "password": password,
                "totp_code": totp_code.filter(|c| !c.trim().is_empty()),
            })),
            true,
        )
        .await
}

fn recovery_handle(state: &State<'_, AppState>) -> R<serde_json::Value> {
    let s = state.settings.lock().unwrap();
    let p = s
        .pending_recovery
        .as_ref()
        .ok_or_else(|| ApiErr::coded("err.recoveryClosed", "There is no recovery under way."))?;
    Ok(serde_json::json!({ "request": p.request, "secret": p.secret }))
}

fn forget_recovery(state: &State<'_, AppState>) {
    *state.recovery.lock().unwrap() = None;
    let mut s = state.settings.lock().unwrap();
    s.pending_recovery = None;
    let _ = s.save(&state.config_dir);
}

/// Begin, or resume, recovering an account: the address and the code as typed.
///
/// An attempt already open on this machine for the same server and address is
/// resumed rather than restarted, so a 24-hour wait is not reset by closing
/// the app. Answers with the second step the server chose.
#[tauri::command]
pub async fn recovery_start(state: State<'_, AppState>, email: String, code: String, lang: String) -> R<serde_json::Value> {
    let raw = fury_shared::recovery::parse(&code)
        .map_err(|_| ApiErr::coded("err.recoveryCodeFormat", "That is not a recovery key: it has 52 letters and digits in groups of four."))?;
    let email = email.trim().to_string();
    let server = state.settings.lock().unwrap().server_url.clone().unwrap_or_default();
    *state.recovery.lock().unwrap() = Some(Recovering { email: email.clone(), raw });

    let resumable = {
        let s = state.settings.lock().unwrap();
        s.pending_recovery.as_ref().is_some_and(|p| p.server == server && p.email.eq_ignore_ascii_case(&email))
    };
    if resumable {
        let handle = recovery_handle(&state)?;
        match state.call::<serde_json::Value>(reqwest::Method::POST, "/v1/auth/recover/status", Body::Json(handle), false).await {
            Ok(v) => return Ok(v),
            Err(_) => {
                let mut s = state.settings.lock().unwrap();
                s.pending_recovery = None;
                let _ = s.save(&state.config_dir);
            }
        }
    }

    let (machine_name, machine_id) = {
        let s = state.settings.lock().unwrap();
        (settings::machine_name(), s.machine_id.clone())
    };
    let auth = { use base64::Engine; base64::engine::general_purpose::STANDARD.encode(fury_shared::recovery::auth(&raw)) };
    let v: serde_json::Value = state
        .call(
            reqwest::Method::POST,
            "/v1/auth/recover/start",
            Body::Json(serde_json::json!({
                "email": email, "auth": auth, "machine_name": machine_name, "machine_id": machine_id, "lang": lang,
            })),
            false,
        )
        .await
        .map_err(|e| if e.status == 401 { ApiErr::coded("err.recoveryKeyWrong", "That key does not open this account.") } else { e })?;
    {
        let mut s = state.settings.lock().unwrap();
        s.pending_recovery = Some(settings::PendingRecovery {
            server,
            email,
            request: v["request"].as_str().unwrap_or_default().to_string(),
            secret: v["secret"].as_str().unwrap_or_default().to_string(),
        });
        let _ = s.save(&state.config_dir);
    }
    Ok(serde_json::json!({ "factor": v["factor"], "ready_at": v["ready_at"], "ready": false }))
}

/// Where the attempt stands. What the waiting screen polls.
#[tauri::command]
pub async fn recovery_poll(state: State<'_, AppState>) -> R<serde_json::Value> {
    let handle = recovery_handle(&state)?;
    let r = state.call(reqwest::Method::POST, "/v1/auth/recover/status", Body::Json(handle), false).await;
    if r.as_ref().is_err_and(|e| e.code.as_deref() == Some("err.recoveryClosed")) {
        forget_recovery(&state);
    }
    r
}

/// The second step's code: from the authenticator app, or from the letter.
#[tauri::command]
pub async fn recovery_verify(state: State<'_, AppState>, code: String) -> R<serde_json::Value> {
    let mut handle = recovery_handle(&state)?;
    handle["code"] = serde_json::json!(code.trim());
    let r = state.call(reqwest::Method::POST, "/v1/auth/recover/verify", Body::Json(handle), false).await;
    if r.as_ref().is_err_and(|e| e.code.as_deref() == Some("err.recoveryClosed")) {
        forget_recovery(&state);
    }
    r
}

#[derive(Serialize)]
pub struct Recovered {
    pub me: Me,
    /// The new recovery code, shown once: the one just used no longer works.
    pub code: String,
}

/// The last step: open the private key with the code, prove it, set the new
/// password, make the next recovery code, and sign in.
#[tauri::command]
pub async fn recovery_finish(state: State<'_, AppState>, password: String) -> R<Recovered> {
    let (email, raw) = {
        let r = state.recovery.lock().unwrap();
        let r = r
            .as_ref()
            .ok_or_else(|| ApiErr::coded("err.recoveryClosed", "There is no recovery under way."))?;
        (r.email.clone(), r.raw)
    };
    let handle = recovery_handle(&state)?;
    let m: serde_json::Value = state.call(reqwest::Method::POST, "/v1/auth/recover/material", Body::Json(handle.clone()), false).await?;
    let field = |k: &str| m[k].as_str().unwrap_or_default().to_string();
    let secret = crypto::open_with_recovery(&raw, &field("salt"), &field("wrapped_key"), &field("public_key"))
        .map_err(|_| ApiErr::coded("err.recoveryKeyWrong", "That key does not open this account."))?;
    let answer = crypto::answer_challenge(&secret, &field("challenge")).map_err(|e| ApiErr::local(e.to_string()))?;
    let (kdf_salt, wrapped_private_key) = crypto::rewrap_for_password(&password, &secret).map_err(|e| ApiErr::local(e.to_string()))?;
    let (printed, material) = crypto::new_recovery(&secret).map_err(|e| ApiErr::local(e.to_string()))?;
    let (machine_name, machine_id) = {
        let s = state.settings.lock().unwrap();
        (settings::machine_name(), s.machine_id.clone())
    };
    let mut body = handle;
    body["answer"] = serde_json::json!(answer);
    body["password"] = serde_json::json!(password);
    body["kdf_salt"] = serde_json::json!(kdf_salt);
    body["wrapped_private_key"] = serde_json::json!(wrapped_private_key);
    body["recovery"] = material;
    body["machine_name"] = serde_json::json!(machine_name);
    body["machine_id"] = serde_json::json!(machine_id);
    let raw_ok: serde_json::Value = state.call(reqwest::Method::POST, "/v1/auth/recover/finish", Body::Json(body), false).await?;
    forget_recovery(&state);
    let ok: LoginOk = serde_json::from_value(raw_ok).map_err(|e| ApiErr::local(e.to_string()))?;
    let me = finish_login(&state, ok, &email, &password).await?;
    Ok(Recovered { me, code: printed })
}

/// The recovery key as a text file in Downloads, with what it belongs to:
/// a code found in a drawer a year later has to say which server and which
/// account it opens. The window says not to leave it only on this computer.
#[tauri::command]
pub async fn save_recovery_file(state: State<'_, AppState>, code: String, email: String) -> R<String> {
    let server = state.settings.lock().unwrap().server_url.clone().unwrap_or_default();
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or_else(|| ApiErr::local("no home directory"))?;
    let dir = std::path::Path::new(&home).join("Downloads");
    std::fs::create_dir_all(&dir).map_err(|e| ApiErr::local(format!("Could not create {}: {e}", dir.display())))?;
    let host: String = server
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect();
    let path = dir.join(format!("fury-recovery-key-{host}.txt"));
    let text = format!(
        "Fury recovery key / Ключ восстановления Fury\n\n{code}\n\nServer / Сервер: {server}\nAccount / Аккаунт: {email}\n\n\
         Sign-in screen > \"Forgot password?\". Keep this away from the computer it was made on.\n\
         Экран входа > «Забыли пароль?». Храните не на том компьютере, где ключ создан.\n"
    );
    crate::private_file::write(&path, text.as_bytes()).map_err(|e| ApiErr::local(format!("Could not write {}: {e}", path.display())))?;
    Ok(path.display().to_string())
}

/// Give up on a recovery started on this machine.
#[tauri::command]
pub async fn recovery_abandon(state: State<'_, AppState>) -> R<()> {
    forget_recovery(&state);
    Ok(())
}

// ---- team security: the second factor, the policy, sessions, journals -----

#[tauri::command]
pub async fn totp_status(state: State<'_, AppState>) -> R<serde_json::Value> {
    state.call(reqwest::Method::GET, "/v1/me/totp", Body::None, true).await
}
#[tauri::command]
pub async fn totp_setup(state: State<'_, AppState>) -> R<serde_json::Value> {
    state.call(reqwest::Method::POST, "/v1/me/totp/setup", Body::Json(serde_json::json!({})), true).await
}
#[tauri::command]
pub async fn totp_confirm(state: State<'_, AppState>, code: String) -> R<serde_json::Value> {
    state.call(reqwest::Method::POST, "/v1/me/totp/confirm", Body::Json(serde_json::json!({ "code": code })), true).await
}
/// Marks this session as recently verified so that the sensitive actions
/// the organisation guards (docs/16 5.32) go through for the next ten minutes.
#[tauri::command]
pub async fn totp_verify(state: State<'_, AppState>, code: String) -> R<serde_json::Value> {
    state.call(reqwest::Method::POST, "/v1/me/totp/verify", Body::Json(serde_json::json!({ "code": code })), true).await
}
#[tauri::command]
pub async fn totp_disable(state: State<'_, AppState>, code: String) -> R<serde_json::Value> {
    state.call(reqwest::Method::DELETE, "/v1/me/totp", Body::Json(serde_json::json!({ "code": code })), true).await
}
#[tauri::command]
pub async fn org_security(state: State<'_, AppState>) -> R<serde_json::Value> {
    state.call(reqwest::Method::GET, "/v1/org/security", Body::None, true).await
}
#[tauri::command]
pub async fn set_org_security(state: State<'_, AppState>, policy: serde_json::Value) -> R<serde_json::Value> {
    state.call(reqwest::Method::PUT, "/v1/org/security", Body::Json(policy), true).await
}
#[tauri::command]
pub async fn login_events(state: State<'_, AppState>, before: Option<i64>, outcome: Option<String>, email: Option<String>) -> R<serde_json::Value> {
    let mut q = vec![];
    if let Some(b) = before { q.push(format!("before={b}")); }
    if let Some(o) = outcome.filter(|s| !s.is_empty()) { q.push(format!("outcome={}", urlencoding(&o))); }
    if let Some(e) = email.filter(|s| !s.is_empty()) { q.push(format!("email={}", urlencoding(&e))); }
    let path = if q.is_empty() { "/v1/audit/logins".to_string() } else { format!("/v1/audit/logins?{}", q.join("&")) };
    state.call(reqwest::Method::GET, &path, Body::None, true).await
}
#[tauri::command]
pub async fn sessions(state: State<'_, AppState>, all: bool) -> R<serde_json::Value> {
    let path = if all { "/v1/sessions?all=1" } else { "/v1/sessions" };
    state.call(reqwest::Method::GET, path, Body::None, true).await
}
#[tauri::command]
pub async fn revoke_session(state: State<'_, AppState>, id: String) -> R<serde_json::Value> {
    state.call(reqwest::Method::DELETE, &format!("/v1/sessions/{id}"), Body::None, true).await
}
#[tauri::command]
pub async fn revoke_member_sessions(state: State<'_, AppState>, user_id: String) -> R<serde_json::Value> {
    state.call(reqwest::Method::DELETE, &format!("/v1/org/members/{user_id}/sessions"), Body::None, true).await
}

/// Query-string escaping for the few characters an email or a filter can carry.
fn urlencoding(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// What an invitation code is for, before anyone types a password.
#[tauri::command]
pub async fn invitation(state: State<'_, AppState>, url: String, code: String) -> R<serde_json::Value> {
    // The server is not configured yet at this point — this is how someone
    // reaches a server for the first time — so the address comes in with the
    // call rather than from settings.
    let base = settings::normalise_server_url(&url).map_err(ApiErr::local)?;
    let sanitised: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let resp = state
        .http
        .get(format!("{base}/v1/auth/enroll/{sanitised}"))
        .send()
        .await
        .map_err(|e| ApiErr::local(format!("Could not reach {base}: {e}")))?;

    if resp.status() == 404 {
        return Err(ApiErr::local(
            "This invitation is not valid. It may have been used already, or expired.",
        ));
    }
    resp.json()
        .await
        .map_err(|e| ApiErr::local(format!("The server answered something unexpected: {e}")))
}

/// Send the six digits that confirm an invited address (server 0018). Before
/// anyone has an account, so the address comes with the call, as for
/// `invitation`. `lang` is the interface's, for the letter.
#[tauri::command]
pub async fn invitation_email(state: State<'_, AppState>, url: String, code: String, lang: String) -> R<serde_json::Value> {
    let base = settings::normalise_server_url(&url).map_err(ApiErr::local)?;
    let sanitised: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let resp = state
        .http
        .post(format!("{base}/v1/auth/enroll/{sanitised}/email"))
        .json(&serde_json::json!({ "lang": lang }))
        .send()
        .await
        .map_err(|e| ApiErr::local(format!("Could not reach {base}: {e}")))?;
    unauthenticated_answer(resp).await
}

/// The six digits in, a one-time proof out, which `enrol` then carries.
#[tauri::command]
pub async fn invitation_email_verify(
    state: State<'_, AppState>,
    url: String,
    code: String,
    email_code: String,
) -> R<serde_json::Value> {
    let base = settings::normalise_server_url(&url).map_err(ApiErr::local)?;
    let sanitised: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let resp = state
        .http
        .post(format!("{base}/v1/auth/enroll/{sanitised}/email/verify"))
        .json(&serde_json::json!({ "email_code": email_code }))
        .send()
        .await
        .map_err(|e| ApiErr::local(format!("Could not reach {base}: {e}")))?;
    unauthenticated_answer(resp).await
}

/// A pre-account call's answer: the body, or the server's own message with its
/// status, so the interface can tell "wrong code" from "expired".
async fn unauthenticated_answer(resp: reqwest::Response) -> R<serde_json::Value> {
    let status = resp.status().as_u16();
    let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
    if status == 404 {
        return Err(ApiErr::local(
            "This invitation is not valid. It may have been used already, or expired.",
        ));
    }
    if status >= 400 {
        return Err(ApiErr {
            status,
            message: body
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("The server refused.")
                .to_string(),
            body,
            code: None,
        });
    }
    Ok(body)
}

/// What a server says about itself before anyone signs in: open sign-ups, and
/// whether invited addresses are confirmed by email. An old server that does
/// not know the second answers without it, which reads as no.
#[tauri::command]
pub async fn server_info(state: State<'_, AppState>, url: String) -> R<serde_json::Value> {
    let base = settings::normalise_server_url(&url).map_err(ApiErr::local)?;
    let resp = state
        .http
        .get(format!("{base}/v1/server"))
        .send()
        .await
        .map_err(|e| ApiErr::local(format!("Could not reach {base}: {e}")))?;
    if !resp.status().is_success() {
        return Ok(serde_json::json!({}));
    }
    Ok(resp.json().await.unwrap_or(serde_json::json!({})))
}

/// Whether a server takes open sign-ups, asked before anyone has an account.
///
/// Unauthenticated on purpose: the launcher has to know whether to offer the
/// button, and an old server that has never heard of this endpoint answers 404 —
/// which reads as "no", correctly.
#[tauri::command]
pub async fn server_allows_signup(state: State<'_, AppState>, url: String) -> R<bool> {
    let base = settings::normalise_server_url(&url).map_err(ApiErr::local)?;
    let resp = state
        .http
        .get(format!("{base}/v1/server"))
        .send()
        .await
        .map_err(|e| ApiErr::local(format!("Could not reach {base}: {e}")))?;
    if !resp.status().is_success() {
        return Ok(false);
    }
    let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
    Ok(body.get("open_signup").and_then(|v| v.as_bool()).unwrap_or(false))
}

/// Make an account on a server that takes them, with no invitation.
///
/// The same key generation as enrolment, and deliberately the same function:
/// the difference between the two is who vouched for the address, not what the
/// client makes. A sign-up always creates an organisation, so it always creates
/// the organisation key — `creates_org` is true and cannot be otherwise.
#[tauri::command]
pub async fn signup(
    state: State<'_, AppState>,
    url: String,
    email: String,
    password: String,
    org_name: String,
) -> R<Me> {
    let base = settings::normalise_server_url(&url).map_err(ApiErr::local)?;

    let e = crypto::enrol(&password, true)
        .map_err(|e| ApiErr::local(format!("Could not generate keys: {e}")))?;
    let wrapped_ork = e.wrapped_ork.clone().ok_or_else(|| {
        ApiErr::local("Could not generate the organisation key.".to_string())
    })?;

    let resp = state
        .http
        .post(format!("{base}/v1/auth/signup"))
        .json(&serde_json::json!({
            "email": email,
            "password": password,
            "org_name": org_name,
            "public_key": e.public_key,
            "wrapped_private_key": e.wrapped_private_key,
            "kdf_salt": e.kdf_salt,
            "wrapped_ork": wrapped_ork,
            "machine_name": settings::machine_name(),
        }))
        .send()
        .await
        .map_err(|err| ApiErr::local(format!("Could not reach {base}: {err}")))?;

    let status = resp.status().as_u16();
    let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
    if status >= 400 {
        return Err(ApiErr {
            status,
            message: body
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("The server refused the sign-up.")
                .to_string(),
            body,
            code: None,
        });
    }

    let token = body
        .get("token")
        .and_then(|t| t.as_str())
        .ok_or_else(|| ApiErr::local("The server answered without a session.".to_string()))?
        .to_string();

    // Remembered only once it worked — see the same note on enrol.
    {
        let mut s = state.settings.lock().unwrap();
        s.server_url = Some(base.clone());
        s.last_server = Some(base.clone());
        s.last_email = Some(email);
        s.save(&state.config_dir)
            .map_err(|err| ApiErr::local(format!("Could not save settings: {err}")))?;
    }
    state.session.bind(&base);
    state.session.store(&token);
    *state.org_key.lock().unwrap() = e.org_key;
    if let Some(k) = e.org_key.as_ref() {
        if state.settings.lock().unwrap().remember_org_key {
            state.session.store_org_key(k);
        }
    }

    let me: Me = state
        .call(reqwest::Method::GET, "/v1/me", Body::None, true)
        .await?;
    {
        let mut s = state.settings.lock().unwrap();
        s.start_generation(&base, &me.org_id);
        let _ = s.save(&state.config_dir);
    }
    Ok(me)
}

/// Complete an invitation: generate the keys, post the wrapped results, sign in.
#[tauri::command]
pub async fn enrol(
    state: State<'_, AppState>,
    url: String,
    code: String,
    password: String,
    creates_org: bool,
    // The proof from `invitation_email_verify`, on a server that confirms the
    // invited address by email.
    email_proof: Option<String>,
) -> R<Me> {
    let base = settings::normalise_server_url(&url).map_err(ApiErr::local)?;

    // Everything secret is made here and stays here. What crosses the wire is
    // wrapped under a key the server never receives.
    let e = crypto::enrol(&password, creates_org)
        .map_err(|e| ApiErr::local(format!("Could not generate keys: {e}")))?;

    #[derive(Deserialize)]
    struct EnrolOk {
        token: String,
    }

    let resp = state
        .http
        .post(format!("{base}/v1/auth/enroll"))
        .json(&serde_json::json!({
            "code": code,
            "password": password,
            "public_key": e.public_key,
            "wrapped_private_key": e.wrapped_private_key,
            "kdf_salt": e.kdf_salt,
            "wrapped_ork": e.wrapped_ork,
            "machine_name": settings::machine_name(),
            "email_proof": email_proof,
        }))
        .send()
        .await
        .map_err(|err| ApiErr::local(format!("Could not reach {base}: {err}")))?;

    let status = resp.status().as_u16();
    let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
    if status >= 400 {
        return Err(ApiErr {
            status,
            message: body
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("The server refused the invitation.")
                .to_string(),
            body,
            code: None,
        });
    }
    let ok: EnrolOk = serde_json::from_value(body)
        .map_err(|err| ApiErr::local(format!("The server answered something unexpected: {err}")))?;

    // The server is only remembered once enrolment succeeded. A half-configured
    // address left behind by a failed attempt would send the next launch to a
    // login screen for a server the person has no account on.
    {
        let mut s = state.settings.lock().unwrap();
        s.server_url = Some(base.clone());
        s.last_server = Some(base.clone());
        s.save(&state.config_dir)
            .map_err(|err| ApiErr::local(format!("Could not save settings: {err}")))?;
    }
    state.session.bind(&base);
    state.session.store(&ok.token);
    *state.org_key.lock().unwrap() = e.org_key;
    if let Some(k) = e.org_key.as_ref() {
        if state.settings.lock().unwrap().remember_org_key {
            state.session.store_org_key(k);
        }
    }

    let me: Me = state
        .call(reqwest::Method::GET, "/v1/me", Body::None, true)
        .await?;

    // Remembered here as well as at sign-in. A member enrolling with an
    // invitation holds no organisation key yet, so the very next screen they
    // see is the one that asks for it — and without this it did not know who
    // they were and asked for the address again, on the machine that had just
    // typed it in.
    {
        let mut s = state.settings.lock().unwrap();
        if e.org_key.is_some() { s.start_generation(&base, &me.org_id); }
        else { s.bind_generation_org(&base, &me.org_id); }
        s.last_email = Some(me.email.clone());
        // What the code on the waiting screen is computed from: the key made
        // here a moment ago, not what the server will later say it is.
        s.own_public_key = Some(settings::OwnPublicKey {
            server: base.clone(),
            email: me.email.clone(),
            key: e.public_key.clone(),
        });
        let _ = s.save(&state.config_dir);
    }

    Ok(me)
}

/// The verification code for a member's public key as the server lists it,
/// for the owner's "Let them in" dialog (crypto::verify_code).
#[tauri::command]
pub fn verify_code(public_key: String) -> R<String> {
    crypto::verify_code(&public_key).map_err(|e| ApiErr::local(e.to_string()))
}

/// This installation's own verification code, for the "waiting to be let in"
/// screen. None when the key it was computed from belongs to another server
/// or address, or was never seen here (an account made on another machine,
/// before the next sign-in with the password).
#[tauri::command]
pub fn own_verify_code(state: State<'_, AppState>) -> R<Option<String>> {
    let s = state.settings.lock().unwrap();
    let Some(own) = s.own_public_key.as_ref() else { return Ok(None) };
    let current = (s.server_url.as_deref(), s.last_email.as_deref());
    if current != (Some(own.server.as_str()), Some(own.email.as_str())) {
        return Ok(None);
    }
    crypto::verify_code(&own.key).map(Some).map_err(|e| ApiErr::local(e.to_string()))
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> R<()> {
    // Revoke first, forget second — the same ordering the browser build got
    // wrong. If the server cannot be reached we still drop the local copy,
    // because a user who asked to sign out must end up signed out.
    revoke_team_autofill_for_profile(&state, None).await;
    let revoked: R<serde_json::Value> = state
        .call(reqwest::Method::POST, "/v1/auth/logout", Body::None, true)
        .await;
    state.session.clear();
    // The organisation key goes with the session. Leaving it in memory would
    // mean a signed-out application that can still open every credential it
    // saw — which is exactly the state "sign out" is asked for.
    *state.org_key.lock().unwrap() = None;
    match revoked {
        Ok(_) => Ok(()),
        Err(e) if e.status == 401 => Ok(()),
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub async fn me(state: State<'_, AppState>) -> R<Me> {
    let me: Me = state
        .call(reqwest::Method::GET, "/v1/me", Body::None, true)
        .await?;
    let mut s = state.settings.lock().unwrap();
    if let Some(server) = s.server_url.clone() {
        if s.bind_generation_org(&server, &me.org_id) {
            let _ = s.save(&state.config_dir);
        }
    }
    Ok(me)
}

// ---------------------------------------------------------------------------
// projects, profiles, locks
// ---------------------------------------------------------------------------

// Deserialised into the shared types rather than passed through as opaque JSON:
// if the server changes a field, this stops compiling instead of producing a
// blank column that nobody notices.

/// One shape for the table, whichever half of the product produced it.
///
/// Local and team mode answer different questions — one has permissions and a
/// distributed lock, the other has a running process — and folding them here
/// rather than in the interface keeps a single table component instead of two
/// that drift apart.
#[derive(Serialize)]
pub struct UiProject {
    /// "local" for a folder on this machine, "team" for one on the server.
    ///
    /// Added for the same reason UiProfile has one: with both worlds in one
    /// sidebar, the shell's mode no longer says which side a row belongs to,
    /// and every action on it has to follow the row.
    pub origin: &'static str,
    pub id: String,
    pub name: String,
    pub profile_count: i64,
    pub permissions: Vec<fury_shared::rbac::Perm>,
}

#[derive(Serialize)]
pub struct UiProxy {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// Host as the caller is allowed to see it. Masked by the server for anyone
    /// without `reveal_secrets`; never masked locally, where there is nobody to
    /// hide it from and the operator has to be able to check what they typed.
    pub display: String,
    #[serde(default)]
    pub has_rotation: bool,
    pub country: Option<String>,
    #[serde(default)]
    pub last_ip: Option<String>,
    /// From the last exit check, when there was one.
    #[serde(default)]
    pub last_timezone: Option<String>,
}

#[derive(Serialize)]
pub struct UiProfile {
    pub id: String,
    pub project_id: Option<String>,
    /// Where it is filed, for the flat list to show without a request per row.
    pub project_name: Option<String>,
    pub name: String,
    /// Round-tripped by the editor. Absent from the row until 12.09.2026, and
    /// the editor saved the absence back — every edit erased both.
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub start_urls: Vec<String>,
    /// The account's stage — "warming", "banned" — free text, empty is none.
    #[serde(default)]
    pub status: String,
    pub tags: Vec<String>,
    pub persona_id: String,
    /// Zero in team mode: the server never exposes a seed, and nothing in the
    /// interface may invent one.
    pub fp_seed: i64,
    pub proxy: Option<UiProxy>,
    pub proxy_pool_id: Option<String>,
    pub proxy_pool_name: Option<String>,
    /// May this one open with no proxy at all? The row says so, because a
    /// profile that goes out from this machine is the one thing in the list
    /// nobody should discover by accident. False for every team row.
    #[serde(default)]
    pub allow_no_proxy: bool,
    /// `None` means "follow the proxy's exit", resolved by the agent at launch.
    /// Carried here because the edit dialog round-trips it — without these two
    /// fields, opening a profile and pressing save silently reset both.
    pub timezone: Option<String>,
    pub languages: Option<Vec<String>>,
    /// Machine fields pinned by hand over the persona. Round-tripped by the
    /// editor like the two above.
    #[serde(default)]
    pub overrides: fury_shared::overrides::MachineOverrides,
    /// Local profiles only; a server row carries none.
    #[serde(default)]
    pub blocklists: Vec<String>,
    pub permissions: Vec<String>,
    pub lock: Option<serde_json::Value>,
    /// Only ever true in local mode today: the agent knows what it launched.
    /// In team mode a colleague's browser is visible through `lock`, not here.
    pub running: bool,
    pub last_opened_at: Option<String>,
    /// How many people hold this profile through a share. Zero for a local one.
    pub shared_with: i64,
    /// Which world this row came from: "local" for this machine's own store,
    /// "team" for the server.
    ///
    /// Added because the list stopped being one world. Connecting to a server
    /// used to hide every local profile, and the first person to try it read
    /// that as his profiles having been deleted -- reasonably, since nothing
    /// said otherwise and they were nowhere on screen. They were in the store
    /// the whole time.
    ///
    /// Every action that used to ask `mode_of(state)` now asks this instead,
    /// because with both worlds in one list the mode no longer says which one a
    /// row belongs to. See `local_for`.
    pub origin: &'static str,
}

/// Everything a local profile allows. There are no roles without a server —
/// whoever can open the agent socket owns the machine and the data.
fn all_permissions() -> Vec<String> {
    // The shared enum owns both stable bits and their serialized names.
    // Avoid a second list silently omitting newly introduced local rights.
    fury_shared::rbac::PermSet::all()
        .to_vec()
        .into_iter()
        .map(|permission| {
            serde_json::to_value(permission)
                .expect("permission enum serializes")
                .as_str()
                .expect("permission enum is a string")
                .to_owned()
        })
        .collect()
}

#[tauri::command]
/// Folders, from both worlds.
///
/// Connected to a server this used to list the SERVER's projects and only
/// those, so a local profile had nowhere to be filed and a folder made for one
/// could not be made at all -- "why is a local folder not being created" is
/// exactly right, it was not, the + made a project on the server.
pub async fn projects(state: State<'_, AppState>) -> R<Vec<UiProject>> {
    let local: Vec<crate::agent::LocalProject> = match crate::agent::call("projects.list", serde_json::json!({})).await {
        Ok(rows) => rows,
        Err(error) if mode_of(&state) == "local" => return Err(error.into()),
        Err(_) => Vec::new(), // Team projects remain readable when local IPC is down.
    };
    let mine: Vec<UiProject> = local
        .into_iter()
        .map(|p| UiProject {
            id: p.id,
            name: p.name,
            profile_count: p.profile_count,
            origin: "local",
            permissions: fury_shared::rbac::Perm::ALL.to_vec(),
        })
        .collect();

    if mode_of(&state) == "local" {
        return Ok(mine);
    }

    let remote: Vec<ProjectSummary> = state
        .call(reqwest::Method::GET, "/v1/projects", Body::None, true)
        .await?;
    let mut rows: Vec<UiProject> = remote
        .into_iter()
        .map(|p| UiProject {
            id: p.id.to_string(),
            name: p.name,
            profile_count: p.profile_count,
            origin: "team",
            permissions: p.permissions,
        })
        .collect();
    // The server's first, then this machine's: a team's folders are what
    // somebody connected to a team is usually looking for.
    rows.extend(mine);
    Ok(rows)
}

#[tauri::command]
/// `project_id` absent means every profile on this machine — the Profiles view.
/// This machine's own profiles, whatever the shell is connected to.
///
/// Split out of `profiles` so that team mode can show them beside the server's.
/// A project id is only ever a SERVER project, so it is not passed down here --
/// filtering local rows by a project they cannot be in would return nothing and
/// look like the local profiles had vanished again.
async fn local_profiles() -> R<Vec<UiProfile>> {
    let local: Vec<crate::agent::LocalProfile> =
        crate::agent::call("profiles.list", serde_json::json!({})).await?;
    Ok(local
        .into_iter()
        .map(|p| UiProfile {
            proxy: p.proxy.map(|x| UiProxy {
                display: format!("{}:{}", x.host, x.port),
                has_rotation: x.has_rotation,
                country: x.last_country,
                last_ip: x.last_ip,
                last_timezone: x.last_timezone,
                id: x.id,
                name: x.name,
                kind: x.kind,
            }),
            permissions: all_permissions(),
            allow_no_proxy: p.allow_no_proxy,
            blocklists: p.blocklists,
            notes: p.notes,
            status: p.status,
            start_urls: p.start_urls,
            lock: None,
            running: p.running,
            last_opened_at: p.last_opened_at,
            id: p.id,
            project_id: p.project_id,
            project_name: p.project_name,
            name: p.name,
            tags: p.tags,
            persona_id: p.persona_id,
            fp_seed: p.fp_seed,
            proxy_pool_id: p.proxy_pool_id,
            proxy_pool_name: p.proxy_pool_name,
            timezone: p.timezone,
            languages: p.languages,
            overrides: p.overrides,
            shared_with: 0,
            origin: "local",
        })
        .collect())
}

#[tauri::command]
pub async fn profiles(
    state: State<'_, AppState>,
    project_id: Option<String>,
    // Which world the chosen project belongs to. Absent for the flat list.
    origin: Option<String>,
) -> R<Vec<UiProfile>> {
    // A LOCAL folder chosen while connected to a server: its contents come from
    // the agent, and asking the server for them returns "not found" about a
    // project it has never heard of.
    if project_id.is_some() && origin.as_deref() == Some("local") {
        let local: Vec<crate::agent::LocalProfile> = crate::agent::call(
            "profiles.list",
            serde_json::json!({ "project_id": project_id }),
        )
        .await?;
        return Ok(local
            .into_iter()
            .map(|p| UiProfile {
                proxy: p.proxy.map(|x| UiProxy {
                    display: format!("{}:{}", x.host, x.port),
                    has_rotation: x.has_rotation,
                    country: x.last_country,
                    last_ip: x.last_ip,
                    last_timezone: None,
                    id: x.id,
                    name: x.name,
                    kind: x.kind,
                }),
                permissions: all_permissions(),
                allow_no_proxy: p.allow_no_proxy,
            blocklists: p.blocklists,
                notes: p.notes,
                status: p.status,
                start_urls: p.start_urls,
                lock: None,
                running: p.running,
                last_opened_at: p.last_opened_at,
                id: p.id,
                project_id: p.project_id,
                project_name: p.project_name,
                name: p.name,
                tags: p.tags,
                persona_id: p.persona_id,
                fp_seed: p.fp_seed,
                proxy_pool_id: p.proxy_pool_id,
                proxy_pool_name: p.proxy_pool_name,
                timezone: p.timezone,
                languages: p.languages,
                overrides: p.overrides,
                // A profile on this machine is held by nobody: there is nowhere
                // for a share to have been recorded.
                shared_with: 0,
                origin: "local",
            })
            .collect());
    }

    if mode_of(&state) == "local" {
        let local: Vec<crate::agent::LocalProfile> = crate::agent::call(
            "profiles.list",
            match &project_id {
                Some(id) => serde_json::json!({ "project_id": id }),
                None => serde_json::json!({}),
            },
        )
        .await?;
        return Ok(local
            .into_iter()
            .map(|p| UiProfile {
                proxy: p.proxy.map(|x| UiProxy {
                    display: format!("{}:{}", x.host, x.port),
                    has_rotation: x.has_rotation,
                    country: x.last_country,
                    last_ip: x.last_ip,
                    last_timezone: None,
                    id: x.id,
                    name: x.name,
                    kind: x.kind,
                }),
                permissions: all_permissions(),
                allow_no_proxy: p.allow_no_proxy,
            blocklists: p.blocklists,
                notes: p.notes,
                status: p.status,
                start_urls: p.start_urls,
                lock: None,
                running: p.running,
                last_opened_at: p.last_opened_at,
                id: p.id,
                project_id: p.project_id,
                project_name: p.project_name,
                name: p.name,
                tags: p.tags,
                persona_id: p.persona_id,
                fp_seed: p.fp_seed,
                proxy_pool_id: p.proxy_pool_id,
                proxy_pool_name: p.proxy_pool_name,
                timezone: p.timezone,
                languages: p.languages,
                overrides: p.overrides,
                // A profile on this machine is held by nobody: there is nowhere
                // for a share to have been recorded.
                shared_with: 0,
                origin: "local",
            })
            .collect());
    }

    // No project means every profile the caller may see — the same flat list
    // local mode shows, resolved server-side where the permissions live.
    let path = match &project_id {
        Some(id) => format!("/v1/projects/{id}/profiles"),
        None => "/v1/profiles".to_string(),
    };
    let remote: Vec<ProfileSummary> = state
        .call(reqwest::Method::GET, &path, Body::None, true)
        .await?;
    let mut rows: Vec<UiProfile> = remote
        .into_iter()
        .map(|p| UiProfile {
            // A team profile cannot have it: the server refuses to hand out a
            // launch spec without a proxy, because that one opens on a
            // colleague's machine.
            allow_no_proxy: false,
            id: p.id.to_string(),
            project_id: Some(p.project_id.to_string()),
            project_name: Some(p.project_name),
            // Carried by the listing since 0.2.0. Before, these were `None`
            // here with a note that the dialog would fetch them, which it never
            // did — so saving a team profile reset a pinned language and
            // timezone to "follow the exit". Empty languages is the server's
            // own spelling of "follow the exit".
            timezone: p.timezone,
            languages: (!p.languages.is_empty()).then_some(p.languages),
            overrides: p.overrides,
            name: p.name,
            tags: p.tags,
            persona_id: p.persona_id,
            fp_seed: 0,
            proxy_pool_id: None,
            proxy_pool_name: None,
            proxy: p.proxy.map(|x| UiProxy {
                id: x.id.to_string(),
                name: x.name,
                kind: x.kind,
                display: x.display,
                has_rotation: false,
                country: x.country,
                last_ip: None,
                last_timezone: None,
            }),
            permissions: p.permissions.iter().map(perm_name).collect(),
            blocklists: Vec::new(),
            notes: p.notes,
            status: p.status,
            start_urls: p.start_urls,
            lock: p.lock.as_ref().map(|l| serde_json::json!({
                "user_id": l.user_id.to_string(),
                "user_email": l.user_email,
                "machine_name": l.machine_name,
                "acquired_at": l.acquired_at,
                "expires_at": l.expires_at,
            })),
            running: false,
            // Absent from a server older than 0.2.2, which is "never" again.
            last_opened_at: p.last_opened_at,
            shared_with: p.shared_with,
            origin: "team",
        })
        .collect();

    // And this machine's own, beside them.
    //
    // Only on the flat list. Asked for a particular project the answer is the
    // server's project and nothing else, because a local profile is in no
    // server project and putting it there would be a lie about where it lives.
    //
    // A failure here is deliberately not fatal: an agent that is not answering
    // should cost the local rows, not the whole list. Losing the server's
    // profiles because the local half stumbled would be a worse trade than the
    // one this function exists to make.
    if project_id.is_none() {
        match local_profiles().await {
            Ok(mut mine) => rows.append(&mut mine),
            Err(e) => tracing::warn!("local profiles unavailable, showing the server's only: {e:?}"),
        }
    }
    Ok(rows)
}

/// Serde already spells these the way the interface expects; going through it
/// keeps one definition rather than a second list that can drift.
fn perm_name(p: &fury_shared::rbac::Perm) -> String {
    serde_json::to_value(p)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// What the server grants, in full. Only part of it crosses to the webview.
type LockGrant = fury_shared::api::AcquireLockResponse;

/// Open a profile.
///
/// Local mode goes straight to the agent. Team mode takes the lock, which is
/// also what hands back everything needed to launch, opens the proxy
/// credentials here — where the organisation key lives and nowhere else — and
/// passes the assembled profile down the socket.
///
/// The agent is never given the organisation key. It receives one profile, with
/// one proxy's credentials in the clear, exactly as it would in local mode. A
/// compromised agent is then a compromised profile rather than a compromised
/// team.
///
/// Worth being plain about, because the interface must not imply otherwise:
/// anyone with `launch` ends up able to recover that proxy password. The relay
/// runs on their machine and needs the plaintext to dial. `reveal_secrets` is a
/// real control against someone who may only *see* a profile, and not against
/// someone who may open it.
#[tauri::command]
pub async fn launch(
    state: State<'_, AppState>,
    profile_id: String,
    force: bool,
    origin: Option<String>,
    diagnostics: Option<bool>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        let out: serde_json::Value =
            crate::agent::call("profile.launch", serde_json::json!({ "id": profile_id, "cdp":diagnostics.unwrap_or(false) })).await?;
        return Ok(serde_json::json!({ "launched": true, "pid": out.get("pid"), "run_id":out.get("run_id") }));
    }

    let (grant, out) = take_and_launch(&state, &profile_id, force, diagnostics.unwrap_or(false), None).await?;

    Ok(serde_json::json!({
        "launched": true,
        "pid": out.get("pid"),
        "run_id": out.get("run_id"),
        "expires_at": grant.expires_at,
        "restrictions": grant.restrictions,
    }))
}

/// Take a team profile's lock and start its browser on it; the lock is given
/// back if the browser does not start. `cdp` opens the debugging port, which
/// warming drives the page through.
async fn take_and_launch(
    state: &AppState,
    profile_id: &str,
    force: bool,
    cdp: bool,
    task: Option<(&str,&str)>,
) -> R<(LockGrant, serde_json::Value)> {
    // A profile on a machine a colleague captured: the persona has to be
    // here before the agent looks it up by id.
    sync_org_personas(state).await;

    let body = serde_json::json!({
        "machine_id": state.machine_id(),
        "machine_name": settings::machine_name(),
        "force": force,
    });
    let grant: LockGrant = state
        .call(
            reqwest::Method::POST,
            &format!("/v1/profiles/{profile_id}/lock"),
            Body::Json(body),
            true,
        )
        .await?;

    state
        .locks
        .lock()
        .unwrap()
        .insert(profile_id.to_string(), grant.lock_token.clone());

    // From here a failure has to release the lock. Leaving one behind on a
    // profile that never opened is the thing locks are supposed to prevent,
    // arrived at from the wrong direction — a colleague waiting ninety seconds
    // for a browser that does not exist.
    //
    // Fail early for diagnostics. The agent independently rechecks the current
    // server grant and exact lease before applying browser launch restrictions.
    let denied = cdp && grant.restrictions.deny_cdp;
    let launched = if denied {
        Err(ApiErr::coded(
            "err.cdpDenied",
            "The team has closed automation over the debugging port for this profile, and warming works through it.",
        ))
    } else {
        launch_from_spec(state, &grant, cdp, task).await
    };
    if launched.is_err() {
        let _: R<serde_json::Value> = state
            .call(
                reqwest::Method::POST,
                &format!("/v1/profiles/{profile_id}/unlock"),
                Body::Json(serde_json::json!({ "lock_token": grant.lock_token })),
                true,
            )
            .await;
        state.locks.lock().unwrap().remove(profile_id);
    }
    Ok((grant, launched?))
}


/// Turn a launch spec into a running browser.
fn team_launch_params(state: &AppState, grant: &LockGrant, actor: &serde_json::Value) -> R<serde_json::Value> {
    let spec = &grant.spec;

    let org_key = state
        .org_key()
        .ok_or_else(|| {
            ApiErr::local(
                "This machine does not hold the organisation key yet. An owner or admin has to                  hand it over before anything here can be decrypted — until then you can see the                  team and open nothing.",
            )
        })?;

    // Also the check that the key held here is the current one. A rotation
    // re-wraps every proxy's data key under the new organisation key, so a
    // proxy that will not open while the server is ahead of the generation
    // this machine knows means a colleague removed somebody: the key here is
    // retired, and a browser launched on it would seal its bundle under a
    // profile key nobody else holds. Dropped, so the window asks for the
    // password that opens the new one.
    let held_generation = state.settings.lock().unwrap().seen_generation();
    let credentials = match crypto::open_proxy_credentials(
        &org_key,
        &spec.proxy.credentials_enc,
        &spec.proxy.wrapped_dek,
    ) {
        Ok(c) => c,
        Err(_) if spec.key_generation.is_some_and(|g| g > held_generation) => {
            *state.org_key.lock().unwrap() = None;
            state.session.forget_org_key();
            return Err(ApiErr::coded(
                "err.orgKeyReplaced",
                "The organisation key was replaced since this machine last unlocked it — \
                 somebody was removed from the team. Unlock with your password to take the new one.",
            ));
        }
        Err(e) => return Err(ApiErr::local(format!("Could not open this proxy's credentials: {e}"))),
    };
    // Opened, so the key here is the generation the server named. Recorded:
    // it is what this machine refuses to go back below at the next sign-in,
    // and what the agent sends with the bundle.
    if let Some(g) = spec.key_generation.filter(|g| *g > held_generation) {
        let mut s = state.settings.lock().unwrap();
        if s.accept_generation(g) {
            let _ = s.save(&state.config_dir);
        }
    }

    let seed = fury_shared::persona::seed::from_hex(&spec.fp_seed).ok_or_else(|| {
        ApiErr::local("The server sent a fingerprint seed this version cannot read.")
    })?;

    // Shaped exactly like a local profile, because from the agent's side that
    // is what it is: one profile to run, with one proxy to run it through.
    let profile = serde_json::json!({
        "id": spec.profile_id.to_string(),
        "project_id": null,
        "name": spec.name,
        "notes": "",
        "tags": [],
        "persona_id": spec.persona_id,
        "fp_seed": fury_shared::persona::seed::to_i64(seed),
        "proxy": {
            "id": spec.proxy.id.to_string(),
            "name": "",
            "kind": spec.proxy.kind,
            "host": spec.proxy.host,
            "port": spec.proxy.port,
            "username": credentials.username,
            "password": credentials.password,
            "last_country": null,
            "last_ip": null,
            "rotate_url": null,
            "checker_url": null,
        },
        "timezone": spec.timezone,
        "languages": spec.languages,
        "overrides": spec.overrides,
        "start_urls": spec.start_urls,
        // The organisation's domain lists this grant applies. Text, not
        // names: the agent has no copy of a team list and must not need one.
        "inline_lists": spec.domain_lists,
        "last_opened_at": null,
    });

    let server = actor["url"].as_str().ok_or_else(unauthenticated)?;
    let token = actor["token"].as_str().ok_or_else(unauthenticated)?;

    // The key this profile's bundle is wrapped under. Derived from the
    // organisation key and this profile's id, so the agent can open the one
    // bundle it was asked for and no other — and so a colleague on a different
    // machine can open the same bundle, which is what a team profile is for.
    let profile_key = crypto::profile_key(&org_key, &spec.profile_id.to_string());
    // Handed over explicitly rather than left to the agent to derive: after a
    // rotation it is no longer derivable from the profile key, it is carried
    // (migration 0020).
    let cookie_key = crypto::cookie_key(
        &profile_key,
        &spec.profile_id.to_string(),
        spec.wrapped_cookie_key.as_deref(),
    )
    .map_err(|e| ApiErr::local(format!("Could not open this profile's cookie key: {e}")))?;
    let hex = |k: &[u8; 32]| k.iter().map(|b| format!("{b:02x}")).collect::<String>();

    Ok(serde_json::json!({
            "id": spec.profile_id.to_string(),
            "profile": profile,
            "server": { "url": server, "token": token },
            "lock_token": grant.lock_token,
            "profile_key": hex(&profile_key),
            "cookie_key": hex(&cookie_key),
            "key_generation": spec.key_generation,
            "has_pending_cookies": grant.has_pending_cookies,
        }))
}

async fn launch_from_spec(state: &AppState, grant: &LockGrant, cdp: bool, task: Option<(&str,&str)>) -> R<serde_json::Value> {
    let actor = cookie_actor(state,Some("team"))?.ok_or_else(unauthenticated)?;
    let mut params = team_launch_params(state,grant,&actor)?;
    params["cdp"] = serde_json::json!(cdp);
    params["task_id"] = serde_json::json!(task.map(|t|t.0));
    params["task_run"] = serde_json::json!(task.map(|t|t.1));
    Ok(crate::agent::call("profile.launch",params).await?)
}

#[tauri::command]
pub async fn stop(
    state: State<'_, AppState>,
    profile_id: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("profile.stop", serde_json::json!({ "id": profile_id })).await?);
    }

    // The token proves this machine is the holder. Without one there is nothing
    // to release: a lock this process never took belongs to somebody else, and
    // possibly to this same person on another machine with a browser open.
    let token = state.locks.lock().unwrap().get(&profile_id).cloned();
    let Some(token) = token else {
        return Ok(serde_json::json!({ "stopped": false }));
    };

    // Retire the password-field and server grants before the lease is released.
    revoke_team_autofill_for_profile(&state, Some(&profile_id)).await;

    // The browser closes first, and the agent's stop is what closes it: it
    // packs the profile, uploads it under this lock, and only then gives the
    // lock back. This button used to do the last step alone. The browser
    // stayed open, and when the person closed it the upload was refused as
    // "not locked by you", so the session stayed on this machine and a
    // colleague opened the version before it. A tester reported it as
    // bookmarks not being saved in team mode, 01.10.2026; tools/team-e2e
    // reproduced it the same way.
    match crate::agent::call::<serde_json::Value>(
        "profile.stop",
        serde_json::json!({ "id": profile_id }),
    )
    .await
    {
        Ok(out) if out.get("stopped").and_then(|v| v.as_bool()) == Some(true) => {
            state.locks.lock().unwrap().remove(&profile_id);
            return Ok(out);
        }
        // Not running under this agent -- it was restarted, or the browser
        // is already gone. The lock is still this machine's to return.
        Ok(_) | Err(crate::agent::AgentError::NotRunning) => {}
        // The agent's own failure, an upload refused or broken off, says
        // where the work is. It released the lock itself either way.
        Err(e) => {
            state.locks.lock().unwrap().remove(&profile_id);
            return Err(e.into());
        }
    }

    let _: serde_json::Value = state
        .call(
            reqwest::Method::POST,
            &format!("/v1/profiles/{profile_id}/unlock"),
            Body::Json(serde_json::json!({ "lock_token": token })),
            true,
        )
        .await?;
    state.locks.lock().unwrap().remove(&profile_id);
    Ok(serde_json::json!({ "stopped": true }))
}

/// Activate only a process-owned window. No CDP port or arbitrary HWND/PID is
/// accepted from the webview; the agent owns profile -> run -> OS identities.
async fn focus_profile(app: tauri::AppHandle, state: State<'_, AppState>, profile_id: String, origin: Option<String>, expected_run_id: Option<String>) -> R<serde_json::Value> {
    let actor = cookie_actor(&state, origin.as_deref())?;
    let mut result: serde_json::Value = crate::agent::call("profile.focus", serde_json::json!({"id":profile_id,"expected_run_id":expected_run_id,"server":actor,"native":true})).await?;
    if cookie_actor(&state, origin.as_deref())? != actor {return Err(ApiErr::coded("focus.changed", "The selected workspace changed"));}
    let target = result.as_object_mut().and_then(|out| out.remove("native_target")).filter(|v| !v.is_null());
    if let Some(target) = target {
        let target = fury_platform::window::NativeTarget {window:target["window"].as_u64().ok_or_else(|| ApiErr::coded("focus.changed", "Window identity changed"))?,
            pid:target["pid"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or_else(||ApiErr::coded("focus.changed", "Window identity changed"))?,
            created:target["created"].as_u64().ok_or_else(||ApiErr::coded("focus.changed", "Window identity changed"))?};
        let (tx, rx) = tokio::sync::oneshot::channel();
        let current_app = app.clone();
        app.run_on_main_thread(move || {
            use tauri::Manager;
            let current = current_app.state::<AppState>();
            let out = if cookie_actor(&current, origin.as_deref()).ok() == Some(actor) {Some(fury_platform::window::activate_target(target))} else {None};
            let _ = tx.send(out);
        })
            .map_err(|_| ApiErr::coded("focus.unavailable", "The native window is closing"))?;
        use fury_platform::window::Activation;
        let state = match rx.await.map_err(|_| ApiErr::coded("focus.unavailable", "The native window is closing"))?.ok_or_else(||ApiErr::coded("focus.changed", "The selected workspace changed"))? {
            Activation::Activated=>"activated", Activation::AwaitingActivation=>"awaiting_activation",Activation::NoWindow=>"no_window",Activation::Unsupported=>"unsupported",
        };
        result["state"] = serde_json::json!(state);
    }
    Ok(result)
}

/// One primary action; existing launch/lease logic remains authoritative.
#[tauri::command]
pub async fn switch_profile(app: tauri::AppHandle, state: State<'_, AppState>, profile_id: String, origin: Option<String>, force: bool) -> R<serde_json::Value> {
    let actor = cookie_actor(&state, origin.as_deref())?;
    let key = serde_json::to_string(&(actor.as_ref().and_then(|a| a["url"].as_str()), &profile_id)).unwrap();
    if !state.switching.lock().unwrap().insert(key.clone()) { return Err(ApiErr::coded("focus.inProgress", "An environment switch is already in progress")); }
    struct Flight(std::sync::Arc<Mutex<std::collections::HashSet<String>>>, String);
    impl Drop for Flight { fn drop(&mut self) { self.0.lock().unwrap().remove(&self.1); } }
    let _flight = Flight(state.switching.clone(), key);
    match focus_profile(app.clone(), state.clone(), profile_id.clone(), origin.clone(), None).await {
        Ok(mut out) => {out["launched"] = serde_json::json!(false); return Ok(out);}
        Err(error) if error.code.as_deref() == Some("focus.notRunning") => {}
        Err(error) => return Err(error),
    }
    if cookie_actor(&state, origin.as_deref())? != actor { return Err(ApiErr::coded("focus.changed", "The selected workspace changed")); }
    let launched = launch(state.clone(), profile_id.clone(), force, origin.clone(), Some(false)).await?;
    if cookie_actor(&state, origin.as_deref())? != actor { return Err(ApiErr::coded("focus.changed", "The selected workspace changed")); }
    let run_id = Some(launched["run_id"].as_str().ok_or_else(|| ApiErr::coded("focus.changed", "The agent did not confirm a run identity"))?.to_owned());
    let mut result = focus_profile(app.clone(), state.clone(), profile_id.clone(), origin.clone(), run_id.clone()).await?;
    // No-debug-port launch returns before its first OS window is ready. Wait
    // only for this exact run; never replay launch or steal a newer run.
    for _ in 0..30 {
        if result["state"] != "no_window" { break; }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if cookie_actor(&state, origin.as_deref())? != actor { return Err(ApiErr::coded("focus.changed", "The selected workspace changed")); }
        result = focus_profile(app.clone(), state.clone(), profile_id.clone(), origin.clone(), run_id.clone()).await?;
    }
    result["launched"] = serde_json::json!(true);
    result["restrictions"] = launched["restrictions"].clone();
    Ok(result)
}

// ---------------------------------------------------------------------------
// the team
// ---------------------------------------------------------------------------

/// Whether the organisation key is remembered between launches.
#[tauri::command]
pub async fn set_remember_org_key(state: State<'_, AppState>, remember: bool) -> R<Shell> {
    {
        let mut s = state.settings.lock().unwrap();
        s.remember_org_key = remember;
        s.save(&state.config_dir)
            .map_err(|e| ApiErr::local(format!("Could not save settings: {e}")))?;
    }
    if !remember {
        // Turned off, the copy on disk goes now rather than at the next sign
        // out — otherwise "do not remember it" leaves it remembered.
        state.session.forget_org_key();
    } else if let Some(key) = *state.org_key.lock().unwrap() {
        state.session.store_org_key(&key);
    }
    shell_state(state).await
}

/// Who did what. Owners and admins only — the server decides that, not this.
#[tauri::command]
pub async fn audit(
    state: State<'_, AppState>,
    before: Option<i64>,
    action: Option<String>,
    actor: Option<String>,
    since: Option<String>,
    until: Option<String>,
) -> R<serde_json::Value> {
    let mut q = vec!["limit=200".to_string()];
    if let Some(id) = before { q.push(format!("before={id}")); }
    for (k, v) in [("action", action), ("actor", actor), ("since", since), ("until", until)] {
        if let Some(v) = v.filter(|s| !s.is_empty()) {
            q.push(format!("{k}={}", urlencoding(&v)));
        }
    }
    state.call(reqwest::Method::GET, &format!("/v1/audit?{}", q.join("&")), Body::None, true).await
}

#[tauri::command]
pub async fn org_members(state: State<'_, AppState>) -> R<serde_json::Value> {
    state.call(reqwest::Method::GET, "/v1/org/members", Body::None, true).await
}

#[tauri::command]
pub async fn invite(
    state: State<'_, AppState>,
    email: String,
    role: String,
) -> R<serde_json::Value> {
    state
        .call(
            reqwest::Method::POST,
            "/v1/org/invitations",
            Body::Json(serde_json::json!({ "email": email, "role": role })),
            true,
        )
        .await
}

/// Change a member's role: admin, manager or member.
///
/// A server older than 0.2.13 has no such route and answers a bare 404, with
/// no JSON body -- which the window would otherwise show as "not found, or you
/// no longer have access", about a colleague sitting right there in the list.
/// The tester's team runs its own server, so this is the likely case for him.
#[tauri::command]
pub async fn set_member_role(
    state: State<'_, AppState>,
    user_id: String,
    role: String,
) -> R<serde_json::Value> {
    let out = state
        .call(
            reqwest::Method::POST,
            &format!("/v1/org/members/{user_id}/role"),
            Body::Json(serde_json::json!({ "role": role })),
            true,
        )
        .await;
    match out {
        Err(e) if e.status == 404 && e.body.is_null() => Err(ApiErr::coded(
            "err.roleNeedsNewerServer",
            "This team server is older than 0.2.13 and cannot change roles. Update it (git pull, then deploy/push.sh).",
        )),
        other => other,
    }
}

/// Let a member in.
///
/// The half that cannot happen on the server: their copy of the organisation
/// key is sealed to their published public key, here, by someone who already
/// holds it. The server stores the result and can do nothing with it.
#[tauri::command]
pub async fn hand_over_key(
    state: State<'_, AppState>,
    user_id: String,
    public_key: String,
) -> R<serde_json::Value> {
    let org_key = state.org_key().ok_or_else(|| {
        ApiErr::coded("err.noOrgKeyGive", 
            "You do not hold the organisation key on this machine, so you cannot hand it to \
             anyone. Sign in again, or ask an owner.",
        )
    })?;

    let wrapped = crypto::wrap_for_member(&org_key, &public_key)
        .map_err(|e| ApiErr::local(format!("Could not seal the key for them: {e}")))?;

    state
        .call(
            reqwest::Method::POST,
            &format!("/v1/org/members/{user_id}/key"),
            Body::Json(serde_json::json!({ "wrapped_ork": wrapped })),
            true,
        )
        .await
}

/// Remove a member, and replace the organisation key so it means something.
///
/// Every step that needs the key happens here. The server hands over public
/// keys and wrapped data keys, this process opens and re-wraps them, and the
/// results go back in one request that either lands whole or not at all.
///
/// What this cannot do, and the interface must not pretend otherwise: reach
/// what the removed person already downloaded. Bundles they opened are on their
/// machine. Rotation stops them opening anything from now on, which is the part
/// that is actually achievable.
#[tauri::command]
pub async fn remove_member(
    state: State<'_, AppState>,
    user_id: Option<String>,
) -> R<serde_json::Value> {
    let old = state.org_key().ok_or_else(|| {
        ApiErr::coded(
            "err.noOrgKeyGive",
            "You do not hold the organisation key on this machine, so you cannot rotate it.",
        )
    })?;

    let material: serde_json::Value = state
        .call(reqwest::Method::GET, "/v1/org/rotation", Body::None, true)
        .await?;

    let generation = material.get("generation").and_then(|v| v.as_i64()).unwrap_or(0);
    let new_key = fury_shared::keys::new_org_key();

    // Sealed to everyone who stays. A member left out of this list is a member
    // locked out of the organisation, and nothing later can repair it except
    // another rotation.
    let mut members = Vec::new();
    for m in material.get("members").and_then(|v| v.as_array()).into_iter().flatten() {
        let id = m.get("user_id").and_then(|v| v.as_str()).unwrap_or_default();
        if Some(id.to_string()) == user_id {
            continue;
        }
        let pk = m.get("public_key").and_then(|v| v.as_str()).unwrap_or_default();
        members.push(serde_json::json!({
            "user_id": id,
            "wrapped_ork": crypto::wrap_for_member(&new_key, pk)
                .map_err(|e| ApiErr::local(format!("Could not seal the new key for {id}: {e}")))?,
        }));
    }

    // Every proxy's data key moves to the new organisation key. The credentials
    // themselves are untouched — they are sealed under the data key, which does
    // not change, so nothing has to be decrypted and re-encrypted here.
    let mut proxies = Vec::new();
    for x in material.get("proxies").and_then(|v| v.as_array()).into_iter().flatten() {
        let id = x.get("id").and_then(|v| v.as_str()).unwrap_or_default();
        let Some(wrapped) = x.get("wrapped_dek").and_then(|v| v.as_str()) else {
            continue;
        };
        let rewrapped = crypto::rewrap_data_key(&old, &new_key, wrapped)
            .map_err(|e| ApiErr::local(format!("Could not re-wrap the key for proxy {id}: {e}")))?;
        proxies.push(serde_json::json!({ "id": id, "wrapped_dek": rewrapped }));
    }

    // Everything under a profile key moves to the new profile key, and every
    // saved login to the new organisation key. Until 14.10.2026 none of it
    // did: removing a member left every bundle, cookie jar and saved login of
    // the team under a key nobody held any more.
    //
    // What the old key does not open is named, not fatal. It is already lost
    // -- an earlier rotation by a Fury that did not carry it over -- and one
    // such profile must not block removing somebody for good. The server
    // refuses anything left out WITHOUT being named.
    let list = |name: &str| -> Vec<serde_json::Value> {
        material.get(name).and_then(|v| v.as_array()).cloned().unwrap_or_default()
    };
    let text = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let mut unreadable: Vec<String> = Vec::new();

    let mut cookie_keys = Vec::new();
    for p in list("profiles") {
        let id = text(&p, "id");
        let wrapped = p.get("wrapped_cookie_key").and_then(|v| v.as_str());
        match crypto::cookie_key(&crypto::profile_key(&old, &id), &id, wrapped) {
            Ok(ck) => cookie_keys.push(serde_json::json!({
                "profile_id": id,
                "wrapped_cookie_key": crypto::wrap_cookie_key(&crypto::profile_key(&new_key, &id), &ck),
            })),
            Err(e) => {
                tracing::warn!(profile = %id, error = %e, "the old key does not open this cookie key");
                unreadable.push(id);
            }
        }
    }

    let mut bundles = Vec::new();
    for b in list("bundles") {
        let (id, profile_id) = (text(&b, "id"), text(&b, "profile_id"));
        let moved = crypto::rewrap_bundle_key(
            &crypto::profile_key(&old, &profile_id),
            &crypto::profile_key(&new_key, &profile_id),
            &text(&b, "wrapped_dek"),
        );
        match moved {
            Ok(w) => bundles.push(serde_json::json!({ "id": id, "wrapped_dek": w })),
            Err(e) => {
                tracing::warn!(bundle = %id, profile = %profile_id, error = %e, "the old key does not open this bundle");
                unreadable.push(id);
            }
        }
    }

    let mut credentials = Vec::new();
    let mut pending_cookies = Vec::new();
    for p in list("pending_cookies") {
        let (id, profile_id) = (text(&p, "id"), text(&p, "profile_id"));
        let stored = format!("{}{}", fury_shared::keys::SHARED_BUNDLE_PREFIX, text(&p,"wrapped_dek"));
        match crypto::rewrap_bundle_key(&crypto::profile_key(&old,&profile_id), &crypto::profile_key(&new_key,&profile_id), &stored) {
            Ok(w) => pending_cookies.push(serde_json::json!({"id":id,"wrapped_dek":w.strip_prefix(fury_shared::keys::SHARED_BUNDLE_PREFIX).unwrap_or_default()})),
            Err(_) => unreadable.push(id),
        }
    }
    for c in list("credentials") {
        let id = text(&c, "id");
        match crypto::rewrap_data_key(&old, &new_key, &text(&c, "wrapped_dek")) {
            Ok(w) => credentials.push(serde_json::json!({ "id": id, "wrapped_dek": w })),
            Err(e) => {
                tracing::warn!(credential = %id, error = %e, "the old key does not open this saved login");
                unreadable.push(id);
            }
        }
    }

    let mut shares = Vec::new();
    for g in list("shares") {
        let profile_id = text(&g, "profile_id");
        let wrapped = crypto::wrap_for_member(&crypto::profile_key(&new_key, &profile_id), &text(&g, "public_key"))
            .map_err(|e| ApiErr::local(format!("Could not seal profile {profile_id} for the person it was given to: {e}")))?;
        shares.push(serde_json::json!({
            "profile_id": profile_id,
            "user_id": text(&g, "user_id"),
            "wrapped_key": wrapped,
        }));
    }

    let out: serde_json::Value = state
        .call(
            reqwest::Method::POST,
            "/v1/org/rotation",
            Body::Json(serde_json::json!({
                "remove_user_id": user_id,
                "members": members,
                "proxies": proxies,
                "generation": generation,
                "cookie_keys": cookie_keys,
                "bundles": bundles,
                "pending_cookies": pending_cookies,
                "credentials": credentials,
                "shares": shares,
                "unreadable": unreadable,
            })),
            true,
        )
        .await?;

    // Only after the server accepted it. Adopting the new key on a rotation
    // that was refused would leave this machine unable to open anything.
    *state.org_key.lock().unwrap() = Some(new_key);
    if state.settings.lock().unwrap().remember_org_key {
        state.session.store_org_key(&new_key);
    }
    if let Some(g) = out.get("generation").and_then(|v| v.as_i64()) {
        let mut s = state.settings.lock().unwrap();
        if s.accept_generation(g as i32) {
            let _ = s.save(&state.config_dir);
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn grants(state: State<'_, AppState>, project_id: String) -> R<serde_json::Value> {
    state
        .call(
            reqwest::Method::GET,
            &format!("/v1/projects/{project_id}/grants"),
            Body::None,
            true,
        )
        .await
}

#[tauri::command]
pub async fn grant_access(
    state: State<'_, AppState>,
    project_id: String,
    user_id: String,
    permissions: Vec<String>,
    // The organisation's domain lists to apply to this grant. `None` keeps
    // what the grant already carries, so the "let them in" button does not
    // strip lists an owner set on purpose.
    domain_lists: Option<Vec<String>>,
    // The organisation role this grant follows. Only sent when `link` is set,
    // because absent and null mean different things to the server: absent
    // keeps the link it has, null unlinks (server 0017).
    access_role: Option<String>,
    link: Option<bool>,
) -> R<serde_json::Value> {
    let mut body = serde_json::json!({
        "user_id": user_id,
        "permissions": permissions,
        "expires_at": serde_json::Value::Null,
        "domain_lists": domain_lists,
    });
    if link.unwrap_or(false) {
        body["access_role"] = serde_json::json!(access_role);
    }
    state
        .call(
            reqwest::Method::POST,
            &format!("/v1/projects/{project_id}/grants"),
            Body::Json(body),
            true,
        )
        .await
}

// ---- the organisation's own roles -----------------------------------------

#[tauri::command]
pub async fn access_roles(state: State<'_, AppState>) -> R<serde_json::Value> {
    state.call(reqwest::Method::GET, "/v1/org/access-roles", Body::None, true).await
}
#[tauri::command]
pub async fn save_access_role(state: State<'_, AppState>, id: Option<String>, name: String, permissions: Vec<String>) -> R<serde_json::Value> {
    state.call(reqwest::Method::POST, "/v1/org/access-roles", Body::Json(serde_json::json!({ "id": id, "name": name, "permissions": permissions })), true).await
}
#[tauri::command]
pub async fn delete_access_role(state: State<'_, AppState>, id: String) -> R<serde_json::Value> {
    state.call(reqwest::Method::DELETE, &format!("/v1/org/access-roles/{id}"), Body::None, true).await
}

// ---- the organisation's domain lists --------------------------------------

#[tauri::command]
pub async fn org_domain_lists(state: State<'_, AppState>) -> R<serde_json::Value> {
    state.call(reqwest::Method::GET, "/v1/org/domain-lists", Body::None, true).await
}
#[tauri::command]
pub async fn save_org_domain_list(state: State<'_, AppState>, id: Option<String>, name: String, body: String) -> R<serde_json::Value> {
    state.call(reqwest::Method::POST, "/v1/org/domain-lists", Body::Json(serde_json::json!({ "id": id, "name": name, "body": body })), true).await
}
#[tauri::command]
pub async fn delete_org_domain_list(state: State<'_, AppState>, id: String) -> R<serde_json::Value> {
    state.call(reqwest::Method::DELETE, &format!("/v1/org/domain-lists/{id}"), Body::None, true).await
}

#[tauri::command]
pub async fn revoke_access(
    state: State<'_, AppState>,
    project_id: String,
    user_id: String,
) -> R<serde_json::Value> {
    state
        .call(
            reqwest::Method::DELETE,
            &format!("/v1/projects/{project_id}/grants/{user_id}"),
            Body::None,
            true,
        )
        .await
}

// ---------------------------------------------------------------------------
// local-only editing
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn personas(state: State<'_, AppState>) -> R<serde_json::Value> {
    sync_org_personas(&state).await;
    Ok(crate::agent::call("personas.list", serde_json::json!({})).await?)
}

/// The organisation's machines (server 0016), written where the agent reads
/// personas, so a team profile on a machine a colleague captured lists and
/// opens here like a built-in one. Best effort: offline, or a server older
/// than 0.3.7 (404), leaves the list as this computer has it.
async fn sync_org_personas(state: &AppState) {
    if mode_of(state) != "team" || state.session.token().is_none() {
        return;
    }
    let rows: serde_json::Value = match state
        .call(reqwest::Method::GET, "/v1/org/personas", Body::None, true)
        .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::debug!(error = %e.message, "no organisation personas");
            return;
        }
    };
    for row in rows.as_array().into_iter().flatten() {
        if let Some(persona) = row.get("persona") {
            if let Err(e) = keep_persona_here(persona) {
                tracing::warn!(error = %e.message, "could not keep an organisation persona");
            }
        }
    }
}

/// What a profile will claim, before it exists. See the agent for why this is
/// shown rather than left to be discovered after the fact.
#[tauri::command]
pub async fn preview(spec: serde_json::Value) -> R<serde_json::Value> {
    Ok(crate::agent::call("profile.preview", spec).await?)
}

/// Logins stored beside a profile: username, password, two-factor seed.
///
/// Local records use the Agent vault. Team records require the server's
/// RevealSecrets permission and are opened here under the organisation key.
/// One-shot local filling is a separate native operation below.
#[tauri::command]
pub async fn credentials(
    state: State<'_, AppState>,
    profile_id: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(
            crate::agent::call("credentials.list", serde_json::json!({ "profile_id": profile_id }))
                .await?,
        );
    }

    // The server omits sealed values for autofill-only viewers. Those rows
    // remain usable without an organisation key and are not damaged ciphertext.
    let rows: Vec<serde_json::Value> = state
        .call(
            reqwest::Method::GET,
            &format!("/v1/profiles/{profile_id}/credentials"),
            Body::None,
            true,
        )
        .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let get = |k: &str| row.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let id = get("id");
        let label = get("label");
        let site = get("site");
        let revision = get("revision");
        let autofill_only = row.get("autofill_only").and_then(|v| v.as_bool()) == Some(true);
        if autofill_only {
            out.push(serde_json::json!({
                "id": id,
                "profile_id": profile_id,
                "label": label,
                "site": site,
                "revision": revision,
                "autofill_only": true,
                "username": serde_json::Value::Null,
                "password": serde_json::Value::Null,
                "totp": serde_json::Value::Null,
                "notes": "",
                "unreadable": false,
            }));
            continue;
        }
        let org_key = state.org_key().ok_or_else(|| {
            ApiErr::coded(
                "err.noOrgKeyOpen",
                "This machine does not hold the organisation key, so it cannot read the logins \
                 stored for this profile. An owner or admin has to hand the key over first.",
            )
        })?;
        // A login this machine cannot open is shown as one it cannot open,
        // rather than dropped. Dropping it would read as "somebody deleted the
        // password", and the real answer — the organisation key was rotated
        // and this copy is stale — is one the operator can act on.
        let payload = crypto::open_credential(&org_key, &get("payload_enc"), &get("wrapped_dek"))
            .unwrap_or(serde_json::Value::Null);
        out.push(serde_json::json!({
            "id": id,
            "profile_id": profile_id,
            "label": label,
            "site": site,
            "revision": revision,
            "autofill_only": false,
            "username": payload.get("username").cloned().unwrap_or(serde_json::Value::Null),
            "password": payload.get("password").cloned().unwrap_or(serde_json::Value::Null),
            "totp": payload.get("totp").cloned().unwrap_or(serde_json::Value::Null),
            "notes": payload.get("notes").and_then(|v| v.as_str()).unwrap_or_default(),
            "unreadable": payload.is_null(),
        }));
    }
    Ok(serde_json::Value::Array(out))
}

#[tauri::command]
pub async fn save_credential(
    state: State<'_, AppState>,
    credential: serde_json::Value,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("credentials.upsert", credential).await?);
    }

    let org_key = state.org_key().ok_or_else(|| {
        ApiErr::coded(
            "err.noOrgKeySeal",
            "This machine does not hold the organisation key yet, so it cannot seal a login. \
             An owner or admin has to hand the key over first.",
        )
    })?;

    let field = |k: &str| credential.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let profile_id = field("profile_id").unwrap_or_default();
    let id = field("id").unwrap_or_default();

    // Normalised BEFORE sealing, and refused here if it is not a seed. The
    // server cannot check it — the whole point is that the server cannot read
    // it — so this is the only place a mistyped secret can be caught in front
    // of the person who typed it rather than at the moment they need to log in.
    let totp = match field("totp").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
        Some(raw) => Some(
            fury_shared::totp::Totp::parse(&raw)
                .map_err(|e| ApiErr::local(e.to_string()))?
                .to_uri(),
        ),
        None => None,
    };

    let payload = serde_json::json!({
        "username": field("username").filter(|v| !v.is_empty()),
        "password": field("password").filter(|v| !v.is_empty()),
        "totp": totp,
        "notes": field("notes").unwrap_or_default(),
    });
    let (payload_enc, wrapped_dek) = crypto::seal_credential(&org_key, &payload)
        .map_err(|e| ApiErr::local(format!("Could not seal the login: {e}")))?;
    let hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();

    let body = serde_json::json!({
        "label": field("label").unwrap_or_default(),
        "site": field("site").unwrap_or_default(),
        "payload_enc": hex(&payload_enc),
        "wrapped_dek": hex(&wrapped_dek),
    });

    if id.is_empty() {
        state
            .call(
                reqwest::Method::POST,
                &format!("/v1/profiles/{profile_id}/credentials"),
                Body::Json(body),
                true,
            )
            .await
    } else {
        state
            .call(
                reqwest::Method::PATCH,
                &format!("/v1/profiles/{profile_id}/credentials/{id}"),
                Body::Json(body),
                true,
            )
            .await
    }
}

/// Native local-vault authority, deliberately absent from the MCP/HTTP catalogs.
async fn prepare_team_credential_fill(
    state: &AppState,
    request: serde_json::Value,
    context: &TeamCredentialFillContext,
) -> R<serde_json::Value> {
    // A metadata-only list is useful without the organisation key, but opening
    // the sealed password remains a Tauri-only operation.
    if state.org_key().is_none() {
        return Err(ApiErr::coded("err.noOrgKeyOpen", "err.noOrgKeyOpen"));
    }
    let lock_token = state.locks.lock().unwrap().get(&context.profile_id).cloned()
        .ok_or_else(|| ApiErr::coded("cred.fillChanged", "cred.fillChanged"))?;
    if !valid_team_token(&lock_token) {
        return Err(ApiErr::coded("cred.fillChanged", "cred.fillChanged"));
    }

    for expired in remove_expired_team_autofill(state).await {
        discard_team_autofill_grant(state, &expired).await;
    }
    if !team_autofill_has_capacity(state, &context.profile_id).await {
        return Err(ApiErr::coded("cred.fillLimit", "cred.fillLimit"));
    }

    let issued: serde_json::Value = state.call(
        reqwest::Method::POST,
        &format!("/v1/profiles/{}/credentials/{}/autofill", context.profile_id, context.credential_id),
        Body::Json(serde_json::json!({
            "action":"issue",
            "lock_token":lock_token,
            "expected_revision":context.revision,
        })),
        true,
    ).await?;
    let token = issued.get("token").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
    if !valid_team_token(&token) {
        return Err(ApiErr::coded("cred.fillChanged", "cred.fillChanged"));
    }
    let issued_revision = issued.get("revision").and_then(|v| v.as_str()).unwrap_or_default();
    let issued_site = issued.get("site").and_then(|v| v.as_str()).unwrap_or_default();
    let expires_in_ms = issued.get("expires_in_ms").and_then(|v| v.as_u64()).unwrap_or(0);
    if uuid::Uuid::parse_str(issued_revision).ok() != uuid::Uuid::parse_str(&context.revision).ok()
        || issued_site != context.site
        || expires_in_ms == 0
        || expires_in_ms > TEAM_AUTOFILL_TTL.as_millis() as u64
    {
        let _ = revoke_team_autofill_token(state, &context.profile_id, &context.credential_id, &token).await;
        return Err(ApiErr::coded("cred.fillChanged", "cred.fillChanged"));
    }

    let preview = match crate::agent::call::<serde_json::Value>("credentials.fill", request).await {
        Ok(preview) => preview,
        Err(error) => {
            let _ = revoke_team_autofill_token(state, &context.profile_id, &context.credential_id, &token).await;
            return Err(error.into());
        }
    };
    let grant_id = preview.get("grant_id").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
    let agent_expiry = preview.get("expires_at_ms").and_then(|v| v.as_u64()).unwrap_or(0);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    let expected_origin = reqwest::Url::parse(&context.site)
        .map(|url| url.origin().ascii_serialization())
        .unwrap_or_default();
    let server_expiry = now_ms.saturating_add(expires_in_ms);
    let expires_at_ms = agent_expiry.min(server_expiry);
    let grant_valid = uuid::Uuid::parse_str(&grant_id).is_ok()
        && !expected_origin.is_empty()
        && preview.get("origin").and_then(|v| v.as_str()) == Some(expected_origin.as_str())
        && preview.get("field").and_then(|v| v.as_str()).is_some_and(|field| !field.is_empty())
        && agent_expiry > now_ms
        && agent_expiry <= now_ms.saturating_add(TEAM_AUTOFILL_TTL.as_millis() as u64 + 1_000)
        && expires_at_ms > now_ms;
    if !grant_valid {
        if uuid::Uuid::parse_str(&grant_id).is_ok() {
            let invalid = TeamAutofillGrant {
                grant_id,
                profile_id: context.profile_id.clone(),
                token,
                lock_token,
                credential_id: context.credential_id.clone(),
                revision: context.revision.clone(),
                site: context.site.clone(),
                run_id: context.run_id.clone(),
                tab_id: context.tab_id.clone(),
                expires: std::time::Instant::now(),
            };
            discard_team_autofill_grant(state, &invalid).await;
        } else {
            let _ = revoke_team_autofill_token(state, &context.profile_id, &context.credential_id, &token).await;
        }
        return Err(ApiErr::coded("cred.fillTarget", "cred.fillTarget"));
    }

    let grant = TeamAutofillGrant {
        grant_id,
        profile_id: context.profile_id.clone(),
        token,
        lock_token,
        credential_id: context.credential_id.clone(),
        revision: context.revision.clone(),
        site: context.site.clone(),
        run_id: context.run_id.clone(),
        tab_id: context.tab_id.clone(),
        expires: std::time::Instant::now()
            + std::time::Duration::from_millis(expires_at_ms.saturating_sub(now_ms)),
    };
    if let Err(untracked) = insert_team_autofill(state, grant).await {
        discard_team_autofill_grant(state, &untracked).await;
        return Err(ApiErr::coded("cred.fillLimit", "cred.fillLimit"));
    }
    let mut preview = preview;
    preview["expires_at_ms"] = serde_json::json!(expires_at_ms);
    Ok(preview)
}

async fn consume_team_credential_fill(
    state: &AppState,
    request: serde_json::Value,
    context: &TeamCredentialFillContext,
) -> R<serde_json::Value> {
    let grant_id = request.pointer("/command/grant_id").and_then(|v| v.as_str()).unwrap_or_default();
    let active_lock = state.locks.lock().unwrap().get(&context.profile_id).cloned();
    let grant = {
        let mut grants = state.team_autofill.lock().await;
        let Some(existing) = grants.get(grant_id) else {
            return Err(ApiErr::coded("cred.fillSpent", "cred.fillSpent"));
        };
        if !team_grant_matches(
            existing,
            context,
            active_lock.as_deref().unwrap_or_default(),
        ) {
            return Err(ApiErr::coded("cred.fillChanged", "cred.fillChanged"));
        }
        grants.remove(grant_id).expect("grant was checked while locked")
    };
    if grant.expires <= std::time::Instant::now() {
        discard_team_autofill_grant(state, &grant).await;
        return Err(ApiErr::coded("cred.fillSpent", "cred.fillSpent"));
    }
    let Some(org_key) = state.org_key() else {
        discard_team_autofill_grant(state, &grant).await;
        return Err(ApiErr::coded("err.noOrgKeyOpen", "err.noOrgKeyOpen"));
    };

    let consumed: serde_json::Value = match state.call(
        reqwest::Method::POST,
        &format!("/v1/profiles/{}/credentials/{}/autofill", context.profile_id, context.credential_id),
        Body::Json(serde_json::json!({
            "action":"consume",
            "lock_token":grant.lock_token,
            "token":grant.token,
        })),
        true,
    ).await {
        Ok(consumed) => consumed,
        Err(error) => {
            discard_team_autofill_grant(state, &grant).await;
            return Err(error);
        }
    };
    let consumed_revision = consumed.get("revision").and_then(|v| v.as_str()).unwrap_or_default();
    let consumed_site = consumed.get("site").and_then(|v| v.as_str()).unwrap_or_default();
    let payload_enc = consumed.get("payload_enc").and_then(|v| v.as_str()).unwrap_or_default();
    let wrapped_dek = consumed.get("wrapped_dek").and_then(|v| v.as_str()).unwrap_or_default();
    if uuid::Uuid::parse_str(consumed_revision).ok() != uuid::Uuid::parse_str(&context.revision).ok()
        || consumed_site != context.site
        || payload_enc.is_empty()
        || wrapped_dek.is_empty()
    {
        discard_team_autofill_grant(state, &grant).await;
        return Err(ApiErr::coded("cred.fillChanged", "cred.fillChanged"));
    }
    let payload = match crypto::open_credential(&org_key, payload_enc, wrapped_dek) {
        Ok(payload) => payload,
        Err(_) => {
            discard_team_autofill_grant(state, &grant).await;
            return Err(ApiErr::coded("err.staleOrgKey", "err.staleOrgKey"));
        }
    };
    let Some(password) = payload.get("password").and_then(|v| v.as_str()).filter(|value| valid_team_password(value)).map(str::to_owned) else {
        discard_team_autofill_grant(state, &grant).await;
        return Err(ApiErr::coded("cred.fillPassword", "cred.fillPassword"));
    };
    drop(payload);

    let mut agent_request = request;
    agent_request["team_credential"]["password"] = serde_json::json!(password);
    match crate::agent::call::<serde_json::Value>("credentials.fill", agent_request).await {
        Ok(result) => Ok(result),
        Err(error) => {
            let _ = revoke_agent_team_grant(&grant).await;
            Err(error.into())
        }
    }
}

#[tauri::command]
pub async fn fill_credential(
    state: State<'_, AppState>,
    request: serde_json::Value,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if request.pointer("/command/action").and_then(|v| v.as_str()) == Some("tabs") {
        if !has_exact_keys(&request, &["id", "command"])
            || !has_exact_keys(&request["command"], &["action"])
            || request.get("id").and_then(|v| v.as_str()).is_none_or(|id| id.trim().is_empty() || id.len() > 256)
        {
            return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
        }
        return Ok(crate::agent::call("credentials.fill", request).await?);
    }
    if local_for(&state, origin.as_deref()) {
        if request.get("team_credential").is_some() {
            return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
        }
        return Ok(crate::agent::call("credentials.fill", request).await?);
    }

    let (profile_id, tab_id, run_id, action) = team_fill_envelope(&request)?;
    let (credential_id, revision, site) = team_credential_fields(&request)?;
    let context = TeamCredentialFillContext {
        profile_id,
        tab_id,
        run_id,
        credential_id,
        revision,
        site,
    };
    match action.as_str() {
        "prepare" => {
            if request.pointer("/command/credential_id").and_then(|v| v.as_str()) != Some(context.credential_id.as_str()) {
                return Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments"));
            }
            prepare_team_credential_fill(&state, request, &context).await
        }
        "use" => consume_team_credential_fill(&state, request, &context).await,
        "revoke" => {
            let grant_id = request.pointer("/command/grant_id").and_then(|v| v.as_str()).unwrap_or_default();
            let tracked = {
                let mut grants = state.team_autofill.lock().await;
                match grants.get(grant_id) {
                    Some(grant) if team_grant_fields_match(
                        grant, &context,
                    ) => grants.remove(grant_id),
                    Some(_) => return Err(ApiErr::coded("cred.fillChanged", "cred.fillChanged")),
                    None => None,
                }
            };
            if let Some(grant) = tracked {
                discard_team_autofill_grant(&state, &grant).await;
            } else {
                crate::agent::call::<serde_json::Value>("credentials.fill", request).await?;
            }
            Ok(serde_json::json!({"status":"revoked"}))
        }
        _ => Err(ApiErr::coded("cred.fillArguments", "cred.fillArguments")),
    }
}

#[tauri::command]
pub async fn delete_credential(
    state: State<'_, AppState>,
    id: String,
    profile_id: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("credentials.delete", serde_json::json!({ "id": id, "profile_id": profile_id })).await?);
    }
    state
        .call(
            reqwest::Method::DELETE,
            &format!("/v1/profiles/{profile_id}/credentials/{id}"),
            Body::None,
            true,
        )
        .await
}

/// Six digits and how long they last.
///
/// The seed itself never comes back here and never reaches the webview. A
/// webview is a browser engine: anything handed to it is in a heap that a page
/// bug, an extension or a crash dump can reach, and a two-factor seed is the
/// one value in this product that is worth more than the password beside it.
/// The agent holds it and returns the code.
#[tauri::command]
pub async fn totp_code(
    state: State<'_, AppState>,
    profile_id: String,
    id: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call(
            "credentials.code",
            serde_json::json!({ "profile_id": profile_id, "id": id }),
        )
        .await?);
    }

    // In team mode the seed lives on the server sealed, so it is fetched,
    // opened here, used, and dropped — it is never written to this machine and
    // never handed to the webview. The code is computed in this process, so
    // what crosses into the interface is six digits and a countdown.
    let org_key = state.org_key().ok_or_else(|| {
        ApiErr::coded(
            "err.noOrgKeyOpen",
            "This machine does not hold the organisation key, so it cannot read the \
             two-factor seed.",
        )
    })?;

    let rows: Vec<serde_json::Value> = state
        .call(
            reqwest::Method::GET,
            &format!("/v1/profiles/{profile_id}/credentials"),
            Body::None,
            true,
        )
        .await?;
    let row = rows
        .iter()
        .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
        .ok_or_else(|| ApiErr::local("No such login."))?;

    let get = |k: &str| row.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let payload = crypto::open_credential(&org_key, &get("payload_enc"), &get("wrapped_dek"))
        .map_err(|_| {
            ApiErr::coded(
                "err.staleOrgKey",
                "This login was sealed with a different organisation key. The key was \
                 probably rotated after this machine received its copy.",
            )
        })?;
    let seed = payload
        .get("totp")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ApiErr::local("This login has no two-factor seed."))?;

    let totp = fury_shared::totp::Totp::parse(seed).map_err(|e| ApiErr::local(e.to_string()))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Ok(serde_json::json!({
        "code": totp.code_at(now),
        "seconds_remaining": totp.seconds_remaining(now),
        "next": totp.code_at(now + totp.seconds_remaining(now)),
    }))
}

#[tauri::command]
pub async fn proxies(
    state: State<'_, AppState>,
    origin: Option<String>,
) -> R<serde_json::Value> {
    // `origin` is which world's proxies: a local profile on a shell that is
    // also connected to a server picks from this machine's list, not the
    // team's. Absent, the shell's mode decides, as before.
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("proxies.list", serde_json::json!({})).await?);
    }
    // Reshaped into what the local store returns, so the interface has one
    // proxy and not two. The password is absent rather than empty: the server
    // never sends it, and a blank string would read as "no password set".
    let remote: Vec<fury_shared::api::ProxySummary> = state
        .call(reqwest::Method::GET, "/v1/proxies", Body::None, true)
        .await?;
    Ok(serde_json::Value::Array(
        remote
            .into_iter()
            .map(|p| {
                let (host, port) = p
                    .display
                    .rsplit_once(':')
                    .map(|(h, port)| (h.to_string(), port.parse::<u16>().unwrap_or(0)))
                    .unwrap_or((p.display.clone(), 0));
                serde_json::json!({
                    "id": p.id.to_string(),
                    "name": p.name,
                    "kind": p.kind,
                    "host": host,
                    "port": port,
                    "username": serde_json::Value::Null,
                    "password": serde_json::Value::Null,
                    "last_country": p.country,
                    "last_ip": serde_json::Value::Null,
                    "rotate_url": serde_json::Value::Null,
                    "checker_url": serde_json::Value::Null,
                    "shared_with_profiles": p.shared_with_profiles,
                    // The login and password exist, on the server, sealed: the
                    // form says "saved" instead of showing two empty fields
                    // that read as lost (tester, 15.10.2026).
                    "sealed": true,
                    // Who added it, and whether this account may change it:
                    // the form says so on opening instead of refusing at Save
                    // (tester, 20.10.2026). Null from an older server.
                    "added_by": p.added_by,
                    "may_change": p.may_change,
                })
            })
            .collect(),
    ))
}

#[tauri::command]
pub async fn proxy_pools() -> R<serde_json::Value> {
    Ok(crate::agent::call("proxyPools.list", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn save_proxy_pool(
    id: Option<String>,
    name: String,
    members: serde_json::Value,
) -> R<serde_json::Value> {
    Ok(crate::agent::call("proxyPools.save", serde_json::json!({ "id": id, "name": name, "members": members })).await?)
}

#[tauri::command]
pub async fn delete_proxy_pool(id: String) -> R<serde_json::Value> {
    Ok(crate::agent::call("proxyPools.delete", serde_json::json!({ "id": id })).await?)
}

#[tauri::command]
pub async fn recover_proxy_lease(
    id: String,
    confirm_closed: bool,
) -> R<serde_json::Value> {
    Ok(crate::agent::call("proxyPools.recoverLease", serde_json::json!({ "id": id, "confirm_closed": confirm_closed })).await?)
}

#[tauri::command]
pub async fn renew_proxy_session(
    state: State<'_, AppState>, id: String, expected_revision: String, origin: Option<String>,
) -> R<serde_json::Value> {
    if !local_for(&state, origin.as_deref()) {
        return Err(ApiErr::coded("ps.localOnly", "Session changes here apply to this machine's saved proxies only"));
    }
    Ok(crate::agent::call("proxies.renewSession", serde_json::json!({"id":id,"expected_revision":expected_revision})).await?)
}

/// This machine's saved proxies whose secrets the keychain will not open now,
/// and asking it again. Local proxies only: a team's are sealed under the
/// organisation key, not the keychain.
#[tauri::command]
pub async fn vault_status(retry: bool) -> R<serde_json::Value> {
    let method = if retry { "vault.retry" } else { "vault.status" };
    Ok(crate::agent::call(method, serde_json::json!({})).await?)
}

/// Save a proxy.
///
/// In team mode the credentials are sealed here, before anything leaves this
/// process: a per-proxy data key seals `{username, password}`, and only that
/// key is wrapped under the organisation key. The server receives two blobs it
/// cannot read.
///
/// Two layers rather than one because of what happens when somebody leaves.
/// Removing a member means rotating the organisation key, and with this shape
/// that is re-wrapping one small key per proxy — not re-encrypting every secret
/// the team owns.
#[tauri::command]
pub async fn save_proxy(
    state: State<'_, AppState>,
    proxy: serde_json::Value,
    origin: Option<String>,
) -> R<serde_json::Value> {
    save_proxy_inner(state, proxy, origin, None).await
}

async fn save_proxy_inner(
    state: State<'_, AppState>, proxy: serde_json::Value, origin: Option<String>,
    import: Option<(uuid::Uuid, &TeamImportTarget)>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("proxies.upsert", proxy).await?);
    }

    let id = proxy.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();

    let org_key = import.map(|(_,target)|target.org_key).or_else(||state.org_key()).ok_or_else(|| {
        ApiErr::coded("err.noOrgKeySeal", 
            "This machine does not hold the organisation key yet, so it cannot seal a proxy's \
             credentials. An owner or admin has to hand the key over first.",
        )
    })?;

    let field = |k: &str| proxy.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let mut credentials = fury_shared::api::ProxyCredentials {
        username: field("username").filter(|v| !v.is_empty()),
        password: field("password").filter(|v| !v.is_empty()),
    };
    let hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut body = serde_json::json!({
        "name": field("name").unwrap_or_default(),
        "kind": field("kind").unwrap_or_else(|| "socks5".into()),
        "host": field("host").unwrap_or_default(),
        "port": proxy.get("port").and_then(|v| v.as_i64()).unwrap_or(0),
    });

    // Editing without touching the credentials is the ordinary case — a
    // renamed exit, a corrected port — and the form cannot show a password it
    // never received. An empty password on an edit therefore means "leave it",
    // not "clear it", which is the only reading that does not silently break a
    // working proxy.
    let touching_credentials = id.is_empty()
        || credentials.username.is_some()
        || credentials.password.is_some();
    // One half typed on an edit: the two are sealed together, so the other
    // half has to come from what is stored, or it is sealed as nothing. A new
    // password used to erase the login this way. WireGuard keeps its whole
    // config in the password and has no login to keep.
    let one_half = credentials.username.is_some() != credentials.password.is_some();
    if !id.is_empty() && one_half && field("kind").as_deref() != Some("wireguard") {
        let (_, stored) = stored_proxy_credentials(&state, &org_key, &id).await.map_err(|e| {
            if e.status == 403 {
                ApiErr::coded(
                    "err.proxyBothHalves",
                    "Type both the login and the password: they are saved together, and this \
                     account may not read the stored ones to keep the half left blank.",
                )
            } else {
                e
            }
        })?;
        credentials.username = credentials.username.or(stored.username);
        credentials.password = credentials.password.or(stored.password);
    }
    if touching_credentials {
        let (credentials_enc, wrapped_dek) = crypto::seal_proxy_credentials(&org_key, &credentials)
            .map_err(|e| ApiErr::local(format!("Could not seal the credentials: {e}")))?;
        body["credentials_enc"] = serde_json::json!(hex(&credentials_enc));
        body["wrapped_dek"] = serde_json::json!(hex(&wrapped_dek));
    }

    if id.is_empty() {
        body["project_id"] = serde_json::Value::Null;
        if let Some((request,target)) = import {
            body["import_request_id"] = serde_json::json!(request);
            return state.call_to(&target.base,Some(&target.token),reqwest::Method::POST,"/v1/proxies",Body::Json(body)).await;
        }
        state.call(reqwest::Method::POST, "/v1/proxies", Body::Json(body), true).await
    } else {
        state
            .call(reqwest::Method::PATCH, &format!("/v1/proxies/{id}"), Body::Json(body), true)
            .await
    }
}

/// The URL the agent's `parse_upstream` reads. A WireGuard proxy's secret is
/// its whole .conf, sealed where a password goes, and the URL carries it there
/// as unpadded base64url: the agent's `wireguard::url` and the interface's
/// `proxyUrl.ts` build the same string.
fn proxy_url(kind: &str, host: &str, port: i64, user: Option<String>, pass: Option<String>) -> String {
    if kind == "wireguard" {
        use base64::Engine;
        let blob = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(pass.unwrap_or_default());
        return format!("wireguard://wg:{blob}@{host}:{port}");
    }
    fury_shared::proxy_list::proxy_url(kind, host, port as u16, user.as_deref(), pass.as_deref())
}

/// A team proxy as the server stores it (kind, host, port), with its login
/// and password opened here. Needs `reveal_secrets` on the server, and is
/// recorded there as a reveal.
async fn stored_proxy_credentials(
    state: &State<'_, AppState>,
    org_key: &[u8; 32],
    id: &str,
) -> R<(serde_json::Value, fury_shared::api::ProxyCredentials)> {
    let sealed: serde_json::Value = state
        .call(reqwest::Method::GET, &format!("/v1/proxies/{id}/credentials"), Body::None, true)
        .await?;
    let hex = |k: &str| -> R<Vec<u8>> {
        let v = sealed.get(k).and_then(|v| v.as_str()).unwrap_or_default();
        (0..v.len())
            .step_by(2)
            .map(|i| {
                u8::from_str_radix(v.get(i..i + 2).unwrap_or(""), 16)
                    .map_err(|_| ApiErr::local(format!("{k} is not hex")))
            })
            .collect()
    };
    let creds = crypto::open_proxy_credentials(org_key, &hex("credentials_enc")?, &hex("wrapped_dek")?)
        .map_err(|e| ApiErr::local(format!("Could not open this proxy's credentials: {e}")))?;
    Ok((sealed, creds))
}

/// The proxy as a URL the agent can dial. In local mode that is what the
/// interface sent; on a team server the credentials are sealed, so they are
/// fetched and opened here — the interface never sees a password.
async fn resolve_proxy_url(
    state: &State<'_, AppState>,
    url: String,
    proxy_id: Option<String>,
    origin: Option<&str>,
) -> R<String> {
    let url = match proxy_id.filter(|_| !local_for(state, origin)) {
        None => url,
        Some(id) => {
            let org_key = state.org_key().ok_or_else(|| {
                ApiErr::coded(
                    "err.noOrgKeySeal",
                    "This machine does not hold the organisation key, so it cannot open this \
                     proxy's credentials to check it.",
                )
            })?;

            let (sealed, creds) = stored_proxy_credentials(state, &org_key, &id).await?;

            let s = |k: &str| sealed.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
            let port = sealed.get("port").and_then(|v| v.as_i64()).unwrap_or(0);
            proxy_url(&s("kind"), &s("host"), port, creds.username, creds.password)
        }
    };
    Ok(url)
}

#[tauri::command]
pub async fn check_proxy(
    state: State<'_, AppState>,
    url: String,
    checker_url: Option<String>,
    // proxy_id is set when checking a proxy already stored on a server: the
    // interface has no password to build a URL from, so the credentials are
    // fetched and opened here instead.
    proxy_id: Option<String>,
    origin: Option<String>,
) -> R<serde_json::Value> {
    let local = local_for(&state, origin.as_deref());
    let stored_id = proxy_id.clone().filter(|_| local);
    let url = resolve_proxy_url(&state, url, proxy_id, origin.as_deref()).await?;
    // The check itself always runs on this machine, in both modes: it is the
    // machine whose exit the answer describes.
    Ok(crate::agent::call(
        "proxies.check",
        // The id, when there is one, so the agent can remember what it learned
        // and a launch that follows this exit does not ask again.
        serde_json::json!({ "url": url, "checker_url": checker_url, "id": stored_id }),
    )
    .await?)
}

/// Global first hop stays on this machine, even while the shell uses a team.
#[tauri::command]
pub async fn front_proxy_settings() -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("network.front_proxy.get", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn system_front_proxy() -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("network.front_proxy.system", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn save_front_proxy_settings(config: serde_json::Value) -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("network.front_proxy.set", config).await?)
}

#[tauri::command]
pub async fn test_front_proxy(config: serde_json::Value) -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("network.front_proxy.test", config).await?)
}

#[tauri::command]
pub async fn local_api_settings() -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("localApi.settings.get", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn save_local_api_settings(enabled: bool, port: u16, compatibility_enabled: Option<bool>, compatibility_port: Option<u16>) -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    let mut settings=serde_json::json!({"enabled":enabled,"port":port});
    if let Some(value)=compatibility_enabled { settings["compatibility_enabled"]=serde_json::json!(value); }
    if let Some(value)=compatibility_port { settings["compatibility_port"]=serde_json::json!(value); }
    Ok(crate::agent::call(
        "localApi.settings.save",
        settings,
    ).await?)
}

#[tauri::command]
pub async fn test_local_api_connection(token: String, compatibility: bool) -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("localApi.connection.test",serde_json::json!({"token":token,"compatibility":compatibility})).await?)
}

#[tauri::command]
pub async fn local_api_tokens() -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("localApi.tokens.list", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn create_local_api_token(
    name: String,
    scopes: Vec<String>,
    expires_in_days: Option<i64>,
    never_expires: bool,
) -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call(
        "localApi.tokens.create",
        serde_json::json!({ "name": name, "scopes": scopes, "expires_in_days": expires_in_days, "never_expires": never_expires }),
    ).await?)
}

#[tauri::command]
pub async fn revoke_local_api_token(id: String) -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("localApi.tokens.revoke", serde_json::json!({ "id": id })).await?)
}

#[tauri::command]
pub async fn rotate_legacy_api_token() -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("localApi.legacyToken.rotate", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn revoke_legacy_api_token() -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("localApi.legacyToken.revoke", serde_json::json!({})).await?)
}

/// The check step by step, with the first failure named — see
/// agent/src/diagnose.rs. Same URL resolution as `check_proxy`.
#[tauri::command]
pub async fn diagnose_proxy(
    state: State<'_, AppState>,
    url: String,
    checker_url: Option<String>,
    proxy_id: Option<String>,
) -> R<serde_json::Value> {
    let stored_id = proxy_id.clone();
    let url = resolve_proxy_url(&state, url, proxy_id, None).await?;
    Ok(crate::agent::call(
        "proxies.diagnose",
        serde_json::json!({ "url": url, "checker_url": checker_url, "id": stored_id }),
    )
    .await?)
}

#[tauri::command]
pub async fn rotate_proxy(state: State<'_, AppState>, id: String, origin: Option<String>) -> R<serde_json::Value> {
    if !local_for(&state, origin.as_deref()) {
        return Err(ApiErr::coded(
            "err.proxyCheckNotBuilt",
            "Checking a proxy on a team server is not built yet — its credentials are sealed, and \
             the check would run without them.",
        ));
    }
    Ok(crate::agent::call("proxies.rotate", serde_json::json!({ "id": id })).await?)
}

#[tauri::command]
pub async fn delete_proxy(
    state: State<'_, AppState>,
    id: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("proxies.delete", serde_json::json!({ "id": id })).await?);
    }
    state
        .call(reqwest::Method::DELETE, &format!("/v1/proxies/{id}"), Body::None, true)
        .await
}

/// The proxy a profile form names, in either shape the form has ever sent.
fn proxy_id_of(profile: &serde_json::Value) -> Option<&str> {
    let flat = profile.get("proxy_id").and_then(|v| v.as_str());
    let nested = profile.get("proxy").and_then(|p| p.get("id")).and_then(|v| v.as_str());
    flat.filter(|v| !v.is_empty()).or_else(|| nested.filter(|v| !v.is_empty()))
}

#[cfg(test)]
mod save_profile_tests {
    use super::proxy_id_of;
    use serde_json::json;

    #[test]
    fn local_permissions_follow_the_shared_serialized_contract() {
        let permissions = super::all_permissions();
        assert_eq!(permissions.len(), fury_shared::rbac::Perm::ALL.len());
        for name in ["view", "export_cookies", "manage_access", "read_site_activity", "manage_site_data", "manage_groups"] {
            assert!(permissions.iter().any(|value| value == name), "Missing local right {name}");
        }
        let unique: std::collections::BTreeSet<_> = permissions.iter().collect();
        assert_eq!(unique.len(), permissions.len());
    }

    #[test]
    fn the_dialog_shape_names_a_proxy() {
        // What ProfileDialog.tsx sends since 02.08.2026.
        assert_eq!(proxy_id_of(&json!({ "proxy_id": "px-1" })), Some("px-1"));
    }

    #[test]
    fn the_old_nested_shape_still_does() {
        assert_eq!(proxy_id_of(&json!({ "proxy": { "id": "px-2" } })), Some("px-2"));
    }

    #[test]
    fn nothing_and_empty_are_none() {
        assert_eq!(proxy_id_of(&json!({})), None);
        assert_eq!(proxy_id_of(&json!({ "proxy_id": "" })), None);
        assert_eq!(proxy_id_of(&json!({ "proxy_id": null, "proxy": null })), None);
    }
}

#[tauri::command]
pub async fn save_profile(
    state: State<'_, AppState>,
    profile: serde_json::Value,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("profiles.upsert", profile).await?);
    }

    let s = |k: &str| profile.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let list = |k: &str| -> Vec<String> {
        profile
            .get(k)
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    fury_shared::profile_startup::validate(&list("start_urls"))
        .map_err(|code|ApiErr::coded(code,code))?;
    // `proxy_id` first, `proxy.id` second. The dialog has sent the id alone
    // since 02.08.2026 -- the agent's upsert refused `{proxy: {id}}` with
    // `missing field name` -- and this branch kept reading the nested shape
    // from 31.07, so every team profile created or edited from the dialog was
    // refused as having no proxy while a proxy sat selected on the Proxy tab.
    // Bulk creation takes another path and worked, which is why the report
    // (21.09.2026, a self-hosted server) said "the batch made them, editing
    // one dies". The gate the dialog grew that day sat in front of the button;
    // the refusal was behind it.
    let proxy_id = proxy_id_of(&profile).ok_or_else(|| {
            ApiErr::coded("err.teamProfileNeedsProxy", 
                "A team profile needs a proxy. Everything the browser does goes through one.",
            )
        })?;

    let body = serde_json::json!({
        "name": s("name"),
        "notes": s("notes"),
        "status": s("status"),
        "tags": list("tags"),
        "timezone": s("timezone"),
        "languages": list("languages"),
        "overrides": profile.get("overrides").cloned().unwrap_or_else(|| serde_json::json!({})),
        "proxy_id": proxy_id,
        "start_urls": list("start_urls"),
    });

    let id = s("id");
    if id.is_empty() {
        // New. The seed is generated here, once, and never again — see the
        // comment on the server's create endpoint for why it cannot move.
        let seed: u64 = {
            use rand::Rng;
            rand::thread_rng().gen()
        };
        let project_id = s("project_id");
        if project_id.is_empty() {
            return Err(ApiErr::coded("err.teamProfileNeedsProject", 
                "A team profile has to live in a project — that is what carries access to it.",
            ));
        }
        let mut body = body;
        body["persona_id"] = serde_json::json!(s("persona_id"));
        body["fp_seed"] = serde_json::json!(fury_shared::persona::seed::to_hex(seed));
        // The start a new local profile gets in the agent, for a team one: the
        // server stores overrides and holds no opinion about them.
        if let Some(persona) = fury_shared::catalogue::all().into_iter().find(|p| p.id == s("persona_id")) {
            let mut overrides: fury_shared::overrides::MachineOverrides =
                serde_json::from_value(body["overrides"].clone()).unwrap_or_default();
            overrides.settle_for_new_profile(&persona);
            body["overrides"] = serde_json::to_value(&overrides).unwrap_or(body["overrides"].clone());
        }
        state
            .call(
                reqwest::Method::POST,
                &format!("/v1/projects/{project_id}/profiles"),
                Body::Json(body),
                true,
            )
            .await
    } else {
        state
            .call(
                reqwest::Method::PATCH,
                &format!("/v1/profiles/{id}"),
                Body::Json(body),
                true,
            )
            .await
    }
}

#[tauri::command]
pub async fn delete_profile(
    state: State<'_, AppState>,
    id: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("profiles.delete", serde_json::json!({ "id": id })).await?);
    }
    state
        .call(reqwest::Method::DELETE, &format!("/v1/profiles/{id}"), Body::None, true)
        .await
}

#[tauri::command]
pub async fn export_project(
    id: String,
    path: String,
    passphrase: String,
    with_data: bool,
) -> R<serde_json::Value> {
    Ok(crate::agent::call(
        "projects.export",
        serde_json::json!({ "id": id, "path": path, "passphrase": passphrase, "with_data": with_data }),
    )
    .await?)
}

#[tauri::command]
pub async fn import_project(path: String, passphrase: String) -> R<serde_json::Value> {
    Ok(crate::agent::call(
        "projects.import",
        serde_json::json!({ "path": path, "passphrase": passphrase }),
    )
    .await?)
}

#[tauri::command]
/// Everything deleted and not yet gone, from both worlds.
///
/// It used to show one, chosen by the shell's mode, and I wrote that down as a
/// deliberate limit -- restoring is a different call in each. The limit was
/// wrong and produced the obvious thing: delete a local profile while connected
/// to a server and it goes into a bin you cannot open. Three profiles, deleted
/// and reported missing, sitting in the store the whole time.
///
/// Both, then, tagged with where they came from, and restore and purge follow
/// the tag.
pub async fn trash(state: State<'_, AppState>) -> R<Vec<UiProfile>> {
    let is_local = mode_of(&state) == "local";
    let mut local: Vec<crate::agent::LocalProfile> =
        crate::agent::call("profiles.trash", serde_json::json!({}))
            .await
            .unwrap_or_default();
    let mut from_server: Vec<crate::agent::LocalProfile> = Vec::new();
    if !is_local {
        // A server that stumbles costs the server's rows, not this machine's.
        from_server = state
            .call(reqwest::Method::GET, "/v1/profiles/trash", Body::None, true)
            .await
            .unwrap_or_default();
    }
    let local_count = local.len();
    local.append(&mut from_server);
    Ok(local
        .into_iter()
        .enumerate()
        .map(|(i, p)| UiProfile {
            allow_no_proxy: p.allow_no_proxy,
            proxy_pool_id: p.proxy_pool_id,
            proxy_pool_name: p.proxy_pool_name,
            proxy: p.proxy.map(|x| UiProxy {
                display: format!("{}:{}", x.host, x.port),
                has_rotation: x.has_rotation,
                country: x.last_country,
                last_ip: x.last_ip,
                last_timezone: None,
                id: x.id,
                name: x.name,
                kind: x.kind,
            }),
            permissions: all_permissions(),
            blocklists: Vec::new(),
            notes: String::new(),
            status: String::new(),
            start_urls: Vec::new(),
            lock: None,
            running: false,
            // Carries the deletion time, not the last launch: in the trash the
            // question is when it went, not when it last ran.
            last_opened_at: p.last_opened_at,
            id: p.id,
            project_id: p.project_id,
            project_name: p.project_name,
            name: p.name,
            tags: p.tags,
            persona_id: p.persona_id,
            fp_seed: p.fp_seed,
            timezone: p.timezone,
            languages: p.languages,
            overrides: p.overrides,
            shared_with: 0,
            // The local rows were appended first, so the boundary is an index
            // rather than a flag on the row -- the agent and the server return
            // the same shape and neither says which it is.
            origin: if i < local_count { "local" } else { "team" },
        })
        .collect())
}

/// Business groups are metadata, never browser configuration or permissions.
#[tauri::command]
pub async fn profile_groups(
    state: State<'_, AppState>, project_id: Option<String>, origin: String,
    edit: Option<fury_shared::profile_groups::Edit>,
) -> R<serde_json::Value> {
    if let Some(edit) = &edit {
        edit.validate().map_err(|code| ApiErr::coded(code, code))?;
    }
    if origin == "local" {
        return Ok(crate::agent::call(if edit.is_some(){"profileGroups.edit"}else{"profileGroups.list"},
            serde_json::json!({"project_id":project_id,"edit":edit})).await?);
    }
    if origin != "team" { return Err(ApiErr::coded("pw.noPermission", "Shared project groups are not available")); }
    let project = project_id.and_then(|id|uuid::Uuid::parse_str(&id).ok())
        .ok_or_else(||ApiErr::coded("groups.missing", "Select an available project"))?;
    state.call(if edit.is_some(){reqwest::Method::POST}else{reqwest::Method::GET},
        &format!("/v1/projects/{project}/groups"),
        match edit {Some(edit)=>Body::Json(serde_json::to_value(edit).unwrap()),None=>Body::None},true).await
}

/// Operator annotations only: never round-trip a stale browser configuration.
#[tauri::command]
pub async fn patch_profile_metadata(
    state: State<'_, AppState>, id: String, edit: fury_shared::profile_metadata::Edit, origin: String,
) -> R<serde_json::Value> {
    if origin == "local" {
        return Ok(crate::agent::call("profiles.patchMetadata", serde_json::json!({"id":id,"edit":edit})).await?);
    }
    if origin != "team" {
        return Err(ApiErr::coded("pw.noPermission", "Shared profiles are read-only in the annotation editor"));
    }
    let id = uuid::Uuid::parse_str(&id).map_err(|_|ApiErr::coded("pw.changed", "Refresh the profile list before editing"))?;
    state.call(reqwest::Method::PATCH, &format!("/v1/profiles/{id}/metadata"), Body::Json(serde_json::to_value(edit).unwrap()), true).await
}

/// Put profiles into a project, or take them out of every project.
#[tauri::command]
pub async fn move_profiles(
    state: State<'_, AppState>,
    ids: Vec<String>,
    project_id: Option<String>,
    origin: Option<String>,
) -> R<serde_json::Value> {
    // Routed by the row, like every other action on one. Without this, moving a
    // LOCAL profile while connected to a server sent its id to the server,
    // which had never heard of it and said so:
    //
    //     Not found, or you no longer have access.
    //
    // — which reads as the profile having been taken away rather than as a
    // request sent to the wrong machine.
    if !local_for(&state, origin.as_deref()) {
        // On a server a profile always belongs to a project, because the
        // project is what carries access to it. "Out of every project" is a
        // local idea and there is nothing sensible for it to mean here.
        let Some(project_id) = project_id else {
            return Err(ApiErr::coded(
                "err.teamProfileNeedsProject",
                "A team profile has to live in a project — that is what carries access to it.",
            ));
        };
        return state
            .call(
                reqwest::Method::POST,
                "/v1/profiles/move",
                Body::Json(serde_json::json!({ "ids": ids, "project_id": project_id })),
                true,
            )
            .await;
    }
    Ok(crate::agent::call(
        "profiles.move",
        serde_json::json!({ "ids": ids, "project_id": project_id }),
    )
    .await?)
}

#[tauri::command]
pub async fn restore_profile(
    state: State<'_, AppState>,
    id: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("profiles.restore", serde_json::json!({ "id": id })).await?);
    }
    state
        .call(reqwest::Method::POST, &format!("/v1/profiles/{id}/restore"), Body::None, true)
        .await
}

#[tauri::command]
pub async fn purge_profile(
    state: State<'_, AppState>,
    id: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("profiles.purge", serde_json::json!({ "id": id })).await?);
    }
    state
        .call(reqwest::Method::DELETE, &format!("/v1/profiles/{id}/purge"), Body::None, true)
        .await
}

#[tauri::command]
pub async fn rename_project(
    state: State<'_, AppState>,
    id: String,
    name: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(
            crate::agent::call("projects.rename", serde_json::json!({ "id": id, "name": name }))
                .await?,
        );
    }
    state
        .call(
            reqwest::Method::PATCH,
            &format!("/v1/projects/{id}"),
            Body::Json(serde_json::json!({ "name": name })),
            true,
        )
        .await
}

#[tauri::command]
pub async fn delete_project(
    state: State<'_, AppState>,
    id: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("projects.delete", serde_json::json!({ "id": id })).await?);
    }
    state
        .call(reqwest::Method::DELETE, &format!("/v1/projects/{id}"), Body::None, true)
        .await
}

#[tauri::command]
pub async fn create_project(
    state: State<'_, AppState>,
    name: String,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("projects.create", serde_json::json!({ "name": name })).await?);
    }
    state
        .call(
            reqwest::Method::POST,
            "/v1/projects",
            Body::Json(serde_json::json!({ "name": name })),
            true,
        )
        .await
}

// ---------------------------------------------------------------------------
// working in bulk
// ---------------------------------------------------------------------------
//
// All three of these delegate to the single-item command beside them rather
// than growing a second path. On a team server that is not a tidiness
// preference: `save_profile` is where a profile's project and seed are decided
// and `save_proxy` is where credentials get sealed under the organisation key,
// and a bulk path that reimplemented either would be the one that quietly
// stopped sealing.
//
// The cost is that these are N round trips rather than one request, so partial
// failure is the normal outcome and every one of them reports which items
// failed and why — a count alone would leave someone guessing which of two
// hundred to redo.

/// Make many profiles from one template.
/// Saved answers to the batch dialog (docs/16 5.6). Kept by the agent in one
/// file; the same in both modes, because a template is this machine's habit,
/// not the organisation's record.
#[tauri::command]
pub async fn templates() -> R<serde_json::Value> {
    Ok(crate::agent::call("templates.list", serde_json::json!({})).await?)
}
#[tauri::command]
pub async fn save_template(template: serde_json::Value) -> R<serde_json::Value> {
    Ok(crate::agent::call("templates.save", serde_json::json!({ "template": template })).await?)
}
#[tauri::command]
pub async fn delete_template(name: String) -> R<serde_json::Value> {
    Ok(crate::agent::call("templates.delete", serde_json::json!({ "name": name })).await?)
}

#[tauri::command]
pub async fn create_profiles(
    state: State<'_, AppState>,
    count: u32,
    name_pattern: String,
    template: serde_json::Value,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if !(1..=500).contains(&count) {
        return Err(ApiErr::local(
            "Between 1 and 500. Five hundred profiles is already more than a person can \
             supervise, and a typo in that field should not fill the database."
                .to_string(),
        ));
    }

    // The agent does the whole loop in one call when the profiles are local:
    // one round trip over a socket beats five hundred.
    //
    // Which world is the caller's to say: a local project on a shell that is
    // also connected to a server is made on this machine. Deciding it from
    // the shell's mode sent such a batch to the server, which then demanded
    // the proxy a team profile needs (reported 09.10.2026, "it is not a team
    // profile").
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call(
            "profiles.createMany",
            serde_json::json!({
                "count": count,
                "name_pattern": name_pattern,
                "template": template,
            }),
        )
        .await?);
    }

    let pattern = naming(&name_pattern, template.get("name").and_then(|v| v.as_str()));
    // Absent means spread them across this computer's OS's machines by how
    // common each is — see `catalogue::pick_weighted_on`. Picked here rather than on the
    // server because the server has no reason to hold that policy.
    let pick = template
        .get("persona_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .is_empty();

    let mut created = Vec::new();
    let mut failed = Vec::new();
    for i in 1..=count {
        let mut one = template.clone();
        one["id"] = serde_json::json!("");
        one["name"] = serde_json::json!(pattern.replace("{n}", &i.to_string()));
        if pick {
            one["persona_id"] =
                serde_json::json!(fury_shared::catalogue::pick_weighted_on(
                rand::random(),
                fury_shared::catalogue::host_os(),
            )
            .id);
        }
        match save_profile(state.clone(), one, origin.clone()).await {
            Ok(v) => created.push(v),
            Err(e) => failed.push(serde_json::json!({ "n": i, "error": e.message })),
        }
    }
    Ok(serde_json::json!({ "created": created, "failed": failed }))
}

/// Copy a profile's setup, never its identity.
///
/// One call in both modes, and in both the copy is made where the profile
/// actually lives. That is not symmetry for its own sake: the team listing
/// carries a name, tags, persona and proxy and NOT the timezone, languages,
/// notes or start URLs, so a copy assembled on this side would be silently
/// missing four fields somebody set on purpose. The agent and the server each
/// read their own row and generate a fresh seed per copy.
#[tauri::command]
pub async fn clone_profile(
    state: State<'_, AppState>,
    id: String,
    count: u32,
    name: Option<String>,
    origin: Option<String>,
) -> R<serde_json::Value> {
    if !(1..=500).contains(&count) {
        return Err(ApiErr::local("Between 1 and 500.".to_string()));
    }
    let name = name.filter(|n| !n.trim().is_empty());

    if local_for(&state, origin.as_deref()) {
        let mut params = serde_json::json!({ "id": id, "count": count });
        if let Some(name) = name {
            params["name"] = serde_json::json!(name);
        }
        return Ok(crate::agent::call("profiles.clone", params).await?);
    }

    state
        .call(
            reqwest::Method::POST,
            &format!("/v1/profiles/{id}/clone"),
            Body::Json(serde_json::json!({ "count": count, "name": name })),
            true,
        )
        .await
}

/// One proxy line, read the way the block importer reads it.
///
/// For the host field of the proxy form: a supplier hands out
/// `ip:port:login:pass` on one line and people paste the whole thing into the
/// first box. Sending it to the same parser means the form and the "paste a
/// list" screen cannot disagree about which of the four shapes a line is.
/// Returns null rather than an error for a line that is not a proxy, because
/// the caller's fallback is simply "then it was a hostname" -- there is nothing
/// to say to the operator about a paste that did not match.
#[tauri::command]
pub fn parse_proxy_line(line: String) -> Option<serde_json::Value> {
    let p = fury_shared::proxy_list::parse_line(&line).ok()?;
    let session = fury_shared::proxy_session::describe(&p);
    Some(serde_json::json!({
        "kind": p.scheme,
        "host": p.host,
        "port": p.port,
        "username": p.username,
        "password": p.password,
        "rotate_url": p.rotate_url,
        "shape": format!("{:?}", p.shape),
        "session": session,
    }))
}

#[cfg(test)]
mod credential_scope_tests {
    use super::local_for_mode;

    #[test]
    fn row_origin_overrides_the_shell_mode() {
        assert!(local_for_mode("team", Some("local")));
        assert!(!local_for_mode("local", Some("team")));
        assert!(!local_for_mode("team", Some("shared")));
        assert!(!local_for_mode("local", Some("shared")));
        assert!(local_for_mode("local", None));
        assert!(!local_for_mode("team", None));
    }
}

#[cfg(test)]
mod proxy_line_session_tests {
    use super::parse_proxy_line;

    #[test]
    fn import_request_keeps_selected_lines_protocols_and_destination() {
        let input: super::ProxyImportInput = serde_json::from_value(serde_json::json!({
            "text": "HOST:3000:ACCOUNT:PASSWORD", "namePrefix": "Batch", "origin": "team",
            "protocol": "auto", "selected": [2, 4], "kinds": {"2": "socks5", "4": "https"},
            "checkerUrl": "https://checker.example.test/"
        })).unwrap();
        assert_eq!(input.text, "HOST:3000:ACCOUNT:PASSWORD");
        assert_eq!(input.name_prefix, "Batch");
        assert_eq!(input.origin.as_deref(), Some("team"));
        assert_eq!(input.protocol.as_deref(), Some("auto"));
        assert_eq!(input.selected.as_deref(), Some([2, 4].as_slice()));
        let kinds = input.kinds.unwrap();
        assert_eq!(kinds.len(), 2);
        assert_eq!(kinds[&2], "socks5");
        assert_eq!(kinds[&4], "https");
        assert_eq!(input.checker_url.as_deref(), Some("https://checker.example.test/"));
    }

    #[test]
    fn import_request_defaults_only_optional_fields_and_rejects_malformed_input() {
        let minimal = serde_json::json!({"text": "HOST:3000", "namePrefix": "Batch"});
        let input: super::ProxyImportInput = serde_json::from_value(minimal.clone()).unwrap();
        assert!(input.origin.is_none() && input.protocol.is_none() && input.selected.is_none()
            && input.kinds.is_none() && input.checker_url.is_none());
        for invalid in [
            serde_json::json!({"selected": ["2"]}),
            serde_json::json!({"selected": [-1]}),
            serde_json::json!({"kinds": {"bad": "https"}}),
            serde_json::json!({"checkerUrl": false}),
            serde_json::json!({"name_prefix": "Dropped field"}),
        ] {
            let mut value = minimal.clone();
            value.as_object_mut().unwrap().extend(invalid.as_object().unwrap().clone());
            assert!(serde_json::from_value::<super::ProxyImportInput>(value).is_err());
        }
        assert!(serde_json::from_value::<super::ProxyImportInput>(serde_json::json!({"text": "HOST:3000"})).is_err());
    }

    #[test]
    fn form_session_metadata_is_shared_and_credential_redacted() {
        for (user, country, parameter, duration) in [
            ("ACCOUNT-region-US-sid-SERIAL12-t-5", "US", "t", 5),
            ("ACCOUNT-region-SG-session-12345678-sessTime-10", "SG", "sessTime", 10),
        ] {
            let parsed = parse_proxy_line(format!("http://{user}:PASSWORD@HOST:3000")).unwrap();
            assert_eq!(parsed["username"], user);
            assert_eq!(parsed["session"]["requested_country"], country);
            assert_eq!(parsed["session"]["duration_parameter"], parameter);
            assert_eq!(parsed["session"]["requested_duration"], duration);
            let safe = parsed["session"].to_string();
            for secret in ["ACCOUNT", "SERIAL12", "12345678", "PASSWORD", "expires_at"] {
                assert!(!safe.contains(secret));
            }
        }
    }

    #[test]
    fn form_does_not_claim_ordinary_or_joined_gateway_credentials() {
        let ordinary = parse_proxy_line("HOST:3000:ORDINARY_ACCOUNT:PASSWORD".into()).unwrap();
        assert!(ordinary["session"].is_null());
        assert!(parse_proxy_line("HOST:3000:ACCOUNT-region-US-sid-SERIAL12-t-5:PASSWORDsecond.example:10000:ACCOUNT-region-SG-session-12345678-sessTime-10:PASSWORD".into()).is_none());
    }
}

/// Which protocol a pasted proxy speaks, when its line did not say.
///
/// `host:port:user:pass` names no protocol, and the form used to keep whatever
/// type button was pressed, SOCKS5 by default, so an HTTP proxy pasted into a
/// fresh form was saved as SOCKS5 and looked dead. The agent asks the address
/// itself (agent/src/relay.rs `sniff_kind`) and answers `http`, `socks5`, or
/// null when it cannot tell. Always on this machine, in both modes: it is the
/// machine the profile will dial from.
#[tauri::command]
pub async fn sniff_proxy_kind(host: String, port: u16) -> R<serde_json::Value> {
    Ok(crate::agent::call(
        "proxies.sniff",
        serde_json::json!({ "host": host, "port": port }),
    )
    .await?)
}

/// Supplier secrets remain in native code, including for sealed team imports.
#[tauri::command]
pub async fn proxy_source(state: State<'_,AppState>, mut params:serde_json::Value)->R<serde_json::Value>{
    let action=params["action"].as_str().unwrap_or("").to_owned();
    if !matches!(action.as_str(),"cancel"|"get"|"clear"|"fetch"|"preview"|"check"|"import") {
        return Err(ApiErr::coded("src.invalid","Invalid supplier operation"));
    }
    let origin=params["origin"].as_str().unwrap_or("local").to_owned();
    if !matches!(origin.as_str(),"local"|"team") {return Err(ApiErr::coded("src.invalid","Invalid proxy destination"));}
    // Capture before the first await: a queued import still belongs to the
    // team that submitted it if sign-in changes while another import finishes.
    let target=if action=="import" && origin=="team" {Some(TeamImportTarget::capture(&state)?)} else {None};
    crate::agent::ensure_running().await?;
    params["include_existing"]=serde_json::json!(local_for(&state,Some(&origin)));
    if let Some(target)=target {
        let _import = state.proxy_source_import.lock().await;
        let me: serde_json::Value = state.call_to(&target.base,Some(&target.token),reqwest::Method::GET,"/v1/me",Body::None).await?;
        if me["proxy_import_receipts"].as_u64() != Some(1) {
            return Err(ApiErr::coded("src.teamUpgrade", "Update the team server before importing supplier previews; the preview is kept."));
        }
        let receipt=SourceImportReceipt::read(&params,target)?;
        params["action"]=serde_json::json!("transfer");
        let text:String=crate::agent::call("proxies.source",params.clone()).await?;
        let input = ProxyImportInput {
            text,
            name_prefix: params["name_prefix"].as_str().unwrap_or("").into(),
            origin: Some(origin),
            protocol: params["protocol"].as_str().map(str::to_owned),
            selected: params.get("selected").filter(|v|!v.is_null()).cloned().map(serde_json::from_value).transpose().map_err(|e:serde_json::Error|ApiErr::local(e.to_string()))?,
            kinds: params.get("kinds").filter(|v|!v.is_null()).cloned().map(serde_json::from_value).transpose().map_err(|e:serde_json::Error|ApiErr::local(e.to_string()))?,
            checker_url: params["checker_url"].as_str().map(str::to_owned),
        };
        let result = import_proxies_inner(state.clone(), input, Some(receipt)).await?;
        params["action"]=serde_json::json!("ack");
        params["handled"]=serde_json::json!(result["saved"].as_array().into_iter().flatten().chain(result["skipped"].as_array().into_iter().flatten())
            .filter_map(|r|r["line"].as_u64()).collect::<Vec<_>>());
        crate::agent::call::<serde_json::Value>("proxies.source",params).await?;
        return Ok(result);
    }
    Ok(crate::agent::call("proxies.source",params).await?)
}

/// Drafts stay encrypted in the local agent, including in team mode.
#[tauri::command]
pub async fn proxy_draft(action: String, scope: String, draft: Option<serde_json::Value>) -> R<serde_json::Value> {
    if !matches!(action.as_str(),"get"|"set"|"clear") {return Err(ApiErr::local("Invalid proxy draft action"));}
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call(&format!("proxies.draft.{action}"),serde_json::json!({"scope":scope,"draft":draft})).await?)
}

/// Pure parsing, safe preview. No credentials leave the agent in this response.
#[tauri::command]
pub async fn preview_proxy_import(state: State<'_, AppState>, text: String, protocol: String, checker_url: Option<String>, origin: Option<String>) -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("proxies.previewImport", serde_json::json!({"text":text,"protocol":protocol,"checker_url":checker_url,"include_existing":local_for(&state, origin.as_deref())})).await?)
}
#[tauri::command]
pub async fn check_proxy_import(text: String, protocol: String, checker_url: Option<String>) -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("proxies.checkImport", serde_json::json!({"text":text,"protocol":protocol,"checker_url":checker_url})).await?)
}

/// Same shared parser and sealed save path in local and team modes.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProxyImportInput {
    text: String,
    name_prefix: String,
    origin: Option<String>,
    protocol: Option<String>,
    selected: Option<Vec<usize>>,
    kinds: Option<std::collections::HashMap<usize, String>>,
    checker_url: Option<String>,
}

#[tauri::command]
pub async fn import_proxies(
    state: State<'_, AppState>, request: ProxyImportInput,
) -> R<serde_json::Value> {
    import_proxies_inner(state, request, None).await
}

struct TeamImportTarget { base: String, token: String, org_key: [u8;32] }
impl TeamImportTarget {
    fn capture(state: &AppState) -> R<Self> {
        Ok(Self { base:state.server_url()?, token:state.session.token().ok_or_else(unauthenticated)?,
            org_key:state.org_key().ok_or_else(||ApiErr::coded("err.noOrgKeySeal","Unlock the team key before importing proxies"))? })
    }
}
struct SourceImportReceipt { scope: String, source: uuid::Uuid, target: TeamImportTarget }
impl SourceImportReceipt {
    fn read(params: &serde_json::Value, target: TeamImportTarget) -> R<Self> {
        let scope=params["scope"].as_str().filter(|s|!s.is_empty()&&s.len()<=512&&!s.chars().any(char::is_control))
            .ok_or_else(||ApiErr::coded("src.invalid","Invalid source scope"))?.to_owned();
        let source=params["source_id"].as_str().and_then(|s|uuid::Uuid::parse_str(s).ok())
            .ok_or_else(||ApiErr::coded("src.invalid","Invalid source preview"))?;
        Ok(Self {scope,source,target})
    }
    fn row(&self, line: usize) -> uuid::Uuid {
        use sha2::{Digest,Sha256};
        let mut hash=Sha256::new(); hash.update(b"fury-source-row-v1\0");
        hash.update(self.scope.as_bytes()); hash.update([0]); hash.update(self.source.as_bytes());
        hash.update((line as u64).to_be_bytes());
        let digest=hash.finalize();let mut bytes:[u8;16]=digest[..16].try_into().expect("SHA256 has 16 bytes");
        bytes[6]=(bytes[6]&0x0f)|0x80;bytes[8]=(bytes[8]&0x3f)|0x80;
        uuid::Uuid::from_bytes(bytes)
    }
}

async fn import_proxies_inner(
    state: State<'_, AppState>, input: ProxyImportInput,
    receipt: Option<SourceImportReceipt>,
) -> R<serde_json::Value> {
    let ProxyImportInput { text, name_prefix, origin, protocol, selected, kinds, checker_url } = input;
    let protocol=protocol.unwrap_or_else(||"auto".into());
    let rows=fury_shared::proxy_list::parse_import(&text,&protocol).map_err(|e|ApiErr::local(e.to_string()))?;
    if name_prefix.len()>80 || name_prefix.chars().any(char::is_control) {return Err(ApiErr::local("Use a name prefix of at most 80 bytes without control characters"));}
    let checker_url=checker_url.map(|s|s.trim().to_string()).filter(|s|!s.is_empty());
    if let Some(c)=&checker_url {if c!="quick" {fury_shared::proxy_list::validate_http_url(c).map_err(|e|ApiErr::local(e.to_string()))?;}}
    if selected.as_ref().is_some_and(|s|s.len()>100) || kinds.as_ref().is_some_and(|k|k.len()>100||k.values().any(|s|!matches!(s.as_str(),"http"|"https"|"socks5"))) {return Err(ApiErr::local("Invalid proxy selection or protocols"));}
    if local_for(&state, origin.as_deref()) {
        return Ok(crate::agent::call("proxies.importMany",serde_json::json!({
            "text":text,"name_prefix":name_prefix,"protocol":protocol,"selected":selected,
            "kinds":kinds,"checker_url":checker_url,
        })).await?);
    }
    let mut saved=Vec::new(); let mut rejected=Vec::new(); let mut skipped=Vec::new();
    let mut seen=std::collections::HashSet::new();
    let mut protocols=std::collections::HashMap::new();
    let mut protocol_failures=std::collections::HashMap::new();
    for (line,parsed) in rows {
        if selected.as_ref().is_some_and(|s|!s.contains(&line)) {continue;}
        let mut p=match parsed {Ok(p)=>p,Err(e)=>{rejected.push(serde_json::json!({"line":line,"code":e.code,"error":e.message}));continue;}};
        if p.scheme=="auto" {
            if let Some(kind)=kinds.as_ref().and_then(|k|k.get(&line)).or_else(||protocols.get(&(p.host.clone(),p.port))) {p.scheme=kind.clone();}
            else {
                // Native-only credential transfer; the WebView only receives a
                // protocol/error code. Preserve URI encoding and selected route.
                let endpoint=(p.host.clone(),p.port);
                if let Some(code)=protocol_failures.get(&endpoint) {
                    rejected.push(serde_json::json!({"line":line,"code":code,"error":"Automatic protocol identification did not complete through the configured route"}));continue;
                }
                match crate::agent::call::<serde_json::Value>("proxies.resolveImportKind",serde_json::json!({"text":text.lines().nth(line-1).unwrap_or_default(),"checker_url":checker_url})).await {
                    Ok(v) if matches!(v["kind"].as_str(),Some("http"|"https"|"socks5"))=>{p.scheme=v["kind"].as_str().unwrap().into();protocols.insert((p.host.clone(),p.port),p.scheme.clone());}
                    Ok(v)=>{let code=v["error_code"].as_str().unwrap_or("autoProtocol").to_owned();protocol_failures.insert(endpoint,code.clone());rejected.push(serde_json::json!({"line":line,"code":code,"error":"Automatic protocol identification did not complete through the configured route"}));continue;}
                    Err(_)=>{protocol_failures.insert(endpoint,"autoProtocol".into());rejected.push(serde_json::json!({"line":line,"code":"autoProtocol","error":"Automatic protocol identification did not complete through the configured route"}));continue;}
                }
            }
        }
        if !seen.insert(p.identity()) {skipped.push(serde_json::json!({"line":line,"code":"duplicate"}));continue;}
        let name=if name_prefix.trim().is_empty(){format!("{}:{}",p.host,p.port)}else{format!("{} {}:{}",name_prefix.trim(),p.host,p.port)};
        let body=serde_json::json!({"id":"","name":name,"kind":p.scheme,"host":p.host,"port":p.port,"username":p.username,"password":p.password,"rotate_url":p.rotate_url,"checker_url":checker_url});
        match save_proxy_inner(state.clone(),body,Some("team".into()),receipt.as_ref().map(|r|(r.row(line),&r.target))).await {
            Ok(v) if v["replayed"].as_bool()==Some(true)=>skipped.push(serde_json::json!({"id":v.get("id"),"line":line,"code":"duplicate"})),
            Ok(v)=>saved.push(serde_json::json!({"id":v.get("id"),"line":line,"host":p.host,"port":p.port,"kind":p.scheme,"shape":format!("{:?}",p.shape)})),
            Err(_)=>rejected.push(serde_json::json!({"line":line,"code":"saveFailed","error":"Saving this proxy failed; verify team permissions"})),
        }
    }
    Ok(serde_json::json!({"saved":saved,"rejected":rejected,"skipped":skipped}))
}

/// The name pattern, with `{n}` guaranteed to be in it.
///
/// Without a placeholder the number is appended rather than dropped: two
/// hundred profiles sharing one name is a list nobody can work in.
fn naming(pattern: &str, fallback: Option<&str>) -> String {
    let pattern = pattern.trim();
    if pattern.contains("{n}") {
        return pattern.to_string();
    }
    if !pattern.is_empty() {
        return format!("{pattern} {{n}}");
    }
    match fallback.map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => format!("{f} {{n}}"),
        None => "Profile {n}".to_string(),
    }
}

/// Cookies out of a profile, and cookies in.
///
/// Local closed profiles use the ordinary temporary lifecycle. Team profiles
/// are explicitly launched by the normal desktop command before the exchange.
/// Supply the current session, never reuse the launching actor after sign-out.
fn cookie_actor(state: &AppState, origin: Option<&str>) -> R<Option<serde_json::Value>> {
    if local_for(state, origin) { return Ok(None); }
    Ok(Some(serde_json::json!({"url":state.server_url()?,"token":state.session.token().ok_or_else(unauthenticated)?})))
}

#[tauri::command]
pub async fn import_cookies(state: State<'_, AppState>, id: String, cookies: serde_json::Value, origin: Option<String>, request_id: Option<String>) -> R<serde_json::Value> {
    let actor = cookie_actor(&state, origin.as_deref())?;
    Ok(crate::agent::call(
        "profile.cookies.import",
        serde_json::json!({ "id": id, "cookies": cookies, "server":actor, "request_id":request_id }),
    )
    .await?)
}

/// Read retained history/current tabs without launching or opening a debug port.
#[tauri::command]
pub async fn site_activity(state: State<'_, AppState>, id: String, origin: Option<String>, request: serde_json::Value) -> R<serde_json::Value> {
    let actor = cookie_actor(&state, origin.as_deref())?;
    let result = crate::agent::call("profile.sites", serde_json::json!({"id":id,"server":actor,"request":request})).await?;
    if cookie_actor(&state, origin.as_deref())? != actor {
        return Err(ApiErr::coded("activity.accessChanged", "The selected workspace changed"));
    }
    Ok(result)
}

#[tauri::command]
pub async fn parse_cookie_input(input:fury_shared::cookie_input::Input)->R<serde_json::Value>{
    tokio::task::spawn_blocking(move || fury_shared::cookie_input::complete(&input)
        .map(|cookies|serde_json::json!({"cookies":cookies})).map_err(|code|ApiErr::coded(code,code)))
        .await.map_err(|_|ApiErr::coded("ci.invalid","ci.invalid"))?
}

#[tauri::command]
pub async fn finish_cookie_export(app:tauri::AppHandle,state:State<'_,AppState>,id:String,origin:Option<String>,request_id:String,operation:serde_json::Value,save:bool)->R<serde_json::Value>{
    if operation["action"]!="export_read"||operation["ack"]!=true{return Err(ApiErr::coded("ce.confirmRequired","ce.confirmRequired"));}
    let actor=cookie_actor(&state,origin.as_deref())?;
    let kind=match operation["format"].as_str(){Some("json")=>crate::file_picker::Kind::CookieJson,Some("netscape"|"header")=>crate::file_picker::Kind::CookieText,_=>return Err(ApiErr::coded("ce.invalid","ce.invalid"))};
    let path=if save {let Some(path)=crate::file_picker::choose(app,kind,None).await? else{return Ok(serde_json::json!({"cancelled":true}));};Some(path)}else{None};
    if cookie_actor(&state,origin.as_deref())?!=actor{return Err(ApiErr::coded("ck.accessChanged","ck.accessChanged"));}
    let result:serde_json::Value=crate::agent::call("profile.cookies.manage",serde_json::json!({"id":id,"server":actor,"request_id":request_id,"operation":operation})).await?;
    if cookie_actor(&state,origin.as_deref())?!=actor{return Err(ApiErr::coded("ck.accessChanged","ck.accessChanged"));}
    let text=result["text"].as_str().ok_or_else(||ApiErr::coded("ce.invalid","ce.invalid"))?;
    if let Some(path)=path {
        let body=text.as_bytes().to_vec();tokio::task::spawn_blocking(move||crate::private_file::write(std::path::Path::new(&path),&body)).await.map_err(|_|ApiErr::coded("ce.writeFailed","ce.writeFailed"))?.map_err(|_|ApiErr::coded("ce.writeFailed","ce.writeFailed"))?;
        Ok(serde_json::json!({"saved":true,"count":result["count"],"format":result["format"]}))
    }else{
        if text.len()>1024*1024{return Err(ApiErr::coded("ce.advancedLarge","ce.advancedLarge"));}
        Ok(result)
    }
}

#[tauri::command]
pub async fn manage_cookies(state: State<'_, AppState>, id: String, origin: Option<String>, request_id: String, operation: serde_json::Value) -> R<serde_json::Value> {
    let actor = cookie_actor(&state,origin.as_deref())?;
    Ok(crate::agent::call("profile.cookies.manage",serde_json::json!({"id":id,"server":actor,"request_id":request_id,"operation":operation})).await?)
}

#[tauri::command]
pub async fn pending_cookies(state: State<'_, AppState>, id: String, origin: Option<String>, request_id: String, operation: serde_json::Value) -> R<serde_json::Value> {
    let actor = cookie_actor(&state, origin.as_deref())?;
    let key=if actor.is_some(){Some(state.org_key().ok_or_else(||ApiErr::coded("err.noOrgKeySeal","Unlock the team key before preparing a Cookie import"))?)}else{None};
    let profile_key=key.map(|key|crypto::profile_key(&key,&id).iter().map(|b|format!("{b:02x}")).collect::<String>());
    let generation=state.settings.lock().unwrap().seen_generation();
    let result = crate::agent::call("profile.cookies.pending",serde_json::json!({"id":id,"server":actor,"request_id":request_id,"operation":operation,"profile_key":profile_key,"key_generation":generation})).await?;
    if cookie_actor(&state,origin.as_deref())? != actor { return Err(ApiErr::coded("ck.accessChanged","ck.accessChanged")); }
    Ok(result)
}

#[tauri::command]
pub async fn cookie_operation(state: State<'_, AppState>, id: String, origin: Option<String>, request_id: String, cancel: bool) -> R<serde_json::Value> {
    let actor = cookie_actor(&state, origin.as_deref())?;
    let method = if cancel { "profile.cookies.cancel" } else { "profile.cookies.status" };
    Ok(crate::agent::call(method, serde_json::json!({"id":id,"request_id":request_id,"server":actor})).await?)
}

/// Another anti-detect browser's profiles, read through its API with the
/// operator's token. See agent/src/import_antidetect/.
#[tauri::command]
pub async fn vendor_list(vendor: String, token: String, base: Option<String>) -> R<serde_json::Value> {
    Ok(crate::agent::call(
        "import.vendor.list",
        serde_json::json!({ "vendor": vendor, "token": token, "base": base }),
    )
    .await?)
}

/// One of those profiles' proxy, start page and cookies.
#[tauri::command]
pub async fn vendor_profile(
    vendor: String,
    token: String,
    base: Option<String>,
    profile: serde_json::Value,
) -> R<serde_json::Value> {
    Ok(crate::agent::call(
        "import.vendor.profile",
        serde_json::json!({ "vendor": vendor, "token": token, "base": base, "profile": profile }),
    )
    .await?)
}

/// Chromium-family browsers already installed on this machine, with their
/// importable profiles. Discovery reads only local browser metadata.
#[tauri::command]
pub async fn import_browsers() -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call("import.browsers", serde_json::json!({})).await?)
}

/// Copy one discovered browser profile into an existing local Fury profile.
#[tauri::command]
pub async fn import_browser_profile(profile_id: String, path: String) -> R<serde_json::Value> {
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call(
        "import.profile",
        serde_json::json!({ "profile_id": profile_id, "path": path }),
    )
    .await?)
}

// ---- extensions and disk usage -------------------------------------------
//
// Four thin commands over IPC methods that have existed since 07.08.2026 and
// were reachable from nothing: the agent could install a CRX, list them, remove
// one, and measure or trim a profile, and the desktop had no button for any of
// it. To the operator, none of it existed.

async fn extension_call(state: &AppState, origin: Option<&str>, method: &str, mut params: serde_json::Value) -> R<serde_json::Value> {
    // Older Chromium callers retain their existing machine-local assignment path.
    if origin != Some("team") { return Ok(crate::agent::call(method,params).await?); }
    let id = uuid::Uuid::parse_str(params["profile_id"].as_str().unwrap_or_default())
        .map_err(|_|ApiErr::coded("ext.xpiInvalid","ext.xpiInvalid"))?.to_string();
    let actor = cookie_actor(state,Some("team"))?.ok_or_else(unauthenticated)?;
    let base = actor["url"].as_str().ok_or_else(unauthenticated)?;
    let token = actor["token"].as_str().ok_or_else(unauthenticated)?;
    if method == "extensions.list" {
        let status: serde_json::Value = crate::agent::call("status",serde_json::json!({})).await?;
        if status["running"].as_array().is_some_and(|ids|ids.iter().any(|value|value.as_str()==Some(&id))) {
            params["server"]=actor.clone();
            let output=crate::agent::call(method,params).await?;
            if cookie_actor(state,Some("team"))? != Some(actor.clone()) {return Err(ApiErr::coded("ck.accessChanged","ck.accessChanged"));}
            return Ok(output);
        }
    }
    sync_org_personas(state).await;
    if cookie_actor(state,Some("team"))? != Some(actor.clone()) {return Err(ApiErr::coded("ck.accessChanged","ck.accessChanged"));}
    let grant: LockGrant = state.call_to(base,Some(token),reqwest::Method::POST,
        &format!("/v1/profiles/{id}/lock"), Body::Json(serde_json::json!({"machine_id":state.machine_id(),"machine_name":settings::machine_name(),"force":false}))).await?;
    let result = async {
        if cookie_actor(state,Some("team"))? != Some(actor.clone()) {return Err(ApiErr::coded("ck.accessChanged","ck.accessChanged"));}
        if !grant.spec.overrides.core_version.as_deref().is_some_and(|v|fury_shared::overrides::camoufox_version(v).is_some()) {
            return Err(ApiErr::coded("core.extensionsUnsupported","core.extensionsUnsupported"));
        }
        let mut team = team_launch_params(state,&grant,&actor)?;
        let values = team.as_object_mut().ok_or_else(||ApiErr::local("invalid team launch specification"))?;
        // Extension removal's `id` names the addon, not the launch profile.
        values.remove("id");
        params.as_object_mut().ok_or_else(||ApiErr::local("invalid extension request"))?.extend(values.clone());
        let output = crate::agent::call(method,params).await?;
        if cookie_actor(state,Some("team"))? != Some(actor.clone()) {return Err(ApiErr::coded("ck.accessChanged","ck.accessChanged"));}
        Ok(output)
    }.await;
    // Agent also releases on disconnect; pre-IPC/decryption failures finish here.
    let _: R<serde_json::Value> = state.call_to(base,Some(token),reqwest::Method::POST,
        &format!("/v1/profiles/{id}/unlock"),Body::Json(serde_json::json!({"lock_token":grant.lock_token}))).await;
    result
}

#[tauri::command]
pub async fn extensions(state: State<'_, AppState>, profile_id: String, origin: Option<String>) -> R<serde_json::Value> {
    extension_call(&state,origin.as_deref(),"extensions.list",serde_json::json!({"profile_id":profile_id})).await
}

#[tauri::command]
pub async fn preview_extension(state: State<'_, AppState>, profile_id: String, package_b64: Option<String>, store_id: Option<String>, origin: Option<String>) -> R<serde_json::Value> {
    extension_call(&state,origin.as_deref(),"extensions.preview",serde_json::json!({"profile_id":profile_id,"package_b64":package_b64,"store_id":store_id})).await
}

/// `package_b64` is the original .crx/.zip/.xpi chosen in the webview, `files`
/// a folder (`[{path, b64}]`). There is no native file dialog in this shell, so
/// what JavaScript has is bytes, not a path. The agent sorts out which it is.
#[tauri::command]
// Keep the existing flat IPC package/consent fields for desktop callers.
#[allow(clippy::too_many_arguments)]
pub async fn install_extension(
    state: State<'_, AppState>,
    origin: Option<String>,
    profile_id: String,
    package_b64: Option<String>,
    files: Option<Vec<serde_json::Value>>,
    sha256: Option<String>,
    expected_revision: Option<String>,
    ack: Option<bool>,
) -> R<serde_json::Value> {
    extension_call(&state,origin.as_deref(),
        "extensions.install",
        serde_json::json!({ "profile_id": profile_id, "package_b64": package_b64, "files": files,
            "sha256":sha256,"expected_revision":expected_revision,"ack":ack }),
    )
    .await
}

#[tauri::command]
pub async fn all_extensions() -> R<serde_json::Value> {
    Ok(crate::agent::call("extensions.list_all", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn install_extension_many(
    profile_ids: Vec<String>,
    package_b64: Option<String>,
    files: Option<Vec<serde_json::Value>>,
) -> R<serde_json::Value> {
    Ok(crate::agent::call(
        "extensions.install_many",
        serde_json::json!({ "profile_ids": profile_ids, "package_b64": package_b64, "files": files }),
    )
    .await?)
}

/// The shipped catalogue (shared/extensions/catalogue.json via the agent).
#[tauri::command]
pub async fn extension_catalogue() -> R<serde_json::Value> {
    Ok(crate::agent::call("extensions.catalogue", serde_json::json!({})).await?)
}

/// Install by Web Store id. The agent fetches the package through each
/// profile's own proxy and checks the key derives the id (docs/12, B).
#[tauri::command]
pub async fn install_extension_from_store(profile_ids: Vec<String>, ext_id: String) -> R<serde_json::Value> {
    Ok(crate::agent::call(
        "extensions.install_from_store",
        serde_json::json!({ "profile_ids": profile_ids, "ext_id": ext_id }),
    )
    .await?)
}

/// The same, into team profiles.
///
/// A team profile's proxy is on the server, sealed under the organisation
/// key, and the package has to come through it like any other request the
/// profile makes. So each profile's lock is taken for the moment of the
/// download: the server checks this person may open it and hands over the
/// proxy, the credentials are opened here, the agent fetches through them,
/// and the lock is released whatever happened. The extension lands in this
/// machine's copy of the profile and reaches the server the next time the
/// profile is opened and closed here.
///
/// One profile at a time. A profile open here is skipped as "open" before any
/// lock is asked for, as a local one is: its own launch holds the lock, so
/// asking again only ever came back 409, and the window showed "Request
/// failed (409 Conflict)" for what is "close it and add again" (tester,
/// 12.10.2026). One open elsewhere is skipped as `in_use:<who>|<machine>`,
/// from the server's answer, so the window can name the colleague.
#[tauri::command]
pub async fn install_extension_from_store_team(
    state: State<'_, AppState>,
    profile_ids: Vec<String>,
    ext_id: String,
) -> R<serde_json::Value> {
    let org_key = state.org_key().ok_or_else(|| {
        ApiErr::local("This machine does not hold the organisation key yet, so a team profile's proxy cannot be opened.")
    })?;
    let mut installed: Vec<serde_json::Value> = Vec::new();
    let mut skipped: Vec<serde_json::Value> = Vec::new();
    let mut extension = serde_json::Value::Null;
    let open_here: Vec<String> = crate::agent::call::<serde_json::Value>("status", serde_json::json!({}))
        .await
        .ok()
        .and_then(|s| s.get("running").cloned())
        .and_then(|r| serde_json::from_value(r).ok())
        .unwrap_or_default();
    for id in profile_ids {
        if open_here.contains(&id) {
            skipped.push(serde_json::json!({ "id": id, "reason": "open" }));
            continue;
        }
        let body = serde_json::json!({
            "machine_id": state.machine_id(),
            "machine_name": settings::machine_name(),
            "force": false,
        });
        let grant: LockGrant = match state
            .call(reqwest::Method::POST, &format!("/v1/profiles/{id}/lock"), Body::Json(body), true)
            .await
        {
            Ok(g) => g,
            Err(e) => {
                let reason = match e.body.get("holder").filter(|_| e.body.get("error").and_then(|v| v.as_str()) == Some("locked")) {
                    Some(h) => format!(
                        "in_use:{}|{}",
                        h.get("user_email").and_then(|v| v.as_str()).unwrap_or_default(),
                        h.get("machine_name").and_then(|v| v.as_str()).unwrap_or_default(),
                    ),
                    None => e.message,
                };
                skipped.push(serde_json::json!({ "id": id, "reason": reason }));
                continue;
            }
        };
        let spec = &grant.spec;
        let result: R<serde_json::Value> = async {
            if spec.overrides.core_version.as_deref()
                .is_some_and(|version| fury_shared::overrides::camoufox_version(version).is_some())
            {
                return Err(ApiErr::local("core.extensionsUnsupported"));
            }
            let credentials = crypto::open_proxy_credentials(
                &org_key,
                &spec.proxy.credentials_enc,
                &spec.proxy.wrapped_dek,
            )
            .map_err(|e| ApiErr::local(format!("Could not open this proxy's credentials: {e}")))?;
            let proxy = serde_json::json!({
                "id": spec.proxy.id.to_string(),
                "name": "",
                "kind": spec.proxy.kind,
                "host": spec.proxy.host,
                "port": spec.proxy.port,
                "username": credentials.username,
                "password": credentials.password,
                "last_country": null,
                "last_ip": null,
                "rotate_url": null,
                "checker_url": null,
            });
            Ok(crate::agent::call(
                "extensions.install_from_store",
                serde_json::json!({ "profile_ids": [id], "ext_id": ext_id, "proxies": { id.clone(): proxy } }),
            )
            .await?)
        }
        .await;
        let _: R<serde_json::Value> = state
            .call(
                reqwest::Method::POST,
                &format!("/v1/profiles/{id}/unlock"),
                Body::Json(serde_json::json!({ "lock_token": grant.lock_token })),
                true,
            )
            .await;
        match result {
            Ok(r) => {
                if extension.is_null() {
                    extension = r.get("extension").cloned().unwrap_or_default();
                }
                installed.extend(r.get("installed").and_then(|v| v.as_array()).cloned().unwrap_or_default());
                skipped.extend(r.get("skipped").and_then(|v| v.as_array()).cloned().unwrap_or_default());
            }
            Err(e) => skipped.push(serde_json::json!({ "id": id, "reason": e.message })),
        }
    }
    Ok(serde_json::json!({ "extension": extension, "installed": installed, "skipped": skipped }))
}

/// Every extension, in this machine's profiles and in the team profiles the
/// window names -- only the window knows those.
#[tauri::command]
pub async fn all_extensions_with(state: State<'_, AppState>, team: Vec<serde_json::Value>) -> R<serde_json::Value> {
    let native: Vec<_> = team.iter().filter(|profile|profile["gecko"]==true).collect();
    let actor = if native.is_empty() {None} else {cookie_actor(&state,Some("team"))?};
    // The raw aggregator includes local native profiles, never team Gecko caches.
    let mut rows: Vec<serde_json::Value> = crate::agent::call("extensions.list_all",serde_json::json!({"team":team})).await?;
    for profile in native {
        if cookie_actor(&state,Some("team"))? != actor {return Err(ApiErr::coded("ck.accessChanged","ck.accessChanged"));}
        let inventory = extension_call(&state,Some("team"),"extensions.list",serde_json::json!({"profile_id":profile["id"]})).await?;
        for item in inventory.as_array().ok_or_else(||ApiErr::local("invalid native extension inventory"))? {
            let index = match rows.iter().position(|row|row["id"]==item["id"]) {
                Some(index)=>index,
                None=>{
                    rows.push(serde_json::json!({"id":item["id"],"name":item["name"],"version":item["version"],"profiles":[]}));
                    rows.len()-1
                }
            };
            let row=&mut rows[index];
            if row["version"].as_str().unwrap_or("") < item["version"].as_str().unwrap_or("") {
                row["name"]=item["name"].clone();row["version"]=item["version"].clone();
            }
            row["profiles"].as_array_mut().ok_or_else(||ApiErr::local("invalid extension grouping"))?
                .push(serde_json::json!({"id":profile["id"],"name":profile["name"],"version":item["version"]}));
        }
    }
    if actor.is_some() && cookie_actor(&state,Some("team"))? != actor {return Err(ApiErr::coded("ck.accessChanged","ck.accessChanged"));}
    rows.sort_by(|a,b|a["id"].as_str().cmp(&b["id"].as_str()));
    Ok(serde_json::json!(rows))
}

/// One profile's extension, signed in, into others (agent: extensions.copy_with_state).
///
/// No team lock is taken: nothing leaves this machine here. The copy reaches
/// the server when each profile is next opened and closed here, and the agent
/// marks a team profile so that launch cannot mix the server's storage into it.
#[tauri::command]
pub async fn copy_extension_with_state(
    from_profile_id: String,
    ext_id: String,
    profile_ids: Vec<String>,
    with_state: Option<bool>,
) -> R<serde_json::Value> {
    Ok(crate::agent::call(
        "extensions.copy_with_state",
        serde_json::json!({
            "from_profile_id": from_profile_id,
            "ext_id": ext_id,
            "profile_ids": profile_ids,
            "with_state": with_state.unwrap_or(true),
        }),
    )
    .await?)
}

#[tauri::command]
pub async fn remove_extension(state: State<'_, AppState>, profile_id: String, id: String, origin: Option<String>) -> R<serde_json::Value> {
    extension_call(&state,origin.as_deref(),
        "extensions.remove",
        serde_json::json!({ "profile_id": profile_id, "id": id }),
    )
    .await
}

#[tauri::command]
pub async fn profile_usage(id: String) -> R<serde_json::Value> {
    Ok(crate::agent::call("profiles.usage", serde_json::json!({ "id": id })).await?)
}

/// Refused by the agent while the profile is open; the message says so.
#[tauri::command]
pub async fn trim_profile(id: String) -> R<serde_json::Value> {
    Ok(crate::agent::call("profiles.trim", serde_json::json!({ "id": id })).await?)
}

// ---- domain lists ---------------------------------------------------------
//
// The relay has refused hosts by name since 07.08.2026 and, from 12.09.2026,
// can be told the opposite — "only these" — with an `@allow-only` line. None
// of it had a screen: no editor, no way to put a list on a profile. Four
// commands over the four IPC methods.

#[tauri::command]
pub async fn blocklists() -> R<serde_json::Value> {
    Ok(crate::agent::call("blocklists.list", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn read_blocklist(name: String) -> R<serde_json::Value> {
    Ok(crate::agent::call("blocklists.read", serde_json::json!({ "name": name })).await?)
}

#[tauri::command]
pub async fn save_blocklist(name: String, text: String) -> R<serde_json::Value> {
    Ok(crate::agent::call("blocklists.upsert", serde_json::json!({ "name": name, "text": text })).await?)
}

#[tauri::command]
pub async fn delete_blocklist(name: String) -> R<serde_json::Value> {
    Ok(crate::agent::call("blocklists.delete", serde_json::json!({ "name": name })).await?)
}

/// Identity operations use one Agent/server contract; full reset is local only.
#[tauri::command]
pub async fn profile_identity(state: State<'_, AppState>, id: String, origin: Option<String>, action: String, request: Option<serde_json::Value>) -> R<serde_json::Value> {
    let id=uuid::Uuid::parse_str(&id).map_err(|_|ApiErr::coded("identity.invalid", "Invalid environment identity"))?.to_string();
    if !matches!(action.as_str(), "status"|"prepare"|"commit"|"restore"|"reset") { return Err(ApiErr::coded("identity.invalid", "Unknown identity operation")); }
    if !local_for(&state, origin.as_deref()) && (action=="reset" || request.as_ref().is_some_and(|value|value["mode"]=="reset")) { return Err(ApiErr::coded("identity.localOnly", "Full browser-data reset is available for local environments")); }
    let actor = cookie_actor(&state, origin.as_deref())?;
    let out = if local_for(&state, origin.as_deref()) {
        crate::agent::call("profiles.identity", serde_json::json!({"id":id,"action":action,"request":request})).await?
    } else {
        state.call(if action=="status" {reqwest::Method::GET} else {reqwest::Method::POST}, &format!("/v1/profiles/{id}/identity"),
            if action=="status" {Body::None} else {Body::Json(serde_json::json!({"action":action,"request":request}))}, true).await.map_err(|mut error| {
                if let Some(code)=error.body.get("message").and_then(|v|v.as_str()).filter(|code|code.starts_with("identity.")) {error.code=Some(code.to_owned());}
                error
            })?
    };
    if cookie_actor(&state, origin.as_deref())? != actor { return Err(ApiErr::coded("identity.changed", "The selected workspace changed")); }
    Ok(out)
}

// ---- capturing this machine as a persona ----------------------------------

/// Launches the installed Chrome at the probe, converts the dump, validates.
/// Nothing leaves the machine — see agent/src/capture.rs and docs/16, 3.4.
#[tauri::command]
pub async fn capture_persona() -> R<serde_json::Value> {
    Ok(crate::agent::call("persona.capture", serde_json::json!({})).await?)
}

/// Writes a captured persona where the operator can find it: the Downloads
/// folder, named after the persona's id. The interface has no native save
/// dialog, and a path field for a file most people will attach to a pull
/// request is worse than a known place.
fn persona_id(persona: &serde_json::Value) -> R<&str> {
    persona
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'))
        .ok_or_else(|| ApiErr::local("the persona has no usable id"))
}

/// Keeps a captured persona on this machine, where the agent picks it up beside
/// the built-in catalogue (agent/src/personas.rs). Nothing is sent anywhere.
///
/// The other half of "add this machine": publishing to the catalogue makes a
/// machine everybody's, and a tester who captured his own asked how to just use
/// it. Refused if it does not parse as a persona, because the agent would skip
/// such a file with only a log line to say so.
#[tauri::command]
pub async fn use_persona_here(persona: serde_json::Value) -> R<String> {
    keep_persona_here(&persona)
}

/// Captured on this computer, shared with the organisation: kept here and
/// sent to the server, which validates it again and refuses an id of the
/// built-in catalogue. From then on a team profile can be made on it, and
/// every member's list carries it (sync_org_personas).
#[tauri::command]
pub async fn share_persona_with_team(state: State<'_, AppState>, persona: serde_json::Value) -> R<String> {
    // A captured id describes the machine (capture.rs suggest_id), so two
    // colleagues on the same model get the same one, and the server keeps a
    // colleague's machine from being replaced. The second becomes -2, as a
    // capture already does against the built-in catalogue.
    let base = persona_id(&persona)?.to_string();
    let mut persona = persona;
    for n in 1..=20 {
        let id = if n == 1 { base.clone() } else { format!("{base}-{n}") };
        persona["id"] = serde_json::json!(id);
        let sent: R<serde_json::Value> = state
            .call(
                reqwest::Method::POST,
                "/v1/org/personas",
                Body::Json(serde_json::json!({ "persona": persona })),
                true,
            )
            .await;
        match sent {
            Ok(_) => {
                keep_persona_here(&persona)?;
                return Ok(id);
            }
            Err(e) if e.code.as_deref() == Some("err.personaNotYours") => continue,
            Err(e) => return Err(e),
        }
    }
    Err(ApiErr::local("every id for this machine is taken in the team"))
}

/// Removes a captured machine from the organisation catalogue. The local copy
/// stays on this computer: this changes where team profiles may source a
/// persona, not whether the operator keeps their captured file.
#[tauri::command]
pub async fn delete_org_persona(state: State<'_, AppState>, id: String) -> R<serde_json::Value> {
    if id.is_empty() || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
        return Err(ApiErr::local("invalid persona id"));
    }
    state
        .call(
            reqwest::Method::DELETE,
            &format!("/v1/org/personas/{id}"),
            Body::None,
            true,
        )
        .await
}

/// The machines kept on this computer, each with whether the organisation has
/// it, so one captured earlier can still be added to the team. "Add to the
/// team" used to exist only on the result of a fresh capture, and a tester
/// whose machine was already in use here looked for it and found it nowhere
/// (13.10.2026). `in_team` is null outside team mode, or when the server
/// cannot say (offline, older than 0.3.7).
#[tauri::command]
pub async fn kept_personas(state: State<'_, AppState>) -> R<serde_json::Value> {
    let team: Option<std::collections::HashSet<String>> =
        if mode_of(&state) == "team" && state.session.token().is_some() {
            state
                .call(reqwest::Method::GET, "/v1/org/personas", Body::None, true)
                .await
                .ok()
                .map(|rows: serde_json::Value| {
                    rows.as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|r| r.get("id").and_then(|v| v.as_str()).map(str::to_string))
                        .collect()
                })
        } else {
            None
        };
    let dir = fury_platform::dirs::data_dir().join("personas");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Some(persona) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        else {
            continue;
        };
        let Ok(id) = persona_id(&persona).map(str::to_string) else { continue };
        let in_team = team.as_ref().map(|ids| ids.contains(&id));
        out.push(serde_json::json!({ "id": id, "persona": persona, "in_team": in_team }));
    }
    out.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    Ok(serde_json::Value::Array(out))
}

/// Where the agent finds personas beside the built-in catalogue
/// (agent/src/personas.rs), unchanged files left alone.
fn keep_persona_here(persona: &serde_json::Value) -> R<String> {
    let id = persona_id(persona)?.to_string();
    serde_json::from_value::<fury_shared::persona::Persona>(persona.clone())
        .map_err(|e| ApiErr::local(format!("this is not a persona the agent can read: {e}")))?;
    let dir = fury_platform::dirs::data_dir().join("personas");
    std::fs::create_dir_all(&dir).map_err(|e| ApiErr::local(format!("Could not create {}: {e}", dir.display())))?;
    let path = dir.join(format!("{id}.json"));
    let text = serde_json::to_string_pretty(&persona).map_err(|e| ApiErr::local(e.to_string()))?;
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&path, text).map_err(|e| ApiErr::local(format!("Could not write {}: {e}", path.display())))?;
    }
    Ok(id)
}

#[tauri::command]
pub async fn save_persona_file(persona: serde_json::Value) -> R<String> {
    let id = persona_id(&persona)?;
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or_else(|| ApiErr::local("no home directory"))?;
    let dir = std::path::Path::new(&home).join("Downloads");
    std::fs::create_dir_all(&dir).map_err(|e| ApiErr::local(format!("Could not create {}: {e}", dir.display())))?;
    let path = dir.join(format!("fury-persona-{id}.json"));
    let text = serde_json::to_string_pretty(&persona).map_err(|e| ApiErr::local(e.to_string()))?;
    std::fs::write(&path, text).map_err(|e| ApiErr::local(format!("Could not write {}: {e}", path.display())))?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub async fn profile_health(
    state: State<'_, AppState>, action: String, id: String, origin: Option<String>,
    value: Option<serde_json::Value>, run_id: Option<String>,
) -> R<serde_json::Value> {
    if !matches!(action.as_str(), "status"|"history"|"summary"|"run"|"cancel"|"clear"|"settings.get"|"settings.save") {
        return Err(ApiErr::coded("hc.invalid", "Invalid health-check action"));
    }
    crate::agent::ensure_running().await?;
    let scope = if local_for(&state, origin.as_deref()) { "local".to_string() } else { state.server_url()? };
    if scope != "local" && !action.starts_with("settings.") {
        let access: serde_json::Value = state.call(reqwest::Method::GET,
            &format!("/v1/profiles/{id}/health-access"), Body::None, true).await?;
        if access["view"] != true || (action == "run" && access["diagnose"] != true) {
            return Err(ApiErr::coded("hc.denied", "This environment's current permissions do not allow the requested health action"));
        }
    }
    let params = if action == "settings.save" { value.unwrap_or(serde_json::json!({})) }
        else { serde_json::json!({"id":id,"scope":scope,"run_id":run_id}) };
    Ok(crate::agent::call(&format!("profile.health.{action}"), params).await?)
}

// ---- synchronised windows -------------------------------------------------

#[tauri::command]
pub async fn mirror_start(profile_ids: Vec<String>, typing: bool, acknowledge_cdp:bool,reconnect_id:Option<String>) -> R<serde_json::Value> {
    Ok(crate::agent::call("mirror.start", serde_json::json!({ "profile_ids": profile_ids, "typing": typing,"acknowledge_cdp":acknowledge_cdp,"reconnect_id":reconnect_id })).await?)
}

#[tauri::command]
pub async fn mirror_stop() -> R<serde_json::Value> {
    Ok(crate::agent::call("mirror.stop", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn mirror_status() -> R<serde_json::Value> {
    Ok(crate::agent::call("mirror.status", serde_json::json!({})).await?)
}

#[tauri::command]
pub async fn mirror_action(action:String,params:serde_json::Value) -> R<serde_json::Value> {
    if !matches!(action.as_str(),"layout"|"distribute"|"configure"){return Err(ApiErr::coded("mir.invalid","Invalid synchronizer action"));}
    Ok(crate::agent::call(&format!("mirror.{action}"),params).await?)
}

// ---- warming -----------------------------------------------------------------

// ---- bookmark sets (agent/src/bookmarks.rs) ---------------------------------
//
// Kept by the agent on this machine and written into a profile's bookmarks bar
// at its next launch, for local and team profiles alike.

#[tauri::command]
pub async fn bookmarks_list() -> R<serde_json::Value> {
    Ok(crate::agent::call("bookmarks.list", serde_json::json!({})).await?)
}
#[tauri::command]
pub async fn bookmarks_save(set: serde_json::Value) -> R<serde_json::Value> {
    Ok(crate::agent::call("bookmarks.save", serde_json::json!({ "set": set })).await?)
}
#[tauri::command]
pub async fn bookmarks_delete(id: String) -> R<serde_json::Value> {
    Ok(crate::agent::call("bookmarks.delete", serde_json::json!({ "id": id })).await?)
}

/// Ordinary native file exchange; no renderer-controlled arbitrary read/write path.
#[tauri::command]
pub async fn workflow_file(app:tauri::AppHandle,action:String,params:serde_json::Value)->R<serde_json::Value> {
    use crate::file_picker::Kind;
    if action=="import" {
        let Some(path)=crate::file_picker::choose(app,Kind::WorkflowImport,None).await? else{return Ok(serde_json::json!({"cancelled":true}));};
        let (name,text)=tokio::task::spawn_blocking(move||->std::io::Result<(String,String)>{
            use std::io::Read;
            let path=std::path::Path::new(&path);let mut file=std::fs::File::open(path)?;
            if !file.metadata()?.is_file(){return Err(std::io::Error::other("not a file"));}
            let mut bytes=Vec::new();file.by_ref().take(96*1024+1).read_to_end(&mut bytes)?;
            if bytes.len()>96*1024{return Err(std::io::Error::other("file limit"));}
            let text=String::from_utf8(bytes).map_err(|_|std::io::Error::other("UTF-8"))?;
            Ok((path.file_name().ok_or_else(||std::io::Error::other("filename"))?.to_string_lossy().into(),text))
        }).await.map_err(|_|ApiErr::coded("wf.fileRead","wf.fileRead"))?.map_err(|_|ApiErr::coded("wf.fileRead","wf.fileRead"))?;
        return Ok(crate::agent::call("workflows.import.preview",serde_json::json!({"name":name,"text":text})).await?);
    }
    if action!="export"{return Err(ApiErr::coded("wf.request","wf.request"));}
    if params["confirmed"]!=true{return Err(ApiErr::coded("wf.fileConsent","wf.fileConsent"));}
    let kind=match params["format"].as_str(){Some("json")=>Kind::WorkflowJson,Some("javascript")=>Kind::WorkflowJavascript,Some("python")=>Kind::WorkflowPython,_=>return Err(ApiErr::coded("wf.fileInvalid","wf.fileInvalid"))};
    let Some(path)=crate::file_picker::choose(app,kind,None).await? else{return Ok(serde_json::json!({"cancelled":true}));};
    let extension=match params["format"].as_str(){Some("javascript")=>"js",Some("python")=>"py",_=>"json"};
    if !std::path::Path::new(&path).extension().and_then(|e|e.to_str()).is_some_and(|e|e.eq_ignore_ascii_case(extension)){return Err(ApiErr::coded("wf.fileInvalid","wf.fileInvalid"));}
    let result:serde_json::Value=crate::agent::call("workflows.export",params).await?;
    let text=result["text"].as_str().ok_or_else(||ApiErr::coded("wf.storage","wf.storage"))?.as_bytes().to_vec();
    tokio::task::spawn_blocking(move||crate::private_file::write(std::path::Path::new(&path),&text)).await.map_err(|_|ApiErr::coded("wf.fileWrite","wf.fileWrite"))?.map_err(|_|ApiErr::coded("wf.fileWrite","wf.fileWrite"))?;
    Ok(serde_json::json!({"saved":true}))
}

// ---- farming: warm-ups on a schedule (agent/src/farm.rs) ----------------------

#[tauri::command]
pub async fn workflows(action:String,params:serde_json::Value)->R<serde_json::Value>{
    if !matches!(action.as_str(),"list"|"save"|"publish"|"delete"|"version.delete"|"validate"|"secrets.list"|"secrets.save"|"secrets.delete"|"script.inspect"|"script.trust"|"script.revoke"|"recovery.open"|"recovery.save"|"recovery.read"|"recovery.discard") {
        return Err(ApiErr::coded("wf.request","wf.request"));
    }
    crate::agent::ensure_running().await?;
    Ok(crate::agent::call(&format!("workflows.{action}"),params).await?)
}
#[tauri::command]
pub async fn workflow_runtime(state:State<'_,AppState>,action:String,task_id:String,run_id:String,value:Option<serde_json::Value>)->R<serde_json::Value>{
    if !matches!(action.as_str(),"trace"|"image"|"control"|"clear") {return Err(ApiErr::coded("wf.request","wf.request"));}
    if matches!(action.as_str(),"control"|"clear") {task_access(&state,&task_id).await?;}
    else if !task_list(&state).await?["farms"].as_array().is_some_and(|fs|fs.iter().any(|f|f["id"]==task_id)) {
        return Err(ApiErr::coded("task.denied","task.denied"));
    }
    let value=value.unwrap_or(serde_json::json!({}));
    Ok(crate::agent::call(&format!("workflows.{action}"),serde_json::json!({"task_id":task_id,"run_id":run_id,"action":value["action"],"sequence":value["sequence"]})).await?)
}
//
// The agent keeps the plans and starts local sessions itself. A team session
// it cannot open -- the lock, the bundle and the keys are here -- so the window
// requests due runs and dispatches them through the persisted claim boundary.

#[tauri::command]
pub async fn farm_list(state:State<'_,AppState>) -> R<serde_json::Value> {
    task_list(&state).await
}
#[tauri::command]
pub async fn farm_reload()->R<serde_json::Value>{Ok(crate::agent::call("farm.reload",serde_json::json!({})).await?)}
async fn task_list(state:&AppState)->R<serde_json::Value>{
    let mut value:serde_json::Value=crate::agent::call("farm.list",serde_json::json!({})).await?;
    let server=state.server_url().ok();
    let has_team=value["farms"].as_array().into_iter().flatten().any(|f|f["targets"].as_array().into_iter().flatten().any(|t|t["origin"]!="local"&&t["server"].as_str()==server.as_deref()&&server.is_some()));
    let access:std::collections::HashMap<String,bool>=if has_team {
        let rows:R<Vec<serde_json::Value>>=state.call(reqwest::Method::GET,"/v1/profiles",Body::None,true).await;
        if rows.is_err() && value["error"].is_null(){value["error"]=serde_json::json!("task.teamUnavailable");}
        rows.unwrap_or_default().iter().filter_map(|p|p["id"].as_str().map(|id|(id.to_owned(),["launch","export_cookies"].iter().all(|permission|p["permissions"].as_array().is_some_and(|perms|perms.iter().any(|v|v==permission)))))).collect()
    }else{Default::default()};
    let visible=value["farms"].as_array().into_iter().flatten().filter(|f|f["targets"].as_array().into_iter().flatten().all(|t|
        t["origin"]=="local" || (server.is_some()&&t["server"].as_str()==server.as_deref()&&t["id"].as_str().is_some_and(|id|access.contains_key(id)))))
        .map(|f|{let mut f=f.clone();f["can_control"]=serde_json::json!(f["targets"].as_array().into_iter().flatten().all(|t|t["origin"]=="local"||t["id"].as_str().is_some_and(|id|access.get(id)==Some(&true))));f}).collect();
    value["farms"]=serde_json::Value::Array(visible);Ok(value)
}
async fn task_access(state:&AppState,id:&str)->R<()> {
    if task_list(state).await?["farms"].as_array().is_some_and(|fs|fs.iter().any(|f|f["id"]==id&&f["can_control"]==true)){Ok(())}
    else{Err(ApiErr::coded("task.denied","task.denied"))}
}
#[tauri::command]
pub async fn farm_create(state:State<'_,AppState>,spec: serde_json::Value, mut targets: serde_json::Value) -> R<serde_json::Value> {
    if !targets.as_array().is_some_and(|list|!list.is_empty()&&list.len()<=100){return Err(ApiErr::coded("task.invalid","task.invalid"));}
    if let Some(list)=targets.as_array_mut(){for t in list{if t["origin"]!="local"{
        let id=t["id"].as_str().ok_or_else(||ApiErr::coded("task.invalid","task.invalid"))?;
        let access:serde_json::Value=state.call(reqwest::Method::GET,&format!("/v1/profiles/{id}/health-access"),Body::None,true).await?;
        if access["diagnose"]!=true{return Err(ApiErr::coded("task.denied","task.denied"));}
        t["server"]=serde_json::json!(state.server_url()?);
    }}}
    Ok(crate::agent::call("farm.create", serde_json::json!({ "spec": spec, "targets": targets })).await?)
}
#[tauri::command]
pub async fn farm_delete(state:State<'_,AppState>,id: String) -> R<serde_json::Value> {
    task_access(&state,&id).await?;
    Ok(crate::agent::call("farm.delete", serde_json::json!({ "id": id })).await?)
}
#[tauri::command]
pub async fn farm_pause(state:State<'_,AppState>,id: String, paused: bool) -> R<serde_json::Value> {
    task_access(&state,&id).await?;
    Ok(crate::agent::call("farm.pause", serde_json::json!({ "id": id, "paused": paused })).await?)
}
#[tauri::command]
pub async fn farm_due(state:State<'_,AppState>) -> R<serde_json::Value> {
    let list=task_list(&state).await?;
    let mut due:Vec<serde_json::Value>=crate::agent::call("farm.due",serde_json::json!({})).await?;
    due.retain(|d|list["farms"].as_array().is_some_and(|fs|fs.iter().any(|f|f["id"]==d["farm_id"])));
    Ok(serde_json::json!(due))
}
#[tauri::command]
pub async fn farm_dispatch(state:State<'_,AppState>,farm_id:String,profile_id:String)->R<serde_json::Value>{
    task_access(&state,&farm_id).await?;
    let work:serde_json::Value=crate::agent::call("farm.claim",serde_json::json!({"farm_id":farm_id,"profile_id":profile_id})).await?;
    let run=work["plan"]["run_id"].as_str().ok_or_else(||ApiErr::coded("task.changed","task.changed"))?;
    let list:serde_json::Value=crate::agent::call("farm.list",serde_json::json!({})).await?;
    let target=list["farms"].as_array().and_then(|fs|fs.iter().find(|f|f["id"]==farm_id)).and_then(|f|f["targets"].as_array()).and_then(|ts|ts.iter().find(|t|t["id"]==profile_id));
    let mut launched=false;
    let result=async {
        let server=state.server_url()?;
        if target.and_then(|t|t["server"].as_str())!=Some(server.as_str()){return Err(ApiErr::coded("task.serverChanged","task.serverChanged"));}
        take_and_launch(&state,&profile_id,false,true,Some((&farm_id,run))).await?;
        launched=true;
        Ok(crate::agent::call::<serde_json::Value>("farm.execute",serde_json::json!({"farm_id":farm_id,"profile_id":profile_id,"run_id":run})).await?)
    }.await;
    if let Err(e)=&result {
        if launched {let _=stop(state.clone(),profile_id.clone(),Some("team".into())).await;}
        let _:Result<serde_json::Value,_>=crate::agent::call("farm.fail",serde_json::json!({"farm_id":farm_id,"profile_id":profile_id,"run_id":run,"error":e.code.as_deref().filter(|s|*s=="task.serverChanged").unwrap_or("task.launch")})).await;
    }
    result
}
#[tauri::command]
pub async fn farm_action(state:State<'_,AppState>,action:String,id:String,run_ids:Option<Vec<String>>,ack:Option<bool>)->R<serde_json::Value>{
    if !matches!(action.as_str(),"cancel"|"retry"|"acknowledge"){return Err(ApiErr::coded("task.invalid","task.invalid"));}
    task_access(&state,&id).await?;
    Ok(crate::agent::call(&format!("farm.{action}"),serde_json::json!({"id":id,"run_ids":run_ids,"ack":ack.unwrap_or(false)})).await?)
}
#[tauri::command]
pub async fn farm_stage_applied(farm_id: String, profile_id: String) -> R<serde_json::Value> {
    Ok(crate::agent::call("farm.stage_applied", serde_json::json!({ "farm_id": farm_id, "profile_id": profile_id })).await?)
}

/// Write the server kit out to a directory the operator picks.
///
/// The other half of the self-hosting instructions. They said "from a clone of
/// the repository" and the person reading them has an application, not a
/// checkout — so this hands over the 410 KB the server is built from and the
/// instructions become four commands that all work.
///
/// Carried inside the binary rather than downloaded: there is no published
/// repository to download from yet, it works with no network, and a kit that
/// ships with the app cannot be a different version from the app that wrote it.
#[tauri::command]
pub async fn save_server_kit(dir: String) -> Result<serde_json::Value, ApiErr> {
    const KIT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/server-kit.tar.gz"));

    let dir = std::path::PathBuf::from(shellexpand(&dir));
    std::fs::create_dir_all(&dir)
        .map_err(|e| ApiErr::local(format!("Could not create {}: {e}", dir.display())))?;

    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(KIT));
    // Refuses to write outside the chosen directory. tar entries can carry ..
    // and absolute paths, and this one is ours — but a kit that unpacks
    // anywhere is a habit, not a one-off.
    archive.set_overwrite(true);
    let mut count = 0usize;
    for entry in archive
        .entries()
        .map_err(|e| ApiErr::local(format!("The server kit is unreadable: {e}")))?
    {
        let mut entry = entry.map_err(|e| ApiErr::local(format!("Bad entry: {e}")))?;
        let path = entry
            .path()
            .map_err(|e| ApiErr::local(format!("Bad path in the kit: {e}")))?
            .into_owned();
        if path.is_absolute() || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(ApiErr::local(format!("The kit contains an unsafe path: {}", path.display())));
        }
        // The parent has to exist first. tar::Entry::unpack writes exactly the
        // path it is given and does not create directories on the way, so the
        // very first entry — server/Cargo.toml — failed with "failed to unpack
        // into .../fury-server/server/Cargo.toml" on a directory that was never
        // made. Found by pressing the button; the code and the types were happy.
        let target = dir.join(&path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                ApiErr::local(format!("Could not create {}: {e}", parent.display()))
            })?;
        }
        entry
            .unpack(&target)
            .map_err(|e| ApiErr::local(format!("Could not write {}: {e}", path.display())))?;
        count += 1;
    }

    Ok(serde_json::json!({ "path": dir.display().to_string(), "files": count }))
}

fn shellexpand(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return std::path::Path::new(&home).join(rest).display().to_string();
        }
    }
    p.to_string()
}


// ---------------------------------------------------------------------------
// Giving one profile to one person
// ---------------------------------------------------------------------------
//
// The sealing happens HERE and not on the server, and that is the whole design
// rather than a detail. A member derives a profile's key from the organisation
// key; somebody in another organisation never can. So the owner's shell derives
// it, seals it to the recipient's public key, and posts a blob the server
// stores without being able to open -- exactly what it already does with
// wrapped_ork.
//
// The proxy key goes with it. A profile handed over without its proxy leaves
// through the receiver's own address, and an account that has only ever been
// seen from one country appearing from another is the failure every patch in
// core/patches exists to prevent. It is fetched rather than derived because it
// is wrapped under the organisation key and stored on the server.

/// Percent-encode an address for a query string.
///
/// Written out rather than pulled in: the shell has no URL crate, and the set
/// that matters for an email address is small and known. `+` is the one that
/// bites -- it is legal in an address, means a space in a query, and
/// alice+shop@example.com would otherwise be looked up as
/// "alice shop@example.com" and not found.
fn query_escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(serde::Deserialize)]
struct FoundUser {
    user_id: String,
    public_key: String,
}

#[tauri::command]
pub async fn share_profile(
    state: State<'_, AppState>,
    profile_id: String,
    email: String,
    permissions: Vec<String>,
    expires_at: Option<String>,
) -> R<serde_json::Value> {
    if mode_of(&state) == "local" {
        return Err(ApiErr::local(
            "This profile is on this machine only. Sharing needs a server: send \
             it to one first, or export the project and hand over the file."
                .to_string(),
        ));
    }

    let org_key = state.org_key().ok_or_else(|| {
        ApiErr::local(
            "This machine is not holding the organisation key, and the profile \
             cannot be sealed for anybody without it."
                .to_string(),
        )
    })?;

    // Whole address, and a 404 here means exactly one thing worth saying: no
    // such account. The server deliberately cannot be asked "who is on you".
    let found: FoundUser = state
        .call(
            reqwest::Method::GET,
            &format!("/v1/users/lookup?email={}", query_escape(email.trim())),
            Body::None,
            true,
        )
        .await
        .map_err(|e| match e.status {
            404 => ApiErr::local(format!(
                "Nobody on this server uses {}. They need an account here before \
                 a profile can be given to them.",
                email.trim()
            )),
            _ => e,
        })?;

    let profile_key = crypto::profile_key(&org_key, &profile_id);
    let wrapped_key = crypto::wrap_for_member(&profile_key, &found.public_key)
        .map_err(|e| ApiErr::local(format!("Could not seal the profile key: {e}")))?;

    // The proxy, when there is one.
    let material: serde_json::Value = state
        .call(
            reqwest::Method::GET,
            &format!("/v1/profiles/{profile_id}/share-material"),
            Body::None,
            true,
        )
        .await?;
    let wrapped_proxy_key = match material.get("wrapped_proxy_dek").and_then(|v| v.as_str()) {
        Some(wrapped) => {
            let dek = crypto::unwrap_data_key(&org_key, wrapped)
                .map_err(|e| ApiErr::local(format!("Could not open the proxy key: {e}")))?;
            Some(
                crypto::wrap_for_member(&dek, &found.public_key)
                    .map_err(|e| ApiErr::local(format!("Could not seal the proxy key: {e}")))?,
            )
        }
        None => None,
    };

    state
        .call(
            reqwest::Method::POST,
            &format!("/v1/profiles/{profile_id}/shares"),
            Body::Json(serde_json::json!({
                "user_id": found.user_id,
                "permissions": permissions,
                "wrapped_key": wrapped_key,
                "wrapped_proxy_key": wrapped_proxy_key,
                "expires_at": expires_at,
            })),
            true,
        )
        .await
}

#[tauri::command]
pub async fn profile_shares(
    state: State<'_, AppState>,
    profile_id: String,
) -> R<serde_json::Value> {
    if mode_of(&state) == "local" {
        return Ok(serde_json::json!([]));
    }
    state
        .call(
            reqwest::Method::GET,
            &format!("/v1/profiles/{profile_id}/shares"),
            Body::None,
            true,
        )
        .await
}

#[tauri::command]
pub async fn revoke_share(
    state: State<'_, AppState>,
    profile_id: String,
    user_id: String,
) -> R<serde_json::Value> {
    state
        .call(
            reqwest::Method::DELETE,
            &format!("/v1/profiles/{profile_id}/shares/{user_id}"),
            Body::None,
            true,
        )
        .await
}


/// Profiles other people have given to this account.
///
/// A separate list rather than more rows in the main one, and deliberately: a
/// profile somebody lent you is not a profile you own. It can be taken back
/// while you are looking at it, its name is somebody else's choice, and two
/// people can easily have one called "Shop DE". The list says who gave it.
#[tauri::command]
pub async fn shared_with_me(state: State<'_, AppState>) -> R<Vec<UiProfile>> {
    if mode_of(&state) == "local" {
        return Ok(Vec::new());
    }

    #[derive(serde::Deserialize)]
    struct Row {
        id: String,
        name: String,
        persona_id: String,
        tags: Vec<String>,
        shared_by: String,
        permissions: i64,
        proxy_display: Option<String>,
    }

    let rows: Vec<Row> = state
        .call(
            reqwest::Method::GET,
            "/v1/profiles/shared-with-me",
            Body::None,
            true,
        )
        .await?;

    Ok(rows
        .into_iter()
        .map(|r| UiProfile {
            // Somebody else's profile, held on the server. Same reason as the
            // listing above.
            allow_no_proxy: false,
            id: r.id,
            // Not in any project of this account's: it is in the OWNER's
            // project, which this account cannot see and has no business
            // seeing. The name of who lent it goes where the project would be,
            // because that is the useful fact about a borrowed profile.
            project_id: None,
            project_name: Some(r.shared_by),
            name: r.name,
            tags: r.tags,
            persona_id: r.persona_id,
            fp_seed: 0,
            proxy_pool_id: None,
            proxy_pool_name: None,
            proxy: r.proxy_display.map(|display| UiProxy {
                id: String::new(),
                name: String::new(),
                kind: String::new(),
                display,
                has_rotation: false,
                country: None,
                last_ip: None,
                last_timezone: None,
            }),
            timezone: None,
            languages: None,
            overrides: Default::default(),
            // PermSet is a bitmask with no iterator, so the names are filtered
            // out of the canonical list rather than invented here -- one
            // spelling of a permission in this repository, not two.
            permissions: fury_shared::rbac::Perm::ALL
                .iter()
                .filter(|p| fury_shared::rbac::PermSet(r.permissions).has(**p))
                .map(perm_name)
                .collect(),
            blocklists: Vec::new(),
            notes: String::new(),
            status: String::new(),
            start_urls: Vec::new(),
            lock: None,
            running: false,
            last_opened_at: None,
            // A profile lent TO this account: how many others hold it is the
            // owner's business, and the server does not say.
            shared_with: 0,
            origin: "shared",
        })
        .collect())
}


/// Send a profile that lives on this machine to the team server.
///
/// The missing half of showing both worlds in one list: local profiles became
/// visible beside the server's, and there was still no way to move one across.
/// Sharing needs the profile to be on a server, so without this the answer to
/// "give this to a colleague" was export a file and hand it over -- a copy
/// nobody can ever take back.
///
/// WHAT TRAVELS: the settings, and the browser data. The persona and the seed
/// above all -- a profile that arrives with a fresh fingerprint is a different
/// machine as far as every site it is logged into is concerned, which would
/// undo the warming it exists for.
///
/// THE PROXY GOES TOO, and the first version of this left it behind. That was
/// wrong for a reason worth stating: a profile without its exit leaves through
/// the receiver's own address, and an account only ever seen from one country
/// appearing from another is the failure the whole patch series exists to
/// prevent. A profile that arrives unusable is not a profile that arrived.
///
/// What that costs, said here and in the interface rather than discovered: the
/// credentials become the organisation's. They are re-sealed under the
/// organisation key -- they have to be, or nobody else's machine can open them
/// -- and anyone the profile is shared with can USE them. Whether they can READ
/// them is a separate right, `reveal_secrets`, which the share dialog leaves
/// off by default.
///
/// And the limit of that right, because a promise here would be a lie: the
/// proxy has to work on their machine, so the password has to be usable on
/// their machine, so somebody determined and technical can extract it. Not
/// showing it is real; making it unreadable to its own user is not possible.
///
/// An exit already in the organisation's list is REUSED rather than duplicated,
/// matched on host and port. Ten operators uploading profiles that share one
/// provider should not produce ten copies of one proxy, each with its own name
/// and its own separately-entered password.
///
/// The local original is left alone. This is a copy, and the machine it came
/// from keeps working while somebody decides whether the move was right.
/// A local profile as the server's create endpoint wants it.
///
/// A function, and tested, because this body was wrong in three places at once
/// and every one of them failed the same way: axum rejects a body that does not
/// match `NewProfileRequest` before the handler runs, with 422 and no text. The
/// interface showed "Request failed (422)" over a profile that was in every way
/// fine, and no log anywhere said which field.
///
///  * `fp_seed` went as a number. The server wants the wire form — sixteen hex
///    characters — and a seed is always a number locally, so EVERY upload that
///    has ever been attempted failed here. That is also why sending a folder to
///    the server produced a folder with nothing in it.
///  * `timezone` and `languages` went as `null` for a profile that follows its
///    exit, which is the ordinary case. The server means the same thing by an
///    empty string and an empty list — it stores NULL and '{}' — and `null` is
///    the one shape it will not parse.
///
/// `from_i64` reinterprets the eight bytes rather than converting them: half of
/// all seeds are negative as an i64, and a numeric cast would hand the profile
/// a different machine.
fn upload_body(me: &crate::agent::LocalProfile, proxy_id: Option<String>) -> serde_json::Value {
    serde_json::json!({
        "name": me.name,
        "tags": me.tags,
        "persona_id": me.persona_id,
        "fp_seed": fury_shared::persona::seed::to_hex(
            fury_shared::persona::seed::from_i64(me.fp_seed),
        ),
        "timezone": me.timezone.clone().unwrap_or_default(),
        "languages": me.languages.clone().unwrap_or_default(),
        "overrides": me.overrides,
        "proxy_id": proxy_id,
    })
}

#[tauri::command]
pub async fn upload_profile(
    state: State<'_, AppState>,
    id: String,
    project_id: String,
) -> R<serde_json::Value> {
    if mode_of(&state) == "local" {
        return Err(ApiErr::local(
            "There is no server to send it to. Connect one first.".to_string(),
        ));
    }
    let org_key = state.org_key().ok_or_else(|| {
        ApiErr::local(
            "This machine is not holding the organisation key, and a profile \
             cannot be sealed for the team without it."
                .to_string(),
        )
    })?;

    // Read it from the agent rather than trusting what the interface last drew:
    // the seed and the persona are the things that must survive exactly, and a
    // stale row would move a profile that quietly differs from the one on disk.
    let local: Vec<crate::agent::LocalProfile> =
        crate::agent::call("profiles.list", serde_json::json!({})).await?;
    let me = local
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| ApiErr::local("That profile is not on this machine.".to_string()))?;

    // A team profile goes out through a proxy, always, and that is a rule of the
    // product rather than of this function: the server's launch spec refuses a
    // profile without one, because launching it would send a colleague's
    // traffic from their own address. So it is said here, in a sentence, before
    // anything is created — the alternative is a profile that uploads, lists,
    // and dies the first time somebody opens it, on their machine and not ours.
    //
    // The same code the team-profile form raises, because it is the same rule
    // and a second wording for one rule is how two screens end up disagreeing
    // about it.
    if me.proxy.is_none() {
        return Err(ApiErr::coded(
            "err.uploadNeedsProxy",
            "A team profile needs a proxy. Everything the browser does goes through one.",
        ));
    }

    // The exit's credentials, read from the proxy list and not from the profile.
    //
    // `profiles.list` returns every proxy with `password: None`, on purpose and
    // correctly — a list view renders a host and a country, and a secret that is
    // never decrypted is a secret that cannot leak through one. `proxies.list`
    // is the call that opens the machine vault, and it is the one this needed.
    //
    // Taking the password from the profile row meant sealing `password: None`
    // under the organisation key and posting that. The colleague's machine
    // unsealed it faithfully, got a username and no password, and offered that
    // to a proxy which requires both — so the browser opened, every request
    // died in the relay, and Chrome said ERR_TUNNEL_CONNECTION_FAILED over a
    // proxy that was reachable and working. Reported as exactly that, from a
    // machine where `curl` reached the same proxy and was refused for want of
    // credentials.
    let local_proxies: Vec<crate::agent::LocalProxy> =
        crate::agent::call("proxies.list", serde_json::json!({})).await?;
    let full = me
        .proxy
        .as_ref()
        .and_then(|p| local_proxies.into_iter().find(|x| x.id == p.id));

    // The exit, before the profile, so the profile can be created pointing at
    // it. Failing here fails the whole upload rather than producing a profile
    // with no way out.
    let proxy_id = match full.as_ref().or(me.proxy.as_ref()) {
        None => None,
        Some(p) => {
            let existing: serde_json::Value = state
                .call(reqwest::Method::GET, "/v1/proxies", Body::None, true)
                .await?;
            let matching = existing
                .as_array()
                .into_iter()
                .flatten()
                .find(|x| {
                    x.get("host").and_then(|v| v.as_str()) == Some(p.host.as_str())
                        && x.get("port").and_then(|v| v.as_i64()) == Some(p.port as i64)
                })
                .and_then(|x| x.get("id").and_then(|v| v.as_str()).map(str::to_string));

            let credentials = fury_shared::api::ProxyCredentials {
                username: p.username.clone().filter(|v| !v.is_empty()),
                password: p.password.clone().filter(|v| !v.is_empty()),
            };
            let (enc, dek) = crypto::seal_proxy_credentials(&org_key, &credentials)
                .map_err(|e| ApiErr::local(format!("Could not seal the proxy credentials: {e}")))?;
            let hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();

            match matching {
                // Found, and re-sealed anyway when this machine holds a
                // password for it.
                //
                // Every proxy the broken version of this function created is
                // sitting on the server with a username and no password, and
                // matching one and moving on would leave it that way for ever:
                // the profile would upload cleanly and fail in the relay, which
                // is the failure that is hardest to attribute to an upload
                // three days earlier.
                //
                // It writes over what is stored, and that is the trade. Two
                // operators holding different passwords for one host and port
                // would take turns; against that, a proxy nobody can use is
                // certain rather than possible, and the operator sending the
                // profile is the one who just proved the credentials work.
                Some(id) if credentials.password.is_some() => {
                    let updated: R<serde_json::Value> = state
                        .call(
                            reqwest::Method::PATCH,
                            &format!("/v1/proxies/{id}"),
                            Body::Json(serde_json::json!({
                                "name": p.name,
                                "kind": p.kind,
                                "host": p.host,
                                "port": p.port,
                                "credentials_enc": hex(&enc),
                                "wrapped_dek": hex(&dek),
                            })),
                            true,
                        )
                        .await;
                    if let Err(e) = &updated {
                        tracing::warn!(proxy = %id, error = %e.message, "could not refresh the stored proxy credentials");
                    }
                    Some(id)
                }
                Some(id) => Some(id),
                None => {
                    let made: serde_json::Value = state
                        .call(
                            reqwest::Method::POST,
                            "/v1/proxies",
                            Body::Json(serde_json::json!({
                                "name": p.name,
                                "kind": p.kind,
                                "host": p.host,
                                "port": p.port,
                                "credentials_enc": hex(&enc),
                                "wrapped_dek": hex(&dek),
                            })),
                            true,
                        )
                        .await?;
                    made.get("id").and_then(|v| v.as_str()).map(str::to_string)
                }
            }
        }
    };

    let created: serde_json::Value = state
        .call(
            reqwest::Method::POST,
            &format!("/v1/projects/{project_id}/profiles"),
            Body::Json(upload_body(&me, proxy_id)),
            true,
        )
        .await?;
    let remote_id = created
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiErr::local("The server created no profile.".to_string()))?
        .to_string();

    // A bundle upload needs a lock, because every bundle upload does: the lock
    // is what makes "nobody else is writing this" true rather than hoped.
    let grant: LockGrant = state
        .call(
            reqwest::Method::POST,
            &format!("/v1/profiles/{remote_id}/lock"),
            Body::Json(serde_json::json!({
                "machine_id": state.machine_id(),
                "machine_name": settings::machine_name(),
                "force": false,
            })),
            true,
        )
        .await?;

    let key = crypto::profile_key(&org_key, &remote_id);
    let key_hex: String = key.iter().map(|b| format!("{b:02x}")).collect();

    let uploaded: R<serde_json::Value> = crate::agent::call(
        "profile.uploadTo",
        serde_json::json!({
            "id": id,
            "remote_id": remote_id,
            "key": key_hex,
            "url": state.server_url()?,
            "token": state.session.token().ok_or_else(unauthenticated)?,
            "lock_token": grant.lock_token,
        }),
    )
    .await
    .map_err(Into::into);

    // The lock goes back whatever happened. A profile that arrived and stayed
    // locked by a machine that is not opening it is worse than one that did not
    // arrive: somebody has to be found to release it.
    //
    // WITH THE TOKEN, which is what this was missing. `release_lock` matches on
    // `lock_token` and refuses a body without one — deliberately, so that one
    // person signed in on a laptop and a desktop cannot close the other's
    // browser — and this call sent no body at all. It failed every time, and
    // the failure was discarded, so the profile stayed locked by the machine
    // that had just uploaded it.
    //
    // What that looked like: the uploader's own row went green and said "open",
    // and a colleague's said "In use — MacBook Air" over a browser nobody had
    // started. It cleared itself after ninety seconds, when the lock lapsed
    // with no heartbeat to renew it — which is why it reads as the application
    // being confused rather than as a lock, and why it was reported as "it is
    // not open, so why does it say it is".
    let released: R<serde_json::Value> = state
        .call(
            reqwest::Method::POST,
            &format!("/v1/profiles/{remote_id}/unlock"),
            Body::Json(serde_json::json!({ "lock_token": grant.lock_token })),
            true,
        )
        .await;
    if let Err(e) = &released {
        // Not fatal — the bundle is on the server and the lock lapses on its
        // own in ninety seconds — but never silent again: silence is what let
        // this survive.
        tracing::warn!(error = %e.message, profile = %remote_id, "could not release the upload lock");
    }

    let uploaded = uploaded?;
    Ok(serde_json::json!({
        "id": remote_id,
        "bytes": uploaded.get("bytes"),
        // True when a proxy was carried across, so the interface can say whose
        // it has become -- the organisation's, visible in the team's proxy list
        // and usable by anyone the profile is shared with.
        "proxy_moved": me.proxy.is_some(),
    }))
}

#[cfg(test)]
mod upload_tests {
    use super::*;
    use crate::agent::LocalProfile;

    /// The profile that met the 422, as the local store actually holds it:
    /// a seed that is a number, and no timezone or languages, because it
    /// follows whatever its exit turns out to be.
    fn follows_its_exit() -> LocalProfile {
        LocalProfile {
            id: "019fc39d-e44e-7b60-ad56-3297061f04bd".into(),
            project_id: None,
            project_name: None,
            allow_no_proxy: false,
            name: "RU".into(),
            notes: String::new(),
            status: String::new(),
            tags: vec![],
            blocklists: vec![],
            persona_id: "win11-chrome".into(),
            fp_seed: 4985899071852176304,
            proxy: None,
            proxy_pool_id: None,
            proxy_pool_name: None,
            start_urls: vec![],
            timezone: None,
            languages: None,
            overrides: Default::default(),
            running: false,
            last_opened_at: None,
        }
    }

    #[test]
    fn the_seed_crosses_in_the_form_the_server_parses() {
        let body = upload_body(&follows_its_exit(), Some("p".into()));
        let seed = body["fp_seed"].as_str().expect("a string, not a number");
        assert_eq!(seed.len(), 16, "the wire form is sixteen hex characters");
        // Parsed back exactly the way the server parses it, and equal to what
        // the local store holds. A seed that survives the trip as a different
        // number is a warmed account with a different machine.
        assert_eq!(
            fury_shared::persona::seed::from_hex(seed),
            Some(4985899071852176304u64),
        );
    }

    #[test]
    fn a_seed_with_the_top_bit_set_survives() {
        // Half of all seeds are negative as an i64. This is the half a numeric
        // conversion would lose, silently.
        let mut p = follows_its_exit();
        p.fp_seed = -1234567890123456789;
        let body = upload_body(&p, Some("p".into()));
        let seed = body["fp_seed"].as_str().unwrap();
        assert_eq!(
            fury_shared::persona::seed::from_hex(seed),
            Some((-1234567890123456789i64) as u64),
        );
    }

    #[test]
    fn following_the_exit_is_sent_as_empty_and_never_as_null() {
        // The server reads an empty string and an empty list as "this profile
        // follows its exit" and stores NULL and '{}'. It cannot parse null into
        // either field, so null is a 422 for the commonest profile there is.
        let body = upload_body(&follows_its_exit(), Some("p".into()));
        assert_eq!(body["timezone"], serde_json::json!(""));
        assert_eq!(body["languages"], serde_json::json!([]));
        assert!(!body["timezone"].is_null() && !body["languages"].is_null());
    }

    #[test]
    fn a_zone_that_was_chosen_is_carried_across_unchanged() {
        let mut p = follows_its_exit();
        p.timezone = Some("Europe/Berlin".into());
        p.languages = Some(vec!["de-DE".into(), "de".into()]);
        let body = upload_body(&p, Some("p".into()));
        assert_eq!(body["timezone"], serde_json::json!("Europe/Berlin"));
        assert_eq!(body["languages"], serde_json::json!(["de-DE", "de"]));
    }
}
