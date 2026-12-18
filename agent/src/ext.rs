// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Installing a browser extension into a profile, so that its identity survives.
//!
//! The naive version is four lines: unzip the .crx somewhere and pass
//! `--load-extension`. It works once and then quietly ruins every clone.
//!
//! Chromium derives an unpacked extension's ID from the ABSOLUTE PATH it was
//! loaded from, unless the manifest carries a `key`. So an extension loaded from
//! `…/profiles/abc/ext/ublock` and the same extension in a cloned profile at
//! `…/profiles/def/ext/ublock` are two different extensions as far as the
//! browser is concerned: different IDs, different `chrome-extension://` origin,
//! and therefore different `chrome.storage` — which is where an extension keeps
//! the fact that you are logged in.
//!
//! That is the whole reason this module is not four lines. Clone a profile with
//! an anti-captcha or a wallet extension in it and the clone is signed out of
//! it, with nothing anywhere explaining why.
//!
//! The fix is to put the developer's real public key into the manifest, which
//! pins the ID to the key rather than to the path. The key is already in the
//! .crx — it is what the package is signed with — so nothing has to be invented,
//! only extracted.
//!
//! ## The CRX3 container
//!
//! ```text
//!   [4]  "Cr24"
//!   [4]  version, little-endian, == 3
//!   [4]  header length, little-endian
//!   [n]  CrxFileHeader, protobuf
//!   [..] a ZIP archive — the extension itself
//! ```
//!
//! and inside the header, the two fields that matter:
//!
//! ```text
//!   field 2      repeated AsymmetricKeyProof { field 1: public_key }
//!   field 10000  SignedData { field 1: crx_id }   — 16 bytes
//! ```
//!
//! There can be several proofs. The right key is the one whose
//! `SHA-256(public_key)[..16]` equals `crx_id`, and checking that is not
//! ceremony: it is what makes the extracted key the package's own rather than
//! the first one in a list.
//!
//! ## What this does NOT do
//!
//! It does not verify the signature. Chromium does that itself when it loads a
//! packed extension, and for an unpacked one — which is what `--load-extension`
//! takes — there is nothing to verify against, because the operator supplied
//! the file. Claiming a signature check that consists of comparing a hash to a
//! field inside the same file would be worse than not claiming one.

use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use sha2::{Digest, Sha256};

pub mod gecko;

/// What a .crx turned out to contain.
#[derive(Debug, Clone)]
pub struct Crx {
    /// The 32-character `aaaa…` identifier Chromium will use.
    pub id: String,
    /// The developer's public key, DER, exactly as it sat in the package.
    pub public_key: Vec<u8>,
    /// Where the ZIP starts.
    zip_at: usize,
}

/// An extension after it has been unpacked into a profile.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub version: String,
    pub path: String,
}

const MAGIC: &[u8] = b"Cr24";
pub(crate) const MAX_PACKAGE_BYTES: usize = 128 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_UNPACKED_BYTES: u64 = 512 * 1024 * 1024;
const MAX_FILES: usize = 10_000;

/// Reads the container and works out which key the package belongs to.
pub fn parse(bytes: &[u8]) -> Result<Crx> {
    ensure!(bytes.len() <= MAX_PACKAGE_BYTES, "extension package exceeds 128 MiB");
    if bytes.len() < 16 || &bytes[..4] != MAGIC {
        bail!("not a .crx file: it does not start with Cr24");
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != 3 {
        // CRX2 was retired by Chromium in 2019 and its header is a different
        // shape entirely, so refusing is honest where guessing would not be.
        bail!("CRX version {version} — only version 3 is supported");
    }
    let header_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let header_at: usize = 12;
    let zip_at = header_at
        .checked_add(header_len)
        .filter(|end| *end <= bytes.len())
        .context("the CRX header length runs past the end of the file")?;
    let header = &bytes[header_at..zip_at];

    // field 10000, the signed header, holding the authoritative id.
    let signed = field(header, 10000).context("no signed header in the CRX")?;
    let crx_id = field(signed, 1).context("the signed header carries no crx_id")?;
    if crx_id.len() != 16 {
        bail!("crx_id is {} bytes, expected 16", crx_id.len());
    }

    // field 2, the RSA proofs. The right key is the one the id was derived
    // from — with several proofs present, taking the first would be a guess.
    let mut chosen = None;
    for proof in fields(header, 2) {
        if let Some(key) = field(proof, 1) {
            if &Sha256::digest(key)[..16] == crx_id {
                chosen = Some(key.to_vec());
                break;
            }
        }
    }
    let public_key = chosen.context(
        "no public key in the CRX hashes to its own crx_id — the package is inconsistent",
    )?;

    Ok(Crx { id: id_from_key(&public_key), public_key, zip_at })
}

/// Chromium's extension id: the first 16 bytes of SHA-256 over the key, with
/// every nibble written as a letter from `a` to `p`.
///
/// Not hex, and not base64. A 16-byte hash becomes 32 characters because each
/// byte contributes its high nibble and then its low one.
pub fn id_from_key(public_key: &[u8]) -> String {
    let digest = Sha256::digest(public_key);
    let mut out = String::with_capacity(32);
    for byte in &digest[..16] {
        out.push((b'a' + (byte >> 4)) as char);
        out.push((b'a' + (byte & 0x0f)) as char);
    }
    out
}

/// Validate beside `dir`, then replace the entire installed extension. Invalid
/// packages and failed publication leave the working installation intact.
pub fn install(crx: &[u8], dir: &Path) -> Result<Installed> {
    let parsed = parse(crx)?;
    crate::cookies::http_cache::check_user_id(&parsed.id)?;
    replace_extension(dir, |candidate| {
        unzip(&crx[parsed.zip_at..], candidate)?;
        let manifest_path = candidate.join("manifest.json");
        let mut manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&manifest_path).context("the package has no manifest.json at its top level")?,
        ).context("reading manifest.json")?;
        manifest.as_object_mut().context("manifest.json is not an object")?.insert(
            "key".into(),
            serde_json::Value::String(base64::engine::general_purpose::STANDARD.encode(&parsed.public_key)),
        );
        std::fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest)?)?;
        Ok(extension_info(candidate, &manifest, parsed.id))
    })
}

fn extension_info(dir: &Path, manifest: &serde_json::Value, id: String) -> Installed {
    Installed {
        id,
        name: display_name(dir, manifest),
        version: manifest.get("version").and_then(|v| v.as_str()).unwrap_or("0").to_string(),
        path: dir.display().to_string(),
    }
}

/// The transaction directory is on the destination volume and never has a
/// top-level manifest, so lists/launches cannot mistake it for an extension.
fn replace_extension(dir: &Path, prepare: impl FnOnce(&Path) -> Result<Installed>) -> Result<Installed> {
    let parent = dir.parent().context("extension installation has no parent directory")?;
    std::fs::create_dir_all(parent)?;
    let transaction = crate::tmp::TempDir::create(parent.join(format!(".fury-install-{}", uuid::Uuid::now_v7())))?;
    let candidate = transaction.join("candidate");
    std::fs::create_dir(&candidate)?;
    let mut installed = prepare(&candidate)?;
    publish_replacements(transaction, vec![(dir.to_path_buf(), Some(candidate))])?;
    installed.path = dir.display().to_string();
    Ok(installed)
}

