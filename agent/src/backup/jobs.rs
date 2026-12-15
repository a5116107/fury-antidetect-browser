// SPDX-License-Identifier: AGPL-3.0-or-later
//! One local backup/recovery operation, including idempotency and cancellation.
use super::*;

#[derive(Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Create { directory: String, password: String, #[serde(default)] ui: BTreeMap<String, String> },
    Verify { path: String, password: String },
    Restore { path: String, password: String, target: String },
}

impl Operation {
    pub fn name(&self) -> &'static str {
        match self { Self::Create { .. } => "create", Self::Verify { .. } => "verify", Self::Restore { .. } => "restore" }
    }
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Request {
    pub request_id: String,
    #[serde(flatten)]
    pub operation: Operation,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Status {
    pub id: Option<String>,
    pub operation: Option<String>,
    pub state: String,
    pub stage: String,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
}

impl Default for Status {
    fn default() -> Self {
        Self { id: None, operation: None, state: "idle".into(), stage: "idle".into(), result: None, error: None }
    }
}

impl Status {
    pub fn running(&self) -> bool { matches!(self.state.as_str(), "running" | "cancelling") }
}

#[derive(Default)]
struct Slot {
    status: Status,
    pending_save: bool,
    fingerprint: Option<[u8; 32]>,
    cancellation: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct Jobs(std::sync::Mutex<Slot>);

struct Reservation<'a> {
    jobs: &'a Jobs,
    previous: Option<Slot>,
    cancellation: Arc<AtomicBool>,
}

impl Reservation<'_> {
    fn accept(mut self) -> Arc<AtomicBool> {
        self.previous = None;
        self.cancellation.clone()
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.take() {
            *self.jobs.0.lock().unwrap_or_else(|e| e.into_inner()) = previous;
        }
    }
}

impl Jobs {
    pub fn status(&self) -> Status { self.0.lock().unwrap_or_else(|e| e.into_inner()).status.clone() }
    pub fn running(&self) -> bool { self.0.lock().unwrap_or_else(|e| e.into_inner()).status.running() }

