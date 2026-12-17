// SPDX-License-Identifier: AGPL-3.0-or-later
//! Typed local HTTP adapters. All work stays in the native domain services.
use super::{api_success, resource_etag, valid_path_id, ApiResult};
use crate::{cookies::manage::Request as CookieRequest, ipc::Agent};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};

pub(super) const SCOPES: &[&str] = &[
    "cookies:read",
    "cookies:export",
    "cookies:write",
    "sites:read",
    "sites:clear",
    "profile-groups:read",
    "profile-groups:write",
    "profiles:focus",
    "profiles:reset",
];

/// Constructed only after HTTP authentication, never deserialized from IPC/JSON.
#[derive(Clone)]
pub(crate) struct ApiAccess {
    token_hash: String,
    required: Vec<String>,
}
impl ApiAccess {
    pub(super) fn new(token_hash: &str, required: Vec<&str>) -> Self {
        Self {
            token_hash: token_hash.into(),
            required: required.into_iter().map(str::to_owned).collect(),
        }
    }
    pub(crate) async fn check(&self, agent: &Agent) -> Result<()> {
        agent
            .require_api_access(&self.token_hash, &self.required)
            .await
    }
    pub(crate) fn owner(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"fury-workspace-api-actor-v1\0");
        hash.update(self.token_hash.as_bytes());
        hash.finalize().into()
    }
}

#[derive(Debug, Clone)]
pub(super) enum Resource {
    Groups { edit: bool },
    Cookies { id: String, list: bool },
    CookieOperation { id: String, cancel: bool },
    Sites(String),
    Cleanup(String),
    Focus(String),
    IdentityReset(String),
}
pub(super) fn resolve(method: &str, path: &str) -> Option<Resource> {
    if path == "/v1/profile-groups" {
        return match method {
            "GET" => Some(Resource::Groups { edit: false }),
            "POST" => Some(Resource::Groups { edit: true }),
            _ => None,
        };
    }
    let parts: Vec<_> = path.strip_prefix("/v1/profiles/")?.split('/').collect();
    match parts.as_slice() {
        [id, "cookies"] if valid_path_id(id) && matches!(method, "GET" | "POST") => {
            Some(Resource::Cookies {
                id: (*id).into(),
                list: method == "GET",
            })
        }
        [id, "cookies", "operation"] if valid_path_id(id) && matches!(method, "GET" | "POST") => {
            Some(Resource::CookieOperation {
                id: (*id).into(),
                cancel: method == "POST",
            })
        }
        [id, "sites"] if valid_path_id(id) && method == "POST" => {
            Some(Resource::Sites((*id).into()))
        }
        [id, "site-cleanups"] if valid_path_id(id) && method == "POST" => {
            Some(Resource::Cleanup((*id).into()))
        }
        [id, "focus"] if valid_path_id(id) && method == "POST" => {
            Some(Resource::Focus((*id).into()))
        }
        [id, "identity"] if valid_path_id(id) && method == "POST" => Some(Resource::IdentityReset((*id).into())),
        _ => None,
    }
}

pub(super) enum Command {
    IdentityReset { id: String, request: fury_shared::profile_identity::ResetRequest },
    Groups {
        project: Option<String>,
        edit: Option<fury_shared::profile_groups::Edit>,
    },
    Cookies {
        id: String,
        request: CookieRequest,
        request_id: String,
        start: bool,
    },
    CookieOperation {
        id: String,
        request_id: String,
        cancel: bool,
    },
    Sites {
        id: String,
        request: crate::activity::Request,
    },
    Focus {
        id: String,
        run: Option<String>,
    },
}

