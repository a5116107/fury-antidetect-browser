// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;

fn fixture() -> (Snapshot, Settings, Value) {
    let expected = json!({"navigator":{"userAgent":"fixture","platform":"Win32","languages":["en-US","en"],"hardwareConcurrency":8,"deviceMemory":8,"maxTouchPoints":0},
        "screen":{"width":1920,"height":1080,"colorDepth":24,"devicePixelRatio":1.0},"locale":{"timezone":"UTC"}});
    let snapshot = Snapshot::new(
        "profile-id",
        "local",
        "http://127.0.0.1:1234/owned/probe/",
        "https://check.example/?token=CHECKER_SECRET",
        &expected,
    )
    .unwrap();
    let config = Settings {
        dns_url: "https://{nonce}.dns.example/".into(),
        dns_expected: vec!["192.0.2.53".into()],
        ipv6_url: "https://v6.example/".into(),
        ipv6_expected: vec!["2001:db8::1".into()],
        stun_urls: vec!["stun:stun.example:19302".into()],
        allow_http: false,
        revision: String::new(),
    };
    let mut dump = expected;
    dump["crossContext"] =
        json!({"contextsProbed":["main","worker","serviceWorker"],"disagreementCount":0});
    dump["__capture"] = json!({"incomplete":[]});
    dump["webrtc"] = json!({"completed":true,"addresses":["203.0.113.1","host.local"]});
    dump["network"] = json!({"exit":{"status":"observed","body":{"ip":"203.0.113.1","timezone":"UTC","secret":"PROVIDER_SECRET"}},
        "dns":{"status":"observed","body":{"request_id":"nonce","resolvers":["192.0.2.53"]}},"ipv6":{"status":"observed","body":{"ip":"2001:db8::1"}}});
    (snapshot, config, dump)
}
fn version() -> String {
    format!("Chrome/{}.0.0.0", crate::CHROME_MAJOR)
}

