// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use futures_util::FutureExt;
use sha2::{Digest, Sha256};
use sqlx::sqlite::SqliteJournalMode;

struct Fixture {
    root: Option<crate::tmp::TempDir>,
    conn: Option<SqliteConnection>,
    gecko: bool,
}
impl Fixture {
    async fn new(gecko: bool, count: usize) -> Self {
        let root = crate::tmp::TempDir::new("activity");
        let path = if gecko {
            root.join("places.sqlite")
        } else {
            std::fs::create_dir(root.join("Default")).unwrap();
            root.join("Default/History")
        };
        let mut conn = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
        .await
        .unwrap();
        let schema = if gecko {
            "CREATE TABLE moz_places(id INTEGER PRIMARY KEY,url TEXT); CREATE TABLE moz_historyvisits(id INTEGER PRIMARY KEY,place_id INTEGER,visit_date INTEGER);"
        } else {
            "CREATE TABLE urls(id INTEGER PRIMARY KEY,url TEXT); CREATE TABLE visits(id INTEGER PRIMARY KEY,url INTEGER,visit_time INTEGER);"
        };
        sqlx::raw_sql(schema).execute(&mut conn).await.unwrap();
        let mut fixture = Self {
            root: Some(root),
            conn: Some(conn),
            gecko,
        };
        fixture
            .add(
                count,
                now_ms(),
                "https://user:password@example.test/page?q=PRIVATE#SECRET",
            )
            .await;
        fixture
    }
    fn path(&self) -> &Path {
        self.root.as_ref().unwrap()
    }
    async fn add(&mut self, count: usize, at: i64, url: &str) {
        let conn = self.conn.as_mut().unwrap();
        let insert_page = if self.gecko {
            "INSERT INTO moz_places(url) VALUES(?) RETURNING id"
        } else {
            "INSERT INTO urls(url) VALUES(?) RETURNING id"
        };
        let insert_visits = if self.gecko {
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<?) INSERT INTO moz_historyvisits(place_id,visit_date) SELECT ?,? FROM seq"
        } else {
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<?) INSERT INTO visits(url,visit_time) SELECT ?,? FROM seq"
        };
        let stamp = at * 1000
            + if self.gecko {
                0
            } else {
                11_644_473_600_000_000
            };
        let row: i64 = sqlx::query_scalar(insert_page)
            .bind(url)
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        sqlx::query(insert_visits)
            .bind(count as i64)
            .bind(row)
            .bind(stamp)
            .execute(conn)
            .await
            .unwrap();
    }
    async fn read(&self, days: Option<u16>) -> Snapshot {
        Snapshot::read(self.path(), self.gecko, days, &AtomicBool::new(false))
            .await
            .unwrap()
    }
    async fn first(&self, run: Option<&str>) -> PendingPage {
        self.read(None)
            .await
            .first_page("p", [1; 32], run.map(String::from))
            .unwrap()
    }
    async fn open(&self, hub: &Hub, run: Option<&str>) -> Result<Value> {
        hub.publish(self.first(run).await, &AtomicBool::new(false), async {
            Ok(())
        })
        .await
    }
    fn native_bytes(&self) -> (Vec<u8>, Vec<u8>) {
        let db = if self.gecko {
            self.path().join("places.sqlite")
        } else {
            self.path().join("Default/History")
        };
        let wal = std::path::PathBuf::from(format!("{}-wal", db.display()));
        (
            Sha256::digest(std::fs::read(db).unwrap()).to_vec(),
            Sha256::digest(std::fs::read(wal).unwrap()).to_vec(),
        )
    }
    async fn close(mut self) {
        self.conn.take().unwrap().close().await.unwrap();
        self.root.take().unwrap().close().await;
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.conn.take());
        drop(self.root.take());
    }
}

