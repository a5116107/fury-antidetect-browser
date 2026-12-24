// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! A team profile whose last session never reached the server.
//!
//! Closing a team profile uploads its bundle. When that upload fails, the
//! session -- cookies, saved passwords, history -- exists only on this machine.
//! The next launch then pulled the server's bundle and unpacked it over the
//! profile directory, file by file, and the older copy replaced the newer one.
//! A tester whose team server sat behind Cloudflare, where every upload broke
//! off, reported it as "Chrome offers to save the password and it is not
//! saved", 27.09.2026.
//!
//! So a failed upload leaves a marker beside the profile directory saying which
//! server version the local copy grew from. The next launch compares:
//!
//! - the server still at that version: nobody else has written since, the local
//!   copy is strictly newer, and it is kept. The next close uploads it on top of
//!   that same version, which the server accepts.
//! - the server has moved on: a colleague uploaded in between, and both copies
//!   hold work. The local one is moved aside, not deleted, and the server's is
//!   used. The log says where the local one went.
//!
//! The marker lives beside the directory, not in it, so that it is never packed
//! into a bundle and never unpacked from one.

use std::{io::Read, path::PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
struct Marker {
    /// The server version the unsent session started from.
    base_version: i32,
    /// When the upload failed, for the person reading the file.
    since: String,
}

fn marker_path(profile_id: &str) -> PathBuf {
    crate::paths::profile_dir(profile_id).with_extension("unsynced.json")
}

/// Record that this profile's local copy holds a session the server lacks.
pub fn mark(profile_id: &str, base_version: i32) {
    let marker = Marker {
        base_version,
        since: time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default(),
    };
    let path = marker_path(profile_id);
    match serde_json::to_vec_pretty(&marker) {
        Ok(bytes) => {
            if let Err(e) = std::fs::write(&path, bytes) {
                tracing::warn!(profile = %profile_id, error = %e, "could not record the unsent session");
            }
        }
        Err(e) => tracing::warn!(error = %e, "could not encode the unsent-session marker"),
    }
}

/// The server version the local copy grew from, if its last session is unsent.
/// Only a missing marker means no unsent session; unreadable recovery data must
/// stop a pull or edit before it can overwrite the local session.
pub fn base(profile_id: &str) -> anyhow::Result<Option<i32>> {
    const MAX_MARKER_BYTES: u64 = 4096;
    let invalid = || crate::ipc::Coded {
        code: "core.sessionRecoveryInvalid",
        message: "core.sessionRecoveryInvalid".into(),
    };
    let path = marker_path(profile_id);
    let path = if path.is_absolute() { path } else {
        std::env::current_dir().map_err(|_| invalid())?.join(path)
    };
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // Windows also reports NotFound when an ancestor is a file. Walk
            // missing parents until an actual directory establishes absence.
            let mut ancestor = path.parent();
            while let Some(parent) = ancestor {
                match std::fs::symlink_metadata(parent) {
                    Ok(metadata) => {
                        anyhow::ensure!(metadata.is_dir() || (metadata.file_type().is_symlink()
                            && std::fs::metadata(parent).is_ok_and(|value| value.is_dir())), invalid());
                        return Ok(None);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => ancestor = parent.parent(),
                    Err(_) => return Err(invalid().into()),
                }
            }
            return Err(invalid().into());
        }
        Err(_) => return Err(invalid().into()),
    };
    // Includes directories, links (even dangling ones), devices and FIFOs.
    anyhow::ensure!(metadata.is_file() && metadata.len() <= MAX_MARKER_BYTES, invalid());
    let file = std::fs::File::open(path).map_err(|_| invalid())?;
    let metadata = file.metadata().map_err(|_| invalid())?;
    anyhow::ensure!(metadata.is_file() && metadata.len() <= MAX_MARKER_BYTES, invalid());
    let mut bytes = Vec::new();
    file.take(MAX_MARKER_BYTES + 1).read_to_end(&mut bytes).map_err(|_| invalid())?;
    anyhow::ensure!(bytes.len() as u64 <= MAX_MARKER_BYTES, invalid());
    let marker: Marker = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    anyhow::ensure!(marker.base_version >= 0 && !marker.since.is_empty(), invalid());
    Ok(Some(marker.base_version))
}

/// The local copy and the server agree again.
pub fn clear(profile_id: &str) {
    let _ = std::fs::remove_file(marker_path(profile_id));
}

