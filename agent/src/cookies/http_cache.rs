// SPDX-License-Identifier: AGPL-3.0-or-later
//! Source-owned helper package and exact, run-bound CDP transport. No web entry.
use super::Cdp;
use anyhow::{Context, Result};
use base64::Engine;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const MANIFEST: &[u8] = include_bytes!("http-cache/manifest.json");
const WORKER: &[u8] = include_bytes!("http-cache/worker.js");
const FILES: &[(&str, &[u8])] = &[("manifest.json", MANIFEST), ("worker.js", WORKER)];

fn error(code: &'static str) -> anyhow::Error {
    crate::ipc::Coded {
        code,
        message: code.into(),
    }
    .into()
}
pub(crate) fn id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let manifest: Value = serde_json::from_slice(MANIFEST).expect("embedded helper manifest");
        let key = base64::engine::general_purpose::STANDARD
            .decode(manifest["key"].as_str().expect("helper public key"))
            .expect("helper DER key");
        crate::ext::id_from_key(&key)
    })
}
pub(crate) fn check_user_id(value: &str) -> Result<()> {
    anyhow::ensure!(value != id(), error("sc.helperConflict"));
    Ok(())
}
fn digest() -> String {
    let mut hash = Sha256::new();
    for (name, bytes) in FILES {
        hash.update(name.as_bytes());
        hash.update([0]);
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    format!("{:x}", hash.finalize())
}
fn root() -> PathBuf {
    crate::paths::data_dir()
        .join("support")
        .join("site-http-cache")
        .join(digest())
}

fn verify_at(root: &Path) -> Result<()> {
    let directory = std::fs::symlink_metadata(root).map_err(|_| error("sc.helperRestart"))?;
    anyhow::ensure!(
        directory.is_dir() && !directory.file_type().is_symlink(),
        error("sc.helperDamaged")
    );
    let entries = std::fs::read_dir(root)?.collect::<std::io::Result<Vec<_>>>()?;
    anyhow::ensure!(entries.len() == FILES.len(), error("sc.helperDamaged"));
    for (name, expected) in FILES {
        let path = root.join(name);
        let info = std::fs::symlink_metadata(&path).map_err(|_| error("sc.helperDamaged"))?;
        anyhow::ensure!(
            info.is_file() && !info.file_type().is_symlink() && info.len() == expected.len() as u64,
            error("sc.helperDamaged")
        );
        anyhow::ensure!(std::fs::read(path)? == *expected, error("sc.helperDamaged"));
    }
    Ok(())
}
fn install_at(root: &Path) -> Result<PathBuf> {
    if root.try_exists()? {
        verify_at(root)?;
        return Ok(root.to_owned());
    }
    let parent = root.parent().context("helper cache has no parent")?;
    std::fs::create_dir_all(parent)?;
    let candidate =
        crate::tmp::TempDir::create(parent.join(format!(".publish-{}", uuid::Uuid::now_v7())))?;
    for (name, bytes) in FILES {
        std::fs::write(candidate.join(name), bytes)?;
    }
    verify_at(&candidate)?;
    match std::fs::rename(&*candidate, root) {
        Ok(()) => candidate.keep(),
        Err(_) if root.try_exists()? => verify_at(root)?,
        Err(error) => return Err(error).context("publishing the source-owned site-cache helper"),
    }
    verify_at(root)?;
    Ok(root.to_owned())
}
pub(crate) fn install() -> Result<PathBuf> {
    install_at(&root())
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Observation {
    browser: String,
    package: String,
}
#[cfg(test)]
impl Observation {
    pub(super) fn for_tests(browser: &str) -> Self {
        Self {
            browser: browser.into(),
            package: digest(),
        }
    }
}

async fn detach(cdp: &mut Cdp, session: &str) -> Result<()> {
    tokio::time::timeout(
        Duration::from_secs(2),
        cdp.call("Target.detachFromTarget", json!({"sessionId":session})),
    )
    .await
    .map_err(|_| error("sc.needsReview"))??;
    Ok(())
}
async fn invoke(
    cdp: &mut Cdp,
    request: Value,
    expected: Option<&Observation>,
) -> Result<Observation> {
    verify_at(&root())?;
    let contexts = cdp.call("Target.getBrowserContexts", json!({})).await?;
    let other_contexts = contexts["browserContextIds"]
        .as_array()
        .ok_or_else(|| error("sc.httpUnsupported"))?;
    let infos = cdp.call("Target.getTargets", json!({})).await?;
    let page = infos["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["type"] == "page" && !other_contexts.contains(&t["browserContextId"]))
        .and_then(|t| t["targetId"].as_str())
        .ok_or_else(|| error("sc.pageRequired"))?
        .to_owned();
    // Chromium's browser DevTools target id is connection-specific. The
    // managed WebSocket endpoint identity is stable for this actual run.
    let browser = cdp.scope.clone();
    let observed = Observation {
        browser,
        package: digest(),
    };
    if let Some(expected) = expected {
        anyhow::ensure!(expected == &observed, error("sc.changed"));
    }
    let session = cdp
        .call(
            "Target.attachToTarget",
            json!({"targetId":page,"flatten":true}),
        )
        .await?["sessionId"]
        .as_str()
        .ok_or_else(|| error("sc.pageRequired"))?
        .to_owned();
    let mut worker_session = None;
    let task = tokio::time::timeout(Duration::from_secs(10), async {
        let scope = format!("chrome-extension://{}/", id());
        cdp.call_in(Some(&session), "ServiceWorker.enable", json!({})).await?;
        cdp.call_in(Some(&session), "ServiceWorker.startWorker", json!({"scopeURL":scope})).await.map_err(|_| error("sc.helperRestart"))?;
        let exact = format!("{scope}worker.js");
        let mut target = None;
        for _ in 0..40 {
            let targets = cdp.call("Target.getTargets", json!({})).await?;
            let matched = targets["targetInfos"].as_array().into_iter().flatten()
                .filter(|t| t["type"] == "service_worker" && t["url"] == exact && !other_contexts.contains(&t["browserContextId"]))
                .filter_map(|t| t["targetId"].as_str()).collect::<Vec<_>>();
            anyhow::ensure!(matched.len() <= 1, error("sc.helperDamaged"));
            if let Some(found) = matched.first() { target = Some((*found).to_owned()); break; }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let target = target.ok_or_else(|| error("sc.helperRestart"))?;
        let attached = cdp.call("Target.attachToTarget", json!({"targetId":target,"flatten":true})).await?;
        let worker = attached["sessionId"].as_str().ok_or_else(|| error("sc.helperRestart"))?.to_owned();
        worker_session = Some(worker.clone());
        let result = cdp.call_in(Some(&worker), "Runtime.evaluate", json!({"expression":format!("furySiteHttpCache({})",serde_json::to_string(&request)?),"awaitPromise":true,"returnByValue":true})).await?;
        anyhow::ensure!(result.get("exceptionDetails").is_none(), error("sc.needsReview"));
        let value = &result["result"]["value"];
        anyhow::ensure!(value["id"] == id() && value["version"] == "1.0.0" && value["protocol"] == 1, error("sc.helperDamaged"));
        match value["state"].as_str() {
            Some("ready") if request["action"] == "inspect" => Ok(()),
            Some("submitted") if request["action"] == "clear" => Ok(()),
            Some("unsupported") => Err(error("sc.httpUnsupported")),
            _ => Err(error("sc.needsReview")),
        }
    }).await.map_err(|_| error("sc.needsReview")).and_then(|r| r);
    let mut cleanup = Ok(());
    if let Some(worker) = worker_session {
        cleanup = detach(cdp, &worker).await;
    }
    let disabled = tokio::time::timeout(
        Duration::from_secs(2),
        cdp.call_in(Some(&session), "ServiceWorker.disable", json!({})),
    )
    .await;
    let page_cleanup = detach(cdp, &session).await;
    task?;
    cleanup?;
    disabled.map_err(|_| error("sc.needsReview"))??;
    page_cleanup?;
    Ok(observed)
}
pub(super) async fn inspect(cdp: &mut Cdp) -> Result<Observation> {
    invoke(cdp, json!({"action":"inspect"}), None).await
}
pub(super) async fn clear(cdp: &mut Cdp, origin: &str, expected: &Observation) -> Result<()> {
    let url = reqwest::Url::parse(origin).map_err(|_| error("sc.invalidOrigin"))?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.origin().ascii_serialization() == origin
            && url.username().is_empty()
            && url.password().is_none(),
        error("sc.invalidOrigin")
    );
    invoke(
        cdp,
        json!({"action":"clear","origin":origin}),
        Some(expected),
    )
    .await
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_owned_package_has_one_identity_and_only_the_required_permission() {
        let manifest: Value = serde_json::from_slice(MANIFEST).unwrap();
        assert_eq!(manifest["permissions"], json!(["browsingData"]));
        assert_eq!(manifest["manifest_version"], 3);
        for name in [
            "content_scripts",
            "host_permissions",
            "externally_connectable",
            "web_accessible_resources",
        ] {
            assert!(manifest.get(name).is_none());
        }
        assert_eq!(id().len(), 32);
        assert!(
            crate::ext::id_from_key(
                &base64::engine::general_purpose::STANDARD
                    .decode(manifest["key"].as_str().unwrap())
                    .unwrap()
            ) == id()
        );
        let worker = std::str::from_utf8(WORKER).unwrap();
        assert!(!worker.contains("onMessage"));
        assert!(!worker.contains("clearBrowserCache("));
        assert!(check_user_id(id()).is_err());
        let root = crate::tmp::TempDir::new("http-helper-reserved-id");
        let files = FILES
            .iter()
            .map(|(name, value)| ((*name).into(), value.to_vec()))
            .collect::<Vec<_>>();
        let staged = crate::ext::stage(
            crate::ext::Package::Files(&files),
            &root.join("staging"),
            &root.join("keys"),
            || unreachable!(),
        )
        .unwrap();
        assert_eq!(staged.id, id());
        let destination = root.join("user-extension");
        let result = crate::ext::install_staged(&staged, &destination);
        assert_eq!(
            result
                .unwrap_err()
                .downcast_ref::<crate::ipc::Coded>()
                .unwrap()
                .code,
            "sc.helperConflict"
        );
        assert!(!destination.exists());
    }
    #[test]
    fn cache_is_content_addressed_verified_and_reused_without_rewriting() {
        let home = crate::tmp::TempDir::new("http-helper-package");
        let path = home.join(digest());
        let first = install_at(&path).unwrap();
        let before = std::fs::metadata(first.join("worker.js"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(install_at(&path).unwrap(), first);
        assert_eq!(
            std::fs::metadata(first.join("worker.js"))
                .unwrap()
                .modified()
                .unwrap(),
            before
        );
        assert_eq!(std::fs::read_dir(&*home).unwrap().count(), 1);
    }
    #[test]
    fn corrupt_or_extra_files_are_preserved_and_never_silently_repaired() {
        let home = crate::tmp::TempDir::new("http-helper-tampering");
        let root = home.join(digest());
        install_at(&root).unwrap();
        std::fs::write(root.join("worker.js"), b"UNTRUSTED").unwrap();
        assert!(install_at(&root).is_err());
        assert_eq!(std::fs::read(root.join("worker.js")).unwrap(), b"UNTRUSTED");
        std::fs::write(root.join("worker.js"), WORKER).unwrap();
        std::fs::write(root.join("other.js"), b"EXTRA").unwrap();
        assert!(verify_at(&root).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn a_symlink_is_not_a_source_owned_helper_file() {
        let home = crate::tmp::TempDir::new("http-helper-link");
        let root = home.join(digest());
        install_at(&root).unwrap();
        let outside = home.join("outside");
        std::fs::write(&outside, WORKER).unwrap();
        std::fs::remove_file(root.join("worker.js")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("worker.js")).unwrap();
        assert!(verify_at(&root).is_err());
        assert!(outside.exists());
    }
}
