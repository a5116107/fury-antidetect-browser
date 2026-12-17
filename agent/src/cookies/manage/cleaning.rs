// SPDX-License-Identifier: AGPL-3.0-or-later
//! Signed, exact site cleanup. No global clear, navigation or page shutdown.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    origin: String,
    cookies: bool,
    local_storage: bool,
    #[serde(default)]
    indexed_db: bool,
    #[serde(default)]
    cache_storage: bool,
    #[serde(default)]
    http_cache: bool,
    #[serde(default)]
    shared_cookies: bool,
    #[serde(default)]
    partitioned_cookies: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Token {
    expires_at: i64,
    version: String,
    signature: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    LocalStorage,
    IndexedDb,
    CacheStorage,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::LocalStorage => "local_storage",
            Self::IndexedDb => "indexed_db",
            Self::CacheStorage => "cache_storage",
        }
    }
    fn protocol(self) -> &'static str {
        match self {
            Self::IndexedDb => "indexeddb",
            _ => self.name(),
        }
    }
}
impl Input {
    fn kinds(&self) -> impl Iterator<Item = Kind> {
        [
            (self.local_storage, Kind::LocalStorage),
            (self.indexed_db, Kind::IndexedDb),
            (self.cache_storage, Kind::CacheStorage),
        ]
        .into_iter()
        .filter_map(|(enabled, kind)| enabled.then_some(kind))
    }
}
#[derive(Clone, Default, PartialEq, Serialize)]
pub(super) struct Storage {
    pub(super) key: String,
    pub(super) items: Vec<Value>,
    pub(super) tabs: Vec<String>,
}
impl Storage {
    fn revision(&self, tags: &Tags<'_>) -> Result<String> {
        tags.tag("site-storage", &serde_json::to_value(self)?)
    }
}
fn origin(input: &Input) -> Result<(String, String, String)> {
    check(
        input.cookies || input.http_cache || input.kinds().next().is_some(),
        "sc.chooseType",
    )?;
    check(
        input.cookies || (!input.shared_cookies && !input.partitioned_cookies),
        "sc.invalid",
    )?;
    let (host, site) = exporting::site(&input.origin).map_err(|_| coded("sc.invalidOrigin"))?;
    let origin = reqwest::Url::parse(&input.origin)
        .map_err(|_| coded("sc.invalidOrigin"))?
        .origin()
        .ascii_serialization();
    Ok((origin, host, site))
}
fn selected<'a>(
    snapshot: &'a Snapshot,
    input: &Input,
    host: &str,
    site: &str,
) -> Vec<&'a Observed> {
    if !input.cookies {
        return vec![];
    }
    snapshot
        .rows
        .iter()
        .filter(|row| {
            let Some(key) = &row.key else {
                return false;
            };
            // A Gecko store is part of the identity even without a site partition.
            // Origin-only cleanup has no consent to affect other containers or FPI.
            if !snapshot.chromium {
                let native = &row.raw["partition"];
                if native["storeId"] != "firefox-default" || native["firstPartyDomain"] != "" {
                    return false;
                }
            }
            if let Some(partition) = row.raw.get("partitionKey").filter(|v| !v.is_null()) {
                return input.partitioned_cookies && partition["topLevelSite"] == site;
            }
            if key.domain.starts_with('.') {
                input.shared_cookies
                    && (key.domain.trim_start_matches('.') == host || host.ends_with(&key.domain))
            } else {
                key.domain == host
            }
        })
        .collect()
}
fn sign(tags: &Tags<'_>, input: &Input, token: &Token) -> Result<String> {
    tags.tag(
        "site-cleanup-plan",
        &json!([1, tags.context, input, token.expires_at, token.version]),
    )
}
fn revision(
    tags: &Tags<'_>,
    jar: &Snapshot,
    storage: &[(Kind, Result<Storage>)],
    input: &Input,
    http_cache: Option<&Result<crate::cookies::http_cache::Observation>>,
) -> Result<String> {
    tags.tag(
        "site-cleanup-revision",
        &json!([
            http_cache.map(|r|json!([r.as_ref().ok(),r.as_ref().err().map(storage_code)])),
            input
                .cookies
                .then(|| snapshot_version(jar, tags).map(|version| (jar.chromium, version)))
                .transpose()?,
            storage
                .iter()
                .map(|(kind, result)| Ok(json!([
                    kind,
                    result.as_ref().ok().map(|s| s.revision(tags)).transpose()?,
                    result.as_ref().err().map(storage_code)
                ])))
                .collect::<Result<Vec<_>>>()?
        ]),
    )
}
fn storage_code(error: &anyhow::Error) -> &'static str {
    match error.downcast_ref::<crate::ipc::Coded>().map(|e| e.code) {
        Some("ck.tooLarge") => "ck.tooLarge",
        Some("sc.unsupported") => "sc.unsupported",
        Some("sc.unreadable") => "sc.unreadable",
        Some("sc.busy") => "sc.busy",
        Some("sc.changed") => "sc.changed",
        Some("sc.needsReview") => "sc.needsReview",
        Some("sc.geckoCache") => "sc.geckoCache",
        Some("sc.httpUnsupported") => "sc.httpUnsupported",
        Some("sc.helperRestart") => "sc.helperRestart",
        Some("sc.helperDamaged") => "sc.helperDamaged",
        _ => "sc.pageRequired",
    }
}
fn script_code(value: &Value) -> &'static str {
    match value.as_str() {
        Some("sc.busy") => "sc.busy",
        Some("sc.changed") => "sc.changed",
        Some("ck.tooLarge") => "ck.tooLarge",
        Some("sc.unsupported") => "sc.unsupported",
        _ => "sc.unreadable",
    }
}
fn stopped(error: &anyhow::Error) -> &'static str {
    if error
        .downcast_ref::<crate::ipc::Coded>()
        .is_some_and(|e| e.code == "ck.cancelled")
    {
        "cancelled"
    } else {
        "access_changed"
    }
}
pub(super) async fn run<J, A, F>(
    jar: &mut J,
    tags: &Tags<'_>,
    request: Request,
    mut checkpoint: A,
) -> Result<Value>
where
    J: Jar,
    A: FnMut(bool) -> F,
    F: Future<Output = Result<()>> + Send,
{
    if matches!(request, Request::SiteCapabilities{}) {
        checkpoint(false).await?;
        let capability = jar.http_cache().await;
        checkpoint(false).await?;
        return Ok(json!({"http_cache":capability.is_ok(),"http_cache_code":capability.as_ref().err().map(storage_code)}));
    }
    let (input, token, ack) = match request {
        Request::SitePlan { input } => (input, None, false),
        Request::SiteApply { input, token, ack } => (input, Some(token), ack),
        _ => return Err(coded("sc.invalid")),
    };
    let (origin, host, site) = origin(&input)?;
    check(!input.cookies || jar.complete(), "sc.geckoCookies")?;
    let snapshot = if input.cookies {
        read(jar, tags).await?
    } else {
        Snapshot::new(vec![], true, tags)?
    };
    check(
        !input.cookies || (snapshot.complete && snapshot.rows.iter().all(|r| r.key.is_some())),
        "ck.partitionUnknown",
    )?;
    let mut storage = Vec::new();
    for kind in input.kinds() {
        checkpoint(false).await?;
        storage.push((kind, jar.storage(&origin, kind).await));
    }
    let http_cache = if input.http_cache {checkpoint(false).await?;Some(jar.http_cache().await)}else{None};
    let rows = selected(&snapshot, &input, &host, &site);
    check(rows.iter().all(|row| row.editable()), "ck.partitionUnknown")?;
    let version = revision(tags, &snapshot, &storage, &input, http_cache.as_ref())?;
    let Some(token) = token else {
        checkpoint(false).await?;
        let mut token = Token {
            expires_at: now() as i64 + 600,
            version,
            signature: String::new(),
        };
        token.signature = sign(tags, &input, &token)?;
        let mut preview = json!({
            "token":token, "origin":origin, "cookies":rows.len(), "expires_in_seconds":600,
            "shared":rows.iter().filter(|r|r.key.as_ref().unwrap().domain.starts_with('.')).count(),
            "partitioned":rows.iter().filter(|r|!r.raw["partitionKey"].is_null()).count(),
        });
        preview["http_cache"] = json!(http_cache.as_ref().map(|r|r.is_ok()));
        preview["http_cache_code"] = json!(http_cache.as_ref().and_then(|r|r.as_ref().err()).map(storage_code));
        preview["can_apply"] = json!(storage.iter().all(|(_,r)|r.is_ok()) && http_cache.as_ref().is_none_or(|r|r.is_ok()));
        for kind in [Kind::LocalStorage, Kind::IndexedDb, Kind::CacheStorage] {
            let value = storage.iter().find(|(k, _)| *k == kind).map(|(_, r)| r);
            preview[kind.name()] =
                json!(value.and_then(|r| r.as_ref().ok()).map(|s| s.items.len()));
            preview[if kind == Kind::LocalStorage {
                "local_code".into()
            } else {
                format!("{}_code", kind.name())
            }] = json!(value.and_then(|r| r.as_ref().err()).map(storage_code));
        }
        preview["open_tabs"] = json!(storage
            .iter()
            .find_map(|(_, r)| r.as_ref().ok())
            .map(|s| s.tabs.len()));
        return Ok(preview);
    };
    check(ack, "sc.confirmRequired")?;
    check(
        token.expires_at >= now() as i64 && token.expires_at <= now() as i64 + 600,
        "sc.expired",
    )?;
    check(
        matching_tag(&sign(tags, &input, &token)?, &token.signature) && token.version == version,
        "sc.changed",
    )?;
    for (_, result) in &storage {
        if let Err(error) = result {
            return Err(coded(storage_code(error)));
        }
    }
    if let Some(Err(error)) = &http_cache {return Err(coded(storage_code(error)));}
    checkpoint(false).await?;
    let targets = rows
        .iter()
        .map(|r| Target {
            id: r.id.clone(),
            revision: r.revision.clone(),
        })
        .collect::<Vec<_>>();
    let mut results = Vec::new();
    let mut reason = None;
    let mut deleted = 0usize;
    let mut attempted = 0usize;
    if input.cookies {
        for target in &targets {
            if reason.is_some() {
                break;
            }
            if let Err(error) = checkpoint(false).await {
                reason = Some(stopped(&error));
                break;
            }
            if let Err(error) = checkpoint(true).await {
                reason = Some(stopped(&error));
                break;
            }
            let row = snapshot.target(target)?;
            attempted += 1;
            match remove(jar, tags, row.key.as_ref().unwrap(), &row.revision).await {
                Ok(true) => deleted += 1,
                _ => reason = Some("needs_review"),
            }
        }
        let after = read(jar, tags).await.and_then(|current| {
            check(current.complete && current.rows.iter().all(|r| r.key.is_some()), "ck.partitionUnknown")?;
            Ok(current)
        });
        let state = match after {
            Ok(ref after) => {
                let touched = rows
                    .iter()
                    .map(|r| r.key.as_ref().unwrap())
                    .collect::<Vec<_>>();
                let remaining = selected(after, &input, &host, &site).len();
                if !peers_unchanged(&snapshot, after, &touched) {
                    reason = Some("peers_changed");
                }
                if reason.is_some() {
                    "partial"
                } else if remaining > 0 {
                    reason = Some("recreated");
                    "recreated"
                } else {
                    "cleared"
                }
            }
            Err(_) => {
                reason = Some("needs_review");
                "needs_review"
            }
        };
        results.push(json!({"kind":"cookies","state":state,"before":targets.len(),"cleared":deleted,"remaining":after.as_ref().ok().map(|s|selected(s,&input,&host,&site).len()),"not_run":targets.len()-attempted,"unconfirmed":attempted-deleted}));
    }
    for (kind, observed) in &storage {
        let before = observed.as_ref().unwrap();
        let mut state = "not_run";
        let mut remaining = None;
        if reason.is_none() {
            if let Err(error) = checkpoint(false).await {
                reason = Some(stopped(&error));
            }
        }
        if reason.is_none() {
            match jar.storage(&origin, *kind).await {
                Ok(current) if current.revision(tags)? == before.revision(tags)? => {}
                _ => reason = Some("changed"),
            }
        }
        if reason.is_none() {
            if let Err(error) = checkpoint(true).await {
                reason = Some(stopped(&error));
            }
        }
        if reason.is_none() {
            let write = jar.clear_storage(&origin, *kind, before).await;
            match jar.storage(&origin, *kind).await {
                Ok(current) => {
                    remaining = Some(current.items.len());
                    if current.items.is_empty() && write.is_ok() {
                        state = "cleared";
                    } else {
                        state = if write.is_ok() {
                            "recreated"
                        } else {
                            "needs_review"
                        };
                        reason = Some(state);
                    }
                }
                Err(_) => {
                    state = "needs_review";
                    reason = Some("needs_review");
                }
            }
        }
        results.push(
            json!({"kind":kind,"state":state,"before":before.items.len(),"remaining":remaining}),
        );
    }
    if let Some(Ok(expected)) = http_cache {
        let mut state="not_run";
        if reason.is_none() {if let Err(error)=checkpoint(false).await {reason=Some(stopped(&error));}}
        if reason.is_none() {match jar.http_cache().await {Ok(current) if current==expected=>{},_=>reason=Some("changed")}}
        if reason.is_none() {if let Err(error)=checkpoint(true).await {reason=Some(stopped(&error));}}
        if reason.is_none() {
            state=match jar.clear_http_cache(&origin,&expected).await {Ok(())=>"submitted",Err(_)=>{reason=Some("needs_review");"needs_review"}};
        }
        results.push(json!({"kind":"http_cache","state":state,"before":null,"remaining":null}));
    }
    Ok(
        json!({"state":if reason.is_none(){"applied"}else{"needs_review"},"reason":reason,"results":results}),
    )
}

