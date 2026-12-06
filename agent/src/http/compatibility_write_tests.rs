// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use futures_util::FutureExt;
use serde_json::json;

#[allow(clippy::await_holding_lock)]
async fn write_fixture<F, Fut>(tag: &str, test: F)
where
    F: FnOnce(std::sync::Arc<crate::ipc::Agent>, sqlx::SqlitePool) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let _env = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _home = TestHome::new(tag);
    let agent = crate::ipc::Agent::new().await.unwrap();
    let db = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(crate::paths::db_path()),
    )
    .await
    .unwrap();
    let result = std::panic::AssertUnwindSafe(test(agent.clone(), db.clone()))
        .catch_unwind()
        .await;
    db.close().await;
    agent.close_for_tests().await;
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}

async fn counts(db: &sqlx::SqlitePool) -> (i64, i64, i64) {
    sqlx::query_as("SELECT (SELECT count(*) FROM profiles),(SELECT count(*) FROM proxies),(SELECT count(*) FROM credentials)")
        .fetch_one(db).await.unwrap()
}

fn complete_input(group: &str) -> serde_json::Value {
    json!({"name":"Atomic account", "group_id":group, "domain_name":"account.example",
        "username":"ACCOUNT_USER_FIXTURE", "password":"ACCOUNT_SECRET_FIXTURE",
        "email":"mail@example.invalid", "email_password":"EMAIL_SECRET_FIXTURE", "fakey":"JBSWY3DPEHPK3PXP",
        "user_proxy_config":{"proxy_type":"http","proxy_host":"gateway.example","proxy_port":"8080",
            "proxy_user":"PROXY_USER_FIXTURE","proxy_password":"PROXY_SECRET_FIXTURE"}})
}

#[test]
fn compatibility_create_update_inputs_never_ignore_wrong_fields_aliases_or_nulls() {
    use compatibility::{Command, Resource};
    for body in [
        json!({"user_id":"old"}),
        json!({"name":null}),
        json!({"password":null}),
        json!({"force":true}),
        json!({"name":"bad\nname"}),
        json!({"email_password":"one","emailPassword":"two"}),
        json!({"fakey":"one","twofa":"two"}),
        json!({"fingerprint_config":{"screen_resolution":"1920_1080_extra"}}),
        json!({"fingerprint_config":{"screen_resolution":"0_1080"}}),
        json!({"fingerprint_config":{"script":"ignored"}}),
        json!({"engine":"other"}),
        json!({"chromium_runtime":"cloakbrowser"}),
        json!({"user_proxy_config":{}}),
        json!({"user_proxy_config":{"proxy_host":"proxy.example","proxy_port":0}}),
        json!({"user_proxy_config":{"proxy_host":"proxy.example","proxy_port":8080,"proxy_type":null}}),
        json!({"user_proxy_config":{"proxy_soft":"no_proxy","proxy_host":"ignored.example"}}),
        json!({"user_proxy_config":{"proxy_host":"proxy.example/path","proxy_port":8080}}),
    ] {
        assert!(Command::parse(&Resource::Create, body, "").is_err());
    }
    for body in [
        json!({}),
        json!({"user_id":"a"}),
        json!({"user_id":"a","name":" "}),
        json!({"user_id":"a","password":null}),
        json!({"user_id":"a","name":"ok","group_id":"0"}),
        json!({"user_id":"a","engine":"firefox"}),
        json!({"user_id":"a","fp_seed":3}),
    ] {
        assert!(Command::parse(&Resource::Update, body, "").is_err());
    }
    let plain = Command::parse(&Resource::Create, json!({}), "").unwrap();
    assert_eq!(plain.required_scopes(), vec!["profiles:write"]);
    assert!(!plain.private_digest());
    let login = Command::parse(&Resource::Create, json!({"password":""}), "").unwrap();
    assert!(login.required_scopes().contains(&"credentials:write"));
    assert!(login.private_digest());
    assert!(Command::parse(&Resource::Create, json!({}), "force=1").is_err());
}

