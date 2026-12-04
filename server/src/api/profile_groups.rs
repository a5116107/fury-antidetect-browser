// SPDX-License-Identifier: AGPL-3.0-or-later
//! Project-local business metadata. No browser bundle or identity is changed.
use super::*;
use fury_shared::profile_groups::{self as groups, Change, Edit, Group, Membership, Snapshot};
use sqlx::types::Json as SqlJson;

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/v1/projects/{project_id}/groups", get(list).post(edit))
}

fn input(code: &'static str) -> ApiError {
    ApiError::BadRequest(code.into())
}
fn db_error(error: sqlx::Error) -> ApiError {
    if error
        .as_database_error()
        .is_some_and(|e| e.is_unique_violation())
    {
        ApiError::Conflict("groups.duplicateName".into())
    } else {
        error.into()
    }
}

async fn snapshot(conn: &mut sqlx::PgConnection, project: Uuid) -> ApiResult<Snapshot> {
    // One statement uses one PostgreSQL snapshot, including the revision,
    // groups, counts and membership. A read-only grant needs no row lock.
    let row: Option<(i64, SqlJson<Vec<Group>>, SqlJson<Vec<Membership>>)> = sqlx::query_as(
        r#"
        SELECT s.revision,
          COALESCE((SELECT jsonb_agg(jsonb_build_object('id',g.id,'name',g.name,'rank',g.rank,
            'revision',g.revision,'created_at',g.created_at::text,'profile_count',
            (SELECT count(*) FROM profile_group_members m JOIN profiles p ON p.id=m.profile_id
             WHERE m.group_id=g.id AND p.deleted_at IS NULL)) ORDER BY g.rank,g.id)
            FROM profile_groups g WHERE g.project_id=s.project_id),'[]'::jsonb),
          COALESCE((SELECT jsonb_agg(jsonb_build_object('profile_id',m.profile_id,
            'group_id',m.group_id,'rank',m.rank) ORDER BY m.rank,m.profile_id)
            FROM profile_group_members m JOIN profiles p ON p.id=m.profile_id
            WHERE m.project_id=s.project_id AND p.deleted_at IS NULL),'[]'::jsonb)
        FROM profile_group_scopes s WHERE s.project_id=$1"#,
    )
    .bind(project)
    .fetch_optional(conn)
    .await?;
    let (revision, groups, members) = row.ok_or(ApiError::NotFound)?;
    Ok(Snapshot {
        revision,
        groups: groups.0,
        members: members.0,
    })
}

async fn list(mut db: auth::Db, Path(project): Path<Uuid>) -> ApiResult<Json<Snapshot>> {
    let user = db.caller.user_id;
    rbac_guard::require(db.as_mut(), user, project, Perm::View).await?;
    Ok(Json(snapshot(db.as_mut(), project).await?))
}

