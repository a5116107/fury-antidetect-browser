// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Account recovery and owner hand-over, through the router, against a real
//! PostgreSQL (recovery.rs, docs/25).
//!
//! Through the router because what matters is what a client can do with the
//! HTTP surface, not whether a function returns the right value when called
//! correctly. Same database and the same lock as rls_tests, same skip rule:
//!
//! ```bash
//! DATABASE_URL=postgres://app@127.0.0.1:55432/apptest cargo test -p fury-server recovery
//! ```
//!
//! No Argon2 on the client side here: the server never sees the code, only the
//! "auth" half, so the tests send random 32-byte values in its place. The
//! private key is a real X25519 key, because the challenge is opened with it.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use crate::rls_tests::{fixture, DB_LOCK, ORG_A, USER_A};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
const ADMIN: &str = "cccccccc-0000-0000-0000-000000000003";
const MEMBER: &str = "dddddddd-0000-0000-0000-000000000004";
const PASSWORD: &str = "the old password";

struct World {
    app: axum::Router,
    pool: sqlx::PgPool,
    owner_secret: [u8; 32],
}

async fn world() -> Option<World> {
    let mut c = fixture().await?;
    let owner = fury_shared::keys::new_keypair();
    let hash = crate::auth::hash_password(PASSWORD).unwrap();
    // The seeded owner of A gets a real password and a real public key; an
    // admin who holds the organisation key and a member join them.
    sqlx::query("UPDATE users SET password_hash = $2, public_key = $3, wrapped_private_key = $4, kdf_salt = $5 WHERE id = $1::uuid")
        .bind(USER_A)
        .bind(&hash)
        .bind(owner.public.to_vec())
        .bind(vec![7u8; 72])
        .bind(vec![1u8; 16])
        .execute(&mut c)
        .await
        .unwrap();
    for (id, email, role, ork) in [(ADMIN, "admin@example.com", "admin", Some(vec![1u8])), (MEMBER, "m@example.com", "member", Some(vec![1u8]))] {
        sqlx::query("INSERT INTO users (id, email, password_hash, public_key, wrapped_private_key, kdf_salt) VALUES ($1::uuid, $2, $3, '\\x00', '\\x00', '\\x00')")
            .bind(id).bind(email).bind(&hash).execute(&mut c).await.unwrap();
        sqlx::query("INSERT INTO org_members (org_id, user_id, role, wrapped_ork, ork_generation) VALUES ($1::uuid, $2::uuid, $3::org_role, $4, 1)")
            .bind(ORG_A).bind(id).bind(role).bind(ork).execute(&mut c).await.unwrap();
    }
    let pool = crate::connect().await.unwrap();
    let state = Arc::new(crate::AppState { db: pool.clone(), oidc: Default::default(), open_signup: false, limits: Default::default(), mailer: None });
    let app = axum::Router::new().merge(crate::api::routes()).with_state(state);
    Some(World { app, pool, owner_secret: owner.secret })
}

async fn call(w: &World, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    call_with_method(w, if body.is_some() { "POST" } else { "GET" }, path, token, body).await
}

