// SPDX-License-Identifier: AGPL-3.0-or-later
//! Complete local snapshots, kept distinct from copying one project.
mod archive;
mod jobs;
#[cfg(test)]
mod tests;
pub(crate) use jobs::{Jobs, Operation, Request, Status};

use std::{collections::{BTreeMap, HashSet}, fs::File, io::{Read, Write}, path::{Component, Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, Ordering}}};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use fury_shared::backup_preference_key;
use crate::{store::Store, tmp::TempDir, vault::Vault};

const ROOTS: &[&str] = &["profiles", "devices", "personas", "blocklists", "extensions", "templates.json",
    "farms.json", "bookmarks.json", "extension-keys.json"];
const MAX_DECODED: u64 = 128 * 1024 * 1024 * 1024;
const MAX_FILES: usize = 100_000;
const MAX_METADATA: u64 = 8 * 1024 * 1024;
const MAX_INVENTORY: u64 = 32 * 1024 * 1024;
pub(crate) const DEFAULT_LIMIT: u64 = 10 * 1024 * 1024 * 1024;

pub(crate) struct KeyMaterial {
    pub salt: [u8; 16],
    pub key: [u8; 32],
}

impl KeyMaterial {
    pub fn derive(password: &str) -> Result<Self> {
        ensure!(password.chars().count() >= 8, "backup.passphraseShort");
        let salt = fury_shared::keys::new_salt();
        Ok(Self { key: fury_shared::keys::user_key(password, &salt)?, salt })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Summary {
    pub id: String,
    pub created_at: String,
    pub app_version: String,
    pub profiles: usize,
    pub proxies: usize,
    pub cookie_profiles: usize,
    pub files: usize,
    pub plain_bytes: u64,
    pub bytes: u64,
    pub sha256: String,
    pub path: String,
}

pub(crate) async fn history(store: &Store) -> Result<Vec<Summary>> {
    let saved = store.local_value("backup_history").await?;
    Ok(saved.map(serde_json::from_value).transpose()?.unwrap_or_default())
}

async fn record_history(store: &Store, summary: &Summary) -> Result<()> {
    let mut entries = history(store).await?;
    entries.insert(0, summary.clone());
    entries.truncate(1000);
    store.save_local_value("backup_history", Some(&serde_json::to_value(entries)?)).await
}

// Publication has already succeeded. A separate history failure must not prompt a second creation.
pub(crate) async fn published_result(store: &Store, summary: Summary) -> Result<serde_json::Value> {
    let saved = record_history(store, &summary).await.is_ok();
    let mut result = serde_json::to_value(summary)?;
    if !saved {
        result["history_saved"] = false.into();
    }
    Ok(result)
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    schema: u32,
    id: String,
    created_at: String,
    app_version: String,
    platform: String,
    profiles: usize,
    proxies: usize,
    // Authenticated inside the passphrase envelope, never a public summary.
    vault_key: String,
    cookie_keys: BTreeMap<String, String>,
    ui: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Entry {
    path: String,
    bytes: u64,
    sha256: String,
}

#[derive(Default)]
struct Inventory { entries: Vec<Entry>, bytes: u64 }

#[derive(Debug, Serialize)]
pub(crate) struct Restored {
    pub id: String,
    pub path: String,
    pub profiles: usize,
    pub proxies: usize,
    pub cookie_profiles: usize,
    pub files: usize,
    pub plain_bytes: u64,
}

pub(crate) fn cancelled(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "backup.cancelled"); Ok(())
}

fn display_path(path: &Path) -> String {
    let value = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(tail) = value.strip_prefix(r"\\?\UNC\") { return format!(r"\\{tail}"); }
        if let Some(tail) = value.strip_prefix(r"\\?\") { return tail.to_owned(); }
    }
    value.into_owned()
}

fn safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|part| match part {
        Component::Normal(name) => !name.to_string_lossy().contains([':', '\\']),
        _ => false,
    })
}

fn allowed_file(path: &Path) -> bool {
    if path == Path::new("workspace/fury.db") { return true; }
    let Ok(rest) = path.strip_prefix("workspace") else { return false; };
    rest.components().next().is_some_and(|part| ROOTS.iter().any(|root| part.as_os_str() == *root))
}

enum UiSource { Snapshot, Archive }

fn validated_ui(mut ui: BTreeMap<String, String>, source: UiSource) -> Result<BTreeMap<String, String>> {
    // Enforce both limits before dropping obsolete entries from schema 1 archives.
    ensure!(serde_json::to_vec(&ui)?.len() as u64 <= MAX_METADATA / 2, "backup.preferencesTooLarge");
    for (key, value) in &ui {
        ensure!(value.len() <= 2 * 1024 * 1024, "backup.preferencesInvalid");
        if !backup_preference_key(key) {
            ensure!(matches!(source, UiSource::Archive) && (key.starts_with("fury.sort.")
                || key.starts_with("fury.workspace.profiles:local")), "backup.preferencesInvalid");
        }
    }
    if matches!(source, UiSource::Archive) { ui.retain(|key, _| backup_preference_key(key)); }
    Ok(ui)
}

struct BoundedWriter<W> {
    inner: W, bytes: u64, limit: u64, cancel: Arc<AtomicBool>,
}

impl<W: Write> Write for BoundedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) { return Err(std::io::Error::other("backup.cancelled")); }
        if self.bytes + bytes.len() as u64 > self.limit { return Err(std::io::Error::other("backup.sizeLimit")); }
        let written = self.inner.write(bytes)?; self.bytes += written as u64; Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> { self.inner.flush() }
}