#[tokio::test]
async fn compatibility_create_update_share_native_data_and_keep_blind_patch_authority_narrow() {
    write_fixture("http-write-roundtrip", |agent,db| async move {
        let token=create_token(&agent,"full writer",&["profiles:read","profiles:write","credentials:write","proxies:write","profile-groups:write"]).await;
        let narrow=create_token(&agent,"profile writer",&["profiles:write"]).await;
        let snapshot=agent.dispatch_public("profileGroups.list",json!({})).await.unwrap();
        let group=agent.dispatch_public("profileGroups.edit",json!({"edit":{"expected_revision":snapshot["revision"],"change":{"action":"create","name":"API accounts"}}})).await.unwrap()["groups"][0]["id"].as_str().unwrap().to_owned();
        let input=complete_input(&group);let headers=[("Idempotency-Key","complete-create")];
        let before=counts(&db).await;
        assert!(request(agent.clone(),"POST","/api/v1/user/create",&narrow,Some(input.clone()),&headers).await.starts_with("HTTP/1.1 403"));
        assert_eq!(counts(&db).await,before);
        let created=request(agent.clone(),"POST","/api/v1/user/create",&token,Some(input.clone()),&headers).await;
        assert!(created.starts_with("HTTP/1.1 200"),"Creation must use the native bundle transaction");
        let receipt=response_body(&created);let id=receipt["data"]["id"].as_str().unwrap();
        let etag=receipt["data"]["etag"].as_str().unwrap();
        assert_eq!(counts(&db).await,(before.0+1,before.1+1,before.2+2));
        for marker in ["ACCOUNT_USER_FIXTURE","ACCOUNT_SECRET_FIXTURE","EMAIL_SECRET_FIXTURE","PROXY_SECRET_FIXTURE","JBSWY3DPEHPK3PXP"] {assert!(!created.contains(marker));}
        let original=agent.dispatch_public("profiles.get",json!({"id":id})).await.unwrap();
        assert!(!original["persona_id"].as_str().unwrap().starts_with("android-"));
        assert_ne!(original["fp_seed"],0);assert!(!original["allow_no_proxy"].as_bool().unwrap());
        let credentials=agent.dispatch_public("credentials.list",json!({"profile_id":id})).await.unwrap();
        assert_eq!(credentials.as_array().unwrap().len(),2);
        assert!(credentials.as_array().unwrap().iter().any(|c|c["label"]=="Account"&&c["username"]=="ACCOUNT_USER_FIXTURE"&&c["password"]=="ACCOUNT_SECRET_FIXTURE"&&c["totp"].as_str().unwrap().starts_with("otpauth://")));
        let group_snapshot=agent.dispatch_public("profileGroups.list",json!({})).await.unwrap();
        assert!(group_snapshot["members"].as_array().unwrap().iter().any(|m|m["profile_id"]==id&&m["group_id"]==group));
        agent.dispatch_public("credentials.upsert",json!({"profile_id":id,"label":"Extra manual login","username":"extra","password":"EXTRA_SECRET_FIXTURE"})).await.unwrap();
        let patch=json!({"user_id":id,"username":"Changed account user"});
        assert!(request(agent.clone(),"POST","/api/v1/user/update",&token,Some(patch.clone()),&[("Idempotency-Key","missing-version")]).await.starts_with("HTTP/1.1 428"));
        let updated=request(agent.clone(),"POST","/api/v1/user/update",&token,Some(patch),&[("Idempotency-Key","patch-account"),("If-Match",etag)]).await;
        assert!(updated.starts_with("HTTP/1.1 200"));
        let after=agent.dispatch_public("profiles.get",json!({"id":id})).await.unwrap();
        assert_eq!(after,original,"Credential edits never replace the fingerprint/configuration");
        let credentials=agent.dispatch_public("credentials.list",json!({"profile_id":id})).await.unwrap();
        assert_eq!(credentials.as_array().unwrap().len(),3);
        assert!(credentials.as_array().unwrap().iter().any(|c|c["username"]=="Changed account user"&&c["password"]=="ACCOUNT_SECRET_FIXTURE"&&c["site"]=="account.example"));
        assert!(credentials.as_array().unwrap().iter().any(|c|c["label"]=="Extra manual login"&&c["password"]=="EXTRA_SECRET_FIXTURE"));
        let rename=json!({"user_id":id,"name":"Renamed without login access"});
        assert!(request(agent.clone(),"POST","/api/v1/user/update",&narrow,Some(rename.clone()),&[("Idempotency-Key","rename"),("If-Match",etag)]).await.starts_with("HTTP/1.1 200"));
        assert!(request(agent.clone(),"POST","/api/v1/user/update",&token,Some(rename),&[("Idempotency-Key","stale-version"),("If-Match",etag)]).await.starts_with("HTTP/1.1 409"));
        let read=get(agent.clone(),&format!("/v1/profiles/{id}"),&token).await;
        let current=response_header(&read,"etag").unwrap();
        assert!(!read.contains("PROXY_SECRET_FIXTURE"));
        let clear=json!({"user_id":id,"password":"","fakey":"","emailPassword":""});
        assert!(request(agent.clone(),"POST","/api/v1/user/update",&token,Some(clear),&[("Idempotency-Key","clear-fields"),("If-Match",current)]).await.starts_with("HTTP/1.1 200"));
        let credentials=agent.dispatch_public("credentials.list",json!({"profile_id":id})).await.unwrap();
        assert!(credentials.as_array().unwrap().iter().filter(|c|c["id"].as_str().unwrap().starts_with("api-")).all(|c|c["password"].is_null()&&c["totp"].is_null()));
        assert_eq!(response_body(&request(agent.clone(),"POST","/api/v1/user/create",&token,Some(input.clone()),&headers).await),receipt);
        assert!(request(agent.clone(),"POST","/api/v1/user/create",&token,Some(json!({"name":"changed"})),&headers).await.starts_with("HTTP/1.1 409"));
        let raw:Vec<(String,Option<String>,Option<String>)>=sqlx::query_as("SELECT id,password,totp FROM credentials").fetch_all(&db).await.unwrap();
        assert!(raw.iter().flat_map(|(_,p,t)|[p,t]).flatten().all(|s|s.starts_with("fury:v1:")));
        let receipts:Vec<String>=sqlx::query_scalar("SELECT response_body FROM api_idempotency").fetch_all(&db).await.unwrap();
        assert!(receipts.iter().all(|r|!["ACCOUNT_SECRET_FIXTURE","EMAIL_SECRET_FIXTURE","PROXY_SECRET_FIXTURE"].iter().any(|s|r.contains(s))));
        let payload_hash:String=sqlx::query_scalar("SELECT payload_hash FROM api_idempotency WHERE request_key='complete-create'").fetch_one(&db).await.unwrap();
        assert_ne!(payload_hash,sha256_hex(&serde_json::to_vec(&json!({"method":"POST","path":"/api/v1/user/create","query":"","body":input})).unwrap()),"Credential payloads have a vault-keyed durable digest, not an offline password oracle");
    }).await;
}

