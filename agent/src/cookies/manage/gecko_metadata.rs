// SPDX-License-Identifier: AGPL-3.0-or-later
//! Supplement native IndexedDB snapshots with Gecko's unexposed key generator.
//! Records and deletion stay in the browser. No database creation or content writes.
use super::*;
use futures_util::TryStreamExt;
use sqlx::{sqlite::SqliteConnectOptions, Connection, Row, SqliteConnection};
use std::{collections::BTreeMap, path::Path, time::Duration};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Database {
    file: String,
    version: i64,
    stores: BTreeMap<String, i64>,
}
pub(super) type State = BTreeMap<String, Database>;

pub(super) async fn read(profile: &Path, origin: &str) -> Result<State> {
    tokio::time::timeout(Duration::from_secs(2), scan(profile, origin))
        .await
        .map_err(|_| coded("sc.busy"))?
        .map_err(|error| {
            if error.downcast_ref::<crate::ipc::Coded>().is_some() {
                error
            } else {
                coded("sc.unreadable")
            }
        })
}

async fn scan(profile: &Path, origin: &str) -> Result<State> {
    let url = reqwest::Url::parse(origin)?;
    check(matches!(url.scheme(), "http" | "https"), "sc.unreadable")?;
    // Only the qualified default-principal quota naming is supported. Never
    // discover another origin/container by scanning its databases.
    let host = url.host_str().ok_or_else(|| coded("sc.unreadable"))?;
    check(
        host.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-')),
        "sc.unreadable",
    )?;
    let mut dir = tokio::fs::canonicalize(profile).await?;
    let encoded = origin.replace("://", "+++").replace(':', "+");
    for part in ["storage", "default", &encoded, "idb"] {
        dir.push(part);
        check(tokio::fs::canonicalize(&dir).await? == dir, "sc.unreadable")?;
    }
    let mut entries = tokio::fs::read_dir(&dir).await?;
    let mut state = State::new();
    let mut count = 0;
    let mut bytes = 0;
    while let Some(entry) = entries.next_entry().await? {
        count += 1;
        check(count <= 512, "ck.tooLarge")?;
        let path = entry.path();
        if path.extension().is_none_or(|v| v != "sqlite") {
            continue;
        }
        check(
            entry.file_type().await?.is_file() && tokio::fs::canonicalize(&path).await? == path,
            "sc.unreadable",
        )?;
        // SQLite may read an existing WAL/SHM; neither may redirect outside
        // this exact principal's directory.
        for suffix in ["-wal", "-shm", "-journal"] {
            let side =
                path.with_file_name(format!("{}{}", entry.file_name().to_string_lossy(), suffix));
            match tokio::fs::symlink_metadata(&side).await {
                Ok(meta) => check(
                    meta.is_file() && tokio::fs::canonicalize(&side).await? == side,
                    "sc.unreadable",
                )?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .read_only(true)
            .create_if_missing(false)
            .busy_timeout(Duration::from_millis(200))
            .pragma("query_only", "ON")
            .pragma("trusted_schema", "OFF");
        let mut conn = SqliteConnection::connect_with(&options).await?;
        let result = async {
            let mut tx = conn.begin().await?;
            let tables: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' AND name IN ('database','object_store')")
                .fetch_all(&mut *tx).await?;
            check(tables.len() == 2, "sc.unreadable")?;
            let rows = sqlx::query("SELECT substr(name,1,65537) AS name,substr(origin,1,2049) AS origin,version FROM database LIMIT 2").fetch_all(&mut *tx).await?;
            check(rows.len() == 1, "sc.unreadable")?;
            let row = &rows[0];
            check(row.try_get::<&str,_>("origin")? == origin, "sc.unreadable")?;
            let name: String = row.try_get("name")?;
            let version: i64 = row.try_get("version")?;
            check(name.len() <= 65536 && version > 0, "sc.unreadable")?;
            bytes += name.len();
            let mut stores = BTreeMap::new();
            let mut rows = sqlx::query("SELECT substr(name,1,65537) AS name,auto_increment FROM object_store LIMIT 257").fetch(&mut *tx);
            while let Some(row) = rows.try_next().await? {
                let name: String = row.try_get("name")?;
                let generator: i64 = row.try_get("auto_increment")?;
                check(name.len() <= 65536 && (0..=9_007_199_254_740_993).contains(&generator), "sc.unreadable")?;
                bytes += name.len() + 16;
                check(stores.len() < 256 && bytes <= 10 * 1024 * 1024, "ck.tooLarge")?;
                check(stores.insert(name, generator).is_none(), "sc.unreadable")?;
            }
            drop(rows);
            tx.commit().await?;
            Ok::<_,anyhow::Error>((name, Database { file: entry.file_name().to_string_lossy().into_owned(), version, stores }))
        }.await;
        let closed = conn.close().await;
        let (name, database) = result?;
        closed?;
        check(
            state.len() < 64 && state.insert(name, database).is_none(),
            "sc.unreadable",
        )?;
    }
    Ok(state)
}

pub(super) fn needs_native(items: &[Value]) -> bool {
    items.iter().any(|db| {
        db["stores"]
            .as_array()
            .is_some_and(|stores| stores.iter().any(|store| store["auto_increment"] == true))
    })
}

pub(super) fn bind(items: &mut [Value], state: &State) -> Result<()> {
    for db in items {
        let stores = db["stores"]
            .as_array()
            .ok_or_else(|| coded("sc.unreadable"))?;
        if !stores.iter().any(|s| s["auto_increment"] == true) {
            continue;
        }
        let native = db["name"]
            .as_str()
            .and_then(|name| state.get(name))
            .ok_or_else(|| coded("sc.unreadable"))?;
        check(
            db["version"].as_i64() == Some(native.version) && stores.len() == native.stores.len(),
            "sc.changed",
        )?;
        for store in db["stores"].as_array_mut().unwrap() {
            let generator = store["name"]
                .as_str()
                .and_then(|name| native.stores.get(name))
                .ok_or_else(|| coded("sc.changed"))?;
            check(
                store["auto_increment"].as_bool() == Some(*generator != 0),
                "sc.changed",
            )?;
            store["metadata"] = json!({"key_generator": generator});
        }
        db["native_file"] = json!(native.file);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://a.example.test:8443";
    async fn fixture(root: &Path) -> SqliteConnection {
        let folder = root.join("storage/default/https+++a.example.test+8443/idb");
        tokio::fs::create_dir_all(&folder).await.unwrap();
        let mut conn = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(folder.join("native.sqlite"))
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::raw_sql("PRAGMA journal_mode=WAL; CREATE TABLE database(name TEXT,origin TEXT,version INTEGER); CREATE TABLE object_store(name TEXT,auto_increment INTEGER); CREATE TABLE records(value TEXT); INSERT INTO records VALUES('RECORD_SECRET'); INSERT INTO object_store VALUES('items',43),('manual',0);")
            .execute(&mut conn).await.unwrap();
        sqlx::query("INSERT INTO database VALUES('fixture',?,1)")
            .bind(ORIGIN)
            .execute(&mut conn)
            .await
            .unwrap();
        conn
    }

    fn content() -> Vec<Value> {
        vec![json!({"name":"fixture","version":1,"stores":[
            {"name":"items","auto_increment":true,"rows":[]},
            {"name":"manual","auto_increment":false,"rows":[]}
        ]})]
    }

    #[tokio::test]
    async fn committed_wal_generator_changes_signatures_without_reading_records() {
        let root = crate::tmp::TempDir::new("gecko-idb-metadata");
        let mut writer = fixture(&root).await;
        let first = read(&root, ORIGIN).await.unwrap();
        let mut items = content();
        assert!(needs_native(&items));
        bind(&mut items, &first).unwrap();
        assert_eq!(items[0]["stores"][0]["metadata"]["key_generator"], 43);
        assert!(!serde_json::to_string(&items)
            .unwrap()
            .contains("RECORD_SECRET"));
        sqlx::query("UPDATE object_store SET auto_increment=44 WHERE name='items'")
            .execute(&mut writer)
            .await
            .unwrap();
        let after = read(&root, ORIGIN).await.unwrap();
        assert_ne!(
            first, after,
            "Read-only snapshots include the latest committed WAL"
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT value FROM records")
                .fetch_one(&mut writer)
                .await
                .unwrap(),
            "RECORD_SECRET"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA user_version")
                .fetch_one(&mut writer)
                .await
                .unwrap(),
            0
        );
        writer.close().await.unwrap();
        root.close().await;
    }

    #[tokio::test]
    async fn missing_or_foreign_metadata_never_creates_or_authorizes_a_database() {
        let root = crate::tmp::TempDir::new("gecko-idb-missing");
        assert!(read(&root, ORIGIN).await.is_err());
        assert!(!root.join("storage").exists());
        let mut writer = fixture(&root).await;
        sqlx::query("UPDATE database SET origin='https://another.example.test'")
            .execute(&mut writer)
            .await
            .unwrap();
        assert!(read(&root, ORIGIN).await.is_err());
        sqlx::query("UPDATE database SET origin=?")
            .bind(ORIGIN)
            .execute(&mut writer)
            .await
            .unwrap();
        sqlx::query("DROP TABLE object_store")
            .execute(&mut writer)
            .await
            .unwrap();
        assert!(read(&root, ORIGIN).await.is_err());
        assert!(read(&root, "https://[::1]:8443").await.is_err());
        writer.close().await.unwrap();
        root.close().await;
    }

    #[tokio::test]
    async fn native_schema_must_match_the_actual_browser_schema() {
        let root = crate::tmp::TempDir::new("gecko-idb-schema");
        let writer = fixture(&root).await;
        let state = read(&root, ORIGIN).await.unwrap();
        for mutation in [
            json!({"name":"other"}),
            json!({"version":2}),
            json!({"stores":[{"name":"items","auto_increment":true}]}),
            json!({"stores":[{"name":"items","auto_increment":true},{"name":"other","auto_increment":false}]}),
        ] {
            let mut items = content();
            items[0]
                .as_object_mut()
                .unwrap()
                .extend(mutation.as_object().unwrap().clone());
            assert!(bind(&mut items, &state).is_err());
        }
        let mut manual = vec![json!({"name":"unobserved","stores":[{"auto_increment":false}]})];
        assert!(!needs_native(&manual));
        bind(&mut manual, &State::new()).unwrap();
        writer.close().await.unwrap();
        root.close().await;
    }

    #[tokio::test]
    async fn malformed_or_oversized_native_stores_are_rejected_and_handles_close() {
        let root = crate::tmp::TempDir::new("gecko-idb-bounds");
        let mut writer = fixture(&root).await;
        for invalid in [-1i64, 9_007_199_254_740_994] {
            sqlx::query("UPDATE object_store SET auto_increment=? WHERE name='items'")
                .bind(invalid)
                .execute(&mut writer)
                .await
                .unwrap();
            assert!(read(&root, ORIGIN).await.is_err());
        }
        sqlx::query("UPDATE object_store SET auto_increment=43 WHERE name='items'")
            .execute(&mut writer)
            .await
            .unwrap();
        sqlx::query("INSERT INTO object_store SELECT printf('extra-%d',value),0 FROM json_each(?)")
            .bind(serde_json::to_string(&(0..255).collect::<Vec<_>>()).unwrap())
            .execute(&mut writer)
            .await
            .unwrap();
        assert!(read(&root, ORIGIN).await.is_err());
        writer.close().await.unwrap();
        root.close().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn linked_origin_and_sqlite_sidecars_never_escape_the_owned_principal() {
        use std::os::unix::fs::symlink;
        let root = crate::tmp::TempDir::new("gecko-idb-links");
        let writer = fixture(&root).await;
        writer.close().await.unwrap();
        let idb = root.join("storage/default/https+++a.example.test+8443/idb");
        let other = root.join("outside");
        tokio::fs::rename(&idb, &other).await.unwrap();
        symlink(&other, &idb).unwrap();
        assert!(read(&root, ORIGIN).await.is_err());
        tokio::fs::remove_file(&idb).await.unwrap();
        tokio::fs::rename(&other, &idb).await.unwrap();
        let side = idb.join("native.sqlite-wal");
        assert!(!side.exists());
        symlink(root.join("not-a-database"), &side).unwrap();
        assert!(read(&root, ORIGIN).await.is_err());
        assert!(!root.join("not-a-database").exists());
        root.close().await;
    }
}
