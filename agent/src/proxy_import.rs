// SPDX-License-Identifier: AGPL-3.0-or-later
//! Batch parsing is shared; only this boundary probes and persists local rows.
use crate::{
    relay::Upstream,
    store::{Proxy, Store},
};
use anyhow::{ensure, Result};
use fury_shared::proxy_list::{self, ParsedProxy};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// A draft may be incomplete. Validate bounds, not network readiness.
pub fn draft_key(scope: &str) -> Result<String> {
    use sha2::{Digest, Sha256};
    ensure!(!scope.is_empty() && scope.len()<=512 && !scope.chars().any(char::is_control), "Invalid proxy draft scope");
    Ok(format!("proxy_draft:{:x}", Sha256::digest(scope.as_bytes())))
}
pub fn validate_draft(value: &Value) -> Result<()> {
    let obj=value.as_object().ok_or_else(||anyhow::anyhow!("Invalid proxy draft"))?;
    ensure!(obj.keys().all(|k|matches!(k.as_str(),"text"|"prefix"|"protocol"|"checker"|"custom"|"selected")),"Invalid proxy draft fields");
    for (key,limit) in [("text",proxy_list::MAX_IMPORT_BYTES),("prefix",80),("protocol",16),("checker",2048),("custom",2048)] {
        ensure!(obj.get(key).and_then(Value::as_str).is_some_and(|s|s.len()<=limit), "Proxy draft field exceeds its limit");
    }
    ensure!(obj.get("selected").is_none_or(|v|v.as_array().is_some_and(|a|a.len()<=100&&a.iter().all(|n|n.as_u64().is_some_and(|n|n>0&&n<=20000)))),"Invalid draft selection");
    ensure!(matches!(obj.get("protocol").and_then(Value::as_str),Some("auto"|"http"|"https"|"socks5")),"Invalid draft protocol");
    Ok(())
}
pub fn front_signature(front: &crate::front_proxy::Config) -> String {
    use sha2::{Digest,Sha256};
    let snapshot = front.resolved().map(|pinned| serde_json::to_vec(&pinned).unwrap_or_default())
        .unwrap_or_else(|error| error.to_string().into_bytes());
    format!("{:x}",Sha256::digest(snapshot))
}
pub fn observation(value: &Value, signature: &str) -> Value {
    let mut safe=serde_json::Map::new();
    for key in ["ok","proxy_ok","checker_status","ip","country","region","city","timezone","ms","network_ms","kind","geo_source","error_code","suggested_kind"] {
        if let Some(v)=value.get(key) {safe.insert(key.into(),v.clone());}
    }
    safe.insert("checked_at".into(),value.get("checked_at").cloned().unwrap_or_else(||json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64)));
    safe.insert("front_signature".into(),json!(signature));
    Value::Object(safe)
}