fn append_bytes<W: Write>(tar: &mut tar::Builder<W>, path: &str, bytes: &[u8]) -> Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(bytes.len() as u64); header.set_mode(0o600); header.set_cksum();
    tar.append_data(&mut header, path, bytes)?; Ok(())
}

struct HashedReader<R> { inner: R, hash: Sha256, count: u64 }
impl<R: Read> Read for HashedReader<R> {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(bytes)?; self.hash.update(&bytes[..read]); self.count += read as u64; Ok(read)
    }
}

fn append_file<W: Write>(tar: &mut tar::Builder<W>, source: &Path, path: &Path, inventory: &mut Inventory, cancel: &AtomicBool) -> Result<()> {
    cancelled(cancel)?;
    ensure!(safe_relative(path) && allowed_file(path) && inventory.entries.len() < MAX_FILES, "backup.pathInvalid");
    let before = std::fs::symlink_metadata(source)?;
    ensure!(before.is_file() && !before.file_type().is_symlink(), "backup.linksUnsupported");
    ensure!(inventory.bytes.saturating_add(before.len()) <= MAX_DECODED, "backup.sizeLimit");
    let mut file = HashedReader { inner: File::open(source)?, hash: Sha256::new(), count: 0 };
    let mut header = tar::Header::new_gnu();
    header.set_size(before.len()); header.set_mode(0o600); header.set_mtime(0); header.set_cksum();
    tar.append_data(&mut header, path, &mut file)?;
    let after = file.inner.metadata()?;
    ensure!(file.count == before.len() && after.len() == before.len() && after.modified()? == before.modified()?, "backup.dataChanged");
    inventory.bytes += file.count;
    inventory.entries.push(Entry { path: path.to_string_lossy().replace('\\', "/"), bytes: file.count, sha256: crate::bundle::hex(&file.hash.finalize()) });
    Ok(())
}

