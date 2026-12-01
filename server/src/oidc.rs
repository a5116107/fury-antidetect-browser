// SPDX-License-Identifier: AGPL-3.0-or-later
//! Standard OIDC is an identity proof, never membership or an organization key.
//! The browser receives no Fury credential; only the initiating desktop can
//! finish a bounded, single-use exchange. No pending secret is persisted.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use fury_shared::rbac::{OrgRole, Perm};
use openidconnect::core::{CoreClient, CoreProviderMetadata, CoreResponseType};
use openidconnect::{
    AuthenticationFlow, AuthorizationCode, ClientId, CsrfToken, IssuerUrl, Nonce,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::auth::Db;
use crate::error::{ApiError, ApiResult};
use crate::{security, AppState};

const TTL: Duration = Duration::from_secs(300);
const MAX_FLOWS: usize = 128;

#[derive(Clone, Deserialize, Serialize, sqlx::FromRow)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    pub org_id: Uuid,
    pub slug: String,
    pub label: String,
    pub issuer: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub enabled: bool,
    pub revision: Uuid,
}

#[derive(Clone)]
enum Progress {
    Pending,
    Checking,
    Ready {
        subject: String,
        expires_at: time::OffsetDateTime,
    },
    Failed(&'static str),
}

#[derive(Clone)]
struct Flow {
    provider: Provider,
    started: Instant,
    proof: Vec<u8>,
    nonce: String,
    verifier: String,
    machine_name: String,
    machine_id: Option<String>,
    progress: Progress,
}

pub struct Broker {
    flows: Mutex<HashMap<String, Flow>>,
    discovery_slots: tokio::sync::Semaphore,
}

impl Default for Broker {
    fn default() -> Self {
        Self {
            flows: Default::default(),
            discovery_slots: tokio::sync::Semaphore::new(8),
        }
    }
}

/// Bound into the existing opaque session and, when required, TOTP challenge.
#[derive(Clone)]
pub struct SessionSource {
    pub org_id: Uuid,
    pub binding_id: Uuid,
    pub expires_at: time::OffsetDateTime,
    pub revision: Uuid,
}

fn invalid() -> ApiError {
    ApiError::BadRequest("sso.invalidConfiguration".into())
}

fn https_url(raw: &str) -> ApiResult<reqwest::Url> {
    let url = reqwest::Url::parse(raw).map_err(|_| invalid())?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || raw.len() > 2048
    {
        return Err(invalid());
    }
    Ok(url)
}

impl Provider {
    fn validate(&self) -> ApiResult<()> {
        if self.slug.len() < 3
            || self.slug.len() > 64
            || !self
                .slug
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || self.slug.starts_with('-')
            || self.label.trim().is_empty()
            || self.label.chars().count() > 80
            || self.client_id.is_empty()
            || self.client_id.len() > 256
            || self.client_id.chars().any(char::is_control)
        {
            return Err(invalid());
        }
        https_url(&self.issuer)?;
        let redirect = https_url(&self.redirect_uri)?;
        if redirect.path() != "/v1/auth/oidc/callback" {
            return Err(invalid());
        }
        Ok(())
    }
}

const PROVIDER_FIELDS: &str =
    "org_id, slug, label, issuer, client_id, redirect_uri, enabled, revision";

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/v1/org/oidc", get(configuration).put(save_configuration))
        .route("/v1/org/oidc/bindings", get(bindings).post(bind_member))
        .route(
            "/v1/org/oidc/bindings/{id}",
            axum::routing::delete(unbind_member),
        )
        .route("/v1/auth/oidc/start", post(start))
        .route("/v1/auth/oidc/status", post(status))
        .route("/v1/auth/oidc/finish", post(finish))
        .route("/v1/auth/oidc/cancel", post(cancel))
        .route("/v1/auth/oidc/callback", get(callback))
}

fn owner(db: &Db) -> ApiResult<()> {
    if db.caller.role != OrgRole::Owner {
        return Err(ApiError::Denied(Perm::ManageAccess));
    }
    Ok(())
}

async fn configuration(mut db: Db) -> ApiResult<Json<Value>> {
    if !matches!(db.caller.role, OrgRole::Owner | OrgRole::Admin) {
        return Err(ApiError::Denied(Perm::ManageAccess));
    }
    let provider = sqlx::query_as::<_, Provider>(sqlx::AssertSqlSafe(format!(
        "SELECT {PROVIDER_FIELDS} FROM org_oidc WHERE org_id=$1"
    )))
    .bind(db.caller.org_id)
    .fetch_optional(db.as_mut())
    .await?;
    Ok(Json(json!({"provider":provider})))
}