#[test]
fn url_privacy_and_exact_origin_boundaries() {
    let a = address("https://name:password@EXAMPLE.com:8443/path?q=PRIVATE#SECRET");
    assert_eq!(a.public, "https://example.com:8443/path");
    assert_eq!(a.origin, "https://example.com:8443");
    assert!(!a.full.contains("password"));
    assert!(a.full.contains("q=PRIVATE#SECRET"));
    assert_eq!(address("http://127.0.0.1/a").key, "127.0.0.1");
    assert_eq!(address("http://localhost:123/a").key, "localhost");
    assert_eq!(
        address("https://例子.测试/a").key,
        "xn--fsqu00a.xn--0zwm56d"
    );
    assert_ne!(
        address("http://a.example.com/").key,
        address("http://b.example.com/").key
    );
    for value in [
        "file:///home/PRIVATE/account.txt",
        "data:text/html,PRIVATE",
        "javascript:PRIVATE",
        "not a PRIVATE url",
    ] {
        let out = address(value);
        assert!(!out.full.contains("PRIVATE"));
        assert!(!out.public.contains("PRIVATE"));
    }
    let request: Request =
        serde_json::from_value(json!({"action":"read","request_id":"x"})).unwrap();
    assert!(matches!(request, Request::Read { days: Some(30), .. }));
    assert!(serde_json::from_value::<Request>(
        json!({"action":"read","request_id":"x","sql":"PRIVATE"})
    )
    .is_err());
}

#[test]
fn page_request_keeps_flat_fields_and_rejects_unknown_options() {
    let mut input = json!({"action":"page", "snapshot":"s", "kind":"visits"});
    let Request::Page(page) = serde_json::from_value(input.clone()).unwrap() else {
        panic!()
    };
    assert_eq!((page.limit, page.offset), (100, 0));
    assert!(page.site.is_none() && !page.full_url);
    input["unexpected"] = json!(true);
    assert!(serde_json::from_value::<Request>(input).is_err());
}

