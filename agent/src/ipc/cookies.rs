// SPDX-License-Identifier: AGPL-3.0-or-later
//! Cookie exchange through the ordinary lifecycle, with one operation owner.
use super::{Agent, Coded};
use serde_json::{json, Value};
use sha2::Digest;
use std::{sync::Arc, time::Duration};
pub(super) mod pending;

/// Ephemeral phases live in the existing profile lease, not another scheduler.
/// No Cookie values or retained results are recorded here.
#[derive(Clone, serde::Serialize)]
pub(super) struct Progress {
    request_id: String,
    stage: String,
    cancel_requested: bool,
    can_cancel: bool,
    #[serde(skip)]
    batched: bool,
    #[serde(skip)]
    actor: [u8; 32],
}

/// Bounded encrypted receipts contain no Cookie values, request bodies or
/// credentials. A restart recognises an interrupted request but never replays it.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Receipt {
    request_id: String,
    actor: [u8; 32],
    state: String,
}

pub(super) enum Exchange {
    Export,
    Import(Vec<Value>),
    Manage(crate::cookies::manage::Request),
}
impl Exchange {
    fn authority(&self) -> fury_shared::api::ProfileDataAction {
        use fury_shared::api::ProfileDataAction::*;
        match self {Self::Export=>CookiesExport,Self::Import(_)=>CookiesImport,Self::Manage(request)=>request.authority()}
    }
    fn batched(&self)->bool{matches!(self,Self::Manage(request) if request.batched())}
    fn receipt(&self) -> bool { !matches!(self,Self::Manage(request) if request.read_only()) }
}

impl Agent {
    async fn reserve_cookie_request(
        &self,
        id: &str,
        request: &str,
        actor: [u8;32],
    ) -> anyhow::Result<()> {
        let key = format!("cookie_operation:{id}");
        let mut history: Vec<Receipt> = self
            .store
            .local_value(&key)
            .await?
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        anyhow::ensure!(history.len() <= 20, "Cookie receipt history is invalid");
        if let Some(previous) = history
            .iter()
            .find(|previous| previous.request_id == request)
        {
            let code = if previous.state == "running" {
                "ck.outcomeUnknown"
            } else {
                "ck.alreadyHandled"
            };
            return Err(Coded {
                code,
                message: code.into(),
            }
            .into());
        }
        history.insert(
            0,
            Receipt {
                request_id: request.into(),
                actor,
                state: "running".into(),
            },
        );
        history.truncate(20);
        self.store
            .save_local_value(&key, Some(&serde_json::to_value(history)?))
            .await?;
        Ok(())
    }

    async fn finish_cookie_request(
        &self,
        id: &str,
        request: &str,
        state: &str,
    ) -> anyhow::Result<()> {
        let key = format!("cookie_operation:{id}");
        let mut history: Vec<Receipt> = self
            .store
            .local_value(&key)
            .await?
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        let entry = history
            .iter_mut()
            .find(|entry| entry.request_id == request)
            .ok_or_else(|| anyhow::anyhow!("missing Cookie operation receipt"))?;
        entry.state = state.into();
        self.store
            .save_local_value(&key, Some(&serde_json::to_value(history)?))
            .await?;
        Ok(())
    }
}

pub(super) fn actor_key(actor: Option<&crate::sync::Server>) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"fury-cookie-request-v1\0");
    if let Some(actor) = actor {
        hash.update(actor.url.trim_end_matches('/'));
        hash.update([0]);
        hash.update(&actor.token);
    }
    hash.finalize().into()
}

impl super::ProfileOperation {
    fn begin_cookie_exchange(&self) -> anyhow::Result<()> {
        // Cancellation and the irreversible-dispatch boundary use the same
        // mutex. A successful cancel cannot slip between the final check and
        // marking this protocol operation non-cancellable.
        let mut slot = self
            .control
            .cookie
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.cookie_cancelled()?;
        if let Some(progress) = slot.as_mut() {
            progress.stage = "exchanging".into();
            progress.can_cancel = progress.batched;
        }
        Ok(())
    }

