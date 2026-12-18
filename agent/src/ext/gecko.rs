// SPDX-License-Identifier: AGPL-3.0-or-later
//! Immutable XPI metadata; only Gecko's permanent installer verifies signatures.
use super::{Installed, MAX_PACKAGE_BYTES};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, io::Read, path::Path};

#[derive(Debug, Serialize)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub version: String,
    pub sha256: String,
    pub licence: Option<String>,
    pub permissions: BTreeSet<String>,
    pub optional_permissions: BTreeSet<String>,
    pub content_scripts: BTreeSet<String>,
    pub data_collection_required: BTreeSet<String>,
    pub data_collection_optional: BTreeSet<String>,
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

pub fn valid_id(id: &str) -> bool {
    let uuid = id
        .strip_prefix('{')
        .and_then(|id| id.strip_suffix('}'))
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok());
    let email = id
        .split_once('@')
        .is_some_and(|(name, host)| !name.is_empty() && !host.is_empty() && !host.contains('@'));
    (uuid || email)
        && id.len() <= 255
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"@._-+{}".contains(&c))
}

impl Package {
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let mut archive = super::archive(&bytes).context("ext.xpiInvalid")?;
        // Presence is a prerequisite, never a signature-verification claim.
        for name in ["META-INF/manifest.mf", "META-INF/mozilla.rsa"] {
            ensure!(
                archive.by_name(name).is_ok_and(|entry| entry.size() > 0),
                "ext.xpiUnsigned"
            );
        }
        let read_json =
            |archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str| -> Result<Value> {
                let entry = archive.by_name(name).context("ext.xpiInvalid")?;
                ensure!(entry.size() <= 1024 * 1024, "ext.xpiInvalid");
                let mut text = Vec::new();
                entry.take(1024 * 1024 + 1).read_to_end(&mut text)?;
                ensure!(text.len() <= 1024 * 1024, "ext.xpiInvalid");
                serde_json::from_slice(&text).context("ext.xpiInvalid")
            };
        let manifest = read_json(&mut archive, "manifest.json")?;
        ensure!(
            matches!(manifest["manifest_version"].as_u64(), Some(2 | 3)),
            "ext.xpiInvalid"
        );
        let modern = manifest.pointer("/browser_specific_settings/gecko");
        let legacy = manifest.pointer("/applications/gecko");
        ensure!(
            modern.is_none() || legacy.is_none() || modern == legacy,
            "ext.xpiInvalid"
        );
        let settings = modern.or(legacy).context("ext.xpiInvalid")?;
        let id = settings["id"]
            .as_str()
            .filter(|id| valid_id(id))
            .context("ext.xpiInvalid")?
            .to_owned();
        let text = |key: &str| {
            manifest[key]
                .as_str()
                .filter(|value| {
                    !value.trim().is_empty()
                        && value.len() <= 4096
                        && !value.chars().any(char::is_control)
                })
                .map(str::to_owned)
                .context("ext.xpiInvalid")
        };
        let mut name = text("name")?;
        if let Some(key) = name
            .strip_prefix("__MSG_")
            .and_then(|key| key.strip_suffix("__"))
        {
            let locale = manifest["default_locale"]
                .as_str()
                .filter(|locale| {
                    !locale.is_empty()
                        && locale
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                })
                .context("ext.xpiInvalid")?;
            let messages = read_json(&mut archive, &format!("_locales/{locale}/messages.json"))?;
            name = messages
                .as_object()
                .and_then(|messages| {
                    messages
                        .iter()
                        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(key))
                })
                .and_then(|(_, value)| value["message"].as_str())
                .filter(|name| {
                    !name.trim().is_empty()
                        && name.len() <= 4096
                        && !name.chars().any(char::is_control)
                })
                .context("ext.xpiInvalid")?
                .to_owned();
        }
        let mut permissions = BTreeSet::new();
        let mut optional_permissions = BTreeSet::new();
        let mut content_scripts = BTreeSet::new();
        let mut data_collection_required = BTreeSet::new();
        let mut data_collection_optional = BTreeSet::new();
        let collect = |value: Option<&Value>, output: &mut BTreeSet<String>| -> Result<()> {
            if let Some(value) = value {
                let items = value
                    .as_array()
                    .filter(|items| items.len() <= 1000)
                    .context("ext.xpiInvalid")?;
                for item in items {
                    let item = item
                        .as_str()
                        .filter(|item| {
                            !item.is_empty()
                                && item.len() <= 4096
                                && !item.chars().any(char::is_control)
                        })
                        .context("ext.xpiInvalid")?;
                    output.insert(item.to_owned());
                }
            }
            Ok(())
        };
        for key in ["permissions", "host_permissions"] {
            collect(manifest.get(key), &mut permissions)?;
        }
        for key in ["optional_permissions", "optional_host_permissions"] {
            collect(manifest.get(key), &mut optional_permissions)?;
        }
        if let Some(data) = settings.get("data_collection_permissions") {
            let object = data.as_object().context("ext.xpiInvalid")?;
            ensure!(
                object
                    .keys()
                    .all(|key| matches!(key.as_str(), "required" | "optional")),
                "ext.xpiInvalid"
            );
            collect(object.get("required"), &mut data_collection_required)?;
            collect(object.get("optional"), &mut data_collection_optional)?;
        }
        if let Some(scripts) = manifest.get("content_scripts") {
            let scripts = scripts
                .as_array()
                .filter(|scripts| scripts.len() <= 1000)
                .context("ext.xpiInvalid")?;
            for script in scripts {
                collect(script.get("matches"), &mut content_scripts)?;
            }
        }
        let licence = manifest
            .get("license")
            .and_then(Value::as_str)
            .filter(|value| value.len() <= 4096 && !value.chars().any(char::is_control))
            .map(str::to_owned);
        let version = text("version")?;
        let sha256 = format!("{:x}", Sha256::digest(&bytes));
        drop(archive);
        Ok(Self {
            id,
            name,
            version,
            sha256,
            licence,
            permissions,
            optional_permissions,
            content_scripts,
            data_collection_required,
            data_collection_optional,
            bytes,
        })
    }

    pub fn installed(&self, root: &Path) -> Installed {
        Installed {
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            path: root
                .join("extensions")
                .join(format!("{}.xpi", self.id))
                .display()
                .to_string(),
        }
    }
}

