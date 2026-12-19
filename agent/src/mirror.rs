// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors
//! One local synchronizer. Bounded queues, explicit CDP consent, observed results.
//! No fixed leader: trusted input in the selected page drives the other windows.
//! Per-window text is an explicit, paused operation and never submits a form.
use anyhow::{ensure, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, Mutex};
use tokio_tungstenite::tungstenite::Message;

mod actions;
pub use actions::profile_ids;
#[cfg(test)]
use actions::{layout_plan, Bounds};
#[cfg(test)]
mod tests;

const QUEUE: usize = 128;
pub const MAX_MEMBERS: usize = 16;
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(tag = "t")]
enum PageEvent {
    #[serde(rename = "click")]
    Click {
        x: f64,
        y: f64,
        button: u8,
        sel: String,
    },
    #[serde(rename = "key")]
    Key {
        key: String,
        code: String,
        mods: u8,
        text: String,
    },
    #[serde(rename = "wheel")]
    Wheel { x: f64, y: f64, dx: f64, dy: f64 },
}
impl PageEvent {
    fn valid(&self) -> bool {
        match self {
            Self::Click { x, y, button, sel } => {
                x.is_finite()
                    && y.is_finite()
                    && x.abs() < 100000.
                    && y.abs() < 100000.
                    && *button <= 2
                    && sel.len() <= 1024
            }
            Self::Key {
                key,
                code,
                mods,
                text,
            } => key.len() <= 80 && code.len() <= 80 && *mods <= 15 && text.len() <= 16,
            Self::Wheel { x, y, dx, dy } => [x, y, dx, dy]
                .iter()
                .all(|n| n.is_finite() && n.abs() < 100000.),
        }
    }
}
struct Outgoing {
    session: Option<String>,
    method: &'static str,
    params: Value,
    reply: oneshot::Sender<Result<Value, String>>,
}
struct Queued {
    event: PageEvent,
    session: String,
    epoch: u64,
    document: String,
}
#[derive(Clone, serde::Serialize)]
pub struct PageStatus {
    pub id: String,
    pub title: String,
    #[serde(skip)]
    session: String,
}
struct Member {
    profile_id: String,
    name: String,
    generation: u64,
    connected: bool,
    tx: mpsc::Sender<Outgoing>,
    queue: mpsc::Sender<Queued>,
    pages: Vec<PageStatus>,
    target: String,
    muted_until: Instant,
    last_click: Instant,
    url: String,
    document: String,
    delivered: u64,
    failed: u64,
    error: Option<&'static str>,
    inflight: bool,
    tasks: Vec<tokio::task::AbortHandle>,
}
impl Drop for Member {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}
impl Member {
    fn session(&self) -> Option<&str> {
        self.pages
            .iter()
            .find(|p| p.id == self.target)
            .map(|p| p.session.as_str())
    }
    fn ready(&self) -> bool {
        self.connected && self.session().is_some() && self.error != Some("mir.queueFull")
    }
}
struct Receipt {
    id: String,
    digest: String,
    result: Value,
    at: Instant,
}
pub struct Hub {
    instance: String,
    members: Mutex<HashMap<String, Member>>,
    control: Mutex<()>,
    receipts: Mutex<VecDeque<Receipt>>,
    pub typing: AtomicBool,
    paused: AtomicBool,
    revision: AtomicU64,
    epoch: AtomicU64,
    generation: AtomicU64,
    pub mirrored: AtomicU64,
}
#[derive(serde::Serialize)]
pub struct Status {
    pub instance: String,
    pub active: bool,
    pub typing: bool,
    pub paused: bool,
    pub revision: u64,
    pub members: Vec<MemberStatus>,
    pub mirrored: u64,
}
#[derive(serde::Serialize)]
pub struct MemberStatus {
    pub profile_id: String,
    pub name: String,
    pub connected: bool,
    pub state: &'static str,
    pub pages: usize,
    pub targets: Vec<PageStatus>,
    pub target: String,
    pub pending: usize,
    pub delivered: u64,
    pub failed: u64,
    pub error: Option<&'static str>,
}
fn request_revision(params: &Value) -> Result<u64> {
    params["revision"]
        .as_u64()
        .ok_or_else(|| anyhow::anyhow!("mir.changed"))
}
fn valid_endpoint(value: &str) -> bool {
    reqwest::Url::parse(value).ok().is_some_and(|u| {
        u.scheme() == "ws"
            && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
            && u.port().is_some()
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
            && u.path().starts_with("/devtools/browser/")
    })
}
impl Hub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            instance: uuid::Uuid::now_v7().to_string(),
            members: Mutex::new(HashMap::new()),
            control: Mutex::new(()),
            receipts: Mutex::new(VecDeque::new()),
            typing: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            revision: AtomicU64::new(1),
            epoch: AtomicU64::new(1),
            generation: AtomicU64::new(1),
            mirrored: AtomicU64::new(0),
        })
    }
    fn changed(&self) {
        self.revision.fetch_add(1, Ordering::SeqCst);
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }
    pub async fn status(&self) -> Status {
        let members = self.members.lock().await;
        let mut rows: Vec<_> = members
            .values()
            .map(|m| MemberStatus {
                profile_id: m.profile_id.clone(),
                name: m.name.clone(),
                connected: m.connected,
                state: if !m.connected {
                    "disconnected"
                } else if m.error.is_some() {
                    "attention"
                } else if m.session().is_none() {
                    "waiting"
                } else {
                    "ready"
                },
                pages: m.pages.len(),
                targets: m.pages.clone(),
                target: m.target.clone(),
                pending: QUEUE - m.queue.capacity() + usize::from(m.inflight),
                delivered: m.delivered,
                failed: m.failed,
                error: m.error,
            })
            .collect();
        rows.sort_by(|a, b| a.profile_id.cmp(&b.profile_id));
        Status {
            instance: self.instance.clone(),
            active: !rows.is_empty(),
            typing: self.typing.load(Ordering::SeqCst),
            paused: self.paused.load(Ordering::SeqCst),
            revision: self.revision.load(Ordering::SeqCst),
            members: rows,
            mirrored: self.mirrored.load(Ordering::SeqCst),
        }
    }
    pub async fn join(self: &Arc<Self>, id: &str, name: &str, endpoint: &str) -> Result<()> {
        let _control = self.control.lock().await;
        ensure!(valid_endpoint(endpoint), "mir.endpoint");
        {
            let members = self.members.lock().await;
            if members.get(id).is_some_and(|m| m.connected) {
                return Ok(());
            }
            ensure!(
                members.contains_key(id) || members.len() < MAX_MEMBERS,
                "mir.count"
            );
        }
        let (socket, _) = tokio::time::timeout(
            Duration::from_secs(4),
            tokio_tungstenite::connect_async(endpoint),
        )
        .await
        .map_err(|_| anyhow::anyhow!("mir.connection"))?
        .map_err(|_| anyhow::anyhow!("mir.connection"))?;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel(64);
        let (queue, queue_rx) = mpsc::channel(QUEUE);
        let (events, event_rx) = mpsc::channel(128);
        let member = Member {
            profile_id: id.into(),
            name: name.chars().take(120).collect(),
            generation,
            connected: true,
            tx,
            queue,
            pages: Vec::new(),
            target: String::new(),
            muted_until: Instant::now(),
            last_click: Instant::now(),
            url: String::new(),
            document: String::new(),
            delivered: 0,
            failed: 0,
            error: None,
            inflight: false,
            tasks: Vec::new(),
        };
        self.members.lock().await.insert(id.into(), member);
        self.changed();
        let mut tasks = Vec::new();
        let hub = self.clone();
        let pid = id.to_owned();
        tasks.push(
            tokio::spawn(async move { hub.pump(pid, generation, socket, rx, events).await })
                .abort_handle(),
        );
        let hub = self.clone();
        let pid = id.to_owned();
        tasks.push(
            tokio::spawn(async move { hub.events(pid, generation, event_rx).await }).abort_handle(),
        );
        let hub = self.clone();
        let pid = id.to_owned();
        tasks.push(
            tokio::spawn(async move { hub.worker(pid, generation, queue_rx).await }).abort_handle(),
        );
        if let Some(m) = self.members.lock().await.get_mut(id) {
            m.tasks = tasks;
        }
        if self
            .call(
                id,
                None,
                "Target.setAutoAttach",
                json!({"autoAttach":true,"waitForDebuggerOnStart":false,"flatten":true}),
            )
            .await
            .is_err()
        {
            self.lost(id, generation, "mir.connection").await;
            anyhow::bail!("mir.connection");
        }
        Ok(())
    }
    pub async fn stop(&self) {
        self.paused.store(true, Ordering::SeqCst);
        self.changed();
        let _control = self.control.lock().await;
        self.members.lock().await.clear();
        self.receipts.lock().await.clear();
        self.typing.store(false, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.mirrored.store(0, Ordering::SeqCst);
    }
    pub async fn leave(&self, id: &str) {
        let generation = self.members.lock().await.get(id).map(|m| m.generation);
        if let Some(g) = generation {
            self.lost(id, g, "mir.closed").await;
        }
    }
    async fn lost(&self, id: &str, generation: u64, code: &'static str) {
        if let Some(m) = self
            .members
            .lock()
            .await
            .get_mut(id)
            .filter(|m| m.generation == generation)
        {
            m.connected = false;
            m.error = Some(code);
            m.pages.clear();
            m.target.clear();
            m.inflight = false;
            for task in m.tasks.drain(..) {
                task.abort();
            }
            self.changed();
        }
    }
    pub async fn configure(&self, params: &Value) -> Result<Value> {
        let action = params["action"].as_str().unwrap_or("");
        if action == "cancel" {
            self.epoch.fetch_add(1, Ordering::SeqCst);
            return Ok(json!({"cancelled":true}));
        }
        let _control = self.control.lock().await;
        ensure!(
            request_revision(params)? == self.revision.load(Ordering::SeqCst),
            "mir.changed"
        );
        match action {
            "pause" => {
                self.paused.store(
                    params["on"]
                        .as_bool()
                        .ok_or_else(|| anyhow::anyhow!("mir.invalid"))?,
                    Ordering::SeqCst,
                );
                self.changed();
                if !self.paused.load(Ordering::SeqCst) {
                    for m in self.members.lock().await.values_mut() {
                        if m.connected && !m.pages.is_empty() {
                            m.error = None;
                        }
                    }
                }
            }
            "typing" => {
                self.typing.store(
                    params["on"]
                        .as_bool()
                        .ok_or_else(|| anyhow::anyhow!("mir.invalid"))?,
                    Ordering::SeqCst,
                );
                self.changed();
            }
            "remove" => {
                let id = params["profile_id"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("mir.invalid"))?;
                ensure!(
                    self.members.lock().await.remove(id).is_some(),
                    "mir.changed"
                );
                self.changed();
            }
            "target" => {
                let id = params["profile_id"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("mir.invalid"))?;
                let target = params["target"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("mir.invalid"))?;
                let mut members = self.members.lock().await;
                let m = members
                    .get_mut(id)
                    .ok_or_else(|| anyhow::anyhow!("mir.changed"))?;
                ensure!(
                    m.connected && m.pages.iter().any(|p| p.id == target),
                    "mir.changed"
                );
                m.target = target.into();
                m.error = None;
                self.changed();
            }
            _ => anyhow::bail!("mir.invalid"),
        }
        Ok(serde_json::to_value(self.status().await)?)
    }
    async fn call(
        &self,
        id: &str,
        session: Option<&str>,
        method: &'static str,
        params: Value,
    ) -> Result<Value> {
        let tx = self
            .members
            .lock()
            .await
            .get(id)
            .filter(|m| m.connected)
            .map(|m| m.tx.clone())
            .ok_or_else(|| anyhow::anyhow!("mir.connection"))?;
        let (reply, answer) = oneshot::channel();
        let operation = async {
            tx.send(Outgoing {
                session: session.map(str::to_owned),
                method,
                params,
                reply,
            })
            .await
            .map_err(|_| anyhow::anyhow!("mir.connection"))?;
            answer
                .await
                .map_err(|_| anyhow::anyhow!("mir.connection"))?
                .map_err(|_| anyhow::anyhow!("mir.actionFailed"))
        };
        tokio::time::timeout(Duration::from_secs(3), operation)
            .await
            .map_err(|_| anyhow::anyhow!("mir.timeout"))?
    }
    async fn pump(
        self: Arc<Self>,
        id: String,
        generation: u64,
        socket: tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        mut rx: mpsc::Receiver<Outgoing>,
        events: mpsc::Sender<(Option<String>, String, Value)>,
    ) {
        let (mut sink, mut stream) = socket.split();
        let mut serial = 0u64;
        let mut pending: HashMap<u64, oneshot::Sender<Result<Value, String>>> = HashMap::new();
        loop {
            tokio::select! {
                out=rx.recv()=>{
                    let Some(out)=out else{break;};serial+=1;pending.retain(|_,r|!r.is_closed());
                    if pending.len()>=64{let _=out.reply.send(Err("mir.busy".into()));continue;}
                    let mut msg=json!({"id":serial,"method":out.method,"params":out.params});
                    if let Some(session)=out.session{msg["sessionId"]=json!(session);}
                    pending.insert(serial,out.reply);
                    if sink.send(Message::Text(msg.to_string())).await.is_err(){break;}
                }
                frame=stream.next()=>{
                    let text=match frame{Some(Ok(Message::Text(text)))=>text,Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue,_=>break};
                    if text.len()>1024*1024{break;}
                    let Ok(value)=serde_json::from_str::<Value>(&text) else{continue;};
                    if let Some(reply)=value["id"].as_u64().and_then(|n|pending.remove(&n)){
                        let answer=if value.get("error").is_some(){Err("mir.actionFailed".into())}else{Ok(value["result"].clone())};
                        let _=reply.send(answer);continue;
                    }
                    let Some(method)=value["method"].as_str() else{continue;};
                    if events.try_send((value["sessionId"].as_str().map(str::to_owned),method.into(),value["params"].clone())).is_err(){break;}
                }
            }
        }
        self.lost(&id, generation, "mir.connection").await;
    }
    async fn events(
        self: Arc<Self>,
        id: String,
        generation: u64,
        mut rx: mpsc::Receiver<(Option<String>, String, Value)>,
    ) {
        while let Some((session, method, params)) = rx.recv().await {
            if !self
                .members
                .lock()
                .await
                .get(&id)
                .is_some_and(|m| m.generation == generation && m.connected)
            {
                return;
            }
            match method.as_str() {
                "Target.attachedToTarget" => {
                    if params.pointer("/targetInfo/type").and_then(Value::as_str) != Some("page") {
                        continue;
                    }
                    let Some(sid) = params["sessionId"].as_str() else {
                        continue;
                    };
                    let Some(target) = params
                        .pointer("/targetInfo/targetId")
                        .and_then(Value::as_str)
                    else {
                        continue;
                    };
                    if self.arm(&id, sid).await.is_ok() {
                        let mut members = self.members.lock().await;
                        if let Some(m) = members.get_mut(&id).filter(|m| m.generation == generation)
                        {
                            if !m.pages.iter().any(|p| p.id == target) {
                                m.pages.push(PageStatus {
                                    id: target.into(),
                                    session: sid.into(),
                                    title: params
                                        .pointer("/targetInfo/title")
                                        .and_then(Value::as_str)
                                        .unwrap_or("Page")
                                        .chars()
                                        .take(100)
                                        .collect(),
                                });
                                if m.target.is_empty() {
                                    m.target = target.into();
                                }
                                self.changed();
                            }
                        }
                    } else if let Some(m) = self.members.lock().await.get_mut(&id) {
                        m.error = Some("mir.pageSetup");
                        m.failed += 1;
                    }
                }
                "Target.detachedFromTarget" => {
                    if let Some(m) = self.members.lock().await.get_mut(&id) {
                        m.pages
                            .retain(|p| Some(p.session.as_str()) != params["sessionId"].as_str());
                        if !m.pages.iter().any(|p| p.id == m.target) {
                            m.target = m.pages.first().map(|p| p.id.clone()).unwrap_or_default();
                        }
                        self.changed();
                    }
                }
                "Runtime.bindingCalled" => {
                    if params["name"].as_str() != Some(BINDING) {
                        continue;
                    }
                    let Some(payload) = params["payload"].as_str().filter(|s| s.len() <= 8192)
                    else {
                        continue;
                    };
                    if let Ok(ev) = serde_json::from_str::<PageEvent>(payload) {
                        if ev.valid() {
                            self.fan_out(&id, session.as_deref(), ev).await;
                        }
                    }
                }
                "Page.frameNavigated" => {
                    if params.pointer("/frame/parentId").is_some() {
                        continue;
                    }
                    if let Some(url) = params.pointer("/frame/url").and_then(Value::as_str) {
                        if let Some(m) = self
                            .members
                            .lock()
                            .await
                            .get_mut(&id)
                            .filter(|m| m.session() == session.as_deref())
                        {
                            let loader = params
                                .pointer("/frame/loaderId")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            if !loader.is_empty() && loader != m.document {
                                m.document = loader.into();
                                self.revision.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        self.on_navigated(&id, session.as_deref(), url).await;
                    }
                }
                _ => {}
            }
        }
    }
    async fn arm(&self, id: &str, sid: &str) -> Result<()> {
        self.call(id, Some(sid), "Page.enable", json!({})).await?;
        self.call(id, Some(sid), "Runtime.enable", json!({}))
            .await?;
        self.call(
            id,
            Some(sid),
            "Runtime.addBinding",
            json!({"name":BINDING,"executionContextName":WORLD}),
        )
        .await?;
        self.call(
            id,
            Some(sid),
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source":LISTENER,"worldName":WORLD,"runImmediately":true}),
        )
        .await?;
        Ok(())
    }
    async fn fan_out(&self, from: &str, session: Option<&str>, ev: PageEvent) {
        if self.paused.load(Ordering::SeqCst)
            || (matches!(ev, PageEvent::Key { .. }) && !self.typing.load(Ordering::SeqCst))
        {
            return;
        }
        let mut members = self.members.lock().await;
        let Some(src) = members
            .get(from)
            .filter(|m| m.ready() && m.session() == session && Instant::now() >= m.muted_until)
        else {
            return;
        };
        let _ = src;
        if let PageEvent::Click { .. } = ev {
            if let Some(m) = members.get_mut(from) {
                m.last_click = Instant::now();
            }
        }
        for (id, m) in members
            .iter_mut()
            .filter(|(id, m)| id.as_str() != from && m.ready())
        {
            let _ = id;
            let Some(sid) = m.session().map(str::to_owned) else {
                continue;
            };
            m.muted_until = Instant::now() + Duration::from_millis(1200);
            if let PageEvent::Click { .. } = ev {
                m.last_click = Instant::now();
            }
            if m.queue
                .try_send(Queued {
                    event: ev.clone(),
                    session: sid,
                    epoch: self.epoch.load(Ordering::SeqCst),
                    document: m.document.clone(),
                })
                .is_err()
            {
                m.failed += 1;
                m.error = Some("mir.queueFull");
            }
        }
    }
    async fn worker(self: Arc<Self>, id: String, generation: u64, mut rx: mpsc::Receiver<Queued>) {
        while let Some(item) = rx.recv().await {
            // Preserve per-window cadence without storing duplicate unused fields.
            tokio::time::sleep(Duration::from_millis(
                if matches!(item.event, PageEvent::Key { .. }) {
                    35
                } else {
                    80
                },
            ))
            .await;
            if item.epoch != self.epoch.load(Ordering::SeqCst)
                || self.paused.load(Ordering::SeqCst)
                || (matches!(item.event, PageEvent::Key { .. })
                    && !self.typing.load(Ordering::SeqCst))
            {
                continue;
            }
            {
                let mut members = self.members.lock().await;
                let Some(m) = members.get_mut(&id).filter(|m| {
                    m.generation == generation
                        && m.ready()
                        && m.session() == Some(item.session.as_str())
                        && m.document == item.document
                }) else {
                    continue;
                };
                m.inflight = true;
                m.muted_until = Instant::now() + Duration::from_millis(600);
            }
            let result = self
                .replay(&id, &item.session, &item.event, (0., 0., 1.))
                .await;
            if let Some(m) = self
                .members
                .lock()
                .await
                .get_mut(&id)
                .filter(|m| m.generation == generation)
            {
                m.inflight = false;
                if result.is_ok() {
                    m.delivered += 1;
                    self.mirrored.fetch_add(1, Ordering::SeqCst);
                } else {
                    m.failed += 1;
                    m.error = Some("mir.actionFailed");
                }
            }
        }
    }
    async fn on_navigated(&self, from: &str, session: Option<&str>, url: &str) {
        if url.len() > 4096
            || !reqwest::Url::parse(url).ok().is_some_and(|u| {
                matches!(u.scheme(), "http" | "https")
                    && u.username().is_empty()
                    && u.password().is_none()
            })
        {
            return;
        }
        let targets = {
            let mut members = self.members.lock().await;
            let Some(src) = members
                .get_mut(from)
                .filter(|m| m.ready() && m.session() == session)
            else {
                return;
            };
            let same = src.url == url;
            src.url = url.into();
            if same
                || self.paused.load(Ordering::SeqCst)
                || Instant::now() < src.muted_until
                || src.last_click.elapsed() < Duration::from_secs(4)
            {
                return;
            }
            members
                .iter_mut()
                .filter(|(id, m)| id.as_str() != from && m.ready() && m.url != url)
                .filter_map(|(id, m)| {
                    let sid = m.session()?.to_owned();
                    m.muted_until = Instant::now() + Duration::from_millis(1500);
                    m.url = url.into();
                    Some((id.clone(), sid))
                })
                .collect::<Vec<_>>()
        };
        let epoch = self.epoch.load(Ordering::SeqCst);
        for (id, sid) in targets {
            if epoch != self.epoch.load(Ordering::SeqCst) || self.paused.load(Ordering::SeqCst) {
                break;
            }
            let result = self
                .call(&id, Some(&sid), "Page.navigate", json!({"url":url}))
                .await;
            if let Some(m) = self.members.lock().await.get_mut(&id) {
                if result.is_ok() {
                    m.delivered += 1;
                    self.mirrored.fetch_add(1, Ordering::SeqCst);
                } else {
                    m.failed += 1;
                    m.error = Some("mir.actionFailed");
                }
            }
        }
    }
    async fn replay(
        &self,
        member: &str,
        sid: &str,
        ev: &PageEvent,
        offset: (f64, f64, f64),
    ) -> anyhow::Result<()> {
        match ev {
            PageEvent::Click { x, y, button, sel } => {
                // The element, in this window's own layout, or the same
                // coordinates when it cannot be found.
                let (cx, cy) = if sel.is_empty() {
                    (*x, *y)
                } else {
                    self.locate(member, sid, sel)
                        .await
                        .ok_or_else(|| anyhow::anyhow!("mir.fieldMissing"))?
                };
                let (px, py) = (cx + offset.0, cy + offset.1);
                let btn = match button {
                    1 => "middle",
                    2 => "right",
                    _ => "left",
                };
                self.call(
                    member,
                    Some(sid),
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": "mouseMoved", "x": px, "y": py, "button": "none"
                    }),
                )
                .await?;
                self.call(
                    member,
                    Some(sid),
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": "mousePressed", "x": px, "y": py, "button": btn, "clickCount": 1
                    }),
                )
                .await?;
                tokio::time::sleep(Duration::from_millis(jitter(40, 110))).await;
                self.call(
                    member,
                    Some(sid),
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": "mouseReleased", "x": px, "y": py, "button": btn, "clickCount": 1
                    }),
                )
                .await?;
            }
            PageEvent::Key {
                key,
                code,
                mods,
                text,
            } => {
                let vk = virtual_key(key);
                let mut down = json!({ "type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key, "code": code, "modifiers": mods, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk });
                if !text.is_empty() {
                    down["text"] = json!(text);
                    down["unmodifiedText"] = json!(text);
                }
                self.call(member, Some(sid), "Input.dispatchKeyEvent", down)
                    .await?;
                self.call(member, Some(sid), "Input.dispatchKeyEvent", json!({
                    "type": "keyUp", "key": key, "code": code, "modifiers": mods, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk
                })).await?;
            }
            PageEvent::Wheel { x, y, dx, dy } => {
                self.call(
                    member,
                    Some(sid),
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": "mouseWheel", "x": x + offset.0, "y": y + offset.1,
                        "deltaX": dx * offset.2, "deltaY": dy * offset.2
                    }),
                )
                .await?;
            }
        }
        Ok(())
    }

    /// The centre of the element a selector names, in this page's own layout.
    async fn locate(&self, member: &str, sid: &str, sel: &str) -> Option<(f64, f64)> {
        if sel.is_empty() {
            return None;
        }
        let doc = self
            .call(member, Some(sid), "DOM.getDocument", json!({ "depth": 0 }))
            .await
            .ok()?;
        let root = doc.pointer("/root/nodeId")?.as_u64()?;
        let node = self
            .call(
                member,
                Some(sid),
                "DOM.querySelector",
                json!({ "nodeId": root, "selector": sel }),
            )
            .await
            .ok()?;
        let node_id = node.get("nodeId")?.as_u64()?;
        if node_id == 0 {
            return None;
        }
        let box_model = self
            .call(
                member,
                Some(sid),
                "DOM.getBoxModel",
                json!({ "nodeId": node_id }),
            )
            .await
            .ok()?;
        let quad = box_model.pointer("/model/content")?.as_array()?;
        let xs: Vec<f64> = quad.iter().step_by(2).filter_map(|v| v.as_f64()).collect();
        let ys: Vec<f64> = quad
            .iter()
            .skip(1)
            .step_by(2)
            .filter_map(|v| v.as_f64())
            .collect();
        if xs.len() < 4 || ys.len() < 4 {
            return None;
        }
        Some((xs.iter().sum::<f64>() / 4.0, ys.iter().sum::<f64>() / 4.0))
    }
}