/// Package installs and profile copies share publication and rollback. Nothing
/// is deleted until every new directory is ready and publication has succeeded.
fn publish_replacements(transaction: crate::tmp::TempDir, paths: Vec<(PathBuf, Option<PathBuf>)>) -> Result<()> {
    struct Replacement {
        target: PathBuf,
        candidate: Option<PathBuf>,
        previous: PathBuf,
        saved: bool,
        published: bool,
    }
    let mut replacements = Vec::with_capacity(paths.len());
    for (index, (target, candidate)) in paths.into_iter().enumerate() {
        match std::fs::symlink_metadata(&target) {
            Ok(metadata) => ensure!(metadata.is_dir() && !metadata.file_type().is_symlink(), "extension destination is not a regular directory"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(error).context("checking the installed extension"),
        }
        if candidate.is_some() {
            std::fs::create_dir_all(target.parent().context("extension destination has no parent")?)?;
        }
        replacements.push(Replacement { target, candidate, previous: transaction.join(format!("previous-{index}")), saved: false, published: false });
    }
    let result = (|| -> std::io::Result<()> {
        for replacement in &mut replacements {
            match std::fs::rename(&replacement.target, &replacement.previous) {
                Ok(()) => replacement.saved = true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
                Err(error) => return Err(error),
            }
            if let Some(candidate) = &replacement.candidate {
                std::fs::rename(candidate, &replacement.target)?;
                replacement.published = true;
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut restore_errors = Vec::new();
        for (index, replacement) in replacements.iter().enumerate().rev() {
            if replacement.published {
                if let Err(restore) = std::fs::rename(&replacement.target, transaction.join(format!("discard-{index}"))) {
                    restore_errors.push(restore);
                    continue;
                }
            }
            if replacement.saved {
                if let Err(restore) = std::fs::rename(&replacement.previous, &replacement.target) {
                    restore_errors.push(restore);
                }
            }
        }
        if !restore_errors.is_empty() {
            let retained = transaction.display().to_string();
            let recovery: Vec<_> = replacements.iter().filter(|replacement| replacement.saved)
                .map(|replacement| (&replacement.target, &replacement.previous)).collect();
            let recovery = format!("{recovery:?}");
            transaction.keep();
            bail!("extension publication failed ({error}); restoration failed ({restore_errors:?}); originals retained at {retained}; target/previous paths: {recovery}");
        }
        return Err(error).context("extension update was not installed; the previous installation was preserved");
    }
    Ok(())
}

/// The manifest's `name`, with an `__MSG_key__` placeholder resolved from
/// `_locales/<default_locale>/messages.json`. Store extensions are almost all
/// localised this way, and "__MSG_extName__" in a table is not a name.
fn display_name(dir: &Path, manifest: &serde_json::Value) -> String {
    let raw = manifest.get("name").and_then(|v| v.as_str()).unwrap_or("extension");
    let Some(key) = raw.strip_prefix("__MSG_").and_then(|k| k.strip_suffix("__")) else {
        return raw.to_string();
    };
    let looked_up = manifest
        .get("default_locale")
        .and_then(|v| v.as_str())
        .and_then(|locale| std::fs::read(dir.join("_locales").join(locale).join("messages.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|messages| {
            // Keys are case-insensitive in Chromium's lookup.
            messages.as_object().and_then(|m| {
                m.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .and_then(|(_, v)| v.get("message").and_then(|s| s.as_str()).map(str::to_string))
            })
        });
    looked_up.unwrap_or_else(|| raw.to_string())
}

/// Every extension directory installed for a profile, in a stable order.
pub fn installed(root: &Path) -> Vec<Installed> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let manifest = dir.join("manifest.json");
        if !manifest.is_file() {
            continue;
        }
        let Ok(bytes) = std::fs::read(&manifest) else { continue };
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
        // The id comes back from the key rather than from the directory name,
        // so what is reported is what Chromium will actually use.
        let id = json
            .get("key")
            .and_then(|v| v.as_str())
            .and_then(|k| base64::engine::general_purpose::STANDARD.decode(k).ok())
            .map(|k| id_from_key(&k))
            .unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().to_string());
        out.push(Installed {
            id,
            name: display_name(&dir, &json),
            version: json.get("version").and_then(|v| v.as_str()).unwrap_or("0").to_string(),
            path: dir.display().to_string(),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Copying an extension together with what it knows
// ---------------------------------------------------------------------------
//
// A tester logged into Bitwarden once per persona and asked why (14.10.2026).
// Measured the same day with Bitwarden 2026.9.3 on the 155 core: everything
// the extension knows -- account, tokens, and with the vault timeout at
// "Never" the key that unlocks it -- sits in
// `Default/Local Extension Settings/<id>`. That one directory copied into a
// fresh profile opened logged in, and with "Never" unlocked. Its refresh token
// is reusable (three refreshes with one token, all 200, never rotated), so the
// copies do not sign each other out.
//
// It works only because the id is pinned to the key (see the top of this
// file): `chrome.storage` is keyed by the `chrome-extension://<id>` origin,
// and a copy with a different id would be a different extension reading an
// empty store.

/// Where an extension keeps its state inside a profile directory, beyond the
/// unpacked extension itself. Per extension, so they can be copied whole.
///
/// `Local Storage`, `Service Worker` and the like are shared by every origin
/// in one database and cannot be split by extension; no extension measured
/// keeps a login there.
fn state_dirs(ext_id: &str) -> [PathBuf; 4] {
    let default = Path::new("Default");
    [
        default.join("Local Extension Settings").join(ext_id),
        default.join("Sync Extension Settings").join(ext_id),
        default.join("IndexedDB").join(format!("chrome-extension_{ext_id}_0.indexeddb.leveldb")),
        default.join("IndexedDB").join(format!("chrome-extension_{ext_id}_0.indexeddb.blob")),
    ]
}

/// Copies extension `ext_id` from one profile directory to another, together
/// with its storage, so the copy is signed in wherever the source is.
///
/// The destination's own copy and state are replaced, not merged: two LevelDB
/// directories mixed file by file are one corrupt database. A state directory
/// the source does not have is removed from the destination too, so the copy
/// is the source's state and nothing else. Both browsers must be closed.
#[cfg(test)]
pub fn copy_with_state(src_profile: &Path, dst_profile: &Path, ext_id: &str) -> Result<Installed> {
    copy(src_profile, dst_profile, ext_id, true)
}

/// Copy the extension and its state, or with `with_state` false the extension alone: the
/// same id, an empty store, and whatever state the destination already had for
/// it left as it was. For a new persona that should not share the source's
/// wallet or account, which a copied login would tie the two together by.
pub fn copy(src_profile: &Path, dst_profile: &Path, ext_id: &str, with_state: bool) -> Result<Installed> {
    crate::cookies::http_cache::check_user_id(ext_id)?;
    if !fury_shared::extensions::is_id(ext_id) {
        bail!("{ext_id:?} is not an extension id");
    }
    let src_root = src_profile.join(crate::paths::EXTENSIONS_DIR);
    let dst_root = dst_profile.join(crate::paths::EXTENSIONS_DIR);
    let source = installed(&src_root)
        .into_iter()
        .find(|x| x.id == ext_id)
        .context("not_installed")?;

    ensure!(src_profile != dst_profile, "source and destination are the same profile");
    std::fs::create_dir_all(&dst_root)?;
    let transaction = crate::tmp::TempDir::create(dst_root.join(format!(".fury-install-{}", uuid::Uuid::now_v7())))?;
    let candidate = transaction.join("candidate");
    fury_platform::tree::copy_tree_portable(Path::new(&source.path), &candidate)
        .with_context(|| format!("copying {}", source.path))?;
    let dst_dir = dst_root.join(ext_id);
    let mut replacements = vec![(dst_dir.clone(), Some(candidate))];
    // Retire all old aliases only after staging succeeds. Keep their original
    // names until the entire extension/state publication can be committed.
    for alias in installed(&dst_root).into_iter().filter(|x| x.id == ext_id) {
        let path = PathBuf::from(alias.path);
        let same = path == dst_dir || cfg!(windows) && path.file_name().and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case(ext_id));
        if !same { replacements.push((path, None)); }
    }
    for (index, rel) in state_dirs(ext_id).into_iter().enumerate().filter(|_| with_state) {
        let from = src_profile.join(&rel);
        let candidate = transaction.join(format!("state-{index}"));
        let staged = match std::fs::symlink_metadata(&from) {
            Ok(metadata) => {
                ensure!(metadata.is_dir() && !metadata.file_type().is_symlink(), "extension source state is not a regular directory");
                fury_platform::tree::copy_tree_portable(&from, &candidate)
                    .with_context(|| format!("copying {}", from.display()))?;
                Some(candidate)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error).context("reading extension source state"),
        };
        replacements.push((dst_profile.join(&rel), staged));
    }
    publish_replacements(transaction, replacements)?;
    Ok(Installed { path: dst_dir.display().to_string(), ..source })
}

// ---------------------------------------------------------------------------
// ZIP archives and unpacked folders
// ---------------------------------------------------------------------------
//
// Asked for in issue 28 (11.11.2026): a locally developed extension, or one
// shipped as a .zip, had no way in. Unpacking is the easy half. The id is the
// rest of this file over again: without a `key` in the manifest, Chromium
// derives the id from the path, so every profile and every clone would get a
// different one and lose the extension's storage.
//
// A CRX carries its key; a ZIP or folder carries one only if the developer put
// it in the manifest. When it does not, a key is generated, and kept here by
// the extension's name, so that installing the next version of the same
// extension -- or the same one into another profile next week -- gives the same
// id. The window tells the operator a key was made, since the extension's id
// is now ours rather than the developer's.

/// Where the key that pins an extension's id came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeySource {
    /// The developer's own, from the manifest.
    Manifest,
    /// Generated here for an earlier install of an extension with this name.
    Saved,
    /// Generated just now.
    Generated,
}

/// What the operator handed over, besides a .crx.
pub enum Package<'a> {
    /// A ZIP archive.
    Archive(&'a [u8]),
    /// A folder chosen in the window: each file's path relative to the folder
    /// the operator picked, and its bytes.
    Files(&'a [(String, Vec<u8>)]),
}

/// An extension unpacked into a staging directory with its key pinned, ready
/// to be copied into profiles.
#[derive(Debug)]
pub struct Staged {
    pub root: PathBuf,
    pub id: String,
    pub key_source: KeySource,
    /// Removed when this is dropped.
    _staging: crate::tmp::TempDir,
}

/// Anything an operator can add an extension from, ready to go into profiles.
pub enum Source {
    Crx { bytes: Vec<u8>, id: String },
    Staged(Staged),
}

impl Source {
    /// Sorts out what `bytes` is -- a .crx or a .zip, by their first bytes --
    /// or stages `files`, a folder. Staging goes into a fresh directory under
    /// the system's temporary folder, removed with the value.
    pub fn new(bytes: Option<Vec<u8>>, files: Option<Vec<(String, Vec<u8>)>>, keys_file: &Path) -> Result<Self> {
        let staging = std::env::temp_dir().join(format!("fury-ext-stage-{}", uuid::Uuid::now_v7()));
        let staged = match (bytes, files) {
            (Some(bytes), _) if is_crx(&bytes) => {
                let id = parse(&bytes)?.id;
                return Ok(Source::Crx { bytes, id });
            }
            (Some(bytes), _) => stage(Package::Archive(&bytes), &staging, keys_file, generate_key),
            (None, Some(files)) => stage(Package::Files(&files), &staging, keys_file, generate_key),
            (None, None) => bail!("nothing to install: no package and no files"),
        };
        Ok(Source::Staged(staged?))
    }

    pub fn id(&self) -> &str {
        match self {
            Source::Crx { id, .. } => id,
            Source::Staged(s) => &s.id,
        }
    }

    /// `None` for a .crx, whose key is the package's own.
    pub fn key_source(&self) -> Option<KeySource> {
        match self {
            Source::Crx { .. } => None,
            Source::Staged(s) => Some(s.key_source),
        }
    }

    pub fn install(&self, dir: &Path) -> Result<Installed> {
        match self {
            Source::Crx { bytes, .. } => install(bytes, dir),
            Source::Staged(s) => install_staged(s, dir),
        }
    }
}

/// True for the bytes of a .crx, as opposed to a ZIP.
pub fn is_crx(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// A fresh RSA-2048 key, as the DER SubjectPublicKeyInfo Chromium reads from a
/// manifest's `key`. The private half is not kept: nothing here signs, and an
/// unpacked extension is loaded on the strength of the public key alone.
pub fn generate_key() -> Result<Vec<u8>> {
    use rsa::pkcs8::EncodePublicKey;
    let private = rsa::RsaPrivateKey::new(&mut rand::thread_rng(), 2048).context("generating an RSA key")?;
    Ok(rsa::RsaPublicKey::from(&private)
        .to_public_key_der()
        .context("encoding the public key")?
        .as_bytes()
        .to_vec())
}

/// Unpacks `package` into a newly owned `staging`, finds the extension in
/// it, and pins its id by making sure the manifest has a `key`.
///
/// `keys_file` is the store of generated keys; `generate` makes a new one, and
/// is a parameter only because RSA key generation in an unoptimised test build
/// takes long enough to matter.
pub fn stage(
    package: Package<'_>,
    staging: &Path,
    keys_file: &Path,
    generate: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<Staged> {
    let scratch = crate::tmp::TempDir::create(staging.to_path_buf())?;

    match package {
        Package::Archive(bytes) => {
            if !bytes.starts_with(b"PK") {
                bail!("not_a_package: neither a .crx nor a .zip");
            }
            unzip(bytes, staging)?;
        }
        Package::Files(files) => {
            ensure!(files.len() <= MAX_FILES, "extension package exceeds 10000 files");
            let mut total = 0u64;
            let mut names = std::collections::HashSet::new();
            for (name, bytes) in files {
                let out = safe_join(staging, name)?;
                ensure!(names.insert(out.to_string_lossy().to_ascii_lowercase()), "duplicate extension path");
                total = total.checked_add(bytes.len() as u64).context("extension package is too large")?;
                ensure!(bytes.len() as u64 <= MAX_FILE_BYTES && total <= MAX_UNPACKED_BYTES, "extension package exceeds its expanded size limit");
                if let Some(parent) = out.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                use std::io::Write;
                std::fs::OpenOptions::new().write(true).create_new(true).open(&out)?.write_all(bytes)?;
            }
        }
    }

    let root = find_root(staging)?;
    // Finder's zip puts resource forks in `__MACOSX`, and Chromium refuses to
    // load an extension with any top-level name starting with "_" other than
    // its own (`_locales`, `_metadata`): the operator would get an error about
    // a folder they never made.
    let junk = root.join("__MACOSX");
    if junk.exists() {
        std::fs::remove_dir_all(&junk)?;
    }

    let manifest_path = root.join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest_path)?).context("reading manifest.json")?;
    ensure!(manifest.is_object(), "manifest.json is not an object");
    let b64 = base64::engine::general_purpose::STANDARD;

    let existing = manifest.get("key").and_then(|v| v.as_str()).map(str::to_string);
    let (key, key_source) = match existing {
        Some(k) => {
            // Developers paste it with line breaks often enough.
            let compact: String = k.chars().filter(|c| !c.is_whitespace()).collect();
            let key = b64.decode(&compact).context("the manifest's key is not base64")?;
            (key, KeySource::Manifest)
        }
        None => {
            let name = display_name(&root, &manifest);
            let mut saved = load_keys(keys_file);
            match saved.get(&name).and_then(|k| b64.decode(k).ok()) {
                Some(key) => (key, KeySource::Saved),
                None => {
                    let key = generate()?;
                    saved.insert(name, b64.encode(&key));
                    save_keys(keys_file, &saved)?;
                    (key, KeySource::Generated)
                }
            }
        }
    };

    manifest
        .as_object_mut()
        .context("manifest.json is not an object")?
        .insert("key".into(), serde_json::Value::String(b64.encode(&key)));
    std::fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest)?)?;

    Ok(Staged { root, id: id_from_key(&key), key_source, _staging: scratch })
}

/// Copies a staged extension into `dir`, replacing what was there.
pub fn install_staged(staged: &Staged, dir: &Path) -> Result<Installed> {
    crate::cookies::http_cache::check_user_id(&staged.id)?;
    replace_extension(dir, |candidate| {
        fury_platform::tree::copy_tree_portable(&staged.root, candidate).context("copying the extension candidate")?;
        let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(candidate.join("manifest.json"))?)?;
        let key = manifest.get("key").and_then(|v| v.as_str()).context("the staged extension lost its identity")?;
        let key = base64::engine::general_purpose::STANDARD.decode(key)?;
        ensure!(id_from_key(&key) == staged.id, "the staged extension identity changed");
        Ok(extension_info(candidate, &manifest, staged.id.clone()))
    })
}

/// The directory holding `manifest.json`: the top of the package, or the one
/// folder inside it -- zipping a folder, the usual way to make a .zip of an
/// extension, puts everything one level down.
fn find_root(staging: &Path) -> Result<PathBuf> {
    if staging.join("manifest.json").is_file() {
        return Ok(staging.to_path_buf());
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(staging)?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("__MACOSX") || name.starts_with('.') {
            continue;
        }
        if entry.path().join("manifest.json").is_file() {
            found.push(entry.path());
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => bail!("no_manifest: no manifest.json at the top of the package or in a folder directly inside it"),
        _ => bail!("several_manifests: the package holds more than one extension"),
    }
}

fn load_keys(path: &Path) -> std::collections::BTreeMap<String, String> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_keys(path: &Path, keys: &std::collections::BTreeMap<String, String>) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(keys)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Bounded ZIP extraction, shared with the already locked native ZIP dependency.
// ---------------------------------------------------------------------------

/// Shared bounded metadata preflight for Chromium packages and intact XPI input.
fn archive(bytes: &[u8]) -> Result<zip::ZipArchive<std::io::Cursor<&[u8]>>> {
    use std::io::Cursor;
    ensure!(bytes.len() <= MAX_PACKAGE_BYTES, "extension package exceeds 128 MiB");
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).context("not a valid ZIP archive")?;
    ensure!(archive.len() <= MAX_FILES, "extension package exceeds 10000 files");
    archive.validate_header_consistency().context("extension ZIP headers are inconsistent or repeat a path")?;
    let mut total = 0u64;
    let mut names = std::collections::HashSet::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).context("invalid ZIP entry")?;
        let name = entry.name()?;
        let out = safe_join(Path::new("extension"), &name)?;
        ensure!(!entry.is_symlink() && (entry.is_dir() || entry.is_file()), "extension archives may only contain regular files and directories");
        ensure!(matches!(entry.compression(), zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated), "unsupported extension compression method");
        ensure!(!entry.encrypted(), "encrypted extension packages are not supported");
        ensure!(names.insert(out.to_string_lossy().to_ascii_lowercase()), "duplicate extension path");
        total = total.checked_add(entry.size()).context("extension package is too large")?;
        ensure!(entry.size() <= MAX_FILE_BYTES && total <= MAX_UNPACKED_BYTES, "extension package exceeds its expanded size limit");
    }
    Ok(archive)
}