fn read_optional(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink() && metadata.len() <= limit as u64,
        "ext.xpiInvalid"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(metadata.file_attributes() & 0x400 == 0, "ext.xpiInvalid");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "ext.xpiInvalid");
    Ok(bytes)
}

pub fn check_layout(root: &Path) -> Result<()> {
    for path in [root.to_path_buf(), root.join("extensions")] {
        match std::fs::symlink_metadata(path) {
            Ok(metadata) => {
                ensure!(
                    metadata.is_dir() && !metadata.file_type().is_symlink(),
                    "ext.xpiInvalid"
                );
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(metadata.file_attributes() & 0x400 == 0, "ext.xpiInvalid");
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub fn inventory(root: &Path) -> Result<Vec<Value>> {
    check_layout(root)?;
    let bytes = read_optional(&root.join("extensions.json"), 16 * 1024 * 1024)?;
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_slice(&bytes).context("ext.xpiInvalid")?;
    let addons = value["addons"].as_array().context("ext.xpiInvalid")?;
    Ok(addons
        .iter()
        .filter(|addon| addon["location"] == "app-profile" && addon["type"] == "extension")
        .cloned()
        .collect())
}

pub fn installed(root: &Path) -> Result<Vec<Installed>> {
    let mut extensions = Vec::new();
    for addon in inventory(root)? {
        let id = addon["id"]
            .as_str()
            .filter(|id| valid_id(id))
            .context("ext.xpiInvalid")?;
        extensions.push(Installed {
            id: id.into(),
            name: addon
                .pointer("/defaultLocale/name")
                .and_then(Value::as_str)
                .unwrap_or(id)
                .into(),
            version: addon["version"].as_str().unwrap_or("?").into(),
            path: root
                .join("extensions")
                .join(format!("{id}.xpi"))
                .display()
                .to_string(),
        });
    }
    extensions.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(extensions)
}

/// Bind consent to the actual profile, inventory and current same-ID archive.
pub fn revision(root: &Path, profile: &crate::store::Profile, id: &str) -> Result<String> {
    check_layout(root)?;
    ensure!(valid_id(id), "ext.xpiInvalid");
    let mut hash = Sha256::new();
    for bytes in [
        serde_json::to_vec(profile)?,
        read_optional(&root.join(".fury-engine"), 128)?,
        read_optional(&root.join("extensions.json"), 16 * 1024 * 1024)?,
        read_optional(
            &root.join("extensions").join(format!("{id}.xpi")),
            MAX_PACKAGE_BYTES,
        )?,
    ] {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub fn verify_installed(root: &Path, package: &Package) -> Result<Installed> {
    let record = inventory(root)?
        .into_iter()
        .find(|addon| addon["id"] == package.id)
        .context("ext.xpiVerifyFailed")?;
    ensure!(
        record["version"] == package.version
            && record["active"] == true
            && record["appDisabled"] == false
            && record["userDisabled"] == false
            && record["signedState"]
                .as_i64()
                .is_some_and(|state| state >= 2),
        "ext.xpiVerifyFailed"
    );
    let bytes = read_optional(
        &root.join("extensions").join(format!("{}.xpi", package.id)),
        MAX_PACKAGE_BYTES,
    )?;
    ensure!(
        format!("{:x}", Sha256::digest(bytes)) == package.sha256,
        "ext.xpiVerifyFailed"
    );
    Ok(package.installed(root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Cursor, Write};

    fn package(manifest: Value, signed: bool) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in [
            ("manifest.json", serde_json::to_vec(&manifest).unwrap()),
            ("META-INF/manifest.mf", b"candidate metadata".to_vec()),
            ("META-INF/mozilla.rsa", b"not a real signature".to_vec()),
        ] {
            if !signed && name.starts_with("META-INF/") {
                continue;
            }
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(&bytes).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }
    fn manifest() -> Value {
        json!({"manifest_version":2,"name":"Fixture","version":"1.0",
        "browser_specific_settings":{"gecko":{"id":"fixture@fury.invalid",
            "data_collection_permissions":{"required":["websiteContent"],"optional":["locationInfo"]}}},
        "permissions":["storage","https://required.invalid/*"],"optional_host_permissions":["https://optional.invalid/*"],
        "content_scripts":[{"matches":["https://script.invalid/*"],"js":["script.js"]}]})
    }

    #[test]
    fn preview_keeps_exact_bytes_and_all_declared_access_without_claiming_a_signature_check() {
        let bytes = package(manifest(), true);
        let info = Package::parse(bytes.clone()).unwrap();
        assert_eq!(info.bytes, bytes);
        assert_eq!(info.sha256, format!("{:x}", Sha256::digest(&info.bytes)));
        assert_eq!(info.permissions.len(), 2);
        assert!(info
            .optional_permissions
            .contains("https://optional.invalid/*"));
        assert!(info.content_scripts.contains("https://script.invalid/*"));
        assert!(info.data_collection_required.contains("websiteContent"));
        assert!(info.data_collection_optional.contains("locationInfo"));
        let root = crate::tmp::TempDir::new("xpi-verification");
        assert!(
            verify_installed(&root, &info).is_err(),
            "metadata alone proves no native installation"
        );
    }

    #[test]
    fn rejects_unsigned_ambiguous_identity_and_hidden_permission_shapes() {
        assert!(Package::parse(package(manifest(), false)).is_err());
        for id in [
            "../fixture",
            "fixture",
            "a@b@c",
            "fixture@../invalid",
            "CON",
            "a@b\n",
        ] {
            assert!(!valid_id(id), "{id:?}");
        }
        assert!(valid_id("{12345678-1234-1234-1234-123456789abc}"));
        for change in [
            json!({"applications":{"gecko":{"id":"other@fury.invalid"}}}),
            json!({"permissions":{"storage":true}}),
            json!({"content_scripts":"hidden"}),
            json!({"name":""}),
        ] {
            let mut manifest = manifest();
            manifest
                .as_object_mut()
                .unwrap()
                .extend(change.as_object().unwrap().clone());
            assert!(Package::parse(package(manifest, true)).is_err());
        }
    }

    #[test]
    fn native_data_collection_has_visible_arrays_and_unambiguous_legacy_settings() {
        let mut value = manifest();
        value["applications"] = value["browser_specific_settings"].clone();
        assert!(Package::parse(package(value.clone(), true)).is_ok());
        value["applications"]["gecko"]["data_collection_permissions"]["optional"] =
            json!(["personalInfo"]);
        assert!(Package::parse(package(value, true)).is_err());
        for data in [
            json!({"required":{"websiteContent":true}}),
            json!({"unknown":["personalInfo"]}),
            json!("hidden"),
        ] {
            let mut value = manifest();
            value["browser_specific_settings"]["gecko"]["data_collection_permissions"] = data;
            assert!(Package::parse(package(value, true)).is_err());
        }
    }

    #[test]
    fn unsafe_native_storage_is_rejected_without_replacing_or_creating_files() {
        let root = crate::tmp::TempDir::new("xpi-layout");
        std::fs::write(root.join("extensions"), b"KEEP_ORIGINAL").unwrap();
        assert!(inventory(&root).is_err());
        assert_eq!(
            std::fs::read(root.join("extensions")).unwrap(),
            b"KEEP_ORIGINAL"
        );
        assert!(!root.join("extensions.json").exists());
        assert!(check_layout(&root.join("not-created")).is_ok());
        assert!(!root.join("not-created").exists());
    }
}