#[tokio::test]
async fn both_schemas_read_committed_wal_paginate_ties_and_never_change_sources() {
    for gecko in [false, true] {
        let mut f = Fixture::new(gecko, 123).await;
        f.add(
            2,
            now_ms() - 45 * 86_400_000,
            "http://example.test:8080/old",
        )
        .await;
        f.add(3, now_ms() - 95 * 86_400_000, "https://old.test/retained")
            .await;
        let before = f.native_bytes();
        let old = f.read(None).await;
        assert_eq!(old.visits.len(), 128);
        assert_eq!(old.history_state, "retained_snapshot");
        assert_eq!(old.tabs_state, "not_running");
        assert_eq!(f.read(Some(30)).await.visits.len(), 123);
        assert_eq!(f.read(Some(90)).await.visits.len(), 125);
        assert_eq!(
            f.native_bytes(),
            before,
            "Readonly projection leaves native DB/WAL bytes intact"
        );
        let mut ids = std::collections::BTreeSet::new();
        for offset in (0..128).step_by(17) {
            let page = old
                .page("fixture", Kind::Visits, offset, 17, false, None)
                .unwrap();
            for row in page["items"].as_array().unwrap() {
                assert!(ids.insert(row["id"].as_str().unwrap().to_string()));
                assert!(!row["url"].as_str().unwrap().contains("PRIVATE"));
            }
        }
        assert_eq!(ids.len(), 128);
        let filtered = old
            .page("fixture", Kind::Visits, 0, 500, false, Some("old.test"))
            .unwrap();
        assert_eq!(filtered["total"], 3);
        let second = old
            .page("fixture", Kind::Visits, 1, 1, false, Some("old.test"))
            .unwrap();
        assert_eq!(second["total"], 3);
        assert_eq!(second["next_offset"], 2);
        assert_eq!(second["items"], json!([filtered["items"][1]]));
        assert!(filtered["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["site_key"] == "old.test"));
        assert!(
            old.page("fixture", Kind::Visits, 0, 1, true, None).unwrap()["items"][0]["url"]
                .as_str()
                .unwrap()
                .contains("PRIVATE")
        );
        f.add(1, now_ms(), "https://new.test/").await;
        assert_eq!(old.visits.len(), 128);
        assert_eq!(f.read(None).await.visits.len(), 129);
        let sql = if gecko {
            "DELETE FROM moz_historyvisits"
        } else {
            "DELETE FROM visits"
        };
        sqlx::query(sql)
            .execute(f.conn.as_mut().unwrap())
            .await
            .unwrap();
        assert_eq!(
            f.read(None).await.visits.len(),
            0,
            "A fresh read reflects browser-side history clearing"
        );
        f.close().await;
    }
}

#[tokio::test]
async fn repeated_visits_share_only_the_same_address_in_one_read_transaction() {
    for gecko in [false, true] {
        let mut f = Fixture::new(gecko, 2).await;
        f.add(
            2,
            now_ms() + 1000,
            "https://example.test/page?q=SECOND#fragment",
        )
        .await;
        let before = f.native_bytes();
        let data = f.read(None).await;
        assert_eq!(f.native_bytes(), before);
        assert_eq!(data.sites.len(), 1);
        let rows = &data.visits;
        assert_eq!(rows.len(), 4);
        assert!(Arc::ptr_eq(&rows[0].address, &rows[1].address));
        assert!(Arc::ptr_eq(&rows[2].address, &rows[3].address));
        assert!(!Arc::ptr_eq(&rows[0].address, &rows[2].address));
        assert!(rows
            .iter()
            .all(|v| v.address.public == "https://example.test/page"));
        assert!(rows[0].address.full.ends_with("?q=SECOND#fragment"));
        assert!(rows[2].address.full.ends_with("?q=PRIVATE#SECRET"));
        let update = if gecko {
            "UPDATE moz_places SET url='https://new.test/' WHERE id=1"
        } else {
            "UPDATE urls SET url='https://new.test/' WHERE id=1"
        };
        sqlx::query(update)
            .execute(f.conn.as_mut().unwrap())
            .await
            .unwrap();
        assert_eq!(f.read(None).await.visits[2].address.key, "new.test");
        assert_eq!(rows[2].address.key, "example.test");
        f.close().await;
    }
}

#[tokio::test]
async fn current_tabs_do_not_inflate_retained_history_and_missing_is_not_empty_success() {
    let f = Fixture::new(false, 2).await;
    let mut data = f.read(None).await;
    data.tabs = vec![
        Tab {
            id: "current-only".into(),
            address: address("https://current.test/?PRIVATE"),
        },
        Tab {
            id: "same".into(),
            address: address("http://example.test:8080/"),
        },
    ];
    data.tabs_state = "observed";
    data.aggregate();
    assert_eq!(data.visits.len(), 2);
    let only = data.sites.iter().find(|s| s.key == "current.test").unwrap();
    assert_eq!(only.retained_visits, 0);
    assert_eq!(only.current_tabs, 1);
    assert_eq!(only.last_visit_ms, None);
    let known = data.sites.iter().find(|s| s.key == "example.test").unwrap();
    assert_eq!(known.retained_visits, 2);
    assert_eq!(known.current_tabs, 1);
    assert_eq!(known.origins.len(), 2);
    let missing = Snapshot::read(
        &f.path().join("unused"),
        false,
        None,
        &AtomicBool::new(false),
    )
    .await
    .unwrap();
    assert_eq!(missing.history_state, "not_retained");
    assert!(missing.visits.is_empty());
    f.close().await;
}

#[tokio::test]
async fn unpublished_history_releases_every_slot_on_revocation_cancel_and_drop() {
    let f = Fixture::new(false, 2).await;
    let hub = Hub::default();
    let cancel = AtomicBool::new(false);
    let denied = hub
        .publish(f.first(None).await, &cancel, async {
            anyhow::bail!("ck.accessChanged")
        })
        .await
        .unwrap_err();
    assert_eq!(denied.to_string(), "ck.accessChanged");
    assert!(
        hub.entries.lock().await.is_empty(),
        "Revoked read kept an unreachable snapshot"
    );
    let stopped = hub
        .publish(f.first(None).await, &cancel, async {
            cancel.store(true, Ordering::SeqCst);
            Ok(())
        })
        .await
        .unwrap_err();
    assert_eq!(stopped.to_string(), "activity.cancelled");
    assert!(
        hub.entries.lock().await.is_empty(),
        "Cancelled read kept a snapshot"
    );
    cancel.store(false, Ordering::SeqCst);
    let pending = hub.publish(f.first(None).await, &cancel, std::future::pending());
    assert!(pending.now_or_never().is_none());
    assert!(
        hub.entries.lock().await.is_empty(),
        "Dropped read kept a snapshot"
    );

    let held = hub.entries.lock().await;
    let data = f.first(None).await;
    let mut waiting = std::pin::pin!(hub.publish(data, &cancel, async { Ok(()) }));
    assert!(waiting.as_mut().now_or_never().is_none());
    cancel.store(true, Ordering::SeqCst);
    drop(held);
    assert_eq!(waiting.await.unwrap_err().to_string(), "activity.cancelled");
    for _ in 0..MAX_SNAPSHOTS {
        f.open(&hub, None).await.unwrap();
    }
    assert_eq!(hub.entries.lock().await.len(), MAX_SNAPSHOTS);
    f.close().await;
}

#[tokio::test]
async fn slow_access_checks_neither_lock_history_nor_renew_its_deadline() {
    let f = Fixture::new(true, 2).await;
    let hub = Hub::default();
    let cancel = AtomicBool::new(false);
    let original = f.open(&hub, None).await.unwrap();
    let (data, late) = (f.read(None).await, f.read(None).await);
    tokio::time::pause();
    let first = hub
        .publish(
            data.first_page("p", [1; 32], None).unwrap(),
            &cancel,
            async {
                assert_eq!(hub.entries.try_lock().unwrap().len(), 1);
                hub.close(original["snapshot"].as_str().unwrap(), "p", [1; 32])
                    .await?;
                tokio::time::advance(Duration::from_secs(30)).await;
                Ok(())
            },
        )
        .await
        .unwrap();
    assert_eq!(first["expires_in_seconds"], TTL.as_secs() - 30);
    tokio::time::advance(TTL - Duration::from_secs(29)).await;
    tokio::task::yield_now().await;
    assert!(hub.entries.lock().await.is_empty());
    let expired = hub
        .publish(
            late.first_page("p", [1; 32], None).unwrap(),
            &cancel,
            async {
                tokio::time::advance(TTL).await;
                Ok(())
            },
        )
        .await
        .unwrap_err();
    assert_eq!(expired.to_string(), "activity.snapshotExpired");
    assert!(hub.entries.lock().await.is_empty());
    tokio::time::resume();
    f.close().await;
}

#[tokio::test]
async fn full_urls_do_not_outlive_close_or_expiry_during_final_checks() {
    let f = Fixture::new(false, 2).await;
    let hub = Hub::default();
    let cancel = AtomicBool::new(false);
    for close in [true, false] {
        let first = f.open(&hub, None).await.unwrap();
        let id = first["snapshot"].as_str().unwrap();
        let pending = hub
            .page(
                "p",
                [1; 32],
                None,
                PageRequest {
                    snapshot: id.into(),
                    kind: Kind::Visits,
                    offset: 0,
                    limit: 5,
                    full_url: true,
                    site: None,
                },
            )
            .await
            .unwrap();
        tokio::time::pause();
        let result = hub
            .publish(pending, &cancel, async {
                if close {
                    hub.close(id, "p", [1; 32]).await?;
                } else {
                    tokio::time::advance(TTL).await;
                }
                Ok(())
            })
            .await;
        tokio::time::resume();
        assert_eq!(result.unwrap_err().to_string(), "activity.snapshotExpired");
        assert!(hub.entries.lock().await.is_empty());
    }
    f.close().await;
}

#[tokio::test]
async fn snapshots_are_bounded_actor_profile_run_scoped_and_expire_without_more_requests() {
    let f = Fixture::new(false, 2).await;
    let hub = Hub::default();
    let one = hub.scan_slot().unwrap();
    let two = hub.scan_slot().unwrap();
    assert!(hub.scan_slot().is_err());
    drop(one);
    drop(two);
    let first = f.open(&hub, Some("run")).await.unwrap();
    assert_eq!(first["kind"], "sites");
    assert_eq!(first["retained_visits"], 2);
    let id = first["snapshot"].as_str().unwrap();
    let page = || PageRequest {
        snapshot: id.into(),
        kind: Kind::Sites,
        offset: 0,
        limit: 5,
        full_url: false,
        site: None,
    };
    for (profile, actor, run) in [
        ("q", [1; 32], "run"),
        ("p", [2; 32], "run"),
        ("p", [1; 32], "new"),
    ] {
        assert!(hub.page(profile, actor, Some(run), page()).await.is_err());
    }
    assert!(hub.close(id, "p", [2; 32]).await.is_err());
    for _ in 1..MAX_SNAPSHOTS {
        f.open(&hub, None).await.unwrap();
    }
    assert_eq!(
        f.open(&hub, None).await.unwrap_err().to_string(),
        "activity.snapshotLimit"
    );
    tokio::time::pause();
    tokio::time::advance(TTL + Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert!(
        hub.entries.lock().await.is_empty(),
        "Expiry releases data even if no client returns"
    );
    assert!(hub.page("p", [1; 32], Some("run"), page()).await.is_err());
    tokio::time::resume();
    let new = f.open(&hub, None).await.unwrap();
    hub.close(new["snapshot"].as_str().unwrap(), "p", [1; 32])
        .await
        .unwrap();
    assert!(hub.entries.lock().await.is_empty());
    f.close().await;
}

#[tokio::test]
async fn corrupt_schema_locks_and_cancellation_are_sanitized_and_release_source() {
    let mut f = Fixture::new(false, 100_000).await;
    let flag = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&flag);
    let (read, _) = tokio::join!(Snapshot::read(f.path(), false, None, &flag), async move {
        tokio::time::sleep(Duration::from_millis(3)).await;
        signal.store(true, Ordering::SeqCst);
    });
    assert_eq!(read.err().unwrap().to_string(), "activity.cancelled");
    let mut tx = f.conn.as_mut().unwrap().begin().await.unwrap();
    sqlx::query("INSERT INTO urls(url) VALUES('https://after-cancel.test/')")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    sqlx::query("ALTER TABLE visits RENAME COLUMN visit_time TO unknown_time")
        .execute(f.conn.as_mut().unwrap())
        .await
        .unwrap();
    assert_eq!(
        Snapshot::read(f.path(), false, None, &AtomicBool::new(false))
            .await
            .err()
            .unwrap()
            .to_string(),
        "activity.schemaUnsupported"
    );
    let page = f.path().join("Default/History");
    f.conn.take().unwrap().close().await.unwrap();
    std::fs::write(page, b"PRIVATE invalid database").unwrap();
    let error = Snapshot::read(f.path(), false, None, &AtomicBool::new(false))
        .await
        .err()
        .unwrap()
        .to_string();
    assert_eq!(error, "activity.historyUnavailable");
    f.root.take().unwrap().close().await;
}

#[tokio::test]
async fn hundred_thousand_retained_visits_have_complete_pages_and_measured_first_sites() {
    let f = Fixture::new(false, 100_000).await;
    let mut durations = Vec::new();
    for _ in 0..3 {
        let begin = std::time::Instant::now();
        let data = f.read(None).await;
        let first = data
            .page("performance", Kind::Sites, 0, 100, false, None)
            .unwrap();
        durations.push(begin.elapsed().as_millis());
        assert_eq!(first["retained_visits"], 100_000);
        assert_eq!(first["items"][0]["retained_visits"], 100_000);
        assert_eq!(
            data.page("performance", Kind::Visits, 99_999, 500, false, None)
                .unwrap()["items"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
    durations.sort();
    println!(
        "ACTIVITY_100K_FIRST_SITES_MS: samples={durations:?}; p95={}",
        durations[2]
    );
    f.close().await;
}

#[tokio::test]
async fn exclusive_native_lock_retains_current_tab_access_without_inventing_zero_visits() {
    let mut f = Fixture::new(false, 2).await;
    sqlx::query("PRAGMA journal_mode=DELETE")
        .execute(f.conn.as_mut().unwrap())
        .await
        .unwrap();
    sqlx::query("BEGIN EXCLUSIVE")
        .execute(f.conn.as_mut().unwrap())
        .await
        .unwrap();
    let mut locked = f.read(None).await;
    assert_eq!(locked.history_state, "busy");
    locked.tabs = vec![Tab {
        id: "actual-tab".into(),
        address: address("http://current.test/"),
    }];
    locked.tabs_state = "observed";
    locked.aggregate();
    let sites = locked
        .page("busy", Kind::Sites, 0, 100, false, None)
        .unwrap();
    assert!(sites["retained_visits"].is_null());
    assert!(sites["items"][0]["retained_visits"].is_null());
    assert_eq!(sites["current_tabs"], 1);
    assert_eq!(
        locked
            .page("busy", Kind::Visits, 0, 100, false, None)
            .unwrap_err()
            .to_string(),
        "activity.historyBusy"
    );
    assert_eq!(
        locked
            .page("busy", Kind::Tabs, 0, 100, false, None)
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    sqlx::query("ROLLBACK")
        .execute(f.conn.as_mut().unwrap())
        .await
        .unwrap();
    assert_eq!(f.read(None).await.visits.len(), 2);
    f.close().await;
}

#[tokio::test]
async fn bounded_projection_never_returns_a_truncated_history_as_complete() {
    let mut f = Fixture::new(false, 1).await;
    let large = format!("https://large.test/?q={}", "s".repeat(MAX_BYTES / 5 + 1));
    f.add(1, now_ms(), &large).await;
    let failure = Snapshot::read(f.path(), false, None, &AtomicBool::new(false))
        .await
        .err()
        .unwrap();
    assert_eq!(failure.to_string(), "activity.historyLimit");
    assert!(!failure.to_string().contains("large.test"));
    f.close().await;
}
