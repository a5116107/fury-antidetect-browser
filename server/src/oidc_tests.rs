// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;
fn provider() -> Provider {
    Provider {
        org_id: Uuid::nil(),
        slug: "example-team".into(),
        label: "Company login".into(),
        issuer: "https://idp.example/realms/team".into(),
        client_id: "fury".into(),
        redirect_uri: "https://fury.example/v1/auth/oidc/callback".into(),
        enabled: true,
        revision: Uuid::nil(),
    }
}
#[test]
fn configuration_is_explicit_https_and_exact_callback() {
    let good = provider();
    assert!(good.validate().is_ok());
    for issuer in [
        "http://idp.example",
        "https://user:secret@idp.example",
        "https://idp.example?token=private",
        "file:///tmp/idp",
    ] {
        let mut p = good.clone();
        p.issuer = issuer.into();
        assert!(p.validate().is_err());
    }
    for callback in [
        "https://fury.example/other",
        "https://fury.example/v1/auth/oidc/callback?next=x",
        "http://127.0.0.1/callback",
    ] {
        let mut p = good.clone();
        p.redirect_uri = callback.into();
        assert!(p.validate().is_err());
    }
}
#[test]
fn desktop_proof_single_use_and_expiry_do_not_depend_on_browser_state() {
    let broker = Broker::default();
    let secret = "a".repeat(64);
    let flow = Flow {
        provider: provider(),
        started: Instant::now(),
        proof: Sha256::digest(secret.as_bytes()).to_vec(),
        nonce: "nonce".into(),
        verifier: "pkce".into(),
        machine_name: String::new(),
        machine_id: None,
        progress: Progress::Pending,
    };
    broker
        .flows
        .lock()
        .unwrap()
        .insert("flow".into(), flow.clone());
    assert!(read_flow(
        &broker,
        &FlowRequest {
            id: "flow".into(),
            proof: "b".repeat(64)
        },
        true
    )
    .is_err());
    let req = FlowRequest {
        id: "flow".into(),
        proof: secret.clone(),
    };
    assert!(read_flow(&broker, &req, false).is_ok());
    assert!(read_flow(&broker, &req, true).is_ok());
    assert!(read_flow(&broker, &req, true).is_err());
    let mut expired = flow;
    expired.started = Instant::now() - TTL;
    broker.flows.lock().unwrap().insert("flow".into(), expired);
    assert!(read_flow(&broker, &req, false).is_err());
}

const ORG_B: &str = "22222222-2222-2222-2222-222222222222";
const USER_B: &str = "bbbbbbbb-0000-0000-0000-000000000002";