impl ChromiumJar {
    async fn storage_items(
        &mut self,
        session: &str,
        frame: &Value,
        key: &str,
        kind: Kind,
    ) -> Result<Vec<Value>> {
        const LIMIT: usize = 10 * 1024 * 1024;
        let mut items = match kind {
            Kind::LocalStorage => {
                let result = self
                    .0
                    .call_in(
                        Some(session),
                        "DOMStorage.getDOMStorageItems",
                        json!({"storageId":{"storageKey":key,"isLocalStorage":true}}),
                    )
                    .await?;
                let mut items = result["entries"]
                    .as_array()
                    .cloned()
                    .ok_or_else(|| coded("sc.unreadable"))?;
                check(
                    items.iter().all(|r| {
                        r.as_array()
                            .is_some_and(|r| r.len() == 2 && r.iter().all(Value::is_string))
                    }),
                    "sc.unreadable",
                )?;
                items.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
                items
            }
            Kind::IndexedDb => {
                let world=self.0.call_in(Some(session),"Page.createIsolatedWorld",json!({"frameId":frame,"worldName":"fury-site-data","grantUniveralAccess":false})).await?;
                let context = world["executionContextId"]
                    .as_u64()
                    .ok_or_else(|| coded("sc.unreadable"))?;
                let reply=self.0.call_in(Some(session),"Runtime.evaluate",json!({"expression":format!("({})()",include_str!("indexed-db.js")),"contextId":context,"returnByValue":true,"awaitPromise":true,"silent":true,"timeout":6000})).await?;
                check(reply.get("exceptionDetails").is_none(), "sc.unreadable")?;
                let value = &reply["result"]["value"];
                if value["ok"] != true {
                    return Err(coded(script_code(&value["code"])));
                }
                let mut items = value["items"]
                    .as_array()
                    .cloned()
                    .ok_or_else(|| coded("sc.unreadable"))?;
                for db in &mut items {
                    let name = db["name"]
                        .as_str()
                        .ok_or_else(|| coded("sc.unreadable"))?
                        .to_owned();
                    for store in db["stores"]
                        .as_array_mut()
                        .ok_or_else(|| coded("sc.unreadable"))?
                    {
                        let metadata=self.0.call_in(Some(session),"IndexedDB.getMetadata",json!({"storageKey":key,"databaseName":name,"objectStoreName":store["name"]})).await?;
                        check(
                            metadata["entriesCount"].as_u64()
                                == store["rows"].as_array().map(|r| r.len() as u64),
                            "sc.changed",
                        )?;
                        store["metadata"] = metadata;
                    }
                }
                items
            }
            Kind::CacheStorage => {
                use sha2::{Digest, Sha256};
                let names = self
                    .0
                    .call_in(
                        Some(session),
                        "CacheStorage.requestCacheNames",
                        json!({"storageKey":key}),
                    )
                    .await?;
                let caches = names["caches"]
                    .as_array()
                    .ok_or_else(|| coded("sc.unreadable"))?;
                check(caches.len() <= 256, "ck.tooLarge")?;
                let (mut items, mut bytes, mut count) = (Vec::new(), 0usize, 0usize);
                for cache in caches {
                    check(cache["storageKey"] == key, "sc.unsupported")?;
                    let id = cache["cacheId"]
                        .as_str()
                        .ok_or_else(|| coded("sc.unreadable"))?;
                    let mut entries = Vec::new();
                    let mut total = None;
                    loop {
                        let data = self
                            .0
                            .call_in(
                                Some(session),
                                "CacheStorage.requestEntries",
                                json!({"cacheId":id,"skipCount":entries.len(),"pageSize":100}),
                            )
                            .await?;
                        let size = data["returnCount"]
                            .as_u64()
                            .ok_or_else(|| coded("sc.unreadable"))?
                            as usize;
                        check(size <= 10000, "ck.tooLarge")?;
                        check(total.is_none_or(|old| old == size), "sc.changed")?;
                        total = Some(size);
                        let page = data["cacheDataEntries"]
                            .as_array()
                            .ok_or_else(|| coded("sc.unreadable"))?;
                        check(!page.is_empty() || entries.len() == size, "sc.changed")?;
                        for entry in page {
                            count += 1;
                            check(count <= 10000, "ck.tooLarge")?;
                            let response=self.0.call_in(Some(session),"CacheStorage.requestCachedResponse",json!({"cacheId":id,"requestURL":entry["requestURL"],"requestHeaders":entry["requestHeaders"]})).await?;
                            let body = response["response"]["body"]
                                .as_str()
                                .ok_or_else(|| coded("sc.unreadable"))?;
                            bytes = bytes
                                .saturating_add(body.len())
                                .saturating_add(serde_json::to_vec(entry)?.len());
                            check(bytes <= LIMIT, "ck.tooLarge")?;
                            entries.push(json!({"metadata":entry,"body_hash":format!("{:x}",Sha256::digest(body.as_bytes()))}));
                        }
                        check(entries.len() <= size, "sc.changed")?;
                        if entries.len() == size {
                            break;
                        }
                    }
                    entries.sort_by_cached_key(Value::to_string);
                    items.push(json!({"name":cache["cacheName"],"entries":entries}));
                }
                items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
                items
            }
        };
        check(
            items.len() <= 10000 && serde_json::to_vec(&items)?.len() <= LIMIT,
            "ck.tooLarge",
        )?;
        // Canonical order is part of the signed snapshot, not the engine's listing order.
        if kind == Kind::IndexedDb {
            items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        }
        Ok(items)
    }
    pub(super) async fn inspect_storage(
        &mut self,
        origin: &str,
        kind: Kind,
        expected: Option<&Storage>,
    ) -> Result<Storage> {
        let contexts = self.0.call("Target.getBrowserContexts", json!({})).await?;
        let contexts = contexts["browserContextIds"]
            .as_array()
            .ok_or_else(|| coded("sc.pageRequired"))?;
        let infos = self.0.call("Target.getTargets", json!({})).await?;
        let mut tabs = infos["targetInfos"]
            .as_array()
            .ok_or_else(|| coded("sc.pageRequired"))?
            .iter()
            .filter(|t| {
                t["type"] == "page"
                    && !contexts.contains(&t["browserContextId"])
                    && t["url"]
                        .as_str()
                        .and_then(|s| reqwest::Url::parse(s).ok())
                        .is_some_and(|u| u.origin().ascii_serialization() == origin)
            })
            .filter_map(|t| t["targetId"].as_str().map(String::from))
            .collect::<Vec<_>>();
        tabs.sort();
        let target = tabs.first().ok_or_else(|| coded("sc.pageRequired"))?;
        let attached = self
            .0
            .call(
                "Target.attachToTarget",
                json!({"targetId":target,"flatten":true}),
            )
            .await?;
        let session = attached["sessionId"]
            .as_str()
            .ok_or_else(|| coded("sc.pageRequired"))?;
        let result = async {
            let tree = self
                .0
                .call_in(Some(session), "Page.getFrameTree", json!({}))
                .await?;
            let frame = &tree["frameTree"]["frame"];
            check(
                frame["url"]
                    .as_str()
                    .and_then(|s| reqwest::Url::parse(s).ok())
                    .is_some_and(|u| u.origin().ascii_serialization() == origin),
                "sc.changed",
            )?;
            let key = self
                .0
                .call_in(
                    Some(session),
                    "Storage.getStorageKeyForFrame",
                    json!({"frameId":frame["id"]}),
                )
                .await?;
            let key = key["storageKey"]
                .as_str()
                .ok_or_else(|| coded("sc.pageRequired"))?
                .to_string();
            check(key == format!("{origin}/"), "sc.unsupported")?;
            let items = tokio::time::timeout(
                std::time::Duration::from_secs(8),
                self.storage_items(session, &frame["id"], &key, kind),
            )
            .await
            .map_err(|_| coded("sc.busy"))?
            .map_err(|error| {
                if error.downcast_ref::<crate::ipc::Coded>().is_some() {
                    error
                } else {
                    coded("sc.unreadable")
                }
            })?;
            let current = Storage {
                key: key.clone(),
                items,
                tabs,
            };
            if let Some(expected) = expected {
                check(&current == expected, "sc.changed")?;
                self.0
                    .call_in(
                        Some(session),
                        "Storage.clearDataForStorageKey",
                        json!({"storageKey":key,"storageTypes":kind.protocol()}),
                    )
                    .await?;
            }
            Ok(current)
        }
        .await;
        let detached = self
            .0
            .call("Target.detachFromTarget", json!({"sessionId":session}))
            .await;
        match (result, detached) {
            (Ok(value), Ok(_)) => Ok(value),
            (Err(error), _) => Err(error),
            (Ok(_), Err(_)) => Err(coded("sc.needsReview")),
        }
    }
}

