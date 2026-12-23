// SPDX-License-Identifier: AGPL-3.0-or-later
//! Page commands share the original per-profile lifecycle lease.
use super::{core_error, str_param, Agent, Coded};
use crate::browse::tabs;
use anyhow::{ensure, Result};
use serde_json::{json, Value};

pub(super) fn error(error: anyhow::Error) -> anyhow::Error {
    let (code, message) = match error.to_string().as_str() {
        "cred.fillArguments" => ("cred.fillArguments", "Use the exact local environment, run, tab and documented password authorization arguments."),
        "cred.fillConsent" => ("cred.fillConsent", "Review and explicitly confirm this password field in Fury before filling it once."),
        "cred.fillSite" => ("cred.fillSite", "Save an exact http(s) website for this login, without an embedded username or password."),
        "cred.fillPassword" => ("cred.fillPassword", "This saved login has no readable, bounded password to fill."),
        "cred.fillTarget" => ("cred.fillTarget", "Focus the intended visible top-level password field on the exact saved website, then read and confirm it again."),
        "cred.fillChanged" => ("cred.fillChanged", "The saved login changed or was removed. Read it and create a new confirmation."),
        "cred.fillLimit" => ("cred.fillLimit", "This run has reached its 20 password confirmation receipts. Existing pages remain open."),
        "cred.fillMissing" => ("cred.fillMissing", "This password confirmation does not belong to the exact run and tab."),
        "cred.fillSpent" => ("cred.fillSpent", "This password confirmation expired, was revoked or was already consumed. Inspect the page before creating a new one."),
        "cred.fillConflict" => ("cred.fillConflict", "This request identifier already belongs to another password confirmation."),
        "page.networkArguments" => ("page.networkArguments", "Read the current tab list and supply its exact local profile, run and tab. The observation window is 500–5000 milliseconds; no address, headers, body or filesystem path is accepted."),
        "page.consoleArguments" => ("page.consoleArguments", "Use the exact environment, run, tab and UUID grant arguments created in Fury's desktop."),
        "page.harArguments" => ("page.harArguments", "Use the exact environment, run, tab and UUID HAR authorization created in Fury's desktop."),
        "page.harConsent" => ("page.harConsent", "Create and confirm a new HAR authorization in Fury's desktop for every capture."),
        "page.harFields" => ("page.harFields", "Select at least one request or response header/body field in Fury's desktop."),
        "page.harMissing" => ("page.harMissing", "That HAR authorization does not belong to this exact environment run and tab."),
        "page.harSpent" => ("page.harSpent", "That HAR authorization expired, was revoked, was consumed or has an uncertain result. Preserve the original request id after an uncertain reply."),
        "page.harReceiptLimit" => ("page.harReceiptLimit", "This run has reached its HAR authorization limit. Existing pages remain open; restart the environment to clear run-local authorizations."),
        "page.harCleanupUnknown" => ("page.harCleanupUnknown", "The browser did not confirm HAR collector cleanup. Treat the result as unknown and inspect the exact tab before another capture."),
        "page.harInterrupted" => ("page.harInterrupted", "The browser interrupted this HAR capture. Inspect the exact tab before creating another authorization."),
        "page.harUnsupported" => ("page.harUnsupported", "This browser build does not support the selected HAR capture capability. No alternate capture path was enabled."),
        "page.consoleConsent" => ("page.consoleConsent", "Create a console authorization in the Fury desktop first. An MCP request is not consent."),
        "page.consoleMissing" => ("page.consoleMissing", "That console authorization does not belong to this exact tab and environment run."),
        "page.consoleExpired" => ("page.consoleExpired", "That console authorization expired. Create a new explicit desktop authorization after reviewing the exact tab."),
        "page.consoleSpent" => ("page.consoleSpent", "That console authorization was revoked, consumed or already has an uncertain result. Preserve the original request id after an uncertain reply."),
        "page.consoleReceiptLimit" => ("page.consoleReceiptLimit", "This run has reached its console authorization receipt limit. Existing browser pages remain open; restart the environment to clear run-local authorizations."),
        "page.consoleCleanupUnknown" => ("page.consoleCleanupUnknown", "The browser did not confirm console listener cleanup. Treat this diagnostic as unverified and inspect the exact tab before another grant."),
        "page.consoleInterrupted" => ("page.consoleInterrupted", "The browser interrupted this console observation. Read the exact tab before trying again."),
        "page.networkInterrupted" => ("page.networkInterrupted", "The browser or tab interrupted this short observation. Read its current state; no navigation or proxy change was requested."),
        "page.networkCleanupUnknown" => ("page.networkCleanupUnknown", "The browser did not confirm diagnostic subscription cleanup. This observation is unverified; retain the current page and check the environment before another diagnostic."),
        "page.inputNotFocused" => ("page.inputNotFocused", "The exact editable field did not receive focus or changed during the click. No text was sent; read the current page and choose the intended field again."),
        "page.uploadArguments" => ("page.uploadArguments", "Use the exact environment, run, tab and documented file authorization arguments; an assistant supplies a grant identifier, never a file path."),
        "page.uploadConsent" => ("page.uploadConsent", "Confirm the exact website field and choose one file in Fury. Each run retains up to 20 authorization receipts; restart it explicitly after reaching that limit."),
        "page.uploadFile" => ("page.uploadFile", "Choose one readable regular file, up to 20 MiB. No file path or content was sent to the assistant."),
        "page.uploadTarget" => ("page.uploadTarget", "The authorized website file field changed or disappeared. Read the page and create a new explicit authorization; no replacement field was selected."),
        "page.uploadMissing" => ("page.uploadMissing", "That file authorization does not belong to this exact tab and environment run."),
        "page.uploadSpent" => ("page.uploadSpent", "This authorization has expired, was revoked or was already consumed. After an uncertain result, preserve the original request identifier to read its receipt without selecting a file again."),
        "page.uploadChanged" => ("page.uploadChanged", "The selected local file changed after authorization. Choose it again and review the current version before granting access."),
        "page.uploadConflict" => ("page.uploadConflict", "This request identifier already belongs to a different file authorization. No file was selected for this request."),
        "page.formArguments" => ("page.formArguments", "Use one documented field action with the exact run, tab and latest page snapshot identifiers."),
        "page.formStale" => ("page.formStale", "This page or its interactive fields changed. Read the exact tab again before setting a field; no field was changed by this request."),
        "page.formSensitive" => ("page.formSensitive", "Complete passwords, verification codes and payment fields in the browser's normal sign-in or payment flow."),
        "page.formUnavailable" => ("page.formUnavailable", "This field is disabled, read-only or inert. Keep its current state and resolve that in the page first."),
        "page.formUnsupported" => ("page.formUnsupported", "Use an action listed for this ordinary top-level field. Files, custom widgets and frame contents have separate permission and capability requirements."),
        "page.formOptions" => ("page.formOptions", "Select unique, enabled option values from the current page read; a single-choice field needs exactly one value."),
        "page.formRadio" => ("page.formRadio", "Choose the required radio button with checked=true instead of clearing a radio group."),
        "page.formResultUnknown" => ("page.formResultUnknown", "The browser did not confirm the field result. Read the exact tab and inspect the current state before any further action; do not blindly repeat this write."),
        "page.invalidRequest" => ("page.invalidRequest", "Use the documented tab arguments and a UUID request identifier."),
        "page.invalidTarget" => ("page.invalidTarget", "Use the exact top-level tab identifier returned by the current tab list."),
        "page.runChanged" => ("page.runChanged", "This environment run changed. Read its tabs again before retrying; this request made no tab change."),
        "page.runRequired" => ("page.runRequired", "Read the tab list and include its run_id as expected_run_id."),
        "page.tabMissing" => ("page.tabMissing", "That tab is no longer available in this environment. Read the list and explicitly select a current tab."),
        "page.confirmClose" => ("page.confirmClose", "Confirm the exact tab with the person before submitting confirmed=true."),
        "page.keepLastTab" => ("page.keepLastTab", "Keep the last website tab open. Use the separate environment stop action to close the browser."),
        "page.receiptLimit" => ("page.receiptLimit", "This run has reached its 200 tab-creation receipts. Existing tabs remain usable; no new tab was created."),
        "page.requestConflict" => ("page.requestConflict", "This request identifier already belongs to different tab-creation arguments. No new tab was created."),
        "page.tabLimit" => ("page.tabLimit", "This browser exceeds the 200-tab management limit. Close excess tabs in its own window before retrying."),
        "page.siteAddressRequired" => ("page.siteAddressRequired", "Open an http(s) website or about:blank, rather than browser settings, local files or executable addresses."),
        "page.addressCredentials" => ("page.addressCredentials", "Use a website address without embedded credentials. Keep authentication in the normal browser sign-in flow."),
        "page.invalidAddress" => ("page.invalidAddress", "Enter a complete website address with a valid host."),
        "page.localOnly" => ("page.localOnly", "Tab management currently applies to environments stored on this computer."),
        "page.noTabs" => ("page.noTabs", "There is no available website tab. Open a website tab in this environment first."),
        _ => return error,
    };
    Coded {
        code,
        message: message.into(),
    }
    .into()
}

