// SPDX-License-Identifier: AGPL-3.0-or-later
//! Read-only retained history and separately observed top-level browser tabs.
//! Native SQLite is the source; bounded, expiring projections stay in memory.
use anyhow::{ensure, Result};
use futures_util::TryStreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{sqlite::SqliteConnectOptions, Connection, Row, SqliteConnection};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::sync::Mutex;

const TTL: Duration = Duration::from_secs(120);
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_SNAPSHOTS: usize = 4;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Sites,
    Visits,
    Tabs,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Read {
        request_id: String,
        #[serde(default = "default_days")]
        days: Option<u16>,
    },
    Page(PageRequest),
    Close {
        snapshot: String,
    },
    Cancel {
        request_id: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageRequest {
    snapshot: String,
    kind: Kind,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(default)]
    full_url: bool,
    site: Option<String>,
}

fn default_days() -> Option<u16> {
    Some(30)
}
fn default_limit() -> usize {
    100
}

struct Address {
    key: String,
    origin: String,
    registrable: Option<String>,
    public: String,
    full: String,
}

impl Address {
    fn url(&self, full: bool) -> &str {
        if full {
            &self.full
        } else {
            &self.public
        }
    }
}

/// Never disclose userinfo, local filenames or inline executable/document data.
fn address(raw: &str) -> Address {
    let Ok(mut url) = reqwest::Url::parse(raw) else {
        return Address {
            key: "unsupported:".into(),
            origin: "unsupported:".into(),
            registrable: None,
            public: "[unrecognized address]".into(),
            full: "[unrecognized address]".into(),
        };
    };
    if matches!(url.scheme(), "http" | "https") {
        let _ = url.set_username("");
        let _ = url.set_password(None);
        let key = url.host_str().unwrap_or_default().to_string();
        let origin = url.origin().ascii_serialization();
        let registrable = psl::domain_str(&key).map(str::to_string);
        let full = url.to_string();
        url.set_query(None);
        url.set_fragment(None);
        Address {
            key,
            origin,
            registrable,
            public: url.to_string(),
            full,
        }
    } else {
        let scheme = url.scheme().to_string();
        let public = if matches!(scheme.as_str(), "about" | "chrome" | "edge") {
            url.set_query(None);
            url.set_fragment(None);
            url.to_string()
        } else {
            format!("{scheme}:[content hidden]")
        };
        Address {
            key: format!("internal:{scheme}"),
            origin: format!("{scheme}:"),
            registrable: None,
            full: public.clone(),
            public,
        }
    }
}

struct Visit {
    id: i64,
    at_ms: i64,
    address: Arc<Address>,
}
struct Tab {
    id: String,
    address: Address,
}
#[derive(Serialize)]
struct Site {
    key: String,
    registrable_domain: Option<String>,
    origins: Vec<String>,
    retained_visits: usize,
    last_visit_ms: Option<i64>,
    current_tabs: usize,
}
pub struct Snapshot {
    engine: &'static str,
    observed_at_ms: i64,
    days: Option<u16>,
    history_state: &'static str,
    tabs_state: &'static str,
    tabs_observed_at_ms: Option<i64>,
    visits: Vec<Visit>,
    tabs: Vec<Tab>,
    sites: Vec<Site>,
}
fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
pub fn cancelled(flag: &AtomicBool) -> Result<()> {
    ensure!(!flag.load(Ordering::SeqCst), "activity.cancelled");
    Ok(())
}

impl Snapshot {
    pub async fn read(
        dir: &Path,
        gecko: bool,
        days: Option<u16>,
        flag: &AtomicBool,
    ) -> Result<Self> {
        ensure!(
            days.is_none_or(|d| matches!(d, 7 | 30 | 90)),
            "activity.invalid"
        );
        cancelled(flag)?;
        let path = if gecko {
            dir.join("places.sqlite")
        } else {
            dir.join("Default/History")
        };
        let mut out = Self {
            engine: if gecko { "gecko" } else { "chromium" },
            observed_at_ms: now_ms(),
            days,
            history_state: "not_retained",
            tabs_state: "not_running",
            tabs_observed_at_ms: None,
            visits: Vec::new(),
            tabs: Vec::new(),
            sites: Vec::new(),
        };
        match tokio::fs::metadata(&path).await {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Ok(meta) if meta.is_file() => {}
            _ => anyhow::bail!("activity.historyUnavailable"),
        }
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .read_only(true)
            .create_if_missing(false)
            .busy_timeout(Duration::from_millis(250))
            .pragma("query_only", "ON");
        let mut conn = SqliteConnection::connect_with(&options)
            .await
            .map_err(history_error)?;
        // A single transaction includes committed WAL pages, unlike copying the
        // main file or opening it immutable. No write/checkpoint/journal pragma.
        let result = out.scan(&mut conn, gecko, flag).await;
        let closed = conn.close().await.map_err(history_error);
        closed?;
        if let Err(failure) = result {
            if failure.to_string() == "activity.historyBusy" {
                out.visits.clear();
                out.history_state = "busy";
                return Ok(out);
            }
            return Err(failure);
        }
        out.history_state = "retained_snapshot";
        out.aggregate();
        Ok(out)
    }

