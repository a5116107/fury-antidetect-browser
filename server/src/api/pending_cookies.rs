// SPDX-License-Identifier: AGPL-3.0-or-later
//! Current-authority, versioned coordination. Cookie parsing/writing stays in
//! the existing Agent service and all Cookie contents remain client-encrypted.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use fury_shared::cookie_pending::{self as protocol, Context, Record, Request};
use sha2::{Digest, Sha256};

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new().route(
        "/v1/profiles/{profile_id}/pending-cookies",
        get(inspect)
            .post(change)
            .layer(axum::extract::DefaultBodyLimit::max(46 * 1024 * 1024)),
    )
}

fn conflict(code: &str) -> ApiError {
    ApiError::Conflict(code.into())
}
fn cipher(value: &str, key: bool) -> ApiResult<Vec<u8>> {
    if value.len() > protocol::MAX_CIPHER_BYTES * 4 / 3 + 4 {
        return Err(ApiError::BadRequest("ci.tooLarge".into()));
    }
    let bytes = STANDARD
        .decode(value)
        .map_err(|_| ApiError::BadRequest("ck.invalid".into()))?;
    if (key && bytes.len() != 72)
        || (!key && !(41..=protocol::MAX_CIPHER_BYTES).contains(&bytes.len()))
    {
        return Err(ApiError::BadRequest("ck.invalid".into()));
    }
    Ok(bytes)
}

async fn authority(
    conn: &mut sqlx::PgConnection,
    user: Uuid,
    org: Uuid,
    id: Uuid,
) -> ApiResult<()> {
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM org_members WHERE org_id=$1 AND user_id=$2)",
    )
    .bind(org)
    .bind(user)
    .fetch_one(&mut *conn)
    .await?;
    if !member {
        return Err(ApiError::NotFound);
    }
    let perms = rbac_guard::permissions_for_profile(conn, user, id).await?;
    if !perms.has(Perm::View) {
        return Err(ApiError::NotFound);
    }
    for permission in [Perm::Launch, Perm::ExportCookies, Perm::ManageSiteData] {
        if !perms.has(permission) {
            return Err(ApiError::Denied(permission));
        }
    }
    Ok(())
}

async fn context(conn: &mut sqlx::PgConnection, caller: &Caller, id: Uuid) -> ApiResult<Context> {
    #[derive(sqlx::FromRow)]
    struct ProfileContext {
        fp_seed: Vec<u8>,
        persona_id: String,
        overrides: sqlx::types::Json<MachineOverrides>,
        timezone: Option<String>,
        languages: Vec<String>,
        identity_revision: i64,
    }
    authority(conn, caller.user_id, caller.org_id, id).await?;
    // Same order as organisation rotation, then normal-launch identity lock.
    let generation: i32 =
        sqlx::query_scalar("SELECT ork_generation FROM organizations WHERE id=$1 FOR SHARE")
            .bind(caller.org_id)
            .fetch_one(&mut *conn)
            .await?;
    sqlx::query("SELECT profile_identity_lock($1)")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    let row: Option<ProfileContext> = sqlx::query_as(
        "SELECT fp_seed,persona_id,overrides,timezone,languages,identity_revision FROM profiles WHERE id=$1 AND org_id=$2 AND deleted_at IS NULL FOR UPDATE")
        .bind(id).bind(caller.org_id).fetch_optional(&mut *conn).await?;
    let ProfileContext { fp_seed: seed, persona_id: persona, overrides, timezone, languages, identity_revision: revision } =
        row.ok_or(ApiError::NotFound)?;
    authority(conn, caller.user_id, caller.org_id, id).await?;
    let seed = fury_shared::persona::seed::from_bytes(&seed)
        .ok_or_else(|| ApiError::BadRequest("ck.invalid".into()))?;
    let open: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM profile_locks WHERE profile_id=$1 AND expires_at>clock_timestamp())")
        .bind(id).fetch_one(&mut *conn).await?;
    let chromium = !overrides
        .0
        .core_version
        .as_deref()
        .is_some_and(|v| v.starts_with("camoufox-"));
    Ok(Context {
        profile_id: id,
        org_id: caller.org_id,
        identity_revision: revision,
        binding: protocol::binding(
            seed,
            &persona,
            &overrides.0,
            timezone.as_deref(),
            Some(&languages),
        ),
        key_generation: generation,
        chromium,
        open,
        pending: None,
    })
}

