// SPDX-License-Identifier: AGPL-3.0-or-later
//! Native WebDriver BiDi. It never advertises a Gecko socket as CDP.
use anyhow::{ensure, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;
type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// One native session per live endpoint. A run's page lease keeps context ids
/// stable; Cookie/health consumers borrow the same transport and never end a
/// session still held by another operation. Dead registry entries hold no socket.
type Session = tokio::sync::OnceCell<tokio::sync::Mutex<Connection>>;
static SESSIONS: std::sync::LazyLock<
    tokio::sync::Mutex<std::collections::HashMap<String, std::sync::Weak<Session>>>,
> = std::sync::LazyLock::new(|| tokio::sync::Mutex::new(std::collections::HashMap::new()));
#[derive(Clone)]
pub struct Client {
    shared: std::sync::Arc<Session>,
    pub browser_version: Option<String>,
}

enum Diagnostic {
    Network,
    Console,
    Har(crate::browse::har::Fields),
}

impl Client {
    pub async fn connect(ws: &str) -> Result<Self> {
        // Only the registry lookup is global. A slow browser must not hold up
        // unrelated endpoints during the handshake or while a command runs.
        let shared = {
            let mut sessions = SESSIONS.lock().await;
            sessions.retain(|_, session| session.strong_count() > 0);
            let slot = sessions.entry(ws.into()).or_default();
            slot.upgrade().unwrap_or_else(|| {
                let session = std::sync::Arc::new(Session::new());
                *slot = std::sync::Arc::downgrade(&session);
                session
            })
        };
        let connection = shared.get_or_try_init(|| async {
            Connection::connect(ws).await.map(tokio::sync::Mutex::new)
        }).await?;
        let browser_version = connection.lock().await.browser_version.clone();
        Ok(Self { shared, browser_version })
    }
    fn connection(&self) -> &tokio::sync::Mutex<Connection> {
        self.shared.get().expect("Client is only constructed after initialization")
    }
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.connection().lock().await.call(method, params).await
    }
    pub async fn eval(&mut self, context: &str, expression: &str) -> Result<Value> {
        self.connection().lock().await.eval(context, expression).await
    }
    pub async fn evaluate(
        &mut self,
        context: &str,
        expression: &str,
        isolated: bool,
    ) -> Result<Value> {
        self.connection()
            .lock()
            .await
            .evaluate(context, expression, isolated)
            .await
    }
    pub async fn navigate(&mut self, context: &str, url: &str) -> Result<Value> {
        self.connection().lock().await.navigate(context, url).await
    }
    pub async fn actions(&mut self, context: &str, actions: Value) -> Result<Value> {
        self.connection().lock().await.actions(context, actions).await
    }
    pub(crate) async fn sample_network(
        &mut self,
        context: &str,
        duration: std::time::Duration,
    ) -> Result<Value> {
        self.sample(context, duration, Diagnostic::Network).await
    }
    pub(crate) async fn sample_console(
        &mut self,
        context: &str,
        duration: std::time::Duration,
    ) -> Result<Value> {
        self.sample(context, duration, Diagnostic::Console).await
    }
    pub(crate) async fn sample_har(
        &mut self,
        context: &str,
        duration: std::time::Duration,
        fields: crate::browse::har::Fields,
    ) -> Result<Value> {
        self.sample(context, duration, Diagnostic::Har(fields))
            .await
    }
    async fn sample(
        &mut self,
        context: &str,
        duration: std::time::Duration,
        kind: Diagnostic,
    ) -> Result<Value> {
        let client = self.clone();
        let context = context.to_owned();
        let (mut sender, receiver) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            // A cancelled waiter must not start a new observation after the
            // current consumer releases the shared session. Once started,
            // this bounded owner finishes cleanup even if its waiter leaves.
            let mut connection = tokio::select! {
                biased;
                _ = sender.closed() => return,
                connection = client.connection().lock() => connection,
            };
            if sender.is_closed() {
                return;
            }
            let result = match kind {
                Diagnostic::Network => connection.sample_network(&context, duration).await,
                Diagnostic::Console => connection.sample_console(&context, duration).await,
                Diagnostic::Har(fields) => connection.sample_har(&context, duration, fields).await,
            };
            let _ = sender.send(result);
        });
        receiver.await.context("core.browserOperationFailed")?
    }
    pub async fn detach(self) {
        if let Some(connection) = std::sync::Arc::into_inner(self.shared).and_then(Session::into_inner) {
            connection.into_inner().detach().await;
        }
    }
}
pub fn is_endpoint(ws: &str) -> bool {
    ws.ends_with("/session")
}
struct Connection {
    socket: Option<Socket>,
    next: u64,
    owned: bool,
    pub browser_version: Option<String>,
}

// Never include endpoint, method, arguments, return values or upstream errors.
struct OperationTiming {
    stage: &'static str,
    started: tokio::time::Instant,
    result: &'static str,
}

impl Drop for OperationTiming {
    fn drop(&mut self) {
        // The caller can cancel a pending operation before its own timer fires.
        let elapsed_ms = self.started.elapsed().as_millis() as u64;
        let stage = self.stage;
        let result = self.result;
        if result == "timeout" || elapsed_ms >= 1000 {
            tracing::warn!(stage, elapsed_ms, result, "Slow Firefox operation");
        } else {
            tracing::debug!(stage, elapsed_ms, result, "Firefox operation");
        }
    }
}

