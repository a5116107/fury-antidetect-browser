// SPDX-License-Identifier: AGPL-3.0-or-later
//! Native OIDC transaction and local key unlock. Proof/session tokens stay in
//! Rust; the UI receives only an authorization link, progress and identity.
use std::time::{Duration, Instant};

use reqwest::Method;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::State;

use crate::commands::{ApiErr, AppState, Body, LoginOk, LoginOutcome, Me};

pub struct Pending {
    id: String,
    proof: String,
    started: Instant,
    server: String,
}

fn error(code: &'static str) -> ApiErr {
    ApiErr::coded(code, "请核对企业登录状态后重试")
}

fn forget_attempt(state: &AppState, proof: &str) {
    let mut current = state.sso.lock().unwrap();
    if current.as_ref().is_some_and(|p| p.proof == proof) {
        current.take();
    }
}

fn pending(state: &AppState, consume: bool) -> Result<Value, ApiErr> {
    let mut current = state.sso.lock().unwrap();
    let p = current
        .as_ref()
        .filter(|p| p.started.elapsed() < Duration::from_secs(300))
        .ok_or_else(|| error("sso.expired"))?;
    if p.server != state.server_url()? || p.id.is_empty() {
        return Err(error("sso.expired"));
    }
    let body = json!({"id":p.id,"proof":p.proof});
    if consume {
        current.take();
    }
    Ok(body)
}

#[tauri::command]
pub async fn sso_begin(state: State<'_, AppState>, workspace: String) -> Result<Value, ApiErr> {
    // A second click cannot silently abandon or replace an in-flight identity.
    use rand::RngCore;
    let mut random = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut random);
    let proof: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let challenge: String = Sha256::digest(proof.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let server = state.server_url()?;
    {
        let mut current = state.sso.lock().unwrap();
        if current
            .as_ref()
            .is_some_and(|p| p.started.elapsed() < Duration::from_secs(300))
        {
            return Err(error("sso.inProgress"));
        }
        *current = Some(Pending {
            id: String::new(),
            proof: proof.clone(),
            started: Instant::now(),
            server: server.clone(),
        });
    }
    let machine_id = state.settings.lock().unwrap().machine_id.clone();
    let response: Value = match state
        .call(
            Method::POST,
            "/v1/auth/oidc/start",
            Body::Json(json!({"workspace":workspace,"proof_challenge":challenge,
        "machine_name":crate::settings::machine_name(),"machine_id":machine_id})),
            false,
        )
        .await
    {
        Ok(response) => response,
        Err(error) => {
            forget_attempt(&state, &proof);
            return Err(error);
        }
    };
    let parsed_response = (|| -> Result<(String, String), ApiErr> {
        let id = response["id"]
            .as_str()
            .filter(|id| id.len() == 64)
            .ok_or_else(|| error("sso.invalidIdentity"))?
            .to_owned();
        let url = response["authorize_url"]
            .as_str()
            .ok_or_else(|| error("sso.invalidIdentity"))?;
        let parsed = reqwest::Url::parse(url).map_err(|_| error("sso.invalidIdentity"))?;
        if parsed.scheme() != "https"
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(error("sso.invalidIdentity"));
        }
        Ok((id, url.to_owned()))
    })();
    let (id, url) = match parsed_response {
        Ok(value) => value,
        Err(error) => {
            forget_attempt(&state, &proof);
            return Err(error);
        }
    };
    let mut current = state.sso.lock().unwrap();
    if !current
        .as_ref()
        .is_some_and(|p| p.proof == proof && p.server == server)
        || state.server_url()? != server
    {
        return Err(error("sso.expired"));
    }
    *current = Some(Pending {
        id,
        proof,
        started: Instant::now(),
        server,
    });
    Ok(json!({"authorize_url":url,"expires_in":300}))
}

#[tauri::command]
pub async fn sso_status(state: State<'_, AppState>) -> Result<Value, ApiErr> {
    let body = pending(&state, false)?;
    state
        .call(
            Method::POST,
            "/v1/auth/oidc/status",
            Body::Json(body),
            false,
        )
        .await
}

#[tauri::command]
pub async fn sso_cancel(state: State<'_, AppState>) -> Result<(), ApiErr> {
    if let Ok(body) = pending(&state, true) {
        let _: Result<Value, ApiErr> = state
            .call(
                Method::POST,
                "/v1/auth/oidc/cancel",
                Body::Json(body),
                false,
            )
            .await;
    }
    state.sso.lock().unwrap().take();
    Ok(())
}