    pub fn recover(&self, mut status: Status) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.status.id.is_some() { return; }
        if status.running() {
            status.state = "interrupted".into(); status.stage = "interrupted".into();
            status.error = Some("backup.interrupted".into()); status.result = None;
        }
        slot.status = status;
    }

    /// None means the exact request was already accepted. Sensitive request
    /// fingerprints stay in memory only and are never serialized as status.
    fn reserve(&self, request: &Request) -> Result<Option<Reservation<'_>>> {
        ensure!(uuid::Uuid::parse_str(&request.request_id).is_ok(), "backup.requestInvalid");
        let (password, destination) = match &request.operation {
            Operation::Create { directory, password, .. } => (password, Some(directory)),
            Operation::Restore { target, password, .. } => (password, Some(target)),
            Operation::Verify { password, .. } => (password, None),
        };
        ensure!(password.len() <= 4096, "backup.passphraseLong");
        if let Some(path) = destination {
            ensure!(Path::new(path).is_absolute(), "backup.directoryInvalid");
        }
        let fingerprint: [u8; 32] = Sha256::digest(serde_json::to_vec(request)?).into();
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.status.id.as_deref() == Some(&request.request_id) {
            ensure!(slot.fingerprint.is_none() || slot.fingerprint == Some(fingerprint), "backup.requestConflict");
            return Ok(None);
        }
        ensure!(!slot.status.running(), "backup.running");
        let cancellation = Arc::new(AtomicBool::new(false));
        let next = Slot { status: Status { id: Some(request.request_id.clone()), operation: Some(request.operation.name().into()),
            state: "running".into(), stage: "preparing".into(), result: None, error: None },
            pending_save: false, fingerprint: Some(fingerprint), cancellation: cancellation.clone() };
        let previous = std::mem::replace(&mut *slot, next);
        Ok(Some(Reservation { jobs: self, previous: Some(previous), cancellation }))
    }

    // The caller holds backup_lock from recovery through acceptance. Reserve
    // before the write so operations checking running() still see the fence.
    pub async fn begin(&self, request: &Request, store: &Store) -> Result<(serde_json::Value, Option<Arc<AtomicBool>>)> {
        let Some(reservation) = self.reserve(request)? else {
            return Ok((self.status_value(store).await?, None));
        };
        let status = serde_json::to_value(self.status())?;
        if store.save_local_value("backup_status", Some(&status)).await.is_err() {
            ensure!(store.vault().available(), "backup.unlockVault");
            anyhow::bail!("backup.startNotSaved");
        }
        Ok((status, Some(reservation.accept())))
    }

    pub fn stage(&self, id: &str, stage: &str) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.status.id.as_deref() == Some(id) && slot.status.state == "running" { slot.status.stage = stage.into(); }
    }

    pub fn finish(&self, id: &str, result: Result<serde_json::Value>) -> Status {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.status.id.as_deref() != Some(id) || !slot.status.running() { return slot.status.clone(); }
        match result {
            Ok(value) => { slot.status.state = "complete".into(); slot.status.stage = "complete".into(); slot.status.result = Some(value); }
            Err(error) => {
                let code = if slot.cancellation.load(Ordering::Relaxed) { "backup.cancelled".into() } else {
                    error.chain().map(ToString::to_string).find(|cause| cause.starts_with("backup.") && cause.len() < 80)
                        .unwrap_or_else(|| "backup.failed".into())
                };
                slot.status.state = if code == "backup.cancelled" { "cancelled" } else { "failed" }.into();
                slot.status.stage = slot.status.state.clone(); slot.status.error = Some(code); slot.status.result = None;
            }
        }
        slot.pending_save = true;
        slot.status.clone()
    }

    // Called under the Agent backup lock. Only the latest terminal status needs a retry.
    pub async fn status_value(&self, store: &Store) -> Result<serde_json::Value> {
        let (status, pending) = {
            let slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
            (slot.status.clone(), slot.pending_save)
        };
        let mut value = serde_json::to_value(&status)?;
        if pending {
            if store.save_local_value("backup_status", Some(&value)).await.is_err() {
                value["status_saved"] = false.into();
            } else {
                let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
                if slot.status.id == status.id { slot.pending_save = false; }
            }
        }
        Ok(value)
    }

    pub fn cancel(&self, id: &str) -> bool {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.status.id.as_deref() != Some(id) || !slot.status.running() { return false; }
        slot.cancellation.store(true, Ordering::Relaxed);
        slot.status.state = "cancelling".into(); slot.status.stage = "cancelling".into(); true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn accept(hub: &Jobs, request: &Request) -> Result<Option<Arc<AtomicBool>>> {
        Ok(hub.reserve(request)?.map(Reservation::accept))
    }
    fn new_request() -> Request { Request { request_id: uuid::Uuid::now_v7().to_string(), operation: Operation::Verify { path: "fixture.furybackup".into(), password: "SECRET_PASSWORD".into() } } }
    #[test]
    fn relative_destinations_never_start_a_job() {
        let hub = Jobs::default();
        let mut request = new_request();
        for dest in ["", "copy", "../copy", "C:", r"C:copy"] {
            for operation in [
                Operation::Create { directory: dest.into(), password: "fixture pass".into(), ui: Default::default() },
                Operation::Restore { path: "fixture.furybackup".into(), password: "fixture pass".into(), target: dest.into() },
            ] {
                request.operation = operation;
                assert_eq!(accept(&hub, &request).unwrap_err().to_string(), "backup.directoryInvalid");
                assert_eq!(hub.status().state, "idle");
            }
        }
        let destination = std::env::temp_dir().join("copy").display().to_string();
        request.operation = Operation::Create { directory: destination.clone(), password: "fixture pass".into(), ui: Default::default() };
        assert!(accept(&hub, &request).unwrap().is_some());
        request.operation = Operation::Restore { path: "fixture.furybackup".into(), password: "fixture pass".into(), target: destination };
        assert!(accept(&Jobs::default(), &request).unwrap().is_some());
    }

    #[test]
    fn passphrase_limit_counts_utf8_bytes_before_accepting_jobs() {
        let hub = Jobs::default();
        let mut request = new_request();
        let limit = "界".repeat(1365) + "a";
        request.operation = Operation::Verify { path: "fixture.furybackup".into(), password: format!("{limit}b") };
        assert_eq!(accept(&hub, &request).unwrap_err().to_string(), "backup.passphraseLong");
        assert_eq!(hub.status().state, "idle");
        request.operation = Operation::Verify { path: "fixture.furybackup".into(), password: limit };
        assert!(accept(&hub, &request).unwrap().is_some());
    }

    #[test]
    fn repeated_requests_are_idempotent_and_competing_operations_are_rejected() {
        let hub = Jobs::default(); let mut request = new_request();
        let _: Request = serde_json::from_value(serde_json::to_value(&request).unwrap()).unwrap();
        assert!(accept(&hub, &request).unwrap().is_some());
        assert!(accept(&hub, &request).unwrap().is_none());
        request.operation = Operation::Verify { path: "other.furybackup".into(), password: "SECRET_PASSWORD".into() };
        assert!(accept(&hub, &request).is_err());
        request.request_id = uuid::Uuid::now_v7().to_string();
        assert!(accept(&hub, &request).is_err());
        assert!(!serde_json::to_string(&hub.status()).unwrap().contains("SECRET_PASSWORD"));
    }
    #[test]
    fn cancellation_and_restart_never_replay_a_restore() {
        let hub = Jobs::default(); let request = new_request();
        let cancel = accept(&hub, &request).unwrap().unwrap();
        assert!(!hub.cancel("other")); assert!(hub.cancel(&request.request_id)); assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(hub.finish(&request.request_id, Err(anyhow::anyhow!("private low-level error"))).state, "cancelled");
        let other = Jobs::default(); let request = new_request(); accept(&other, &request).unwrap();
        let restarted = Jobs::default(); restarted.recover(other.status());
        assert_eq!(restarted.status().state, "interrupted"); assert!(!restarted.running());
        assert!(accept(&restarted, &request).unwrap().is_none());
    }
    #[test]
    fn unrelated_errors_and_stale_workers_never_leak_data_or_overwrite_current_status() {
        let hub = Jobs::default(); let request = new_request(); accept(&hub, &request).unwrap();
        let status = hub.finish(&request.request_id, Err(anyhow::anyhow!("https://user:SECRET@private.invalid/path")));
        assert_eq!(status.error.as_deref(), Some("backup.failed"));
        let mut next = request; next.request_id = uuid::Uuid::now_v7().to_string(); accept(&hub, &next).unwrap();
        hub.finish("old", Ok(serde_json::json!({"unexpected": true})));
        assert_eq!(hub.status().id.as_deref(), Some(next.request_id.as_str())); assert!(hub.running());
    }

    #[test]
    fn abandoned_start_releases_the_fence_and_preserves_the_last_request() {
        let hub = Jobs::default();
        let request = new_request();
        accept(&hub, &request).unwrap();
        hub.finish(&request.request_id, Err(anyhow::anyhow!("backup.invalidArchive")));
        let pending = hub.reserve(&new_request()).unwrap().unwrap();
        assert!(hub.running());
        drop(pending);
        assert!(!hub.running());
        assert_eq!(hub.status().error.as_deref(), Some("backup.invalidArchive"));
        assert!(accept(&hub, &request).unwrap().is_none());
    }

    #[tokio::test]
    async fn retry_only_persists_the_current_terminal_status() {
        use sqlx::Connection;
        let root = TempDir::new("backup-terminal");
        let path = root.join("fury.db");
        let store = Store::open_for_tests(&path).await.unwrap();
        let mut db = sqlx::SqliteConnection::connect_with(&sqlx::sqlite::SqliteConnectOptions::new().filename(path)).await.unwrap();
        let hub = Jobs::default();
        let request = new_request();
        let (running, worker) = hub.begin(&request, &store).await.unwrap();
        assert!(worker.is_some());
        sqlx::query("CREATE TRIGGER block_status BEFORE UPDATE ON agent_settings WHEN NEW.key='backup_status' BEGIN SELECT RAISE(ABORT, 'busy'); END")
            .execute(&mut db).await.unwrap();
        hub.finish(&request.request_id, Ok(serde_json::json!({"path":"fixture"})));
        let pending = hub.status_value(&store).await.unwrap();
        assert_eq!(pending["state"], "complete");
        assert_eq!(pending["status_saved"], false);
        assert_eq!(store.local_value("backup_status").await.unwrap(), Some(running));
        let next = new_request();
        assert_eq!(hub.begin(&next, &store).await.unwrap_err().to_string(), "backup.startNotSaved");
        let (duplicate, worker) = hub.begin(&request, &store).await.unwrap();
        assert!(worker.is_none());
        assert_eq!(duplicate, pending);
        sqlx::query("DROP TRIGGER block_status").execute(&mut db).await.unwrap();
        let saved = hub.status_value(&store).await.unwrap();
        assert!(saved.get("status_saved").is_none());
        assert_eq!(saved["result"], pending["result"]);
        assert_eq!(store.local_value("backup_status").await.unwrap(), Some(saved.clone()));
        let (current, worker) = hub.begin(&next, &store).await.unwrap();
        assert!(worker.is_some());
        hub.finish(&request.request_id, Err(anyhow::anyhow!("stale")));
        assert_eq!(hub.status_value(&store).await.unwrap(), current);
        assert_eq!(store.local_value("backup_status").await.unwrap(), Some(current));
        db.close().await.unwrap();
        store.close_for_tests().await;
    }

    #[test]
    fn a_cancel_that_loses_to_publication_reports_the_actual_success() {
        let hub = Jobs::default(); let request = new_request();
        accept(&hub, &request).unwrap();
        assert!(hub.cancel(&request.request_id));
        assert_eq!(hub.finish(&request.request_id, Ok(serde_json::json!({"published":true}))).state, "complete");
        assert!(!hub.cancel(&request.request_id));
        assert!(accept(&hub, &request).unwrap().is_none(), "A completed request is not repeated");
    }
}
