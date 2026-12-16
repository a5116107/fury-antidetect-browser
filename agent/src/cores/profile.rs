// SPDX-License-Identifier: AGPL-3.0-or-later
//! Explicit local profile engine changes: try a copy before committing data.
use super::*;
use crate::store::Store;

#[derive(Clone, Serialize, Deserialize)]
pub struct Recovery {
    pub schema: u32,
    pub old: Option<String>,
    pub selected: String,
    pub committed: bool,
    #[serde(default)]
    pub restoring: bool,
}

fn paths(id: &str) -> Result<(PathBuf, PathBuf, PathBuf)> {
    let key = uuid::Uuid::parse_str(id)
        .context("core.invalid")?
        .to_string();
    let root = crate::paths::data_dir().join("core-recovery");
    std::fs::create_dir_all(&root)?;
    Ok((
        root.join(format!("{key}.json")),
        root.join(format!("{key}.previous")),
        root.join(format!("{key}.incoming")),
    ))
}

pub fn status(id: &str) -> Result<Option<Recovery>> {
    let (file, _, _) = paths(id)?;
    if !file.exists() {
        return Ok(None);
    }
    ensure!(file.metadata()?.len() <= 16384, "core.recoveryFailed");
    let value: Recovery =
        serde_json::from_slice(&std::fs::read(file)?).context("core.recoveryFailed")?;
    ensure!(
        value.schema == 1 && fury_shared::overrides::browser_version(&value.selected).is_some(),
        "core.recoveryFailed"
    );
    Ok(Some(value))
}

fn persist(file: &Path, value: &Recovery) -> Result<()> {
    use std::io::Write;
    let tmp = file.with_extension("json.tmp");
    let mut out = File::create(&tmp)?;
    out.write_all(&serde_json::to_vec(value)?)?;
    out.sync_all()?;
    drop(out);
    std::fs::rename(tmp, file)?;
    Ok(())
}

/// Repair only an interrupted commit, never discard a valid saved rollback.
pub async fn recover_interrupted(store: &Store, id: &str) -> Result<()> {
    let Some(value) = status(id)? else {
        return Ok(());
    };
    if value.committed && !value.restoring {
        return Ok(());
    }
    restore(store, id, true).await
}

pub async fn switch(store: &Store, id: &str, version: &str, ack: bool) -> Result<()> {
    ensure!(ack, "core.confirmRequired");
    let mut profile = store.profile(id).await?.context("core.missing")?;
    ensure!(!crate::gecko::is_pin(Some(version))&&!crate::gecko::is_pin(profile.overrides.core_version.as_deref()),"core.engineMismatch");
    ensure!(status(id)?.is_none(), "core.recoveryExists");
    let pin = version.to_owned();
    let selected = tokio::task::spawn_blocking(move || select(Some(&pin))).await??;
    let (file, backup, incoming) = paths(id)?;
    let original = crate::paths::profile_dir(id);
    std::fs::create_dir_all(&original)?;
    ensure!(
        !backup.exists() && !incoming.exists(),
        "core.recoveryExists"
    );
    let old = profile.overrides.core_version.clone();
    let mut recovery = Recovery {
        schema: 1,
        old,
        selected: version.into(),
        committed: false,
        restoring: false,
    };
    let src = original.clone();
    let dest = incoming.clone();
    let scratch = tokio::task::spawn_blocking(move || {
        let size = crate::usage::measure(&src)?.total;
        ensure!(
            fury_platform::tree::available_bytes(src.parent().unwrap())?
                > size.saturating_add(128 * 1024 * 1024),
            "core.diskFull"
        );
        let scratch = crate::tmp::TempDir::create(dest.clone())?;
        if src.exists() {
            for entry in std::fs::read_dir(src)? {
                let entry = entry?;
                fury_platform::tree::copy_tree_portable(
                    &entry.path(),
                    &dest.join(entry.file_name()),
                )?;
            }
        }
        Ok::<_, anyhow::Error>(scratch)
    })
    .await??;
    profile.overrides.core_version = Some(version.into());
    let (config, locale) = crate::ipc::quiet_config(&profile)?;
    let browser = crate::rekey::Browser::start(
        &crate::rekey::Core {
            binary: &selected.path,
            config: &config,
            ui_locale: &locale,
        },
        &scratch,
        None,
    )
    .await
    .context("core.trialFailed")?;
    let check = async {
        let mut cdp = crate::cookies::Cdp::connect(&browser.ws).await?;
        let actual = cdp
            .call("Browser.getVersion", serde_json::json!({}))
            .await?;
        ensure!(
            actual["product"]
                .as_str()
                .and_then(|s| s.rsplit('/').next())
                == Some(version),
            "core.versionMismatch"
        );
        Ok::<_, anyhow::Error>(())
    }
    .await;
    browser.close().await.context("core.trialFailed")?;
    check?;
    // The original has never been opened by the candidate. Keep that exact
    // tree as the user's rollback, not a tar made after the upgrade.
    persist(&file, &recovery)?;
    if original.exists() {
        std::fs::rename(&original, &backup)?;
    }
    if let Err(error) = std::fs::rename(&incoming, &original) {
        if backup.exists() {
            std::fs::rename(&backup, &original).context("core.recoveryFailed")?;
        }
        std::fs::remove_file(&file)?;
        return Err(error).context("core.trialFailed");
    }
    if let Err(error) = store.upsert_profile(&profile).await {
        restore(store, id, true).await?;
        return Err(error);
    }
    recovery.committed = true;
    persist(&file, &recovery)?;
    drop(scratch);
    drop(selected);
    Ok(())
}