async fn timed<T, E: Into<anyhow::Error>>(
    stage: &'static str,
    limit: std::time::Duration,
    work: impl std::future::Future<Output = std::result::Result<T, E>>,
) -> Result<T> {
    let mut timing = OperationTiming {
        stage,
        started: tokio::time::Instant::now(),
        result: "cancelled",
    };
    let outcome = tokio::time::timeout(limit, work).await;
    timing.result = match &outcome {
        Err(_) => "timeout",
        Ok(Err(_)) => "failed",
        Ok(Ok(_)) => "ok",
    };
    outcome.context("core.browserTimeout")?.map_err(Into::into)
}

impl Connection {
    pub async fn connect(ws: &str) -> Result<Self> {
        let parsed = reqwest::Url::parse(ws)?;
        ensure!(
            parsed.scheme() == "ws"
                && parsed.host_str() == Some("127.0.0.1")
                && parsed.port().is_some()
                && parsed.path() == "/session"
                && parsed.query().is_none(),
            "core.protocolUnsupported"
        );
        let (socket, _) = timed(
            "handshake",
            std::time::Duration::from_secs(5),
            tokio_tungstenite::connect_async(ws),
        )
        .await?;
        let mut client = Self {
            socket: Some(socket),
            next: 1,
            owned: false,
            browser_version: None,
        };
        let session = client
            .call(
                "session.new",
                json!({"capabilities":{"alwaysMatch":{"acceptInsecureCerts":false}}}),
            )
            .await?;
        client.browser_version = session["capabilities"]["browserVersion"]
            .as_str()
            .map(str::to_owned);
        client.owned = true;
        Ok(client)
    }
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next;
        self.next += 1;
        let action = async {
            self.socket.as_mut().context("core.protocolUnsupported")?
                .send(Message::Text(
                    json!({"id":id,"method":method,"params":params}).to_string(),
                ))
                .await?;
            loop {
                let value = self.receive().await?;
                if value["id"] != id {
                    continue;
                }
                // Never echo upstream messages: a failure can contain text
                // entered into a password or an authenticated page address.
                ensure!(value["type"] == "success", "core.browserOperationFailed");
                return Ok::<_, anyhow::Error>(value["result"].clone());
            }
        };
        let stage = match method {
            "session.new" => "session_start",
            "session.end" => "session_end",
            _ => "command",
        };
        timed(stage, std::time::Duration::from_secs(25), action).await
    }
    async fn receive(&mut self) -> Result<Value> {
        let socket = self.socket.as_mut().context("core.protocolUnsupported")?;
        while let Some(message) = socket.next().await {
            match message? {
                Message::Text(text) => {
                    ensure!(text.len() <= 16 * 1024 * 1024, "wf.valueLimit");
                    return serde_json::from_str(&text).map_err(|_| anyhow::anyhow!("core.browserOperationFailed"));
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        anyhow::bail!("core.browserClosed")
    }
    async fn sample_network(&mut self, context: &str, duration: std::time::Duration) -> Result<Value> {
        use crate::browse::network::{Sample, BIDI_EVENTS};
        let subscribed = self.call("session.subscribe", json!({"events":BIDI_EVENTS,"contexts":[context]})).await;
        let subscription = subscribed.as_ref().ok().and_then(|value| value["subscription"].as_str());
        // A lost subscribe reply has an uncertain side effect. Captures are
        // serialized per run, so this exact event/context fallback removes
        // only this operation's network subscription, never unrelated logs.
        let unsubscribe = match subscription {
            Some(id) => json!({"subscriptions":[id]}),
            None => json!({"events":BIDI_EVENTS,"contexts":[context]}),
        };
        if subscribed.is_err() || subscription.is_none() {
            self.call("session.unsubscribe", unsubscribe).await
                .map_err(|_| anyhow::anyhow!("page.networkCleanupUnknown"))?;
            anyhow::bail!("page.networkInterrupted");
        }
        let start = tokio::time::Instant::now();
        let deadline = start + duration;
        let mut sample = Sample::new();
        let result = async {
            loop {
                match tokio::time::timeout_at(deadline, self.receive()).await {
                    Ok(event) => sample.bidi(&event?, context),
                    Err(_) => break,
                }
                if sample.limited { break; }
            }
            Ok::<_, anyhow::Error>(())
        }.await;
        let observed = start.elapsed().as_millis() as u64;
        let cleanup = self.call("session.unsubscribe", unsubscribe).await;
        cleanup.map_err(|_| anyhow::anyhow!("page.networkCleanupUnknown"))?;
        result.map_err(|_| anyhow::anyhow!("page.networkInterrupted"))?;
        let tree = self.call("browsingContext.getTree", json!({"maxDepth":0})).await?;
        ensure!(tree["contexts"].as_array().is_some_and(|rows| rows.iter().any(|row| row["context"] == context)), "page.tabMissing");
        Ok(sample.finish(duration.as_millis() as u64, observed))
    }
    async fn sample_console(&mut self, context: &str, duration: std::time::Duration) -> Result<Value> {
        use crate::browse::console::{finish_sample, new_sample, sample_bidi, BIDI_EVENTS};
        let subscribed = self.call("session.subscribe", json!({"events":BIDI_EVENTS,"contexts":[context]})).await;
        let subscription = subscribed.as_ref().ok().and_then(|value| value["subscription"].as_str());
        let unsubscribe = match subscription {
            Some(id) => json!({"subscriptions":[id]}),
            None => json!({"events":BIDI_EVENTS,"contexts":[context]}),
        };
        if subscribed.is_err() || subscription.is_none() {
            self.call("session.unsubscribe", unsubscribe).await
                .map_err(|_| anyhow::anyhow!("page.consoleCleanupUnknown"))?;
            anyhow::bail!("page.consoleInterrupted");
        }
        let start = tokio::time::Instant::now();
        let deadline = start + duration;
        let mut sample = new_sample();
        let result = async {
            while let Ok(event) = tokio::time::timeout_at(deadline, self.receive()).await {
                if sample_bidi(&mut sample, &event?, context) {
                    break;
                }
            }
            Ok::<_, anyhow::Error>(())
        }.await;
        let observed = start.elapsed().as_millis() as u64;
        self.call("session.unsubscribe", unsubscribe).await
            .map_err(|_| anyhow::anyhow!("page.consoleCleanupUnknown"))?;
        result.map_err(|_| anyhow::anyhow!("page.consoleInterrupted"))?;
        let tree = self.call("browsingContext.getTree", json!({"maxDepth":0})).await?;
        ensure!(tree["contexts"].as_array().is_some_and(|rows| rows.iter().any(|row| row["context"] == context)), "page.tabMissing");
        Ok(finish_sample(sample, duration.as_millis() as u64, observed))
    }
    async fn sample_har(&mut self, context: &str, duration: std::time::Duration, fields: crate::browse::har::Fields) -> Result<Value> {
        use crate::browse::har::{Sample, BIDI_EVENTS};
        let subscribed = self.call("session.subscribe", json!({"events":BIDI_EVENTS,"contexts":[context]})).await;
        let subscription = subscribed.as_ref().ok().and_then(|value|value["subscription"].as_str());
        let Some(subscription)=subscription else {
            let error=subscribed.err();
            if error.as_ref().is_some_and(|error|error.to_string()=="core.browserOperationFailed") {
                anyhow::bail!("page.harUnsupported");
            }
            anyhow::bail!("page.harCleanupUnknown");
        };
        let unsubscribe=json!({"subscriptions":[subscription]});
        let needs_bodies = fields.request_body || fields.response_body;
        let (collector, collector_error) = if needs_bodies {
            let mut data_types=Vec::new();
            if fields.request_body { data_types.push("request"); }
            if fields.response_body { data_types.push("response"); }
            match self.call("network.addDataCollector", json!({"contexts":[context],"dataTypes":data_types,
                "maxEncodedDataSize":2 * 1024 * 1024})).await {
                Ok(value) => (value["collector"].as_str().map(str::to_owned),None),
                Err(error) => (None,Some(error)),
            }
        } else { (None,None) };
        if needs_bodies && collector.is_none() {
            self.call("session.unsubscribe", unsubscribe).await
                .map_err(|_|anyhow::anyhow!("page.harCleanupUnknown"))?;
            if collector_error.as_ref().is_some_and(|error|error.to_string()=="core.browserOperationFailed") {
                anyhow::bail!("page.harUnsupported");
            }
            anyhow::bail!("page.harCleanupUnknown");
        }
        let start=tokio::time::Instant::now();
        let deadline=start+duration;
        let mut sample=Sample::new(fields);
        let result=async {
            loop {
                match tokio::time::timeout_at(deadline,self.receive()).await {
                    Ok(event)=>sample.bidi(&event?,context),
                    Err(_)=>break,
                }
                if sample.is_limited() { break; }
            }
            Ok::<(),anyhow::Error>(())
        }.await;
        let observed=start.elapsed().as_millis() as u64;
        if let Some(collector)=collector.as_deref() {
            let body_deadline=tokio::time::Instant::now()+std::time::Duration::from_secs(5);
            let mut ids=sample.pending_request_bodies();
            if ids.len()>32 { sample.mark_limited(); ids.truncate(32); }
            for id in ids {
                match tokio::time::timeout_at(body_deadline,self.call("network.getData",json!({"request":id,"dataType":"request","collector":collector}))).await
                    .map_err(|_|anyhow::anyhow!("page.harBodyTimeout"))
                    .and_then(|result|result).and_then(|value|decode_har_bytes(&value["bytes"])) {
                    Ok(bytes)=>sample.attach_request_body(&id,&bytes),
                    Err(_)=>sample.mark_body_missing(&id,"request"),
                }
            }
            let mut ids=sample.pending_response_bodies();
            if ids.len()>32 { sample.mark_limited(); ids.truncate(32); }
            for id in ids {
                let headers=sample.response_headers(&id);
                match tokio::time::timeout_at(body_deadline,self.call("network.getData",json!({"request":id,"dataType":"response","collector":collector}))).await
                    .map_err(|_|anyhow::anyhow!("page.harBodyTimeout"))
                    .and_then(|result|result).and_then(|value|decode_har_bytes(&value["bytes"])) {
                    Ok(bytes)=>sample.attach_response_body(&id,&bytes,headers),
                    Err(_)=>sample.mark_body_missing(&id,"response"),
                }
            }
        }
        let mut cleanup_ok=true;
        if let Some(collector)=collector.as_deref() {
            cleanup_ok &= self.call("network.removeDataCollector",json!({"collector":collector})).await.is_ok();
        }
        cleanup_ok &= self.call("session.unsubscribe",unsubscribe).await.is_ok();
        if !cleanup_ok { anyhow::bail!("page.harCleanupUnknown"); }
        result.map_err(|_|anyhow::anyhow!("page.harInterrupted"))?;
        let tree=self.call("browsingContext.getTree",json!({"maxDepth":0})).await?;
        ensure!(tree["contexts"].as_array().is_some_and(|rows|rows.iter().any(|row|row["context"]==context)),"page.tabMissing");
        Ok(sample.finish(duration.as_millis() as u64,observed))
    }
    pub async fn eval(&mut self, context: &str, expression: &str) -> Result<Value> {
        self.evaluate(context, expression, true).await
    }
    pub async fn evaluate(
        &mut self,
        context: &str,
        expression: &str,
        isolated: bool,
    ) -> Result<Value> {
        let mut target = json!({"context":context});
        if isolated {
            target["sandbox"] = json!("fury");
        }
        let answer=self.call("script.evaluate",json!({"expression":expression,"target":target,"awaitPromise":true,"resultOwnership":"none"})).await?;
        ensure!(answer["type"] == "success", "core.browserOperationFailed");
        decode(&answer["result"], 0)
    }
    pub async fn navigate(&mut self, context: &str, url: &str) -> Result<Value> {
        self.call(
            "browsingContext.navigate",
            json!({"context":context,"url":url,"wait":"complete"}),
        )
        .await
    }
    pub async fn actions(&mut self, context: &str, actions: Value) -> Result<Value> {
        self.call(
            "input.performActions",
            json!({"context":context,"actions":actions}),
        )
        .await
    }
    pub async fn detach(mut self) {
        if self.owned {
            let _ = self.call("session.end", json!({})).await;
            self.owned = false;
        }
        if let Some(mut socket) = self.socket.take() {
            let _ = socket.close(None).await;
        }
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }
        if let Some(mut socket) = self.socket.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let id = self.next;
                handle.spawn(async move {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), async {
                        socket
                            .send(Message::Text(
                                json!({"id":id,"method":"session.end","params":{}}).to_string(),
                            ))
                            .await?;
                        while let Some(message) = socket.next().await {
                            if let Message::Text(text) = message? {
                                if serde_json::from_str::<Value>(&text)
                                    .ok()
                                    .is_some_and(|v| v["id"] == id)
                                {
                                    break;
                                }
                            }
                        }
                        socket.close(None).await
                    })
                    .await;
                });
            }
        }
    }
}

