// SPDX-License-Identifier: AGPL-3.0-or-later
//! One encrypted, revisioned selection per profile. No scheduler and no
//! second Cookie writer: normal launch consumes it through managed import.
use super::{actor_key, Agent, Coded, Progress};
use crate::{cookies::manage, store::Profile};
use base64::{engine::general_purpose::STANDARD, Engine};
use fury_shared::cookie_pending as team;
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

#[derive(Clone, Serialize, Deserialize)]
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

pub(in crate::ipc) enum LaunchPending {
    Local(Pending),
    Team {
        server: crate::sync::Server,
        context: team::Context,
        profile_key: [u8; 32],
        lock_token: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    profile_id: uuid::Uuid,
    org_id: uuid::Uuid,
    pending: Pending,
}

fn data_key(record: &team::Record, profile_key: &[u8; 32]) -> anyhow::Result<[u8; 32]> {
    if record.wrapped_dek.len() != 96 {
        return Err(error("cp.unreadable"));
    }
    let wrapped = STANDARD
        .decode(&record.wrapped_dek)
        .map_err(|_| error("cp.unreadable"))?;
    fury_shared::keys::unwrap(profile_key, &wrapped)
        .map_err(|_| error("cp.unreadable"))?
        .try_into()
        .map_err(|_| error("cp.unreadable"))
}
fn seal(
    pending: &Pending,
    ctx: &team::Context,
    dek: &[u8; 32],
    selection: bool,
) -> anyhow::Result<String> {
    let mut pending = pending.clone();
    if selection {
        // Do not duplicate up to 10 MiB of masked scope in the Cookie payload.
        pending.rows.clear();
        pending.outcome = None;
        pending.state = "queued".into();
    } else {
        pending.cookies.clear();
        pending.state = "cancelled".into();
    }
    let bytes = serde_json::to_vec(&Envelope {
        profile_id: ctx.profile_id,
        org_id: ctx.org_id,
        pending,
    })?;
    anyhow::ensure!(bytes.len() + 40 <= team::MAX_CIPHER_BYTES, "ci.tooLarge");
    Ok(STANDARD.encode(fury_shared::keys::wrap(dek, &bytes)))
}
fn open(
    record: &team::Record,
    ctx: &team::Context,
    dek: &[u8; 32],
    payload: bool,
) -> anyhow::Result<Pending> {
    let text = if payload {
        record
            .payload
            .as_deref()
            .ok_or_else(|| error("cp.needsReview"))?
    } else {
        &record.summary
    };
    let bytes = STANDARD.decode(text).map_err(|_| error("cp.unreadable"))?;
    anyhow::ensure!(bytes.len() <= team::MAX_CIPHER_BYTES, "cp.unreadable");
    let plain = fury_shared::keys::unwrap(dek, &bytes).map_err(|_| error("cp.unreadable"))?;
    let envelope: Envelope = serde_json::from_slice(&plain).map_err(|_| error("cp.unreadable"))?;
    let mut pending = envelope.pending;
    if envelope.profile_id != ctx.profile_id
        || envelope.org_id != ctx.org_id
        || pending.version != record.version.to_string()
        || pending.binding != record.binding
        || pending.schema != 1
    {
        return Err(error("cp.unreadable"));
    }
    if payload {
        if !pending.rows.is_empty()
            || pending.outcome.is_some()
            || pending.cookies.len() != record.count
        {
            return Err(error("cp.unreadable"));
        }
        let mut meta = open(record, ctx, dek, false)?;
        meta.cookies = pending.cookies;
        meta.validate().map_err(|_| error("cp.unreadable"))?;
        return Ok(meta);
    }
    pending.validate().map_err(|_| error("cp.unreadable"))?;
    if pending.rows.len() != record.count || !pending.cookies.is_empty() {
        return Err(error("cp.unreadable"));
    }
    pending.state = record.state.clone();
    pending.created_at = record.created_at;
    if let Some(reason) = &record.reason {
        let unsent = !record.claimed;
        pending.outcome = Some(
            json!({"state":"needs_review","reason":reason,"applied":0,"failed":if unsent{0}else{pending.rows.len()},"not_run":if unsent{pending.rows.len()}else{0},
            "results":pending.rows.iter().map(|row|json!({"index":row["index"],"state":if unsent{"not_run"}else{"needs_review"}})).collect::<Vec<_>>()}),
        );
    }
    Ok(pending)
}
fn remote_public(
    ctx: &team::Context,
    profile_key: &[u8; 32],
    offset: usize,
) -> anyhow::Result<Value> {
    let Some(record) = &ctx.pending else {
        return Ok(json!({"pending":null}));
    };
    let public = match data_key(record, profile_key).and_then(|dek| open(record, ctx, &dek, false))
    {
        Ok(pending) => pending.public(record.binding == ctx.binding, offset)?,
        Err(_) => {
            if offset != 0 {
                return Err(error("cp.unreadable"));
            }
            json!({"version":record.version,"created_at":record.created_at,"state":record.state,"valid":false,
                "total":record.count,"rows":[],"offset":0,"next_offset":null,
                "outcome":{"state":"needs_review","reason":"cp.unreadable","applied":0,"failed":if record.claimed{record.count}else{0},"not_run":if record.claimed{0}else{record.count},"results":[]}})
        }
    };
    Ok(json!({"pending":public}))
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
        // Team envelopes are input from another client, not trusted local
        // projections. Reject hidden value fields and nested raw input before
        // any metadata can be returned to a WebView.
        for row in &self.rows {
            let fields = row.as_object().ok_or_else(|| error("cp.unreadable"))?;
            anyhow::ensure!(
                fields
                    .keys()
                    .all(|key| matches!(key.as_str(), "index" | "line" | "format" | "cookie"))
                    && row["index"]
                        .as_u64()
                        .is_some_and(|v| v > 0 && v <= fury_shared::cookie_input::MAX_ROWS as u64),
                "cp.unreadable"
            );
            for key in ["line", "format"] {
                anyhow::ensure!(
                    row.get(key).is_none_or(|v| if key == "line" {
                        v.is_u64()
                    } else {
                        v.is_string()
                    }),
                    "cp.unreadable"
                );
            }
            let cookie = row["cookie"]
                .as_object()
                .ok_or_else(|| error("cp.unreadable"))?;
            for (field, value) in cookie {
                let valid = match field.as_str() {
                    "name" | "domain" | "path" | "sameSite" => value.is_string(),
                    "secure" | "httpOnly" | "session" | "hostOnly" => value.is_boolean(),
                    "expires" => value.is_number(),
                    "partition" => value.as_object().is_some_and(|v| {
                        v.len() == 3
                            && value["type"] == "gecko"
                            && value["storeId"].is_string()
                            && value["firstPartyDomain"].is_string()
                    }),
                    "partitionKey" => {
                        value.is_null()
                            || value.as_object().is_some_and(|v| {
                                v.keys().all(|k| {
                                    matches!(k.as_str(), "topLevelSite" | "hasCrossSiteAncestor")
                                }) && value["topLevelSite"].is_string()
                                    && value["hasCrossSiteAncestor"].is_boolean()
                            })
                    }
                    _ => false,
                };
                anyhow::ensure!(valid, "cp.unreadable");
            }
        }
        if let Some(value) = self.outcome.as_ref() {
            let object = value.as_object().ok_or_else(|| error("cp.unreadable"))?;
            anyhow::ensure!(
                object.keys().all(|key| matches!(
                    key.as_str(),
                    "state" | "reason" | "applied" | "failed" | "not_run" | "results"
                )) && value["state"].is_string()
                    && (value["reason"].is_null() || value["reason"].is_string())
                    && ["applied", "failed", "not_run"]
                        .iter()
                        .all(|key| value[key].is_u64())
                    && value["results"].as_array().is_some_and(|rows| rows.len()
                        <= self.rows.len()
                        && rows.iter().all(|r| r.as_object().is_some_and(|o| o
                            .keys()
                            .all(|key| matches!(key.as_str(), "index" | "state"))
                            && r["index"].is_u64()
                            && r["state"].is_string()))),
                "cp.unreadable"
            );
        }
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
        let id = super::super::str_param(&params, "id")?;
        uuid::Uuid::parse_str(&id).map_err(|_| error("ck.invalid"))?;
        let command: Request =
            serde_json::from_value(params["operation"].clone()).map_err(|_| error("ck.invalid"))?;
        let server = params
            .get("server")
            .filter(|v| !v.is_null())
            .map(|v| serde_json::from_value::<crate::sync::Server>(v.clone()))
            .transpose()
            .map_err(|_| error("ck.accessChanged"))?;
        let _operation = self.profile_operation(&id).await?;
        // A team actor always resolves the server record. A same-ID local
        // profile, cached permission set or unavailable server grants nothing.
        let context = if let Some(server) = server.as_ref() {
            Some(server.pending_cookies(&id, None).await.map_err(error)?)
        } else {
            None
        };
        let profile_key = if let Some(ctx) = context.as_ref() {
            let key = super::super::key_param(&params, "profile_key")?
                .ok_or_else(|| error("cp.unreadable"))?;
            if params.get("key_generation").and_then(Value::as_i64)
                != Some(i64::from(ctx.key_generation))
            {
                return Err(error("err.orgKeyReplaced"));
            }
            Some(key)
        } else {
            None
        };
        let profile = if context.is_none() {
            Some(
                self.store
                    .profile(&id)
                    .await?
                    .ok_or_else(|| error("ck.changed"))?,
            )
        } else {
            None
        };
        let current = if let Some(ctx) = context.as_ref() {
            ctx.binding.clone()
        } else {
            binding(profile.as_ref().unwrap(), self.store.vault())?
        };
        let chromium = if let Some(ctx) = context.as_ref() {
            ctx.chromium
        } else {
            !crate::gecko::is_pin(profile.as_ref().unwrap().overrides.core_version.as_deref())
        };
        let mut previous = if context.is_none() {
            self.load_pending_cookie(&id).await?
        } else {
            None
        };
        let preview_context = if let Some(ctx) = context.as_ref() {
            format!(
                "pending-team:{}:{}:{}:{}:{:?}",
                ctx.org_id,
                scope(&id, &current),
                ctx.identity_revision,
                ctx.key_generation,
                actor_key(server.as_ref())
            )
        } else {
            scope(&id, &current)
        };
        match command {
            Request::Inspect { offset } => {
                return if let Some(ctx) = context.as_ref() {
                    remote_public(ctx, profile_key.as_ref().unwrap(), offset)
                } else {
                    Ok(json!({"pending":previous.as_ref()
                    .map(|pending|pending.public(pending.binding==current,offset)).transpose()?}))
                };
            }
            Request::Preview {
                input,
                token,
                offset,
            } => {
                self.require_data_closed(&id).await?;
                if context.as_ref().is_some_and(|v| v.open) {
                    return Err(error("cp.closeFirst"));
                }
                let vault = self.store.vault_handle().clone();
                return tokio::task::spawn_blocking(move || {
                    manage::deferred_preview(
                        &input,
                        &preview_context,
                        &vault,
                        chromium,
                        token,
                        offset,
                        100,
                    )
                })
                .await?;
            }
            _ => {}
        }
        let request = uuid::Uuid::parse_str(&super::super::str_param(&params, "request_id")?)
            .map_err(|_| error("ck.invalid"))?
            .to_string();
        self.reserve_cookie_request(&id, &request, actor_key(server.as_ref()))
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
                    if context.as_ref().is_some_and(|v| v.open) {
                        return Err(error("cp.closeFirst"));
                    }
                    if !ack {
                        return Err(error("cp.confirmRequired"));
                    }
                    let state = context
                        .as_ref()
                        .and_then(|ctx| ctx.pending.as_ref().map(|p| p.state.as_str()))
                        .or_else(|| previous.as_ref().map(|p| p.state.as_str()));
                    if state.is_some_and(|state| !matches!(state, "applied" | "cancelled")) {
                        return Err(error("cp.exists"));
                    }
                    let vault = self.store.vault_handle().clone();
                    let (cookies, rows) = tokio::task::spawn_blocking(move || {
                        manage::deferred_prepare(
                            &input,
                            &token,
                            &selected,
                            &preview_context,
                            &vault,
                            chromium,
                        )
                    })
                    .await??;
                    let pending = Pending {
                        schema: 1,
                        version: request.clone(),
                        created_at: time::OffsetDateTime::now_utc().unix_timestamp(),
                        binding: current,
                        state: "queued".into(),
                        rows,
                        cookies,
                        outcome: None,
                    };
                    if let Some(ctx) = context.as_ref() {
                        let dek = fury_shared::keys::new_org_key();
                        let stage = team::Request::Stage {
                            previous_version: ctx.pending.as_ref().map(|r| r.version),
                            expected_revision: ctx.identity_revision,
                            binding: ctx.binding.clone(),
                            key_generation: ctx.key_generation,
                            version: uuid::Uuid::parse_str(&pending.version)?,
                            count: pending.rows.len(),
                            wrapped_dek: STANDARD.encode(fury_shared::keys::wrap(
                                profile_key.as_ref().unwrap(),
                                &dek,
                            )),
                            summary: seal(&pending, ctx, &dek, false)?,
                            payload: seal(&pending, ctx, &dek, true)?,
                        };
                        let response = server
                            .as_ref()
                            .unwrap()
                            .pending_cookies(&id, Some(&stage))
                            .await
                            .map_err(error)?;
                        remote_public(&response, profile_key.as_ref().unwrap(), 0)
                    } else {
                        self.save_pending_cookie(&id, &pending).await?;
                        Ok(json!({"pending":pending.public(true,0)?}))
                    }
                }
                Request::Cancel { version } => {
                    if let Some(ctx) = context.as_ref() {
                        let version =
                            uuid::Uuid::parse_str(&version).map_err(|_| error("cp.changed"))?;
                        if ctx.pending.as_ref().map(|r| r.version) != Some(version) {
                            return Err(error("cp.changed"));
                        }
                        let response = server
                            .as_ref()
                            .unwrap()
                            .pending_cookies(&id, Some(&team::Request::Cancel { version }))
                            .await
                            .map_err(error)?;
                        remote_public(&response, profile_key.as_ref().unwrap(), 0)
                    } else {
                        let pending = previous.as_mut().ok_or_else(|| error("cp.changed"))?;
                        if pending.version != version {
                            return Err(error("cp.changed"));
                        }
                        pending.state = "cancelled".into();
                        pending.cookies.clear();
                        self.save_pending_cookie(&id, pending).await?;
                        Ok(json!({"pending":pending.public(pending.binding==current,0)?}))
                    }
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
        server: Option<&crate::sync::Server>,
        keys: Option<&super::super::TeamKeys>,
        lock_token: Option<&str>,
    ) -> anyhow::Result<Option<LaunchPending>> {
        if let Some(server) = server {
            let keys = keys.ok_or_else(|| error("ck.accessChanged"))?;
            let context = server
                .pending_cookies(&profile.id, None)
                .await
                .map_err(error)?;
            let Some(record) = context.pending.as_ref() else {
                return Ok(None);
            };
            if matches!(record.state.as_str(), "applied" | "cancelled") {
                return Ok(None);
            }
            if record.state != "queued" {
                return Err(error("cp.needsReview"));
            }
            let current = team::binding(
                profile.fp_seed as u64,
                &profile.persona_id,
                &profile.overrides,
                profile.timezone.as_deref(),
                profile.languages.as_deref(),
            );
            if current != context.binding || record.binding != current {
                return Err(error("cp.invalidated"));
            }
            if keys.key_generation != Some(context.key_generation) {
                return Err(error("err.orgKeyReplaced"));
            }
            let dek = data_key(record, &keys.profile_key)?;
            open(record, &context, &dek, false)?;
            return Ok(Some(LaunchPending::Team {
                server: server.clone(),
                context,
                profile_key: keys.profile_key,
                lock_token: lock_token.ok_or_else(|| error("ck.accessChanged"))?.into(),
            }));
        }
        let pending = self.load_pending_cookie(&profile.id).await?;
        match pending {
            Some(pending) if pending.state == "queued" => {
                if pending.binding != binding(profile, self.store.vault())? {
                    return Err(error("cp.invalidated"));
                }
                Ok(Some(LaunchPending::Local(pending)))
            }
            Some(pending) if pending.state == "needs_review" => Err(error("cp.needsReview")),
            _ => Ok(None),
        }
    }

