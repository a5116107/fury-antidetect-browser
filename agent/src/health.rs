// SPDX-License-Identifier: AGPL-3.0-or-later
//! Browser-observed health, scoped work and bounded encrypted local history.
use crate::{cookies::Cdp, store::Store};
mod assessment;
mod baseline;
mod config;
use anyhow::{ensure, Result};
use assessment::classify;
pub use baseline::Baseline;
use config::{endpoint, save_settings};
pub use config::{settings, Settings};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::{watch, Mutex};

fn error(code: &'static str) -> anyhow::Error {
    crate::ipc::Coded {
        code,
        message: code.into(),
    }
    .into()
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub fn scope(scope: &str, id: &str) -> Result<String> {
    use sha2::{Digest, Sha256};
    if id.is_empty()
        || id.len() > 256
        || id.chars().chain(scope.chars()).any(char::is_control)
        || scope.len() > 2048
    {
        return Err(error("hc.invalid"));
    }
    Ok(format!(
        "profile_health:{:x}",
        Sha256::digest(format!("{scope}\0{id}").as_bytes())
    ))
}

#[derive(Clone)]
pub struct Snapshot {
    pub launch_id: String,
    pub profile_id: String,
    pub key: String,
    pub probe_url: String,
    pub checker_url: String,
    pub expected: Value,
    pub generation: String,
    pub engine: &'static str,
}
impl Snapshot {
    pub fn new(
        profile_id: &str,
        server: &str,
        probe_url: &str,
        checker_url: &str,
        config: &Value,
        seed: u64,
        engine: &'static str,
    ) -> Result<Self> {
        let key = scope(server, profile_id)?;
        let generation = baseline::generation(&key, seed);
        Ok(Self {
            launch_id: uuid::Uuid::now_v7().to_string(),
            profile_id: profile_id.into(),
            key,
            generation,
            engine,
            probe_url: probe_url.into(),
            checker_url: checker_url.into(),
            expected: json!({"navigator":config["navigator"], "screen":config["screen"], "locale":config["locale"], "clientHints":config["clientHints"],"engine":config["engine"],"engine_major":config["engine_major"]}),
        })
    }
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Check {
    pub key: String,
    pub verdict: String,
    pub code: String,
    pub source: String,
    pub facts: Vec<String>,
}
fn check(key: &str, verdict: &str, code: &str, source: &str, facts: Vec<String>) -> Check {
    Check {
        key: key.into(),
        verdict: verdict.into(),
        code: code.into(),
        source: source.into(),
        facts: facts
            .into_iter()
            .take(16)
            .map(|s| s.chars().take(160).collect())
            .collect(),
    }
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Report {
    pub id: String,
    pub profile_id: String,
    pub launch_id: String,
    #[serde(default)]
    pub settings_revision: String,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    pub state: String,
    pub verdict: String,
    pub browser_version: String,
    pub checks: Vec<Check>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<Baseline>,
}
#[derive(Serialize)]
pub struct Summary {
    id: String,
    started_at: u64,
    state: String,
    check: Option<Check>,
}
struct Job {
    report: Report,
    cancel: Option<watch::Sender<bool>>,
    cleanup_failed: bool,
}
#[derive(Default)]
pub struct Hub {
    jobs: Mutex<HashMap<String, Job>>,
    settings_lock: Mutex<()>,
}
async fn read_history(store: &Store, key: &str) -> Result<Vec<Report>> {
    let reports: Vec<Report> = store
        .local_value(key)
        .await?
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| error("hc.historyInvalid"))?
        .unwrap_or_default();
    if reports.len() > 20 {
        return Err(error("hc.historyInvalid"));
    }
    Ok(reports)
}
async fn persist(store: &Store, key: &str, report: &Report) -> Result<()> {
    if serde_json::to_vec(report)?.len() > 32 * 1024 {
        return Err(error("hc.reportLimit"));
    }
    let mut history = read_history(store, key).await?;
    history.retain(|r| r.id != report.id);
    history.insert(0, report.clone());
    history.truncate(20);
    store
        .save_local_value(key, Some(&serde_json::to_value(history)?))
        .await
}
impl Hub {
    pub async fn save_settings(&self, store: &Store, value: Value) -> Result<Value> {
        let _write = self.settings_lock.lock().await;
        save_settings(store, value).await
    }
    pub async fn current(&self, key: &str) -> Option<Report> {
        self.jobs.lock().await.get(key).map(|j| j.report.clone())
    }
    pub async fn cancel(&self, key: &str, run_id: Option<&str>) -> bool {
        self.jobs
            .lock()
            .await
            .get(key)
            .filter(|j| run_id.is_none_or(|id| j.report.id == id))
            .and_then(|j| j.cancel.as_ref())
            .is_some_and(|tx| tx.send(true).is_ok())
    }
    pub async fn history(&self, store: &Store, key: &str) -> Result<Vec<Report>> {
        let jobs = self.jobs.lock().await;
        let active = jobs
            .get(key)
            .filter(|j| j.cancel.is_some())
            .map(|j| j.report.id.as_str());
        let mut reports = read_history(store, key).await?;
        let mut changed = false;
        for report in &mut reports {
            if report.state == "running" && active != Some(report.id.as_str()) {
                report.state = "interrupted".into();
                report.finished_at = Some(now());
                report.verdict = "unknown".into();
                changed = true;
            }
        }
        if changed {
            store
                .save_local_value(key, Some(&serde_json::to_value(&reports)?))
                .await?;
        }
        Ok(reports)
    }
    pub async fn summary(&self, store: &Store, key: &str) -> Result<Option<Summary>> {
        let history = self.history(store, key).await?;
        let report = self
            .current(key)
            .await
            .or_else(|| history.into_iter().next());
        Ok(report.map(|report| Summary {
            id: report.id,
            started_at: report.started_at,
            state: report.state,
            check: report
                .checks
                .into_iter()
                .find(|check| check.key == "fingerprint"),
        }))
    }
    pub async fn clear(&self, store: &Store, key: &str, environment_open: bool) -> Result<()> {
        let mut jobs = self.jobs.lock().await;
        if jobs.get(key).is_some_and(|j| j.cancel.is_some()) {
            return Err(error("hc.busy"));
        }
        if environment_open && jobs.get(key).is_some_and(|j| j.cleanup_failed) {
            return Err(error("hc.cleanupRequired"));
        }
        store.save_local_value(key, None).await?;
        jobs.remove(key);
        Ok(())
    }
    pub async fn start(
        self: &Arc<Self>,
        store: Store,
        snapshot: Snapshot,
        ws: String,
    ) -> Result<Report> {
        let config = settings(&store).await?;
        endpoint(&snapshot.checker_url, true).map_err(|_| error("hc.checkerInvalid"))?;
        let mut jobs = self.jobs.lock().await;
        if let Some(job) = jobs.get(&snapshot.key) {
            if job.cancel.is_some() {
                return Err(error("hc.busy"));
            }
            if job.cleanup_failed && job.report.launch_id == snapshot.launch_id {
                return Err(error("hc.cleanupRequired"));
            }
        }
        if jobs.values().filter(|j| j.cancel.is_some()).count() >= 3 {
            return Err(error("hc.capacity"));
        }
        if jobs.len() >= 64 {
            let remove = jobs
                .iter()
                .filter(|(_, j)| j.cancel.is_none())
                .min_by_key(|(_, j)| j.report.started_at)
                .map(|(key, _)| key.clone());
            if let Some(key) = remove {
                jobs.remove(&key);
            }
        }
        let report = Report {
            id: uuid::Uuid::now_v7().to_string(),
            profile_id: snapshot.profile_id.clone(),
            launch_id: snapshot.launch_id.clone(),
            settings_revision: config.revision.clone(),
            started_at: now(),
            finished_at: None,
            state: "running".into(),
            verdict: "unknown".into(),
            browser_version: String::new(),
            checks: Vec::new(),
            fingerprint: read_history(&store, &snapshot.key)
                .await?
                .into_iter()
                .find_map(|report| report.fingerprint),
        };
        persist(&store, &snapshot.key, &report).await?;
        let (cancel, receiver) = watch::channel(false);
        jobs.insert(
            snapshot.key.clone(),
            Job {
                report: report.clone(),
                cancel: Some(cancel),
                cleanup_failed: false,
            },
        );
        let hub = Arc::clone(self);
        let mut result = report.clone();
        tokio::spawn(async move {
            let previous_anchor = result.fingerprint.clone();
            let (outcome, cleanup_ok) =
                collect(&ws, &snapshot, &config, &result.id, receiver).await;
            match outcome {
                Ok((dump, version)) => {
                    result.checks = classify(&snapshot, &config, &result.id, &dump, &version);
                    let identity_matches = ["identity", "core"].iter().all(|key| {
                        result
                            .checks
                            .iter()
                            .any(|item| item.key == *key && item.verdict == "pass")
                    });
                    result.checks.push(baseline::assess(
                        &snapshot,
                        cleanup_ok.then_some(&dump),
                        &version,
                        result.started_at,
                        &result.id,
                        identity_matches,
                        &mut result.fingerprint,
                    ));
                    result.browser_version = version;
                    result.state = "complete".into();
                    result.verdict = if result.checks.iter().any(|c| c.verdict == "warn") {
                        "warn"
                    } else if result.checks.iter().any(|c| c.verdict == "unknown") {
                        "unknown"
                    } else {
                        "pass"
                    }
                    .into();
                }
                Err(code) => {
                    result.state = if code == "cancelled" {
                        "cancelled"
                    } else {
                        "error"
                    }
                    .into();
                    result.checks = vec![check("browser", "unknown", code, "browser", vec![])];
                    result.checks.push(baseline::assess(
                        &snapshot,
                        None,
                        "",
                        result.started_at,
                        &result.id,
                        false,
                        &mut result.fingerprint,
                    ));
                }
            }
            if !cleanup_ok {
                result.state = "error".into();
                result.verdict = "unknown".into();
                result.checks.push(check(
                    "browser",
                    "unknown",
                    "cleanupRequired",
                    "browser",
                    vec![],
                ));
            }
            result.finished_at = Some(now());
            if persist(&store, &snapshot.key, &result).await.is_err() {
                result.state = "error".into();
                result.verdict = "unknown".into();
                result.fingerprint = previous_anchor;
                result.checks.retain(|item| item.key != "fingerprint");
                result.checks.push(check(
                    "fingerprint",
                    "unknown",
                    "fingerprintIncomplete",
                    "local",
                    vec![],
                ));
                result.checks.push(check(
                    "history",
                    "unknown",
                    "historyWriteFailed",
                    "local",
                    vec![],
                ));
            }
            if let Some(job) = hub.jobs.lock().await.get_mut(&snapshot.key) {
                job.report = result;
                job.cancel = None;
                job.cleanup_failed = !cleanup_ok;
            }
        });
        Ok(report)
    }
}

async fn collect(
    ws: &str,
    snapshot: &Snapshot,
    config: &Settings,
    nonce: &str,
    mut cancel: watch::Receiver<bool>,
) -> (std::result::Result<(Value, String), &'static str>, bool) {
    if crate::bidi::is_endpoint(ws) {
        return collect_gecko(ws, snapshot, config, nonce, cancel).await;
    }
    let url = format!("{}?health_run={nonce}", snapshot.probe_url);
    let mut target = None;
    let operation = async {
        let mut cdp = Cdp::connect(ws).await?;
        let version = cdp.call("Browser.getVersion", json!({})).await?["product"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(64)
            .collect::<String>();
        let created = cdp
            .call("Target.createTarget", json!({"url":url, "background":true}))
            .await?;
        let id = created["targetId"]
            .as_str()
            .ok_or_else(|| error("hc.browserUnavailable"))?
            .to_owned();
        target = Some(id.clone());
        let attached = cdp
            .call(
                "Target.attachToTarget",
                json!({"targetId":id,"flatten":true}),
            )
            .await?;
        let session = attached["sessionId"]
            .as_str()
            .ok_or_else(|| error("hc.browserUnavailable"))?
            .to_owned();
        let ready = tokio::time::Instant::now() + Duration::from_secs(8);
        loop {
            match cdp.call_in(Some(&session), "Runtime.evaluate", json!({"expression":"typeof window.furyProbe === 'function'", "returnByValue":true})).await {
                Ok(response) if response.pointer("/result/value") == Some(&Value::Bool(true)) => break,
                Ok(_) => {}
                // A new target may still be committing its first navigation.
                // Only its read-only readiness query is safe to retry; the
                // actual probe and network requests below are never replayed.
                Err(error) if matches!(error.downcast_ref::<crate::cookies::CdpError>(),
                    Some(crate::cookies::CdpError::ContextChanged)) => {}
                Err(error) => return Err(error),
            }
            ensure!(tokio::time::Instant::now() < ready, "hc.probeUnavailable");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let options = json!({"network":{"nonce":nonce,"checker_url":snapshot.checker_url,"dns_url":config.dns_url,"ipv6_url":config.ipv6_url,"stun_urls":config.stun_urls}});
        let expression = format!("window.furyProbe({options})");
        let response = cdp
            .call_in(
                Some(&session),
                "Runtime.evaluate",
                json!({"expression":expression,"returnByValue":true,"awaitPromise":true}),
            )
            .await?;
        ensure!(
            response.get("exceptionDetails").is_none(),
            "hc.probeUnavailable"
        );
        let dump = response
            .pointer("/result/value")
            .cloned()
            .ok_or_else(|| error("hc.probeUnavailable"))?;
        Ok::<_, anyhow::Error>((dump, version))
    };
    let cancelled = *cancel.borrow();
    let result = if cancelled {
        drop(operation);
        Err("cancelled")
    } else {
        tokio::select! {
            _ = cancel.changed() => Err("cancelled"),
            result = tokio::time::timeout(Duration::from_secs(35), operation) => match result {
                Ok(Ok(value)) => Ok(value), Ok(Err(_)) => Err("browserUnavailable"), Err(_) => Err("timedOut"),
            }
        }
    };
    let cleanup = async {
        let mut cdp = Cdp::connect(ws).await?;
        let targets = if let Some(id) = target {
            vec![id]
        } else {
            cdp.call("Target.getTargets", json!({})).await?["targetInfos"]
                .as_array()
                .map(|all| {
                    all.iter()
                        .filter(|t| t["type"] == "page" && t["url"] == url)
                        .filter_map(|t| t["targetId"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        for id in targets {
            let closed = cdp
                .call("Target.closeTarget", json!({"targetId":id}))
                .await?;
            ensure!(closed["success"] == true, "hc.cleanupRequired");
        }
        Ok::<_, anyhow::Error>(())
    };
    let cleanup_ok = matches!(
        tokio::time::timeout(Duration::from_secs(3), cleanup).await,
        Ok(Ok(()))
    );
    (result, cleanup_ok)
}

async fn collect_gecko(
    ws: &str,
    snapshot: &Snapshot,
    config: &Settings,
    nonce: &str,
    mut cancel: watch::Receiver<bool>,
) -> (std::result::Result<(Value, String), &'static str>, bool) {
    let mut client = match crate::bidi::Client::connect(ws).await {
        Ok(c) => c,
        Err(_) => return (Err("browserUnavailable"), true),
    };
    let mut target = None;
    let operation = async {
        let created = client
            .call(
                "browsingContext.create",
                json!({"type":"tab","background":true}),
            )
            .await?;
        let context = created["context"]
            .as_str()
            .ok_or_else(|| error("hc.browserUnavailable"))?
            .to_string();
        target = Some(context.clone());
        client
            .navigate(
                &context,
                &format!("{}?health_run={nonce}", snapshot.probe_url),
            )
            .await?;
        let options = json!({"network":{"nonce":nonce,"checker_url":snapshot.checker_url,"dns_url":config.dns_url,"ipv6_url":config.ipv6_url,"stun_urls":config.stun_urls}});
        let dump = client
            .evaluate(&context, &format!("window.furyProbe({options})"), false)
            .await?;
        Ok::<_, anyhow::Error>((
            dump,
            format!(
                "Firefox/{}",
                client.browser_version.as_deref().unwrap_or("unknown")
            ),
        ))
    };
    let result = if *cancel.borrow() {
        drop(operation);
        Err("cancelled")
    } else {
        tokio::select! {
            _=cancel.changed()=>Err("cancelled"),
            value=tokio::time::timeout(Duration::from_secs(35),operation)=>match value{Ok(Ok(value))=>Ok(value),Ok(Err(_))=>Err("browserUnavailable"),Err(_)=>Err("timedOut")}
        }
    };
    let cleanup = if let Some(target) = target {
        matches!(
            tokio::time::timeout(
                Duration::from_secs(4),
                client.call("browsingContext.close", json!({"context":target}))
            )
            .await,
            Ok(Ok(_))
        )
    } else {
        true
    };
    client.detach().await;
    (result, cleanup)
}

#[cfg(test)]
mod tests;