fn decode_har_bytes(value: &Value) -> Result<Vec<u8>> {
    let text = value["value"].as_str().context("page.harBodyMissing")?;
    crate::browse::har::bounded_body(text, value["type"] == "base64")
}

fn decode(value: &Value, depth: usize) -> Result<Value> {
    ensure!(depth <= 16, "wf.valueLimit");
    Ok(match value["type"].as_str().unwrap_or("") {
        "null" | "undefined" => Value::Null,
        "string" | "boolean" | "number" => value["value"].clone(),
        "array" => Value::Array(
            value["value"]
                .as_array()
                .context("core.browserOperationFailed")?
                .iter()
                .map(|v| decode(v, depth + 1))
                .collect::<Result<_>>()?,
        ),
        "object" => {
            let mut object = serde_json::Map::new();
            for pair in value["value"]
                .as_array()
                .context("core.browserOperationFailed")?
            {
                let key = pair[0].as_str().context("core.browserOperationFailed")?;
                object.insert(key.into(), decode(&pair[1], depth + 1)?);
            }
            Value::Object(object)
        }
        _ => anyhow::bail!("core.browserOperationFailed"),
    })
}
pub async fn end_for_shutdown(ws: &str) -> Result<()> {
    let mut client = Client::connect(ws).await?;
    let result = client.call("session.end", json!({})).await;
    client.connection().lock().await.owned = false;
    result.map(|_| ())
}
pub async fn export(ws: &str) -> Result<Vec<Value>> {
    let mut client = Client::connect(ws).await?;
    // Omitted partition aggregates different user contexts on Camoufox159.
    // Restrict the query explicitly; do not relabel aggregated rows as default.
    let result = client
        .call(
            "storage.getCookies",
            json!({"partition":{"type":"storageKey","userContext":"default"}}),
        )
        .await;
    client.detach().await;
    let result = result?;
    let partition = result["partitionKey"].as_object().map(|key| {
        let mut descriptor = json!({"type":"storageKey","userContext":"default"});
        for name in ["userContext", "sourceOrigin"] {
            if let Some(value) = key.get(name) {
                descriptor[name] = value.clone();
            }
        }
        descriptor
    });
    result["cookies"]
        .as_array()
        .context("core.browserOperationFailed")?
        .iter()
        .map(|cookie| {
            let mut out = cookie.clone();
            out["value"] = match cookie["value"]["type"].as_str() {
                Some("string") => {
                    let text = cookie["value"]["value"].as_str().context("core.browserOperationFailed")?;
                    if text.is_ascii() { json!(text) }
                    else {
                        // Camoufox159 returns cookie bytes as Latin-1 codepoints
                        // in a BiDi string. Sending that string back UTF-8 encodes
                        // it again (0x80 becomes 0xc2,0x80). Preserve the bytes in
                        // the native base64 envelope instead; do not use lossy
                        // Unicode replacement or treat the encoded text as value.
                        use base64::Engine;
                        let bytes = text.chars().map(|character|u8::try_from(character as u32))
                            .collect::<std::result::Result<Vec<_>,_>>()
                            .map_err(|_|anyhow::anyhow!("core.protocolUnsupported"))?;
                        json!({"type":"base64","value":base64::engine::general_purpose::STANDARD.encode(bytes)})
                    }
                },
                Some("base64") => cookie["value"].clone(),
                _ => anyhow::bail!("core.protocolUnsupported"),
            };
            if let Some(partition) = &partition { out["partition"] = partition.clone(); }
            if result["partitionKey"].as_object().is_some_and(|key|!key.contains_key("sourceOrigin")) {
                // A userContext-only response can aggregate source origins too.
                // BiDi gives no per-cookie sourceOrigin in this response. Keep
                // that provenance unknown and block direct replay rather than
                // flattening a partitioned login into the unpartitioned jar.
                out["partitionKeyOpaque"] = json!(true);
            }
            if let Some(expiry) = cookie.get("expiry") {
                out["expires"] = expiry.clone();
                out.as_object_mut().unwrap().remove("expiry");
            }
            if let Some(same) = cookie["sameSite"].as_str() {
                match same {
                    "lax" => out["sameSite"] = json!("Lax"),
                    "strict" => out["sameSite"] = json!("Strict"),
                    "none" => out["sameSite"] = json!("None"),
                    _ => {
                        out.as_object_mut().unwrap().remove("sameSite");
                    }
                }
            }
            Ok(out)
        })
        .collect()
}