#[tokio::test]
async fn compatibility_create_update_roll_back_actual_sql_failures_and_coalesce_retries() {
    write_fixture("http-write-rollback", |agent,db| async move {
        let token=create_token(&agent,"bundle writer",&["profiles:read","profiles:write","credentials:write","proxies:write","profile-groups:write"]).await;
        let before=counts(&db).await;
        let payload=complete_input("0");
        for (n,trigger) in [
            "CREATE TRIGGER fixture_write_fail BEFORE INSERT ON proxies BEGIN SELECT RAISE(ABORT,'PRIVATE_PROXY_FAILURE'); END",
            "CREATE TRIGGER fixture_write_fail BEFORE INSERT ON profiles BEGIN SELECT RAISE(ABORT,'PRIVATE_PROFILE_FAILURE'); END",
            "CREATE TRIGGER fixture_write_fail BEFORE INSERT ON credentials WHEN NEW.label='Email' BEGIN SELECT RAISE(ABORT,'PRIVATE_EMAIL_FAILURE'); END",
        ].iter().enumerate() {
            sqlx::raw_sql(*trigger).execute(&db).await.unwrap();
            let key=format!("failed-{n}");
            let result=request(agent.clone(),"POST","/api/v1/user/create",&token,Some(payload.clone()),&[("Idempotency-Key",&key)]).await;
            assert!(result.starts_with("HTTP/1.1 500"));assert!(!result.contains("PRIVATE_"));assert_eq!(counts(&db).await,before);
            sqlx::raw_sql("DROP TRIGGER fixture_write_fail").execute(&db).await.unwrap();
            let left:i64=sqlx::query_scalar("SELECT count(*) FROM sqlite_master WHERE type='trigger' AND name='fixture_write_fail'").fetch_one(&db).await.unwrap();
            assert_eq!(left,0,"Failure trigger {n} must really be gone before testing another write stage");
        }
        let mut invalid_totp=payload.clone();invalid_totp["fakey"]=json!("not-a-valid-secret!");
        assert!(!request(agent.clone(),"POST","/api/v1/user/create",&token,Some(invalid_totp),&[("Idempotency-Key","bad-totp")]).await.starts_with("HTTP/1.1 200"));
        assert_eq!(counts(&db).await,before);
        let mut missing_group=payload.clone();missing_group["group_id"]=json!("unknown-group");
        assert!(request(agent.clone(),"POST","/api/v1/user/create",&token,Some(missing_group),&[("Idempotency-Key","bad-group")]).await.starts_with("HTTP/1.1 409"));
        assert_eq!(counts(&db).await,before);
        let headers=[("Idempotency-Key","parallel-create")];
        let (a,b)=tokio::join!(request(agent.clone(),"POST","/api/v1/user/create",&token,Some(payload.clone()),&headers),request(agent.clone(),"POST","/api/v1/user/create",&token,Some(payload.clone()),&headers));
        assert!([&a,&b].iter().all(|r|r.starts_with("HTTP/1.1 200")||r.starts_with("HTTP/1.1 409")));
        let receipt=response_body(&request(agent.clone(),"POST","/api/v1/user/create",&token,Some(payload.clone()),&headers).await);
        let id=receipt["data"]["id"].as_str().unwrap();let etag=receipt["data"]["etag"].as_str().unwrap();
        assert_eq!(counts(&db).await,(before.0+1,before.1+1,before.2+2));
        let original=agent.dispatch_public("profiles.get",json!({"id":id})).await.unwrap();
        sqlx::raw_sql("CREATE TRIGGER fixture_write_fail BEFORE UPDATE ON credentials WHEN NEW.label='Email' BEGIN SELECT RAISE(ABORT,'PRIVATE_UPDATE_FAILURE'); END").execute(&db).await.unwrap();
        let changed=json!({"user_id":id,"name":"Must roll back","password":"CHANGED_SECRET_FIXTURE","email_password":"CHANGED_MAIL_FIXTURE","user_proxy_config":{"proxy_host":"new.example","proxy_port":8081}});
        let failed=request(agent.clone(),"POST","/api/v1/user/update",&token,Some(changed),&[("Idempotency-Key","rollback-update"),("If-Match",etag)]).await;
        assert!(failed.starts_with("HTTP/1.1 500"));assert!(!failed.contains("PRIVATE_UPDATE_FAILURE"));
        assert_eq!(agent.dispatch_public("profiles.get",json!({"id":id})).await.unwrap(),original);
        assert_eq!(counts(&db).await,(before.0+1,before.1+1,before.2+2));
        sqlx::raw_sql("DROP TRIGGER fixture_write_fail").execute(&db).await.unwrap();
        agent.dispatch_public("profiles.delete",json!({"id":id})).await.unwrap();
        assert_eq!(response_body(&request(agent.clone(),"POST","/api/v1/user/create",&token,Some(payload),&headers).await),receipt);
        assert!(agent.dispatch_public("profiles.get",json!({"id":id})).await.unwrap().is_null(),"Old create receipt never resurrects a deleted environment");
    }).await;
}