#[test]
fn a_real_older_pinned_engine_is_compared_with_its_own_launch_baseline() {
    let (mut snapshot,settings,dump)=fixture();
    snapshot.expected["clientHints"]=json!({"fullVersion":"157.0.8103.39"});
    let checks=classify(&snapshot,&settings,"nonce",&dump,"Chrome/157.0.8103.39");
    assert_eq!(item(&checks,"core").verdict,"pass");
    let checks=classify(&snapshot,&settings,"nonce",&dump,"Chrome/158.0.8127.89");
    assert_eq!(item(&checks,"core").verdict,"warn");
}
fn item<'a>(checks: &'a [Check], key: &str) -> &'a Check {
    checks.iter().find(|c| c.key == key).unwrap()
}
struct Server(tokio::task::JoinHandle<()>);
impl Drop for Server {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[test]
fn real_evidence_passes_and_no_provider_body_or_url_is_retained() {
    let (snapshot, config, mut dump) = fixture();
    dump["screen"]["devicePixelRatio"] = json!(1);
    config.validate().unwrap();
    let checks = classify(&snapshot, &config, "nonce", &dump, &version());
    assert_eq!(checks.len(), 8);
    assert!(checks.iter().all(|c| c.verdict == "pass"), "{checks:?}");
    let serialized = serde_json::to_string(&checks).unwrap();
    for secret in [
        "CHECKER_SECRET",
        "PROVIDER_SECRET",
        "check.example",
        "dns.example",
    ] {
        assert!(!serialized.contains(secret));
    }
}

#[test]
fn missing_evidence_nonce_mismatch_and_http_limits_never_pass() {
    let (snapshot, _, mut dump) = fixture();
    let checks = classify(&snapshot, &Settings::default(), "nonce", &Value::Null, "");
    assert!(checks.iter().all(|c| c.verdict == "unknown"));
    let (_, config, _) = fixture();
    dump["network"]["dns"]["body"]["request_id"] = json!("stale");
    dump["network"]["exit"] =
        json!({"status":"http_error","http_status":429,"body":{"ip":"203.0.113.1"}});
    dump["webrtc"] = json!({"__timeout":"webrtc"});
    let checks = classify(&snapshot, &config, "nonce", &dump, &version());
    assert_eq!(item(&checks, "dns").verdict, "unknown");
    assert!(item(&checks, "dns").facts.is_empty());
    assert_eq!(item(&checks, "exit").code, "checkerLimited");
    assert_eq!(item(&checks, "webrtc").verdict, "unknown");
    let mut config = config;
    config.ipv6_expected.clear();
    assert_eq!(
        item(
            &classify(&snapshot, &config, "nonce", &dump, &version()),
            "ipv6"
        )
        .verdict,
        "unknown"
    );
}

#[test]
fn contradictory_browser_context_route_and_network_data_need_attention() {
    let (snapshot, config, mut dump) = fixture();
    dump["navigator"]["platform"] = json!("Linux x86_64");
    dump["crossContext"]["disagreementCount"] = json!(2);
    dump["locale"]["timezone"] = json!("Europe/Berlin");
    dump["network"]["dns"]["body"]["resolvers"] = json!(["192.0.2.54"]);
    dump["webrtc"]["addresses"] = json!(["203.0.113.2"]);
    dump["network"]["ipv6"]["body"]["ip"] = json!("2001:db8::2");
    let checks = classify(&snapshot, &config, "nonce", &dump, "Chrome/1.0");
    for key in [
        "core", "identity", "contexts", "location", "dns", "webrtc", "ipv6",
    ] {
        assert_eq!(item(&checks, key).verdict, "warn", "{key}");
    }
}

#[test]
fn advanced_endpoints_are_explicit_bounded_and_nonce_bound() {
    for config in [
        Settings {
            dns_url: "https://dns.example/{nonce}".into(),
            ..Default::default()
        },
        Settings {
            dns_url: "https://fury-health-nonce.dns.example/".into(),
            ..Default::default()
        },
        Settings {
            dns_url: "https://fury-health-nonce.dns.example/{nonce}".into(),
            ..Default::default()
        },
        Settings {
            ipv6_url: "http://v6.example/".into(),
            ..Default::default()
        },
        Settings {
            ipv6_url: "https://user:secret@v6.example/".into(),
            ..Default::default()
        },
        Settings {
            ipv6_expected: vec!["203.0.113.1".into()],
            ..Default::default()
        },
        Settings {
            stun_urls: vec!["turn:user:secret@host".into()],
            ..Default::default()
        },
        Settings {
            stun_urls: vec!["stun:host:0".into()],
            ..Default::default()
        },
    ] {
        assert!(config.validate().is_err());
    }
    assert!(Settings::default().validate().is_ok());
    assert_ne!(
        scope("local", "a").unwrap(),
        scope("https://team.example", "a").unwrap()
    );
    assert!(scope("local", "bad\nname").is_err());
}

#[test]
fn oversized_dns_evidence_and_literal_private_candidates_are_not_safe_verdicts() {
    let (snapshot, config, mut dump) = fixture();
    let mut addresses = vec!["192.0.2.53"; 16];
    addresses.push("192.0.2.54");
    dump["network"]["dns"]["body"]["resolvers"] = json!(addresses);
    dump["webrtc"]["addresses"] = json!(["192.168.8.10"]);
    let checks = classify(&snapshot, &config, "nonce", &dump, &version());
    assert_eq!(item(&checks, "dns").verdict, "unknown");
    assert_eq!(item(&checks, "webrtc").verdict, "warn");
    assert_eq!(item(&checks, "webrtc").code, "webrtcLocalAddress");
}

#[test]
fn probe_language_strings_and_intentionally_real_monitor_are_preserved() {
    let (mut snapshot, config, mut dump) = fixture();
    dump["navigator"]["languages"] = json!("en-US,en");
    snapshot.expected["screen"] = json!({"size":"real","colorDepth":24});
    dump["screen"]["width"] = json!(1280);
    dump["screen"]["devicePixelRatio"] = json!(1.5);
    assert_eq!(
        item(
            &classify(&snapshot, &config, "nonce", &dump, &version()),
            "identity"
        )
        .verdict,
        "pass"
    );
    dump["navigator"]["deviceMemory"] = json!("<absent>");
    assert_eq!(
        item(
            &classify(&snapshot, &config, "nonce", &dump, &version()),
            "identity"
        )
        .verdict,
        "unknown"
    );
}

#[tokio::test]
async fn history_is_encrypted_bounded_scoped_recoverable_and_clearable() {
    use sqlx::Row;
    let directory = crate::tmp::TempDir::new("health-history");
    let path = directory.join("fixture.db");
    let store = Store::open_for_tests(&path).await.unwrap();
    let hub = Hub::default();
    let key = scope("local", "a").unwrap();
    for n in 0..25 {
        let report = Report {
            id: format!("run-{n}"),
            profile_id: "a".into(),
            launch_id: "launch".into(),
            settings_revision: String::new(),
            started_at: n,
            finished_at: None,
            state: "running".into(),
            verdict: "unknown".into(),
            browser_version: "Chrome fixture".into(),
            checks: vec![],
        };
        persist(&store, &key, &report).await.unwrap();
    }
    let history = hub.history(&store, &key).await.unwrap();
    assert_eq!(history.len(), 20);
    assert_eq!(history[0].id, "run-24");
    assert!(history.iter().all(|r| r.state == "interrupted"));
    assert!(hub
        .history(&store, &scope("https://team.example", "a").unwrap())
        .await
        .unwrap()
        .is_empty());
    let pool =
        sqlx::SqlitePool::connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&path))
            .await
            .unwrap();
    let row = sqlx::query("SELECT value FROM agent_settings WHERE key=?")
        .bind(&key)
        .fetch_one(&pool)
        .await
        .unwrap();
    let raw: String = row.get("value");
    assert!(raw.starts_with("fury:v1:"));
    assert!(!raw.contains("Chrome fixture"));
    pool.close().await;
    hub.clear(&store, &key, false).await.unwrap();
    assert!(hub.history(&store, &key).await.unwrap().is_empty());
    let config = Settings {
        ipv6_url: "https://private.example/?key=SECRET".into(),
        ..Settings::default()
    };
    save_settings(&store, serde_json::to_value(&config).unwrap())
        .await
        .unwrap();
    assert!(save_settings(&store, json!({"ipv6_url":"file:///private"}))
        .await
        .is_err());
    assert_eq!(settings(&store).await.unwrap().ipv6_url, config.ipv6_url);
    assert!(save_settings(&store, serde_json::to_value(config).unwrap())
        .await
        .unwrap_err()
        .to_string()
        .contains("hc.settingsChanged"));
    store.close_for_tests().await;
    drop(store);
    let path = directory.to_owned();
    directory.close().await;
    assert!(
        !path.exists(),
        "Health history fixture is reclaimed after SQLite worker exit"
    );
}

