// SPDX-License-Identifier: AGPL-3.0-or-later
//! One native validation/locking boundary for ordinary and related profile saves.
use super::*;
use crate::{http::ApiAccess, store::ProfileRelations};
use anyhow::{ensure, Result};

impl Agent {
    pub(crate) fn api_write_digest(&self, payload: &[u8]) -> Result<String> {
        self.store
            .vault()
            .authenticate(b"fury-api-write-payload-v1", payload)
            .map_err(|_| {
                Coded {
                    code: "ck.vaultRequired",
                    message: "ck.vaultRequired".into(),
                }
                .into()
            })
    }

    pub(crate) async fn validate_local_proxy(&self, proxy: &Proxy) -> Result<()> {
        if !proxy.id.is_empty() {
            self.ensure_proxy_idle(&proxy.id).await?;
        }
        anyhow::ensure!(
            proxy.port > 0 && proxy.name.len() <= 200,
            "Enter a valid proxy port and name"
        );
        crate::parse_upstream(&proxy.url())?;
        if proxy.kind != "wireguard" {
            fury_shared::proxy_list::parse_line(&proxy.url())?;
        }
        if let Some(url) = proxy.rotate_url.as_deref().filter(|s| !s.is_empty()) {
            fury_shared::proxy_list::validate_http_url(url)?;
        }
        for secret in [&proxy.password, &proxy.rotate_url]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
        {
            anyhow::ensure!(
                self.store.vault().seal(secret) != *secret,
                "Unlock the vault before saving credentials"
            );
        }
        Ok(())
    }