    fn cookie_stage(&self, stage: &str, can_cancel: bool) {
        if let Some(progress) = self
            .control
            .cookie
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            progress.stage = stage.into();
            progress.can_cancel = can_cancel;
            progress.cancel_requested = self
                .control
                .cancel
                .load(std::sync::atomic::Ordering::SeqCst);
        }
    }
    fn cookie_cancelled(&self) -> anyhow::Result<()> {
        if self
            .control
            .cancel
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(Coded {
                code: "ck.cancelled",
                message: "ck.cancelled".into(),
            }
            .into());
        }
        Ok(())
    }
}

fn finish_exchange(
    result: anyhow::Result<Value>,
    cleanup: anyhow::Result<Value>,
) -> anyhow::Result<Value> {
    // A write may have applied even when close/team upload failed. Never return
    // an unconditional success or invite a blind repeat of the import.
    if cleanup
        .as_ref()
        .map_or(true, |value| value["forced"].as_bool() == Some(true))
    {
        return Err(Coded {
            code: "ck.cleanupFailed",
            message: "ck.cleanupFailed".into(),
        }
        .into());
    }
    result
}

impl Agent {
    pub(super) fn cookie_progress(
        &self,
        id: &str,
        request: &str,
        actor: Option<&crate::sync::Server>,
        cancel: bool,
    ) -> anyhow::Result<Value> {
        self.cookie_progress_as(id,request,actor_key(actor),cancel)
    }

    fn cookie_progress_as(&self,id:&str,request:&str,actor:[u8;32],cancel:bool)->anyhow::Result<Value> {
        let control = self
            .profile_operations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned();
        let Some(control) = control else {
            return Ok(json!({"active":false}));
        };
        let mut slot = control.cookie.lock().unwrap_or_else(|e| e.into_inner());
        let Some(progress) = slot
            .as_mut()
            .filter(|p| p.request_id == request && p.actor == actor)
        else {
            return Ok(json!({"active":false}));
        };
        if cancel && progress.can_cancel {
            control
                .cancel
                .store(true, std::sync::atomic::Ordering::SeqCst);
            progress.cancel_requested = true;
        }
        Ok(json!({"active":true,"operation":progress}))
    }

    pub(super) async fn profile_data_authority(
        &self,
        id: &str,
        action: fury_shared::api::ProfileDataAction,
        actor: Option<&crate::sync::Server>,
    ) -> anyhow::Result<()> {
        let team = {
            let running = self.running.lock().await;
            match running.get(id) {
                Some(entry) if entry.server.is_some() => {
                    let original = &entry.server.as_ref().unwrap().0;
                    let server = actor
                        .filter(|actor| {
                            actor.url.trim_end_matches('/') == original.url.trim_end_matches('/')
                        })
                        .ok_or_else(|| Coded {
                            code: "ck.accessChanged",
                            message: "ck.accessChanged".into(),
                        })?
                        .clone();
                    let token = entry.lock_token.clone().ok_or_else(|| Coded {
                        code: "ck.accessChanged",
                        message: "ck.accessChanged".into(),
                    })?;
                    Some((server, token))
                }
                _ if actor.is_some() => {
                    return Err(Coded {
                        code: "ck.accessChanged",
                        message: "ck.accessChanged".into(),
                    }
                    .into())
                }
                _ => None,
            }
        };
        if let Some((server, token)) = team {
            server
                .require_data_access(id, &token, action)
                .await
                .map_err(|error| {
                    let code = match error {
                        crate::sync::DataAccessError::Changed => "ck.accessChanged",
                        crate::sync::DataAccessError::Unavailable => "ck.accessUnavailable",
                    };
                    Coded {
                        code,
                        message: code.into(),
                    }
                })?;
        }
        Ok(())
    }

