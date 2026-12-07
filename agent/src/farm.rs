// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! One durable scheduler for task-center runs and existing daily warm-up plans.
//! Claims are persisted before dispatch; restart never replays in-flight effects.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use rand::seq::SliceRandom;
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::warm;
mod trigger;
pub use trigger::Trigger;

/// More than this is a different product.
pub const MAX_DAYS: u32 = 90;
const MAX_SITES_PER_DAY: u32 = 100;
const MAX_AT_ONCE: u32 = 6;
/// A run that has not reported in this long is not going to.
const STALE_MS: u64 = 2 * 60 * 60 * 1000;
/// A day with less of its hours left than this is not started.
const MIN_WINDOW_MS: i64 = 10 * 60 * 1000;

/// One profile in a plan, as the shell described it when the plan was made.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Target {
    #[serde(default)]
    pub resource: Resource,
    pub id: String,
    pub name: String,
    /// "local", "team" or "shared", as the shell has it. Anything but local is
    /// opened by the shell.
    #[serde(default = "local")]
    pub origin: String,
    /// IANA name the profile's clock follows; none means this machine's.
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub server: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    #[default]
    Profile,
    Device,
}

fn local() -> String {
    "local".into()
}

impl Target {
    pub fn is_local(&self) -> bool {
        self.origin == "local"
    }
    fn owner_key(&self) -> (Resource, String) {
        (self.resource, self.id.clone())
    }
    fn matches_action(&self,action:Action)->bool {
        (self.resource==Resource::Device)==action.is_device()
            && (self.resource!=Resource::Device || self.is_local() && self.server.is_none())
    }
}

/// What the operator asked for.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spec {
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default)]
    pub action: Action,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<crate::workflow::Invocation>,
    /// None keeps the existing profile-timezone daily schedule.
    #[serde(default)]
    pub once_at_ms: Option<u64>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub trigger: Option<Trigger>,
    #[serde(default = "yes")]
    pub close_after: bool,

    #[serde(default)]
    pub name: String,
    pub urls: Vec<String>,
    pub days: u32,
    /// Sites a day, as a range; each profile draws its own number each day.
    pub sites_per_day: (u32, u32),
    /// Local hours, [from, to). 0 and 24 are the day's ends.
    #[serde(default = "default_hours")]
    pub hours: (u32, u32),
    #[serde(default = "default_dwell")]
    pub dwell_seconds: (u64, u64),
    #[serde(default)]
    pub follow_link: bool,
    /// Browsers this plan may have open at once.
    #[serde(default = "default_at_once")]
    pub at_once: u32,
    /// Set the stage to "ready" when a profile's last day is done. The shell
    /// applies it, because a team profile's stage lives on the server.
    #[serde(default)]
    pub set_stage: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    Warm,
    Health,
    Workflow,
    DeviceStart,
    DeviceStop,
}
impl Action {
    pub fn is_device(self)->bool {matches!(self,Self::DeviceStart|Self::DeviceStop)}
}
fn yes() -> bool {
    true
}
fn run_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
fn err(code: &'static str) -> anyhow::Error {
    crate::ipc::Coded {
        code,
        message: code.into(),
    }
    .into()
}

fn default_hours() -> (u32, u32) {
    (10, 22)
}
fn default_dwell() -> (u64, u64) {
    (8, 25)
}
fn default_at_once() -> u32 {
    2
}

impl Spec {
    pub fn check(&self) -> anyhow::Result<()> {
        self.check_trigger()?;
        if self.action.is_device() && (!self.urls.is_empty() || self.workflow.is_some() || self.close_after || self.follow_link || self.set_stage) {
            return Err(err("task.deviceParameters"));
        }
        match (self.action, &self.workflow) {
            (Action::Workflow, Some(workflow)) => workflow.check()?,
            (Action::Workflow, None) | (Action::Warm | Action::Health, Some(_)) => return Err(crate::workflow::error("wf.version")),
            _ => {},
        }
        if self
            .request_id
            .as_ref()
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_err())
        {
            return Err(err("task.invalid"));
        }
        if self.action == Action::Warm && self.urls.iter().all(|u| u.trim().is_empty()) {
            anyhow::bail!("nothing to visit: the list is empty");
        }
        if !(1..=MAX_DAYS).contains(&self.days) {
            anyhow::bail!("days: from 1 to {MAX_DAYS}");
        }
        let (lo, hi) = self.sites_per_day;
        if lo < 1 || hi < lo || hi > MAX_SITES_PER_DAY {
            anyhow::bail!(
                "sites a day: from 1 to {MAX_SITES_PER_DAY}, the first no more than the second"
            );
        }
        let (from, to) = self.hours;
        if to > 24 || from >= to {
            anyhow::bail!("hours: from 0 to 24, the start before the end");
        }
        if !(1..=MAX_AT_ONCE).contains(&self.at_once) {
            anyhow::bail!("at once: from 1 to {MAX_AT_ONCE}");
        }
        if self.name.len() > 160
            || self.name.chars().any(char::is_control)
            || self.urls.len() > 100
            || self.once_at_ms.is_some_and(|n| n > 32_503_680_000_000)
        {
            return Err(err("task.invalid"));
        }
        for raw in &self.urls {
            let url = if raw.contains("://") {
                raw.trim().to_string()
            } else {
                format!("https://{}", raw.trim())
            };
            if raw.len() > 2048 || fury_shared::proxy_list::validate_http_url(&url).is_err() {
                return Err(err("task.url"));
            }
        }
        let (dlo, dhi) = self.dwell_seconds;
        if dlo < 1 || dhi < dlo || dhi > 900 {
            anyhow::bail!("time per page: the first no more than the second");
        }
        Ok(())
    }
}

