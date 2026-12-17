// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use compatibility::{Command, Resource};
use serde_json::{json, Value};

fn preview() -> Value {
    json!({"profile_id":["a","b"],"origin":"https://site.example","type":["local_storage","indexed_db"],"action":"preview"})
}
fn confirmation() -> Value {
    let mut body = preview();
    body["action"] = json!("confirm");
    body["ack"] = json!(true);
    body["plans"] = json!(["a","b"].map(|id| json!({"profile_id":id,
        "request_id":uuid::Uuid::now_v7().to_string(),
        "token":{"expires_at":42,"version":"opaque","signature":"opaque"}})));
    body
}
fn parse(body: Value) -> anyhow::Result<Command> { Command::parse(&Resource::DeleteCache, body, "") }

#[test]
fn compatibility_cache_requires_complete_explicit_scope_and_whole_batch_confirmation() {
    assert!(!parse(preview()).unwrap().mutates());
    assert!(parse(confirmation()).unwrap().mutates());
    for kind in ["local_storage", "indexed_db", "cache_storage", "http_cache"] {
        let mut body = preview();
        body["profile_id"] = json!("a");
        body["type"] = json!(kind);
        assert!(parse(body).is_ok());
    }
    let mut invalid = Vec::new();
    for (key, value) in [
        ("profile_id",json!([])),("profile_id",json!(["a","a"])),
        ("profile_id",json!(["a","../other"])),("profile_id",json!(vec!["a";101])),
        ("type",json!([])),("type",json!(["local_storage","local_storage"])),
        ("type",json!(["local_storage","cookies"])),("type",json!("image_file")),
        ("type",json!("all")),("type",json!(null)),("action",json!("delete")),
        ("origin",json!("https://site.example/path")),("origin",json!("https://site.example/?q=secret")),
        ("origin",json!("https://site.example/#fragment")),("origin",json!("file:///tmp/cache")),
        ("origin",json!("https://user:secret@site.example")),("ack",json!(true)),
        ("start_if_closed",json!(true)),("cookies",json!(true)),("server",json!({"token":"other"})),
    ] { let mut body=preview(); body[key]=value; invalid.push(body); }
    for key in ["profile_id","origin","type","action"] {
        let mut body=preview(); body.as_object_mut().unwrap().remove(key); invalid.push(body);
    }
    for (key, value) in [("ack",json!(false)),("plans",json!([]))] {
        let mut body=confirmation(); body[key]=value; invalid.push(body);
    }
    for (key, value) in [("profile_id",json!("a")),("profile_id",json!("outside")),
        ("request_id",json!("not-a-uuid")),("token",json!({})),
        ("token",json!({"expires_at":42,"version":"opaque","signature":"opaque","extra":true})),
        ("extra",json!(true))] {
        let mut body=confirmation(); body["plans"][1][key]=value; invalid.push(body);
    }
    let mut duplicate=confirmation(); duplicate["plans"][1]["request_id"]=duplicate["plans"][0]["request_id"].clone(); invalid.push(duplicate);
    for body in invalid { assert!(parse(body).is_err(), "Malformed selection/confirmation must be rejected before any execution"); }
    assert!(Command::parse(&Resource::DeleteCache,preview(),"origin=https://other.example").is_err());
    for scopes in [vec!["*".into()],vec!["profiles:write".into()],vec!["cookies:write".into()]] {
        assert!(!scope_allowed(&scopes,"sites:clear"));
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn compatibility_cache_closed_batches_are_read_only_precise_and_replay_safe() {
    let _guard=crate::ENV.lock().unwrap_or_else(|e|e.into_inner());
    let _home=TestHome::new("http-compat-cache");
    let agent=crate::ipc::Agent::new().await.unwrap();
    use futures_util::FutureExt;
    let result=std::panic::AssertUnwindSafe(async {
        let issued=agent.dispatch_public("localApi.tokens.create",json!({"name":"cache adapter","scopes":["sites:clear"]})).await.unwrap();
        let token=issued["token"].as_str().unwrap();
        let legacy=rotate_legacy_token().unwrap();
        let path="/api/v2/browser-profile/delete-cache";
        assert!(request(agent.clone(),"POST",path,&legacy,Some(preview()),&[]).await.starts_with("HTTP/1.1 403"));
        let persona=agent.dispatch_public("personas.list",json!({})).await.unwrap()[0]["id"].as_str().unwrap().to_owned();
        let mut ids=Vec::new();
        for name in ["Cache A","Cache B"] {
            ids.push(agent.dispatch_public("profiles.upsert",profile_input(name,&persona,None)).await.unwrap()["id"].as_str().unwrap().to_owned());
        }
        let mut body=preview(); body["profile_id"]=json!(ids);
        let reply=request(agent.clone(),"POST",path,token,Some(body.clone()),&[("Idempotency-Key","preview-does-not-cache")]).await;
        assert!(reply.starts_with("HTTP/1.1 200"));
        let result=response_body(&reply);
        assert_eq!(result["data"]["state"],"blocked");
        let rows=result["data"]["results"].as_array().unwrap();
        assert_eq!(rows.len(),2);
        for (row,id) in rows.iter().zip(&ids) {
            assert_eq!(row["profile_id"],*id);
            assert_eq!(row["code"],"api.startRequired");
            assert_eq!(row["status"],409);
            assert!(!crate::paths::profile_dir(id).exists());
        }
        // Reusing even a caller-supplied preview key observes the current input.
        body["origin"]=json!("https://other.example");
        assert!(request(agent.clone(),"POST",path,token,Some(body),&[("Idempotency-Key","preview-does-not-cache")]).await.starts_with("HTTP/1.1 200"));
        let mut apply=confirmation(); apply["profile_id"]=json!(ids);
        for (n,id) in ids.iter().enumerate() {apply["plans"][n]["profile_id"]=json!(id);}
        assert!(request(agent.clone(),"POST",path,token,Some(apply.clone()),&[]).await.starts_with("HTTP/1.1 400"));
        let headers=[("Idempotency-Key","closed-cache-confirm")];
        let reply=request(agent.clone(),"POST",path,token,Some(apply.clone()),&headers).await;
        assert_eq!(response_body(&reply)["data"]["state"],"failed");
        assert_eq!(response_body(&request(agent.clone(),"POST",path,token,Some(apply.clone()),&headers).await),response_body(&reply));
        apply["origin"]=json!("https://different.example");
        assert!(request(agent.clone(),"POST",path,token,Some(apply.clone()),&headers).await.starts_with("HTTP/1.1 409"));
        assert!(agent.dispatch_public("status",json!({})).await.unwrap()["running"].as_array().unwrap().is_empty());
        agent.dispatch_public("localApi.tokens.revoke",json!({"id":issued["id"]})).await.unwrap();
        assert!(request(agent.clone(),"POST",path,token,Some(apply),&headers).await.starts_with("HTTP/1.1 401"));
    }).catch_unwind().await;
    agent.close_for_tests().await;
    if let Err(error)=result { std::panic::resume_unwind(error) }
}