fn walk<W: Write>(tar: &mut tar::Builder<W>, home: &Path, relative: &Path, swaps: &BTreeMap<PathBuf, PathBuf>, inventory: &mut Inventory, cancel: &AtomicBool) -> Result<()> {
    cancelled(cancel)?;
    let path = home.join(relative);
    // The exact same cache/account-state boundary as existing team bundles.
    if let Ok(rest) = relative.strip_prefix("profiles") {
        let mut components = rest.components(); components.next();
        if !crate::bundle::include_profile_path(components.as_path()) { return Ok(()); }
    }
    if let Some(source) = swaps.get(relative) {
        return append_file(tar, source, &Path::new("workspace").join(relative), inventory, cancel);
    }
    let metadata = std::fs::symlink_metadata(&path)?;
    ensure!(!metadata.file_type().is_symlink(), "backup.linksUnsupported");
    if metadata.is_dir() {
        let mut children: Vec<_> = std::fs::read_dir(path)?.collect::<std::io::Result<_>>()?;
        children.sort_by_key(|entry| entry.file_name());
        for entry in children { walk(tar, home, &relative.join(entry.file_name()), swaps, inventory, cancel)?; }
    } else {
        // A previous SQLite jar's journal must not accompany a rewritten jar.
        let name = relative.to_string_lossy();
        if ["-journal", "-wal", "-shm"].iter().any(|suffix| name.strip_suffix(suffix)
            .is_some_and(|base| swaps.contains_key(Path::new(base)))) { return Ok(()); }
        append_file(tar, &path, &Path::new("workspace").join(relative), inventory, cancel)?;
    }
    Ok(())
}

fn read_metadata<R: Read>(entry: &mut tar::Entry<R>, limit: u64) -> Result<Vec<u8>> {
    ensure!(entry.size() <= limit, "backup.metadataTooLarge");
    let mut bytes = Vec::new(); entry.read_to_end(&mut bytes)?; Ok(bytes)
}

fn version_supported(version: &str) -> bool {
    let parse = |value: &str| value.split('.').map(str::parse::<u32>).collect::<std::result::Result<Vec<_>, _>>();
    match (parse(version), parse(env!("CARGO_PKG_VERSION"))) {
        (Ok(version), Ok(current)) => version.len() == 3 && version[0] == current[0] && version <= current,
        _ => false,
    }
}

/// Parse/verify the entire archive, including final STREAM authentication. A
/// validator shares this exact parser with recovery; no success-by-magic check.
fn unpack<R: Read>(reader: R, dest: Option<&Path>, cancel: &AtomicBool) -> Result<(Manifest, Vec<Entry>)> {
    let mut gzip = flate2::bufread::GzDecoder::new(std::io::BufReader::new(reader));
    let mut manifest = None;
    let mut inventory = None;
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    let mut total = 0u64;
    {
        let mut tar = tar::Archive::new(&mut gzip);
        for entry in tar.entries()? {
            cancelled(cancel)?;
            let mut entry = entry?;
            let path = entry.path()?.into_owned();
            ensure!(safe_relative(&path) && entry.header().entry_type().is_file() && seen.insert(path.clone()), "backup.pathInvalid");
            if path == Path::new("manifest.json") {
                ensure!(manifest.is_none() && entries.is_empty(), "backup.manifestInvalid");
                let mut value: Manifest = serde_json::from_slice(&read_metadata(&mut entry, MAX_METADATA)?)?;
                ensure!(value.schema == 1 && uuid::Uuid::parse_str(&value.id).is_ok() && version_supported(&value.app_version), "backup.versionUnsupported");
                ensure!(crate::bundle::decode_key(&value.vault_key).is_some(), "backup.sourceVaultInvalid");
                ensure!(value.cookie_keys.iter().all(|(id, key)| uuid::Uuid::parse_str(id).is_ok() && crate::bundle::decode_key(key).is_some()), "backup.cookieKeyInvalid");
                value.ui = validated_ui(value.ui, UiSource::Archive)?;
                manifest = Some(value);
                continue;
            }
            if path == Path::new("inventory.json") {
                ensure!(inventory.is_none() && manifest.is_some(), "backup.manifestInvalid");
                inventory = Some(serde_json::from_slice::<Vec<Entry>>(&read_metadata(&mut entry, MAX_INVENTORY)?)?);
                continue;
            }
            ensure!(manifest.is_some() && inventory.is_none() && entries.len() < MAX_FILES && allowed_file(&path), "backup.pathInvalid");
            total = total.checked_add(entry.size()).context("backup.sizeLimit")?;
            ensure!(total <= MAX_DECODED, "backup.sizeLimit");
            let expected = entry.size();
            let mut hash = Sha256::new();
            let mut written = 0u64;
            let mut output = if let Some(dest) = dest {
                let file = dest.join(path.strip_prefix("workspace")?);
                std::fs::create_dir_all(file.parent().context("backup.pathInvalid")?)?;
                let output = std::fs::OpenOptions::new().create_new(true).write(true).open(&file)?;
                fury_platform::perms::owner_only_file(&file)?;
                Some(output)
            } else { None };
            let mut buffer = vec![0; 64 * 1024];
            loop {
                cancelled(cancel)?;
                let count = entry.read(&mut buffer)?;
                if count == 0 { break; }
                hash.update(&buffer[..count]); written += count as u64;
                if let Some(output) = output.as_mut() { output.write_all(&buffer[..count])?; }
            }
            ensure!(written == expected, "backup.invalidArchive");
            if let Some(output) = output { output.sync_all()?; }
            entries.push(Entry { path: path.to_string_lossy().replace('\\', "/"), bytes: written, sha256: crate::bundle::hex(&hash.finalize()) });
        }
    }
    // tar stops at its end marker; drain gzip and then the encrypted reader so
    // a missing final record, altered trailer or trailing garbage is observed.
    let mut padding = Vec::new();
    gzip.by_ref().take(10_241).read_to_end(&mut padding)?;
    ensure!(padding.len() <= 10_240 && padding.iter().all(|byte| *byte == 0), "backup.invalidArchive");
    let mut encrypted = gzip.into_inner();
    let mut extra = [0];
    ensure!(encrypted.read(&mut extra)? == 0, "backup.invalidArchive");
    ensure!(inventory.as_ref() == Some(&entries) && seen.contains(Path::new("workspace/fury.db")), "backup.inventoryInvalid");
    Ok((manifest.context("backup.manifestInvalid")?, entries))
}