async fn save_configuration(
    mut db: Db,
    headers: HeaderMap,
    Json(mut provider): Json<Provider>,
) -> ApiResult<Json<Value>> {
    owner(&db)?;
    let caller = db.caller;
    security::require_step_up(db.as_mut(), &caller, &headers).await?;
    if provider.org_id != caller.org_id {
        return Err(ApiError::NotFound);
    }
    provider.validate()?;
    if provider.enabled {
        metadata(&provider).await?;
    }
    let mut tx = db.begin().await?;
    // Serialize first creation and edits within this organization too.
    sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
        .bind(caller.org_id)
        .execute(&mut *tx)
        .await?;
    let current: Option<(Uuid, String)> =
        sqlx::query_as("SELECT revision,issuer FROM org_oidc WHERE org_id=$1")
            .bind(caller.org_id)
            .fetch_optional(&mut *tx)
            .await?;
    if current
        .as_ref()
        .is_some_and(|(r, _)| *r != provider.revision)
    {
        return Err(ApiError::Conflict("sso.configurationChanged".into()));
    }
    if current
        .as_ref()
        .is_some_and(|(_, issuer)| issuer != &provider.issuer)
    {
        let (count,): (i64,) = sqlx::query_as("SELECT count(*) FROM oidc_bindings WHERE org_id=$1")
            .bind(caller.org_id)
            .fetch_one(&mut *tx)
            .await?;
        if count > 0 {
            return Err(ApiError::Conflict(
                "sso.removeBindingsBeforeIssuerChange".into(),
            ));
        }
    }
    let occupied: Option<(Uuid,)> =
        sqlx::query_as("SELECT org_id FROM org_oidc WHERE slug=$1 AND org_id<>$2")
            .bind(&provider.slug)
            .bind(caller.org_id)
            .fetch_optional(&mut *tx)
            .await?;
    if occupied.is_some() {
        return Err(ApiError::Conflict("sso.workspaceCodeTaken".into()));
    }
    provider.revision = Uuid::now_v7();
    sqlx::query("INSERT INTO org_oidc(org_id,slug,label,issuer,client_id,redirect_uri,enabled,revision) VALUES($1,$2,$3,$4,$5,$6,$7,$8) \
        ON CONFLICT(org_id) DO UPDATE SET slug=$2,label=$3,issuer=$4,client_id=$5,redirect_uri=$6,enabled=$7,revision=$8,updated_at=now()")
        .bind(provider.org_id).bind(&provider.slug).bind(&provider.label).bind(&provider.issuer).bind(&provider.client_id)
        .bind(&provider.redirect_uri).bind(provider.enabled).bind(provider.revision).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM sessions WHERE oidc_binding_id IN (SELECT id FROM oidc_bindings WHERE org_id=$1)")
        .bind(caller.org_id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM login_challenges WHERE oidc_binding_id IN (SELECT id FROM oidc_bindings WHERE org_id=$1)")
        .bind(caller.org_id).execute(&mut *tx).await?;
    crate::api::audit(
        &mut tx,
        &caller,
        "org.oidc_changed",
        None,
        json!({"enabled":provider.enabled}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"provider":provider})))
}

