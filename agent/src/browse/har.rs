// SPDX-License-Identifier: AGPL-3.0-or-later
//! Explicit, run-local HAR capture for one exact top-level website tab.

use super::{Page, Transport};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const GRANT_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_GRANTS: usize = 20;
const MAX_REQUESTS: usize = 1000;
const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_BODY_PAIRS: usize = 32;
const MAX_HAR_BYTES: usize = 2 * 1024 * 1024;
const MAX_ENTRY_BYTES: usize = 128 * 1024;
pub(crate) const BIDI_EVENTS: &[&str] = &[
    "network.beforeRequestSent",
    "network.responseCompleted",
    "network.fetchError",
];

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fields {
    pub request_headers: bool,
    pub response_headers: bool,
    pub request_body: bool,
    pub response_body: bool,
}

impl Fields {
    fn any(self) -> bool {
        self.request_headers || self.response_headers || self.request_body || self.response_body
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    Grant {
        confirmed: bool,
        fields: Fields,
        sample_ms: Option<u64>,
    },
    List {},
    Revoke {
        grant_id: String,
    },
    Read {
        grant_id: String,
        request_id: String,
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
        let request: Self = serde_json::from_value(value.clone())
            .map_err(|_| anyhow::anyhow!("page.harArguments"))?;
        ensure!(!request.id.trim().is_empty(), "page.harArguments");
        ensure!(
            uuid::Uuid::parse_str(&request.expected_run_id).is_ok(),
            "page.harArguments"
        );
        super::tabs::validate_id(&request.tab_id)?;
        match &request.action {
            Action::Grant {
                confirmed,
                fields,
                sample_ms,
            } => {
                ensure!(*confirmed, "page.harConsent");
                ensure!(fields.any(), "page.harFields");
                ensure!(
                    (500..=5000).contains(&sample_ms.unwrap_or(2000)),
                    "page.harArguments"
                );
            }
            Action::List {} => {}
            Action::Revoke { grant_id } => {
                ensure!(uuid::Uuid::parse_str(grant_id).is_ok(), "page.harArguments")
            }
            Action::Read {
                grant_id,
                request_id,
            } => {
                ensure!(uuid::Uuid::parse_str(grant_id).is_ok(), "page.harArguments");
                ensure!(
                    uuid::Uuid::parse_str(request_id).is_ok(),
                    "page.harArguments"
                );
            }
        }
        Ok(request)
    }
}

struct Grant {
    run: String,
    tab: String,
    fields: Fields,
    sample_ms: u64,
    expires: Instant,
    expires_at_ms: i64,
    state: &'static str,
    receipt: Option<(String, Value)>,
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
        json!({"grant_id":id,"tab_id":grant.tab,"expires_at_ms":grant.expires_at_ms,"state":grant.state,
            "fields":grant.fields,"sample_ms":grant.sample_ms})
    }

    fn grant(&mut self, run: &str, tab: &str, fields: Fields, sample_ms: u64) -> Result<Value> {
        self.expire();
        ensure!(self.records.len() < MAX_GRANTS, "page.harReceiptLimit");
        let id = uuid::Uuid::now_v7().to_string();
        let expires = Instant::now() + GRANT_TTL;
        let grant = Grant {
            run: run.into(),
            tab: tab.into(),
            fields,
            sample_ms,
            expires,
            expires_at_ms: chrono::Utc::now().timestamp_millis() + GRANT_TTL.as_millis() as i64,
            state: "pending",
            receipt: None,
        };
        let result = Self::metadata(&id, &grant);
        self.records.insert(id, Arc::new(Mutex::new(grant)));
        Ok(result)
    }

    fn list(&mut self, run: &str, tab: &str) -> Value {
        self.expire();
        json!({"grants":self.records.iter().filter_map(|(id,grant)| {
            let grant = grant.lock().unwrap_or_else(|e| e.into_inner());
            (grant.run == run && grant.tab == tab).then(|| Self::metadata(id, &grant))
        }).collect::<Vec<_>>()})
    }

