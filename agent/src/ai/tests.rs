// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;

async fn fixture() -> (crate::tmp::TempDir, Store, Hub) {
    let root = crate::tmp::TempDir::new("ai-service-test");
    let store = Store::open_for_tests(&root.join("fury.db")).await.unwrap();
    (root, store, Hub::default())
}

fn save(id: &str, revision: u64, endpoint: &str) -> Save {
    Save {
        id: id.into(),
        expected_revision: revision,
        name: "Local fixture".into(),
        base_url: endpoint.into(),
        model: "fixture".into(),
        key: None,
        clear_key: false,
        ack_remote: false,
        timeout_secs: 5,
    }
}

fn receipt(id: &str, owner: &str, connection: &Connection, state: &str) -> Receipt {
    Receipt {
        request_id: id.into(),
        source: "local".into(),
        operator: owner.into(),
        connection_id: connection.id.clone(),
        revision: connection.revision,
        model: connection.model.clone(),
        signature: "fixture".into(),
        created_at: now(),
        state: state.into(),
        code: None,
        retry_after_secs: None,
        steps: 0,
        finish: None,
        tools: vec![],
    }
}

#[test]
fn endpoint_contract_requires_literal_local_or_explicit_https() {
    assert_eq!(
        base_url("http://127.0.0.1:12000/v1", false).unwrap(),
        "http://127.0.0.1:12000/v1/"
    );
    assert!(base_url("http://[::1]:12000/v1", false).is_ok());
    assert!(base_url("https://model.example/v1", true).is_ok());
    for endpoint in [
        "https://model.example/v1",
        "http://localhost/v1",
        "http://192.168.1.1/v1",
        "https://user:password@model.example/v1",
        "https://model.example/v1?key=value",
        "https://model.example/v1#token",
        "file:///model",
        "http://127.0.0.1:0/v1",
    ] {
        assert!(base_url(endpoint, false).is_err(), "{endpoint}");
    }
}

#[test]
fn streaming_redaction_withholds_secret_prefixes() {
    let key = "秘密_KEY_123456";
    for (end, _) in key.char_indices().skip(1) {
        assert_eq!(
            visible_text(&format!("hello {}", &key[..end]), key, false),
            "hello "
        );
    }
    assert_eq!(
        visible_text(&format!("hello {key}!"), key, false),
        "hello [redacted]!"
    );
    assert_eq!(visible_text("hello", key, true), "hello");
    assert_eq!(visible_text("ababab", "ababab", false), "[redacted]");
}

#[tokio::test]
async fn connection_cas_revoke_and_new_endpoint_clear_old_key() {
    let (root, store, hub) = fixture().await;
    let id = uuid::Uuid::now_v7().to_string();
    let mut input = save(&id, 0, "http://127.0.0.1:12000/v1");
    input.key = Some("FIXTURE_PRIVATE_KEY".into());
    let saved = hub.save(&store, input).await.unwrap();
    assert_eq!(saved["has_key"], true);
    assert!(!saved.to_string().contains("FIXTURE_PRIVATE_KEY"));
    assert!(hub
        .save(&store, save(&id, 0, "http://127.0.0.1:12000/v1"))
        .await
        .is_err());
    let connection = hub
        .inner
        .lock()
        .await
        .connection(&id, saved["revision"].as_u64().unwrap())
        .unwrap();
    let request = uuid::Uuid::now_v7().to_string();
    {
        let mut inner = hub.inner.lock().await;
        let mut disk = inner.disk().clone();
        disk.receipts.push(receipt(
            &request,
            &disk.owner,
            &connection,
            "awaiting_confirmation",
        ));
        inner.commit(&store, disk).await.unwrap();
    }
    let saved = hub
        .save(
            &store,
            save(&id, connection.revision, "http://127.0.0.1:12001/v1"),
        )
        .await
        .unwrap();
    assert_eq!(saved["has_key"], false);
    assert_eq!(
        hub.inner.lock().await.view(&request).unwrap()["state"],
        "cancelled"
    );
    hub.remove(
        &store,
        Remove {
            id: id.clone(),
            expected_revision: saved["revision"].as_u64().unwrap(),
            ack: true,
        },
    )
    .await
    .unwrap();
    let recreated = hub
        .save(&store, save(&id, 0, "http://127.0.0.1:12000/v1"))
        .await
        .unwrap();
    assert!(recreated["revision"].as_u64().unwrap() > saved["revision"].as_u64().unwrap());
    assert!(hub
        .inner
        .lock()
        .await
        .connection(&id, connection.revision)
        .is_err());
    drop(hub);
    store.close_for_tests().await;
    root.close().await;
}