pub struct Options {
    pub protocol: String,
    pub prefix: String,
    pub checker: Option<String>,
    pub selected: Option<HashSet<usize>>,
    pub kinds: HashMap<usize, String>,
}
impl Options {
    pub fn read(params: &Value) -> Result<Self> {
        let protocol = params
            .get("protocol")
            .and_then(Value::as_str)
            .unwrap_or("auto")
            .to_string();
        let prefix = params
            .get("name_prefix")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        ensure!(
            prefix.len() <= 80 && !prefix.chars().any(char::is_control),
            "Use a name prefix of at most 80 bytes without control characters"
        );
        let checker = params
            .get("checker_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(c) = &checker {
            if c != "quick" {
                proxy_list::validate_http_url(c)?;
            }
        }
        let selected: Option<Vec<usize>> = params
            .get("selected")
            .filter(|v| !v.is_null())
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?;
        ensure!(
            selected
                .as_ref()
                .is_none_or(|s| s.len() <= proxy_list::MAX_IMPORT_ROWS),
            "Select at most 100 rows"
        );
        let kinds: HashMap<usize, String> = params
            .get("kinds")
            .filter(|v| !v.is_null())
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?
            .unwrap_or_default();
        ensure!(
            kinds.len() <= 100
                && kinds
                    .values()
                    .all(|s| matches!(s.as_str(), "http" | "https" | "socks5")),
            "Invalid detected proxy protocols"
        );
        Ok(Self {
            protocol,
            prefix,
            checker,
            selected: selected.map(|v| v.into_iter().collect()),
            kinds,
        })
    }
}
pub fn preview_with_existing(text: &str, protocol: &str, existing: &HashSet<String>) -> Result<Value> {
    let mut seen = HashSet::new();
    let rows = proxy_list::parse_import(text,protocol)?.into_iter().map(|(line, p)|match p {
        Ok(p) => {
            let identity=p.identity();
            let duplicate=!seen.insert(identity.clone()) || existing.contains(&identity);
            json!({"line":line,"kind":p.scheme,"host":p.host,"port":p.port,
                "has_auth":p.username.is_some(),"has_rotation":p.rotate_url.is_some(),
                "shape":format!("{:?}",p.shape),"status":if duplicate {"duplicate"} else {"valid"},"existing":existing.contains(&identity),
                "session":fury_shared::proxy_session::describe(&p)})
        }
        Err(e)=>json!({"line":line,"status":if e.code=="header" {"header"} else {"error"},"code":e.code,"error":e.message}),
    }).collect::<Vec<_>>();
    Ok(json!({"rows":rows}))
}
pub async fn resolve(p: &mut ParsedProxy, front: Option<&Upstream>, checker: Option<&str>) -> Result<()> {
    if p.scheme == "auto" {
        let checker=crate::geoip::checker(checker);
        let endpoint=reqwest::Url::parse(&checker.endpoint)?;
        let host=endpoint.host_str().ok_or_else(||anyhow::anyhow!("Invalid checker destination"))?;
        let port=endpoint.port_or_known_default().ok_or_else(||anyhow::anyhow!("Invalid checker port"))?;
        p.scheme=crate::relay::sniff_import_kind(p,front,(host,port)).await?.into();
    }
    Ok(())
}
pub fn identification_error(error: &anyhow::Error) -> &'static str {
    error.downcast_ref::<crate::relay::RelayError>().map(|error| {
        let mut observation=crate::relay::Observation::default();
        observation.failed(error);
        match observation.code {
            Some("frontProxy"|"unreachable"|"tlsCert"|"timeout"|"handshakeClosed")=>observation.code.unwrap(),
            _=>"autoProtocol",
        }
    }).unwrap_or("autoProtocol")
}
pub async fn save(store: &Store, text: &str, options: Options) -> Result<Value> {
    let rows = proxy_list::parse_import(text, &options.protocol)?;
    let front = store.front_proxy().await?.upstream()?;
    // Never overwrite an existing entry just because a paste repeats it.
    // Credentials/session usernames are part of identity, not just host:port.
    let mut existing = HashMap::new();
    for p in store.proxies().await? {
        if let Ok(parsed) = proxy_list::parse_line(&p.url()) {
            existing.entry(parsed.identity()).or_insert(p.id);
        }
    }
    let mut saved = Vec::new();
    let mut rejected = Vec::new();
    let mut skipped = Vec::new();
    let endpoints: HashMap<_,_> = rows
        .iter()
        .filter(|(line, _)| options.selected.as_ref().is_none_or(|s| s.contains(line)))
        .filter(|(line, _)| !options.kinds.contains_key(line))
        .filter_map(|(_, p)| p.as_ref().ok())
        .filter(|p| p.scheme == "auto")
        .map(|p| ((p.host.clone(), p.port), p.clone()))
        .collect();
    use futures_util::{stream, StreamExt};
    let protocols: HashMap<_, _> = stream::iter(endpoints)
        .map(|(endpoint, mut proxy)| {
            let front = front.as_ref();
            let checker=options.checker.as_deref();
            async move {
                let kind=resolve(&mut proxy,front,checker).await
                    .map(|()|proxy.scheme).map_err(|e|identification_error(&e));
                (endpoint, kind)
            }
        })
        .buffer_unordered(3)
        .collect()
        .await;
    for (line, parsed) in rows {
        if options
            .selected
            .as_ref()
            .is_some_and(|s| !s.contains(&line))
        {
            continue;
        }
        let mut p = match parsed {
            Ok(p) => p,
            Err(e) => {
                rejected.push(json!({"line":line,"code":e.code,"error":e.message}));
                continue;
            }
        };
        if p.scheme == "auto" {
            let key = (p.host.clone(), p.port);
            if let Some(kind) = options
                .kinds
                .get(&line)
                .or_else(|| protocols.get(&key).and_then(|result|result.as_ref().ok()))
            {
                p.scheme = kind.clone();
            } else {
                let code=protocols.get(&key).and_then(|result|result.as_ref().err()).copied().unwrap_or("autoProtocol");
                rejected.push(json!({"line":line,"code":code,"error":"Automatic protocol identification did not complete through the configured route"}));
                continue;
            }
        }
        let identity = p.identity();
        if let Some(id) = existing.get(&identity) {
            skipped.push(json!({"line":line,"code":"duplicate","id":id}));
            continue;
        }
        let proxy = Proxy {
            id: String::new(),
            name: if options.prefix.is_empty() {
                format!("{}:{}", p.host, p.port)
            } else {
                format!("{} {}:{}", options.prefix, p.host, p.port)
            },
            kind: p.scheme.clone(),
            host: p.host.clone(),
            port: p.port,
            username: p.username.clone(),
            password: p.password.clone(),
            rotate_url: p.rotate_url.clone(),
            checker_url: options.checker.clone(),
            last_country: None,
            last_ip: None,
            last_timezone: None,
            last_location: None,
        };
        ensure!(
            proxy
                .password
                .as_ref()
                .is_none_or(|s| store.vault().seal(s) != *s)
                && proxy
                    .rotate_url
                    .as_ref()
                    .is_none_or(|s| store.vault().seal(s) != *s),
            "Unlock the local vault before importing secrets"
        );
        match store.upsert_proxy(&proxy).await {
            Ok(id)=>{
                existing.insert(identity,id.clone());
                saved.push(json!({"id":id,"line":line,"host":p.host,"port":p.port,"kind":p.scheme,"shape":format!("{:?}",p.shape)}));
            }
            Err(_)=>rejected.push(json!({"line":line,"code":"saveFailed","error":"Saving this proxy failed; existing entries were preserved"})),
        }
    }
    Ok(json!({"saved":saved,"rejected":rejected,"skipped":skipped}))
}

