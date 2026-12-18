// SPDX-License-Identifier: AGPL-3.0-or-later
//! Gecko uses its native permanent installer, never Chromium's key/unpack path.
use super::{core_error, paths, str_param, Agent, Coded, LaunchRequest, Profile};
use crate::ext::gecko::{self, Package};
use anyhow::{ensure, Context, Result};
use base64::Engine;
use serde_json::{json, Value};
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

impl Agent {
    async fn gecko_extension_profile(&self, id: &str) -> Result<Profile> {
        ensure!(uuid::Uuid::parse_str(id).is_ok(), "ext.xpiInvalid");
        // Team bundles require their own lock/authority transaction, not a local
        // marker or an inline profile supplied by the caller.
        let profile = self
            .store
            .profile(id)
            .await?
            .context("core.extensionsUnsupported")?;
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
        let mut list = crate::ext::installed(&paths::extensions_dir(id));
        if self.extension_is_gecko(id).await? {
            list.extend(gecko::installed(&paths::profile_dir(id))?);
        }
        Ok(list)
    }

    pub(super) async fn preview_gecko_extension(&self, params: &Value) -> Result<Value> {
        let result = async {
            let id = str_param(params, "profile_id")?;
            let _operation = self.profile_operation(&id).await?;
            let _route = self.route_lock.read().await;
            let profile = self.gecko_extension_profile(&id).await?;
            ensure!(
                !self.running.lock().await.contains_key(&id),
                coded("ext.restartHint")
            );
            ensure!(params.get("files").is_none_or(Value::is_null) && params.get("path").is_none(), "ext.xpiInvalid");
            let store = params.get("store_id").filter(|value| !value.is_null());
            ensure!(store.is_some() != params.get("package_b64").is_some_and(|value| !value.is_null()), "ext.xpiInvalid");
            let (package, source) = if let Some(store) = store {
                let input = store.as_str().context("ext.xpiStoreInvalid")?;
                crate::webstore::amo_id(input)?;
                let front = self.store.front_proxy().await?.resolved()?;
                ensure!(profile.proxy_pool_id.is_none()
                    && (profile.proxy_id.is_none() || profile.proxy.is_some())
                    && (profile.proxy.is_some() || profile.allow_no_proxy || front.enabled), "ext.xpiStoreRoute");
                let proxy = profile.proxy.as_ref().map(|proxy| proxy.url());
                let (package, source) = crate::webstore::fetch_amo(input, proxy.as_deref(), front.upstream()?).await?;
                (package, Some(source))
            } else {
                (package(params)?, None)
            };
            let revision = gecko::revision(&paths::profile_dir(&id), &profile, &package.id)?;
            // Return the exact reviewed bytes, not a URL that could change
            // between review and the existing permanent install operation.
            let bytes = source.as_ref().map(|_| base64::engine::general_purpose::STANDARD.encode(&package.bytes));
            Ok(json!({"package":package,"expected_revision":revision,"source":source,"package_b64":bytes}))
        }
        .await;
        result.map_err(extension_error)
    }

    pub(super) async fn gecko_extension_request(
        &self,
        params: Value,
        remove: bool,
    ) -> Result<Value> {
        // A caller disconnect must not abandon a privately opened browser.
        let agent = self
            .me
            .get()
            .and_then(std::sync::Weak::upgrade)
            .context("core.browserClosed")?;
        tokio::spawn(agent.change_gecko_extension(params, remove))
            .await
            .map_err(|_| coded("ext.xpiOutcomeUnknown"))?
            .map_err(extension_error)
    }

    async fn change_gecko_extension(self: Arc<Self>, params: Value, remove: bool) -> Result<Value> {
        let id = str_param(&params, "profile_id")?;
        let operation = self.profile_operation(&id).await?;
        let profile = self.gecko_extension_profile(&id).await?;
        ensure!(
            !self.running.lock().await.contains_key(&id),
            coded("ext.restartHint")
        );
        let root = paths::profile_dir(&id);
        let candidate = if remove {
            None
        } else {
            Some(package(&params)?)
        };
        let extension = if let Some(package) = &candidate {
            ensure!(
                params["ack"] == true && params["sha256"] == package.sha256,
                "ext.xpiConfirmRequired"
            );
            ensure!(
                params["expected_revision"] == gecko::revision(&root, &profile, &package.id)?,
                "ext.xpiChanged"
            );
            package.id.clone()
        } else {
            let extension = str_param(&params, "id")?;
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
        let mut opened_here = false;
        let result = async {
            let launched = self.launch_with_operation(&id, LaunchRequest { cdp: true, ..Default::default() }, false, &operation).await?;
            opened_here = true;
            let ws = launched["ws_endpoint"].as_str().filter(|ws| crate::bidi::is_endpoint(ws)).context("core.protocolUnsupported")?;
            let mut client = crate::bidi::Client::connect(ws).await?;
            let result = if remove {
                client.call("webExtension.uninstall", json!({"extension":extension})).await
            } else {
                client.call("webExtension.install", json!({"extensionData":{"type":"archivePath","path":archive},"moz:permanent":true})).await
            };
            client.detach().await;
            let output = result.map_err(|error| if error.to_string() == "core.browserOperationFailed" {
                coded("ext.xpiRejected")
            } else {error})?;
            ensure!(remove || output["extension"] == extension, "ext.xpiOutcomeUnknown");
            Ok::<_, anyhow::Error>(())
        }.await;
        if opened_here {
            let closed = self
                .stop_with_operation(&id, &operation)
                .await
                .map_err(|_| coded("ext.xpiOutcomeUnknown"))?;
            ensure!(
                closed["stopped"] == true && closed["forced"] == false,
                "ext.xpiOutcomeUnknown"
            );
        }
        result?;
        if let Some(package) = candidate {
            Ok(serde_json::to_value(gecko::verify_installed(
                &root, &package,
            )?)?)
        } else {
            ensure!(
                !gecko::installed(&root)?
                    .iter()
                    .any(|entry| entry.id == extension)
                    && !root
                        .join("extensions")
                        .join(format!("{extension}.xpi"))
                        .exists(),
                "ext.xpiVerifyFailed"
            );
            Ok(json!({"removed":true}))
        }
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
            "ext.xpiStoreInvalid" => Some("ext.xpiStoreInvalid"),
            "ext.xpiStoreTooBig" => Some("ext.xpiStoreTooBig"),
            "ext.xpiStoreIntegrity" => Some("ext.xpiStoreIntegrity"),
            "ext.xpiStoreRoute" => Some("ext.xpiStoreRoute"),
            _ => None,
        });
    code.map_or_else(|| core_error(error), coded)
}
