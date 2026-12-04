// SPDX-License-Identifier: AGPL-3.0-or-later
//! Project-local group metadata. Profile serialization remains unchanged.
use super::Store;

impl Store {
    pub(super) async fn migrate_profile_groups(&self) -> anyhow::Result<()> {
        // One transaction: an interrupted additive migration never leaves half
        // of the FK/trigger contract installed. No user profile rows are rewritten.
        let mut tx = self.pool.begin().await?;
        sqlx::raw_sql(include_str!("schema.sql"))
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

    async fn fixture() -> (crate::tmp::TempDir, Store) {
        let dir = crate::tmp::TempDir::new("profile-group-schema");
        let store = Store::open_for_tests(&dir.join("store.db")).await.unwrap();
        (dir, store)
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

    #[tokio::test]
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

    #[tokio::test]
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

    #[tokio::test]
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

    #[tokio::test]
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
