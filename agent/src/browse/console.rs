// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Explicit, short-lived console diagnostics for one exact top-level tab.
//!
//! Runtime/log subscriptions are deliberately created only while a desktop
//! grant is being consumed.  A normal page action never enables either
//! protocol domain, and a grant is owned by the run-local tab state.

use super::{Page, Transport};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const GRANT_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_GRANTS: usize = 20;
const MAX_ENTRIES: usize = 200;
const MAX_TEXT: usize = 100_000;
const MAX_ENTRY_TEXT: usize = 4096;

pub(crate) const BIDI_EVENTS: &[&str] = &["log.entryAdded"];

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    Grant {
        confirmed: bool,
    },
    List {},
    Revoke {
        grant_id: String,
    },
    Read {
        grant_id: String,
        request_id: String,
        sample_ms: Option<u64>,
    },
}

#[derive(Debug, Deserialize)]
pub(crate) struct Request {
    pub id: String,
    pub expected_run_id: String,
    pub tab_id: String,
    #[serde(flatten)]
    pub action: Action,
}

impl Request {
    pub fn parse(value: &Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("page.consoleArguments"))?;
        ensure!(
            object.keys().all(|key| matches!(
                key.as_str(),
                "id" | "expected_run_id"
                    | "tab_id"
                    | "action"
                    | "confirmed"
                    | "grant_id"
                    | "request_id"
                    | "sample_ms"
            )),
            "page.consoleArguments"
        );
        let request: Self = serde_json::from_value(value.clone())
            .map_err(|_| anyhow::anyhow!("page.consoleArguments"))?;
        ensure!(!request.id.trim().is_empty(), "page.consoleArguments");
        ensure!(
            uuid::Uuid::parse_str(&request.expected_run_id).is_ok(),
            "page.consoleArguments"
        );
        super::tabs::validate_id(&request.tab_id)?;
        match &request.action {
            Action::Grant { confirmed } => ensure!(*confirmed, "page.consoleConsent"),
            Action::List {} => {}
            Action::Revoke { grant_id } => ensure!(
                uuid::Uuid::parse_str(grant_id).is_ok(),
                "page.consoleArguments"
            ),
            Action::Read {
                grant_id,
                request_id,
                sample_ms,
            } => {
                ensure!(
                    uuid::Uuid::parse_str(grant_id).is_ok(),
                    "page.consoleArguments"
                );
                ensure!(
                    uuid::Uuid::parse_str(request_id).is_ok(),
                    "page.consoleArguments"
                );
                ensure!(
                    (500..=5000).contains(&sample_ms.unwrap_or(2000)),
                    "page.consoleArguments"
                );
            }
        }
        Ok(request)
    }
}

struct Grant {
    tab: String,
    expires: Instant,
    expires_at_ms: i64,
    state: &'static str,
    receipt: Option<(String, u64, Value)>,
}

#[derive(Clone, Default)]
pub(crate) struct Grants {
    records: BTreeMap<String, Arc<Mutex<Grant>>>,
}

impl Grants {
    fn expire(&mut self) {
        let now = Instant::now();
        for grant in self.records.values() {
            let mut grant = grant.lock().unwrap_or_else(|e| e.into_inner());
            if now >= grant.expires && matches!(grant.state, "pending" | "used" | "unknown") {
                grant.state = "expired";
                grant.receipt = None;
            }
        }
    }

    fn metadata(id: &str, grant: &Grant) -> Value {
        json!({"grant_id":id,"tab_id":grant.tab,"expires_at_ms":grant.expires_at_ms,"state":grant.state})
    }

    pub fn grant(&mut self, tab: &str) -> Result<Value> {
        self.expire();
        ensure!(self.records.len() < MAX_GRANTS, "page.consoleReceiptLimit");
        let id = uuid::Uuid::now_v7().to_string();
        let expires = Instant::now() + GRANT_TTL;
        let expires_at_ms = chrono::Utc::now().timestamp_millis() + GRANT_TTL.as_millis() as i64;
        let grant = Grant {
            tab: tab.into(),
            expires,
            expires_at_ms,
            state: "pending",
            receipt: None,
        };
        let result = Self::metadata(&id, &grant);
        self.records.insert(id, Arc::new(Mutex::new(grant)));
        Ok(result)
    }