impl GeckoJar<'_> {
    pub(super) async fn inspect_storage(
        &mut self,
        origin: &str,
        kind: Kind,
        expected: Option<&Storage>,
    ) -> Result<Storage> {
        // CacheStorage.open creates absent caches; BiDi159 has no read-only
        // enumeration by native cache identity. Do not introduce a preview race.
        check(kind != Kind::CacheStorage, "sc.geckoCache")?;
        let mut client = crate::bidi::Client::connect(self.0).await?;
        let result = async {
            let pages = gecko_pages(&mut client, origin).await?;
            let (page, context) = pages.first().ok_or_else(|| coded("sc.pageRequired"))?;
            let tabs = pages
                .iter()
                .map(|(page, _)| page.clone())
                .collect::<Vec<_>>();
            let key = format!("gecko:default:{origin}");
            if let Some(before) = expected {
                check(before.key == key && before.tabs == tabs, "sc.changed")?;
            }
            let script = |wanted: Option<&Vec<Value>>| -> Result<String> { Ok(format!(
                "(async()=>JSON.stringify(await ({})({}, {}, {}, {}, {})))()",
                include_str!("gecko-storage.js"),
                include_str!("indexed-db.js"),
                serde_json::to_string(kind.name())?,
                serde_json::to_string(origin)?,
                serde_json::to_string(page)?,
                serde_json::to_string(&wanted)?
            )) };
            let decode = |response: Value| -> Result<Vec<Value>> {
                let value: Value = serde_json::from_str(response.as_str().ok_or_else(|| coded("sc.unreadable"))?)?;
                if value["ok"] != true { return Err(coded(script_code(&value["code"]))); }
                check(value["page"] == page.as_str(), "sc.changed")?;
                let items = value["items"].as_array().cloned().ok_or_else(|| coded("sc.unreadable"))?;
                check(items.len() <= 10000 && serde_json::to_vec(&items)?.len() <= 10 * 1024 * 1024, "ck.tooLarge")?;
                Ok(items)
            };
            let native = if kind == Kind::IndexedDb { Some(gecko_metadata::read(&self.1, origin).await) } else { None };
            // IndexedDB must first bind the generator the browser script does
            // not expose. LocalStorage retains its original atomic script path.
            let wanted = if kind == Kind::IndexedDb { None } else { expected.map(|s| &s.items) };
            let raw = decode(client.evaluate(context, &script(wanted)?, true).await?)?;
            let mut items = raw.clone();
            if kind == Kind::IndexedDb && gecko_metadata::needs_native(&items) {
                let before = native.ok_or_else(|| coded("sc.unreadable"))??;
                let after = gecko_metadata::read(&self.1, origin).await?;
                check(before == after, "sc.changed")?;
                gecko_metadata::bind(&mut items, &after)?;
            }
            let after = gecko_pages(&mut client, origin).await?;
            check(after.iter().map(|(p, _)| p).eq(tabs.iter()), "sc.changed")?;
            let current = Storage { key, items, tabs };
            if let Some(expected) = expected.filter(|_| kind == Kind::IndexedDb) {
                check(&current == expected, "sc.changed")?;
                // Re-read schema/content in the same sandbox that deletes;
                // native metadata has already matched the signed observation.
                decode(client.evaluate(context, &script(Some(&raw))?, true).await?)?;
            }
            Ok(current)
        }
        .await;
        client.detach().await;
        result.map_err(|error: anyhow::Error| {
            if error.downcast_ref::<crate::ipc::Coded>().is_some() {
                error
            } else {
                coded("sc.unreadable")
            }
        })
    }
}