/// Protocol hints are per front configuration + gateway, never per exit IP.
/// A single-flight lease avoids racing ten independent unauthenticated probes.
#[derive(Default)]
pub struct ProtocolCache {
    entries: tokio::sync::Mutex<HashMap<String, std::sync::Arc<tokio::sync::Mutex<Hint>>>>,
}
#[derive(Default)]
struct Hint {
    kind: Option<String>,
    updated: Option<std::time::Instant>,
}
impl Hint {
    fn current(&self) -> Option<String> {
        self.updated
            .filter(|t| t.elapsed() < std::time::Duration::from_secs(60))
            .and(self.kind.clone())
    }
}
impl ProtocolCache {
    async fn entry(
        &self,
        front: &crate::front_proxy::Config,
        host: &str,
        port: u16,
    ) -> std::sync::Arc<tokio::sync::Mutex<Hint>> {
        use sha2::{Digest, Sha256};
        let fingerprint = Sha256::digest(serde_json::to_vec(front).unwrap_or_default());
        let key = format!("{fingerprint:x}:{host}:{port}");
        let mut entries = self.entries.lock().await;
        if entries.len() >= 256 && !entries.contains_key(&key) {
            entries.clear();
        }
        entries.entry(key).or_default().clone()
    }
}

fn observed_error(obs: &crate::relay::Observation, timed_out: bool) -> Value {
    let code = obs.code.unwrap_or(if timed_out {
        "timeout"
    } else if obs.connected {
        "checker"
    } else {
        "connect"
    });
    let error = match code {
        "frontProxy" => "The front proxy failed; no direct fallback was used",
        "socksAuth" => "The exit proxy rejected authentication",
        "socksNoLogin" => "The proxy does not accept the supplied authentication method",
        "unreachable" => "The exit gateway was unreachable through the configured route",
        "protocol" | "notTls" => "The endpoint did not speak the selected proxy protocol",
        "tlsCert" => "The proxy TLS certificate was not trusted",
        "tunnel" => "The proxy refused the connection to the IP checker",
        "timeout" => "The check reached its network deadline",
        "handshakeClosed" => "The proxy closed the connection before its handshake completed; the protocol was not disproved",
        "wgSilent" => "The WireGuard peer did not answer",
        "wgTunnel" => "The WireGuard tunnel did not complete the checker connection",
        "checker" => "The proxy connected but the IP checker request failed",
        _ => "The configured proxy route did not complete the connection",
    };
    json!({"ok":false,"proxy_ok":obs.connected,"error_code":code,"error":error})
}

