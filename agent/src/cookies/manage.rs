// SPDX-License-Identifier: AGPL-3.0-or-later
//! Exact, optimistic Cookie operations. The running browser remains the only
//! data source; opaque cursors contain no Cookie values or retained snapshots.
use super::Cdp;
use anyhow::Result;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::future::Future;
mod importing;
mod exporting;
mod cleaning;
mod gecko_metadata;
pub(crate) use importing::{deferred_prepare, deferred_preview, Token as ImportToken};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    ReadUrls { urls: Vec<String> },
    SiteCapabilities {},
    SitePlan {input:cleaning::Input},
    SiteApply {input:cleaning::Input,token:cleaning::Token,ack:bool},
    ExportPreview {scope:exporting::Scope,format:exporting::Format},
    ExportRead {scope:exporting::Scope,format:exporting::Format,token:exporting::Token,ack:bool},
    ImportPreview {
        input: fury_shared::cookie_input::Input,
        #[serde(default)] token: Option<importing::Token>,
        #[serde(default)] offset: usize,
        #[serde(default = "page_size")] limit: usize,
    },
    ImportApply {
        input: fury_shared::cookie_input::Input,
        token: importing::Token,
        selected: Vec<usize>,
    },
    List(ListQuery),
    Get {
        id: String,
        revision: String,
        #[serde(default)]
        reveal: bool,
    },
    Create {
        cookie: Value,
        #[serde(default)]
        reveal: bool,
    },
    Update {
        id: String,
        revision: String,
        cookie: Value,
        #[serde(default)]
        reveal: bool,
    },
    Delete {
        targets: Vec<Target>,
    },
}
fn page_size() -> usize {
    100
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListQuery {
    #[serde(default)] query: String,
    #[serde(default)] domain: Option<String>,
    #[serde(default)] session: Option<bool>,
    #[serde(default)] cursor: Option<String>,
    #[serde(default = "page_size")] limit: usize,
    #[serde(default)] reveal: bool,
}
impl Request {
    pub fn authority(&self) -> fury_shared::api::ProfileDataAction {
        use fury_shared::api::ProfileDataAction::*;
        match self {
            Self::SiteCapabilities{}|Self::SitePlan{..}|Self::SiteApply{..} => SiteData,
            Self::List(ListQuery { reveal: false, .. }) | Self::Get { reveal: false, .. } => CookiesMetadata,
            Self::ReadUrls { .. } | Self::List(_) | Self::Get { .. } | Self::ExportPreview {..} | Self::ExportRead {..} => CookiesExport,
            _ => CookiesImport,
        }
    }
    pub fn read_only(&self) -> bool {
        matches!(self, Self::ReadUrls { .. } | Self::List(_) | Self::Get { .. } | Self::ImportPreview { .. } | Self::ExportPreview {..} | Self::ExportRead {..} | Self::SiteCapabilities{} | Self::SitePlan{..})
    }
    pub fn batched(&self) -> bool { matches!(self,Self::ImportApply{..}|Self::SiteCapabilities{}|Self::SitePlan{..}|Self::SiteApply{..}) }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: String,
    pub revision: String,
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
struct Key {
    name: String,
    domain: String,
    path: String,
    partition: Option<Value>,
}
impl Key {
    fn from(cookie: &Value, chromium: bool) -> Option<Self> {
        if cookie["partitionKeyOpaque"] == true {
            return None;
        }
        let partition = match cookie.get("partitionKey") {
            None | Some(Value::Null) => None,
            Some(key) => {
                let top = key["topLevelSite"].as_str()?;
                let ancestor = key["hasCrossSiteAncestor"].as_bool()?;
                if key.as_object()?.len() != 2 || !valid_origin(top) {
                    return None;
                }
                Some(json!({"topLevelSite":top,"hasCrossSiteAncestor":ancestor}))
            }
        };
        let partition = if chromium {
            if cookie.get("partition").is_some() { return None; }
            partition
        } else {
            let native = cookie.get("partition")?;
            let store = native["storeId"].as_str()?;
            let first_party = native["firstPartyDomain"].as_str()?;
            if native.as_object()?.len() != 3 || native["type"] != "gecko"
                || !gecko_store(store) || !first_party_domain(first_party)
                || cookie["hostOnly"].as_bool()? != !cookie["domain"].as_str()?.starts_with('.') {
                return None;
            }
            Some(json!({"type":"gecko","storeId":store,"firstPartyDomain":first_party,"partitionKey":partition}))
        };
        Some(Self {
            name: cookie["name"].as_str()?.into(),
            domain: cookie["domain"].as_str()?.into(),
            path: cookie["path"].as_str()?.into(),
            partition,
        })
    }
}

fn coded(code: &'static str) -> anyhow::Error {
    crate::ipc::Coded {
        code,
        message: code.into(),
    }
    .into()
}
fn check(ok: bool, code: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(coded(code))
    }
}
/// Resource URL selection is not the broader site/partition scope used by
/// file exports. Parse once before any browser access; never fetch these URLs.
pub(crate) fn cookie_urls(input: &[String]) -> Result<Vec<reqwest::Url>> {
    check(!input.is_empty() && input.len() <= 50, "ce.invalidSite")?;
    input.iter().map(|value| {
        check(value.len() <= 2048 && value.trim() == value && !value.chars().any(|c| c.is_control() || c == '\\'), "ce.invalidSite")?;
        let url = reqwest::Url::parse(value).map_err(|_| coded("ce.invalidSite"))?;
        check(matches!(url.scheme(), "http" | "https") && url.host_str().is_some() && url.username().is_empty() && url.password().is_none(), "ce.invalidSite")?;
        Ok(url)
    }).collect()
}
fn valid_origin(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https") && url.origin().ascii_serialization() == value
    })
}
#[cfg(test)]
tokio::task_local! {
    static TEST_NOW: std::cell::Cell<i64>;
}
fn now() -> f64 {
    #[cfg(test)]
    if let Ok(value) = TEST_NOW.try_with(std::cell::Cell::get) {
        return value as f64;
    }
    time::OffsetDateTime::now_utc().unix_timestamp() as f64
}
fn session(cookie: &Value) -> bool {
    cookie["session"]
        .as_bool()
        .unwrap_or_else(|| cookie["expires"].as_f64().is_none_or(|v| v <= 0.0))
}

fn gecko_store(value: &str) -> bool {
    value == "firefox-default" || value.strip_prefix("firefox-container-").is_some_and(|id|
        !id.is_empty() && id.len() <= 10 && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit()))
}
fn first_party_domain(value: &str) -> bool {
    value.is_empty() || (value.len() <= 253 && !value.chars().any(|c| c.is_whitespace() || c.is_control())
        && reqwest::Url::parse(&format!("https://{value}/")).is_ok_and(|url|
            url.host_str() == Some(value) && url.username().is_empty() && url.password().is_none()
                && url.port().is_none() && url.path() == "/" && url.query().is_none() && url.fragment().is_none()))
}
/// Preserve native provenance; portable new input deliberately targets the
/// default store, while unknown/foreign native metadata is never flattened.
fn gecko_draft(raw: &Value) -> Result<Value> {
    check(raw["partitionKeyOpaque"] != true, "ck.partitionUnknown")?;
    let mut portable = raw.clone();
    let object = portable.as_object_mut().ok_or_else(|| coded("ck.invalid"))?;
    let partition = object.remove("partition").unwrap_or_else(||
        json!({"type":"gecko","storeId":"firefox-default","firstPartyDomain":""}));
    check(partition.as_object().is_some_and(|p|p.len()==3) && partition["type"]=="gecko"
        && partition["storeId"].as_str().is_some_and(gecko_store)
        && partition["firstPartyDomain"].as_str().is_some_and(first_party_domain), "ck.partitionUnknown")?;
    // The pinned engine's FPI and CHIPS setters are separately qualified;
    // combining them did not retain the requested identity on native readback.
    check(partition["firstPartyDomain"] == "" || object.get("partitionKey").is_none(), "ck.partitionUnknown")?;
    check(!["priority","sameParty","sourceScheme","sourcePort","partitionKeyOpaque"].iter().any(|name|object.contains_key(*name)), "ck.partitionUnknown")?;
    let mut out = draft(&portable)?;
    out["hostOnly"] = json!(!out["domain"].as_str().unwrap().starts_with('.'));
    out["partition"] = partition;
    check(Key::from(&out, false).is_some(), "ck.partitionUnknown")?;
    Ok(out)
}

/// Management is stricter than batch normalization: field loss and browser
/// expiry clamping must not look like an exact successful save.
fn draft(raw: &Value) -> Result<Value> {
    let object = raw.as_object().ok_or_else(|| coded("ck.invalid"))?;
    check(
        object.keys().all(|key| {
            matches!(
                key.as_str(),
                "name"
                    | "value"
                    | "domain"
                    | "path"
                    | "secure"
                    | "httpOnly"
                    | "sameSite"
                    | "expires"
                    | "expiry"
                    | "expirationDate"
                    | "priority"
                    | "sameParty"
                    | "sourceScheme"
                    | "sourcePort"
                    | "partitionKey"
                    | "partitionKeyOpaque"
                    | "partition"
                    | "session"
                    | "size"
                    | "hostOnly"
            )
        }),
        "ck.invalid",
    )?;
    for field in ["expires", "expiry", "expirationDate"] {
        check(
            object.get(field).is_none_or(|value| value.is_number()),
            "ck.invalidExpiry",
        )?;
    }
    let name = raw["name"].as_str().ok_or_else(|| coded("ck.invalid"))?;
    let value = raw["value"].as_str().ok_or_else(|| coded("ck.invalid"))?;
    check(
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?={} ".contains(&byte)),
        "ck.invalid",
    )?;
    check(
        !value.chars().any(|c| c.is_control() || c == ';') && name.len() + value.len() <= 4096,
        "ck.invalid",
    )?;
    let input_domain = raw["domain"]
        .as_str()
        .ok_or_else(|| coded("ck.invalidDomain"))?;
    let domain_cookie = input_domain.starts_with('.');
    if let Some(host_only) = object.get("hostOnly") {
        check(
            host_only.as_bool() == Some(!domain_cookie),
            "ck.invalidDomain",
        )?;
    }
    let host = input_domain.strip_prefix('.').unwrap_or(input_domain);
    check(
        !host.is_empty()
            && !host.starts_with('.')
            && !host.ends_with('.')
            && host.len() <= 253
            && !host
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || "/@?#\\".contains(c)),
        "ck.invalidDomain",
    )?;
    let url =
        reqwest::Url::parse(&format!("https://{host}/")).map_err(|_| coded("ck.invalidDomain"))?;
    check(
        url.port().is_none() && url.username().is_empty() && url.password().is_none(),
        "ck.invalidDomain",
    )?;
    let host = url.host_str().ok_or_else(|| coded("ck.invalidDomain"))?;
    let ip = host
        .trim_matches(['[', ']'])
        .parse::<std::net::IpAddr>()
        .is_ok();
    check(!(domain_cookie && ip), "ck.invalidDomain")?;
    if !ip && host != "localhost" {
        check(
            !psl::suffix(host.as_bytes())
                .is_some_and(|suffix| suffix.is_known() && psl::domain(host.as_bytes()).is_none()),
            "ck.invalidDomain",
        )?;
        check(!domain_cookie || host.contains('.'), "ck.invalidDomain")?;
    }
    let domain = if domain_cookie {
        format!(".{host}")
    } else {
        host.into()
    };
    let path = raw["path"].as_str().unwrap_or("/");
    check(
        path.starts_with('/')
            && path.len() <= 2048
            && !path.chars().any(|c| c.is_control() || c == ';'),
        "ck.invalid",
    )?;
    for flag in ["secure", "httpOnly", "session", "sameParty"] {
        check(
            object.get(flag).is_none_or(|v| v.is_boolean()),
            "ck.invalid",
        )?;
    }
    if let Some(same) = object.get("sameSite") {
        check(
            same.as_str().is_some_and(|v| {
                ["strict", "lax", "none", "no_restriction", "unspecified"]
                    .contains(&v.to_ascii_lowercase().as_str())
            }),
            "ck.invalid",
        )?;
    }
    let secure = raw["secure"].as_bool().unwrap_or(false);
    let http_only = raw["httpOnly"].as_bool().unwrap_or(false);
    let mut prepared = super::prepare_chromium(std::slice::from_ref(raw))
        .map_err(|_| coded("ck.partitionUnknown"))?;
    check(prepared.len() == 1, "ck.invalid")?;
    let mut out = prepared.remove(0);
    out["domain"] = json!(domain);
    out["path"] = json!(path);
    out["secure"] = json!(secure);
    out["httpOnly"] = json!(http_only);
    out.as_object_mut().unwrap().remove("url");
    check(out["sameSite"] != "None" || secure, "ck.invalid")?;
    check(!name.starts_with("__Secure-") || secure, "ck.invalid")?;
    check(
        !name.starts_with("__Host-") || (secure && !domain_cookie && path == "/"),
        "ck.invalid",
    )?;
    check(
        !(name.starts_with("__Http-") || name.starts_with("__Host-Http-")) || (secure && http_only),
        "ck.invalid",
    )?;
    if let Some(expiry) = out.get("expires") {
        check(
            expiry
                .as_f64()
                .is_some_and(|v| v > now() && v <= now() + 400.0 * 86400.0),
            "ck.invalidExpiry",
        )?;
    }
    if let Some(priority) = out.get("priority") {
        check(
            priority
                .as_str()
                .is_some_and(|v| ["Low", "Medium", "High"].contains(&v)),
            "ck.invalid",
        )?;
    }
    if let Some(scheme) = out.get("sourceScheme") {
        check(
            scheme
                .as_str()
                .is_some_and(|v| ["Unset", "NonSecure", "Secure"].contains(&v)),
            "ck.invalid",
        )?;
    }
    if let Some(port) = out.get("sourcePort") {
        check(
            port.as_i64()
                .is_some_and(|v| v == -1 || (1..=65535).contains(&v)),
            "ck.invalid",
        )?;
    }
    check(Key::from(&out, true).is_some(), "ck.partitionUnknown")?;
    if out.get("partitionKey").is_some() {
        check(secure, "ck.invalid")?;
    }
    Ok(out)
}

