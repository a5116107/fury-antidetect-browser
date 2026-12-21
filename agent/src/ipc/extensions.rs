// SPDX-License-Identifier: AGPL-3.0-or-later
//! Gecko uses its native permanent installer, never Chromium's key/unpack path.
use super::{core_error, paths, str_param, AbortOnDrop, Agent, Coded, LaunchRequest, Profile};
use crate::ext::gecko::{self, Package};
use anyhow::{ensure, Context, Result};
use base64::Engine;
use fury_shared::api::{ExtensionContext, ProfileDataAccessResponse, ProfileDataAction};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn coded(code: &'static str) -> anyhow::Error {
    Coded {
        code,
        message: code.into(),
    }
    .into()
}

fn package(params: &Value) -> Result<Package> {
    ensure!(
        params.get("files").is_none_or(Value::is_null) && params.get("path").is_none(),
        "ext.xpiInvalid"
    );
    let text = params
        .get("package_b64")
        .and_then(Value::as_str)
        .context("ext.xpiInvalid")?;
    ensure!(
        text.len() <= crate::ext::MAX_PACKAGE_BYTES.div_ceil(3) * 4,
        "ext.xpiInvalid"
    );
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text)
        .context("ext.xpiInvalid")?;
    Package::parse(bytes)
}

/// Checked after native shutdown, before a team bundle can be published.
pub(super) enum ExtensionChange<'a> {
    Install(&'a Package),
    Remove(&'a str),
    Aborted,
}

impl ExtensionChange<'_> {
    pub(super) fn verify(&self, root: &std::path::Path) -> Result<Value> {
        match self {
            Self::Install(package) => Ok(serde_json::to_value(gecko::verify_installed(
                root, package,
            )?)?),
            Self::Remove(id) => {
                ensure!(
                    !gecko::installed(root)?.iter().any(|entry| entry.id == *id)
                        && !root.join("extensions").join(format!("{id}.xpi")).exists(),
                    "ext.xpiVerifyFailed"
                );
                Ok(json!({"removed":true}))
            }
            Self::Aborted => Err(coded("ext.xpiOutcomeUnknown")),
        }
    }
}

async fn authority(
    request: &LaunchRequest,
    id: &str,
    action: ProfileDataAction,
) -> Result<Option<ExtensionContext>> {
    let team = request.inline.is_some()
        || request.server.is_some()
        || request.team.is_some()
        || request.lock_token.is_some();
    if !team {
        return Ok(None);
    }
    let (Some(server), Some(keys), Some(token), Some(profile)) = (
        &request.server,
        &request.team,
        &request.lock_token,
        &request.inline,
    ) else {
        return Err(coded("ck.accessChanged"));
    };
    ensure!(
        profile.id == id && !token.is_empty(),
        coded("ck.accessChanged")
    );
    let grant = server
        .require_data_access(id, token, action)
        .await
        .map_err(access_error)?;
    Ok(Some(extension_context(grant, keys.key_generation)?))
}

fn extension_context(
    grant: ProfileDataAccessResponse,
    generation: Option<i32>,
) -> Result<ExtensionContext> {
    let context = grant
        .extension_context
        .context(coded("ck.accessUnavailable"))?;
    ensure!(
        generation == Some(context.key_generation),
        coded("ck.accessChanged")
    );
    crate::gecko::validate_restrictions(
        grant
            .launch_restrictions
            .context(coded("ck.accessUnavailable"))?,
    )?;
    Ok(context)
}

pub(super) fn access_error(error: crate::sync::DataAccessError) -> anyhow::Error {
    coded(match error {
        crate::sync::DataAccessError::Changed => "ck.accessChanged",
        crate::sync::DataAccessError::Unavailable => "ck.accessUnavailable",
    })
}