/// A delay in `lo..=hi` ms. A function rather than an inline `thread_rng()` so
/// no RNG handle is alive across an await — the handle is not `Send`.
fn jitter(lo: u64, hi: u64) -> u64 {
    use rand::Rng;
    rand::thread_rng().gen_range(lo..=hi)
}

const BINDING: &str = "__furyMirror";
const WORLD: &str = "fury-mirror";

/// Installed in an isolated world in every page of every member. Reports
/// clicks, keys and wheel ticks through the binding; nothing it does is visible
/// to the page's own scripts, and it adds no globals to the main world.
///
/// The selector path is built from ids and tag positions only — class names
/// change between sessions on the sites this is used on, ids and structure
/// less so.
const LISTENER: &str = r#"
(() => {
  if (window.__furyArmed) return; window.__furyArmed = true;
  const send = (o) => { try { window.__furyMirror(JSON.stringify(o)); } catch (e) {} };
  const path = (el) => {
    const parts = [];
    while (el && el.nodeType === 1 && parts.length < 8) {
      if (el.id && /^[A-Za-z][\w-]*$/.test(el.id)) { parts.unshift('#' + el.id); break; }
      let i = 1, s = el;
      while ((s = s.previousElementSibling)) if (s.tagName === el.tagName) i++;
      parts.unshift(el.tagName.toLowerCase() + ':nth-of-type(' + i + ')');
      el = el.parentElement;
    }
    return parts.join('>');
  };
  const mods = (e) => (e.altKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.metaKey ? 4 : 0) | (e.shiftKey ? 8 : 0);
  addEventListener('click', (e) => {
    if (!e.isTrusted) return;
    send({ t: 'click', x: e.clientX, y: e.clientY, button: e.button, sel: path(e.target) });
  }, true);
  addEventListener('keydown', (e) => {
    if (!e.isTrusted) return;
    const text = e.key.length === 1 && !e.ctrlKey && !e.metaKey ? e.key : '';
    send({ t: 'key', key: e.key, code: e.code, mods: mods(e), text });
  }, true);
  let wheelAt = 0, acc = { dx: 0, dy: 0, x: 0, y: 0 };
  addEventListener('wheel', (e) => {
    if (!e.isTrusted) return;
    acc.dx += e.deltaX; acc.dy += e.deltaY; acc.x = e.clientX; acc.y = e.clientY;
    const now = Date.now();
    if (now - wheelAt > 120) {
      wheelAt = now;
      send({ t: 'wheel', x: acc.x, y: acc.y, dx: acc.dx, dy: acc.dy });
      acc.dx = 0; acc.dy = 0;
    }
  }, { capture: true, passive: true });
})();
"#;