    pub(in crate::ipc) async fn apply_pending_cookie(
        &self,
        id: &str,
        launch: LaunchPending,
        operation: &super::super::ProfileOperation,
    ) -> anyhow::Result<()> {
        let ws = self
            .running
            .lock()
            .await
            .get(id)
            .and_then(|entry| entry.ws_endpoint.clone())
            .ok_or_else(|| error("ck.debugRequired"))?;
        // Both storage authorities durably claim before the first protocol
        // write. An ambiguous/lost reply is a recovery, never an auto retry.
        let (mut pending, remote) = match launch {
            LaunchPending::Local(mut pending) => {
                pending.state = "applying".into();
                self.save_pending_cookie(id, &pending).await?;
                (pending, None)
            }
            LaunchPending::Team {
                server,
                context,
                profile_key,
                lock_token,
            } => {
                let record = context
                    .pending
                    .as_ref()
                    .ok_or_else(|| error("cp.changed"))?;
                let request = team::Request::Claim {
                    version: record.version,
                    lock_token: lock_token.clone(),
                    binding: context.binding.clone(),
                    key_generation: context.key_generation,
                };
                let claimed = server
                    .pending_cookies(id, Some(&request))
                    .await
                    .map_err(error)?;
                let record = claimed
                    .pending
                    .as_ref()
                    .filter(|r| r.version == record.version && r.state == "applying")
                    .ok_or_else(|| error("cp.needsReview"))?;
                let dek = data_key(record, &profile_key)?;
                let pending = open(record, &claimed, &dek, true)?;
                (pending, Some((server, claimed, dek, lock_token)))
            }
        };
        let version = uuid::Uuid::parse_str(&pending.version)?;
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
            actor: actor_key(remote.as_ref().map(|r| &r.0)),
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
            let remote = remote.as_ref();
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
                    if let Some((server, _, _, lease)) = remote {
                        let ctx = server
                            .pending_cookies(
                                id,
                                Some(&team::Request::Check {
                                    version,
                                    lock_token: lease.clone(),
                                }),
                            )
                            .await
                            .map_err(error)?;
                        if !ctx
                            .pending
                            .as_ref()
                            .is_some_and(|r| r.version == version && r.state == "applying")
                        {
                            return Err(error("ck.accessChanged"));
                        }
                    } else {
                        self.cookie_authority(
                            id,
                            fury_shared::api::ProfileDataAction::CookiesImport,
                            None,
                            None,
                        )
                        .await?;
                    }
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
        if let Some((server, ctx, dek, lease)) = remote {
            let request = team::Request::Finish {
                version,
                lock_token: lease,
                state: pending.state.clone(),
                summary: seal(&pending, &ctx, &dek, false)?,
            };
            let finished = server
                .pending_cookies(id, Some(&request))
                .await
                .map_err(|_| error("ck.outcomeUnknown"))?;
            if !finished
                .pending
                .as_ref()
                .is_some_and(|r| r.version == version && r.state == pending.state)
            {
                return Err(error("ck.outcomeUnknown"));
            }
        } else {
            self.save_pending_cookie(id, &pending)
                .await
                .map_err(|_| error("ck.outcomeUnknown"))?;
        }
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
    fn team_envelopes_bind_profile_org_version_and_rewrap_without_exposing_values() {
        let pending = fixture();
        let mut ctx = team::Context {
            profile_id: uuid::Uuid::now_v7(),
            org_id: uuid::Uuid::now_v7(),
            identity_revision: 1,
            binding: pending.binding.clone(),
            key_generation: 1,
            chromium: true,
            open: false,
            pending: None,
        };
        let dek = fury_shared::keys::new_org_key();
        let old = [1; 32];
        let new = [2; 32];
        let mut record = team::Record {
            version: uuid::Uuid::parse_str(&pending.version).unwrap(),
            created_at: 1,
            binding: pending.binding.clone(),
            key_generation: 1,
            state: "queued".into(),
            claimed: false,
            count: pending.rows.len(),
            wrapped_dek: STANDARD.encode(fury_shared::keys::wrap(&old, &dek)),
            summary: seal(&pending, &ctx, &dek, false).unwrap(),
            payload: Some(seal(&pending, &ctx, &dek, true).unwrap()),
            reason: None,
        };
        assert_eq!(data_key(&record, &old).unwrap(), dek);
        assert!(data_key(&record, &new).is_err());
        assert_eq!(
            open(&record, &ctx, &dek, true).unwrap().cookies[0]["value"],
            "PRIVATE_FIRST"
        );
        assert!(open(&record, &ctx, &dek, false).unwrap().cookies.is_empty());
        ctx.pending = Some(record.clone());
        assert!(!remote_public(&ctx, &old, 0)
            .unwrap()
            .to_string()
            .contains("PRIVATE"));
        let original = ctx.profile_id;
        ctx.profile_id = uuid::Uuid::now_v7();
        assert!(open(&record, &ctx, &dek, true).is_err());
        ctx.profile_id = original;
        let org = ctx.org_id;
        ctx.org_id = uuid::Uuid::now_v7();
        assert!(open(&record, &ctx, &dek, true).is_err());
        ctx.org_id = org;
        record.wrapped_dek = STANDARD.encode(fury_shared::keys::wrap(
            &new,
            &data_key(&record, &old).unwrap(),
        ));
        assert!(data_key(&record, &old).is_err());
        assert_eq!(
            open(&record, &ctx, &data_key(&record, &new).unwrap(), true)
                .unwrap()
                .cookies
                .len(),
            2
        );
        let mut malicious = pending.clone();
        malicious.rows[0]["cookie"]["value"] = json!("PRIVATE_IN_SUMMARY");
        record.summary = seal(&malicious, &ctx, &dek, false).unwrap();
        ctx.pending = Some(record);
        let public = remote_public(&ctx, &new, 0).unwrap();
        assert_eq!(public["pending"]["outcome"]["reason"], "cp.unreadable");
        assert!(!public.to_string().contains("PRIVATE"));
    }

    #[test]
    fn offline_gecko_keeps_native_identities_and_masks_saved_scope() {
        let vault = crate::vault::Vault::for_tests([7; 32]);
        let portable = json!({"name":"same","value":"PRIVATE_DEFAULT","domain":"example.test","path":"/","secure":true});
        let native = |store: &str, first_party: &str, top: Option<&str>| {
            let mut cookie = portable.clone();
            cookie["partition"] =
                json!({"type":"gecko","storeId":store,"firstPartyDomain":first_party});
            if let Some(top) = top {
                cookie["partitionKey"] = json!({"topLevelSite":top,"hasCrossSiteAncestor":true});
            }
            cookie
        };
        let input = fury_shared::cookie_input::Input {
            text: json!([
                portable,
                native("firefox-default", "", None),
                native("firefox-container-7", "", None),
                native("firefox-default", "first.test", None),
                native("firefox-default", "", Some("https://top.test")),
                native("firefox-container-7", "", Some("https://top.test")),
                native("firefox-default", "first.test", Some("https://top.test")),
                native("firefox-private", "", None),
                {"name":"foreign","value":"PRIVATE_FOREIGN","domain":"example.test","storeId":"firefox-container-7"}
            ]).to_string(),
            target: String::new(),
        };
        let plan =
            manage::deferred_preview(&input, "gecko-source", &vault, false, None, 0, 3).unwrap();
        assert_eq!(plan["ready"], json!([2, 3, 4, 5, 6]));
        assert_eq!(plan["counts"]["unsupported"], 3);
        assert_eq!(plan["rows"][0]["superseded_by"], 2);
        assert_eq!(plan["capacity_checked"], false);
        assert_eq!(plan["token"]["native_gecko"], true);
        assert!(!plan.to_string().contains("PRIVATE"));
        let token: manage::ImportToken = serde_json::from_value(plan["token"].clone()).unwrap();
        let page = manage::deferred_preview(
            &input,
            "gecko-source",
            &vault,
            false,
            Some(token.clone()),
            3,
            3,
        )
        .unwrap();
        assert_eq!(page["token"], plan["token"]);
        assert_eq!(
            page["rows"][0]["cookie"]["partition"]["firstPartyDomain"],
            "first.test"
        );
        assert!(manage::deferred_preview(
            &input,
            "other-source",
            &vault,
            false,
            Some(token.clone()),
            3,
            3
        )
        .is_err());
        assert!(manage::deferred_preview(
            &input,
            "gecko-source",
            &vault,
            true,
            Some(token.clone()),
            3,
            3
        )
        .is_err());
        assert!(
            manage::deferred_prepare(&input, &token, &[3], "gecko-source", &vault, true).is_err()
        );
        let (cookies, rows) =
            manage::deferred_prepare(&input, &token, &[3, 4, 5], "gecko-source", &vault, false)
                .unwrap();
        assert_eq!(cookies[0]["partition"]["storeId"], "firefox-container-7");
        assert_eq!(cookies[1]["partition"]["firstPartyDomain"], "first.test");
        assert_eq!(
            cookies[2]["partitionKey"]["topLevelSite"],
            "https://top.test"
        );
        assert!(cookies.iter().all(|cookie| cookie["hostOnly"] == true));
        assert!(!serde_json::to_string(&rows).unwrap().contains("PRIVATE"));
        let mut pending = fixture();
        pending.rows = rows;
        pending.cookies = cookies;
        pending.validate().unwrap();
        assert_eq!(pending.public(true, 0).unwrap()["total"], 3);
        for index in [1, 7, 8, 9] {
            assert!(manage::deferred_prepare(
                &input,
                &token,
                &[index],
                "gecko-source",
                &vault,
                false
            )
            .is_err());
        }
    }

    #[test]
    fn pending_native_metadata_rejects_hidden_values_and_foreign_fields() {
        let mut pending = fixture();
        pending.rows[0]["cookie"]["hostOnly"] = json!(true);
        pending.rows[0]["cookie"]["partition"] =
            json!({"type":"gecko","storeId":"firefox-default","firstPartyDomain":""});
        pending.validate().unwrap();
        for partition in [
            json!({"type":"gecko","storeId":"firefox-default","firstPartyDomain":"","value":"PRIVATE_HIDDEN"}),
            json!({"type":"gecko","storeId":{"value":"PRIVATE_HIDDEN"},"firstPartyDomain":""}),
            json!({"type":"storageKey","storeId":"firefox-default","firstPartyDomain":""}),
            json!({"type":"gecko","storeId":"firefox-default"}),
        ] {
            let mut invalid = pending.clone();
            invalid.rows[0]["cookie"]["partition"] = partition;
            assert!(invalid.validate().is_err());
        }
        pending.rows[0]["cookie"]["hostOnly"] = json!({"value":"PRIVATE_HIDDEN"});
        assert!(pending.validate().is_err());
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
            manage::deferred_prepare(&input, &token, &[2], "profile-generation-a", &vault, true)
                .unwrap();
        assert_eq!(cookies.len(), 1);
        assert_eq!(cookies[0]["value"], "PRIVATE_NEW");
        assert_eq!(rows[0]["index"], 2);
        assert!(!serde_json::to_string(&rows).unwrap().contains("PRIVATE"));
        assert!(manage::deferred_prepare(
            &input,
            &token,
            &[1],
            "profile-generation-a",
            &vault,
            true
        )
        .is_err());
        assert!(manage::deferred_prepare(
            &input,
            &token,
            &[2, 2],
            "profile-generation-a",
            &vault,
            true
        )
        .is_err());
        assert!(
            manage::deferred_prepare(&input, &token, &[2], "other-profile", &vault, true).is_err()
        );
        let changed = fury_shared::cookie_input::Input {
            text: input.text.replace("PRIVATE_NEW", "CHANGED"),
            target: String::new(),
        };
        assert!(manage::deferred_prepare(
            &changed,
            &token,
            &[2],
            "profile-generation-a",
            &vault,
            true
        )
        .is_err());
        let gecko = manage::deferred_preview(&input, "gecko", &vault, false, None, 0, 100).unwrap();
        assert_eq!(gecko["ready"], json!([2, 3]));
        assert!(!gecko.to_string().contains("PRIVATE"));
        assert!(manage::deferred_prepare(
            &input,
            &token,
            &[2],
            "profile-generation-a",
            &vault,
            false
        )
        .is_err());
        let mut legacy = plan["token"].clone();
        legacy.as_object_mut().unwrap().remove("native_gecko");
        let legacy = serde_json::from_value(legacy).unwrap();
        assert!(manage::deferred_prepare(
            &input,
            &legacy,
            &[2],
            "profile-generation-a",
            &vault,
            true
        )
        .is_ok());
        let mut expired = plan["token"].clone();
        expired["expires_at"] = json!(0);
        let token = serde_json::from_value(expired).unwrap();
        assert!(manage::deferred_prepare(
            &input,
            &token,
            &[2],
            "profile-generation-a",
            &vault,
            true
        )
        .is_err());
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
        let selected = (1..=count).collect::<Vec<_>>();
        for chromium in [true, false] {
            let plan =
                manage::deferred_preview(&input, "bounded-payload", &vault, chromium, None, 0, 100)
                    .unwrap();
            let token = serde_json::from_value(plan["token"].clone()).unwrap();
            let failure = manage::deferred_prepare(
                &input,
                &token,
                &selected,
                "bounded-payload",
                &vault,
                chromium,
            )
            .unwrap_err();
            assert_eq!(failure.downcast_ref::<Coded>().unwrap().code, "ci.tooLarge");
        }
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
            .pending_cookie_for_launch(&profile, None, None, None)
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
            .pending_cookie_for_launch(&profile, None, None, None)
            .await
            .unwrap()
            .is_none());
        reopened.store.close_for_tests().await;
        drop(reopened);
        home.close().await;
    }
}