struct Observed {
    key: Option<Key>,
    raw: Value,
    id: String,
    revision: String,
}
impl Observed {
    fn editable(&self) -> bool {
        self.key.is_some() && !(self.raw["partition"]["type"] == "gecko"
            && self.raw["partition"]["firstPartyDomain"] != "" && self.raw.get("partitionKey").is_some())
    }
}
struct Snapshot {
    rows: Vec<Observed>,
    complete: bool,
    chromium: bool,
}
struct Tags<'a> {
    vault: &'a crate::vault::Vault,
    profile: &'a str,
    context: &'a str,
}
// Preserve the existing tag namespace for imported previews while sharing
// the same collection revision with exports.
fn snapshot_version(snapshot: &Snapshot, tags: &Tags<'_>) -> Result<String> {
    let mut rows = snapshot
        .rows
        .iter()
        .map(|row| (&row.id, &row.revision))
        .collect::<Vec<_>>();
    rows.sort();
    tags.tag("import-jar", &json!(rows))
}
fn matching_tag(expected:&str,provided:&str)->bool {
    expected.len()==64 && provided.len()==64 && expected.as_bytes().iter().zip(provided.as_bytes()).fold(0u8,|diff,(a,b)|diff|(a^b))==0
}
impl Tags<'_> {
    fn tag(&self, purpose: &str, value: &Value) -> Result<String> {
        self.vault.authenticate(
            format!("fury-cookie-{purpose}:{}", self.profile).as_bytes(),
            &serde_json::to_vec(value)?,
        )
    }
    fn observed(&self, raw: Value, chromium: bool, index: usize) -> Result<Observed> {
        let key = Key::from(&raw, chromium);
        let identity = match &key {
            Some(key) => serde_json::to_value(key)?,
            None => json!({"unknown":index,"raw":raw}),
        };
        let id = self.tag("key", &identity)?;
        let revision = self.tag("revision", &json!({"id":id,"cookie":raw}))?;
        Ok(Observed {
            key,
            raw,
            id,
            revision,
        })
    }
}
impl Snapshot {
    fn new(raw: Vec<Value>, chromium: bool, tags: &Tags<'_>) -> Result<Self> {
        check(
            raw.len() <= 25000 && serde_json::to_vec(&raw)?.len() <= 64 * 1024 * 1024,
            "ck.tooLarge",
        )?;
        check(
            raw.iter().all(|row| {
                row.is_object()
                    && row["name"].is_string()
                    && row["domain"].is_string()
                    && row["path"].is_string()
            }),
            "ck.outcomeUnknown",
        )?;
        let rows = raw
            .into_iter()
            .enumerate()
            .map(|(index, row)| tags.observed(row, chromium, index))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            rows,
            complete: chromium,
            chromium,
        })
    }
    fn find(&self, key: &Key) -> Option<&Observed> {
        self.rows.iter().find(|row| row.key.as_ref() == Some(key))
    }
    fn target(&self, target: &Target) -> Result<&Observed> {
        let row = self
            .rows
            .iter()
            .find(|row| row.id == target.id)
            .ok_or_else(|| coded("ck.changed"))?;
        check(row.revision == target.revision, "ck.changed")?;
        check(row.editable(), "ck.partitionUnknown")?;
        Ok(row)
    }
}
fn record(row: &Observed, reveal: bool) -> Value {
    let mut cookie = serde_json::Map::new();
    for name in [
        "name",
        "domain",
        "path",
        "expires",
        "session",
        "httpOnly",
        "secure",
        "sameSite",
        "priority",
        "sameParty",
        "sourceScheme",
        "sourcePort",
        "partitionKey",
        "partitionKeyOpaque",
        "partition",
        "hostOnly",
        "size",
    ] {
        if let Some(value) = row.raw.get(name) {
            cookie.insert(name.into(), value.clone());
        }
    }
    if reveal {
        if let Some(value) = row.raw.get("value") {
            cookie.insert("value".into(), value.clone());
        }
    }
    json!({"id":row.id,"revision":row.revision,"cookie":cookie,"editable":row.editable(),"session":session(&row.raw)})
}

trait Jar: Send {
    fn chromium(&self) -> bool;
    fn complete(&self) -> bool { self.chromium() }
    fn normalize(&self, cookie: &Value) -> Result<Value> { draft(cookie) }
    fn read(&mut self) -> BoxFuture<'_, Result<Vec<Value>>>;
    fn write<'a>(&'a mut self, cookie: &'a Value) -> BoxFuture<'a, Result<()>>;
    fn write_batch<'a>(&'a mut self,cookies:&'a [Value])->BoxFuture<'a,Result<()>> {
        Box::pin(async move {for cookie in cookies {self.write(cookie).await?;}Ok(())})
    }
    fn storage<'a>(&'a mut self,_origin:&'a str,_kind:cleaning::Kind)->BoxFuture<'a,Result<cleaning::Storage>> {Box::pin(async{Err(coded("sc.pageRequired"))})}
    fn clear_storage<'a>(&'a mut self,_origin:&'a str,_kind:cleaning::Kind,_expected:&'a cleaning::Storage)->BoxFuture<'a,Result<()>> {Box::pin(async{Err(coded("sc.unsupported"))})}
    fn http_cache(&mut self)->BoxFuture<'_,Result<super::http_cache::Observation>> {Box::pin(async{Err(coded("sc.httpUnsupported"))})}
    fn clear_http_cache<'a>(&'a mut self,_origin:&'a str,_expected:&'a super::http_cache::Observation)->BoxFuture<'a,Result<()>> {Box::pin(async{Err(coded("sc.httpUnsupported"))})}
}
struct ChromiumJar(Cdp);
impl Jar for ChromiumJar {
    fn http_cache(&mut self)->BoxFuture<'_,Result<super::http_cache::Observation>> {Box::pin(super::http_cache::inspect(&mut self.0))}
    fn clear_http_cache<'a>(&'a mut self,origin:&'a str,expected:&'a super::http_cache::Observation)->BoxFuture<'a,Result<()>> {Box::pin(super::http_cache::clear(&mut self.0,origin,expected))}
    fn chromium(&self) -> bool {
        true
    }
    fn read(&mut self) -> BoxFuture<'_, Result<Vec<Value>>> {
        Box::pin(async move {
            self.0.call("Storage.getCookies", json!({})).await?["cookies"]
                .as_array()
                .cloned()
                .ok_or_else(|| coded("ck.outcomeUnknown"))
        })
    }
    fn write<'a>(&'a mut self, cookie: &'a Value) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.0
                .call("Storage.setCookies", json!({"cookies":[cookie]}))
                .await
                .map(|_| ())
        })
    }
    fn write_batch<'a>(&'a mut self,cookies:&'a [Value])->BoxFuture<'a,Result<()>> {
        Box::pin(async move {self.0.call("Storage.setCookies",json!({"cookies":cookies})).await.map(|_|())})
    }
    fn storage<'a>(&'a mut self,origin:&'a str,kind:cleaning::Kind)->BoxFuture<'a,Result<cleaning::Storage>> {Box::pin(self.inspect_storage(origin,kind,None))}
    fn clear_storage<'a>(&'a mut self,origin:&'a str,kind:cleaning::Kind,expected:&'a cleaning::Storage)->BoxFuture<'a,Result<()>> {Box::pin(async move{self.inspect_storage(origin,kind,Some(expected)).await.map(|_|())})}
}
struct GeckoJar<'a>(&'a str, std::path::PathBuf);
impl Jar for GeckoJar<'_> {
    fn complete(&self) -> bool { super::gecko_bridge::available(self.0) }
    fn normalize(&self, cookie: &Value) -> Result<Value> { gecko_draft(cookie) }
    fn storage<'a>(&'a mut self,origin:&'a str,kind:cleaning::Kind)->BoxFuture<'a,Result<cleaning::Storage>> {Box::pin(self.inspect_storage(origin,kind,None))}
    fn clear_storage<'a>(&'a mut self,origin:&'a str,kind:cleaning::Kind,expected:&'a cleaning::Storage)->BoxFuture<'a,Result<()>> {Box::pin(async move{self.inspect_storage(origin,kind,Some(expected)).await.map(|_|())})}
    fn chromium(&self) -> bool {
        false
    }
    fn read(&mut self) -> BoxFuture<'_, Result<Vec<Value>>> {
        if super::gecko_bridge::available(self.0) {
            Box::pin(super::gecko_bridge::export(self.0))
        } else {
            Box::pin(super::super::bidi::export(self.0))
        }
    }
    fn write<'a>(&'a mut self, cookie: &'a Value) -> BoxFuture<'a, Result<()>> {
        Box::pin(super::gecko_bridge::write(self.0, std::slice::from_ref(cookie)))
    }
    fn write_batch<'a>(&'a mut self, cookies: &'a [Value]) -> BoxFuture<'a, Result<()>> {
        Box::pin(super::gecko_bridge::write(self.0, cookies))
    }
}

async fn read(jar: &mut impl Jar, tags: &Tags<'_>) -> Result<Snapshot> {
    let chromium = jar.chromium();
    let mut snapshot = Snapshot::new(jar.read().await?, chromium, tags)?;
    snapshot.complete = jar.complete() && (chromium || (snapshot.rows.iter().all(|row|row.key.is_some())
        && snapshot.rows.iter().map(|row|row.id.as_str()).collect::<std::collections::HashSet<_>>().len() == snapshot.rows.len()));
    Ok(snapshot)
}
fn tombstone(cookie: &Value) -> Result<Value> {
    if cookie["partition"]["type"] == "gecko" {
        let mut out = cookie.clone();
        out["value"] = json!("");
        out["expires"] = json!(1);
        out.as_object_mut().unwrap().remove("session");
        return Ok(out);
    }
    let mut rows = super::prepare_chromium(std::slice::from_ref(cookie))?;
    let mut out = rows.remove(0);
    out["value"] = json!("");
    out["expires"] = json!(1);
    Ok(out)
}
fn matches_draft(observed: &Observed, wanted: &Value) -> bool {
    session(&observed.raw) == wanted.get("expires").is_none()
        && wanted.as_object().is_some_and(|object| {
            object.iter().all(|(name, value)| {
                if name == "expires" {
                    observed.raw[name].as_f64() == value.as_f64()
                } else {
                    &observed.raw[name] == value
                }
            })
        })
}

