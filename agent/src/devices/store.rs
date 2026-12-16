// SPDX-License-Identifier: AGPL-3.0-or-later
//! Encrypted device records, sharing the existing SQLite transaction boundary.
use super::*;
use crate::devices::model::Device;

impl Store {
    pub(super) async fn migrate_device_leases(&self) -> anyhow::Result<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS android_devices (
            id TEXT PRIMARY KEY, record TEXT NOT NULL, revision TEXT NOT NULL,
            proxy_id TEXT REFERENCES proxies(id) ON DELETE RESTRICT,
            pool_id TEXT REFERENCES proxy_pools(id) ON DELETE RESTRICT,
            CHECK((proxy_id IS NULL) != (pool_id IS NULL)))",
        )
        .execute(&mut *tx)
        .await?;
        let columns = sqlx::query("PRAGMA table_info(proxy_leases)")
            .fetch_all(&mut *tx)
            .await?;
        if !columns
            .iter()
            .any(|r| r.get::<String, _>("name") == "device_id")
        {
            sqlx::query("CREATE TABLE proxy_leases_devices (
                id TEXT PRIMARY KEY, pool_id TEXT NOT NULL REFERENCES proxy_pools(id) ON DELETE RESTRICT,
                profile_id TEXT REFERENCES profiles(id) ON DELETE RESTRICT,
                device_id TEXT REFERENCES android_devices(id) ON DELETE RESTRICT,
                proxy_id TEXT NOT NULL REFERENCES proxies(id) ON DELETE RESTRICT,
                state TEXT NOT NULL CHECK(state IN ('reserved','active','recovery_required')),
                owner_pid INTEGER, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                CHECK((profile_id IS NULL) != (device_id IS NULL)))").execute(&mut *tx).await?;
            sqlx::query("INSERT INTO proxy_leases_devices(id,pool_id,profile_id,proxy_id,state,owner_pid,created_at,updated_at)
                SELECT id,pool_id,profile_id,proxy_id,state,owner_pid,created_at,updated_at FROM proxy_leases").execute(&mut *tx).await?;
            sqlx::query("DROP TABLE proxy_leases")
                .execute(&mut *tx)
                .await?;
            sqlx::query("ALTER TABLE proxy_leases_devices RENAME TO proxy_leases")
                .execute(&mut *tx)
                .await?;
        }
        for sql in [
            "CREATE UNIQUE INDEX IF NOT EXISTS one_active_proxy_lease_per_pool_proxy ON proxy_leases(pool_id,proxy_id) WHERE state IN ('reserved','active','recovery_required')",
            "CREATE UNIQUE INDEX IF NOT EXISTS one_active_proxy_lease_per_profile ON proxy_leases(profile_id) WHERE state IN ('reserved','active','recovery_required')",
            "CREATE UNIQUE INDEX IF NOT EXISTS one_active_proxy_lease_per_device ON proxy_leases(device_id) WHERE state IN ('reserved','active','recovery_required')",
        ] {sqlx::query(sql).execute(&mut *tx).await?;}
        tx.commit().await?;
        Ok(())
    }

    fn open_device(&self, record: &str) -> anyhow::Result<Device> {
        anyhow::ensure!(self.vault.opens(record), "device.locked");
        Ok(serde_json::from_str(&self.vault.open_value(record))?)
    }
    pub async fn devices(&self) -> anyhow::Result<Vec<Device>> {
        sqlx::query_scalar::<_, String>("SELECT record FROM android_devices ORDER BY id")
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|s| self.open_device(s))
            .collect()
    }
    pub async fn device(&self, id: &str) -> anyhow::Result<Option<Device>> {
        sqlx::query_scalar::<_, String>("SELECT record FROM android_devices WHERE id=?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .map(|s| self.open_device(&s))
            .transpose()
    }
    /// The caller supplies the revision it read. Stale tasks never overwrite a
    /// newer run, and the encrypted record and its FK metadata change together.
    pub async fn save_device(&self, device: &Device, expected: Option<&str>) -> anyhow::Result<()> {
        device.validate()?;
        let plain = serde_json::to_string(device)?;
        let record = self.vault.seal(&plain);
        anyhow::ensure!(record != plain, "device.locked");
        let affected = if let Some(revision) = expected {
            sqlx::query("UPDATE android_devices SET record=?,revision=?,proxy_id=?,pool_id=? WHERE id=? AND revision=?")
                .bind(record).bind(&device.revision).bind(&device.proxy_id).bind(&device.pool_id).bind(&device.id).bind(revision)
                .execute(&self.pool).await?.rows_affected()
        } else {
            sqlx::query("INSERT INTO android_devices(id,record,revision,proxy_id,pool_id) VALUES(?,?,?,?,?) ON CONFLICT(id) DO NOTHING")
                .bind(&device.id).bind(record).bind(&device.revision).bind(&device.proxy_id).bind(&device.pool_id)
                .execute(&self.pool).await?.rows_affected()
        };
        anyhow::ensure!(affected == 1, "device.changed");
        Ok(())
    }
    pub async fn delete_device(&self, id: &str, revision: &str) -> anyhow::Result<()> {
        let result = sqlx::query("DELETE FROM android_devices WHERE id=? AND revision=?")
            .bind(id)
            .bind(revision)
            .execute(&self.pool)
            .await?;
        anyhow::ensure!(result.rows_affected() == 1, "device.changed");
        Ok(())
    }
    pub async fn recover_device_leases(&self, id: &str) -> anyhow::Result<()> {
        // Only the supervisor, after obtaining the node's OS lease, calls this.
        sqlx::query("DELETE FROM proxy_leases WHERE device_id=?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::model::State;
    #[tokio::test]
    async fn encrypted_records_cas_and_pool_owners_share_one_selector() {
        let root = crate::tmp::TempDir::new("device-store");
        let store = Store::open_for_tests(&root.join("fury.db")).await.unwrap();
        let proxy = Proxy {
            id: String::new(),
            name: "exit".into(),
            kind: "http".into(),
            host: "127.0.0.1".into(),
            port: 9999,
            username: None,
            password: None,
            rotate_url: None,
            checker_url: None,
            last_ip: None,
            last_country: None,
            last_timezone: None,
            last_location: None,
        };
        let pid = store.upsert_proxy(&proxy).await.unwrap();
        let pool = store
            .save_proxy_pool(
                None,
                "device pool",
                &[ProxyPoolMemberInput {
                    proxy_id: pid,
                    resource_kind: "fixed".into(),
                }],
            )
            .await
            .unwrap();
        let mut a = Device {
            id: new_id(),
            name: "Private device name".into(),
            node: Default::default(),
            ram_mib: 2048,
            cores: 2,
            width: 720,
            height: 1280,
            density: 320,
            proxy_id: None,
            pool_id: Some(pool.clone()),
            dns_url: "https://dns.invalid/query".into(),
            dns_ca_pem: None,
            state: State::Stopped,
            generation: String::new(),
            revision: new_id(),
            created_at: 0,
            updated_at: 0,
            last_error: None,
        };
        store.save_device(&a, None).await.unwrap();
        let mut b = a.clone();
        b.id = new_id();
        store.save_device(&b, None).await.unwrap();
        let plain: String = sqlx::query_scalar("SELECT record FROM android_devices WHERE id=?")
            .bind(&a.id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert!(!plain.contains("Private device name"));
        let old = a.revision.clone();
        a.changed();
        store.save_device(&a, Some(&old)).await.unwrap();
        assert!(store.save_device(&a, Some(&old)).await.is_err());
        let (first, second) = tokio::join!(
            store.lease_proxy_for_device(&pool, &a.id),
            store.lease_proxy_for_device(&pool, &b.id)
        );
        let leases = [first.unwrap(), second.unwrap()];
        assert_eq!(leases.iter().flatten().count(), 1);
        let leased_proxy = leases.iter().flatten().next().unwrap().proxy_id.clone();
        let refs = store
            .proxy_references_for(std::slice::from_ref(&leased_proxy))
            .await
            .unwrap();
        assert_eq!(
            refs[&leased_proxy].len(),
            1,
            "a device lease has no profile_id, but remains a typed binding rather than SQL NULL"
        );
        assert_eq!(
            store.proxy_references(&leased_proxy).await.unwrap().len(),
            1
        );
        assert!(store
            .release_recovered_proxy_lease(&leases.iter().flatten().next().unwrap().id, true)
            .await
            .is_err());
        assert_eq!(
            store.proxy_pools().await.unwrap()[0].members[0]
                .lease_device_name
                .as_deref(),
            Some("Private device name")
        );
        assert!(store.delete_proxy_pool(&pool).await.is_err());
        store.mark_proxy_leases_for_recovery().await.unwrap();
        let lease = leases.into_iter().flatten().next().unwrap();
        assert!(!store.release_proxy_lease(&lease.id).await.unwrap());
        store
            .recover_device_leases(lease.device_id.as_deref().unwrap())
            .await
            .unwrap();
        assert!(store
            .lease_proxy_for_device(&pool, &a.id)
            .await
            .unwrap()
            .is_some());
        store.close_for_tests().await;
    }

    #[tokio::test]
    async fn a_legacy_empty_snapshot_remains_readable_and_a_legacy_lease_migration_is_idempotent() {
        let (root, store, project, proxy) =
            super::super::proxy_pool_tests::fixture("device-lease-migration").await;
        let profile =
            super::super::proxy_pool_tests::profile(&project, "Retained original profile");
        let profile_id = store.upsert_profile(&profile).await.unwrap();
        let pool_id = store
            .save_proxy_pool(
                None,
                "Retained pool",
                &[ProxyPoolMemberInput {
                    proxy_id: proxy.clone(),
                    resource_kind: "fixed".into(),
                }],
            )
            .await
            .unwrap();
        sqlx::query("DROP TABLE proxy_leases")
            .execute(&store.pool)
            .await
            .unwrap();
        sqlx::query("DROP TABLE android_devices")
            .execute(&store.pool)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE proxy_leases(id TEXT PRIMARY KEY,pool_id TEXT NOT NULL,profile_id TEXT NOT NULL,proxy_id TEXT NOT NULL,state TEXT NOT NULL,owner_pid INTEGER,created_at TEXT NOT NULL,updated_at TEXT NOT NULL)").execute(&store.pool).await.unwrap();
        sqlx::query("INSERT INTO proxy_leases VALUES('original-lease',?,?,?,'recovery_required',123,'created','updated')")
            .bind(&pool_id).bind(&profile_id).bind(&proxy).execute(&store.pool).await.unwrap();
        let snapshot = root.join("legacy.db");
        store.backup_snapshot(&snapshot).await.unwrap();
        assert!(
            Store::backup_inventory(&snapshot, [42; 32]).await.is_ok(),
            "older backups have no Android table"
        );
        store.migrate_device_leases().await.unwrap();
        store.migrate_device_leases().await.unwrap();
        let retained:(String,String,String,Option<String>,String,i64,String,String)=sqlx::query_as("SELECT pool_id,profile_id,proxy_id,device_id,state,owner_pid,created_at,updated_at FROM proxy_leases WHERE id='original-lease'").fetch_one(&store.pool).await.unwrap();
        assert_eq!(
            retained,
            (
                pool_id,
                profile_id,
                proxy,
                None,
                "recovery_required".into(),
                123,
                "created".into(),
                "updated".into()
            )
        );
        let columns = sqlx::query("PRAGMA table_info(proxy_leases)")
            .fetch_all(&store.pool)
            .await
            .unwrap();
        assert_eq!(
            columns
                .iter()
                .filter(|r| r.get::<String, _>("name") == "device_id")
                .count(),
            1
        );
        assert_eq!(
            columns
                .iter()
                .find(|r| r.get::<String, _>("name") == "profile_id")
                .unwrap()
                .get::<i64, _>("notnull"),
            0
        );
        store.close_for_tests().await;
    }
}
