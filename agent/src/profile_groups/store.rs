// SPDX-License-Identifier: AGPL-3.0-or-later
//! Project-local group metadata. Profile serialization remains unchanged.
use super::Store;
use fury_shared::profile_groups::{self as groups, Change, Edit, Group, Membership, Snapshot};
use sqlx::{Row, SqliteConnection};

fn scope(project: Option<&str>) -> String {
    project.map_or_else(|| "local".into(), |id| format!("project:{id}"))
}

fn db_error(error: sqlx::Error) -> anyhow::Error {
    if error
        .as_database_error()
        .is_some_and(|e| e.is_unique_violation())
    {
        anyhow::anyhow!("groups.duplicateName")
    } else {
        error.into()
    }
}

pub(super) async fn snapshot(conn: &mut SqliteConnection, scope: &str) -> anyhow::Result<Snapshot> {
    let revision: Option<i64> =
        sqlx::query_scalar("SELECT revision FROM profile_group_scopes WHERE scope_key=?")
            .bind(scope)
            .fetch_optional(&mut *conn)
            .await?;
    let revision = revision.ok_or_else(|| anyhow::anyhow!("groups.missing"))?;
    let groups = sqlx::query("SELECT g.id,g.parent_id,g.name,g.rank,g.revision,g.created_at,(SELECT count(*) FROM profile_group_members m JOIN profiles p ON p.id=m.profile_id WHERE m.group_id=g.id AND p.deleted_at IS NULL) AS profile_count FROM profile_groups g WHERE g.scope_key=? ORDER BY g.rank,g.id")
        .bind(scope).fetch_all(&mut *conn).await?.iter().map(|row| Ok(Group {
            id: row.try_get("id")?, parent_id: row.try_get("parent_id")?, name: row.try_get("name")?, rank: row.try_get("rank")?,
            revision: row.try_get("revision")?, created_at: row.try_get("created_at")?, profile_count: row.try_get("profile_count")?,
        })).collect::<Result<Vec<_>,sqlx::Error>>()?;
    let members = sqlx::query("SELECT m.profile_id,m.group_id,m.rank FROM profile_group_members m JOIN profiles p ON p.id=m.profile_id WHERE m.scope_key=? AND p.deleted_at IS NULL ORDER BY m.rank,m.profile_id")
        .bind(scope).fetch_all(conn).await?.iter().map(|row| Ok(Membership {
            profile_id: row.try_get("profile_id")?, group_id: row.try_get("group_id")?, rank: row.try_get("rank")?,
        })).collect::<Result<Vec<_>,sqlx::Error>>()?;
    Ok(Snapshot {
        revision,
        groups,
        members,
    })
}

impl Store {
    pub async fn profile_groups(&self, project: Option<&str>) -> anyhow::Result<Snapshot> {
        let mut tx = self.pool.begin().await?;
        let result = snapshot(&mut tx, &scope(project)).await?;
        tx.commit().await?;
        Ok(result)
    }

    pub async fn edit_profile_groups(
        &self,
        project: Option<&str>,
        edit: &Edit,
    ) -> anyhow::Result<Snapshot> {
        let mut tx = self.pool.begin().await?;
        let result = self.edit_profile_groups_in(project, edit, &mut tx).await?;
        tx.commit().await?;
        Ok(result)
    }