fn peers_unchanged(before: &Snapshot, after: &Snapshot, touched: &[&Key]) -> bool {
    let revisions: std::collections::HashMap<_, _> = after
        .rows
        .iter()
        .map(|row| (&row.id, &row.revision))
        .collect();
    before
        .rows
        .iter()
        .filter(|row| row.key.as_ref().is_none_or(|key| !touched.contains(&key)))
        .all(|old| {
            revisions
                .get(&old.id)
                .is_some_and(|revision| *revision == &old.revision)
        })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    snapshot: String,
    filter: String,
    offset: usize,
}
fn list(
    snapshot: Snapshot,
    tags: &Tags<'_>,
    query: ListQuery,
) -> Result<Value> {
    let ListQuery { query, domain, session: only_session, cursor, limit, reveal } = query;
    check(
        query.len() <= 200
            && domain.as_ref().is_none_or(|v| v.len() <= 253)
            && (1..=200).contains(&limit),
        "ck.invalid",
    )?;
    let query = query.trim().to_lowercase();
    let filter = tags.tag("filter", &json!([tags.context, query, domain, only_session]))?;
    let mut rows: Vec<_> = snapshot
        .rows
        .iter()
        .filter(|row| {
            let name = row.raw["name"].as_str().unwrap_or("").to_lowercase();
            let host = row.raw["domain"].as_str().unwrap_or("");
            (query.is_empty() || name.contains(&query) || host.to_lowercase().contains(&query))
                && domain.as_deref().is_none_or(|domain| domain == host)
                && only_session.is_none_or(|wanted| wanted == session(&row.raw))
        })
        .collect();
    rows.sort_by(|a, b| {
        (
            a.raw["domain"].as_str(),
            a.raw["name"].as_str(),
            a.raw["path"].as_str(),
            &a.id,
        )
            .cmp(&(
                b.raw["domain"].as_str(),
                b.raw["name"].as_str(),
                b.raw["path"].as_str(),
                &b.id,
            ))
    });
    let revision = tags.tag(
        "snapshot",
        &json!(rows
            .iter()
            .map(|row| (&row.id, &row.revision))
            .collect::<Vec<_>>()),
    )?;
    let offset = if let Some(cursor) = cursor {
        check(cursor.len() <= 1024, "ck.changed")?;
        let (body, signature) = cursor.split_once('.').ok_or_else(|| coded("ck.changed"))?;
        let raw = URL_SAFE_NO_PAD
            .decode(body)
            .map_err(|_| coded("ck.changed"))?;
        let parsed: Cursor = serde_json::from_slice(&raw).map_err(|_| coded("ck.changed"))?;
        let value = serde_json::to_value(&parsed)?;
        check(
            tags.tag("cursor", &value)? == signature
                && parsed.snapshot == revision
                && parsed.filter == filter
                && parsed.offset <= rows.len(),
            "ck.changed",
        )?;
        parsed.offset
    } else {
        0
    };
    let end = (offset + limit).min(rows.len());
    let next = if end < rows.len() {
        let next = Cursor {
            snapshot: revision.clone(),
            filter,
            offset: end,
        };
        Some(format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&next)?),
            tags.tag("cursor", &serde_json::to_value(next)?)?
        ))
    } else {
        None
    };
    let mut domains = std::collections::BTreeMap::<String, usize>::new();
    for row in &snapshot.rows {
        *domains
            .entry(row.raw["domain"].as_str().unwrap_or("").into())
            .or_default() += 1;
    }
    Ok(
        json!({"records":rows[offset..end].iter().map(|row|record(row,reveal)).collect::<Vec<_>>(),"total":rows.len(),
        "environment_total":snapshot.rows.len(),"next_cursor":next,"snapshot_revision":revision,"complete":snapshot.complete,
        "engine":if snapshot.chromium{"chromium"}else{"gecko"},"can_modify":snapshot.complete,"domains":domains}),
    )
}

async fn remove(jar: &mut impl Jar, tags: &Tags<'_>, key: &Key, expected: &str) -> Result<bool> {
    let current = read(jar, tags).await?;
    check(current.complete, "ck.partitionUnknown")?;
    let Some(row) = current.find(key) else {
        return Ok(true);
    };
    if row.revision != expected {
        return Ok(false);
    }
    check(row.editable(), "ck.partitionUnknown")?;
    let marker = tombstone(&row.raw)?;
    let _write = jar.write(&marker).await;
    let after = read(jar, tags).await?;
    Ok(after.complete && after.find(key).is_none() && peers_unchanged(&current, &after, &[key]))
}

async fn execute<J, A, F>(
    jar: &mut J,
    tags: &Tags<'_>,
    request: Request,
    mut authorize: A,
) -> Result<Value>
where
    J: Jar,
    A: FnMut() -> F,
    F: Future<Output = Result<()>> + Send,
{
    match request {
        Request::ReadUrls { urls } => exporting::read_urls(jar, tags, &urls).await,
        other @ (Request::SiteCapabilities{}|Request::SitePlan{..}|Request::SiteApply{..}) => cleaning::run(jar,tags,other,move |_|authorize()).await,
        other @ (Request::ExportPreview{..}|Request::ExportRead{..}) => exporting::run(jar,tags,other,authorize).await,
        other @ (Request::ImportPreview{..}|Request::ImportApply{..}) => importing::run(jar,tags,other,move |_|authorize()).await,
        Request::List(query) => list(read(jar, tags).await?, tags, query),
        Request::Get {
            id,
            revision,
            reveal,
        } => {
            let snapshot = read(jar, tags).await?;
            let row = snapshot
                .rows
                .iter()
                .find(|row| row.id == id && row.revision == revision)
                .ok_or_else(|| coded("ck.changed"))?;
            Ok(json!({"record":record(row,reveal)}))
        }
        Request::Delete { targets } => {
            check(jar.complete(), "ck.partitionUnknown")?;
            check(!targets.is_empty() && targets.len() <= 100, "ck.invalid")?;
            let snapshot = read(jar, tags).await?;
            check(snapshot.complete, "ck.partitionUnknown")?;
            let mut seen = std::collections::HashSet::new();
            for target in &targets {
                check(seen.insert(&target.id), "ck.invalid")?;
                snapshot.target(target)?;
            }
            let mut results = Vec::new();
            let mut stopped = false;
            for target in targets {
                let status = if stopped {
                    "not_run"
                } else {
                    authorize().await?;
                    let row = snapshot.target(&target)?;
                    match remove(jar, tags, row.key.as_ref().unwrap(), &row.revision).await {
                        Ok(true) => "applied",
                        Ok(false) => {
                            stopped = true;
                            "changed"
                        }
                        Err(_) => {
                            stopped = true;
                            "needs_review"
                        }
                    }
                };
                results.push(json!({"id":target.id,"state":status}));
            }
            Ok(json!({"state":if stopped{"needs_review"}else{"applied"},"results":results}))
        }
        other => save(jar, tags, other, authorize).await,
    }
}

async fn save<J, A, F>(
    jar: &mut J,
    tags: &Tags<'_>,
    request: Request,
    mut authorize: A,
) -> Result<Value>
where
    J: Jar,
    A: FnMut() -> F,
    F: Future<Output = Result<()>> + Send,
{
    let (old, cookie, reveal) = match request {
        Request::Create { cookie, reveal } => (None, cookie, reveal),
        Request::Update {
            id,
            revision,
            cookie,
            reveal,
        } => (Some(Target { id, revision }), cookie, reveal),
        _ => return Err(coded("ck.invalid")),
    };
    check(jar.complete(), "ck.partitionUnknown")?;
    let wanted = jar.normalize(&cookie)?;
    let key = Key::from(&wanted, jar.chromium()).ok_or_else(|| coded("ck.partitionUnknown"))?;
    let snapshot = read(jar, tags).await?;
    check(snapshot.complete, "ck.partitionUnknown")?;
    let original = old
        .as_ref()
        .map(|target| snapshot.target(target))
        .transpose()?;
    let changed_key = original.is_some_and(|row| row.key.as_ref() != Some(&key));
    if original.is_none() || changed_key {
        check(snapshot.find(&key).is_none(), "ck.changed")?;
    }
    authorize().await?;
    let write = jar.write(&wanted).await;
    let observed = match read(jar, tags).await {
        Ok(snapshot) => snapshot,
        Err(_) => return Ok(json!({"state":"needs_review"})),
    };
    let Some(saved) = observed
        .find(&key)
        .filter(|row| matches_draft(row, &wanted))
    else {
        let unchanged = original.is_some_and(|old| {
            observed
                .find(old.key.as_ref().unwrap())
                .is_some_and(|row| row.revision == old.revision)
        });
        return Ok(
            json!({"state":if write.is_err() && (unchanged || (original.is_none() && observed.find(&key).is_none())){"not_applied"}else{"needs_review"}}),
        );
    };
    let mut touched = vec![&key];
    if let Some(old) = original {
        touched.push(old.key.as_ref().unwrap());
    }
    // Cookie capacity eviction and independent page changes are not a clean
    // exact save. Preserve remaining entries rather than manufacturing rollback.
    if !peers_unchanged(&snapshot, &observed, &touched) {
        return Ok(json!({"state":"needs_review"}));
    }
    if changed_key {
        let old = original.unwrap();
        authorize().await?;
        match remove(jar, tags, old.key.as_ref().unwrap(), &old.revision).await {
            Ok(true) => {}
            _ => {
                authorize().await?;
                let compensated = remove(jar, tags, &key, &saved.revision)
                    .await
                    .unwrap_or(false);
                return Ok(json!({"state":if compensated{"compensated"}else{"needs_review"}}));
            }
        }
        let final_state = match read(jar, tags).await {
            Ok(snapshot) => snapshot,
            Err(_) => return Ok(json!({"state":"needs_review"})),
        };
        if let Some(row) = final_state
            .find(&key)
            .filter(|row| row.revision == saved.revision)
        {
            return Ok(json!({"state":"applied","record":record(row,reveal)}));
        }
        return Ok(json!({"state":"needs_review"}));
    }
    Ok(json!({"state":"applied","record":record(saved,reveal)}))
}

