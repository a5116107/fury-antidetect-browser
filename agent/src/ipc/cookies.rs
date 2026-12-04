// SPDX-License-Identifier: AGPL-3.0-or-later
//! Cookie exchange through the ordinary lifecycle, with one operation owner.
use super::{Agent, Coded};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

fn finish_exchange(
    result: anyhow::Result<Value>,
    cleanup: anyhow::Result<Value>,
) -> anyhow::Result<Value> {
    // A write may have applied even when close/team upload failed. Never return
    // an unconditional success or invite a blind repeat of the import.
    if cleanup.is_err() {
        return Err(Coded {
            code: "ck.cleanupFailed",
            message: "ck.cleanupFailed".into(),
        }
        .into());
    }
    result
}

impl Agent {
    pub(super) async fn exchange_cookies(
        self: Arc<Self>,
        id: String,
        incoming: Option<Vec<Value>>,
    ) -> anyhow::Result<Value> {
        let operation = self.profile_operation(&id).await?;
        let mut opened_here = false;
        let result = async {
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
                    let launched = self.launch_with_operation(&id, None, None, None, None, true, false, false, &operation).await?;
                    // Set ownership before parsing the endpoint: even a missing
                    // endpoint must take the ordinary close/push path.
                    opened_here = true;
                    launched.get("ws_endpoint").and_then(Value::as_str)
                        .ok_or_else(|| Coded { code: "ck.debugRequired", message: "ck.debugRequired".into() })?
                        .to_owned()
                }
            };
            let exchange = async {
                match incoming {
                    Some(cookies) => crate::cookies::import(&ws, &cookies).await.map(|r|
                        json!({"imported":r.accepted,"session_only":r.session_only,"skipped":r.skipped})),
                    None => crate::cookies::export(&ws).await.map(|rows| json!({"cookies":rows})),
                }
            };
            tokio::time::timeout(Duration::from_secs(30), exchange).await
                .map_err(|_| Coded { code: "ck.outcomeUnknown", message: "ck.outcomeUnknown".into() })?
        }.await;
        let cleanup = if opened_here {
            self.stop_with_operation(&id, &operation).await
        } else {
            Ok(json!({"stopped":false}))
        };
        finish_exchange(result, cleanup)
    }
}

#[cfg(test)]
mod tests {
    use super::super::ProfileOperation;
    use super::*;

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
        agent.backup_jobs.begin(&request).unwrap();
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
        assert!(
            !agent.idle().await,
            "An owned data operation protects against idle Agent shutdown"
        );
        drop(operation);
        assert!(agent.profile_operation("p1").await.is_ok());
        agent.store.close_for_tests().await;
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
}
