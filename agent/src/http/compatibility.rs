// SPDX-License-Identifier: AGPL-3.0-or-later
//! AdsPower-shaped local adapters; the native services own all state changes.
use super::{api_success, endpoint, valid_path_id, workspace, ApiAction, ApiEndpoint, ApiResult};
use crate::{ipc::Agent, store::ApiPageSpec};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};
#[path = "compatibility_write.rs"]
mod write;
#[path = "compatibility_cache.rs"]
mod cache;

pub(super) const SCOPES: &[&str] = &["profiles:automation", "credentials:write"];

#[derive(Debug, Clone, Copy)]
pub(super) enum Resource {
    Status,
    Start,
    Stop,
    Active,
    Cookies,
    Groups,
    GroupCreate,
    Profiles,
    Delete,
    Create,
    Update,
    NewIdentity,
    DeleteCache,
}
pub(super) fn resolve(method: &str, path: &str) -> Option<ApiEndpoint> {
    let (resource, scope) = match (method, path) {
        ("GET", "/status" | "/api/v1/status") => (Resource::Status, "status:read"),
        ("GET", "/api/v1/browser/start") => (Resource::Start, "profiles:start"),
        ("GET", "/api/v1/browser/stop") => (Resource::Stop, "profiles:stop"),
        ("GET", "/api/v1/browser/active") => (Resource::Active, "profiles:read"),
        ("GET", "/api/v1/browser/cookies") => (Resource::Cookies, "cookies:export"),
        ("GET", "/api/v1/group/list") => (Resource::Groups, "profile-groups:read"),
        ("POST", "/api/v1/group/create") => (Resource::GroupCreate, "profile-groups:write"),
        ("GET", "/api/v1/user/list") => (Resource::Profiles, "profiles:read"),
        ("POST", "/api/v1/user/delete") => (Resource::Delete, "profiles:write"),
        ("POST", "/api/v1/user/create") => (Resource::Create, "profiles:write"),
        ("POST", "/api/v1/user/update") => (Resource::Update, "profiles:write"),
        ("POST", "/api/v2/browser-profile/new-identity") => (Resource::NewIdentity, "profiles:reset"),
        ("POST", "/api/v2/browser-profile/delete-cache") => (Resource::DeleteCache, "sites:clear"),
        _ => return None,
    };
    Some(endpoint(ApiAction::Compatibility(resource), scope, method))
}

fn query(raw: &str, allowed: &[&str]) -> Result<BTreeMap<String, String>> {
    let mut fields = BTreeMap::new();
    for (key, value) in form_urlencoded::parse(raw.as_bytes()) {
        ensure!(
            allowed.contains(&key.as_ref())
                && value.len() <= if key == "urls" { 12 * 1024 } else { 1024 }
                && fields
                    .insert(key.into_owned(), value.into_owned())
                    .is_none(),
            "api.queryInvalid"
        );
    }
    Ok(fields)
}
fn project(value: Option<&String>) -> Result<Option<String>> {
    ensure!(value.is_none_or(|v| valid_path_id(v)), "api.queryInvalid");
    Ok(value.cloned())
}
fn page(fields: &BTreeMap<String, String>) -> Result<(usize, usize, usize)> {
    let number = fields
        .get("page")
        .map(|v| v.parse::<usize>())
        .transpose()
        .map_err(|_| anyhow::anyhow!("api.queryInvalid"))?
        .unwrap_or(1);
    let size = fields
        .get("page_size")
        .map(|v| v.parse::<usize>())
        .transpose()
        .map_err(|_| anyhow::anyhow!("api.queryInvalid"))?
        .unwrap_or(100);
    ensure!(number >= 1 && (1..=200).contains(&size), "api.queryInvalid");
    let offset = (number - 1)
        .checked_mul(size)
        .filter(|v| *v <= 100_000)
        .ok_or_else(|| anyhow::anyhow!("api.queryInvalid"))?;
    Ok((number, size, offset))
}
fn timestamp(value: &Value) -> i64 {
    value
        .as_str()
        .and_then(|v| {
            time::OffsetDateTime::parse(v, &time::format_description::well_known::Rfc3339).ok()
        })
        .map(|v| v.unix_timestamp())
        .unwrap_or(0)
}