/// Move the local copy out of the way, keeping it. Returns where it went.
pub fn set_aside(profile_id: &str) -> anyhow::Result<PathBuf> {
    let dir = crate::paths::profile_dir(profile_id);
    let aside = dir.with_extension(format!("unsent-{}", time::OffsetDateTime::now_utc().unix_timestamp()));
    std::fs::rename(&dir, &aside)?;
    clear(profile_id);
    let _ = std::fs::remove_file(held_path(profile_id));
    Ok(aside)
}

// The other half of the same question: which server version the local copy IS,
// when it is one. Written after a pull has been unpacked and after a push has
// been accepted, and asked for at the next launch so that a profile this
// machine already holds is not downloaded and unpacked over itself.
//
// A session that never reached the server leaves this at the version it grew
// from, beside the marker above, and that is the right answer for it: the
// server at that version means "keep the local copy", which is what `decide`
// says too. A local copy newer than the record -- the agent killed with a
// browser open, nothing pushed and nothing marked -- is kept rather than
// overwritten with the older bundle it grew from, which is what used to happen.

fn held_path(profile_id: &str) -> PathBuf {
    crate::paths::profile_dir(profile_id).with_extension("version")
}

fn epoch_path(profile_id: &str) -> PathBuf {
    crate::paths::profile_dir(profile_id).with_extension("epoch")
}