pub async fn restore(store: &Store, id: &str, ack: bool) -> Result<()> {
    ensure!(ack, "core.confirmRequired");
    let (file, backup, _) = paths(id)?;
    let mut value = status(id)?.context("core.recoveryFailed")?;
    let original = crate::paths::profile_dir(id);
    let displaced = backup.with_extension("restoring");
    ensure!(
        !displaced.exists() || value.restoring,
        "core.recoveryFailed"
    );
    let mut profile = store.profile(id).await?.context("core.missing")?;
    // An accepted switch can outlive its rollback tree if the process exits
    // between deleting that tree and removing the journal. Only an already
    // started restore may legitimately have moved the backup back in place.
    ensure!(
        backup.is_dir() || (original.is_dir() && (value.restoring || !value.committed)),
        "core.backupMissing"
    );
    value.restoring = true;
    persist(&file, &value)?;
    if backup.exists() {
        if original.exists() {
            ensure!(!displaced.exists(), "core.recoveryFailed");
            std::fs::rename(&original, &displaced)?;
        }
        if let Err(error) = std::fs::rename(&backup, &original) {
            if displaced.exists() {
                std::fs::rename(&displaced, &original)?;
            }
            return Err(error).context("core.recoveryFailed");
        }
    }
    profile.overrides.core_version = value.old;
    store.upsert_profile(&profile).await?;
    if displaced.exists() {
        std::fs::remove_dir_all(displaced)?;
    }
    let (_, _, incoming) = paths(id)?;
    if incoming.exists() {
        std::fs::remove_dir_all(incoming)?;
    }
    std::fs::remove_file(file)?;
    Ok(())
}

pub fn keep(id: &str, ack: bool) -> Result<()> {
    ensure!(ack, "core.confirmRequired");
    let value = status(id)?.context("core.recoveryFailed")?;
    ensure!(value.committed && !value.restoring, "core.recoveryFailed");
    let (file, backup, _) = paths(id)?;
    if backup.exists() {
        std::fs::remove_dir_all(backup)?;
    }
    std::fs::remove_file(file)?;
    Ok(())
}

