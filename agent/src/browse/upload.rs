// SPDX-License-Identifier: AGPL-3.0-or-later
//! Explicit desktop file grants. MCP receives no path and cannot create a grant.
use super::{form::COMMON, Page, Transport, ELEMENTS};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const LIMIT: u64 = 20 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(300);
const MAX_GRANTS: usize = 20;

// A private, exact snapshot stays available to the native File object until
// this browser run ends. Cloning the run-local page state shares the owner.
struct Stage {
    root: PathBuf,
    file: PathBuf,
}
impl Drop for Stage {
    fn drop(&mut self) {
        let file = std::fs::remove_file(&self.file);
        let directory = std::fs::remove_dir(&self.root);
        if file.is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) || directory.is_err() {
            tracing::warn!("upload.privateSnapshotCleanupPending");
        }
    }
}

#[derive(Clone)]
struct StageLease {
    slot: Arc<Mutex<Option<Arc<Stage>>>>,
    consumed: Arc<AtomicBool>,
}
impl StageLease {
    fn new(stage: Arc<Stage>, ttl: Duration) -> Self {
        let lease = Self {
            slot: Arc::new(Mutex::new(Some(stage))),
            consumed: Arc::new(AtomicBool::new(false)),
        };
        let slot = Arc::downgrade(&lease.slot);
        let consumed = lease.consumed.clone();
        tokio::spawn(async move {
            tokio::time::sleep(ttl).await;
            if let Some(slot) = slot.upgrade() {
                let mut stage = slot.lock().unwrap_or_else(|e| e.into_inner());
                if !consumed.load(Ordering::Acquire) {
                    stage.take();
                }
            }
        });
        lease
    }
    fn discard(&self) {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
    fn consume(&self) -> Result<Arc<Stage>> {
        let slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let stage = slot
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("page.uploadSpent"))?
            .clone();
        self.consumed.store(true, Ordering::Release);
        Ok(stage)
    }
}