/// Stream validated entries with CRC checks and actual byte bounds.
fn unzip(bytes: &[u8], dir: &Path) -> Result<()> {
    use std::io::{Read, Write};
    let mut archive = archive(bytes)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let out = safe_join(dir, &entry.name()?)?;
        let size = entry.size();
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        std::fs::create_dir_all(out.parent().context("invalid extension path")?)?;
        let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(&out)?;
        let copied = std::io::copy(&mut (&mut entry).take(size + 1), &mut output).context("extension file is truncated or its checksum is invalid")?;
        ensure!(copied == size, "extension file length differs from its ZIP metadata");
        output.flush()?;
    }
    Ok(())
}

/// Joins an archive entry name onto a directory, refusing anything that would
/// land outside it.
///
/// Absolute paths, `..`, and Windows drive letters and backslashes — a
/// well-formed zip has none of them and an attack has all of them.
fn safe_join(dir: &Path, name: &str) -> Result<PathBuf> {
    if name.starts_with('/') || name.starts_with('\\') || name.contains(':') {
        bail!("the archive entry {name:?} is an absolute path");
    }
    ensure!(!name.chars().any(char::is_control), "the archive entry contains a control character");
    let mut out = dir.to_path_buf();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => bail!("the archive entry {name:?} climbs out of the extension directory"),
            other => out.push(other),
        }
    }
    ensure!(out != dir, "the archive entry has no file name");
    Ok(out)
}