async fn bindings(mut db: Db) -> ApiResult<Json<Value>> {
    if !matches!(db.caller.role, OrgRole::Owner | OrgRole::Admin) {
        return Err(ApiError::Denied(Perm::ManageAccess));
    }
    let rows:Vec<(Uuid,Uuid,String,String)> = sqlx::query_as("SELECT b.id,b.user_id,u.email,b.subject FROM oidc_bindings b JOIN users u ON u.id=b.user_id WHERE b.org_id=$1 ORDER BY u.email")
        .bind(db.caller.org_id).fetch_all(db.as_mut()).await?;
    Ok(Json(
        json!({"bindings":rows.into_iter().map(|(id,user_id,email,subject)|json!({"id":id,"user_id":user_id,"email":email,"subject":subject})).collect::<Vec<_>>()}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingRequest {
    user_id: Uuid,
    subject: String,
}

async fn bind_member(
    mut db: Db,
    headers: HeaderMap,
    Json(req): Json<BindingRequest>,
) -> ApiResult<Json<Value>> {
    owner(&db)?;
    let caller = db.caller;
    security::require_step_up(db.as_mut(), &caller, &headers).await?;
    if req.subject.is_empty()
        || req.subject.len() > 255
        || req.subject.chars().any(char::is_control)
    {
        return Err(ApiError::BadRequest("sso.invalidSubject".into()));
    }
    let mut tx = db.begin().await?;
    let issuer: Option<(String,)> =
        sqlx::query_as("SELECT issuer FROM org_oidc WHERE org_id=$1 FOR UPDATE")
            .bind(caller.org_id)
            .fetch_optional(&mut *tx)
            .await?;
    let issuer = issuer.ok_or(ApiError::NotFound)?.0;
    let member: Option<(Uuid,)> =
        sqlx::query_as("SELECT user_id FROM org_members WHERE org_id=$1 AND user_id=$2")
            .bind(caller.org_id)
            .bind(req.user_id)
            .fetch_optional(&mut *tx)
            .await?;
    if member.is_none() {
        return Err(ApiError::NotFound);
    }
    let id = Uuid::now_v7();
    let inserted=sqlx::query("INSERT INTO oidc_bindings(id,org_id,user_id,issuer,subject) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING")
        .bind(id).bind(caller.org_id).bind(req.user_id).bind(issuer).bind(&req.subject).execute(&mut *tx).await?;
    if inserted.rows_affected() != 1 {
        return Err(ApiError::Conflict("sso.bindingExists".into()));
    }
    crate::api::audit(
        &mut tx,
        &caller,
        "org.oidc_bound",
        Some(req.user_id),
        json!({"binding_id":id}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id})))
}

async fn unbind_member(
    mut db: Db,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    owner(&db)?;
    let caller = db.caller;
    security::require_step_up(db.as_mut(), &caller, &headers).await?;
    let result = sqlx::query("DELETE FROM oidc_bindings WHERE org_id=$1 AND id=$2")
        .bind(caller.org_id)
        .bind(id)
        .execute(db.as_mut())
        .await?;
    if result.rows_affected() != 1 {
        return Err(ApiError::NotFound);
    }
    crate::api::audit(
        db.as_mut(),
        &caller,
        "org.oidc_unbound",
        None,
        json!({"binding_id":id}),
    )
    .await?;
    Ok(Json(json!({"ok":true})))
}

struct ProviderHttp {
    client: reqwest::Client,
    origin: openidconnect::url::Origin,
}

impl ProviderHttp {
    fn new(provider: &Provider) -> ApiResult<Self> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| ApiError::Refused("sso.providerUnavailable"))?;
        Ok(Self {
            client,
            origin: https_url(&provider.issuer)?.origin(),
        })
    }
}

impl<'c> openidconnect::AsyncHttpClient<'c> for ProviderHttp {
    type Error = std::io::Error;
    type Future = std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<openidconnect::HttpResponse, Self::Error>>
                + Send
                + 'c,
        >,
    >;
    fn call(&'c self, request: openidconnect::HttpRequest) -> Self::Future {
        Box::pin(async move {
            // Discovery fetches JWKS itself: constrain every outbound request
            // before sending it, including a malicious discovery jwks_uri.
            let url =
                reqwest::Url::parse(&request.uri().to_string()).map_err(std::io::Error::other)?;
            if url.origin() != self.origin
                || url.scheme() != "https"
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(std::io::Error::other(
                    "OIDC endpoint outside configured issuer",
                ));
            }
            let mut response = self
                .client
                .execute(request.try_into().map_err(std::io::Error::other)?)
                .await
                .map_err(std::io::Error::other)?;
            let mut result = openidconnect::http::Response::builder().status(response.status());
            for (name, value) in response.headers() {
                result = result.header(name, value);
            }
            const MAX_REPLY: usize = 1024 * 1024;
            if response
                .content_length()
                .is_some_and(|n| n > MAX_REPLY as u64)
            {
                return Err(std::io::Error::other("OIDC reply too large"));
            }
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(std::io::Error::other)? {
                if body.len() + chunk.len() > MAX_REPLY {
                    return Err(std::io::Error::other("OIDC reply too large"));
                }
                body.extend_from_slice(&chunk);
            }
            result.body(body).map_err(std::io::Error::other)
        })
    }
}

