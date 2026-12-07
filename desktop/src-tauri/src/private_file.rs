// SPDX-License-Identifier: AGPL-3.0-or-later
//! A Cookie export and a recovery key must not truncate a previous good file.
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
pub fn write(path: &Path, body: &[u8]) -> io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if !meta.is_file() || meta.file_type().is_symlink() || meta.permissions().readonly() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Target is not a writable regular file",
            ));
        }
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Target has no parent"))?;
    let temp = parent.join(format!(".fury-private-{}.tmp", uuid::Uuid::now_v7()));
    let mut created = false;
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        created = true;
        file.write_all(body)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() && created {
        match fs::remove_file(&temp) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_exports_replace_only_on_success_and_reclaim_failed_scratch() {
        let root = std::env::temp_dir().join(format!("fury-private-file-{}", uuid::Uuid::now_v7()));
        fs::create_dir(&root).unwrap();
        let result = std::panic::catch_unwind(|| {
            let path = root.join("export.json");
            write(&path, b"COOKIE_FIXTURE").unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"COOKIE_FIXTURE");
            write(&path, b"RECOVERY_FIXTURE").unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"RECOVERY_FIXTURE");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
            let permissions=fs::metadata(&path).unwrap().permissions();
            let mut readonly=permissions.clone();readonly.set_readonly(true);fs::set_permissions(&path,readonly).unwrap();
            let denied=write(&path,b"DENIED_REPLACEMENT");
            fs::set_permissions(&path,permissions).unwrap();
            assert_eq!(denied.unwrap_err().kind(),io::ErrorKind::PermissionDenied);
            assert_eq!(fs::read(&path).unwrap(),b"RECOVERY_FIXTURE");
            let directory = root.join("not-file");
            fs::create_dir(&directory).unwrap();
            assert!(write(&directory, b"REJECTED").is_err());
            assert!(write(&root.join("missing/file.json"), b"REJECTED").is_err());
            assert!(write(&root.join("x".repeat(300)), b"POST_OPEN_FAILURE").is_err());
            assert_eq!(fs::read(&path).unwrap(), b"RECOVERY_FIXTURE");
            assert!(fs::read_dir(&root).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".fury-private-")));
        });
        fs::remove_dir_all(&root).unwrap();
        result.unwrap();
    }
}