fn browser_data(mut data: Value, automation: bool) -> Value {
    if !automation {
        if let Some(fields) = data.as_object_mut() {
            for key in ["ws", "bidi_endpoint", "debug_port"] {
                fields.remove(key);
            }
        }
    }
    data
}

pub(super) enum Command {
    NewIdentity { id: String, request: fury_shared::profile_identity::ResetRequest },
    DeleteCache(cache::Command),
    Status,
    Cookies {
        id: String,
        urls: Vec<String>,
    },
    Delete(Vec<String>),
    Create(write::Input),
    Update(write::Input),
    Start {
        id: String,
        cdp: bool,
    },
    Stop(String),
    Active(String),
    Groups {
        project: Option<String>,
        page: usize,
        size: usize,
        offset: usize,
    },
    GroupCreate {
        project: Option<String>,
        name: String,
        revision: i64,
    },
    Profiles {
        project: Option<String>,
        group: Option<Option<String>>,
        sort: String,
        descending: bool,
        page: usize,
        size: usize,
        offset: usize,
    },
}
impl Command {
    pub(super) fn parse(resource: &Resource, body: Value, raw: &str) -> Result<Self> {
        match resource {
            Resource::DeleteCache => {
                ensure!(raw.is_empty(), "api.queryNotSupported");
                Ok(Self::DeleteCache(cache::Command::parse(body)?))
            }
            Resource::NewIdentity => {
                ensure!(raw.is_empty(), "api.queryNotSupported");
                let mut input = body.as_object().cloned().ok_or_else(||anyhow::anyhow!("api.compatibilityInvalid"))?;
                let id = input.remove("profile_id").and_then(|value|value.as_str().filter(|id|valid_path_id(id)).map(str::to_owned))
                    .ok_or_else(||anyhow::anyhow!("api.compatibilityInvalid"))?;
                ensure!(input.contains_key("action"), "identity.resetConfirmationRequired");
                let request = serde_json::from_value(Value::Object(input)).map_err(|_|anyhow::anyhow!("api.compatibilityInvalid"))?;
                Ok(Self::NewIdentity {id, request})
            }
            Resource::Cookies => {
                ensure!(
                    body.as_object().is_some_and(|o| o.is_empty()),
                    "api.getBodyNotSupported"
                );
                let fields = query(raw, &["user_id", "urls"])?;
                let id = fields
                    .get("user_id")
                    .filter(|id| valid_path_id(id))
                    .ok_or_else(|| anyhow::anyhow!("api.queryInvalid"))?
                    .clone();
                let urls = fields
                    .get("urls")
                    .map(String::as_str)
                    .unwrap_or("https://x.com,https://twitter.com")
                    .split(',')
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                crate::cookies::manage::cookie_urls(&urls)
                    .map_err(|_| anyhow::anyhow!("api.queryInvalid"))?;
                Ok(Self::Cookies { id, urls })
            }
            Resource::Create | Resource::Update => {
                ensure!(raw.is_empty(), "api.queryNotSupported");
                let input = write::Input::parse(body, matches!(resource, Resource::Create))?;
                Ok(if matches!(resource, Resource::Create) {
                    Self::Create(input)
                } else {
                    Self::Update(input)
                })
            }
            Resource::Delete => {
                ensure!(raw.is_empty(), "api.queryNotSupported");
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Input {
                    user_ids: Vec<String>,
                }
                let input: Input = serde_json::from_value(body)
                    .map_err(|_| anyhow::anyhow!("api.compatibilityInvalid"))?;
                ensure!(
                    (1..=100).contains(&input.user_ids.len()),
                    "api.compatibilityInvalid"
                );
                let mut unique = std::collections::HashSet::new();
                ensure!(
                    input
                        .user_ids
                        .iter()
                        .all(|id| valid_path_id(id) && unique.insert(id)),
                    "api.compatibilityInvalid"
                );
                Ok(Self::Delete(input.user_ids))
            }
            Resource::Status => {
                ensure!(raw.is_empty(), "api.queryNotSupported");
                Ok(Self::Status)
            }
            Resource::Start | Resource::Stop | Resource::Active => {
                let allowed = if matches!(resource, Resource::Start) {
                    vec!["user_id", "cdp"]
                } else {
                    vec!["user_id"]
                };
                let fields = query(raw, &allowed)?;
                let id = fields
                    .get("user_id")
                    .filter(|v| valid_path_id(v))
                    .ok_or_else(|| anyhow::anyhow!("api.profileIdRequired"))?
                    .clone();
                Ok(match resource {
                    Resource::Start => {
                        let cdp = match fields.get("cdp").map(String::as_str) {
                            None | Some("1") => true,
                            Some("0") => false,
                            _ => anyhow::bail!("api.queryInvalid"),
                        };
                        Self::Start { id, cdp }
                    }
                    Resource::Stop => Self::Stop(id),
                    _ => Self::Active(id),
                })
            }
            Resource::Groups => {
                let fields = query(raw, &["project_id", "page", "page_size"])?;
                let (page, size, offset) = page(&fields)?;
                Ok(Self::Groups {
                    project: project(fields.get("project_id"))?,
                    page,
                    size,
                    offset,
                })
            }
            Resource::GroupCreate => {
                ensure!(raw.is_empty(), "api.queryNotSupported");
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Input {
                    group_name: String,
                    project_id: Option<String>,
                    expected_revision: i64,
                }
                let input: Input = serde_json::from_value(body)
                    .map_err(|_| anyhow::anyhow!("api.compatibilityInvalid"))?;
                ensure!(
                    input.project_id.as_deref().is_none_or(valid_path_id),
                    "api.queryInvalid"
                );
                fury_shared::profile_groups::name(&input.group_name)
                    .map_err(|_| anyhow::anyhow!("api.compatibilityInvalid"))?;
                Ok(Self::GroupCreate {
                    project: input.project_id,
                    name: input.group_name,
                    revision: input.expected_revision,
                })
            }
            Resource::Profiles => {
                let fields = query(
                    raw,
                    &["project_id", "group_id", "page", "page_size", "user_sort"],
                )?;
                let (page, size, offset) = page(&fields)?;
                let group = fields.get("group_id").map(|v| {
                    if v.is_empty() || v == "0" {
                        None
                    } else {
                        Some(v.clone())
                    }
                });
                ensure!(
                    group
                        .as_ref()
                        .is_none_or(|g| g.as_deref().is_none_or(valid_path_id)),
                    "api.queryInvalid"
                );
                let (sort, descending) = if let Some(value) = fields.get("user_sort") {
                    let sort: BTreeMap<String, String> = serde_json::from_str(value)
                        .map_err(|_| anyhow::anyhow!("api.queryInvalid"))?;
                    ensure!(sort.len() == 1, "api.queryInvalid");
                    let (key, direction) = sort.into_iter().next().unwrap();
                    ensure!(
                        ["created_time", "last_open_time"].contains(&key.as_str())
                            && ["asc", "desc"].contains(&direction.as_str()),
                        "api.queryInvalid"
                    );
                    (key, direction == "desc")
                } else {
                    ("created_time".into(), false)
                };
                Ok(Self::Profiles {
                    project: project(fields.get("project_id"))?,
                    group,
                    sort,
                    descending,
                    page,
                    size,
                    offset,
                })
            }
        }
    }
    pub(super) fn mutates(&self) -> bool {
        if let Self::DeleteCache(command) = self {
            return command.mutates();
        }
        if let Self::NewIdentity { request, .. } = self {
            return !matches!(request, fury_shared::profile_identity::ResetRequest::Status);
        }
        matches!(
            self,
            Self::Start { .. }
                | Self::Stop(_)
                | Self::GroupCreate { .. }
                | Self::Delete(_)
                | Self::Create(_)
                | Self::Update(_)
        )
    }
    pub(super) async fn replay(
        &self,
        agent: &Agent,
        mut body: Value,
        automation: bool,
    ) -> Result<Value> {
        if let Self::Start { id, .. } = self {
            if body["code"] == 0 {
                let current = agent
                    .api_running_profile(id)
                    .await?
                    .filter(|data| data["run_id"] == body["data"]["run_id"])
                    .ok_or_else(|| anyhow::anyhow!("api.runChanged"))?;
                body["data"] = browser_data(current, automation);
            }
        }
        Ok(body)
    }
    pub(super) fn automation(&self) -> bool {
        matches!(self, Self::Start { cdp: true, .. })
    }
    pub(super) fn required_scopes(&self) -> Vec<&'static str> {
        let mut required = match self {
            Self::Create(input) | Self::Update(input) => input.scopes(),
            _ => Vec::new(),
        };
        if self.automation() {
            required.push("profiles:automation");
        }
        required
    }
    pub(super) fn private_digest(&self) -> bool {
        matches!(self, Self::Create(input) | Self::Update(input) if input.private_digest())
    }
    pub(super) async fn execute(
        self,
        agent: &Arc<Agent>,
        token_hash: &str,
        automation: bool,
        if_match: Option<&str>,
    ) -> Result<ApiResult> {
        match self {
            Self::DeleteCache(command) => command.execute(agent, token_hash).await,
            Self::NewIdentity {id, request} => {
                let access = workspace::ApiAccess::new(token_hash, vec!["profiles:reset"]);
                Ok(api_success(agent.api_identity_reset(&id, request, access).await?))
            }
            Self::Cookies { id, urls } => {
                let access = workspace::ApiAccess::new(token_hash, vec!["cookies:export"]);
                let value = agent
                    .api_cookie_command(
                        id,
                        crate::cookies::manage::Request::ReadUrls { urls },
                        uuid::Uuid::now_v7().to_string(),
                        false,
                        access.clone(),
                    )
                    .await?;
                access.check(agent).await?;
                Ok(api_success(value))
            }
            Self::Create(input) | Self::Update(input) => {
                let create = input.user_id.is_none();
                let access = workspace::ApiAccess::new(token_hash, input.scopes());
                access.check(agent).await?;
                let mut profile = if let Some(id) = &input.user_id {
                    agent.api_require_local_profile(id).await?;
                    let mut current = super::get_resource(agent, "profiles.get", id).await?;
                    let version =
                        if_match.ok_or_else(|| anyhow::anyhow!("api.preconditionRequired"))?;
                    ensure!(
                        super::resource_etag(&current) == version,
                        "api.versionConflict"
                    );
                    current["_api_if_match"] = json!(version);
                    current
                } else {
                    input.profile()?
                };
                input.patch_profile(&mut profile);
                let id = agent
                    .save_local_profile(profile, input.relations()?, Some(&access))
                    .await?;
                let saved = super::get_resource(agent, "profiles.get", &id).await?;
                let etag = super::resource_etag(&saved);
                let mut result = api_success(if create {
                    json!({"id":id,"etag":etag})
                } else {
                    json!({})
                });
                result.etag = Some(etag);
                Ok(result)
            }
            Self::Delete(ids) => {
                let access = workspace::ApiAccess::new(token_hash, vec!["profiles:write"]);
                let mut results = Vec::with_capacity(ids.len());
                let mut locked = Vec::new();
                let mut failed = Vec::new();
                let mut deleted = 0;
                for id in ids {
                    // A batch must not continue using authority captured before
                    // a revocation/expiry/legacy rotation between its writes.
                    access.check(agent).await?;
                    let outcome = async {
                        agent.api_require_local_profile(&id).await?;
                        let current = super::get_resource(agent, "profiles.get", &id).await?;
                        let etag = super::resource_etag(&current);
                        access.check(agent).await?;
                        super::execute_endpoint(
                            agent,
                            &ApiAction::ProfileDelete(id.clone()),
                            json!({}),
                            None,
                            Some(&etag),
                        )
                        .await
                    }
                    .await;
                    match outcome {
                        Ok(_) => {
                            deleted += 1;
                            results.push(
                                json!({"id":id,"state":"deleted","status":200,"code":"deleted"}),
                            );
                        }
                        Err(error) => {
                            let (status, code) = super::operation_problem(&error);
                            let protected = status == 409;
                            if protected {
                                locked.push(id.clone())
                            } else {
                                failed.push(id.clone())
                            }
                            results.push(json!({"id":id,"state":if protected{"protected"}else{"failed"},"status":status,"code":code}));
                        }
                    }
                }
                access.check(agent).await?;
                let state = if deleted == results.len() {
                    "applied"
                } else if deleted == 0 {
                    "failed"
                } else {
                    "partial"
                };
                Ok(api_success(
                    json!({"deleted":deleted,"locked":locked,"failed":failed,"results":results,"state":state}),
                ))
            }
            Self::Status => {
                let data = agent.dispatch_public("status", json!({})).await?;
                Ok(api_success(
                    json!({"version":data["version"],"running_count":data["running"].as_array().map(Vec::len).unwrap_or(0)}),
                ))
            }
            Self::Start { id, cdp } => Ok(api_success(browser_data(
                agent.api_compatibility_lifecycle(&id, Some(cdp)).await?,
                automation,
            ))),
            Self::Stop(id) => Ok(api_success(
                agent.api_compatibility_lifecycle(&id, None).await?,
            )),
            Self::Active(id) => {
                let data = agent
                    .api_running_profile(&id)
                    .await?
                    .unwrap_or_else(|| json!({"status":"Inactive","running":false}));
                Ok(api_success(browser_data(data, automation)))
            }
            Self::Groups {
                project,
                page,
                size,
                offset,
            } => {
                let snapshot = workspace::Command::Groups {
                    project,
                    edit: None,
                }
                .execute(
                    agent,
                    workspace::ApiAccess::new(token_hash, vec!["profile-groups:read"]),
                )
                .await?;
                let list: Vec<_> = snapshot.body["data"]["groups"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .skip(offset)
                    .take(size)
                    .map(|g| json!({"group_id":g["id"],"group_name":g["name"]}))
                    .collect();
                Ok(api_success(
                    json!({"list":list,"page":page,"page_size":size,"revision":snapshot.body["data"]["revision"]}),
                ))
            }
            Self::GroupCreate {
                project,
                name,
                revision,
            } => {
                use fury_shared::profile_groups::{Change, Edit};
                let snapshot = workspace::Command::Groups {
                    project,
                    edit: Some(Edit {
                        expected_revision: revision,
                        change: Change::Create {
                            name,
                            parent_id: None,
                        },
                    }),
                }
                .execute(
                    agent,
                    workspace::ApiAccess::new(token_hash, vec!["profile-groups:write"]),
                )
                .await?;
                let row = &snapshot.body["data"]["groups"][0];
                Ok(api_success(
                    json!({"group_id":row["id"],"group_name":row["name"],"revision":snapshot.body["data"]["revision"]}),
                ))
            }
            Self::Profiles {
                project,
                group,
                sort,
                descending,
                page,
                size,
                offset,
            } => {
                let snapshot = agent
                    .dispatch_public("profileGroups.list", json!({"project_id":project}))
                    .await?;
                if let Some(Some(group)) = &group {
                    ensure!(
                        snapshot["groups"]
                            .as_array()
                            .is_some_and(|rows| rows.iter().any(|row| row["id"] == *group)),
                        "api.resourceNotFound"
                    );
                }
                let rows = agent
                    .api_profiles_page(&ApiPageSpec {
                        limit: size,
                        sort,
                        descending,
                        project_id: project,
                        group,
                        offset: Some(offset),
                        ..Default::default()
                    })
                    .await?;
                let members: BTreeMap<_, _> = snapshot["members"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|row| {
                        Some((
                            row["profile_id"].as_str()?.to_owned(),
                            row["group_id"].as_str().unwrap_or("0").to_owned(),
                        ))
                    })
                    .collect();
                let list:Vec<_>=rows.rows.iter().map(|row|json!({"user_id":row["id"],"name":row["name"],"group_id":row["id"].as_str().and_then(|id|members.get(id)).map(String::as_str).unwrap_or("0"),
                    "serial_number":row["id"],"created_time":timestamp(&row["created_at"]),"last_open_time":timestamp(&row["last_opened_at"]),"running":row["running"]})).collect();
                Ok(api_success(
                    json!({"list":list,"page":page,"page_size":size,"has_more":rows.has_more}),
                ))
            }
        }
    }
}