/// How a session ended.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Done {
        sites: usize,
        cookies: usize,
    },
    Failed {
        error: String,
    },
    Skipped {
        why: String,
    },
    Partial {
        sites: usize,
        cookies: usize,
        code: String,
    },
    Cancelled,
    Interrupted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub opened_generation: Option<String>,
    #[serde(default = "run_id")]
    pub run_id: String,

    pub at_ms: u64,
    pub urls: Vec<String>,
    #[serde(default)]
    pub started_ms: Option<u64>,
    #[serde(default)]
    pub ended: Option<Outcome>,
}

impl Session {
    fn in_flight(&self) -> bool {
        self.started_ms.is_some() && self.ended.is_none()
    }
    fn waiting(&self) -> bool {
        self.started_ms.is_none() && self.ended.is_none()
    }
}

/// One profile's way through a plan.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Track {
    pub days_done: u32,
    /// The last local day planned, "YYYY-MM-DD". The next starts after it.
    #[serde(default)]
    pub last_day: Option<String>,
    /// The day `sessions` belong to, while one is open.
    #[serde(default)]
    pub day: Option<String>,
    #[serde(default)]
    pub window_end_ms: u64,
    #[serde(default)]
    pub sessions: Vec<Session>,
    /// Sites visited over the whole plan, and the jar at the last session.
    #[serde(default)]
    pub sites: u64,
    #[serde(default)]
    pub cookies: Option<usize>,
    /// The last thing that went wrong, for the operator.
    #[serde(default)]
    pub last_error: Option<String>,
    /// A stage the shell is to set, then acknowledge.
    #[serde(default)]
    pub stage_pending: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Farm {
    #[serde(default)]
    pub cancelled: bool,
    #[serde(default)]
    pub review_required: bool,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub history: Vec<Run>,

    pub id: String,
    pub created_ms: u64,
    pub spec: Spec,
    pub targets: Vec<Target>,
    #[serde(default)]
    pub tracks: BTreeMap<String, Track>,
    #[serde(default)]
    pub paused: bool,
}

impl Farm {
    fn in_flight(&self) -> usize {
        self.tracks
            .values()
            .flat_map(|t| &t.sessions)
            .filter(|s| s.in_flight())
            .count()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub profile_id: String,
    pub planned_ms: u64,
    pub started_ms: u64,
    pub finished_ms: Option<u64>,
    pub state: String,
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub code: Option<String>,
}

/// A local session the agent is to start now.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Start {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub borrowed_generation: Option<String>,
    #[serde(default)]
    pub resource: Resource,
    pub action: Action,
    #[serde(default)]
    pub workflow: Option<crate::workflow::Invocation>,

    pub profile_id: String,
    pub name: String,
    pub plan: warm::Plan,
}

/// A team session that is due, for the shell to claim.
#[derive(Debug, Clone, Serialize)]
pub struct Due {
    pub farm_id: String,
    pub profile_id: String,
    pub name: String,
    pub origin: String,
}

pub struct Farms {
    path: PathBuf,
    pub list: Vec<Farm>,
    written: String,
    pub error: Option<String>,
    invalid_file: bool,
    lease: Option<std::fs::File>,
}

