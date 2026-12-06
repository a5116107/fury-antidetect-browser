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
#[derive(Clone, Default, Serialize)]
pub(super) struct Local {
    pub(super) key: String,
    pub(super) items: Vec<Value>,
    pub(super) tabs: Vec<String>,
}
impl Local {
    fn revision(&self, tags: &Tags<'_>) -> Result<String> {
        tags.tag("local-storage", &serde_json::to_value(self)?)
    }
}
fn origin(input: &Input) -> Result<(String, String, String)> {
    check(input.cookies || input.local_storage, "sc.chooseType")?;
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
            if let Some(partition) = &key.partition {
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
    local: &Option<Local>,
    input: &Input,
) -> Result<String> {
    tags.tag(
        "site-cleanup-revision",
        &json!([
            input
                .cookies
                .then(|| snapshot_version(jar, tags))
                .transpose()?,
            local.as_ref().map(|l| l.revision(tags)).transpose()?
        ]),
    )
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
    let (input, token, ack) = match request {
        Request::SitePlan { input } => (input, None, false),
        Request::SiteApply { input, token, ack } => (input, Some(token), ack),
        _ => return Err(coded("sc.invalid")),
    };
    let (origin, host, site) = origin(&input)?;
    check(jar.chromium(), "sc.unsupported")?;
    let snapshot = read(jar, tags).await?;
    check(
        !input.cookies || snapshot.rows.iter().all(|r| r.key.is_some()),
        "ck.partitionUnknown",
    )?;
    let local_result = if input.local_storage {
        Some(jar.local(&origin).await)
    } else {
        None
    };
    let local_code = local_result
        .as_ref()
        .and_then(|r| r.as_ref().err())
        .map(
            |error| match error.downcast_ref::<crate::ipc::Coded>().map(|e| e.code) {
                Some("ck.tooLarge") => "ck.tooLarge",
                Some("sc.unsupported") => "sc.unsupported",
                _ => "sc.pageRequired",
            },
        );
    let local = local_result.and_then(Result::ok);
    let rows = selected(&snapshot, &input, &host, &site);
    let version = revision(tags, &snapshot, &local, &input)?;
    let Some(token) = token else {
        let mut token = Token {
            expires_at: now() as i64 + 600,
            version,
            signature: String::new(),
        };
        token.signature = sign(tags, &input, &token)?;
        return Ok(
            json!({"token":token,"origin":origin,"cookies":rows.len(),"shared":rows.iter().filter(|r|r.key.as_ref().unwrap().domain.starts_with('.')).count(),"partitioned":rows.iter().filter(|r|r.key.as_ref().unwrap().partition.is_some()).count(),"local_storage":local.as_ref().map(|l|l.items.len()),"open_tabs":local.as_ref().map(|l|l.tabs.len()),"local_code":local_code,"can_apply":local_code.is_none(),"expires_in_seconds":600}),
        );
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
    check(local_code.is_none(), "sc.pageRequired")?;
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
        let after = read(jar, tags).await;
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
    if input.local_storage {
        let before = local.as_ref().unwrap();
        let mut state = "not_run";
        let mut remaining = None;
        if reason.is_none() {
            if let Err(error) = checkpoint(false).await {
                reason = Some(stopped(&error));
            }
        }
        if reason.is_none() {
            match jar.local(&origin).await {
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
            let write = jar.clear_local(&origin).await;
            match jar.local(&origin).await {
                Ok(current) => {
                    remaining = Some(current.items.len());
                    if current.items.is_empty() {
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
        results.push(json!({"kind":"local_storage","state":state,"before":before.items.len(),"remaining":remaining}));
    }
    Ok(
        json!({"state":if reason.is_none(){"applied"}else{"needs_review"},"reason":reason,"results":results}),
    )
}

impl ChromiumJar {
    pub(super) async fn inspect_local(&mut self, origin: &str, clear: bool) -> Result<Local> {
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
            let storage = json!({"storageKey":key,"isLocalStorage":true});
            if clear {
                self.0
                    .call_in(
                        Some(session),
                        "DOMStorage.clear",
                        json!({"storageId":storage}),
                    )
                    .await?;
            }
            let result = self
                .0
                .call_in(
                    Some(session),
                    "DOMStorage.getDOMStorageItems",
                    json!({"storageId":storage}),
                )
                .await?;
            let mut items = result["entries"]
                .as_array()
                .cloned()
                .ok_or_else(|| coded("sc.pageRequired"))?;
            check(
                items.len() <= 10000 && serde_json::to_vec(&items)?.len() <= 10 * 1024 * 1024,
                "ck.tooLarge",
            )?;
            check(
                items.iter().all(|r| {
                    r.as_array()
                        .is_some_and(|r| r.len() == 2 && r.iter().all(Value::is_string))
                }),
                "sc.invalid",
            )?;
            items.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
            Ok(Local { key, items, tabs })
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