/// The last server data generation this machine reconciled before opening the
/// browser. Missing means this client has never observed the generation.
pub fn epoch(profile_id: &str) -> anyhow::Result<Option<i64>> {
    let path = epoch_path(profile_id);
    match std::fs::read_to_string(path) {
        Ok(value) => Ok(Some(value.trim().parse().map_err(|_| anyhow::anyhow!("core.sessionRecoveryInvalid"))?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(anyhow::anyhow!("core.sessionRecoveryInvalid")),
    }
}

pub fn record_epoch(profile_id: &str, value: i64) -> anyhow::Result<()> {
    // A first team launch records its epoch before any browser tree exists.
    std::fs::create_dir_all(crate::paths::data_dir().join("profiles"))?;
    std::fs::write(epoch_path(profile_id), value.to_string())?;
    Ok(())
}

/// The server version this machine's copy of the profile is, if it has one.
pub fn held(profile_id: &str) -> Option<i32> {
    if !crate::paths::profile_dir(profile_id).is_dir() {
        return None;
    }
    std::fs::read_to_string(held_path(profile_id)).ok()?.trim().parse().ok()
}

/// The local copy and server version `version` are the same profile.
pub fn record_held(profile_id: &str, version: i32) {
    if let Err(e) = std::fs::write(held_path(profile_id), version.to_string()) {
        tracing::warn!(profile = %profile_id, error = %e, "could not record which version is here");
    }
}

/// What a launch does with the server's bundle.
#[derive(Debug, PartialEq, Eq)]
pub enum Pull {
    /// Unpack it: the local copy has nothing the server lacks.
    Unpack,
    /// Keep the local copy: it is the server's version plus a session the
    /// server never received.
    KeepLocal,
    /// Both moved: keep the local copy aside, then unpack the server's.
    SetAsideThenUnpack,
}

/// `local_base` is the marker's version, `server` the version on offer.
pub fn decide(local_base: Option<i32>, server: i32) -> Pull {
    match local_base {
        None => Pull::Unpack,
        Some(base) if base == server => Pull::KeepLocal,
        Some(_) => Pull::SetAsideThenUnpack,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_unsent_marker_is_not_an_absent_session() {
        let _env = crate::ENV.lock().unwrap_or_else(|error| error.into_inner());
        let home = crate::tmp::TempDir::new("unsynced-marker");
        struct RestoreHome(Option<std::ffi::OsString>);
        impl Drop for RestoreHome {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(value) => std::env::set_var("FURY_HOME", value),
                    None => std::env::remove_var("FURY_HOME"),
                }
            }
        }
        let _restore = RestoreHome(std::env::var_os("FURY_HOME"));
        std::env::set_var("FURY_HOME", &*home);
        let id = "damaged-marker";
        let root = crate::paths::profile_dir(id);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("retained"), b"UNSENT SESSION").unwrap();
        record_held(id, 7);
        assert_eq!(base(id).unwrap(), None);
        for damaged in [b"{\"base_version\":".as_slice(), b"", b"null", b"{}",
            br#"{"base_version":7}"#, br#"{"base_version":7,"since":null}"#,
            br#"{"base_version":"7","since":"SECRET"}"#,
            br#"{"base_version":-1,"since":"SECRET"}"#,
            br#"{"base_version":2147483648,"since":"SECRET"}"#,
            br#"{"base_version":7,"since":""}"#, b"\xffSECRET"] {
            std::fs::write(marker_path(id), damaged).unwrap();
            let error = base(id).expect_err("A damaged recovery marker must not mean no unsent session");
            assert_eq!(error.downcast_ref::<crate::ipc::Coded>().unwrap().code, "core.sessionRecoveryInvalid");
            assert_eq!(format!("{error:#}"), "core.sessionRecoveryInvalid");
            assert_eq!(std::fs::read(marker_path(id)).unwrap(), damaged);
        }
        for version in [0, 7, i32::MAX] {
            mark(id, version);
            assert_eq!(base(id).unwrap(), Some(version));
        }
        let mut padded = std::fs::read(marker_path(id)).unwrap();
        padded.resize(4096, b' ');
        std::fs::write(marker_path(id), &padded).unwrap();
        assert_eq!(base(id).unwrap(), Some(i32::MAX));
        padded.push(b' ');
        std::fs::write(marker_path(id), &padded).unwrap();
        assert!(base(id).is_err(), "Oversized recovery markers are not parsed");
        assert_eq!(std::fs::read(marker_path(id)).unwrap(), padded);
        clear(id);
        std::fs::create_dir(marker_path(id)).unwrap();
        assert!(base(id).is_err(), "A directory is not a missing marker");
        assert!(marker_path(id).is_dir());
        std::fs::remove_dir(marker_path(id)).unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            mark(id, 7);
            let bytes = std::fs::read(marker_path(id)).unwrap();
            let held_file = std::fs::OpenOptions::new().read(true).share_mode(0)
                .open(marker_path(id)).unwrap();
            assert!(base(id).is_err(), "A sharing violation is not a missing marker");
            drop(held_file);
            assert_eq!(std::fs::read(marker_path(id)).unwrap(), bytes);
        }
        #[cfg(unix)]
        {
            let target = home.join("original-marker");
            std::fs::write(&target, b"RECOVERY SECRET").unwrap();
            std::os::unix::fs::symlink(&target, marker_path(id)).unwrap();
            assert!(base(id).is_err(), "A linked recovery marker is not followed");
            assert_eq!(std::fs::read(&target).unwrap(), b"RECOVERY SECRET");
            std::fs::remove_file(&target).unwrap();
            assert!(base(id).is_err(), "A dangling marker is not absent");
            clear(id);
        }
        mark(id, 7);
        assert_eq!(base(id).unwrap(), Some(7), "Repairing the marker allows recovery to retry");
        assert_eq!(decide(base(id).unwrap(), 7), Pull::KeepLocal);
        assert_eq!(decide(base(id).unwrap(), 8), Pull::SetAsideThenUnpack);
        assert_eq!(std::fs::read(root.join("retained")).unwrap(), b"UNSENT SESSION");
        assert_eq!(held(id), Some(7));
        clear(id);
        assert_eq!(base(id).unwrap(), None);
        let relative_home = format!("fury-absent-home-{}", uuid::Uuid::now_v7());
        assert!(!std::path::Path::new(&relative_home).exists());
        std::env::set_var("FURY_HOME", &relative_home);
        assert_eq!(base(id).unwrap(), None, "A missing relative home is still a missing marker");
        std::fs::write(home.join("not-a-directory"), b"PRESERVED").unwrap();
        std::env::set_var("FURY_HOME", home.join("not-a-directory"));
        assert!(base(id).is_err(), "An inaccessible parent is not a missing marker");
    }

    #[test]
    fn an_unsent_session_is_never_overwritten_by_the_version_it_grew_from() {
        assert_eq!(decide(None, 7), Pull::Unpack);
        // The tester's case: upload failed at version 7, server still at 7.
        assert_eq!(decide(Some(7), 7), Pull::KeepLocal);
        // A colleague uploaded 8 meanwhile: keep ours aside, take theirs.
        assert_eq!(decide(Some(7), 8), Pull::SetAsideThenUnpack);
        // First session of a shared profile, never uploaded (base 0), and
        // somebody has uploaded since.
        assert_eq!(decide(Some(0), 1), Pull::SetAsideThenUnpack);
    }
}