/// Build every native command before opening the socket: an incompatible tail
/// must not be discovered after earlier cookies were already written.
fn cookie_parameters(cookie: &Value) -> Result<Value> {
    ensure!(
        [
            "partitionKey",
            "partitionKeyOpaque",
            "priority",
            "sameParty",
            "sourceScheme",
            "sourcePort"
        ]
        .iter()
        .all(|key| cookie.get(key).is_none()),
        "core.protocolUnsupported"
    );
    let url = cookie["url"]
        .as_str()
        .map(reqwest::Url::parse)
        .transpose()?;
    let domain = cookie["domain"]
        .as_str()
        .or_else(|| url.as_ref().and_then(|url| url.host_str()))
        .context("wf.input")?;
    ensure!(!domain.is_empty(), "wf.input");
    let value = if let Some(value) = cookie["value"].as_str() {
        json!({"type":"string","value":value})
    } else {
        use base64::Engine;
        let value = &cookie["value"];
        let object = value.as_object().context("wf.input")?;
        ensure!(object.len() == 2 && value["type"] == "base64", "wf.input");
        base64::engine::general_purpose::STANDARD
            .decode(value["value"].as_str().context("wf.input")?)
            .map_err(|_| anyhow::anyhow!("wf.input"))?;
        value.clone()
    };
    let mut native = json!({"name":cookie["name"],"value":value,"domain":domain,
        "path":cookie["path"].as_str().unwrap_or("/"),"secure":cookie["secure"].as_bool().unwrap_or(false),
        "httpOnly":cookie["httpOnly"].as_bool().unwrap_or(false)});
    if let Some(expiry) = cookie.get("expires") {
        let expiry = expiry.as_f64().context("wf.input")?;
        // Chromium uses -1 for a session cookie. Other actual expiry times
        // stay unchanged, including past timestamps; no silently extended life.
        if expiry != -1.0 {
            ensure!(
                expiry >= 0.0 && expiry.fract() == 0.0 && expiry < (u64::MAX as f64),
                "core.protocolUnsupported"
            );
            native["expiry"] = json!(expiry as u64);
        }
    }
    if let Some(same) = cookie["sameSite"].as_str() {
        native["sameSite"] = json!(same.to_ascii_lowercase());
    }
    let mut params = json!({"cookie":native});
    if let Some(partition) = cookie.get("partition") {
        let object = partition.as_object().context("wf.input")?;
        ensure!(
            partition["type"] == "storageKey"
                && object
                    .keys()
                    .all(|key| matches!(key.as_str(), "type" | "userContext" | "sourceOrigin")),
            "core.protocolUnsupported"
        );
        if let Some(user) = object.get("userContext") {
            ensure!(
                user.as_str()
                    .is_some_and(|user| !user.is_empty() && user.len() <= 128),
                "wf.input"
            );
        }
        if let Some(origin) = object.get("sourceOrigin") {
            let origin = origin.as_str().context("wf.input")?;
            let parsed = reqwest::Url::parse(origin).map_err(|_| anyhow::anyhow!("wf.input"))?;
            ensure!(
                matches!(parsed.scheme(), "http" | "https")
                    && parsed.origin().ascii_serialization() == origin,
                "wf.input"
            );
        }
        params["partition"] = partition.clone();
    }
    Ok(params)
}