impl Farms {
    /// Restoring files is not approval to replay scheduled browser actions.
    pub(crate) fn suspend_restored(path: PathBuf) -> anyhow::Result<()> {
        if !path.exists() { return Ok(()); }
        let mut farms = Self::load(path);
        anyhow::ensure!(farms.error.is_none(), "backup.tasksInvalid");
        for farm in &mut farms.list { farm.paused = true; }
        farms.save()
    }
    pub fn reload_after_error(&mut self) -> anyhow::Result<()> {
        if self.error.is_none() {
            return Ok(());
        }
        if self.list.iter().any(|f| f.in_flight() > 0) {
            return Err(err("task.running"));
        }
        let path = self.path.clone();
        drop(self.lease.take());
        *self = Self::load(path);
        if self.error.is_some() {
            return Err(err("task.storage"));
        }
        Ok(())
    }
    pub fn load(path: PathBuf) -> Self {
        // A duplicate daemon must not mark the live owner's claims interrupted
        // before it discovers the IPC address is already in use.
        let lease = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("lock"))
            .ok()
            .filter(|file| file.try_lock().is_ok());
        if lease.is_none() {
            return Self {
                path,
                list: Vec::new(),
                written: "[]".into(),
                error: Some("task.storage".into()),
                invalid_file: true,
                lease: None,
            };
        }
        let read = std::fs::read_to_string(&path);
        let (raw, invalid) = match read {
            Ok(raw) => (raw, false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ("[]".into(), false),
            Err(_) => ("[]".into(), true),
        };
        let parsed = if raw.len() <= 8 * 1024 * 1024 {
            serde_json::from_str::<Vec<Farm>>(&raw)
                .ok()
                .filter(|tasks| {
                    tasks.len() <= 100
                        && tasks.iter().all(|f| {
                            f.spec.check().is_ok()
                                && f.valid_trigger_tracks()
                                && !f.targets.is_empty()
                                && f.targets.len() <= 100
                                && f.history.len() <= 100
                                && f.tracks.len() <= 100
                                && f.targets.iter().all(|t| {
                                    !t.id.is_empty()
                                        && t.id.len() <= 256
                                        && t.name.len() <= 256
                                        && !t.id.chars().any(char::is_control)
                                        && t.matches_action(f.spec.action)
                                })
                                && f.tracks.values().all(|tr| tr.sessions.len() <= 100)
                        })
                })
        } else {
            None
        };
        let invalid = invalid || parsed.is_none();
        let mut me = Self {
            path,
            list: parsed.unwrap_or_default(),
            written: raw,
            error: invalid.then(|| "task.storage".into()),
            invalid_file: invalid,
            lease,
        };
        if invalid {
            return me;
        }
        for farm in &mut me.list {
            farm.skip_trigger_slots(ms(Utc::now()),"task.triggerMissed",false);
            let mut interrupted = false;
            for (pid, track) in &mut farm.tracks {
                for s in track.sessions.iter_mut().filter(|s| s.in_flight()) {
                    s.ended = Some(Outcome::Interrupted);
                    if let Some(run) = farm.history.iter_mut().find(|run| run.id == s.run_id) {
                        run.state = "interrupted".into();
                        run.phase = "review".into();
                        run.finished_ms = Some(ms(Utc::now()));
                        run.code = Some("task.interrupted".into());
                    } else {
                        farm.history.push(Run {
                            id: s.run_id.clone(),
                            profile_id: pid.clone(),
                            planned_ms: s.at_ms,
                            started_ms: s.started_ms.unwrap_or(s.at_ms),
                            finished_ms: Some(ms(Utc::now())),
                            state: "interrupted".into(),
                            phase: "review".into(),
                            done: 0,
                            total: s.urls.len(),
                            code: Some("task.interrupted".into()),
                        });
                    }
                    interrupted = true;
                }
            }
            if interrupted {
                farm.paused = true;
                farm.review_required = true;
                farm.revision += 1;
            }
        }
        let _ = me.save();
        me
    }

