// SPDX-License-Identifier: AGPL-3.0-or-later
//! Installed Chromium versions: immutable verified trees and OS-held use leases.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};
pub mod profile;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub release: String,
    pub archive: String,
    pub size: u64,
    pub sha256: String,
    pub recommended: bool,
}
impl Release {
    pub fn is_gecko(&self)->bool {fury_shared::overrides::camoufox_version(&self.version).is_some()}
    pub fn download_url(&self)->String {
        if self.is_gecko(){format!("https://github.com/daijro/camoufox/releases/download/{}/{}",self.release,self.archive)}
        else{format!("https://github.com/furyteamtop/fury-antidetect-browser/releases/download/v{}/{}",self.release,self.archive)}
    }
}

pub fn catalogue() -> Vec<Release> {
    #[cfg(windows)]
    let mut releases:Vec<Release> = [
        (
            "158.0.8127.89",
            "0.7.2",
            154432780,
            "8b47a53e413d15f63787852216ca0fa14ca46197ea12100ecdadb09dac27b8a6",
            true,
        ),
        (
            "157.0.8103.39",
            "0.5.0",
            150550308,
            "af9d5559ca1e147bad8123a5c41d68d3a12cc15357901ffdd8ddc46333f3cae4",
            false,
        ),
    ]
    .into_iter()
    .map(|(version, release, size, sha256, recommended)| Release {
        version: version.into(),
        release: release.into(),
        archive: format!("fury-core-{release}-windows-x64.tar.xz"),
        size,
        sha256: sha256.into(),
        recommended,
    })
    .collect();
    #[cfg(not(windows))]
    let mut releases:Vec<Release>=Vec::new();
    if let Some(release)=crate::gecko::release(){releases.push(release);}
    releases
}

pub fn release(version: &str) -> Result<Release> {
    catalogue()
        .into_iter()
        .find(|r| r.version == version)
        .context("core.unsupported")
}

pub fn root() -> PathBuf {
    crate::paths::data_dir().join("core-versions")
}

pub fn directory(version: &str) -> Result<PathBuf> {
    ensure!(fury_shared::overrides::valid_core_version(version),"core.invalid");
    Ok(root().join(version))
}