    async fn scan(
        &mut self,
        conn: &mut SqliteConnection,
        gecko: bool,
        flag: &AtomicBool,
    ) -> Result<()> {
        let mut tx = conn.begin().await.map_err(history_error)?;
        let required = if gecko {
            [
                ("moz_historyvisits", vec!["id", "place_id", "visit_date"]),
                ("moz_places", vec!["id", "url"]),
            ]
        } else {
            [
                ("visits", vec!["id", "url", "visit_time"]),
                ("urls", vec!["id", "url"]),
            ]
        };
        for (table, columns) in required {
            let found: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
                .bind(table)
                .fetch_all(&mut *tx)
                .await
                .map_err(history_error)?;
            ensure!(
                columns.iter().all(|c| found.iter().any(|f| f == c)),
                "activity.schemaUnsupported"
            );
        }
        let offset = if gecko { 0 } else { 11_644_473_600_000_000_i64 };
        let since = self.days.map_or(i64::MIN, |d| {
            (self.observed_at_ms - i64::from(d) * 86_400_000) * 1000 + offset
        });
        let sql = if gecko {
            "SELECT v.id,v.visit_date,p.id,p.url FROM moz_historyvisits v JOIN moz_places p ON p.id=v.place_id WHERE v.visit_date>=? ORDER BY v.visit_date DESC,v.id DESC"
        } else {
            "SELECT v.id,v.visit_time,u.id,u.url FROM visits v JOIN urls u ON u.id=v.url WHERE v.visit_time>=? ORDER BY v.visit_time DESC,v.id DESC"
        };
        let mut rows = sqlx::query(sql).bind(since).fetch(&mut *tx);
        // IDs belong to this read transaction only. Share the sanitized address
        // across visits while still charging the full size of every row.
        let mut addresses = HashMap::<i64, Arc<Address>>::new();
        let mut bytes = 0usize;
        while let Some(row) = rows.try_next().await.map_err(history_error)? {
            cancelled(flag)?;
            let (id, stamp, page_id, raw): (i64, i64, i64, &str) = (
                row.try_get(0).map_err(history_error)?,
                row.try_get(1).map_err(history_error)?,
                row.try_get(2).map_err(history_error)?,
                row.try_get(3).map_err(history_error)?,
            );
            bytes = bytes
                .saturating_add(raw.len().saturating_mul(5))
                .saturating_add(256);
            ensure!(bytes <= MAX_BYTES, "activity.historyLimit");
            let shared = addresses
                .entry(page_id)
                .or_insert_with(|| Arc::new(address(raw)));
            self.visits.push(Visit {
                id,
                at_ms: stamp.saturating_sub(offset) / 1000,
                address: Arc::clone(shared),
            });
            if self.visits.len().is_multiple_of(256) {
                tokio::task::yield_now().await;
            }
        }
        drop(rows);
        cancelled(flag)?;
        tx.commit().await.map_err(history_error)?;
        Ok(())
    }

    /// This never navigates, evaluates scripts, creates tabs or closes pages.
    pub async fn observe_tabs(&mut self, endpoint: Option<&str>, running: bool) {
        if !running {
            return;
        }
        self.tabs_state = "connection_required";
        let Some(endpoint) = endpoint else {
            return;
        };
        self.tabs_observed_at_ms = Some(now_ms());
        let result = async {
            if crate::bidi::is_endpoint(endpoint) {
                let mut client = crate::bidi::Client::connect(endpoint).await?;
                let tree = client
                    .call("browsingContext.getTree", json!({"maxDepth":0}))
                    .await;
                client.detach().await;
                Ok::<_, anyhow::Error>(
                    tree?["contexts"]
                        .as_array()
                        .ok_or_else(|| anyhow::anyhow!("activity.tabsUnavailable"))?
                        .iter()
                        .filter_map(|t| {
                            Some(Tab {
                                id: t["context"].as_str()?.into(),
                                address: address(t["url"].as_str()?),
                            })
                        })
                        .collect::<Vec<_>>(),
                )
            } else {
                let mut client = crate::cookies::Cdp::connect(endpoint).await?;
                let result = client.call("Target.getTargets", json!({})).await?;
                Ok(result["targetInfos"]
                    .as_array()
                    .ok_or_else(|| anyhow::anyhow!("activity.tabsUnavailable"))?
                    .iter()
                    .filter(|t| t["type"] == "page")
                    .filter_map(|t| {
                        Some(Tab {
                            id: t["targetId"].as_str()?.into(),
                            address: address(t["url"].as_str()?),
                        })
                    })
                    .collect::<Vec<_>>())
            }
        }
        .await;
        match result {
            Ok(tabs) => {
                self.tabs = tabs;
                self.tabs_state = "observed";
            }
            Err(_) => self.tabs_state = "unavailable",
        }
        self.aggregate();
    }