/// Windows virtual-key codes for the keys a page cares about. Printable
/// characters carry their text and need no code; everything else does, or
/// Chromium ignores the event.
fn virtual_key(key: &str) -> u32 {
    match key {
        "Enter" => 13,
        "Tab" => 9,
        "Backspace" => 8,
        "Delete" => 46,
        "Escape" => 27,
        " " => 32,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Home" => 36,
        "End" => 35,
        "PageUp" => 33,
        "PageDown" => 34,
        "Shift" => 16,
        "Control" => 17,
        "Alt" => 18,
        "Meta" => 91,
        k if k.len() == 1 => k
            .to_ascii_uppercase()
            .chars()
            .next()
            .map(|c| c as u32)
            .unwrap_or(0),
        _ => 0,
    }
}

pub fn error_code(error: &anyhow::Error) -> &'static str {
    match error.to_string().as_str() {
        "mir.changed" => "mir.changed",
        "mir.invalid" => "mir.invalid",
        "mir.count" => "mir.count",
        "mir.endpoint" => "mir.endpoint",
        "mir.connection" => "mir.connection",
        "mir.timeout" => "mir.timeout",
        "mir.fieldMissing" => "mir.fieldMissing",
        "mir.pauseFirst" => "mir.pauseFirst",
        "mir.layoutSpace" => "mir.layoutSpace",
        "mir.layoutAdjusted" => "mir.layoutAdjusted",
        _ => "mir.actionFailed",
    }
}