#[derive(sqlx::FromRow)]
struct Stored {
    version: Uuid,
    staged_by: Uuid,
    created_at: i64,
    binding: String,
    key_generation: i32,
    state: String,
    cookie_count: i32,
    wrapped_dek: Vec<u8>,
    summary: Vec<u8>,
    payload: Option<Vec<u8>>,
    stage_hash: Vec<u8>,
    claim_hash: Option<Vec<u8>>,
    claimed_by: Option<Uuid>,
    reason: Option<String>,
}
impl Stored {
    fn public(&self, payload: bool) -> Record {
        Record {
            version: self.version,
            created_at: self.created_at,
            binding: self.binding.clone(),
            key_generation: self.key_generation,
            state: self.state.clone(),
            claimed: self.claim_hash.is_some(),
            count: self.cookie_count as usize,
            wrapped_dek: STANDARD.encode(&self.wrapped_dek),
            summary: STANDARD.encode(&self.summary),
            payload: if payload {
                self.payload.as_ref().map(|v| STANDARD.encode(v))
            } else {
                None
            },
            reason: self.reason.clone(),
        }
    }
}

async fn load(
    conn: &mut sqlx::PgConnection,
    id: Uuid,
    detail: bool,
    payload: bool,
) -> ApiResult<Option<Stored>> {
    // Per-batch checks never copy a potentially 16 MiB scope/payload through
    // PostgreSQL or the network. Only the first successful claim reads values.
    Ok(sqlx::query_as("SELECT version,staged_by,extract(epoch FROM created_at)::bigint AS created_at,binding,key_generation,state,cookie_count,CASE WHEN $2 THEN wrapped_dek ELSE ''::bytea END AS wrapped_dek,CASE WHEN $2 THEN summary ELSE ''::bytea END AS summary,CASE WHEN $3 THEN payload ELSE NULL::bytea END AS payload,stage_hash,claim_hash,claimed_by,reason FROM profile_cookie_pending WHERE profile_id=$1 FOR UPDATE")
        .bind(id).bind(detail).bind(payload).fetch_optional(conn).await?)
}

async fn mark_review(
    conn: &mut sqlx::PgConnection,
    id: Uuid,
    record: &mut Stored,
    reason: &str,
) -> ApiResult<()> {
    sqlx::query("UPDATE profile_cookie_pending SET state='needs_review',payload=NULL,reason=$2 WHERE profile_id=$1")
        .bind(id).bind(reason).execute(conn).await?;
    record.state = "needs_review".into();
    record.payload = None;
    record.reason = Some(reason.into());
    Ok(())
}

async fn current_claim(
    conn: &mut sqlx::PgConnection,
    id: Uuid,
    record: &Stored,
) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM profile_locks WHERE profile_id=$1 AND user_id=$2 AND token_hash=$3 AND expires_at>clock_timestamp())")
        .bind(id).bind(record.claimed_by).bind(&record.claim_hash).fetch_one(conn).await?)
}

async fn recover(
    conn: &mut sqlx::PgConnection,
    ctx: &Context,
    record: &mut Stored,
) -> ApiResult<()> {
    if record.state == "applying" && !current_claim(conn, ctx.profile_id, record).await? {
        mark_review(conn, ctx.profile_id, record, "ck.outcomeUnknown").await?;
    }
    if matches!(record.state.as_str(), "queued" | "applying") {
        let reason = if record.binding != ctx.binding {
            Some("cp.invalidated")
        } else if record.key_generation != ctx.key_generation {
            Some("err.orgKeyReplaced")
        } else {
            match authority(conn, record.staged_by, ctx.org_id, ctx.profile_id).await {
                Ok(()) => None,
                Err(ApiError::NotFound | ApiError::Denied(_)) => Some("ck.accessChanged"),
                Err(e) => return Err(e),
            }
        };
        if let Some(reason) = reason {
            mark_review(conn, ctx.profile_id, record, reason).await?;
        }
    }
    Ok(())
}

async fn session(
    conn: &mut sqlx::PgConnection,
    caller: &Caller,
    headers: &HeaderMap,
) -> ApiResult<()> {
    let hash = auth::token_hash_from_headers(headers).ok_or(ApiError::Unauthenticated)?;
    let live:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=$1 AND s.user_id=$2 AND s.expires_at>clock_timestamp() AND (s.org_id IS NULL OR s.org_id=$3) AND (s.oidc_expires_at IS NULL OR s.oidc_expires_at>clock_timestamp()) AND u.disabled_at IS NULL)")
        .bind(hash).bind(caller.user_id).bind(caller.org_id).fetch_one(conn).await?;
    if !live {
        return Err(ApiError::Unauthenticated);
    }
    Ok(())
}

