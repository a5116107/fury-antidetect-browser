// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! A temporary directory that removes itself.
//!
//! Installers and tests write real files — profile directories, databases, export
//! archives — because the code under test does. Left behind, they accumulate:
//! a few hundred directories in the machine's temp folder after a week of
//! runs, each holding a file called `Cookies`. Harmless, and unsettling to
//! find. So every test directory is owned by a value, and the value cleans up.

pub struct TempDir(std::path::PathBuf);

impl TempDir {
    /// A fresh directory tagged with what it is for, so a run interrupted
    /// before `Drop` leaves something identifiable rather than a bare uuid.
    #[cfg(test)]
    pub fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("fury-{tag}-{}", uuid::Uuid::now_v7()));
        Self::create(d).unwrap()
    }

    /// Own only a directory created by this call, never pre-existing data.
    pub fn create(path: std::path::PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl std::ops::Deref for TempDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A failing test should not also fail to clean up, and a cleanup that
        // panics would hide the assertion that actually failed.
        // SQLite closes its worker-owned Windows handle just after the pool's
        // close notification. A single remove can lose that short race and
        // leave an otherwise completed test database behind.
        for attempt in 0..80 {
            match std::fs::remove_dir_all(&self.0) {
                Ok(()) => return,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(e)
                    if cfg!(windows)
                        && matches!(e.raw_os_error(), Some(5 | 32 | 33 | 145))
                        && attempt < 79 =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(e) => {
                    eprintln!(
                        "Task-owned scratch retained after bounded cleanup: {} ({})",
                        self.0.display(),
                        e.kind()
                    );
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_preexisting_directory_is_not_owned_or_removed() {
        let root = super::TempDir::new("cleanup-ownership");
        let path = root.join("existing");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("keep"), b"PRESERVED").unwrap();
        assert!(super::TempDir::create(path.clone()).is_err());
        assert_eq!(std::fs::read(path.join("keep")).unwrap(), b"PRESERVED");
    }

    #[test]
    fn task_scratch_is_reclaimed_after_a_brief_windows_handle_release() {
        let temp = super::TempDir::new("cleanup-lifecycle");
        let path = temp.0.clone();
        let file = std::fs::File::create(path.join("fixture.db")).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(40));
            drop(file);
        });
        drop(temp);
        release.join().unwrap();
        assert!(
            !path.exists(),
            "Scratch must not survive the owned consumer's exit"
        );
    }

    #[cfg(windows)]
    #[test]
    fn native_exclusive_handle_is_released_before_owned_scratch_cleanup_finishes() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = super::TempDir::new("cleanup-lifecycle");
        let path = temp.0.clone();
        let file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(path.join("fixture.db"))
            .unwrap();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(600));
            drop(file);
        });
        drop(temp);
        worker.join().unwrap();
        let reclaimed = !path.exists();
        if !reclaimed {
            std::fs::remove_dir_all(&path).unwrap();
        }
        assert!(
            reclaimed,
            "The bounded producer must wait for its actual exclusive Windows handle"
        );
    }
}
