// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Fury desktop — the native shell.
//!
//! Thin by design. The shell owns the window, the connection to the server and
//! the session token; everything an operator sees is the React app under
//! `../src`, and everything that touches a profile will be the agent
//! (docs/01-architecture.md). What lives here is what a web page cannot do:
//! keep a credential out of the document, reach a self-hosted server without
//! asking it for CORS, and refuse to run twice.

// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod backup;
mod assistants;
mod commands;
mod oidc;
mod crypto;
mod file_picker;
mod private_file;
mod session;
mod settings;
mod spreadsheet;
mod update;

#[cfg(test)]
#[path = "../build.rs"]
mod build_artifact_tests;

#[cfg(test)]
mod json_input_tests {
    use serde::Deserialize;
    use serde_json::{value::RawValue, Map, Value};

    #[test]
    fn raw_value_map_conversion_validates_one_value_and_nested_raw_input() {
        let input=r#"{"$serde_json::private::RawValue":"1,\"role\":\"admin\""}"#;
        let map:Map<String,Value>=serde_json::from_str(input).unwrap();
        assert!(<&RawValue>::deserialize(&map).is_err());
        let mut nested="1".to_owned();
        for _ in 0..3 {
            let text=format!("{}{nested}{}","[".repeat(120),"]".repeat(120)).replace('\\',"\\u005c").replace('"',"\\u0022");
            nested=format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
        }
        assert!(serde_json::from_str::<Value>(&nested).is_err());
        let ordinary:Value=serde_json::from_str(r#"{"role":"user","data":{"message":"原文"}}"#).unwrap();
        assert_eq!(ordinary["role"],"user");assert_eq!(ordinary["data"]["message"],"原文");
    }

    #[test]
    fn invalid_unicode_boolean_map_key_returns_valid_utf8_error() {
        let error=serde_json::from_str::<std::collections::HashMap<bool,i32>>("{\"非ASCII\":1}").unwrap_err().to_string();
        assert!(std::str::from_utf8(error.as_bytes()).is_ok());
        assert_eq!(serde_json::from_str::<std::collections::HashMap<bool,i32>>(r#"{"true":1}"#).unwrap().get(&true),Some(&1));
    }
}

use std::sync::Mutex;
use std::time::Duration;

use tauri::Manager;

use commands::AppState;
use session::Session;
use settings::Settings;

fn isolated_identifier(config_dir: &std::path::Path) -> String {
    format!(
        "dev.fury.desktop.client{}",
        fury_platform::dirs::short_tag(config_dir)
    )
}

fn main() {
    // Windows Known Folders do not follow APPDATA overrides. An explicit
    // FURY_HOME must isolate the shell as well as the agent, including the
    // window-state plugin that runs before our setup callback.
    let isolated_config = std::env::var_os("FURY_HOME")
        .map(|home| std::path::absolute(std::path::PathBuf::from(home).join("desktop")))
        .transpose()
        .expect("resolve the explicit Fury home");
    if let Some(dir) = &isolated_config {
        std::fs::create_dir_all(dir).expect("create the explicit Fury configuration directory");
    }
    let window_state_file = isolated_config
        .as_ref()
        .map(|dir| {
            dir.join(".window-state.json")
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_else(|| ".window-state.json".into());
    let mut context = tauri::generate_context!();
    if let Some(dir) = &isolated_config {
        // A fixture and every explicitly isolated FURY_HOME represent distinct
        // clients even when they use one team server. Keep the shipped ID,
        // global window mutex and protocol namespace unchanged in normal use.
        context.config_mut().identifier = isolated_identifier(dir);
    }
    tauri::Builder::default()
        // Registered first, because plugins run in the order they are added and
        // this one has to decide whether the process should exist at all.
        //
        // What it is for: one settings file and one keychain binding per
        // machine, and the behaviour people expect from a dock icon. What it is
        // *not* for is protecting the profile lock — that lock belongs to the
        // agent (docs/01-architecture.md), and the case it would have to prevent
        // is the same user on two machines, where a single-instance guard on one
        // of them cannot help. The lock has to defend itself server-side.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        // Updates are checked against the public key in tauri.conf.json; the
        // private half never leaves the release machine. See update.rs.
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Size, position and maximised, and nothing else: restoring VISIBLE
        // would bring the window back hidden if it was ever saved while
        // hidden, and nothing here hides it on purpose. Saved by the plugin on
        // close; a position on a monitor that is gone is moved back on screen.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_filename(window_state_file)
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .build(),
        )
        .setup(move |app| {
            let config_dir = match &isolated_config {
                Some(dir) => dir.clone(),
                None => app.path().app_config_dir()?,
            };
            let settings = Settings::load(&config_dir);

            let session = Session::new();
            if let Some(url) = settings.server_url.as_deref() {
                session.bind(url);
            }

            let http = reqwest::Client::builder()
                // Long enough for a loaded self-hosted box, short enough that a
                // black-holed address reports itself rather than hanging the UI.
                .timeout(Duration::from_secs(20))
                .user_agent(concat!("fury-desktop/", env!("CARGO_PKG_VERSION")))
                .build()?;

            // Touch the credential store once, here, where a failure is
            // visible. keyring 4 marks its store "initialised" *before* it
            // builds one (v1.rs), so a single transient failure — a locked
            // keychain, a denied prompt — poisons the process: every later
            // Entry::new skips setup and fails against a store that was never
            // installed. Probing at startup turns that into one line in the log
            // at the moment it happens, instead of a session that silently
            // stops being remembered.
            if let Err(e) = keyring::Entry::new("dev.fury.desktop", "startup-probe") {
                eprintln!("keychain unavailable — sessions will not be remembered: {e}");
            }

            app.manage(AppState {
                http,
                settings: Mutex::new(settings),
                config_dir,
                session,
                locks: Default::default(),
                team_autofill: Default::default(),
                org_key: Default::default(),
                recovery: Default::default(),
                sso: Default::default(),
                proxy_source_import: Default::default(),
                switching: Default::default(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            spreadsheet::parse_profile_workbook,
            commands::shell_state,
            oidc::sso_begin,
            oidc::sso_status,
            oidc::sso_complete,
            oidc::sso_cancel,
            oidc::sso_configuration,
            oidc::sso_bindings,
            oidc::unlock_workspace,
            backup::backup_job,
            backup::backup_choose,
            backup::backup_open,
            backup::backup_preferences,
            commands::download_core,
            commands::core_versions,
            commands::device_host,
            commands::devices,
            commands::device_install,
            commands::choose_core_archive,
            commands::profile_core,
            commands::set_server,
            commands::invitation,
            commands::verify_code,
            commands::own_verify_code,
            commands::invitation_email,
            commands::invitation_email_verify,
            commands::server_info,
            commands::enrol,
            commands::signup,
            commands::server_allows_signup,
            commands::disconnect_server,
            commands::save_server_kit,
            commands::login,
            commands::login_totp,
            commands::recovery_status,
            commands::recovery_create,
            commands::recovery_cancel,
            commands::org_recoveries,
            commands::hand_over_ownership,
            commands::recovery_start,
            commands::recovery_poll,
            commands::recovery_verify,
            commands::recovery_finish,
            commands::recovery_abandon,
            commands::save_recovery_file,
            commands::totp_status,
            commands::totp_setup,
            commands::totp_confirm,
            commands::totp_verify,
            commands::totp_disable,
            commands::org_security,
            commands::set_org_security,
            commands::login_events,
            commands::sessions,
            commands::revoke_session,
            commands::revoke_member_sessions,
            commands::org_domain_lists,
            commands::access_roles,
            commands::save_access_role,
            commands::delete_access_role,
            commands::save_org_domain_list,
            commands::delete_org_domain_list,
            commands::logout,
            commands::me,
            commands::projects,
            commands::profiles,
            commands::share_profile,
            commands::upload_profile,
            commands::profile_shares,
            commands::revoke_share,
            commands::shared_with_me,
            commands::move_profiles,
            update::check_update,
            update::install_update,
            update::update_progress,
            assistants::assistants_state,
            assistants::assistants_model,
            assistants::assistants_test,
            assistants::assistants_upload,
            assistants::assistants_console,
            assistants::assistants_har,
            assistants::assistants_connect,
            assistants::assistants_disconnect,
            assistants::assistants_install_skill,
            update::open_url,
            commands::set_remember_org_key,
            commands::audit,
            commands::org_members,
            commands::invite,
            commands::set_member_role,
            commands::hand_over_key,
            commands::grants,
            commands::grant_access,
            commands::revoke_access,
            commands::remove_member,
            commands::launch,
            commands::stop,
            commands::switch_profile,
            commands::personas,
            commands::preview,
            commands::proxies,
            commands::proxy_pools,
            commands::save_proxy_pool,
            commands::delete_proxy_pool,
            commands::recover_proxy_lease,
            commands::credentials,
            commands::fill_credential,
            commands::save_credential,
            commands::delete_credential,
            commands::totp_code,
            commands::save_proxy,
            commands::check_proxy,
            commands::front_proxy_settings,
            commands::profile_health,
            commands::system_front_proxy,
            commands::save_front_proxy_settings,
            commands::test_front_proxy,
            commands::local_api_settings,
            commands::save_local_api_settings,
            commands::test_local_api_connection,
            commands::local_api_tokens,
            commands::create_local_api_token,
            commands::revoke_local_api_token,
            commands::rotate_legacy_api_token,
            commands::revoke_legacy_api_token,
            commands::diagnose_proxy,
            commands::rotate_proxy,
            commands::renew_proxy_session,
            commands::delete_proxy,
            commands::save_profile,
            commands::patch_profile_metadata,
            commands::profile_groups,
            commands::create_profiles,
            commands::templates,
            commands::save_template,
            commands::delete_template,
            commands::clone_profile,
            commands::import_proxies,
            commands::preview_proxy_import,
            commands::proxy_draft,
            commands::proxy_source,
            commands::check_proxy_import,
            commands::parse_proxy_line,
            commands::sniff_proxy_kind,
            commands::cookie_operation,
            commands::manage_cookies,
            commands::pending_cookies,
            commands::parse_cookie_input,
            commands::finish_cookie_export,
            commands::site_activity,
            commands::extensions,
            commands::preview_extension,
            commands::install_extension,
            commands::remove_extension,
            commands::copy_extension_with_state,
            commands::all_extensions,
            commands::install_extension_many,
            commands::extension_catalogue,
            commands::install_extension_from_store,
            commands::install_extension_from_store_team,
            commands::all_extensions_with,
            commands::profile_usage,
            commands::trim_profile,
            commands::profile_identity,
            commands::capture_persona,
            commands::mirror_start,
            commands::mirror_stop,
            commands::mirror_status,
            commands::mirror_action,
            commands::vault_status,
            commands::bookmarks_list,
            commands::bookmarks_save,
            commands::bookmarks_delete,
            commands::farm_list,
            commands::workflows,
            commands::workflow_file,
            commands::workflow_runtime,
            commands::farm_reload,
            commands::farm_create,
            commands::farm_delete,
            commands::farm_pause,
            commands::farm_due,
            commands::farm_dispatch,
            commands::farm_action,
            commands::farm_stage_applied,
            commands::save_persona_file,
            commands::use_persona_here,
            commands::share_persona_with_team,
            commands::delete_org_persona,
            commands::kept_personas,
            commands::blocklists,
            commands::read_blocklist,
            commands::save_blocklist,
            commands::delete_blocklist,
            commands::import_cookies,
            commands::vendor_list,
            commands::vendor_profile,
            commands::import_browsers,
            commands::import_browser_profile,
            commands::delete_profile,
            commands::export_project,
            commands::import_project,
            commands::trash,
            commands::restore_profile,
            commands::purge_profile,
            commands::rename_project,
            commands::delete_project,
            commands::create_project,
        ])
        .build(context)
        .expect("error while running Fury")
        .run(|_app, event| {
            // The agent this shell started outlives it on purpose: open
            // profiles keep their locks and relays. With nothing open it had
            // no reason to, and on macOS a live child kept Fury in the Dock
            // as "running in background" after the person had quit
            // (lsappinfo: exited-with-subordinates; reported 10.10.2026).
            // So on the way out the agent is told to go once it is idle:
            // now if nothing is open, after the last profile otherwise.
            // An agent older than 0.3.3 does not know the parameter and
            // refuses while profiles are open, which is the old behaviour.
            //
            // On a thread of its own with a runtime of its own, and waited for
            // with a deadline the main thread keeps itself. block_on on the
            // shared runtime needs a worker to drive its socket and its timer,
            // and a worker stuck in a task means none may: the 0.4.17 update
            // hung here for good (see update.rs, request_restart). Whatever
            // happens to the call, the exit goes on after 1.5 s.
            if let tauri::RunEvent::Exit = event {
                file_picker::close();
                let (done, wait) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        rt.block_on(async {
                            let _ = tokio::time::timeout(
                                Duration::from_millis(1500),
                                agent::call::<serde_json::Value>(
                                    "agent.shutdown",
                                    serde_json::json!({ "when_idle": true }),
                                ),
                            )
                            .await;
                        });
                    }
                    let _ = done.send(());
                });
                let _ = wait.recv_timeout(Duration::from_millis(1600));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_installation_roots_get_distinct_native_instance_ids() {
        let root = std::env::temp_dir().join("fury-instance-id-test");
        let first = isolated_identifier(&root.join("first"));
        let second = isolated_identifier(&root.join("second"));
        assert_ne!(first, second);
        assert!(first.starts_with("dev.fury.desktop."));
        assert!(first.split('.').all(|part| part.as_bytes()[0].is_ascii_alphabetic()));
        assert_eq!(first, isolated_identifier(&root.join("first")));
    }
}
