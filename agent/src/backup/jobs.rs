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
    fingerprint: Option<[u8; 32]>,
    cancellation: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct Jobs(std::sync::Mutex<Slot>);

impl Jobs {
    pub fn status(&self) -> Status { self.0.lock().unwrap_or_else(|e| e.into_inner()).status.clone() }
    pub fn running(&self) -> bool { self.status().running() }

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
    pub fn begin(&self, request: &Request) -> Result<Option<Arc<AtomicBool>>> {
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
        *slot = Slot { status: Status { id: Some(request.request_id.clone()), operation: Some(request.operation.name().into()),
            state: "running".into(), stage: "preparing".into(), result: None, error: None },
            fingerprint: Some(fingerprint), cancellation: cancellation.clone() };
        Ok(Some(cancellation))
    }

    pub fn stage(&self, id: &str, stage: &str) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.status.id.as_deref() == Some(id) && slot.status.state == "running" { slot.status.stage = stage.into(); }
    }

    pub fn finish(&self, id: &str, result: Result<serde_json::Value>) -> Status {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.status.id.as_deref() != Some(id) { return slot.status.clone(); }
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
        slot.status.clone()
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
                assert_eq!(hub.begin(&request).unwrap_err().to_string(), "backup.directoryInvalid");
                assert_eq!(hub.status().state, "idle");
            }
        }
        let destination = std::env::temp_dir().join("copy").display().to_string();
        request.operation = Operation::Create { directory: destination.clone(), password: "fixture pass".into(), ui: Default::default() };
        assert!(hub.begin(&request).unwrap().is_some());
        request.operation = Operation::Restore { path: "fixture.furybackup".into(), password: "fixture pass".into(), target: destination };
        assert!(Jobs::default().begin(&request).unwrap().is_some());
    }

    #[test]
    fn passphrase_limit_counts_utf8_bytes_before_accepting_jobs() {
        let hub = Jobs::default();
        let mut request = new_request();
        let limit = "界".repeat(1365) + "a";
        request.operation = Operation::Verify { path: "fixture.furybackup".into(), password: format!("{limit}b") };
        assert_eq!(hub.begin(&request).unwrap_err().to_string(), "backup.passphraseLong");
        assert_eq!(hub.status().state, "idle");
        request.operation = Operation::Verify { path: "fixture.furybackup".into(), password: limit };
        assert!(hub.begin(&request).unwrap().is_some());
    }

    #[test]
    fn repeated_requests_are_idempotent_and_competing_operations_are_rejected() {
        let hub = Jobs::default(); let mut request = new_request();
        let _: Request = serde_json::from_value(serde_json::to_value(&request).unwrap()).unwrap();
        assert!(hub.begin(&request).unwrap().is_some());
        assert!(hub.begin(&request).unwrap().is_none());
        request.operation = Operation::Verify { path: "other.furybackup".into(), password: "SECRET_PASSWORD".into() };
        assert!(hub.begin(&request).is_err());
        request.request_id = uuid::Uuid::now_v7().to_string();
        assert!(hub.begin(&request).is_err());
        assert!(!serde_json::to_string(&hub.status()).unwrap().contains("SECRET_PASSWORD"));
    }
    #[test]
    fn cancellation_and_restart_never_replay_a_restore() {
        let hub = Jobs::default(); let request = new_request();
        let cancel = hub.begin(&request).unwrap().unwrap();
        assert!(!hub.cancel("other")); assert!(hub.cancel(&request.request_id)); assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(hub.finish(&request.request_id, Err(anyhow::anyhow!("private low-level error"))).state, "cancelled");
        let other = Jobs::default(); let request = new_request(); other.begin(&request).unwrap();
        let restarted = Jobs::default(); restarted.recover(other.status());
        assert_eq!(restarted.status().state, "interrupted"); assert!(!restarted.running());
        assert!(restarted.begin(&request).unwrap().is_none());
    }
    #[test]
    fn unrelated_errors_and_stale_workers_never_leak_data_or_overwrite_current_status() {
        let hub = Jobs::default(); let request = new_request(); hub.begin(&request).unwrap();
        let status = hub.finish(&request.request_id, Err(anyhow::anyhow!("https://user:SECRET@private.invalid/path")));
        assert_eq!(status.error.as_deref(), Some("backup.failed"));
        let mut next = request; next.request_id = uuid::Uuid::now_v7().to_string(); hub.begin(&next).unwrap();
        hub.finish("old", Ok(serde_json::json!({"unexpected": true})));
        assert_eq!(hub.status().id.as_deref(), Some(next.request_id.as_str())); assert!(hub.running());
    }

    #[test]
    fn a_cancel_that_loses_to_publication_reports_the_actual_success() {
        let hub = Jobs::default(); let request = new_request();
        hub.begin(&request).unwrap();
        assert!(hub.cancel(&request.request_id));
        assert_eq!(hub.finish(&request.request_id, Ok(serde_json::json!({"published":true}))).state, "complete");
        assert!(!hub.cancel(&request.request_id));
        assert!(hub.begin(&request).unwrap().is_none(), "A completed request is not repeated");
    }
}
