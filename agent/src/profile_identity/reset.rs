// SPDX-License-Identifier: AGPL-3.0-or-later
//! Irreversible reset of one local profile, behind a persisted identity barrier.
use super::{record, require_idle_lease, save, snapshot, Store};
use anyhow::{ensure, Result};
use fury_shared::{
    persona::seed,
    profile_identity::{Mode, Receipt, Record, ResetConfirm, ResetData, ResetPhase},
};
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const MAX_ENTRIES: usize = 100_000;

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Parents and target roots are never followed through a link or junction.
fn validate_root(path: &Path) -> Result<()> {
    let base = crate::paths::data_dir();
    ensure!(
        path.starts_with(&base) && path != base,
        "identity.dataUnsafe"
    );
    let mut parent = path.parent();
    while let Some(value) = parent.filter(|value| *value != base) {
        ensure!(value.starts_with(&base), "identity.dataUnsafe");
        if let Some(meta) = metadata(value)? {
            ensure!(meta.is_dir() && !linked(&meta), "identity.dataUnsafe");
        }
        parent = value.parent();
    }
    if let Some(meta) = metadata(path)? {
        ensure!(!linked(&meta), "identity.dataUnsafe");
    }
    Ok(())
}

fn require_browser_closed(path: &Path) -> Result<()> {
    if metadata(path)?.is_none_or(|meta| !meta.is_dir()) {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        for name in ["SingletonLock", "lock"] {
            if let Ok(target) = fs::read_link(path.join(name)) {
                let text = target.to_string_lossy();
                let pid = text
                    .rsplit(['-', ':'])
                    .next()
                    .and_then(|value| value.trim_start_matches('+').parse::<i32>().ok());
                let pid = pid
                    .filter(|pid| *pid > 0)
                    .ok_or_else(|| anyhow::anyhow!("identity.running"))?;
                // Probe only; never signal or terminate another browser.
                let live = unsafe { libc::kill(pid, 0) } == 0
                    || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH);
                ensure!(!live, "identity.running");
            }
        }
        let lock = path.join(".parentlock");
        if let Some(meta) = metadata(&lock)? {
            use std::os::unix::fs::OpenOptionsExt;
            ensure!(meta.is_file() && !linked(&meta), "identity.dataUnsafe");
            let file = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(lock)?;
            // Firefox holds a POSIX record lock, distinct from flock(2).
            let mut lease: libc::flock = unsafe { std::mem::zeroed() };
            lease.l_type = libc::F_WRLCK as _;
            lease.l_whence = libc::SEEK_SET as _;
            ensure!(
                unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &lease) } == 0,
                "identity.running"
            );
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        for name in ["lockfile", "parent.lock", ".parentlock"] {
            let lock = path.join(name);
            if let Some(meta) = metadata(&lock)? {
                ensure!(!linked(&meta), "identity.dataUnsafe");
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(lock)
                    .map_err(|_| anyhow::anyhow!("identity.running"))?;
            }
        }
    }
    Ok(())
}

impl Store {
    pub(crate) fn identity_reset_paths(id: &str) -> Result<Vec<PathBuf>> {
        let key = uuid::Uuid::parse_str(id)
            .map_err(|_| anyhow::anyhow!("identity.invalid"))?
            .to_string();
        ensure!(key == id, "identity.invalid");
        let root = crate::paths::data_dir();
        let mut paths = vec![crate::paths::profile_dir(id)];
        for suffix in ["json", "json.tmp", "previous", "incoming", "restoring"] {
            paths.push(root.join("core-recovery").join(format!("{id}.{suffix}")));
        }
        for suffix in ["unsynced.json", "version", "epoch"] {
            paths.push(root.join("profiles").join(format!("{id}.{suffix}")));
        }
        Ok(paths)
    }

