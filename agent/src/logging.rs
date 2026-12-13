// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Where the agent's own account of itself goes.
//!
//! WHY THIS EXISTS. The desktop application starts the agent with all three
//! standard streams on null (desktop/src-tauri/src/agent.rs) — it has to, or
//! Windows draws a console window over the application. Until this file, that
//! meant every line the agent ever wrote went nowhere on the machines that
//! matter: a person whose core would not install had a screenshot and nothing
//! else, and twice on 22.09.2026 that was the whole of the evidence.
//!
//! WHAT IT IS NOT. Not telemetry: nothing here leaves the machine, and there is
//! no code in this program that would send it. The file sits in the data
//! directory, which is owner-only and already holds the profile database —
//! something anyone who can read the log could read instead, and more of it.
//!
//! WHAT IT COSTS, and it is a real cost for this product: a persistent record
//! of when this machine ran profiles. It rotates on startup and defaults to `info`,
//! which is "downloading the core", "the profile closed", not a trace of
//! browsing — and it can be deleted at any time; the agent makes a new one and
//! carries on. FURY_LOG=off disables the file. Stderr stays available.

use std::path::PathBuf;

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Two of these: the one being written and the one before it.
///
/// Four megabytes is thousands of lines at the level this logs, which covers
/// weeks of ordinary use and, more to the point, covers the several days
/// between somebody hitting a problem and somebody asking them for the file.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Starts logging to stderr and, unless turned off, to a file.
///
/// Returns the file it will write to, so the caller can say where it is.
pub fn start() -> Option<PathBuf> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "fury_agent=info".into());

    // A terminal still gets what it always got. The CLI is used by people who
    // are watching it run, and a command whose output moved into a file it does
    // not mention would be worse than one that never had a file.
    let to_stderr = tracing_subscriber::fmt::layer().with_writer(std::io::stderr);

    let path = match std::env::var("FURY_LOG").as_deref() {
        Ok("off") => None,
        _ => prepare_log(crate::paths::log_file()).ok(),
    };

    let file = path.clone().map(|path| {
        // Opening per line lets Windows users move or clear an active log.
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(move || {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .map(BoxedWrite::File)
                    .unwrap_or(BoxedWrite::Sink)
            })
    });
    tracing_subscriber::registry()
        .with(filter)
        .with(to_stderr)
        .with(file)
        .init();
    path
}

/// Prepare the log at startup, retaining the last oversized file.
fn prepare_log(path: PathBuf) -> std::io::Result<PathBuf> {
    let dir = path.parent().expect("log_file always has a parent");
    std::fs::create_dir_all(dir)?;
    // The data directory is owner-only and this is inside it; said again here
    // because a directory created by this function on a machine where the data
    // directory already existed would otherwise inherit whatever the default is.
    let _ = fury_platform::perms::owner_only_dir(dir);

    // Rotation at startup rather than mid-run: the agent is long-lived but not
    // eternal, the check is one stat, and a rotation that can happen while a
    // line is being written is a race for no benefit.
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
        let previous = path.with_extension("log.1");
        // Replace in one rename. If the active file is busy, keep both files.
        let _ = std::fs::rename(&path, &previous);
    }
    Ok(path)
}

/// What the writer closure returns: the file, or somewhere to put the line when
/// there is no file to put it in.
enum BoxedWrite {
    File(std::fs::File),
    Sink,
}

impl std::io::Write for BoxedWrite {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::File(f) => f.write(buf),
            Self::Sink => Ok(buf.len()),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::File(f) => f.flush(),
            Self::Sink => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_busy_active_log_preserves_the_previous_file() {
        use std::os::windows::fs::OpenOptionsExt;

        let home = crate::tmp::TempDir::new("log-busy");
        let path = prepare_log(home.join("logs/agent.log")).unwrap();
        let previous = path.with_extension("log.1");
        std::fs::write(&previous, b"keep").unwrap();
        let busy = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(1 | 2) // Allow reads and writes, but keep Windows from renaming.
            .open(&path)
            .unwrap();
        busy.set_len(MAX_BYTES + 1).unwrap();
        prepare_log(path.clone()).unwrap();
        assert_eq!(std::fs::read(&previous).unwrap(), b"keep");
        assert_eq!(path.metadata().unwrap().len(), MAX_BYTES + 1);
        drop(busy);
        prepare_log(path).unwrap();
        assert_eq!(previous.metadata().unwrap().len(), MAX_BYTES + 1);
    }

    #[test]
    fn a_log_that_has_grown_past_the_cap_is_kept_as_the_previous_one() {
        let home = crate::tmp::TempDir::new("log-rotate");
        let log = home.join("logs/agent.log");
        let previous = log.with_extension("log.1");
        let path = prepare_log(log.clone()).unwrap();
        assert_eq!(path, log);
        assert!(path.parent().unwrap().is_dir());

        // At the threshold both the active file and its predecessor survive.
        std::fs::write(&previous, b"older").unwrap();
        let current = std::fs::File::create(&path).unwrap();
        current.set_len(MAX_BYTES).unwrap();
        prepare_log(log.clone()).unwrap();
        assert_eq!(std::fs::read(&previous).unwrap(), b"older");
        assert_eq!(path.metadata().unwrap().len(), MAX_BYTES);
        current.set_len(MAX_BYTES + 1).unwrap();
        drop(current);
        prepare_log(log.clone()).unwrap();
        assert_eq!(previous.metadata().unwrap().len(), MAX_BYTES + 1);
        assert!(!path.exists());

        // Opening again without an active log must preserve the rotated copy.
        prepare_log(log).unwrap();
        assert_eq!(previous.metadata().unwrap().len(), MAX_BYTES + 1);
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }
}