async fn request(
    state: Arc<AppState>,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = Router::new()
        .merge(crate::api::routes())
        .with_state(state)
        .oneshot(
            request
                .body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn token(pool: &sqlx::PgPool, user: Uuid) -> String {
    let (token, hash) = crate::auth::new_token();
    sqlx::query(
        "INSERT INTO sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 hour')",
    )
    .bind(hash)
    .bind(user)
    .execute(pool)
    .await
    .unwrap();
    token
}

async fn world() -> Option<(Arc<AppState>, Provider, String, String)> {
    let connection = crate::rls_tests::fixture().await?;
    drop(connection);
    let pool = crate::connect().await.unwrap();
    let state = Arc::new(AppState {
        db: pool,
        oidc: Default::default(),
        open_signup: false,
        limits: Default::default(),
        mailer: None,
    });
    let owner = token(
        &state.db,
        Uuid::parse_str(crate::rls_tests::USER_A).unwrap(),
    )
    .await;
    let outsider = token(&state.db, Uuid::parse_str(USER_B).unwrap()).await;
    let mut p = provider();
    p.org_id = Uuid::parse_str(crate::rls_tests::ORG_A).unwrap();
    p.enabled = false;
    let (code, saved) = request(
        state.clone(),
        "PUT",
        "/v1/org/oidc",
        Some(&owner),
        Some(json!(p)),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{saved}");
    Some((
        state,
        serde_json::from_value(saved["provider"].clone()).unwrap(),
        owner,
        outsider,
    ))
}

fn ready(state: &AppState, p: &Provider, subject: &str) -> FlowRequest {
    let secret = "a".repeat(64);
    let id = Uuid::now_v7().to_string();
    let flow = Flow {
        provider: p.clone(),
        started: Instant::now(),
        proof: Sha256::digest(secret.as_bytes()).to_vec(),
        nonce: "nonce".into(),
        verifier: "pkce".into(),
        machine_name: "test desktop".into(),
        machine_id: None,
        progress: Progress::Ready {
            subject: subject.into(),
            expires_at: time::OffsetDateTime::now_utc() + time::Duration::minutes(2),
        },
    };
    state.oidc.flows.lock().unwrap().insert(id.clone(), flow);
    FlowRequest { id, proof: secret }
}

#[tokio::test]
async fn database_membership_configuration_and_session_admission_boundaries() {
    let _lock = crate::rls_tests::DB_LOCK.lock().await;
    let Some((state, p, owner, outsider)) = world().await else {
        eprintln!("SKIPPED: DATABASE_URL unset");
        return;
    };
    let a = Uuid::parse_str(crate::rls_tests::USER_A).unwrap();
    // Authentication, role and membership, not a browser email claim.
    assert_eq!(
        request(state.clone(), "GET", "/v1/org/oidc", None, None)
            .await
            .0,
        401
    );
    assert!(
        request(state.clone(), "GET", "/v1/org/oidc", Some(&outsider), None)
            .await
            .1["provider"]
            .is_null()
    );
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/org/oidc/bindings",
            Some(&outsider),
            Some(json!({"user_id":a,"subject":"subject-a"}))
        )
        .await
        .0,
        404
    );
    let bind = json!({"user_id":a,"subject":"subject-a"});
    let (code, bound) = request(
        state.clone(),
        "POST",
        "/v1/org/oidc/bindings",
        Some(&owner),
        Some(bind.clone()),
    )
    .await;
    assert_eq!(code, 200, "{bound}");
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/org/oidc/bindings",
            Some(&owner),
            Some(bind)
        )
        .await
        .0,
        409
    );
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/org/oidc/bindings",
            Some(&owner),
            Some(json!({"user_id":USER_B,"subject":"other"}))
        )
        .await
        .0,
        404
    );
    let mut stale = p.clone();
    stale.revision = Uuid::nil();
    assert_eq!(
        request(
            state.clone(),
            "PUT",
            "/v1/org/oidc",
            Some(&owner),
            Some(json!(stale))
        )
        .await
        .0,
        409
    );
    // Do not spend a real discovery request to enable the admission fixture.
    sqlx::query("UPDATE org_oidc SET enabled=true WHERE org_id=$1")
        .bind(p.org_id)
        .execute(&state.db)
        .await
        .unwrap();
    let missing = ready(&state, &p, "unbound-subject");
    let finish_body = |flow: &FlowRequest| json!({"id":flow.id,"proof":flow.proof});
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/auth/oidc/finish",
            None,
            Some(finish_body(&missing))
        )
        .await
        .0,
        403
    );
    let flow = ready(&state, &p, "subject-a");
    let (code, session) = request(
        state.clone(),
        "POST",
        "/v1/auth/oidc/finish",
        None,
        Some(finish_body(&flow)),
    )
    .await;
    assert_eq!(code, 200, "{session}");
    let sso = session["token"].as_str().unwrap();
    assert_eq!(session["org_id"], p.org_id.to_string());
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/auth/oidc/finish",
            None,
            Some(finish_body(&flow))
        )
        .await
        .0,
        401
    );
    assert_eq!(
        request(state.clone(), "GET", "/v1/me/keys", Some(sso), None)
            .await
            .1["wrapped_ork"],
        session["wrapped_ork"]
    );
    assert_eq!(
        request(
            state.clone(),
            "DELETE",
            &format!("/v1/org/oidc/bindings/{}", bound["id"].as_str().unwrap()),
            Some(&outsider),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(
        request(
            state.clone(),
            "DELETE",
            &format!("/v1/org/oidc/bindings/{}", bound["id"].as_str().unwrap()),
            Some(&owner),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(
        request(state.clone(), "GET", "/v1/me", Some(sso), None)
            .await
            .0,
        401,
        "binding deletion revokes SSO session"
    );
    assert_eq!(
        request(state.clone(), "GET", "/v1/me", Some(&owner), None)
            .await
            .0,
        200,
        "password session retained"
    );
    state.db.close().await;
}

#[tokio::test]
async fn database_pinned_workspace_expiry_rls_and_no_cross_org_key_leak() {
    let _lock = crate::rls_tests::DB_LOCK.lock().await;
    let Some((state, p, owner, _)) = world().await else {
        eprintln!("SKIPPED: DATABASE_URL unset");
        return;
    };
    let b = Uuid::parse_str(USER_B).unwrap();
    let org_b = Uuid::parse_str(ORG_B).unwrap();
    sqlx::query("INSERT INTO org_members(org_id,user_id,role,wrapped_ork,ork_generation) VALUES($1,$2,'member',NULL,1)")
        .bind(p.org_id).bind(b).execute(&state.db).await.unwrap();
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/org/oidc/bindings",
            Some(&owner),
            Some(json!({"user_id":b,"subject":"b-in-a"}))
        )
        .await
        .0,
        200
    );
    sqlx::query("UPDATE org_oidc SET enabled=true WHERE org_id=$1")
        .bind(p.org_id)
        .execute(&state.db)
        .await
        .unwrap();
    let flow = ready(&state, &p, "b-in-a");
    let (code, session) = request(
        state.clone(),
        "POST",
        "/v1/auth/oidc/finish",
        None,
        Some(json!({"id":flow.id,"proof":flow.proof})),
    )
    .await;
    assert_eq!(code, 200, "{session}");
    let sso = session["token"].as_str().unwrap();
    let (code, me) = request(state.clone(), "GET", "/v1/me", Some(sso), None).await;
    assert_eq!(code, 200);
    assert_eq!(me["org_id"], p.org_id.to_string());
    assert_eq!(me["has_org_key"], false);
    let keys = request(state.clone(), "GET", "/v1/me/keys", Some(sso), None)
        .await
        .1;
    assert!(
        keys["wrapped_ork"].is_null(),
        "must not return member's key from other workspace"
    );
    let list = request(state.clone(), "GET", "/v1/projects", Some(sso), None).await;
    assert_eq!(list.0, 200);
    assert!(list.1.as_array().unwrap().is_empty());
    let mut conn = state.db.acquire().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id',$1,false),set_config('app.org_id',$2,false)")
        .bind(b.to_string())
        .bind(p.org_id.to_string())
        .execute(&mut *conn)
        .await
        .unwrap();
    let (allowed,): (bool,) = sqlx::query_as("SELECT user_in_org($1)")
        .bind(org_b)
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert!(!allowed, "RLS excludes other membership");
    drop(conn);
    sqlx::query(
        "UPDATE sessions SET oidc_expires_at=now()-interval '1 second' WHERE token_hash=$1",
    )
    .bind(crate::auth::hash_token(sso))
    .execute(&state.db)
    .await
    .unwrap();
    assert_eq!(
        request(state.clone(), "GET", "/v1/me", Some(sso), None)
            .await
            .0,
        401,
        "sliding idle expiry cannot extend IdP expiry"
    );
    let flow = ready(&state, &p, "b-in-a");
    sqlx::query("UPDATE org_oidc SET revision=$2 WHERE org_id=$1")
        .bind(p.org_id)
        .bind(Uuid::now_v7())
        .execute(&state.db)
        .await
        .unwrap();
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/auth/oidc/finish",
            None,
            Some(json!({"id":flow.id,"proof":flow.proof}))
        )
        .await
        .0,
        403,
        "configuration change invalidates outstanding proof"
    );
    state.db.close().await;
}