#[tokio::test]
async fn interrupted_receipts_are_unknown_without_content_or_replay() {
    let (root, store, hub) = fixture().await;
    let id = uuid::Uuid::now_v7().to_string();
    let saved = hub
        .save(&store, save(&id, 0, "http://127.0.0.1:12000/v1"))
        .await
        .unwrap();
    let mut inner = hub.inner.lock().await;
    let connection = inner
        .connection(&id, saved["revision"].as_u64().unwrap())
        .unwrap();
    let request = uuid::Uuid::now_v7().to_string();
    let mut disk = inner.disk().clone();
    let mut item = receipt(&request, &disk.owner, &connection, "executing");
    item.tools.push(ToolReceipt {
        confirmation_id: uuid::Uuid::now_v7().to_string(),
        name: "fury_status".into(),
        arguments_digest: "digest".into(),
        state: "executing".into(),
        result_digest: None,
    });
    disk.receipts.push(item);
    inner.commit(&store, disk).await.unwrap();
    drop(inner);
    drop(hub);
    let hub = Hub::default();
    let mut inner = hub.inner.lock().await;
    inner.load(&store).await.unwrap();
    let view = inner.view(&request).unwrap();
    assert_eq!(view["state"], "unknown");
    assert_eq!(view["tools"][0]["state"], "unknown");
    assert_eq!(view["content_retained"], false);
    assert_eq!(view["text"], "");
    assert!(inner.live.is_empty());
    drop(inner);
    drop(hub);
    store.close_for_tests().await;
    root.close().await;
}

#[test]
fn only_existing_bounded_tools_and_schema_are_offered() {
    let hub = Hub::default();
    for tool in hub.tools(&[]).unwrap() {
        let name = tool["name"].as_str().unwrap();
        assert!(MODEL_TOOLS.contains(&name));
    }
    for name in [
        "shell",
        "fury_read_har",
        "fury_use_upload_grant",
        "call_any_method",
    ] {
        assert!(hub.tools(&[name.into()]).is_err());
    }
    assert!(hub
        .tools(&["fury_status".into(), "fury_status".into()])
        .is_err());
    assert!(crate::mcp::validate_tool_arguments("fury_status", &json!({"extra":true})).is_err());
}

#[tokio::test]
async fn cancellation_before_wait_is_observed_without_lost_wakeup() {
    let stop = Stop::default();
    stop.set();
    tokio::time::timeout(std::time::Duration::from_millis(100), stop.wait())
        .await
        .unwrap();
}

#[tokio::test]
async fn stopping_an_issued_tool_records_its_result_and_sends_no_followup() {
    let (root, store, hub) = fixture().await;
    let id = uuid::Uuid::now_v7().to_string();
    let saved = hub
        .save(&store, save(&id, 0, "http://127.0.0.1:12000/v1"))
        .await
        .unwrap();
    let request = uuid::Uuid::now_v7().to_string();
    let confirmation = uuid::Uuid::now_v7().to_string();
    {
        let mut inner = hub.inner.lock().await;
        let connection = inner
            .connection(&id, saved["revision"].as_u64().unwrap())
            .unwrap();
        let mut disk = inner.disk().clone();
        disk.receipts.push(receipt(
            &request,
            &disk.owner,
            &connection,
            "awaiting_confirmation",
        ));
        inner.commit(&store, disk).await.unwrap();
        let input = Start {
            request_id: request.clone(),
            connection_id: id,
            expected_revision: connection.revision,
            prompt: "Fixture".into(),
            tools: vec!["fury_status".into()],
            ack_send: true,
            max_tokens: 8,
            max_steps: 2,
        };
        inner.live.insert(
            request.clone(),
            Live {
                input,
                connection,
                messages: vec![],
                text: String::new(),
                pending: Some(Pending {
                    call: transport::Call {
                        id: "call_one".into(),
                        name: "fury_status".into(),
                        arguments: json!({}),
                    },
                    confirmation_id: confirmation.clone(),
                }),
                stop: Arc::new(Stop::default()),
                worker: false,
                text_complete: false,
            },
        );
    }
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let backend: Arc<crate::mcp::Backend> = {
        let entered = Arc::clone(&entered);
        let release = Arc::clone(&release);
        Arc::new(move |method, _| {
            let entered = Arc::clone(&entered);
            let release = Arc::clone(&release);
            Box::pin(async move {
                assert_eq!(method, "status");
                entered.notify_one();
                release.notified().await;
                Ok(json!({"version":"fixture"}))
            })
        })
    };
    hub.confirm(
        &store,
        backend,
        Confirm {
            request_id: request.clone(),
            confirmation_id: confirmation,
            ack: true,
        },
    )
    .await
    .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), entered.notified())
        .await
        .unwrap();
    let stopped = hub
        .stop(
            &store,
            TurnId {
                request_id: request.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(stopped["state"], "stopping");
    assert_eq!(stopped["tools"][0]["state"], "executing");
    release.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let inner = hub.inner.lock().await;
            let view = inner.view(&request).unwrap();
            if view["state"] == "cancelled" {
                assert_eq!(view["tools"][0]["state"], "completed");
                assert!(!inner.live[&request].worker);
                break;
            }
            drop(inner);
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    drop(hub);
    store.close_for_tests().await;
    root.close().await;
}
