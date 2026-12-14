// SPDX-License-Identifier: AGPL-3.0-or-later
//! Local backup controls. No web API, arbitrary agent method or team authority.
use std::{collections::BTreeMap, path::PathBuf};
use serde_json::{json, Value};
use tauri::State;
use crate::commands::{ApiErr, AppState};

fn local(state: &AppState) -> Result<(), ApiErr> {
    if state.settings.lock().unwrap().server_url.is_some() {
        return Err(ApiErr::coded("backup.localOnly", "backup.localOnly"));
    }
    Ok(())
}

#[tauri::command]
pub async fn backup_job(state: State<'_, AppState>, action: String, request: Option<Value>, id: Option<String>) -> Result<Value, ApiErr> {
    local(&state)?;
    crate::agent::ensure_running().await?;
    let (method, params) = match action.as_str() {
        "status" => ("backup.status", json!({})),
        "history" => ("backup.history", json!({})),
        "start" => ("backup.start", request.ok_or_else(|| ApiErr::coded("backup.requestInvalid", "backup.requestInvalid"))?),
        "cancel" => ("backup.cancel", json!({"id":id})),
        _ => return Err(ApiErr::coded("backup.requestInvalid", "backup.requestInvalid")),
    };
    Ok(crate::agent::call(method, params).await?)
}

#[tauri::command]
pub async fn backup_choose(app: tauri::AppHandle, state: State<'_, AppState>, kind: String, initial: Option<String>) -> Result<Option<String>, ApiErr> {
    local(&state)?;
    let kind = match kind.as_str() {
        "archive" => crate::file_picker::Kind::BackupArchive,
        "directory" => crate::file_picker::Kind::Directory,
        _ => return Err(ApiErr::coded("backup.requestInvalid", "backup.requestInvalid")),
    };
    let initial = initial.filter(|path| std::path::Path::new(path).is_dir());
    crate::file_picker::choose(app, kind, initial).await
}

#[tauri::command]
pub async fn backup_open(state: State<'_, AppState>) -> Result<(), ApiErr> {
    local(&state)?;
    let status: Value = crate::agent::call("backup.status", json!({})).await?;
    if status["operation"] != "restore" || status["state"] != "complete" {
        return Err(ApiErr::coded("backup.restoreFirst", "backup.restoreFirst"));
    }
    let path = status["result"]["path"].as_str().ok_or_else(|| ApiErr::coded("backup.restoreFirst", "backup.restoreFirst"))?;
    let target = PathBuf::from(path);
    let marker: Value = serde_json::from_slice(&std::fs::read(target.join(".restored-workspace.json")).map_err(|_| ApiErr::coded("backup.restoreFirst", "backup.restoreFirst"))?)
        .map_err(|_| ApiErr::coded("backup.restoreFirst", "backup.restoreFirst"))?;
    if marker["schema"] != 1 || marker["id"] != status["result"]["id"] {
        return Err(ApiErr::coded("backup.restoreFirst", "backup.restoreFirst"));
    }
    let executable = std::env::current_exe().map_err(|_| ApiErr::coded("backup.openFailed", "backup.openFailed"))?;
    let mut command = std::process::Command::new(executable);
    command.env("FURY_HOME", &target)
        .env_remove("FURY_SOCKET")
        .env_remove("WEBVIEW2_USER_DATA_FOLDER").env_remove("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS")
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|_| ApiErr::coded("backup.openFailed", "backup.openFailed"))?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

/// Preferences are applied before React mounts. Credentials and team settings
/// have no path through this command; only an explicitly restored local home.
#[tauri::command]
pub fn backup_preferences(applied: bool) -> Result<BTreeMap<String, String>, ApiErr> {
    restored_preferences(&fury_platform::dirs::data_dir(), applied)
}

fn restored_preferences(home: &std::path::Path, applied: bool) -> Result<BTreeMap<String, String>, ApiErr> {
    let path = home.join(".restore-ui.json");
    if !home.join(".restored-workspace.json").is_file() || !path.exists() { return Ok(BTreeMap::new()); }
    let fail = || ApiErr::coded("backup.preferencesInvalid", "backup.preferencesInvalid");
    let metadata = std::fs::symlink_metadata(&path).map_err(|_| fail())?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > 4 * 1024 * 1024 { return Err(fail()); }
    if applied { std::fs::remove_file(path).map_err(|_| fail())?; return Ok(BTreeMap::new()); }
    let mut ui: BTreeMap<String, String> = serde_json::from_slice(&std::fs::read(path).map_err(|_| fail())?)
        .map_err(|_| fail())?;
    ui.retain(|key, _| fury_shared::backup_preference_key(key));
    Ok(ui)
}

#[test]
fn restored_preferences_filter_legacy_files_before_ipc_and_wait_for_acknowledgement() {
    use std::fs;
    let home = std::env::temp_dir().join(format!("fury-pref-{}", uuid::Uuid::now_v7()));
    fs::create_dir(&home).unwrap();
    let path = home.join(".restore-ui.json");
    let marker = home.join(".restored-workspace.json");
    let result = std::panic::catch_unwind(|| {
        let original = br#"{"fury.theme":"light","fury.sort.retired":"x","fury.workspace.profiles:team:example":"x","fury.token":"x"}"#;
        fs::write(&path, original).unwrap();
        assert!(restored_preferences(&home, false).unwrap().is_empty());
        fs::write(&marker, b"{}").unwrap();
        assert_eq!(restored_preferences(&home, false).unwrap(), BTreeMap::from([("fury.theme".into(), "light".into())]));
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(restored_preferences(&home, true).unwrap().is_empty());
        assert!(!path.exists());
        fs::write(&path, b"{").unwrap();
        assert!(restored_preferences(&home, false).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{");
    });
    for file in [path, marker] {
        if file.exists() { fs::remove_file(file).unwrap(); }
    }
    fs::remove_dir(home).unwrap();
    if let Err(error) = result { std::panic::resume_unwind(error); }
}