#[tokio::test]
async fn work_is_exclusive_bounded_cancel_scoped_and_releases_its_owned_tabs() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let directory = crate::tmp::TempDir::new("health-work");
    let store = Store::open_for_tests(&directory.join("fixture.db"))
        .await
        .unwrap();
    let targets = Arc::new(Mutex::new(HashMap::<String, String>::new()));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let ws = format!(
        "ws://127.0.0.1:{}/devtools/browser/fixture",
        listener.local_addr().unwrap().port()
    );
    let server_targets = Arc::clone(&targets);
    let server = tokio::spawn(async move {
        let mut clients = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let (socket,_) = accepted.unwrap(); let targets = Arc::clone(&server_targets);
                    clients.spawn(async move {
                        let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
                        while let Some(Ok(Message::Text(text))) = socket.next().await {
                            let request:Value = serde_json::from_str(&text).unwrap();
                            let result = match request["method"].as_str().unwrap() {
                                "Browser.getVersion" => json!({"product":version()}),
                                "Target.createTarget" => {
                                    let id = uuid::Uuid::now_v7().to_string();
                                    targets.lock().await.insert(id.clone(),request["params"]["url"].as_str().unwrap().into());
                                    json!({"targetId":id})
                                }
                                "Target.attachToTarget" => json!({"sessionId":"fixture-session"}),
                                "Runtime.evaluate" if request["params"]["expression"].as_str().unwrap().starts_with("typeof") => json!({"result":{"value":true}}),
                                "Runtime.evaluate" => continue,
                                "Target.getTargets" => json!({"targetInfos":targets.lock().await.iter().map(|(id,url)|json!({"targetId":id,"url":url,"type":"page"})).collect::<Vec<_>>()}),
                                "Target.closeTarget" => { targets.lock().await.remove(request["params"]["targetId"].as_str().unwrap());json!({"success":true}) },
                                _ => panic!("Unexpected fixture CDP method"),
                            };
                            // Cancel after Chromium created the owned target
                            // but before its ID reply reaches the collector.
                            // Cleanup must discover only the nonce-owned tab.
                            if request["method"] == "Target.createTarget" {
                                tokio::time::sleep(Duration::from_millis(200)).await;
                            }
                            if socket.send(Message::Text(json!({"id":request["id"],"result":result}).to_string())).await.is_err() { break; }
                        }
                    });
                }
                _ = clients.join_next(), if !clients.is_empty() => {}
            }
        }
    });
    let _server = Server(server);
    let hub = Arc::new(Hub::default());
    let (base, _, _) = fixture();
    let mut reports = Vec::new();
    for n in 0..3 {
        let mut snapshot = base.clone();
        snapshot.profile_id = format!("p-{n}");
        snapshot.key = scope("local", &snapshot.profile_id).unwrap();
        let report = hub
            .start(store.clone(), snapshot.clone(), ws.clone())
            .await
            .unwrap();
        assert!(hub
            .start(store.clone(), snapshot, ws.clone())
            .await
            .unwrap_err()
            .to_string()
            .contains("hc.busy"));
        reports.push(report);
    }
    let mut fourth = base;
    fourth.key = scope("local", "fourth").unwrap();
    assert!(hub
        .start(store.clone(), fourth, ws)
        .await
        .unwrap_err()
        .to_string()
        .contains("hc.capacity"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while targets.lock().await.len() != 3 {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    for report in reports {
        let key = scope("local", &report.profile_id).unwrap();
        assert!(!hub.cancel(&key, Some("old-run")).await);
        assert!(hub.clear(&store, &key, false).await.is_err());
        assert!(hub.cancel(&key, Some(&report.id)).await);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            let result = hub.current(&key).await.unwrap();
            if result.state != "running" {
                assert_eq!(result.state, "cancelled");
                break;
            }
            assert!(tokio::time::Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            hub.history(&store, &key).await.unwrap()[0].state,
            "cancelled"
        );
        hub.clear(&store, &key, false).await.unwrap();
        assert!(hub.current(&key).await.is_none());
    }
    assert!(targets.lock().await.is_empty());
    store.close_for_tests().await;
    drop(store);
    let path = directory.to_owned();
    directory.close().await;
    assert!(
        !path.exists(),
        "Health work fixture is reclaimed after SQLite worker exit"
    );
}

#[tokio::test]
async fn a_new_tab_context_transition_is_retried_but_other_cdp_errors_are_terminal() {
    use futures_util::{SinkExt, StreamExt};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio_tungstenite::tungstenite::Message;
    for transient in [true, false] {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let ws = format!(
            "ws://127.0.0.1:{}/fixture",
            listener.local_addr().unwrap().port()
        );
        let ready_calls = Arc::new(AtomicUsize::new(0));
        let closed = Arc::new(AtomicBool::new(false));
        let (calls, cleanup) = (ready_calls.clone(), closed.clone());
        let (_, _, dump) = fixture();
        let server = Server(tokio::spawn(async move {
            for _ in 0..2 {
                let (socket, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    let mut reply = json!({"id":request["id"]});
                    let result = match request["method"].as_str().unwrap() {
                        "Browser.getVersion" => json!({"product":version()}),
                        "Target.createTarget" => json!({"targetId":"diagnostic"}),
                        "Target.attachToTarget" => json!({"sessionId":"diagnostic-session"}),
                        "Runtime.evaluate"
                            if request["params"]["expression"]
                                .as_str()
                                .unwrap()
                                .starts_with("typeof") =>
                        {
                            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                                reply["error"] = json!({"code":-32000,"message":if transient {"Execution context was destroyed."} else {"Invalid parameters"}});
                            }
                            json!({"result":{"value":true}})
                        }
                        "Runtime.evaluate" => json!({"result":{"value":dump}}),
                        "Target.closeTarget" => {
                            assert_eq!(request["params"]["targetId"], "diagnostic");
                            cleanup.store(true, Ordering::SeqCst);
                            json!({"success":true})
                        }
                        _ => panic!("Unexpected fixture CDP command"),
                    };
                    if reply.get("error").is_none() {
                        reply["result"] = result;
                    }
                    if socket.send(Message::Text(reply.to_string())).await.is_err() {
                        break;
                    }
                }
            }
        }));
        let (snapshot, settings, _) = fixture();
        let (_cancel, receiver) = watch::channel(false);
        let (result, cleanup_ok) = collect(&ws, &snapshot, &settings, "nonce", receiver).await;
        assert!(cleanup_ok && closed.load(Ordering::SeqCst));
        assert_eq!(result.is_ok(), transient, "{result:?}");
        assert_eq!(
            ready_calls.load(Ordering::SeqCst),
            if transient { 2 } else { 1 }
        );
        drop(server);
    }
}

#[tokio::test]
async fn failed_tab_cleanup_requires_browser_close_but_does_not_lock_history_forever() {
    let directory = crate::tmp::TempDir::new("health-recovery");
    let store = Store::open_for_tests(&directory.join("fixture.db"))
        .await
        .unwrap();
    let hub = Hub::default();
    let report = Report {
        id: "failed-run".into(),
        profile_id: "a".into(),
        launch_id: "launch".into(),
        settings_revision: String::new(),
        started_at: 0,
        finished_at: Some(1),
        state: "error".into(),
        verdict: "unknown".into(),
        browser_version: String::new(),
        checks: vec![check(
            "browser",
            "unknown",
            "cleanupRequired",
            "browser",
            vec![],
        )],
    };
    let key = scope("local", "a").unwrap();
    persist(&store, &key, &report).await.unwrap();
    hub.jobs.lock().await.insert(
        key.clone(),
        Job {
            report,
            cancel: None,
            cleanup_failed: true,
        },
    );
    assert!(hub.clear(&store, &key, true).await.is_err());
    hub.clear(&store, &key, false).await.unwrap();
    assert!(hub.current(&key).await.is_none());
    assert!(hub.history(&store, &key).await.unwrap().is_empty());
    store.close_for_tests().await;
    drop(store);
    let path = directory.to_owned();
    directory.close().await;
    assert!(!path.exists());
}
