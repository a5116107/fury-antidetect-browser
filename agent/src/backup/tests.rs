// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use sqlx::Connection;

async fn fixture() -> (TempDir, Store, String, String, String) {
    let root = TempDir::new("full-backup");
    let store = Store::open_for_tests(&root.join("fury.db")).await.unwrap();
    let project = store.default_project().await.unwrap();
    let proxy: crate::store::Proxy = serde_json::from_value(serde_json::json!({"id":"", "name":"Route", "kind":"http", "host":"exit.invalid", "port":3000,
        "username":"fixture-user", "password":"PRIVATE_PROXY_PASSWORD", "last_country":null,"last_ip":null,"last_timezone":null,"last_location":null,
        "rotate_url":null,"checker_url":null})).unwrap();
    let proxy = store.upsert_proxy(&proxy).await.unwrap();
    let profile: crate::store::Profile = serde_json::from_value(serde_json::json!({"id":"", "project_id":project,"name":"Retained account", "notes":"Saved note", "tags":["kept"],
        "status":"ready", "persona_id":"win11-rtx4060-1920x1080", "fp_seed":741,"proxy_id":proxy,"proxy":null,"timezone":"Etc/UTC","languages":["en"],
        "overrides":{},"start_urls":[],"allow_no_proxy":false,"last_opened_at":null})).unwrap();
    let profile = store.upsert_profile(&profile).await.unwrap();
    store.save_local_value("proxy_draft:local", Some(&serde_json::json!({"secret":"PRIVATE_PROXY_DRAFT"}))).await.unwrap();
    let account = root.join("profiles").join(&profile);
    std::fs::create_dir_all(account.join("Default/Local Storage")).unwrap();
    std::fs::create_dir_all(account.join("Default/Cache")).unwrap();
    std::fs::write(account.join("Default/Local Storage/account.data"), b"PRESERVED_ACCOUNT_STORAGE").unwrap();
    std::fs::write(account.join("Default/Cache/download"), b"DISPOSABLE_CACHE").unwrap();
    let device_id=uuid::Uuid::now_v7().to_string();
    let device_data=root.join("devices").join(&device_id).join("avds/FuryDevice.avd");
    std::fs::create_dir_all(&device_data).unwrap();
    std::fs::write(device_data.join("userdata-qemu.img"),b"PRESERVED_ANDROID_APP_DATA").unwrap();
    let device=crate::devices::model::Device{id:device_id.clone(),name:"Retained device".into(),node:Default::default(),ram_mib:2048,cores:2,
        width:720,height:1280,density:320,proxy_id:Some(proxy.clone()),pool_id:None,dns_url:"https://dns.invalid/query".into(),dns_ca_pem:None,
        state:crate::devices::model::State::Stopped,generation:String::new(),revision:uuid::Uuid::now_v7().to_string(),created_at:0,updated_at:0,last_error:None};
    store.save_device(&device,None).await.unwrap();
    std::fs::write(root.join("bookmarks.json"), b"[]").unwrap();
    std::fs::write(root.join("farms.json"), b"[]").unwrap();
    (root, store, profile, proxy, device_id)
}

fn key() -> KeyMaterial { KeyMaterial { salt: [19; 16], key: [71; 32] } }
fn cancel() -> Arc<AtomicBool> { Arc::new(AtomicBool::new(false)) }