    fn revoke(&mut self, run: &str, tab: &str, id: &str) -> Result<Value> {
        self.expire();
        let grant = self
            .records
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("page.harMissing"))?;
        let mut grant = grant.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(grant.run == run && grant.tab == tab, "page.harMissing");
        ensure!(grant.state == "pending", "page.harSpent");
        grant.state = "revoked";
        Ok(Self::metadata(id, &grant))
    }

    pub async fn dispatch(&mut self, page: &mut Page, request: &Request) -> Result<Value> {
        match &request.action {
            Action::Grant {
                fields, sample_ms, ..
            } => self.grant(
                &request.expected_run_id,
                &request.tab_id,
                *fields,
                sample_ms.unwrap_or(2000),
            ),
            Action::List {} => Ok(self.list(&request.expected_run_id, &request.tab_id)),
            Action::Revoke { grant_id } => {
                self.revoke(&request.expected_run_id, &request.tab_id, grant_id)
            }
            Action::Read {
                grant_id,
                request_id,
            } => {
                self.expire();
                let grant = self
                    .records
                    .get(grant_id)
                    .ok_or_else(|| anyhow::anyhow!("page.harMissing"))?
                    .clone();
                let unknown = json!({"state":"result_unknown","grant_id":grant_id,
                    "notice":"The browser did not confirm capture cleanup. Inspect the exact tab before another grant."});
                let (fields, sample_ms) = {
                    let mut grant = grant.lock().unwrap_or_else(|e| e.into_inner());
                    ensure!(
                        grant.run == request.expected_run_id && grant.tab == request.tab_id,
                        "page.harMissing"
                    );
                    if let Some((original, value)) = &grant.receipt {
                        ensure!(original == request_id, "page.harSpent");
                        return Ok(value.clone());
                    }
                    ensure!(
                        grant.state == "pending" && Instant::now() < grant.expires,
                        "page.harSpent"
                    );
                    grant.state = "unknown";
                    grant.receipt = Some((request_id.clone(), unknown.clone()));
                    (grant.fields, grant.sample_ms)
                };
                let value = read(page, fields, Duration::from_millis(sample_ms)).await;
                let mut grant = grant.lock().unwrap_or_else(|e| e.into_inner());
                match value {
                    Ok(mut value) => {
                        value["grant_id"] = json!(grant_id);
                        grant.state = "used";
                        grant.receipt = Some((request_id.clone(), value.clone()));
                        Ok(value)
                    }
                    Err(error) if error.to_string() == "page.harUnsupported" => {
                        grant.state = "revoked";
                        grant.receipt = None;
                        Err(error)
                    }
                    Err(_) => Ok(unknown),
                }
            }
        }
    }
}

#[derive(Clone)]
struct Entry {
    value: Value,
    request_id: String,
    request_mime: String,
    response_mime: String,
    response_headers: Value,
    response_body_pending: bool,
    request_body_pending: bool,
    complete: bool,
    body_pair_accounted: bool,
}

pub(crate) struct Sample {
    fields: Fields,
    entries: Vec<Entry>,
    by_id: BTreeMap<String, usize>,
    bytes: usize,
    limited: bool,
    body_pairs: usize,
}

fn bounded_cdp_body(value: &Value) -> Result<Vec<u8>> {
    let text = value["body"].as_str().unwrap_or_default();
    bounded_body(text, value["base64Encoded"] == true)
}

// Keep one extra byte so both transports can detect truncation at the same limit.
pub(crate) fn bounded_body(text: &str, encoded: bool) -> Result<Vec<u8>> {
    if encoded {
        use base64::Engine;
        let encoded_limit = (MAX_BODY_BYTES + 1).div_ceil(3) * 4;
        let take = text.len().min(encoded_limit);
        let aligned = take - (take % 4);
        let decoded =
            base64::engine::general_purpose::STANDARD.decode(&text.as_bytes()[..aligned])?;
        Ok(decoded.into_iter().take(MAX_BODY_BYTES + 1).collect())
    } else {
        Ok(text
            .as_bytes()
            .iter()
            .copied()
            .take(MAX_BODY_BYTES + 1)
            .collect())
    }
}

impl Sample {
    pub(crate) fn new(fields: Fields) -> Self {
        Self {
            fields,
            entries: Vec::new(),
            by_id: BTreeMap::new(),
            bytes: 0,
            limited: false,
            body_pairs: 0,
        }
    }