// ---------------------------------------------------------------------------
// Just enough protobuf
// ---------------------------------------------------------------------------
//
// Two length-delimited fields out of a header that is never more than a few
// kilobytes. A protobuf crate plus a build-time .proto would be a dependency
// and a code generator for that.

fn varint(buf: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    let mut shift = 0;
    loop {
        let byte = *buf.get(*at)?;
        *at += 1;
        value |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

/// Every length-delimited field with this number, in order.
fn fields(buf: &[u8], want: u64) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < buf.len() {
        let Some(tag) = varint(buf, &mut at) else { break };
        let number = tag >> 3;
        match tag & 0x07 {
            // length-delimited
            2 => {
                let Some(len) = varint(buf, &mut at) else { break };
                let end = match at.checked_add(len as usize) {
                    Some(e) if e <= buf.len() => e,
                    _ => break,
                };
                if number == want {
                    out.push(&buf[at..end]);
                }
                at = end;
            }
            0 => {
                if varint(buf, &mut at).is_none() {
                    break;
                }
            }
            5 => at += 4,
            1 => at += 8,
            // Groups were removed from proto3 and nothing here emits them.
            _ => break,
        }
    }
    out
}

fn field(buf: &[u8], want: u64) -> Option<&[u8]> {
    fields(buf, want).into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(number: u64, wire: u64) -> Vec<u8> {
        let mut v = (number << 3) | wire;
        let mut out = Vec::new();
        loop {
            let mut byte = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if v == 0 {
                return out;
            }
        }
    }

    fn len_delim(number: u64, payload: &[u8]) -> Vec<u8> {
        let mut out = tag(number, 2);
        let mut n = payload.len() as u64;
        loop {
            let mut byte = (n & 0x7f) as u8;
            n >>= 7;
            if n != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if n == 0 {
                break;
            }
        }
        out.extend_from_slice(payload);
        out
    }

    /// A CRX3 whose header is real: the id in the signed data is derived from
    /// the key, so `parse` has something to check rather than to assume.
    fn crx_with(key: &[u8], payload: &[u8], decoys: usize) -> Vec<u8> {
        let crx_id = Sha256::digest(key)[..16].to_vec();

        let mut header = Vec::new();
        // Decoy proofs first, so "take the first key" would pick the wrong one.
        for i in 0..decoys {
            let other = vec![0xAA ^ i as u8; 40];
            header.extend(len_delim(2, &len_delim(1, &other)));
        }
        header.extend(len_delim(2, &len_delim(1, key)));
        header.extend(len_delim(10000, &len_delim(1, &crx_id)));

        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&(header.len() as u32).to_le_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(payload);
        out
    }

    /// A one-file ZIP with no compression, built by hand so the test needs no
    /// zip tool to produce its own input.
    fn stored_zip(name: &str, body: &[u8]) -> Vec<u8> {
        fn crc32(data: &[u8]) -> u32 {
            let mut table = [0u32; 256];
            for (i, e) in table.iter_mut().enumerate() {
                let mut c = i as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                }
                *e = c;
            }
            let mut c = 0xFFFF_FFFFu32;
            for b in data {
                c = table[((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8);
            }
            c ^ 0xFFFF_FFFF
        }

        let crc = crc32(body);
        let n = name.as_bytes();
        let mut out = Vec::new();

        let local_at = out.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(n.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(n);
        out.extend_from_slice(body);

        let central_at = out.len() as u32;
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version made by
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(n.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(&0u16.to_le_bytes()); // comment
        out.extend_from_slice(&0u16.to_le_bytes()); // disk
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&local_at.to_le_bytes());
        out.extend_from_slice(n);
        let central_size = out.len() as u32 - central_at;

        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&central_size.to_le_bytes());
        out.extend_from_slice(&central_at.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn scratch(name: &str) -> crate::tmp::TempDir {
        crate::tmp::TempDir::new(&format!("ext-{name}"))
    }

    #[test]
    fn the_id_is_nibbles_written_as_letters() {
        // Not hex and not base64: 16 bytes become 32 characters, each nibble a
        // letter from a to p.
        let id = id_from_key(b"anything");
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|c| (b'a'..=b'p').contains(&c)), "{id}");
        assert_eq!(id, id_from_key(b"anything"), "and it is a function of the key");
        assert_ne!(id, id_from_key(b"anything else"));
    }

    #[test]
    fn the_key_chosen_is_the_one_the_id_was_derived_from() {
        // Three decoy proofs come first. Taking the first key would be wrong,
        // and with one proof in the file nothing would have noticed.
        let key = b"the real developer key, DER in real life".to_vec();
        let crx = crx_with(&key, b"not a zip", 3);
        let parsed = parse(&crx).unwrap();
        assert_eq!(parsed.public_key, key);
        assert_eq!(parsed.id, id_from_key(&key));
    }

    #[test]
    fn a_package_whose_key_does_not_match_its_id_is_refused() {
        let mut crx = crx_with(b"key", b"zip", 0);
        // Corrupt the last byte of the crx_id.
        let n = crx.len();
        let at = n - b"zip".len() - 1;
        crx[at] ^= 0xff;
        let err = parse(&crx).unwrap_err().to_string();
        assert!(err.contains("hashes to its own crx_id"), "{err}");
    }

    #[test]
    fn things_that_are_not_crx3_say_so() {
        assert!(parse(b"too short").unwrap_err().to_string().contains("Cr24"));

        let mut two = Vec::new();
        two.extend_from_slice(MAGIC);
        two.extend_from_slice(&2u32.to_le_bytes());
        two.extend_from_slice(&0u32.to_le_bytes());
        two.extend_from_slice(&[0; 8]);
        let err = parse(&two).unwrap_err().to_string();
        assert!(err.contains("version 2"), "{err}");

        let mut lying = Vec::new();
        lying.extend_from_slice(MAGIC);
        lying.extend_from_slice(&3u32.to_le_bytes());
        lying.extend_from_slice(&9999u32.to_le_bytes());
        lying.extend_from_slice(&[0; 8]);
        assert!(parse(&lying).unwrap_err().to_string().contains("past the end"));
    }

    /// The behaviour the module exists for, end to end.
    #[test]
    fn installing_pins_the_id_to_the_key_and_not_to_the_path() {
        let key = b"a developer public key".to_vec();
        let manifest = br#"{"manifest_version":3,"name":"Test","version":"1.2.3"}"#;
        let crx = crx_with(&key, &stored_zip("manifest.json", manifest), 1);

        let root = scratch("install");
        // Two different paths — which is exactly what a clone produces.
        let a = root.join("profileA/ublock");
        let b = root.join("profileB/ublock");

        let one = install(&crx, &a).unwrap();
        let two = install(&crx, &b).unwrap();

        assert_eq!(one.id, two.id, "the same extension in two profiles must be one identity");
        assert_eq!(one.id, id_from_key(&key));
        assert_eq!(one.name, "Test");
        assert_eq!(one.version, "1.2.3");

        // And the key is in the manifest, which is the mechanism.
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(a.join("manifest.json")).unwrap()).unwrap();
        let stored = written.get("key").and_then(|v| v.as_str()).unwrap();
        assert_eq!(
            base64::engine::general_purpose::STANDARD.decode(stored).unwrap(),
            key
        );
        // Nothing else was disturbed.
        assert_eq!(written.get("name").unwrap(), "Test");
        assert_eq!(written.get("manifest_version").unwrap(), 3);

    }

    #[test]
    fn listing_reports_the_id_from_the_key_rather_than_the_directory_name() {
        let key = b"another key".to_vec();
        let manifest = br#"{"manifest_version":3,"name":"Listed","version":"9"}"#;
        let crx = crx_with(&key, &stored_zip("manifest.json", manifest), 0);

        let root = scratch("list");
        // A directory named nothing like the id.
        install(&crx, &root.join("whatever-the-operator-called-it")).unwrap();

        let found = installed(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, id_from_key(&key));
        assert_eq!(found[0].name, "Listed");
    }

    #[test]
    fn reinstalling_replaces_rather_than_merges() {
        let key = b"k".to_vec();
        let crx = crx_with(
            &key,
            &stored_zip("manifest.json", br#"{"name":"A","version":"1"}"#),
            0,
        );
        let root = scratch("replace");
        let dir = root.join("ext");
        install(&crx, &dir).unwrap();
        std::fs::write(dir.join("leftover.js"), "stale").unwrap();

        install(&crx, &dir).unwrap();
        assert!(!dir.join("leftover.js").exists(), "a stale file survived a reinstall");
    }

    #[test]
    fn failed_package_update_preserves_the_installed_extension() {
        let root = crate::tmp::TempDir::new("ext-update-preservation");
        let dir = root.join("extensions/fixture");
        let package = |body: &[u8]| crx_with(b"update-key", &stored_zip("manifest.json", body), 0);
        let original = package(br#"{"name":"Working extension","version":"1"}"#);
        install(&original, &dir).unwrap();
        std::fs::write(dir.join("worker.js"), b"ORIGINAL_WORKER").unwrap();
        let before = std::fs::read(dir.join("manifest.json")).unwrap();
        for invalid in [
            package(b"not-json"),
            package(b"[]"),
            crx_with(b"update-key", &stored_zip("no-manifest", b"payload"), 0),
            crx_with(b"update-key", b"broken zip", 0),
        ] {
            assert!(install(&invalid, &dir).is_err());
            assert_eq!(std::fs::read(dir.join("manifest.json")).unwrap(), before);
            assert_eq!(std::fs::read(dir.join("worker.js")).unwrap(), b"ORIGINAL_WORKER");
            assert_eq!(installed(dir.parent().unwrap()).len(), 1);
        }
    }

    #[test]
    fn failed_staged_copy_preserves_the_installed_extension() {
        let root = crate::tmp::TempDir::new("ext-staged-preservation");
        let files = files(&[("manifest.json", br#"{"name":"New","version":"2","key":"a2V5"}"#)]);
        let staged = stage(Package::Files(&files), &root.join("staging"), &root.join("keys"), || unreachable!()).unwrap();
        let dir = root.join("extensions/fixture");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), b"ORIGINAL_MANIFEST").unwrap();
        std::fs::remove_file(staged.root.join("manifest.json")).unwrap();
        assert!(install_staged(&staged, &dir).is_err());
        assert_eq!(std::fs::read(dir.join("manifest.json")).unwrap(), b"ORIGINAL_MANIFEST");
    }

    #[test]
    fn malformed_package_offsets_return_errors_without_panicking() {
        let root = crate::tmp::TempDir::new("ext-malformed-offsets");
        let original = stored_zip("manifest.json", b"{}");
        let end = original.len() - 22;
        let central = u32::from_le_bytes(original[end + 16..end + 20].try_into().unwrap()) as usize;
        for (start, length) in [(end + 16, 4), (central + 42, 4), (central + 28, 2), (26, 2)] {
            let mut broken = original.clone();
            broken[start..start + length].fill(0xff);
            let result = std::panic::catch_unwind(|| unzip(&broken, &root));
            assert!(result.is_ok(), "Damaged package offsets must not panic the Agent");
            assert!(result.unwrap().is_err());
        }
    }

    #[test]
    fn corrupted_package_contents_fail_checksum_validation() {
        let root = crate::tmp::TempDir::new("ext-corrupt-checksum");
        let mut package = stored_zip("manifest.json", b"{}");
        package[30 + "manifest.json".len()] ^= 1;
        assert!(unzip(&package, &root).is_err(), "Corrupt ZIP contents must not install");
        let clean = stored_zip("manifest.json", b"{}");
        let end = clean.len() - 22;
        let central = u32::from_le_bytes(clean[end + 16..end + 20].try_into().unwrap()) as usize;
        let mut repeated = clean[..end].to_vec();
        repeated.extend_from_slice(&clean[central..end]);
        repeated.extend_from_slice(&clean[end..]);
        let new_end = repeated.len() - 22;
        repeated[new_end + 8..new_end + 12].copy_from_slice(&[2, 0, 2, 0]);
        repeated[new_end + 12..new_end + 16].copy_from_slice(&((end - central) as u32 * 2).to_le_bytes());
        let repeated_root = root.join("duplicate");
        assert!(unzip(&repeated, &repeated_root).is_err(), "Repeated exact paths must not be silently collapsed by the ZIP name map");
        assert!(!repeated_root.exists(), "Metadata rejection occurs before writing any files");
        let mut mismatched = clean;
        mismatched[30] = b'M';
        let mismatched_root = root.join("mismatched");
        assert!(unzip(&mismatched, &mismatched_root).is_err(), "Local and central names must match");
        assert!(!mismatched_root.exists());
    }

    #[test]
    fn publication_failure_restores_the_old_directory_and_reclaims_the_candidate() {
        let root = scratch("publication-rollback");
        let dir = root.join("extension");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), b"ORIGINAL_MANIFEST").unwrap();
        let error = replace_extension(&dir, |candidate| {
            let info = extension_info(candidate, &serde_json::json!({"name":"Candidate","version":"2"}), "fixture".into());
            std::fs::remove_dir_all(candidate)?;
            Ok(info)
        }).unwrap_err();
        assert!(error.to_string().contains("previous installation was preserved"));
        assert_eq!(std::fs::read(dir.join("manifest.json")).unwrap(), b"ORIGINAL_MANIFEST");
        assert_eq!(std::fs::read_dir(&*root).unwrap().count(), 1);
    }

    #[test]
    fn rejected_staging_reclaims_partial_files_but_never_owns_an_existing_directory() {
        let root = scratch("staging-lifecycle");
        let keys = root.join("keys.json");
        for (name, files) in [
            ("missing", files(&[("worker.js", b"// no manifest")])),
            ("invalid", files(&[("manifest.json", b"[]")])),
            ("duplicate", files(&[("manifest.json", b"{}"), ("MANIFEST.JSON", b"{}")])),
        ] {
            let staging = root.join(name);
            assert!(stage(Package::Files(&files), &staging, &keys, || panic!("rejected packages never generate keys")).is_err());
            assert!(!staging.exists(), "Rejected staging must be reclaimed");
            assert!(!keys.exists());
        }
        let existing = root.join("existing");
        std::fs::create_dir(&existing).unwrap();
        std::fs::write(existing.join("keep"), b"PRESERVED").unwrap();
        assert!(stage(Package::Files(&[]), &existing, &keys, || unreachable!()).is_err());
        assert_eq!(std::fs::read(existing.join("keep")).unwrap(), b"PRESERVED");
    }

    #[test]
    fn oversized_zip_metadata_is_rejected_before_writing_any_files() {
        let root = scratch("expanded-size-limit");
        let mut package = stored_zip("manifest.json", b"{}");
        let end = package.len() - 22;
        let central = u32::from_le_bytes(package[end + 16..end + 20].try_into().unwrap()) as usize;
        let oversized = (MAX_FILE_BYTES as u32 + 1).to_le_bytes();
        package[22..26].copy_from_slice(&oversized);
        package[central + 24..central + 28].copy_from_slice(&oversized);
        assert!(unzip(&package, &root).is_err());
        assert_eq!(std::fs::read_dir(&*root).unwrap().count(), 0);
    }

    #[test]
    fn changed_staging_identity_never_replaces_the_old_installation() {
        let root = scratch("changed-staging-key");
        let files = files(&[("manifest.json", br#"{"name":"Fixture","key":"a2V5","version":"1"}"#)]);
        let staged = stage(Package::Files(&files), &root.join("stage"), &root.join("keys"), || unreachable!()).unwrap();
        let dir = root.join("extensions/fixture");
        install_staged(&staged, &dir).unwrap();
        let original = std::fs::read(dir.join("manifest.json")).unwrap();
        std::fs::write(staged.root.join("manifest.json"), br#"{"name":"Wrong key","key":"d3Jvbmc=","version":"2"}"#).unwrap();
        assert!(install_staged(&staged, &dir).is_err());
        assert_eq!(std::fs::read(dir.join("manifest.json")).unwrap(), original);
        assert_eq!(std::fs::read_dir(dir.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn failed_state_copy_keeps_the_old_extension_and_all_destination_storage() {
        let root = scratch("copy-state-failure");
        let (src, dst) = (root.join("src"), root.join("dst"));
        let key = b"copy-transaction-key";
        let id = id_from_key(key);
        let source = src.join(crate::paths::EXTENSIONS_DIR).join(&id);
        let original = dst.join(crate::paths::EXTENSIONS_DIR).join("by-hand");
        install(&crx_with(key, &stored_zip("manifest.json", br#"{"name":"W","version":"2"}"#), 0), &source).unwrap();
        install(&crx_with(key, &stored_zip("manifest.json", br#"{"name":"W","version":"1"}"#), 0), &original).unwrap();
        let manifest = std::fs::read(original.join("manifest.json")).unwrap();
        let [local, sync, ..] = state_dirs(&id);
        for (profile, bytes) in [(&src, b"SOURCE"), (&dst, b"TARGET")] {
            std::fs::create_dir_all(profile.join(&local)).unwrap();
            std::fs::write(profile.join(&local).join("000003.log"), bytes).unwrap();
        }
        // The second state destination is not a directory. The old code had
        // already replaced both the extension and its first store when it failed.
        std::fs::create_dir_all(dst.join(&sync).parent().unwrap()).unwrap();
        std::fs::write(dst.join(&sync), b"RETAIN THIS FILE").unwrap();
        assert!(copy(&src, &dst, &id, true).is_err());
        assert_eq!(std::fs::read(original.join("manifest.json")).unwrap(), manifest);
        assert_eq!(std::fs::read(dst.join(&local).join("000003.log")).unwrap(), b"TARGET");
        assert_eq!(std::fs::read(dst.join(&sync)).unwrap(), b"RETAIN THIS FILE");
        assert_eq!(std::fs::read(src.join(&local).join("000003.log")).unwrap(), b"SOURCE");
        assert_eq!(std::fs::read_dir(dst.join(crate::paths::EXTENSIONS_DIR)).unwrap().count(), 1);
    }

    #[test]
    fn multi_directory_publication_failure_restores_every_original() {
        let root = scratch("copy-publication-rollback");
        let old = root.join("extension");
        let state = root.join("state");
        for path in [&old, &state] {
            std::fs::create_dir(path).unwrap();
            std::fs::write(path.join("original"), b"PRESERVED").unwrap();
        }
        let transaction = crate::tmp::TempDir::create(root.join("transaction")).unwrap();
        let candidate = transaction.join("candidate");
        std::fs::create_dir(&candidate).unwrap();
        std::fs::write(candidate.join("new"), b"NEW VERSION").unwrap();
        let missing = transaction.join("missing-state");
        assert!(publish_replacements(transaction, vec![(old.clone(), Some(candidate)), (state.clone(), Some(missing))]).is_err());
        for path in [&old, &state] {
            assert_eq!(std::fs::read(path.join("original")).unwrap(), b"PRESERVED");
            assert_eq!(std::fs::read_dir(path).unwrap().count(), 1);
        }
        assert_eq!(std::fs::read_dir(&*root).unwrap().count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn copying_replaces_a_case_folded_destination_only_once() {
        let root = scratch("copy-case-folding");
        let (src, dst) = (root.join("src"), root.join("dst"));
        let key = b"case-folded-copy";
        let id = id_from_key(key);
        let source = src.join(crate::paths::EXTENSIONS_DIR).join(&id);
        let alias = dst.join(crate::paths::EXTENSIONS_DIR).join(id.to_ascii_uppercase());
        install(&crx_with(key, &stored_zip("manifest.json", br#"{"name":"W","version":"2"}"#), 0), &source).unwrap();
        install(&crx_with(key, &stored_zip("manifest.json", br#"{"name":"W","version":"1"}"#), 0), &alias).unwrap();
        let result = copy(&src, &dst, &id, false).unwrap();
        let current = installed(&dst.join(crate::paths::EXTENSIONS_DIR));
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].version, "2");
        assert!(Path::new(&result.path).join("manifest.json").is_file());
    }

    #[test]
    fn copying_carries_the_storage_and_replaces_the_destinations() {
        let key = b"wallet".to_vec();
        let id = id_from_key(&key);
        let crx = crx_with(&key, &stored_zip("manifest.json", br#"{"name":"W","version":"2"}"#), 0);
        let root = scratch("copy-state");
        let (src, dst) = (root.join("src"), root.join("dst"));
        install(&crx, &src.join(crate::paths::EXTENSIONS_DIR).join(&id)).unwrap();
        let les = Path::new("Default").join("Local Extension Settings").join(&id);
        std::fs::create_dir_all(src.join(&les)).unwrap();
        std::fs::write(src.join(&les).join("000003.log"), "signed in").unwrap();

        // The destination already has the extension under another directory
        // name, its own signed-out storage, and an IndexedDB the source lacks.
        let old = dst.join(crate::paths::EXTENSIONS_DIR).join("by-hand");
        install(&crx, &old).unwrap();
        std::fs::create_dir_all(dst.join(&les)).unwrap();
        std::fs::write(dst.join(&les).join("000009.ldb"), "signed out").unwrap();
        let idb = Path::new("Default").join("IndexedDB").join(format!("chrome-extension_{id}_0.indexeddb.leveldb"));
        std::fs::create_dir_all(dst.join(&idb)).unwrap();
        // Another origin's database is not this extension's to touch.
        let site = dst.join("Default").join("IndexedDB").join("https_example.com_0.indexeddb.leveldb");
        std::fs::create_dir_all(&site).unwrap();

        let got = copy_with_state(&src, &dst, &id).unwrap();
        assert_eq!(got.id, id);
        assert!(dst.join(crate::paths::EXTENSIONS_DIR).join(&id).join("manifest.json").is_file());
        assert!(!old.exists(), "a second directory with the same id was left behind");
        assert_eq!(std::fs::read_to_string(dst.join(&les).join("000003.log")).unwrap(), "signed in");
        assert!(!dst.join(&les).join("000009.ldb").exists(), "the two stores were mixed");
        assert!(!dst.join(&idb).exists(), "state the source does not have survived");
        assert!(site.is_dir());
    }

    #[test]
    fn copying_without_state_carries_the_extension_and_not_the_login() {
        let key = b"wallet key";
        let crx = crx_with(key, &stored_zip("manifest.json", br#"{"name":"W","version":"2"}"#), 0);
        let root = scratch("nostate");
        let (src, dst) = (root.join("src"), root.join("dst"));
        let id = install(&crx, &src.join(crate::paths::EXTENSIONS_DIR).join("w")).unwrap().id;
        let login = src.join("Default/Local Extension Settings").join(&id);
        std::fs::create_dir_all(&login).unwrap();
        std::fs::write(login.join("000003.log"), b"signed in").unwrap();

        let x = copy(&src, &dst, &id, false).unwrap();
        assert_eq!(x.id, id);
        assert!(Path::new(&x.path).join("manifest.json").is_file());
        assert!(!dst.join("Default/Local Extension Settings").join(&id).exists(), "no login came along");
    }

    #[test]
    fn copying_from_a_profile_without_the_extension_says_so() {
        let root = scratch("copy-missing");
        let id = id_from_key(b"absent");
        let err = copy_with_state(&root.join("a"), &root.join("b"), &id).unwrap_err().to_string();
        assert_eq!(err, "not_installed");
        assert!(!root.join("b").exists(), "nothing is written when there is nothing to copy");
    }

    /// The reason the tar shell-out was replaced rather than patched. An
    /// external unpacker does not check where entries land, and a .crx comes
    /// from whoever the operator downloaded it from.
    #[test]
    fn an_archive_entry_cannot_climb_out_of_the_extension_directory() {
        let root = scratch("escape");
        let dir = root.join("ext");
        std::fs::create_dir_all(&dir).unwrap();

        for evil in ["../../../../tmp/pwned", "/etc/passwd", "a/../../b"] {
            let err = super::unzip(&stored_zip(evil, b"x"), &dir).unwrap_err().to_string();
            assert!(
                err.contains("climbs out") || err.contains("absolute"),
                "{evil} gave {err:?}"
            );
        }
        // And the ordinary case still works, so the guard is not just refusing
        // everything.
        super::unzip(&stored_zip("sub/dir/file.js", b"ok"), &dir).unwrap();
        assert_eq!(std::fs::read(dir.join("sub/dir/file.js")).unwrap(), b"ok");

    }

    #[test]
    fn a_package_with_no_manifest_at_the_top_is_refused() {
        let crx = crx_with(b"k", &stored_zip("src/manifest.json", b"{}"), 0);
        let root = scratch("nomanifest");
        let err = install(&crx, &root.join("ext")).unwrap_err().to_string();
        assert!(err.contains("manifest.json"), "{err}");
    }

    // --- ZIP and folders -----------------------------------------------------

    fn files(list: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
        list.iter().map(|(n, b)| (n.to_string(), b.to_vec())).collect()
    }

    fn manifest_key(dir: &Path) -> Option<String> {
        let m: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
        m.get("key").and_then(|v| v.as_str()).map(str::to_string)
    }

    #[test]
    fn a_folder_without_a_key_gets_one_and_keeps_it_on_the_next_install() {
        let root = scratch("genkey");
        let keys = root.join("keys.json");
        let pkg = files(&[("manifest.json", br#"{"name":"Dev Tool","version":"1"}"#), ("bg.js", b"//")]);

        let first = stage(Package::Files(&pkg), &root.join("s1"), &keys, || Ok(b"generated key".to_vec())).unwrap();
        assert_eq!(first.key_source, KeySource::Generated);
        assert_eq!(first.id, id_from_key(b"generated key"));

        // The id is pinned in the copy each profile gets, whatever its path.
        let a = install_staged(&first, &root.join("p1/ext")).unwrap();
        let b = install_staged(&first, &root.join("p2/elsewhere")).unwrap();
        assert_eq!((a.id.as_str(), b.id.as_str()), (first.id.as_str(), first.id.as_str()));
        assert_eq!(installed(&root.join("p2"))[0].id, first.id, "listing reads the id from the key");
        assert!(manifest_key(&root.join("p2/elsewhere")).is_some());

        // A new version of the same extension, next week: same id, no new key.
        let v2 = files(&[("manifest.json", br#"{"name":"Dev Tool","version":"2"}"#)]);
        let second = stage(Package::Files(&v2), &root.join("s2"), &keys, || panic!("must not generate again")).unwrap();
        assert_eq!(second.key_source, KeySource::Saved);
        assert_eq!(second.id, first.id);

    }

    #[test]
    fn the_developers_own_key_wins_and_nothing_is_generated() {
        let root = scratch("ownkey");
        let key = base64::engine::general_purpose::STANDARD.encode(b"developer key");
        // With a line break in it, as keys are often pasted.
        let manifest = format!(r#"{{"name":"Shipped","version":"3","key":"{}\n{}"}}"#, &key[..8], &key[8..]);
        let pkg = files(&[("manifest.json", manifest.as_bytes())]);
        let s = stage(Package::Files(&pkg), &root.join("s"), &root.join("keys.json"), || panic!("has a key")).unwrap();
        assert_eq!(s.key_source, KeySource::Manifest);
        assert_eq!(s.id, id_from_key(b"developer key"));
        assert!(!root.join("keys.json").exists(), "nothing saved for a key we did not make");
    }

    #[test]
    fn a_zip_of_a_folder_is_found_one_level_down() {
        let root = scratch("zipfolder");
        let zip = stored_zip("my-ext/manifest.json", br#"{"name":"Zipped","version":"1"}"#);
        let s = stage(Package::Archive(&zip), &root.join("s"), &root.join("k.json"), || Ok(b"k".to_vec())).unwrap();
        assert!(s.root.ends_with("my-ext"), "{}", s.root.display());
        let x = install_staged(&s, &root.join("p/ext")).unwrap();
        assert_eq!(x.name, "Zipped");
    }

    #[test]
    fn finders_resource_forks_do_not_reach_the_profile() {
        let root = scratch("macosx");
        let pkg = files(&[
            ("manifest.json", br#"{"name":"Mac","version":"1"}"#),
            ("__MACOSX/._manifest.json", b"fork"),
        ]);
        let s = stage(Package::Files(&pkg), &root.join("s"), &root.join("k.json"), || Ok(b"k".to_vec())).unwrap();
        install_staged(&s, &root.join("p/ext")).unwrap();
        assert!(!root.join("p/ext/__MACOSX").exists());
    }

    #[test]
    fn packages_that_are_not_one_extension_say_so() {
        let root = scratch("badpkg");
        let k = root.join("k.json");
        let gen = || Ok(b"k".to_vec());

        let err = stage(Package::Archive(b"hello"), &root.join("a"), &k, gen).unwrap_err().to_string();
        assert!(err.contains("not_a_package"), "{err}");

        let none = files(&[("readme.txt", b"x")]);
        let err = stage(Package::Files(&none), &root.join("b"), &k, gen).unwrap_err().to_string();
        assert!(err.contains("no_manifest"), "{err}");

        let two = files(&[("a/manifest.json", b"{}"), ("b/manifest.json", b"{}")]);
        let err = stage(Package::Files(&two), &root.join("c"), &k, gen).unwrap_err().to_string();
        assert!(err.contains("several_manifests"), "{err}");

        let evil = files(&[("../escape/manifest.json", b"{}")]);
        let err = stage(Package::Files(&evil), &root.join("d"), &k, gen).unwrap_err().to_string();
        assert!(err.contains("climbs out"), "{err}");

    }

    #[test]
    fn a_generated_key_is_what_chromium_reads_as_a_key() {
        // DER SubjectPublicKeyInfo: a SEQUENCE, and 294 bytes for RSA-2048,
        // which is the length of every Web Store key.
        let key = generate_key().unwrap();
        assert_eq!(key[0], 0x30);
        assert_eq!(key.len(), 294);
        assert_ne!(key, generate_key().unwrap());
    }
}