    pub(crate) fn erase_identity_root(path: &Path) -> Result<()> {
        validate_root(path)?;
        require_browser_closed(path)?;
        if let Some(meta) = metadata(path)? {
            ensure!(!linked(&meta), "identity.dataUnsafe");
            if meta.is_dir() {
                // The standard library uses handle-relative traversal on our
                // Windows/Unix targets, including link-replacement protection.
                fs::remove_dir_all(path)?;
            } else {
                ensure!(meta.is_file(), "identity.dataUnsafe");
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    pub(super) async fn reset_preview(
        conn: &mut SqliteConnection,
        id: &str,
        actor: &str,
    ) -> Result<ResetData> {
        let mut hash = Sha256::new();
        hash.update(b"fury-identity-reset-data-v1\0");
        let mut files = 0u64;
        let mut bytes = 0u64;
        let mut entries = 0;
        for root in Self::identity_reset_paths(id)? {
            validate_root(&root)?;
            require_browser_closed(&root)?;
            let mut queue = vec![root];
            while let Some(path) = queue.pop() {
                entries += 1;
                ensure!(entries <= MAX_ENTRIES, "identity.dataTooLarge");
                hash.update(
                    path.strip_prefix(crate::paths::data_dir())?
                        .as_os_str()
                        .as_encoded_bytes(),
                );
                hash.update([0]);
                let Some(meta) = metadata(&path)? else {
                    hash.update(b"missing\0");
                    continue;
                };
                hash.update([linked(&meta) as u8, meta.is_dir() as u8]);
                hash.update(meta.len().to_le_bytes());
                hash.update(
                    meta.modified()?
                        .duration_since(UNIX_EPOCH)?
                        .as_nanos()
                        .to_le_bytes(),
                );
                if linked(&meta) {
                    hash.update(fs::read_link(&path)?.as_os_str().as_encoded_bytes());
                    files += 1;
                } else if meta.is_dir() {
                    let mut children = fs::read_dir(path)?
                        .map(|item| item.map(|item| item.path()))
                        .collect::<std::io::Result<Vec<_>>>()?;
                    children.sort();
                    queue.extend(children.into_iter().rev());
                } else {
                    ensure!(meta.is_file(), "identity.dataUnsafe");
                    files += 1;
                    bytes = bytes
                        .checked_add(meta.len())
                        .ok_or_else(|| anyhow::anyhow!("identity.dataTooLarge"))?;
                }
            }
        }
        let values: Vec<(String, String)> = sqlx::query_as(
            "SELECT key,value FROM agent_settings WHERE key IN (?,?,?) ORDER BY key",
        )
        .bind(format!("cookie_pending:{id}"))
        .bind(format!("cookie_operation:{id}"))
        .bind(format!("profile_cookie_key:{id}"))
        .fetch_all(conn)
        .await?;
        hash.update(serde_json::to_vec(&values)?);
        Ok(ResetData {
            version: format!("{:x}", hash.finalize()),
            files,
            bytes,
            pending_cookies: values
                .iter()
                .any(|(key, _)| key == &format!("cookie_pending:{id}")),
            phase: ResetPhase::Prepared,
            owner: actor.into(),
        })
    }

    pub(crate) async fn require_identity_ready_in(
        conn: &mut SqliteConnection,
        id: &str,
    ) -> Result<()> {
        let active: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM profile_identity_operations WHERE profile_id=? AND json_extract(record,'$.reset.phase')='erasing')")
            .bind(id).fetch_one(conn).await?;
        ensure!(!active, "identity.resetIncomplete");
        Ok(())
    }

    pub(crate) async fn require_identity_ready(&self, id: &str) -> Result<()> {
        let mut conn = self.pool.acquire().await?;
        Self::require_identity_ready_in(&mut conn, id).await
    }

    pub(crate) async fn begin_identity_reset(
        &self,
        id: &str,
        request: &ResetConfirm,
        actor: &str,
        running: bool,
    ) -> Result<Record> {
        ensure!(
            request.ack && request.erase_data,
            "identity.resetConfirmationRequired"
        );
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let current = snapshot(&mut tx, id).await?;
        let mut value = record(&mut tx, id, &request.operation_id).await?;
        ensure!(value.plan.mode == Mode::Reset, "identity.invalid");
        let data = value
            .reset
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("identity.invalid"))?;
        data.require_owner(actor).map_err(anyhow::Error::msg)?;
        ensure!(
            request.expected_version == value.plan.expected_version
                && request.data_version == data.version,
            "identity.changed"
        );
        if value.result.is_some() {
            return Ok(value);
        }
        ensure!(!running, "identity.running");
        require_idle_lease(&mut tx, id).await?;
        ensure!(
            current.version() == value.plan.before.version(),
            "identity.changed"
        );
        if data.phase == ResetPhase::Prepared {
            Self::require_identity_ready_in(&mut tx, id).await?;
            ensure!(
                chrono::Utc::now().timestamp() <= value.plan.expires_at,
                "identity.expired"
            );
            let observed = Self::reset_preview(&mut tx, id, actor).await?;
            ensure!(observed.version == data.version, "identity.dataChanged");
            value.reset.as_mut().unwrap().phase = ResetPhase::Erasing;
            save(&mut tx, id, &value).await?;
        } else {
            ensure!(data.phase == ResetPhase::Erasing, "identity.invalid");
        }
        tx.commit().await?;
        Ok(value)
    }

    pub(crate) async fn finish_identity_reset(
        &self,
        id: &str,
        operation: &str,
        actor: &str,
    ) -> Result<Receipt> {
        for path in Self::identity_reset_paths(id)? {
            validate_root(&path)?;
            ensure!(metadata(&path)?.is_none(), "identity.resetIncomplete");
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let mut value = record(&mut tx, id, operation).await?;
        ensure!(value.plan.mode == Mode::Reset, "identity.invalid");
        let data = value
            .reset
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("identity.invalid"))?;
        data.require_owner(actor).map_err(anyhow::Error::msg)?;
        ensure!(
            data.phase == ResetPhase::Erasing && value.result.is_none(),
            "identity.resetIncomplete"
        );
        require_idle_lease(&mut tx, id).await?;
        ensure!(
            snapshot(&mut tx, id).await?.version() == value.plan.before.version(),
            "identity.changed"
        );
        let next = seed::from_hex(&value.plan.next_seed)
            .ok_or_else(|| anyhow::anyhow!("identity.invalid"))?;
        sqlx::query(
            "UPDATE profiles SET fp_seed=?,last_opened_at=NULL WHERE id=? AND deleted_at IS NULL",
        )
        .bind(next as i64)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM agent_settings WHERE key IN (?,?,?)")
            .bind(format!("cookie_pending:{id}"))
            .bind(format!("cookie_operation:{id}"))
            .bind(format!("profile_cookie_key:{id}"))
            .execute(&mut *tx)
            .await?;
        let after = snapshot(&mut tx, id).await?;
        let receipt = Receipt {
            operation_id: operation.into(),
            profile_id: id.into(),
            target_id: id.into(),
            mode: Mode::Reset,
            version: after.version(),
            seed: after.seed.clone(),
            state: "applied".into(),
        };
        value.reset.as_mut().unwrap().phase = ResetPhase::Applied;
        value.after = Some(after);
        value.result = Some(receipt.clone());
        save(&mut tx, id, &value).await?;
        tx.commit().await?;
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fury_shared::profile_identity::{Confirm, Prepare};
    use serde_json::json;

    struct Home(Option<std::ffi::OsString>);
    impl Home {
        fn set(path: &Path) -> Self {
            let previous = std::env::var_os("FURY_HOME");
            std::env::set_var("FURY_HOME", path);
            Self(previous)
        }
    }
    impl Drop for Home {
        fn drop(&mut self) {
            match self.0.take() {
                Some(value) => std::env::set_var("FURY_HOME", value),
                None => std::env::remove_var("FURY_HOME"),
            }
        }
    }

    fn confirmation(record: &Record) -> ResetConfirm {
        ResetConfirm {
            operation_id: record.plan.operation_id.clone(),
            expected_version: record.plan.expected_version.clone(),
            data_version: record.reset.as_ref().unwrap().version.clone(),
            ack: true,
            erase_data: true,
        }
    }

    #[test]
    fn reset_confirmation_barrier_restart_atomic_finish_and_replay_preserve_other_data() {
        let _env = crate::ENV.lock().unwrap_or_else(|error| error.into_inner());
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let root = crate::tmp::TempDir::new("identity-reset");
            let home = Home::set(&root);
            let store = Store::open_for_tests(&root.join("store.db")).await.unwrap();
            use futures_util::FutureExt;
            let result = std::panic::AssertUnwindSafe(async {
            for gecko in [false, true] {
                let profile: crate::store::Profile = serde_json::from_value(json!({"id":"","project_id":null,"name":"Keep name","notes":"Keep notes","tags":["keep"],
                    "persona_id":"win11-rtx4060-1920x1080","fp_seed":701,"start_urls":[],"last_opened_at":null,
                    "overrides":if gecko {json!({"core_version":"camoufox-159.0-beta.43"})}else{json!({})}})).unwrap();
                let id = store.upsert_profile(&profile).await.unwrap();
                use fury_shared::profile_groups::{Change, Edit};
                let groups = store.profile_groups(None).await.unwrap();
                let groups = store.edit_profile_groups(None, &Edit {
                    expected_revision: groups.revision,
                    change: Change::Create { name: id.clone(), parent_id: None },
                }).await.unwrap();
                let group_id = groups.groups.iter().find(|group| group.name == id).unwrap().id.clone();
                let groups = store.edit_profile_groups(None, &Edit {
                    expected_revision: groups.revision,
                    change: Change::Assign { profile_ids: vec![id.clone()], group_id: Some(group_id.clone()) },
                }).await.unwrap();
                let dir = crate::paths::profile_dir(&id);
                fs::create_dir_all(dir.join("Default")).unwrap();
                fs::write(dir.join("Default/Cookies"), b"OWNED COOKIE").unwrap();
                store.save_local_value(&format!("cookie_pending:{id}"),Some(&json!({"queued":"PRIVATE"}))).await.unwrap();
                store.save_local_value("cookie_pending:other",Some(&json!({"keep":true}))).await.unwrap();
                let preview = |request_id| Prepare {request_id,mode:Mode::Reset,copy:None};
                let record = store.prepare_identity(&id,preview(uuid::Uuid::now_v7().to_string()),"owner-a").await.unwrap();
                let command = confirmation(&record);
                assert!(record.reset.as_ref().unwrap().pending_cookies);
                assert_eq!(fs::read(dir.join("Default/Cookies")).unwrap(), b"OWNED COOKIE");
                assert_eq!(store.change_identity(&id,Confirm{operation_id:command.operation_id.clone(),expected_version:command.expected_version.clone(),ack:true},false,false).await.unwrap_err().to_string(),"identity.resetConfirmationRequired");
                let mut denied = command.clone(); denied.erase_data=false;
                assert_eq!(store.begin_identity_reset(&id,&denied,"owner-a",false).await.unwrap_err().to_string(),"identity.resetConfirmationRequired");
                assert_eq!(store.begin_identity_reset(&id,&command,"owner-b",false).await.unwrap_err().to_string(),"identity.ownerChanged");
                assert_eq!(store.begin_identity_reset(&id,&command,"owner-a",true).await.unwrap_err().to_string(),"identity.running");
                let mut wrong = command.clone(); wrong.expected_version = "stale".into();
                assert_eq!(store.begin_identity_reset(&id,&wrong,"owner-a",false).await.unwrap_err().to_string(),"identity.changed");
                sqlx::query("UPDATE profile_identity_operations SET record=json_set(record,'$.plan.expires_at',0) WHERE id=?")
                    .bind(&command.operation_id).execute(&store.pool).await.unwrap();
                assert_eq!(store.begin_identity_reset(&id,&command,"owner-a",false).await.unwrap_err().to_string(),"identity.expired");
                let record = store.prepare_identity(&id,preview(uuid::Uuid::now_v7().to_string()),"owner-a").await.unwrap();
                let command = confirmation(&record);
                sqlx::query("UPDATE profiles SET identity_revision=identity_revision+1 WHERE id=?")
                    .bind(&id).execute(&store.pool).await.unwrap();
                assert_eq!(store.begin_identity_reset(&id,&command,"owner-a",false).await.unwrap_err().to_string(),"identity.changed");
                assert_eq!(fs::read(dir.join("Default/Cookies")).unwrap(), b"OWNED COOKIE");
                let record = store.prepare_identity(&id,preview(uuid::Uuid::now_v7().to_string()),"owner-a").await.unwrap();
                let command = confirmation(&record);
                fs::write(dir.join("new-data"),b"CHANGE").unwrap();
                assert_eq!(store.begin_identity_reset(&id,&command,"owner-a",false).await.unwrap_err().to_string(),"identity.dataChanged");
                let record = store.prepare_identity(&id,preview(uuid::Uuid::now_v7().to_string()),"owner-a").await.unwrap();
                let command = confirmation(&record);
                let competing = store.prepare_identity(&id,preview(uuid::Uuid::now_v7().to_string()),"owner-a").await.unwrap();
                store.begin_identity_reset(&id,&command,"owner-a",false).await.unwrap();
                assert_eq!(store.require_identity_ready(&id).await.unwrap_err().to_string(),"identity.resetIncomplete");
                let edit = fury_shared::profile_metadata::Edit {
                    expected: fury_shared::profile_metadata::Snapshot { status: String::new(), tags: vec!["keep".into()], notes: "Keep notes".into() },
                    changes: serde_json::from_value(json!({"notes":"CHANGED"})).unwrap(),
                };
                assert_eq!(store.patch_profile_metadata(&id, &edit).await.unwrap_err().to_string(), "identity.resetIncomplete");
                for change in [Change::Assign { profile_ids: vec![id.clone()], group_id: None }, Change::Delete { id: group_id }] {
                    assert_eq!(store.edit_profile_groups(None, &Edit {expected_revision: groups.revision, change}).await.unwrap_err().to_string(), "identity.resetIncomplete");
                }
                assert_eq!(store.begin_identity_reset(&id,&confirmation(&competing),"owner-a",false).await.unwrap_err().to_string(),"identity.resetIncomplete");
                assert_eq!(store.finish_identity_reset(&id,&command.operation_id,"owner-a").await.unwrap_err().to_string(),"identity.resetIncomplete");
                // A reopened store sees the durable barrier, not a process-local flag.
                let reopened=Store::open_for_tests(&root.join("store.db")).await.unwrap();
                assert!(reopened.require_identity_ready(&id).await.is_err());
                reopened.begin_identity_reset(&id,&command,"native",false).await.unwrap();
                for path in Store::identity_reset_paths(&id).unwrap() { Store::erase_identity_root(&path).unwrap(); }
                sqlx::raw_sql("CREATE TRIGGER reset_publish_failure BEFORE UPDATE ON profile_identity_operations BEGIN SELECT RAISE(ABORT,'fixture'); END;").execute(&store.pool).await.unwrap();
                assert!(reopened.finish_identity_reset(&id,&command.operation_id,"native").await.is_err());
                assert_eq!(store.profile(&id).await.unwrap().unwrap().fp_seed,701);
                assert!(store.local_value(&format!("cookie_pending:{id}")).await.unwrap().is_some());
                assert!(store.require_identity_ready(&id).await.is_err());
                sqlx::query("DROP TRIGGER reset_publish_failure").execute(&store.pool).await.unwrap();
                let result=reopened.finish_identity_reset(&id,&command.operation_id,"native").await.unwrap();
                assert_eq!(result.mode,Mode::Reset);
                assert!(store.local_value(&format!("cookie_pending:{id}")).await.unwrap().is_none());
                assert!(store.local_value("cookie_pending:other").await.unwrap().is_some());
                let saved=store.profile(&id).await.unwrap().unwrap();
                assert_eq!(saved.name,"Keep name");assert_eq!(saved.notes,"Keep notes");assert_ne!(saved.fp_seed,701);
                store.require_identity_ready(&id).await.unwrap();
                fs::create_dir_all(&dir).unwrap();fs::write(dir.join("new-login"),b"KEEP NEW DATA").unwrap();
                assert!(reopened.begin_identity_reset(&id,&command,"owner-a",false).await.unwrap().result.is_some());
                assert_eq!(fs::read(dir.join("new-login")).unwrap(),b"KEEP NEW DATA");
                reopened.close_for_tests().await;
            }
            }).catch_unwind().await;
            store.close_for_tests().await;drop(store);drop(home);root.close().await;
            if let Err(error) = result { std::panic::resume_unwind(error); }
        });
    }