    /// A failed write rolls back memory too. No claim may escape before commit.
    pub fn save(&mut self) -> anyhow::Result<()> {
        if self.invalid_file {
            return Err(err("task.storage"));
        }
        let body = serde_json::to_string_pretty(&self.list)?;
        if body == self.written {
            return Ok(());
        }
        let tmp = self.path.with_extension("json.tmp");
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(body.as_bytes())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, &self.path)
        };
        if body.len() > 8 * 1024 * 1024 || write().is_err() {
            self.list = serde_json::from_str(&self.written).unwrap_or_default();
            self.error = Some("task.storage".into());
            let _ = std::fs::remove_file(&tmp);
            return Err(err("task.storage"));
        }
        self.written = body;
        self.error = None;
        Ok(())
    }
    pub fn create(
        &mut self,
        spec: Spec,
        targets: Vec<Target>,
        now_ms: u64,
    ) -> anyhow::Result<String> {
        spec.check()?;
        if spec.workflow.as_ref().is_some_and(|w|w.debug) && (targets.len()!=1 || spec.at_once!=1 || spec.once_at_ms.is_none()) {
            return Err(crate::workflow::error("wf.debugSingle"));
        }
        if self.invalid_file {
            return Err(err("task.storage"));
        }
        if let Some(existing) = spec.request_id.as_ref().and_then(|id| {
            self.list
                .iter()
                .find(|f| f.spec.request_id.as_ref() == Some(id))
        }) {
            if serde_json::to_value(&spec)? != serde_json::to_value(&existing.spec)?
                || serde_json::to_value(&targets)? != serde_json::to_value(&existing.targets)?
            {
                return Err(err("task.changed"));
            }
            return Ok(existing.id.clone());
        }
        let mut ids = HashSet::new();
        if targets.is_empty()
            || targets.len() > 100
            || self.list.len() >= 100
            || targets.iter().any(|t| {
                t.id.is_empty()
                    || t.id.len() > 256
                    || t.id.chars().any(char::is_control)
                    || t.name.len() > 256
                    || !matches!(t.origin.as_str(), "local" | "team" | "shared")
                    || !t.matches_action(spec.action)
                    || !ids.insert(&t.id)
            })
        {
            return Err(err("task.invalid"));
        }
        let id = run_id();
        let spec = Spec {
            urls: spec
                .urls
                .iter()
                .map(|u| u.trim().to_string())
                .filter(|u| !u.is_empty())
                .collect(),
            ..spec
        };
        let tracks=spec.trigger_tracks(&targets,now_ms)?;
        // Different tasks may queue for a profile; the single dispatcher owns its exclusion.
        self.list.push(Farm {
            id: id.clone(),
            created_ms: now_ms,
            spec,
            targets,
            tracks,
            paused: false,
            cancelled: false,
            review_required: false,
            revision: 1,
            history: Vec::new(),
        });
        self.save()?;
        Ok(id)
    }
    pub fn delete(&mut self, id: &str) -> anyhow::Result<bool> {
        if self.list.iter().any(|f| f.id == id && f.in_flight() > 0) {
            return Err(err("task.running"));
        }
        let before = self.list.len();
        self.list.retain(|f| f.id != id);
        self.save()?;
        Ok(before != self.list.len())
    }
    pub fn expect_revision(&self, id: &str, revision: Option<u64>) -> anyhow::Result<()> {
        if let Some(expected) = revision {
            if !self.list.iter().any(|task| task.id == id && task.revision == expected) {
                return Err(err("task.changed"));
            }
        }
        Ok(())
    }

    pub fn pause(&mut self, id: &str, paused: bool) -> anyhow::Result<bool> {
        let f = self
            .list
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or_else(|| err("task.missing"))?;
        if f.cancelled || (!paused && f.review_required) {
            return Err(err("task.review"));
        }
        f.paused = paused;
        if !paused {f.skip_trigger_slots(ms(Utc::now()),"task.triggerMissed",false);}
        f.revision += 1;
        self.save()?;
        Ok(true)
    }
    pub fn cancel(&mut self, id: &str) -> anyhow::Result<Vec<(String, String)>> {
        let f = self
            .list
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or_else(|| err("task.missing"))?;
        f.cancelled = true;
        f.paused = true;
        f.revision += 1;
        let mut active = Vec::new();
        for (pid, tr) in &mut f.tracks {
            for s in &mut tr.sessions {
                if s.in_flight() {
                    active.push((pid.clone(), s.run_id.clone()));
                } else if s.waiting() {
                    s.ended = Some(Outcome::Cancelled);
                }
            }
        }
        self.save()?;
        Ok(active)
    }
    pub fn active(&self, id: &str, pid: &str, run: &str) -> bool {
        self.list
            .iter()
            .find(|f| f.id == id && !f.cancelled && !f.review_required)
            .and_then(|f| f.tracks.get(pid))
            .is_some_and(|tr| tr.sessions.iter().any(|s| s.run_id == run && s.in_flight()))
    }
    pub fn finish(
        &mut self,
        id: &str,
        pid: &str,
        run: &str,
        outcome: Outcome,
        finished: u64,
    ) -> anyhow::Result<bool> {
        let f = self
            .list
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or_else(|| err("task.missing"))?;
        let Some(tr) = f.tracks.get_mut(pid) else {
            return Ok(false);
        };
        let Some(s) = tr
            .sessions
            .iter_mut()
            .find(|s| s.run_id == run && s.in_flight())
        else {
            return Ok(false);
        };
        let outcome = if f.cancelled {
            match outcome {
                Outcome::Done { sites, cookies } if f.spec.action.is_device() => Outcome::Partial {
                    sites, cookies, code: "task.deviceAppliedAfterCancel".into(),
                },
                Outcome::Failed { .. } | Outcome::Partial { .. } if f.spec.action.is_device() => outcome,
                Outcome::Failed { .. } => outcome,
                _ => Outcome::Cancelled,
            }
        } else {
            outcome
        };
        if let Some(r) = f.history.iter_mut().find(|r| r.id == run) {
            r.finished_ms = Some(finished);
            r.phase = "finished".into();
            match &outcome {
                Outcome::Done { sites, cookies } => {
                    r.state = "done".into();
                    r.done = *sites;
                    tr.sites += *sites as u64;
                    tr.cookies = Some(*cookies);
                }
                Outcome::Partial {
                    sites,
                    cookies,
                    code,
                } => {
                    r.state = "partial".into();
                    r.done = *sites;
                    r.code = Some(code.clone());
                    tr.sites += *sites as u64;
                    tr.cookies = Some(*cookies);
                }
                Outcome::Failed { error } => {
                    r.state = "failed".into();
                    r.code = Some(error.clone());
                }
                Outcome::Cancelled => r.state = "cancelled".into(),
                Outcome::Interrupted => {
                    r.state = "interrupted".into();
                    f.paused = true;
                    f.review_required = true;
                }
                Outcome::Skipped { why } => {
                    r.state = "skipped".into();
                    r.code = Some(why.clone());
                }
            }
            tr.last_error = r.code.clone();
        }
        s.ended = Some(outcome);
        if f.spec.trigger.is_some() {
            tr.days_done=tr.sessions.iter().filter(|s|s.ended.is_some()).count() as u32;
            if tr.last_error.as_deref().is_some_and(trigger::authority_error) {f.paused=true;f.review_required=true;}
        }
        f.revision += 1;
        self.save()?;
        Ok(true)
    }
    pub fn work(&self, id: &str, pid: &str, run: &str) -> anyhow::Result<Start> {
        if !self.active(id, pid, run) {
            return Err(err("task.changed"));
        }
        let f = self.list.iter().find(|f| f.id == id).unwrap();
        let s = f.tracks[pid]
            .sessions
            .iter()
            .find(|s| s.run_id == run)
            .unwrap();
        Ok(Start {
            borrowed_generation:s.opened_generation.clone(),
            resource: f.targets.iter().find(|t|t.id==pid).unwrap().resource,
            action: f.spec.action,
            workflow: f.spec.workflow.clone(),
            profile_id: pid.into(),
            name: f.targets.iter().find(|t| t.id == pid).unwrap().name.clone(),
            plan: session_plan(&f.spec, id, run, &s.urls),
        })
    }
    pub fn begin(&mut self, id: &str, pid: &str, run: &str) -> anyhow::Result<bool> {
        if !self.active(id, pid, run) {
            return Ok(false);
        }
        let r = self
            .list
            .iter_mut()
            .find(|f| f.id == id)
            .and_then(|f| f.history.iter_mut().find(|r| r.id == run))
            .unwrap();
        if r.phase != "claimed" {
            return Ok(false);
        }
        r.phase = "launch".into();
        self.save()?;
        Ok(true)
    }
    pub fn phase(&mut self, id: &str, run: &str, phase: &str) -> anyhow::Result<()> {
        if let Some(r) = self.list.iter_mut().find(|f| f.id == id).and_then(|f| {
            f.history
                .iter_mut()
                .find(|r| r.id == run && r.state == "running")
        }) {
            r.phase = phase.into();
        }
        self.save()
    }
    pub fn workflow_progress(&mut self,id:&str,run:&str,done:usize) -> anyhow::Result<()> {
        let result=self.list.iter_mut().find(|f|f.id==id)
            .and_then(|f|f.history.iter_mut().find(|r|r.id==run && r.state=="running"))
            .ok_or_else(||err("task.changed"))?;
        result.done=done;
        result.total=done;
        self.save()
    }
    pub fn report(
        &mut self,
        id: &str,
        pid: &str,
        run: &str,
        last: &warm::Progress,
        cleanup_ok: bool,
    ) -> anyhow::Result<bool> {
        let outcome = if !cleanup_ok {
            Outcome::Failed {
                error: "task.cleanup".into(),
            }
        } else if last.stopped {
            Outcome::Cancelled
        } else if last.done == last.total && last.error.is_none() {
            Outcome::Done {
                sites: last.done,
                cookies: last.cookies_now,
            }
        } else if last.done > 0 {
            Outcome::Partial {
                sites: last.done,
                cookies: last.cookies_now,
                code: "task.execute".into(),
            }
        } else {
            Outcome::Failed {
                error: "task.execute".into(),
            }
        };
        self.finish(id, pid, run, outcome, ms(Utc::now()))
    }
    pub fn fail(&mut self, id: &str, pid: &str, run: &str, code: &str) -> anyhow::Result<bool> {
        self.finish(
            id,
            pid,
            run,
            Outcome::Failed { error: code.into() },
            ms(Utc::now()),
        )
    }
    pub fn stage_applied(&mut self, id: &str, pid: &str) -> anyhow::Result<()> {
        if let Some(tr) = self
            .list
            .iter_mut()
            .find(|f| f.id == id)
            .and_then(|f| f.tracks.get_mut(pid))
        {
            tr.stage_pending = None;
        }
        self.save()
    }
    /// Explicit recovery applies only to the selected terminal run identities.
    pub fn retry(&mut self, id: &str, runs: &[String], ack: bool, now: u64) -> anyhow::Result<()> {
        if !ack || runs.is_empty() || runs.len() > 100 {
            return Err(err("task.review"));
        }
        let f = self
            .list
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or_else(|| err("task.missing"))?;
        if f.in_flight() > 0 {
            return Err(err("task.running"));
        }
        if matches!(f.spec.trigger,Some(Trigger::OnOpen{..})){return Err(err("task.triggerRetry"));}
        let mut profiles = HashSet::new();
        for rid in runs {
            let run = f
                .history
                .iter()
                .find(|r| {
                    r.id == *rid
                        && matches!(
                            r.state.as_str(),
                            "failed" | "partial" | "interrupted" | "cancelled"
                        )
                })
                .ok_or_else(|| err("task.changed"))?;
            let tr = &f.tracks[&run.profile_id];
            if !tr
                .sessions
                .iter()
                .any(|s| s.run_id == *rid && s.ended.is_some())
                || !profiles.insert(run.profile_id.clone())
            {
                return Err(err("task.changed"));
            }
        }
        for pid in profiles {
            let tr = f.tracks.get_mut(&pid).unwrap();
            for s in &mut tr.sessions {
                if runs.contains(&s.run_id) {
                    s.run_id = run_id();
                    s.started_ms = None;
                    s.ended = None;
                    s.at_ms = now;
                }
            }
            tr.days_done = tr.days_done.min(f.spec.occurrences() - 1);
            tr.window_end_ms = now + 24 * 60 * 60 * 1000;
        }
        f.cancelled = false;
        f.review_required = false;
        f.paused = false;
        f.revision += 1;
        self.save()
    }
    pub fn acknowledge(&mut self, id: &str) -> anyhow::Result<()> {
        let f = self
            .list
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or_else(|| err("task.missing"))?;
        if f.in_flight() > 0 {
            return Err(err("task.running"));
        }
        f.review_required = false;
        f.revision += 1;
        self.save()
    }
    fn occupied(&self) -> HashSet<(Resource, String)> {
        self.list
            .iter()
            .flat_map(|f| f.tracks.iter().map(move |(pid,tr)|(pid,f.targets.iter().find(|t|&t.id==pid),tr)))
            .filter(|(_, _,tr)| tr.sessions.iter().any(Session::in_flight))
            .map(|(pid,target, _)| target.map(Target::owner_key).unwrap_or_else(||(Resource::Profile,pid.clone())))
            .collect()
    }
    pub fn due(&self, now: DateTime<Utc>, open: &HashSet<String>) -> Vec<Due> {
        if self.error.is_some() {
            return Vec::new();
        }
        let mut occupied = self.occupied();
        let mut room = 6usize.saturating_sub(occupied.len());
        let mut out = Vec::new();
        for f in self
            .list
            .iter()
            .filter(|f| !f.paused && !f.cancelled && !f.review_required)
        {
            let mut slots = (f.spec.at_once as usize).saturating_sub(f.in_flight());
            for t in f.targets.iter().filter(|t| !t.is_local()) {
                if slots == 0 || room == 0 {
                    break;
                }
                if f.tracks.get(&t.id).is_some_and(|tr| {
                    tr.sessions
                        .iter()
                        .any(|s| s.waiting() && s.at_ms <= ms(now))
                }) && !open.contains(&t.id)
                    && occupied.insert(t.owner_key())
                {
                    out.push(Due {
                        farm_id: f.id.clone(),
                        profile_id: t.id.clone(),
                        name: t.name.clone(),
                        origin: t.origin.clone(),
                    });
                    slots -= 1;
                    room -= 1;
                }
            }
        }
        out
    }
    fn take(f: &mut Farm, pid: &str, now: u64) -> Start {
        let tr = f.tracks.get_mut(pid).unwrap();
        let s = tr.sessions.iter_mut().find(|s| s.waiting()).unwrap();
        s.started_ms = Some(now);
        let borrowed_generation=s.opened_generation.clone();
        let plan = session_plan(&f.spec, &f.id, &s.run_id, &s.urls);
        f.history.push(Run {
            id: s.run_id.clone(),
            profile_id: pid.into(),
            planned_ms: s.at_ms,
            started_ms: now,
            finished_ms: None,
            state: "running".into(),
            phase: "claimed".into(),
            done: 0,
            total: if f.spec.action.is_device(){1}else if f.spec.action == Action::Workflow { 0 } else if f.spec.action == Action::Health {
                8
            } else {
                s.urls.len()
            },
            code: None,
        });
        f.trim_history();
        f.revision += 1;
        Start {
            borrowed_generation,
            resource: f.targets.iter().find(|t|t.id==pid).unwrap().resource,
            action: f.spec.action,
            workflow: f.spec.workflow.clone(),
            profile_id: pid.into(),
            name: f.targets.iter().find(|t| t.id == pid).unwrap().name.clone(),
            plan,
        }
    }
    pub fn claim(
        &mut self,
        id: &str,
        pid: &str,
        now: DateTime<Utc>,
        open: &HashSet<String>,
    ) -> anyhow::Result<Start> {
        if !self
            .due(now, open)
            .iter()
            .any(|d| d.farm_id == id && d.profile_id == pid)
        {
            return Err(err("task.changed"));
        }
        let start = Self::take(
            self.list.iter_mut().find(|f| f.id == id).unwrap(),
            pid,
            ms(now),
        );
        self.save()?;
        Ok(start)
    }
    pub fn step(
        &mut self,
        now: DateTime<Utc>,
        open: &HashSet<String>,
        rng: &mut impl Rng,
    ) -> Vec<Start> {
        if self.invalid_file {
            return Vec::new();
        }
        let mut occupied = self.occupied();
        let mut capacity = 6usize.saturating_sub(occupied.len());
        let now_ms = ms(now);
        let mut starts = Vec::new();
        for f in self
            .list
            .iter_mut()
            .filter(|f| !f.paused && !f.cancelled && !f.review_required)
        {
            let mut room = (f.spec.at_once as usize).saturating_sub(f.in_flight());
            let mut ready = Vec::new();
            if f.spec.trigger.is_some(){continue;}
            for t in &f.targets {
                let tr = f.tracks.entry(t.id.clone()).or_default();
                if tr.days_done >= f.spec.days {
                    continue;
                }
                if let Some(s) = tr.sessions.iter_mut().find(|s| s.in_flight()) {
                    if now_ms.saturating_sub(s.started_ms.unwrap()) > STALE_MS {
                        s.ended = Some(Outcome::Interrupted);
                        f.paused = true;
                        f.review_required = true;
                        if let Some(r) = f.history.iter_mut().find(|r| r.id == s.run_id) {
                            r.state = "interrupted".into();
                            r.phase = "review".into();
                            r.finished_ms = Some(now_ms);
                            r.code = Some("task.interrupted".into());
                        }
                    }
                    continue;
                }
                if f.spec.once_at_ms.is_some() {
                    if tr.sessions.is_empty() {
                        tr.day = Some("once".into());
                        tr.window_end_ms = u64::MAX;
                        tr.sessions.push(Session {
                            opened_generation:None,
                            run_id: run_id(),
                            at_ms: f.spec.once_at_ms.unwrap(),
                            urls: f.spec.urls.clone(),
                            started_ms: None,
                            ended: None,
                        });
                    }
                    if tr.sessions.iter().all(|s| s.ended.is_some()) {
                        tr.days_done = f.spec.days;
                        continue;
                    }
                } else {
                    if tr.day.is_some()
                        && (tr.sessions.iter().all(|s| s.ended.is_some())
                            || now_ms >= tr.window_end_ms)
                    {
                        for s in tr.sessions.iter_mut().filter(|s| s.waiting()) {
                            s.ended = Some(Outcome::Skipped {
                                why: "task.window".into(),
                            });
                        }
                        if tr
                            .sessions
                            .iter()
                            .any(|s| matches!(s.ended, Some(Outcome::Done { .. })) || f.spec.action.is_device() && matches!(&s.ended,Some(Outcome::Skipped{why}) if why=="task.deviceAlready"))
                        {
                            tr.days_done += 1;
                        }
                        tr.day = None;
                        if tr.days_done >= f.spec.days {
                            if f.spec.set_stage {
                                tr.stage_pending = Some("ready".into());
                            }
                            continue;
                        }
                    }
                    if tr.day.is_none() {
                        let zone = Zone::of(t.timezone.as_deref());
                        let after = tr
                            .last_day
                            .as_deref()
                            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
                        let (day, end, sessions) = plan_day(&f.spec, &zone, after, now, rng);
                        tr.day = Some(day.to_string());
                        tr.last_day = tr.day.clone();
                        tr.window_end_ms = end;
                        tr.sessions = sessions;
                    }
                }
                if tr.sessions.iter().any(|s| s.waiting() && s.at_ms <= now_ms)
                    && (t.resource==Resource::Device || !open.contains(&t.id))
                    && !occupied.contains(&t.owner_key())
                    && t.is_local()
                    && room > 0
                    && capacity > 0
                {
                    ready.push(t.id.clone());
                    occupied.insert(t.owner_key());
                    room -= 1;
                    capacity -= 1;
                }
            }
            if !f.review_required {
                for pid in ready {
                    starts.push(Self::take(f, &pid, now_ms));
                }
            }
        }
        starts.extend(self.step_triggers(now_ms,open,&mut occupied,&mut capacity));
        if self.save().is_err() {
            return Vec::new();
        }
        starts
    }
}
impl Farm {
    pub fn finished(&self) -> bool {
        self.cancelled
            || self.targets.iter().all(|t| {
                self.tracks
                    .get(&t.id)
                    .is_some_and(|tr| tr.days_done >= self.spec.occurrences())
            })
    }
}
fn session_plan(spec: &Spec, farm_id: &str, run: &str, urls: &[String]) -> warm::Plan {
    warm::Plan {
        urls: urls.to_vec(),
        dwell_seconds: spec.dwell_seconds,
        follow_link: spec.follow_link,
        close_after: spec.close_after,
        farm_id: Some(farm_id.into()),
        run_id: Some(run.into()),
    }
}

