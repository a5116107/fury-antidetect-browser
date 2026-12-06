// SPDX-License-Identifier: AGPL-3.0-or-later
//! Activity uses the existing environment operation lease, never a launcher.
use super::{cookies::actor_key, Agent, Coded};
use crate::activity::{Kind, Request, Snapshot};
use serde_json::{json, Value};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    id: String,
    server: Option<crate::sync::Server>,
    request: Request,
}

impl Agent {
    pub(super) async fn site_activity(&self, params: Value) -> anyhow::Result<Value> {
        let input: Input = serde_json::from_value(params).map_err(|_| error("activity.invalid"))?;
        self.site_activity_as(input, None).await
    }
    pub(crate) async fn api_site_activity(
        &self,
        id: String,
        request: Request,
        access: crate::http::ApiAccess,
    ) -> anyhow::Result<Value> {
        access.check(self).await?;
        self.api_require_local_profile(&id).await?;
        self.site_activity_as(
            Input {
                id,
                request,
                server: None,
            },
            Some(access),
        )
        .await
    }
    async fn activity_authority(
        &self,
        id: &str,
        server: Option<&crate::sync::Server>,
        api: Option<&crate::http::ApiAccess>,
    ) -> anyhow::Result<()> {
        if let Some(access) = api {
            access.check(self).await?;
            self.api_require_local_profile(id).await?;
        }
        self.profile_data_authority(
            id,
            fury_shared::api::ProfileDataAction::SiteActivity,
            server,
        )
        .await
    }
    async fn site_activity_as(
        &self,
        input: Input,
        api: Option<crate::http::ApiAccess>,
    ) -> anyhow::Result<Value> {
        uuid::Uuid::parse_str(&input.id).map_err(|_| error("activity.invalid"))?;
        let actor = api.as_ref().map_or_else(
            || actor_key(input.server.as_ref()),
            crate::http::ApiAccess::owner,
        );
        if let Request::Cancel { request_id } = &input.request {
            let registry = self
                .profile_operations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let matching = registry.get(&input.id).is_some_and(|control| {
                let activity = control.activity.lock().unwrap_or_else(|e| e.into_inner());
                if activity
                    .as_ref()
                    .is_some_and(|(id, owner)| id == request_id && *owner == actor)
                {
                    control
                        .cancel
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    true
                } else {
                    false
                }
            });
            return Ok(json!({"active":matching,"cancel_requested":matching}));
        }
        if let Request::Close { snapshot } = &input.request {
            self.activity
                .close(snapshot, &input.id, actor)
                .await
                .map_err(map_error)?;
            return Ok(json!({"closed":true}));
        }
        let operation = self.profile_operation(&input.id).await?;
        let (run, endpoint, running) = {
            let mut all = self.running.lock().await;
            match all.get_mut(&input.id) {
                Some(entry) => {
                    if entry.server.is_some() != input.server.is_some() {
                        return Err(error("activity.accessChanged"));
                    }
                    let alive = entry.child.try_wait()?.is_none();
                    if input.server.is_some() && !alive {
                        return Err(error("activity.startTeam"));
                    }
                    (Some(entry.run_id.clone()), entry.ws_endpoint.clone(), alive)
                }
                None if input.server.is_some() => return Err(error("activity.startTeam")),
                None => (None, None, false),
            }
        };
        let gecko = if input.server.is_none() {
            let profile = self
                .store
                .profile(&input.id)
                .await?
                .ok_or_else(|| error("activity.missing"))?;
            crate::gecko::is_pin(profile.overrides.core_version.as_deref())
        } else {
            match tokio::fs::read_to_string(
                crate::paths::profile_dir(&input.id).join(".fury-engine"),
            )
            .await
            .as_deref()
            {
                Ok("gecko") => true,
                Ok("chromium") => false,
                _ => return Err(error("activity.historyUnavailable")),
            }
        };
        self.activity_authority(&input.id, input.server.as_ref(), api.as_ref())
            .await?;
        let result = match input.request {
            Request::Read { request_id, days } => {
                uuid::Uuid::parse_str(&request_id).map_err(|_| error("activity.invalid"))?;
                *operation
                    .control
                    .activity
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some((request_id, actor));
                let _scan = self.activity.scan_slot().map_err(map_error)?;
                let read = async {
                    let mut snapshot = Snapshot::read(
                        &crate::paths::profile_dir(&input.id),
                        gecko,
                        days,
                        &operation.control.cancel,
                    )
                    .await?;
                    snapshot.observe_tabs(endpoint.as_deref(), running).await;
                    crate::activity::cancelled(&operation.control.cancel)?;
                    Ok::<_, anyhow::Error>(snapshot)
                };
                let snapshot = tokio::time::timeout(std::time::Duration::from_secs(30), read)
                    .await
                    .map_err(|_| error("activity.historyBusy"))?
                    .map_err(map_error)?;
                self.activity_authority(&input.id, input.server.as_ref(), api.as_ref())
                    .await?;
                let id = self
                    .activity
                    .insert(&input.id, actor, run.clone(), snapshot)
                    .await
                    .map_err(map_error)?;
                self.activity
                    .page(
                        &id,
                        &input.id,
                        actor,
                        run.as_deref(),
                        Kind::Sites,
                        0,
                        100,
                        false,
                        None,
                    )
                    .await
            }
            Request::Page {
                snapshot,
                kind,
                offset,
                limit,
                full_url,
                site,
            } => {
                self.activity
                    .page(
                        &snapshot,
                        &input.id,
                        actor,
                        run.as_deref(),
                        kind,
                        offset,
                        limit,
                        full_url,
                        site.as_deref(),
                    )
                    .await
            }
            _ => unreachable!(),
        }
        .map_err(map_error)?;
        // Revoke/sign-out/lease loss during a read never releases old data.
        self.activity_authority(&input.id, input.server.as_ref(), api.as_ref())
            .await?;
        crate::activity::cancelled(&operation.control.cancel).map_err(map_error)?;
        Ok(result)
    }
}
fn error(code: &'static str) -> anyhow::Error {
    Coded {
        code,
        message: code.into(),
    }
    .into()
}
fn map_error(failure: anyhow::Error) -> anyhow::Error {
    let code = match failure.to_string().as_str() {
        "activity.invalid" => "activity.invalid",
        "activity.cancelled" => "activity.cancelled",
        "activity.historyBusy" => "activity.historyBusy",
        "activity.historyLimit" => "activity.historyLimit",
        "activity.snapshotLimit" => "activity.snapshotLimit",
        "activity.snapshotExpired" => "activity.snapshotExpired",
        "activity.schemaUnsupported" => "activity.schemaUnsupported",
        _ => "activity.historyUnavailable",
    };
    error(code)
}
