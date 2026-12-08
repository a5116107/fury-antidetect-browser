// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bounded passive metadata for one existing top-level website tab.
use super::{timed, Page, Transport};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;

const MAX_REQUESTS: usize = 1000;
pub(crate) const BIDI_EVENTS: &[&str] = &[
    "network.beforeRequestSent",
    "network.responseCompleted",
    "network.fetchError",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    id: String,
    expected_run_id: String,
    tab_id: String,
    sample_ms: Option<u64>,
}
impl Request {
    pub fn parse(value: &Value) -> Result<Self> {
        ensure!(
            value.get("sample_ms").is_none_or(|value| value.is_u64()),
            "page.networkArguments"
        );
        let request: Self = serde_json::from_value(value.clone())
            .map_err(|_| anyhow::anyhow!("page.networkArguments"))?;
        ensure!(
            !request.id.trim().is_empty()
                && uuid::Uuid::parse_str(&request.expected_run_id).is_ok(),
            "page.networkArguments"
        );
        super::tabs::validate_id(&request.tab_id)?;
        ensure!(
            (500..=5000).contains(&request.sample_ms.unwrap_or(2000)),
            "page.networkArguments"
        );
        Ok(request)
    }
    fn duration(&self) -> Duration {
        Duration::from_millis(self.sample_ms.unwrap_or(2000))
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GroupKey {
    origin: String,
    method: &'static str,
    resource_type: &'static str,
    status: Option<u16>,
}
struct Entry {
    key: GroupKey,
    outcome: &'static str,
}

/// No raw event/URL/header/body/error text survives ingestion. Retaining ended
/// entries until finish also bounds both aggregation and in-flight identity.
pub(crate) struct Sample {
    entries: BTreeMap<(String, u64), Entry>,
    count: usize,
    pub limited: bool,
}
impl Sample {
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            count: 0,
            limited: false,
        }
    }
    fn start(&mut self, id: &str, hop: u64, url: &str, method: &str, resource: &str) {
        if id.is_empty() || id.len() > 256 || self.entries.contains_key(&(id.into(), hop)) {
            return;
        }
        let Ok(url) = reqwest::Url::parse(url) else {
            return;
        };
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return;
        }
        if url.host_str().is_some_and(|host| host.len() > 253) {
            self.limited = true;
            return;
        }
        if self.count == MAX_REQUESTS {
            self.limited = true;
            return;
        }
        self.entries.insert(
            (id.into(), hop),
            Entry {
                key: GroupKey {
                    origin: url.origin().ascii_serialization(),
                    method: match method {
                        "GET" => "GET",
                        "POST" => "POST",
                        "PUT" => "PUT",
                        "PATCH" => "PATCH",
                        "DELETE" => "DELETE",
                        "HEAD" => "HEAD",
                        "OPTIONS" => "OPTIONS",
                        _ => "OTHER",
                    },
                    resource_type: match resource {
                        "Document" | "document" => "document",
                        "Script" | "script" => "script",
                        "Stylesheet" | "style" => "style",
                        "Image" | "image" => "image",
                        "Media" | "audio" | "video" => "media",
                        "Font" | "font" => "font",
                        "" | "XHR" | "Fetch" | "fetch" | "xmlhttprequest" => "fetch",
                        _ => "other",
                    },
                    status: None,
                },
                outcome: "in_flight",
            },
        );
        self.count += 1;
    }
    fn response(&mut self, id: &str, hop: u64, status: &Value, outcome: Option<&'static str>) {
        if let Some(entry) = self.entries.get_mut(&(id.into(), hop)) {
            entry.key.status = status
                .as_f64()
                .filter(|code| code.fract() == 0.0 && (100.0..=599.0).contains(code))
                .map(|code| code as u16);
            if let Some(outcome) = outcome {
                entry.outcome = outcome;
            }
        }
    }
    fn end(&mut self, id: &str, hop: u64, outcome: &'static str) {
        if let Some(entry) = self.entries.get_mut(&(id.into(), hop)) {
            entry.outcome = outcome;
        }
    }
    pub fn cdp(&mut self, event: &Value, session: &str, frame: &str) {
        if event["sessionId"].as_str() != Some(session) {
            return;
        }
        let params = &event["params"];
        let id = params["requestId"].as_str().unwrap_or_default();
        if id.is_empty() || id.len() > 256 {
            return;
        }
        // CDP reuses the request id at redirects; keep each hop, but do not
        // store the redirect URL or its response payload.
        let hop = self
            .entries
            .range((id.into(), 0)..=(id.into(), u64::MAX))
            .next_back()
            .map(|((_, hop), _)| *hop)
            .unwrap_or(0);
        match event["method"].as_str().unwrap_or_default() {
            "Network.requestWillBeSent" if params["frameId"].as_str() == Some(frame) => {
                let redirect = params
                    .get("redirectResponse")
                    .filter(|value| value.is_object());
                if let Some(response) = redirect {
                    self.response(id, hop, &response["status"], Some("completed"));
                }
                self.start(
                    id,
                    if redirect.is_some() { hop + 1 } else { hop },
                    params["request"]["url"].as_str().unwrap_or_default(),
                    params["request"]["method"].as_str().unwrap_or_default(),
                    params["type"].as_str().unwrap_or_default(),
                );
            }
            "Network.responseReceived" => {
                self.response(id, hop, &params["response"]["status"], None)
            }
            "Network.loadingFinished" => self.end(id, hop, "completed"),
            "Network.loadingFailed" => self.end(
                id,
                hop,
                if params["canceled"] == true {
                    "cancelled"
                } else {
                    "failed"
                },
            ),
            _ => {}
        }
    }
    pub fn bidi(&mut self, event: &Value, context: &str) {
        let params = &event["params"];
        if params["context"].as_str() != Some(context) {
            return;
        }
        let id = params["request"]["request"].as_str().unwrap_or_default();
        if id.is_empty() || id.len() > 256 {
            return;
        }
        let hop = params["redirectCount"].as_u64().unwrap_or(0);
        match event["method"].as_str().unwrap_or_default() {
            "network.beforeRequestSent" => self.start(
                id,
                hop,
                params["request"]["url"].as_str().unwrap_or_default(),
                params["request"]["method"].as_str().unwrap_or_default(),
                params["request"]["destination"]
                    .as_str()
                    .unwrap_or("unknown"),
            ),
            "network.responseCompleted" => {
                self.response(id, hop, &params["response"]["status"], Some("completed"))
            }
            "network.fetchError" => self.end(id, hop, "failed"),
            _ => {}
        }
    }
    pub fn finish(self, requested_ms: u64, observed_ms: u64) -> Value {
        let mut groups: BTreeMap<GroupKey, BTreeMap<&str, usize>> = BTreeMap::new();
        let mut totals = BTreeMap::from([
            ("completed", 0),
            ("failed", 0),
            ("cancelled", 0),
            ("in_flight", 0),
        ]);
        for entry in self.entries.into_values() {
            *groups
                .entry(entry.key)
                .or_default()
                .entry(entry.outcome)
                .or_default() += 1;
            *totals.get_mut(entry.outcome).unwrap() += 1;
        }
        let rows: Vec<Value> = groups.into_iter().map(|(key, counts)| json!({
            "origin":key.origin,"method":key.method,"resource_type":key.resource_type,"status":key.status,
            "requests":counts.values().sum::<usize>(),"completed":counts.get("completed").copied().unwrap_or(0),
            "failed":counts.get("failed").copied().unwrap_or(0),"cancelled":counts.get("cancelled").copied().unwrap_or(0),
            "in_flight":counts.get("in_flight").copied().unwrap_or(0)
        })).collect();
        json!({
            "state":if self.limited {"limited"} else if self.count == 0 {"no_activity"} else {"observed"},
            "requested_ms":requested_ms,"observed_ms":observed_ms,"request_limit":MAX_REQUESTS,
            "requests":self.count,"totals":totals,"groups":rows,
            "scope":"top_level_requests_started_during_sample",
            "notice":"Partial observation, not a proxy health verdict. HTTP errors are responses; failed is a native fetch/transport error (Firefox may include cancellation). In-flight means unfinished at the end of this window, not a timeout. URL paths, headers, cookies, bodies and error text are omitted."
        })
    }
}