#[tokio::test]
async fn a_full_snapshot_preserves_ids_wal_data_and_independently_rewraps_secrets() {
    let (root, store, profile, proxy, device_id) = fixture().await;
    let directory = root.join("backups");
    let material = KeyMaterial::derive("a real recovery passphrase").unwrap();
    store.save_local_api_settings(&crate::store::LocalApiSettings { enabled:true, port:35000, ..Default::default() }).await.unwrap();
    store.create_api_token("Retained original token", &"ab".repeat(32), &["status:read".into()], None).await.unwrap();
    store.save_local_value("backup_history", Some(&serde_json::json!([{"path":"DO_NOT_DELETE_SOURCE_BACKUPS"}]))).await.unwrap();
    let ui = BTreeMap::from([("fury.theme".into(), "light".into()),
        ("fury.sort.profiles".into(), r#"{"key":"name","dir":"desc"}"#.into())]);
    let summary = create(&store, &root, &directory, &material, ui.clone(), DEFAULT_LIMIT, cancel()).await.unwrap();
    assert_eq!((summary.profiles, summary.proxies), (1, 1));
    assert_eq!(summary.cookie_profiles, 0);
    let file = Path::new(&summary.path);
    let raw = std::fs::read(file).unwrap();
    for private in [b"PRIVATE_PROXY_PASSWORD".as_slice(), b"PRIVATE_PROXY_DRAFT", crate::bundle::hex(&[42; 32]).as_bytes()] {
        assert!(!raw.windows(private.len()).any(|window| window == private));
        assert!(!serde_json::to_string(&summary).unwrap().contains(&String::from_utf8_lossy(private).to_string()));
    }
    assert_eq!(verify(file, "a real recovery passphrase", &cancel()).unwrap().sha256, summary.sha256);
    let target = root.join("restored");
    let other_vault = Vault::for_tests([9; 32]);
    let result = restore(file, "a real recovery passphrase", &target, &other_vault, &cancel()).await.unwrap();
    assert_eq!(result.profiles, 1);
    let restored_ui = std::fs::read(target.join(".restore-ui.json")).unwrap();
    assert_eq!(serde_json::from_slice::<BTreeMap<String, String>>(&restored_ui).unwrap(), ui);
    assert_eq!(std::fs::read(target.join("profiles").join(&profile).join("Default/Local Storage/account.data")).unwrap(), b"PRESERVED_ACCOUNT_STORAGE");
    assert_eq!(std::fs::read(target.join("devices").join(&device_id).join("avds/FuryDevice.avd/userdata-qemu.img")).unwrap(),b"PRESERVED_ANDROID_APP_DATA");
    assert!(!target.join("profiles").join(&profile).join("Default/Cache").exists());
    assert!(target.join("bookmarks.json").exists());
    let (profiles, count, _) = Store::backup_inventory(&target.join("fury.db"), [9; 32]).await.unwrap();
    assert_eq!((profiles.len(), count), (1, 1));
    assert_eq!(profiles[0].id, profile);
    assert_eq!(profiles[0].proxy_id.as_deref(), Some(proxy.as_str()));
    assert_eq!(profiles[0].fp_seed, 741);
    let mut database = sqlx::SqliteConnection::connect_with(&sqlx::sqlite::SqliteConnectOptions::new().filename(target.join("fury.db"))).await.unwrap();
    let sealed_device:String=sqlx::query_scalar("SELECT record FROM android_devices WHERE id=?").bind(&device_id).fetch_one(&mut database).await.unwrap();
    assert!(other_vault.open_value(&sealed_device).contains("Retained device"));
    assert!(!store.vault().opens(&sealed_device),"Device credentials/settings are rebound to the restored machine vault");
    let sealed: String = sqlx::query_scalar("SELECT password FROM proxies WHERE id=?").bind(&proxy).fetch_one(&mut database).await.unwrap();
    assert_eq!(other_vault.open_value(&sealed), "PRIVATE_PROXY_PASSWORD");
    assert!(!store.vault().opens(&sealed), "The restored database is not still bound to the original vault");
    let draft: String = sqlx::query_scalar("SELECT value FROM agent_settings WHERE key='proxy_draft:local'").fetch_one(&mut database).await.unwrap();
    assert!(other_vault.open_value(&draft).contains("PRIVATE_PROXY_DRAFT"));
    assert_eq!(sqlx::query_scalar::<_, String>("PRAGMA integrity_check").fetch_one(&mut database).await.unwrap(), "ok");
    let settings: String = sqlx::query_scalar("SELECT value FROM agent_settings WHERE key='local_api_settings'").fetch_one(&mut database).await.unwrap();
    assert!(!serde_json::from_str::<crate::store::LocalApiSettings>(&settings).unwrap().enabled);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM api_tokens WHERE revoked_at IS NULL").fetch_one(&mut database).await.unwrap(),0);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM agent_settings WHERE key='backup_history'").fetch_one(&mut database).await.unwrap(),0);
    database.close().await.unwrap();
    assert_eq!(store.proxy(&proxy).await.unwrap().unwrap().password.as_deref(), Some("PRIVATE_PROXY_PASSWORD"));
    assert!(store.local_api_settings().await.unwrap().unwrap().enabled);
    assert!(store.api_tokens().await.unwrap().iter().any(|token| token.revoked_at.is_none()));
    assert!(!directory.read_dir().unwrap().any(|entry| entry.unwrap().file_name().to_string_lossy().ends_with(".pending")));
    store.close_for_tests().await;
}

#[tokio::test]
async fn failed_cancelled_or_corrupt_backups_preserve_the_last_good_file_and_user_destination() {
    let (root, store, _, _, _) = fixture().await;
    let directory = root.join("backups");
    let material = KeyMaterial::derive("restore fixture password").unwrap();
    let summary = create(&store, &root, &directory, &material, Default::default(), DEFAULT_LIMIT, cancel()).await.unwrap();
    let original = std::fs::read(&summary.path).unwrap();
    assert!(create(&store, &root, &directory, &material, Default::default(), 1024, cancel()).await.is_err());
    let cancelled = cancel(); cancelled.store(true, Ordering::Relaxed);
    assert!(create(&store, &root, &directory, &material, Default::default(), DEFAULT_LIMIT, cancelled).await.is_err());
    assert_eq!(std::fs::read(&summary.path).unwrap(), original);
    let other_vault = Vault::for_tests([9; 32]);
    let target = root.join("new-copy");
    assert!(restore(Path::new(&summary.path), "wrong password", &target, &other_vault, &cancel()).await.is_err());
    assert!(!target.exists());
    std::fs::create_dir(&target).unwrap(); std::fs::write(target.join("user-file"), b"DO_NOT_OVERWRITE").unwrap();
    assert!(restore(Path::new(&summary.path), "restore fixture password", &target, &other_vault, &cancel()).await.is_err());
    assert_eq!(std::fs::read(target.join("user-file")).unwrap(), b"DO_NOT_OVERWRITE");
    let broken = root.join("corrupt.furybackup"); let mut changed = original.clone();
    let last = changed.len()-1; changed[last] ^= 1; std::fs::write(&broken, changed).unwrap();
    assert!(restore(&broken, "restore fixture password", &root.join("broken-copy"), &other_vault, &cancel()).await.is_err());
    assert!(!root.join("broken-copy").exists());
    assert_eq!(std::fs::read(&summary.path).unwrap(), original);
    assert!(!root.read_dir().unwrap().any(|entry| entry.unwrap().file_name().to_string_lossy().ends_with(".pending")));
    assert!(!directory.read_dir().unwrap().any(|entry| entry.unwrap().file_name().to_string_lossy().ends_with(".pending")));
    store.close_for_tests().await;
}

#[tokio::test]
async fn snapshot_metadata_does_not_follow_later_live_database_edits() {
    let (root, store, profile, _, _) = fixture().await;
    let snapshot = root.join("snapshot.db");
    store.backup_snapshot(&snapshot).await.unwrap();
    let mut changed = store.profile(&profile).await.unwrap().unwrap();
    changed.notes = "After the snapshot".into(); store.upsert_profile(&changed).await.unwrap();
    let (profiles, _, _) = Store::backup_inventory(&snapshot, [42;32]).await.unwrap();
    assert_eq!(profiles[0].notes, "Saved note");
    assert_eq!(store.profile(&profile).await.unwrap().unwrap().notes, "After the snapshot");
    assert!(store.backup_snapshot(&snapshot).await.is_err(), "An existing snapshot is never truncated");
    store.close_for_tests().await;
}

#[test]
fn invalid_paths_versions_and_short_passphrases_are_rejected() {
    for path in ["../outside", "/root/file", "workspace/C:secret", "workspace/a\\..\\secret"] {
        assert!(!safe_relative(Path::new(path)), "{path}");
    }
    assert!(safe_relative(&Path::new("workspace").join("profiles").join("account").join("file")));
    assert!(!version_supported("999.0.0")); assert!(!version_supported("0.7.99"));
    assert!(version_supported(env!("CARGO_PKG_VERSION")));
    assert!(KeyMaterial::derive("short").is_err());
}

#[test]
fn backup_accepts_only_known_local_preferences() {
    let entry = |key: &str| BTreeMap::from([(key.to_owned(), "fixture".to_owned())]);
    for key in ["fury.theme", "fury.language", "fury.when", "fury.update.auto",
        "fury.sort.profiles", "fury.sort.proxies", "fury.workspace.profiles:local"] {
        assert_eq!(validated_ui(entry(key), UiSource::Snapshot).unwrap(), entry(key));
        assert_eq!(validated_ui(entry(key), UiSource::Archive).unwrap(), entry(key));
    }
    for key in ["fury.sort.", "fury.sort.retired", "fury.workspace.profiles:local-old",
        "fury.workspace.profiles:local:other"] {
        assert!(validated_ui(entry(key), UiSource::Snapshot).is_err(), "{key}");
        assert!(validated_ui(entry(key), UiSource::Archive).unwrap().is_empty(), "{key}");
    }
    for key in ["fury.token", "fury.server", "fury.workspace.profiles:team:example"] {
        assert!(validated_ui(entry(key), UiSource::Snapshot).is_err(), "{key}");
        assert!(validated_ui(entry(key), UiSource::Archive).is_err(), "{key}");
    }
}

#[test]
fn archive_preferences_keep_original_limits_before_filtering() {
    let limit = 2 * 1024 * 1024;
    let mut ui = BTreeMap::from([("fury.sort.retired".into(), "x".repeat(limit + 1))]);
    assert_eq!(validated_ui(ui.clone(), UiSource::Archive).unwrap_err().to_string(), "backup.preferencesInvalid");
    ui.insert("fury.sort.retired".into(), "x".repeat(limit));
    ui.insert("fury.theme".into(), "x".repeat(limit));
    assert_eq!(validated_ui(ui, UiSource::Archive).unwrap_err().to_string(), "backup.preferencesTooLarge");
}

#[test]
fn unpack_filters_legacy_extras_from_the_recovery_manifest() {
    let manifest = serde_json::json!({
        "schema": 1, "id": uuid::Uuid::now_v7(), "app_version": "0.7.0", "created_at": "", "platform": "windows",
        "profiles": 0, "proxies": 0, "vault_key": "01".repeat(32), "cookie_keys": {},
        "ui": {"fury.theme": "light", "fury.sort.retired": "old", "fury.workspace.profiles:local-old": "old"}
    });
    let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut tar = tar::Builder::new(gzip);
    append_bytes(&mut tar, "manifest.json", &serde_json::to_vec(&manifest).unwrap()).unwrap();
    append_bytes(&mut tar, "workspace/fury.db", b"").unwrap();
    let entry = Entry { path: "workspace/fury.db".into(), bytes: 0, sha256: crate::bundle::hex(&Sha256::digest(b"")) };
    append_bytes(&mut tar, "inventory.json", &serde_json::to_vec(&[entry]).unwrap()).unwrap();
    let bytes = tar.into_inner().unwrap().finish().unwrap();
    let (manifest, _) = unpack(bytes.as_slice(), None, &cancel()).unwrap();
    assert_eq!(manifest.ui, BTreeMap::from([("fury.theme".into(), "light".into())]));
}

#[test]
fn cancelling_during_output_is_bounded_and_does_not_write_more_ciphertext() {
    let cancellation = cancel();
    let mut writer = BoundedWriter { inner: Vec::new(), bytes: 0, limit: 1024, cancel: cancellation.clone() };
    writer.write_all(b"first").unwrap(); cancellation.store(true, Ordering::Relaxed);
    assert!(writer.write_all(b"never written").is_err());
    assert_eq!(writer.inner, b"first");
}

#[test]
fn recovery_publication_does_not_replace_a_competing_empty_directory() {
    let root = TempDir::new("backup-publication");
    let source = root.join("staged"); let target = root.join("competing");
    std::fs::create_dir(&source).unwrap(); std::fs::write(source.join("data"), b"STAGED").unwrap();
    std::fs::create_dir(&target).unwrap();
    assert!(publish_directory(&source, &target).is_err());
    assert!(target.is_dir() && target.read_dir().unwrap().next().is_none());
    assert_eq!(std::fs::read(source.join("data")).unwrap(), b"STAGED");
}

#[cfg(windows)]
#[test]
fn user_paths_remain_usable_by_standard_file_choosers() {
    assert_eq!(display_path(Path::new(r"\\?\C:\Backups\one.furybackup")), r"C:\Backups\one.furybackup");
    assert_eq!(display_path(Path::new(r"\\?\UNC\HOST\Backups\one.furybackup")), r"\\HOST\Backups\one.furybackup");
}

#[tokio::test]
async fn unreadable_history_preserves_the_published_result_and_original_records() {
    let root = TempDir::new("backup-history");
    let store = Store::open_for_tests(&root.join("fury.db")).await.unwrap();
    let directory = root.join("backups");
    let original = serde_json::json!([{"unexpected":"retained"}]);
    store.save_local_value("backup_history", Some(&original)).await.unwrap();
    let summary = create(&store, &root, &directory, &key(), Default::default(), DEFAULT_LIMIT, cancel()).await.unwrap();
    assert!(history(&store).await.is_err());
    let result = published_result(&store, summary.clone()).await.unwrap();
    assert_eq!(result["history_saved"], false);
    assert_eq!(result["path"], summary.path);
    assert_eq!(result["sha256"], file_digest(Path::new(&summary.path)).unwrap());
    assert_eq!(store.local_value("backup_history").await.unwrap(), Some(original));

    store.save_local_value("backup_history", None).await.unwrap();
    let saved = published_result(&store, summary.clone()).await.unwrap();
    assert_eq!(saved, serde_json::to_value(&summary).unwrap());
    assert_eq!(history(&store).await.unwrap()[0].id, summary.id);
    store.close_for_tests().await;
}

#[tokio::test]
async fn an_unreadable_source_secret_is_rejected_before_publishing_a_backup() {
    let (root, store, _, proxy, _) = fixture().await;
    let mut database = sqlx::SqliteConnection::connect_with(&sqlx::sqlite::SqliteConnectOptions::new().filename(root.join("fury.db"))).await.unwrap();
    let sealed = Vault::for_tests([9;32]).seal("A_SECRET_FROM_A_DIFFERENT_VAULT");
    sqlx::query("UPDATE proxies SET password=? WHERE id=?").bind(sealed).bind(proxy).execute(&mut database).await.unwrap();
    database.close().await.unwrap();
    let material = key();
    let error = create(&store, &root, &root.join("backups"), &material, Default::default(), DEFAULT_LIMIT, cancel()).await.unwrap_err();
    assert_eq!(error.to_string(), "backup.sourceVaultInvalid");
    assert_eq!(root.join("backups").read_dir().unwrap().count(), 0);
    store.close_for_tests().await;
}