#[derive(Clone)]
struct Grant {
    tab: String,
    original: PathBuf,
    stage: StageLease,
    digest: [u8; 32],
    size: u64,
    name: String,
    expires: Instant,
    expires_at_ms: i64,
    state: &'static str,
    // Shared across the Running state clone: cancellation after native send
    // must still leave the original state with its consumed/unknown receipt.
    receipt: Arc<Mutex<Option<(String, Value)>>>,
}
impl Grant {
    fn status(&self) -> &'static str {
        let receipt = self.receipt.lock().unwrap_or_else(|e| e.into_inner());
        match receipt.as_ref().and_then(|(_, v)| v["status"].as_str()) {
            Some("selected") => "selected",
            Some("unverified") => "unverified",
            Some("result_unknown") => "result_unknown",
            _ => self.state,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Grants {
    records: BTreeMap<String, Grant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: String,
    tab_id: String,
    expected_run_id: String,
    action: String,
    snapshot_id: Option<String>,
    element: Option<usize>,
    path: Option<String>,
    confirmed: Option<bool>,
    grant_id: Option<String>,
    request_id: Option<String>,
}

fn uuid(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok()
}
fn read_file(path: &Path) -> Result<(Vec<u8>, [u8; 32])> {
    let mut file = std::fs::File::open(path).map_err(|_| anyhow::anyhow!("page.uploadFile"))?;
    let meta = file
        .metadata()
        .map_err(|_| anyhow::anyhow!("page.uploadFile"))?;
    ensure!(meta.is_file() && meta.len() <= LIMIT, "page.uploadFile");
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::io::Read::by_ref(&mut file)
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| anyhow::anyhow!("page.uploadFile"))?;
    ensure!(bytes.len() as u64 <= LIMIT, "page.uploadFile");
    let hash = Sha256::digest(&bytes).into();
    Ok((bytes, hash))
}

struct Prepared {
    original: PathBuf,
    stage: Arc<Stage>,
    digest: [u8; 32],
    size: u64,
    name: String,
}

fn prepare(path: &str) -> Result<Prepared> {
    let original = std::fs::canonicalize(path).map_err(|_| anyhow::anyhow!("page.uploadFile"))?;
    let name = original
        .file_name()
        .and_then(|v| v.to_str())
        .filter(|s| s.len() <= 240)
        .ok_or_else(|| anyhow::anyhow!("page.uploadFile"))?
        .to_owned();
    let (bytes, digest) = read_file(&original)?;
    let root = std::env::temp_dir().join(format!("fury-upload-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir(&root).map_err(|_| anyhow::anyhow!("page.uploadFile"))?;
    let stage = Arc::new(Stage {
        file: root.join(&name),
        root,
    });
    fury_platform::perms::owner_only_dir(&stage.root)
        .map_err(|_| anyhow::anyhow!("page.uploadFile"))?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&stage.file)
        .map_err(|_| anyhow::anyhow!("page.uploadFile"))?;
    output
        .write_all(&bytes)
        .and_then(|_| output.sync_all())
        .map_err(|_| anyhow::anyhow!("page.uploadFile"))?;
    Ok(Prepared { original, stage, digest, size: bytes.len() as u64, name })
}

impl Grants {
    fn expire(&mut self) {
        for grant in self.records.values_mut() {
            if grant.status() == "pending" && Instant::now() >= grant.expires {
                grant.state = "expired";
                grant.stage.discard();
            }
        }
    }
    pub(super) fn metadata(&mut self, params: &Value) -> Result<Option<Value>> {
        if params["action"] == "use" {
            let request: Request = serde_json::from_value(params.clone())
                .map_err(|_| anyhow::anyhow!("page.uploadArguments"))?;
            self.expire();
            let result = self.use_receipt(&request)?;
            return Ok(result.map(|mut v| {
                v["tab_id"] = json!(request.tab_id);
                v
            }));
        }
        let Some(action) = params["action"]
            .as_str()
            .filter(|a| matches!(*a, "list" | "revoke"))
        else {
            return Ok(None);
        };
        let request: Request = serde_json::from_value(params.clone())
            .map_err(|_| anyhow::anyhow!("page.uploadArguments"))?;
        ensure!(
            !request.id.is_empty()
                && uuid(&request.expected_run_id)
                && request.path.is_none()
                && request.request_id.is_none()
                && request.snapshot_id.is_none()
                && request.element.is_none(),
            "page.uploadArguments"
        );
        super::tabs::validate_id(&request.tab_id)?;
        self.expire();
        let mut result = if action == "list" {
            ensure!(request.grant_id.is_none(), "page.uploadArguments");
            json!({"grants":self.records.iter().filter(|(_,g)|g.tab==request.tab_id).map(|(id,g)|json!({"grant_id":id,"file_name":g.name,"size":g.size,"expires_at_ms":g.expires_at_ms,"state":g.status()})).collect::<Vec<_>>()})
        } else {
            let id = request
                .grant_id
                .filter(|id| uuid(id))
                .ok_or_else(|| anyhow::anyhow!("page.uploadArguments"))?;
            let grant = self
                .records
                .get_mut(&id)
                .filter(|g| g.tab == request.tab_id)
                .ok_or_else(|| anyhow::anyhow!("page.uploadMissing"))?;
            ensure!(grant.status() == "pending", "page.uploadSpent");
            grant.state = "revoked";
            grant.stage.discard();
            json!({"grant_id":id,"state":"revoked"})
        };
        result["tab_id"] = json!(request.tab_id);
        Ok(Some(result))
    }
    fn use_receipt(&self, request: &Request) -> Result<Option<Value>> {
        ensure!(
            !request.id.is_empty()
                && uuid(&request.expected_run_id)
                && request.path.is_none()
                && request.element.is_none()
                && request.snapshot_id.is_none(),
            "page.uploadArguments"
        );
        super::tabs::validate_id(&request.tab_id)?;
        ensure!(request.confirmed == Some(true), "page.uploadConsent");
        let id = request
            .grant_id
            .as_deref()
            .filter(|id| uuid(id))
            .ok_or_else(|| anyhow::anyhow!("page.uploadArguments"))?;
        let request_id = request
            .request_id
            .as_deref()
            .filter(|id| uuid(id))
            .ok_or_else(|| anyhow::anyhow!("page.uploadArguments"))?;
        ensure!(
            !self.records.iter().any(|(other, g)| other != id
                && g.receipt
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .is_some_and(|(used, _)| used == request_id)),
            "page.uploadConflict"
        );
        let grant = self
            .records
            .get(id)
            .filter(|g| g.tab == request.tab_id)
            .ok_or_else(|| anyhow::anyhow!("page.uploadMissing"))?;
        if let Some((used, result)) = &*grant.receipt.lock().unwrap_or_else(|e| e.into_inner()) {
            ensure!(used == request_id, "page.uploadSpent");
            return Ok(Some(result.clone()));
        }
        ensure!(grant.status() == "pending", "page.uploadSpent");
        Ok(None)
    }
    pub(super) async fn dispatch(&mut self, page: &mut Page, params: &Value) -> Result<Value> {
        let request: Request = serde_json::from_value(params.clone())
            .map_err(|_| anyhow::anyhow!("page.uploadArguments"))?;
        ensure!(
            !request.id.is_empty() && uuid(&request.expected_run_id),
            "page.uploadArguments"
        );
        super::tabs::validate_id(&request.tab_id)?;
        self.expire();
        match request.action.as_str() {
            "grant" => {
                ensure!(
                    request.confirmed == Some(true)
                        && request.grant_id.is_none()
                        && request.request_id.is_none()
                        && self.records.len() < MAX_GRANTS,
                    "page.uploadConsent"
                );
                let snapshot = request
                    .snapshot_id
                    .as_deref()
                    .filter(|s| uuid(s))
                    .ok_or_else(|| anyhow::anyhow!("page.uploadArguments"))?;
                let element = request
                    .element
                    .filter(|n| *n < 200)
                    .ok_or_else(|| anyhow::anyhow!("page.uploadArguments"))?;
                let path = request
                    .path
                    .ok_or_else(|| anyhow::anyhow!("page.uploadArguments"))?;
                let Prepared { original, stage, digest, size, name } =
                    tokio::task::spawn_blocking(move || prepare(&path))
                        .await
                        .map_err(|_| anyhow::anyhow!("page.uploadFile"))??;
                let id = uuid::Uuid::now_v7().to_string();
                let script = format!(
                    r#"(() => {{const all={ELEMENTS};{COMMON}
                  const saved=globalThis.__furyFormSnapshot, id={id},snapshot={snapshot};
                  if(!saved || saved.id!==snapshot || saved.document!==document || saved.total!==all.length || !saved.els.every((e,i)=>e===all[i] && descriptor(e)===saved.descriptors[i])) return false;
                  const node=saved.els[{element}];if(!node || node.type!=='file' || blocked(node)) return false;
                  const grants=(globalThis.__furyUploadGrants ||= new Map());if(grants.size>=20)return false;
                  grants.set(id,{{node,document,url:location.href,descriptor:descriptor(node)}});return true;
                }})()"#,
                    id = json!(id),
                    snapshot = json!(snapshot)
                );
                ensure!(
                    page.eval(&script).await.unwrap_or(Value::Null) == true,
                    "page.uploadTarget"
                );
                let expires_at_ms =
                    time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000 + 300_000;
                self.records.insert(
                    id.clone(),
                    Grant {
                        tab: page.target.clone(),
                        original,
                        stage: StageLease::new(stage, TTL),
                        digest,
                        size,
                        name: name.clone(),
                        expires: Instant::now() + TTL,
                        expires_at_ms: expires_at_ms as i64,
                        state: "pending",
                        receipt: Arc::new(Mutex::new(None)),
                    },
                );
                Ok(
                    json!({"grant_id":id,"file_name":name,"size":size,"expires_at_ms":expires_at_ms as i64,"state":"pending"}),
                )
            }
            "use" => {
                if let Some(result) = self.use_receipt(&request)? {
                    return Ok(result);
                }
                ensure!(
                    request.path.is_none()
                        && request.element.is_none()
                        && request.snapshot_id.is_none(),
                    "page.uploadArguments"
                );
                let id = request
                    .grant_id
                    .filter(|id| uuid(id))
                    .ok_or_else(|| anyhow::anyhow!("page.uploadArguments"))?;
                let grant = self
                    .records
                    .get_mut(&id)
                    .filter(|g| g.tab == page.target)
                    .ok_or_else(|| anyhow::anyhow!("page.uploadMissing"))?;
                ensure!(request.confirmed == Some(true), "page.uploadConsent");
                let request_id = request
                    .request_id
                    .filter(|id| uuid(id))
                    .ok_or_else(|| anyhow::anyhow!("page.uploadArguments"))?;
                ensure!(grant.status() == "pending", "page.uploadSpent");
                let original = grant.original.clone();
                let expected = grant.digest;
                let unchanged = tokio::task::spawn_blocking(move || {
                    read_file(&original).is_ok_and(|(_, hash)| hash == expected)
                })
                .await
                .unwrap_or(false);
                ensure!(unchanged, "page.uploadChanged");
                let id_js = json!(id);
                let guard = format!(
                    r#"(() => {{ {COMMON} const g=globalThis.__furyUploadGrants?.get({id_js});return !!g && g.document===document && g.url===location.href && g.node.isConnected && g.node.ownerDocument===document && g.node.type==='file' && !blocked(g.node) && g.descriptor===descriptor(g.node); }})()"#
                );
                ensure!(
                    page.eval(&guard).await.unwrap_or(Value::Null) == true,
                    "page.uploadTarget"
                );
                let stage = grant.stage.consume()?;
                let unknown = json!({"grant_id":id,"status":"result_unknown"});
                grant.state = "result_unknown";
                *grant.receipt.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((request_id.clone(), unknown.clone()));
                // Consume before awaiting native selection: an uncertain answer is
                // a replayable unknown receipt, never a second file input event.
                let selected = page.select_file(&id, &stage.file).await;
                let result = if selected.is_ok() {
                    let size = grant.size;
                    let verify = format!(
                        r#"(() => {{ {COMMON} const g=globalThis.__furyUploadGrants?.get({id_js});return !!g && g.document===document && g.node.isConnected && descriptor(g.node)===g.descriptor && g.node.files?.length===1 && g.node.files[0].size==={size}; }})()"#
                    );
                    let status = if page.eval(&verify).await.unwrap_or(Value::Null) == true {
                        "selected"
                    } else {
                        "unverified"
                    };
                    grant.state = status;
                    json!({"grant_id":id,"status":status})
                } else {
                    unknown
                };
                *grant.receipt.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((request_id, result.clone()));
                Ok(result)
            }
            _ => anyhow::bail!("page.uploadArguments"),
        }
    }
}

