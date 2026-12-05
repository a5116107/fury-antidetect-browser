// SPDX-License-Identifier: AGPL-3.0-or-later
//! Read-only retained history and separately observed top-level browser tabs.
//! Native SQLite is the source; bounded, expiring projections stay in memory.
use anyhow::{ensure, Result};
use futures_util::TryStreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{sqlite::SqliteConnectOptions, Connection, Row, SqliteConnection};
use std::{
    collections::BTreeMap,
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

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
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
    Page {
        snapshot: String,
        kind: Kind,
        #[serde(default)]
        offset: usize,
        #[serde(default = "default_limit")]
        limit: usize,
        #[serde(default)]
        full_url: bool,
        site: Option<String>,
    },
    Close {
        snapshot: String,
    },
    Cancel {
        request_id: String,
    },
}
fn default_days() -> Option<u16> {
    Some(30)
}
fn default_limit() -> usize {
    100
}

#[derive(Clone)]
struct Address {
    key: String,
    origin: String,
    registrable: Option<String>,
    public: String,
    full: String,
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

#[derive(Clone)]
struct Visit {
    id: i64,
    at_ms: i64,
    address: Address,
}
#[derive(Clone)]
struct Tab {
    id: String,
    address: Address,
}
#[derive(Serialize, Clone)]
pub struct Site {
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
            "SELECT v.id,v.visit_date AS stamp,p.url FROM moz_historyvisits v JOIN moz_places p ON p.id=v.place_id WHERE v.visit_date>=? ORDER BY v.visit_date DESC,v.id DESC"
        } else {
            "SELECT v.id,v.visit_time AS stamp,u.url FROM visits v JOIN urls u ON u.id=v.url WHERE v.visit_time>=? ORDER BY v.visit_time DESC,v.id DESC"
        };
        let mut rows = sqlx::query(sql).bind(since).fetch(&mut *tx);
        let mut bytes = 0usize;
        while let Some(row) = rows.try_next().await.map_err(history_error)? {
            cancelled(flag)?;
            let raw: String = row.try_get("url").map_err(history_error)?;
            bytes = bytes
                .saturating_add(raw.len().saturating_mul(5))
                .saturating_add(256);
            ensure!(bytes <= MAX_BYTES, "activity.historyLimit");
            let stamp: i64 = row.try_get("stamp").map_err(history_error)?;
            self.visits.push(Visit {
                id: row.try_get("id").map_err(history_error)?,
                at_ms: stamp.saturating_sub(offset) / 1000,
                address: address(&raw),
            });
            if self.visits.len() % 256 == 0 {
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
        let mut sites = BTreeMap::<String, Site>::new();
        let mut add = |address: &Address, visit: Option<i64>| {
            let site = sites.entry(address.key.clone()).or_insert_with(|| Site {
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
        };
        for visit in &self.visits {
            add(&visit.address, Some(visit.at_ms));
        }
        for tab in &self.tabs {
            add(&tab.address, None);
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
        let url = |a: &Address| {
            if full {
                a.full.clone()
            } else {
                a.public.clone()
            }
        };
        let visits = self
            .visits
            .iter()
            .filter(|v| site.is_none_or(|s| s == v.address.key));
        let tabs = self
            .tabs
            .iter()
            .filter(|t| site.is_none_or(|s| s == t.address.key));
        let (total,items) = match kind {
            Kind::Sites =>(self.sites.len(),self.sites.iter().skip(offset).take(limit).map(|s|{
                let mut item=json!(s);if self.history_state=="busy"{item["retained_visits"]=Value::Null;}item
            }).collect::<Vec<_>>()),
            Kind::Visits =>(visits.clone().count(),visits.skip(offset).take(limit).map(|v|json!({"id":v.id.to_string(),"at_ms":v.at_ms,"site_key":v.address.key,"origin":v.address.origin,"url":url(&v.address)})).collect()),
            Kind::Tabs =>(tabs.clone().count(),tabs.skip(offset).take(limit).map(|t|json!({"id":t.id,"site_key":t.address.key,"origin":t.address.origin,"url":url(&t.address)})).collect()),
        };
        ensure!(offset <= total, "activity.invalid");
        let next = offset + items.len();
        Ok(
            json!({"snapshot":id,"engine":self.engine,"source":if matches!(kind,Kind::Tabs){"controlled_browser_tabs"}else{"native_retained_history"},
            "observed_at_ms":self.observed_at_ms,"days":self.days,"history_state":self.history_state,"tabs_state":self.tabs_state,
            "tabs_observed_at_ms":self.tabs_observed_at_ms,"kind":kind_name(kind),"offset":offset,"total":total,"items":items,
            "next_offset":if next<total{Some(next)}else{None},"retained_visits":if self.history_state=="busy"{None}else{Some(self.visits.len())},"current_tabs":self.tabs.len()}),
        )
    }
}
fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Sites => "sites",
        Kind::Visits => "visits",
        Kind::Tabs => "tabs",
    }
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
    pub async fn insert(
        &self,
        profile: &str,
        actor: [u8; 32],
        run: Option<String>,
        data: Snapshot,
    ) -> Result<String> {
        let mut entries = self.entries.lock().await;
        entries.retain(|_, e| e.expires > tokio::time::Instant::now());
        ensure!(entries.len() < MAX_SNAPSHOTS, "activity.snapshotLimit");
        let id = uuid::Uuid::now_v7().to_string();
        entries.insert(
            id.clone(),
            Entry {
                profile: profile.into(),
                actor,
                run,
                data,
                expires: tokio::time::Instant::now() + TTL,
            },
        );
        let registry = Arc::clone(&self.entries);
        let expired = id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(TTL).await;
            registry.lock().await.remove(&expired);
        });
        Ok(id)
    }
    pub async fn page(
        &self,
        id: &str,
        profile: &str,
        actor: [u8; 32],
        run: Option<&str>,
        kind: Kind,
        offset: usize,
        limit: usize,
        full: bool,
        site: Option<&str>,
    ) -> Result<Value> {
        let mut entries = self.entries.lock().await;
        entries.retain(|_, e| e.expires > tokio::time::Instant::now());
        let entry = entries
            .get(id)
            .filter(|e| e.profile == profile && e.actor == actor && e.run.as_deref() == run)
            .ok_or_else(|| anyhow::anyhow!("activity.snapshotExpired"))?;
        let mut page = entry.data.page(id, kind, offset, limit, full, site)?;
        page["expires_in_seconds"] = json!(entry
            .expires
            .saturating_duration_since(tokio::time::Instant::now())
            .as_secs());
        Ok(page)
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