async fn gecko_pages(
    client: &mut crate::bidi::Client,
    origin: &str,
) -> Result<Vec<(String, String)>> {
    let tree = client
        .call("browsingContext.getTree", json!({"maxDepth":0}))
        .await?;
    let mut pages = Vec::new();
    for context in tree["contexts"]
        .as_array()
        .ok_or_else(|| coded("sc.unreadable"))?
    {
        if context["userContext"] != "default" || context["parent"].as_str().is_some() {
            continue;
        }
        if !context["url"]
            .as_str()
            .and_then(|s| reqwest::Url::parse(s).ok())
            .is_some_and(|url| url.origin().ascii_serialization() == origin)
        {
            continue;
        }
        let id = context["context"]
            .as_str()
            .ok_or_else(|| coded("sc.unreadable"))?;
        let marker=client.evaluate(id,"JSON.stringify({origin:location.origin,top:self===top,page:JSON.stringify([location.href,performance.timeOrigin])})",true).await?;
        let marker: Value =
            serde_json::from_str(marker.as_str().ok_or_else(|| coded("sc.unreadable"))?)?;
        check(
            marker["origin"] == origin && marker["top"] == true,
            "sc.changed",
        )?;
        pages.push((
            marker["page"]
                .as_str()
                .ok_or_else(|| coded("sc.unreadable"))?
                .to_owned(),
            id.to_owned(),
        ));
    }
    pages.sort();
    check(pages.len() <= 256, "ck.tooLarge")?;
    Ok(pages)
}
