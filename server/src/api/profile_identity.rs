// SPDX-License-Identifier: AGPL-3.0-or-later
//! The same shared identity protocol; authorization stays in the server.
use super::*;
use fury_shared::{
    persona::seed,
    profile_identity::{self as identity, Confirm, Mode, Prepare, Receipt, Record, ResetConfirm, ResetData, ResetPhase, Snapshot},
};
use sha2::{Digest, Sha256};
use sqlx::types::Json as SqlJson;

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new().route(
        "/v1/profiles/{profile_id}/identity",
        get(status).post(change),
    )
}

#[derive(serde::Deserialize)]
#[serde(
    tag = "action",
    content = "request",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Change {
    Prepare(Prepare),
    Commit(Confirm),
    Restore(Confirm),
    Reset(ResetConfirm),
}

fn input(code: &'static str) -> ApiError {
    if code == "identity.changed" {
        ApiError::Conflict(code.into())
    } else {
        ApiError::BadRequest(code.into())
    }
}

async fn view_authority(
    conn: &mut sqlx::PgConnection,
    caller: &auth::Caller,
    headers: &axum::http::HeaderMap,
    id: Uuid,
) -> ApiResult<()> {
    auth::require_live_session(conn, caller, headers).await?;
    let permissions = rbac_guard::permissions_for_profile(conn, caller.user_id, id).await?;
    if !permissions.has(Perm::View) {
        return Err(ApiError::NotFound);
    }
    let own: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM profiles WHERE id=$1 AND org_id=$2 AND deleted_at IS NULL)",
    )
    .bind(id)
    .bind(caller.org_id)
    .fetch_one(&mut *conn)
    .await?;
    if !own {
        return Err(ApiError::NotFound);
    }
    Ok(())
}

async fn authority(
    conn: &mut sqlx::PgConnection,
    caller: &auth::Caller,
    headers: &axum::http::HeaderMap,
    id: Uuid,
    copying: bool,
    resetting: bool,
) -> ApiResult<()> {
    view_authority(conn, caller, headers, id).await?;
    let permissions = rbac_guard::permissions_for_profile(conn, caller.user_id, id).await?;
    if resetting {
        if !permissions.has(Perm::ResetProfile) {
            return Err(ApiError::Denied(Perm::ResetProfile));
        }
    } else if !permissions.has(Perm::EditFingerprint) {
        return Err(ApiError::Denied(Perm::EditFingerprint));
    }
    if copying && !permissions.has(Perm::CreateProfile) {
        return Err(ApiError::Denied(Perm::CreateProfile));
    }
    Ok(())
}

async fn status_authority(
    conn: &mut sqlx::PgConnection,
    caller: &auth::Caller,
    headers: &axum::http::HeaderMap,
    id: Uuid,
) -> ApiResult<()> {
    view_authority(conn, caller, headers, id).await?;
    let permissions = rbac_guard::permissions_for_profile(conn, caller.user_id, id).await?;
    if !permissions.has(Perm::EditFingerprint) && !permissions.has(Perm::ResetProfile) {
        return Err(ApiError::Denied(Perm::EditFingerprint));
    }
    Ok(())
}

