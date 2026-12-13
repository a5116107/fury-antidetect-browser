// SPDX-License-Identifier: AGPL-3.0-or-later
//! One encrypted, revisioned selection per local profile. No scheduler and no
//! second Cookie writer: normal launch consumes it through managed import.
use super::{actor_key, Agent, Coded, Progress};
use crate::{cookies::manage, store::Profile};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

fn error(code: &'static str) -> anyhow::Error {
    Coded {
        code,
        message: code.into(),
    }
    .into()
}
fn key(id: &str) -> String {
    format!("cookie_pending:{id}")
}
fn binding(profile: &Profile, vault: &crate::vault::Vault) -> anyhow::Result<String> {
    vault.authenticate(
        format!("fury-pending-cookie-profile:{}", profile.id).as_bytes(),
        &serde_json::to_vec(&json!([
            profile.fp_seed,
            profile.persona_id,
            profile.overrides,
            profile.timezone,
            profile.languages
        ]))?,
    )
}
fn scope(id: &str, binding: &str) -> String {
    format!("pending:{id}:{binding}")
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Preview {
        input: fury_shared::cookie_input::Input,
        token: Option<manage::ImportToken>,
        #[serde(default)]
        offset: usize,
    },
    Stage {
        input: fury_shared::cookie_input::Input,
        token: manage::ImportToken,
        selected: Vec<usize>,
        ack: bool,
    },
    Inspect {
        #[serde(default)]
        offset: usize,
    },
    Cancel {
        version: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::ipc) struct Pending {
    schema: u8,
    version: String,
    created_at: i64,
    binding: String,
    state: String,
    rows: Vec<Value>,
    cookies: Vec<Value>,
    outcome: Option<Value>,
}
impl Pending {
    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.schema == 1
                && uuid::Uuid::parse_str(&self.version).is_ok()
                && self.binding.len() == 64
                && !self.rows.is_empty()
                && self.rows.len() <= fury_shared::cookie_input::MAX_ROWS
                && matches!(
                    self.state.as_str(),
                    "queued" | "applying" | "applied" | "needs_review" | "cancelled"
                )
                && if matches!(self.state.as_str(), "queued" | "applying") {
                    self.cookies.len() == self.rows.len()
                } else {
                    self.cookies.is_empty()
                },
            "cp.unreadable"
        );
        Ok(())
    }
    fn interrupted(&mut self) -> bool {
        if self.state != "applying" {
            return false;
        }
        self.complete(Err(error("ck.outcomeUnknown")));
        true
    }
    fn complete(&mut self, result: anyhow::Result<Value>) {
        let mut outcome = result.unwrap_or_else(|failure| {
            let code = failure.downcast_ref::<Coded>().map(|e| e.code);
            let reason = match code {
                Some("ci.capacity") => "ci.capacity",
                Some("ci.changed"|"ci.expired") => "ci.changed",
                Some("ck.cancelled") => "ck.cancelled",
                _ => "ck.outcomeUnknown",
            };
            let unsent = matches!(code,Some("ci.capacity"|"ci.changed"|"ci.expired"|"ck.cancelled"));
            json!({"state":"needs_review","reason":reason,"applied":0,"failed":if unsent{0}else{self.rows.len()},"not_run":if unsent{self.rows.len()}else{0},
                "results":(1..=self.rows.len()).map(|index|json!({"index":index,"state":if unsent{"not_run"}else{"needs_review"}})).collect::<Vec<_>>()})
        });
        if let Some(results) = outcome["results"].as_array_mut() {
            for row in results {
                if let Some(source) = row["index"]
                    .as_u64()
                    .and_then(|index| index.checked_sub(1))
                    .and_then(|index| self.rows.get(index as usize))
                {
                    row["index"] = source["index"].clone();
                }
            }
        }
        self.state = if outcome["state"] == "applied" {
            "applied"
        } else {
            "needs_review"
        }
        .into();
        self.outcome = Some(outcome);
        self.cookies.clear();
    }
    fn public(&self, valid: bool, offset: usize) -> anyhow::Result<Value> {
        anyhow::ensure!(offset <= self.rows.len(), "ci.invalid");
        let end = (offset + 100).min(self.rows.len());
        let mut outcome = self.outcome.clone();
        if let Some(value) = outcome.as_mut() {
            if let Some(results) = value["results"].as_array_mut() {
                *results = results.iter().skip(offset).take(100).cloned().collect();
            }
        }
        Ok(
            json!({"version":self.version,"created_at":self.created_at,"state":self.state,
            "valid":valid,"total":self.rows.len(),"rows":&self.rows[offset..end],"outcome":outcome,
            "offset":offset,"next_offset":if end<self.rows.len(){Some(end)}else{None}}),
        )
    }
}