/// One actual request records its own handshake outcome. No diagnostic redial,
/// unauthenticated preflight, cached IP or implicit checker switch.
pub async fn check(
    store: &Store,
    front: &crate::front_proxy::Config,
    cache: &ProtocolCache,
    url: &str,
    automatic: bool,
    checker_url: Option<&str>,
    saved_id: Option<&str>,
) -> Result<Value> {
    use std::time::{Duration, Instant};
    let started = Instant::now();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let original = crate::parse_upstream(url)?;
    let kind = url.split_once("://").map(|(s, _)| s).unwrap_or("direct");
    let parsed = proxy_list::parse_line(url).ok();
    let checker = crate::geoip::checker(checker_url);
    let endpoint = reqwest::Url::parse(&checker.endpoint)
        .map_err(|_| anyhow::anyhow!("Invalid IP checker address"))?;
    ensure!(
        matches!(endpoint.scheme(), "http" | "https")
            && endpoint.username().is_empty()
            && endpoint.password().is_none(),
        "Use an HTTP(S) checker without URL userinfo"
    );
    let entry = if let Some((host, port)) = original.host_port() {
        Some(cache.entry(&front, host, port).await)
    } else {
        None
    };
    let mut lease = if automatic {
        if let Some(e) = &entry {
            Some(
                tokio::time::timeout_at(deadline, e.clone().lock_owned())
                    .await
                    .map_err(|_| anyhow::anyhow!("Protocol selection deadline reached"))?,
            )
        } else {
            None
        }
    } else {
        None
    };
    let cached = lease.as_ref().and_then(|h| h.current());
    if cached.is_some() {
        lease.take();
    }
    let mut order = if automatic {
        let mut kinds = Vec::new();
        if let Some(k) = cached.clone() {
            kinds.push(k);
        }
        for k in ["socks5", "http", "https"] {
            if !kinds.iter().any(|s| s == k) {
                kinds.push(k.into());
            }
        }
        kinds
    } else {
        vec![kind.to_string()]
    };
    let mut result = json!({"ok":false,"error_code":"timeout","error":"Check deadline reached"});
    let mut interruption=None;
    for candidate in order.drain(..) {
        let upstream = if automatic {
            let mut p = parsed.clone().ok_or_else(|| {
                anyhow::anyhow!("Automatic detection requires an HTTP/SOCKS proxy")
            })?;
            p.scheme = candidate.clone();
            front.route(crate::parse_upstream(&p.url())?)?
        } else {
            front.route(original.clone())?
        };
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let budget = remaining.min(Duration::from_secs(6));
        let via = crate::relay::via(upstream, budget).await?;
        let network_started = Instant::now();
        let response = tokio::time::timeout(budget, async {
            let r = via
                .client()
                .get(&checker.endpoint)
                .send()
                .await
                .map_err(|_| ())?;
            let status = r.status().as_u16();
            let body = crate::geoip::read_response(r).await.map_err(|_| ())?;
            Ok::<_, ()>((status, body))
        })
        .await;
        let network_ms = network_started.elapsed().as_millis() as u64;
        let obs = via.observation();
        let proven =
            obs.connected || matches!(obs.code, Some("socksAuth" | "socksNoLogin" | "tunnel"));
        if automatic && proven {
            if let Some(mut h) = lease.take() {
                h.kind = Some(candidate.clone());
                h.updated = Some(Instant::now());
            } else if let Some(e) = &entry {
                let mut h = e.lock().await;
                h.kind = Some(candidate.clone());
                h.updated = Some(Instant::now());
            }
        }
        result = match response {
            Ok(Ok((status, text))) if obs.code.is_none() => {
                match crate::geoip::exit_ip(status, &text) {
                    Ok((body, _)) => {
                        let exit = crate::geoip::overlay(&body, &checker);
                        if exit.db_error.is_some() && !checker.bundled {
                            let mut error = json!({"ok":false,"proxy_ok":true,"ip":exit.ip,
                                "error_code":"geoDb","error":"The explicitly selected location database did not provide a location",
                                "kind":candidate,"ms":started.elapsed().as_millis() as u64,"network_ms":network_ms});
                            error["geo_source"] = json!("unavailable");
                            return Ok(error);
                        }
                        if let Some(id) = saved_id {
                            let _ = store
                                .record_exit(
                                    id,
                                    exit.ip.as_deref(),
                                    exit.country.as_deref(),
                                    exit.timezone.as_deref(),
                                    exit.location.as_deref(),
                                )
                                .await;
                        }
                        json!({"ok":true,"proxy_ok":true,"checker_status":status,"ip":exit.ip,"country":exit.country,
                            "region":exit.region,"city":exit.city,"timezone":exit.timezone,"org":body.get("org"),
                            "checker_country":exit.checker_country,"geo_source":if checker.db.is_some()&&exit.db_error.is_none(){"local"}else{"checker"},
                            "geo_warning":exit.db_error.as_ref().map(|_|"Local location data is unavailable")})
                    }
                    Err(why) => {
                        json!({"ok":false,"proxy_ok":true,"checker_status":status,"error_code":"noIp","error":why.to_string(),"error_detail":why.short()})
                    }
                }
            }
            _ => observed_error(
                &obs,
                response.is_err() || network_ms >= budget.as_millis() as u64,
            ),
        };
        result["kind"] = json!(if automatic && !proven {
            "auto"
        } else {
            &candidate
        });
        result["network_ms"] = json!(network_ms);
        if automatic && !proven && interruption.is_none() && matches!(obs.code,Some("timeout"|"handshakeClosed")) {
            interruption=Some(result.clone());
        }
        if !automatic && obs.wrong_protocol {
            if let Some(e) = &entry {
                if let Ok(h) = e.try_lock() {
                    if let Some(k) = h.current().filter(|k| k != &candidate) {
                        result["suggested_kind"] = json!(k);
                    }
                }
            }
        }
        // Only auto protocol mismatch/handshake silence may try another type.
        // Never retry after auth rejection, a front failure or checker response.
        if !automatic
            || proven
            || matches!(obs.code, Some("frontProxy" | "unreachable" | "tlsCert"))
        {
            break;
        }
        if !obs.wrong_protocol && !matches!(result["error_code"].as_str(),Some("timeout"|"handshakeClosed")) {
            break;
        }
    }
    if automatic && result["kind"]=="auto" && matches!(result["error_code"].as_str(),Some("protocol"|"notTls"|"connect")) {
        if let Some(prior)=interruption {result=prior;}
    }
    result["ms"] = json!(started.elapsed().as_millis() as u64);
    result["protocol_cached"] = json!(cached.is_some());
    if let Some(p) = parsed {
        for key in ["error", "error_detail"] {
            if let Some(mut value) = result.get(key).and_then(Value::as_str).map(str::to_string) {
                for secret in [p.username.as_deref(), p.password.as_deref()]
                    .into_iter()
                    .flatten()
                    .filter(|s| !s.is_empty())
                {
                    value = value.replace(secret, "[redacted]");
                }
                result[key] = json!(value);
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn saved_and_batch_duplicates_return_exact_ids_without_merging_gateway_credentials() {
        let directory=crate::tmp::TempDir::new("csv-proxy-identity");
        let store=Store::open_for_tests(&directory.join("fixture.db")).await.unwrap();
        let options=||Options::read(&json!({"protocol":"auto","name_prefix":"fixture"})).unwrap();
        let first=save(&store,"http://ACCOUNT-session-A:CSV_PROXY_SECRET@gateway.invalid:1080",options()).await.unwrap();
        let original=first["saved"][0]["id"].as_str().unwrap().to_owned();
        let text="http://ACCOUNT-session-A:CSV_PROXY_SECRET@GATEWAY.INVALID:1080\nhttp://ACCOUNT-session-B:CSV_PROXY_SECRET@gateway.invalid:1080\nhttp://ACCOUNT-session-%42:CSV_PROXY_SECRET@gateway.invalid:1080\nhttp://ACCOUNT-session-A:CSV_CHANGED_SECRET@gateway.invalid:1080\nsocks5://ACCOUNT-session-A:CSV_PROXY_SECRET@gateway.invalid:1080\nhttp://CSV_PRIVATE_INPUT_SECRET@bad host:99999";
        let imported=save(&store,text,options()).await.unwrap();
        assert_eq!(imported["saved"].as_array().unwrap().len(),3);
        assert_eq!(imported["skipped"],json!([
            {"line":1,"code":"duplicate","id":original},
            {"line":3,"code":"duplicate","id":imported["saved"][0]["id"]}
        ]));
        assert_eq!(imported["rejected"].as_array().unwrap().len(),1);
        assert!(!imported.to_string().contains("CSV_") && !imported.to_string().contains("ACCOUNT-"));
        let rows=store.proxies().await.unwrap();assert_eq!(rows.len(),4);
        assert_eq!(rows.iter().find(|p|p.id==original).unwrap().password.as_deref(),Some("CSV_PROXY_SECRET"));
        let repeated=save(&store,text,options()).await.unwrap();
        assert!(repeated["saved"].as_array().unwrap().is_empty());
        assert_eq!(repeated["skipped"].as_array().unwrap().len(),5);
        assert_eq!(store.proxies().await.unwrap().len(),4);
        store.close_for_tests().await;
        let path=directory.to_owned();directory.close().await;
        assert!(!path.exists());
    }
    #[test]
    fn draft_scope_validation_and_observations_do_not_leak_secrets() {
        let mut draft=json!({"text":"incomplete SECRET:bad","prefix":"batch","protocol":"auto","checker":"quick","custom":"","selected":[1]});
        validate_draft(&draft).unwrap();
        assert_ne!(draft_key("local").unwrap(),draft_key("team/user").unwrap());
        assert!(!draft_key("team/SECRET").unwrap().contains("SECRET"));
        draft["text"]=json!("x".repeat(proxy_list::MAX_IMPORT_BYTES+1));assert!(validate_draft(&draft).is_err());
        let result=json!({"ok":false,"error":"SECRET_PASSWORD","error_detail":"SECRET_USER","url":"http://SECRET@host","kind":"socks5"});
        let safe=observation(&result,"route");assert!(!safe.to_string().contains("SECRET"));assert!(safe.get("checked_at").is_some());
    }
    #[test]
    fn existing_preview_is_offline_and_does_not_merge_distinct_sessions() {
        let p=proxy_list::parse_line("socks5://user:pass@host:1080").unwrap();
        let seen=HashSet::from([p.identity()]);
        let v=preview_with_existing("socks5://user:pass@HOST:1080\nsocks5://other:pass@host:1080","auto",&seen).unwrap();
        assert_eq!(v["rows"][0]["status"],"duplicate");
        assert_eq!(v["rows"][0]["existing"],true);
        assert_eq!(v["rows"][1]["status"],"valid");
        assert!(!v.to_string().contains("user"));assert!(!v.to_string().contains("pass"));
    }
    #[test]
    fn preview_has_no_secrets_marks_duplicates_and_preserves_protocols() {
        let v=preview_with_existing("HOST.example:1080:SECRET_USER:SECRET_PASSWORD\nhost.example:1080:SECRET_USER:SECRET_PASSWORD\nsocks5://u:p@other.example:80\nbad", "auto", &HashSet::new()).unwrap();
        assert!(!v.to_string().contains("SECRET"));
        assert_eq!(v["rows"][0]["kind"], "auto");
        assert_eq!(v["rows"][1]["status"], "duplicate");
        assert_eq!(v["rows"][2]["kind"], "socks5");
        assert_eq!(v["rows"][3]["status"], "error");
    }

    #[tokio::test]
    async fn protocol_hints_are_singleflight_expire_and_are_bound_to_the_front() {
        let cache = ProtocolCache::default();
        let front = crate::front_proxy::Config::default();
        let first = cache.entry(&front, "gateway.invalid", 1080).await;
        let same = cache.entry(&front, "gateway.invalid", 1080).await;
        assert!(std::sync::Arc::ptr_eq(&first, &same));
        let mut h = first.lock().await;
        h.kind = Some("socks5".into());
        h.updated = Some(std::time::Instant::now());
        assert_eq!(h.current().as_deref(), Some("socks5"));
        h.updated = Some(std::time::Instant::now() - std::time::Duration::from_secs(61));
        assert!(h.current().is_none());
        drop(h);
        let mut changed = front.clone();
        changed.password = "another-front-credential".into();
        assert!(!std::sync::Arc::ptr_eq(
            &first,
            &cache.entry(&changed, "gateway.invalid", 1080).await
        ));
        assert!(!std::sync::Arc::ptr_eq(
            &first,
            &cache.entry(&front, "other.invalid", 1080).await
        ));
    }
}