    pub(crate) async fn save_local_profile(
        &self,
        params: serde_json::Value,
        mut related: ProfileRelations,
        api: Option<&ApiAccess>,
    ) -> Result<String> {
        if let Some(api) = api {
            api.check(self).await?;
        }
        let _route = self.route_lock.try_write().map_err(|_| profile_busy())?;
        let mut profile: Profile = serde_json::from_value(params.clone())?;
        if let Some(policy) = &profile.overrides.resource_policy {
            policy.validate().map_err(|code| core_error(anyhow::anyhow!(code)))?;
        }
        fury_shared::profile_startup::validate(&profile.start_urls)
            .map_err(|code|Coded{code,message:code.into()})?;
        if api.is_some() && !profile.id.is_empty() {
            self.api_require_local_profile(&profile.id).await?;
        }
        if let Some(proxy) = related.proxy.as_mut() {
            self.validate_local_proxy(proxy).await?;
            ensure!(proxy.id.is_empty(), "api.compatibilityInvalid");
            proxy.id = uuid::Uuid::now_v7().to_string();
            profile.proxy_id = Some(proxy.id.clone());
            profile.proxy = None;
            profile.proxy_pool_id = None;
            profile.allow_no_proxy = false;
        }
        let ids = if profile.id.is_empty() {
            Vec::new()
        } else {
            vec![profile.id.clone()]
        };
        let _operations = self.profile_operations_for(&ids).await?;
        if let Some(old) = self.store.profile(&profile.id).await? {
            // Older callers replace overrides without knowing resource settings.
            // An explicit object (including {}) disables/replaces; null/absent preserves.
            if profile.overrides.resource_policy.is_none() {
                profile.overrides.resource_policy = old.overrides.resource_policy.clone();
            }
            if old.overrides.resource_policy != profile.overrides.resource_policy
                && self.running.lock().await.get_mut(&profile.id)
                    .is_some_and(|run| run.child.try_wait().is_ok_and(|status| status.is_none()))
            {
                return Err(core_error(anyhow::anyhow!("core.inUse")));
            }
            if old.overrides.core_version != profile.overrides.core_version {
                if self
                    .running
                    .lock()
                    .await
                    .get_mut(&profile.id)
                    .is_some_and(|r| r.child.try_wait().is_ok_and(|s| s.is_none()))
                {
                    return Err(core_error(anyhow::anyhow!("core.inUse")));
                }
                let dir = paths::profile_dir(&profile.id);
                crate::gecko::check_profile(
                    &dir,
                    crate::gecko::is_pin(profile.overrides.core_version.as_deref()),
                )
                .map_err(core_error)?;
                if dir.join("Default").exists() {
                    let actual = std::fs::read_to_string(dir.join("Last Version")).ok();
                    let selected = profile
                        .overrides
                        .core_version
                        .clone()
                        .or_else(|| crate::core_binary().and_then(|p| crate::core_version(&p)));
                    if actual.as_deref().map(str::trim) != selected.as_deref() {
                        return Err(core_error(anyhow::anyhow!("core.upgradeRequired")));
                    }
                }
            }
        }
        if let Some(expected) = params.get("_api_if_match").and_then(|value| value.as_str()) {
            let current = self
                .store
                .profile(&profile.id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("api.resourceNotFound"))?;
            let current = serde_json::to_value(current)?;
            if crate::http::resource_etag(&current) != expected {
                return Err(Coded {
                    code: "api.versionConflict",
                    message: "This profile changed. Refresh it and review your edits.".into(),
                }
                .into());
            }
        }
        if params.get("proxy_pool_id").is_none() && !profile.id.is_empty() {
            if let Some(old) = self.store.profile(&profile.id).await? {
                // Older desktop clients do not know this field. Keep
                // the saved pool on an unrelated edit; a newly selected
                // manual proxy is an explicit replacement.
                let manual_proxy = profile
                    .proxy_id
                    .as_deref()
                    .or_else(|| profile.proxy.as_ref().map(|proxy| proxy.id.as_str()))
                    .is_some_and(|id| !id.is_empty());
                if !manual_proxy {
                    profile.proxy_pool_id = old.proxy_pool_id;
                }
            }
        }
        profile.proxy_id = profile.proxy_id.filter(|id| !id.is_empty());
        if let Some(id) = profile
            .proxy_id
            .as_deref()
            .or_else(|| profile.proxy.as_ref().map(|p| p.id.as_str()))
            .filter(|id| !id.is_empty())
        {
            if !related.proxy.as_ref().is_some_and(|proxy| proxy.id == id)
                && self.store.proxy(id).await?.is_none()
            {
                return Err(Coded {
                    code: "ux.proxyRemoved",
                    message: "Choose an existing saved proxy; the selected proxy was removed"
                        .into(),
                }
                .into());
            }
        }
        if !profile.id.is_empty() {
            if let Some(old) = self.store.profile(&profile.id).await? {
                let old_id = old
                    .proxy_id
                    .as_deref()
                    .or_else(|| old.proxy.as_ref().map(|p| p.id.as_str()))
                    .filter(|id| !id.is_empty());
                let new_id = profile
                    .proxy_id
                    .as_deref()
                    .or_else(|| profile.proxy.as_ref().map(|p| p.id.as_str()))
                    .filter(|id| !id.is_empty());
                if old_id != new_id {
                    if let Some(entry) = self.running.lock().await.get_mut(&profile.id) {
                        if entry.child.try_wait()?.is_none() {
                            return Err(Coded {
                                code: "ux.closeProfileBeforeBinding",
                                message: "Close the profile before changing its proxy".into(),
                            }
                            .into());
                        }
                    }
                }
            }
        }

        // The persona is checked HERE rather than only at launch.
        //
        // `launch` already refuses an inconsistent one, and that is the
        // backstop — but it means the operator finds out when they
        // click open, after the profile is made, named and filed. A
        // persona that cannot exist is a property of the profile, so
        // the moment to say so is while it is being written.
        //
        // An unknown id is refused for the same reason: it is a profile
        // that will never open, and storing it is storing a fault.
        let persona = crate::personas::load(&profile.persona_id).map_err(|_| {
            anyhow::anyhow!(
                "no persona {:?} — `personas.list` has the ones that exist",
                profile.persona_id
            )
        })?;
        if let Err(errs) = persona.validate() {
            anyhow::bail!(
                "persona {} is inconsistent and a profile using it would \
             stand out:\n  {}",
                persona.id,
                errs.iter()
                    .map(|e| e.to_string())
                    .collect::<Vec<_>>()
                    .join("\n  ")
            );
        }
        // An empty id is a profile being made; one with an id is being
        // edited and keeps the machine it has.
        if profile.id.is_empty() {
            profile.overrides.settle_for_new_profile(&persona);
        }
        // Same reasoning for the hand-set fields: a combination that
        // cannot exist is said now, not at the first launch.
        if let Err(errs) = profile.overrides.apply(&persona, &crate::personas::all()) {
            anyhow::bail!(
                "these machine settings describe a machine that does not exist:\n  {}",
                errs.join("\n  ")
            );
        }

        if let Some(api) = api {
            api.check(self).await?;
        }
        self.store
            .save_profile_with_relations(&profile, &related)
            .await
            .map_err(|error| {
                if error.to_string() == "ck.vaultRequired" {
                    Coded {
                        code: "ck.vaultRequired",
                        message: "ck.vaultRequired".into(),
                    }
                    .into()
                } else if let Some(code) =
                    fury_shared::profile_groups::error_code(&error.to_string())
                {
                    Coded {
                        code,
                        message: code.into(),
                    }
                    .into()
                } else {
                    proxy_pool_error(error)
                }
            })
    }
}