impl Agent {
    async fn load_pending_cookie(&self, id: &str) -> anyhow::Result<Option<Pending>> {
        let value = self.store.local_value(&key(id)).await?;
        let Some(value) = value else {
            return Ok(None);
        };
        let mut pending: Pending =
            serde_json::from_value(value).map_err(|_| error("cp.unreadable"))?;
        pending.validate().map_err(|_| error("cp.unreadable"))?;
        // The same profile_operation gate excludes a live launch. An applying
        // record observed here is therefore interrupted, never a retry ticket.
        if pending.interrupted() {
            self.save_pending_cookie(id, &pending).await?;
        }
        Ok(Some(pending))
    }
    async fn save_pending_cookie(&self, id: &str, pending: &Pending) -> anyhow::Result<()> {
        self.store
            .save_local_value(&key(id), Some(&serde_json::to_value(pending)?))
            .await
    }
    pub(in crate::ipc) async fn pending_cookie_command(
        &self,
        params: Value,
    ) -> anyhow::Result<Value> {
        // This command is only on the OS-protected desktop IPC. A team actor
        // never falls back to a same-ID local record, and no HTTP scope widens.
        if params.get("server").is_some_and(|server| !server.is_null()) {
            return Err(error("cp.localOnly"));
        }
        let id = super::super::str_param(&params, "id")?;
        uuid::Uuid::parse_str(&id).map_err(|_| error("ck.invalid"))?;
        let command: Request =
            serde_json::from_value(params["operation"].clone()).map_err(|_| error("ck.invalid"))?;
        let _operation = self.profile_operation(&id).await?;
        let profile = self
            .store
            .profile(&id)
            .await?
            .ok_or_else(|| error("ck.changed"))?;
        let current = binding(&profile, self.store.vault())?;
        let mut previous = self.load_pending_cookie(&id).await?;
        match command {
            Request::Inspect { offset } => {
                return Ok(json!({"pending":previous.as_ref()
                .map(|pending|pending.public(pending.binding == current, offset)).transpose()?}))
            }
            Request::Preview {
                input,
                token,
                offset,
            } => {
                self.require_data_closed(&id).await?;
                let vault = self.store.vault_handle().clone();
                let context = scope(&id, &current);
                let chromium = !crate::gecko::is_pin(profile.overrides.core_version.as_deref());
                return tokio::task::spawn_blocking(move || {
                    manage::deferred_preview(&input, &context, &vault, chromium, token, offset, 100)
                })
                .await?;
            }
            _ => {}
        }
        let request = super::super::str_param(&params, "request_id")?;
        let request = uuid::Uuid::parse_str(&request)
            .map_err(|_| error("ck.invalid"))?
            .to_string();
        self.reserve_cookie_request(&id, &request, actor_key(None))
            .await?;
        let result = async {
            match command {
                Request::Stage {
                    input,
                    token,
                    selected,
                    ack,
                } => {
                    self.require_data_closed(&id).await?;
                    if !ack {
                        return Err(error("cp.confirmRequired"));
                    }
                    if previous
                        .as_ref()
                        .is_some_and(|p| !matches!(p.state.as_str(), "applied" | "cancelled"))
                    {
                        return Err(error("cp.exists"));
                    }
                    if crate::gecko::is_pin(profile.overrides.core_version.as_deref()) {
                        return Err(error("ck.partitionUnknown"));
                    }
                    let vault = self.store.vault_handle().clone();
                    let context = scope(&id, &current);
                    let (cookies, rows) = tokio::task::spawn_blocking(move || {
                        manage::deferred_prepare(&input, &token, &selected, &context, &vault)
                    })
                    .await??;
                    let pending = Pending {
                        schema: 1,
                        version: uuid::Uuid::now_v7().to_string(),
                        created_at: time::OffsetDateTime::now_utc().unix_timestamp(),
                        binding: current,
                        state: "queued".into(),
                        rows,
                        cookies,
                        outcome: None,
                    };
                    self.save_pending_cookie(&id, &pending).await?;
                    Ok(json!({"pending":pending.public(true, 0)?}))
                }
                Request::Cancel { version } => {
                    let pending = previous.as_mut().ok_or_else(|| error("cp.changed"))?;
                    if pending.version != version {
                        return Err(error("cp.changed"));
                    }
                    pending.state = "cancelled".into();
                    pending.cookies.clear();
                    self.save_pending_cookie(&id, pending).await?;
                    Ok(json!({"pending":pending.public(pending.binding == current, 0)?}))
                }
                _ => unreachable!(),
            }
        }
        .await;
        self.finish_cookie_request(
            &id,
            &request,
            if result.is_ok() {
                "complete"
            } else {
                "needs_review"
            },
        )
        .await
        .map_err(|_| error("ck.outcomeUnknown"))?;
        result
    }

