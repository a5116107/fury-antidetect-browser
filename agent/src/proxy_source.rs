// SPDX-License-Identifier: AGPL-3.0-or-later
//! Explicit supplier extraction. Secrets never enter a preview or an error.
use crate::store::Store;
use anyhow::{ensure, Result};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use tokio::sync::{oneshot, Mutex};

#[derive(Default)]
pub struct Requests {
    active: Mutex<HashMap<String, (String, oneshot::Sender<()>)>>,
    cancelled: Mutex<std::collections::VecDeque<(String, std::time::Instant)>>,
    // Serializes snapshot replacement, discard and import, not network checks.
    commit: Mutex<()>,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub provider: String,
    pub url: String,
    pub allow_http: bool,
    pub response: String,
    pub json_path: String,
    /// Explicit object mapping: host, port, username, password.
    pub fields: [String; 4],
}
fn key(scope: &str, provider: &str) -> Result<String> {
    ensure!(matches!(provider, "1024proxy" | "bestgo"), "src.invalid");
    Ok(format!(
        "proxy_source:{provider}:{}",
        crate::proxy_import::draft_key(scope)?
    ))
}
impl Config {
    fn validate(&self) -> Result<Url> {
        ensure!(
            self.url.len() <= 4096 && !self.url.chars().any(char::is_control),
            "src.invalid"
        );
        let url = Url::parse(&self.url).map_err(|_| anyhow::anyhow!("src.invalid"))?;
        let expected = match self.provider.as_str() {
            "1024proxy" => ("white.1024proxy.com", "/white/api"),
            "bestgo" => ("global.rrp.bestgo.work", "/gen"),
            _ => anyhow::bail!("src.invalid"),
        };
        ensure!(
            url.host_str() == Some(expected.0)
                && url.path() == expected.1
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none(),
            "src.invalid"
        );
        ensure!(
            url.scheme() == "https"
                || (self.provider == "bestgo" && url.scheme() == "http" && self.allow_http),
            "src.https"
        );
        ensure!(
            matches!(
                (url.scheme(), url.port_or_known_default()),
                ("https", Some(443))
            ) || (self.provider == "bestgo" && url.scheme() == "http" && url.port() == Some(8089)),
            "src.invalid"
        );
        ensure!(
            matches!(self.response.as_str(), "text" | "json")
                && self.json_path.len() <= 256
                && self
                    .fields
                    .iter()
                    .all(|s| s.len() <= 80 && !s.chars().any(char::is_control)),
            "src.mapping"
        );
        ensure!(
            self.json_path.is_empty()
                || self
                    .json_path
                    .split('.')
                    .all(|s| !s.is_empty()
                        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')),
            "src.mapping"
        );
        if self.response == "json" {
            ensure!(
                !self.fields[0].is_empty() && !self.fields[1].is_empty(),
                "src.mapping"
            );
        }
        let count_key = if self.provider == "1024proxy" {
            "num"
        } else {
            "count"
        };
        let counts: Vec<_> = url.query_pairs().filter(|(k, _)| k == count_key).collect();
        ensure!(
            counts.len() == 1
                && counts[0]
                    .1
                    .parse::<u32>()
                    .is_ok_and(|n| (1..=100).contains(&n)),
            "src.count"
        );
        Ok(url)
    }
}
fn safe_view(data: &Value, provider: &str) -> Result<Value> {
    let config: Config = serde_json::from_value(data["config"].clone())
        .map_err(|_| anyhow::anyhow!("src.mapping"))?;
    let url = config.validate()?;
    ensure!(config.provider == provider, "src.invalid");
    let allowed = [
        "region", "num", "count", "time", "sessType", "proto", "type", "stype",
    ];
    let parameters: Vec<_> = url
        .query_pairs()
        .filter(|(k, v)| {
            allowed.contains(&k.as_ref())
                && v.len() <= 32
                && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .map(|(k, v)| json!({"name": k, "value": v}))
        .collect();
    let mut endpoint = url.clone();
    endpoint.set_query(None);
    Ok(
        json!({"provider": provider, "endpoint": endpoint.as_str(), "parameters": parameters,
        "source_id": data["id"], "response": config.response, "json_path": config.json_path,
        "fields": config.fields, "allow_http": config.allow_http}),
    )
}
pub fn body_text(config: &Config, body: &str) -> Result<String> {
    ensure!(
        body.len() <= fury_shared::proxy_list::MAX_IMPORT_BYTES,
        "src.tooLarge"
    );
    let text = if config.response == "text" {
        body.to_owned()
    } else {
        let data: Value = serde_json::from_str(body).map_err(|_| anyhow::anyhow!("src.mapping"))?;
        let mut value = &data;
        if !config.json_path.is_empty() {
            for key in config.json_path.split('.') {
                value = value
                    .get(key)
                    .ok_or_else(|| anyhow::anyhow!("src.mapping"))?;
            }
        }
        if let Some(s) = value.as_str() {
            s.to_owned()
        } else {
            let rows = value
                .as_array()
                .filter(|a| a.len() <= 100)
                .ok_or_else(|| anyhow::anyhow!("src.mapping"))?;
            let mut lines = Vec::new();
            for row in rows {
                if let Some(s) = row.as_str() {
                    lines.push(s.to_owned());
                    continue;
                }
                let get = |i: usize| -> Result<Option<&str>> {
                    match row.get(&config.fields[i]) {
                        None | Some(Value::Null) => Ok(None),
                        Some(Value::String(s)) if !s.chars().any(char::is_control) => Ok(Some(s)),
                        _ => anyhow::bail!("src.mapping"),
                    }
                };
                let host = get(0)?.ok_or_else(|| anyhow::anyhow!("src.mapping"))?;
                let port =
                    row.get(&config.fields[1])
                        .and_then(|v| {
                            v.as_u64()
                                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                        })
                        .filter(|p| *p > 0 && *p <= 65535)
                        .ok_or_else(|| anyhow::anyhow!("src.mapping"))? as u16;
                // A mapped object has no protocol field. Keep it scheme-free so
                // the existing import protocol control remains authoritative.
                let user = get(2)?;
                let password = get(3)?;
                ensure!(user.is_some() || password.is_none(), "src.mapping");
                let mut columns = vec![host.to_owned(), port.to_string()];
                if let Some(user) = user {
                    columns.push(user.into());
                    columns.push(password.unwrap_or("").into());
                }
                lines.push(
                    columns
                        .into_iter()
                        .map(|s| format!("\"{}\"", s.replace('"', "\"\"")))
                        .collect::<Vec<_>>()
                        .join(","),
                );
            }
            lines.join("\n")
        }
    };
    let rows = fury_shared::proxy_list::parse_import(&text, "http")
        .map_err(|_| anyhow::anyhow!("src.mapping"))?;
    ensure!(rows.iter().any(|(_, r)| r.is_ok()), "src.empty");
    Ok(text)
}
pub fn error_code(error: &anyhow::Error) -> &'static str {
    if let Some(coded) = error.downcast_ref::<crate::ipc::Coded>() { return coded.code; }
    match error.to_string().as_str() {
        "src.invalid" => "src.invalid",
        "src.https" => "src.https",
        "src.mapping" => "src.mapping",
        "src.count" => "src.count",
        "src.empty" => "src.empty",
        "src.changed" => "src.changed",
        "src.frontRequired" => "src.frontRequired",
        "src.busy" => "src.busy",
        "src.network" => "src.network",
        "src.rateLimited" => "src.rateLimited",
        "src.httpError" => "src.httpError",
        "src.tooLarge" => "src.tooLarge",
        "src.cancelled" => "src.cancelled",
        "src.timeout" => "src.timeout",
        _ => "src.failed",
    }
}
fn param<'a>(params: &'a Value, name: &str) -> Result<&'a str> {
    params[name]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("src.invalid"))
}
async fn stored_text(store: &Store, storage: &str, id: &str) -> Result<String> {
    let data = store
        .local_value(storage)
        .await?
        .ok_or_else(|| anyhow::anyhow!("src.changed"))?;
    ensure!(data["id"].as_str() == Some(id), "src.changed");
    data["text"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| anyhow::anyhow!("src.changed"))
}
pub async fn handle(
    store: &Store,
    requests: &Requests,
    protocols: &crate::proxy_import::ProtocolCache,
    params: &Value,
) -> Result<Value> {
    let action = param(params, "action")?;
    let provider = param(params, "provider")?;
    let storage = key(param(params, "scope")?, provider)?;
    match action {
        "cancel" => {
            let id = param(params, "request_id")?;
            ensure!(uuid::Uuid::parse_str(id).is_ok(), "src.invalid");
            let mut active = requests.active.lock().await;
            if active.get(id).is_some_and(|(key, _)| key == &storage) {
                if let Some((_, sender)) = active.remove(id) {
                    let _ = sender.send(());
                }
            }
            // A stop can overtake fetch while it waits for the route lock.
            // Fence that request ID as well, without allocating an unbounded log.
            let marker = format!("{storage}\0{id}");
            let mut cancelled = requests.cancelled.lock().await;
            cancelled.retain(|(key, at)| key != &marker && at.elapsed().as_secs() < 300);
            if cancelled.len() >= 128 {
                cancelled.pop_front();
            }
            cancelled.push_back((marker, std::time::Instant::now()));
            Ok(json!({"cancelled": true}))
        }
        "fetch" => fetch(store, requests, &storage, provider, params).await,
        "get" | "clear" | "preview" | "import" | "check" | "transfer" | "ack" => {
            let guard = requests.commit.lock().await;
            if action == "clear" {
                let mut active = requests.active.lock().await;
                let ids: Vec<_> = active
                    .iter()
                    .filter(|(_, (k, _))| k == &storage)
                    .map(|(id, _)| id.clone())
                    .collect();
                for id in ids {
                    if let Some((_, sender)) = active.remove(&id) {
                        let _ = sender.send(());
                    }
                }
                store.save_local_value(&storage, None).await?;
                return Ok(json!({"cleared": true}));
            }
            if action == "get" {
                return store
                    .local_value(&storage)
                    .await?
                    .map(|v| safe_view(&v, provider))
                    .transpose()
                    .map(|v| v.unwrap_or(Value::Null));
            }
            if action == "ack" {
                return acknowledge(
                    store,
                    &storage,
                    param(params, "source_id")?,
                    &params["handled"],
                )
                .await;
            }
            let text = stored_text(store, &storage, param(params, "source_id")?).await?;
            let data = store.local_value(&storage).await?.unwrap_or(Value::Null);
            let handled: Vec<usize> =
                serde_json::from_value(data["handled"].clone()).unwrap_or_default();
            let text = text
                .split('\n')
                .enumerate()
                .map(|(i, s)| if handled.contains(&(i + 1)) { "" } else { s })
                .collect::<Vec<_>>()
                .join("\n");
            // The native Rust command alone requests transfer for the existing
            // permission-checked, organisation-sealed team import. Never a UI action.
            if action == "transfer" {
                return Ok(json!(text));
            }
            let options = crate::proxy_import::Options::read(params)?;
            if action == "import" {
                let result = crate::proxy_import::save(store, &text, options).await?;
                let lines: Vec<_> = result["saved"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .chain(result["skipped"].as_array().into_iter().flatten())
                    .filter_map(|r| r["line"].as_u64())
                    .collect();
                acknowledge(store, &storage, param(params, "source_id")?, &json!(lines)).await?;
                return Ok(result);
            }
            drop(guard);
            if action == "check" {
                let line = params["line"]
                    .as_u64()
                    .filter(|n| *n > 0 && *n <= 101)
                    .ok_or_else(|| anyhow::anyhow!("src.invalid"))?
                    as usize;
                let parsed = fury_shared::proxy_list::parse_import(&text, &options.protocol)?;
                let mut p = parsed
                    .into_iter()
                    .find(|(n, _)| *n == line)
                    .ok_or_else(|| anyhow::anyhow!("src.invalid"))?
                    .1?;
                let automatic = p.scheme == "auto";
                if automatic {
                    p.scheme = "socks5".into();
                }
                let front = store.front_proxy().await?.resolved()?;
                return crate::proxy_import::check(
                    store,
                    &front,
                    protocols,
                    &p.url(),
                    automatic,
                    options.checker.as_deref(),
                    None,
                )
                .await;
            }
            let mut existing = std::collections::HashSet::new();
            if params["include_existing"].as_bool().unwrap_or(true) {
                for p in store.proxies().await? {
                    if let Ok(p) = fury_shared::proxy_list::parse_line(&p.url()) {
                        existing.insert(p.identity());
                    }
                }
            }
            crate::proxy_import::preview_with_existing(&text, &options.protocol, &existing)
        }
        _ => anyhow::bail!("src.invalid"),
    }
}
async fn acknowledge(store: &Store, storage: &str, id: &str, lines: &Value) -> Result<Value> {
    let lines: Vec<usize> =
        serde_json::from_value(lines.clone()).map_err(|_| anyhow::anyhow!("src.invalid"))?;
    ensure!(
        lines.len() <= 101 && lines.iter().all(|n| (1..=101).contains(n)),
        "src.invalid"
    );
    let Some(mut data) = store.local_value(storage).await? else {
        return Ok(json!({"acknowledged":false}));
    };
    if data["id"].as_str() != Some(id) {
        return Ok(json!({"acknowledged":false}));
    }
    let mut handled: Vec<usize> =
        serde_json::from_value(data["handled"].clone()).unwrap_or_default();
    handled.extend(lines);
    handled.sort_unstable();
    handled.dedup();
    data["handled"] = json!(handled);
    store.save_local_value(storage, Some(&data)).await?;
    Ok(json!({"acknowledged":true}))
}
async fn fetch(
    store: &Store,
    requests: &Requests,
    storage: &str,
    provider: &str,
    params: &Value,
) -> Result<Value> {
    let commit = requests.commit.lock().await;
    let id = param(params, "request_id")?;
    ensure!(uuid::Uuid::parse_str(id).is_ok(), "src.invalid");
    let config: Config = match params.get("config").filter(|v| !v.is_null()) {
        Some(c) => serde_json::from_value(c.clone()),
        None => serde_json::from_value(
            store
                .local_value(storage)
                .await?
                .ok_or_else(|| anyhow::anyhow!("src.invalid"))?["config"]
                .clone(),
        ),
    }
    .map_err(|_| anyhow::anyhow!("src.invalid"))?;
    ensure!(config.provider == provider, "src.invalid");
    let url = config.validate()?;
    let front = store.front_proxy().await?;
    ensure!(front.enabled, "src.frontRequired");
    let (sender, mut receiver) = oneshot::channel();
    {
        let mut active = requests.active.lock().await;
        let mut cancelled = requests.cancelled.lock().await;
        cancelled.retain(|(_, at)| at.elapsed().as_secs() < 300);
        ensure!(
            !cancelled
                .iter()
                .any(|(key, _)| key == &format!("{storage}\0{id}")),
            "src.cancelled"
        );
        ensure!(
            active.len() < 3
                && !active.contains_key(id)
                && !active.values().any(|(k, _)| k == storage),
            "src.busy"
        );
        active.insert(id.to_owned(), (storage.to_owned(), sender));
    }
    drop(commit);
    let operation = async {
        use std::time::Duration;
        let (proxy, guard) = crate::relay::loopback(front.route(crate::relay::Upstream::Direct)?)
            .await
            .map_err(|_| anyhow::anyhow!("src.network"))?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .proxy(reqwest::Proxy::all(proxy)?)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()?;
        let mut response = client.get(url).send().await.map_err(|e| {
            anyhow::anyhow!(if e.is_timeout() {
                "src.timeout"
            } else {
                "src.network"
            })
        })?;
        ensure!(guard.observation().code.is_none(), "src.network");
        ensure!(
            response.status().is_success(),
            "{}",
            if response.status().as_u16() == 429 {
                "src.rateLimited"
            } else {
                "src.httpError"
            }
        );
        ensure!(
            response.content_length().is_none_or(|n| n <= 512 * 1024),
            "src.tooLarge"
        );
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| anyhow::anyhow!("src.network"))?
        {
            ensure!(body.len() + chunk.len() <= 512 * 1024, "src.tooLarge");
            body.extend_from_slice(&chunk);
        }
        body_text(
            &config,
            &String::from_utf8(body).map_err(|_| anyhow::anyhow!("src.mapping"))?,
        )
    };
    let result = tokio::select! {
        _ = &mut receiver => Err(anyhow::anyhow!("src.cancelled")),
        value = tokio::time::timeout(std::time::Duration::from_secs(8), operation) =>
            value.map_err(|_| anyhow::anyhow!("src.timeout")).and_then(|v| v),
    };
    let _commit = requests.commit.lock().await;
    let mut active = requests.active.lock().await;
    ensure!(active.remove(id).is_some(), "src.cancelled");
    let text = result?;
    let data = json!({"id": uuid::Uuid::now_v7().to_string(), "config": config, "text": text});
    store.save_local_value(storage, Some(&data)).await?;
    drop(active);
    safe_view(&data, provider)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn cancellation_fences_a_request_before_it_reaches_the_network() {
        let dir = crate::tmp::TempDir::new("proxy-source-cancel");
        let store = Store::open_for_tests(&dir.join("fixture.db"))
            .await
            .unwrap();
        store
            .save_front_proxy(&crate::front_proxy::Config {
                enabled: true,
                port: 1,
                ..Default::default()
            })
            .await
            .unwrap();
        let requests = Requests::default();
        let protocols = crate::proxy_import::ProtocolCache::default();
        let id = uuid::Uuid::now_v7().to_string();
        let mut params =
            json!({"action":"cancel","scope":"test","provider":"bestgo","request_id":id});
        handle(&store, &requests, &protocols, &params)
            .await
            .unwrap();
        params["action"] = json!("fetch");
        params["config"] = json!(config());
        let code = error_code(
            &handle(&store, &requests, &protocols, &params)
                .await
                .unwrap_err(),
        );
        drop(store);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        drop(dir);
        assert_eq!(
            code, "src.cancelled",
            "A fast stop must fence the later registration"
        );
    }
    fn config() -> Config {
        Config {
            provider: "bestgo".into(),
            url: "http://global.rrp.bestgo.work:8089/gen?count=1".into(),
            allow_http: true,
            response: "text".into(),
            json_path: String::new(),
            fields: ["host", "port", "username", "password"].map(str::to_owned),
        }
    }
    #[test]
    fn exact_provider_destinations_and_explicit_plain_http() {
        assert!(config().validate().is_ok());
        let mut c = config();
        c.allow_http = false;
        assert!(c.validate().is_err());
        for url in [
            "http://127.0.0.1:8089/gen?count=1",
            "file:///etc/passwd",
            "https://169.254.169.254/white/api?num=1",
            "http://global.rrp.bestgo.work.evil:8089/gen?count=1",
            "http://TOKEN@global.rrp.bestgo.work:8089/gen?count=1",
            "http://global.rrp.bestgo.work:8089/gen?count=1#TOKEN",
            "http://global.rrp.bestgo.work:8089/gen?count=101",
            "http://global.rrp.bestgo.work:8089/gen?count=1&count=2",
            "http://global.rrp.bestgo.work:8089/gen",
            "https://global.rrp.bestgo.work:8089/gen?count=1",
            "http://global.rrp.bestgo.work:8089/other?count=1",
        ] {
            let mut c = config();
            c.url = url.into();
            assert!(c.validate().is_err(), "Unexpected accepted endpoint");
        }
        let mut c = config();
        c.provider = "1024proxy".into();
        c.url = "https://white.1024proxy.com/white/api?num=1&time=10&type=txt".into();
        assert!(c.validate().is_ok());
        c.url = c.url.replace("https:", "http:");
        assert!(c.validate().is_err());
    }
    #[test]
    fn responses_use_existing_parser_and_explicit_json_mapping() {
        let mut c = config();
        let raw = "HOST:3000:ACCOUNT-region-US-sid-SERIAL-t-5:PASSWORD";
        assert_eq!(body_text(&c, raw).unwrap(), raw);
        assert!(body_text(&c, "{\"error\":\"TOKEN\"}").is_err());
        c.response = "json".into();
        c.json_path = "data.list".into();
        let result = body_text(&c, r#"{"data":{"list":[{"host":"HOST","port":3000,"username":"USER","password":"p:@s/s"}]}}"#).unwrap();
        let parsed = fury_shared::proxy_list::parse_line(&result).unwrap();
        assert_eq!(parsed.password.as_deref(), Some("p:@s/s"));
        let socks = fury_shared::proxy_list::parse_import(&result, "socks5").unwrap();
        assert_eq!(socks[0].1.as_ref().unwrap().scheme, "socks5");
        for raw in [
            r#"{"error":"TOKEN"}"#,
            r#"{"data":{"list":[{"host":"HOST","port":70000}]}}"#,
            r#"{"data":{"list":[{"host":"HOST","port":80,"password":123}]}}"#,
        ] {
            assert!(body_text(&c, raw).is_err());
        }
        assert!(body_text(&config(), &"HOST:80\n".repeat(101)).is_err());
        assert!(body_text(&config(), &"x".repeat(512 * 1024 + 1)).is_err());
    }
    #[test]
    fn views_hide_query_credentials_and_unverified_expiry() {
        let mut c = config();
        c.url
            .push_str("&TOKEN=SECRET&region=SG&sessType=rotating&time=10");
        let view = safe_view(
            &json!({"id":"SNAPSHOT", "config":c,"text":"HOST:80:USER:PASSWORD"}),
            "bestgo",
        )
        .unwrap();
        let text = view.to_string();
        assert!(!text.contains("SECRET") && !text.contains("PASSWORD") && !text.contains("TOKEN"));
        assert_eq!(view["parameters"].as_array().unwrap().len(), 4);
        assert!(view.get("expires_at").is_none());
    }
}