pub async fn run<A,F>(ws:&str,profile:&str,context:&str,vault:&crate::vault::Vault,request:Request,mut checkpoint:A)->Result<Value>
where A:FnMut(bool)->F,F:Future<Output=Result<()>>+Send {
    let batched=matches!(request,Request::ImportPreview{..}|Request::ImportApply{..});
    let tags=Tags{vault,profile:if batched{context}else{profile},context};
    let cleaning=matches!(request,Request::SiteCapabilities{}|Request::SitePlan{..}|Request::SiteApply{..});
    if crate::bidi::is_endpoint(ws) {
        let mut jar=GeckoJar(ws, crate::paths::profile_dir(profile));
        if cleaning {cleaning::run(&mut jar,&tags,request,checkpoint).await}
        else if batched {importing::run(&mut jar,&tags,request,checkpoint).await}
        else {execute(&mut jar,&tags,request,move ||checkpoint(true)).await}
    }else{
        let mut jar=ChromiumJar(Cdp::connect(ws).await?);
        if cleaning {cleaning::run(&mut jar,&tags,request,checkpoint).await}
        else if batched {importing::run(&mut jar,&tags,request,checkpoint).await}
        else {execute(&mut jar,&tags,request,move ||checkpoint(true)).await}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_wire_defaults_fields_and_authority_remain_compatible() {
        let command: Request = serde_json::from_value(json!({"action":"list"})).unwrap();
        assert!(command.read_only());
        assert!(matches!(command.authority(), fury_shared::api::ProfileDataAction::CookiesMetadata));
        let Request::List(query) = command else { panic!("The list action keeps its wire name"); };
        assert!(query.query.is_empty() && query.domain.is_none() && query.session.is_none() && query.cursor.is_none());
        assert_eq!(query.limit, 100);
        assert!(!query.reveal);
        let command: Request = serde_json::from_value(json!({"action":"list","query":"filter","domain":"fixture.invalid",
            "session":true,"cursor":"opaque","limit":17,"reveal":true})).unwrap();
        assert!(command.read_only());
        assert!(matches!(command.authority(), fury_shared::api::ProfileDataAction::CookiesExport));
        let Request::List(query) = command else { panic!("The list action keeps its wire name"); };
        assert_eq!((query.query, query.domain, query.session, query.cursor, query.limit, query.reveal),
            ("filter".into(), Some("fixture.invalid".into()), Some(true), Some("opaque".into()), 17, true));
        for invalid in [json!({"action":"list","unknown":true}), json!({"action":"list","reveal":"true"}), json!({"action":"list","query":{}})] {
            assert!(serde_json::from_value::<Request>(invalid).is_err());
        }
    }

    #[derive(Default)]
    struct MemoryJar {
        rows: Vec<Value>,
        writes: usize,
        fail_at: Vec<usize>,
        changes: Vec<(usize, Key, String)>,
        reads: usize,
        fail_read: Option<usize>,
        local:Option<cleaning::Storage>,
        storage_writes:usize,
        recreate_local:bool,
        other_storage:Vec<(cleaning::Kind,cleaning::Storage)>,
        fail_clear_storage:bool,
        gecko:bool,
        native_gecko:bool,
        http:Option<super::super::http_cache::Observation>,
        http_writes:usize,
        http_unknown:bool,
    }
    impl Jar for MemoryJar {
        fn http_cache(&mut self)->BoxFuture<'_,Result<super::super::http_cache::Observation>> {Box::pin(async move{self.http.clone().ok_or_else(||coded("sc.httpUnsupported"))})}
        fn clear_http_cache<'a>(&'a mut self,_origin:&'a str,expected:&'a super::super::http_cache::Observation)->BoxFuture<'a,Result<()>> {Box::pin(async move{check(self.http.as_ref()==Some(expected),"sc.changed")?;self.http_writes+=1;if self.http_unknown{Err(coded("sc.needsReview"))}else{Ok(())}})}
        fn storage<'a>(&'a mut self,_origin:&'a str,kind:cleaning::Kind)->BoxFuture<'a,Result<cleaning::Storage>>{Box::pin(async move{
            let observed=if kind==cleaning::Kind::LocalStorage {self.local.as_ref()}else{self.other_storage.iter().find(|(k,_)|*k==kind).map(|(_,v)|v)};
            observed.cloned().ok_or_else(||coded("sc.pageRequired"))
        })}
        fn clear_storage<'a>(&'a mut self,_origin:&'a str,kind:cleaning::Kind,expected:&'a cleaning::Storage)->BoxFuture<'a,Result<()>>{Box::pin(async move{
            let observed=if kind==cleaning::Kind::LocalStorage {self.local.as_mut()}else{self.other_storage.iter_mut().find(|(k,_)|*k==kind).map(|(_,v)|v)}.ok_or_else(||coded("sc.pageRequired"))?;
            check(observed==expected,"sc.changed")?;self.storage_writes+=1;
            observed.items=if self.recreate_local{vec![json!(["new-key","SECRET_RECREATED"])]}else{vec![]};
            if self.fail_clear_storage {return Err(coded("sc.needsReview"));}Ok(())
        })}
        fn chromium(&self) -> bool {
            !self.gecko
        }
        fn complete(&self) -> bool { !self.gecko || self.native_gecko }
        fn normalize(&self, cookie:&Value)->Result<Value> {
            if self.gecko { gecko_draft(cookie) } else { draft(cookie) }
        }
        fn read(&mut self) -> BoxFuture<'_, Result<Vec<Value>>> {
            Box::pin(async move {
                self.reads += 1;
                if self.fail_read == Some(self.reads) {
                    anyhow::bail!("COOKIE_SECRET");
                }
                Ok(self.rows.clone())
            })
        }
        fn write<'a>(&'a mut self, cookie: &'a Value) -> BoxFuture<'a, Result<()>> {
            Box::pin(async move {
                self.writes += 1;
                for (_, key, value) in self.changes.iter().filter(|(at, _, _)| *at == self.writes) {
                    if let Some(row) = self
                        .rows
                        .iter_mut()
                        .find(|row| Key::from(row, !self.gecko).as_ref() == Some(key))
                    {
                        row["value"] = json!(value);
                    }
                }
                if self.fail_at.contains(&self.writes) {
                    anyhow::bail!("COOKIE_SECRET");
                }
                let key = Key::from(cookie, !self.gecko).unwrap();
                self.rows
                    .retain(|row| Key::from(row, !self.gecko).as_ref() != Some(&key));
                if cookie["expires"].as_f64() != Some(1.0) {
                    self.rows.push(cookie.clone());
                }
                Ok(())
            })
        }
    }

    async fn signed_preview_clock_contract(
        preview_action: &str,
        apply_action: &str,
        fields: Value,
        expired: &str,
        changed: &str,
    ) {
        const ISSUED_AT: i64 = 1_800_000_000;
        TEST_NOW.scope(std::cell::Cell::new(ISSUED_AT), async {
            for (clock_delta, tamper, expected) in [
                (-1, false, None),
                (600, false, None),
                (601, false, Some(expired)),
                (0, true, Some(changed)),
            ] {
                TEST_NOW.with(|clock| clock.set(ISSUED_AT));
                let vault = crate::vault::Vault::for_tests([71; 32]);
                let tags = Tags { vault: &vault, profile: "clock-fixture", context: "actor" };
                let original = vec![cookie("target", "shop.example.test", "/", "CLOCK_FIXTURE_VALUE")];
                let mut jar = MemoryJar { rows: original.clone(), ..Default::default() };
                let mut preview = fields.clone();
                preview["action"] = json!(preview_action);
                let plan = execute(&mut jar, &tags, request(preview), || async { Ok(()) }).await.unwrap();
                assert_eq!(plan["token"]["expires_at"], ISSUED_AT + 600);
                let mut command = fields.clone();
                command["action"] = json!(apply_action);
                command["token"] = plan["token"].clone();
                if tamper { command["token"]["expires_at"] = json!(ISSUED_AT + 1200); }
                if apply_action == "import_apply" { command["selected"] = json!([1]); }
                else { command["ack"] = json!(true); }
                TEST_NOW.with(|clock| clock.set(ISSUED_AT + clock_delta));
                let result = execute(&mut jar, &tags, request(command), || async { Ok(()) }).await;
                if let Some(code) = expected {
                    let error = result.unwrap_err();
                    assert_eq!(error.downcast_ref::<crate::ipc::Coded>().map(|e| e.code), Some(code));
                    assert_eq!((jar.writes, jar.storage_writes, jar.http_writes), (0, 0, 0));
                    assert_eq!(jar.rows, original);
                } else {
                    let output = result.unwrap_or_else(|error| panic!("{apply_action} at offset {clock_delta}: {error}"));
                    match apply_action {
                        "export_read" => {
                            assert!(output["text"].as_str().unwrap().contains("CLOCK_FIXTURE_VALUE"));
                            assert_eq!((jar.writes, jar.rows), (0, original));
                        }
                        "import_apply" => {
                            assert_eq!(output["applied"], 1);
                            assert!(jar.rows.iter().any(|row| row["name"] == "added"));
                        }
                        "site_apply" => {
                            assert_eq!(output["state"], "applied");
                            assert!(jar.rows.is_empty());
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }).await;
    }

    #[tokio::test]
    async fn signed_site_preview_clock_boundaries() {
        signed_preview_clock_contract("site_plan", "site_apply",
            json!({"input":{"origin":"https://shop.example.test/","cookies":true,"local_storage":false}}),
            "sc.expired", "sc.changed").await;
    }

    #[tokio::test]
    async fn signed_import_preview_clock_boundaries() {
        signed_preview_clock_contract("import_preview", "import_apply",
            json!({"input":{"text":"Cookie: added=IMPORTED_FIXTURE_VALUE","target":"https://shop.example.test/"}}),
            "ci.expired", "ci.changed").await;
    }

    #[tokio::test]
    async fn signed_export_preview_clock_boundaries() {
        signed_preview_clock_contract("export_preview", "export_read",
            json!({"scope":{"kind":"all"},"format":"json"}), "ce.expired", "ce.changed").await;
    }

    #[tokio::test]
    async fn compatibility_cookie_url_reads_preserve_fields_and_exact_resource_scope() {
        let vault=crate::vault::Vault::for_tests([59;32]);let tags=Tags{vault:&vault,profile:"url-reader",context:"api-token"};
        let mut partitioned=cookie("partitioned","shop.example.test","/cart","COOKIE_URL_SECRET");
        partitioned["secure"]=json!(true);partitioned["partitionKey"]=json!({"topLevelSite":"https://other.test","hasCrossSiteAncestor":true});
        let mut jar=MemoryJar{rows:vec![cookie("root",".example.test","/","COOKIE_URL_SECRET"),cookie("host","shop.example.test","/cart","COOKIE_URL_SECRET"),cookie("path-prefix","shop.example.test","/cartoon","COOKIE_URL_SECRET"),cookie("peer","peer.example.test","/","COOKIE_URL_PEER_SECRET"),partitioned.clone()],..Default::default()};
        let command=request(json!({"action":"read_urls","urls":["https://shop.example.test/cart/item?no_network=1","https://shop.example.test/cart/item"]}));
        assert!(command.read_only());assert!(matches!(command.authority(),fury_shared::api::ProfileDataAction::CookiesExport));
        let result=execute(&mut jar,&tags,command,||async{Ok(())}).await.unwrap();
        assert_eq!(result["cookies"].as_array().unwrap().len(),3);
        assert!(result["cookies"].as_array().unwrap().contains(&partitioned));
        assert!(!serde_json::to_string(&result).unwrap().contains("COOKIE_URL_PEER_SECRET"));
        let insecure=execute(&mut jar,&tags,request(json!({"action":"read_urls","urls":["http://shop.example.test/cart"]})),||async{Ok(())}).await.unwrap();
        assert_eq!(insecure["cookies"].as_array().unwrap().len(),2,"Secure cookies are excluded from HTTP");
        assert_eq!(jar.writes,0);
        jar.gecko=true;
        let error=execute(&mut jar,&tags,request(json!({"action":"read_urls","urls":["https://shop.example.test/"]})),||async{Ok(())}).await.unwrap_err();
        assert_eq!(error.downcast_ref::<crate::ipc::Coded>().unwrap().code,"ck.partitionUnknown");
        jar.gecko=false;let reads=jar.reads;
        for urls in [json!([]),json!(["https://user:password@example.test"]),json!(["https://example.test/\n"]),json!(["file:///tmp/cookies"]),json!(vec!["https://example.test";51])] {
            assert!(execute(&mut jar,&tags,request(json!({"action":"read_urls","urls":urls})),||async{Ok(())}).await.is_err());
        }
        assert_eq!(jar.reads,reads,"All URL validation precedes browser reads");
    }

    #[tokio::test]
    async fn network_cache_capability_is_read_only_and_unsupported_plans_write_nothing() {
        let vault=crate::vault::Vault::for_tests([51;32]);let tags=Tags{vault:&vault,profile:"http-cache",context:"operator-a"};
        let mut jar=MemoryJar::default();let command=request(json!({"action":"site_capabilities"}));
        assert!(command.read_only()&&command.batched());assert!(matches!(command.authority(),fury_shared::api::ProfileDataAction::SiteData));
        let observed=execute(&mut jar,&tags,command,||async{Ok(())}).await.unwrap();
        assert_eq!(observed,json!({"http_cache":false,"http_cache_code":"sc.httpUnsupported"}));
        let input=json!({"origin":"https://shop.example.test","cookies":false,"local_storage":false,"http_cache":true});
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        assert_eq!(plan["can_apply"],false);assert_eq!(plan["http_cache"],false);
        assert!(execute(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),||async{Ok(())}).await.is_err());
        assert_eq!((jar.reads,jar.writes,jar.http_writes),(0,0,0));
    }

    #[tokio::test]
    async fn network_cache_plan_binds_run_and_actor_and_never_invents_readback_counts() {
        let vault=crate::vault::Vault::for_tests([52;32]);let tags=Tags{vault:&vault,profile:"http-cache",context:"operator-a"};
        let mut jar=MemoryJar{http:Some(super::super::http_cache::Observation::for_tests("browser-a")),..Default::default()};
        let input=json!({"origin":"https://shop.example.test","cookies":false,"local_storage":false,"http_cache":true});
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        assert_eq!(plan["can_apply"],true);assert_eq!(plan["http_cache"],true);
        let apply=json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true});
        jar.http=Some(super::super::http_cache::Observation::for_tests("browser-b"));
        assert!(execute(&mut jar,&tags,request(apply.clone()),||async{Ok(())}).await.is_err());assert_eq!(jar.http_writes,0);
        jar.http=Some(super::super::http_cache::Observation::for_tests("browser-a"));
        let other=Tags{vault:&vault,profile:"http-cache",context:"operator-b"};
        assert!(execute(&mut jar,&other,request(apply.clone()),||async{Ok(())}).await.is_err());assert_eq!(jar.http_writes,0);
        let result=execute(&mut jar,&tags,request(apply),||async{Ok(())}).await.unwrap();
        assert_eq!(result["state"],"applied");assert_eq!(result["results"],json!([{"kind":"http_cache","state":"submitted","before":null,"remaining":null}]));
        assert_eq!((jar.reads,jar.writes,jar.http_writes),(0,0,1));
    }

    #[tokio::test]
    async fn network_cache_needs_explicit_confirmation_and_failed_or_cancelled_dispatch_is_not_green() {
        let vault=crate::vault::Vault::for_tests([53;32]);let tags=Tags{vault:&vault,profile:"http-cache",context:"operator-a"};
        let mut jar=MemoryJar{http:Some(super::super::http_cache::Observation::for_tests("browser-a")),..Default::default()};
        let input=json!({"origin":"https://shop.example.test","cookies":false,"local_storage":false,"http_cache":true});
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        let apply=json!({"action":"site_apply","input":input,"token":plan["token"],"ack":false});
        assert!(execute(&mut jar,&tags,request(apply),||async{Ok(())}).await.is_err());assert_eq!(jar.http_writes,0);
        let apply=json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true});
        let mut dispatches=0;
        let cancelled=cleaning::run(&mut jar,&tags,request(apply.clone()),|write|{if write{dispatches+=1;}async move{if write{Err(coded("ck.cancelled"))}else{Ok(())}}}).await.unwrap();
        assert_eq!(cancelled["state"],"needs_review");assert_eq!(cancelled["results"][0]["state"],"not_run");assert_eq!((dispatches,jar.http_writes),(1,0));
        jar.http_unknown=true;
        let result=execute(&mut jar,&tags,request(apply),||async{Ok(())}).await.unwrap();assert_eq!(result["state"],"needs_review");assert_eq!(result["results"][0]["state"],"needs_review");assert_eq!(jar.http_writes,1);
    }
    fn cookie(name: &str, domain: &str, path: &str, value: &str) -> Value {
        json!({"name":name,"value":value,"domain":domain,"path":path,"secure":false,"httpOnly":true})
    }
    fn request(value: Value) -> Request {
        serde_json::from_value(value).unwrap()
    }
    fn target(row: &Value) -> Target {
        Target {
            id: row["id"].as_str().unwrap().into(),
            revision: row["revision"].as_str().unwrap().into(),
        }
    }
    async fn page(jar: &mut MemoryJar, tags: &Tags<'_>, reveal: bool) -> Value {
        execute(
            jar,
            tags,
            request(json!({"action":"list","reveal":reveal})),
            || async { Ok(()) },
        )
        .await
        .unwrap()
    }

    #[test]
    fn keys_keep_host_only_paths_and_complete_partition_ancestor_identity() {
        let base = cookie("same", "example.test", "/", "value");
        let key = Key::from(&base, true).unwrap();
        for other in [
            json!({"domain":".example.test"}),
            json!({"path":"/other"}),
            json!({"partitionKey":{"topLevelSite":"https://top.test","hasCrossSiteAncestor":false}}),
        ] {
            let mut row = base.clone();
            row.as_object_mut()
                .unwrap()
                .extend(other.as_object().unwrap().clone());
            assert!(key != Key::from(&row, true).unwrap());
        }
        let mut a = base.clone();
        a["partitionKey"] = json!({"topLevelSite":"https://top.test","hasCrossSiteAncestor":false});
        let mut b = a.clone();
        b["partitionKey"]["hasCrossSiteAncestor"] = json!(true);
        assert!(Key::from(&a, true) != Key::from(&b, true));
        assert!(Key::from(&a, false).is_none());
        a["partitionKeyOpaque"] = json!(true);
        assert!(Key::from(&a, true).is_none());
    }

    #[test]
    fn native_gecko_keys_preserve_store_fpi_ancestor_and_reject_foreign_provenance() {
        let mut input = cookie("identity", "example.test", "/", "PRIVATE_FIXTURE");
        input["secure"] = json!(true);
        let base = gecko_draft(&input).unwrap();
        let key = Key::from(&base, false).unwrap();
        assert!(Key::from(&base, true).is_none());
        for change in [
            json!({"partition":{"type":"gecko","storeId":"firefox-container-7","firstPartyDomain":""}}),
            json!({"partition":{"type":"gecko","storeId":"firefox-default","firstPartyDomain":"first.test"}}),
            json!({"partitionKey":{"topLevelSite":"https://top.test","hasCrossSiteAncestor":false}}),
            json!({"partitionKey":{"topLevelSite":"https://top.test","hasCrossSiteAncestor":true}}),
            json!({"domain":".example.test","hostOnly":false}),
            json!({"path":"/other"}),
        ] {
            let mut row = base.clone();
            row.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            assert!(Key::from(&row, false).is_some_and(|other|other!=key));
            assert!(gecko_draft(&row).is_ok());
        }
        for change in [
            json!({"partition":{"type":"storageKey","userContext":"default"}}),
            json!({"partition":{"type":"gecko","storeId":"firefox-private","firstPartyDomain":""}}),
            json!({"partition":{"type":"gecko","storeId":"firefox-container-0","firstPartyDomain":""}}),
            json!({"partition":{"type":"gecko","storeId":"firefox-default","firstPartyDomain":"bad.test/path"}}),
            json!({"partitionKey":{"topLevelSite":"https://top.test"}}),
            json!({"partition":{"type":"gecko","storeId":"firefox-default","firstPartyDomain":"first.test"},"partitionKey":{"topLevelSite":"https://top.test","hasCrossSiteAncestor":false}}),
            json!({"partitionKeyOpaque":true}),
            json!({"priority":"High"}),
        ] {
            let mut row = base.clone();
            row.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            let error = gecko_draft(&row).unwrap_err();
            assert!(!error.to_string().contains("PRIVATE_FIXTURE"));
        }
        assert_eq!(tombstone(&base).unwrap()["partition"], base["partition"]);
    }

    #[tokio::test]
    async fn native_gecko_unknown_or_duplicate_identity_never_enables_writes() {
        let vault=crate::vault::Vault::for_tests([61;32]);
        let tags=Tags{vault:&vault,profile:"native-gecko",context:"owner"};
        let cookie=gecko_draft(&cookie("identity","example.test","/","PRIVATE_FIXTURE")).unwrap();
        let mut jar=MemoryJar{gecko:true,native_gecko:true,rows:vec![cookie.clone()],..Default::default()};
        let metadata=page(&mut jar,&tags,false).await;
        assert_eq!(metadata["engine"],"gecko");assert_eq!(metadata["complete"],true);
        assert_eq!(metadata["can_modify"],true);assert!(metadata["records"][0]["cookie"].get("value").is_none());
        jar.rows.push(cookie.clone());
        assert_eq!(page(&mut jar,&tags,false).await["complete"],false);
        assert!(execute(&mut jar,&tags,request(json!({"action":"create","cookie":cookie})),||async{Ok(())}).await.is_err());
        jar.rows.pop();jar.rows[0].as_object_mut().unwrap().remove("partition");
        assert_eq!(page(&mut jar,&tags,false).await["can_modify"],false);
        assert_eq!(jar.writes,0);
    }

    #[test]
    fn validation_rejects_prefix_suffix_field_loss_and_expiry_without_echoing_values() {
        for change in [
            json!({"domain":".com"}),
            json!({"domain":".co.uk"}),
            json!({"domain":"bad.test/path"}),
            json!({"domain":"user:password@host.test"}),
            json!({"path":"relative"}),
            json!({"sameSite":"Other"}),
            json!({"sameSite":"None","secure":false}),
            json!({"name":"__Host-login","domain":".example.test","secure":true}),
            json!({"name":"__Secure-login","secure":false}),
            json!({"name":"bad;name"}),
            json!({"expires":now()-1.0}),
            json!({"expires":now()+401.0*86400.0}),
            json!({"partition":{"type":"storageKey","userContext":"default"}}),
        ] {
            let mut row = cookie("fixture", "example.test", "/", "COOKIE_SECRET");
            row.as_object_mut()
                .unwrap()
                .extend(change.as_object().unwrap().clone());
            let error = draft(&row).unwrap_err();
            assert!(!format!("{error:#}").contains("COOKIE_SECRET"));
        }
        let mut valid = cookie("__Host-login", "example.test", "/", "COOKIE_SECRET");
        valid["secure"] = json!(true);
        assert!(draft(&valid).is_ok());
        valid["domain"] = json!("bücher.test");
        assert_eq!(draft(&valid).unwrap()["domain"], "xn--bcher-kva.test");
    }

    #[tokio::test]
    async fn metadata_is_allowlisted_tags_are_profile_scoped_and_cursors_detect_change() {
        let vault = crate::vault::Vault::for_tests([7; 32]);
        let tags = Tags{context:"test-actor",
            vault: &vault,
            profile: "a",
        };
        let mut jar = MemoryJar {
            rows: (0..205)
                .map(|index| {
                    cookie(
                        &format!("cookie-{index:03}"),
                        "example.test",
                        "/",
                        "COOKIE_SECRET",
                    )
                })
                .collect(),
            ..Default::default()
        };
        jar.rows[0]["futureSecretField"] = json!("COOKIE_SECRET");
        let first = page(&mut jar, &tags, false).await;
        assert_eq!(first["records"].as_array().unwrap().len(), 100);
        assert!(!first.to_string().contains("COOKIE_SECRET"));
        let shown = page(&mut jar, &tags, true).await;
        assert_eq!(shown["records"][0]["cookie"]["value"], "COOKIE_SECRET");
        let other = page(
            &mut jar,
            &Tags{context:"test-actor",
                vault: &vault,
                profile: "b",
            },
            false,
        )
        .await;
        assert_ne!(first["records"][0]["id"], other["records"][0]["id"]);
        let cursor = first["next_cursor"].clone();
        let other_actor=Tags{context:"another-local-token",vault:&vault,profile:"a"};
        let wrong_actor=execute(&mut jar,&other_actor,request(json!({"action":"list","cursor":cursor})),||async{Ok(())}).await;
        assert!(wrong_actor.is_err(),"A cursor must not cross actor/Token boundaries even within the same profile");
        assert_eq!(wrong_actor.unwrap_err().downcast_ref::<crate::ipc::Coded>().unwrap().code,"ck.changed");
        let next = execute(
            &mut jar,
            &tags,
            request(json!({"action":"list","cursor":cursor})),
            || async { Ok(()) },
        )
        .await
        .unwrap();
        assert_ne!(first["records"][0]["id"], next["records"][0]["id"]);
        jar.rows[0]["value"] = json!("changed");
        let error = execute(
            &mut jar,
            &tags,
            request(json!({"action":"list","cursor":cursor})),
            || async { Ok(()) },
        )
        .await
        .unwrap_err();
        assert_eq!(
            error.downcast_ref::<crate::ipc::Coded>().unwrap().code,
            "ck.changed"
        );
        let tampered = format!("{}x", cursor.as_str().unwrap());
        assert!(execute(
            &mut jar,
            &tags,
            request(json!({"action":"list","cursor":tampered})),
            || async { Ok(()) }
        )
        .await
        .is_err());
    }

    #[tokio::test]
    async fn stale_edits_duplicate_creates_and_mixed_stale_delete_batches_write_nothing() {
        let vault = crate::vault::Vault::for_tests([7; 32]);
        let tags = Tags{context:"test-actor",
            vault: &vault,
            profile: "a",
        };
        let mut jar = MemoryJar {
            rows: vec![
                cookie("one", "example.test", "/", "one"),
                cookie("two", "example.test", "/", "two"),
            ],
            ..Default::default()
        };
        let view = page(&mut jar, &tags, false).await;
        let first = target(&view["records"][0]);
        let second = target(&view["records"][1]);
        jar.rows[1]["value"] = json!("webpage-write");
        for operation in [
            json!({"action":"delete","targets":[{"id":first.id,"revision":first.revision},{"id":second.id,"revision":second.revision}]}),
            json!({"action":"create","cookie":jar.rows[0]}),
            json!({"action":"update","id":second.id,"revision":second.revision,"cookie":jar.rows[1]}),
        ] {
            assert!(
                execute(&mut jar, &tags, request(operation), || async { Ok(()) })
                    .await
                    .is_err()
            );
        }
        assert_eq!(jar.writes, 0);
        assert_eq!(jar.rows.len(), 2);
    }

    #[tokio::test]
    async fn exact_create_edit_key_change_and_delete_preserve_other_paths_and_partitions() {
        let vault = crate::vault::Vault::for_tests([7; 32]);
        let tags = Tags{context:"test-actor",
            vault: &vault,
            profile: "a",
        };
        let mut partitioned = cookie("same", "example.test", "/", "partition");
        partitioned["secure"] = json!(true);
        partitioned["partitionKey"] =
            json!({"topLevelSite":"https://top.test","hasCrossSiteAncestor":false});
        let peers = vec![
            cookie("same", "example.test", "/other", "other"),
            partitioned,
        ];
        let mut jar = MemoryJar {
            rows: peers.clone(),
            ..Default::default()
        };
        let created = execute(
            &mut jar,
            &tags,
            request(
                json!({"action":"create","cookie":cookie("same","example.test","/","created")}),
            ),
            || async { Ok(()) },
        )
        .await
        .unwrap();
        assert_eq!(created["state"], "applied");
        assert!(created["record"]["cookie"].get("value").is_none());
        let mut changed = cookie("same", "example.test", "/renamed", "edited");
        changed["sameSite"] = json!("Lax");
        let edited = execute(&mut jar,&tags,request(json!({"action":"update","id":created["record"]["id"],"revision":created["record"]["revision"],"cookie":changed,"reveal":true})),||async{Ok(())}).await.unwrap();
        assert_eq!(edited["state"], "applied");
        assert_eq!(jar.rows.len(), 3);
        assert!(jar
            .rows
            .iter()
            .all(|row| row["path"] != "/" || row.get("partitionKey").is_some()));
        let removed = execute(&mut jar,&tags,request(json!({"action":"delete","targets":[{"id":edited["record"]["id"],"revision":edited["record"]["revision"]}]})),||async{Ok(())}).await.unwrap();
        assert_eq!(removed["state"], "applied");
        assert_eq!(jar.rows, peers);
    }

    #[tokio::test]
    async fn a_failed_old_key_delete_compensates_only_the_unchanged_new_key() {
        for web_changed in [false, true] {
            let vault = crate::vault::Vault::for_tests([7; 32]);
            let tags = Tags{context:"test-actor",
                vault: &vault,
                profile: "a",
            };
            let old = cookie("same", "example.test", "/", "old");
            let new = cookie("same", "example.test", "/new", "new");
            let new_key = Key::from(&new, true).unwrap();
            let mut jar = MemoryJar {
                rows: vec![old.clone()],
                fail_at: vec![2],
                ..Default::default()
            };
            if web_changed {
                jar.changes.push((2, new_key, "webpage-new".into()));
            }
            let view = page(&mut jar, &tags, false).await;
            let target = target(&view["records"][0]);
            let result=execute(&mut jar,&tags,request(json!({"action":"update","id":target.id,"revision":target.revision,"cookie":new})),||async{Ok(())}).await.unwrap();
            assert_eq!(
                result["state"],
                if web_changed {
                    "needs_review"
                } else {
                    "compensated"
                }
            );
            assert_eq!(jar.rows[0], old);
            assert_eq!(jar.rows.len(), if web_changed { 2 } else { 1 });
            if web_changed {
                assert_eq!(jar.rows[1]["value"], "webpage-new");
            }
            assert!(!result.to_string().contains("COOKIE_SECRET"));
        }
    }

    #[tokio::test]
    async fn a_changed_source_is_not_deleted_and_unconfirmed_readback_never_claims_applied() {
        let vault = crate::vault::Vault::for_tests([7; 32]);
        let tags = Tags{context:"test-actor",
            vault: &vault,
            profile: "a",
        };
        let old = cookie("same", "example.test", "/", "old");
        let old_key = Key::from(&old, true).unwrap();
        let mut jar = MemoryJar {
            rows: vec![old],
            changes: vec![(1, old_key, "webpage-old".into())],
            ..Default::default()
        };
        let view = page(&mut jar, &tags, false).await;
        let target = target(&view["records"][0]);
        let result=execute(&mut jar,&tags,request(json!({"action":"update","id":target.id,"revision":target.revision,"cookie":cookie("same","example.test","/new","new")})),||async{Ok(())}).await.unwrap();
        assert_eq!(result["state"], "compensated");
        assert_eq!(jar.rows.len(), 1);
        assert_eq!(jar.rows[0]["value"], "webpage-old");
        jar.fail_read = Some(jar.reads + 2);
        let result = execute(
            &mut jar,
            &tags,
            request(json!({"action":"create","cookie":cookie("created","example.test","/","new")})),
            || async { Ok(()) },
        )
        .await
        .unwrap();
        assert_eq!(result["state"], "needs_review");
        assert!(!result.to_string().contains("COOKIE_SECRET"));
    }

    #[tokio::test]
    async fn peer_changes_and_latest_authority_failures_never_become_clean_success() {
        let vault = crate::vault::Vault::for_tests([7; 32]);
        let tags = Tags{context:"test-actor",
            vault: &vault,
            profile: "a",
        };
        let peer = cookie("peer", "other.test", "/", "other-value");
        let mut jar = MemoryJar {
            rows: vec![peer.clone()],
            changes: vec![(1, Key::from(&peer, true).unwrap(), "webpage-peer".into())],
            ..Default::default()
        };
        let result = execute(
            &mut jar,
            &tags,
            request(json!({"action":"create","cookie":cookie("created","example.test","/","new")})),
            || async { Ok(()) },
        )
        .await
        .unwrap();
        assert_eq!(result["state"], "needs_review");
        assert_eq!(jar.rows[0]["value"], "webpage-peer");
        let before = jar.writes;
        let error = execute(
            &mut jar,
            &tags,
            request(json!({"action":"create","cookie":cookie("denied","example.test","/","new")})),
            || async { Err(coded("ck.accessChanged")) },
        )
        .await
        .unwrap_err();
        assert_eq!(
            error.downcast_ref::<crate::ipc::Coded>().unwrap().code,
            "ck.accessChanged"
        );
        assert_eq!(jar.writes, before);
    }
    #[tokio::test]
    async fn import_preview_is_masked_deduplicates_only_valid_exact_keys_and_stays_read_only(){
        let vault=crate::vault::Vault::for_tests([7;32]);let tags=Tags{context:"test-actor",vault:&vault,profile:"actor:a"};
        let mut jar=MemoryJar{rows:vec![cookie("same","host.test","/","old")],..Default::default()};
        let input=json!({"text":serde_json::to_string(&json!([
            cookie("same","host.test","/","SECRET_FIRST"),cookie("same","host.test","/","SECRET_LAST"),
            {"name":"broken","value":"SECRET_BAD","domain":".com"},
            {"name":"editor","value":"SECRET_EDITOR","domain":".example.test","hostOnly":false,"storeId":"0"},
            {"name":"context","value":"SECRET_CONTAINER","domain":"example.test","storeId":"firefox-container-2"}
        ])).unwrap(),"target":""});
        let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input})),||async{Ok(())}).await.unwrap();
        assert_eq!(jar.writes,0);assert_eq!(p["counts"]["duplicate"],1);assert_eq!(p["counts"]["ready"],2);assert_eq!(p["counts"]["unsupported"],1);assert_eq!(p["counts"]["invalid"],1);
        assert!(!p.to_string().contains("SECRET"));assert_eq!(p["rows"][0]["superseded_by"],2);assert_eq!(p["rows"][1]["effect"],"update");
        let applied=importing::run(&mut jar,&tags,request(json!({"action":"import_apply","input":input,"token":p["token"],"selected":[2,4]})),|_|async{Ok(())}).await.unwrap();
        assert_eq!(applied["applied"],2);assert_eq!(applied["state"],"applied");assert_eq!(jar.rows.iter().find(|r|r["name"]=="same").unwrap()["value"],"SECRET_LAST");
    }
    #[tokio::test]
    async fn import_preview_fences_input_actor_jar_version_and_whole_selection_before_writes(){
        let vault=crate::vault::Vault::for_tests([9;32]);let tags=Tags{context:"test-actor",vault:&vault,profile:"actor:a"};let mut jar=MemoryJar::default();
        let input=json!({"text":"Cookie: sid=SECRET; another=value","target":"https://www.example.test/"});
        let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input})),||async{Ok(())}).await.unwrap();
        let commit=json!({"action":"import_apply","input":input,"token":p["token"],"selected":[1,2]});
        let other=Tags{context:"test-actor",vault:&vault,profile:"actor:b"};assert!(importing::run(&mut jar,&other,request(commit.clone()),|_|async{Ok(())}).await.is_err());
        let mut modified=commit.clone();modified["input"]["text"]=json!("sid=changed");assert!(importing::run(&mut jar,&tags,request(modified),|_|async{Ok(())}).await.is_err());
        let mut wrong=commit.clone();wrong["selected"]=json!([1,999]);assert!(importing::run(&mut jar,&tags,request(wrong),|_|async{Ok(())}).await.is_err());assert_eq!(jar.writes,0);
        jar.rows.push(cookie("peer","peer.test","/","peer-secret"));assert!(importing::run(&mut jar,&tags,request(commit),|_|async{Ok(())}).await.is_err());assert_eq!(jar.writes,0);
    }
    #[tokio::test]
    async fn import_batches_report_applied_and_unstarted_on_cancel_and_capacity_is_not_silent_eviction(){
        let vault=crate::vault::Vault::for_tests([3;32]);let tags=Tags{context:"test-actor",vault:&vault,profile:"scope"};let mut jar=MemoryJar::default();
        let rows=(0..70).map(|i|cookie(&format!("i{i}"),"example.test","/","SECRET")).collect::<Vec<_>>();let input=json!({"text":serde_json::to_string(&rows).unwrap(),"target":""});
        let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input})),||async{Ok(())}).await.unwrap();
        let mut batches=0;let result=importing::run(&mut jar,&tags,request(json!({"action":"import_apply","input":input,"token":p["token"],"selected":p["ready"]})),|dispatch|{if dispatch{batches+=1;}let stop=!dispatch&&batches>=1;async move{if stop{Err(coded("ck.cancelled"))}else{Ok(())}}}).await.unwrap();
        assert_eq!(result["applied"],25);assert_eq!(result["not_run"],45);assert_eq!(result["reason"],"cancelled");assert_eq!(jar.writes,25);
        let input=json!({"text":serde_json::to_string(&(0..170).map(|i|cookie(&format!("q{i}"),"example.test","/","SECRET")).collect::<Vec<_>>()).unwrap(),"target":""});
        let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input})),||async{Ok(())}).await.unwrap();assert_eq!(p["capacity_ok"],false);
        assert!(importing::run(&mut jar,&tags,request(json!({"action":"import_apply","input":input,"token":p["token"],"selected":p["ready"]})),|_|async{Ok(())}).await.is_err());assert_eq!(jar.writes,25);
    }
    #[tokio::test]
    async fn import_at_or_over_global_capacity_allows_updates_but_rejects_new_keys() {
        let vault = crate::vault::Vault::for_tests([25; 32]);
        let tags = Tags { context: "test-actor", vault: &vault, profile: "scope" };
        for count in [3000, 3001] {
            let mut jar = MemoryJar { rows: (0..count).map(|i|
                cookie("sid", &format!("site{i}.test"), "/", "OLD_FIXTURE")).collect(), ..Default::default() };
            for (domain, expected) in [("site0.test", true), ("new.test", false)] {
                let input = json!({"text":serde_json::to_string(&vec![cookie("sid", domain, "/", "NEW_FIXTURE")]).unwrap()});
                let result = execute(&mut jar, &tags, request(json!({"action":"import_preview","input":input})),
                    || async { Ok(()) }).await.unwrap();
                assert_eq!(result["capacity_ok"], expected);
                assert_eq!(result["rows"][0]["effect"], if expected { "update" } else { "add" });
            }
            assert_eq!(jar.rows.len(), count);
            assert_eq!(jar.writes, 0);
        }
    }

    #[tokio::test]
    async fn import_detects_partial_protocol_failure_and_preserves_unattempted_rows(){
        let vault=crate::vault::Vault::for_tests([2;32]);let tags=Tags{context:"test-actor",vault:&vault,profile:"scope"};let mut jar=MemoryJar{fail_at:vec![3],..Default::default()};
        let input=json!({"text":serde_json::to_string(&(0..40).map(|i|cookie(&format!("i{i}"),"example.test","/","SECRET")).collect::<Vec<_>>()).unwrap(),"target":""});
        let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input})),||async{Ok(())}).await.unwrap();
        let result=importing::run(&mut jar,&tags,request(json!({"action":"import_apply","input":input,"token":p["token"],"selected":p["ready"]})),|_|async{Ok(())}).await.unwrap();
        assert_eq!(result["applied"],2);assert_eq!(result["failed"],23);assert_eq!(result["not_run"],15);assert!(!result.to_string().contains("SECRET"));
    }

    #[tokio::test]
    async fn import_readback_keeps_same_name_keys_and_unselected_partitions_distinct() {
        let vault = crate::vault::Vault::for_tests([26; 32]);
        let tags = Tags { context: "test-actor", vault: &vault, profile: "scope" };
        for gecko in [false, true] {
            let base = cookie("same", "shop.example.test", "/", "ORIGINAL_FIXTURE");
            let mut originals = vec![base.clone()];
            let mut parent = base.clone();
            parent["domain"] = json!(".shop.example.test");
            originals.push(parent);
            let mut path = base.clone();
            path["path"] = json!("/other");
            originals.push(path);
            for (site, ancestor) in [("https://example.test", true), ("https://example.test", false),
                ("http://example.test", true), ("https://other.test", true)] {
                let mut partition = base.clone();
                partition["secure"] = json!(true);
                partition["partitionKey"] = json!({"topLevelSite":site,"hasCrossSiteAncestor":ancestor});
                originals.push(partition);
            }
            if gecko {
                originals = originals.iter().map(|row| gecko_draft(row).unwrap()).collect();
                for (store, first_party) in [("firefox-container-2", ""), ("firefox-default", "other.test")] {
                    let mut native = originals[0].clone();
                    native["partition"]["storeId"] = json!(store);
                    native["partition"]["firstPartyDomain"] = json!(first_party);
                    originals.push(native);
                }
            }
            let mut input_rows = originals.clone();
            for (i, row) in input_rows.iter_mut().enumerate() {
                row["value"] = json!(format!("REPLACEMENT_FIXTURE_{i}"));
            }
            let input = json!({"text":serde_json::to_string(&input_rows).unwrap()});
            let mut jar = MemoryJar { gecko, native_gecko: gecko, rows: originals.clone(), ..Default::default() };
            let p = execute(&mut jar, &tags, request(json!({"action":"import_preview","input":input})),
                || async { Ok(()) }).await.unwrap();
            assert_eq!(p["counts"], json!({"ready":originals.len()}));
            assert!(p["rows"].as_array().unwrap().iter().all(|row| row["effect"] == "update"));
            let selected: Vec<_> = (1..=originals.len()).filter(|i| i % 2 == 1).collect();
            let result = importing::run(&mut jar, &tags,
                request(json!({"action":"import_apply","input":input,"token":p["token"],"selected":selected})),
                |_| async { Ok(()) }).await.unwrap();
            assert_eq!(result["state"], "applied");
            assert_eq!(result["applied"], selected.len());
            assert_eq!(jar.writes, selected.len());
            let mut expected = originals;
            for index in selected { expected[index - 1] = jar.normalize(&input_rows[index - 1]).unwrap(); }
            let canonical = |rows: &[Value]| {
                let mut rows: Vec<_> = rows.iter().map(|row| serde_json::to_string(row).unwrap()).collect();
                rows.sort(); rows
            };
            assert_eq!(canonical(&jar.rows), canonical(&expected), "Unselected exact-key peers retain every field");
            assert!(!result.to_string().contains("FIXTURE"));
        }
    }
    #[tokio::test]
    async fn malformed_import_preview_bounds_never_read_the_browser() {
        let vault = crate::vault::Vault::for_tests([24; 32]);
        let tags = Tags { context: "test-actor", vault: &vault, profile: "scope" };
        let mut jar = MemoryJar { fail_read: Some(1), ..Default::default() };
        for (target, offset, limit, expected) in [
            ("x".repeat(2049), 0, 100, "ci.tooLarge"),
            ("https://example.test/".into(), 2, 100, "ci.invalid"),
            ("https://example.test/".into(), 0, 0, "ci.invalid"),
        ] {
            let operation = request(json!({"action":"import_preview",
                "input":{"text":"Cookie: sid=FIXTURE_VALUE","target":target},"offset":offset,"limit":limit}));
            let failure = execute(&mut jar, &tags, operation, || async { Ok(()) }).await.unwrap_err();
            assert_eq!(failure.downcast_ref::<crate::ipc::Coded>().map(|e| e.code), Some(expected));
        }
        assert_eq!((jar.reads, jar.writes), (0, 0));
    }

    #[tokio::test]
    async fn import_ten_thousand_preview_has_bounded_pages_and_no_secret_projection(){
        let vault=crate::vault::Vault::for_tests([4;32]);let tags=Tags{context:"test-actor",vault:&vault,profile:"scope"};let mut jar=MemoryJar::default();
        let input=json!({"text":serde_json::to_string(&(0..10000).map(|i|cookie(&format!("i{i}"),&format!("host{i}.test"),"/","SECRET")).collect::<Vec<_>>()).unwrap(),"target":""});
        let now=std::time::Instant::now();let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input})),||async{Ok(())}).await.unwrap();
        println!("COOKIE_IMPORT_10K_PREVIEW_MS={}",now.elapsed().as_millis());assert_eq!(p["total"],10000);assert_eq!(p["rows"].as_array().unwrap().len(),100);assert_eq!(p["ready"].as_array().unwrap().len(),10000);assert!(!p.to_string().contains("SECRET"));assert_eq!(jar.writes,0);
    }

    #[tokio::test]
    async fn import_expired_preview_and_revoked_authority_send_no_writes(){
        let vault=crate::vault::Vault::for_tests([11;32]);let tags=Tags{context:"test-actor",vault:&vault,profile:"scope"};let mut jar=MemoryJar::default();
        let input=json!({"text":serde_json::to_string(&json!([{ "name":"plain_domain","value":"SECRET","domain":"example.test","hostOnly":false}])).unwrap(),"target":""});
        let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input})),||async{Ok(())}).await.unwrap();
        assert_eq!(p["rows"][0]["cookie"]["domain"],".example.test");
        let mut token=p["token"].clone();token["expires_at"]=json!(0);
        assert!(importing::run(&mut jar,&tags,request(json!({"action":"import_apply","input":input,"token":token,"selected":[1]})),|_|async{Ok(())}).await.is_err());
        let r=importing::run(&mut jar,&tags,request(json!({"action":"import_apply","input":input,"token":p["token"],"selected":[1]})),|_|async{Err(coded("ck.accessChanged"))}).await.unwrap();
        assert_eq!(r["reason"],"access_changed");assert_eq!(r["not_run"],1);assert_eq!(jar.writes,0);
        let bad=json!({"text":serde_json::to_string(&json!([{ "name":"bad","value":"SECRET","domain":"example.test","expires":{"value":"NESTED_SECRET"}}])).unwrap(),"target":""});
        let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":bad})),||async{Ok(())}).await.unwrap();assert!(!p.to_string().contains("SECRET"));assert_eq!(p["rows"][0]["cookie"],json!({}));
    }

    #[tokio::test]
    async fn import_pages_keep_signed_preview_snapshot_but_commit_rechecks_actual_jar(){
        let vault=crate::vault::Vault::for_tests([5;32]);let tags=Tags{context:"test-actor",vault:&vault,profile:"scope"};let mut jar=MemoryJar::default();
        let input=json!({"text":serde_json::to_string(&(0..120).map(|i|cookie(&format!("i{i}"),"example.test","/","SECRET")).collect::<Vec<_>>()).unwrap(),"target":""});
        let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input})),||async{Ok(())}).await.unwrap();
        jar.rows.push(cookie("i110","example.test","/","PEER_CHANGE"));
        assert_eq!(jar.reads, 1);
        jar.fail_read = Some(2);
        let next = execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input,"token":p["token"],"offset":100})),||async{Ok(())}).await;
        assert!(next.is_ok(), "A signed preview page must not read the live Cookie jar");
        let next = next.unwrap();
        assert_eq!(jar.reads, 1);
        assert_eq!(next["token"],p["token"]);assert_eq!(next["rows"][10]["effect"],"add","Pagination shows the original preview, not a new observation");
        jar.fail_read = None;
        let failure = importing::run(&mut jar,&tags,request(json!({"action":"import_apply","input":input,"token":p["token"],"selected":[1]})),|_|async{Ok(())}).await.unwrap_err();
        assert_eq!(failure.downcast_ref::<crate::ipc::Coded>().map(|e| e.code), Some("ci.changed"));
        assert_eq!(jar.reads, 2);
        assert_eq!(jar.writes, 0);
    }

    #[tokio::test]
    async fn signed_import_page_still_checks_engine_and_gecko_capability() {
        let vault = crate::vault::Vault::for_tests([22; 32]);
        let tags = Tags { context: "test-actor", vault: &vault, profile: "scope" };
        let input = json!({"text":"Cookie: sid=FIXTURE_VALUE","target":"https://www.example.test/"});
        let mut jar = MemoryJar { gecko: true, native_gecko: true, ..Default::default() };
        let p = execute(&mut jar, &tags, request(json!({"action":"import_preview","input":input})), || async { Ok(()) }).await.unwrap();
        assert_eq!(p["ready"], json!([1]));
        assert_eq!(p["engine"], "gecko");
        let page = json!({"action":"import_preview","input":input,"token":p["token"]});

        jar.native_gecko = false;
        for chromium in [false, true] {
            jar.gecko = !chromium;
            let failure = execute(&mut jar, &tags, request(page.clone()), || async { Ok(()) }).await.unwrap_err();
            assert_eq!(failure.downcast_ref::<crate::ipc::Coded>().map(|e| e.code), Some("ci.changed"));
            assert_eq!(jar.reads, 1);
            assert_eq!(jar.writes, 0);
        }
    }

    #[tokio::test]
    async fn import_final_receipt_does_not_count_an_earlier_verified_row_after_eviction(){
        let vault=crate::vault::Vault::for_tests([6;32]);let tags=Tags{context:"test-actor",vault:&vault,profile:"scope"};let mut jar=MemoryJar::default();
        let rows=(0..30).map(|i|cookie(&format!("i{i}"),"example.test","/","SECRET")).collect::<Vec<_>>();
        jar.changes.push((26,Key::from(&rows[0],true).unwrap(),"CHANGED_AFTER_BATCH".into()));
        let input=json!({"text":serde_json::to_string(&rows).unwrap(),"target":""});
        let p=execute(&mut jar,&tags,request(json!({"action":"import_preview","input":input})),||async{Ok(())}).await.unwrap();
        let result=importing::run(&mut jar,&tags,request(json!({"action":"import_apply","input":input,"token":p["token"],"selected":p["ready"]})),|_|async{Ok(())}).await.unwrap();
        assert_eq!(result["reason"],"peers_changed");assert_eq!(result["applied"],29);assert_eq!(result["failed"],1);assert_eq!(result["results"][0]["state"],"needs_review");
    }

    #[tokio::test]
    async fn export_scope_preview_is_masked_and_read_rechecks_the_actual_jar() {
        let vault=crate::vault::Vault::for_tests([21;32]);let tags=Tags{context:"test-actor",vault:&vault,profile:"export-fixture"};
        let mut third=cookie("third","cdn.other.test","/","THIRD_SECRET");
        third["partitionKey"]=json!({"topLevelSite":"https://example.test","hasCrossSiteAncestor":true});
        let mut jar=MemoryJar{rows:vec![cookie("parent",".example.test","/","PARENT_SECRET"),cookie("peer","other.test","/","PEER_SECRET"),third],..Default::default()};
        let scope=json!({"kind":"site","url":"https://shop.example.test/"});
        let plan=execute(&mut jar,&tags,request(json!({"action":"export_preview","scope":scope,"format":"json"})),||async{Ok(())}).await.unwrap();
        assert_eq!(plan["count"],2);assert_eq!(plan["shared"],1);assert_eq!(plan["third_party"],1);assert!(!plan.to_string().contains("SECRET"));assert_eq!(jar.writes,0);
        let command=json!({"action":"export_read","scope":scope,"format":"json","token":plan["token"],"ack":true});
        let exported=execute(&mut jar,&tags,request(command.clone()),||async{Ok(())}).await.unwrap();
        let rows:Vec<Value>=serde_json::from_str(exported["text"].as_str().unwrap()).unwrap();assert_eq!(rows.len(),2);assert!(rows.iter().any(|r|r["name"]=="third"&&r.get("partitionKey").is_some()));assert_eq!(jar.writes,0);
        let mut denied=command.clone();denied["ack"]=json!(false);assert!(execute(&mut jar,&tags,request(denied),||async{Ok(())}).await.is_err());
        jar.rows.push(cookie("new","other.test","/","LATER_SECRET"));assert!(execute(&mut jar,&tags,request(command),||async{Ok(())}).await.is_err());assert_eq!(jar.writes,0);
    }

    #[tokio::test]
    async fn export_selection_formats_actor_expiry_and_authority_preserve_scope() {
        let vault=crate::vault::Vault::for_tests([22;32]);let tags=Tags{vault:&vault,profile:"export-formats",context:"member-a"};
        let mut plain=cookie("plain","example.test","/","VALUE");plain["httpOnly"]=json!(false);
        let mut jar=MemoryJar{rows:vec![plain.clone(),cookie("other","other.test","/","OTHER")],..Default::default()};
        let metadata=page(&mut jar,&tags,false).await;let row=metadata["records"].as_array().unwrap().iter().find(|r|r["cookie"]["name"]=="plain").unwrap();
        let selected=json!({"kind":"selected","targets":[{"id":row["id"],"revision":row["revision"]}]});
        let plan=execute(&mut jar,&tags,request(json!({"action":"export_preview","scope":selected,"format":"netscape"})),||async{Ok(())}).await.unwrap();
        assert_eq!(plan["count"],1);assert_eq!(plan["formats"]["netscape"]["allowed"],true);assert_eq!(plan["formats"]["header"]["allowed"],false);
        let command=json!({"action":"export_read","scope":selected,"format":"netscape","token":plan["token"],"ack":true});
        let output=execute(&mut jar,&tags,request(command.clone()),||async{Ok(())}).await.unwrap();let input=fury_shared::cookie_input::Input{text:output["text"].as_str().unwrap().into(),target:String::new()};let parsed=fury_shared::cookie_input::parse(&input).unwrap();assert_eq!(parsed.len(),1);assert_eq!(parsed[0].cookie.as_ref().unwrap()["value"],"VALUE");
        let foreign=Tags{vault:&vault,profile:tags.profile,context:"member-b"};assert!(execute(&mut jar,&foreign,request(command.clone()),||async{Ok(())}).await.is_err());
        assert!(execute(&mut jar,&tags,request(command.clone()),||async{Err(coded("ck.accessChanged"))}).await.is_err());
        let mut expired=command.clone();expired["token"]["expires_at"]=json!(0);assert!(execute(&mut jar,&tags,request(expired),||async{Ok(())}).await.is_err());
        let mut changed=command.clone();changed["format"]=json!("json");assert!(execute(&mut jar,&tags,request(changed),||async{Ok(())}).await.is_err());
        let scope=json!({"kind":"site","url":"http://example.test/"});let header=execute(&mut jar,&tags,request(json!({"action":"export_preview","scope":scope,"format":"header"})),||async{Ok(())}).await.unwrap();assert_eq!(header["formats"]["header"]["allowed"],true);
        let output=execute(&mut jar,&tags,request(json!({"action":"export_read","scope":scope,"format":"header","token":header["token"],"ack":true})),||async{Ok(())}).await.unwrap();assert_eq!(output["text"],"Cookie: plain=VALUE\n");
        jar.rows[0]["sameSite"]=json!("Lax");let guarded=execute(&mut jar,&tags,request(json!({"action":"export_preview","scope":scope,"format":"netscape"})),||async{Ok(())}).await.unwrap();assert_eq!(guarded["formats"]["json"]["allowed"],true);assert_eq!(guarded["formats"]["netscape"]["allowed"],false);assert_eq!(jar.writes,0);
    }

    #[tokio::test]
    async fn site_cleanup_offline_types_have_independent_missing_page_guards(){
        let vault=crate::vault::Vault::for_tests([34;32]);let tags=Tags{vault:&vault,profile:"site-cleanup",context:"actor-a"};
        let mut jar=MemoryJar::default();
        let input=json!({"origin":"https://shop.example.test/","cookies":false,"local_storage":false,"indexed_db":true,"cache_storage":true});
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        assert_eq!(plan["can_apply"],false);assert!(plan["indexed_db"].is_null());assert!(plan["cache_storage"].is_null());
        assert_eq!(plan["indexed_db_code"],"sc.pageRequired");assert_eq!(plan["cache_storage_code"],"sc.pageRequired");
        assert!(execute(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),||async{Ok(())}).await.is_err());
        assert_eq!(jar.writes,0);assert_eq!(jar.storage_writes,0);
    }

    #[tokio::test]
    async fn site_cleanup_offline_revisions_selection_cancel_and_uncertain_write(){
        use cleaning::{Kind,Storage};
        let vault=crate::vault::Vault::for_tests([35;32]);let tags=Tags{vault:&vault,profile:"offline-cleanup",context:"actor-a"};
        let observed=||Storage{key:"https://shop.example.test/".into(),tabs:vec!["target".into()],items:vec![json!({"name":"SECRET","value":"AAAA"})]};
        let mut jar=MemoryJar{rows:vec![cookie("keep","shop.example.test","/","COOKIE_SECRET")],local:Some(observed()),other_storage:vec![(Kind::IndexedDb,observed()),(Kind::CacheStorage,observed())],..Default::default()};
        let input=json!({"origin":"https://shop.example.test/","cookies":false,"local_storage":false,"indexed_db":true,"cache_storage":true});
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        assert_eq!(plan["indexed_db"],1);assert_eq!(plan["cache_storage"],1);assert_eq!(plan["can_apply"],true);assert!(!plan.to_string().contains("SECRET"));assert_eq!(jar.reads,0);
        jar.other_storage[0].1.items[0]["value"]=json!("BBBB");
        assert!(execute(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),||async{Ok(())}).await.is_err());assert_eq!(jar.storage_writes,0);
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        let mut dispatched=0;
        let result=cleaning::run(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),|dispatch|{if dispatch{dispatched+=1;}let cancel=!dispatch&&dispatched==1;async move{if cancel{Err(coded("ck.cancelled"))}else{Ok(())}}}).await.unwrap();
        assert_eq!(result["reason"],"cancelled");assert_eq!(result["results"][0]["kind"],"indexed_db");assert_eq!(result["results"][0]["remaining"],0);assert_eq!(result["results"][1]["state"],"not_run");assert_eq!(jar.storage_writes,1);assert_eq!(jar.other_storage[1].1.items.len(),1);assert_eq!(jar.local.as_ref().unwrap().items.len(),1);assert_eq!(jar.rows.len(),1);
        jar.fail_clear_storage=true;let input=json!({"origin":"https://shop.example.test/","cookies":false,"local_storage":false,"cache_storage":true});
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        let result=execute(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),||async{Ok(())}).await.unwrap();
        assert_eq!(result["state"],"needs_review");assert_eq!(result["results"][0]["state"],"needs_review");assert_eq!(result["results"][0]["remaining"],0,"Even an empty readback does not hide a write error");assert_eq!(jar.reads,0);assert_eq!(jar.writes,0);
    }

    #[tokio::test]
    async fn site_cleanup_preview_rechecks_access_after_the_last_read(){
        let vault=crate::vault::Vault::for_tests([36;32]);let tags=Tags{vault:&vault,profile:"offline-read",context:"actor-a"};
        let mut jar=MemoryJar{local:Some(cleaning::Storage{key:"https://shop.example.test/".into(),tabs:vec!["tab".into()],items:vec![json!(["name","SECRET"])]}),..Default::default()};
        let command=json!({"action":"site_plan","input":{"origin":"https://shop.example.test/","cookies":false,"local_storage":true}});
        assert!(request(command.clone()).batched());assert!(request(command.clone()).read_only());
        let mut checks=0;
        let result=execute(&mut jar,&tags,request(command),||{checks+=1;let denied=checks==2;async move{if denied{Err(coded("ck.accessChanged"))}else{Ok(())}}}).await;
        assert!(result.is_err());assert_eq!(checks,2);assert_eq!(jar.storage_writes,0);
    }

    #[tokio::test]
    async fn site_cleanup_gecko_storage_never_reads_or_mutates_unknown_cookie_partitions(){
        let vault=crate::vault::Vault::for_tests([37;32]);let tags=Tags{vault:&vault,profile:"gecko-storage",context:"actor"};
        let observed=cleaning::Storage{key:"gecko:default:https://shop.example.test".into(),tabs:vec!["document-generation".into()],items:vec![json!(["fixture","PRIVATE"])]};
        let mut jar=MemoryJar{gecko:true,local:Some(observed.clone()),other_storage:vec![(cleaning::Kind::IndexedDb,observed)],rows:vec![cookie("keep","shop.example.test","/","COOKIE_SECRET")],..Default::default()};
        let input=json!({"origin":"https://shop.example.test/","cookies":false,"local_storage":true,"indexed_db":true});
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        assert_eq!(plan["can_apply"],true);assert!(!plan.to_string().contains("PRIVATE"));assert_eq!(jar.reads,0);
        let result=execute(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),||async{Ok(())}).await.unwrap();
        assert_eq!(result["state"],"applied");assert_eq!(jar.storage_writes,2);assert_eq!(jar.writes,0);assert_eq!(jar.reads,0);assert_eq!(jar.rows[0]["value"],"COOKIE_SECRET");
        let mut invalid=input.clone();invalid["cookies"]=json!(true);
        let error=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":invalid})),||async{Ok(())}).await.unwrap_err();
        assert_eq!(error.downcast_ref::<crate::ipc::Coded>().unwrap().code,"sc.geckoCookies");assert_eq!(jar.reads,0);assert_eq!(jar.writes,0);
    }

    #[tokio::test]
    async fn site_cleanup_gecko_limits_scope_to_default_store_and_explicit_partitions() {
        let vault = crate::vault::Vault::for_tests([38; 32]);
        let tags = Tags { vault: &vault, profile: "gecko-site", context: "owner" };
        let host = gecko_draft(&cookie("same", "shop.example.test", "/", "PRIVATE")).unwrap();
        let mut container = host.clone();
        container["partition"]["storeId"] = json!("firefox-container-2");
        let mut isolated = host.clone();
        isolated["partition"]["firstPartyDomain"] = json!("example.test");
        let shared = gecko_draft(&cookie("same", ".example.test", "/", "PRIVATE")).unwrap();
        let mut chip = gecko_draft(&cookie("same", "third.test", "/", "PRIVATE")).unwrap();
        chip["secure"] = json!(true);
        chip["partitionKey"] = json!({"topLevelSite":"https://example.test","hasCrossSiteAncestor":true});
        let mut other = chip.clone();
        other["partitionKey"]["topLevelSite"] = json!("http://example.test");
        let mut combined = chip.clone();
        combined["partition"] = isolated["partition"].clone();
        let mut container_chip = chip.clone();
        container_chip["partition"] = container["partition"].clone();
        let retained = vec![container, isolated, other, combined, container_chip];
        let mut jar = MemoryJar { gecko: true, native_gecko: true, rows: retained.clone(), ..Default::default() };
        jar.rows.extend([host.clone(), shared, chip]);
        let mut input = json!({"origin":"https://shop.example.test:8443","cookies":true,"local_storage":false});
        for (shared, partitioned, count) in [(false,false,1),(true,false,2),(false,true,2),(true,true,3)] {
            input["shared_cookies"] = json!(shared);
            input["partitioned_cookies"] = json!(partitioned);
            let plan = execute(&mut jar, &tags, request(json!({"action":"site_plan","input":input})), || async { Ok(()) }).await.unwrap();
            assert_eq!(plan["cookies"], count);
            assert_eq!(plan["shared"], usize::from(shared));
            assert_eq!(plan["partitioned"], usize::from(partitioned));
            assert!(!plan.to_string().contains("PRIVATE"));
        }
        let plan = execute(&mut jar, &tags, request(json!({"action":"site_plan","input":input})), || async { Ok(()) }).await.unwrap();
        let command = json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true});
        for extra in [host, cookie("unknown", "other.test", "/", "PRIVATE")] {
            jar.rows.push(extra);
            let error = execute(&mut jar, &tags, request(command.clone()), || async { Ok(()) }).await.unwrap_err();
            assert_eq!(error.downcast_ref::<crate::ipc::Coded>().unwrap().code, "ck.partitionUnknown");
            assert_eq!(jar.writes, 0);
            jar.rows.pop();
        }
        let result = execute(&mut jar, &tags, request(command), || async { Ok(()) }).await.unwrap();
        assert_eq!(result["state"], "applied");
        assert_eq!(result["results"][0]["cleared"], 3);
        assert_eq!(jar.rows, retained);
    }

    #[tokio::test]
    async fn site_cleanup_exact_cookie_scope_and_stale_plan_before_any_write(){
        let vault=crate::vault::Vault::for_tests([31;32]);let tags=Tags{vault:&vault,profile:"site-cleanup",context:"actor-a"};
        let mut partition=cookie("chip","third.test","/","PARTITION_SECRET");partition["partitionKey"]=json!({"topLevelSite":"https://example.test","hasCrossSiteAncestor":true});
        let mut jar=MemoryJar{rows:vec![cookie("target","shop.example.test","/","TARGET_SECRET"),cookie("shared",".example.test","/","SHARED_SECRET"),cookie("peer","other.test","/","PEER_SECRET"),partition],..Default::default()};
        let input=json!({"origin":"https://shop.example.test/","cookies":true,"local_storage":false,"shared_cookies":false,"partitioned_cookies":false});
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        assert_eq!(plan["cookies"],1);assert!(!plan.to_string().contains("SECRET"));assert_eq!(jar.writes,0);
        let command=json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true});
        jar.rows.push(cookie("concurrent","other.test","/","NEW_SECRET"));assert!(execute(&mut jar,&tags,request(command),||async{Ok(())}).await.is_err());assert_eq!(jar.writes,0);
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        let result=execute(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),||async{Ok(())}).await.unwrap();
        assert_eq!(result["results"][0]["state"],"cleared");assert!(!jar.rows.iter().any(|r|r["name"]=="target"));assert_eq!(jar.rows.len(),4);
    }

    #[tokio::test]
    async fn site_cleanup_shared_partition_and_local_storage_guards_and_readback(){
        let vault=crate::vault::Vault::for_tests([32;32]);let tags=Tags{vault:&vault,profile:"site-cleanup",context:"actor-a"};
        let mut partition=cookie("chip","third.test","/","PARTITION_SECRET");partition["partitionKey"]=json!({"topLevelSite":"https://example.test","hasCrossSiteAncestor":true});
        let mut peer=partition.clone();peer["partitionKey"]["topLevelSite"]=json!("https://other.test");
        let mut jar=MemoryJar{rows:vec![cookie("shared",".example.test","/","SHARED_SECRET"),partition,peer],local:Some(cleaning::Storage{key:"https://shop.example.test/".into(),items:vec![json!(["key","VALUE_SECRET"])],tabs:vec!["tab-id".into()]}),..Default::default()};
        let input=json!({"origin":"https://shop.example.test","cookies":true,"local_storage":true,"shared_cookies":true,"partitioned_cookies":true});
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        assert_eq!(plan["cookies"],2);assert_eq!(plan["shared"],1);assert_eq!(plan["partitioned"],1);assert_eq!(plan["local_storage"],1);assert!(!plan.to_string().contains("SECRET"));
        let command=json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true});
        let foreign=Tags{vault:&vault,profile:tags.profile,context:"actor-b"};assert!(execute(&mut jar,&foreign,request(command.clone()),||async{Ok(())}).await.is_err());
        let mut expired=command.clone();expired["token"]["expires_at"]=json!(0);assert!(execute(&mut jar,&tags,request(expired),||async{Ok(())}).await.is_err());
        assert!(execute(&mut jar,&tags,request(command.clone()),||async{Err(coded("ck.accessChanged"))}).await.is_err());assert_eq!(jar.writes,0);assert_eq!(jar.storage_writes,0);
        jar.local.as_mut().unwrap().items[0][1]=json!("CONCURRENT_SECRET");assert!(execute(&mut jar,&tags,request(command),||async{Ok(())}).await.is_err());assert_eq!(jar.writes,0);
        let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        let result=execute(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),||async{Ok(())}).await.unwrap();
        assert_eq!(result["state"],"applied");assert_eq!(result["results"][1]["remaining"],0);assert_eq!(jar.rows.len(),1);assert_eq!(jar.rows[0]["partitionKey"]["topLevelSite"],"https://other.test");
        jar.recreate_local=true;let input=json!({"origin":"https://shop.example.test/","cookies":false,"local_storage":true});let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();let result=execute(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),||async{Ok(())}).await.unwrap();assert_eq!(result["reason"],"recreated");assert_eq!(result["results"][0]["remaining"],1);
    }
    #[tokio::test]
    async fn site_cleanup_cancel_has_true_not_run_counts_and_missing_page_blocks_all_writes(){
        let vault=crate::vault::Vault::for_tests([33;32]);let tags=Tags{vault:&vault,profile:"site-cleanup",context:"actor-a"};
        let mut jar=MemoryJar{rows:(0..5).map(|i|cookie(&format!("key{i}"),"shop.example.test","/","SECRET")).collect(),..Default::default()};
        let input=json!({"origin":"https://shop.example.test/","cookies":true,"local_storage":true});let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();assert_eq!(plan["can_apply"],false);assert_eq!(plan["local_code"],"sc.pageRequired");assert!(execute(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),||async{Ok(())}).await.is_err());assert_eq!(jar.writes,0);
        let input=json!({"origin":"https://shop.example.test/","cookies":true,"local_storage":false});let plan=execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.unwrap();
        let mut dispatched=0;let result=cleaning::run(&mut jar,&tags,request(json!({"action":"site_apply","input":input,"token":plan["token"],"ack":true})),|dispatch|{if dispatch{dispatched+=1;}let cancel=!dispatch&&dispatched==1;async move{if cancel{Err(coded("ck.cancelled"))}else{Ok(())}}}).await.unwrap();assert_eq!(result["reason"],"cancelled");assert_eq!(result["results"][0]["cleared"],1);assert_eq!(result["results"][0]["not_run"],4);assert_eq!(jar.rows.len(),4);
        for origin in ["https://com/","https://example.test/path","https://user:secret@example.test/","https://example.test/?token=secret","file:///tmp/test"]{let input=json!({"origin":origin,"cookies":true,"local_storage":false});assert!(execute(&mut jar,&tags,request(json!({"action":"site_plan","input":input})),||async{Ok(())}).await.is_err());}
    }

}
