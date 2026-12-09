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
    time::{Duration, Instant},
};

const GRANT_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_GRANTS: usize = 20;
const MAX_ENTRIES: usize = 200;
const MAX_TEXT: usize = 100_000;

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

#[derive(Clone)]
struct Grant {
    tab: String,
    expires: Instant,
    expires_at_ms: i64,
    state: &'static str,
    receipt: Option<(String, Value)>,
}

#[derive(Clone, Default)]
pub(crate) struct Grants {
    records: BTreeMap<String, Grant>,
}

impl Grants {
    fn expire(&mut self) {
        let now = Instant::now();
        for grant in self.records.values_mut() {
            if now >= grant.expires {
                if grant.state == "pending" || grant.state == "used" || grant.state == "unknown" {
                    grant.state = "expired";
                    grant.receipt = None;
                }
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
        self.records.insert(id, grant);
        Ok(result)
    }

    pub fn list(&mut self, tab: &str) -> Value {
        self.expire();
        json!({"grants":self.records.iter().filter(|(_,grant)|grant.tab == tab).map(|(id,grant)|Self::metadata(id,grant)).collect::<Vec<_>>()})
    }

    pub fn revoke(&mut self, tab: &str, id: &str) -> Result<Value> {
        self.expire();
        let grant = self
            .records
            .get_mut(id)
            .ok_or_else(|| anyhow::anyhow!("page.consoleMissing"))?;
        ensure!(grant.tab == tab, "page.consoleMissing");
        ensure!(grant.state == "pending", "page.consoleSpent");
        grant.state = "revoked";
        Ok(Self::metadata(id, grant))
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
                let grant = self
                    .records
                    .get_mut(grant_id)
                    .ok_or_else(|| anyhow::anyhow!("page.consoleMissing"))?;
                ensure!(grant.tab == request.tab_id, "page.consoleMissing");
                if let Some((original, value)) = &grant.receipt {
                    ensure!(original == request_id, "page.consoleSpent");
                    return Ok(value.clone());
                }
                ensure!(grant.state == "pending", "page.consoleSpent");
                ensure!(Instant::now() < grant.expires, "page.consoleExpired");
                grant.state = "reading";
                let value = read(page, Duration::from_millis(sample_ms.unwrap_or(2000))).await;
                match value {
                    Ok(mut value) => {
                        value["grant_id"] = json!(grant_id);
                        grant.state = "used";
                        grant.receipt = Some((request_id.clone(), value.clone()));
                        Ok(value)
                    }
                    Err(_) => {
                        grant.state = "unknown";
                        let value = json!({"state":"result_unknown","grant_id":grant_id,"notice":"The browser did not confirm console subscription cleanup. Review the tab before creating another desktop grant."});
                        grant.receipt = Some((request_id.clone(), value.clone()));
                        Ok(value)
                    }
                }
            }
        }
    }
}

pub(crate) struct Sample {
    entries: Vec<Value>,
    chars: usize,
    limited: bool,
}

impl Sample {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            chars: 0,
            limited: false,
        }
    }

    fn push(&mut self, level: &str, kind: &str, text: String) {
        if self.entries.len() >= MAX_ENTRIES || self.chars >= MAX_TEXT {
            self.limited = true;
            return;
        }
        let remaining = MAX_TEXT - self.chars;
        let text: String = text.chars().take(remaining.min(4096)).collect();
        self.chars += text.chars().count();
        self.entries
            .push(json!({"level":level,"kind":kind,"text":text}));
        if self.chars >= MAX_TEXT {
            self.limited = true;
        }
    }

    fn finish(self, requested_ms: u64, observed_ms: u64) -> Value {
        json!({
            "state": if self.limited {"limited"} else if self.entries.is_empty() {"no_activity"} else {"observed"},
            "requested_ms":requested_ms,"observed_ms":observed_ms,"entries":self.entries,
            "count":self.chars,"entry_limit":MAX_ENTRIES,"text_limit":MAX_TEXT,
            "notice":"Console text is sensitive page output. This sample is redacted and shared with the assistant model only after the desktop grant. No Runtime or log listener is left enabled."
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
    ];
    let mut words = Vec::new();
    for word in out.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        if lower.starts_with("bearer ") || lower.starts_with("basic ") {
            words.push(format!(
                "{} [redacted]",
                word.split_whitespace().next().unwrap_or("token")
            ));
        } else if sensitive.iter().any(|key| {
            lower.starts_with(&format!("{key}=")) || lower.starts_with(&format!("{key}:"))
        }) {
            let marker = word.find(['=', ':']).unwrap_or(word.len());
            words.push(format!("{}[redacted]", &word[..marker + 1]));
        } else if let Some(start) = word.find("https://").or_else(|| word.find("http://")) {
            let (prefix, raw) = word.split_at(start);
            let suffix_start = raw
                .find(|ch: char| matches!(ch, ')' | ']' | '}' | ',' | ';' | '"' | '\''))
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
    words.join(" ").chars().take(4096).collect()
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
        .chars()
        .take(4096)
        .collect()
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
        grants.records.get_mut(second_id).unwrap().expires =
            Instant::now() - Duration::from_secs(1);
        assert_eq!(grants.list("tab-a")["grants"][1]["state"], "expired");
        assert!(grants.records.get(second_id).unwrap().receipt.is_none());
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