/// A profile's clock: a named zone, or this machine's.
pub enum Zone {
    Named(chrono_tz::Tz),
    Host,
}

impl Zone {
    pub fn of(name: Option<&str>) -> Self {
        match name.and_then(|n| n.trim().parse::<chrono_tz::Tz>().ok()) {
            Some(tz) => Zone::Named(tz),
            None => Zone::Host,
        }
    }

    fn today(&self, now: DateTime<Utc>) -> NaiveDate {
        match self {
            Zone::Named(tz) => now.with_timezone(tz).date_naive(),
            Zone::Host => now.with_timezone(&chrono::Local).date_naive(),
        }
    }

    /// The instant `hour` o'clock on `date` happens here. 24 is the next
    /// midnight; an hour a DST change skips is the one after it.
    fn at(&self, date: NaiveDate, hour: u32) -> DateTime<Utc> {
        let (date, hour) = if hour >= 24 {
            (date.succ_opt().unwrap_or(date), 0)
        } else {
            (date, hour)
        };
        let naive = date.and_hms_opt(hour, 0, 0).expect("hour is under 24");
        let pick = |n: chrono::NaiveDateTime| -> Option<DateTime<Utc>> {
            match self {
                Zone::Named(tz) => tz
                    .from_local_datetime(&n)
                    .earliest()
                    .map(|d| d.with_timezone(&Utc)),
                Zone::Host => chrono::Local
                    .from_local_datetime(&n)
                    .earliest()
                    .map(|d| d.with_timezone(&Utc)),
            }
        };
        pick(naive)
            .or_else(|| pick(naive + Duration::hours(1)))
            .unwrap_or_else(|| Utc.from_utc_datetime(&naive))
    }
}