pub fn digest(path: &Path) -> Result<String> {
    let mut source = File::open(path)?;
    let mut digest = Sha256::new();
    let mut bytes = [0; 128 * 1024];
    loop {
        let n = source.read(&mut bytes)?;
        if n == 0 {
            break;
        }
        digest.update(&bytes[..n]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// Explicit local-source qualification, never an official archive identity.
/// Resource saving is not a host-owner security boundary; stale/absent evidence
/// must nevertheless never turn an enabled setting into a silent no-op.
pub fn validate_resource_policy(exe: &Path, policy: &fury_shared::resource_policy::ResourcePolicy) -> Result<()> {
    policy.validate().map_err(anyhow::Error::msg)?;
    if !policy.enabled() {
        return Ok(());
    }
    let verify = || -> Result<()> {
        ensure!(crate::gecko::is_binary(exe), "not Gecko");
        crate::gecko::validate_bundle(exe)?;
        let root = exe.parent().context("core root")?;
        let path = root.join("manifest.json");
        let file = File::open(path)?;
        ensure!(file.metadata()?.is_file(), "regular qualification file");
        let mut bytes = Vec::new();
        file.take(32 * 1024 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 32 * 1024, "bounded qualification");
        let manifest: serde_json::Value = serde_json::from_slice(&bytes)?;
        ensure!(manifest["schema"] == "fury.local-source-qualification.v1"
            && manifest["version"] == crate::gecko::ID
            && manifest.pointer("/capabilities/resource_policy").and_then(serde_json::Value::as_u64) == Some(1)
            && manifest["executable"].as_str() == exe.file_name().and_then(|name| name.to_str()), "resource capability");
        let executable = exe.file_name().and_then(|name| name.to_str()).context("executable")?;
        let library = if cfg!(windows) { "xul.dll" } else { "libxul.so" };
        for name in [executable, library, "application.ini", "platform.ini", "properties.json", "camoufox.cfg", "omni.ja", "browser/omni.ja"] {
            let expected = manifest["files_sha256"][name].as_str().context("file identity")?;
            ensure!(expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit())
                && digest(&root.join(name))? == expected, "qualified bytes changed");
        }
        Ok(())
    };
    verify().map_err(|_| anyhow::anyhow!(fury_shared::resource_policy::UNSUPPORTED))
}

pub fn verify_archive(path: &Path, release: &Release) -> Result<()> {
    ensure!(
        path.is_file() && path.metadata()?.len() == release.size,
        "core.sizeMismatch"
    );
    ensure!(digest(path)? == release.sha256, "core.hashMismatch");
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub version: String,
    pub release: String,
    pub archive_sha256: String,
    pub executable: PathBuf,
    pub executable_sha256: String,
}

pub fn write_manifest(staging: &Path, exe: &Path, release: &Release) -> Result<()> {
    let manifest = Manifest {
        schema: 1,
        version: release.version.clone(),
        release: release.release.clone(),
        archive_sha256: release.sha256.clone(),
        executable: exe.strip_prefix(staging)?.into(),
        executable_sha256: digest(exe)?,
    };
    std::fs::write(
        staging.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(())
}

pub fn managed(version: &str) -> Result<PathBuf> {
    let dir = directory(version)?;
    let path = dir.join("manifest.json");
    ensure!(
        path.metadata().is_ok_and(|m| m.len() <= 16384),
        "core.missing"
    );
    let manifest: Manifest =
        serde_json::from_slice(&std::fs::read(path)?).context("core.damaged")?;
    let known = release(version)?;
    ensure!(
        manifest.schema == 1
            && manifest.version == version
            && manifest.release == known.release
            && manifest.archive_sha256 == known.sha256,
        "core.damaged"
    );
    ensure!(
        !manifest.executable.as_os_str().is_empty()
            && manifest
                .executable
                .components()
                .all(|p| matches!(p, Component::Normal(_))),
        "core.damaged"
    );
    let exe = dir.join(&manifest.executable);
    ensure!(
        exe.canonicalize().context("core.damaged")?.starts_with(dir.canonicalize().context("core.damaged")?),
        "core.damaged"
    );
    ensure!(
        digest(&exe)? == manifest.executable_sha256
            && (if known.is_gecko(){crate::gecko::validate_bundle(&exe).is_ok()}else{crate::core_version(&exe).as_deref()==Some(version)}),
        "core.damaged"
    );
    Ok(exe)
}

/// Shared for the whole browser lifetime; installs/removal require exclusivity.
pub fn lease(version: Option<&str>, exclusive: bool) -> Result<File> {
    let path = if let Some(version) = version {
        directory(version)?;
        let locks = root().join(".locks");
        std::fs::create_dir_all(&locks)?;
        locks.join(format!("{version}.lock"))
    } else {
        crate::paths::core_dir().with_extension("install.lock")
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    if exclusive {
        file.try_lock().context("core.inUse")?;
    } else {
        file.try_lock_shared().context("core.inUse")?;
    }
    Ok(file)
}

pub struct Selection {
    pub path: PathBuf,
    pub version: String,
    pub lease: File,
}

pub fn select(pin: Option<&str>) -> Result<Selection> {
    if let Some(version) = pin {
        directory(version)?;
        #[cfg(windows)]
        release(version)?;
        if let Some(default) =
            crate::core_binary().filter(|p| crate::core_version(p).as_deref() == Some(version))
        {
            let lease = lease(None, false)?;
            ensure!(
                crate::core_version(&default).as_deref() == Some(version),
                "core.changed"
            );
            return Ok(Selection {
                path: default,
                version: version.into(),
                lease,
            });
        }
        let lease = lease(Some(version), false)?;
        return Ok(Selection {
            path: managed(version)?,
            version: version.into(),
            lease,
        });
    }
    let lease = lease(None, false)?;
    let path = crate::core_binary()
        .filter(|p| crate::core_outdated(p).is_none())
        .context("core.missing")?;
    #[cfg(target_os = "linux")]
    let version = crate::core_version(&path).context("core.invalid")?;
    #[cfg(not(target_os = "linux"))]
    let version = crate::core_version(&path).unwrap_or_else(|| crate::CHROME_FULL_VERSION.into());
    Ok(Selection {
        path,
        version,
        lease,
    })
}

#[derive(Debug, Serialize)]
pub struct Installed {
    pub version: String,
    pub managed: bool,
    pub valid: bool,
    pub references: usize,
}

pub async fn inventory(store: &crate::store::Store) -> Result<serde_json::Value> {
    let mut profiles = store.profiles(None).await?;
    profiles.extend(store.deleted_profiles().await?);
    let mut versions = Vec::new();
    for profile in profiles {
        if let Some(version) = profile.overrides.core_version {
            versions.push(version);
        }
        if uuid::Uuid::parse_str(&profile.id).is_ok() {
            if let Some(recovery) = profile::status(&profile.id)? {
                if let Some(version) = recovery.old {
                    versions.push(version);
                }
            }
        }
    }
    let installed = tokio::task::spawn_blocking(move || {
        let mut rows = Vec::new();
        if let Some(version) = crate::core_binary().and_then(|p| crate::core_version(&p)) {
            rows.push(Installed {
                references: versions.iter().filter(|v| **v == version).count(),
                version,
                managed: false,
                valid: true,
            });
        }
        for release in catalogue() {
            if directory(&release.version)?.exists() {
                rows.push(Installed {
                    references: versions.iter().filter(|v| **v == release.version).count(),
                    valid: managed(&release.version).is_ok(),
                    version: release.version,
                    managed: true,
                });
            }
        }
        Ok::<_, anyhow::Error>(rows)
    })
    .await??;
    Ok(serde_json::json!({"installed":installed,"available":catalogue()}))
}

pub async fn remove(store: &crate::store::Store, version: &str) -> Result<()> {
    release(version)?;
    let mut profiles = store.profiles(None).await?;
    profiles.extend(store.deleted_profiles().await?);
    ensure!(
        !profiles
            .iter()
            .any(|p| p.overrides.core_version.as_deref() == Some(version)),
        "core.referenced"
    );
    let version = version.to_owned();
    for profile in &profiles {
        if uuid::Uuid::parse_str(&profile.id).is_ok() {
            ensure!(
                !profile::status(&profile.id)?
                    .is_some_and(|r| r.old.as_deref() == Some(version.as_str())),
                "core.referenced"
            );
        }
    }
    tokio::task::spawn_blocking(move || {
        let _lease = lease(Some(&version), true)?;
        let dir = directory(&version)?;
        if dir.exists() {
            ensure!(
                !std::fs::symlink_metadata(&dir)?.file_type().is_symlink(),
                "core.damaged"
            );
            std::fs::remove_dir_all(dir).context("core.removeFailed")?;
        }
        for suffix in ["previous", "incoming"] {
            let path = root().join(format!("{version}.{suffix}"));
            if path.exists() {
                ensure!(
                    !std::fs::symlink_metadata(&path)?.file_type().is_symlink(),
                    "core.damaged"
                );
                std::fs::remove_dir_all(path).context("core.removeFailed")?;
            }
        }
        Ok(())
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resource_policy_requires_current_qualified_bytes_but_defaults_keep_old_cores() {
        use fury_shared::resource_policy::{ResourcePolicy, UNSUPPORTED};
        use serde_json::json;
        let dir = crate::tmp::TempDir::new("resource-policy-core");
        std::fs::create_dir(dir.join("browser")).unwrap();
        let leaf = if cfg!(windows) { "camoufox.exe" } else { "camoufox" };
        let exe = dir.join(leaf);
        let library = if cfg!(windows) { "xul.dll" } else { "libxul.so" };
        let files = [leaf, library, "application.ini", "platform.ini", "properties.json", "camoufox.cfg", "omni.ja", "browser/omni.ja"];
        let enabled = ResourcePolicy { block_video: true, ..Default::default() };
        assert!(validate_resource_policy(&exe, &ResourcePolicy::default()).is_ok());
        assert_eq!(validate_resource_policy(&exe, &enabled).unwrap_err().to_string(), UNSUPPORTED);
        let mut hashes = serde_json::Map::new();
        for name in files {
            let body = if name == "application.ini" { format!("Name=Camoufox\nVersion={}\n", crate::gecko::VERSION) } else { name.to_owned() };
            std::fs::write(dir.join(name), &body).unwrap();
            hashes.insert(name.into(), json!(digest(&dir.join(name)).unwrap()));
        }
        let manifest = json!({"schema":"fury.local-source-qualification.v1", "version": crate::gecko::ID,
            "executable":leaf,"files_sha256":hashes,"capabilities":{"resource_policy":1}});
        let path = dir.join("manifest.json");
        let write = |m: &serde_json::Value| std::fs::write(&path, serde_json::to_vec(m).unwrap()).unwrap();
        write(&manifest);
        assert!(validate_resource_policy(&exe, &enabled).is_ok());
        for name in files {
            let original = std::fs::read(dir.join(name)).unwrap();
            std::fs::write(dir.join(name), b"changed").unwrap();
            assert_eq!(validate_resource_policy(&exe, &enabled).unwrap_err().to_string(), UNSUPPORTED, "{name}");
            std::fs::write(dir.join(name), original).unwrap();
        }
        for (pointer, value) in [("/schema", json!(1)), ("/version", json!("other")),
                                  ("/executable", json!("../camoufox")), ("/capabilities/resource_policy", json!(true)),
                                  ("/capabilities/resource_policy", json!(2))] {
            let mut invalid = manifest.clone(); *invalid.pointer_mut(pointer).unwrap() = value;
            write(&invalid);
            assert_eq!(validate_resource_policy(&exe, &enabled).unwrap_err().to_string(), UNSUPPORTED);
        }
        std::fs::write(&path, vec![b' '; 32769]).unwrap();
        assert_eq!(validate_resource_policy(&exe, &enabled).unwrap_err().to_string(), UNSUPPORTED);
        assert!(validate_resource_policy(&exe, &ResourcePolicy::default()).is_ok());
    }

    #[test]
    fn explicit_gecko_development_core_keeps_its_pin_without_archive_identity() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = crate::tmp::TempDir::new("gecko-development-core");
        let bundle = dir.join("local-build");
        std::fs::create_dir(&bundle).unwrap();
        let leaf = if cfg!(windows) {
            "camoufox.exe"
        } else {
            "camoufox"
        };
        let exe = bundle.join(leaf);
        std::fs::write(&exe, b"local fixture; not executed").unwrap();
        let ini = format!(
            "Name=Camoufox{line}Version={}{line}",
            crate::gecko::VERSION,
            line = char::from(10)
        );
        std::fs::write(bundle.join("application.ini"), &ini).unwrap();
        for file in ["platform.ini", "omni.ja", "properties.json", "camoufox.cfg"] {
            std::fs::write(bundle.join(file), b"fixture").unwrap();
        }
        let old_home = std::env::var_os("FURY_HOME");
        let old_core = std::env::var_os("FURY_CORE");
        std::env::set_var("FURY_HOME", &*dir);
        std::env::set_var("FURY_CORE", &exe);
        let result = std::panic::catch_unwind(|| {
            let selected = select(Some(crate::gecko::ID)).unwrap();
            assert_eq!(selected.path, exe);
            assert_eq!(selected.version, crate::gecko::ID);
            assert!(
                lease(None, true).is_err(),
                "Developer cores keep the existing use lease"
            );
            drop(selected);
            assert!(
                !root().exists(),
                "Explicit developer selection needs no managed manifest"
            );
            assert!(select(Some("camoufox-158.0-beta.1")).is_err());
            for file in [
                leaf,
                "application.ini",
                "platform.ini",
                "omni.ja",
                "properties.json",
                "camoufox.cfg",
            ] {
                let path = bundle.join(file);
                let saved = std::fs::read(&path).unwrap();
                std::fs::write(&path, b"").unwrap();
                assert!(select(Some(crate::gecko::ID)).is_err(), "{file}");
                std::fs::write(path, saved).unwrap();
            }
            for invalid in [
                ini.replace("Camoufox", "OtherApp"),
                ini.replace(crate::gecko::VERSION, "158.0-beta.1"),
            ] {
                std::fs::write(bundle.join("application.ini"), invalid).unwrap();
                assert!(select(Some(crate::gecko::ID)).is_err());
            }
            std::fs::write(bundle.join("application.ini"), ini).unwrap();
            let managed_dir = directory(crate::gecko::ID).unwrap();
            std::fs::create_dir_all(&managed_dir).unwrap();
            std::fs::write(managed_dir.join("manifest.json"),
                    br#"{"schema":"fury.local-source-qualification.v1","version":"camoufox-159.0-beta.43"}"#).unwrap();
            assert_eq!(
                managed(crate::gecko::ID).unwrap_err().to_string(),
                "core.damaged"
            );
            std::env::set_var("FURY_CORE", dir.join("missing-developer-core"));
            assert_eq!(
                crate::core_version(&exe),
                None,
                "Non-explicit bundles retain their original version path"
            );
            assert!(
                select(Some(crate::gecko::ID)).is_err(),
                "A different/missing explicit path never admits this bundle"
            );
        });
        for (key, value) in [("FURY_HOME", old_home), ("FURY_CORE", old_core)] {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn a_linux_default_without_version_evidence_never_claims_the_build_version() {
        use std::os::unix::fs::PermissionsExt;
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = crate::tmp::TempDir::new("linux-core-selection");
        let exe = dir.join("chrome");
        std::fs::write(&exe, b"#!/bin/sh\nprintf 'not a version\\n'\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        let home = std::env::var_os("FURY_HOME");
        let core = std::env::var_os("FURY_CORE");
        std::env::set_var("FURY_HOME", &*dir);
        std::env::set_var("FURY_CORE", &exe);
        let denied = select(None).is_err();
        for (key, value) in [("FURY_HOME", home), ("FURY_CORE", core)] {
            match value {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
        assert!(
            denied,
            "An unreadable Linux version must not become an invented 158 identity"
        );
    }
    #[test]
    fn catalogue_has_real_distinct_versions_and_safe_pinned_assets() {
        for item in catalogue() {
            assert!(directory(&item.version).unwrap().starts_with(root()));
            assert_eq!(item.sha256.len(), 64);
            assert!(item.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(item.size > 100_000_000 && item.size < 2 * 1024 * 1024 * 1024);
            if item.is_gecko() {
                assert_eq!(item.version, crate::gecko::ID);
                assert!(!item.recommended);
                assert!(item.archive.ends_with(".zip"));
                assert!(item.download_url().starts_with("https://github.com/daijro/camoufox/releases/"));
            }
        }
        for value in [
            "../158",
            "158.0.1.2/../x",
            "C:\\browser",
            "158",
            "158.0.1.2\0",
        ] {
            assert!(directory(value).is_err());
        }
    }
    #[test]
    fn a_damaged_pin_keeps_its_repair_code_instead_of_becoming_missing() {
        let _guard=crate::ENV.lock().unwrap_or_else(|e|e.into_inner());
        let home=crate::tmp::TempDir::new("core-repair-code");
        let old=std::env::var_os("FURY_HOME");std::env::set_var("FURY_HOME",&*home);
        let pin=crate::gecko::ID;
        assert_eq!(select(Some(pin)).err().unwrap().to_string(),"core.missing");
        let dir=directory(pin).unwrap();std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"),b"{}").unwrap();
        assert_eq!(select(Some(pin)).err().unwrap().to_string(),"core.damaged");
        match old {Some(value)=>std::env::set_var("FURY_HOME",value),None=>std::env::remove_var("FURY_HOME")};
    }
    #[test]
    fn corrupt_or_truncated_archives_never_become_install_candidates() {
        let dir = crate::tmp::TempDir::new("core-catalogue");
        let file = dir.join("core.tar.xz");
        std::fs::write(&file, b"changed").unwrap();
        let mut release = Release {
            version: "158.0.1.2".into(),
            release: "0.7.2".into(),
            archive: "core.tar.xz".into(),
            size: 6,
            sha256: "0".repeat(64),
            recommended: true,
        };
        assert!(verify_archive(&file, &release)
            .unwrap_err()
            .to_string()
            .contains("sizeMismatch"));
        release.size = 7;
        assert!(verify_archive(&file, &release)
            .unwrap_err()
            .to_string()
            .contains("hashMismatch"));
        release.sha256 = digest(&file).unwrap();
        assert!(verify_archive(&file, &release).is_ok());
    }
    #[test]
    fn real_os_use_lease_blocks_replacement_and_is_released() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = crate::tmp::TempDir::new("core-use-lease");
        let before = std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME", &*dir);
        let a = lease(Some("157.0.8103.39"), false).unwrap();
        let b = lease(Some("157.0.8103.39"), false).unwrap();
        let denied = lease(Some("157.0.8103.39"), true).is_err();
        drop(a);
        drop(b);
        let exclusive = lease(Some("157.0.8103.39"), true);
        let released = exclusive.is_ok();
        drop(exclusive);
        match before {
            Some(v) => std::env::set_var("FURY_HOME", v),
            None => std::env::remove_var("FURY_HOME"),
        };
        assert!(denied && released);
    }
}