#[tauri::command]
pub async fn sso_complete(
    state: State<'_, AppState>,
    challenge: Option<String>,
    code: Option<String>,
) -> Result<LoginOutcome, ApiErr> {
    let raw: Value = if let Some(challenge) = challenge {
        state
            .call(
                Method::POST,
                "/v1/auth/login/totp",
                Body::Json(json!({"challenge":challenge,"code":code.unwrap_or_default()})),
                false,
            )
            .await?
    } else {
        let body = pending(&state, true)?;
        state
            .call(
                Method::POST,
                "/v1/auth/oidc/finish",
                Body::Json(body),
                false,
            )
            .await?
    };
    if raw["second_factor"] == "totp" {
        return Ok(LoginOutcome {
            me: None,
            challenge: raw["challenge"].as_str().map(str::to_owned),
            must_enrol_totp: false,
        });
    }
    let token = raw["token"]
        .as_str()
        .ok_or_else(|| error("sso.invalidIdentity"))?;
    let email = raw["email"]
        .as_str()
        .ok_or_else(|| error("sso.invalidIdentity"))?;
    let generation = raw["ork_generation"].as_i64();
    let base = state.server_url()?;
    let me: Me = state.call_to(&base, Some(token), Method::GET, "/v1/me", Body::None).await?;
    if generation.is_some_and(|g| g < state.settings.lock().unwrap().seen_generation_for(&me.org_id) as i64) {
        return Err(error("err.staleOrgKey"));
    }
    state.session.store(token);
    // A different identity never inherits a previous user's decrypted key.
    *state.org_key.lock().unwrap() = None;
    state.session.forget_org_key();
    {
        let mut settings = state.settings.lock().unwrap();
        settings.bind_generation_org(&base, &me.org_id);
        settings.last_email = Some(email.to_owned());
        if let (Some(server), Some(public)) =
            (settings.server_url.clone(), raw["public_key"].as_str())
        {
            // Public enrollment identity, used by the existing explicit key
            // handoff. OIDC does not create or change this account's keypair.
            if crate::crypto::verify_code(public).is_ok() {
                settings.own_public_key = Some(crate::settings::OwnPublicKey {
                    server,
                    email: email.to_owned(),
                    key: public.to_owned(),
                });
            }
        }
        let _ = settings.save(&state.config_dir);
    }
    Ok(LoginOutcome {
        me: Some(me),
        challenge: None,
        must_enrol_totp: raw["must_enrol_totp"].as_bool().unwrap_or(false),
    })
}

#[tauri::command]
pub async fn unlock_workspace(state: State<'_, AppState>, password: String) -> Result<Me, ApiErr> {
    let raw: Value = state
        .call(Method::GET, "/v1/me/keys", Body::None, true)
        .await?;
    let email = raw["email"]
        .as_str()
        .ok_or_else(|| error("sso.invalidIdentity"))?
        .to_owned();
    // A bad local password must stay a visible unlock failure, not another
    // successful server login. Decrypted private material never crosses IPC.
    crate::crypto::own_public_key(
        &password,
        raw["kdf_salt"].as_str().unwrap_or_default(),
        raw["wrapped_private_key"].as_str().unwrap_or_default(),
    )
    .map_err(|_| error("sso.unlockFailed"))?;
    let material: LoginOk =
        serde_json::from_value(raw).map_err(|_| error("sso.invalidIdentity"))?;
    crate::commands::finish_login(&state, material, &email, &password).await
}

#[tauri::command]
pub async fn sso_configuration(
    state: State<'_, AppState>,
    provider: Option<Value>,
) -> Result<Value, ApiErr> {
    let (method, body) = provider
        .map(|value| (Method::PUT, Body::Json(value)))
        .unwrap_or((Method::GET, Body::None));
    state.call(method, "/v1/org/oidc", body, true).await
}

#[tauri::command]
pub async fn sso_bindings(
    state: State<'_, AppState>,
    action: String,
    value: Option<Value>,
) -> Result<Value, ApiErr> {
    let (method, path, body) = match action.as_str() {
        "list" => (Method::GET, "/v1/org/oidc/bindings".into(), Body::None),
        "bind" => (
            Method::POST,
            "/v1/org/oidc/bindings".into(),
            Body::Json(value.ok_or_else(|| error("sso.invalidSubject"))?),
        ),
        "unbind" => {
            let id = value
                .as_ref()
                .and_then(|v| v["id"].as_str())
                .and_then(|id| uuid::Uuid::parse_str(id).ok())
                .ok_or_else(|| error("sso.invalidSubject"))?;
            (
                Method::DELETE,
                format!("/v1/org/oidc/bindings/{id}"),
                Body::None,
            )
        }
        _ => return Err(error("sso.invalidConfiguration")),
    };
    state.call(method, &path, body, true).await
}
