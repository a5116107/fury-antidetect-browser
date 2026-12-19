// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;

#[test]
fn page_events_round_trip_the_wire_shape() {
    let e: PageEvent = serde_json::from_str(
        r##"{"t":"click","x":10.5,"y":20,"button":0,"sel":"#login>button:nth-of-type(1)"}"##,
    )
    .unwrap();
    assert!(matches!(e, PageEvent::Click { button: 0, .. }));
    let k: PageEvent =
        serde_json::from_str(r#"{"t":"key","key":"a","code":"KeyA","mods":0,"text":"a"}"#).unwrap();
    assert!(matches!(k, PageEvent::Key { .. }));
    let w: PageEvent =
        serde_json::from_str(r#"{"t":"wheel","x":1,"y":2,"dx":0,"dy":120}"#).unwrap();
    assert!(matches!(w, PageEvent::Wheel { dy, .. } if dy == 120.0));
}

#[test]
fn special_keys_have_codes_and_letters_have_theirs() {
    assert_eq!(virtual_key("Enter"), 13);
    assert_eq!(virtual_key("a"), 65);
    assert_eq!(virtual_key("F13"), 0);
}

#[tokio::test]
async fn joining_the_same_live_member_does_not_replace_its_connection() {
    for bind in ["127.0.0.1:0", "[::1]:0"] {
        let listener = tokio::net::TcpListener::bind(bind).await.unwrap();
        let address = listener.local_addr().unwrap();
        let connections = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let count = connections.clone();
        let server = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                    while let Some(Ok(Message::Text(raw))) = ws.next().await {
                        let value: Value = serde_json::from_str(&raw).unwrap();
                        ws.send(Message::Text(
                            json!({"id":value["id"],"result":{}}).to_string(),
                        ))
                        .await
                        .unwrap();
                    }
                });
            }
        });
        let hub = Hub::new();
        let endpoint = format!("ws://{address}/devtools/browser/test");
        hub.join("PROFILE", "Fixture", &endpoint).await.unwrap();
        hub.join("PROFILE", "Fixture", &endpoint).await.unwrap();
        tokio::time::sleep(Duration::from_millis(40)).await;
        let observed = connections.load(std::sync::atomic::Ordering::Relaxed);
        let status = hub.status().await;
        hub.stop().await;
        server.abort();
        assert_eq!(
            observed, 1,
            "Rejoining a connected member must not create another controller"
        );
        assert_eq!(
            status.members.len(),
            1,
            "Old pump teardown must not remove the current member"
        );
    }
}

#[tokio::test]
async fn an_empty_hub_is_inactive() {
    let h = Hub::new();
    let s = h.status().await;
    assert!(!s.active);
    assert!(!s.typing);
}