#[tokio::test]
async fn database_sso_preserves_required_totp_and_revokes_unfinished_challenges() {
    let _lock = crate::rls_tests::DB_LOCK.lock().await;
    let Some((state, p, owner, _)) = world().await else {
        eprintln!("SKIPPED: DATABASE_URL unset");
        return;
    };
    let user = Uuid::parse_str(crate::rls_tests::USER_A).unwrap();
    let (_, binding) = request(
        state.clone(),
        "POST",
        "/v1/org/oidc/bindings",
        Some(&owner),
        Some(json!({"user_id":user,"subject":"totp-member"})),
    )
    .await;
    let secret = vec![42u8; 20];
    sqlx::query("UPDATE users SET totp_secret=$2,totp_enabled_at=now() WHERE id=$1")
        .bind(user)
        .bind(&secret)
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE organizations SET security='{\"second_factor\":\"always\"}'::jsonb WHERE id=$1",
    )
    .bind(p.org_id)
    .execute(&state.db)
    .await
    .unwrap();
    sqlx::query("UPDATE org_oidc SET enabled=true WHERE org_id=$1")
        .bind(p.org_id)
        .execute(&state.db)
        .await
        .unwrap();
    let start = ready(&state, &p, "totp-member");
    let (code, challenge) = request(
        state.clone(),
        "POST",
        "/v1/auth/oidc/finish",
        None,
        Some(json!({"id":start.id,"proof":start.proof})),
    )
    .await;
    assert_eq!(code, 200);
    assert_eq!(challenge["second_factor"], "totp");
    assert!(challenge.get("token").is_none());
    let (code, _) = request(
        state.clone(),
        "POST",
        "/v1/auth/login/totp",
        None,
        Some(json!({"challenge":challenge["challenge"],"code":"invalid"})),
    )
    .await;
    assert_eq!(code, 401);
    let generator = fury_shared::totp::Totp {
        secret,
        digits: 6,
        period: 30,
        algorithm: fury_shared::totp::Algorithm::Sha1,
        label: None,
        issuer: None,
    };
    let current = generator.code_at(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    );
    let answer = json!({"challenge":challenge["challenge"],"code":current});
    let (code, session) = request(
        state.clone(),
        "POST",
        "/v1/auth/login/totp",
        None,
        Some(answer.clone()),
    )
    .await;
    assert_eq!(code, 200, "{session}");
    assert_eq!(session["org_id"], p.org_id.to_string());
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/auth/login/totp",
            None,
            Some(answer)
        )
        .await
        .0,
        401,
        "one-time factor challenge"
    );
    let next = ready(&state, &p, "totp-member");
    let challenge = request(
        state.clone(),
        "POST",
        "/v1/auth/oidc/finish",
        None,
        Some(json!({"id":next.id,"proof":next.proof})),
    )
    .await
    .1;
    assert_eq!(
        request(
            state.clone(),
            "DELETE",
            &format!("/v1/org/oidc/bindings/{}", binding["id"].as_str().unwrap()),
            Some(&owner),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/auth/login/totp",
            None,
            Some(json!({"challenge":challenge["challenge"],"code":current}))
        )
        .await
        .0,
        401,
        "unbind invalidates pending second factor"
    );
    assert_eq!(
        request(
            state.clone(),
            "GET",
            "/v1/me",
            Some(session["token"].as_str().unwrap()),
            None
        )
        .await
        .0,
        401
    );
    state.db.close().await;
}