async fn reset_data(
    conn: &mut sqlx::PgConnection,
    id: Uuid,
    owner: &str,
    phase: ResetPhase,
) -> ApiResult<ResetData> {
    let (epoch, current): (i64, i32) = sqlx::query_as(
        "SELECT data_epoch, current_version FROM profiles WHERE id=$1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ApiError::NotFound)?;
    let (files, bytes): (i64, i64) = sqlx::query_as(
        "SELECT count(*)::BIGINT, coalesce(sum(size_bytes),0)::BIGINT FROM bundles WHERE profile_id=$1",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM profile_cookie_pending WHERE profile_id=$1 AND state IN ('queued','applying','needs_review'))",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    let mut hash = Sha256::new();
    hash.update(b"fury-team-reset-data-v1\0");
    hash.update(epoch.to_be_bytes());
    hash.update(current.to_be_bytes());
    hash.update(files.to_be_bytes());
    hash.update(bytes.to_be_bytes());
    hash.update([pending as u8]);
    let version = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(ResetData { version, files: files.max(0) as u64, bytes: bytes.max(0) as u64, pending_cookies: pending, phase, owner: owner.into() })
}

async fn snapshot(conn: &mut sqlx::PgConnection, id: Uuid) -> ApiResult<Snapshot> {
    #[derive(sqlx::FromRow)]
    struct SnapshotRow {
        fp_seed: Vec<u8>,
        persona_id: String,
        overrides: SqlJson<MachineOverrides>,
        identity_revision: i64,
        settings: SqlJson<serde_json::Value>,
    }
    let row:Option<SnapshotRow>=sqlx::query_as(r#"
        SELECT f.fp_seed,f.persona_id,f.overrides,f.identity_revision,
          jsonb_build_object('id',f.id,'project_id',f.project_id,'name',f.name,'notes',f.notes,'tags',f.tags,
          'status',f.status,'proxy_id',f.proxy_id,'timezone',f.timezone,'languages',f.languages,
          'start_urls',f.start_urls,'group_id',m.group_id) AS settings
        FROM profiles f LEFT JOIN profile_group_members m ON m.profile_id=f.id
        WHERE f.id=$1 AND f.deleted_at IS NULL FOR UPDATE OF f"#).bind(id).fetch_optional(conn).await?;
    let SnapshotRow { fp_seed: bytes, persona_id, overrides, identity_revision: revision, settings } = row.ok_or(ApiError::NotFound)?;
    Ok(Snapshot {
        seed: seed::to_hex(seed::from_bytes(&bytes).ok_or_else(|| input("identity.invalid"))?),
        persona_id,
        overrides: overrides.0,
        revision,
        settings: settings.0,
    })
}

async fn record(
    conn: &mut sqlx::PgConnection,
    id: Uuid,
    actor: Uuid,
    operation: &str,
) -> ApiResult<Record> {
    let operation = Uuid::parse_str(operation).map_err(|_| input("identity.invalid"))?;
    let row:Option<(SqlJson<Record>,)>=sqlx::query_as("SELECT record FROM profile_identity_operations WHERE id=$1 AND profile_id=$2 AND actor_id=$3 FOR UPDATE")
        .bind(operation).bind(id).bind(actor).fetch_optional(conn).await?;
    Ok(row.ok_or(ApiError::NotFound)?.0 .0)
}

async fn next_order(conn: &mut sqlx::PgConnection, id: Uuid, actor: Uuid) -> ApiResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(max(operation_order),0)+1 FROM profile_identity_operations WHERE profile_id=$1 AND actor_id=$2")
        .bind(id).bind(actor).fetch_one(conn).await?)
}

async fn status(
    mut db: auth::Db,
    Path(id): Path<Uuid>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    let caller = db.caller;
    let mut tx = db.begin().await?;
    status_authority(&mut tx, &caller, &headers, id).await?;
    let current = snapshot(&mut tx, id).await?;
    let rows:Vec<(SqlJson<Record>,)>=sqlx::query_as("SELECT record FROM profile_identity_operations WHERE profile_id=$1 AND actor_id=$2 ORDER BY operation_order DESC,id DESC LIMIT 40")
        .bind(id).bind(caller.user_id).fetch_all(&mut *tx).await?;
    status_authority(&mut tx, &caller, &headers, id).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"version":current.version(),"seed":current.seed,"records":rows.into_iter().map(|r|r.0.0).collect::<Vec<_>>()}),
    ))
}

