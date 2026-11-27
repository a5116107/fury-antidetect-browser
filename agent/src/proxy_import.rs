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
            proxy_list::validate_http_url(c)?;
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
pub fn preview(text: &str, protocol: &str) -> Result<Value> {
    let mut seen = HashSet::new();
    let rows = proxy_list::parse_import(text,protocol)?.into_iter().map(|(line, p)|match p {
        Ok(p) => {
            let duplicate=!seen.insert(p.identity());
            json!({"line":line,"kind":p.scheme,"host":p.host,"port":p.port,
                "has_auth":p.username.is_some(),"has_rotation":p.rotate_url.is_some(),
                "shape":format!("{:?}",p.shape),"status":if duplicate {"duplicate"} else {"valid"}})
        }
        Err(e)=>json!({"line":line,"status":if e.code=="header" {"header"} else {"error"},"code":e.code,"error":e.message}),
    }).collect::<Vec<_>>();
    Ok(json!({"rows":rows}))
}
pub async fn resolve(p: &mut ParsedProxy, front: Option<&Upstream>) -> Result<()> {
    if p.scheme == "auto" {
        p.scheme=crate::relay::sniff_import_kind(&p.host,p.port,front).await
            .ok_or_else(||anyhow::anyhow!("Protocol not identified through the configured route; select HTTP, HTTPS or SOCKS5 and retry"))?.into();
    }
    Ok(())
}
pub async fn save(store: &Store, text: &str, options: Options) -> Result<Value> {
    let rows = proxy_list::parse_import(text, &options.protocol)?;
    let front = store.front_proxy().await?.upstream()?;
    // Never overwrite an existing entry just because a paste repeats it.
    // Credentials/session usernames are part of identity, not just host:port.
    let mut existing = HashSet::new();
    for p in store.proxies().await? {
        if let Ok(p) = proxy_list::parse_line(&p.url()) {
            existing.insert(p.identity());
        }
    }
    let mut saved = Vec::new();
    let mut rejected = Vec::new();
    let mut skipped = Vec::new();
    let endpoints: HashSet<_> = rows
        .iter()
        .filter(|(line, _)| options.selected.as_ref().is_none_or(|s| s.contains(line)))
        .filter(|(line, _)| !options.kinds.contains_key(line))
        .filter_map(|(_, p)| p.as_ref().ok())
        .filter(|p| p.scheme == "auto")
        .map(|p| (p.host.clone(), p.port))
        .collect();
    use futures_util::{stream, StreamExt};
    let protocols: HashMap<_, _> = stream::iter(endpoints)
        .map(|(host, port)| {
            let front = front.as_ref();
            async move {
                let kind = crate::relay::sniff_import_kind(&host, port, front)
                    .await
                    .map(str::to_string);
                ((host, port), kind)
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
                .or_else(|| protocols.get(&key).and_then(Option::as_ref))
            {
                p.scheme = kind.clone();
            } else {
                rejected.push(json!({"line":line,"code":"autoProtocol","error":"Protocol not identified through the configured route; select a protocol and retry"}));
                continue;
            }
        }
        if !existing.insert(p.identity()) {
            skipped.push(json!({"line":line,"code":"duplicate"}));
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
            Ok(id)=>saved.push(json!({"id":id,"line":line,"host":p.host,"port":p.port,"kind":p.scheme,"shape":format!("{:?}",p.shape)})),
            Err(_)=>{existing.remove(&p.identity());rejected.push(json!({"line":line,"code":"saveFailed","error":"Saving this proxy failed; existing entries were preserved"}));}
        }
    }
    Ok(json!({"saved":saved,"rejected":rejected,"skipped":skipped}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_has_no_secrets_marks_duplicates_and_preserves_protocols() {
        let v=preview("HOST.example:1080:SECRET_USER:SECRET_PASSWORD\nhost.example:1080:SECRET_USER:SECRET_PASSWORD\nsocks5://u:p@other.example:80\nbad", "auto").unwrap();
        assert!(!v.to_string().contains("SECRET"));
        assert_eq!(v["rows"][0]["kind"], "auto");
        assert_eq!(v["rows"][1]["status"], "duplicate");
        assert_eq!(v["rows"][2]["kind"], "socks5");
        assert_eq!(v["rows"][3]["status"], "error");
    }
}