impl Agent {
    pub(super) async fn page_request(&self, method: &str, mut params: Value) -> Result<Value> {
        let id = str_param(&params, "id")?;
        let credential_request = if method == "credentials.fill" {
            Some(crate::browse::credential::Request::parse(&params)?)
        } else { None };
        let team_credential_request = credential_request
            .as_ref()
            .is_some_and(crate::browse::credential::Request::is_team_request);
        if method == "page.form" {
            crate::browse::form::Request::parse(&params)?;
        }
        if method == "page.network" {
            crate::browse::network::Request::parse(&params)?;
        }
        let har_request = if method == "page.har" {
            Some(crate::browse::har::Request::parse(&params)?)
        } else { None };
        let console_request = if method == "page.console" {
            Some(crate::browse::console::Request::parse(&params)?)
        } else { None };
        let tab_request = if method == "page.tabs" {
            Some(
                serde_json::from_value::<tabs::Request>(params.clone())
                    .map_err(|_| anyhow::anyhow!("page.invalidRequest"))?,
            )
        } else {
            None
        };
        if let Some(tab) = params.get("tab_id") {
            let tab = tab
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("page.invalidTarget"))?;
            tabs::validate_id(tab)?;
            ensure!(
                params["expected_run_id"].as_str().is_some(),
                "page.runRequired"
            );
        }
        if let Some(run) = params.get("expected_run_id").filter(|run| !run.is_null()) {
            ensure!(
                run.as_str().is_some_and(|s| !s.trim().is_empty()),
                "page.runRequired"
            );
        }
        let _operation = self.profile_operation(&id).await?;
        let (run, ws, background, gecko, mut selection, team_access) = {
            let mut running = self.running.lock().await;
            let alive = running
                .get_mut(&id)
                .is_some_and(|entry| matches!(entry.child.try_wait(), Ok(None)));
            let entry = running
                .get_mut(&id)
                .filter(|_| alive)
                .ok_or_else(|| Coded {
                    code: "err.pageNotOpen",
                    message: "Start this environment explicitly before using its page tools".into(),
                })?;
            if let Some(request) = &tab_request {
                ensure!(entry.server.is_none(), "page.localOnly");
                request.validate(&entry.run_id)?;
            }
            if matches!(method, "page.form" | "page.upload" | "page.network" | "page.console" | "page.har") {
                ensure!(entry.server.is_none(), "page.localOnly");
            }
            if let Some(request) = &credential_request {
                if !matches!(&request.command, crate::browse::credential::Command::Tabs {}) {
                    if request.is_team_request() {
                        ensure!(entry.server.is_some(), "cred.fillMissing");
                    } else {
                        ensure!(entry.server.is_none(), "cred.fillLocal");
                    }
                }
            }
            ensure!(
                params["expected_run_id"]
                    .as_str()
                    .is_none_or(|run| run == entry.run_id),
                "page.runChanged"
            );
            let ws = entry.ws_endpoint.clone().ok_or_else(||Coded {code:"err.pageNoCdp",message:"This environment has no automation port; retain it and explicitly reopen in automation mode before page control".into()})?;
            (
                entry.run_id.clone(),
                ws,
                entry.background,
                entry.gecko,
                entry.tabs.clone(),
                if team_credential_request {
                    Some((
                        entry.server.as_ref().map(|(server, _)| server.clone())
                            .ok_or_else(|| anyhow::anyhow!("cred.fillMissing"))?,
                        entry.lock_token.clone()
                            .ok_or_else(|| anyhow::anyhow!("cred.fillMissing"))?,
                    ))
                } else {
                    None
                },
            )
        };
        if let Some((server, lock_token)) = team_access.as_ref() {
            // A webview-originated fill must still hold the live team launch
            // lease and View+Launch permission at the Agent boundary.
            super::launch_restrictions(Some(server), &id, Some(lock_token)).await?;
        }
        let out = if let Some(request) = tab_request {
            let result = selection.execute(&ws, &request.command).await;
            if let Some(entry) = self
                .running
                .lock()
                .await
                .get_mut(&id)
                .filter(|entry| entry.run_id == run)
            {
                entry.tabs = selection;
            }
            result
        } else {
            if params.get("tab_id").is_none() {
                if let Some(tab) = &selection.selected {
                    params["tab_id"] = json!(tab);
                }
            }
            let result = if let Some(request) = credential_request.as_ref() {
                selection.fill_credential(&ws, request, &self.store).await
            } else if let Some(request) = har_request.as_ref() {
                selection.har(&ws, request).await
            } else if let Some(request) = console_request.as_ref() {
                selection.console(&ws, request).await
            } else {
                crate::browse::dispatch(method, &ws, &params, background, &mut selection).await
            };
            if let Ok(value) = &result {
                if let Some(tab) = value["tab_id"].as_str() {
                    if selection.selected.is_none() && !matches!(method, "page.upload" | "page.network" | "credentials.fill") {
                        selection.selected = Some(tab.into());
                    }
                }
            }
            if let Some(entry) = self
                .running
                .lock()
                .await
                .get_mut(&id)
                .filter(|entry| entry.run_id == run)
            {
                entry.tabs = selection;
            }
            result
        };
        let mut out = out.map_err(core_error)?;
        if let Some(object) = out.as_object_mut() {
            object.insert("run_id".into(), json!(run));
            if console_request.is_some() || har_request.is_some() || credential_request.is_some() {
                object.insert("tab_id".into(), params["tab_id"].clone());
            }
            object.insert(
                "engine".into(),
                json!(if gecko { "firefox" } else { "chromium" }),
            );
        }
        Ok(out)
    }
}