pub(crate) async fn create(store: &Store, home: &Path, directory: &Path, material: &KeyMaterial,
    ui: BTreeMap<String, String>, limit: u64, cancel: Arc<AtomicBool>) -> Result<Summary> {
    cancelled(&cancel)?;
    ensure!(limit >= 1024 && limit <= MAX_DECODED, "backup.sizeLimit");
    let ui = validated_ui(ui, UiSource::Snapshot)?;
    let home = home.canonicalize()?;
    std::fs::create_dir_all(directory)?;
    let directory = directory.canonicalize()?;
    ensure!(!directory.starts_with(home.join("profiles")), "backup.directoryInvalid");
    let id = uuid::Uuid::now_v7().to_string();
    let scratch = TempDir::create(directory.join(format!(".fury-backup-{id}.pending")))?;
    fury_platform::perms::owner_only_dir(&scratch)?;
    let database = scratch.join("fury.db");
    store.backup_snapshot(&database).await?;
    let source_key = store.vault().backup_key()?;
    let (profiles, proxies, saved_keys) = Store::backup_inventory(&database, source_key).await?;
    ensure!(profiles.iter().all(|profile| uuid::Uuid::parse_str(&profile.id).is_ok()), "backup.profileInvalid");
    ensure!(!profiles.iter().any(|profile| home.join("core-recovery").join(format!("{}.json", profile.id)).exists()), "backup.kernelTrialActive");
    let vault_key = crate::bundle::hex(&source_key);
    let mut swaps = BTreeMap::new();
    let mut cookie_keys = BTreeMap::new();
    let mut rewritten = Vec::new();
    for profile in &profiles {
        cancelled(&cancel)?;
        let root = home.join("profiles").join(&profile.id);
        if let Some(relative) = crate::rekey::jar(&root) {
            for path in [&root, &root.join("Default"), &root.join(&relative), &root.join("Local State")] {
                if path.exists() { ensure!(!std::fs::symlink_metadata(path)?.file_type().is_symlink(), "backup.linksUnsupported"); }
            }
            let census = crate::rekey::census(&root.join(&relative)).await?;
            if census.rows == 0 { continue; }
            let key = saved_keys.get(&profile.id).copied();
            if census.machine_bound == 0 {
                cookie_keys.insert(profile.id.clone(), crate::bundle::hex(&key.context("backup.cookieKeyRequired")?));
                continue;
            }
            ensure!(key.is_none(), "backup.cookieKeyInvalid");
            let key: [u8; 32] = rand::random();
            let selected = crate::cores::select(profile.overrides.core_version.as_deref())?;
            let (config, locale) = crate::ipc::quiet_config(profile)?;
            let core = crate::rekey::Core { binary: &selected.path, config: &config, ui_locale: &locale };
            let converted = crate::rekey::rekey(&root, &core, key).await?.context("backup.cookieConversionFailed")?;
            ensure!(converted.refused == 0 && converted.read as i64 == census.rows, "backup.cookieConversionFailed");
            swaps.insert(Path::new("profiles").join(&profile.id).join(&relative), converted.jar.clone());
            swaps.insert(Path::new("profiles").join(&profile.id).join(crate::rekey::KEY_MARKER), converted.marker.clone());
            cookie_keys.insert(profile.id.clone(), crate::bundle::hex(&key));
            rewritten.push(converted);
        }
    }
    let created_at = time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)?;
    let manifest = Manifest { schema: 1, id: id.clone(), created_at: created_at.clone(), app_version: env!("CARGO_PKG_VERSION").into(),
        platform: std::env::consts::OS.into(), profiles: profiles.len(), proxies, vault_key, cookie_keys, ui };
    let out = scratch.join("snapshot.furybackup");
    let writer = BoundedWriter { inner: File::create(&out)?, bytes: 0, limit, cancel: cancel.clone() };
    fury_platform::perms::owner_only_file(&out)?;
    let encrypted = archive::Sealer::new(writer, material.salt, &material.key)?;
    let gzip = flate2::write::GzEncoder::new(encrypted, flate2::Compression::default());
    let mut tar = tar::Builder::new(gzip);
    append_bytes(&mut tar, "manifest.json", &serde_json::to_vec(&manifest)?)?;
    let mut inventory = Inventory::default();
    append_file(&mut tar, &database, Path::new("workspace/fury.db"), &mut inventory, &cancel)?;
    for root in ROOTS {
        if home.join(root).exists() { walk(&mut tar, &home, Path::new(root), &swaps, &mut inventory, &cancel)?; }
    }
    for (relative, source) in &swaps {
        let path = Path::new("workspace").join(relative).to_string_lossy().replace('\\', "/");
        if !inventory.entries.iter().any(|entry| entry.path == path) {
            append_file(&mut tar, source, Path::new(&path), &mut inventory, &cancel)?;
        }
    }
    let entries = inventory.entries;
    append_bytes(&mut tar, "inventory.json", &serde_json::to_vec(&entries)?)?;
    let output = tar.into_inner()?.finish()?.finish()?;
    output.inner.sync_all()?;
    drop(output);
    cancelled(&cancel)?;
    let opened = archive::Opener::with_key(File::open(&out)?, &material.salt, &material.key)?;
    let (verified, checked) = unpack(opened, None, &cancel)?;
    ensure!(verified.id == id && checked == entries, "backup.inventoryInvalid");
    let bytes = out.metadata()?.len();
    let sha256 = file_digest(&out)?;
    let final_path = directory.join(format!("fury-{id}.furybackup"));
    // Same-directory hard-link publication is atomic and refuses an existing
    // destination on Windows/Unix; a successful old snapshot is never replaced.
    std::fs::hard_link(&out, &final_path).context("backup.publishFailed")?;
    let summary = Summary { id, created_at, app_version: manifest.app_version, profiles: manifest.profiles,
        proxies, cookie_profiles: manifest.cookie_keys.len(), files: entries.len(), plain_bytes: entries.iter().map(|entry| entry.bytes).sum(),
        bytes, sha256, path: display_path(&final_path) };
    drop(rewritten); drop(scratch);
    Ok(summary)
}