    #[cfg(unix)]
    #[test]
    fn reset_does_not_follow_roots_or_nested_links_and_checks_native_browser_pid() {
        let _env = crate::ENV.lock().unwrap_or_else(|error| error.into_inner());
        let root = crate::tmp::TempDir::new("identity-reset-links");
        let _home = Home::set(&root);
        let id = uuid::Uuid::now_v7().to_string();
        let dir = crate::paths::profile_dir(&id);
        let outside = root.join("other-environment");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("data"), b"KEEP").unwrap();
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&outside, &dir).unwrap();
        assert_eq!(
            Store::erase_identity_root(&dir).unwrap_err().to_string(),
            "identity.dataUnsafe"
        );
        fs::remove_file(&dir).unwrap();
        fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("nested")).unwrap();
        std::os::unix::fs::symlink(
            format!("fixture-{}", std::process::id()),
            dir.join("SingletonLock"),
        )
        .unwrap();
        assert_eq!(
            Store::erase_identity_root(&dir).unwrap_err().to_string(),
            "identity.running"
        );
        fs::remove_file(dir.join("SingletonLock")).unwrap();
        std::os::unix::fs::symlink(outside.join("data"), dir.join(".parentlock")).unwrap();
        assert_eq!(
            Store::erase_identity_root(&dir).unwrap_err().to_string(),
            "identity.dataUnsafe"
        );
        fs::remove_file(dir.join(".parentlock")).unwrap();
        Store::erase_identity_root(&dir).unwrap();
        assert!(!dir.exists());
        assert_eq!(fs::read(outside.join("data")).unwrap(), b"KEEP");
    }
}