/// The next day to farm, after `after` and not before today, whose hours have
/// enough left in them; its end, and its sessions.
pub fn plan_day(
    spec: &Spec,
    zone: &Zone,
    after: Option<NaiveDate>,
    now: DateTime<Utc>,
    rng: &mut impl Rng,
) -> (NaiveDate, u64, Vec<Session>) {
    let mut date = zone.today(now);
    if let Some(last) = after {
        if date <= last {
            date = last.succ_opt().unwrap_or(last);
        }
    }
    let (begin, end) = loop {
        let start = zone.at(date, spec.hours.0);
        let end = zone.at(date, spec.hours.1);
        let begin = start.max(now + Duration::minutes(1));
        if (end - begin).num_milliseconds() >= MIN_WINDOW_MS {
            break (begin, end);
        }
        date = date.succ_opt().unwrap_or(date);
    };

    let (lo, hi) = spec.sites_per_day;
    let k = (rng.gen_range(lo..=hi) as usize).clamp(1, spec.urls.len().max(1));
    let mut urls = spec.urls.clone();
    urls.shuffle(rng);
    urls.truncate(k);

    // One sitting for a handful of sites; for more, two or three spread over
    // the hours, the way a person comes back to the browser.
    let n = if k <= 3 {
        1
    } else {
        rng.gen_range(1..=(k / 2).min(3))
    };
    let span = (end - begin).num_milliseconds().max(1) as u64;
    let slot = span / n as u64;
    let mut sessions = Vec::with_capacity(n);
    let mut rest = urls.as_slice();
    for i in 0..n {
        let take = rest.len() / (n - i);
        let (mine, after) = rest.split_at(take);
        rest = after;
        // Early in each slot rather than anywhere in it, so a long session
        // still ends before the next one is due.
        let at = ms(begin) + slot * i as u64 + rng.gen_range(0..=slot * 6 / 10);
        sessions.push(Session {
            opened_generation:None,
            run_id: run_id(),
            at_ms: at,
            urls: mine.to_vec(),
            started_ms: None,
            ended: None,
        });
    }
    (date, ms(end), sessions)
}

fn ms(t: DateTime<Utc>) -> u64 {
    t.timestamp_millis().max(0) as u64
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod task_tests;
#[cfg(test)]
mod trigger_tests;