    fn aggregate(&mut self) {
        let mut sites = BTreeMap::<&str, Site>::new();
        let visits = self
            .visits
            .iter()
            .map(|v| (v.address.as_ref(), Some(v.at_ms)));
        let tabs = self.tabs.iter().map(|t| (&t.address, None));
        for (address, visit) in visits.chain(tabs) {
            let site = sites.entry(&address.key).or_insert_with(|| Site {
                key: address.key.clone(),
                registrable_domain: address.registrable.clone(),
                origins: Vec::new(),
                retained_visits: 0,
                last_visit_ms: None,
                current_tabs: 0,
            });
            if !site.origins.contains(&address.origin) {
                site.origins.push(address.origin.clone());
            }
            if let Some(at) = visit {
                site.retained_visits += 1;
                site.last_visit_ms = Some(site.last_visit_ms.map_or(at, |v| v.max(at)));
            } else {
                site.current_tabs += 1;
            }
        }
        self.sites = sites.into_values().collect();
        for site in &mut self.sites {
            site.origins.sort();
        }
        self.sites.sort_by(|a, b| {
            b.last_visit_ms
                .cmp(&a.last_visit_ms)
                .then_with(|| a.key.cmp(&b.key))
        });
    }

    pub fn first_page(
        self,
        profile: &str,
        actor: [u8; 32],
        run: Option<String>,
    ) -> Result<PendingPage> {
        let id = uuid::Uuid::now_v7().to_string();
        let expires = tokio::time::Instant::now() + TTL;
        let body = self.page(&id, Kind::Sites, 0, default_limit(), false, None)?;
        Ok(PendingPage {
            id,
            body,
            initial: Some(Entry {
                profile: profile.into(),
                actor,
                run,
                data: self,
                expires,
            }),
        })
    }

    fn page(
        &self,
        id: &str,
        kind: Kind,
        offset: usize,
        limit: usize,
        full: bool,
        site: Option<&str>,
    ) -> Result<Value> {
        ensure!((1..=500).contains(&limit), "activity.invalid");
        ensure!(
            !matches!(kind, Kind::Visits) || self.history_state != "busy",
            "activity.historyBusy"
        );
        let (total, items): (_, Vec<Value>) = match kind {
            Kind::Sites => {
                let items = self
                    .sites
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|s| {
                        let mut item = json!(s);
                        if self.history_state == "busy" {
                            item["retained_visits"] = Value::Null;
                        }
                        item
                    })
                    .collect();
                (self.sites.len(), items)
            }
            Kind::Visits => project_page(
                &self.visits,
                site,
                offset,
                limit,
                |v| &v.address,
                |v| {
                    json!({"id": v.id.to_string(), "at_ms": v.at_ms, "site_key": v.address.key,
                       "origin": v.address.origin, "url": v.address.url(full)})
                },
            ),
            Kind::Tabs => project_page(
                &self.tabs,
                site,
                offset,
                limit,
                |t| &t.address,
                |t| {
                    json!({"id": t.id, "site_key": t.address.key, "origin": t.address.origin,
                       "url": t.address.url(full)})
                },
            ),
        };
        ensure!(offset <= total, "activity.invalid");
        let next = offset + items.len();
        Ok(json!({
            "snapshot": id, "engine": self.engine,
            "source": if matches!(kind, Kind::Tabs) {"controlled_browser_tabs"} else {"native_retained_history"},
            "observed_at_ms": self.observed_at_ms, "days": self.days, "history_state": self.history_state,
            "tabs_state": self.tabs_state, "tabs_observed_at_ms": self.tabs_observed_at_ms,
            "kind": kind, "offset": offset, "total": total, "items": items,
            "next_offset": (next < total).then_some(next),
            "retained_visits": (self.history_state != "busy").then_some(self.visits.len()),
            "current_tabs": self.tabs.len(),
        }))
    }
}