fn query(raw: &str, allowed: &[&str]) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (key, value) in form_urlencoded::parse(raw.as_bytes()) {
        ensure!(
            allowed.contains(&key.as_ref())
                && out.insert(key.into_owned(), value.into_owned()).is_none(),
            "api.queryInvalid"
        );
    }
    Ok(out)
}
fn uuid(value: &str) -> Result<()> {
    uuid::Uuid::parse_str(value).map_err(|_| anyhow::anyhow!("api.requestIdInvalid"))?;
    Ok(())
}
fn deserialize<T: serde::de::DeserializeOwned>(body: Value) -> Result<T> {
    serde_json::from_value(body).map_err(|_| anyhow::anyhow!("api.workspaceInputInvalid"))
}
impl Command {
    pub(super) fn parse(resource: &Resource, body: Value, raw_query: &str) -> Result<Self> {
        match resource {
            Resource::IdentityReset(id) => {
                ensure!(raw_query.is_empty(), "api.queryNotSupported");
                Ok(Self::IdentityReset { id: id.clone(), request: deserialize(body)? })
            }
            Resource::Groups { edit } => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Input {
                    project_id: Option<String>,
                    edit: fury_shared::profile_groups::Edit,
                }
                let (project, edit) = if *edit {
                    ensure!(raw_query.is_empty(), "api.queryNotSupported");
                    let input: Input = deserialize(body)?;
                    (input.project_id, Some(input.edit))
                } else {
                    (
                        query(raw_query, &["project_id"])?.remove("project_id"),
                        None,
                    )
                };
                ensure!(
                    project.as_deref().is_none_or(valid_path_id),
                    "api.queryInvalid"
                );
                Ok(Self::Groups { project, edit })
            }
            Resource::Cookies { id, list: true } => {
                let fields = query(
                    raw_query,
                    &["query", "domain", "session", "cursor", "limit", "reveal"],
                )?;
                let mut input = json!({"action":"list"});
                for (key, value) in fields {
                    input[&key] = match key.as_str() {
                        "limit" => json!(value
                            .parse::<usize>()
                            .map_err(|_| anyhow::anyhow!("api.queryInvalid"))?),
                        "session" | "reveal" => match value.as_str() {
                            "true" => json!(true),
                            "false" => json!(false),
                            _ => anyhow::bail!("api.queryInvalid"),
                        },
                        _ => json!(value),
                    };
                }
                Ok(Self::Cookies {
                    id: id.clone(),
                    request: deserialize(input)?,
                    request_id: uuid::Uuid::now_v7().to_string(),
                    start: false,
                })
            }
            Resource::Cookies { id, list: false } | Resource::Cleanup(id) => {
                ensure!(raw_query.is_empty(), "api.queryNotSupported");
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Input {
                    operation: CookieRequest,
                    request_id: Option<String>,
                    #[serde(default)]
                    start_if_closed: bool,
                }
                let input: Input = deserialize(body)?;
                let cleaning = matches!(
                    input.operation,
                    CookieRequest::SiteCapabilities{} | CookieRequest::SitePlan { .. } | CookieRequest::SiteApply { .. }
                );
                ensure!(
                    cleaning == matches!(resource, Resource::Cleanup(_)),
                    "api.workspaceActionInvalid"
                );
                ensure!(
                    !matches!(
                        input.operation,
                        CookieRequest::Create { reveal: true, .. }
                            | CookieRequest::Update { reveal: true, .. }
                    ),
                    "api.cookieRevealSeparate"
                );
                let request_id = input
                    .request_id
                    .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
                uuid(&request_id)?;
                let start=input.start_if_closed&&!matches!(&input.operation,CookieRequest::SiteCapabilities{});
                Ok(Self::Cookies {
                    id: id.clone(),
                    request: input.operation,
                    request_id,
                    start,
                })
            }
            Resource::CookieOperation { id, cancel } => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Input {
                    request_id: String,
                }
                let request_id = if *cancel {
                    ensure!(raw_query.is_empty(), "api.queryNotSupported");
                    deserialize::<Input>(body)?.request_id
                } else {
                    query(raw_query, &["request_id"])?
                        .remove("request_id")
                        .ok_or_else(|| anyhow::anyhow!("api.requestIdInvalid"))?
                };
                uuid(&request_id)?;
                Ok(Self::CookieOperation {
                    id: id.clone(),
                    request_id,
                    cancel: *cancel,
                })
            }
            Resource::Sites(id) => {
                ensure!(raw_query.is_empty(), "api.queryNotSupported");
                Ok(Self::Sites {
                    id: id.clone(),
                    request: deserialize(body)?,
                })
            }
            Resource::Focus(id) => {
                ensure!(raw_query.is_empty(), "api.queryNotSupported");
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Input {
                    expected_run_id: Option<String>,
                }
                Ok(Self::Focus {
                    id: id.clone(),
                    run: deserialize::<Input>(body)?.expected_run_id,
                })
            }
        }
    }
    pub(super) fn scope_options(&self) -> Vec<&'static str> {
        use fury_shared::api::ProfileDataAction;
        vec![match self {
            Self::Groups { edit: None, .. } => "profile-groups:read",
            Self::Groups { .. } => "profile-groups:write",
            Self::Cookies { request, .. } => match request.authority() {
                ProfileDataAction::CookiesMetadata => "cookies:read",
                ProfileDataAction::CookiesExport => "cookies:export",
                ProfileDataAction::SiteData => "sites:clear",
                _ => "cookies:write",
            },
            Self::CookieOperation { .. } => {
                return vec![
                    "cookies:read",
                    "cookies:write",
                    "cookies:export",
                    "sites:clear",
                ]
            }
            Self::Sites { .. } => "sites:read",
            Self::Focus { .. } => "profiles:focus",
            Self::IdentityReset { .. } => "profiles:reset",
        }]
    }
    pub(super) fn extra_scope(&self) -> Option<&'static str> {
        if matches!(self, Self::Cookies { start: true, .. }) {
            return Some("profiles:start");
        }
        use fury_shared::profile_groups::{Change, Edit};
        matches!(
            self,
            Self::Groups {
                edit: Some(Edit {
                    change: Change::Assign { .. } | Change::ReorderProfiles { .. },
                    ..
                }),
                ..
            }
        )
        .then_some("profiles:write")
    }
    pub(super) fn mutates(&self) -> bool {
        match self {
            Self::IdentityReset {request, ..} => !matches!(request, fury_shared::profile_identity::ResetRequest::Status),
            Self::Groups { edit: Some(_), .. } | Self::Focus { .. } => true,
            Self::Cookies { request, .. } => !request.read_only(),
            _ => false,
        }
    }
    pub(super) async fn execute(self, agent: &Arc<Agent>, access: ApiAccess) -> Result<ApiResult> {
        access.check(agent).await?;
        let result = match self {
            Self::IdentityReset { id, request } => api_success(agent.api_identity_reset(&id, request, access.clone()).await?),
            Self::Groups { project, edit } => {
                if let Some(edit) = edit {
                    let snapshot = agent
                        .dispatch_public(
                            "profileGroups.edit",
                            json!({"project_id":project,"edit":edit}),
                        )
                        .await?;
                    // A write grant does not disclose unrelated group membership.
                    use fury_shared::profile_groups::Change;
                    let groups: Vec<_> = snapshot["groups"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|g| match &edit.change {
                            Change::Create { name, .. } => fury_shared::profile_groups::name(name)
                                .is_ok_and(|(name, _)| g["name"] == name),
                            Change::Rename { id, .. } | Change::ReorderGroup { id, .. } | Change::MoveGroup { id, .. } => {
                                g["id"] == *id
                            }
                            _ => false,
                        })
                        .cloned()
                        .collect();
                    let members: Vec<_> = snapshot["members"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|m| match &edit.change {
                            Change::Assign { profile_ids, .. }
                            | Change::ReorderProfiles { profile_ids, .. } => m["profile_id"]
                                .as_str()
                                .is_some_and(|id| profile_ids.iter().any(|p| p == id)),
                            _ => false,
                        })
                        .cloned()
                        .collect();
                    api_success(
                        json!({"revision":snapshot["revision"],"groups":groups,"members":members}),
                    )
                } else {
                    let snapshot = agent
                        .dispatch_public("profileGroups.list", json!({"project_id":project}))
                        .await?;
                    ApiResult {
                        status: 200,
                        etag: Some(resource_etag(&snapshot)),
                        body: json!({"ok":true,"data":snapshot}),
                    }
                }
            }
            Self::Cookies {
                id,
                request,
                request_id,
                start,
            } => {
                let value = agent
                    .api_cookie_command(id, request, request_id.clone(), start, access.clone())
                    .await?;
                let mut result = api_success(value);
                result.body["operation_request_id"] = json!(request_id);
                result
            }
            Self::CookieOperation {
                id,
                request_id,
                cancel,
            } => api_success(
                agent
                    .api_cookie_progress(&id, &request_id, cancel, &access)
                    .await?,
            ),
            Self::Sites { id, request } => {
                api_success(agent.api_site_activity(id, request, access.clone()).await?)
            }
            Self::Focus { id, run } => {
                agent.api_require_local_profile(&id).await?;
                api_success(
                    agent
                        .dispatch_public(
                            "profile.focus",
                            json!({"id":id,"expected_run_id":run,"native":false}),
                        )
                        .await?,
                )
            }
        };
        access.check(agent).await?;
        Ok(result)
    }
}