    pub fn list(&mut self, tab: &str) -> Value {
        self.expire();
        json!({"grants":self.records.iter().filter_map(|(id,grant)| {
            let grant = grant.lock().unwrap_or_else(|e| e.into_inner());
            (grant.tab == tab).then(|| Self::metadata(id, &grant))
        }).collect::<Vec<_>>()})
    }

    pub fn revoke(&mut self, tab: &str, id: &str) -> Result<Value> {
        self.expire();
        let grant = self
            .records
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("page.consoleMissing"))?;
        let mut grant = grant.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(grant.tab == tab, "page.consoleMissing");
        ensure!(grant.state == "pending", "page.consoleSpent");
        grant.state = "revoked";
        Ok(Self::metadata(id, &grant))
    }

    pub async fn dispatch(&mut self, page: &mut Page, request: &Request) -> Result<Value> {
        match &request.action {
            Action::Grant { .. } => self.grant(&request.tab_id),
            Action::List {} => Ok(self.list(&request.tab_id)),
            Action::Revoke { grant_id } => self.revoke(&request.tab_id, grant_id),
            Action::Read {
                grant_id,
                request_id,
                sample_ms,
            } => {
                self.expire();
                let sample_ms = sample_ms.unwrap_or(2000);
                let grant = self
                    .records
                    .get(grant_id)
                    .ok_or_else(|| anyhow::anyhow!("page.consoleMissing"))?
                    .clone();
                let unknown = json!({"state":"result_unknown","grant_id":grant_id,"notice":"The browser did not confirm console subscription cleanup. Review the tab before creating another desktop grant."});
                {
                    let mut grant = grant.lock().unwrap_or_else(|e| e.into_inner());
                    ensure!(grant.tab == request.tab_id, "page.consoleMissing");
                    if let Some((original, duration, value)) = &grant.receipt {
                        ensure!(
                            original == request_id && *duration == sample_ms,
                            "page.consoleSpent"
                        );
                        return Ok(value.clone());
                    }
                    ensure!(grant.state == "pending", "page.consoleSpent");
                    ensure!(Instant::now() < grant.expires, "page.consoleExpired");
                    // Shared with Running before the first protocol await.
                    // Cancellation cannot make the authorization reusable.
                    grant.state = "unknown";
                    grant.receipt = Some((request_id.clone(), sample_ms, unknown.clone()));
                }
                let value = read(page, Duration::from_millis(sample_ms)).await;
                let mut grant = grant.lock().unwrap_or_else(|e| e.into_inner());
                match value {
                    Ok(mut value) => {
                        value["grant_id"] = json!(grant_id);
                        grant.state = "used";
                        grant.receipt = Some((request_id.clone(), sample_ms, value.clone()));
                        Ok(value)
                    }
                    Err(_) => Ok(unknown),
                }
            }
        }
    }
}

pub(crate) struct Sample {
    entries: Vec<Value>,
    chars: usize,
    bytes: usize,
    limited: bool,
}

impl Sample {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            chars: 0,
            bytes: 0,
            limited: false,
        }
    }

    fn push(&mut self, level: &str, kind: &str, text: String) {
        if self.limited {
            return;
        }
        if self.entries.len() >= MAX_ENTRIES || self.bytes >= MAX_TEXT {
            self.limited = true;
            return;
        }
        let mut end = text.len().min((MAX_TEXT - self.bytes).min(MAX_ENTRY_TEXT));
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.limited = end < text.len();
        let text = &text[..end];
        self.chars += text.chars().count();
        self.bytes += text.len();
        self.entries
            .push(json!({"level":level,"kind":kind,"text":text}));
        if self.bytes >= MAX_TEXT || self.entries.len() >= MAX_ENTRIES {
            self.limited = true;
        }
    }

    fn finish(self, requested_ms: u64, observed_ms: u64) -> Value {
        json!({
            "state": if self.limited {"limited"} else if self.entries.is_empty() {"no_activity"} else {"observed"},
            "requested_ms":requested_ms,"observed_ms":observed_ms,"entries":self.entries,
            "count":self.chars,"text_bytes":self.bytes,"entry_limit":MAX_ENTRIES,
            "text_limit":MAX_TEXT,"entry_text_limit":MAX_ENTRY_TEXT,
            "notice":"Console text is sensitive page output. Known secret formats are redacted, not all possible secrets. This sample is shared with the assistant model only after the desktop grant. Text limits are UTF-8 bytes; limited means incomplete output. No Runtime or log listener is left enabled."
        })
    }
}