struct Fixture {
    endpoint: String,
    traffic: Arc<Mutex<Vec<Value>>>,
    close: tokio::sync::broadcast::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn fixture(missing: bool) -> Fixture {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!(
        "ws://{}/devtools/browser/test",
        listener.local_addr().unwrap()
    );
    let traffic = Arc::new(Mutex::new(Vec::new()));
    let (close, _) = tokio::sync::broadcast::channel(4);
    let close_all = close.clone();
    let observed = traffic.clone();
    let task = tokio::spawn(async move {
        let mut tasks = tokio::task::JoinSet::new();
        while let Ok((stream, _)) = listener.accept().await {
            let mut stop = close_all.subscribe();
            let traffic = observed.clone();
            tasks.spawn(async move{
                let mut socket=tokio_tungstenite::accept_async(stream).await.unwrap();
                let mut bounds=json!({"left":0,"top":0,"width":800,"height":600});
                loop{tokio::select!{
                    _=stop.recv()=>break,
                    frame=socket.next()=>{
                        let Some(Ok(Message::Text(raw)))=frame else{break;};
                        let v:Value=serde_json::from_str(&raw).unwrap();
                        traffic.lock().await.push(v.clone());
                        let answer=match v["method"].as_str().unwrap_or(""){
                            "DOM.getDocument"=>json!({"root":{"nodeId":1}}),
                            "DOM.querySelectorAll"=>json!({"nodeIds":if missing||v["params"]["selector"]=="#missing"{vec![]}else if v["params"]["selector"]=="input"{vec![2,3]}else{vec![2]}}),
                            "DOM.describeNode"=>json!({"node":{"nodeName":"INPUT","attributes":["type","text","id","field"]}}),
                            "DOM.getBoxModel"=>json!({"model":{"width":200,"height":40,"content":[0,0,200,0,200,40,0,40]}}),
                            "DOM.resolveNode"=>json!({"object":{"objectId":"element"}}),
                            "Runtime.callFunctionOn"=>json!({"result":{"value":true}}),
                            "Browser.getWindowForTarget"=>json!({"windowId":1,"bounds":bounds}),
                            "Browser.setWindowBounds"=>{if v["params"]["bounds"].get("width").is_some(){bounds=v["params"]["bounds"].clone();}json!({})},
                            "Browser.getWindowBounds"=>{let mut actual=bounds.clone();actual["windowState"]=json!("normal");json!({"bounds":actual})},
                            _=>json!({}),
                        };
                        if v["method"]=="Input.insertText"&&v["params"]["text"]=="UNCERTAIN_SECRET"{continue;}
                        if socket.send(Message::Text(json!({"id":v["id"],"result":answer}).to_string())).await.is_err(){break;}
                        if v["method"]=="Target.setAutoAttach"{
                            let event=json!({"method":"Target.attachedToTarget","params":{"sessionId":"page","targetInfo":{"targetId":"target","type":"page","title":"Fixture"}}});
                            if socket.send(Message::Text(event.to_string())).await.is_err(){break;}
                        }
                    }
                }}
            });
        }
    });
    Fixture {
        endpoint,
        traffic,
        close,
        task,
    }
}
async fn ready(hub: &Hub, n: usize) -> Status {
    for _ in 0..80 {
        let s = hub.status().await;
        if s.members.iter().filter(|m| m.state == "ready").count() == n {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("The local CDP fixture did not attach")
}
#[test]
fn layout_and_selection_limits_are_total_and_keep_windows_in_work_area() {
    let area = Bounds {
        left: -1280,
        top: 0,
        width: 1280,
        height: 720,
    };
    for n in 1..=4 {
        let boxes = layout_plan("grid", area, n).unwrap();
        for b in boxes {
            assert!(b.width >= 360 && b.height >= 260);
            assert!(
                b.left >= area.left
                    && b.left + b.width as i32 <= 0
                    && b.top + b.height as i32 <= 720
            );
        }
    }
    assert!(layout_plan("columns", area, 4).is_err());
    assert!(layout_plan(
        "grid",
        Bounds {
            left: i32::MIN,
            ..area
        },
        2
    )
    .is_err());
    for ids in [
        json!([]),
        json!(["same", "same"]),
        json!(["id", 3]),
        json!(vec!["id"; 17]),
    ] {
        assert!(profile_ids(&ids, false).is_err());
    }
    for value in [
        "ws://127.0.0.1:123/devtools/browser/id",
        "ws://localhost:123/devtools/browser/id",
        "ws://[::1]:123/devtools/browser/id",
    ] {
        assert!(valid_endpoint(value), "Owned browser endpoint: {value}");
    }
    for value in [
        "ws://127.0.0.1.evil:123/devtools/browser/id",
        "ws://TOKEN@127.0.0.1:123/devtools/browser/id",
        "wss://127.0.0.1:123/devtools/browser/id",
        "ws://127.0.0.1:123/other",
        "ws://[::2]:123/devtools/browser/id",
        "ws://[::1].evil.invalid:123/devtools/browser/id",
        "ws://TOKEN@[::1]:123/devtools/browser/id",
        "ws://[::1]:123/devtools/browser/id?redirect=external",
        "ws://[::1]:123/devtools/browser/id#fragment",
    ] {
        assert!(!valid_endpoint(value));
    }
}
#[tokio::test]
async fn distribution_is_read_only_until_confirmed_and_idempotent_without_echoing_text() {
    let a = fixture(false).await;
    let b = fixture(true).await;
    let h = Hub::new();
    h.join("a", "A", &a.endpoint).await.unwrap();
    h.join("b", "B", &b.endpoint).await.unwrap();
    let status = ready(&h, 2).await;
    h.configure(&json!({"action":"pause","on":true,"revision":status.revision}))
        .await
        .unwrap();
    let revision = h.status().await.revision;
    let mut params = json!({"revision":revision,"selector":"#field","items":[{"profile_id":"a","text":"TOP_SECRET_A"},{"profile_id":"b","text":"TOP_SECRET_B"}]});
    let preview = h.distribute(&params).await.unwrap();
    assert_eq!(preview["results"][0]["ok"], true);
    assert_eq!(preview["results"][1]["ok"], false);
    assert!(!a
        .traffic
        .lock()
        .await
        .iter()
        .any(|v| v["method"] == "Input.insertText"));
    params["apply"] = json!(true);
    params["request_id"] = json!(uuid::Uuid::now_v7().to_string());
    let first = h.distribute(&params).await.unwrap();
    let second = h.distribute(&params).await.unwrap();
    assert_eq!(first, second);
    assert!(!first.to_string().contains("TOP_SECRET"));
    assert_eq!(
        a.traffic
            .lock()
            .await
            .iter()
            .filter(|v| v["method"] == "Input.insertText")
            .count(),
        1
    );
    assert!(!b
        .traffic
        .lock()
        .await
        .iter()
        .any(|v| v["method"] == "Input.insertText"));
    params["items"][0]["text"] = json!("CHANGED_SECRET");
    assert!(h.distribute(&params).await.is_err());
    h.stop().await;
}
#[tokio::test]
async fn queued_input_is_bounded_not_reported_successful_and_stop_aborts_consumers() {
    let a = fixture(false).await;
    let b = fixture(false).await;
    let h = Hub::new();
    h.join("a", "A", &a.endpoint).await.unwrap();
    h.join("b", "B", &b.endpoint).await.unwrap();
    let status = ready(&h, 2).await;
    h.configure(&json!({"action":"typing","on":true,"revision":status.revision}))
        .await
        .unwrap();
    for _ in 0..150 {
        h.fan_out(
            "a",
            Some("page"),
            PageEvent::Key {
                key: "x".into(),
                code: "KeyX".into(),
                mods: 0,
                text: "x".into(),
            },
        )
        .await;
    }
    let s = h.status().await;
    assert!(s.members.iter().all(|m| m.pending <= QUEUE + 1));
    assert_eq!(s.mirrored, 0);
    assert!(s.members.iter().any(|m| m.error == Some("mir.queueFull")));
    h.stop().await;
    let before = b.traffic.lock().await.len();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(b.traffic.lock().await.len(), before);
    assert!(!h.status().await.active);
}
#[tokio::test]
async fn disconnect_is_observable_and_old_generation_never_removes_reconnected_member() {
    let f = fixture(false).await;
    let h = Hub::new();
    h.join("a", "A", &f.endpoint).await.unwrap();
    ready(&h, 1).await;
    let old = h.members.lock().await["a"].generation;
    let _ = f.close.send(());
    for _ in 0..80 {
        if !h.status().await.members[0].connected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let lost = h.status().await;
    assert!(lost.active);
    assert!(!lost.members[0].connected);
    h.join("a", "A", &f.endpoint).await.unwrap();
    ready(&h, 1).await;
    h.lost("a", old, "mir.connection").await;
    assert!(h.status().await.members[0].connected);
    let revision = lost.revision;
    assert!(h.layout(&json!({"revision":revision,"mode":"grid","area":{"left":0,"top":0,"width":1280,"height":720},"apply":true})).await.is_err());
    h.stop().await;
}

#[tokio::test]
async fn native_window_state_is_not_an_unknown_area_request_field() {
    let a = fixture(false).await;
    let b = fixture(false).await;
    let h = Hub::new();
    h.join("a", "A", &a.endpoint).await.unwrap();
    h.join("b", "B", &b.endpoint).await.unwrap();
    let state = ready(&h, 2).await;
    let p = json!({"revision":state.revision,"mode":"grid","area":{"left":0,"top":0,"width":1280,"height":700},"apply":true});
    let result = h.layout(&p).await.unwrap();
    assert!(result["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["ok"] == true));
    let mut invalid = p.clone();
    invalid["area"]["unexpected"] = json!(1);
    assert!(h.layout(&invalid).await.is_err());
    h.stop().await;
}
#[tokio::test]
async fn uncertain_text_ack_is_review_only_and_receipt_does_not_resend() {
    let f = fixture(false).await;
    let h = Hub::new();
    h.join("a", "A", &f.endpoint).await.unwrap();
    let state = ready(&h, 1).await;
    h.configure(&json!({"action":"pause","on":true,"revision":state.revision}))
        .await
        .unwrap();
    let p = json!({"revision":h.status().await.revision,"selector":"#field","items":[{"profile_id":"a","text":"UNCERTAIN_SECRET"}],"apply":true,"request_id":uuid::Uuid::now_v7().to_string()});
    let result = h.distribute(&p).await.unwrap();
    assert_eq!(result["results"][0]["code"], "mir.review");
    assert!(!result.to_string().contains("SECRET"));
    assert_eq!(h.distribute(&p).await.unwrap(), result);
    assert_eq!(
        f.traffic
            .lock()
            .await
            .iter()
            .filter(|r| r["method"] == "Input.insertText")
            .count(),
        1
    );
    h.stop().await;
}