async fn change(
    State(state): State<Arc<AppState>>,
    mut db: auth::Db,
    Path(id): Path<Uuid>,
    headers: axum::http::HeaderMap,
    Json(change): Json<Change>,
) -> ApiResult<Json<serde_json::Value>> {
    let caller = db.caller;
    if matches!(
        &change,
        Change::Prepare(Prepare {
            mode: Mode::Copy,
            ..
        })
    ) {
        ensure_room_for_profiles(&mut db, &state.limits, 1).await?;
    }
    if let Change::Reset(request) = change {
        return apply_team_reset(db, id, headers, request).await;
    }
    let mut tx = db.begin().await?;
    view_authority(&mut tx, &caller, &headers, id).await?;
    sqlx::query("SELECT profile_identity_lock($1)")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    super::ensure_profile_ready(&mut tx, id).await?;
    let current = snapshot(&mut tx, id).await?;
    // Both the identity lock and the profile row can outlive the caller's
    // session or grant. No prepared plan or replay bypasses this check.
    view_authority(&mut tx, &caller, &headers, id).await?;
    let locked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM profile_locks WHERE profile_id=$1 AND expires_at>now())",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if let Change::Prepare(request) = change {
        if locked {
            return Err(input("identity.running"));
        }
        request.validate().map_err(input)?;
        authority(
            &mut tx,
            &caller,
            &headers,
            id,
            request.mode == Mode::Copy,
            request.mode == Mode::Reset,
        )
        .await?;
        let existing:Option<(SqlJson<Record>,)>=sqlx::query_as("SELECT record FROM profile_identity_operations WHERE id=$1 AND profile_id=$2 AND actor_id=$3")
            .bind(Uuid::parse_str(&request.request_id).map_err(|_|input("identity.invalid"))?).bind(id).bind(caller.user_id).fetch_optional(&mut *tx).await?;
        if let Some((SqlJson(existing),)) = existing {
            if existing.plan.mode != request.mode || existing.plan.copy != request.copy {
                return Err(input("identity.changed"));
            }
            return Ok(Json(
                serde_json::to_value(existing).map_err(anyhow::Error::from)?,
            ));
        }
        let catalogue = org_catalogue(&mut tx, caller.org_id).await?;
        let reset_mode = request.mode == Mode::Reset;
        let mut value = identity::prepare(
            request,
            &id.to_string(),
            current,
            &catalogue,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        )
        .map_err(input)?;
        if reset_mode {
            value.reset = Some(reset_data(&mut tx, id, &caller.user_id.to_string(), ResetPhase::Prepared).await?);
        }
        sqlx::query("DELETE FROM profile_identity_operations WHERE profile_id=$1 AND actor_id=$2 AND record->'result'='null'::jsonb AND (record->'plan'->>'expires_at')::bigint<$3")
            .bind(id).bind(caller.user_id).bind(time::OffsetDateTime::now_utc().unix_timestamp()).execute(&mut *tx).await?;
        let order = next_order(&mut tx, id, caller.user_id).await?;
        sqlx::query("INSERT INTO profile_identity_operations(id,profile_id,org_id,actor_id,operation_order,record) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(Uuid::parse_str(&value.plan.operation_id).map_err(|_|input("identity.invalid"))?).bind(id).bind(caller.org_id).bind(caller.user_id)
            .bind(order).bind(SqlJson(&value)).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM profile_identity_operations WHERE profile_id=$1 AND actor_id=$2 AND record->'result'='null'::jsonb AND id NOT IN (SELECT id FROM profile_identity_operations WHERE profile_id=$1 AND actor_id=$2 AND record->'result'='null'::jsonb ORDER BY operation_order DESC,id DESC LIMIT 20)")
            .bind(id).bind(caller.user_id).execute(&mut *tx).await?;
        authority(&mut tx, &caller, &headers, id, value.plan.mode == Mode::Copy, value.plan.mode == Mode::Reset).await?;
        tx.commit().await?;
        return Ok(Json(
            serde_json::to_value(value).map_err(anyhow::Error::from)?,
        ));
    }
    let restore = matches!(&change, Change::Restore(_));
    let request = match change {
        Change::Commit(value) | Change::Restore(value) => value,
        _ => unreachable!(),
    };
    let mut value = record(&mut tx, id, caller.user_id, &request.operation_id).await?;
    authority(
        &mut tx,
        &caller,
        &headers,
        id,
        value.plan.mode == Mode::Copy,
        value.plan.mode == Mode::Reset,
    )
    .await?;
    if restore {
        value.restore(&request, &current).map_err(input)?;
        if value.restored {
            return Ok(Json(json!(value.result)));
        }
    } else {
        value
            .confirm(
                &request,
                &current,
                time::OffsetDateTime::now_utc().unix_timestamp(),
            )
            .map_err(input)?;
        if value.result.is_some() {
            return Ok(Json(json!(value.result)));
        }
    }
    if locked {
        return Err(input("identity.running"));
    }
    let next = if restore {
        &value.plan.before.seed
    } else {
        &value.plan.next_seed
    };
    let seed = seed::to_bytes(seed::from_hex(next).ok_or_else(|| input("identity.invalid"))?);
    let target = if !restore && value.plan.mode == Mode::Copy {
        let copy = value
            .plan
            .copy
            .as_ref()
            .ok_or_else(|| input("identity.invalid"))?;
        let settings = &value.plan.before.settings;
        let new_id = Uuid::now_v7();
        let project = Uuid::parse_str(
            settings["project_id"]
                .as_str()
                .ok_or_else(|| input("identity.invalid"))?,
        )
        .map_err(|_| input("identity.invalid"))?;
        rbac_guard::require(&mut tx, caller.user_id, project, Perm::CreateProfile).await?;
        let notes = if copy.annotations {
            settings["notes"].as_str().unwrap_or("")
        } else {
            ""
        };
        let tags: Vec<String> = if copy.annotations {
            serde_json::from_value(settings["tags"].clone()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let urls: Vec<String> = if copy.start_urls {
            serde_json::from_value(settings["start_urls"].clone()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let proxy = if copy.proxy {
            settings["proxy_id"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
        } else {
            None
        };
        let timezone = copy.locale.then(|| settings["timezone"].as_str()).flatten();
        let languages: Option<Vec<String>> = if copy.locale {
            serde_json::from_value(settings["languages"].clone()).ok()
        } else {
            None
        };
        let mut overrides = value.plan.before.overrides.clone();
        if !copy.locale {
            overrides.ui_locale = None;
        }
        sqlx::query("INSERT INTO profiles(id,org_id,project_id,name,notes,tags,persona_id,fp_seed,timezone,languages,proxy_id,start_urls,created_by,overrides) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)")
            .bind(new_id).bind(caller.org_id).bind(project).bind(copy.name.trim()).bind(notes).bind(tags).bind(&value.plan.before.persona_id).bind(seed.as_slice())
            .bind(timezone).bind(languages).bind(proxy).bind(urls).bind(caller.user_id).bind(SqlJson(&overrides)).execute(&mut *tx).await?;
        new_id
    } else {
        sqlx::query("UPDATE profiles SET fp_seed=$1 WHERE id=$2 AND deleted_at IS NULL")
            .bind(seed.as_slice())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        id
    };
    let after = snapshot(&mut tx, target).await?;
    let receipt = Receipt {
        operation_id: request.operation_id,
        profile_id: id.to_string(),
        target_id: target.to_string(),
        mode: value.plan.mode,
        version: after.version(),
        seed: after.seed.clone(),
        state: if restore { "restored" } else { "applied" }.into(),
    };
    value.result = Some(receipt.clone());
    if !restore {
        value.after = Some(after);
    }
    value.restored = restore;
    let order = next_order(&mut tx, id, caller.user_id).await?;
    sqlx::query("UPDATE profile_identity_operations SET record=$1,operation_order=$2 WHERE id=$3 AND actor_id=$4")
        .bind(SqlJson(&value)).bind(order).bind(Uuid::parse_str(&value.plan.operation_id).map_err(|_|input("identity.invalid"))?).bind(caller.user_id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM profile_identity_operations WHERE profile_id=$1 AND actor_id=$2 AND record->'result'<>'null'::jsonb AND id NOT IN (SELECT id FROM profile_identity_operations WHERE profile_id=$1 AND actor_id=$2 AND record->'result'<>'null'::jsonb ORDER BY operation_order DESC,id DESC LIMIT 20)")
        .bind(id).bind(caller.user_id).execute(&mut *tx).await?;
    audit(
        &mut tx,
        &caller,
        if restore {
            "profile.identity.restore"
        } else {
            "profile.identity.apply"
        },
        Some(id),
        json!({"operation_id":value.plan.operation_id,"mode":value.plan.mode,"target_id":target}),
    )
    .await?;
    // Record and audit writes can also wait. A revoked request rolls back its
    // complete transaction instead of publishing a seed or recovery receipt.
    authority(&mut tx, &caller, &headers, id, value.plan.mode == Mode::Copy, value.plan.mode == Mode::Reset).await?;
    tx.commit().await?;
    Ok(Json(json!(receipt)))
}

/// Continue one server-owned team reset. The durable profiles.reset_phase
/// barrier is set before touching bundle files, so every other member and an
/// older client sees the same fence even though identity operation rows are
/// actor-scoped by RLS.
async fn apply_team_reset(
    mut db: auth::Db,
    id: Uuid,
    headers: axum::http::HeaderMap,
    request: ResetConfirm,
) -> ApiResult<Json<serde_json::Value>> {
    let caller = db.caller;
    let actor = caller.user_id.to_string();
    let mut tx = db.begin().await?;
    view_authority(&mut tx, &caller, &headers, id).await?;
    sqlx::query("SELECT profile_identity_lock($1)")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let mut value = record(&mut tx, id, caller.user_id, &request.operation_id).await?;
    authority(&mut tx, &caller, &headers, id, false, true).await?;
    if !request.ack || !request.erase_data {
        return Err(input("identity.resetConfirmationRequired"));
    }
    if value.plan.mode != Mode::Reset {
        return Err(input("identity.invalid"));
    }
    let data = value.reset.as_ref().ok_or_else(|| input("identity.invalid"))?;
    data.require_owner(&actor).map_err(input)?;
    if request.expected_version != value.plan.expected_version || request.data_version != data.version {
        return Err(input("identity.changed"));
    }
    if let Some(result) = value.result.clone() {
        tx.commit().await?;
        return Ok(Json(serde_json::to_value(result).map_err(anyhow::Error::from)?));
    }
    if data.phase == ResetPhase::Prepared {
        // Another prepared operation (including another actor's RLS-scoped
        // preview) cannot claim an erase that already belongs to this profile.
        super::ensure_profile_ready(&mut tx, id).await?;
        let locked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM profile_locks WHERE profile_id=$1 AND expires_at>clock_timestamp())",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if locked {
            return Err(input("identity.running"));
        }
        if time::OffsetDateTime::now_utc().unix_timestamp() > value.plan.expires_at {
            return Err(input("identity.expired"));
        }
        let current = snapshot(&mut tx, id).await?;
        if current.version() != value.plan.expected_version {
            return Err(input("identity.changed"));
        }
        let observed = reset_data(&mut tx, id, &actor, ResetPhase::Prepared).await?;
        if observed.version != data.version {
            return Err(input("identity.dataChanged"));
        }
        sqlx::query("UPDATE profiles SET reset_phase='erasing' WHERE id=$1 AND reset_phase='ready'")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        value.reset.as_mut().ok_or_else(|| input("identity.invalid"))?.phase = ResetPhase::Erasing;
        let order = next_order(&mut tx, id, caller.user_id).await?;
        sqlx::query("UPDATE profile_identity_operations SET record=$1,operation_order=$2 WHERE id=$3 AND actor_id=$4")
            .bind(SqlJson(&value))
            .bind(order)
            .bind(Uuid::parse_str(&value.plan.operation_id).map_err(|_| input("identity.invalid"))?)
            .bind(caller.user_id)
            .execute(&mut *tx)
            .await?;
    } else if data.phase != ResetPhase::Erasing {
        return Err(input("identity.resetIncomplete"));
    }
    authority(&mut tx, &caller, &headers, id, false, true).await?;
    tx.commit().await?;

    // Commit the barrier before filesystem work, then keep the SAME profile
    // lock from receipt re-read through unlink and final publication. A second
    // resume must observe the applied receipt before touching any path that a
    // new-generation upload could have reused.
    let mut finish = db.begin().await?;
    view_authority(&mut finish, &caller, &headers, id).await?;
    sqlx::query("SELECT profile_identity_lock($1)")
        .bind(id)
        .execute(&mut *finish)
        .await?;
    let mut value = record(&mut finish, id, caller.user_id, &request.operation_id).await?;
    authority(&mut finish, &caller, &headers, id, false, true).await?;
    if let Some(result) = value.result.clone() {
        finish.commit().await?;
        return Ok(Json(serde_json::to_value(result).map_err(anyhow::Error::from)?));
    }
    let data = value.reset.as_ref().ok_or_else(|| input("identity.invalid"))?;
    if data.phase != ResetPhase::Erasing {
        return Err(input("identity.resetIncomplete"));
    }
    let keys: Vec<String> = sqlx::query_scalar("SELECT s3_key FROM bundles WHERE profile_id=$1")
        .bind(id)
        .fetch_all(&mut *finish)
        .await?;
    // The read above can block. Revalidate BEFORE irreversible filesystem work,
    // not merely before publishing the final database receipt.
    authority(&mut finish, &caller, &headers, id, false, true).await?;
    let prefix = format!("{id}/");
    for key in keys {
        if !key.starts_with(&prefix) || key.contains("..") || key.contains('\\') {
            return Err(ApiError::Internal(anyhow::anyhow!("invalid bundle key during identity reset")));
        }
        authority(&mut finish, &caller, &headers, id, false, true).await?;
        let path = super::bundle_root().join(&key);
        match path.try_exists() {
            Ok(false) => {}
            Ok(true) => std::fs::remove_file(path)
                .map_err(|_| ApiError::Conflict("identity.resetIncomplete".into()))?,
            Err(_) => return Err(ApiError::Conflict("identity.resetIncomplete".into())),
        }
    }
    let next = seed::to_bytes(seed::from_hex(&value.plan.next_seed).ok_or_else(|| input("identity.invalid"))?);
    sqlx::query("DELETE FROM bundles WHERE profile_id=$1")
        .bind(id)
        .execute(&mut *finish)
        .await?;
    sqlx::query("DELETE FROM profile_cookie_pending WHERE profile_id=$1")
        .bind(id)
        .execute(&mut *finish)
        .await?;
    sqlx::query("DELETE FROM profile_locks WHERE profile_id=$1")
        .bind(id)
        .execute(&mut *finish)
        .await?;
    let next_epoch: i64 = sqlx::query_scalar(
        "UPDATE profiles SET fp_seed=$1,current_version=0,data_epoch=data_epoch+1,reset_phase='ready' WHERE id=$2 AND deleted_at IS NULL RETURNING data_epoch",
    )
        .bind(next.as_slice())
        .bind(id)
        .fetch_one(&mut *finish)
        .await?;
    let after = snapshot(&mut finish, id).await?;
    let receipt = Receipt {
        operation_id: request.operation_id.clone(),
        profile_id: id.to_string(),
        target_id: id.to_string(),
        mode: Mode::Reset,
        version: after.version(),
        seed: after.seed.clone(),
        state: "applied".into(),
    };
    value.reset.as_mut().ok_or_else(|| input("identity.invalid"))?.phase = ResetPhase::Applied;
    value.after = Some(after.clone());
    value.result = Some(receipt.clone());
    let order = next_order(&mut finish, id, caller.user_id).await?;
    sqlx::query("UPDATE profile_identity_operations SET record=$1,operation_order=$2 WHERE id=$3 AND actor_id=$4")
        .bind(SqlJson(&value))
        .bind(order)
        .bind(Uuid::parse_str(&value.plan.operation_id).map_err(|_| input("identity.invalid"))?)
        .bind(caller.user_id)
        .execute(&mut *finish)
        .await?;
    audit(&mut finish, &caller, "profile.identity.reset", Some(id), json!({"operation_id": value.plan.operation_id, "data_epoch": next_epoch})).await?;
    authority(&mut finish, &caller, &headers, id, false, true).await?;
    finish.commit().await?;
    Ok(Json(serde_json::to_value(receipt).map_err(anyhow::Error::from)?))
}