    fn selected_headers(headers: &Value) -> (Vec<Value>, bool) {
        let mut output = Vec::new();
        let mut used = 0usize;
        let mut limited = false;
        if let Some(object) = headers.as_object() {
            for (name, value) in object {
                if output.len() >= 128 {
                    limited = true;
                    break;
                }
                let raw_name = name;
                let name: String = raw_name.chars().take(256).collect();
                let raw = value
                    .as_str()
                    .map(Cow::Borrowed)
                    .unwrap_or_else(|| Cow::Owned(value.to_string()));
                let take = raw.len().min(8192).min(64 * 1024 - used);
                limited |= take < raw.len() || name.len() < raw_name.len();
                let boundary = raw
                    .char_indices()
                    .take_while(|(i, _)| *i < take)
                    .map(|(i, c)| i + c.len_utf8())
                    .take_while(|end| *end <= take)
                    .last()
                    .unwrap_or(0);
                used += boundary;
                output.push(json!({"name":name,"value":raw[..boundary].to_owned()}));
                if used >= 64 * 1024 {
                    limited = true;
                    break;
                }
            }
        } else if let Some(rows) = headers.as_array() {
            for row in rows {
                if output.len() >= 128 {
                    limited = true;
                    break;
                }
                let Some(name) = row.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let raw = row
                    .get("value")
                    .and_then(Value::as_str)
                    .or_else(|| row["value"]["value"].as_str())
                    .unwrap_or_default();
                let bounded_name: String = name.chars().take(256).collect();
                let take = raw.len().min(8192).min(64 * 1024 - used);
                limited |= take < raw.len() || bounded_name.len() < name.len();
                let boundary = raw
                    .char_indices()
                    .take_while(|(i, _)| *i < take)
                    .map(|(i, c)| i + c.len_utf8())
                    .take_while(|end| *end <= take)
                    .last()
                    .unwrap_or(0);
                used += boundary;
                output.push(json!({"name":bounded_name,"value":raw[..boundary].to_owned()}));
                if used >= 64 * 1024 {
                    limited = true;
                    break;
                }
            }
        }
        (output, limited)
    }