    pub(super) async fn exchange_cookies(
        self: Arc<Self>,
        id: String,
        incoming: Exchange,
        actor: Option<crate::sync::Server>,
        request: String,
        api: Option<crate::http::ApiAccess>,
        start_if_closed: bool,
    ) -> anyhow::Result<Value> {
        let operation = self.profile_operation(&id).await?;
        let receipt = incoming.receipt();
        let batched=incoming.batched();
        let owner=api.as_ref().map_or_else(||actor_key(actor.as_ref()),crate::http::ApiAccess::owner);
        if receipt { self.reserve_cookie_request(&id,&request,owner).await?; }
        *operation
            .control
            .cookie
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Progress {
            request_id: request.clone(),
            stage: "preparing".into(),
            cancel_requested: false,
            can_cancel: true,
            actor: owner,
            batched,
        });
        let action = incoming.authority();
        let mut opened_here = false;
        let result = async {
            if api.is_some() {self.cookie_authority(&id,action,actor.as_ref(),api.as_ref()).await?;}
            operation.cookie_cancelled()?;
            let open = {
                let running = self.running.lock().await;
                match running.get(&id) {
                    Some(entry) => Some(entry.ws_endpoint.clone().ok_or_else(|| Coded {
                        code: "ck.debugRequired", message: "ck.debugRequired".into()
                    })?),
                    None => None,
                }
            };
            let ws = match open {
                Some(ws) => ws,
                None => {
                    if !start_if_closed {return Err(Coded{code:"api.startRequired",message:"api.startRequired".into()}.into());}
                    if actor.is_some() { return Err(Coded { code: "ck.debugRequired", message: "ck.debugRequired".into() }.into()); }
                    operation.cookie_stage("starting",true);
                    let launched = self.launch_with_operation(&id, None, None, None, None, true, false, false, false, &operation).await?;
                    // Set ownership before parsing the endpoint: even a missing
                    // endpoint must take the ordinary close/push path.
                    opened_here = true;
                    launched.get("ws_endpoint").and_then(Value::as_str)
                        .ok_or_else(|| Coded { code: "ck.debugRequired", message: "ck.debugRequired".into() })?
                        .to_owned()
                }
            };
            let snapshot_scope={
                let running=self.running.lock().await;let entry=running.get(&id).ok_or_else(||Coded{code:"ck.changed",message:"ck.changed".into()})?;
                let capability=entry.health.as_ref().map(|health|json!({"engine":health.expected["engine"],"major":health.expected["engine_major"],"clientHints":health.expected["clientHints"]})).unwrap_or(Value::Null);
                format!("{}:{:x}:{:x}",id,sha2::Sha256::digest(serde_json::to_vec(&capability)?),sha2::Sha256::digest(owner))
            };
            operation.cookie_cancelled()?;
            operation.cookie_stage("authorizing",true);
            self.cookie_authority(&id, action, actor.as_ref(),api.as_ref()).await?;
            // Once a protocol write is dispatched it is not a reversible
            // cancellation point. Report its actual result, then close normally.
            if !batched {operation.begin_cookie_exchange()?;}
            let exchange = async {
                match incoming {
                    Exchange::Import(cookies) => crate::cookies::import(&ws, &cookies).await.map(|r|
                        json!({"imported":r.accepted,"session_only":r.session_only,"skipped":r.skipped})),
                    Exchange::Export => crate::cookies::export(&ws).await.map(|rows| json!({"cookies":rows,
                        "scope":if crate::bidi::is_endpoint(&ws){"default_partition"}else{"profile"},
                        "complete":!crate::bidi::is_endpoint(&ws)})),
                    Exchange::Manage(request) if batched => {
                        crate::cookies::manage::run(&ws,&id,&snapshot_scope,self.store.vault(),request,|dispatch| {let operation=&operation;let actor=&actor;let api=&api;let id=&id;let agent=self.as_ref();async move {
                            agent.cookie_authority(&id,action,actor.as_ref(),api.as_ref()).await?;
                            if dispatch {operation.begin_cookie_exchange()?;}else{operation.cookie_stage("exchanging",true);operation.cookie_cancelled()?;}
                            Ok(())
                        }}).await
                    },
                    Exchange::Manage(request) => crate::cookies::manage::run(&ws,
                        &id,&snapshot_scope,self.store.vault(),request,
                        |_|self.cookie_authority(&id,action,actor.as_ref(),api.as_ref())).await,
                }
            };
            let result = tokio::time::timeout(Duration::from_secs(if batched{300}else{30}), exchange).await
                .map_err(|_| Coded { code: "ck.outcomeUnknown", message: "ck.outcomeUnknown".into() })??;
            // Do not return exported secrets after an in-flight revocation.
            // Import may have applied: the coded error tells the operator to
            // inspect current state rather than repeating the write blindly.
            operation.cookie_stage("confirming",false);
            if !batched || !receipt {self.cookie_authority(&id, action, actor.as_ref(),api.as_ref()).await?;}
            Ok(result)
        }.await;
        operation.cookie_stage("finishing", false);
        let cleanup = if opened_here {
            self.stop_with_operation(&id, &operation).await
        } else {
            Ok(json!({"stopped":false}))
        };
        let result = finish_exchange(result, cleanup);
        let state = match &result {
            Ok(value) if value.get("state").is_none_or(|state|state=="applied")=>"complete",
            Err(error) if error.downcast_ref::<Coded>().is_some_and(|error|error.code=="ck.cancelled")=>"cancelled",
            _=>"needs_review",
        };
        if receipt { self.finish_cookie_request(&id, &request, state)
            .await
            .map_err(|_| Coded {
                code: "ck.outcomeUnknown",
                message: "ck.outcomeUnknown".into(),
            })?; }
        result.map_err(super::core_error)
    }

    async fn cookie_authority(&self,id:&str,action:fury_shared::api::ProfileDataAction,actor:Option<&crate::sync::Server>,api:Option<&crate::http::ApiAccess>)->anyhow::Result<()> {
        if let Some(access)=api {access.check(self).await?;self.api_require_local_profile(id).await?;}
        self.profile_data_authority(id,action,actor).await
    }

    pub(crate) async fn api_cookie_command(self:&Arc<Self>,id:String,request:crate::cookies::manage::Request,request_id:String,start:bool,access:crate::http::ApiAccess)->anyhow::Result<Value> {
        access.check(self).await?;
        self.api_require_local_profile(&id).await?;
        tokio::spawn(Arc::clone(self).exchange_cookies(id,Exchange::Manage(request),None,request_id,Some(access),start)).await
            .map_err(|_|Coded{code:"ck.outcomeUnknown",message:"ck.outcomeUnknown".into()})?
    }

    pub(crate) async fn api_cookie_progress(&self,id:&str,request:&str,cancel:bool,access:&crate::http::ApiAccess)->anyhow::Result<Value> {
        access.check(self).await?;
        self.api_require_local_profile(id).await?;
        self.cookie_progress_as(id,request,access.owner(),cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::super::ProfileOperation;
    use super::*;

    #[test]
    fn bulk_reservations_are_deduplicated_and_all_or_nothing() {
        let registry = Default::default();
        let held = ProfileOperation::require(&registry, "busy").unwrap();
        assert!(
            ProfileOperation::require_many(&registry, &["free".into(), "busy".into()]).is_err()
        );
        assert!(
            ProfileOperation::require(&registry, "free").is_ok(),
            "A failed batch must not strand its earlier members"
        );
        drop(held);
        let batch = ProfileOperation::require_many(
            &registry,
            &["busy".into(), "free".into(), "free".into()],
        )
        .unwrap();
        assert_eq!(batch.len(), 2);
        assert!(ProfileOperation::require(&registry, "busy").is_err());
        drop(batch);
        assert!(ProfileOperation::require(&registry, "busy").is_ok());
    }

    #[test]
    fn accepted_cancel_and_protocol_dispatch_have_one_atomic_boundary() {
        use std::sync::{atomic::Ordering, Barrier};
        for _ in 0..50 {
            let registry = Default::default();
            let operation = ProfileOperation::require(&registry, "p1").unwrap();
            *operation.control.cookie.lock().unwrap() = Some(Progress {
                batched:false,
                request_id: "fixture".into(),
                stage: "authorizing".into(),
                can_cancel: true,
                cancel_requested: false,
                actor: [0; 32],
            });
            let barrier = Barrier::new(2);
            std::thread::scope(|scope| {
                let cancel = scope.spawn(|| {
                    barrier.wait();
                    let mut slot = operation.control.cookie.lock().unwrap();
                    let progress = slot.as_mut().unwrap();
                    if progress.can_cancel {
                        operation.control.cancel.store(true, Ordering::SeqCst);
                        progress.cancel_requested = true;
                        true
                    } else {
                        false
                    }
                });
                barrier.wait();
                let dispatched = operation.begin_cookie_exchange().is_ok();
                let accepted = cancel.join().unwrap();
                assert!(
                    !(dispatched && accepted),
                    "An accepted cancellation must precede and prevent dispatch"
                );
            });
        }
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn backup_and_profile_operations_share_the_original_exclusion_gate() {
        let _env = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("cookie-backup-fence");
        let previous = std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME", &*home);
        let agent = Agent::new().await.unwrap();
        let request = crate::backup::Request {
            request_id: uuid::Uuid::now_v7().to_string(),
            operation: crate::backup::Operation::Verify {
                path: "fixture".into(),
                password: "fixture-password".into(),
            },
        };
        agent.backup_jobs.begin(&request, &agent.store).await.unwrap();
        let error = match agent.profile_operation("p1").await {
            Ok(_) => panic!("backup must exclude profile mutation"),
            Err(error) => error,
        };
        assert_eq!(
            error.downcast_ref::<Coded>().unwrap().code,
            "backup.alreadyRunning"
        );
        agent
            .backup_jobs
            .finish(&request.request_id, Err(anyhow::anyhow!("fixture ended")));
        let operation = agent.profile_operation("p1").await.unwrap();
        let actor = crate::sync::Server {
            url: "https://fixture.invalid".into(),
            token: "fixture-session".into(),
        };
        *operation.control.cookie.lock().unwrap() = Some(Progress {
            batched:false,
            request_id: "fixture-request".into(),
            stage: "starting".into(),
            cancel_requested: false,
            can_cancel: true,
            actor: actor_key(Some(&actor)),
        });
        assert_eq!(
            agent
                .cookie_progress("p1", "old-request", Some(&actor), true)
                .unwrap()["active"],
            false
        );
        assert_eq!(
            agent
                .cookie_progress("p1", "fixture-request", None, true)
                .unwrap()["active"],
            false,
            "Another actor cannot observe/cancel the operation"
        );
        assert!(operation.cookie_cancelled().is_ok());
        let status = agent
            .cookie_progress("p1", "fixture-request", Some(&actor), false)
            .unwrap();
        assert!(!status.to_string().contains("fixture-session"));
        assert_eq!(
            agent
                .cookie_progress("p1", "fixture-request", Some(&actor), true)
                .unwrap()["operation"]["cancel_requested"],
            true
        );
        assert_eq!(
            operation
                .cookie_cancelled()
                .unwrap_err()
                .downcast_ref::<Coded>()
                .unwrap()
                .code,
            "ck.cancelled"
        );
        assert!(
            !agent.idle().await,
            "An owned data operation protects against idle Agent shutdown"
        );
        drop(operation);
        assert_eq!(
            agent
                .cookie_progress("p1", "fixture-request", Some(&actor), true)
                .unwrap()["active"],
            false
        );
        assert!(agent.profile_operation("p1").await.is_ok());
        agent
            .reserve_cookie_request("p1", "completed-request", actor_key(Some(&actor)))
            .await
            .unwrap();
        assert_eq!(
            agent
                .reserve_cookie_request("p1", "completed-request", actor_key(Some(&actor)))
                .await
                .unwrap_err()
                .downcast_ref::<Coded>()
                .unwrap()
                .code,
            "ck.outcomeUnknown"
        );
        agent
            .finish_cookie_request("p1", "completed-request", "complete")
            .await
            .unwrap();
        assert_eq!(
            agent
                .reserve_cookie_request("p1", "completed-request", actor_key(Some(&actor)))
                .await
                .unwrap_err()
                .downcast_ref::<Coded>()
                .unwrap()
                .code,
            "ck.alreadyHandled"
        );
        agent
            .reserve_cookie_request("p1", "restart-request", actor_key(Some(&actor)))
            .await
            .unwrap();
        agent.store.close_for_tests().await;
        let reopened = Agent::new().await.unwrap();
        assert_eq!(
            reopened
                .reserve_cookie_request("p1", "restart-request", actor_key(Some(&actor)))
                .await
                .unwrap_err()
                .downcast_ref::<Coded>()
                .unwrap()
                .code,
            "ck.outcomeUnknown",
            "Restart never replays an in-flight write"
        );
        let stored = reopened
            .store
            .local_value("cookie_operation:p1")
            .await
            .unwrap()
            .unwrap()
            .to_string();
        assert!(!stored.contains("fixture-session"));
        reopened.store.close_for_tests().await;
        match previous {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        }
    }

    #[test]
    fn cleanup_failure_never_reports_a_successful_exchange() {
        for result in [
            Ok(json!({"imported":1})),
            Err(anyhow::anyhow!("fixture exchange failed")),
        ] {
            let error = finish_exchange(result, Err(anyhow::anyhow!("fixture close/push failed")))
                .unwrap_err();
            assert_eq!(
                error.downcast_ref::<Coded>().unwrap().code,
                "ck.cleanupFailed"
            );
        }
        assert_eq!(
            finish_exchange(
                Ok(json!({"imported":1})),
                Ok(json!({"stopped":true,"forced":true}))
            )
            .unwrap_err()
            .downcast_ref::<Coded>()
            .unwrap()
            .code,
            "ck.cleanupFailed"
        );
        assert_eq!(
            finish_exchange(Ok(json!({"cookies":[]})), Ok(json!({"stopped":true}))).unwrap(),
            json!({"cookies":[]})
        );
        assert_eq!(
            finish_exchange(
                Err(anyhow::anyhow!("fixture exchange failed")),
                Ok(json!({"stopped":true}))
            )
            .unwrap_err()
            .to_string(),
            "fixture exchange failed"
        );
    }

    #[tokio::test]
    async fn a_cancelled_waiter_does_not_drop_the_worker_or_profile_lease() {
        let registry = Default::default();
        let operation = ProfileOperation::require(&registry, "p1").unwrap();
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let (finished, result) = tokio::sync::oneshot::channel();
        let worker = tokio::spawn(async move {
            let _ = released.await;
            drop(operation);
            let _ = finished.send(());
        });
        let waiter = tokio::spawn(async move { worker.await });
        waiter.abort();
        assert!(ProfileOperation::require(&registry, "p1").is_err());
        assert!(
            ProfileOperation::require(&registry, "other").is_ok(),
            "Unrelated environments remain independent"
        );
        release.send(()).unwrap();
        result.await.unwrap();
        assert!(ProfileOperation::require(&registry, "p1").is_ok());
    }
    #[test]
    fn batched_cancel_acknowledges_inflight_batch_without_dispatching_another(){
        let registry=Default::default();let operation=ProfileOperation::require(&registry,"batch").unwrap();
        *operation.control.cookie.lock().unwrap()=Some(Progress{request_id:"id".into(),stage:"preparing".into(),cancel_requested:false,can_cancel:true,batched:true,actor:[0;32]});
        operation.begin_cookie_exchange().unwrap();assert!(operation.control.cookie.lock().unwrap().as_ref().unwrap().can_cancel);
        operation.control.cancel.store(true,std::sync::atomic::Ordering::SeqCst);
        assert!(operation.begin_cookie_exchange().is_err(),"The next write is fenced; current readback is not cancelled");
    }

}
