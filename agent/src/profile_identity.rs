// SPDX-License-Identifier: AGPL-3.0-or-later
//! SQLite identity plans, receipts and the durable browser-data reset barrier.
#[path = "profile_identity/reset.rs"]
mod reset;
use super::{Profile, Store};
use fury_shared::{
    persona::seed,
    profile_identity::{self as identity, Confirm, Mode, Prepare, Receipt, Record, Snapshot},
};
use sqlx::{Row, SqliteConnection};

async fn snapshot(conn: &mut SqliteConnection, id: &str) -> anyhow::Result<Snapshot> {
    let row=sqlx::query(r#"SELECT f.fp_seed,f.persona_id,f.overrides,f.identity_revision,
        json_object('id',f.id,'project_id',f.project_id,'name',f.name,'notes',f.notes,'tags',json(f.tags),
        'status',f.status,'blocklists',json(f.blocklists),'proxy_id',f.proxy_id,'proxy_pool_id',b.pool_id,
        'timezone',f.timezone,'languages',CASE WHEN f.languages IS NULL THEN NULL ELSE json(f.languages) END,
        'start_urls',json(f.start_urls),'allow_no_proxy',json(CASE WHEN f.allow_no_proxy THEN 'true' ELSE 'false' END),
        'group_id',m.group_id) AS settings
        FROM profiles f LEFT JOIN profile_proxy_pools b ON b.profile_id=f.id
        LEFT JOIN profile_group_members m ON m.profile_id=f.id
        WHERE f.id=? AND f.deleted_at IS NULL"#).bind(id).fetch_optional(conn).await?.ok_or_else(||anyhow::anyhow!("identity.missing"))?;
    Ok(Snapshot {
        seed: seed::to_hex(row.try_get::<i64, _>("fp_seed")? as u64),
        persona_id: row.try_get("persona_id")?,
        overrides: serde_json::from_str(row.try_get::<&str, _>("overrides")?)?,
        revision: row.try_get("identity_revision")?,
        settings: serde_json::from_str(row.try_get::<&str, _>("settings")?)?,
    })
}

async fn record(conn: &mut SqliteConnection, id: &str, operation: &str) -> anyhow::Result<Record> {
    let data: Option<String> = sqlx::query_scalar(
        "SELECT record FROM profile_identity_operations WHERE profile_id=? AND id=?",
    )
    .bind(id)
    .bind(operation)
    .fetch_optional(conn)
    .await?;
    serde_json::from_str(&data.ok_or_else(|| anyhow::anyhow!("identity.missing"))?)
        .map_err(Into::into)
}

async fn next_order(conn: &mut SqliteConnection, id: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(max(operation_order),0)+1 FROM profile_identity_operations WHERE profile_id=?").bind(id).fetch_one(conn).await?)
}

async fn require_idle_lease(conn: &mut SqliteConnection, id: &str) -> anyhow::Result<()> {
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM proxy_leases WHERE profile_id=? AND state IN ('reserved','active','recovery_required')")
        .bind(id).fetch_one(conn).await?;
    anyhow::ensure!(count == 0, "identity.running");
    Ok(())
}

async fn save(conn: &mut SqliteConnection, id: &str, value: &Record) -> anyhow::Result<()> {
    let order = next_order(conn, id).await?;
    sqlx::query(
        "UPDATE profile_identity_operations SET record=?,operation_order=? WHERE id=? AND profile_id=?",
    )
    .bind(serde_json::to_string(value)?)
    .bind(order)
    .bind(&value.plan.operation_id)
    .bind(id)
    .execute(&mut *conn)
    .await?;
    // Keep the newest twenty verified recovery points, plus unexpired previews.
    sqlx::query("DELETE FROM profile_identity_operations WHERE profile_id=? AND json_extract(record,'$.result') IS NOT NULL AND id NOT IN (SELECT id FROM profile_identity_operations WHERE profile_id=? AND json_extract(record,'$.result') IS NOT NULL ORDER BY operation_order DESC,id DESC LIMIT 20)")
        .bind(id).bind(id).execute(conn).await?;
    Ok(())
}

impl Store {
    pub(super) async fn migrate_profile_identity(&self) -> anyhow::Result<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let has = sqlx::query("PRAGMA table_info(profiles)")
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .any(|r| r.get::<String, _>("name") == "identity_revision");
        if !has {
            sqlx::query(
                "ALTER TABLE profiles ADD COLUMN identity_revision INTEGER NOT NULL DEFAULT 0",
            )
            .execute(&mut *tx)
            .await?;
        }
        sqlx::raw_sql(r#"
            CREATE TABLE IF NOT EXISTS profile_identity_operations (
                id TEXT PRIMARY KEY,profile_id TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
                operation_order INTEGER NOT NULL,record TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS profile_identity_order ON profile_identity_operations(profile_id,operation_order,id);
            CREATE TRIGGER IF NOT EXISTS profile_identity_revision
            AFTER UPDATE OF name,notes,tags,status,blocklists,persona_id,fp_seed,proxy_id,project_id,timezone,languages,start_urls,allow_no_proxy,overrides,deleted_at ON profiles
            BEGIN UPDATE profiles SET identity_revision=OLD.identity_revision+1 WHERE id=NEW.id; END;
        "#).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn prepare_identity(
        &self,
        id: &str,
        request: Prepare,
        actor: &str,
    ) -> anyhow::Result<Record> {
        request.validate().map_err(anyhow::Error::msg)?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::require_identity_ready_in(&mut tx, id).await?;
        let current = snapshot(&mut tx, id).await?;
        require_idle_lease(&mut tx, id).await?;
        if let Ok(existing) = record(&mut tx, id, &request.request_id).await {
            if let Some(data) = &existing.reset {
                data.require_owner(actor).map_err(anyhow::Error::msg)?;
            }
            anyhow::ensure!(
                existing.plan.mode == request.mode && existing.plan.copy == request.copy,
                "identity.changed"
            );
            tx.commit().await?;
            return Ok(existing);
        }
        let mut value = identity::prepare(
            request,
            id,
            current,
            &crate::personas::all(),
            chrono::Utc::now().timestamp(),
        )
        .map_err(anyhow::Error::msg)?;
        if value.plan.mode == Mode::Reset {
            value.reset = Some(Self::reset_preview(&mut tx, id, actor).await?);
        }
        sqlx::query("DELETE FROM profile_identity_operations WHERE profile_id=? AND json_extract(record,'$.result') IS NULL AND json_extract(record,'$.plan.expires_at')<?")
            .bind(id).bind(chrono::Utc::now().timestamp()).execute(&mut *tx).await?;
        let order = next_order(&mut tx, id).await?;
        sqlx::query("INSERT INTO profile_identity_operations(id,profile_id,operation_order,record) VALUES(?,?,?,?)")
            .bind(&value.plan.operation_id).bind(id).bind(order).bind(serde_json::to_string(&value)?).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM profile_identity_operations WHERE profile_id=? AND json_extract(record,'$.result') IS NULL AND id NOT IN (SELECT id FROM profile_identity_operations WHERE profile_id=? AND json_extract(record,'$.result') IS NULL ORDER BY operation_order DESC,id DESC LIMIT 20)")
            .bind(id).bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(value)
    }

    pub async fn identity_status(&self, id: &str) -> anyhow::Result<serde_json::Value> {
        let mut tx = self.pool.begin().await?;
        let current = snapshot(&mut tx, id).await?;
        let rows=sqlx::query_scalar::<_,String>("SELECT record FROM profile_identity_operations WHERE profile_id=? ORDER BY operation_order DESC,id DESC LIMIT 40")
            .bind(id).fetch_all(&mut *tx).await?;
        let records = rows
            .iter()
            .map(|s| serde_json::from_str::<Record>(s))
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit().await?;
        Ok(serde_json::json!({"version":current.version(),"seed":current.seed,"records":records}))
    }

    pub async fn change_identity(
        &self,
        id: &str,
        request: Confirm,
        restore: bool,
        running: bool,
    ) -> anyhow::Result<Receipt> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::require_identity_ready_in(&mut tx, id).await?;
        let current = snapshot(&mut tx, id).await?;
        let mut value = record(&mut tx, id, &request.operation_id).await?;
        if restore {
            value
                .restore(&request, &current)
                .map_err(anyhow::Error::msg)?;
            if value.restored {
                return Ok(value.result.unwrap());
            }
        } else {
            value
                .confirm(&request, &current, chrono::Utc::now().timestamp())
                .map_err(anyhow::Error::msg)?;
            if let Some(result) = value.result {
                return Ok(result);
            }
        }
        anyhow::ensure!(!running, "identity.running");
        require_idle_lease(&mut tx, id).await?;
        let next = if restore {
            &value.plan.before.seed
        } else {
            &value.plan.next_seed
        };
        let seed = seed::from_hex(next).ok_or_else(|| anyhow::anyhow!("identity.invalid"))? as i64;
        let target = if !restore && value.plan.mode == Mode::Copy {
            let mut fields = value
                .plan
                .before
                .settings
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("identity.invalid"))?
                .clone();
            fields.insert("id".into(), serde_json::json!(""));
            fields.insert("fp_seed".into(), serde_json::json!(seed));
            fields.insert(
                "persona_id".into(),
                serde_json::json!(value.plan.before.persona_id),
            );
            fields.insert(
                "overrides".into(),
                serde_json::to_value(&value.plan.before.overrides)?,
            );
            fields.insert("last_opened_at".into(), serde_json::Value::Null);
            let options = value
                .plan
                .copy
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("identity.invalid"))?;
            fields.insert("name".into(), serde_json::json!(options.name.trim()));
            fields.insert("status".into(), serde_json::json!(""));
            if !options.annotations {
                fields.insert("notes".into(), serde_json::json!(""));
                fields.insert("tags".into(), serde_json::json!([]));
            }
            if !options.start_urls {
                fields.insert("start_urls".into(), serde_json::json!([]));
            }
            if !options.locale {
                fields.insert("timezone".into(), serde_json::Value::Null);
                fields.insert("languages".into(), serde_json::Value::Null);
                let mut overrides = value.plan.before.overrides.clone();
                overrides.ui_locale = None;
                fields.insert("overrides".into(), serde_json::to_value(overrides)?);
            }
            if !options.proxy {
                for key in ["proxy_id", "proxy_pool_id"] {
                    fields.insert(key.into(), serde_json::Value::Null);
                }
                fields.insert("allow_no_proxy".into(), serde_json::json!(false));
            }
            let fresh: Profile = serde_json::from_value(serde_json::Value::Object(fields))?;
            self.upsert_profile_in(&fresh, &mut tx).await?
        } else {
            sqlx::query("UPDATE profiles SET fp_seed=? WHERE id=? AND deleted_at IS NULL")
                .bind(seed)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            id.to_string()
        };
        let after = snapshot(&mut tx, &target).await?;
        let receipt = Receipt {
            operation_id: request.operation_id,
            profile_id: id.into(),
            target_id: target,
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
        save(&mut tx, id, &value).await?;
        tx.commit().await?;
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    async fn fixture() -> (crate::tmp::TempDir, Store, String) {
        let dir = crate::tmp::TempDir::new("identity-operation");
        let store = Store::open_for_tests(&dir.join("store.db")).await.unwrap();
        let persona = crate::personas::all()
            .into_iter()
            .find(|p| p.os.name == "Windows")
            .unwrap();
        let spec:Profile=serde_json::from_value(json!({"id":"","project_id":null,"name":"Saved identity","notes":"retained","tags":["kept"],
            "persona_id":persona.id,"fp_seed":701,"proxy_id":null,"allow_no_proxy":true,"timezone":"Etc/UTC","languages":["en-US","en"],
            "start_urls":["https://fixture.invalid/"],"last_opened_at":null,"overrides":{}})).unwrap();
        let id = store.upsert_profile(&spec).await.unwrap();
        (dir, store, id)
    }
    fn request(mode: Mode) -> Prepare {
        Prepare {
            request_id: uuid::Uuid::now_v7().to_string(),
            mode,
            copy: (mode == Mode::Copy).then(|| identity::CopyOptions {
                name: "Identity copy".into(),
                proxy: false,
                locale: false,
                start_urls: false,
                annotations: false,
            }),
        }
    }
    fn confirm(value: &Record) -> Confirm {
        Confirm {
            operation_id: value.plan.operation_id.clone(),
            expected_version: value.plan.expected_version.clone(),
            ack: true,
        }
    }
    #[tokio::test]
    async fn replace_is_read_only_until_confirm_and_concurrent_replays_keep_one_recovery() {
        let (dir, store, id) = fixture().await;
        let original = store.profile(&id).await.unwrap().unwrap();
        let prep = request(Mode::Replace);
        let record = store
            .prepare_identity(&id, prep.clone(), "native")
            .await
            .unwrap();
        assert_eq!(
            record.plan.next_seed,
            store
                .prepare_identity(&id, prep, "native")
                .await
                .unwrap()
                .plan
                .next_seed
        );
        assert_eq!(
            store.profile(&id).await.unwrap().unwrap().fp_seed,
            original.fp_seed
        );
        let command = confirm(&record);
        let denied = Confirm {
            ack: false,
            ..command.clone()
        };
        assert!(store
            .change_identity(&id, denied, false, false)
            .await
            .is_err());
        let mut workers = Vec::new();
        for _ in 0..10 {
            let s = store.clone();
            let key = id.clone();
            let c = command.clone();
            workers.push(tokio::spawn(async move {
                s.change_identity(&key, c, false, false).await.unwrap()
            }));
        }
        let mut receipts = Vec::new();
        for task in workers {
            receipts.push(task.await.unwrap());
        }
        assert!(receipts
            .iter()
            .all(|r| r.seed == record.plan.next_seed && r.target_id == id));
        let after = store.profile(&id).await.unwrap().unwrap();
        assert_ne!(after.fp_seed, original.fp_seed);
        assert_eq!(after.overrides, original.overrides);
        assert_eq!(after.notes, original.notes);
        assert_eq!(after.proxy_id, original.proxy_id);
        let status = store.identity_status(&id).await.unwrap();
        assert_eq!(status["records"].as_array().unwrap().len(), 1);
        assert_eq!(
            store
                .change_identity(&id, command.clone(), false, true)
                .await
                .unwrap()
                .seed,
            receipts[0].seed,
            "A completed replay stays read-only even after a new run starts"
        );
        let restore = Confirm {
            expected_version: receipts[0].version.clone(),
            ..command
        };
        let reverted = store
            .change_identity(&id, restore.clone(), true, false)
            .await
            .unwrap();
        assert_eq!(reverted.state, "restored");
        assert_eq!(
            store
                .change_identity(&id, restore, true, false)
                .await
                .unwrap()
                .seed,
            record.plan.before.seed
        );
        assert_eq!(
            store.profile(&id).await.unwrap().unwrap().fp_seed,
            original.fp_seed
        );
        store.close_for_tests().await;
        drop(store);
        dir.close().await;
    }

    #[tokio::test]
    async fn failed_atomic_publication_and_additive_migration_rollback_retain_original_data() {
        let (dir, store, id) = fixture().await;
        let plan = store
            .prepare_identity(&id, request(Mode::Replace), "native")
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TRIGGER fixture_identity_failure BEFORE UPDATE ON profile_identity_operations BEGIN SELECT RAISE(ABORT,'fixture publication failed'); END;").execute(&store.pool).await.unwrap();
        assert!(store
            .change_identity(&id, confirm(&plan), false, false)
            .await
            .is_err());
        assert_eq!(
            store.profile(&id).await.unwrap().unwrap().fp_seed,
            701,
            "Failed receipt publication rolls back the seed mutation too"
        );
        assert!(store.identity_status(&id).await.unwrap()["records"][0]["result"].is_null());
        sqlx::query("DROP TRIGGER fixture_identity_failure")
            .execute(&store.pool)
            .await
            .unwrap();
        let mut tx = store.pool.begin().await.unwrap();
        sqlx::raw_sql("DROP TRIGGER profile_identity_revision;DROP TABLE profile_identity_operations;ALTER TABLE profiles DROP COLUMN identity_revision;").execute(&mut *tx).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT fp_seed FROM profiles WHERE id=?")
                .bind(&id)
                .fetch_one(&mut *tx)
                .await
                .unwrap(),
            701
        );
        tx.rollback().await.unwrap();
        assert_eq!(
            store.identity_status(&id).await.unwrap()["seed"],
            plan.plan.before.seed
        );
        store.close_for_tests().await;
        drop(store);
        dir.close().await;
    }

    #[tokio::test]
    async fn copy_is_config_only_and_failure_or_aba_never_rewrites_source() {
        let (dir, store, id) = fixture().await;
        let plan = store
            .prepare_identity(&id, request(Mode::Copy), "native")
            .await
            .unwrap();
        let command = confirm(&plan);
        sqlx::query("UPDATE profiles SET name='changed' WHERE id=?")
            .bind(&id)
            .execute(&store.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE profiles SET name='Saved identity' WHERE id=?")
            .bind(&id)
            .execute(&store.pool)
            .await
            .unwrap();
        assert_eq!(
            store
                .change_identity(&id, command, false, false)
                .await
                .unwrap_err()
                .to_string(),
            "identity.changed"
        );
        let plan = store
            .prepare_identity(&id, request(Mode::Copy), "native")
            .await
            .unwrap();
        let copy = store
            .change_identity(&id, confirm(&plan), false, false)
            .await
            .unwrap();
        let fresh = store.profile(&copy.target_id).await.unwrap().unwrap();
        assert_ne!(fresh.id, id);
        assert_eq!(fresh.name, "Identity copy");
        assert!(!fresh.allow_no_proxy);
        assert!(fresh.proxy_id.is_none());
        assert!(fresh.proxy_pool_id.is_none());
        assert_eq!(fresh.timezone, None);
        assert!(fresh.notes.is_empty() && fresh.tags.is_empty() && fresh.start_urls.is_empty());
        assert_eq!(store.profile(&id).await.unwrap().unwrap().fp_seed, 701);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM credentials WHERE profile_id=?")
                .bind(copy.target_id)
                .fetch_one(&store.pool)
                .await
                .unwrap(),
            0
        );
        store.close_for_tests().await;
        drop(store);
        dir.close().await;
    }
    #[tokio::test]
    async fn restoration_conflicts_with_later_edits_and_recovery_history_is_bounded() {
        let (dir, store, id) = fixture().await;
        let plan = store
            .prepare_identity(&id, request(Mode::Replace), "native")
            .await
            .unwrap();
        let receipt = store
            .change_identity(&id, confirm(&plan), false, false)
            .await
            .unwrap();
        sqlx::query("UPDATE profiles SET notes='later edit' WHERE id=?")
            .bind(&id)
            .execute(&store.pool)
            .await
            .unwrap();
        assert_eq!(
            store
                .change_identity(
                    &id,
                    Confirm {
                        operation_id: receipt.operation_id,
                        expected_version: receipt.version,
                        ack: true
                    },
                    true,
                    false,
                )
                .await
                .unwrap_err()
                .to_string(),
            "identity.changed"
        );
        let mut latest = String::new();
        for _ in 0..23 {
            let plan = store
                .prepare_identity(&id, request(Mode::Replace), "native")
                .await
                .unwrap();
            latest = plan.plan.operation_id.clone();
            store
                .change_identity(&id, confirm(&plan), false, false)
                .await
                .unwrap();
        }
        assert_eq!(
            store.identity_status(&id).await.unwrap()["records"][0]["plan"]["operation_id"],
            latest,
            "Monotonic operation order preserves the newest recovery, not UUID lexical order"
        );
        assert_eq!(
            store.identity_status(&id).await.unwrap()["records"]
                .as_array()
                .unwrap()
                .len(),
            20
        );
        assert_eq!(
            store.profile(&id).await.unwrap().unwrap().notes,
            "later edit"
        );
        store.close_for_tests().await;
        drop(store);
        dir.close().await;
    }
}