pub(super) async fn read(page: &mut Page, request: &Request) -> Result<Value> {
    match &mut page.transport {
        Transport::Bidi { client } => {
            client
                .sample_network(&page.target, request.duration())
                .await
        }
        Transport::Cdp { client, session } => {
            let tree = timed(client, Some(session), "Page.getFrameTree", json!({})).await?;
            let frame = tree["frameTree"]["frame"]["id"]
                .as_str()
                .context("page.tabMissing")?
                .to_owned();
            timed(
                client,
                Some(session),
                "Network.enable",
                json!({
                    "maxTotalBufferSize":0,"maxResourceBufferSize":0,"maxPostDataSize":0
                }),
            )
            .await?;
            let start = tokio::time::Instant::now();
            let deadline = start + request.duration();
            let mut sample = Sample::new();
            let result = async {
                while let Some(event) = client.event_until(deadline).await? {
                    sample.cdp(&event, session, &frame);
                    if sample.limited {
                        break;
                    }
                }
                let observed = start.elapsed().as_millis() as u64;
                // Exact target still exists; never turn a closed tab into an
                // empty successful sample from another page.
                timed(client, Some(session), "Page.getFrameTree", json!({})).await?;
                Ok::<_, anyhow::Error>(observed)
            }
            .await;
            let cleanup = timed(client, Some(session), "Network.disable", json!({})).await;
            cleanup.map_err(|_| anyhow::anyhow!("page.networkCleanupUnknown"))?;
            let observed = result.map_err(|_| anyhow::anyhow!("page.networkInterrupted"))?;
            Ok(sample.finish(request.duration().as_millis() as u64, observed))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> Value {
        json!({"id":"p","expected_run_id":uuid::Uuid::now_v7().to_string(),"tab_id":"t"})
    }
    #[test]
    fn network_inputs_are_exact_bounded_and_path_free() {
        Request::parse(&request()).unwrap();
        for value in [json!(0), json!(499), json!(5001), json!("2000"), json!(1.5)] {
            let mut input = request();
            input["sample_ms"] = value;
            assert!(Request::parse(&input).is_err());
        }
        for field in ["id", "expected_run_id", "tab_id"] {
            let mut input = request();
            input.as_object_mut().unwrap().remove(field);
            assert!(Request::parse(&input).is_err());
        }
        let mut input = request();
        input["url"] = json!("https://other.test");
        assert!(Request::parse(&input).is_err());
    }
    #[test]
    fn cdp_summarizes_only_exact_top_level_metadata_and_redirect_hops() {
        let mut sample = Sample::new();
        let start = json!({"sessionId":"s","method":"Network.requestWillBeSent","params":{
            "requestId":"one","frameId":"frame","type":"Fetch","request":{
                "url":"https://user:NETWORK_SECRET@example.test/NETWORK_PATH?NETWORK_QUERY#NETWORK_FRAGMENT",
                "method":"POST","postData":"NETWORK_BODY","headers":{"Authorization":"NETWORK_AUTH"}}
        }});
        for (session, frame) in [("other", "frame"), ("s", "child")] {
            let mut ignored = start.clone();
            ignored["sessionId"] = json!(session);
            ignored["params"]["frameId"] = json!(frame);
            sample.cdp(&ignored, "s", "frame");
        }
        assert_eq!(sample.count, 0);
        sample.cdp(&start, "s", "frame");
        let mut redirect = start.clone();
        redirect["params"]["redirectResponse"] = json!({"status":302});
        sample.cdp(&redirect, "s", "frame");
        sample.cdp(&json!({"sessionId":"s","method":"Network.responseReceived","params":{"requestId":"one","response":{"status":503.0}}}),"s","frame");
        sample.cdp(&json!({"sessionId":"s","method":"Network.loadingFinished","params":{"requestId":"one"}}),"s","frame");
        let output = sample.finish(2000, 2000);
        assert_eq!(output["requests"], 2);
        assert_eq!(output["totals"]["completed"], 2);
        assert_eq!(output["groups"][0]["origin"], "https://example.test");
        assert_eq!(output["groups"][0]["status"], 302);
        assert_eq!(output["groups"][1]["status"], 503);
        assert!(!output.to_string().contains("NETWORK_"));
    }
    #[test]
    fn bidi_uses_native_hops_and_preserves_unfinished_and_transport_failure() {
        let mut sample = Sample::new();
        for id in ["one", "two", "three"] {
            sample.bidi(&json!({"method":"network.beforeRequestSent","params":{"context":"t","redirectCount":0,
                "request":{"request":id,"url":"https://example.test/SECRET","method":"CUSTOM_SECRET","destination":"UNKNOWN_SECRET"}}}),"t");
        }
        sample.bidi(&json!({"method":"network.responseCompleted","params":{"context":"t","request":{"request":"one"},"response":{"status":200}}}),"t");
        sample.bidi(&json!({"method":"network.fetchError","params":{"context":"t","request":{"request":"two"},"errorText":"SECRET"}}),"t");
        sample.bidi(&json!({"method":"network.responseCompleted","params":{"context":"child","request":{"request":"three"},"response":{"status":200}}}),"t");
        let output = sample.finish(500, 500);
        assert_eq!(
            output["totals"],
            json!({"completed":1,"failed":1,"cancelled":0,"in_flight":1})
        );
        assert!(!output.to_string().contains("SECRET"));
    }
    #[test]
    fn empty_and_limited_observations_never_claim_a_network_verdict() {
        assert_eq!(Sample::new().finish(500, 500)["state"], "no_activity");
        let mut sample = Sample::new();
        for index in 0..=MAX_REQUESTS {
            sample.start(
                &index.to_string(),
                0,
                "https://example.test/",
                "GET",
                "Fetch",
            );
        }
        let output = sample.finish(5000, 100);
        assert_eq!(output["state"], "limited");
        assert_eq!(output["requests"], MAX_REQUESTS);
        assert_eq!(output["totals"]["in_flight"], MAX_REQUESTS);
    }
}