fn project_page<T>(
    rows: &[T],
    site: Option<&str>,
    offset: usize,
    limit: usize,
    address: impl Fn(&T) -> &Address,
    project: impl Fn(&T) -> Value,
) -> (usize, Vec<Value>) {
    let Some(site) = site else {
        return (
            rows.len(),
            rows.iter().skip(offset).take(limit).map(project).collect(),
        );
    };
    let mut total = 0;
    let mut items = Vec::new();
    for row in rows.iter().filter(|row| address(row).key == site) {
        if total >= offset && items.len() < limit {
            items.push(project(row));
        }
        total += 1;
    }
    (total, items)
}

fn history_error(error: sqlx::Error) -> anyhow::Error {
    let busy = match &error {
        sqlx::Error::Database(e) => e
            .code()
            .is_some_and(|c| matches!(c.as_ref(), "5" | "6" | "261" | "262")),
        _ => false,
    };
    anyhow::anyhow!(if busy {
        "activity.historyBusy"
    } else {
        "activity.historyUnavailable"
    })
}

/// A first page owns its unpublished snapshot. Subsequent pages carry only
/// the projection so close and expiry can release the snapshot during a check.
pub struct PendingPage {
    id: String,
    body: Value,
    initial: Option<Entry>,
}

struct Entry {
    profile: String,
    actor: [u8; 32],
    run: Option<String>,
    data: Snapshot,
    expires: tokio::time::Instant,
}
pub struct Hub {
    entries: Arc<Mutex<BTreeMap<String, Entry>>>,
    scans: Arc<tokio::sync::Semaphore>,
}
impl Default for Hub {
    fn default() -> Self {
        Self {
            entries: Default::default(),
            scans: Arc::new(tokio::sync::Semaphore::new(2)),
        }
    }
}
impl Hub {
    pub fn scan_slot(&self) -> Result<tokio::sync::OwnedSemaphorePermit> {
        Arc::clone(&self.scans)
            .try_acquire_owned()
            .map_err(|_| anyhow::anyhow!("activity.historyBusy"))
    }
    pub async fn page(
        &self,
        profile: &str,
        actor: [u8; 32],
        run: Option<&str>,
        request: PageRequest,
    ) -> Result<PendingPage> {
        let PageRequest {
            snapshot,
            kind,
            offset,
            limit,
            full_url,
            site,
        } = request;
        let entries = self.entries.lock().await;
        let entry = entries
            .get(&snapshot)
            .filter(|e| {
                e.profile == profile
                    && e.actor == actor
                    && e.run.as_deref() == run
                    && e.expires > tokio::time::Instant::now()
            })
            .ok_or_else(|| anyhow::anyhow!("activity.snapshotExpired"))?;
        Ok(PendingPage {
            body: entry
                .data
                .page(&snapshot, kind, offset, limit, full_url, site.as_deref())?,
            id: snapshot,
            initial: None,
        })
    }

    pub async fn publish(
        &self,
        pending: PendingPage,
        cancel: &AtomicBool,
        check_access: impl std::future::Future<Output = Result<()>>,
    ) -> Result<Value> {
        // Do not hold the registry during external checks or yield after insertion.
        check_access.await?;
        let mut entries = self.entries.lock().await;
        cancelled(cancel)?;
        let PendingPage {
            id,
            mut body,
            initial,
        } = pending;
        let now = tokio::time::Instant::now();
        entries.retain(|_, e| e.expires > now);
        let expires = initial
            .as_ref()
            .or_else(|| entries.get(&id))
            .filter(|entry| entry.expires > now)
            .ok_or_else(|| anyhow::anyhow!("activity.snapshotExpired"))?
            .expires;
        body["expires_in_seconds"] = json!((expires - now).as_secs());
        if let Some(entry) = initial {
            ensure!(entries.len() < MAX_SNAPSHOTS, "activity.snapshotLimit");
            entries.insert(id.clone(), entry);
            let registry = Arc::downgrade(&self.entries);
            tokio::spawn(async move {
                tokio::time::sleep_until(expires).await;
                if let Some(entries) = registry.upgrade() {
                    entries.lock().await.remove(&id);
                }
            });
        }
        Ok(body)
    }
    pub async fn close(&self, id: &str, profile: &str, actor: [u8; 32]) -> Result<()> {
        let mut entries = self.entries.lock().await;
        ensure!(
            entries
                .get(id)
                .is_some_and(|e| e.profile == profile && e.actor == actor),
            "activity.snapshotExpired"
        );
        entries.remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