    fn query(url: &str) -> Vec<Value> {
        reqwest::Url::parse(url)
            .ok()
            .map(|url| {
                url.query_pairs()
                    .map(|(name, value)| json!({"name":name,"value":value}))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn base_entry(id: &str, url: &str, method: &str, protocol: &str, started: String) -> Value {
        let url = if url.len() > 8192 {
            url.chars().take(8192).collect::<String>()
        } else {
            url.to_owned()
        };
        let query = Self::query(&url);
        json!({"startedDateTime":started,"time":-1,
            "request":{"method":method,"url":url,"httpVersion":protocol,"cookies":[],"headers":[],
                "queryString":query,"headersSize":-1,"bodySize":-1},
            "response":{"status":0,"statusText":"","httpVersion":protocol,"cookies":[],"headers":[],
                "content":{"size":-1,"mimeType":""},"redirectURL":"","headersSize":-1,"bodySize":-1},
            "cache":{},"timings":{"blocked":-1,"dns":-1,"connect":-1,"send":-1,"wait":-1,"receive":-1},"_fury":{"requestId":id,"outcome":"in_flight"}})
    }

    fn store_entry(&mut self, index: usize, candidate: Value) -> bool {
        let old = serde_json::to_vec(&self.entries[index].value).map_or(0, |v| v.len());
        let size = serde_json::to_vec(&candidate).map_or(MAX_ENTRY_BYTES + 1, |v| v.len());
        if size > MAX_ENTRY_BYTES
            || self.bytes.saturating_sub(old).saturating_add(size) > MAX_HAR_BYTES - 32 * 1024
        {
            self.limited = true;
            return false;
        }
        self.bytes = self.bytes.saturating_sub(old).saturating_add(size);
        self.entries[index].value = candidate;
        true
    }

    fn start(&mut self, id: &str, url: &str, method: &str, protocol: &str, request: &Value) {
        if id.is_empty() || id.len() > 256 {
            return;
        }
        if self.entries.len() >= MAX_REQUESTS {
            self.limited = true;
            return;
        }
        if url.len() > 8192 {
            self.limited = true;
            return;
        }
        let index = self.entries.len();
        let mut value = Self::base_entry(
            id,
            url,
            method,
            protocol,
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        );
        if self.fields.request_headers {
            let (headers, limited) = Self::selected_headers(&request["headers"]);
            self.limited |= limited;
            value["request"]["headers"] = json!(headers);
        }
        let mut entry = Entry {
            value,
            request_id: id.into(),
            request_mime: Self::mime(&request["headers"]),
            response_mime: String::new(),
            response_headers: json!([]),
            request_body_pending: self.fields.request_body && !matches!(method, "GET" | "HEAD"),
            response_body_pending: self.fields.response_body,
            complete: false,
            body_pair_accounted: false,
        };
        if entry.request_body_pending {
            let body = request
                .get("postData")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !body.is_empty() {
                self.add_body_to(
                    &mut entry,
                    "request",
                    body.as_bytes(),
                    request["headers"].clone(),
                );
                if entry.body_pair_accounted {
                    entry.request_body_pending = false;
                }
            }
        }
        let candidate = entry.value.clone();
        self.entries.push(entry);
        self.by_id.insert(id.into(), index);
        if !self.store_entry(index, candidate) {
            self.entries.pop();
            self.by_id.remove(id);
            self.limited = true;
        }
    }

    fn add_body_to(&mut self, entry: &mut Entry, which: &str, bytes: &[u8], headers: Value) {
        if !entry.body_pair_accounted {
            if self.body_pairs >= MAX_BODY_PAIRS {
                self.limited = true;
                return;
            }
            self.body_pairs += 1;
            entry.body_pair_accounted = true;
        }
        let len = bytes.len();
        let take = len.min(MAX_BODY_BYTES);
        let truncated = len >= MAX_BODY_BYTES;
        if truncated {
            self.limited = true;
        }
        let mime = if headers.is_null() && which == "request" {
            entry.request_mime.clone()
        } else if headers.is_null() && which == "response" {
            entry.response_mime.clone()
        } else {
            Self::mime(&headers)
        };
        let text = std::str::from_utf8(&bytes[..take]).ok();
        if which == "request" {
            entry.value["request"]["bodySize"] = json!(if truncated { -1i64 } else { len as i64 });
            entry.value["request"]["postData"] = if let Some(text) = text {
                json!({"mimeType":mime,"text":text,"_truncated":truncated})
            } else {
                use base64::Engine;
                json!({"mimeType":mime,"text":base64::engine::general_purpose::STANDARD.encode(&bytes[..take]),"encoding":"base64","_truncated":truncated})
            };
        } else {
            entry.value["response"]["bodySize"] = json!(if truncated { -1i64 } else { len as i64 });
            entry.value["response"]["content"]["size"] =
                json!(if truncated { -1i64 } else { len as i64 });
            entry.value["response"]["content"]["mimeType"] = json!(mime);
            let body_text = if let Some(text) = text {
                text.to_owned()
            } else {
                use base64::Engine;
                entry.value["response"]["content"]["encoding"] = json!("base64");
                base64::engine::general_purpose::STANDARD.encode(&bytes[..take])
            };
            entry.value["response"]["content"]["text"] = json!(body_text);
            if truncated {
                entry.value["response"]["content"]["_truncated"] = json!(true);
            }
        }
    }

    fn mime(headers: &Value) -> String {
        headers
            .as_object()
            .and_then(|headers| {
                headers
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            })
            .and_then(|(_, value)| value.as_str())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(256)
            .collect()
    }

    fn response(&mut self, id: &str, response: &Value) {
        let Some(index) = self.by_id.get(id).copied() else {
            return;
        };
        let mut entry = self.entries[index].clone();
        entry.value["response"]["status"] = response.get("status").cloned().unwrap_or(json!(0));
        let status_text = response
            .get("statusText")
            .and_then(Value::as_str)
            .unwrap_or("");
        if status_text.len() > 512 {
            self.limited = true;
        }
        entry.value["response"]["statusText"] =
            json!(status_text.chars().take(512).collect::<String>());
        entry.value["response"]["httpVersion"] =
            response.get("protocol").cloned().unwrap_or(json!(""));
        let headers = response.get("headers").cloned().unwrap_or(json!({}));
        entry.response_mime = response
            .get("mimeType")
            .and_then(Value::as_str)
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_owned();
        entry.response_headers = if self.fields.response_body {
            json!({"content-type":entry.response_mime})
        } else {
            Value::Null
        };
        if self.fields.response_headers {
            let (selected, limited) = Self::selected_headers(&headers);
            self.limited |= limited;
            entry.value["response"]["headers"] = json!(selected);
        }
        let mime = response
            .get("mimeType")
            .and_then(Value::as_str)
            .map(|v| v.split(';').next().unwrap_or("").trim())
            .unwrap_or("");
        entry.value["response"]["content"]["mimeType"] = json!(mime);
        if self.fields.response_body {
            entry.response_body_pending = true;
        }
        if self.store_entry(index, entry.value.clone()) {
            self.entries[index] = entry;
        }
    }

    fn end(&mut self, id: &str, outcome: &str) {
        let Some(index) = self.by_id.get(id).copied() else {
            return;
        };
        let mut candidate = self.entries[index].value.clone();
        candidate["_fury"]["outcome"] = json!(outcome);
        if self.store_entry(index, candidate) {
            self.entries[index].complete = outcome == "completed";
        }
    }

    pub fn cdp(&mut self, event: &Value, session: &str, frame: &str) {
        if event["sessionId"].as_str() != Some(session) {
            return;
        }
        let params = &event["params"];
        let id = params["requestId"].as_str().unwrap_or_default();
        match event["method"].as_str().unwrap_or_default() {
            "Network.requestWillBeSent" if params["frameId"].as_str() == Some(frame) => {
                if params.get("redirectResponse").is_some() {
                    self.response(id, &params["redirectResponse"]);
                    self.end(id, "completed");
                }
                if params.get("redirectResponse").is_some()
                    && (self.fields.request_body || self.fields.response_body)
                {
                    self.limited = true;
                }
                self.start(
                    id,
                    params["request"]["url"].as_str().unwrap_or_default(),
                    params["request"]["method"].as_str().unwrap_or("GET"),
                    "",
                    &params["request"],
                );
            }
            "Network.responseReceived" => self.response(id, &params["response"]),
            "Network.loadingFinished" => self.end(id, "completed"),
            "Network.loadingFailed" => self.end(
                id,
                if params["canceled"] == true {
                    "cancelled"
                } else {
                    "failed"
                },
            ),
            _ => {}
        }
    }

    pub(crate) fn bidi(&mut self, event: &Value, context: &str) {
        let params = &event["params"];
        if params["context"].as_str() != Some(context) {
            return;
        }
        let request = &params["request"];
        let id = request["request"].as_str().unwrap_or_default();
        match event["method"].as_str().unwrap_or_default() {
            "network.beforeRequestSent" => self.start(
                id,
                request["url"].as_str().unwrap_or_default(),
                request["method"].as_str().unwrap_or("GET"),
                "",
                request,
            ),
            "network.responseCompleted" => {
                self.response(id, &params["response"]);
                self.end(id, "completed");
            }
            "network.fetchError" => self.end(id, "failed"),
            _ => {}
        }
    }

    pub(crate) fn pending_request_bodies(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.request_body_pending)
            .map(|e| e.request_id.clone())
            .take(MAX_BODY_PAIRS + 1)
            .collect()
    }

    pub(crate) fn pending_response_bodies(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.response_body_pending && e.complete)
            .map(|e| e.request_id.clone())
            .take(MAX_BODY_PAIRS + 1)
            .collect()
    }

    pub(crate) fn mark_limited(&mut self) {
        self.limited = true;
    }
    pub(crate) fn is_limited(&self) -> bool {
        self.limited
    }
    pub(crate) fn response_headers(&self, id: &str) -> Value {
        self.by_id
            .get(id)
            .map(|index| self.entries[*index].response_headers.clone())
            .unwrap_or(Value::Null)
    }

    pub(crate) fn attach_request_body(&mut self, id: &str, bytes: &[u8]) {
        let Some(index) = self.by_id.get(id).copied() else {
            return;
        };
        let mut entry = self.entries[index].clone();
        self.add_body_to(&mut entry, "request", bytes, Value::Null);
        if entry.body_pair_accounted {
            entry.request_body_pending = false;
        }
        if self.store_entry(index, entry.value.clone()) {
            self.entries[index] = entry;
        }
    }

    pub(crate) fn attach_response_body(&mut self, id: &str, bytes: &[u8], headers: Value) {
        let Some(index) = self.by_id.get(id).copied() else {
            return;
        };
        let mut entry = self.entries[index].clone();
        self.add_body_to(
            &mut entry,
            "response",
            bytes,
            if headers.is_null() {
                Value::Null
            } else {
                headers
            },
        );
        if entry.body_pair_accounted {
            entry.response_body_pending = false;
        }
        if self.store_entry(index, entry.value.clone()) {
            self.entries[index] = entry;
        }
    }

    pub(crate) fn mark_body_missing(&mut self, id: &str, which: &str) {
        let Some(index) = self.by_id.get(id).copied() else {
            return;
        };
        let mut entry = self.entries[index].clone();
        if which == "request" {
            entry.request_body_pending = false;
            entry.value["request"]["bodySize"] = json!(-1);
            entry.value["request"]["postData"] =
                json!({"mimeType":entry.request_mime,"_omitted":true,"_truncated":true});
        } else {
            entry.response_body_pending = false;
            entry.value["response"]["bodySize"] = json!(-1);
            entry.value["response"]["content"]["size"] = json!(-1);
            entry.value["response"]["content"]["_omitted"] = json!(true);
            entry.value["response"]["content"]["_truncated"] = json!(true);
        }
        self.limited = true;
        if self.store_entry(index, entry.value.clone()) {
            self.entries[index] = entry;
        }
    }

    pub(crate) fn finish(self, requested_ms: u64, observed_ms: u64) -> Value {
        let mut this = self;
        let pending = this
            .entries
            .iter()
            .flat_map(|entry| {
                [
                    entry
                        .request_body_pending
                        .then(|| (entry.request_id.clone(), "request")),
                    entry
                        .response_body_pending
                        .then(|| (entry.request_id.clone(), "response")),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        for (id, which) in pending {
            this.mark_body_missing(&id, which);
        }
        let had_entries = !this.entries.is_empty();
        let mut limited = this.limited;
        let entries = this
            .entries
            .into_iter()
            .map(|entry| entry.value)
            .collect::<Vec<_>>();
        let mut archive = json!({"log":{"version":"1.2","creator":{"name":"Fury","version":env!("CARGO_PKG_VERSION")},
            "browser":{"name":"Fury","version":"unknown"},"pages":[],"entries":entries,
            "_fury":{"state":"complete","requested_ms":requested_ms,"observed_ms":observed_ms,
                "request_limit":MAX_REQUESTS,"body_entry_limit":MAX_BODY_PAIRS,"body_byte_limit":MAX_BODY_BYTES,
                "archive_byte_limit":MAX_HAR_BYTES,"fields":this.fields}}});
        while serde_json::to_vec(&archive).map_or(usize::MAX, |v| v.len()) > MAX_HAR_BYTES {
            let Some(entries) = archive["log"]["entries"].as_array_mut() else {
                break;
            };
            if entries.pop().is_none() {
                break;
            }
            limited = true;
        }
        archive["log"]["_fury"]["state"] = json!(if limited {
            "partial"
        } else if !had_entries {
            "no_activity"
        } else {
            "complete"
        });
        archive
    }
}

pub(super) async fn read(page: &mut Page, fields: Fields, duration: Duration) -> Result<Value> {
    match &mut page.transport {
        Transport::Cdp { client, session } => {
            let tree = super::timed(client, Some(session), "Page.getFrameTree", json!({})).await?;
            let frame = tree["frameTree"]["frame"]["id"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("page.tabMissing"))?
                .to_owned();
            let enabled = super::timed(client, Some(session), "Network.enable", json!({
                "maxTotalBufferSize":MAX_HAR_BYTES,"maxResourceBufferSize":MAX_BODY_BYTES,"maxPostDataSize":MAX_BODY_BYTES
            })).await;
            if enabled.is_err() {
                super::timed(client, Some(session), "Network.disable", json!({}))
                    .await
                    .map_err(|_| anyhow::anyhow!("page.harCleanupUnknown"))?;
                anyhow::bail!("page.harUnsupported");
            }
            let start = tokio::time::Instant::now();
            let deadline = start + duration;
            let mut sample = Sample::new(fields);
            let observed = async {
                while let Some(event) = client.event_until(deadline).await? {
                    sample.cdp(&event, session, &frame);
                    if sample.limited {
                        break;
                    }
                }
                Ok::<u64, anyhow::Error>(start.elapsed().as_millis() as u64)
            }
            .await;
            if observed.is_ok() && fields.response_body {
                let pending = sample
                    .entries
                    .iter()
                    .filter(|e| e.complete && e.response_body_pending)
                    .map(|e| e.request_id.clone())
                    .take(MAX_BODY_PAIRS)
                    .collect::<Vec<_>>();
                let body_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                for id in pending {
                    match tokio::time::timeout_at(
                        body_deadline,
                        super::timed(
                            client,
                            Some(session),
                            "Network.getResponseBody",
                            json!({"requestId":id}),
                        ),
                    )
                    .await
                    {
                        Ok(Ok(result)) => match bounded_cdp_body(&result) {
                            Ok(body) => {
                                let headers = sample
                                    .by_id
                                    .get(&id)
                                    .map(|index| {
                                        sample.entries[*index].value["response"]["headers"].clone()
                                    })
                                    .unwrap_or(json!([]));
                                sample.attach_response_body(&id, &body, headers);
                            }
                            Err(_) => sample.mark_body_missing(&id, "response"),
                        },
                        _ => sample.mark_body_missing(&id, "response"),
                    }
                }
            }
            let cleanup = super::timed(client, Some(session), "Network.disable", json!({})).await;
            cleanup.map_err(|_| anyhow::anyhow!("page.harCleanupUnknown"))?;
            let observed = observed.map_err(|_| anyhow::anyhow!("page.harInterrupted"))?;
            super::timed(client, Some(session), "Page.getFrameTree", json!({}))
                .await
                .map_err(|_| anyhow::anyhow!("page.tabMissing"))?;
            Ok(sample.finish(duration.as_millis() as u64, observed))
        }
        Transport::Bidi { client } => client.sample_har(&page.target, duration, fields).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fields() -> Fields {
        Fields {
            request_headers: true,
            response_headers: false,
            request_body: true,
            response_body: false,
        }
    }
    #[test]
    fn exact_grant_arguments_and_selected_fields_are_required() {
        let good = json!({"id":"p","expected_run_id":uuid::Uuid::now_v7().to_string(),"tab_id":"t","action":"grant","confirmed":true,"fields":{"request_headers":true,"response_headers":false,"request_body":false,"response_body":false}});
        Request::parse(&good).unwrap();
        for patch in [
            json!({"confirmed":false}),
            json!({"extra":"x"}),
            json!({"fields":{"request_headers":true}}),
        ] {
            let mut value = good.clone();
            for (k, v) in patch.as_object().unwrap() {
                value[k] = v.clone();
            }
            assert!(Request::parse(&value).is_err());
        }
    }
    #[test]
    fn only_selected_fields_survive_and_archive_limits_are_visible() {
        let mut sample = Sample::new(fields());
        sample.start(
            "r",
            "https://example.test/path?token=PRIVATE",
            "POST",
            "HTTP/2",
            &json!({"headers":{"Authorization":"HEADER_PRIVATE"},"postData":"BODY_PRIVATE"}),
        );
        sample.response("r",&json!({"status":200,"headers":{"Set-Cookie":"COOKIE_PRIVATE"},"mimeType":"text/plain"}));
        sample.end("r", "completed");
        let archive = sample.finish(2000, 2000);
        let text = archive.to_string();
        assert!(text.contains("token=PRIVATE"));
        assert!(text.contains("HEADER_PRIVATE"));
        assert!(text.contains("BODY_PRIVATE"));
        assert!(!text.contains("COOKIE_PRIVATE"));
        assert!(!text.contains("partial"));
    }
    #[test]
    fn raw_and_encoded_bodies_preserve_the_same_overflow_byte() {
        use base64::Engine;
        for length in [0, MAX_BODY_BYTES, MAX_BODY_BYTES + 1, MAX_BODY_BYTES * 2] {
            let text = "a".repeat(length);
            let encoded = base64::engine::general_purpose::STANDARD.encode(&text);
            let expected = &text.as_bytes()[..length.min(MAX_BODY_BYTES + 1)];
            assert_eq!(bounded_body(&text, false).unwrap(), expected);
            assert_eq!(bounded_body(&encoded, true).unwrap(), expected);
        }
        assert!(bounded_body("!!!!", true).is_err());
    }

    #[test]
    fn body_and_archive_sizes_are_capped_without_invalid_json() {
        let mut sample = Sample::new(Fields {
            request_headers: false,
            response_headers: false,
            request_body: false,
            response_body: true,
        });
        sample.start("r", "https://example.test/", "GET", "HTTP/2", &json!({}));
        sample.response(
            "r",
            &json!({"status":200,"headers":{"content-type":"text/plain"},"mimeType":"text/plain"}),
        );
        sample.end("r", "completed");
        sample.attach_response_body(
            "r",
            &vec![b'a'; MAX_BODY_BYTES + 1],
            json!({"content-type":"text/plain"}),
        );
        let archive = sample.finish(2000, 2000);
        assert_eq!(archive["log"]["_fury"]["state"], "partial");
        assert!(serde_json::to_vec(&archive).unwrap().len() <= MAX_HAR_BYTES);
        assert!(
            archive["log"]["entries"][0]["response"]["content"]["text"]
                .as_str()
                .unwrap()
                .len()
                <= MAX_BODY_BYTES
        );
        assert_eq!(archive["log"]["entries"][0]["response"]["bodySize"], -1);
        assert_eq!(
            archive["log"]["entries"][0]["response"]["content"]["_truncated"],
            true
        );
    }

    #[test]
    fn requested_body_missing_at_window_end_is_explicitly_omitted() {
        let mut sample = Sample::new(Fields {
            request_headers: false,
            response_headers: false,
            request_body: false,
            response_body: true,
        });
        sample.start("pending", "https://example.test/", "GET", "", &json!({}));
        sample.response("pending", &json!({"status":200,"mimeType":"text/plain"}));
        let archive = sample.finish(500, 500);
        assert_eq!(archive["log"]["_fury"]["state"], "partial");
        assert_eq!(
            archive["log"]["entries"][0]["response"]["content"]["_omitted"],
            true
        );
        assert_eq!(
            archive["log"]["entries"][0]["response"]["content"]["size"],
            -1
        );
    }

    #[test]
    fn har_revocation_survives_discarding_a_cloned_tab_state() {
        let mut grants = Grants::default();
        let first = grants.grant("run-a", "tab-a", fields(), 2000).unwrap();
        let mut selection = grants.clone();
        selection
            .revoke("run-a", "tab-a", first["grant_id"].as_str().unwrap())
            .unwrap();
        drop(selection);
        assert_eq!(
            grants.list("run-a", "tab-a")["grants"][0]["state"],
            "revoked"
        );
    }

    #[tokio::test]
    async fn har_cancelled_consumption_preserves_the_original_unknown_receipt() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}", listener.local_addr().unwrap());
        let (sent, received) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let mut sent = Some(sent);
            let mut commands = Vec::new();
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                let method = request["method"].as_str().unwrap();
                commands.push(method.to_owned());
                if method == "Page.getFrameTree" {
                    socket
                        .send(Message::Text(
                            json!({"id":request["id"], "sessionId":"s",
                        "result":{"frameTree":{"frame":{"id":"top"}}}})
                            .to_string(),
                        ))
                        .await
                        .unwrap();
                } else if let Some(sent) = sent.take() {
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
        let run = uuid::Uuid::now_v7().to_string();
        let grant = grants.grant(&run, "tab-a", fields(), 500).unwrap();
        let request = Request::parse(&json!({"id":"desktop", "expected_run_id":run,
            "tab_id":"tab-a", "action":"read", "grant_id":grant["grant_id"],
            "request_id":uuid::Uuid::now_v7().to_string()}))
        .unwrap();
        let mut selection = grants.clone();
        {
            let mut reading = Box::pin(selection.dispatch(&mut page, &request));
            tokio::select! {
                result = &mut reading => panic!("HAR ended before the pending enable: {result:?}"),
                result = received => result.unwrap(),
            }
        }
        drop(selection);
        let state = grants.list(&run, "tab-a")["grants"][0]["state"].clone();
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
            ["Page.getFrameTree", "Network.enable"],
            "A receipt replay never captures again"
        );
    }
    #[test]
    fn grants_bind_run_tab_fields_and_revoke_only_pending_capture() {
        let mut grants = Grants::default();
        let first = grants.grant("run-a", "tab-a", fields(), 2000).unwrap();
        let id = first["grant_id"].as_str().unwrap();
        assert_eq!(
            grants.list("run-b", "tab-a")["grants"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            grants.list("run-a", "tab-b")["grants"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            grants.list("run-a", "tab-a")["grants"][0]["fields"]["request_body"],
            true
        );
        assert!(grants.revoke("run-b", "tab-a", id).is_err());
        assert_eq!(
            grants.revoke("run-a", "tab-a", id).unwrap()["state"],
            "revoked"
        );
        assert!(grants.revoke("run-a", "tab-a", id).is_err());
    }
}