fn redact(text: &str) -> String {
    let out = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect::<String>();
    let sensitive = [
        "password",
        "passwd",
        "token",
        "secret",
        "authorization",
        "cookie",
        "session",
        "api_key",
        "apikey",
        "access_token",
        "refresh_token",
        "client_secret",
        "set-cookie",
        "proxy-authorization",
        "x-api-key",
    ];
    let lower = out.to_ascii_lowercase();
    // Whitespace tokenization loses the relationship between a header/key
    // and its value. Suppress the whole entry for these ambiguous formats,
    // including nested JSON, rather than guessing where a credential ends.
    for key in sensitive.iter().chain(["bearer", "basic"].iter()) {
        for (start, _) in lower.match_indices(*key) {
            let before = &lower[..start];
            if before
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-')
            {
                continue;
            }
            let after = &lower[start + key.len()..];
            if matches!(*key, "bearer" | "basic") {
                if after.starts_with(char::is_whitespace) {
                    return "[redacted sensitive console entry]".into();
                }
                continue;
            }
            let assignment = after.trim_start_matches(['"', '\'']).trim_start();
            if !assignment.starts_with(['=', ':']) {
                continue;
            }
            let simple = (start == 0 || before.ends_with(char::is_whitespace))
                && after.starts_with(['=', ':'])
                && after.len() > 1
                && !after[1..].starts_with(char::is_whitespace)
                && !after[1..].starts_with(['"', '\'', '{', '[']);
            if !simple
                || matches!(
                    *key,
                    "authorization" | "proxy-authorization" | "cookie" | "set-cookie"
                )
            {
                return "[redacted sensitive console entry]".into();
            }
        }
    }
    let mut words = Vec::new();
    for word in out.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        if sensitive.iter().any(|key| {
            lower.starts_with(&format!("{key}=")) || lower.starts_with(&format!("{key}:"))
        }) {
            let marker = word.find(['=', ':']).unwrap_or(word.len());
            words.push(format!("{}[redacted]", &word[..marker + 1]));
        } else if let Some(start) = word.find("https://").or_else(|| word.find("http://")) {
            let (prefix, raw) = word.split_at(start);
            let suffix_start = raw
                .find([')', ']', '}', ',', ';', '"', '\''])
                .unwrap_or(raw.len());
            let (url_text, suffix) = raw.split_at(suffix_start);
            let origin = reqwest::Url::parse(url_text)
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https"))
                .map(|url| url.origin().ascii_serialization())
                .unwrap_or_else(|| "[url]".into());
            words.push(format!("{prefix}{origin}{suffix}"));
        } else {
            words.push(word.to_string());
        }
    }
    words.join(" ")
}