fn revision(
    profile: &Profile,
    request: &LaunchRequest,
    context: Option<ExtensionContext>,
    id: &str,
) -> Result<String> {
    let revision = gecko::revision(&paths::profile_dir(&profile.id), profile, id)?;
    if context.is_none() {
        return Ok(revision);
    }
    // Only the digest leaves the Agent; actor credentials remain in the shell/IPC.
    let bytes = serde_json::to_vec(&(
        revision,
        context,
        request
            .server
            .as_ref()
            .map(|server| (&server.url, &server.token)),
    ))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

impl Agent {
    async fn gecko_extension_profile(&self, id: &str, request: &LaunchRequest) -> Result<Profile> {
        ensure!(uuid::Uuid::parse_str(id).is_ok(), "ext.xpiInvalid");
        let local = self.store.profile(id).await?;
        let profile = if let Some(inline) = &request.inline {
            ensure!(local.is_none(), coded("ck.accessChanged"));
            inline.clone()
        } else {
            local.context("core.extensionsUnsupported")?
        };
        ensure!(
            crate::gecko::is_pin(profile.overrides.core_version.as_deref()),
            "core.extensionsUnsupported"
        );
        crate::gecko::check_profile(&paths::profile_dir(id), true)?;
        gecko::check_layout(&paths::profile_dir(id))?;
        ensure!(
            crate::ext::installed(&paths::extensions_dir(id)).is_empty(),
            "core.extensionsUnsupported"
        );
        Ok(profile)
    }

    pub(super) async fn installed_extensions(
        &self,
        id: &str,
    ) -> Result<Vec<crate::ext::Installed>> {
        ensure!(uuid::Uuid::parse_str(id).is_ok(), "invalid profile id");
        let native = self.extension_is_gecko(id).await?;
        if native {
            ensure!(self.store.profile(id).await?.is_some(), coded("ck.accessChanged"));
        }
        let mut list = crate::ext::installed(&paths::extensions_dir(id));
        if native {
            list.extend(gecko::installed(&paths::profile_dir(id))?);
        }
        Ok(list)
    }

    pub(super) async fn gecko_extension_request(
        &self,
        method: &'static str,
        params: Value,
    ) -> Result<Value> {
        // Disconnects never abandon a lease, heartbeat or privately opened browser.
        let agent = self
            .me
            .get()
            .and_then(std::sync::Weak::upgrade)
            .context("core.browserClosed")?;
        tokio::spawn(async move {
            let result = agent.change_gecko_extension(method, &params).await;
            if let (Some(value), Some(id), Some(token)) = (
                params.get("server"),
                params["profile_id"].as_str(),
                params["lock_token"].as_str(),
            ) {
                let release = !agent.running.lock().await.contains_key(id);
                if let (true, Ok(server)) = (
                    release,
                    serde_json::from_value::<crate::sync::Server>(value.clone()),
                ) {
                    // stop also releases this exact lease; repeat release is harmless.
                    if let Err(error) = server.release_lock(id, token).await {
                        tracing::warn!(profile=id, error=%error, "extension lease release failed");
                    }
                }
            }
            result.map_err(extension_error)
        })
        .await
        .map_err(|_| coded("ext.xpiOutcomeUnknown"))?
    }

    async fn change_gecko_extension(
        self: &Arc<Self>,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        let id = str_param(params, "profile_id")?;
        let operation = self.profile_operation(&id).await?;
        if method == "extensions.list" && params.get("server").is_some_and(|v| !v.is_null()) {
            let active = self.running.lock().await.get(&id).map(|run| {
                (
                    run.run_id.clone(),
                    run.gecko,
                    run.server.as_ref().map(|(server, _)| server.url.clone()),
                    run.lock_token.clone(),
                    run.key_generation,
                )
            });
            if let Some((run_id, gecko, server_url, token, generation)) = active {
                let actor: crate::sync::Server = serde_json::from_value(params["server"].clone())?;
                ensure!(
                    gecko && server_url.as_deref() == Some(actor.url.as_str()),
                    coded("ck.accessChanged")
                );
                let token = token.context(coded("ck.accessChanged"))?;
                let grant = actor
                    .require_data_access(&id, &token, ProfileDataAction::ExtensionsRead)
                    .await
                    .map_err(access_error)?;
                extension_context(grant, generation)?;
                let inventory = gecko::installed(&paths::profile_dir(&id))?;
                ensure!(
                    self.running
                        .lock()
                        .await
                        .get(&id)
                        .is_some_and(|run| run.run_id == run_id),
                    coded("ck.accessChanged")
                );
                let grant = actor
                    .require_data_access(&id, &token, ProfileDataAction::ExtensionsRead)
                    .await
                    .map_err(access_error)?;
                extension_context(grant, generation)?;
                return Ok(serde_json::to_value(inventory)?);
            }
        }
        ensure!(
            !self.running.lock().await.contains_key(&id),
            coded("ext.restartHint")
        );
        let mut request = LaunchRequest::from_params(params)?;
        let action = if matches!(method, "extensions.install" | "extensions.remove") {
            ProfileDataAction::ExtensionsManage
        } else {
            ProfileDataAction::ExtensionsRead
        };
        let context = authority(&request, &id, action).await?;
        let profile = self.gecko_extension_profile(&id, &request).await?;
        let mut heartbeat = AbortOnDrop(None);
        let root = paths::profile_dir(&id);
        if let (Some(server), Some(token), Some(keys)) =
            (&request.server, &request.lock_token, &request.team)
        {
            // Review must not overwrite or publish an unsent recovery session.
            ensure!(crate::unsynced::base(&id)?.is_none(), "ext.xpiRecovery");
            heartbeat.0 = Some(crate::sync::keep_alive(
                server.clone(),
                id.clone(),
                token.clone(),
            ));
            let sealer = crate::bundle::Sealer::Shared {
                key: keys.profile_key,
                vault: Some(self.store.vault()),
            };
            let pulled = self
                .pull_profile_bundle(&profile, server, &sealer, token, true)
                .await?;
            ensure!(
                context.is_some_and(|ctx| ctx.bundle_version == pulled),
                "ext.xpiChanged"
            );
            // Also reject a foreign engine/layout arriving in an encrypted bundle.
            self.gecko_extension_profile(&id, &request).await?;
            ensure!(
                authority(&request, &id, action).await? == context,
                "ext.xpiChanged"
            );
        }
        if method == "extensions.list" {
            return Ok(serde_json::to_value(gecko::installed(&root)?)?);
        }
        if method == "extensions.preview" {
            let _route = self.route_lock.read().await;
            ensure!(
                params.get("files").is_none_or(Value::is_null) && params.get("path").is_none(),
                "ext.xpiInvalid"
            );
            let store = params.get("store_id").filter(|value| !value.is_null());
            ensure!(
                store.is_some()
                    != params
                        .get("package_b64")
                        .is_some_and(|value| !value.is_null()),
                "ext.xpiInvalid"
            );
            let (package, source) = if let Some(store) = store {
                let input = store.as_str().context("ext.xpiStoreInvalid")?;
                crate::webstore::amo_id(input)?;
                let front = self.store.front_proxy().await?.resolved()?;
                ensure!(
                    profile.proxy_pool_id.is_none()
                        && (profile.proxy_id.is_none() || profile.proxy.is_some())
                        && (profile.proxy.is_some() || profile.allow_no_proxy || front.enabled),
                    "ext.xpiStoreRoute"
                );
                let proxy = profile.proxy.as_ref().map(|proxy| proxy.url());
                let (package, source) =
                    crate::webstore::fetch_amo(input, proxy.as_deref(), front.upstream()?).await?;
                (package, Some(source))
            } else {
                (package(params)?, None)
            };
            ensure!(
                authority(&request, &id, action).await? == context,
                "ext.xpiChanged"
            );
            let revision = revision(&profile, &request, context, &package.id)?;
            let bytes = source
                .as_ref()
                .map(|_| base64::engine::general_purpose::STANDARD.encode(&package.bytes));
            return Ok(
                json!({"package":package,"expected_revision":revision,"source":source,"package_b64":bytes}),
            );
        }
        let remove = method == "extensions.remove";
        let candidate = if remove { None } else { Some(package(params)?) };
        let extension = if let Some(package) = &candidate {
            ensure!(
                params["ack"] == true && params["sha256"] == package.sha256,
                "ext.xpiConfirmRequired"
            );
            ensure!(
                params["expected_revision"] == revision(&profile, &request, context, &package.id)?,
                "ext.xpiChanged"
            );
            package.id.clone()
        } else {
            let extension = str_param(params, "id")?;
            ensure!(
                gecko::valid_id(&extension)
                    && gecko::installed(&root)?
                        .iter()
                        .any(|entry| entry.id == extension),
                "ext.xpiMissing"
            );
            extension
        };
        let staging = crate::tmp::TempDir::create(
            paths::data_dir().join(format!(".fury-xpi-{}", uuid::Uuid::now_v7())),
        )?;
        let archive = staging.join("package.xpi");
        if let Some(package) = &candidate {
            std::fs::write(&archive, &package.bytes)?;
        }
        ensure!(
            authority(&request, &id, action).await? == context,
            "ext.xpiChanged"
        );
        request.cdp = true;
        let launched = self
            .launch_with_operation(&id, request, false, &operation)
            .await?;
        let result = async {
            let ws = launched["ws_endpoint"].as_str().filter(|ws|crate::bidi::is_endpoint(ws)).context("core.protocolUnsupported")?;
            // Recheck current management authority after the normal pull/spawn.
            if context.is_some() {
                let request = LaunchRequest::from_params(params)?;
                ensure!(authority(&request,&id,action).await? == context,"ext.xpiChanged");
            }
            let mut client = crate::bidi::Client::connect(ws).await?;
            let result = if remove {
                client.call("webExtension.uninstall",json!({"extension":extension})).await
            } else {
                client.call("webExtension.install",json!({"extensionData":{"type":"archivePath","path":archive},"moz:permanent":true})).await
            };
            client.detach().await;
            let output = result.map_err(|error|if error.to_string()=="core.browserOperationFailed"{coded("ext.xpiRejected")}else{error})?;
            ensure!(remove || output["extension"]==extension,"ext.xpiOutcomeUnknown");
            Ok::<_,anyhow::Error>(())
        }.await;
        let change = if result.is_err() {
            ExtensionChange::Aborted
        } else if let Some(package) = &candidate {
            ExtensionChange::Install(package)
        } else {
            ExtensionChange::Remove(&extension)
        };
        let closed = self
            .stop_with_operation(&id, &operation, Some(&change))
            .await;
        if let Err(error) = result {
            ensure!(
                !self.running.lock().await.contains_key(&id),
                coded("ext.xpiOutcomeUnknown")
            );
            return Err(error);
        }
        let closed = closed.map_err(|_| coded("ext.xpiOutcomeUnknown"))?;
        ensure!(
            closed["stopped"] == true && closed["forced"] == false,
            "ext.xpiOutcomeUnknown"
        );
        Ok(closed["extension"].clone())
    }
}

fn extension_error(error: anyhow::Error) -> anyhow::Error {
    let code = error
        .chain()
        .find_map(|cause| match cause.to_string().as_str() {
            "ext.xpiInvalid" => Some("ext.xpiInvalid"),
            "ext.xpiUnsigned" => Some("ext.xpiUnsigned"),
            "ext.xpiConfirmRequired" => Some("ext.xpiConfirmRequired"),
            "ext.xpiChanged" => Some("ext.xpiChanged"),
            "ext.xpiRejected" => Some("ext.xpiRejected"),
            "ext.xpiVerifyFailed" => Some("ext.xpiVerifyFailed"),
            "ext.xpiOutcomeUnknown" => Some("ext.xpiOutcomeUnknown"),
            "ext.xpiMissing" => Some("ext.xpiMissing"),
            "ext.xpiRecovery" => Some("ext.xpiRecovery"),
            "ext.xpiStoreInvalid" => Some("ext.xpiStoreInvalid"),
            "ext.xpiStoreTooBig" => Some("ext.xpiStoreTooBig"),
            "ext.xpiStoreIntegrity" => Some("ext.xpiStoreIntegrity"),
            "ext.xpiStoreRoute" => Some("ext.xpiStoreRoute"),
            _ => None,
        });
    code.map_or_else(|| core_error(error), coded)
}
