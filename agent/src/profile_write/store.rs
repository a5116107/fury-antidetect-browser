// SPDX-License-Identifier: AGPL-3.0-or-later
//! Related local profile data is published by the same native write helpers.
use super::{Credential, Profile, Proxy, Store};
use anyhow::{ensure, Result};

#[derive(Default)]
pub(crate) struct CredentialPatch {
    pub site: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub totp: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;
    use serde_json::json;
    use std::sync::Arc;

    #[tokio::test]
    async fn related_profile_saves_keep_locked_or_wrong_key_secrets_and_reclaim_failures() {
        let root = crate::tmp::TempDir::new("profile-save");
        let store = Store::open_for_tests(&root.join("data.db")).await.unwrap();
        let result = std::panic::AssertUnwindSafe(async {
            let profile: Profile = serde_json::from_value(json!({"id":"","project_id":null,"name":"Original", "notes":"", "tags":[],
                "persona_id":"fixture", "fp_seed":41,"timezone":null,"languages":null,"start_urls":[],"last_opened_at":null})).unwrap();
            let related = ProfileRelations { account: CredentialPatch { username:Some("original user".into()), password:Some("SECRET_FIXTURE".into()), ..Default::default() }, ..Default::default() };
            let id = store.save_profile_with_relations(&profile, &related).await.unwrap();
            let original = store.profile(&id).await.unwrap().unwrap();
            let sealed:String=sqlx::query_scalar("SELECT password FROM credentials WHERE profile_id=?").bind(&id).fetch_one(&store.pool).await.unwrap();
            assert!(sealed.starts_with("fury:v1:"));
            let mut changed=original.clone();changed.name="Must not be published".into();
            for vault in [crate::vault::Vault::for_tests_without_key(),crate::vault::Vault::for_tests([9;32])] {
                let locked=Store{pool:store.pool.clone(),vault:Arc::new(vault)};
                let patch=ProfileRelations{account:CredentialPatch{username:Some("not committed".into()),..Default::default()},..Default::default()};
                assert!(locked.save_profile_with_relations(&changed,&patch).await.is_err());
                assert_eq!(store.profile(&id).await.unwrap().unwrap().name,"Original");
                let kept:String=sqlx::query_scalar("SELECT password FROM credentials WHERE profile_id=?").bind(&id).fetch_one(&store.pool).await.unwrap();
                assert_eq!(kept,sealed,"A failed related save preserves the actual encrypted column");
            }
            let patch=ProfileRelations{account:CredentialPatch{username:Some(String::new()),password:Some(String::new()),..Default::default()},..Default::default()};
            store.save_profile_with_relations(&profile,&patch).await.unwrap();
            let count:i64=sqlx::query_scalar("SELECT count(*) FROM credentials").fetch_one(&store.pool).await.unwrap();
            assert_eq!(count,1,"Clearing absent fields never leaves empty credential placeholders");
        }).catch_unwind().await;
        store.close_for_tests().await;
        root.close().await;
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }
}
impl CredentialPatch {
    pub fn is_empty(&self) -> bool {
        self.site.is_none()
            && self.username.is_none()
            && self.password.is_none()
            && self.totp.is_none()
    }
}

#[derive(Default)]
pub(crate) struct ProfileRelations {
    pub proxy: Option<Proxy>,
    pub group_id: Option<String>,
    pub account: CredentialPatch,
    pub email: CredentialPatch,
}

impl Store {
    pub(crate) async fn save_profile_with_relations(
        &self,
        profile: &Profile,
        related: &ProfileRelations,
    ) -> Result<String> {
        let credentials = !related.account.is_empty() || !related.email.is_empty();
        ensure!(!credentials || self.vault.available(), "ck.vaultRequired");
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        if let Some(proxy) = &related.proxy {
            ensure!(
                profile.proxy_id.as_deref() == Some(proxy.id.as_str()),
                "api.compatibilityInvalid"
            );
            self.upsert_proxy_in(proxy, &mut tx).await?;
        }
        let id = self.upsert_profile_in(profile, &mut tx).await?;
        for (role, label, patch) in [
            ("account", "Account", &related.account),
            ("email", "Email", &related.email),
        ] {
            if patch.is_empty() {
                continue;
            }
            let credential_id = format!("api-{role}-{id}");
            let old: Option<Credential> = sqlx::query_as(
                "SELECT id,profile_id,label,site,username,password,totp,notes FROM credentials WHERE id=?",
            ).bind(&credential_id).fetch_optional(&mut *tx).await?;
            if old.is_none()
                && [&patch.site, &patch.username, &patch.password, &patch.totp]
                    .into_iter()
                    .flatten()
                    .all(|value| value.is_empty())
            {
                continue;
            }
            if let Some(old) = &old {
                ensure!(old.profile_id == id, "api.credentialConflict");
                // Never turn an unreadable preserved secret into a blank field.
                ensure!(
                    [&old.password, &old.totp]
                        .into_iter()
                        .flatten()
                        .all(|secret| self.vault.opens(secret)),
                    "ck.vaultRequired"
                );
            }
            let mut credential =
                old.map(|c| self.open_credential(c))
                    .unwrap_or_else(|| Credential {
                        id: credential_id,
                        profile_id: id.clone(),
                        label: label.into(),
                        site: String::new(),
                        username: None,
                        password: None,
                        totp: None,
                        notes: String::new(),
                    });
            if let Some(site) = &patch.site {
                credential.site.clone_from(site);
            }
            if let Some(username) = &patch.username {
                credential.username = (!username.is_empty()).then(|| username.clone());
            }
            if let Some(password) = &patch.password {
                credential.password = (!password.is_empty()).then(|| password.clone());
            }
            if let Some(totp) = &patch.totp {
                credential.totp = (!totp.is_empty()).then(|| totp.clone());
            }
            for secret in [&credential.password, &credential.totp]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
            {
                let sealed = self.vault.seal(secret);
                ensure!(
                    sealed != *secret && self.vault.open_value(&sealed) == *secret,
                    "ck.vaultRequired"
                );
            }
            self.upsert_credential_in(&credential, &mut tx).await?;
        }
        if let Some(group_id) = &related.group_id {
            let scope = profile
                .project_id
                .as_ref()
                .map_or_else(|| "local".into(), |id| format!("project:{id}"));
            let snapshot = super::profile_groups::snapshot(&mut tx, &scope).await?;
            let edit = fury_shared::profile_groups::Edit {
                expected_revision: snapshot.revision,
                change: fury_shared::profile_groups::Change::Assign {
                    profile_ids: vec![id.clone()],
                    group_id: Some(group_id.clone()),
                },
            };
            self.edit_profile_groups_in(profile.project_id.as_deref(), &edit, &mut tx)
                .await?;
        }
        tx.commit().await?;
        Ok(id)
    }
}