/// Explicit environment purge also removes its retained version-change copy.
pub fn purge(id: &str) -> Result<()> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Ok(());
    }
    let (file, backup, incoming) = paths(id)?;
    if file.exists() {
        let value = status(id)?.context("core.recoveryFailed")?;
        ensure!(!value.restoring, "core.recoveryFailed");
        for dir in [backup, incoming] {
            if dir.exists() {
                std::fs::remove_dir_all(dir)?;
            }
        }
        std::fs::remove_file(file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;
    #[test]
    fn interrupted_restore_recovers_original_data_pin_and_unrelated_metadata() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let root = crate::tmp::TempDir::new("core-profile-recovery");
                let before = std::env::var_os("FURY_HOME");
                std::env::set_var("FURY_HOME", &*root);
                let store = Store::open_for_tests(&root.join("fixture.db"))
                    .await
                    .unwrap();
                let outcome=std::panic::AssertUnwindSafe(async{
                let mut profile:crate::store::Profile=serde_json::from_value(serde_json::json!({"id":"","project_id":null,"name":"Keep name","notes":"Keep notes","tags":["keep"],"persona_id":"win11-rtx4060-1920x1080","fp_seed":17,"start_urls":[],"status":"","timezone":"Etc/UTC","languages":["en"],"overrides":{"core_version":"158.0.8127.89"},"last_opened_at":null})).unwrap();
                profile.id=store.upsert_profile(&profile).await.unwrap();let id=&profile.id;
                let(file,backup,incoming)=paths(id).unwrap();let original=crate::paths::profile_dir(id);let displaced=backup.with_extension("restoring");
                std::fs::create_dir_all(&backup).unwrap();std::fs::write(backup.join("data"),b"ORIGINAL").unwrap();
                std::fs::create_dir_all(&original).unwrap();std::fs::write(original.join("data"),b"NEW").unwrap();
                let value=Recovery{schema:1,old:Some("157.0.8103.39".into()),selected:"158.0.8127.89".into(),committed:true,restoring:true};persist(&file,&value).unwrap();
                // Crash after the first restoration rename: both saved copies remain.
                std::fs::rename(&original,&displaced).unwrap();std::fs::create_dir(&incoming).unwrap();
                recover_interrupted(&store,id).await.unwrap();
                let recovered=store.profile(id).await.unwrap().unwrap();
                assert_eq!(recovered.overrides.core_version.as_deref(),Some("157.0.8103.39"));
                assert_eq!(recovered.name,"Keep name");assert_eq!(recovered.notes,"Keep notes");assert_eq!(recovered.tags,vec!["keep"]);
                assert_eq!(std::fs::read(original.join("data")).unwrap(),b"ORIGINAL");
                assert!(!file.exists()&&!backup.exists()&&!incoming.exists()&&!displaced.exists());
                // A committed rollback copy is not implicitly accepted/deleted.
                std::fs::create_dir(&backup).unwrap();std::fs::write(backup.join("data"),b"KEEP_COPY").unwrap();
                persist(&file,&Recovery{restoring:false,..value}).unwrap();
                assert!(keep(id,false).is_err());assert!(restore(&store,id,false).await.is_err());
                assert_eq!(std::fs::read(backup.join("data")).unwrap(),b"KEEP_COPY");keep(id,true).unwrap();
                assert!(!backup.exists()&&!file.exists());
                // A crash after accepting the candidate can leave its journal after
                // the old copy has been removed. Never revert only the version pin.
                let mut current=store.profile(id).await.unwrap().unwrap();
                current.overrides.core_version=Some("158.0.8127.89".into());
                store.upsert_profile(&current).await.unwrap();
                std::fs::write(original.join("data"),b"ACCEPTED_NEW_DATA").unwrap();
                persist(&file,&Recovery{schema:1,old:Some("157.0.8103.39".into()),selected:"158.0.8127.89".into(),committed:true,restoring:false}).unwrap();
                let error=restore(&store,id,true).await.expect_err("A missing rollback copy must not change the pin");
                assert!(error.to_string().contains("core.backupMissing"));
                assert_eq!(store.profile(id).await.unwrap().unwrap().overrides.core_version.as_deref(),Some("158.0.8127.89"));
                assert_eq!(std::fs::read(original.join("data")).unwrap(),b"ACCEPTED_NEW_DATA");
                assert!(!status(id).unwrap().unwrap().restoring);
                // Missing source trees must not release the only displaced data, even
                // when a previous restore had already recorded its in-progress state.
                std::fs::rename(&original,&displaced).unwrap();
                let mut journal=status(id).unwrap().unwrap();journal.restoring=true;persist(&file,&journal).unwrap();
                assert!(restore(&store,id,true).await.unwrap_err().to_string().contains("core.backupMissing"));
                assert_eq!(std::fs::read(displaced.join("data")).unwrap(),b"ACCEPTED_NEW_DATA");
                assert_eq!(store.profile(id).await.unwrap().unwrap().overrides.core_version.as_deref(),Some("158.0.8127.89"));
                std::fs::rename(&displaced,&original).unwrap();
                journal.restoring=false;persist(&file,&journal).unwrap();
                keep(id,true).unwrap();
                assert!(!file.exists());
                }).catch_unwind().await;
                store.close_for_tests().await;
                match before {
                    Some(v) => std::env::set_var("FURY_HOME", v),
                    None => std::env::remove_var("FURY_HOME"),
                };
                if let Err(panic) = outcome {
                    std::panic::resume_unwind(panic);
                }
            });
    }
}