    pub(in crate::ipc) async fn pending_cookie_for_launch(
        &self,
        profile: &Profile,
    ) -> anyhow::Result<Option<Pending>> {
        let pending = self.load_pending_cookie(&profile.id).await?;
        match pending {
            Some(pending) if pending.state == "queued" => {
                if pending.binding != binding(profile, self.store.vault())? {
                    return Err(error("cp.invalidated"));
                }
                if crate::gecko::is_pin(profile.overrides.core_version.as_deref()) {
                    return Err(error("ck.partitionUnknown"));
                }
                Ok(Some(pending))
            }
            Some(pending) if pending.state == "needs_review" => Err(error("cp.needsReview")),
            _ => Ok(None),
        }
    }

    pub(in crate::ipc) async fn apply_pending_cookie(
        &self,
        id: &str,
        mut pending: Pending,
        operation: &super::super::ProfileOperation,
    ) -> anyhow::Result<()> {
        let ws = self
            .running
            .lock()
            .await
            .get(id)
            .and_then(|entry| entry.ws_endpoint.clone())
            .ok_or_else(|| error("ck.debugRequired"))?;
        // Durable claim precedes the first protocol write. The payload is never
        // automatically resubmitted after this point, including a process crash.
        pending.state = "applying".into();
        self.save_pending_cookie(id, &pending).await?;
        *operation
            .control
            .cookie
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Progress {
            request_id: pending.version.clone(),
            stage: "preparing".into(),
            cancel_requested: false,
            can_cancel: true,
            batched: true,
            actor: actor_key(None),
        });
        let input = fury_shared::cookie_input::Input {
            text: serde_json::to_string(&pending.cookies)?,
            target: String::new(),
        };
        let context = format!("pending-start:{id}:{}", pending.version);
        let work = async {
            let preview = manage::run(
                &ws,
                id,
                &context,
                self.store.vault(),
                manage::Request::ImportPreview {
                    input: input.clone(),
                    token: None,
                    offset: 0,
                    limit: 100,
                },
                |_| async { operation.cookie_cancelled() },
            )
            .await?;
            let ready: Vec<usize> = serde_json::from_value(preview["ready"].clone())?;
            if ready.len() != pending.rows.len() {
                return Err(error("ci.changed"));
            }
            let token = serde_json::from_value(preview["token"].clone())?;
            manage::run(
                &ws,
                id,
                &context,
                self.store.vault(),
                manage::Request::ImportApply {
                    input,
                    token,
                    selected: ready,
                },
                |dispatch| async move {
                    self.cookie_authority(
                        id,
                        fury_shared::api::ProfileDataAction::CookiesImport,
                        None,
                        None,
                    )
                    .await?;
                    if dispatch {
                        operation.begin_cookie_exchange()?;
                    } else {
                        operation.cookie_stage("exchanging", true);
                        operation.cookie_cancelled()?;
                    }
                    Ok(())
                },
            )
            .await
        };
        let result = tokio::time::timeout(std::time::Duration::from_secs(300), work)
            .await
            .unwrap_or_else(|_| Err(error("ck.outcomeUnknown")));
        pending.complete(result);
        let success = pending.state == "applied";
        self.save_pending_cookie(id, &pending)
            .await
            .map_err(|_| error("ck.outcomeUnknown"))?;
        if success {
            Ok(())
        } else {
            Err(error("cp.needsReview"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Pending {
        Pending {
            schema: 1,
            version: uuid::Uuid::now_v7().to_string(),
            created_at: 1,
            binding: "a".repeat(64),
            state: "queued".into(),
            rows: vec![
                json!({"index":4,"cookie":{"name":"first","domain":"example.test","path":"/"}}),
                json!({"index":9,"cookie":{"name":"second","domain":"other.test","path":"/"}}),
            ],
            cookies: vec![
                json!({"value":"PRIVATE_FIRST"}),
                json!({"value":"PRIVATE_SECOND"}),
            ],
            outcome: None,
        }
    }

    #[test]
    fn offline_preview_reuses_masking_selection_and_signed_context() {
        let vault = crate::vault::Vault::for_tests([8; 32]);
        let input = fury_shared::cookie_input::Input {
            text: json!([
                {"name":"same","value":"PRIVATE_OLD","domain":"example.test","path":"/"},
                {"name":"same","value":"PRIVATE_NEW","domain":"example.test","path":"/"},
                {"name":"other","value":"PRIVATE_OTHER","domain":"other.test","path":"/"},
                {"name":"bad","value":"PRIVATE_INVALID","domain":{"value":"PRIVATE_NESTED"}}
            ])
            .to_string(),
            target: String::new(),
        };
        let plan =
            manage::deferred_preview(&input, "profile-generation-a", &vault, true, None, 0, 100)
                .unwrap();
        assert_eq!(plan["ready"], json!([2, 3]));
        assert_eq!(plan["capacity_checked"], false);
        assert!(!plan.to_string().contains("PRIVATE"));
        assert_eq!(plan["rows"][1]["effect"], "upsert");
        let token: manage::ImportToken = serde_json::from_value(plan["token"].clone()).unwrap();
        let (cookies, rows) =
            manage::deferred_prepare(&input, &token, &[2], "profile-generation-a", &vault).unwrap();
        assert_eq!(cookies.len(), 1);
        assert_eq!(cookies[0]["value"], "PRIVATE_NEW");
        assert_eq!(rows[0]["index"], 2);
        assert!(!serde_json::to_string(&rows).unwrap().contains("PRIVATE"));
        assert!(
            manage::deferred_prepare(&input, &token, &[1], "profile-generation-a", &vault).is_err()
        );
        assert!(
            manage::deferred_prepare(&input, &token, &[2, 2], "profile-generation-a", &vault)
                .is_err()
        );
        assert!(manage::deferred_prepare(&input, &token, &[2], "other-profile", &vault).is_err());
        let changed = fury_shared::cookie_input::Input {
            text: input.text.replace("PRIVATE_NEW", "CHANGED"),
            target: String::new(),
        };
        assert!(
            manage::deferred_prepare(&changed, &token, &[2], "profile-generation-a", &vault)
                .is_err()
        );
        let gecko = manage::deferred_preview(&input, "gecko", &vault, false, None, 0, 100).unwrap();
        assert_eq!(gecko["ready"], json!([]));
        assert!(!gecko.to_string().contains("PRIVATE"));
        let mut expired = plan["token"].clone();
        expired["expires_at"] = json!(0);
        let token = serde_json::from_value(expired).unwrap();
        assert!(
            manage::deferred_prepare(&input, &token, &[2], "profile-generation-a", &vault).is_err()
        );
    }

    #[test]
    fn interrupted_claim_is_sanitized_and_never_becomes_queued_again() {
        let mut pending = fixture();
        pending.validate().unwrap();
        pending.state = "applying".into();
        assert!(pending.interrupted());
        assert_eq!(pending.state, "needs_review");
        assert!(pending.cookies.is_empty());
        assert!(!pending.interrupted());
        pending.validate().unwrap();
        let result = pending.public(true, 0).unwrap();
        assert!(!result.to_string().contains("PRIVATE"));
        assert_eq!(result["outcome"]["failed"], 2);
        assert_eq!(result["outcome"]["results"][0]["index"], 4);
        assert_eq!(result["outcome"]["results"][1]["index"], 9);
    }

    #[test]
    fn normalized_payload_must_fit_the_same_startup_parser_limit() {
        let vault = crate::vault::Vault::for_tests([9; 32]);
        let count = 2600;
        let make = |width| {
            (0..count)
                .map(|index| {
                    json!({"name":"n","value":"v".repeat(width),
            "domain":format!("pending-{index}.invalid")})
                })
                .collect::<Vec<_>>()
        };
        let base = serde_json::to_vec(&make(3900)).unwrap().len();
        let width = 3900 + (fury_shared::cookie_input::MAX_BYTES - base - count) / count;
        let input = fury_shared::cookie_input::Input {
            text: serde_json::to_string(&make(width)).unwrap(),
            target: String::new(),
        };
        assert!(input.text.len() < fury_shared::cookie_input::MAX_BYTES);
        let plan = manage::deferred_preview(&input, "bounded-payload", &vault, true, None, 0, 100)
            .unwrap();
        let token = serde_json::from_value(plan["token"].clone()).unwrap();
        let selected = (1..=count).collect::<Vec<_>>();
        let failure =
            manage::deferred_prepare(&input, &token, &selected, "bounded-payload", &vault)
                .unwrap_err();
        assert_eq!(failure.downcast_ref::<Coded>().unwrap().code, "ci.tooLarge");
    }

    #[test]
    fn completed_and_partial_results_keep_source_indices_without_cookie_values() {
        let mut pending = fixture();
        pending.complete(Ok(json!({"state":"needs_review","applied":1,"failed":0,"not_run":1,
            "reason":"cancelled","results":[{"index":1,"state":"applied"},{"index":2,"state":"not_run"}]})));
        let result = pending.public(true, 0).unwrap();
        assert_eq!(result["state"], "needs_review");
        assert_eq!(result["outcome"]["applied"], 1);
        assert_eq!(result["outcome"]["results"][1]["index"], 9);
        assert!(pending.cookies.is_empty());
        let mut pending = fixture();
        pending.complete(Err(error("ci.capacity")));
        assert_eq!(pending.outcome.as_ref().unwrap()["not_run"], 2);
        assert_eq!(pending.outcome.as_ref().unwrap()["failed"], 0);
        assert!(!serde_json::to_string(&pending).unwrap().contains("PRIVATE"));
        let mut pending = fixture();
        pending.cookies.clear();
        assert!(pending.validate().is_err());
        let mut pending = fixture();
        pending.schema = 2;
        assert!(pending.validate().is_err());
    }

    #[test]
    fn fingerprint_binding_preserves_organization_but_invalidates_identity_changes() {
        let vault = crate::vault::Vault::for_tests([2; 32]);
        let mut profile: Profile = serde_json::from_value(json!({"id":"fixture","project_id":null,
            "name":"before","notes":"","tags":[],"persona_id":"device","fp_seed":7,
            "timezone":null,"languages":null,"start_urls":[],"last_opened_at":null}))
        .unwrap();
        let initial = binding(&profile, &vault).unwrap();
        profile.name = "after".into();
        profile.project_id = Some("other-project".into());
        profile.notes = "note".into();
        assert_eq!(initial, binding(&profile, &vault).unwrap());
        profile.fp_seed += 1;
        assert_ne!(initial, binding(&profile, &vault).unwrap());
        profile.fp_seed -= 1;
        profile.overrides.core_version = Some(crate::gecko::ID.into());
        assert_ne!(initial, binding(&profile, &vault).unwrap());
        profile.overrides.core_version = None;
        profile.languages = Some(vec!["fr-FR".into()]);
        assert_ne!(initial, binding(&profile, &vault).unwrap());
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn durable_claim_restart_discards_payload_and_never_replays() {
        let _env = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::tmp::TempDir::new("pending-cookie-restart");
        struct Restore(std::option::Option<std::ffi::OsString>);
        impl Drop for Restore {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(value) => std::env::set_var("FURY_HOME", value),
                    None => std::env::remove_var("FURY_HOME"),
                }
            }
        }
        let _restore = Restore(std::env::var_os("FURY_HOME"));
        std::env::set_var("FURY_HOME", &*home);
        let agent = Agent::new().await.unwrap();
        let mut profile: Profile = serde_json::from_value(json!({"id":"","project_id":null,
            "name":"pending restart","notes":"","tags":[],"persona_id":"fixture","fp_seed":123,
            "timezone":null,"languages":null,"start_urls":[],"last_opened_at":null}))
        .unwrap();
        profile.id = agent.store.upsert_profile(&profile).await.unwrap();
        let mut pending = fixture();
        pending.binding = binding(&profile, agent.store.vault()).unwrap();
        agent
            .save_pending_cookie(&profile.id, &pending)
            .await
            .unwrap();
        let lease = agent.profile_operation(&profile.id).await.unwrap();
        let rejected = agent
            .pending_cookie_command(json!({"id":profile.id,"operation":{"action":"inspect"}}))
            .await
            .unwrap_err();
        assert_eq!(
            rejected.downcast_ref::<Coded>().unwrap().code,
            "profile.operationBusy"
        );
        drop(lease);
        let version = pending.version.clone();
        pending.state = "applying".into();
        agent
            .save_pending_cookie(&profile.id, &pending)
            .await
            .unwrap();
        agent.store.close_for_tests().await;
        drop(agent);
        let reopened = Agent::new().await.unwrap();
        let rejected = reopened
            .pending_cookie_for_launch(&profile)
            .await
            .err()
            .unwrap();
        assert_eq!(
            rejected.downcast_ref::<Coded>().unwrap().code,
            "cp.needsReview"
        );
        let stored = reopened
            .store
            .local_value(&key(&profile.id))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored["version"], version);
        assert_eq!(stored["state"], "needs_review");
        assert_eq!(stored["cookies"], json!([]));
        assert!(!stored.to_string().contains("PRIVATE"));
        let public = reopened
            .pending_cookie_command(json!({"id":profile.id,"operation":{"action":"inspect"}}))
            .await
            .unwrap();
        assert_eq!(public["pending"]["outcome"]["failed"], 2);
        reopened
            .pending_cookie_command(
                json!({"id":profile.id,"request_id":uuid::Uuid::now_v7().to_string(),
            "operation":{"action":"cancel","version":version}}),
            )
            .await
            .unwrap();
        assert!(reopened
            .pending_cookie_for_launch(&profile)
            .await
            .unwrap()
            .is_none());
        reopened.store.close_for_tests().await;
        drop(reopened);
        home.close().await;
    }
}