async fn edit(
    mut db: auth::Db,
    Path(project): Path<Uuid>,
    Json(edit): Json<Edit>,
) -> ApiResult<Json<Snapshot>> {
    edit.validate().map_err(input)?;
    let caller = db.caller;
    let mut tx = db.begin().await?;
    rbac_guard::require(&mut tx, caller.user_id, project, Perm::View).await?;
    rbac_guard::require(&mut tx, caller.user_id, project, Perm::ManageGroups).await?;
    let current: Option<(i64, Uuid)> = sqlx::query_as(
        "SELECT revision,org_id FROM profile_group_scopes WHERE project_id=$1 FOR UPDATE",
    )
    .bind(project)
    .fetch_optional(&mut *tx)
    .await?;
    let (revision, org) = current.ok_or(ApiError::NotFound)?;
    if revision != edit.expected_revision {
        return Err(ApiError::Conflict("groups.changed".into()));
    }
    let action = match &edit.change {
        Change::Create { name } => {
            let (name, key) = groups::name(name).map_err(input)?;
            let (count, max): (i64, i64) = sqlx::query_as(
                "SELECT count(*),COALESCE(max(rank),0) FROM profile_groups WHERE project_id=$1",
            )
            .bind(project)
            .fetch_one(&mut *tx)
            .await?;
            if count >= groups::MAX_GROUPS {
                return Err(input("groups.limit"));
            }
            let rank = groups::next_rank(max).map_err(input)?;
            sqlx::query("INSERT INTO profile_groups(id,project_id,org_id,name,name_key,rank) VALUES ($1,$2,$3,$4,$5,$6)")
                .bind(Uuid::now_v7()).bind(project).bind(org).bind(name).bind(key).bind(rank)
                .execute(&mut *tx).await.map_err(db_error)?;
            "groups.create"
        }
        Change::Rename { id, name } => {
            let id = Uuid::parse_str(id).map_err(|_| ApiError::NotFound)?;
            let (name, key) = groups::name(name).map_err(input)?;
            if sqlx::query("UPDATE profile_groups SET name=$1,name_key=$2,revision=revision+1 WHERE id=$3 AND project_id=$4")
                .bind(name).bind(key).bind(id).bind(project).execute(&mut *tx).await.map_err(db_error)?.rows_affected() != 1 {
                return Err(ApiError::NotFound);
            }
            "groups.rename"
        }
        Change::Delete { id } => {
            let id = Uuid::parse_str(id).map_err(|_| ApiError::NotFound)?;
            if sqlx::query("DELETE FROM profile_groups WHERE id=$1 AND project_id=$2")
                .bind(id)
                .bind(project)
                .execute(&mut *tx)
                .await?
                .rows_affected()
                != 1
            {
                return Err(ApiError::NotFound);
            }
            "groups.delete"
        }
        Change::Assign {
            profile_ids,
            group_id,
        } => {
            let group = group_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|_| ApiError::NotFound)?;
            if let Some(group) = group {
                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM profile_groups WHERE id=$1 AND project_id=$2)",
                )
                .bind(group)
                .bind(project)
                .fetch_one(&mut *tx)
                .await?;
                if !exists {
                    return Err(ApiError::NotFound);
                }
            }
            let mut current = Vec::with_capacity(profile_ids.len());
            for id in profile_ids {
                let id = Uuid::parse_str(id).map_err(|_| ApiError::NotFound)?;
                let row: Option<(Option<Uuid>,)> = sqlx::query_as("SELECT m.group_id FROM profile_group_members m JOIN profiles p ON p.id=m.profile_id WHERE m.profile_id=$1 AND m.project_id=$2 AND p.deleted_at IS NULL")
                    .bind(id).bind(project).fetch_optional(&mut *tx).await?;
                let old = row.ok_or(ApiError::NotFound)?.0;
                let perms =
                    rbac_guard::permissions_for_profile(&mut tx, caller.user_id, id).await?;
                if !perms.has(Perm::EditProfile) {
                    return Err(ApiError::Denied(Perm::EditProfile));
                }
                current.push((id, old));
            }
            let mut rank: i64 = sqlx::query_scalar("SELECT COALESCE(max(rank),0) FROM profile_group_members WHERE project_id=$1 AND group_id IS NOT DISTINCT FROM $2")
                .bind(project).bind(group).fetch_one(&mut *tx).await?;
            for (id, old) in current {
                if old == group {
                    continue;
                }
                rank = groups::next_rank(rank).map_err(input)?;
                if sqlx::query("UPDATE profile_group_members SET group_id=$1,rank=$2 WHERE profile_id=$3 AND project_id=$4")
                    .bind(group).bind(rank).bind(id).bind(project).execute(&mut *tx).await?.rows_affected()!=1 {
                    return Err(ApiError::Denied(Perm::EditProfile));
                }
            }
            "groups.assign"
        }
    };
    // Revocation/project removal observed while queued must roll back the
    // entire edit, including mixed membership batches and their revision.
    rbac_guard::require(&mut tx, caller.user_id, project, Perm::View).await?;
    rbac_guard::require(&mut tx, caller.user_id, project, Perm::ManageGroups).await?;
    if let Change::Assign { profile_ids, .. } = &edit.change {
        for id in profile_ids {
            let id = Uuid::parse_str(id).map_err(|_| ApiError::NotFound)?;
            let perms = rbac_guard::permissions_for_profile(&mut tx, caller.user_id, id).await?;
            if !perms.has(Perm::EditProfile) {
                return Err(ApiError::Denied(Perm::EditProfile));
            }
        }
    }
    audit(&mut tx, &caller, action, Some(project), json!({"count":match &edit.change { Change::Assign{profile_ids,..}=>profile_ids.len(),_=>1 }})).await?;
    let result = snapshot(&mut tx, project).await?;
    tx.commit().await?;
    Ok(Json(result))
}