pub async fn import(ws: &str, cookies: &[Value]) -> Result<crate::cookies::Imported> {
    ensure!(
        cookies
            .iter()
            .all(|cookie| cookie.get("partitionKey").is_none()
                && cookie.get("partitionKeyOpaque").is_none()),
        "core.protocolUnsupported"
    );
    let prepared = crate::cookies::prepare(cookies)?;
    ensure!(!prepared.is_empty(), "wf.input");
    let parameters = prepared
        .iter()
        .map(cookie_parameters)
        .collect::<Result<Vec<_>>>()?;
    let mut client = Client::connect(ws).await?;
    let result = async {
        let requested: std::collections::HashSet<_> = parameters
            .iter()
            .filter_map(|params| params["partition"]["userContext"].as_str())
            .filter(|user| *user != "default")
            .collect();
        if !requested.is_empty() {
            let contexts = client.call("browser.getUserContexts", json!({})).await?;
            ensure!(
                requested
                    .iter()
                    .all(|user| contexts["userContexts"]
                        .as_array()
                        .is_some_and(|items| items
                            .iter()
                            .any(|item| item["userContext"].as_str() == Some(user)))),
                "core.protocolUnsupported"
            );
        }
        for params in parameters {
            client.call("storage.setCookie", params).await?;
        }
        Ok(crate::cookies::Imported {
            accepted: prepared.len(),
            skipped: cookies.len() - prepared.len(),
            session_only: prepared
                .iter()
                .filter(|c| c.get("expires").is_none())
                .count(),
        })
    }
    .await;
    client.detach().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn diagnostic_stages_exclude_browser_content_and_preserve_timeout_code() {
        let home = crate::tmp::TempDir::new("bidi-log");
        let path = home.join("diagnostics.log");
        // Keep both dispatchers registered so a callsite first reached on an
        // unsubscribed thread cannot cache Interest::never for every thread.
        let _silent = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new());
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .without_time()
            .with_writer(std::fs::File::create(&path).unwrap())
            .finish();
        let guard = tracing::subscriber::set_default(subscriber);
        // A parallel test with no subscriber may hit the debug callsite first.
        tokio::task::spawn_blocking(|| {
            tokio::runtime::Handle::current().block_on(timed(
                "command",
                std::time::Duration::from_secs(1),
                std::future::ready(Ok::<_, anyhow::Error>(())),
            ))
        })
        .await
        .unwrap()
        .unwrap();
        let limit = std::time::Duration::from_secs(5);
        let pending = std::future::pending::<Result<()>>();
        let timeout = timed("handshake", limit, pending).await.unwrap_err();
        assert_eq!(timeout.to_string(), "core.browserTimeout");
        let failure = timed("command", limit, async {
            Err::<(), _>(anyhow::anyhow!("PRIVATE_FAILURE"))
        })
        .await;
        assert_eq!(failure.unwrap_err().to_string(), "PRIVATE_FAILURE");
        let response = timed("session_start", limit, async {
            Ok::<_, anyhow::Error>("PRIVATE_RESULT")
        })
        .await;
        assert_eq!(response.unwrap(), "PRIVATE_RESULT");
        timed("session_end", limit, async {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            Ok::<_, anyhow::Error>(())
        })
        .await
        .unwrap();

        let cancelled = timed("command", limit, std::future::pending::<Result<()>>());
        let outer = tokio::time::timeout(std::time::Duration::from_secs(2), cancelled);
        assert!(outer.await.is_err());
        drop(guard);
        let log = std::fs::read_to_string(path).unwrap();
        assert!(!log.contains("PRIVATE"));
        let mut events = log.lines().filter(|line| line.contains("Firefox operation"));
        for (level, stage, elapsed, result) in [
            ("WARN", "handshake", 5000, "timeout"),
            ("DEBUG", "command", 0, "failed"),
            ("DEBUG", "session_start", 0, "ok"),
            ("WARN", "session_end", 1000, "ok"),
            ("WARN", "command", 2000, "cancelled"),
        ] {
            let line = events.next().expect("missing Firefox timing event");
            assert!(line.contains(level), "wrong level for {stage}");
            let fields = format!(r#"stage="{stage}" elapsed_ms={elapsed} result="{result}""#);
            assert!(line.ends_with(&fields), "incorrect timing fields for {stage}");
        }
        assert!(events.next().is_none());
    }

    #[tokio::test]
    async fn stalled_handshake_does_not_block_another_browser() {
        use tokio::{net::TcpListener, time::{timeout, Duration}};
        let slow = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fast = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slow_url = format!("ws://{}/session", slow.local_addr().unwrap());
        let fast_url = format!("ws://{}/session", fast.local_addr().unwrap());
        let blocked = tokio::spawn(async move { Client::connect(&slow_url).await });
        let (_held, _) = timeout(Duration::from_secs(2), slow.accept()).await.unwrap().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = fast.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            for expected in ["session.new", "session.end"] {
                let message = socket.next().await.unwrap().unwrap();
                let command: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
                assert_eq!(command["method"], expected);
                let answer = json!({"type":"success", "id":command["id"], "result":{}});
                socket.send(Message::Text(answer.to_string())).await.unwrap();
            }
        });
        let independent = timeout(Duration::from_secs(2), async {
            let (first, second) = tokio::join!(Client::connect(&fast_url), Client::connect(&fast_url));
            first.unwrap().detach().await;
            second.unwrap().detach().await;
            server.await.unwrap();
        }).await;
        blocked.abort();
        let _ = blocked.await;
        independent.expect("a different browser must connect before the stalled handshake times out");
    }

    #[tokio::test]
    async fn two_consumers_share_one_session_and_only_the_final_lease_ends_it() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/session", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let mut commands = Vec::new();
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                let method = request["method"].as_str().unwrap();
                commands.push(method.to_string());
                let result = match method {
                    "session.new" => json!({"capabilities":{"browserVersion":"159.0-beta.43"}}),
                    "browsingContext.getTree" => {
                        json!({"contexts":[{"context":"stable-context","url":"about:blank"}]})
                    }
                    _ => json!({}),
                };
                socket
                    .send(Message::Text(
                        json!({"type":"success","id":request["id"],"result":result}).to_string(),
                    ))
                    .await
                    .unwrap();
                if method == "session.end" {
                    break;
                }
            }
            commands
        });
        let mut first = super::Client::connect(&endpoint).await.unwrap();
        let expected = first
            .call("browsingContext.getTree", json!({}))
            .await
            .unwrap();
        let mut second = super::Client::connect(&endpoint).await.unwrap();
        assert_eq!(
            second
                .call("browsingContext.getTree", json!({}))
                .await
                .unwrap(),
            expected
        );
        second.detach().await;
        assert_eq!(
            first
                .call("browsingContext.getTree", json!({}))
                .await
                .unwrap(),
            expected
        );
        first.detach().await;
        assert_eq!(
            server.await.unwrap(),
            [
                "session.new",
                "browsingContext.getTree",
                "browsingContext.getTree",
                "browsingContext.getTree",
                "session.end"
            ]
        );
    }

    #[tokio::test]
    async fn cancelled_diagnostics_finish_owned_cleanup_before_the_next_shared_consumer() {
        use std::time::Duration;
        for (kind, cancel_at) in [
            ("network", "session.subscribe"),
            ("console", "session.subscribe"),
            ("har", "session.subscribe"),
            ("har", "network.addDataCollector"),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("ws://{}/session", listener.local_addr().unwrap());
            let (sent, received) = tokio::sync::oneshot::channel();
            let (release, released) = tokio::sync::oneshot::channel();
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                let mut sent = Some(sent);
                let mut released = Some(released);
                let mut commands = Vec::new();
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    let method = request["method"].as_str().unwrap();
                    if method == cancel_at {
                        sent.take().unwrap().send(()).unwrap();
                        released.take().unwrap().await.unwrap();
                    }
                    if method == "session.unsubscribe" {
                        assert_eq!(
                            request["params"],
                            json!({"subscriptions":["owned-subscription"]})
                        );
                    }
                    if method == "network.removeDataCollector" {
                        assert_eq!(request["params"], json!({"collector":"owned-collector"}));
                    }
                    commands.push(method.to_owned());
                    let result = match method {
                        "session.new" => json!({"capabilities":{"browserVersion":"159.0-beta.43"}}),
                        "session.subscribe" => json!({"subscription":"owned-subscription"}),
                        "network.addDataCollector" => json!({"collector":"owned-collector"}),
                        "browsingContext.getTree" => json!({"contexts":[{"context":"tab-a"}]}),
                        "storage.getCookies" => json!({"cookies":[]}),
                        _ => json!({}),
                    };
                    socket
                        .send(Message::Text(
                            json!({"type":"success", "id":request["id"], "result":result})
                                .to_string(),
                        ))
                        .await
                        .unwrap();
                    if method == "session.end" {
                        break;
                    }
                }
                commands
            });
            let mut peer = Client::connect(&endpoint).await.unwrap();
            let mut sampler = peer.clone();
            let fields = crate::browse::har::Fields {
                request_headers: true,
                response_headers: true,
                request_body: true,
                response_body: true,
            };
            let mut reading = Box::pin(async move {
                match kind {
                    "network" => {
                        sampler
                            .sample_network("tab-a", Duration::from_millis(50))
                            .await
                    }
                    "console" => {
                        sampler
                            .sample_console("tab-a", Duration::from_millis(50))
                            .await
                    }
                    _ => {
                        sampler
                            .sample_har("tab-a", Duration::from_millis(50), fields)
                            .await
                    }
                }
            });
            tokio::select! {
                result = &mut reading => panic!("{kind} ended before {cancel_at}: {result:?}"),
                result = received => result.unwrap(),
            }
            drop(reading);
            release.send(()).unwrap();
            let cookies = tokio::time::timeout(
                Duration::from_secs(3),
                peer.call("storage.getCookies", json!({})),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(cookies, json!({"cookies":[]}));
            peer.detach().await;
            let commands = tokio::time::timeout(Duration::from_secs(3), server)
                .await
                .unwrap()
                .unwrap();
            let unsubscribe = commands.iter().position(|c| c == "session.unsubscribe");
            let cookie_read = commands
                .iter()
                .position(|c| c == "storage.getCookies")
                .unwrap();
            assert!(
                unsubscribe.is_some_and(|i| i < cookie_read),
                "{kind}/{cancel_at}: {commands:?}"
            );
            assert_eq!(
                commands
                    .iter()
                    .filter(|c| c.as_str() == "session.subscribe")
                    .count(),
                1
            );
            if kind == "har" {
                let collector = commands
                    .iter()
                    .position(|c| c == "network.removeDataCollector");
                assert!(
                    collector.is_some_and(|i| i < unsubscribe.unwrap()),
                    "{cancel_at}: {commands:?}"
                );
            }
            assert_eq!(commands.last().unwrap(), "session.end");
        }
    }

    #[tokio::test]
    async fn a_cancelled_diagnostic_waiting_for_the_session_never_subscribes() {
        use std::future::Future;
        use std::time::Duration;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/session", listener.local_addr().unwrap());
        let (sent, received) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let mut sent = Some(sent);
            let mut released = Some(released);
            let mut commands = Vec::new();
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                let method = request["method"].as_str().unwrap();
                if method == "browsingContext.getTree" {
                    sent.take().unwrap().send(()).unwrap();
                    released.take().unwrap().await.unwrap();
                }
                commands.push(method.to_owned());
                socket.send(Message::Text(json!({"type":"success", "id":request["id"],
                    "result":if method == "session.new" { json!({"capabilities":{}}) } else { json!({}) }}).to_string())).await.unwrap();
                if method == "session.end" {
                    break;
                }
            }
            commands
        });
        let mut peer = Client::connect(&endpoint).await.unwrap();
        let mut current = peer.clone();
        let owner = tokio::spawn(async move {
            current
                .call("browsingContext.getTree", json!({}))
                .await
                .unwrap()
        });
        received.await.unwrap();
        let mut reading = Box::pin(peer.sample_console("tab-a", Duration::from_millis(50)));
        std::future::poll_fn(|cx| {
            assert!(reading.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        drop(reading);
        release.send(()).unwrap();
        owner.await.unwrap();
        peer.call("storage.getCookies", json!({})).await.unwrap();
        peer.detach().await;
        let commands = tokio::time::timeout(Duration::from_secs(3), server)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            commands,
            [
                "session.new",
                "browsingContext.getTree",
                "storage.getCookies",
                "session.end"
            ]
        );
    }
    #[tokio::test]
    async fn incompatible_partitions_fail_preflight_before_a_valid_earlier_cookie_is_written() {
        let cookies = json!([
            {"name":"first","value":"keep","domain":"example.test","path":"/"},
            {"name":"second","value":"partitioned","domain":"example.test","path":"/",
             "partitionKey":{"topLevelSite":"https://top.test","hasCrossSiteAncestor":false}}
        ]);
        let error = import("ws://127.0.0.1:0/session", cookies.as_array().unwrap())
            .await
            .err()
            .unwrap();
        assert_eq!(
            error.to_string(),
            "core.protocolUnsupported",
            "Never flatten CHIPS into Gecko's default jar, or connect before whole-batch preflight"
        );
        for incompatible in [
            json!({"priority":"High"}),
            json!({"sourcePort":443}),
            json!({"expires":1893456000.25}),
            json!({"partition":{"type":"context","context":"other-browser"}}),
            json!({"partition":{"type":"storageKey","sourceOrigin":"https://user:password@top.test"}}),
            json!({"value":{"type":"base64","value":"not valid base64"}}),
        ] {
            let mut cookie =
                json!({"name":"second","value":"keep","domain":"example.test","path":"/"});
            cookie
                .as_object_mut()
                .unwrap()
                .extend(incompatible.as_object().unwrap().clone());
            let rows = [cookies[0].clone(), cookie];
            let error = import("ws://127.0.0.1:0/session", &rows)
                .await
                .err()
                .unwrap()
                .to_string();
            assert!(matches!(
                error.as_str(),
                "core.protocolUnsupported" | "wf.input"
            ));
            assert!(!error.contains("password") && !error.contains("base64"));
        }
    }

    #[tokio::test]
    async fn native_binary_values_expiry_and_user_context_survive_the_adapter() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/session", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut observed = Vec::new();
            for index in 0..4 {
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    let method = request["method"].as_str().unwrap();
                    let result = match method {
                        "session.new" => json!({"capabilities":{"browserVersion":"159.0-beta.43"}}),
                        "storage.getCookies" => {
                            json!({"cookies":[{"name":"binary","value":if index<2 {json!({"type":"base64","value":"AAEC/w=="})} else {json!({"type":"string","value":"\u{0}\u{1}\u{2}\u{ff}"})},
                            "domain":"example.test","path":"/","expiry":1893456000,"sameSite":"default"}],"partitionKey":{"userContext":"default","sourceOrigin":"https://top.test"}})
                        }
                        "storage.setCookie" => {
                            observed.push(request["params"].clone());
                            json!({})
                        }
                        _ => json!({}),
                    };
                    socket
                        .send(Message::Text(
                            json!({"type":"success","id":request["id"],"result":result})
                                .to_string(),
                        ))
                        .await
                        .unwrap();
                    if method == "session.end" {
                        break;
                    }
                }
            }
            observed
        });
        for _ in 0..2 {
            let rows = export(&endpoint).await.unwrap();
            assert_eq!(
                rows[0]["value"],
                json!({"type":"base64","value":"AAEC/w=="})
            );
            assert_eq!(rows[0]["expires"], 1893456000);
            assert_eq!(
                rows[0]["partition"],
                json!({"type":"storageKey","userContext":"default","sourceOrigin":"https://top.test"})
            );
            assert_eq!(import(&endpoint, &rows).await.unwrap().accepted, 1);
        }
        for written in server.await.unwrap() {
            assert_eq!(
                written["cookie"]["value"],
                json!({"type":"base64","value":"AAEC/w=="})
            );
            assert_eq!(written["cookie"]["expiry"], 1893456000);
            assert_eq!(
                written["partition"],
                json!({"type":"storageKey","userContext":"default","sourceOrigin":"https://top.test"})
            );
        }
    }

    #[test]
    fn remote_values_preserve_types_without_evaluating_strings() {
        let input = json!({"type":"object","value":[["x",{"type":"array","value":[{"type":"string","value":"{{text}}"},{"type":"number","value":7},{"type":"null"}]}],["yes",{"type":"boolean","value":true}]]});
        assert_eq!(
            decode(&input, 0).unwrap(),
            json!({"x":["{{text}}",7,null],"yes":true})
        );
        assert!(decode(&json!({"type":"node"}), 0).is_err());
    }

    #[tokio::test]
    async fn default_samesite_roundtrip_does_not_invent_an_insecure_none_cookie() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/session", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut imported = None;
            for _ in 0..2 {
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    let method = request["method"].as_str().unwrap();
                    let result = match method {
                        "session.new" => json!({"capabilities":{"browserVersion":"159.0-beta.43"}}),
                        "storage.getCookies" => {
                            json!({"cookies":[{"name":"account","value":{"type":"string","value":"fixture"},"domain":"check.invalid","secure":false,"sameSite":"default","path":"/"}]})
                        }
                        "storage.setCookie" => {
                            imported = Some(request["params"]["cookie"].clone());
                            json!({})
                        }
                        _ => json!({}),
                    };
                    socket
                        .send(Message::Text(
                            json!({"type":"success","id":request["id"],"result":result})
                                .to_string(),
                        ))
                        .await
                        .unwrap();
                    if method == "session.end" {
                        break;
                    }
                }
            }
            imported.unwrap()
        });
        let cookies = export(&endpoint).await.unwrap();
        assert!(cookies[0].get("sameSite").is_none());
        assert_eq!(import(&endpoint, &cookies).await.unwrap().accepted, 1);
        let cookie = server.await.unwrap();
        assert_eq!(cookie["secure"], false);
        assert!(cookie.get("sameSite").is_none());
        assert_eq!(cookie["value"]["value"], "fixture");
    }
}
