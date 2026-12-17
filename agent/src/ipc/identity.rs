// SPDX-License-Identifier: AGPL-3.0-or-later
//! Native and HTTP identity operations share one lock, owner and reset barrier.
use super::{profile_busy, Agent, Coded};
use crate::http::ApiAccess;
use fury_shared::profile_identity::{Mode, Prepare, ResetConfirm, ResetRequest};
use serde_json::Value;
use sha2::Digest;

pub(super) fn problem(error: anyhow::Error) -> anyhow::Error {
    let code = match error.to_string().as_str() {
        "identity.engineUnsupported" => "identity.engineUnsupported",
        "identity.localOnly" => "identity.localOnly",
        "identity.running" => "identity.running",
        "identity.changed" => "identity.changed",
        "identity.dataChanged" => "identity.dataChanged",
        "identity.dataUnsafe" => "identity.dataUnsafe",
        "identity.dataTooLarge" => "identity.dataTooLarge",
        "identity.ownerChanged" => "identity.ownerChanged",
        "identity.expired" => "identity.expired",
        "identity.missing" => "identity.missing",
        "identity.confirmRequired" => "identity.confirmRequired",
        "identity.resetConfirmationRequired" => "identity.resetConfirmationRequired",
        "identity.resetIncomplete" => "identity.resetIncomplete",
        "identity.personaMissing" => "identity.personaMissing",
        "identity.invalid" => "identity.invalid",
        _ if error.is::<serde_json::Error>() => "identity.invalid",
        _ => "identity.unconfirmed",
    };
    Coded {
        code,
        message: code.into(),
    }
    .into()
}

impl Agent {
    pub(crate) async fn api_identity_reset(
        &self,
        id: &str,
        request: ResetRequest,
        access: ApiAccess,
    ) -> anyhow::Result<Value> {
        self.api_require_local_profile(id).await?;
        let (action, body) = match request {
            ResetRequest::Preview { request_id } => (
                "prepare",
                serde_json::to_value(Prepare {
                    request_id,
                    mode: Mode::Reset,
                    copy: None,
                })?,
            ),
            ResetRequest::Confirm { confirmation } => {
                ("reset", serde_json::to_value(confirmation)?)
            }
            ResetRequest::Status => ("status", Value::Null),
        };
        self.identity_command(id, action, body, Some(&access)).await
    }

    pub(super) async fn identity_command(
        &self,
        id: &str,
        action: &str,
        body: Value,
        access: Option<&ApiAccess>,
    ) -> anyhow::Result<Value> {
        let _operation = if action == "status" {
            None
        } else if action == "reset" {
            Some(self.lock_profile_operation(id).await?)
        } else {
            Some(self.profile_operation(id).await?)
        };
        let _route = self.route_lock.try_read().map_err(|_| profile_busy())?;
        if let Some(access) = access {
            access.check(self).await?;
        }
        let actor = access
            .map(|access| format!("{:x}", sha2::Sha256::digest(access.owner())))
            .unwrap_or_else(|| "native".into());
        let running = self.running.lock().await.contains_key(id);
        if action == "prepare" && running {
            return Err(problem(anyhow::anyhow!("identity.running")));
        }
        let result: anyhow::Result<Value> = async {
            match action {
                "status" => {
                    let mut status = self.store.identity_status(id).await?;
                    if access.is_some() {
                        if let Some(records) = status["records"].as_array_mut() {
                            records.retain(|record| {
                                record["plan"]["mode"] == "reset"
                                    && record["reset"]["owner"] == actor
                            });
                        }
                    }
                    Ok(status)
                }
                "prepare" => Ok(serde_json::to_value(
                    self.store
                        .prepare_identity(id, serde_json::from_value(body)?, &actor)
                        .await?,
                )?),
                "commit" | "restore" => Ok(serde_json::to_value(
                    self.store
                        .change_identity(
                            id,
                            serde_json::from_value(body)?,
                            action == "restore",
                            running,
                        )
                        .await?,
                )?),
                "reset" => {
                    let confirmation: ResetConfirm = serde_json::from_value(body)?;
                    let record = self
                        .store
                        .begin_identity_reset(id, &confirmation, &actor, running)
                        .await?;
                    if let Some(result) = record.result {
                        return Ok(serde_json::to_value(result)?);
                    }
                    for path in crate::store::Store::identity_reset_paths(id)? {
                        if let Some(access) = access {
                            access.check(self).await?;
                        }
                        // Keep deletion inside the operation lifetime: dropping
                        // a caller must never detach a filesystem writer after
                        // the profile lock has been released.
                        crate::store::Store::erase_identity_root(&path)
                            .map_err(|_| anyhow::anyhow!("identity.resetIncomplete"))?;
                    }
                    if let Some(access) = access {
                        access.check(self).await?;
                    }
                    Ok(serde_json::to_value(
                        self.store
                            .finish_identity_reset(id, &confirmation.operation_id, &actor)
                            .await
                            .map_err(|_| anyhow::anyhow!("identity.resetIncomplete"))?,
                    )?)
                }
                _ => anyhow::bail!("identity.invalid"),
            }
        }
        .await;
        // Preserve a current API revocation/expiry denial instead of relabeling it.
        if result
            .as_ref()
            .err()
            .is_some_and(|error| error.downcast_ref::<Coded>().is_some())
        {
            return result;
        }
        result.map_err(problem)
    }
}