async fn inspect(
    mut db: auth::Db,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> ApiResult<Json<Context>> {
    let caller = db.caller;
    let mut tx = db.begin().await?;
    let mut ctx = context(&mut tx, &caller, id).await?;
    session(&mut tx, &caller, &headers).await?;
    if let Some(mut value) = load(&mut tx, id, true, false).await? {
        recover(&mut tx, &ctx, &mut value).await?;
        ctx.pending = Some(value.public(false));
    }
    tx.commit().await?;
    Ok(Json(ctx))
}

async fn require_lease(
    conn: &mut sqlx::PgConnection,
    caller: &Caller,
    id: Uuid,
    token: &str,
) -> ApiResult<Vec<u8>> {
    if token.is_empty() || token.len() > 256 {
        return Err(ApiError::BadRequest("ck.invalid".into()));
    }
    let hash = auth::hash_token(token);
    let held: bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM profile_locks WHERE profile_id=$1 AND user_id=$2 AND token_hash=$3 AND expires_at>clock_timestamp())")
        .bind(id).bind(caller.user_id).bind(&hash).fetch_one(conn).await?;
    if !held {
        return Err(conflict("ck.accessChanged"));
    }
    Ok(hash)
}

async fn change(
    mut db: auth::Db,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<Request>,
) -> ApiResult<Json<Context>> {
    let finish = if let Request::Finish { state, summary, .. } = &request {
        if !matches!(state.as_str(), "applied" | "needs_review") {
            return Err(ApiError::BadRequest("ck.invalid".into()));
        }
        Some((state.clone(), cipher(summary, false)?))
    } else {
        None
    };
    let caller = db.caller;
    let mut tx = db.begin().await?;
    let mut ctx = context(&mut tx, &caller, id).await?;
    session(&mut tx, &caller, &headers).await?;
    let detail = !matches!(&request, Request::Check { .. });
    let mut value = load(&mut tx, id, detail, false).await?;
    if let Some(record) = value.as_mut() {
        recover(&mut tx, &ctx, record).await?;
    }
    // Recovery is a durable state transition even when the requested mutation
    // is now stale. Return the observable state; it never grants a new claim.
    if value.as_ref().is_some_and(|v| v.state == "needs_review")
        && matches!(request, Request::Claim { .. } | Request::Check { .. })
    {
        ctx.pending = value.map(|v| v.public(false));
        tx.commit().await?;
        return Ok(Json(ctx));
    }
    let mut claimed = false;
    let action = match request {
        Request::Stage {
            previous_version,
            expected_revision,
            binding,
            key_generation,
            version,
            count,
            wrapped_dek,
            summary,
            payload,
        } => {
            let wrapped = cipher(&wrapped_dek, true)?;
            let summary_bytes = cipher(&summary, false)?;
            let payload_bytes = cipher(&payload, false)?;
            if count == 0 || count > fury_shared::cookie_input::MAX_ROWS {
                return Err(ApiError::BadRequest("ci.tooLarge".into()));
            }
            let digest = Sha256::digest(
                serde_json::to_vec(&(
                    previous_version,
                    expected_revision,
                    &binding,
                    key_generation,
                    version,
                    count,
                    &wrapped_dek,
                    &summary,
                    &payload,
                ))
                .map_err(anyhow::Error::from)?,
            )
            .to_vec();
            if let Some(record) = value.as_ref().filter(|r| r.version == version) {
                if record.staged_by != caller.user_id || record.stage_hash != digest {
                    return Err(conflict("cp.changed"));
                }
            } else {
                if ctx.open {
                    return Err(conflict("cp.closeFirst"));
                }
                if !ctx.chromium {
                    return Err(conflict("ck.partitionUnknown"));
                }
                if expected_revision != ctx.identity_revision
                    || binding != ctx.binding
                    || key_generation != ctx.key_generation
                {
                    return Err(conflict("cp.invalidated"));
                }
                if value.as_ref().map(|v| v.version) != previous_version {
                    return Err(conflict("cp.changed"));
                }
                if value
                    .as_ref()
                    .is_some_and(|v| !matches!(v.state.as_str(), "applied" | "cancelled"))
                {
                    return Err(conflict("cp.exists"));
                }
                sqlx::query("INSERT INTO profile_cookie_pending(profile_id,org_id,version,staged_by,binding,key_generation,state,cookie_count,wrapped_dek,summary,payload,stage_hash) VALUES($1,$2,$3,$4,$5,$6,'queued',$7,$8,$9,$10,$11) ON CONFLICT(profile_id) DO UPDATE SET version=EXCLUDED.version,staged_by=EXCLUDED.staged_by,created_at=clock_timestamp(),binding=EXCLUDED.binding,key_generation=EXCLUDED.key_generation,state='queued',cookie_count=EXCLUDED.cookie_count,wrapped_dek=EXCLUDED.wrapped_dek,summary=EXCLUDED.summary,payload=EXCLUDED.payload,stage_hash=EXCLUDED.stage_hash,claim_hash=NULL,claimed_by=NULL,reason=NULL")
                    .bind(id).bind(caller.org_id).bind(version).bind(caller.user_id).bind(binding).bind(key_generation).bind(count as i32).bind(wrapped).bind(summary_bytes).bind(payload_bytes).bind(digest).execute(&mut *tx).await
                    .map_err(|e|if e.as_database_error().is_some_and(|db|db.is_unique_violation()){conflict("cp.changed")}else{ApiError::Db(e)})?;
            }
            "cookies.pending.stage"
        }
        Request::Cancel { version } => {
            let record = value
                .as_ref()
                .filter(|v| v.version == version)
                .ok_or_else(|| conflict("cp.changed"))?;
            if record.state == "applying" {
                return Err(conflict("cp.closeFirst"));
            }
            sqlx::query("UPDATE profile_cookie_pending SET state='cancelled',payload=NULL WHERE profile_id=$1 AND version=$2")
                .bind(id).bind(version).execute(&mut *tx).await?;
            "cookies.pending.cancel"
        }
        Request::Claim {
            version,
            lock_token,
            binding,
            key_generation,
        } => {
            let hash = require_lease(&mut tx, &caller, id, &lock_token).await?;
            let record = value
                .as_ref()
                .filter(|v| v.version == version && v.state == "queued")
                .ok_or_else(|| conflict("cp.needsReview"))?;
            if record.binding != binding
                || ctx.binding != binding
                || key_generation != ctx.key_generation
                || !ctx.chromium
            {
                return Err(conflict("cp.invalidated"));
            }
            sqlx::query("UPDATE profile_cookie_pending SET state='applying',claim_hash=$2,claimed_by=$3 WHERE profile_id=$1")
                .bind(id).bind(hash).bind(caller.user_id).execute(&mut *tx).await?;
            claimed = true;
            "cookies.pending.claim"
        }
        Request::Check {
            version,
            lock_token,
        }
        | Request::Finish {
            version,
            lock_token,
            ..
        } => {
            let hash = require_lease(&mut tx, &caller, id, &lock_token).await?;
            let recording_review = finish
                .as_ref()
                .is_some_and(|(state, _)| state == "needs_review");
            let record = value
                .as_mut()
                .filter(|v| {
                    v.version == version
                        && (v.state == "applying"
                            || (recording_review && v.state == "needs_review"))
                        && v.claimed_by == Some(caller.user_id)
                        && v.claim_hash.as_deref() == Some(hash.as_slice())
                })
                .ok_or_else(|| conflict("ck.accessChanged"))?;
            match authority(&mut tx, record.staged_by, ctx.org_id, id).await {
                Ok(()) => {}
                Err(ApiError::NotFound | ApiError::Denied(_)) if !recording_review => {
                    mark_review(&mut tx, id, record, "ck.accessChanged").await?;
                    ctx.pending = Some(record.public(false));
                    tx.commit().await?;
                    return Ok(Json(ctx));
                }
                Err(ApiError::NotFound | ApiError::Denied(_)) => {}
                Err(e) => return Err(e),
            }
            if let Some((state, summary)) = finish {
                sqlx::query("UPDATE profile_cookie_pending SET state=$2,summary=$3,payload=NULL,reason=NULL WHERE profile_id=$1")
                    .bind(id).bind(state).bind(summary).execute(&mut *tx).await?;
                "cookies.pending.finish"
            } else {
                "cookies.pending.check"
            }
        }
    };
    ctx.pending = load(&mut tx, id, detail, claimed)
        .await?
        .map(|v| v.public(claimed));
    if action != "cookies.pending.check" {
        audit(&mut tx,&caller,action,Some(id),json!({"version":ctx.pending.as_ref().map(|v|v.version),"count":ctx.pending.as_ref().map(|v|v.count)})).await?;
    }
    tx.commit().await?;
    Ok(Json(ctx))
}