async fn metadata(provider: &Provider) -> ApiResult<CoreProviderMetadata> {
    let issuer = IssuerUrl::new(provider.issuer.clone()).map_err(|_| invalid())?;
    let http = ProviderHttp::new(provider)?;
    let result = CoreProviderMetadata::discover_async(issuer, &http)
        .await
        .map_err(|_| ApiError::Refused("sso.providerUnavailable"))?;
    let origin = https_url(&provider.issuer)?.origin();
    for raw in [
        Some(result.authorization_endpoint().url()),
        result.token_endpoint().map(|u| u.url()),
        Some(result.jwks_uri().url()),
    ]
    .into_iter()
    .flatten()
    {
        if raw.origin() != origin
            || raw.scheme() != "https"
            || !raw.username().is_empty()
            || raw.password().is_some()
        {
            return Err(invalid());
        }
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartRequest {
    workspace: String,
    proof_challenge: String,
    #[serde(default)]
    machine_name: String,
    machine_id: Option<String>,
}

async fn start(
    State(state): State<Arc<AppState>>,
    Json(req): Json<StartRequest>,
) -> ApiResult<Json<Value>> {
    if req.workspace.len() > 64
        || req.proof_challenge.len() != 64
        || !req.proof_challenge.bytes().all(|c| c.is_ascii_hexdigit())
        || req.machine_name.len() > 200
        || req.machine_id.as_ref().is_some_and(|id| id.len() > 128)
    {
        return Err(invalid());
    }
    let provider = sqlx::query_as::<_, Provider>(sqlx::AssertSqlSafe(format!(
        "SELECT {PROVIDER_FIELDS} FROM org_oidc WHERE slug=$1 AND enabled"
    )))
    .bind(&req.workspace)
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::Refused("sso.notAvailable"))?;
    provider.validate()?;
    let _slot = state
        .oidc
        .discovery_slots
        .try_acquire()
        .map_err(|_| ApiError::Refused("sso.busy"))?;
    let metadata = metadata(&provider).await?;
    let client = CoreClient::from_provider_metadata(
        metadata,
        ClientId::new(provider.client_id.clone()),
        None,
    )
    .set_redirect_uri(RedirectUrl::new(provider.redirect_uri.clone()).map_err(|_| invalid())?);
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, csrf, nonce) = client
        .authorize_url(
            AuthenticationFlow::<CoreResponseType>::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .set_pkce_challenge(challenge)
        .url();
    let key = crate::auth::hash_token(csrf.secret());
    let key = hex(&key);
    let mut flows = state.oidc.flows.lock().unwrap_or_else(|e| e.into_inner());
    flows.retain(|_, f| f.started.elapsed() < TTL);
    if flows.len() >= MAX_FLOWS
        || flows
            .values()
            .filter(|f| f.provider.org_id == provider.org_id)
            .count()
            >= 32
    {
        return Err(ApiError::Refused("sso.busy"));
    }
    let proof = (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(&req.proof_challenge[i..i + 2], 16).unwrap())
        .collect();
    flows.insert(
        key.clone(),
        Flow {
            provider,
            started: Instant::now(),
            proof,
            nonce: nonce.secret().clone(),
            verifier: verifier.secret().clone(),
            machine_name: req.machine_name,
            machine_id: req.machine_id,
            progress: Progress::Pending,
        },
    );
    Ok(Json(
        json!({"id":key,"authorize_url":url.as_str(),"expires_in":TTL.as_secs()}),
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn proof_matches(flow: &Flow, secret: &str) -> bool {
    let actual = Sha256::digest(secret.as_bytes());
    secret.len() == 64
        && flow.proof.len() == actual.len()
        && flow
            .proof
            .iter()
            .zip(actual.iter())
            .fold(0u8, |v, (a, b)| v | (a ^ b))
            == 0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FlowRequest {
    id: String,
    proof: String,
}

fn read_flow(broker: &Broker, req: &FlowRequest, consume: bool) -> ApiResult<Flow> {
    let mut flows = broker.flows.lock().unwrap_or_else(|e| e.into_inner());
    flows.retain(|_, flow| flow.started.elapsed() < TTL);
    let flow = flows
        .get(&req.id)
        .filter(|f| proof_matches(f, &req.proof))
        .ok_or(ApiError::Unauthenticated)?
        .clone();
    if consume {
        flows.remove(&req.id);
    }
    Ok(flow)
}

async fn status(
    State(state): State<Arc<AppState>>,
    Json(req): Json<FlowRequest>,
) -> ApiResult<Json<Value>> {
    let flow = read_flow(&state.oidc, &req, false)?;
    Ok(Json(match flow.progress {
        Progress::Pending | Progress::Checking => json!({"state":"pending"}),
        Progress::Ready { .. } => json!({"state":"ready"}),
        Progress::Failed(code) => json!({"state":"failed","code":code}),
    }))
}

async fn cancel(
    State(state): State<Arc<AppState>>,
    Json(req): Json<FlowRequest>,
) -> ApiResult<Json<Value>> {
    read_flow(&state.oidc, &req, true)?;
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
struct Callback {
    state: String,
    code: Option<String>,
    error: Option<String>,
    iss: Option<String>,
}

async fn callback(State(state): State<Arc<AppState>>, Query(req): Query<Callback>) -> Response {
    let key = hex(&crate::auth::hash_token(&req.state));
    let flow = {
        let mut flows = state.oidc.flows.lock().unwrap_or_else(|e| e.into_inner());
        match flows.get_mut(&key) {
            Some(flow)
                if flow.started.elapsed() < TTL && matches!(flow.progress, Progress::Pending) =>
            {
                flow.progress = Progress::Checking;
                Some(flow.clone())
            }
            _ => None,
        }
    };
    let Some(flow) = flow else {
        return callback_page(false);
    };
    let _slot = match state.oidc.discovery_slots.try_acquire() {
        Ok(slot) => slot,
        Err(_) => {
            if let Some(flow) = state
                .oidc
                .flows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&key)
            {
                flow.progress = Progress::Failed("sso.busy");
            }
            return callback_page(false);
        }
    };
    let outcome = verify_callback(&flow, &req).await;
    let success = outcome.is_ok();
    let mut flows = state.oidc.flows.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(flow) = flows.get_mut(&key) {
        flow.progress = match outcome {
            Ok(progress) => progress,
            Err(code) => Progress::Failed(code),
        };
    }
    callback_page(success)
}

fn callback_page(ok: bool) -> Response {
    let message = if ok {
        "身份验证已完成。请返回 Fury，继续解锁工作区。"
    } else {
        "此次登录未完成或已过期。请返回 Fury 检查后重新登录。"
    };
    let mut response=Html(format!("<!doctype html><html lang=\"zh\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>Fury 登录</title><main><h1>Fury</h1><p>{message}</p></main></html>")).into_response();
    response
        .headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    response
        .headers_mut()
        .insert("referrer-policy", "no-referrer".parse().unwrap());
    response.headers_mut().insert(
        "content-security-policy",
        "default-src 'none'; frame-ancestors 'none'; base-uri 'none'"
            .parse()
            .unwrap(),
    );
    response
}

async fn verify_callback(flow: &Flow, req: &Callback) -> Result<Progress, &'static str> {
    if req.error.is_some() {
        return Err("sso.cancelled");
    }
    if req
        .iss
        .as_ref()
        .is_some_and(|iss| iss != &flow.provider.issuer)
    {
        return Err("sso.invalidIdentity");
    }
    let code = req
        .code
        .as_ref()
        .filter(|code| !code.is_empty() && code.len() <= 8192)
        .ok_or("sso.invalidIdentity")?;
    let metadata = metadata(&flow.provider)
        .await
        .map_err(|_| "sso.providerUnavailable")?;
    let client = CoreClient::from_provider_metadata(
        metadata,
        ClientId::new(flow.provider.client_id.clone()),
        None,
    )
    .set_redirect_uri(
        RedirectUrl::new(flow.provider.redirect_uri.clone()).map_err(|_| "sso.invalidIdentity")?,
    );
    let http = ProviderHttp::new(&flow.provider).map_err(|_| "sso.providerUnavailable")?;
    let tokens = client
        .exchange_code(AuthorizationCode::new(code.clone()))
        .map_err(|_| "sso.invalidIdentity")?
        .set_pkce_verifier(PkceCodeVerifier::new(flow.verifier.clone()))
        .request_async(&http)
        .await
        .map_err(|_| "sso.invalidIdentity")?;
    let token = tokens
        .extra_fields()
        .id_token()
        .ok_or("sso.invalidIdentity")?;
    let verifier = client.id_token_verifier();
    let claims = token
        .claims(&verifier, &Nonce::new(flow.nonce.clone()))
        .map_err(|_| "sso.invalidIdentity")?;
    let expires_at = time::OffsetDateTime::from_unix_timestamp(claims.expiration().timestamp())
        .map_err(|_| "sso.invalidIdentity")?;
    if expires_at <= time::OffsetDateTime::now_utc() {
        return Err("sso.invalidIdentity");
    }
    let subject = claims.subject().as_str().to_owned();
    if subject.is_empty() || subject.len() > 255 {
        return Err("sso.invalidIdentity");
    }
    Ok(Progress::Ready {
        subject,
        expires_at,
    })
}

async fn finish(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<FlowRequest>,
) -> ApiResult<Json<Value>> {
    let flow = read_flow(&state.oidc, &req, false)?;
    if !matches!(flow.progress, Progress::Ready { .. }) {
        return Err(ApiError::Conflict("sso.notReady".into()));
    }
    let flow = read_flow(&state.oidc, &req, true)?;
    let Progress::Ready {
        subject,
        expires_at,
    } = flow.progress
    else {
        return Err(ApiError::Unauthenticated);
    };
    if expires_at <= time::OffsetDateTime::now_utc() {
        return Err(ApiError::Unauthenticated);
    }
    // Recheck admission and configuration after browser login, never trust email.
    let row:Option<(Uuid,Uuid,String,String,bool)> = sqlx::query_as("SELECT b.id,u.id,u.email,m.role::text,u.totp_enabled_at IS NOT NULL \
        FROM oidc_bindings b JOIN users u ON u.id=b.user_id JOIN org_members m ON m.org_id=b.org_id AND m.user_id=b.user_id \
        JOIN org_oidc p ON p.org_id=b.org_id JOIN organizations o ON o.id=b.org_id \
        WHERE b.org_id=$1 AND b.issuer=$2 AND b.subject=$3 AND p.revision=$4 AND p.enabled AND u.disabled_at IS NULL AND o.deleted_at IS NULL")
        .bind(flow.provider.org_id).bind(&flow.provider.issuer).bind(subject).bind(flow.provider.revision).fetch_optional(&state.db).await?;
    let (binding_id, user_id, email, role, enrolled) =
        row.ok_or(ApiError::Refused("sso.notAdmitted"))?;
    let role = crate::auth::parse_role(&role).ok_or(ApiError::Unauthenticated)?;
    let mut conn = state.db.acquire().await?;
    let policy = security::policy_of(&mut conn, flow.provider.org_id).await?;
    drop(conn);
    let ip = security::client_ip(&headers);
    let ua = security::user_agent(&headers);
    if !policy.admits(ip, role) {
        return Err(ApiError::Refused("ip_not_allowed"));
    }
    let source = SessionSource {
        org_id: flow.provider.org_id,
        binding_id,
        expires_at,
        revision: flow.provider.revision,
    };
    let known = security::known_device(&state.db, user_id, flow.machine_id.as_deref()).await;
    if security::second_factor_required(&policy, enrolled, known) {
        let challenge = security::open_challenge(
            &state.db,
            user_id,
            ip,
            &flow.machine_name,
            flow.machine_id.as_deref(),
            ua.as_deref(),
        )
        .await?;
        sqlx::query("UPDATE login_challenges SET org_id=$2,oidc_binding_id=$3,oidc_expires_at=$4,oidc_revision=$5 WHERE id=$1")
            .bind(challenge).bind(source.org_id).bind(source.binding_id).bind(source.expires_at).bind(source.revision).execute(&state.db).await?;
        return Ok(Json(
            json!({"second_factor":"totp","challenge":challenge,"email":email}),
        ));
    }
    let mut body = crate::api::issue_session(
        &state,
        user_id,
        &flow.machine_name,
        flow.machine_id.as_deref(),
        ip,
        ua.as_deref(),
        Some(source),
    )
    .await?;
    body["email"] = json!(email);
    if policy.second_factor != "off" && !enrolled {
        body["must_enrol_totp"] = json!(true);
    }
    security::record_login(
        &state.db,
        security::Attempt {
            org: Some(flow.provider.org_id),
            user: Some(user_id),
            email: &email,
            outcome: "ok",
            ip,
            machine_name: &flow.machine_name,
            machine_id: flow.machine_id.as_deref(),
            user_agent: ua.as_deref(),
        },
    )
    .await;
    Ok(Json(body))
}

#[cfg(test)]
#[path = "oidc_tests.rs"]
mod tests;
