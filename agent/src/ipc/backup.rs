// SPDX-License-Identifier: AGPL-3.0-or-later
//! Native local-only backup jobs; no HTTP route or team permission expansion.
use super::*;
use crate::backup::{Operation, Request as BackupRequest, Status as BackupStatus};

impl Agent {
    pub(super) async fn backup_status(&self) -> anyhow::Result<serde_json::Value> {
        let _gate = self.backup_lock.lock().await;
        self.recover_backup().await?;
        Ok(serde_json::to_value(self.backup_jobs.status())?)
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
        let password = match &request.operation {
            Operation::Create { password, .. } | Operation::Verify { password, .. } | Operation::Restore { password, .. } => password,
        };
        anyhow::ensure!(password.len() <= 4096, "backup.requestInvalid");
        let agent = self.me.get().and_then(|weak| weak.upgrade()).ok_or_else(|| anyhow::anyhow!("backup.failed"))?;
        let Some(cancel) = self.backup_jobs.begin(&request)? else {
            return Ok(serde_json::to_value(self.backup_jobs.status())?);
        };
        let id = request.request_id;
        let status = serde_json::to_value(self.backup_jobs.status())?;
        if let Err(error) = self.store.save_local_value("backup_status", Some(&status)).await {
            self.backup_jobs.finish(&id, Err(error));
            anyhow::bail!("backup.unlockVault");
        }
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
                        let mut history: Vec<crate::backup::Summary> = agent.store.local_value("backup_history").await?
                            .map(serde_json::from_value).transpose()?.unwrap_or_default();
                        history.insert(0, summary.clone());
                        history.truncate(1000);
                        agent.store.save_local_value("backup_history", Some(&serde_json::to_value(history)?)).await?;
                        Ok(serde_json::to_value(summary)?)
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
            let status = agent.backup_jobs.finish(&id, result);
            if agent.store.save_local_value("backup_status", serde_json::to_value(status).ok().as_ref()).await.is_err() {
                tracing::warn!("backup completion status was not persisted; the existing archive was not changed");
            }
        });
        Ok(status)
    }
}
