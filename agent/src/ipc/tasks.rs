// SPDX-License-Identifier: AGPL-3.0-or-later
//! Dispatches the existing durable schedule through ordinary launch/health/warm paths.
use super::Agent;
use crate::farm::{Action, Outcome, Start};
use std::{sync::Arc, time::Duration};

impl Agent {
    pub fn start_farming(self: &Arc<Self>) {
        let me = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                let Some(agent) = me.upgrade() else { return };
                let open = agent.open_ids().await;
                let starts = {
                    let mut rng = <rand::rngs::StdRng as rand::SeedableRng>::from_entropy();
                    agent
                        .farms
                        .lock()
                        .await
                        .step(chrono::Utc::now(), &open, &mut rng)
                };
                for work in starts {
                    let owner = Arc::clone(&agent);
                    tokio::spawn(async move {
                        let _ = owner.begin_task(work).await;
                    });
                }
            }
        });
    }

    pub(super) async fn begin_task(&self, work: Start) -> anyhow::Result<()> {
        let owner = self
            .me
            .get()
            .and_then(|w| w.upgrade())
            .ok_or_else(|| anyhow::anyhow!("task.unavailable"))?;
        // The persisted claim is the only source of the action and parameters.
        let id = work.plan.farm_id.clone().unwrap_or_default();
        let run = work.plan.run_id.clone().unwrap_or_default();
        if !self.farms.lock().await.active(&id, &work.profile_id, &run) {
            let owns = self
                .running
                .lock()
                .await
                .get(&work.profile_id)
                .is_some_and(|r| r.task_run.as_deref() == Some(run.as_str()));
            let cleanup = if owns {
                self.stop(&work.profile_id).await.is_ok()
            } else {
                true
            };
            self.farms.lock().await.finish(
                &id,
                &work.profile_id,
                &run,
                if cleanup {
                    Outcome::Cancelled
                } else {
                    Outcome::Failed {
                        error: "task.cleanup".into(),
                    }
                },
                now(),
            )?;
            return Ok(());
        }
        if !self.farms.lock().await.begin(&id, &work.profile_id, &run)? {
            return Ok(());
        }
        tokio::spawn(async move {
            owner.execute_task(work).await;
        });
        Ok(())
    }

    async fn execute_task(self: Arc<Self>, mut work: Start) {
        if let Some(invocation)=&work.workflow {
            match invocation.resolve(&self.store).await {
                Ok(resolved)=>work.workflow=Some(resolved),
                Err(_)=>{
                    let _=self.farms.lock().await.fail(work.plan.farm_id.as_deref().unwrap_or(""),&work.profile_id,work.plan.run_id.as_deref().unwrap_or(""),"wf.version");return;
                }
            }
        }
        let (id, run, pid) = (
            work.plan.farm_id.as_deref().unwrap_or(""),
            work.plan.run_id.as_deref().unwrap_or(""),
            work.profile_id.as_str(),
        );
        // A claim may be cancelled while it was queued on the executor.
        if !self.farms.lock().await.active(id, pid, run) {
            let _ = self
                .farms
                .lock()
                .await
                .finish(id, pid, run, Outcome::Cancelled, now());
            return;
        }
        let workflow_vars=if let Some(invocation)=&work.workflow {
            let prepared=async {
                invocation.check()?;
                let _guard=self.workflow_lock.lock().await;
                crate::workflow::Library::load(&self.store).await?.variables(invocation)
            }.await;
            match prepared {
                Ok(vars)=>Some(vars),
                Err(problem)=>{
                    let code=problem.downcast_ref::<crate::ipc::Coded>().map(|e|e.code).unwrap_or("wf.storage");
                    let _=self.farms.lock().await.fail(id,pid,run,code);return;
                }
            }
        }else{None};
        let already_open = self.running.lock().await.contains_key(pid);
        if already_open {
            if self
                .running
                .lock()
                .await
                .get(pid)
                .and_then(|r| r.task_run.as_deref())
                != Some(run)
            {
                let _ = self.farms.lock().await.fail(id, pid, run, "task.occupied");
                return;
            }
        } else {
            match self.launch(pid, None, None, None, None, true, false, false).await {
                Ok(result) => {
                    if let Some(r) = self
                        .running
                        .lock()
                        .await
                        .get_mut(pid)
                        .filter(|r| result["pid"].as_u64() == Some(r.child.id() as u64))
                    {
                        r.task_run = Some(run.into());
                    }
                }
                Err(_) => {
                    let _ = self.farms.lock().await.fail(id, pid, run, "task.launch");
                    return;
                }
            }
        }
        if !self.farms.lock().await.active(id, pid, run) {
            let cleanup = self.stop(pid).await.is_ok();
            let out = if cleanup {
                Outcome::Cancelled
            } else {
                Outcome::Failed {
                    error: "task.cleanup".into(),
                }
            };
            let _ = self.farms.lock().await.finish(id, pid, run, out, now());
            return;
        }
        let running = self.running.lock().await;
        let entry = running.get(pid);
        let ws = entry.and_then(|r| r.ws_endpoint.clone());
        let snapshot = entry.and_then(|r| r.health.clone());
        drop(running);
        if self.farms.lock().await.phase(id, run, "execute").is_err() {
            let _ = self.stop(pid).await;
            return;
        }
        if work.action == Action::Warm {
            let result = match ws {
                Some(ws) => {
                    self.start_warm(pid, &work.name, &ws, work.plan.clone())
                        .await
                }
                None => Err(anyhow::anyhow!("task.port")),
            };
            if result.is_err() {
                let cleanup = self.stop(pid).await.is_ok();
                let _ = self.farms.lock().await.fail(
                    id,
                    pid,
                    run,
                    if cleanup {
                        "task.execute"
                    } else {
                        "task.cleanup"
                    },
                );
            }
            return;
        }
        let outcome = if work.action==Action::Workflow {
            if let (Some(invocation),Some(ws),Some(vars))=(work.workflow,ws,workflow_vars) {
                self.workflows.execute(self.store.clone(),self.farms.clone(),id,run,pid,invocation,&ws,vars).await
            }else{Outcome::Failed{error:"wf.browser".into()}}
        } else if let (Some(snapshot), Some(ws)) = (snapshot, ws) {
            match self
                .health
                .start(self.store.clone(), snapshot.clone(), ws)
                .await
            {
                Ok(report) => {
                    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
                    loop {
                        if !self.farms.lock().await.active(id, pid, run) {
                            self.health.cancel(&snapshot.key, Some(&report.id)).await;
                        }
                        if let Some(current) = self
                            .health
                            .current(&snapshot.key)
                            .await
                            .filter(|r| r.id == report.id)
                        {
                            if current.state != "running" {
                                break if current.state == "cancelled" {
                                    Outcome::Cancelled
                                } else if current.state == "complete" {
                                    Outcome::Done {
                                        sites: current.checks.len(),
                                        cookies: 0,
                                    }
                                } else {
                                    Outcome::Failed {
                                        error: "task.health".into(),
                                    }
                                };
                            }
                        }
                        if tokio::time::Instant::now() > deadline {
                            self.health.cancel(&snapshot.key, Some(&report.id)).await;
                            break Outcome::Failed {
                                error: "task.health".into(),
                            };
                        }
                        tokio::time::sleep(Duration::from_millis(150)).await;
                    }
                }
                Err(_) => Outcome::Failed {
                    error: "task.health".into(),
                },
            }
        } else {
            Outcome::Failed {
                error: "task.port".into(),
            }
        };
        let _ = self.farms.lock().await.phase(id, run, "close");
        let outcome = if work.plan.close_after
            || matches!(outcome, Outcome::Cancelled | Outcome::Failed { .. })
        {
            if self.stop(pid).await.is_ok() {
                outcome
            } else {
                Outcome::Failed {
                    error: "task.cleanup".into(),
                }
            }
        } else {
            outcome
        };
        let _ = self.farms.lock().await.finish(id, pid, run, outcome, now());
        if self.cleanup_workflow_records().await.is_err() {
            tracing::warn!("Workflow record reclamation did not complete");
        }
    }
}
fn now() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}
