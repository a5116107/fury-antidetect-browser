// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! A temporary directory that removes itself.
//!
//! Installers and tests write real files — profile directories, databases, export
//! archives — because the code under test does. Left behind, they accumulate:
//! a few hundred directories in the machine's temp folder after a week of
//! runs, each holding a file called `Cookies`. Harmless, and unsettling to
//! find. So every test directory is owned by a value, and the value cleans up.

#[derive(Debug)]
pub struct TempDir {
    path: std::path::PathBuf,
    keep: bool,
}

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
        Ok(Self { path, keep: false })
    }

    /// Retain this newly owned directory after its durable consumer commits.
    pub fn keep(mut self) {
        self.keep = true;
    }

    /// Let pending async consumers finish while Windows releases SQLite files.
    #[cfg(test)]
    pub async fn close(self) {
        tokio::task::spawn_blocking(move || drop(self)).await.unwrap();
    }
}

impl std::ops::Deref for TempDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if self.keep { return; }
        // A failing test should not also fail to clean up, and a cleanup that
        // panics would hide the assertion that actually failed.
        // SQLite closes its worker-owned Windows handle just after the pool's
        // close notification. A single remove can lose that short race and
        // leave an otherwise completed test database behind.
        for attempt in 0..80 {
            match std::fs::remove_dir_all(&self.path) {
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
                        "Task-owned scratch retained after bounded cleanup: {} ({}; OS code {:?}; {})",
                        self.path.display(),
                        e.kind(), e.raw_os_error(), e
                    );
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test(flavor = "current_thread")]
    async fn async_cleanup_allows_the_runtime_to_release_its_owned_file() {
        let directory = super::TempDir::new("cleanup-async-consumer");
        let path = directory.to_owned();
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().create_new(true).write(true).share_mode(0)
                .open(path.join("fixture.db")).unwrap()
        };
        #[cfg(not(windows))]
        let file = std::fs::File::create(path.join("fixture.db")).unwrap();
        let consumer = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            drop(file);
        });
        directory.close().await;
        consumer.await.unwrap();
        assert!(!path.exists(), "Cleanup must not block the runtime that owns its file");
    }

    #[test]
    fn committed_data_is_kept_but_uncommitted_data_is_reclaimed() {
        let root = super::TempDir::new("import-lifecycle");
        let committed = root.join("committed");
        let pending = root.join("pending");
        super::TempDir::create(committed.clone()).unwrap().keep();
        drop(super::TempDir::create(pending.clone()).unwrap());
        assert!(committed.is_dir());
        assert!(!pending.exists());
    }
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
        let path = temp.path.clone();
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
        let path = temp.path.clone();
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