fn remote_text(value: &Value) -> String {
    value
        .get("value")
        .and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            Value::Null => Some("null".into()),
            _ => None,
        })
        .or_else(|| {
            value
                .get("unserializableValue")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .or_else(|| {
            value
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| {
            value
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("value")
                .into()
        })
}

fn cdp_event(sample: &mut Sample, event: &Value, session: &str) {
    if event["sessionId"].as_str() != Some(session) {
        return;
    }
    match event["method"].as_str().unwrap_or_default() {
        "Runtime.consoleAPICalled" => {
            let level = event["params"]["type"].as_str().unwrap_or("log");
            let text = event["params"]["args"]
                .as_array()
                .map(|args| args.iter().map(remote_text).collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            sample.push(level, "console", redact(&text));
        }
        "Runtime.exceptionThrown" => {
            let details = &event["params"]["exceptionDetails"];
            let text = details["exception"]["description"]
                .as_str()
                .or_else(|| details["text"].as_str())
                .unwrap_or("JavaScript exception");
            sample.push("error", "exception", redact(text));
        }
        _ => {}
    }
}

fn bidi_event(sample: &mut Sample, event: &Value, context: &str) {
    let params = &event["params"];
    if params["source"]["context"]
        .as_str()
        .or_else(|| params["context"].as_str())
        != Some(context)
    {
        return;
    }
    if event["method"] == "log.entryAdded" {
        let level = params["level"].as_str().unwrap_or("info");
        let kind = params["type"].as_str().unwrap_or("console");
        let text = params["text"]
            .as_str()
            .or_else(|| params["args"].as_array().map(|_| "console entry"))
            .unwrap_or("console entry");
        sample.push(level, kind, redact(text));
    }
}

async fn read(page: &mut Page, duration: Duration) -> Result<Value> {
    match &mut page.transport {
        Transport::Cdp { client, session } => {
            if super::timed(client, Some(session), "Runtime.enable", json!({}))
                .await
                .is_err()
            {
                super::timed(client, Some(session), "Runtime.disable", json!({}))
                    .await
                    .map_err(|_| anyhow::anyhow!("page.consoleCleanupUnknown"))?;
                anyhow::bail!("core.browserOperationFailed");
            }
            let start = tokio::time::Instant::now();
            let deadline = start + duration;
            let mut sample = Sample::new();
            let result = async {
                while let Some(event) = client.event_until(deadline).await? {
                    cdp_event(&mut sample, &event, session);
                    if sample.limited {
                        break;
                    }
                }
                Ok::<(), anyhow::Error>(())
            }
            .await;
            let observed = start.elapsed().as_millis() as u64;
            let cleanup = super::timed(client, Some(session), "Runtime.disable", json!({})).await;
            cleanup.map_err(|_| anyhow::anyhow!("page.consoleCleanupUnknown"))?;
            result?;
            Ok(sample.finish(duration.as_millis() as u64, observed))
        }
        Transport::Bidi { client } => client.sample_console(&page.target, duration).await,
    }
}

pub(crate) fn sample_bidi(sample: &mut Sample, event: &Value, context: &str) -> bool {
    bidi_event(sample, event, context);
    sample.limited
}
pub(crate) fn new_sample() -> Sample {
    Sample::new()
}
pub(crate) fn finish_sample(sample: Sample, requested_ms: u64, observed_ms: u64) -> Value {
    sample.finish(requested_ms, observed_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_text_is_bounded_and_known_secret_assignments_are_redacted() {
        assert_eq!(
            redact("password=SECRET token:VALUE hello"),
            "password=[redacted] token:[redacted] hello"
        );
        assert!(!redact("https://user:pass@example.test/path?token=SECRET#x").contains("pass"));
    }
    #[test]
    fn console_events_keep_only_sanitized_values() {
        let mut sample = Sample::new();
        cdp_event(
            &mut sample,
            &json!({"sessionId":"s","method":"Runtime.consoleAPICalled","params":{"type":"error","args":[{"type":"string","value":"token=TOKEN_SECRET"}]}}),
            "s",
        );
        let out = sample.finish(500, 500);
        assert_eq!(out["entries"][0]["level"], "error");
        assert!(!out.to_string().contains("TOKEN_SECRET"));
    }

    #[test]
    fn separated_auth_and_structured_secret_values_never_leave_console_samples() {
        for text in [
            "Bearer CONSOLE_AUTH_SENTINEL",
            "request Basic CONSOLE_AUTH_SENTINEL",
            "Authorization: Bearer CONSOLE_AUTH_SENTINEL",
            "Cookie: first=CONSOLE_AUTH_SENTINEL; second=CONSOLE_AUTH_SENTINEL",
            "password = CONSOLE_AUTH_SENTINEL",
            "Token: CONSOLE_AUTH_SENTINEL",
            r#"{"safe":true,"nested":{"token":"CONSOLE_AUTH_SENTINEL"}}"#,
            r#"prefix { 'password' : 'CONSOLE_AUTH_SENTINEL with spaces' }"#,
            "access_token=CONSOLE_AUTH_SENTINEL",
            "X-API-Key: CONSOLE_AUTH_SENTINEL",
        ] {
            assert!(!redact(text).contains("CONSOLE_AUTH_SENTINEL"));
        }
        assert_eq!(
            redact("basicness and bearerToken remain readable"),
            "basicness and bearerToken remain readable"
        );
    }

    #[test]
    fn native_console_events_report_utf8_entry_clipping_instead_of_complete_output() {
        let long = "界".repeat(2000);
        for firefox in [false, true] {
            let mut sample = Sample::new();
            if firefox {
                bidi_event(
                    &mut sample,
                    &json!({"method":"log.entryAdded", "params":{
                    "source":{"context":"tab-a"},"level":"info","type":"console","text":long}}),
                    "tab-a",
                );
            } else {
                cdp_event(
                    &mut sample,
                    &json!({"sessionId":"s", "method":"Runtime.consoleAPICalled",
                    "params":{"type":"log","args":[{"type":"string","value":long}]}}),
                    "s",
                );
            }
            let out = sample.finish(500, 500);
            assert_eq!(out["state"], "limited");
            let text = out["entries"][0]["text"].as_str().unwrap();
            assert!(text.len() <= 4096);
            assert_eq!(out["text_bytes"], text.len());
            assert_eq!(out["count"], text.chars().count());
        }
    }

    #[test]
    fn console_total_utf8_budget_is_exact_and_never_splits_a_codepoint() {
        let mut sample = Sample::new();
        for _ in 0..100 {
            sample.push("log", "console", "界".repeat(1300));
        }
        let out = sample.finish(500, 500);
        assert_eq!(out["state"], "limited");
        let bytes: usize = out["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["text"].as_str().unwrap().len())
            .sum();
        assert!(bytes <= MAX_TEXT);
        assert_eq!(out["text_bytes"], bytes);
        assert_eq!(out["entry_text_limit"], 4096);
    }

    #[tokio::test]
    async fn console_replay_binds_normalized_duration_and_never_reopens_the_listener() {
        use futures_util::StreamExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let value = tokio::time::timeout(Duration::from_secs(5), socket.next())
                .await
                .unwrap();
            assert!(!matches!(
                value,
                Some(Ok(tokio_tungstenite::tungstenite::Message::Text(_)))
            ));
        });
        let mut page = Page {
            target: "tab-a".into(),
            transport: Transport::Cdp {
                client: Box::new(crate::cookies::Cdp::connect(&endpoint).await.unwrap()),
                session: "s".into(),
            },
        };
        let mut grants = Grants::default();
        let grant = grants.grant("tab-a").unwrap();
        let id = grant["grant_id"].as_str().unwrap().to_owned();
        let request_id = uuid::Uuid::now_v7().to_string();
        let result = json!({"state":"observed","requested_ms":2000});
        {
            let mut record = grants.records[&id].lock().unwrap();
            record.state = "used";
            record.receipt = Some((request_id.clone(), 2000, result.clone()));
        }
        let mut body = json!({"id":"desktop","expected_run_id":uuid::Uuid::now_v7().to_string(),
            "tab_id":"tab-a","action":"read","grant_id":id,"request_id":request_id});
        assert_eq!(
            grants
                .dispatch(&mut page, &Request::parse(&body).unwrap())
                .await
                .unwrap(),
            result
        );
        body["sample_ms"] = json!(2000);
        assert_eq!(
            grants
                .dispatch(&mut page, &Request::parse(&body).unwrap())
                .await
                .unwrap(),
            result
        );
        body["sample_ms"] = json!(500);
        assert!(grants
            .dispatch(&mut page, &Request::parse(&body).unwrap())
            .await
            .is_err());
        body["sample_ms"] = json!(2000);
        body["request_id"] = json!(uuid::Uuid::now_v7().to_string());
        assert!(grants
            .dispatch(&mut page, &Request::parse(&body).unwrap())
            .await
            .is_err());
        drop(page);
        server.await.unwrap();
    }

    #[test]
    fn grants_are_exact_tab_bound_revocable_and_expire_in_run_state() {
        let mut grants = Grants::default();
        let first = grants.grant("tab-a").unwrap();
        let id = first["grant_id"].as_str().unwrap().to_owned();
        assert_eq!(grants.list("tab-b")["grants"].as_array().unwrap().len(), 0);
        assert!(grants.revoke("tab-b", &id).is_err());
        assert_eq!(grants.list("tab-a")["grants"][0]["state"], "pending");
        assert_eq!(grants.revoke("tab-a", &id).unwrap()["state"], "revoked");
        assert!(grants.revoke("tab-a", &id).is_err());

        let second = grants.grant("tab-a").unwrap();
        let second_id = second["grant_id"].as_str().unwrap();
        grants.records[second_id].lock().unwrap().expires = Instant::now() - Duration::from_secs(1);
        assert_eq!(grants.list("tab-a")["grants"][1]["state"], "expired");
        assert!(grants.records[second_id].lock().unwrap().receipt.is_none());
    }

    #[test]
    fn console_revocation_survives_discarding_a_cloned_tab_state() {
        let mut grants = Grants::default();
        let first = grants.grant("tab-a").unwrap();
        let mut selection = grants.clone();
        selection
            .revoke("tab-a", first["grant_id"].as_str().unwrap())
            .unwrap();
        drop(selection);
        assert_eq!(grants.list("tab-a")["grants"][0]["state"], "revoked");
    }

    #[tokio::test]
    async fn console_cancelled_consumption_preserves_the_original_unknown_receipt() {
        use futures_util::StreamExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}", listener.local_addr().unwrap());
        let (sent, received) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let mut sent = Some(sent);
            let mut commands = Vec::new();
            while let Some(Ok(tokio_tungstenite::tungstenite::Message::Text(text))) =
                socket.next().await
            {
                let request: Value = serde_json::from_str(&text).unwrap();
                commands.push(request["method"].as_str().unwrap().to_owned());
                if let Some(sent) = sent.take() {
                    let _ = sent.send(());
                }
            }
            commands
        });
        let mut page = Page {
            target: "tab-a".into(),
            transport: Transport::Cdp {
                client: Box::new(crate::cookies::Cdp::connect(&endpoint).await.unwrap()),
                session: "s".into(),
            },
        };
        let mut grants = Grants::default();
        let grant = grants.grant("tab-a").unwrap();
        let request = Request::parse(
            &json!({"id":"desktop", "expected_run_id":uuid::Uuid::now_v7().to_string(),
            "tab_id":"tab-a", "action":"read", "grant_id":grant["grant_id"],
            "request_id":uuid::Uuid::now_v7().to_string(), "sample_ms":500}),
        )
        .unwrap();
        let mut selection = grants.clone();
        {
            let mut reading = Box::pin(selection.dispatch(&mut page, &request));
            tokio::select! {
                result = &mut reading => panic!("Console ended before the pending enable: {result:?}"),
                result = received => result.unwrap(),
            }
        }
        drop(selection);
        let state = grants.list("tab-a")["grants"][0]["state"].clone();
        let replay = tokio::time::timeout(
            Duration::from_millis(200),
            grants.dispatch(&mut page, &request),
        )
        .await;
        drop(page);
        let commands = server.await.unwrap();
        assert_eq!(
            state, "unknown",
            "Cancelling the clone must consume the original grant"
        );
        assert_eq!(replay.unwrap().unwrap()["state"], "result_unknown");
        assert_eq!(
            commands,
            ["Runtime.enable"],
            "A receipt replay never subscribes again"
        );
    }

    #[test]
    fn console_request_rejects_paths_unconfirmed_grants_and_wrong_windows() {
        let base = json!({"id":"desktop","expected_run_id":uuid::Uuid::now_v7().to_string(),
            "tab_id":"tab-a","action":"grant","confirmed":true});
        Request::parse(&base).unwrap();
        let mut path = base.clone();
        path["path"] = json!("PRIVATE_PATH");
        assert!(Request::parse(&path).is_err());
        let mut unconfirmed = base.clone();
        unconfirmed["confirmed"] = json!(false);
        assert!(Request::parse(&unconfirmed).is_err());
        let mut read = base;
        read["action"] = json!("read");
        read.as_object_mut().unwrap().remove("confirmed");
        read["grant_id"] = json!(uuid::Uuid::now_v7().to_string());
        read["request_id"] = json!(uuid::Uuid::now_v7().to_string());
        read["sample_ms"] = json!(500);
        Request::parse(&read).unwrap();
        read["path"] = json!("PRIVATE_PATH");
        assert!(Request::parse(&read).is_err());
    }
}
