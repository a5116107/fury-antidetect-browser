// SPDX-License-Identifier: AGPL-3.0-or-later
//! Native local-only backup jobs; no HTTP route or team permission expansion.
use super::*;
use crate::backup::{Operation, Request as BackupRequest, Status as BackupStatus};

impl Agent {
    pub(super) async fn backup_status(&self) -> anyhow::Result<serde_json::Value> {
        let _gate = self.backup_lock.lock().await;
        self.recover_backup().await?;
        self.backup_jobs.status_value(&self.store).await
    }

    async fn recover_backup(&self) -> anyhow::Result<()> {
        if self.backup_jobs.status().id.is_none() {
            if let Some(saved) = self.store.local_value("backup_status").await? {
                self.backup_jobs.recover(serde_json::from_value::<BackupStatus>(saved)?);
            }
        }
        Ok(())
    }

    pub(super) async fn start_backup(&self, request: BackupRequest) -> anyhow::Result<serde_json::Value> {
        if self.devices.active().await{return Err(Coded{code:"device.closeFirst",message:"device.closeFirst".into()}.into());}
        // Recovery and durable status transitions share one gate. A new job
        // must not overtake the previous worker's final SQLite write.
        let _gate = self.backup_lock.lock().await;
        self.recover_backup().await?;
        let agent = self.me.get().and_then(|weak| weak.upgrade()).ok_or_else(|| anyhow::anyhow!("backup.failed"))?;
        let (status, cancel) = self.backup_jobs.begin(&request, &self.store).await?;
        let Some(cancel) = cancel else { return Ok(status); };
        let id = request.request_id;
        tokio::spawn(async move {
            use futures_util::FutureExt;
            let result = std::panic::AssertUnwindSafe(async {
                match request.operation {
                    Operation::Create { directory, password, ui } => {
                        let _route = agent.route_lock.try_write().map_err(|_|anyhow::anyhow!("backup.environmentsOpen"))?;
                        {
                            let mut running = agent.running.lock().await;
                            anyhow::ensure!(running.values_mut().all(|entry| matches!(entry.child.try_wait(), Ok(Some(_)))), "backup.environmentsOpen");
                        }
                        anyhow::ensure!(agent.profile_operations.lock().unwrap_or_else(|e|e.into_inner()).is_empty(), "backup.environmentsOpen");
                        agent.backup_jobs.stage(&id, "securing");
                        let material = tokio::task::spawn_blocking(move || crate::backup::KeyMaterial::derive(&password)).await??;
                        agent.backup_jobs.stage(&id, "creating");
                        let summary = crate::backup::create(&agent.store, &paths::data_dir(), std::path::Path::new(&directory),
                            &material, ui, crate::backup::DEFAULT_LIMIT, cancel).await?;
                        crate::backup::published_result(&agent.store, summary).await
                    }
                    Operation::Verify { path, password } => {
                        agent.backup_jobs.stage(&id, "verifying");
                        let summary = tokio::task::spawn_blocking(move || crate::backup::verify(std::path::Path::new(&path), &password, &cancel)).await??;
                        Ok(serde_json::to_value(summary)?)
                    }
                    Operation::Restore { path, password, target } => {
                        let target = std::path::PathBuf::from(target);
                        let home = paths::data_dir().canonicalize()?;
                        let parent = target.parent().ok_or_else(|| anyhow::anyhow!("backup.directoryInvalid"))?.canonicalize()?;
                        anyhow::ensure!(!parent.starts_with(&home), "backup.directoryInvalid");
                        agent.backup_jobs.stage(&id, "restoring");
                        let restored = crate::backup::restore(std::path::Path::new(&path), &password, &target, agent.store.vault(), &cancel).await?;
                        Ok(serde_json::to_value(restored)?)
                    }
                }
            }).catch_unwind().await.unwrap_or_else(|_| Err(anyhow::anyhow!("backup.failed")));
            let _gate = agent.backup_lock.lock().await;
            agent.backup_jobs.finish(&id, result);
            let saved = agent.backup_jobs.status_value(&agent.store).await;
            if !matches!(saved, Ok(ref value) if value.get("status_saved").is_none()) {
                tracing::warn!("backup completion status was not persisted; the existing archive was not changed");
            }
        });
        Ok(status)
    }
}
