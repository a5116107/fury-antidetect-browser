// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Fetch the browser core from the project's releases, on request.
//!
//! This exists to delete a terminal step. Before it, installing Fury meant two
//! downloads and then
//!
//!     fury-agent install-core ~/Downloads/fury-core-*.tar.xz
//!
//! typed into a shell, which is a reasonable thing to ask of a developer and an
//! unreasonable thing to ask of somebody who came from a product where you
//! double-click an installer. The split into two artifacts stays -- the shell is
//! 12 MB and moves weekly, the core is 134 MB and moves when Chromium does, and
//! bundling them would mean a 134 MB download every time a button moved -- but
//! the second download is now a button rather than a command.
//!
//! WHAT THIS IS NOT, and the distinction is the whole reason it is allowed to
//! exist at all. The README says there are no automatic updates, deliberately:
//! an updater is a scheduled channel out of an anti-detect browser, from an
//! address that is not the profile's proxy. That objection is about
//! PERIODICITY. A machine that phones a known host every day at the same time
//! is a beacon, and "this address runs Fury and checked in at 14:03" is a
//! correlation handle for somebody running a hundred accounts.
//!
//! Nothing here runs on a timer, at startup, or in the background. It runs when
//! a person presses a button, and it makes exactly the requests that person
//! would have made with their browser had they gone to the releases page
//! themselves. That is a different thing from a beacon, and it is the only
//! version of this feature the project can have.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::sync::Mutex;

/// Where a download has got to, as the shell shows it.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Progress {
    /// True while a download is in flight. The shell uses this to keep the
    /// button disabled rather than tracking its own idea of busy.
    pub running: bool,
    pub stage: String,
    pub version: Option<String>,
    #[serde(skip)]
    pub cancel_requested: bool,
    pub downloaded: u64,
    /// Zero when the server did not send a length, which is why the shell shows
    /// a bar only when this is non-zero and bytes-so-far otherwise.
    pub total: u64,
    /// Set once, when it is over. Present with `running: false` means done.
    pub installed: Option<String>,
    /// Present with `running: false` means it failed, and this is why.
    pub error: Option<String>,
}

pub type Shared = Arc<Mutex<Progress>>;

/// The asset name this platform needs, as published.
///
/// Built from the same pieces package.sh uses, so a rename there has to happen
/// here too -- and a mismatch is visible immediately as "no core asset in the
/// latest release", which names both what it wanted and what was there.
fn asset_infix() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        #[cfg(target_arch = "aarch64")]
        {
            "macos-arm64"
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            "macos-x86_64"
        }
    }
    #[cfg(windows)]
    {
        "windows-x64"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "linux-x64"
    }
}

const RELEASES: &str =
    "https://api.github.com/repos/furyteamtop/fury-antidetect-browser/releases?per_page=10";

/// Name and URL of the newest core asset for this platform.
///
/// `/releases/latest` is deliberately not used: it excludes pre-releases, and
/// every release this project has made so far is one. Asking for the list and
/// taking the first entry gets the newest either way.
async fn newest_asset(client: &reqwest::Client) -> Result<(String, String)> {
    let releases: serde_json::Value = client
        .get(RELEASES)
        // GitHub rejects requests with no user agent. Naming the product and
        // version rather than pretending to be a browser: this request is the
        // agent asking for its own updates, and saying so is honest and also
        // what makes a rate-limit complaint traceable to us.
        .header(
            "User-Agent",
            concat!("fury-agent/", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("asking GitHub for the release list")?
        .error_for_status()
        .context("GitHub refused the release list")?
        .json()
        .await
        .context("reading the release list")?;

    let infix = asset_infix();
    let assets = releases
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r.get("assets")?.as_array());

    for release_assets in assets {
        for a in release_assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            if name.starts_with("fury-core-") && name.contains(infix) {
                let url = a
                    .get("browser_download_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                if !url.is_empty() {
                    return Ok((name.to_string(), url.to_string()));
                }
            }
        }
    }

    anyhow::bail!(
        "no core asset for {infix} in the latest releases. The releases page has \
         the file if this is wrong; install it with `fury-agent install-core <file>`"
    )
}

/// Download the newest core for this platform and install it.
///
/// Spawned rather than awaited by the caller: 134 MB is minutes, and an IPC
/// call that does not return for minutes is a shell that looks hung. Progress
/// goes into `shared`, which `status` reports.
pub async fn start(
    shared: Shared,
    version: Option<String>,
    archive: Option<PathBuf>,
) -> Result<()> {
    if let Some(version) = &version {
        crate::cores::release(version)?;
    }
    anyhow::ensure!(version.is_some() || archive.is_none(), "core.invalid");
    {
        let mut state = shared.lock().await;
        anyhow::ensure!(!state.running, "core.busy");
        *state = Progress {
            running: true,
            stage: "preparing".into(),
            version: version.clone(),
            ..Default::default()
        };
    }
    tokio::spawn(async move {
        let result = run(&shared, version, archive).await;
        let mut state = shared.lock().await;
        state.running = false;
        match result {
            Ok(path) => {
                state.stage = "complete".into();
                state.installed = Some(path.display().to_string());
            }
            Err(error) => {
                let code = format!("{error:#}");
                state.stage = if code == "core.cancelled" {
                    "cancelled"
                } else {
                    "failed"
                }
                .into();
                state.error = Some(code);
            }
        }
    });
    Ok(())
}