    pub(super) async fn edit_profile_groups_in(
        &self,
        project: Option<&str>,
        edit: &Edit,
        connection: &mut SqliteConnection,
    ) -> anyhow::Result<Snapshot> {
        edit.validate().map_err(anyhow::Error::msg)?;
        let scope = scope(project);
        // Take SQLite's write reservation before observing any group/member.
        // A second client compares against the committed revision, not a stale
        // read transaction which fails later with SQLITE_BUSY_SNAPSHOT.
        let matched = sqlx::query(
            "UPDATE profile_group_scopes SET revision=revision WHERE scope_key=? AND revision=?",
        )
        .bind(&scope)
        .bind(edit.expected_revision)
        .execute(&mut *connection)
        .await?
        .rows_affected();
        anyhow::ensure!(matched == 1, "groups.changed");
        match &edit.change {
            Change::Assign { profile_ids, .. } | Change::ReorderProfiles { profile_ids, .. } => {
                for id in profile_ids {
                    Self::require_identity_ready_in(connection, id).await?;
                }
            }
            Change::Delete { id } => {
                let ids: Vec<String> = sqlx::query_scalar(
                    "SELECT profile_id FROM profile_group_members WHERE scope_key=? AND group_id=?",
                ).bind(&scope).bind(id).fetch_all(&mut *connection).await?;
                for id in ids {
                    Self::require_identity_ready_in(connection, &id).await?;
                }
            }
            _ => {}
        }
        match &edit.change {
            Change::Create { name, parent_id } => {
                groups::validate_parent(
                    &snapshot(connection, &scope).await?.groups,
                    None,
                    parent_id.as_deref(),
                )
                .map_err(anyhow::Error::msg)?;
                let (name, key) = groups::name(name).map_err(anyhow::Error::msg)?;
                let (count, max): (i64, i64) = sqlx::query_as(
                    "SELECT count(*),COALESCE(max(rank),0) FROM profile_groups WHERE scope_key=?",
                )
                .bind(&scope)
                .fetch_one(&mut *connection)
                .await?;
                anyhow::ensure!(count < groups::MAX_GROUPS, "groups.limit");
                let rank = groups::next_rank(max).map_err(anyhow::Error::msg)?;
                sqlx::query("INSERT INTO profile_groups(id,scope_key,name,name_key,rank,created_at,parent_id) VALUES (?,?,?,?,?,?,?)")
                    .bind(uuid::Uuid::now_v7().to_string()).bind(&scope).bind(name).bind(key).bind(rank)
                    .bind(super::now()).bind(parent_id).execute(&mut *connection).await.map_err(db_error)?;
            }
            Change::Rename { id, name } => {
                let (name, key) = groups::name(name).map_err(anyhow::Error::msg)?;
                let changed = sqlx::query("UPDATE profile_groups SET name=?,name_key=?,revision=revision+1 WHERE id=? AND scope_key=?")
                    .bind(name).bind(key).bind(id).bind(&scope).execute(&mut *connection).await.map_err(db_error)?.rows_affected();
                anyhow::ensure!(changed == 1, "groups.missing");
            }
            Change::MoveGroup { id, parent_id } => {
                let current = snapshot(connection, &scope).await?;
                groups::validate_parent(&current.groups, Some(id), parent_id.as_deref())
                    .map_err(anyhow::Error::msg)?;
                if current
                    .groups
                    .iter()
                    .any(|group| group.id == *id && group.parent_id != *parent_id)
                {
                    let max = current
                        .groups
                        .iter()
                        .filter(|group| group.parent_id == *parent_id)
                        .map(|group| group.rank)
                        .max()
                        .unwrap_or(0);
                    let rank = groups::next_rank(max).map_err(anyhow::Error::msg)?;
                    anyhow::ensure!(sqlx::query("UPDATE profile_groups SET parent_id=?,rank=?,revision=revision+1 WHERE id=? AND scope_key=?")
                        .bind(parent_id).bind(rank).bind(id).bind(&scope).execute(&mut *connection).await?.rows_affected()==1,"groups.changed");
                }
            }
            Change::Delete { id } => {
                let changed = sqlx::query("DELETE FROM profile_groups WHERE id=? AND scope_key=?")
                    .bind(id)
                    .bind(&scope)
                    .execute(&mut *connection)
                    .await?
                    .rows_affected();
                anyhow::ensure!(changed == 1, "groups.missing");
            }
            Change::Assign {
                profile_ids,
                group_id,
            } => {
                if let Some(id) = group_id {
                    let exists: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM profile_groups WHERE id=? AND scope_key=?)",
                    )
                    .bind(id)
                    .bind(&scope)
                    .fetch_one(&mut *connection)
                    .await?;
                    anyhow::ensure!(exists, "groups.scopeMismatch");
                }
                let mut current = Vec::with_capacity(profile_ids.len());
                for id in profile_ids {
                    let row: Option<(Option<String>,)> = sqlx::query_as("SELECT m.group_id FROM profile_group_members m JOIN profiles p ON p.id=m.profile_id WHERE m.profile_id=? AND m.scope_key=? AND p.deleted_at IS NULL")
                        .bind(id).bind(&scope).fetch_optional(&mut *connection).await?;
                    current.push((
                        id,
                        row.ok_or_else(|| anyhow::anyhow!("groups.scopeMismatch"))?
                            .0,
                    ));
                }
                let mut rank: i64 = sqlx::query_scalar("SELECT COALESCE(max(rank),0) FROM profile_group_members WHERE scope_key=? AND group_id IS ?")
                    .bind(&scope).bind(group_id).fetch_one(&mut *connection).await?;
                for (id, old) in current {
                    if old == *group_id {
                        continue;
                    }
                    rank = groups::next_rank(rank).map_err(anyhow::Error::msg)?;
                    sqlx::query("UPDATE profile_group_members SET group_id=?,rank=? WHERE profile_id=? AND scope_key=?")
                        .bind(group_id).bind(rank).bind(id).bind(&scope).execute(&mut *connection).await?;
                }
            }
            Change::ReorderGroup {
                id,
                previous_id,
                next_id,
            } => {
                let current = snapshot(connection, &scope).await?;
                let parent = current
                    .groups
                    .iter()
                    .find(|group| group.id == *id)
                    .ok_or_else(|| anyhow::anyhow!("groups.missing"))?
                    .parent_id
                    .clone();
                let items = current
                    .groups
                    .into_iter()
                    .filter(|group| group.parent_id == parent)
                    .map(|g| groups::Ranked {
                        id: g.id,
                        rank: g.rank,
                    })
                    .collect();
                let plan = groups::rank_plan(
                    items,
                    std::slice::from_ref(id),
                    previous_id.as_deref(),
                    next_id.as_deref(),
                )
                .map_err(anyhow::Error::msg)?;
                for row in plan {
                    anyhow::ensure!(sqlx::query("UPDATE profile_groups SET rank=?,revision=revision+1 WHERE id=? AND scope_key=?")
                        .bind(row.rank).bind(row.id).bind(&scope).execute(&mut *connection).await?.rows_affected()==1,"groups.changed");
                }
            }
            Change::ReorderProfiles {
                profile_ids,
                group_id,
                previous_id,
                next_id,
            } => {
                let current = snapshot(connection, &scope).await?;
                let items = current
                    .members
                    .into_iter()
                    .filter(|m| m.group_id == *group_id)
                    .map(|m| groups::Ranked {
                        id: m.profile_id,
                        rank: m.rank,
                    })
                    .collect();
                let plan = groups::rank_plan(
                    items,
                    profile_ids,
                    previous_id.as_deref(),
                    next_id.as_deref(),
                )
                .map_err(anyhow::Error::msg)?;
                for row in plan {
                    anyhow::ensure!(sqlx::query("UPDATE profile_group_members SET rank=? WHERE profile_id=? AND scope_key=? AND group_id IS ?")
                        .bind(row.rank).bind(row.id).bind(&scope).bind(group_id).execute(&mut *connection).await?.rows_affected()==1,"groups.changed");
                }
            }
        }
        let result = snapshot(connection, &scope).await?;
        Ok(result)
    }

    pub(super) async fn migrate_profile_groups(&self) -> anyhow::Result<()> {
        // One transaction: an interrupted additive migration never leaves half
        // of the FK/trigger contract installed. No user profile rows are rewritten.
        let mut tx = self.pool.begin().await?;
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&mut *tx)
            .await?;
        let has_parent: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pragma_table_info('profile_groups') WHERE name='parent_id'",
        )
        .fetch_one(&mut *tx)
        .await?;
        if has_parent == 0 {
            sqlx::query("ALTER TABLE profile_groups ADD COLUMN parent_id TEXT REFERENCES profile_groups(id) ON DELETE SET NULL").execute(&mut *tx).await?;
        }
        sqlx::raw_sql(include_str!("tree.sql"))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Row;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn flat_database_upgrade_preserves_scope_ranks_revisions_and_members() {
        let (dir, store) = fixture().await;
        let project = store
            .create_project("Existing flat project", "Kept")
            .await
            .unwrap();
        add_profile(&store, "legacy-profile", Some(&project), "Legacy profile").await;
        add_group(&store, "legacy-group", &project).await;
        let before = store.profile_groups(Some(&project)).await.unwrap();
        let before = store
            .edit_profile_groups(
                Some(&project),
                &Edit {
                    expected_revision: before.revision,
                    change: Change::Assign {
                        profile_ids: vec!["legacy-profile".into()],
                        group_id: Some("legacy-group".into()),
                    },
                },
            )
            .await
            .unwrap();
        // Recreate only the previous flat schema in this disposable database.
        // Real installations never run a downgrade while opening the store.
        sqlx::raw_sql("DROP TRIGGER profile_group_parent_insert; DROP TRIGGER profile_group_parent_update; DROP INDEX profile_groups_parent_order; ALTER TABLE profile_groups DROP COLUMN parent_id;")
            .execute(&store.pool).await.unwrap();
        store.migrate_profile_groups().await.unwrap();
        assert_eq!(
            store.profile_groups(Some(&project)).await.unwrap(),
            before,
            "An additive upgrade must not rewrite existing rows, ranks or revisions"
        );
        let after = store
            .edit_profile_groups(
                Some(&project),
                &Edit {
                    expected_revision: before.revision,
                    change: Change::Create {
                        name: "New child".into(),
                        parent_id: Some("legacy-group".into()),
                    },
                },
            )
            .await
            .unwrap();
        let child = after
            .groups
            .iter()
            .find(|group| group.name == "New child")
            .unwrap();
        sqlx::query("UPDATE profile_groups SET name='Old client rename' WHERE id=?")
            .bind(&child.id)
            .execute(&store.pool)
            .await
            .unwrap();
        let parent: Option<String> =
            sqlx::query_scalar("SELECT parent_id FROM profile_groups WHERE id=?")
                .bind(&child.id)
                .fetch_one(&store.pool)
                .await
                .unwrap();
        assert_eq!(parent.as_deref(), Some("legacy-group"));
        let flat: Vec<(String, String, i64)> =
            sqlx::query_as("SELECT id,name,rank FROM profile_groups ORDER BY rank,id")
                .fetch_all(&store.pool)
                .await
                .unwrap();
        assert_eq!(
            flat.len(),
            2,
            "Old field-only reads remain valid without flattening writes"
        );
        finish_fixture(dir, vec![store]).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nested_groups_guard_scope_cycle_depth_and_keep_legacy_rows_and_members() {
        let (dir, store) = fixture().await;
        let project = store.create_project("Tree", "").await.unwrap();
        let foreign = store.create_project("Other", "").await.unwrap();
        add_profile(&store, "tree-profile", Some(&project), "Kept").await;
        add_group(&store, "foreign", &foreign).await;
        let mut snapshot = store.profile_groups(Some(&project)).await.unwrap();
        let mut path = Vec::new();
        for level in 0..5 {
            let before: std::collections::HashSet<_> =
                snapshot.groups.iter().map(|g| g.id.clone()).collect();
            snapshot = store
                .edit_profile_groups(
                    Some(&project),
                    &Edit {
                        expected_revision: snapshot.revision,
                        change: Change::Create {
                            name: format!("Level {level}"),
                            parent_id: path.last().cloned(),
                        },
                    },
                )
                .await
                .unwrap();
            path.push(
                snapshot
                    .groups
                    .iter()
                    .find(|g| !before.contains(&g.id))
                    .unwrap()
                    .id
                    .clone(),
            );
        }
        let original: (String, i64) =
            sqlx::query_as("SELECT name,fp_seed FROM profiles WHERE id='tree-profile'")
                .fetch_one(&store.pool)
                .await
                .unwrap();
        snapshot = store
            .edit_profile_groups(
                Some(&project),
                &Edit {
                    expected_revision: snapshot.revision,
                    change: Change::Assign {
                        profile_ids: vec!["tree-profile".into()],
                        group_id: Some(path[4].clone()),
                    },
                },
            )
            .await
            .unwrap();
        for (id, parent, code) in [
            (&path[0], Some(path[4].clone()), "groups.cycle"),
            (&path[0], Some("foreign".into()), "groups.scopeMismatch"),
        ] {
            let problem = store
                .edit_profile_groups(
                    Some(&project),
                    &Edit {
                        expected_revision: snapshot.revision,
                        change: Change::MoveGroup {
                            id: id.clone(),
                            parent_id: parent,
                        },
                    },
                )
                .await
                .unwrap_err();
            assert_eq!(problem.to_string(), code);
            assert_eq!(
                store.profile_groups(Some(&project)).await.unwrap(),
                snapshot
            );
        }
        assert!(store
            .edit_profile_groups(
                Some(&project),
                &Edit {
                    expected_revision: snapshot.revision,
                    change: Change::Create {
                        name: "Too deep".into(),
                        parent_id: Some(path[4].clone())
                    }
                }
            )
            .await
            .is_err());
        assert!(
            sqlx::query("UPDATE profile_groups SET parent_id=? WHERE id=?")
                .bind(&path[4])
                .bind(&path[0])
                .execute(&store.pool)
                .await
                .is_err()
        );
        assert!(
            sqlx::query("UPDATE profile_groups SET parent_id='foreign' WHERE id=?")
                .bind(&path[0])
                .execute(&store.pool)
                .await
                .is_err()
        );
        let old=serde_json::from_value::<Edit>(serde_json::json!({"expected_revision":snapshot.revision,"change":{"action":"rename","id":path[4],"name":"Legacy rename"}})).unwrap();
        snapshot = store
            .edit_profile_groups(Some(&project), &old)
            .await
            .unwrap();
        assert_eq!(
            snapshot
                .groups
                .iter()
                .find(|g| g.id == path[4])
                .unwrap()
                .parent_id
                .as_ref(),
            Some(&path[3])
        );
        store.migrate_profile_groups().await.unwrap();
        assert_eq!(
            store.profile_groups(Some(&project)).await.unwrap(),
            snapshot,
            "Reopening does not rewrite edges or ranks"
        );
        snapshot = store
            .edit_profile_groups(
                Some(&project),
                &Edit {
                    expected_revision: snapshot.revision,
                    change: Change::Delete {
                        id: path[3].clone(),
                    },
                },
            )
            .await
            .unwrap();
        assert_eq!(
            snapshot
                .groups
                .iter()
                .find(|g| g.id == path[4])
                .unwrap()
                .parent_id,
            None,
            "Child promoted, never cascaded"
        );
        assert_eq!(snapshot.members[0].group_id.as_ref(), Some(&path[4]));
        assert_eq!(
            sqlx::query_as::<_, (String, i64)>(
                "SELECT name,fp_seed FROM profiles WHERE id='tree-profile'"
            )
            .fetch_one(&store.pool)
            .await
            .unwrap(),
            original
        );
        finish_fixture(dir, vec![store]).await;
    }

    struct Fixture {
        dir: Option<crate::tmp::TempDir>,
        pool: sqlx::SqlitePool,
    }
    impl std::ops::Deref for Fixture {
        type Target = std::path::Path;
        fn deref(&self) -> &Self::Target {
            self.dir.as_deref().unwrap()
        }
    }
    impl Fixture {
        async fn close(mut self) {
            self.pool.close().await;
            if let Some(dir) = self.dir.take() {
                dir.close().await;
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Some(dir) = self.dir.take() {
                // Tuple bindings can unwind the directory before the Store.
                // Close the actual pool even while another Store clone lives,
                // allowing its async workers to finish before deleting files.
                tokio::task::block_in_place(|| {
                    tokio::runtime::Handle::current().block_on(self.pool.close());
                    drop(dir);
                });
            }
        }
    }

    async fn fixture() -> (Fixture, Store) {
        let dir = crate::tmp::TempDir::new("profile-group-schema");
        let store = Store::open_for_tests(&dir.join("store.db")).await.unwrap();
        (
            Fixture {
                dir: Some(dir),
                pool: store.pool.clone(),
            },
            store,
        )
    }
    async fn add_profile(store: &Store, id: &str, project: Option<&str>, name: &str) {
        sqlx::query("INSERT INTO profiles(id,project_id,name,persona_id,fp_seed,created_at) VALUES (?,?,?,'fixture',701,'2026-01-01T00:00:00Z')")
            .bind(id).bind(project).bind(name).execute(&store.pool).await.unwrap();
    }
    async fn add_group(store: &Store, id: &str, project: &str) {
        sqlx::query("INSERT INTO profile_groups(id,scope_key,name,name_key,rank,created_at) VALUES (?,?,?,?,1024,'2026-01-01T00:00:00Z')")
            .bind(id).bind(format!("project:{project}")).bind(id).bind(id).execute(&store.pool).await.unwrap();
    }
    async fn scope_revision(store: &Store, scope: &str) -> i64 {
        sqlx::query_scalar("SELECT revision FROM profile_group_scopes WHERE scope_key=?")
            .bind(scope)
            .fetch_one(&store.pool)
            .await
            .unwrap()
    }

    async fn finish_fixture(dir: Fixture, stores: Vec<Store>) {
        let path = dir.to_path_buf();
        for store in stores {
            store.pool.close().await;
            drop(store);
        }
        dir.close().await;
        assert!(
            !path.exists(),
            "Finished fixture leaves no database directory"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn group_crud_membership_is_atomic_scoped_and_preserves_profiles() {
        let (dir, store) = fixture().await;
        let a = store.create_project("A", "").await.unwrap();
        let b = store.create_project("B", "").await.unwrap();
        add_profile(&store, "one", Some(&a), "One").await;
        add_profile(&store, "two", Some(&a), "Two").await;
        add_profile(&store, "foreign", Some(&b), "Foreign").await;
        add_profile(&store, "local", None, "Local").await;
        let before: Vec<(String, String, i64)> =
            sqlx::query_as("SELECT id,name,fp_seed FROM profiles ORDER BY id")
                .fetch_all(&store.pool)
                .await
                .unwrap();
        let initial = store.profile_groups(Some(&a)).await.unwrap();
        let created = store
            .edit_profile_groups(
                Some(&a),
                &Edit {
                    expected_revision: initial.revision,
                    change: Change::Create {
                        parent_id: None,
                        name: "  US   运营 ".into(),
                    },
                },
            )
            .await
            .unwrap();
        let group = created.groups[0].id.clone();
        assert_eq!(created.groups[0].name, "US 运营");
        let duplicate = store
            .edit_profile_groups(
                Some(&a),
                &Edit {
                    expected_revision: created.revision,
                    change: Change::Create {
                        parent_id: None,
                        name: "us 运营".into(),
                    },
                },
            )
            .await
            .unwrap_err();
        assert_eq!(duplicate.to_string(), "groups.duplicateName");
        let mixed = Edit {
            expected_revision: created.revision,
            change: Change::Assign {
                profile_ids: vec!["one".into(), "foreign".into()],
                group_id: Some(group.clone()),
            },
        };
        assert!(store.edit_profile_groups(Some(&a), &mixed).await.is_err());
        assert_eq!(
            store.profile_groups(Some(&a)).await.unwrap(),
            created,
            "Rejected batches change neither revision nor membership"
        );
        let assigned = store
            .edit_profile_groups(
                Some(&a),
                &Edit {
                    expected_revision: created.revision,
                    change: Change::Assign {
                        profile_ids: vec!["two".into(), "one".into()],
                        group_id: Some(group.clone()),
                    },
                },
            )
            .await
            .unwrap();
        assert_eq!(assigned.groups[0].profile_count, 2);
        assert!(assigned
            .members
            .iter()
            .all(|m| m.group_id.as_ref() == Some(&group)));
        assert!(assigned.members[0].rank < assigned.members[1].rank);
        assert!(store
            .edit_profile_groups(
                Some(&b),
                &Edit {
                    expected_revision: store.profile_groups(Some(&b)).await.unwrap().revision,
                    change: Change::Delete { id: group.clone() }
                }
            )
            .await
            .is_err());
        let renamed = store
            .edit_profile_groups(
                Some(&a),
                &Edit {
                    expected_revision: assigned.revision,
                    change: Change::Rename {
                        id: group.clone(),
                        name: "日常账号".into(),
                    },
                },
            )
            .await
            .unwrap();
        assert_eq!(
            renamed.members, assigned.members,
            "Renaming never rewrites environment ranks"
        );
        assert!(store
            .edit_profile_groups(
                Some(&a),
                &Edit {
                    expected_revision: assigned.revision,
                    change: Change::Delete { id: group.clone() }
                }
            )
            .await
            .is_err());
        let deleted = store
            .edit_profile_groups(
                Some(&a),
                &Edit {
                    expected_revision: renamed.revision,
                    change: Change::Delete { id: group },
                },
            )
            .await
            .unwrap();
        assert!(deleted.groups.is_empty());
        assert!(deleted.members.iter().all(|m| m.group_id.is_none()));
        assert_eq!(deleted.members.len(), 2);
        let after: Vec<(String, String, i64)> =
            sqlx::query_as("SELECT id,name,fp_seed FROM profiles ORDER BY id")
                .fetch_all(&store.pool)
                .await
                .unwrap();
        assert_eq!(
            before, after,
            "Group CRUD leaves browser identity/profile fields untouched"
        );
        assert_eq!(store.profile_groups(None).await.unwrap().members.len(), 1);
        finish_fixture(dir, vec![store]).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn group_edits_have_one_revision_winner_and_persist_across_reopen() {
        let (dir, store) = fixture().await;
        let start = store.profile_groups(None).await.unwrap();
        let edit = Edit {
            expected_revision: start.revision,
            change: Change::Create {
                name: "one".into(),
                parent_id: None,
            },
        };
        let second = Store::open_for_tests(&dir.join("store.db")).await.unwrap();
        let (a, b) = tokio::join!(
            store.edit_profile_groups(None, &edit),
            second.edit_profile_groups(None, &edit)
        );
        assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|v| **v).count(), 1);
        assert_eq!(store.profile_groups(None).await.unwrap().groups.len(), 1);
        assert_eq!(
            store.profile_groups(None).await.unwrap(),
            second.profile_groups(None).await.unwrap()
        );
        finish_fixture(dir, vec![store, second]).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn neighbour_reorder_is_persistent_and_never_changes_membership_or_profiles() {
        let (dir, store) = fixture().await;
        for id in ["one", "two", "three"] {
            add_profile(&store, id, None, id).await;
        }
        let current = store.profile_groups(None).await.unwrap();
        let reordered = store
            .edit_profile_groups(
                None,
                &Edit {
                    expected_revision: current.revision,
                    change: Change::ReorderProfiles {
                        profile_ids: vec!["three".into()],
                        group_id: None,
                        previous_id: Some("one".into()),
                        next_id: Some("two".into()),
                    },
                },
            )
            .await
            .unwrap();
        assert_eq!(
            reordered
                .members
                .iter()
                .map(|m| m.profile_id.as_str())
                .collect::<Vec<_>>(),
            vec!["one", "three", "two"]
        );
        assert!(reordered.members.iter().all(|m| m.group_id.is_none()));
        let stale = Edit {
            expected_revision: current.revision,
            change: Change::ReorderProfiles {
                profile_ids: vec!["two".into()],
                group_id: None,
                previous_id: None,
                next_id: Some("one".into()),
            },
        };
        assert_eq!(
            store
                .edit_profile_groups(None, &stale)
                .await
                .unwrap_err()
                .to_string(),
            "groups.changed"
        );
        let gap = Edit {
            expected_revision: reordered.revision,
            change: Change::ReorderProfiles {
                profile_ids: vec!["two".into()],
                group_id: None,
                previous_id: Some("one".into()),
                next_id: None,
            },
        };
        assert!(
            store.edit_profile_groups(None, &gap).await.is_err(),
            "Hidden middle rows never become a guessed destination"
        );
        assert_eq!(store.profile_groups(None).await.unwrap(), reordered);
        let second = Store::open_for_tests(&dir.join("store.db")).await.unwrap();
        let edit = Edit {
            expected_revision: reordered.revision,
            change: Change::ReorderProfiles {
                profile_ids: vec!["two".into()],
                group_id: None,
                previous_id: None,
                next_id: Some("one".into()),
            },
        };
        let (a, b) = tokio::join!(
            store.edit_profile_groups(None, &edit),
            second.edit_profile_groups(None, &edit)
        );
        assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|ok| **ok).count(), 1);
        assert_eq!(
            store.profile_groups(None).await.unwrap(),
            second.profile_groups(None).await.unwrap()
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM profiles WHERE fp_seed=701")
                .fetch_one(&store.pool)
                .await
                .unwrap(),
            3
        );
        finish_fixture(dir, vec![store, second]).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn group_visibility_and_noop_moves_do_not_resurrect_membership() {
        let (dir, store) = fixture().await;
        add_profile(&store, "one", None, "One").await;
        let start = store.profile_groups(None).await.unwrap();
        let group = store
            .edit_profile_groups(
                None,
                &Edit {
                    expected_revision: start.revision,
                    change: Change::Create {
                        name: "one".into(),
                        parent_id: None,
                    },
                },
            )
            .await
            .unwrap();
        let assigned = store
            .edit_profile_groups(
                None,
                &Edit {
                    expected_revision: group.revision,
                    change: Change::Assign {
                        profile_ids: vec!["one".into()],
                        group_id: Some(group.groups[0].id.clone()),
                    },
                },
            )
            .await
            .unwrap();
        let same = store
            .edit_profile_groups(
                None,
                &Edit {
                    expected_revision: assigned.revision,
                    change: Change::Assign {
                        profile_ids: vec!["one".into()],
                        group_id: Some(group.groups[0].id.clone()),
                    },
                },
            )
            .await
            .unwrap();
        assert_eq!(assigned, same, "Same-group moves are real no-ops");
        sqlx::query("UPDATE profiles SET deleted_at=1 WHERE id='one'")
            .execute(&store.pool)
            .await
            .unwrap();
        let hidden = store.profile_groups(None).await.unwrap();
        assert_eq!(hidden.groups[0].profile_count, 0);
        assert!(hidden.members.is_empty());
        assert!(hidden.revision > same.revision);
        assert!(store
            .edit_profile_groups(
                None,
                &Edit {
                    expected_revision: hidden.revision,
                    change: Change::Assign {
                        profile_ids: vec!["one".into()],
                        group_id: None
                    }
                }
            )
            .await
            .is_err());
        finish_fixture(dir, vec![store]).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failed_and_repeated_group_fixtures_release_their_sqlite_handles() {
        // A panic must also leave a runtime worker available for SQLx's async
        // shutdown while TempDir's synchronous fallback waits for file handles.
        let path = std::sync::Arc::new(std::sync::Mutex::new(None));
        let slot = path.clone();
        let failed = tokio::spawn(async move {
            let (dir, _store) = fixture().await;
            *slot.lock().unwrap() = Some(dir.to_path_buf());
            panic!("fixture cleanup failure probe");
        })
        .await
        .unwrap_err();
        assert!(failed.is_panic());
        let path = path.lock().unwrap().clone().unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while path.exists() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("Failed fixture must reclaim its directory");
        for _ in 0..2 {
            let (dir, store) = fixture().await;
            finish_fixture(dir, vec![store]).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn old_client_profile_writes_preserve_metadata_and_project_moves_detach() {
        let (dir, store) = fixture().await;
        let a = store.create_project("A", "").await.unwrap();
        let b = store.create_project("B", "").await.unwrap();
        add_profile(&store, "p1", Some(&a), "Profile").await;
        add_group(&store, "g1", &a).await;
        sqlx::query(
            "UPDATE profile_group_members SET group_id='g1',rank=4096 WHERE profile_id='p1'",
        )
        .execute(&store.pool)
        .await
        .unwrap();
        let before = scope_revision(&store, &format!("project:{a}")).await;
        // The old client's known fields only: no new group field is carried.
        sqlx::query("UPDATE profiles SET name='Renamed',notes='Kept login',fp_seed=702,project_id=? WHERE id='p1'")
            .bind(&a).execute(&store.pool).await.unwrap();
        let metadata =
            sqlx::query("SELECT group_id,rank FROM profile_group_members WHERE profile_id='p1'")
                .fetch_one(&store.pool)
                .await
                .unwrap();
        assert_eq!(metadata.get::<String, _>("group_id"), "g1");
        assert_eq!(metadata.get::<i64, _>("rank"), 4096);
        assert_eq!(
            scope_revision(&store, &format!("project:{a}")).await,
            before
        );
        sqlx::query("UPDATE profiles SET project_id=? WHERE id='p1'")
            .bind(&b)
            .execute(&store.pool)
            .await
            .unwrap();
        let moved = sqlx::query(
            "SELECT group_id,scope_key FROM profile_group_members WHERE profile_id='p1'",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(moved.get::<Option<String>, _>("group_id"), None);
        assert_eq!(moved.get::<String, _>("scope_key"), format!("project:{b}"));
        sqlx::query("UPDATE profiles SET project_id=? WHERE id='p1'")
            .bind(&a)
            .execute(&store.pool)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, Option<String>>(
                "SELECT group_id FROM profile_group_members WHERE profile_id='p1'"
            )
            .fetch_one(&store.pool)
            .await
            .unwrap(),
            None,
            "Moving back never resurrects old membership"
        );
        assert!(scope_revision(&store, &format!("project:{a}")).await > before);
        store.close_for_tests().await;
        dir.close().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn group_deletion_keeps_profiles_and_rejects_cross_scope_links() {
        let (dir, store) = fixture().await;
        let a = store.create_project("A", "").await.unwrap();
        let b = store.create_project("B", "").await.unwrap();
        add_profile(&store, "p1", Some(&a), "Profile").await;
        add_profile(&store, "solo", None, "Solo").await;
        add_group(&store, "ga", &a).await;
        add_group(&store, "gb", &b).await;
        assert!(sqlx::query(
            "UPDATE profile_group_members SET group_id='gb' WHERE profile_id='p1'"
        )
        .execute(&store.pool)
        .await
        .is_err());
        assert!(sqlx::query(
            "UPDATE profile_group_members SET group_id='ga' WHERE profile_id='solo'"
        )
        .execute(&store.pool)
        .await
        .is_err());
        assert!(
            sqlx::query("UPDATE profile_groups SET scope_key=? WHERE id='ga'")
                .bind(format!("project:{b}"))
                .execute(&store.pool)
                .await
                .is_err()
        );
        sqlx::query("UPDATE profile_group_members SET group_id='ga' WHERE profile_id='p1'")
            .execute(&store.pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM profile_groups WHERE id='ga'")
            .execute(&store.pool)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM profiles")
                .fetch_one(&store.pool)
                .await
                .unwrap(),
            2
        );
        assert_eq!(
            sqlx::query_scalar::<_, Option<String>>(
                "SELECT group_id FROM profile_group_members WHERE profile_id='p1'"
            )
            .fetch_one(&store.pool)
            .await
            .unwrap(),
            None
        );
        store.delete_project(&a).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT scope_key FROM profile_group_members WHERE profile_id='p1'"
            )
            .fetch_one(&store.pool)
            .await
            .unwrap(),
            "local"
        );
        assert!(sqlx::query("INSERT INTO profile_groups(id,scope_key,name,name_key,rank,created_at) VALUES ('dup',?,'gb','gb',1,'now')")
            .bind(format!("project:{b}")).execute(&store.pool).await.is_err());
        store.close_for_tests().await;
        dir.close().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn additive_migration_is_atomic_idempotent_and_leaves_legacy_rows_untouched() {
        let (dir, store) = fixture().await;
        add_profile(&store, "p2", None, "Same").await;
        add_profile(&store, "p1", None, "Same").await;
        // Simulate a database predating this feature, retaining exactly the old rows.
        let triggers: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type='trigger' AND name LIKE 'profile_group%'",
        )
        .fetch_all(&store.pool)
        .await
        .unwrap();
        for trigger in triggers {
            assert!(trigger
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_'));
            // Identifiers come only from this isolated schema and are allowlisted.
            sqlx::query(sqlx::AssertSqlSafe(format!("DROP TRIGGER {trigger}")))
                .execute(&store.pool)
                .await
                .unwrap();
        }
        sqlx::raw_sql("DROP TABLE profile_group_members; DROP TABLE profile_groups; DROP TABLE profile_group_scopes;").execute(&store.pool).await.unwrap();
        let rows: Vec<(String, String, i64)> =
            sqlx::query_as("SELECT id,name,fp_seed FROM profiles ORDER BY id")
                .fetch_all(&store.pool)
                .await
                .unwrap();
        // Rollback an uncommitted migration before applying it normally.
        let mut tx = store.pool.begin().await.unwrap();
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='profile_groups'"
            )
            .fetch_one(&store.pool)
            .await
            .unwrap(),
            0
        );
        store.migrate_profile_groups().await.unwrap();
        let ranks: Vec<(String, i64)> =
            sqlx::query_as("SELECT profile_id,rank FROM profile_group_members ORDER BY rank")
                .fetch_all(&store.pool)
                .await
                .unwrap();
        assert_eq!(ranks, vec![("p1".into(), 1024), ("p2".into(), 2048)]);
        sqlx::query("UPDATE profile_group_members SET rank=8192 WHERE profile_id='p1'")
            .execute(&store.pool)
            .await
            .unwrap();
        store.migrate_profile_groups().await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT rank FROM profile_group_members WHERE profile_id='p1'"
            )
            .fetch_one(&store.pool)
            .await
            .unwrap(),
            8192
        );
        assert_eq!(
            sqlx::query_as::<_, (String, String, i64)>(
                "SELECT id,name,fp_seed FROM profiles ORDER BY id"
            )
            .fetch_all(&store.pool)
            .await
            .unwrap(),
            rows
        );
        store.close_for_tests().await;
        dir.close().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn independent_connections_share_one_cas_and_trash_keeps_the_assignment() {
        let (dir, store) = fixture().await;
        let project = store.create_project("A", "").await.unwrap();
        add_profile(&store, "p1", Some(&project), "Profile").await;
        add_group(&store, "g1", &project).await;
        sqlx::query("UPDATE profile_group_members SET group_id='g1' WHERE profile_id='p1'")
            .execute(&store.pool)
            .await
            .unwrap();
        let key = format!("project:{project}");
        let version = scope_revision(&store, &key).await;
        let write = || async {
            sqlx::query("UPDATE profile_group_scopes SET revision=revision+1 WHERE scope_key=? AND revision=?")
                .bind(&key).bind(version).execute(&store.pool).await.unwrap().rows_affected()
        };
        let (a, b) = tokio::join!(write(), write());
        assert_eq!(a + b, 1, "Exactly one CAS write wins");
        sqlx::query("UPDATE profiles SET deleted_at='2026-12-05' WHERE id='p1'")
            .execute(&store.pool)
            .await
            .unwrap();
        assert!(scope_revision(&store, &key).await > version + 1);
        sqlx::query("UPDATE profiles SET deleted_at=NULL WHERE id='p1'")
            .execute(&store.pool)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT group_id FROM profile_group_members WHERE profile_id='p1'"
            )
            .fetch_one(&store.pool)
            .await
            .unwrap(),
            "g1"
        );
        store.close_for_tests().await;
        dir.close().await;
    }
}