fn file_digest(path: &Path) -> Result<String> {
    let mut source = HashedReader { inner: File::open(path)?, hash: Sha256::new(), count: 0 };
    std::io::copy(&mut source, &mut std::io::sink())?;
    Ok(crate::bundle::hex(&source.hash.finalize()))
}

pub(crate) fn verify(path: &Path, password: &str, cancel: &AtomicBool) -> Result<Summary> {
    let reader = archive::Opener::new(File::open(path)?, password)?;
    let (manifest, entries) = unpack(reader, None, cancel)?;
    Ok(Summary { id: manifest.id, created_at: manifest.created_at, app_version: manifest.app_version,
        profiles: manifest.profiles, proxies: manifest.proxies, cookie_profiles: manifest.cookie_keys.len(),
        files: entries.len(), plain_bytes: entries.iter().map(|entry| entry.bytes).sum(), bytes: path.metadata()?.len(),
        sha256: file_digest(path)?, path: display_path(path) })
}

pub(crate) async fn restore(path: &Path, password: &str, target: &Path, vault: &Vault, cancel: &AtomicBool) -> Result<Restored> {
    ensure!(!target.exists(), "backup.destinationExists");
    let parent = target.parent().context("backup.directoryInvalid")?;
    ensure!(parent.is_dir(), "backup.directoryInvalid");
    let scratch = TempDir::create(parent.join(format!(".fury-restore-{}.pending", uuid::Uuid::now_v7())))?;
    fury_platform::perms::owner_only_dir(&scratch)?;
    let reader = archive::Opener::new(File::open(path)?, password)?;
    let (manifest, entries) = unpack(reader, Some(&scratch), cancel)?;
    let source = Vault::from_backup_key(crate::bundle::decode_key(&manifest.vault_key).context("backup.sourceVaultInvalid")?);
    Store::restore_snapshot_vault(&scratch.join("fury.db"), &source, vault, &manifest.cookie_keys).await?;
    crate::farm::Farms::suspend_restored(scratch.join("farms.json"))?;
    std::fs::write(scratch.join(".restore-ui.json"), serde_json::to_vec(&manifest.ui)?)?;
    std::fs::write(scratch.join(".restored-workspace.json"), serde_json::to_vec(&serde_json::json!({"schema":1,"id":manifest.id,"app_version":manifest.app_version,"review_required":true}))?)?;
    cancelled(cancel)?;
    ensure!(!target.exists(), "backup.destinationExists");
    publish_directory(&scratch, target)?;
    scratch.keep();
    Ok(Restored { id: manifest.id, path: display_path(target), profiles: manifest.profiles,
        proxies: manifest.proxies, cookie_profiles: manifest.cookie_keys.len(), files: entries.len(),
        plain_bytes: entries.iter().map(|entry| entry.bytes).sum() })
}