pub async fn cancel(shared: &Shared) -> Result<()> {
    let mut state = shared.lock().await;
    anyhow::ensure!(
        state.running && state.stage != "installing",
        "core.notCancellable"
    );
    state.cancel_requested = true;
    Ok(())
}

async fn interrupted<F: std::future::Future>(shared: &Shared, future: F) -> Result<F::Output> {
    tokio::pin!(future);
    loop {
        tokio::select! {
            value=&mut future=>return Ok(value),
            _=tokio::time::sleep(std::time::Duration::from_millis(100))=>{
                anyhow::ensure!(!shared.lock().await.cancel_requested,"core.cancelled");
            }
        }
    }
}

async fn run(
    shared: &Shared,
    version: Option<String>,
    archive: Option<PathBuf>,
) -> Result<PathBuf> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60 * 15))
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()?;
    // The old current-core button and the version manager share this one
    // download and install lifecycle. Non-Windows keeps its existing feed.
    let managed = version.is_some();
    let release = match version {
        Some(version) => Some(crate::cores::release(&version)?),
        None => crate::cores::catalogue()
            .into_iter()
            .find(|r| r.recommended),
    };
    let (name, url) = if let Some(release) = &release {
        (
            release.archive.clone(),
            format!(
                "https://github.com/furyteamtop/fury-antidetect-browser/releases/download/v{}/{}",
                release.release, release.archive
            ),
        )
    } else {
        newest_asset(&client).await?
    };
    anyhow::ensure!(
        !name.is_empty()
            && std::path::Path::new(&name)
                .file_name()
                .and_then(|n| n.to_str())
                == Some(name.as_str()),
        "core.invalid"
    );
    crate::paths::ensure_data_dir()?;
    let lease = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(crate::paths::data_dir().join("core-download.lock"))?;
    lease.try_lock().context("core.busy")?;
    let path = crate::paths::data_dir().join("core-download.incoming");
    if path.exists() {
        anyhow::ensure!(
            !std::fs::symlink_metadata(&path)?.file_type().is_symlink(),
            "core.invalid"
        );
        std::fs::remove_dir_all(&path)?;
    }
    let scratch = crate::tmp::TempDir::create(path)?;
    let archive = if let Some(archive) = archive {
        archive
    } else {
        let total = release
            .as_ref()
            .map(|r| r.size)
            .unwrap_or(512 * 1024 * 1024);
        anyhow::ensure!(
            fury_platform::tree::available_bytes(&scratch)?
                > total.saturating_mul(9).saturating_add(256 * 1024 * 1024),
            "core.diskFull"
        );
        let mut response = interrupted(
            shared,
            client
                .get(url)
                .header(
                    "User-Agent",
                    concat!("fury-agent/", env!("CARGO_PKG_VERSION")),
                )
                .send(),
        )
        .await??
        .error_for_status()
        .context("core.downloadFailed")?;
        let announced = response.content_length().unwrap_or(0);
        if let Some(release) = &release {
            anyhow::ensure!(
                announced == 0 || announced == release.size,
                "core.sizeMismatch"
            );
        }
        {
            let mut p = shared.lock().await;
            p.stage = "downloading".into();
            p.total = if announced == 0 {
                release.as_ref().map(|r| r.size).unwrap_or(0)
            } else {
                announced
            };
        }
        let file_path = scratch.join(name);
        let mut file = std::fs::File::create(&file_path)?;
        let mut seen = 0u64;
        while let Some(chunk) = interrupted(shared, response.chunk()).await?? {
            seen += chunk.len() as u64;
            anyhow::ensure!(seen <= total, "core.sizeMismatch");
            file.write_all(&chunk)?;
            shared.lock().await.downloaded = seen;
        }
        file.sync_all()?;
        drop(file);
        anyhow::ensure!(announced == 0 || seen == announced, "core.sizeMismatch");
        file_path
    };
    shared.lock().await.stage = "verifying".into();
    if let Some(release) = &release {
        let path = archive.clone();
        let release = release.clone();
        tokio::task::spawn_blocking(move || crate::cores::verify_archive(&path, &release))
            .await??;
    }
    {
        let mut state = shared.lock().await;
        anyhow::ensure!(!state.cancel_requested, "core.cancelled");
        state.stage = "installing".into();
    }
    let installed = tokio::task::spawn_blocking(move || {
        if managed {
            crate::install_core::install_managed(
                &archive,
                release.as_ref().context("core.unsupported")?,
            )
        } else {
            crate::install_core::install(&archive)
        }
    })
    .await??;
    anyhow::ensure!(installed.is_file(), "core.missing");
    Ok(installed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn cancellation_interrupts_stalled_download_and_install_is_fenced() {
        let shared = Shared::default();
        {
            let mut state = shared.lock().await;
            state.running = true;
            state.stage = "downloading".into();
        }
        cancel(&shared).await.unwrap();
        assert_eq!(
            interrupted(&shared, std::future::pending::<()>())
                .await
                .unwrap_err()
                .to_string(),
            "core.cancelled"
        );
        shared.lock().await.stage = "installing".into();
        assert!(cancel(&shared).await.is_err());
    }
    #[tokio::test]
    async fn unknown_version_and_competing_request_never_start_another_download() {
        let shared = Shared::default();
        assert!(start(shared.clone(), Some("999.0.1.1".into()), None)
            .await
            .is_err());
        assert!(!shared.lock().await.running);
        shared.lock().await.running = true;
        assert!(start(shared.clone(), Some("157.0.8103.39".into()), None)
            .await
            .is_err());
    }
}