impl Page {
    async fn select_file(&mut self, id: &str, path: &Path) -> Result<()> {
        let expression = format!("globalThis.__furyUploadGrants.get({}).node", json!(id));
        let path = path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("page.uploadFile"))?;
        if let Transport::Bidi { client } = &mut self.transport {
            let value=client.call("script.evaluate",json!({"expression":expression,"target":{"context":self.target,"sandbox":"fury"},"awaitPromise":true,"resultOwnership":"none"})).await?;
            let id = value["result"]["sharedId"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("page.uploadTarget"))?;
            client
                .call(
                    "input.setFiles",
                    json!({"context":self.target,"element":{"sharedId":id},"files":[path]}),
                )
                .await?;
        } else {
            let context = self.isolated_context().await?;
            let value = self
                .call(
                    "Runtime.evaluate",
                    json!({"expression":expression,"contextId":context,"returnByValue":false}),
                )
                .await?;
            let object = value["result"]["objectId"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("page.uploadTarget"))?;
            let result = self
                .call(
                    "DOM.setFileInputFiles",
                    json!({"objectId":object,"files":[path]}),
                )
                .await;
            let _ = self
                .call("Runtime.releaseObject", json!({"objectId":object}))
                .await;
            result?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Arc<Stage>, Grant) {
        let root =
            std::env::temp_dir().join(format!("fury-upload-source-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir(&root).unwrap();
        let source = Arc::new(Stage {
            file: root.join("fixture.txt"),
            root,
        });
        std::fs::write(&source.file, b"file\0\xff").unwrap();
        let Prepared { original, stage, digest, size, name } = prepare(source.file.to_str().unwrap()).unwrap();
        (
            source,
            Grant {
                tab: "t".into(),
                original,
                stage: StageLease::new(stage, Duration::from_millis(50)),
                digest,
                size,
                name,
                expires: Instant::now() + Duration::from_millis(50),
                expires_at_ms: 0,
                state: "pending",
                receipt: Arc::new(Mutex::new(None)),
            },
        )
    }
    #[tokio::test]
    async fn expiry_releases_unused_snapshot_without_another_request() {
        let (_source, grant) = fixture();
        let path = grant
            .stage
            .slot
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .file
            .clone();
        assert!(path.exists());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!path.exists());
        assert!(grant.stage.consume().is_err());
    }
    #[tokio::test]
    async fn used_snapshot_and_unknown_receipt_survive_a_cancelled_state_clone() {
        let (_source, grant) = fixture();
        let copy = grant.clone();
        let stage = copy.stage.consume().unwrap();
        let path = stage.file.clone();
        drop(stage);
        *copy.receipt.lock().unwrap() = Some(("r".into(), json!({"status":"result_unknown"})));
        drop(copy);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(grant.status(), "result_unknown");
        assert!(path.exists());
        drop(grant);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn consumed_receipt_read_and_revoke_need_no_live_document() {
        let (_source, grant) = fixture();
        let mut grants = Grants::default();
        let id = uuid::Uuid::now_v7().to_string();
        let request_id = uuid::Uuid::now_v7().to_string();
        *grant.receipt.lock().unwrap() = Some((
            request_id.clone(),
            json!({"grant_id":id,"status":"result_unknown"}),
        ));
        grants.records.insert(id.clone(), grant);
        let request = json!({"id":"profile","tab_id":"t","expected_run_id":uuid::Uuid::now_v7().to_string(),"action":"use","grant_id":id,"request_id":request_id,"confirmed":true});
        assert_eq!(
            grants.metadata(&request).unwrap().unwrap()["status"],
            "result_unknown"
        );
        let mut conflict = request.clone();
        conflict["request_id"] = json!(uuid::Uuid::now_v7().to_string());
        assert!(grants.metadata(&conflict).is_err());
        let second_id = uuid::Uuid::now_v7().to_string();
        let (_second, second) = fixture();
        grants.records.insert(second_id.clone(), second);
        let mut wrong_grant = request.clone();
        wrong_grant["grant_id"] = json!(second_id);
        assert_eq!(
            grants.metadata(&wrong_grant).unwrap_err().to_string(),
            "page.uploadConflict"
        );
        let mut revoke = request;
        revoke["action"] = json!("revoke");
        revoke["grant_id"] = json!(second_id);
        revoke.as_object_mut().unwrap().remove("request_id");
        assert_eq!(
            grants.metadata(&revoke).unwrap().unwrap()["state"],
            "revoked"
        );
    }
    #[test]
    fn private_snapshot_is_byte_exact_and_owned_until_final_reference() {
        let root =
            std::env::temp_dir().join(format!("fury-upload-source-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir(&root).unwrap();
        let source = root.join("fixture.txt");
        std::fs::write(&source, b"file\0\xff").unwrap();
        let Prepared { stage, digest: hash, size, .. } = prepare(source.to_str().unwrap()).unwrap();
        let path = stage.file.clone();
        let folder = stage.root.clone();
        assert_eq!(size, 6);
        assert_eq!(read_file(&path).unwrap().1, hash);
        let other = stage.clone();
        drop(stage);
        assert!(path.exists());
        drop(other);
        assert!(!path.exists() && !folder.exists());
        std::fs::remove_file(source).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