fn publish_directory(source: &Path, target: &Path) -> Result<()> {
    // rename() replaces an empty competing destination on Unix. Recovery must
    // claim the name without ever replacing even an empty user directory.
    #[cfg(target_os = "linux")]
    let result = {
        use std::os::unix::ffi::OsStrExt;
        let source = std::ffi::CString::new(source.as_os_str().as_bytes())?;
        let target = std::ffi::CString::new(target.as_os_str().as_bytes())?;
        let rc = unsafe { libc::renameat2(libc::AT_FDCWD, source.as_ptr(), libc::AT_FDCWD, target.as_ptr(), libc::RENAME_NOREPLACE) };
        if rc == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
    };
    #[cfg(target_os = "macos")]
    let result = {
        use std::os::unix::ffi::OsStrExt;
        let source = std::ffi::CString::new(source.as_os_str().as_bytes())?;
        let target = std::ffi::CString::new(target.as_os_str().as_bytes())?;
        let rc = unsafe { libc::renamex_np(source.as_ptr(), target.as_ptr(), libc::RENAME_EXCL) };
        if rc == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
    };
    #[cfg(windows)]
    let result = {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" { fn MoveFileW(source: *const u16, target: *const u16) -> i32; }
        let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let target: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
        let rc = unsafe { MoveFileW(source.as_ptr(), target.as_ptr()) };
        if rc != 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
    };
    result.map_err(|error| anyhow::anyhow!(if error.kind() == std::io::ErrorKind::AlreadyExists || target.exists() {
        "backup.destinationExists"
    } else { "backup.publishFailed" }))
}