async fn call_with_method(w: &World, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().uri(path).method(method);
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let req = match body {
        Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = w.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn login(w: &World, email: &str, password: &str) -> Option<String> {
    let (s, v) = call(w, "/v1/auth/login", None, Some(json!({ "email": email, "password": password, "machine_name": "test" }))).await;
    (s == StatusCode::OK).then(|| v["token"].as_str().unwrap().to_string())
}

fn material() -> (Value, String) {
    let auth = B64.encode(fury_shared::keys::new_org_key());
    (json!({ "salt": B64.encode([3u8; 16]), "wrapped_key": B64.encode([5u8; 72]), "auth": auth.clone() }), auth)
}

fn reason(v: &Value) -> &str {
    v["reason"].as_str().unwrap_or("")
}

#[tokio::test]
async fn authorized_query_rows_preserve_nonempty_wire_results() {
    let _guard = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let owner = login(&w, "a@example.com", PASSWORD).await.unwrap();
    let member = login(&w, "m@example.com", PASSWORD).await.unwrap();
    let (status, keys) = call(&w, "/v1/me/keys", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(keys["org_id"], ORG_A);
    assert_eq!(keys["role"], "owner");
    assert_eq!(keys["ork_generation"], 1);
    let (status, project) = call(&w, "/v1/projects", Some(&owner), Some(json!({
        "name": "Row contract project", "description": "Distinct project description", "color": "blue"
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let project = project["id"].as_str().unwrap();
    let (status, proxy) = call(&w, "/v1/proxies", Some(&owner), Some(json!({
        "name": "Row contract proxy", "kind": "http", "host": "gateway.example.test", "port": 8123,
        "credentials_enc": "11".repeat(60), "wrapped_dek": "22".repeat(60)
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let proxy = proxy["id"].as_str().unwrap();
    let path = format!("/v1/projects/{project}/profiles");
    let (status, profile) = call(&w, &path, Some(&owner), Some(json!({
        "name": "Row contract profile", "persona_id": "win11-rtx4060-1920x1080",
        "fp_seed": "0123456789abcdef", "proxy_id": proxy, "timezone": "Etc/UTC", "languages": ["en"]
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let profile = profile["id"].as_str().unwrap();
    let credentials = format!("/v1/profiles/{profile}/credentials");
    let (status, credential) = call(&w, &credentials, Some(&owner), Some(json!({
        "label": "Distinct credential", "site": "https://site.example.test",
        "payload_enc": "PAYLOAD".repeat(8), "wrapped_dek": "WRAPPED".repeat(8)
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, rows) = call(&w, &credentials, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    let revision = rows[0]["revision"].as_str().unwrap().parse::<uuid::Uuid>().unwrap();
    assert_eq!(rows, json!([{
        "id": credential["id"], "label": "Distinct credential", "site": "https://site.example.test",
        "payload_enc": "PAYLOAD".repeat(8), "wrapped_dek": "WRAPPED".repeat(8),
        "revision": revision, "autofill_only": false
    }]));
    let grants = format!("/v1/projects/{project}/grants");
    let (status, _) = call(&w, &grants, Some(&owner), Some(json!({
        "user_id": MEMBER, "permissions": ["view"], "expires_at": null
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, rows) = call(&w, &grants, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows["granted"][0]["user_id"], MEMBER);
    assert_eq!(rows["granted"][0]["permissions"], json!(["view"]));
    assert!(rows["granted"][0]["expires_at"].is_null());
    let (status, rows) = call(&w, &path, Some(&member), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows[0]["id"], profile);
    assert_eq!(rows[0]["project_name"], "Row contract project");
    assert_ne!(rows[0]["proxy"]["display"], "gateway.example.test:8123");
    let (status, rows) = call(&w, "/v1/projects", Some(&member), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows[0]["description"], "Distinct project description");
    assert_eq!(rows[0]["profile_count"], 1);
    for (route, key) in [("/v1/org/members", "members"), ("/v1/sessions", ""), ("/v1/audit/logins", "")] {
        let (status, rows) = call(&w, route, Some(&owner), None).await;
        assert_eq!(status, StatusCode::OK, "{route}: {rows}");
        let rows = if key.is_empty() { &rows } else { &rows[key] };
        assert!(!rows.as_array().unwrap().is_empty(), "{route} decodes actual rows");
    }
    let (status, sealed) = call(&w, &format!("/v1/proxies/{proxy}/credentials"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sealed["credentials_enc"], "11".repeat(60));
    assert_eq!(sealed["wrapped_dek"], "22".repeat(60));
    let share_key = B64.encode([3u8; 48]);
    let (status, _) = call(&w, &format!("/v1/profiles/{profile}/shares"), Some(&owner), Some(json!({
        "user_id": MEMBER, "permissions": ["view"], "wrapped_key": share_key,
        "wrapped_proxy_key": B64.encode([4u8; 48]), "expires_at": null
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, rows) = call(&w, "/v1/profiles/shared-with-me", Some(&member), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows[0]["shared_by"], "a@example.com");
    assert_eq!(rows[0]["wrapped_key"], share_key);
    assert_eq!(rows[0]["proxy_display"], "gateway.example.test:8123");
    let response = w.app.clone().oneshot(Request::delete(format!("/v1/profiles/{profile}"))
        .header("authorization", format!("Bearer {owner}")).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let (status, rows) = call(&w, "/v1/profiles/trash", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows[0]["name"], "Row contract profile");
    assert_eq!(rows[0]["project_name"], "Row contract project");
    assert!(rows[0]["last_opened_at"].as_str().unwrap().ends_with('Z'));
    w.pool.close().await;
}

struct AutofillFixture {
    owner: String,
    member: String,
    project: String,
    profile: String,
    proxy: String,
    credential: String,
    revision: Value,
    sealed: Value,
}

impl AutofillFixture {
    fn credentials(&self) -> String { format!("/v1/profiles/{}/credentials", self.profile) }
    fn autofill(&self) -> String { format!("{}/{}/autofill", self.credentials(), self.credential) }
    fn issue(&self, lock: &str) -> Value {
        json!({"action":"issue", "lock_token":lock, "expected_revision":self.revision})
    }
}

async fn autofill_fixture(w: &World) -> AutofillFixture {
    let owner = login(w, "a@example.com", PASSWORD).await.unwrap();
    let member = login(w, "m@example.com", PASSWORD).await.unwrap();
    let (status, project) = call(w, "/v1/projects", Some(&owner), Some(json!({"name":"Autofill contract"}))).await;
    assert_eq!(status, StatusCode::OK);
    let project = project["id"].as_str().unwrap().to_string();
    let (status, proxy) = call(w, "/v1/proxies", Some(&owner), Some(json!({
        "name":"Autofill proxy", "kind":"http", "host":"gateway.example.test", "port":8123,
        "credentials_enc":"11".repeat(60), "wrapped_dek":"22".repeat(60)
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let proxy = proxy["id"].as_str().unwrap().to_string();
    let (status, profile) = call(w, &format!("/v1/projects/{project}/profiles"), Some(&owner), Some(json!({
        "name":"Autofill profile", "persona_id":"win11-rtx4060-1920x1080",
        "fp_seed":"0123456789abcdef", "proxy_id":proxy, "timezone":"Etc/UTC", "languages":["en"]
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let profile = profile["id"].as_str().unwrap().to_string();
    let (status, _) = call(w, &format!("/v1/projects/{project}/grants"), Some(&owner), Some(json!({
        "user_id":MEMBER, "permissions":["view","launch"], "expires_at":null
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let sealed = json!({"label":"Autofill account", "site":"https://site.example.test",
        "payload_enc":"a1".repeat(64), "wrapped_dek":"b2".repeat(64)});
    let credentials = format!("/v1/profiles/{profile}/credentials");
    let (status, credential) = call(w, &credentials, Some(&owner), Some(sealed.clone())).await;
    assert_eq!(status, StatusCode::OK);
    let credential = credential["id"].as_str().unwrap().to_string();
    let (status, rows) = call(w, &credentials, Some(&member), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows, json!([{"id":credential, "label":sealed["label"], "site":sealed["site"],
        "revision":rows[0]["revision"], "autofill_only":true}]));
    rows[0]["revision"].as_str().unwrap().parse::<uuid::Uuid>().unwrap();
    AutofillFixture { owner, member, project, profile, proxy, credential, revision:rows[0]["revision"].clone(), sealed }
}

async fn autofill_lock(w: &World, profile: &str, session: &str, force: bool) -> String {
    let (status, lease) = call(w, &format!("/v1/profiles/{profile}/lock"), Some(session), Some(json!({
        "machine_id":"autofill-fixture", "machine_name":"fixture", "force":force,
        "data_epoch_supported":true
    }))).await;
    assert_eq!(status, StatusCode::OK);
    lease["lock_token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn credential_autofill_lease_wire_and_revocation() {
    let _guard = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let f = autofill_fixture(&w).await;
    let path = f.autofill();
    let (status, _) = call(&w, &path, Some(&f.member), Some(f.issue(&"ff".repeat(32)))).await;
    assert_eq!(status, StatusCode::CONFLICT, "a missing lease is a client conflict, not database 500");
    let lock = autofill_lock(&w, &f.profile, &f.member, false).await;
    assert_eq!(call(&w, &path, Some(&f.member), Some(f.issue(&"ff".repeat(32)))).await.0, StatusCode::CONFLICT);
    let (status, issued) = call(&w, &path, Some(&f.member), Some(f.issue(&lock))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(issued["expires_in_ms"], 30_000);
    assert!(issued.get("payload_enc").is_none());
    let consume = json!({"action":"consume", "lock_token":lock, "token":issued["token"]});
    let (status, consumed) = call(&w, &path, Some(&f.member), Some(consume.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(consumed, json!({"payload_enc":f.sealed["payload_enc"], "wrapped_dek":f.sealed["wrapped_dek"],
        "site":f.sealed["site"], "revision":f.revision}));
    assert_eq!(call(&w, &path, Some(&f.member), Some(consume)).await.0, StatusCode::CONFLICT);
    let (status, issued) = call(&w, &path, Some(&f.member), Some(f.issue(&lock))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(call(&w, &format!("/v1/profiles/{}/unlock", f.profile), Some(&f.member), Some(json!({"lock_token":lock}))).await.0, StatusCode::OK);
    let revoke = json!({"action":"revoke", "token":issued["token"]});
    for _ in 0..2 {
        assert_eq!(call(&w, &path, Some(&f.member), Some(revoke.clone())).await, (StatusCode::OK, json!({"revoked":true})));
    }
    let audit = call(&w, "/v1/audit", Some(&f.owner), None).await.1;
    let text = audit.to_string();
    for secret in [lock.as_str(), issued["token"].as_str().unwrap(), f.sealed["payload_enc"].as_str().unwrap(), f.sealed["wrapped_dek"].as_str().unwrap()] {
        assert!(!text.contains(secret), "audit contains no capability or sealed payload");
    }
    assert!(text.contains("credential.autofill.consume"));
    assert!(text.contains("credential.autofill.revoke"));
    for body in [json!({"action":"issue", "lock_token":lock, "expected_revision":f.revision, "field":"totp"}),
        json!({"action":"revoke", "token":"not a token"}), json!({"action":"use"})] {
        assert!(call(&w, &path, Some(&f.member), Some(body)).await.0.is_client_error());
    }
    for malformed in ["f".repeat(63), "f".repeat(65), "x".repeat(64), "é".repeat(32)] {
        assert_eq!(call(&w, &path, Some(&f.member), Some(f.issue(&malformed))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(call(&w, &path, Some(&f.member), Some(json!({"action":"consume", "lock_token":lock, "token":malformed}))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(call(&w, &path, Some(&f.member), Some(json!({"action":"revoke", "token":malformed}))).await.0, StatusCode::BAD_REQUEST);
    }
    w.pool.close().await;
}

#[tokio::test]
async fn credential_autofill_versions_expiry_and_scope() {
    let _guard = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let mut f = autofill_fixture(&w).await;
    let path = f.autofill();
    let lock = autofill_lock(&w, &f.profile, &f.member, false).await;
    let (status, issued) = call(&w, &path, Some(&f.member), Some(f.issue(&lock))).await;
    assert_eq!(status, StatusCode::OK);
    let consume = json!({"action":"consume", "lock_token":lock, "token":issued["token"]});
    let (status, other) = call(&w, &f.credentials(), Some(&f.owner), Some(f.sealed.clone())).await;
    assert_eq!(status, StatusCode::OK);
    let other_path = format!("{}/{}/autofill", f.credentials(), other["id"].as_str().unwrap());
    assert_eq!(call(&w, &other_path, Some(&f.member), Some(consume.clone())).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&w, &path, Some(&f.owner), Some(consume.clone())).await.0, StatusCode::CONFLICT);
    let (status, profile) = call(&w, &format!("/v1/projects/{}/profiles",f.project), Some(&f.owner), Some(json!({
        "name":"Other profile", "persona_id":"win11-rtx4060-1920x1080", "fp_seed":"0123456789abcdef", "proxy_id":f.proxy,
        "timezone":"Etc/UTC", "languages":["en"]
    }))).await;
    assert_eq!(status, StatusCode::OK);
    let other_profile = profile["id"].as_str().unwrap();
    let other_lock = autofill_lock(&w, other_profile, &f.member, false).await;
    let (status, other_credential) = call(&w, &format!("/v1/profiles/{other_profile}/credentials"), Some(&f.owner), Some(f.sealed.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(call(&w, &format!("/v1/profiles/{other_profile}/credentials/{}/autofill",other_credential["id"].as_str().unwrap()),
        Some(&f.member), Some(json!({"action":"consume", "lock_token":other_lock, "token":issued["token"]}))).await.0, StatusCode::CONFLICT);
    let other_session = login(&w, "m@example.com", PASSWORD).await.unwrap();
    assert_eq!(call(&w, &path, Some(&other_session), Some(consume.clone())).await.0, StatusCode::CONFLICT, "a second session does not inherit the grant");
    let mut tx = w.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE users SET password_hash=$1 WHERE id='bbbbbbbb-0000-0000-0000-000000000002'")
        .bind(crate::auth::hash_password(PASSWORD).unwrap()).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let outsider = login(&w, "b@example.com", PASSWORD).await.unwrap();
    assert_eq!(call(&w, &path, Some(&outsider), Some(consume.clone())).await.0, StatusCode::NOT_FOUND);
    let edit_path = format!("{}/{}", f.credentials(), f.credential);
    assert_eq!(call_with_method(&w, "PATCH", &edit_path, Some(&f.owner), Some(f.sealed.clone())).await.0, StatusCode::OK);
    assert_eq!(call(&w, &path, Some(&f.member), Some(consume)).await.0, StatusCode::CONFLICT, "even an identical save retires the prepared revision");
    assert_eq!(call(&w, &path, Some(&f.member), Some(f.issue(&lock))).await.0, StatusCode::CONFLICT);
    let rows = call(&w, &f.credentials(), Some(&f.member), None).await.1;
    f.revision = rows.as_array().unwrap().iter().find(|r|r["id"]==f.credential).unwrap()["revision"].clone();
    let (status, issued) = call(&w, &path, Some(&f.member), Some(f.issue(&lock))).await;
    assert_eq!(status, StatusCode::OK);
    let mut tx = w.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE autofill_tokens SET expires_at=clock_timestamp()-interval '1 second'")
        .execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(call(&w, &path, Some(&f.member), Some(json!({"action":"consume", "lock_token":lock, "token":issued["token"]}))).await.0, StatusCode::CONFLICT);
    let (status, issued) = call(&w, &path, Some(&f.member), Some(f.issue(&lock))).await;
    assert_eq!(status, StatusCode::OK);
    let owner_lock = autofill_lock(&w, &f.profile, &f.owner, true).await;
    assert_eq!(call(&w, &path, Some(&f.member), Some(json!({"action":"consume", "lock_token":lock, "token":issued["token"]}))).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&w, &path, Some(&f.owner), Some(json!({"action":"consume", "lock_token":owner_lock, "token":issued["token"]}))).await.0, StatusCode::CONFLICT);
    assert_eq!(call_with_method(&w, "DELETE", &edit_path, Some(&f.owner), None).await.0, StatusCode::OK);
    assert_eq!(call(&w, &path, Some(&f.owner), Some(f.issue(&owner_lock))).await.0, StatusCode::NOT_FOUND);
    w.pool.close().await;
}

#[tokio::test]
async fn credential_autofill_capacity_cleanup_and_single_consumer() {
    let _guard = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let f = autofill_fixture(&w).await;
    let path = f.autofill();
    let lock = autofill_lock(&w, &f.profile, &f.member, false).await;
    let request = f.issue(&lock);
    let issued = futures_util::future::join_all((0..28).map(|_|call(&w, &path, Some(&f.member), Some(request.clone())))).await;
    assert_eq!(issued.iter().filter(|r|r.0==StatusCode::OK).count(),20, "parallel issuance must not exceed the profile bound");
    assert_eq!(issued.iter().filter(|r|r.0==StatusCode::CONFLICT).count(),8);
    let token = &issued.iter().find(|r|r.0==StatusCode::OK).unwrap().1["token"];
    let request = json!({"action":"consume", "lock_token":lock, "token":token});
    let consumed = futures_util::future::join_all((0..8).map(|_|call(&w, &path, Some(&f.member), Some(request.clone())))).await;
    assert_eq!(consumed.iter().filter(|r|r.0==StatusCode::OK).count(),1);
    assert_eq!(consumed.iter().filter(|r|r.0==StatusCode::CONFLICT).count(),7);
    assert_eq!(call(&w, &path, Some(&f.member), Some(f.issue(&lock))).await.0,StatusCode::OK, "consumed rows are reclaimed without evicting live grants");
    let owner_lock = autofill_lock(&w, &f.profile, &f.owner, true).await;
    let (status, _) = call(&w, &path, Some(&f.owner), Some(f.issue(&owner_lock))).await;
    assert_eq!(status,StatusCode::OK);
    let mut tx = w.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM autofill_tokens WHERE profile_id=$1::uuid")
        .bind(&f.profile).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(count,1,"a new lease removes old candidates, including the prior holder's");
    tx.commit().await.unwrap();
    w.pool.close().await;
}

async fn wait_for_database_lock(w: &World, table: &str) {
    let deadline = tokio::time::Instant::now()+std::time::Duration::from_secs(5);
    loop {
        let waiting:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND usename=current_user AND wait_event_type='Lock' AND position($1 in query)>0 AND pid<>pg_backend_pid())")
            .bind(table).fetch_one(&w.pool).await.unwrap();
        if waiting { return; }
        assert!(tokio::time::Instant::now()<deadline,"request did not reach the expected {table} lock wait");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn identity_rechecks_current_session_after_lock_waits() {
    let _guard = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let f = autofill_fixture(&w).await;
    let path = format!("/v1/profiles/{}/identity", f.profile);
    for (table, actions) in [
        ("profile_identity_lock", &["prepare", "prepare_replay", "commit", "commit_replay", "restore", "restore_replay", "copy"][..]),
        ("profiles", &["status", "prepare", "commit", "restore"][..]),
        ("profile_identity_operations", &["commit", "commit_replay", "restore", "restore_replay"][..]),
        ("audit_events", &["commit", "restore", "copy"][..]),
    ] {
        for action in actions {
            for revoke in ["session", "expiry", "oidc_expiry", "disabled", "permissions"] {
                let actor = login(&w, "m@example.com", PASSWORD).await.unwrap();
                let (status, _) = call(&w, &format!("/v1/projects/{}/grants", f.project), Some(&f.owner), Some(json!({
                    "user_id":MEMBER, "permissions":["view","edit_fingerprint","create_profile"], "expires_at":null
                }))).await;
                assert_eq!(status, StatusCode::OK);
                let preparation = json!({"action":"prepare", "request":{
                    "request_id":uuid::Uuid::now_v7().to_string(),
                    "mode":if *action=="copy" {"copy"} else {"replace"},
                    "copy":if *action=="copy" {json!({"name":"Identity wait copy","proxy":true,"locale":true,"start_urls":false,"annotations":false})} else {Value::Null}
                }});
                let request = if *action=="status" {
                    None
                } else if *action=="prepare" {
                    Some(preparation)
                } else {
                    let (status, plan) = call(&w, &path, Some(&actor), Some(preparation.clone())).await;
                    assert_eq!(status, StatusCode::OK);
                    let confirmation = json!({"operation_id":plan["plan"]["operation_id"],
                        "expected_version":plan["plan"]["expected_version"], "ack":true});
                    if *action=="prepare_replay" {
                        Some(preparation)
                    } else {
                        let commit = json!({"action":"commit", "request":confirmation});
                        if *action=="commit" || *action=="copy" {
                            Some(commit)
                        } else {
                            let (status, applied) = call(&w, &path, Some(&actor), Some(commit.clone())).await;
                            assert_eq!(status, StatusCode::OK);
                            if *action=="commit_replay" {
                                Some(commit)
                            } else {
                                let restore = json!({"action":"restore", "request":{
                                    "operation_id":confirmation["operation_id"],
                                    "expected_version":applied["version"], "ack":true
                                }});
                                if *action=="restore_replay" {
                                    assert_eq!(call(&w, &path, Some(&actor), Some(restore.clone())).await.0, StatusCode::OK);
                                }
                                Some(restore)
                            }
                        }
                    }
                };
                let read_state = || async {
                    let mut tx = w.pool.begin().await.unwrap();
                    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(MEMBER).execute(&mut *tx).await.unwrap();
                    let state: Value = sqlx::query_scalar("SELECT jsonb_build_object('profiles',(SELECT jsonb_agg(to_jsonb(p) ORDER BY id) FROM profiles p),'operations',(SELECT jsonb_agg(to_jsonb(o) ORDER BY id) FROM profile_identity_operations o))")
                        .fetch_one(&mut *tx).await.unwrap();
                    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
                    let audits: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_events").fetch_one(&mut *tx).await.unwrap();
                    tx.commit().await.unwrap();
                    (state, audits)
                };
                let before = read_state().await;
                let mut barrier = w.pool.begin().await.unwrap();
                sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(MEMBER).execute(&mut *barrier).await.unwrap();
                match table {
                    "profile_identity_lock" => {
                        sqlx::query("SELECT profile_identity_lock($1::uuid)").bind(&f.profile).execute(&mut *barrier).await.unwrap();
                    }
                    "profiles" => {
                        sqlx::query("SELECT id FROM profiles WHERE id=$1::uuid FOR UPDATE").bind(&f.profile).execute(&mut *barrier).await.unwrap();
                    }
                    "profile_identity_operations" => {
                        sqlx::query("SELECT id FROM profile_identity_operations WHERE id=$1::uuid FOR UPDATE")
                            .bind(request.as_ref().unwrap()["request"]["operation_id"].as_str().unwrap()).execute(&mut *barrier).await.unwrap();
                    }
                    _ => { sqlx::query("LOCK TABLE audit_events IN SHARE MODE").execute(&mut *barrier).await.unwrap(); }
                }
                let (response, ()) = tokio::join!(call(&w, &path, Some(&actor), request), async {
                    wait_for_database_lock(&w, table).await;
                    let hash = crate::auth::hash_token(&actor);
                    match revoke {
                        "session" => { sqlx::query("DELETE FROM sessions WHERE token_hash=$1").bind(&hash).execute(&mut *barrier).await.unwrap(); }
                        "expiry" => { sqlx::query("UPDATE sessions SET expires_at=clock_timestamp()-interval '1 second' WHERE token_hash=$1").bind(&hash).execute(&mut *barrier).await.unwrap(); }
                        "oidc_expiry" => { sqlx::query("UPDATE sessions SET oidc_expires_at=clock_timestamp()-interval '1 second' WHERE token_hash=$1").bind(&hash).execute(&mut *barrier).await.unwrap(); }
                        "disabled" => { sqlx::query("UPDATE users SET disabled_at=clock_timestamp() WHERE id=$1::uuid").bind(MEMBER).execute(&mut *barrier).await.unwrap(); }
                        _ => { sqlx::query("UPDATE project_grants SET permissions=1 WHERE project_id=$1::uuid AND user_id=$2::uuid")
                            .bind(&f.project).bind(MEMBER).execute(&mut *barrier).await.unwrap(); }
                    }
                    barrier.commit().await.unwrap();
                });
                assert_eq!(response.0, if revoke=="permissions" {StatusCode::FORBIDDEN} else {StatusCode::UNAUTHORIZED},
                    "{action} after {table} wait must recheck {revoke}: {}", response.1);
                assert_eq!(read_state().await, before, "Denied {action}/{table}/{revoke} must leave profiles, operations and audit intact");
                sqlx::query("UPDATE users SET disabled_at=NULL WHERE id=$1::uuid").bind(MEMBER).execute(&w.pool).await.unwrap();
                // The independent owner session remains valid; only the exact
                // in-flight request was denied, with no global session reset.
                assert_eq!(call(&w, &path, Some(&f.owner), None).await.0, StatusCode::OK);
            }
        }
    }
    w.pool.close().await;
}

#[tokio::test]
async fn launch_rechecks_authority_and_restrictions_after_database_waits() {
    use futures_util::FutureExt;
    let _guard = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let result = std::panic::AssertUnwindSafe(async {
        let f = autofill_fixture(&w).await;
        let path = format!("/v1/profiles/{}/lock", f.profile);
        sqlx::query("UPDATE org_members SET role='manager' WHERE user_id=$1::uuid AND org_id=$2::uuid")
            .bind(MEMBER).bind(ORG_A).execute(&w.pool).await.unwrap();
        let (status, list) = call(&w, "/v1/org/domain-lists", Some(&f.owner), Some(json!({
            "name":"Current launch restrictions", "body":"blocked.example.test"
        }))).await;
        assert_eq!(status, StatusCode::OK);
        let list = list["id"].as_str().unwrap();
        for table in ["profile_identity_lock", "profile_locks", "audit_events"] {
            for mode in ["normal", "force", "conflict"] {
                if table=="audit_events" && mode=="conflict" { continue; }
                for revoke in ["session", "expiry", "oidc_expiry", "disabled", "launch", "force", "harden"] {
                    if revoke=="force" && mode!="force" { continue; }
                    if revoke=="harden" && mode=="conflict" { continue; }
                    let actor = login(&w, "m@example.com", PASSWORD).await.unwrap();
                    let (status, _) = call(&w, &format!("/v1/projects/{}/grants", f.project), Some(&f.owner), Some(json!({
                        "user_id":MEMBER, "permissions":["view","launch","export_cookies","reveal_secrets","manage_access"],
                        "expires_at":null, "domain_lists":[]
                    }))).await;
                    assert_eq!(status, StatusCode::OK);
                    let owner_lock = autofill_lock(&w, &f.profile, &f.owner, true).await;
                    if mode=="normal" {
                        let mut tx = w.pool.begin().await.unwrap();
                        sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
                        sqlx::query("UPDATE profile_locks SET expires_at=clock_timestamp()-interval '1 second' WHERE profile_id=$1::uuid")
                            .bind(&f.profile).execute(&mut *tx).await.unwrap();
                        tx.commit().await.unwrap();
                    }
                    let read_state = || async {
                        let mut tx = w.pool.begin().await.unwrap();
                        sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
                        let state: Value = sqlx::query_scalar("SELECT jsonb_build_object('profiles',(SELECT jsonb_agg(to_jsonb(p) ORDER BY id) FROM profiles p),'operations',(SELECT jsonb_agg(to_jsonb(o) ORDER BY id) FROM profile_identity_operations o),'leases',(SELECT jsonb_agg(to_jsonb(l) ORDER BY profile_id) FROM profile_locks l),'audit',(SELECT count(*) FROM audit_events))")
                            .fetch_one(&mut *tx).await.unwrap();
                        tx.commit().await.unwrap();
                        state
                    };
                    let before = read_state().await;
                    let mut barrier = w.pool.begin().await.unwrap();
                    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *barrier).await.unwrap();
                    match table {
                        "profile_identity_lock" => { sqlx::query("SELECT profile_identity_lock($1::uuid)").bind(&f.profile).execute(&mut *barrier).await.unwrap(); }
                        "profile_locks" => { sqlx::query("SELECT profile_id FROM profile_locks WHERE profile_id=$1::uuid FOR UPDATE").bind(&f.profile).execute(&mut *barrier).await.unwrap(); }
                        _ => { sqlx::query("LOCK TABLE audit_events IN SHARE MODE").execute(&mut *barrier).await.unwrap(); }
                    }
                    let request = json!({"machine_id":"launch-wait", "machine_name":"Launch wait", "force":mode=="force"});
                    let (response, ()) = tokio::join!(call(&w, &path, Some(&actor), Some(request)), async {
                        wait_for_database_lock(&w, table).await;
                        let hash = crate::auth::hash_token(&actor);
                        match revoke {
                            "session" => { sqlx::query("DELETE FROM sessions WHERE token_hash=$1").bind(&hash).execute(&mut *barrier).await.unwrap(); }
                            "expiry" => { sqlx::query("UPDATE sessions SET expires_at=clock_timestamp()-interval '1 second' WHERE token_hash=$1").bind(&hash).execute(&mut *barrier).await.unwrap(); }
                            "oidc_expiry" => { sqlx::query("UPDATE sessions SET oidc_expires_at=clock_timestamp()-interval '1 second' WHERE token_hash=$1").bind(&hash).execute(&mut *barrier).await.unwrap(); }
                            "disabled" => { sqlx::query("UPDATE users SET disabled_at=clock_timestamp() WHERE id=$1::uuid").bind(MEMBER).execute(&mut *barrier).await.unwrap(); }
                            _ => {
                                sqlx::query("UPDATE project_grants SET permissions=$1,domain_lists=$2 WHERE project_id=$3::uuid AND user_id=$4::uuid")
                                    .bind(if revoke=="launch" {1_i64} else if revoke=="harden" && mode=="force" {515} else {3})
                                    .bind(if revoke=="harden" {vec![list.parse::<uuid::Uuid>().unwrap()]} else {vec![]})
                                    .bind(&f.project).bind(MEMBER).execute(&mut *barrier).await.unwrap();
                            }
                        }
                        barrier.commit().await.unwrap();
                    });
                    if revoke=="harden" {
                        assert_eq!(response.0, StatusCode::OK, "{mode}/{table} narrowed but launchable");
                        assert_eq!(response.1["restrictions"], serde_json::to_value(fury_shared::rbac::LaunchRestrictions::for_perms(fury_shared::rbac::PermSet::operator())).unwrap());
                        assert_eq!(response.1["spec"]["domain_lists"], json!([{"name":"Current launch restrictions","body":"blocked.example.test"}]));
                        assert_ne!(response.1["lock_token"], owner_lock);
                    } else {
                        assert_eq!(response.0, if revoke=="launch" || revoke=="force" {StatusCode::FORBIDDEN} else {StatusCode::UNAUTHORIZED},
                            "{mode}/{table} must recheck {revoke}");
                        assert_eq!(read_state().await, before, "denied {mode}/{table}/{revoke} preserves original lease, profiles, receipts and audit");
                        assert!(response.1.get("lock_token").is_none() && response.1.get("spec").is_none());
                        assert!(!response.1.to_string().contains("a@example.com"));
                    }
                    sqlx::query("UPDATE users SET disabled_at=NULL WHERE id=$1::uuid").bind(MEMBER).execute(&w.pool).await.unwrap();
                    // A distinct valid owner still launches normally; do not
                    // reset all sessions to make an in-flight denial pass.
                    autofill_lock(&w, &f.profile, &f.owner, true).await;
                }
            }
        }
    }).catch_unwind().await;
    w.pool.close().await;
    if let Err(error) = result { std::panic::resume_unwind(error); }
}

#[tokio::test]
async fn team_reset_rotates_data_epoch_and_fences_old_uploads() {
    let _guard = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let f = autofill_fixture(&w).await;
    let path = format!("/v1/profiles/{}/identity", f.profile);
    let (status, denied) = call(&w, &path, Some(&f.member), Some(json!({
        "action":"prepare", "request": {"request_id":uuid::Uuid::now_v7().to_string(),"mode":"reset","copy":null}
    }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(denied["missing_permission"], json!("reset_profile"));

    let mut state = w.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *state).await.unwrap();
    let before: (Vec<u8>, i64, i32) = sqlx::query_as(
        "SELECT fp_seed,data_epoch,current_version FROM profiles WHERE id=$1::uuid",
    )
    .bind(&f.profile)
    .fetch_one(&mut *state)
    .await
    .unwrap();
    state.commit().await.unwrap();
    let plan = call(&w, &path, Some(&f.owner), Some(json!({
        "action":"prepare", "request": {"request_id":uuid::Uuid::now_v7().to_string(),"mode":"reset","copy":null}
    }))).await.1;
    assert_eq!(plan["plan"]["mode"], "reset");
    assert_eq!(plan["reset"]["phase"], "prepared");
    let confirmation = json!({
        "operation_id":plan["plan"]["operation_id"],
        "expected_version":plan["plan"]["expected_version"],
        "data_version":plan["reset"]["version"], "ack":true, "erase_data":true
    });
    let held = autofill_lock(&w, &f.profile, &f.owner, true).await;
    let (status, error) = call(&w, &path, Some(&f.owner), Some(json!({"action":"reset","request":confirmation}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["message"], "identity.running");
    call(&w, &format!("/v1/profiles/{}/unlock", f.profile), Some(&f.owner), Some(json!({"lock_token":held}))).await;

    let receipt = call(&w, &path, Some(&f.owner), Some(json!({"action":"reset","request":confirmation.clone()}))).await.1;
    assert_eq!(receipt["mode"], "reset");
    let replay = call(&w, &path, Some(&f.owner), Some(json!({"action":"reset","request":confirmation}))).await.1;
    assert_eq!(replay, receipt, "a completed team reset is an idempotent receipt replay");
    let mut state = w.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *state).await.unwrap();
    let after: (Vec<u8>, i64, i32, String) = sqlx::query_as(
        "SELECT fp_seed,data_epoch,current_version,reset_phase FROM profiles WHERE id=$1::uuid",
    )
    .bind(&f.profile)
    .fetch_one(&mut *state)
    .await
    .unwrap();
    state.commit().await.unwrap();
    assert_ne!(before.0, after.0);
    assert_eq!(before.1 + 1, after.1);
    assert_eq!(after.2, 0);
    assert_eq!(after.3, "ready");

    let (status, old_client) = call(&w, &format!("/v1/profiles/{}/lock", f.profile), Some(&f.owner), Some(json!({
        "machine_id":"old-client", "machine_name":"Old client", "force":true
    }))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(old_client["message"], "identity.resetClientUpgrade");
    let lock = autofill_lock(&w, &f.profile, &f.owner, true).await;
    let request = Request::builder()
        .method("POST")
        .uri(format!("/v1/profiles/{}/bundle", f.profile))
        .header("authorization", format!("Bearer {}", f.owner))
        .header("x-fury-sha256", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        .header("x-fury-wrapped-key", "fixture")
        .header("x-fury-base-version", "0")
        .header("x-fury-lock-token", &lock)
        .body(Body::empty())
        .unwrap();
    let response = w.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["message"], "identity.resetClientUpgrade");
    call(&w, &format!("/v1/profiles/{}/unlock", f.profile), Some(&f.owner), Some(json!({"lock_token":lock}))).await;
    w.pool.close().await;
}

#[tokio::test]
async fn team_reset_keeps_competing_previews_out_of_an_interrupted_erase() {
    let _guard = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let f = autofill_fixture(&w).await;
    let path = format!("/v1/profiles/{}/identity", f.profile);
    let mut plans = Vec::new();
    for _ in 0..2 {
        let (status, plan) = call(&w, &path, Some(&f.owner), Some(json!({
            "action":"prepare", "request":{
                "request_id":uuid::Uuid::now_v7().to_string(), "mode":"reset", "copy":null
            }
        }))).await;
        assert_eq!(status, StatusCode::OK);
        plans.push(plan);
    }
    // Represent a process interruption after the durable barrier committed.
    // The HTTP verifier separately creates a genuine remove_file failure.
    let mut tx = w.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE profiles SET reset_phase='erasing' WHERE id=$1::uuid")
        .bind(&f.profile).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE profile_identity_operations SET record=jsonb_set(record,'{reset,phase}','\"erasing\"'::jsonb) WHERE id=$1::uuid")
        .bind(plans[0]["plan"]["operation_id"].as_str().unwrap()).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let command = |plan: &Value| json!({"action":"reset", "request":{
        "operation_id":plan["plan"]["operation_id"],
        "expected_version":plan["plan"]["expected_version"],
        "data_version":plan["reset"]["version"], "ack":true, "erase_data":true
    }});
    let (status, denied) = call(&w, &path, Some(&f.owner), Some(command(&plans[1]))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(denied["message"], "identity.resetIncomplete");
    let (status, progress) = call(&w, &path, Some(&f.owner), None).await;
    assert_eq!(status, StatusCode::OK);
    let other = progress["records"].as_array().unwrap().iter()
        .find(|record| record["plan"]["operation_id"] == plans[1]["plan"]["operation_id"]).unwrap();
    assert_eq!(other["reset"]["phase"], "prepared");
    assert!(other["result"].is_null());
    let (status, result) = call(&w, &path, Some(&f.owner), Some(command(&plans[0]))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["mode"], "reset");
    let receipts = futures_util::future::join_all((0..8).map(|_| {
        call(&w, &path, Some(&f.owner), Some(command(&plans[0])))
    })).await;
    assert!(receipts.iter().all(|(status, receipt)| *status == StatusCode::OK && *receipt == result));
    w.pool.close().await;
}

#[tokio::test]
async fn credential_autofill_rechecks_session_and_permissions_after_waits() {
    let _guard = DB_LOCK.lock().await;
    for table in ["profile_locks","credentials","autofill_tokens"] {
        for action in ["issue","consume"] {
            if table=="autofill_tokens" && action=="issue" { continue; }
            for revoke in ["session","permissions"] {
                let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
                let f=autofill_fixture(&w).await;
                let path=f.autofill();
                let lock=autofill_lock(&w,&f.profile,&f.member,false).await;
                let request=if action=="consume" {
                    let (status,issued)=call(&w,&path,Some(&f.member),Some(f.issue(&lock))).await;
                    assert_eq!(status,StatusCode::OK);
                    json!({"action":"consume","lock_token":lock,"token":issued["token"]})
                }else{f.issue(&lock)};
                let mut tx=w.pool.begin().await.unwrap();
                sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
                if table=="credentials" {
                    sqlx::query("SELECT id FROM credentials WHERE id=$1::uuid FOR UPDATE").bind(&f.credential).execute(&mut *tx).await.unwrap();
                }else if table=="autofill_tokens" {
                    sqlx::query("SELECT token_hash FROM autofill_tokens WHERE credential_id=$1::uuid FOR UPDATE").bind(&f.credential).execute(&mut *tx).await.unwrap();
                }else{
                    sqlx::query("SELECT profile_id FROM profile_locks WHERE profile_id=$1::uuid FOR UPDATE").bind(&f.profile).execute(&mut *tx).await.unwrap();
                }
                let (response,())=tokio::join!(call(&w,&path,Some(&f.member),Some(request)),async{
                    wait_for_database_lock(&w,table).await;
                    if revoke=="session" {
                        sqlx::query("DELETE FROM sessions WHERE token_hash=$1").bind(crate::auth::hash_token(&f.member)).execute(&mut *tx).await.unwrap();
                    }else{
                        sqlx::query("UPDATE project_grants SET permissions=1 WHERE project_id=$1::uuid AND user_id=$2::uuid")
                            .bind(&f.project).bind(MEMBER).execute(&mut *tx).await.unwrap();
                    }
                    tx.commit().await.unwrap();
                });
                assert_eq!(response.0,if revoke=="session"{StatusCode::UNAUTHORIZED}else{StatusCode::FORBIDDEN},"{action} after {table} wait must recheck {revoke}");
                w.pool.close().await;
            }
        }
    }
}

#[tokio::test]
async fn credential_autofill_token_expiry_after_row_wait() {
    let _guard = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let f = autofill_fixture(&w).await;
    let lock = autofill_lock(&w, &f.profile, &f.member, false).await;
    let (status, issued) = call(&w, &f.autofill(), Some(&f.member), Some(f.issue(&lock))).await;
    assert_eq!(status, StatusCode::OK);
    let digest = crate::auth::hash_token(issued["token"].as_str().unwrap());
    let mut tx = w.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE autofill_tokens SET expires_at=clock_timestamp()+interval '1 second' WHERE token_hash=$1")
        .bind(&digest).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let mut tx = w.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
    // Lock without changing the row: PostgreSQL need not re-evaluate a WHERE
    // predicate after waiting for an otherwise unchanged tuple.
    sqlx::query("SELECT token_hash FROM autofill_tokens WHERE token_hash=$1 FOR UPDATE")
        .bind(&digest).execute(&mut *tx).await.unwrap();
    let path = f.autofill();
    let (response, ()) = tokio::join!(call(&w, &path, Some(&f.member), Some(json!({
        "action":"consume", "lock_token":lock, "token":issued["token"]
    }))), async {
        wait_for_database_lock(&w, "autofill_tokens").await;
        sqlx::query("SELECT pg_sleep(GREATEST(0, EXTRACT(EPOCH FROM (expires_at-clock_timestamp())))::double precision + 0.025) FROM autofill_tokens WHERE token_hash=$1")
            .bind(&digest).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
    });
    assert_eq!(response.0, StatusCode::CONFLICT, "a row-lock wait must not extend the one-shot token lifetime");
    w.pool.close().await;
}

#[tokio::test]
async fn credential_autofill_grant_restore_does_not_revive_tokens() {
    let _guard = DB_LOCK.lock().await;
    for linked_role in [false, true] {
        let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
        let f = autofill_fixture(&w).await;
        let grants = format!("/v1/projects/{}/grants", f.project);
        let role_id = if linked_role {
            let (status, role) = call(&w, "/v1/org/access-roles", Some(&f.owner), Some(json!({
                "name":"Autofill operator", "permissions":["view","launch"]
            }))).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(call(&w, &grants, Some(&f.owner), Some(json!({
                "user_id":MEMBER, "permissions":[], "access_role":role["id"]
            }))).await.0, StatusCode::OK);
            Some(role["id"].clone())
        } else { None };
        let lock = autofill_lock(&w, &f.profile, &f.member, false).await;
        let (status, issued) = call(&w, &f.autofill(), Some(&f.member), Some(f.issue(&lock))).await;
        assert_eq!(status, StatusCode::OK);
        for permissions in [json!(["view"]), json!(["view","launch"])] {
            let (path, body) = match &role_id {
                Some(id) => ("/v1/org/access-roles".to_string(), json!({
                    "id":id, "name":"Autofill operator", "permissions":permissions
                })),
                None => (grants.clone(), json!({"user_id":MEMBER, "permissions":permissions})),
            };
            assert_eq!(call(&w, &path, Some(&f.owner), Some(body)).await.0, StatusCode::OK);
        }
        assert_eq!(call(&w, &f.autofill(), Some(&f.member), Some(json!({
            "action":"consume", "lock_token":lock, "token":issued["token"]
        }))).await.0, StatusCode::CONFLICT, "restoring access must not revive an old token (linked_role={linked_role})");
        assert_eq!(call(&w, &f.autofill(), Some(&f.member), Some(f.issue(&lock))).await.0, StatusCode::OK,
            "restored access may prepare a new authorization without restarting the environment");
        let mut tx=w.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
        let count:i64=sqlx::query_scalar("SELECT count(*) FROM autofill_tokens WHERE profile_id=$1::uuid")
            .bind(&f.profile).fetch_one(&mut *tx).await.unwrap();
        assert_eq!(count,1,"stale authority candidates are reclaimed before the capacity check");
        tx.commit().await.unwrap();
        w.pool.close().await;
    }
}

#[tokio::test]
async fn credential_autofill_share_and_member_restore_do_not_revive_tokens() {
    let _guard=DB_LOCK.lock().await;
    for source in ["share","member","grant_expiry"] {
        let Some(w)=world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
        let f=autofill_fixture(&w).await;
        let grants=format!("/v1/projects/{}/grants",f.project);
        let shares=format!("/v1/profiles/{}/shares",f.profile);
        let member=format!("/v1/org/members/{MEMBER}/role");
        if source!="grant_expiry" {
            assert_eq!(call(&w,&grants,Some(&f.owner),Some(json!({"user_id":MEMBER,"permissions":["view"]}))).await.0,StatusCode::OK);
        }
        let (path,initial)=match source {
            "share"=>(shares,json!({"user_id":MEMBER,"permissions":["view","launch"],"wrapped_key":"Zml4dHVyZQ=="})),
            "member"=>(member,json!({"role":"admin"})),
            _=>(grants,json!({"user_id":MEMBER,"permissions":["view","launch"],"expires_at":null})),
        };
        assert_eq!(call(&w,&path,Some(&f.owner),Some(initial.clone())).await.0,StatusCode::OK);
        let lock=autofill_lock(&w,&f.profile,&f.member,false).await;
        let (status,issued)=call(&w,&f.autofill(),Some(&f.member),Some(f.issue(&lock))).await;
        assert_eq!(status,StatusCode::OK);
        let mut revoked=initial.clone();
        match source {
            "share"=>revoked["permissions"]=json!(["view"]),
            "member"=>revoked["role"]=json!("member"),
            _=>revoked["expires_at"]=json!("2000-01-01T00:00:00Z"),
        }
        for body in [revoked,initial] {
            assert_eq!(call(&w,&path,Some(&f.owner),Some(body)).await.0,StatusCode::OK);
        }
        assert_eq!(call(&w,&f.autofill(),Some(&f.member),Some(json!({
            "action":"consume","lock_token":lock,"token":issued["token"]
        }))).await.0,StatusCode::CONFLICT,"{source} restore must not revive an old token");
        assert_eq!(call(&w,&f.autofill(),Some(&f.member),Some(f.issue(&lock))).await.0,StatusCode::OK);
        w.pool.close().await;
    }
}

#[tokio::test]
async fn credential_autofill_role_rename_preserves_authorization() {
    let _guard=DB_LOCK.lock().await;
    let Some(w)=world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let f=autofill_fixture(&w).await;
    let (status,role)=call(&w,"/v1/org/access-roles",Some(&f.owner),Some(json!({
        "name":"Before rename","permissions":["view","launch"]
    }))).await;
    assert_eq!(status,StatusCode::OK);
    assert_eq!(call(&w,&format!("/v1/projects/{}/grants",f.project),Some(&f.owner),Some(json!({
        "user_id":MEMBER,"permissions":[],"access_role":role["id"]
    }))).await.0,StatusCode::OK);
    let lock=autofill_lock(&w,&f.profile,&f.member,false).await;
    let (status,issued)=call(&w,&f.autofill(),Some(&f.member),Some(f.issue(&lock))).await;
    assert_eq!(status,StatusCode::OK);
    assert_eq!(call(&w,"/v1/org/access-roles",Some(&f.owner),Some(json!({
        "id":role["id"],"name":"After rename","permissions":["view","launch"]
    }))).await.0,StatusCode::OK);
    assert_eq!(call(&w,&f.autofill(),Some(&f.member),Some(json!({
        "action":"consume","lock_token":lock,"token":issued["token"]
    }))).await.0,StatusCode::OK,"renaming without permission changes does not revoke consent");
    w.pool.close().await;
}

#[tokio::test]
async fn credential_autofill_authority_restore_during_wait_fails_closed() {
    let _guard=DB_LOCK.lock().await;
    for (action,table) in [("issue","credentials"),("consume","credentials"),("consume","autofill_tokens")] {
        let Some(w)=world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
        let f=autofill_fixture(&w).await;
        let lock=autofill_lock(&w,&f.profile,&f.member,false).await;
        let path=f.autofill();
        let request=if action=="consume" {
            let (status,issued)=call(&w,&path,Some(&f.member),Some(f.issue(&lock))).await;
            assert_eq!(status,StatusCode::OK);
            json!({"action":"consume","lock_token":lock,"token":issued["token"]})
        } else { f.issue(&lock) };
        let mut tx=w.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
        if table=="credentials" {
            sqlx::query("SELECT id FROM credentials WHERE id=$1::uuid FOR UPDATE").bind(&f.credential).execute(&mut *tx).await.unwrap();
        } else {
            sqlx::query("SELECT token_hash FROM autofill_tokens WHERE credential_id=$1::uuid FOR UPDATE").bind(&f.credential).execute(&mut *tx).await.unwrap();
        }
        let (response,())=tokio::join!(call(&w,&path,Some(&f.member),Some(request)),async {
            wait_for_database_lock(&w,table).await;
            for permissions in [json!(["view"]),json!(["view","launch"])] {
                assert_eq!(call(&w,&format!("/v1/projects/{}/grants",f.project),Some(&f.owner),Some(json!({
                    "user_id":MEMBER,"permissions":permissions
                }))).await.0,StatusCode::OK);
            }
            tx.commit().await.unwrap();
        });
        assert_eq!(response.0,StatusCode::CONFLICT,"{action} after {table} wait must reject the replaced authority");
        let mut tx=w.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.user_id',$1,true)").bind(USER_A).execute(&mut *tx).await.unwrap();
        let consumed:i64=sqlx::query_scalar("SELECT count(*) FROM autofill_tokens WHERE profile_id=$1::uuid AND consumed_at IS NOT NULL")
            .bind(&f.profile).fetch_one(&mut *tx).await.unwrap();
        assert_eq!(consumed,0,"the failed in-flight request rolls back its token mutation");
        tx.commit().await.unwrap();
        assert_eq!(call(&w,&path,Some(&f.member),Some(f.issue(&lock))).await.0,StatusCode::OK);
        w.pool.close().await;
    }
}

#[tokio::test]
async fn recovery_end_to_end_with_the_wait() {
    let _g = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let owner = login(&w, "a@example.com", PASSWORD).await.expect("owner signs in");

    // Making a key wants the password again.
    let (m, auth) = material();
    let mut wrong = m.clone();
    wrong["password"] = json!("not it");
    let (s, v) = call(&w, "/v1/me/recovery", Some(&owner), Some(wrong)).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "wrong_password"));
    let mut right = m.clone();
    right["password"] = json!(PASSWORD);
    let (s, _) = call(&w, "/v1/me/recovery", Some(&owner), Some(right)).await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = call(&w, "/v1/me/recovery", Some(&owner), None).await;
    assert_eq!(v["has_key"], true);

    // A wrong key, and an unknown address, are one answer.
    let start = |auth: &str, email: &str| json!({ "email": email, "auth": auth, "machine_name": "laptop" });
    let other = B64.encode([9u8; 32]);
    let (s1, _) = call(&w, "/v1/auth/recover/start", None, Some(start(&other, "a@example.com"))).await;
    let (s2, _) = call(&w, "/v1/auth/recover/start", None, Some(start(&auth, "nobody@example.com"))).await;
    assert_eq!((s1, s2), (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED));

    // The right key: no TOTP, no mail, so the wait.
    let (s, v) = call(&w, "/v1/auth/recover/start", None, Some(start(&auth, "a@example.com"))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["factor"], "wait");
    let handle = json!({ "request": v["request"], "secret": v["secret"] });
    let (s, v) = call(&w, "/v1/auth/recover/material", None, Some(handle.clone())).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "recovery_not_ready"), "nothing before the wait ends");

    // The admin sees it and cancels it; the attempt is gone.
    let admin = login(&w, "admin@example.com", PASSWORD).await.unwrap();
    let (_, pending) = call(&w, "/v1/org/recovery", Some(&admin), None).await;
    assert_eq!(pending.as_array().unwrap().len(), 1, "{pending}");
    assert_eq!(pending[0]["email"], "a@example.com");
    let member = login(&w, "m@example.com", PASSWORD).await.unwrap();
    let (_, seen) = call(&w, "/v1/org/recovery", Some(&member), None).await;
    assert_eq!(seen, json!([]), "a member is not shown the team's recoveries");
    let id = pending[0]["id"].as_str().unwrap().to_string();
    let (s, _) = call(&w, &format!("/v1/recovery/{id}/cancel"), Some(&member), Some(json!({}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "nor can a member cancel one");
    let (s, _) = call(&w, &format!("/v1/recovery/{id}/cancel"), Some(&admin), Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = call(&w, "/v1/auth/recover/status", None, Some(handle.clone())).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "recovery_closed"));

    // Again, and this time the 24 hours pass.
    let (_, v) = call(&w, "/v1/auth/recover/start", None, Some(start(&auth, "a@example.com"))).await;
    let handle = json!({ "request": v["request"], "secret": v["secret"] });
    sqlx::query("UPDATE recovery_requests SET ready_at = now() - interval '1 second' WHERE id = $1::uuid")
        .bind(v["request"].as_str().unwrap())
        .execute(&w.pool)
        .await
        .unwrap();
    let (s, mat) = call(&w, "/v1/auth/recover/material", None, Some(handle.clone())).await;
    assert_eq!(s, StatusCode::OK, "{mat}");
    let sealed = B64.decode(mat["challenge"].as_str().unwrap()).unwrap();
    let nonce = fury_shared::keys::open_sealed(&w.owner_secret, &sealed).expect("sealed to the owner's key");

    let (next, next_auth) = material();
    let finish = |answer: Vec<u8>| {
        let mut f = handle.clone();
        f["answer"] = json!(B64.encode(answer));
        f["password"] = json!("a brand new password");
        f["kdf_salt"] = json!(B64.encode([4u8; 16]));
        f["wrapped_private_key"] = json!(B64.encode([6u8; 72]));
        f["recovery"] = next.clone();
        f["machine_name"] = json!("laptop");
        f
    };
    let (s, v) = call(&w, "/v1/auth/recover/finish", None, Some(finish(vec![0u8; 32]))).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "wrong_answer"), "the private key has to be shown");
    let (s, v) = call(&w, "/v1/auth/recover/finish", None, Some(finish(nonce.clone()))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["token"].is_string(), "a session comes back");
    let (s, _) = call(&w, "/v1/auth/recover/finish", None, Some(finish(nonce))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "an attempt finishes once");

    // The old password and the old session are gone; the new password works;
    // the spent key opens nothing, the new one starts an attempt.
    let (s, _) = call(&w, "/v1/me/recovery", Some(&owner), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "every old session is revoked");
    assert!(login(&w, "a@example.com", PASSWORD).await.is_none());
    assert!(login(&w, "a@example.com", "a brand new password").await.is_some());
    let (s, _) = call(&w, "/v1/auth/recover/start", None, Some(start(&auth, "a@example.com"))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "the spent key ended with the recovery");
    let (s, _) = call(&w, "/v1/auth/recover/start", None, Some(start(&next_auth, "a@example.com"))).await;
    assert_eq!(s, StatusCode::OK, "the key made at the end works");
}

#[tokio::test]
async fn five_wrong_keys_close_the_door_for_the_hour() {
    let _g = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let owner = login(&w, "a@example.com", PASSWORD).await.unwrap();
    let (mut m, auth) = material();
    m["password"] = json!(PASSWORD);
    call(&w, "/v1/me/recovery", Some(&owner), Some(m)).await;
    for _ in 0..5 {
        let (s, _) = call(&w, "/v1/auth/recover/start", None, Some(json!({ "email": "a@example.com", "auth": B64.encode([9u8; 32]) }))).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
    }
    let (s, v) = call(&w, "/v1/auth/recover/start", None, Some(json!({ "email": "a@example.com", "auth": auth }))).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "too_many_attempts"), "not even the right key, for the hour");
}

#[tokio::test]
async fn with_an_authenticator_the_code_is_the_second_step() {
    let _g = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let secret = vec![42u8; 20];
    sqlx::query("UPDATE users SET totp_secret = $2, totp_enabled_at = now() WHERE id = $1::uuid")
        .bind(USER_A).bind(&secret).execute(&w.pool).await.unwrap();
    let code = || {
        let t = fury_shared::totp::Totp { secret: secret.clone(), digits: 6, period: 30, algorithm: fury_shared::totp::Algorithm::Sha1, label: None, issuer: None };
        t.code_at(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs())
    };
    // Signing in now needs the code too, so the key is made straight in SQL
    // terms through the same endpoint with the code.
    let (s, v) = call(&w, "/v1/auth/login", None, Some(json!({ "email": "a@example.com", "password": PASSWORD, "machine_name": "t" }))).await;
    let token = if v["token"].is_string() {
        v["token"].as_str().unwrap().to_string()
    } else {
        assert_eq!(s, StatusCode::OK);
        let (_, v) = call(&w, "/v1/auth/login/totp", None, Some(json!({ "challenge": v["challenge"], "code": code() }))).await;
        v["token"].as_str().unwrap().to_string()
    };
    let (mut m, auth) = material();
    m["password"] = json!(PASSWORD);
    let (s, v) = call(&w, "/v1/me/recovery", Some(&token), Some(m.clone())).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "totp_required"), "the code too, when the account has one");
    m["totp_code"] = json!(code());
    let (s, _) = call(&w, "/v1/me/recovery", Some(&token), Some(m)).await;
    assert_eq!(s, StatusCode::OK);

    let (_, v) = call(&w, "/v1/auth/recover/start", None, Some(json!({ "email": "a@example.com", "auth": auth }))).await;
    assert_eq!(v["factor"], "totp");
    let handle = json!({ "request": v["request"], "secret": v["secret"] });
    let mut bad = handle.clone();
    bad["code"] = json!("000000");
    for _ in 0..5 {
        call(&w, "/v1/auth/recover/verify", None, Some(bad.clone())).await;
    }
    let mut good = handle.clone();
    good["code"] = json!(code());
    let (s, v) = call(&w, "/v1/auth/recover/verify", None, Some(good)).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "recovery_closed"), "five wrong codes end the attempt");

    let (_, v) = call(&w, "/v1/auth/recover/start", None, Some(json!({ "email": "a@example.com", "auth": material().1 }))).await;
    assert!(v["request"].is_null(), "and a different key starts nothing");
}

#[tokio::test]
async fn the_owner_hands_over_only_to_an_admin_who_was_let_in() {
    let _g = DB_LOCK.lock().await;
    let Some(w) = world().await else { return eprintln!("SKIPPED: DATABASE_URL unset") };
    let owner = login(&w, "a@example.com", PASSWORD).await.unwrap();
    let admin = login(&w, "admin@example.com", PASSWORD).await.unwrap();
    let to = |user: &str, password: &str| json!({ "user_id": user, "password": password });

    let (s, v) = call(&w, "/v1/org/owner", Some(&admin), Some(to(ADMIN, PASSWORD))).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "owner_only"));
    let (s, v) = call(&w, "/v1/org/owner", Some(&owner), Some(to(MEMBER, PASSWORD))).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "not_an_admin"));
    let (s, v) = call(&w, "/v1/org/owner", Some(&owner), Some(to(ADMIN, "wrong"))).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "wrong_password"));
    // An admin not yet given the organisation key could open nothing they own.
    sqlx::query("UPDATE org_members SET wrapped_ork = NULL WHERE user_id = $1::uuid").bind(ADMIN).execute(&w.pool).await.unwrap();
    let (s, v) = call(&w, "/v1/org/owner", Some(&owner), Some(to(ADMIN, PASSWORD))).await;
    assert_eq!((s, reason(&v)), (StatusCode::FORBIDDEN, "not_let_in"));
    sqlx::query("UPDATE org_members SET wrapped_ork = '\\x01' WHERE user_id = $1::uuid").bind(ADMIN).execute(&w.pool).await.unwrap();

    let (s, _) = call(&w, "/v1/org/owner", Some(&owner), Some(to(ADMIN, PASSWORD))).await;
    assert_eq!(s, StatusCode::OK);
    let roles: Vec<(String, String)> = sqlx::query_as("SELECT user_id::text, role::text FROM org_members WHERE org_id = $1::uuid ORDER BY user_id")
        .bind(ORG_A).fetch_all(&w.pool).await.unwrap();
    assert!(roles.contains(&(USER_A.into(), "admin".into())), "{roles:?}");
    assert!(roles.contains(&(ADMIN.into(), "owner".into())), "{roles:?}");
    assert_eq!(roles.iter().filter(|(_, r)| r == "owner").count(), 1, "still one owner");
}
