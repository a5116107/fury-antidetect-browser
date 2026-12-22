// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! The local store — what one machine knows without a server.
//!
//! Solo use is the default mode (docs/01), and it has to be complete on its own:
//! projects, profiles, proxies. The schema deliberately mirrors the server's,
//! field for field where they overlap, because the two directions that matter
//! both depend on it — pushing a local project up to a team server, and pulling
//! a shared project down to work offline.
//!
//! What is *not* here is anything about people. There are no users, no
//! passwords and no permissions in local mode, because there is nobody to
//! distinguish: whoever can read this file is the owner. Asking for an email
//! and a password with no server to authenticate against would be theatre.

use std::path::Path;

use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};

#[path = "devices/store.rs"]
mod devices;

#[path = "profile_groups/store.rs"]
mod profile_groups;

#[path = "profile_identity.rs"]
mod profile_identity;

#[path = "profile_write/store.rs"]
mod profile_write;
pub(crate) use profile_write::{CredentialPatch, ProfileRelations};

const VAULT_COLUMNS: &[(&str, &str, &[&str])] = &[
    ("proxies", "id", &["password", "rotate_url"]),
    ("credentials", "id", &["password", "totp"]),
    ("agent_settings", "key", &["value"]),
    ("android_devices", "id", &["record"]),
];

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
    /// Seals local secrets and encrypted feature records. Shared rather than
    /// owned: the key is per machine, not per profile or operation.
    vault: std::sync::Arc<crate::vault::Vault>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub notes: String,
    pub profile_count: i64,
}

/// A login stored beside a profile.
///
/// The password and the TOTP seed are sealed in the database and travel to the
/// UI in the clear, which is the same trade the proxy password makes: there is
/// nobody on this machine to hide them from, and an operator who cannot see
/// what they typed cannot fix it. A team server is where masking becomes a real
/// distinction, and it has `reveal_secrets` for it.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Credential {
    #[serde(default)]
    pub id: String,
    pub profile_id: String,
    pub label: String,
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    /// An `otpauth://` URI once stored. Accepts a bare base32 secret on the way
    /// in; see `upsert_credential` for why it does not stay that way.
    #[serde(default)]
    pub totp: Option<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proxy {
    pub id: String,
    pub name: String,
    /// "http" | "https" | "socks5" | "wireguard". For "wireguard" the whole
    /// .conf is in `password` and host/port are its Endpoint, for display.
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    /// Present in local mode: there is nobody to hide it from, and the operator
    /// has to be able to check what they typed. A team server masks this for
    /// anyone without `reveal_secrets`; that distinction only exists there.
    pub password: Option<String>,
    pub last_country: Option<String>,
    pub last_ip: Option<String>,
    /// The timezone of the exit, as the checker reported it.
    ///
    /// This is what a profile with no timezone of its own follows. A browser
    /// claiming Europe/Berlin while its traffic leaves in Amsterdam is one
    /// subtraction away from being noticed, and it is the cheapest check a
    /// detector runs.
    #[serde(default)]
    pub last_timezone: Option<String>,
    /// Where the exit says it is, as "lat,lng". The same lookup that answers
    /// with a timezone answers with this; a profile whose clock follows Berlin
    /// while its geolocation follows the host is the contradiction the timezone
    /// work existed to remove, one field over.
    pub last_location: Option<String>,
    /// A URL that makes the provider hand out a new exit IP.
    ///
    /// Mobile and rotating residential proxies are sold this way, and an
    /// operator who has to leave the app to curl a link will forget to. Stored
    /// with the proxy because it usually embeds an API key — which is also why
    /// a team server will have to encrypt it rather than show it around.
    #[serde(default)]
    pub rotate_url: Option<String>,
    /// Where to ask what the exit looks like. `None` uses the default.
    #[serde(default)]
    pub checker_url: Option<String>,
}

impl Proxy {
    /// The upstream URL the relay takes.
    pub fn url(&self) -> String {
        // A WireGuard proxy keeps its whole config where a password goes —
        // sealed like one here and on a team server — and the URL carries it
        // the same way (`wireguard::url`).
        if self.kind == "wireguard" {
            return crate::wireguard::url(self.password.as_deref().unwrap_or(""), &self.host, self.port);
        }
        fury_shared::proxy_list::proxy_url(&self.kind, &self.host, self.port, self.username.as_deref(), self.password.as_deref())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InlineList {
    pub name: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    /// `None` when the profile is in no project. The Profiles list is the
    /// master list — every profile, whatever it is filed under — and a project
    /// is a grouping the profile can be put into or taken out of.
    pub project_id: Option<String>,
    /// Filled in by the listing so the flat view can show where a profile is
    /// filed without a second request per row. Not stored.
    #[serde(default)]
    pub project_name: Option<String>,
    pub name: String,
    pub notes: String,
    pub tags: Vec<String>,
    /// The account's own stage — "warming", "banned", whatever the operator
    /// calls it. Free text; empty is none. Distinct from tags (membership) and
    /// from the lock (who has it open). docs/16 5.5.
    #[serde(default)]
    pub status: String,
    /// Names of blocklists the relay refuses connections against. Empty for a
    /// profile that blocks nothing, which is the default and costs one
    /// `is_empty` per connection. See `blocklist.rs`.
    #[serde(default)]
    pub blocklists: Vec<String>,
    /// Lists that arrive with the profile rather than by name: the
    /// organisation's, attached to the caller's grant and folded into the
    /// launch spec by the server (docs/16, 5.19). Never stored here — a team
    /// profile's record lives on the server — and applied on top of
    /// `blocklists` at launch with the same parser.
    #[serde(default)]
    pub inline_lists: Vec<InlineList>,
    pub persona_id: String,
    pub fp_seed: i64,
    /// The proxy in full, for a caller that is READING a profile: the list
    /// wants a name and a country to show without a second request per row.
    ///
    /// Optional on the way in, and that is the whole point of the field below.
    /// Writing a profile never used anything here but the id — see
    /// `upsert_profile` — while serde required the entire struct, so a client
    /// that sent `{"proxy": {"id": "..."}}` was refused with `missing field
    /// \`name\``. Which is exactly what the desktop dialog sent, so creating a
    /// profile with a proxy from it had never once worked. The error named a
    /// field the caller had never heard of, on a form where the visible name
    /// box was filled in.
    /// May this profile open with no proxy at all?
    ///
    /// Off for every profile that does not say otherwise, and the refusal it
    /// lifts is the oldest rule here: everything a profile does goes out
    /// through its proxy, and without one it goes out through this machine.
    /// That is the right default and it stays the default.
    ///
    /// A per-profile flag rather than a setting, because it is a property of
    /// the work: a throwaway profile for reading documentation and a warmed
    /// account are not the same thing and must not share a switch. A team
    /// profile cannot set it at all — the server refuses a profile with no
    /// proxy outright, because that one opens on somebody else's machine and
    /// "this machine" would be theirs.
    #[serde(default)]
    pub allow_no_proxy: bool,
    #[serde(default)]
    pub proxy: Option<Proxy>,
    /// What a caller WRITING a profile supplies: which proxy, and nothing else.
    ///
    /// Takes precedence over `proxy` above. A profile that carried a whole
    /// proxy on the way in could also rewrite that proxy's host and password as
    /// a side effect of being saved, which is not a thing saving a profile
    /// should be able to do.
    #[serde(default)]
    pub proxy_id: Option<String>,
    /// The local automatic pool for this profile. Profiles keep either a
    /// hand-bound proxy or a pool binding, never both.
    #[serde(default)]
    pub proxy_pool_id: Option<String>,
    #[serde(default)]
    pub proxy_pool_name: Option<String>,
    /// `None` means "follow the proxy's exit": resolved at every launch in
    /// `ipc.rs` (timezone, languages and position, from one lookup), never
    /// written back here, so a proxy that moves moves the profile with it.
    pub timezone: Option<String>,
    pub languages: Option<Vec<String>>,
    /// Machine fields pinned by hand over the persona. Empty for almost every
    /// profile, and applied — and re-validated — at every launch, never baked
    /// into the persona id.
    #[serde(default)]
    pub overrides: fury_shared::overrides::MachineOverrides,
    pub start_urls: Vec<String>,
    pub last_opened_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyPoolMemberInput {
    pub proxy_id: String,
    /// `fixed`, `session_template`, or `dynamic_extracted`.
    pub resource_kind: String,
}

/// Safe pool row metadata. Credentials and authenticated URLs are never part
/// of a pool response; the existing proxy ID remains the one source of truth.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyPoolMember {
    pub proxy_id: String,
    pub name: String,
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub resource_kind: String,
    pub position: i64,
    pub available: bool,
    pub lease_id: Option<String>,
    pub lease_state: Option<String>,
    pub lease_profile_id: Option<String>,
    pub lease_profile_name: Option<String>,
    pub lease_device_id: Option<String>,
    pub lease_device_name: Option<String>,
    pub lease_owner_pid: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyPool {
    pub id: String,
    pub name: String,
    pub profile_count: i64,
    pub trashed_profile_count: i64,
    pub members: Vec<ProxyPoolMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyLease {
    pub id: String,
    pub pool_id: String,
    pub profile_id: Option<String>,
    pub device_id: Option<String>,
    pub proxy_id: String,
    pub state: String,
    pub owner_pid: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalApiSettings {
    pub enabled: bool,
    pub port: u16,
    #[serde(default)]
    pub compatibility_enabled: bool,
    #[serde(default = "compatibility_port")]
    pub compatibility_port: u16,
}

fn compatibility_port() -> u16 { 50325 }

impl Default for LocalApiSettings {
    fn default() -> Self {
        Self { enabled: false, port: 35000, compatibility_enabled: false, compatibility_port: compatibility_port() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiTokenSummary {
    pub id: String,
    pub name: String,
    pub scopes: Vec<String>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub last_used_at: Option<i64>,
}

pub enum ApiIdempotencyClaim {
    New,
    Replay { status: u16, body: String },
    Conflict,
    Pending,
}

/// Validated local-API page selection. The HTTP adapter accepts only named
/// sort/filter fields and decodes its opaque cursor before constructing this.
#[derive(Debug, Clone, Default)]
pub struct ApiPageSpec {
    pub limit: usize,
    pub sort: String,
    pub descending: bool,
    pub search: Option<String>,
    pub project_id: Option<String>,
    pub status: Option<String>,
    pub kind: Option<String>,
    pub country: Option<String>,
    pub cursor: Option<(String, String)>,
    pub group: Option<Option<String>>,
    pub offset: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct ApiPage<T> {
    pub rows: Vec<T>,
    pub has_more: bool,
}

#[derive(Debug, Clone)]
pub struct ApiProxyRow {
    pub proxy: Proxy,
    pub has_credentials: bool,
    pub has_rotation: bool,
    pub has_custom_checker: bool,
}

#[derive(Debug, Clone)]
pub struct ApiProfileRow {
    pub created_at: String,
    pub profile: Profile,
    pub proxy_has_credentials: bool,
    pub proxy_has_rotation: bool,
}

impl Store {
    pub async fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            // Off by default in SQLite, and the profiles→proxies ON DELETE SET
            // NULL is load-bearing: without this it silently does nothing.
            .foreign_keys(true);

        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await?;

        // The file holds proxy credentials and, next to it, cookie jars for live
        // accounts. Nothing else on the machine has any business reading it.
        //
        // Best effort on both platforms — an unwritable ACL is not a reason to
        // refuse to start — but it is ATTEMPTED on both, which a `#[cfg(unix)]`
        // here would not have been.
        let _ = fury_platform::perms::owner_only_file(path);

        let store = Self {
            pool,
            vault: std::sync::Arc::new(crate::vault::Vault::open()),
        };
        store.migrate().await?;
        Ok(store)
    }

    /// A store whose vault key is a constant, so tests exercise sealing without
    /// asking the machine's keychain for anything — no permission dialog in the
    /// middle of `cargo test`, and nothing left behind on the machine that ran
    /// it.
    #[cfg(test)]
    pub async fn open_for_tests(path: &std::path::Path) -> anyhow::Result<Self> {
        let store = Self::open(path).await?;
        Ok(Self {
            pool: store.pool.clone(),
            vault: std::sync::Arc::new(crate::vault::Vault::for_tests([42u8; 32])),
        })
    }

    #[cfg(test)]
    pub async fn close_for_tests(&self) {
        self.pool.close().await;
    }

    async fn migrate(&self) -> anyhow::Result<()> {
        sqlx::raw_sql(
            r#"
            CREATE TABLE IF NOT EXISTS projects (
                id          TEXT PRIMARY KEY,
                name        TEXT NOT NULL,
                notes       TEXT NOT NULL DEFAULT '',
                created_at  TEXT NOT NULL,
                deleted_at  TEXT
            );

            CREATE TABLE IF NOT EXISTS agent_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS api_tokens (
                id          TEXT PRIMARY KEY,
                name        TEXT NOT NULL,
                token_hash  TEXT NOT NULL UNIQUE,
                scopes      TEXT NOT NULL,
                created_at  INTEGER NOT NULL,
                expires_at  INTEGER,
                revoked_at  INTEGER,
                last_used_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS api_tokens_active
                ON api_tokens(expires_at, revoked_at);

            CREATE TABLE IF NOT EXISTS api_idempotency (
                token_hash     TEXT NOT NULL,
                request_key    TEXT NOT NULL,
                payload_hash   TEXT NOT NULL,
                created_at     INTEGER NOT NULL,
                response_status INTEGER,
                response_body  TEXT,
                PRIMARY KEY(token_hash, request_key)
            );
            CREATE INDEX IF NOT EXISTS api_idempotency_age
                ON api_idempotency(created_at);

            CREATE TABLE IF NOT EXISTS proxies (
                id            TEXT PRIMARY KEY,
                name          TEXT NOT NULL,
                kind          TEXT NOT NULL,
                host          TEXT NOT NULL,
                port          INTEGER NOT NULL,
                username      TEXT,
                password      TEXT,
                rotate_url    TEXT,
                checker_url   TEXT,
                last_ip       TEXT,
                last_country  TEXT,
                checked_at    TEXT,
                created_at    TEXT NOT NULL,
                deleted_at    TEXT
            );

            CREATE TABLE IF NOT EXISTS profiles (
                id             TEXT PRIMARY KEY,
                -- Nullable, and SET NULL rather than CASCADE. A project is a
                -- way of grouping profiles, not the thing that owns them: the
                -- profile is the asset, and deleting a folder must never be a
                -- way to lose a warmed account. NULL means "not in a project",
                -- which the Profiles list shows like any other.
                project_id     TEXT REFERENCES projects(id) ON DELETE SET NULL,
                name           TEXT NOT NULL,
                notes          TEXT NOT NULL DEFAULT '',
                tags           TEXT NOT NULL DEFAULT '[]',
                persona_id     TEXT NOT NULL,
                fp_seed        INTEGER NOT NULL,
                -- SET NULL rather than CASCADE: deleting a proxy must not delete
                -- the profiles that used it. A warmed account is worth more than
                -- the exit it happened to go out through.
                proxy_id       TEXT REFERENCES proxies(id) ON DELETE SET NULL,
                timezone       TEXT,
                languages      TEXT,
                start_urls     TEXT NOT NULL DEFAULT '[]',
                last_opened_at TEXT,
                created_at     TEXT NOT NULL,
                -- Soft delete: a profile holding a warmed account must not be
                -- lost to a stray click (docs/12).
                deleted_at     TEXT
            );

            CREATE INDEX IF NOT EXISTS profiles_by_project ON profiles(project_id);

            CREATE TABLE IF NOT EXISTS proxy_pools (
                id          TEXT PRIMARY KEY,
                name        TEXT NOT NULL,
                created_at  TEXT NOT NULL,
                updated_at  TEXT NOT NULL,
                deleted_at  TEXT
            );
            CREATE UNIQUE INDEX IF NOT EXISTS active_proxy_pool_name
                ON proxy_pools(name COLLATE NOCASE)
                WHERE deleted_at IS NULL;

            CREATE TABLE IF NOT EXISTS proxy_pool_members (
                pool_id     TEXT NOT NULL REFERENCES proxy_pools(id) ON DELETE CASCADE,
                proxy_id    TEXT NOT NULL REFERENCES proxies(id) ON DELETE RESTRICT,
                position    INTEGER NOT NULL DEFAULT 0,
                resource_kind TEXT NOT NULL DEFAULT 'fixed'
                    CHECK(resource_kind IN ('fixed','session_template','dynamic_extracted')),
                created_at  TEXT NOT NULL,
                PRIMARY KEY(pool_id, proxy_id)
            );

            CREATE TABLE IF NOT EXISTS profile_proxy_pools (
                profile_id  TEXT PRIMARY KEY REFERENCES profiles(id) ON DELETE CASCADE,
                pool_id     TEXT NOT NULL REFERENCES proxy_pools(id) ON DELETE RESTRICT,
                assigned_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS proxy_leases (
                id          TEXT PRIMARY KEY,
                pool_id     TEXT NOT NULL REFERENCES proxy_pools(id) ON DELETE RESTRICT,
                profile_id  TEXT NOT NULL REFERENCES profiles(id) ON DELETE RESTRICT,
                proxy_id    TEXT NOT NULL REFERENCES proxies(id) ON DELETE RESTRICT,
                state       TEXT NOT NULL CHECK(state IN ('reserved', 'active', 'recovery_required')),
                owner_pid   INTEGER,
                created_at  TEXT NOT NULL,
                updated_at  TEXT NOT NULL
            );

            DROP INDEX IF EXISTS one_active_proxy_lease_per_proxy;
            CREATE UNIQUE INDEX IF NOT EXISTS one_active_proxy_lease_per_pool_proxy
                ON proxy_leases(pool_id, proxy_id)
                WHERE state IN ('reserved', 'active', 'recovery_required');
            CREATE UNIQUE INDEX IF NOT EXISTS one_active_proxy_lease_per_profile
                ON proxy_leases(profile_id)
                WHERE state IN ('reserved', 'active', 'recovery_required');

            -- What a shared account needs besides the browser: the login, and
            -- the two-factor seed that goes with it.
            --
            -- Sealed with the machine key, like a proxy password, and for the
            -- same reason: this file sits beside the profile directories and is
            -- backed up with them. A seed in the clear here is a seed in every
            -- backup, forever.
            --
            -- One row per login rather than one per profile, because an account
            -- often has a second one — a mail login for the recovery address,
            -- a separate seed for the admin panel — and the alternative is
            -- operators putting all of it in `notes`.
            CREATE TABLE IF NOT EXISTS credentials (
                id          TEXT PRIMARY KEY,
                profile_id  TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
                label       TEXT NOT NULL,
                site        TEXT NOT NULL DEFAULT '',
                username    TEXT,
                -- Sealed. NULL means "not stored", which is different from an
                -- empty password and has to stay different.
                password    TEXT,
                -- Sealed. The base32 seed, or the whole otpauth:// URI — both
                -- are accepted on the way in and normalised to a URI so the
                -- digits, period and hash travel with it.
                totp        TEXT,
                notes       TEXT NOT NULL DEFAULT '',
                created_at  TEXT NOT NULL,
                updated_at  TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS credentials_by_profile ON credentials(profile_id);

            -- Added after the first release of the schema. SQLite has no
            -- IF NOT EXISTS for columns, so these run through a separate path
            -- below in the additive-column migrations.
            "#,
        )
        .execute(&self.pool)
        .await?;

        // Columns added after the first schema shipped. SQLite cannot express
        // "add if absent", and a failed ADD COLUMN on an existing column is the
        // expected case rather than an error worth surfacing.
        //
        // `group_name` was one of these and is gone. The column is deliberately
        // *not* dropped from databases that already have it: removing a column
        // in SQLite means rebuilding the table, and rebuilding a table that
        // holds warmed accounts to reclaim a few unused bytes is a bad trade.
        for stmt in [
            "ALTER TABLE proxies ADD COLUMN rotate_url TEXT",
            "ALTER TABLE proxies ADD COLUMN checker_url TEXT",
            "ALTER TABLE proxies ADD COLUMN last_timezone TEXT",
            // "lat,lng" exactly as the checker reports it. Stored as text rather
            // than two reals because it is only ever handed on whole, and a pair
            // of columns invites one of them being set without the other.
            "ALTER TABLE proxies ADD COLUMN last_location TEXT",
            // Which blocklists this profile refuses connections to. Names, not
            // contents: a list is a hundred thousand domains and belongs in a
            // file that several profiles share, not copied into every row.
            "ALTER TABLE profiles ADD COLUMN blocklists TEXT NOT NULL DEFAULT '[]'",
            // The account's stage, beside the lock's state. See Profile.status.
            "ALTER TABLE profiles ADD COLUMN status TEXT NOT NULL DEFAULT ''",
            // Permission to open with no proxy, per profile. Defaulting to 0
            // is the whole point: every profile that existed before this
            // column keeps the old refusal, and nothing changes for anybody
            // who does not go and tick it.
            "ALTER TABLE profiles ADD COLUMN allow_no_proxy INTEGER NOT NULL DEFAULT 0",
            // Machine fields set by hand, as one JSON object. '{}' is "as the
            // persona has it", which is every profile made before this.
            "ALTER TABLE profiles ADD COLUMN overrides TEXT NOT NULL DEFAULT '{}'",
        ] {
            let _ = sqlx::query(stmt).execute(&self.pool).await;
        }

        // This new observation must either migrate atomically or report the
        // actual failure; silently skipping it would break the token list later.
        let mut usage_schema=self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let usage_column: i64=sqlx::query_scalar("SELECT count(*) FROM pragma_table_info('api_tokens') WHERE name='last_used_at'")
            .fetch_one(&mut *usage_schema).await?;
        if usage_column==0 {
            sqlx::query("ALTER TABLE api_tokens ADD COLUMN last_used_at INTEGER").execute(&mut *usage_schema).await?;
        }
        usage_schema.commit().await?;

        self.allow_profiles_without_a_project().await?;
        self.migrate_device_leases().await?;
        self.migrate_profile_groups().await?;
        self.migrate_profile_identity().await?;
        Ok(())
    }

    /// Relax `profiles.project_id` to nullable on databases that predate it.
    ///
    /// SQLite cannot alter a column constraint, so this is the documented
    /// twelve-step rebuild — and it is worth the risk exactly once, because the
    /// alternative is that deleting a project keeps taking its profiles with
    /// it. Columns are named explicitly: a database from before the groups
    /// removal still carries `group_name`, and `INSERT INTO ... SELECT *` would
    /// line the columns up wrongly and quietly move data between fields.
    ///
    /// Idempotent — it inspects the existing schema and returns immediately
    /// once the column is already nullable, which is every start after the
    /// first.
    async fn allow_profiles_without_a_project(&self) -> anyhow::Result<()> {
        let notnull: Option<i64> = sqlx::query_scalar(
            "SELECT \"notnull\" FROM pragma_table_info('profiles') WHERE name = 'project_id'",
        )
        .fetch_optional(&self.pool)
        .await?;
        if notnull != Some(1) {
            return Ok(());
        }

        tracing::info!("migrating: a profile may now live outside a project");
        // Foreign keys off for the swap, and the whole thing in one
        // transaction: a database left holding profiles_new and no profiles is
        // an application that will not start again.
        sqlx::raw_sql("PRAGMA foreign_keys = OFF").execute(&self.pool).await?;
        let result = sqlx::raw_sql(
            r#"
            BEGIN;
            CREATE TABLE profiles_new (
                id             TEXT PRIMARY KEY,
                project_id     TEXT REFERENCES projects(id) ON DELETE SET NULL,
                name           TEXT NOT NULL,
                notes          TEXT NOT NULL DEFAULT '',
                tags           TEXT NOT NULL DEFAULT '[]',
                persona_id     TEXT NOT NULL,
                fp_seed        INTEGER NOT NULL,
                proxy_id       TEXT REFERENCES proxies(id) ON DELETE SET NULL,
                timezone       TEXT,
                languages      TEXT,
                start_urls     TEXT NOT NULL DEFAULT '[]',
                last_opened_at TEXT,
                created_at     TEXT NOT NULL,
                deleted_at     TEXT
            );
            INSERT INTO profiles_new
                (id, project_id, name, notes, tags, persona_id, fp_seed, proxy_id,
                 timezone, languages, start_urls, last_opened_at, created_at, deleted_at)
            SELECT
                 id, project_id, name, notes, tags, persona_id, fp_seed, proxy_id,
                 timezone, languages, start_urls, last_opened_at, created_at, deleted_at
            FROM profiles;
            DROP TABLE profiles;
            ALTER TABLE profiles_new RENAME TO profiles;
            CREATE INDEX IF NOT EXISTS profiles_by_project ON profiles(project_id);
            COMMIT;
            "#,
        )
        .execute(&self.pool)
        .await;
        sqlx::raw_sql("PRAGMA foreign_keys = ON").execute(&self.pool).await?;
        result?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // projects
    // -----------------------------------------------------------------------

    pub async fn projects(&self) -> anyhow::Result<Vec<Project>> {
        let rows = sqlx::query(
            "SELECT p.id, p.name, p.notes,
                    (SELECT count(*) FROM profiles f
                      WHERE f.project_id = p.id AND f.deleted_at IS NULL) AS n
             FROM projects p WHERE p.deleted_at IS NULL ORDER BY p.name",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| Project {
                id: r.get("id"),
                name: r.get("name"),
                notes: r.get("notes"),
                profile_count: r.get("n"),
            })
            .collect())
    }

    pub async fn create_project(&self, name: &str, notes: &str) -> anyhow::Result<String> {
        let mut connection = self.pool.acquire().await?;
        Self::create_project_in(name, notes, &mut connection).await
    }

    async fn create_project_in(name: &str, notes: &str, connection: &mut sqlx::SqliteConnection) -> anyhow::Result<String> {
        let id = new_id();
        sqlx::query("INSERT INTO projects (id, name, notes, created_at) VALUES (?, ?, ?, ?)")
            .bind(&id)
            .bind(name)
            .bind(notes)
            .bind(now())
            .execute(&mut *connection)
            .await?;
        Ok(id)
    }

    pub async fn rename_project(&self, id: &str, name: &str, notes: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE projects SET name = ?, notes = ? WHERE id = ?")
            .bind(name)
            .bind(notes)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Hide a project. Its profiles stay.
    ///
    /// This deleted them too, once, and that was wrong in the way that only
    /// becomes obvious when you say it out loud: a project is a folder, and
    /// deleting a folder is not a reason to destroy what was filed in it. The
    /// profile is the asset — months of a warmed account — and it survives
    /// every organisational decision made about it. They become profiles in no
    /// project, which the Profiles list shows exactly like the rest.
    pub async fn delete_project(&self, id: &str) -> anyhow::Result<u64> {
        let mut tx = self.pool.begin().await?;
        let detached = sqlx::query(
            "UPDATE profiles SET project_id = NULL WHERE project_id = ? AND deleted_at IS NULL",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        sqlx::query("UPDATE projects SET deleted_at = ? WHERE id = ?")
            .bind(now())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(detached)
    }

    /// The project a fresh installation starts in, created on demand.
    ///
    /// Without it the first run would open on an empty sidebar and a "create a
    /// project" step that answers a question nobody asked — someone launching an
    /// anti-detect browser wants a profile, not a folder.
    pub async fn default_project(&self) -> anyhow::Result<String> {
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT id FROM projects WHERE deleted_at IS NULL ORDER BY created_at LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await?;

        match existing {
            Some(id) => Ok(id),
            None => self.create_project("My profiles", "").await,
        }
    }

    // -----------------------------------------------------------------------
    // proxies
    // -----------------------------------------------------------------------

    pub async fn proxies(&self) -> anyhow::Result<Vec<Proxy>> {
        let rows = sqlx::query(
            "SELECT id, name, kind, host, port, username, password, last_country, last_ip,
                    last_timezone,
                    rotate_url, checker_url
             FROM proxies WHERE deleted_at IS NULL ORDER BY name",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(|r| self.open_proxy(row_to_proxy(r))).collect())
    }

    /// Fetch only one bounded API window. Cursor ordering and filtering happen
    /// in SQLite so a caller cannot force the HTTP service to decrypt or sort
    /// the entire saved proxy inventory before returning a page.
    pub async fn api_proxies_page(&self, spec: &ApiPageSpec) -> anyhow::Result<ApiPage<ApiProxyRow>> {
        anyhow::ensure!((1..=200).contains(&spec.limit), "api.queryInvalid");
        let sort = match spec.sort.as_str() {
            "id" => "id",
            "name" => "name",
            "kind" => "kind",
            "country" => "COALESCE(last_country, '')",
            _ => anyhow::bail!("api.queryInvalid"),
        };
        let direction = if spec.descending { "DESC" } else { "ASC" };
        let comparison = if spec.descending { "<" } else { ">" };
        let mut query = sqlx::QueryBuilder::new(
            "SELECT id,name,kind,host,port,username,NULL AS password,last_country,last_ip,last_timezone,last_location,\
             NULL AS rotate_url,NULL AS checker_url,\
             ((username IS NOT NULL AND username!='') OR (password IS NOT NULL AND password!='')) AS has_credentials,\
             (rotate_url IS NOT NULL AND rotate_url!='') AS has_rotation,\
             (checker_url IS NOT NULL AND checker_url!='') AS has_custom_checker \
             FROM proxies WHERE deleted_at IS NULL",
        );
        if let Some(kind) = spec.kind.as_deref() {
            query.push(" AND lower(kind)=lower(").push_bind(kind).push(")");
        }
        if let Some(country) = spec.country.as_deref() {
            query.push(" AND lower(COALESCE(last_country,''))=lower(")
                .push_bind(country)
                .push(")");
        }
        if let Some(search) = spec.search.as_deref() {
            query.push(" AND (instr(lower(id),lower(")
                .push_bind(search)
                .push("))>0 OR instr(lower(name),lower(")
                .push_bind(search)
                .push("))>0 OR instr(lower(host),lower(")
                .push_bind(search)
                .push("))>0)");
        }
        if let Some((value, id)) = &spec.cursor {
            query
                .push(" AND ((")
                .push(sort)
                .push(" COLLATE NOCASE ")
                .push(comparison)
                .push(" ")
                .push_bind(value)
                .push(" COLLATE NOCASE) OR (")
                .push(sort)
                .push(" COLLATE NOCASE = ")
                .push_bind(value)
                .push(" COLLATE NOCASE AND id ")
                .push(comparison)
                .push(" ")
                .push_bind(id)
                .push("))");
        }
        query
            .push(" ORDER BY ")
            .push(sort)
            .push(" COLLATE NOCASE ")
            .push(direction)
            .push(", id ")
            .push(direction)
            .push(" LIMIT ")
            .push_bind((spec.limit + 1) as i64);
        let rows = query.build().fetch_all(&self.pool).await?;
        let mut rows: Vec<ApiProxyRow> = rows
            .iter()
            .map(|row| ApiProxyRow {
                proxy: row_to_proxy(row),
                has_credentials: row.get("has_credentials"),
                has_rotation: row.get("has_rotation"),
                has_custom_checker: row.get("has_custom_checker"),
            })
            .collect();
        let has_more = rows.len() > spec.limit;
        rows.truncate(spec.limit);
        Ok(ApiPage { rows, has_more })
    }

    /// Profile API pages share the profile-list projection, but apply the
    /// filter, cursor and limit before loading rows instead of paging an
    /// unbounded desktop list in memory.
    pub async fn api_profiles_page(&self, spec: &ApiPageSpec) -> anyhow::Result<ApiPage<ApiProfileRow>> {
        anyhow::ensure!((1..=200).contains(&spec.limit), "api.queryInvalid");
        let sort = match spec.sort.as_str() {
            "id" => "f.id",
            "name" => "f.name",
            "status" => "f.status",
            "created_time" => "f.created_at",
            "last_open_time" => "COALESCE(f.last_opened_at,'')",
            _ => anyhow::bail!("api.queryInvalid"),
        };
        let direction = if spec.descending { "DESC" } else { "ASC" };
        let comparison = if spec.descending { "<" } else { ">" };
        let mut query = sqlx::QueryBuilder::new(
            r#"SELECT f.created_at, f.id, f.project_id, f.name, f.notes, f.tags, f.blocklists, f.status, f.persona_id, f.fp_seed,
                    f.timezone, f.languages, f.overrides, f.start_urls, f.allow_no_proxy, f.last_opened_at,
                    pp.pool_id AS proxy_pool_id, pool.name AS proxy_pool_name, p.name AS project_name,
                    x.id AS px_id, x.name AS px_name, x.kind AS px_kind, x.host AS px_host,
                    x.port AS px_port, x.username AS px_user, NULL AS px_pass,
                    x.last_country AS px_country, x.last_ip AS px_ip, x.last_timezone AS px_tz, x.last_location AS px_loc,
                    ((x.username IS NOT NULL AND x.username!='') OR (x.password IS NOT NULL AND x.password!='')) AS px_has_credentials,
                    (x.rotate_url IS NOT NULL AND x.rotate_url!='') AS px_has_rotation
             FROM profiles f
             LEFT JOIN projects p ON p.id=f.project_id AND p.deleted_at IS NULL
             LEFT JOIN profile_proxy_pools pp ON pp.profile_id=f.id
             LEFT JOIN proxy_pools pool ON pool.id=pp.pool_id AND pool.deleted_at IS NULL
             LEFT JOIN proxies x ON x.id=f.proxy_id AND x.deleted_at IS NULL
             WHERE f.deleted_at IS NULL"#,
        );
        if let Some(project_id) = spec.project_id.as_deref() {
            query.push(" AND f.project_id=").push_bind(project_id);
        }
        if let Some(group) = &spec.group {
            match group {
                Some(id) => { query.push(" AND EXISTS(SELECT 1 FROM profile_group_members gm WHERE gm.profile_id=f.id AND gm.group_id=").push_bind(id).push(")"); }
                None => { query.push(" AND NOT EXISTS(SELECT 1 FROM profile_group_members gm WHERE gm.profile_id=f.id AND gm.group_id IS NOT NULL)"); }
            }
        }
        if let Some(status) = spec.status.as_deref() {
            query.push(" AND lower(f.status)=lower(").push_bind(status).push(")");
        }
        if let Some(search) = spec.search.as_deref() {
            query.push(" AND (instr(lower(f.id),lower(")
                .push_bind(search)
                .push("))>0 OR instr(lower(f.name),lower(")
                .push_bind(search)
                .push("))>0 OR instr(lower(f.notes),lower(")
                .push_bind(search)
                .push("))>0 OR instr(lower(f.status),lower(")
                .push_bind(search)
                .push("))>0)");
        }
        if let Some((value, id)) = &spec.cursor {
            query
                .push(" AND ((")
                .push(sort)
                .push(" COLLATE NOCASE ")
                .push(comparison)
                .push(" ")
                .push_bind(value)
                .push(" COLLATE NOCASE) OR (")
                .push(sort)
                .push(" COLLATE NOCASE = ")
                .push_bind(value)
                .push(" COLLATE NOCASE AND f.id ")
                .push(comparison)
                .push(" ")
                .push_bind(id)
                .push("))");
        }
        query
            .push(" ORDER BY ")
            .push(sort)
            .push(" COLLATE NOCASE ")
            .push(direction)
            .push(", f.id ")
            .push(direction)
            .push(" LIMIT ")
            .push_bind((spec.limit + 1) as i64);
        if let Some(offset) = spec.offset {
            anyhow::ensure!(offset <= 100_000, "api.queryInvalid");
            query.push(" OFFSET ").push_bind(offset as i64);
        }
        let rows = query.build().fetch_all(&self.pool).await?;
        let mut rows: Vec<ApiProfileRow> = rows
            .into_iter()
            .map(|row| {
                let proxy_has_credentials = row.get("px_has_credentials");
                let proxy_has_rotation = row.get("px_has_rotation");
                ApiProfileRow {
                    created_at: row.get("created_at"),
                    profile: row_to_profile(row),
                    proxy_has_credentials,
                    proxy_has_rotation,
                }
            })
            .collect();
        let has_more = rows.len() > spec.limit;
        rows.truncate(spec.limit);
        Ok(ApiPage { rows, has_more })
    }

    pub async fn proxy_references_for(
        &self,
        ids: &[String],
    ) -> anyhow::Result<std::collections::HashMap<String, Vec<String>>> {
        if ids.is_empty() {
            return Ok(Default::default());
        }
        let mut query = sqlx::QueryBuilder::new(
            "SELECT proxy_id, profile_id FROM (\
               SELECT proxy_id, id AS profile_id FROM profiles WHERE deleted_at IS NULL AND proxy_id IN (",
        );
        {
            let mut separated = query.separated(",");
            for id in ids { separated.push_bind(id); }
        }
        query.push(") UNION SELECT proxy_id,COALESCE(profile_id,device_id) FROM proxy_leases WHERE state IN ('reserved','active','recovery_required') AND proxy_id IN (");
        {
            let mut separated = query.separated(",");
            for id in ids { separated.push_bind(id); }
        }
        query.push(") UNION SELECT proxy_id,id FROM android_devices WHERE proxy_id IN (");
        {let mut separated=query.separated(",");for id in ids{separated.push_bind(id);}}
        query.push(")) ORDER BY proxy_id,profile_id");
        let rows: Vec<(String, String)> = query.build_query_as().fetch_all(&self.pool).await?;
        let mut result = std::collections::HashMap::<String, Vec<String>>::new();
        for (proxy_id, profile_id) in rows {
            result.entry(proxy_id).or_default().push(profile_id);
        }
        Ok(result)
    }

    pub async fn local_values(
        &self,
        keys: &[String],
    ) -> anyhow::Result<std::collections::HashMap<String, serde_json::Value>> {
        if keys.is_empty() {
            return Ok(Default::default());
        }
        let mut query = sqlx::QueryBuilder::new("SELECT key,value FROM agent_settings WHERE key IN (");
        {
            let mut separated = query.separated(",");
            for key in keys { separated.push_bind(key); }
        }
        query.push(")");
        let rows: Vec<(String, String)> = query.build_query_as().fetch_all(&self.pool).await?;
        let mut result = std::collections::HashMap::new();
        for (key, sealed) in rows {
            anyhow::ensure!(self.vault.opens(&sealed), "Unlock the local vault to read saved proxy observations");
            let value = serde_json::from_str(&self.vault.open_value(&sealed))
                .map_err(|_| anyhow::anyhow!("A saved local observation is unreadable"))?;
            result.insert(key, value);
        }
        Ok(result)
    }

    /// One saved proxy, opened only for an action that needs its credential.
    pub async fn proxy(&self, id: &str) -> anyhow::Result<Option<Proxy>> {
        let row = sqlx::query(
            "SELECT id, name, kind, host, port, username, password, last_country, last_ip, \
                    last_timezone, rotate_url, checker_url \
             FROM proxies WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(|row| self.open_proxy(row_to_proxy(row))))
    }

    pub async fn rotating_proxy_ids(&self) -> anyhow::Result<std::collections::HashSet<String>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM proxies WHERE deleted_at IS NULL AND rotate_url IS NOT NULL AND rotate_url != ''",
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect())
    }

    pub async fn upsert_proxy(&self, p: &Proxy) -> anyhow::Result<String> {
        let mut connection = self.pool.acquire().await?;
        self.upsert_proxy_in(p, &mut connection).await
    }

    async fn upsert_proxy_in(&self, p: &Proxy, connection: &mut sqlx::SqliteConnection) -> anyhow::Result<String> {
        let id = if p.id.is_empty() { new_id() } else { p.id.clone() };
        // A secret this machine cannot open right now was shown to the form as
        // blank, and the form sends the blank back. Writing it would turn "the
        // keychain refused once" into "the password is gone": a tester re-typed
        // every proxy password after an update (15.10.2026). Kept as stored
        // unless something new was typed in its place.
        let stored: Option<(Option<String>, Option<String>)> = if p.id.is_empty() {
            None
        } else {
            sqlx::query_as("SELECT password, rotate_url FROM proxies WHERE id = ?")
                .bind(&id)
                .fetch_optional(&mut *connection)
                .await?
        };
        let (old_password, old_rotate) = stored.unwrap_or((None, None));
        let secret = |incoming: Option<&str>, old: Option<String>| -> Option<String> {
            match (incoming.filter(|v| !v.is_empty()), old) {
                (None, Some(old)) if !self.vault.opens(&old) => {
                    tracing::warn!(proxy = %p.name, "kept a stored secret this machine cannot open; nothing new was typed");
                    Some(old)
                }
                // Sealed on the way in. A value already stored as plaintext by
                // an older build is rewritten sealed the first time its proxy
                // is saved -- which is why there is no migration step to fail
                // on someone's laptop.
                _ => incoming.map(|v| self.vault.seal(v)),
            }
        };
        let password = secret(p.password.as_deref(), old_password);
        let rotate_url = secret(p.rotate_url.as_deref(), old_rotate);
        sqlx::query(
            "INSERT INTO proxies
                (id, name, kind, host, port, username, password, rotate_url, checker_url, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name, kind = excluded.kind, host = excluded.host,
                port = excluded.port, username = excluded.username,
                password = excluded.password, rotate_url = excluded.rotate_url,
                checker_url = excluded.checker_url, deleted_at = NULL",
        )
        .bind(&id)
        .bind(&p.name)
        .bind(&p.kind)
        .bind(&p.host)
        .bind(p.port as i64)
        .bind(&p.username)
        .bind(password)
        .bind(rotate_url)
        .bind(&p.checker_url)
        .bind(now())
        .execute(&mut *connection)
        .await?;
        Ok(id)
    }

    /// One atomic, explicitly requested session change; never a check side effect.
    /// `None` means the caller's snapshot changed or the generated id collided.
    pub async fn replace_proxy_session(
        &self, id: &str, expected_revision: &str, session: &str,
    ) -> anyhow::Result<Option<fury_shared::proxy_session::SessionInfo>> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let row = sqlx::query("SELECT id,name,kind,host,port,username,password,last_country,last_ip,last_timezone,rotate_url,checker_url FROM proxies WHERE id=? AND deleted_at IS NULL")
            .bind(id).fetch_optional(&mut *tx).await?;
        let Some(row) = row else { return Ok(None); };
        for key in ["password", "rotate_url"] {
            if let Some(secret)=row.get::<Option<String>,_>(key) {
                anyhow::ensure!(self.vault.opens(&secret), "Unlock the local vault before changing a proxy session");
            }
        }
        let mut proxy = self.open_proxy(row_to_proxy(&row));
        let parsed = fury_shared::proxy_list::parse_line(&proxy.url())?;
        if fury_shared::proxy_session::revision(&parsed) != expected_revision { return Ok(None); }
        let Some(username) = fury_shared::proxy_session::replace(&parsed, session) else { return Ok(None); };
        if proxy.username.as_deref() == Some(username.as_str()) { return Ok(None); }
        let duplicates: i64 = sqlx::query_scalar("SELECT count(*) FROM proxies WHERE username=? AND host=? AND port=? AND id!=? AND deleted_at IS NULL")
            .bind(&username).bind(&proxy.host).bind(i64::from(proxy.port)).bind(id).fetch_one(&mut *tx).await?;
        if duplicates != 0 { return Ok(None); }
        sqlx::query("UPDATE proxies SET username=?,last_ip=NULL,last_country=NULL,last_timezone=NULL,last_location=NULL,checked_at=NULL WHERE id=?")
            .bind(&username).bind(id).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM agent_settings WHERE key=?").bind(format!("proxy_check:{id}")).execute(&mut *tx).await?;
        proxy.username = Some(username);
        let current = fury_shared::proxy_list::parse_line(&proxy.url())?;
        let info = fury_shared::proxy_session::describe(&current)
            .ok_or_else(||anyhow::anyhow!("The generated session format is invalid"))?;
        tx.commit().await?;
        Ok(Some(info))
    }

    // -----------------------------------------------------------------------
    // Credentials
    // -----------------------------------------------------------------------

    pub async fn credentials(&self, profile_id: &str) -> anyhow::Result<Vec<Credential>> {
        let rows: Vec<Credential> = sqlx::query_as(
            "SELECT id, profile_id, label, site, username, password, totp, notes
             FROM credentials WHERE profile_id = ? ORDER BY label",
        )
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|c| self.open_credential(c)).collect())
    }

    pub async fn upsert_credential(&self, c: &Credential) -> anyhow::Result<String> {
        let mut connection = self.pool.acquire().await?;
        self.upsert_credential_in(c, &mut connection).await
    }

    pub async fn credential(&self, profile_id: &str, id: &str) -> anyhow::Result<Option<Credential>> {
        Ok(self.credential_snapshot(profile_id, id).await?.map(|(c, _)| c))
    }

    pub async fn credential_snapshot(&self, profile_id: &str, id: &str) -> anyhow::Result<Option<(Credential, [u8; 32])>> {
        use sha2::{Digest, Sha256};
        let row = sqlx::query_as(
            "SELECT id, profile_id, label, site, username, password, totp, notes
             FROM credentials WHERE profile_id = ? AND id = ?",
        )
        .bind(profile_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|c| {
            // Include the sealed revision, not just plaintext equality. Editing
            // back or deleting/recreating the same login must retire consent.
            let revision = Sha256::digest(serde_json::to_vec(&c)?).into();
            Ok((self.open_credential(c), revision))
        }).transpose()
    }

    async fn upsert_credential_in(&self, c: &Credential, connection: &mut sqlx::SqliteConnection) -> anyhow::Result<String> {
        let id = if c.id.is_empty() { new_id() } else { c.id.clone() };

        // Normalised on the way in, not on the way out. A seed pasted as a bare
        // base32 string carries no digits, period or hash, and storing it as
        // pasted means guessing them at every read; storing the URI means the
        // parameters travel with the secret and a seed that came from a
        // SHA-256 issuer keeps saying so.
        //
        // It also refuses here, in front of the person who pasted it, rather
        // than at the moment they need a code to log in.
        let totp = match c.totp.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            Some(raw) => Some(fury_shared::totp::Totp::parse(raw)?.to_uri()),
            None => None,
        };

        let done = sqlx::query(
            "INSERT INTO credentials
                (id, profile_id, label, site, username, password, totp, notes, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                label = excluded.label, site = excluded.site,
                username = excluded.username, password = excluded.password,
                totp = excluded.totp, notes = excluded.notes,
                updated_at = excluded.updated_at
             WHERE credentials.profile_id = excluded.profile_id",
        )
        .bind(&id)
        .bind(&c.profile_id)
        .bind(&c.label)
        .bind(&c.site)
        .bind(&c.username)
        .bind(c.password.as_deref().filter(|v| !v.is_empty()).map(|v| self.vault.seal(v)))
        .bind(totp.as_deref().map(|v| self.vault.seal(v)))
        .bind(&c.notes)
        .bind(now())
        .bind(now())
        .execute(connection)
        .await?;
        anyhow::ensure!(done.rows_affected() == 1, "api.credentialConflict");
        Ok(id)
    }

    pub async fn delete_credential(&self, profile_id: &str, id: &str) -> anyhow::Result<()> {
        // Hard delete, unlike a profile. A login somebody removed is a login
        // they meant to remove, and a soft-deleted password is a password still
        // in the file.
        // Both identifiers belong to the operator's current environment.
        let done = sqlx::query("DELETE FROM credentials WHERE id = ? AND profile_id = ?")
            .bind(id)
            .bind(profile_id)
            .execute(&self.pool)
            .await?;
        anyhow::ensure!(done.rows_affected() == 1, "api.resourceNotFound");
        Ok(())
    }

    fn open_credential(&self, mut c: Credential) -> Credential {
        c.password = c.password.map(|v| self.vault.open_value(&v));
        c.totp = c.totp.map(|v| self.vault.open_value(&v));
        c
    }

    /// Unseal the two secret columns.
    fn open_proxy(&self, mut p: Proxy) -> Proxy {
        p.password = p.password.map(|v| self.vault.open_value(&v));
        p.rotate_url = p.rotate_url.map(|v| self.vault.open_value(&v));
        p
    }

    /// Remember what a proxy's exit looked like.
    ///
    /// Stored so a launch does not have to ask the network what timezone to
    /// claim every single time. A profile that follows its exit needs the
    /// answer before the browser starts, and a round trip in front of every
    /// launch is a round trip an operator waits through fifty times a day.
    pub async fn record_exit(
        &self,
        proxy_id: &str,
        ip: Option<&str>,
        country: Option<&str>,
        timezone: Option<&str>,
        location: Option<&str>,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE proxies SET last_ip = ?, last_country = ?, last_timezone = ?, \
                    last_location = ?, checked_at = ? WHERE id = ?",
        )
        .bind(ip)
        .bind(country)
        .bind(timezone)
        .bind(location)
        .bind(now())
        .bind(proxy_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The machine key, shared rather than rebuilt: a second vault would seal
    /// values the first could not open.
    pub fn vault(&self) -> &crate::vault::Vault {
        &self.vault
    }

    /// SQLite's own snapshot operation includes committed WAL content. A file
    /// copy of fury.db alone does not, and checkpointing is not a snapshot.
    pub(crate) async fn backup_snapshot(&self, dest: &Path) -> anyhow::Result<()> {
        anyhow::ensure!(!dest.exists(), "backup.destinationExists");
        sqlx::query("VACUUM INTO ?").bind(dest.to_string_lossy().as_ref())
            .execute(&self.pool).await?;
        fury_platform::perms::owner_only_file(dest)?;
        Ok(())
    }

    /// Counts, profiles and carried cookie keys come from the same SQLite
    /// snapshot, not a second read of a live store that may already have edits.
    pub(crate) async fn backup_inventory(path: &Path, key: [u8; 32]) -> anyhow::Result<(Vec<Profile>, usize, std::collections::BTreeMap<String, [u8; 32]>)> {
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(
            SqliteConnectOptions::new().filename(path).read_only(true).pragma("trusted_schema", "OFF")).await?;
        let snapshot = Self { pool, vault: std::sync::Arc::new(crate::vault::Vault::from_backup_key(key)) };
        let result = async {
            let mut connection = snapshot.pool.acquire().await?;
            Self::check_snapshot_secrets(&mut connection, &snapshot.vault).await?;
            drop(connection);
            let mut profiles = snapshot.profiles(None).await?;
            profiles.extend(snapshot.deleted_profiles().await?);
            let proxies = snapshot.proxies().await?.len();
            let mut keys = std::collections::BTreeMap::new();
            for profile in &profiles {
                if let Some(key) = snapshot.local_cookie_key(&profile.id).await? { keys.insert(profile.id.clone(), key); }
            }
            anyhow::Ok((profiles, proxies, keys))
        }.await;
        snapshot.pool.close().await;
        result
    }

    async fn check_snapshot_secrets(connection: &mut sqlx::SqliteConnection, source: &crate::vault::Vault) -> anyhow::Result<()> {
        for (table, _, columns) in VAULT_COLUMNS {
            if *table=="android_devices" && sqlx::query_scalar::<_,i64>("SELECT count(*) FROM sqlite_master WHERE type='table' AND name='android_devices'").fetch_one(&mut *connection).await?==0 {continue;}
            for column in *columns {
                let values: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT {column} FROM {table} WHERE {column} IS NOT NULL")))
                    .fetch_all(&mut *connection).await?;
                anyhow::ensure!(values.iter().all(|value| !value.starts_with("fury:v1:") || source.opens(value)), "backup.sourceVaultInvalid");
            }
        }
        Ok(())
    }

    /// A restored local profile may carry its own cookie key. A locked or
    /// malformed saved key is an error, never permission to try the OS key.
    pub(crate) async fn local_cookie_key(&self, id: &str) -> anyhow::Result<Option<[u8; 32]>> {
        self.local_value(&format!("profile_cookie_key:{id}")).await?.map(|value| {
            let raw = value.as_str().ok_or_else(|| anyhow::anyhow!("backup.cookieKeyInvalid"))?;
            crate::bundle::decode_key(raw).ok_or_else(|| anyhow::anyhow!("backup.cookieKeyInvalid"))
        }).transpose()
    }

    /// Re-encrypt only a staged snapshot, under the destination machine's
    /// vault. No live store is closed, replaced or rewritten during recovery.
    pub(crate) async fn restore_snapshot_vault(
        path: &Path, source: &crate::vault::Vault, target: &crate::vault::Vault,
        cookie_keys: &std::collections::BTreeMap<String, String>,
    ) -> anyhow::Result<()> {
        use sqlx::Connection;
        anyhow::ensure!(target.available(), "backup.unlockVault");
        let options = SqliteConnectOptions::new().filename(path).foreign_keys(true)
            .pragma("trusted_schema", "OFF").journal_mode(sqlx::sqlite::SqliteJournalMode::Delete);
        let mut connection = sqlx::SqliteConnection::connect_with(&options).await?;
        let result = async {
            let integrity: String = sqlx::query_scalar("PRAGMA integrity_check").fetch_one(&mut connection).await?;
            anyhow::ensure!(integrity == "ok", "backup.databaseInvalid");
            let mut tx = connection.begin().await?;
            // These are the entire local Store's sealed-column registry, not
            // arbitrary table/column names from an untrusted manifest.
            for (table, key, columns) in VAULT_COLUMNS {
                if *table=="android_devices" && sqlx::query_scalar::<_,i64>("SELECT count(*) FROM sqlite_master WHERE type='table' AND name='android_devices'").fetch_one(&mut *tx).await?==0 {continue;}
                for column in *columns {
                    let rows: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {key}, {column} FROM {table} WHERE {column} IS NOT NULL")))
                        .fetch_all(&mut *tx).await?;
                    for (id, stored) in rows {
                        if *table == "agent_settings" && !stored.starts_with("fury:v1:") { continue; }
                        anyhow::ensure!(source.opens(&stored), "backup.sourceVaultInvalid");
                        let plain = source.open_value(&stored);
                        let sealed = target.seal(&plain);
                        anyhow::ensure!(sealed != plain, "backup.unlockVault");
                        sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE {table} SET {column}=? WHERE {key}=?")))
                            .bind(sealed).bind(id).execute(&mut *tx).await?;
                    }
                }
            }
            // Restoring a file is not permission to expose another HTTP API or
            // resume callers holding old tokens on a new installation.
            sqlx::query("DELETE FROM agent_settings WHERE key IN ('local_api_settings','local_api_node_id','backup_policy','backup_status','backup_history')")
                .execute(&mut *tx).await?;
            // Persist an explicit disabled setting: removing it alone would
            // re-enable an API inherited through the target process environment.
            sqlx::query("INSERT INTO agent_settings(key,value) VALUES('local_api_settings',?)")
                .bind(serde_json::to_string(&LocalApiSettings::default())?).execute(&mut *tx).await?;
            sqlx::query("UPDATE api_tokens SET revoked_at=COALESCE(revoked_at,strftime('%s','now'))")
                .execute(&mut *tx).await?;
            sqlx::query("DELETE FROM api_idempotency").execute(&mut *tx).await?;
            sqlx::query("DELETE FROM proxy_leases").execute(&mut *tx).await?;
            for (id, key) in cookie_keys {
                anyhow::ensure!(uuid::Uuid::parse_str(id).is_ok() && crate::bundle::decode_key(key).is_some(), "backup.cookieKeyInvalid");
                let found: i64 = sqlx::query_scalar("SELECT count(*) FROM profiles WHERE id=?")
                    .bind(id).fetch_one(&mut *tx).await?;
                anyhow::ensure!(found == 1, "backup.cookieKeyInvalid");
                let sealed = target.seal(&serde_json::to_string(key)?);
                sqlx::query("INSERT INTO agent_settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
                    .bind(format!("profile_cookie_key:{id}")).bind(sealed).execute(&mut *tx).await?;
            }
            tx.commit().await?;
            anyhow::Ok(())
        }.await;
        let closed = connection.close().await;
        result?; closed?; Ok(())
    }

    pub async fn front_proxy(&self) -> anyhow::Result<crate::front_proxy::Config> {
        let value: Option<String> = sqlx::query_scalar("SELECT value FROM agent_settings WHERE key = 'front_proxy'")
            .fetch_optional(&self.pool).await?;
        let Some(value) = value else { return Ok(Default::default()) };
        anyhow::ensure!(self.vault.opens(&value), "Unlock the local vault to read the front proxy; no direct fallback was used");
        let config: crate::front_proxy::Config = serde_json::from_str(&self.vault.open_value(&value))
            .map_err(|_| anyhow::anyhow!("The saved front proxy configuration is unreadable; no direct fallback was used"))?;
        config.validate()?;
        Ok(config)
    }

    /// Machine-only UI recovery/observations share the existing encrypted vault.
    /// Keys come from the caller, never a SQL fragment; locked data stays locked.
    pub async fn local_value(&self, key: &str) -> anyhow::Result<Option<serde_json::Value>> {
        let value: Option<String> = sqlx::query_scalar("SELECT value FROM agent_settings WHERE key = ?")
            .bind(key).fetch_optional(&self.pool).await?;
        value.map(|sealed| {
            anyhow::ensure!(self.vault.opens(&sealed), "Unlock the local vault to restore saved local work");
            serde_json::from_str(&self.vault.open_value(&sealed)).map_err(|_|anyhow::anyhow!("Saved local work is unreadable; it has not been overwritten"))
        }).transpose()
    }

    pub async fn save_local_value(&self, key: &str, value: Option<&serde_json::Value>) -> anyhow::Result<()> {
        if let Some(value) = value {
            let plain = serde_json::to_string(value)?;
            let sealed = self.vault.seal(&plain);
            anyhow::ensure!(sealed != plain, "Unlock the local vault before saving local work; plaintext storage is disabled");
            sqlx::query("INSERT INTO agent_settings(key,value) VALUES (?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
                .bind(key).bind(sealed).execute(&self.pool).await?;
        } else {
            sqlx::query("DELETE FROM agent_settings WHERE key=?").bind(key).execute(&self.pool).await?;
        }
        Ok(())
    }

    pub async fn clear_workflow_record(&self,run:&str) -> anyhow::Result<()> {
        uuid::Uuid::parse_str(run).map_err(|_|crate::workflow::error("wf.runMissing"))?;
        sqlx::query("DELETE FROM agent_settings WHERE key=? OR key GLOB ?")
            .bind(format!("workflow_run:{run}")).bind(format!("workflow_image:{run}:*"))
            .execute(&self.pool).await?;Ok(())
    }
    pub async fn cleanup_workflow_records(&self,keep:&std::collections::HashSet<String>) -> anyhow::Result<()> {
        let keys:Vec<String>=sqlx::query_scalar("SELECT key FROM agent_settings WHERE key GLOB 'workflow_run:*' OR key GLOB 'workflow_image:*' OR key GLOB 'workflow_snapshot:*'")
            .fetch_all(&self.pool).await?;
        let mut tx=self.pool.begin().await?;
        for key in keys {
            let run=key.strip_prefix("workflow_run:").or_else(||key.strip_prefix("workflow_snapshot:")).or_else(||key.strip_prefix("workflow_image:").and_then(|v|v.split_once(':').map(|(id,_)|id)));
            if run.is_some_and(|id|!keep.contains(id)) {
                sqlx::query("DELETE FROM agent_settings WHERE key=?").bind(key).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;Ok(())
    }
    pub async fn api_node_id(&self) -> anyhow::Result<String> {
        sqlx::query("INSERT OR IGNORE INTO agent_settings(key,value) VALUES('local_api_node_id',?)")
            .bind(uuid::Uuid::now_v7().to_string()).execute(&self.pool).await?;
        Ok(sqlx::query_scalar("SELECT value FROM agent_settings WHERE key='local_api_node_id'")
            .fetch_one(&self.pool).await?)
    }

    pub async fn local_api_settings(&self) -> anyhow::Result<Option<LocalApiSettings>> {
        let raw: Option<String> = sqlx::query_scalar(
            "SELECT value FROM agent_settings WHERE key='local_api_settings'",
        )
        .fetch_optional(&self.pool)
        .await?;
        raw.map(|value| serde_json::from_str(&value).map_err(Into::into))
            .transpose()
    }

    pub async fn save_local_api_settings(&self, settings: &LocalApiSettings) -> anyhow::Result<()> {
        let value = serde_json::to_string(settings)?;
        sqlx::query(
            "INSERT INTO agent_settings(key,value) VALUES ('local_api_settings',?) \
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        )
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn create_api_token(
        &self,
        name: &str,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<i64>,
    ) -> anyhow::Result<ApiTokenSummary> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty() && name.len() <= 160, "api.tokenNameInvalid");
        anyhow::ensure!(
            token_hash.len() == 64 && token_hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "api.tokenHashInvalid"
        );
        anyhow::ensure!(!scopes.is_empty() && scopes.len() <= 32, "api.scopesInvalid");
        let id = new_id();
        let created_at = time::OffsetDateTime::now_utc().unix_timestamp();
        let mut tx = self.pool.begin().await?;
        let active: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM api_tokens WHERE revoked_at IS NULL \
             AND (expires_at IS NULL OR expires_at > ?)",
        )
        .bind(created_at)
        .fetch_one(&mut *tx)
        .await?;
        anyhow::ensure!(active < 100, "api.tokenLimitReached");
        sqlx::query(
            "INSERT INTO api_tokens(id,name,token_hash,scopes,created_at,expires_at) \
             VALUES (?,?,?,?,?,?)",
        )
        .bind(&id)
        .bind(name)
        .bind(token_hash.to_ascii_lowercase())
        .bind(serde_json::to_string(scopes)?)
        .bind(created_at)
        .bind(expires_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(ApiTokenSummary {
            id,
            name: name.to_owned(),
            scopes: scopes.to_vec(),
            created_at,
            expires_at,
            revoked_at: None,
            last_used_at: None,
        })
    }

    pub async fn api_tokens(&self) -> anyhow::Result<Vec<ApiTokenSummary>> {
        let rows = sqlx::query(
            "SELECT id,name,scopes,created_at,expires_at,revoked_at,last_used_at \
             FROM api_tokens ORDER BY created_at DESC,id DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(ApiTokenSummary {
                    id: row.try_get("id")?,
                    name: row.try_get("name")?,
                    scopes: serde_json::from_str(row.try_get("scopes")?)?,
                    created_at: row.try_get("created_at")?,
                    expires_at: row.try_get("expires_at")?,
                    revoked_at: row.try_get("revoked_at")?,
                    last_used_at: row.try_get("last_used_at")?,
                })
            })
            .collect()
    }

    pub async fn api_token_scopes(
        &self,
        token_hash: &str,
        now: i64,
    ) -> anyhow::Result<Option<Vec<String>>> {
        let scopes: Option<String> = sqlx::query_scalar(
            "SELECT scopes FROM api_tokens WHERE token_hash=? AND revoked_at IS NULL \
             AND (expires_at IS NULL OR expires_at > ?)",
        )
        .bind(token_hash.to_ascii_lowercase())
        .bind(now)
        .fetch_optional(&self.pool)
        .await?;
        scopes.map(|value| serde_json::from_str(&value).map_err(Into::into))
            .transpose()
    }

    /// Observational metadata only: admission is not a successful business action.
    /// Read first so frequent polling does not take SQLite's write lock each time.
    pub async fn record_api_token_use(&self, token_hash: &str, now: i64) -> anyhow::Result<bool> {
        let hash = token_hash.to_ascii_lowercase();
        let recent: Option<(Option<i64>,)> = sqlx::query_as(
            "SELECT last_used_at FROM api_tokens WHERE token_hash=? AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>?)",
        ).bind(&hash).bind(now).fetch_optional(&self.pool).await?;
        match recent {
            None => return Ok(false),
            Some((Some(last),)) if now.saturating_sub(last) < 60 => return Ok(false),
            _ => {}
        }
        let updated=sqlx::query("UPDATE api_tokens SET last_used_at=? WHERE token_hash=? AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>?) AND (last_used_at IS NULL OR last_used_at<=?)")
            .bind(now).bind(&hash).bind(now).bind(now.saturating_sub(60)).execute(&self.pool).await?;
        Ok(updated.rows_affected() == 1)
    }

    pub async fn revoke_api_token(&self, id: &str) -> anyhow::Result<bool> {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let result = sqlx::query(
            "UPDATE api_tokens SET revoked_at=? WHERE id=? AND revoked_at IS NULL",
        )
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn claim_api_idempotency(
        &self,
        token_hash: &str,
        request_key: &str,
        payload_hash: &str,
        now: i64,
    ) -> anyhow::Result<ApiIdempotencyClaim> {
        anyhow::ensure!(
            !request_key.is_empty()
                && request_key.len() <= 128
                && request_key.bytes().all(|byte| (0x21..=0x7e).contains(&byte)),
            "api.idempotencyKeyInvalid"
        );
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("DELETE FROM api_idempotency WHERE created_at <= ?")
            .bind(now - 24 * 60 * 60)
            .execute(&mut *tx)
            .await?;
        let existing: Option<(String, Option<i64>, Option<String>)> = sqlx::query_as(
            "SELECT payload_hash,response_status,response_body FROM api_idempotency \
             WHERE token_hash=? AND request_key=?",
        )
        .bind(token_hash)
        .bind(request_key)
        .fetch_optional(&mut *tx)
        .await?;
        let result = match existing {
            Some((existing_hash, _, _)) if existing_hash != payload_hash => {
                ApiIdempotencyClaim::Conflict
            }
            Some((_, Some(status), Some(body))) => ApiIdempotencyClaim::Replay {
                status: u16::try_from(status).unwrap_or(500),
                body,
            },
            Some(_) => ApiIdempotencyClaim::Pending,
            None => {
                sqlx::query(
                    "INSERT INTO api_idempotency(token_hash,request_key,payload_hash,created_at) \
                     VALUES(?,?,?,?)",
                )
                .bind(token_hash)
                .bind(request_key)
                .bind(payload_hash)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                ApiIdempotencyClaim::New
            }
        };
        tx.commit().await?;
        Ok(result)
    }

    pub async fn finish_api_idempotency(
        &self,
        token_hash: &str,
        request_key: &str,
        status: u16,
        body: &str,
    ) -> anyhow::Result<bool> {
        let result = sqlx::query(
            "UPDATE api_idempotency SET response_status=?,response_body=? \
             WHERE token_hash=? AND request_key=? AND response_status IS NULL",
        )
        .bind(i64::from(status))
        .bind(body)
        .bind(token_hash)
        .bind(request_key)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn proxy_references(&self, id: &str) -> anyhow::Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM profiles WHERE proxy_id=? AND deleted_at IS NULL
             UNION
             SELECT COALESCE(profile_id,device_id) FROM proxy_leases
             WHERE proxy_id=? AND state IN ('reserved','active','recovery_required')
             UNION SELECT id FROM android_devices WHERE proxy_id=?",
        )
        .bind(id)
        .bind(id)
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn proxy_pool_references(&self, id: &str) -> anyhow::Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT pool_id FROM proxy_pool_members WHERE proxy_id=?",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn proxy_has_active_lease(&self, id: &str) -> anyhow::Result<bool> {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM proxy_leases WHERE proxy_id=?
             AND state IN ('reserved','active','recovery_required')",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await?;
        Ok(count > 0)
    }

    pub async fn save_proxy_pool(
        &self,
        id: Option<&str>,
        name: &str,
        members: &[ProxyPoolMemberInput],
    ) -> anyhow::Result<String> {
        let name = name.trim();
        anyhow::ensure!(
            !name.is_empty() && name.len() <= 80 && !name.chars().any(char::is_control),
            "pool.invalidName"
        );
        anyhow::ensure!(!members.is_empty() && members.len() <= 500, "pool.invalidMembers");
        let mut seen = std::collections::HashSet::new();
        for member in members {
            anyhow::ensure!(
                seen.insert(member.proxy_id.as_str()),
                "pool.duplicateMember"
            );
            anyhow::ensure!(
                matches!(
                    member.resource_kind.as_str(),
                    "fixed" | "session_template" | "dynamic_extracted"
                ),
                "pool.invalidResourceKind"
            );
        }

        let requested_id = id.filter(|id| !id.is_empty()).map(str::to_owned);
        let is_update = requested_id.is_some();
        let id = requested_id.unwrap_or_else(new_id);
        let created_at = now();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let existing: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM proxy_pools WHERE id=? AND deleted_at IS NULL",
        )
        .bind(&id)
        .fetch_one(&mut *tx)
        .await?;
        if is_update {
            anyhow::ensure!(existing == 1, "pool.missing");
            let active: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM proxy_leases WHERE pool_id=?
                 AND state IN ('reserved','active','recovery_required')",
            )
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?;
            anyhow::ensure!(active == 0, "pool.leaseActive");
            sqlx::query("UPDATE proxy_pools SET name=?,updated_at=? WHERE id=? AND deleted_at IS NULL")
                .bind(name)
                .bind(&created_at)
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    if e.to_string().contains("active_proxy_pool_name") {
                        anyhow::anyhow!("pool.duplicateName")
                    } else {
                        anyhow::anyhow!(e)
                    }
                })?;
            sqlx::query("DELETE FROM proxy_pool_members WHERE pool_id=?")
                .bind(&id)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query(
                "INSERT INTO proxy_pools(id,name,created_at,updated_at) VALUES(?,?,?,?)",
            )
            .bind(&id)
            .bind(name)
            .bind(&created_at)
            .bind(&created_at)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
            if e.to_string().contains("active_proxy_pool_name") {
                anyhow::anyhow!("pool.duplicateName")
            } else {
                anyhow::anyhow!(e)
            }
            })?;
        }

        for (position, member) in members.iter().enumerate() {
            let exists: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM proxies WHERE id=? AND deleted_at IS NULL",
            )
            .bind(&member.proxy_id)
            .fetch_one(&mut *tx)
            .await?;
            anyhow::ensure!(exists == 1, "pool.proxyMissing");
            sqlx::query(
                "INSERT INTO proxy_pool_members(pool_id,proxy_id,position,resource_kind,created_at)
                 VALUES(?,?,?,?,?)",
            )
            .bind(&id)
            .bind(&member.proxy_id)
            .bind(position as i64)
            .bind(&member.resource_kind)
            .bind(&created_at)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    pub async fn delete_proxy_pool(&self, id: &str) -> anyhow::Result<bool> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let active: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM proxy_leases WHERE pool_id=?
             AND state IN ('reserved','active','recovery_required')",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        anyhow::ensure!(active == 0, "pool.leaseActive");
        let assigned: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM profile_proxy_pools WHERE pool_id=?) + (SELECT count(*) FROM android_devices WHERE pool_id=?)",
        )
        .bind(id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        anyhow::ensure!(assigned == 0, "pool.profileBound");
        let result = sqlx::query("DELETE FROM proxy_pools WHERE id=? AND deleted_at IS NULL")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn proxy_pools(&self) -> anyhow::Result<Vec<ProxyPool>> {
        let rows = sqlx::query(
            "SELECT pp.id AS pool_id, pp.name AS pool_name,
                    (SELECT count(*) FROM profile_proxy_pools bound
                     JOIN profiles f ON f.id=bound.profile_id WHERE bound.pool_id=pp.id) AS profile_count,
                    (SELECT count(*) FROM profile_proxy_pools bound
                     JOIN profiles f ON f.id=bound.profile_id AND f.deleted_at IS NOT NULL
                     WHERE bound.pool_id=pp.id) AS trashed_profile_count,
                    m.proxy_id, m.position, m.resource_kind,
                    x.id IS NOT NULL AS proxy_available,
                    x.name AS proxy_name, x.kind AS proxy_kind, x.host AS proxy_host, x.port AS proxy_port,
                    l.id AS lease_id, l.state AS lease_state, l.profile_id AS lease_profile_id, f.name AS lease_profile_name,
                    l.owner_pid AS lease_owner_pid, l.device_id AS lease_device_id
             FROM proxy_pools pp
             LEFT JOIN proxy_pool_members m ON m.pool_id=pp.id
             LEFT JOIN proxies x ON x.id=m.proxy_id AND x.deleted_at IS NULL
             LEFT JOIN proxy_leases l ON l.pool_id=m.pool_id AND l.proxy_id=m.proxy_id
                 AND l.state IN ('reserved','active','recovery_required')
             LEFT JOIN profiles f ON f.id=l.profile_id AND f.deleted_at IS NULL
             WHERE pp.deleted_at IS NULL
             ORDER BY pp.name COLLATE NOCASE, m.position, m.proxy_id",
        )
        .fetch_all(&self.pool)
        .await?;
        let device_names = self.devices().await?.into_iter().map(|d|(d.id,d.name)).collect::<std::collections::HashMap<_,_>>();
        let mut order = Vec::new();
        let mut pools = std::collections::HashMap::<String, ProxyPool>::new();
        for row in rows {
            let id: String = row.get("pool_id");
            if !pools.contains_key(&id) {
                order.push(id.clone());
                pools.insert(
                    id.clone(),
                    ProxyPool {
                        id: id.clone(),
                        name: row.get("pool_name"),
                        profile_count: row.get("profile_count"),
                        trashed_profile_count: row.get("trashed_profile_count"),
                        members: Vec::new(),
                    },
                );
            }
            let Some(proxy_id) = row.try_get::<Option<String>, _>("proxy_id")? else {
                continue;
            };
            pools.get_mut(&id).unwrap().members.push(ProxyPoolMember {
                proxy_id,
                name: row.try_get::<Option<String>, _>("proxy_name")?.unwrap_or_else(|| "Unavailable proxy".into()),
                kind: row.try_get::<Option<String>, _>("proxy_kind")?.unwrap_or_default(),
                host: row.try_get::<Option<String>, _>("proxy_host")?.unwrap_or_default(),
                port: row.try_get::<Option<i64>, _>("proxy_port")?.unwrap_or_default() as u16,
                resource_kind: row.get("resource_kind"),
                position: row.get("position"),
                available: row.get("proxy_available"),
                lease_id: row.try_get("lease_id")?,
                lease_state: row.try_get("lease_state")?,
                lease_profile_id: row.try_get("lease_profile_id")?,
                lease_profile_name: row.try_get("lease_profile_name")?,
                lease_device_name: row.try_get::<Option<String>,_>("lease_device_id")?.and_then(|id|device_names.get(&id).cloned()),
                lease_device_id: row.try_get("lease_device_id")?,
                lease_owner_pid: row.try_get("lease_owner_pid")?,
            });
        }
        Ok(order
            .into_iter()
            .filter_map(|id| pools.remove(&id))
            .collect())
    }

    /// Reserve a free pool member atomically before a browser starts. The
    /// profile-to-pool binding remains stable; the active member is released
    /// after the runtime closes.
    pub async fn lease_proxy_for_profile(
        &self,
        pool_id: &str,
        profile_id: &str,
    ) -> anyhow::Result<Option<ProxyLease>> {
        self.lease_proxy(pool_id, Some(profile_id), None).await
    }

    pub async fn lease_proxy_for_device(&self, pool_id: &str, device_id: &str) -> anyhow::Result<Option<ProxyLease>> {
        self.lease_proxy(pool_id, None, Some(device_id)).await
    }

    async fn lease_proxy(&self, pool_id: &str, profile_id: Option<&str>, device_id: Option<&str>) -> anyhow::Result<Option<ProxyLease>> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        anyhow::ensure!(profile_id.is_some() ^ device_id.is_some(), "pool.invalidOwner");
        let bound: Option<String> = sqlx::query_scalar(
            if device_id.is_some() {"SELECT pool_id FROM android_devices WHERE id=?"} else {"SELECT pool_id FROM profile_proxy_pools WHERE profile_id=?"},
        )
        .bind(profile_id.or(device_id))
        .fetch_optional(&mut *tx)
        .await?;
        anyhow::ensure!(bound.as_deref() == Some(pool_id), "pool.profileBindingChanged");
        let existing: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM proxy_leases WHERE (profile_id=? OR device_id=?)
             AND state IN ('reserved','active','recovery_required')",
        )
        .bind(profile_id)
        .bind(device_id)
        .fetch_one(&mut *tx)
        .await?;
        anyhow::ensure!(existing == 0, "pool.leaseActive");
        let proxy_id: Option<String> = sqlx::query_scalar(
            "SELECT m.proxy_id FROM proxy_pool_members m
             JOIN proxies x ON x.id=m.proxy_id AND x.deleted_at IS NULL
             WHERE m.pool_id=?
               AND NOT EXISTS (SELECT 1 FROM proxy_leases l WHERE l.pool_id=m.pool_id AND l.proxy_id=m.proxy_id
                   AND l.state IN ('reserved','active','recovery_required'))
             ORDER BY m.position, m.proxy_id LIMIT 1",
        )
        .bind(pool_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(proxy_id) = proxy_id else {
            tx.commit().await?;
            return Ok(None);
        };
        let lease = ProxyLease {
            id: new_id(),
            pool_id: pool_id.into(),
            profile_id: profile_id.map(str::to_owned),
            device_id: device_id.map(str::to_owned),
            proxy_id,
            state: "reserved".into(),
            owner_pid: None,
        };
        sqlx::query(
            "INSERT INTO proxy_leases(id,pool_id,profile_id,device_id,proxy_id,state,owner_pid,created_at,updated_at)
             VALUES(?,?,?,?,?,?,?,?,?)",
        )
        .bind(&lease.id)
        .bind(&lease.pool_id)
        .bind(&lease.profile_id)
        .bind(&lease.device_id)
        .bind(&lease.proxy_id)
        .bind(&lease.state)
        .bind(lease.owner_pid)
        .bind(now())
        .bind(now())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(lease))
    }

    pub async fn activate_proxy_lease(&self, id: &str, owner_pid: u32) -> anyhow::Result<bool> {
        let result = sqlx::query(
            "UPDATE proxy_leases SET state='active',owner_pid=?,updated_at=? WHERE id=? AND state='reserved'",
        )
        .bind(i64::from(owner_pid))
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn release_proxy_lease(&self, id: &str) -> anyhow::Result<bool> {
        let result = sqlx::query(
            "DELETE FROM proxy_leases WHERE id=? AND state IN ('reserved','active')",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Do not reclaim a possibly live browser's proxy after a process restart.
    pub async fn mark_proxy_leases_for_recovery(&self) -> anyhow::Result<u64> {
        let result = sqlx::query(
            "UPDATE proxy_leases SET state='recovery_required',updated_at=?
             WHERE state IN ('reserved','active')",
        )
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    pub async fn mark_proxy_lease_for_recovery(
        &self,
        id: &str,
        owner_pid: Option<u32>,
    ) -> anyhow::Result<bool> {
        let result = sqlx::query(
            "UPDATE proxy_leases SET state='recovery_required',owner_pid=COALESCE(?,owner_pid),updated_at=?
             WHERE id=? AND state IN ('reserved','active')",
        )
        .bind(owner_pid.map(i64::from))
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn release_recovered_proxy_lease(
        &self,
        id: &str,
        confirmed_closed: bool,
    ) -> anyhow::Result<bool> {
        anyhow::ensure!(confirmed_closed, "pool.confirmCloseRequired");
        let device:Option<String>=sqlx::query_scalar("SELECT device_id FROM proxy_leases WHERE id=?").bind(id).fetch_optional(&self.pool).await?.flatten();
        anyhow::ensure!(device.is_none(),"device.recoveryRequired");
        let result = sqlx::query("DELETE FROM proxy_leases WHERE id=? AND state='recovery_required'")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn save_front_proxy(&self, config: &crate::front_proxy::Config) -> anyhow::Result<()> {
        config.validate()?;
        let plain = serde_json::to_string(config)?;
        let sealed = self.vault.seal(&plain);
        anyhow::ensure!(!config.has_credentials() || sealed != plain, "The local vault must be available before saving front proxy credentials");
        sqlx::query("INSERT INTO agent_settings (key, value) VALUES ('front_proxy', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(sealed).execute(&self.pool).await?;
        Ok(())
    }

    /// The vault itself, for the one caller that outlives the borrow: priming
    /// the key hands it to a thread.
    pub fn vault_handle(&self) -> &std::sync::Arc<crate::vault::Vault> {
        &self.vault
    }

    /// Whether secrets are actually being sealed, for the interface to report.
    pub fn vault_available(&self) -> bool {
        self.vault.available()
    }

    /// Saved proxies whose password or rotation link this machine cannot open
    /// now: they read back blank, and a launch through one sends no password.
    /// Said on screen, with a way to ask the keychain again.
    pub async fn unreadable_proxies(&self) -> anyhow::Result<Vec<String>> {
        let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT name, password, rotate_url FROM proxies WHERE deleted_at IS NULL ORDER BY name",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter(|(_, pw, rot)| [pw, rot].into_iter().flatten().any(|v| !self.vault.opens(v)))
            .map(|(name, _, _)| name)
            .collect())
    }

    pub async fn delete_proxy(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE proxies SET deleted_at = ? WHERE id = ?")
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // profiles
    // -----------------------------------------------------------------------

    /// Every profile, or one project's.
    ///
    /// `None` is the Profiles view and the default one: the flat list of
    /// everything on this machine, which is what an operator actually works
    /// from. Filtering by project is a narrowing of it, not the other way
    /// round.
    pub async fn profiles(&self, project_id: Option<&str>) -> anyhow::Result<Vec<Profile>> {
        let rows = sqlx::query(
            "SELECT f.id, f.project_id, f.name, f.notes, f.tags, f.blocklists, f.status, f.persona_id, f.fp_seed,
                    f.timezone, f.languages, f.overrides, f.start_urls, f.allow_no_proxy, f.last_opened_at,
                    pp.pool_id AS proxy_pool_id, pool.name AS proxy_pool_name,
                    p.name AS project_name,
                    x.id AS px_id, x.name AS px_name, x.kind AS px_kind, x.host AS px_host,
                    x.port AS px_port, x.username AS px_user, x.password AS px_pass,
                    x.last_country AS px_country, x.last_ip AS px_ip,
                    x.last_timezone AS px_tz, x.last_location AS px_loc
             FROM profiles f
             LEFT JOIN projects p ON p.id = f.project_id AND p.deleted_at IS NULL
             LEFT JOIN profile_proxy_pools pp ON pp.profile_id = f.id
             LEFT JOIN proxy_pools pool ON pool.id = pp.pool_id AND pool.deleted_at IS NULL
             LEFT JOIN proxies x ON x.id = f.proxy_id AND x.deleted_at IS NULL
             WHERE (?1 IS NULL OR f.project_id = ?1) AND f.deleted_at IS NULL
             ORDER BY f.name",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(row_to_profile).collect())
    }

    /// Put profiles into a project, or take them out of one with `None`.
    ///
    /// Bulk, because the operation an operator actually performs is "these six
    /// go to the German shop", never one at a time.
    pub async fn move_profiles(
        &self,
        ids: &[String],
        project_id: Option<&str>,
    ) -> anyhow::Result<u64> {
        let mut moved = 0;
        let mut tx = self.pool.begin().await?;
        for id in ids {
            moved += sqlx::query(
                "UPDATE profiles SET project_id = ? WHERE id = ? AND deleted_at IS NULL",
            )
            .bind(project_id)
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        }
        tx.commit().await?;
        Ok(moved)
    }

    /// One profile, with its proxy password.
    ///
    /// This is the launch path, and it is the reason this is not just a filter
    /// over `profiles()`. That listing deliberately blanks the password — a
    /// secret that is never decrypted cannot leak through a list view — and
    /// routing the launch through it meant the relay was handed a proxy with no
    /// credentials. `Proxy::url()` then produced `socks5://host:port`, the
    /// upstream answered 407, and every authenticated proxy simply did not
    /// work. Which is most of the market.
    ///
    /// So the two paths are separate on purpose: the list shows, this one acts.
    pub async fn profile(&self, id: &str) -> anyhow::Result<Option<Profile>> {
        let row = sqlx::query(
            "SELECT f.id, f.proxy_id AS assigned_proxy_id, f.project_id, f.name, f.notes, f.tags, f.blocklists, f.status, f.persona_id, f.fp_seed,
                    f.timezone, f.languages, f.overrides, f.start_urls, f.allow_no_proxy, f.last_opened_at,
                    pp.pool_id AS proxy_pool_id, pool.name AS proxy_pool_name,
                    p.name AS project_name,
                    x.id AS px_id, x.name AS px_name, x.kind AS px_kind, x.host AS px_host,
                    x.port AS px_port, x.username AS px_user, x.password AS px_pass,
                    x.last_country AS px_country, x.last_ip AS px_ip,
                    x.last_timezone AS px_tz, x.last_location AS px_loc
             FROM profiles f
             LEFT JOIN projects p ON p.id = f.project_id AND p.deleted_at IS NULL
             LEFT JOIN profile_proxy_pools pp ON pp.profile_id = f.id
             LEFT JOIN proxy_pools pool ON pool.id = pp.pool_id AND pool.deleted_at IS NULL
             LEFT JOIN proxies x ON x.id = f.proxy_id AND x.deleted_at IS NULL
             WHERE f.id = ? AND f.deleted_at IS NULL",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| {
            let sealed: Option<String> = r.get("px_pass");
            let assigned: Option<String> = r.get("assigned_proxy_id");
            let mut profile = row_to_profile(r);
            // A missing proxy row must not turn an assigned route into direct.
            profile.proxy_id = assigned;
            if let Some(proxy) = profile.proxy.as_mut() {
                proxy.password = sealed.map(|v| self.vault.open_value(&v));
            }
            profile
        }))
    }

    /// Insert or update. `fp_seed` is only assigned on creation — changing it
    /// would silently give an existing profile a different fingerprint, which is
    /// the one thing a warmed account must never do.
    #[allow(clippy::needless_lifetimes)]
    pub async fn patch_profile_metadata(
        &self, id: &str, edit: &fury_shared::profile_metadata::Edit,
    ) -> anyhow::Result<Option<fury_shared::profile_metadata::Snapshot>> {
        use fury_shared::profile_metadata::Snapshot;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::require_identity_ready_in(&mut tx, id).await?;
        let row = sqlx::query("SELECT status,tags,notes FROM profiles WHERE id=? AND deleted_at IS NULL")
            .bind(id).fetch_optional(&mut *tx).await?;
        let Some(row) = row else { return Ok(None); };
        let current = Snapshot { status: row.get("status"), tags: serde_json::from_str(row.get::<&str,_>("tags"))?, notes: row.get("notes") };
        if current != edit.expected { return Ok(None); }
        let next = current.apply(&edit.changes).map_err(anyhow::Error::msg)?;
        if next != current {
            sqlx::query("UPDATE profiles SET status=?,tags=?,notes=? WHERE id=? AND deleted_at IS NULL")
                .bind(&next.status).bind(to_json_array(&next.tags)).bind(&next.notes).bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(Some(next))
    }

    pub async fn upsert_profile(&self, p: &Profile) -> anyhow::Result<String> {
        self.save_profile_with_relations(p, &ProfileRelations::default()).await
    }

    async fn upsert_profile_in(&self, p: &Profile, connection: &mut sqlx::SqliteConnection) -> anyhow::Result<String> {
        fury_shared::profile_startup::validate(&p.start_urls).map_err(anyhow::Error::msg)?;
        if let Some(policy) = &p.overrides.resource_policy {
            policy.validate().map_err(anyhow::Error::msg)?;
        }
        let id = if p.id.is_empty() { new_id() } else { p.id.clone() };
        let seed = if p.fp_seed == 0 { random_seed() } else { p.fp_seed };
        let proxy_id = p
            .proxy_id
            .clone()
            .filter(|id| !id.is_empty())
            .or_else(|| p.proxy.as_ref().map(|x| x.id.clone()).filter(|id| !id.is_empty()));
        anyhow::ensure!(
            p.proxy_pool_id.is_none() || proxy_id.is_none(),
            "pool.manualProxyBound"
        );
        let old_pool: Option<String> = sqlx::query_scalar(
            "SELECT pool_id FROM profile_proxy_pools WHERE profile_id=?",
        )
        .bind(&id)
        .fetch_optional(&mut *connection)
        .await?;
        if old_pool.as_deref() != p.proxy_pool_id.as_deref() {
            let active: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM proxy_leases WHERE profile_id=?
                 AND state IN ('reserved','active','recovery_required')",
            )
            .bind(&id)
            .fetch_one(&mut *connection)
            .await?;
            anyhow::ensure!(active == 0, "pool.leaseActive");
        }
        if let Some(pool_id) = p.proxy_pool_id.as_deref() {
            let exists: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM proxy_pools WHERE id=? AND deleted_at IS NULL",
            )
            .bind(pool_id)
            .fetch_one(&mut *connection)
            .await?;
            anyhow::ensure!(exists == 1, "pool.missing");
        }
        sqlx::query(
            "INSERT INTO profiles
                (id, project_id, name, notes, tags, blocklists, persona_id, fp_seed, proxy_id,
                 timezone, languages, start_urls, created_at, status, allow_no_proxy, overrides)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                project_id = excluded.project_id, name = excluded.name,
                notes = excluded.notes, tags = excluded.tags,
                blocklists = excluded.blocklists, status = excluded.status,
                persona_id = excluded.persona_id, proxy_id = excluded.proxy_id,
                timezone = excluded.timezone, languages = excluded.languages,
                start_urls = excluded.start_urls, allow_no_proxy = excluded.allow_no_proxy,
                overrides = excluded.overrides,
                deleted_at = NULL",
        )
        .bind(&id)
        .bind(&p.project_id)
        .bind(if p.id.is_empty() && p.name.trim().is_empty() { &id } else { &p.name })
        .bind(&p.notes)
        .bind(to_json_array(&p.tags))
        .bind(to_json_array(&p.blocklists))
        .bind(&p.persona_id)
        .bind(seed)
        .bind(proxy_id)
        .bind(&p.timezone)
        .bind(p.languages.as_ref().map(|l| to_json_array(l)))
        .bind(to_json_array(&p.start_urls))
        .bind(now())
        .bind(p.status.trim())
        .bind(p.allow_no_proxy)
        .bind(serde_json::to_string(&p.overrides)?)
        .execute(&mut *connection)
        .await?;
        if let Some(pool_id) = p.proxy_pool_id.as_deref() {
            sqlx::query(
                "INSERT INTO profile_proxy_pools(profile_id,pool_id,assigned_at) VALUES(?,?,?)
                 ON CONFLICT(profile_id) DO UPDATE SET pool_id=excluded.pool_id, assigned_at=excluded.assigned_at",
            )
            .bind(&id)
            .bind(pool_id)
            .bind(now())
            .execute(&mut *connection)
            .await?;
        } else {
            sqlx::query("DELETE FROM profile_proxy_pools WHERE profile_id=?")
                .bind(&id)
                .execute(&mut *connection)
                .await?;
        }
        Ok(id)
    }

    /// Publish one fully staged local restore. Reuse the ordinary write rules,
    /// but make project/proxy/profile creation a single database transaction.
    pub async fn import_project(&self, name: &str, proxies: &[Proxy], profiles: &[Profile]) -> anyhow::Result<String> {
        anyhow::ensure!(proxies.iter().all(|proxy| proxy.password.is_none() && proxy.rotate_url.is_none()) || self.vault.available(),
            "Unlock the local vault before restoring proxy credentials");
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let project_id = Self::create_project_in(name, "", &mut tx).await?;
        for proxy in proxies {
            self.upsert_proxy_in(proxy, &mut tx).await?;
        }
        for profile in profiles {
            let mut fresh = profile.clone();
            fresh.project_id = Some(project_id.clone());
            self.upsert_profile_in(&fresh, &mut tx).await?;
        }
        tx.commit().await?;
        Ok(project_id)
    }

    pub async fn delete_profile(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE profiles SET deleted_at = ? WHERE id = ?")
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn touch_opened(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE profiles SET last_opened_at = ? WHERE id = ?")
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// What is in the trash, newest first.
    ///
    /// Across every project rather than per project: someone looking for a
    /// profile they deleted by accident usually remembers the account, not
    /// which folder it was in.
    pub async fn deleted_profiles(&self) -> anyhow::Result<Vec<Profile>> {
        let rows = sqlx::query(
            "SELECT f.id, f.project_id, f.name, f.notes, f.tags, f.blocklists, f.status, f.persona_id, f.fp_seed,
                    f.timezone, f.languages, f.overrides, f.start_urls, f.allow_no_proxy, f.deleted_at AS last_opened_at,
                    pp.pool_id AS proxy_pool_id, pool.name AS proxy_pool_name,
                    x.id AS px_id, x.name AS px_name, x.kind AS px_kind, x.host AS px_host,
                    x.port AS px_port, x.username AS px_user, x.password AS px_pass,
                    x.last_country AS px_country, x.last_ip AS px_ip,
                    x.last_timezone AS px_tz, x.last_location AS px_loc
             FROM profiles f
             LEFT JOIN profile_proxy_pools pp ON pp.profile_id = f.id
             LEFT JOIN proxy_pools pool ON pool.id = pp.pool_id AND pool.deleted_at IS NULL
             LEFT JOIN proxies x ON x.id = f.proxy_id AND x.deleted_at IS NULL
             WHERE f.deleted_at IS NOT NULL
             ORDER BY f.deleted_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(row_to_profile).collect())
    }

    /// Bring a profile back — and its project, if that went too.
    ///
    /// Without this, restoring a profile whose project was deleted puts it back
    /// into a project nothing lists, which is exactly the invisible state the
    /// trash exists to avoid.
    /// Bring a profile back.
    ///
    /// It used to un-delete the parent project too, because deleting a project
    /// trashed its profiles and restoring one otherwise put it somewhere
    /// invisible. Projects no longer take profiles with them, so that is gone —
    /// and a profile whose project was deleted meanwhile comes back to no
    /// project, which is a place the Profiles list shows.
    pub async fn restore_profile(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE profiles SET deleted_at = NULL,
                    project_id = (SELECT p.id FROM projects p
                                   WHERE p.id = profiles.project_id AND p.deleted_at IS NULL)
             WHERE id = ?",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Gone for good: the row and the browser data both.
    ///
    /// The directory goes too, because leaving a cookie jar on disk for a
    /// profile the operator believes they destroyed is the opposite of what
    /// "empty the trash" means. Deleted first — a failure there must not leave
    /// a row pointing at nothing, but an orphaned directory with no row is
    /// worse still.
    pub async fn purge_profile(&self, id: &str, dir: &Path) -> anyhow::Result<()> {
        let trashed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM profiles WHERE id=? AND deleted_at IS NOT NULL)")
            .bind(id).fetch_one(&self.pool).await?;
        anyhow::ensure!(trashed, "Only a trashed environment can be permanently removed");
        let active_leases: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM proxy_leases WHERE profile_id=?
             AND state IN ('reserved','active','recovery_required')",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await?;
        anyhow::ensure!(active_leases == 0, "pool.leaseActive");
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        let mut tx = self.pool.begin().await?;
        let deleted = sqlx::query("DELETE FROM profiles WHERE id = ? AND deleted_at IS NOT NULL")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if deleted.rows_affected() > 0 {
            sqlx::query("DELETE FROM agent_settings WHERE key IN (?,?)")
                .bind(format!("cookie_pending:{id}")).bind(format!("cookie_operation:{id}"))
                .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Rows that a soft delete hid. Used by the trash view and by the test that
    /// checks a delete is recoverable.
    #[cfg(test)]
    pub async fn deleted_profile_exists(&self, id: &str) -> anyhow::Result<bool> {
        let n: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM profiles WHERE id = ? AND deleted_at IS NOT NULL",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await?;
        Ok(n == 1)
    }
}

fn row_to_profile(r: sqlx::sqlite::SqliteRow) -> Profile {
    Profile {
        id: r.get("id"),
        project_id: r.get("project_id"),
        project_name: r.try_get("project_name").unwrap_or(None),
        name: r.get("name"),
        notes: r.get("notes"),
        tags: from_json_array(r.get("tags")),
        // Never in the local database: they arrive with a team launch.
        inline_lists: Vec::new(),
        // try_get rather than get: a database written before the column
        // existed has no such value, and a profile without a blocklist is the
        // ordinary case rather than a fault.
        blocklists: r
            .try_get::<String, _>("blocklists")
            .map(from_json_array)
            .unwrap_or_default(),
        status: r.try_get::<String, _>("status").unwrap_or_default(),
        // try_get, like the columns above it: a database written before this
        // one existed answers "no", which is the safe answer and the old one.
        allow_no_proxy: r.try_get::<bool, _>("allow_no_proxy").unwrap_or(false),
        persona_id: r.get("persona_id"),
        fp_seed: r.get("fp_seed"),
        timezone: r.get("timezone"),
        languages: r.get::<Option<String>, _>("languages").map(from_json_array),
        // A value that no longer parses (a field renamed in a later version,
        // read by an older one) falls back to "as the persona has it" rather
        // than hiding the profile: the machine it opens as is still a real one.
        overrides: r
            .try_get::<String, _>("overrides")
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default(),
        start_urls: from_json_array(r.get("start_urls")),
        last_opened_at: r.get("last_opened_at"),
        // Reading: the id on its own as well as the whole proxy, so a caller
        // that loads a profile, changes a field and saves it back sends the
        // reference rather than a copy of somebody's credentials.
        proxy_id: r.get::<Option<String>, _>("px_id"),
        proxy_pool_id: r.try_get("proxy_pool_id").unwrap_or(None),
        proxy_pool_name: r.try_get("proxy_pool_name").unwrap_or(None),
        proxy: r.get::<Option<String>, _>("px_id").map(|id| Proxy {
            id,
            name: r.get("px_name"),
            kind: r.get("px_kind"),
            host: r.get("px_host"),
            port: r.get::<i64, _>("px_port") as u16,
            username: r.get("px_user"),
            // Left sealed here on purpose: the profile list renders a host and
            // a country, never a password, and a secret that is not decrypted
            // is a secret that cannot leak through a list view.
            password: None,
            last_country: r.get("px_country"),
            last_ip: r.get("px_ip"),
            last_timezone: r.try_get("px_tz").unwrap_or(None),
            last_location: r.try_get("px_loc").unwrap_or(None),
            // Not selected in the profile join: a rotation link usually embeds
            // an API key, and no list view has any use for it.
            rotate_url: None,
            checker_url: None,
        }),
    }
}

fn row_to_proxy(r: &sqlx::sqlite::SqliteRow) -> Proxy {
    Proxy {
        id: r.get("id"),
        name: r.get("name"),
        kind: r.get("kind"),
        host: r.get("host"),
        port: r.get::<i64, _>("port") as u16,
        username: r.get("username"),
        password: r.get("password"),
        last_country: r.get("last_country"),
        last_ip: r.get("last_ip"),
        last_timezone: r.try_get("last_timezone").unwrap_or(None),
        last_location: r.try_get("last_location").unwrap_or(None),
        rotate_url: r.get("rotate_url"),
        checker_url: r.get("checker_url"),
    }
}

fn from_json_array(raw: String) -> Vec<String> {
    serde_json::from_str(&raw).unwrap_or_default()
}

fn to_json_array(v: &[String]) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "[]".into())
}

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn now() -> String {
    // RFC 3339 in UTC, the same shape the server emits, so a local export and a
    // server response never need different parsing.
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn random_seed() -> i64 {
    use rand::Rng;
    // Positive: SQLite integers are signed and the seed reaches the core as a
    // u64, so a negative value would change meaning on the way.
    rand::thread_rng().gen_range(1..i64::MAX)
}

#[cfg(test)]
mod credential_tests {
    use super::*;

    async fn store_with_a_profile(tag: &str) -> (crate::tmp::TempDir, Store, String) {
        let dir = crate::tmp::TempDir::new(tag);
        let store = Store::open_for_tests(&dir.join("t.db")).await.unwrap();
        let id = store
            .upsert_profile(&Profile {
                id: String::new(),
                project_id: None,
                project_name: None,
                allow_no_proxy: false,
                name: "acct".into(),
                notes: String::new(),
                status: String::new(),
                tags: vec![],
                blocklists: Vec::new(),
                inline_lists: Vec::new(),
                persona_id: "x".into(),
                fp_seed: 1,
                proxy: None,
                proxy_id: None,
                proxy_pool_id: None,
                proxy_pool_name: None,
                timezone: None,
                languages: None,
                overrides: Default::default(),
                start_urls: vec![],
                last_opened_at: None,
            })
            .await
            .unwrap();
        (dir, store, id)
    }

    #[tokio::test]
    async fn missing_assigned_proxy_is_not_read_as_an_unassigned_direct_route() {
        let (_dir, store, project, proxy_id) = super::proxy_pool_tests::fixture("missing-profile-route").await;
        let mut profile = super::proxy_pool_tests::profile(&project, "missing assigned route");
        profile.proxy_id = Some(proxy_id.clone());
        profile.id = store.upsert_profile(&profile).await.unwrap();
        sqlx::query("UPDATE proxies SET deleted_at=datetime('now') WHERE id=?")
            .bind(&proxy_id).execute(&store.pool).await.unwrap();
        let saved = store.profile(&profile.id).await.unwrap().unwrap();
        assert_eq!(saved.proxy_id.as_deref(), Some(proxy_id.as_str()));
        assert!(saved.proxy.is_none());
        store.close_for_tests().await;
        _dir.close().await;
    }

    /// The permission to open without a proxy has to survive being written and
    /// read back, and a profile that never asked for it has to come back
    /// without it. The column is added by ALTER on databases that predate it,
    /// so "off" is what every existing profile keeps.
    #[tokio::test]
    async fn permission_to_open_without_a_proxy_round_trips_and_defaults_to_off() {
        let (_d, store, id) = store_with_a_profile("no-proxy-flag").await;

        let before = store.profiles(None).await.unwrap();
        let before = before.iter().find(|p| p.id == id).expect("the profile");
        assert!(!before.allow_no_proxy, "a profile nobody asked about keeps the refusal");

        let mut changed = before.clone();
        changed.allow_no_proxy = true;
        store.upsert_profile(&changed).await.unwrap();

        let after = store.profiles(None).await.unwrap();
        let after = after.iter().find(|p| p.id == id).expect("the profile");
        assert!(after.allow_no_proxy, "the permission was not kept");
        store.close_for_tests().await;
        _d.close().await;
    }

    #[tokio::test]
    async fn a_seed_is_sealed_on_disk_and_readable_through_the_store() {
        let (_d, store, profile_id) = store_with_a_profile("cred-seal").await;
        let id = store
            .upsert_credential(&Credential {
                id: String::new(),
                profile_id: profile_id.clone(),
                label: "the account".into(),
                site: "example.com".into(),
                username: Some("alice".into()),
                password: Some("hunter2".into()),
                totp: Some("JBSWY3DPEHPK3PXP".into()),
                notes: String::new(),
            })
            .await
            .unwrap();

        // What the row actually holds. This file sits beside the profile
        // directories and is backed up with them, so a seed in the clear here
        // is a seed in every backup, forever.
        let (pw, seed): (Option<String>, Option<String>) =
            sqlx::query_as("SELECT password, totp FROM credentials WHERE id = ?")
                .bind(&id)
                .fetch_one(&store.pool)
                .await
                .unwrap();
        let pw = pw.unwrap();
        let seed = seed.unwrap();
        assert!(!pw.contains("hunter2"), "the password is in the clear: {pw}");
        assert!(!seed.contains("JBSWY3DP"), "the seed is in the clear: {seed}");

        // And back out again.
        let read = store.credentials(&profile_id).await.unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].password.as_deref(), Some("hunter2"));
        // Normalised to a URI so the digits, period and hash travel with it.
        let stored = read[0].totp.as_deref().unwrap();
        assert!(stored.starts_with("otpauth://totp/"), "{stored}");
        assert!(stored.contains("algorithm=SHA1"), "{stored}");
        store.close_for_tests().await;
        _d.close().await;
    }

    #[tokio::test]
    async fn a_seed_that_is_not_a_seed_is_refused_when_it_is_typed() {
        // In front of the person who pasted it, rather than at the moment they
        // need a code to get into an account.
        let (_d, store, profile_id) = store_with_a_profile("cred-bad").await;
        let err = store
            .upsert_credential(&Credential {
                id: String::new(),
                profile_id,
                label: "bad".into(),
                site: String::new(),
                username: None,
                password: None,
                totp: Some("this is not base32!".into()),
                notes: String::new(),
            })
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("base32"), "{err}");
        store.close_for_tests().await;
        _d.close().await;
    }

    #[tokio::test]
    async fn a_login_id_cannot_update_another_profiles_credential() {
        let (dir, store, profile_id) = store_with_a_profile("cred-owner-update").await;
        let mut peer = store.profile(&profile_id).await.unwrap().unwrap();
        peer.id.clear();
        peer.name = "independent peer".into();
        let peer_id = store.upsert_profile(&peer).await.unwrap();
        let mut credential = Credential {
            id: String::new(), profile_id: profile_id.clone(), label: "original".into(),
            site: "https://fixture.invalid".into(), username: Some("fixture-user".into()),
            password: Some("fixture-password".into()), totp: Some("JBSWY3DPEHPK3PXP".into()),
            notes: "retained note".into(),
        };
        credential.id = store.upsert_credential(&credential).await.unwrap();
        let (opened, revision) = store.credential_snapshot(&profile_id, &credential.id).await.unwrap().unwrap();
        assert_eq!(opened.password, credential.password);
        store.upsert_credential(&credential).await.unwrap();
        let (_, repeated) = store.credential_snapshot(&profile_id, &credential.id).await.unwrap().unwrap();
        assert_ne!(revision, repeated, "Even an identical save retires an old password confirmation");
        assert!(store.credential_snapshot(&peer_id, &credential.id).await.unwrap().is_none());
        let raw = "SELECT json_object('profile',profile_id,'label',label,'site',site,
            'username',username,'password',password,'totp',totp,'notes',notes,
            'created',created_at,'updated',updated_at) FROM credentials WHERE id=?";
        let before: String = sqlx::query_scalar(raw).bind(&credential.id)
            .fetch_one(&store.pool).await.unwrap();
        let mut wrong = credential.clone();
        wrong.profile_id = peer_id.clone();
        wrong.label = "wrong target".into();
        wrong.site = "https://other.invalid".into();
        wrong.username = None;
        wrong.password = Some("different fixture".into());
        wrong.totp = None;
        wrong.notes.clear();
        let result = store.upsert_credential(&wrong).await;
        let after: String = sqlx::query_scalar(raw).bind(&credential.id)
            .fetch_one(&store.pool).await.unwrap();
        let peer_empty = store.credentials(&peer_id).await.unwrap().is_empty();
        credential.label = "same-owner edit".into();
        credential.password = Some("new fixture password".into());
        let edited = store.upsert_credential(&credential).await.unwrap();
        let saved = store.credentials(&profile_id).await.unwrap();
        store.close_for_tests().await;
        dir.close().await;
        assert!(result.is_err(), "An id collision on another profile must fail");
        assert!(before == after, "Wrong-target update changed fields, sealed data or timestamps");
        assert!(peer_empty, "A rejected update created a peer login");
        assert_eq!(edited, credential.id);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].label, "same-owner edit");
        assert!(saved[0].password.as_deref() == Some("new fixture password"));
        assert!(saved[0].totp.as_deref().is_some_and(|value| value.starts_with("otpauth://")));
    }

    #[tokio::test]
    async fn removing_a_login_removes_it() {
        // Hard delete, unlike a profile: a soft-deleted password is a password
        // still in the file.
        let (_d, store, profile_id) = store_with_a_profile("cred-del").await;
        let mut peer = store.profile(&profile_id).await.unwrap().unwrap();
        peer.id.clear();
        peer.name = "retained peer".into();
        let peer_id = store.upsert_profile(&peer).await.unwrap();
        let id = store
            .upsert_credential(&Credential {
                id: String::new(),
                profile_id: profile_id.clone(),
                label: "gone".into(),
                site: String::new(),
                username: None,
                password: Some("secret".into()),
                totp: None,
                notes: String::new(),
            })
            .await
            .unwrap();
        let before: String = sqlx::query_scalar("SELECT password FROM credentials WHERE id=?")
            .bind(&id).fetch_one(&store.pool).await.unwrap();
        for wrong_profile in [&peer_id, "missing", "", " "] {
            assert!(store.delete_credential(wrong_profile, &id).await.is_err());
            let after: String = sqlx::query_scalar("SELECT password FROM credentials WHERE id=?")
                .bind(&id).fetch_one(&store.pool).await.unwrap();
            assert!(before == after, "Wrong-target deletion changed the sealed password");
        }
        let peer_login = store.upsert_credential(&Credential {
            id: String::new(), profile_id: peer_id.clone(), label: "peer".into(),
            site: String::new(), username: None, password: Some("peer fixture".into()),
            totp: None, notes: String::new(),
        }).await.unwrap();
        store.delete_credential(&profile_id, &id).await.unwrap();
        assert!(store.delete_credential(&profile_id, &id).await.is_err(), "A missing login is not a successful deletion");
        assert!(store.credentials(&profile_id).await.unwrap().is_empty());
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM credentials")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(left, 1, "Only the peer login remains");
        let peer_rows = store.credentials(&peer_id).await.unwrap();
        assert_eq!(peer_rows.len(), 1);
        assert_eq!(peer_rows[0].id, peer_login);
        store.close_for_tests().await;
        _d.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_engine_includes_the_database_wal_security_fix() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        let version: String = sqlx::query_scalar("SELECT sqlite_version()")
            .fetch_one(&pool).await.unwrap();
        pool.close().await;
        let parts: Vec<u32> = version.split('.').map(|v| v.parse().unwrap()).collect();
        assert!(parts.as_slice() >= [3, 54, 0].as_slice(),
            "SQLite {version} predates the mismatched database/WAL fix (RUSTSEC-2026-0459)");
    }

    /// A store that owns its directory. The guard has to outlive the pool —
    /// SQLite writes its journal next to the database — so the two travel
    /// together and the test sees a plain `Store`.
    struct TestStore {
        store: Store,
        _dir: crate::tmp::TempDir,
    }

    impl TestStore {
        async fn close(self) {
            self.store.close_for_tests().await;
            drop(self.store);
            self._dir.close().await;
        }
    }

    impl std::ops::Deref for TestStore {
        type Target = Store;
        fn deref(&self) -> &Store {
            &self.store
        }
    }

    async fn store() -> TestStore {
        let dir = crate::tmp::TempDir::new("test");
        let store = Store::open_for_tests(&dir.join("t.db")).await.unwrap();
        TestStore { store, _dir: dir }
    }

    #[tokio::test]
    async fn local_api_tokens_store_hashes_and_revoke_or_expire_immediately() {
        let store = store().await;
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let scopes = vec!["status:read".to_string(), "profiles:read".to_string()];
        let token = store
            .create_api_token("readonly", hash, &scopes, Some(now + 60))
            .await
            .unwrap();

        assert_eq!(token.scopes, scopes);
        assert_eq!(store.api_tokens().await.unwrap(), vec![token.clone()]);
        assert!(!serde_json::to_string(&token).unwrap().contains(hash));
        assert_eq!(store.api_token_scopes(hash, now).await.unwrap(), Some(token.scopes.clone()));
        assert_eq!(store.api_token_scopes(hash, now + 60).await.unwrap(), None);

        assert!(store.revoke_api_token(&token.id).await.unwrap());
        assert!(!store.revoke_api_token(&token.id).await.unwrap());
        assert_eq!(store.api_token_scopes(hash, now).await.unwrap(), None);
        assert!(store.local_api_settings().await.unwrap().is_none());
        let settings = LocalApiSettings { enabled: true, port: 35000, ..Default::default() };
        store.save_local_api_settings(&settings).await.unwrap();
        assert_eq!(store.local_api_settings().await.unwrap(), Some(settings));
        store.close().await;
    }

    #[tokio::test]
    async fn api_last_use_is_throttled_monotonic_private_and_active_only() {
        let store = store().await;
        let hash = "ab".repeat(32);
        let scopes = vec!["status:read".into()];
        let token = store
            .create_api_token("usage", &hash, &scopes, Some(20_000_000_000))
            .await
            .unwrap();
        assert_eq!(token.last_used_at, None);
        assert!(!store
            .record_api_token_use(&"cd".repeat(32), 10_000)
            .await
            .unwrap());
        let (a, b, c) = tokio::join!(
            store.record_api_token_use(&hash, 10_000),
            store.record_api_token_use(&hash, 10_000),
            store.record_api_token_use(&hash, 10_000)
        );
        assert_eq!(
            [a.unwrap(), b.unwrap(), c.unwrap()]
                .into_iter()
                .filter(|wrote| *wrote)
                .count(),
            1,
            "Concurrent admissions coalesce one observation"
        );
        assert!(!store.record_api_token_use(&hash, 10_059).await.unwrap());
        assert!(!store.record_api_token_use(&hash, 9_000).await.unwrap());
        assert!(store.record_api_token_use(&hash, 10_060).await.unwrap());
        let rows = store.api_tokens().await.unwrap();
        assert_eq!(rows[0].last_used_at, Some(10_060));
        assert!(!serde_json::to_string(&rows).unwrap().contains(&hash));
        assert!(!store
            .record_api_token_use(&hash, 20_000_000_000)
            .await
            .unwrap());
        assert!(store.revoke_api_token(&token.id).await.unwrap());
        assert!(!store.record_api_token_use(&hash, 20_000).await.unwrap());
        assert_eq!(
            store.api_tokens().await.unwrap()[0].last_used_at,
            Some(10_060)
        );
        store.close().await;
    }

    #[tokio::test]
    async fn api_last_use_migration_preserves_old_tokens_and_is_repeatable() {
        let dir = crate::tmp::TempDir::new("api-last-use-migration");
        let path = dir.join("old.db");
        let store = Store::open_for_tests(&path).await.unwrap();
        let token = store
            .create_api_token("original", &"ab".repeat(32), &["status:read".into()], None)
            .await
            .unwrap();
        sqlx::query("ALTER TABLE api_tokens DROP COLUMN last_used_at")
            .execute(&store.pool)
            .await
            .unwrap();
        store.close_for_tests().await;
        let read_only = Store {
            pool: SqlitePoolOptions::new()
                .max_connections(1)
                .connect_with(SqliteConnectOptions::new().filename(&path).read_only(true))
                .await
                .unwrap(),
            vault: std::sync::Arc::new(crate::vault::Vault::for_tests([42u8; 32])),
        };
        assert!(
            read_only.migrate().await.is_err(),
            "A failed migration must not be silently accepted"
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT token_hash FROM api_tokens WHERE id=?")
                .bind(&token.id)
                .fetch_one(&read_only.pool)
                .await
                .unwrap(),
            "ab".repeat(32)
        );
        read_only.close_for_tests().await;
        for _ in 0..2 {
            let store = Store::open_for_tests(&path).await.unwrap();
            assert_eq!(store.api_tokens().await.unwrap(), vec![token.clone()]);
            assert_eq!(
                store
                    .api_token_scopes(&"ab".repeat(32), token.created_at)
                    .await
                    .unwrap(),
                Some(token.scopes.clone())
            );
            store.close_for_tests().await;
        }
        let root = dir.to_path_buf();
        dir.close().await;
        assert!(!root.exists());
    }

    #[tokio::test]
    async fn api_idempotency_claims_once_replays_and_rejects_payload_changes() {
        let store = store().await;
        let first = store.claim_api_idempotency("token-hash", "request-1", "payload-a", 10_000).await.unwrap();
        assert!(matches!(first, ApiIdempotencyClaim::New));
        assert!(store.finish_api_idempotency("token-hash", "request-1", 201, "{\"id\":\"profile-1\"}").await.unwrap());

        // A key is namespaced to the authenticated token: a second token with
        // the same key and payload gets its own operation, never the first
        // token's response.
        let other_token = store.claim_api_idempotency("other-token-hash", "request-1", "payload-a", 10_001).await.unwrap();
        assert!(matches!(other_token, ApiIdempotencyClaim::New));

        let replay = store.claim_api_idempotency("token-hash", "request-1", "payload-a", 10_001).await.unwrap();
        assert!(matches!(replay, ApiIdempotencyClaim::Replay { status: 201, ref body } if body == "{\"id\":\"profile-1\"}"));
        let conflict = store.claim_api_idempotency("token-hash", "request-1", "payload-b", 10_002).await.unwrap();
        assert!(matches!(conflict, ApiIdempotencyClaim::Conflict));

        let recycled = store.claim_api_idempotency("token-hash", "request-1", "payload-b", 10_000 + 24 * 60 * 60 + 1).await.unwrap();
        assert!(matches!(recycled, ApiIdempotencyClaim::New));
        store.close().await;
    }

    #[tokio::test]
    async fn front_proxy_storage_encrypts_credentials_and_reloads_without_exposing_the_password() {
        let s = store().await;
        assert!(!s.front_proxy().await.unwrap().enabled);
        let config = crate::front_proxy::Config {
            enabled: true,
            username: "FRONT_USER_SECRET".into(),
            password: "FRONT_PASSWORD_SECRET".into(),
            ..Default::default()
        };
        s.save_front_proxy(&config).await.unwrap();
        let saved: String = sqlx::query_scalar("SELECT value FROM agent_settings WHERE key = 'front_proxy'")
            .fetch_one(&s.pool).await.unwrap();
        assert!(saved.starts_with("fury:v1:"));
        assert!(!saved.contains("SECRET"));
        let loaded = s.front_proxy().await.unwrap();
        assert_eq!(loaded.password, config.password);
        assert!(loaded.enabled);
        assert!(loaded.view().get("password").is_none());
        let locked = Store { pool: s.pool.clone(), vault: std::sync::Arc::new(crate::vault::Vault::for_tests_without_key()) };
        assert!(locked.front_proxy().await.is_err(), "locked credentials must not become a direct route");
        assert!(locked.save_front_proxy(&config).await.is_err(), "never save credentials as plain text");
        assert_eq!(s.front_proxy().await.unwrap().password, config.password);
        s.close().await;
    }

    #[tokio::test]
    async fn system_follow_preference_round_trips_without_copying_manual_credentials() {
        let s = store().await;
        let config = crate::front_proxy::Config { enabled: true, follow_system: true, ..Default::default() };
        s.save_front_proxy(&config).await.unwrap();
        let loaded = s.front_proxy().await.unwrap();
        assert!(loaded.enabled && loaded.follow_system);
        assert!(!loaded.has_credentials());
        let saved: String = sqlx::query_scalar("SELECT value FROM agent_settings WHERE key='front_proxy'")
            .fetch_one(&s.pool).await.unwrap();
        assert!(saved.starts_with("fury:v1:"));
        s.close().await;
    }

    #[tokio::test]
    async fn proxy_work_is_encrypted_and_locked_vault_preserves_it() {
        let s=store().await;
        let secret=serde_json::json!({"text":"HOST:PORT:SECRET_USER:SECRET_PASSWORD"});
        s.save_local_value("proxy_draft:test",Some(&secret)).await.unwrap();
        let raw:String=sqlx::query_scalar("SELECT value FROM agent_settings WHERE key='proxy_draft:test'").fetch_one(&s.pool).await.unwrap();
        assert!(raw.starts_with("fury:v1:"));assert!(!raw.contains("SECRET"));
        assert_eq!(s.local_value("proxy_draft:test").await.unwrap(),Some(secret.clone()));
        let locked=Store{pool:s.pool.clone(),vault:std::sync::Arc::new(crate::vault::Vault::for_tests_without_key())};
        assert!(locked.local_value("proxy_draft:test").await.is_err());
        assert!(locked.save_local_value("proxy_draft:test",Some(&secret)).await.is_err());
        assert_eq!(s.local_value("proxy_draft:test").await.unwrap(),Some(secret));
        s.save_local_value("proxy_draft:test",None).await.unwrap();
        assert!(s.local_value("proxy_draft:test").await.unwrap().is_none());
        s.close().await;
    }

    fn blank(project: &str, name: &str) -> Profile {
        Profile {
            id: String::new(),
            project_id: Some(project.into()),
            project_name: None,
            allow_no_proxy: false,
            name: name.into(),
            notes: String::new(),
            status: String::new(),
            tags: vec![],
            blocklists: Vec::new(),
            inline_lists: Vec::new(),
            persona_id: "macos-15-m-series-1728x1117".into(),
            fp_seed: 0,
            proxy: None,
            proxy_id: None,
            proxy_pool_id: None,
            proxy_pool_name: None,
            timezone: None,
            languages: None,
            overrides: Default::default(),
            start_urls: vec![],
            last_opened_at: None,
        }
    }

    #[tokio::test]
    async fn a_fresh_install_lands_in_a_project() {
        let s = store().await;
        let id = s.default_project().await.unwrap();
        // Called again it must not make a second one, or every launch would add
        // a project to the sidebar.
        assert_eq!(id, s.default_project().await.unwrap());
        assert_eq!(s.projects().await.unwrap().len(), 1);
        s.close().await;
    }

    #[tokio::test]
    async fn a_new_profile_gets_a_seed_of_its_own() {
        let s = store().await;
        let project = s.default_project().await.unwrap();
        s.upsert_profile(&blank(&project, "a")).await.unwrap();
        s.upsert_profile(&blank(&project, "b")).await.unwrap();

        let all = s.profiles(Some(&project)).await.unwrap();
        assert_eq!(all.len(), 2);
        assert_ne!(all[0].fp_seed, all[1].fp_seed, "two profiles shared a seed");
        assert!(all.iter().all(|p| p.fp_seed > 0));
        s.close().await;
    }

    #[tokio::test]
    async fn editing_a_profile_does_not_move_its_fingerprint() {
        // The whole point of a warmed account: renaming it, retagging it or
        // changing its proxy must leave the machine it claims to be alone.
        let s = store().await;
        let project = s.default_project().await.unwrap();
        let mut p = blank(&project, "shop");
        p.id = s.upsert_profile(&p).await.unwrap();
        let seed = s.profile(&p.id).await.unwrap().unwrap().fp_seed;

        p.name = "shop renamed".into();
        p.tags = vec!["de".into()];
        s.upsert_profile(&p).await.unwrap();

        assert_eq!(s.profile(&p.id).await.unwrap().unwrap().fp_seed, seed);
        s.close().await;
    }

    #[tokio::test]
    async fn deleting_a_proxy_keeps_the_profiles_that_used_it() {
        let s = store().await;
        let project = s.default_project().await.unwrap();
        let proxy_id = s
            .upsert_proxy(&Proxy {
                id: String::new(),
                name: "eu".into(),
                kind: "socks5".into(),
                host: "exit.example".into(),
                port: 1080,
                username: None,
                password: None,
                last_country: None,
                last_ip: None,
                last_timezone: None,
                last_location: None,
                rotate_url: None,
                checker_url: None,
            })
            .await
            .unwrap();

        let mut p = blank(&project, "shop");
        p.proxy = Some(Proxy {
            id: proxy_id.clone(),
            name: String::new(),
            kind: String::new(),
            host: String::new(),
            port: 0,
            username: None,
            password: None,
            last_country: None,
            last_ip: None,
            last_timezone: None,
            last_location: None,
            rotate_url: None,
            checker_url: None,
        });
        p.id = s.upsert_profile(&p).await.unwrap();
        s.delete_proxy(&proxy_id).await.unwrap();

        let after = s.profiles(Some(&project)).await.unwrap();
        assert_eq!(after.len(), 1, "the profile went with the proxy");
        assert!(after[0].proxy.is_none());
        s.close().await;
    }

    #[tokio::test]
    async fn a_deleted_profile_leaves_the_list_but_not_the_database() {
        let s = store().await;
        let project = s.default_project().await.unwrap();
        let id = s.upsert_profile(&blank(&project, "shop")).await.unwrap();
        s.delete_profile(&id).await.unwrap();

        assert!(s.profiles(Some(&project)).await.unwrap().is_empty());
        assert!(s.profile(&id).await.unwrap().is_none());
        // Still recoverable — that is what the trash in docs/12 restores from.
        assert!(s.deleted_profile_exists(&id).await.unwrap());
        s.close().await;
    }

    #[tokio::test]
    async fn deleting_a_project_keeps_its_profiles() {
        // Two wrong answers preceded this one. First the project was hidden and
        // the profiles left pointing at it, so they appeared in no list at all.
        // Then they were trashed along with it — visible, but a folder had
        // become a way to destroy months of warmed accounts. Neither is right:
        // the profile is the asset and it outlives every filing decision.
        let s = store().await;
        let project = s.default_project().await.unwrap();
        s.upsert_profile(&blank(&project, "warmed")).await.unwrap();

        assert_eq!(s.delete_project(&project).await.unwrap(), 1, "nothing was detached");
        assert!(s.projects().await.unwrap().is_empty());
        assert!(s.deleted_profiles().await.unwrap().is_empty(), "the profile went to the trash");

        let all = s.profiles(None).await.unwrap();
        assert_eq!(all.len(), 1, "the profile disappeared with its project");
        assert_eq!(all[0].name, "warmed");
        assert_eq!(all[0].project_id, None, "still filed under a deleted project");
        s.close().await;
    }

    #[tokio::test]
    async fn a_checked_exit_is_remembered_for_the_launch_that_follows_it() {
        // A profile with no timezone of its own follows its exit, and the
        // launch reads it from here rather than paying for a round trip.
        let s = store().await;
        let id = s
            .upsert_proxy(&Proxy {
                id: String::new(),
                name: "eu".into(),
                kind: "socks5".into(),
                host: "exit.example".into(),
                port: 1080,
                username: None,
                password: None,
                last_country: None,
                last_ip: None,
                last_timezone: None,
                last_location: None,
                rotate_url: None,
                checker_url: None,
            })
            .await
            .unwrap();

        s.record_exit(&id, Some("203.0.113.7"), Some("DE"), Some("Europe/Berlin"), Some("52.52,13.405"))
            .await
            .unwrap();

        let stored = s.proxies().await.unwrap();
        assert_eq!(stored[0].last_timezone.as_deref(), Some("Europe/Berlin"));
        assert_eq!(stored[0].last_country.as_deref(), Some("DE"));

        // And the launch path sees it through the profile join, which is the
        // only place it matters.
        let project = s.default_project().await.unwrap();
        let mut p = blank(&project, "follows its exit");
        p.timezone = None;
        p.proxy = Some(Proxy {
            id: id.clone(),
            name: String::new(),
            kind: String::new(),
            host: String::new(),
            port: 0,
            username: None,
            password: None,
            last_country: None,
            last_ip: None,
            last_timezone: None,
            last_location: None,
            rotate_url: None,
            checker_url: None,
        });
        let pid = s.upsert_profile(&p).await.unwrap();
        let launched = s.profile(&pid).await.unwrap().unwrap();
        assert_eq!(
            launched.proxy.unwrap().last_timezone.as_deref(),
            Some("Europe/Berlin"),
            "the launch path cannot see the exit it is supposed to follow"
        );
        s.close().await;
    }

    #[tokio::test]
    async fn the_launch_path_gets_the_proxy_password_and_the_list_does_not() {
        // Most residential and mobile proxies are sold with credentials. The
        // list blanks the password by design; the launch path must not, or the
        // relay dials anonymously and the upstream answers 407 — which is to
        // say authenticated proxies do not work at all.
        let s = store().await;
        let project = s.default_project().await.unwrap();
        let proxy_id = s
            .upsert_proxy(&Proxy {
                id: String::new(),
                name: "eu".into(),
                kind: "socks5".into(),
                host: "exit.example".into(),
                port: 1080,
                username: Some("bob".into()),
                password: Some("s3cr3t".into()),
                last_country: None,
                last_ip: None,
                last_timezone: None,
                last_location: None,
                rotate_url: None,
                checker_url: None,
            })
            .await
            .unwrap();

        let mut p = blank(&project, "warmed");
        p.proxy = Some(Proxy {
            id: proxy_id,
            name: String::new(),
            kind: String::new(),
            host: String::new(),
            port: 0,
            username: None,
            password: None,
            last_country: None,
            last_ip: None,
            last_timezone: None,
            last_location: None,
            rotate_url: None,
            checker_url: None,
        });
        let id = s.upsert_profile(&p).await.unwrap();

        let launched = s.profile(&id).await.unwrap().unwrap();
        let proxy = launched.proxy.expect("the profile lost its proxy");
        assert_eq!(proxy.password.as_deref(), Some("s3cr3t"));
        assert_eq!(
            proxy.url(),
            "socks5://bob:s3cr3t@exit.example:1080",
            "the relay would dial without credentials"
        );

        // And the listing still shows nothing it does not need to.
        let listed = s.profiles(None).await.unwrap();
        assert_eq!(listed[0].proxy.as_ref().unwrap().password, None);
        s.close().await;
    }

    #[tokio::test]
    async fn profiles_lists_every_project_at_once() {
        let s = store().await;
        let a = s.create_project("Shops", "").await.unwrap();
        let b = s.create_project("Ads", "").await.unwrap();
        s.upsert_profile(&blank(&a, "etsy")).await.unwrap();
        s.upsert_profile(&blank(&b, "meta")).await.unwrap();

        let all = s.profiles(None).await.unwrap();
        assert_eq!(all.len(), 2, "the flat list is the master list");
        // And it says where each one is filed, so the view can show it without
        // a request per row.
        let names: Vec<_> = all.iter().map(|p| p.project_name.as_deref()).collect();
        assert!(names.contains(&Some("Shops")) && names.contains(&Some("Ads")));

        assert_eq!(s.profiles(Some(&a)).await.unwrap().len(), 1, "a project narrows it");
        s.close().await;
    }

    #[tokio::test]
    async fn profiles_move_between_projects_and_out_of_them() {
        let s = store().await;
        let a = s.create_project("Shops", "").await.unwrap();
        let b = s.create_project("Ads", "").await.unwrap();
        let id = s.upsert_profile(&blank(&a, "etsy")).await.unwrap();

        assert_eq!(s.move_profiles(std::slice::from_ref(&id), Some(&b)).await.unwrap(), 1);
        assert_eq!(s.profile(&id).await.unwrap().unwrap().project_id, Some(b.clone()));

        assert_eq!(s.move_profiles(std::slice::from_ref(&id), None).await.unwrap(), 1);
        assert_eq!(s.profile(&id).await.unwrap().unwrap().project_id, None);
        // Out of every project is still in the Profiles list.
        assert_eq!(s.profiles(None).await.unwrap().len(), 1);
        s.close().await;
    }

    #[tokio::test]
    async fn a_restored_profile_whose_project_went_away_lands_in_no_project() {
        let s = store().await;
        let project = s.default_project().await.unwrap();
        let id = s.upsert_profile(&blank(&project, "warmed")).await.unwrap();

        s.delete_profile(&id).await.unwrap();
        s.delete_project(&project).await.unwrap();
        s.restore_profile(&id).await.unwrap();

        // Not into a project nothing lists, which is the invisible state
        // reached from the other direction.
        let back = s.profile(&id).await.unwrap().unwrap();
        assert_eq!(back.project_id, None);
        assert_eq!(s.profiles(None).await.unwrap().len(), 1);
        s.close().await;
    }

    #[tokio::test]
    async fn permanent_profile_removal_clears_owned_pending_cookies_only() {
        let s = store().await;
        let project = s.default_project().await.unwrap();
        let id = s.upsert_profile(&blank(&project, "pending-owner")).await.unwrap();
        let pending = format!("cookie_pending:{id}");
        let receipt = format!("cookie_operation:{id}");
        for key in [&*pending,&*receipt,"cookie_pending:other"] {
            s.save_local_value(key,Some(&serde_json::json!({"test":"PRIVATE"}))).await.unwrap();
        }
        let missing_dir = s._dir.join("profile-directory");
        std::fs::create_dir(&missing_dir).unwrap();
        std::fs::write(missing_dir.join("retained"),"original-profile-data").unwrap();
        assert!(s.purge_profile(&id,&missing_dir).await.is_err(),"Live profiles must not lose their directory");
        assert!(missing_dir.join("retained").exists());
        assert!(s.local_value(&pending).await.unwrap().is_some());
        s.delete_profile(&id).await.unwrap();
        assert!(s.local_value(&pending).await.unwrap().is_some(),"Soft delete retains recovery data");
        s.purge_profile(&id,&missing_dir).await.unwrap();
        assert!(s.local_value(&pending).await.unwrap().is_none());
        assert!(s.local_value(&receipt).await.unwrap().is_none());
        assert!(s.local_value("cookie_pending:other").await.unwrap().is_some());
        s.close().await;
    }

    #[tokio::test]
    async fn the_trash_gives_a_profile_back_intact() {
        let s = store().await;
        let project = s.default_project().await.unwrap();
        let mut p = blank(&project, "warmed account");
        p.tags = vec!["de".into()];
        p.id = s.upsert_profile(&p).await.unwrap();
        let seed = s.profile(&p.id).await.unwrap().unwrap().fp_seed;

        s.delete_profile(&p.id).await.unwrap();
        assert_eq!(s.deleted_profiles().await.unwrap().len(), 1);

        s.restore_profile(&p.id).await.unwrap();
        let back = s.profile(&p.id).await.unwrap().unwrap();
        // The point of a trash rather than a delete: what comes back is the
        // same machine, not a new profile with the same name.
        assert_eq!(back.fp_seed, seed);
        assert_eq!(back.tags, vec!["de".to_string()]);
        assert!(s.deleted_profiles().await.unwrap().is_empty());
        s.close().await;
    }

    #[tokio::test]
    async fn purging_takes_the_browser_data_with_it() {
        let s = store().await;
        let project = s.default_project().await.unwrap();
        let id = s.upsert_profile(&blank(&project, "gone")).await.unwrap();

        let dir = std::env::temp_dir().join(format!("fury-purge-{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cookies"), b"secrets").unwrap();

        s.delete_profile(&id).await.unwrap();
        s.purge_profile(&id, &dir).await.unwrap();

        assert!(!s.deleted_profile_exists(&id).await.unwrap());
        // Leaving a cookie jar behind for a profile the operator believes they
        // destroyed is the opposite of what emptying a trash means.
        assert!(!dir.exists(), "the profile directory survived the purge");
        s.close().await;
    }

    #[tokio::test]
    async fn purge_refuses_a_profile_that_is_not_in_the_trash() {
        let s = store().await;
        let project = s.default_project().await.unwrap();
        let id = s.upsert_profile(&blank(&project, "live")).await.unwrap();
        let dir = s._dir.join("live-profile");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("retained"),"original-profile-data").unwrap();

        assert!(s.purge_profile(&id, &dir).await.is_err());
        // Still there: purge only ever touches rows a delete already hid, so a
        // stray call cannot destroy something in use.
        assert!(s.profile(&id).await.unwrap().is_some());
        assert!(dir.join("retained").exists());
        s.close().await;
    }

    #[test]
    fn the_payload_the_profile_dialog_sends_deserialises() {
        // This is the exact JSON desktop/src/components/ProfileDialog.tsx builds,
        // and until 02.08.2026 it was rejected: `proxy` was a required full
        // Proxy, the dialog sent `{"id": "..."}`, and serde answered
        // `missing field \`name\`` — naming a field the person had filled in on
        // another tab. Creating a profile with a proxy from the dialog had
        // therefore never once worked, and nothing here noticed, because every
        // test built a Profile in Rust where the compiler fills the struct.
        //
        // So this test speaks JSON. It is the only kind that could have caught
        // it.
        let payload = serde_json::json!({
            "id": "",
            "project_id": null,
            "name": "Etsy FR",
            "notes": "",
            "tags": [],
            "persona_id": "win11-iris-xe-1920x1080",
            "fp_seed": 0,
            "proxy_id": "px-1",
            "timezone": null,
            "languages": null,
            "start_urls": [],
            "last_opened_at": null
        });
        let p: Profile = serde_json::from_value(payload).expect("the dialog's payload must parse");
        assert_eq!(p.proxy_id.as_deref(), Some("px-1"));
        assert!(p.proxy.is_none(), "the write path carries a reference, not a copy");
    }

    #[test]
    fn a_profile_read_back_can_be_written_back() {
        // The round trip an edit performs: load, change a field, save. It has to
        // survive serialisation both ways, or editing an existing profile fails
        // the same way creating one did.
        let payload = serde_json::json!({
            "id": "p1", "project_id": null, "name": "n", "notes": "", "tags": [],
            "persona_id": "win11-iris-xe-1920x1080", "fp_seed": 7,
            "proxy_id": "px-9",
            "proxy": {
                "id": "px-9", "name": "px", "kind": "socks5", "host": "h", "port": 1,
                "username": null, "password": null, "last_country": null, "last_ip": null,
                "last_timezone": null, "last_location": null,
                "rotate_url": null, "checker_url": null
            },
            "timezone": null, "languages": null, "start_urls": [], "last_opened_at": null
        });
        let p: Profile = serde_json::from_value(payload).expect("a read-back profile must parse");
        let again: Profile = serde_json::from_value(serde_json::to_value(&p).unwrap())
            .expect("and must survive being sent straight back");
        // The reference wins, so saving cannot rewrite the proxy it points at.
        assert_eq!(again.proxy_id.as_deref(), Some("px-9"));
    }

    #[tokio::test]
    async fn proxy_urls_carry_credentials_when_there_are_any() {
        let anon = Proxy {
            id: String::new(),
            name: String::new(),
            kind: "socks5".into(),
            host: "h".into(),
            port: 1080,
            username: None,
            password: None,
            last_country: None,
            last_ip: None,
            last_timezone: None,
            last_location: None,
            rotate_url: None,
            checker_url: None,
        };
        assert_eq!(anon.url(), "socks5://h:1080");

        let auth = Proxy {
            username: Some("bob".into()),
            password: Some("s3cr3t".into()),
            ..anon
        };
        assert_eq!(auth.url(), "socks5://bob:s3cr3t@h:1080");
    }

    /// The keychain refused (or the key is another machine's): the password
    /// reads back blank, the form sends that blank back on save, and the
    /// stored one must survive it (tester, 15.10.2026).
    #[tokio::test]
    async fn saving_a_proxy_whose_password_cannot_be_opened_keeps_it() {
        let s = store().await;
        let proxy = Proxy {
            id: String::new(),
            name: "de-1".into(),
            kind: "socks5".into(),
            host: "h".into(),
            port: 1080,
            username: Some("bob".into()),
            password: Some("s3cr3t".into()),
            last_country: None,
            last_ip: None,
            last_timezone: None,
            last_location: None,
            rotate_url: Some("https://api.example/rotate?key=k".into()),
            checker_url: None,
        };
        let id = s.upsert_proxy(&proxy).await.unwrap();
        assert!(s.unreadable_proxies().await.unwrap().is_empty());

        for vault in [crate::vault::Vault::for_tests_without_key(), crate::vault::Vault::for_tests([9u8; 32])] {
            let locked = Store { pool: s.pool.clone(), vault: std::sync::Arc::new(vault) };
            let shown = locked.proxies().await.unwrap().remove(0);
            assert_eq!(shown.password.as_deref(), Some(""), "it reads back blank");
            assert_eq!(locked.unreadable_proxies().await.unwrap(), vec![shown.name.clone()]);
            // What the form sends back: everything as shown, the blank as none.
            locked
                .upsert_proxy(&Proxy { id: id.clone(), name: "de-1 renamed".into(), password: None, rotate_url: Some(String::new()), ..shown })
                .await
                .unwrap();
        }

        let back = s.proxies().await.unwrap().remove(0);
        assert_eq!(back.name, "de-1 renamed", "the rest of the edit was saved");
        assert_eq!(back.password.as_deref(), Some("s3cr3t"));
        assert_eq!(back.rotate_url.as_deref(), Some("https://api.example/rotate?key=k"));

        // With the key at hand, clearing is still clearing.
        s.upsert_proxy(&Proxy { password: None, ..back }).await.unwrap();
        assert_eq!(s.proxies().await.unwrap()[0].password, None);
        s.close().await;
    }
}

#[cfg(test)]
mod proxy_session_tests {
    use super::*;

    async fn fixture() -> (crate::tmp::TempDir, Store, Proxy) {
        let dir = crate::tmp::TempDir::new("session-store");
        let store = Store::open_for_tests(&dir.join("fury.db")).await.unwrap();
        let mut p = Proxy { id: String::new(), name: "Session fixture".into(), kind: "http".into(),
            host: "HOST".into(), port: 3000, username: Some("ACCOUNT-region-US-sid-ORIGINAL-t-5".into()),
            password: Some("PASSWORD".into()), rotate_url: Some("https://rotate.example/TOKEN".into()), checker_url: None,
            last_country: None, last_ip: None, last_timezone: None, last_location: None };
        p.id = store.upsert_proxy(&p).await.unwrap();
        (dir, store, p)
    }

    #[tokio::test]
    async fn proxy_session_change_is_atomic_and_replay_safe() {
        let (_dir, store, p) = fixture().await;
        let parsed = fury_shared::proxy_list::parse_line(&p.url()).unwrap();
        let original = fury_shared::proxy_session::describe(&parsed).unwrap();
        store.record_exit(&p.id,Some("203.0.113.42"),Some("US"),Some("Etc/UTC"),None).await.unwrap();
        store.save_local_value(&format!("proxy_check:{}",p.id),Some(&serde_json::json!({"ok":true}))).await.unwrap();
        let current = store.replace_proxy_session(&p.id,&original.revision,"NEXTID01").await.unwrap().unwrap();
        assert_ne!(current.label,original.label);
        let loaded = store.proxy(&p.id).await.unwrap().unwrap();
        assert_eq!(loaded.id,p.id); assert_eq!(loaded.password,p.password); assert_eq!(loaded.rotate_url,p.rotate_url);
        assert_eq!(loaded.username.as_deref(),Some("ACCOUNT-region-US-sid-NEXTID01-t-5"));
        assert_eq!(loaded.last_ip,None);assert_eq!(loaded.last_country,None);
        assert!(store.local_value(&format!("proxy_check:{}",p.id)).await.unwrap().is_none());
        assert!(store.replace_proxy_session(&p.id,&original.revision,"NEXTID02").await.unwrap().is_none());
        assert_eq!(store.proxy(&p.id).await.unwrap().unwrap().username,loaded.username);
        store.close_for_tests().await;
        _dir.close().await;
    }

    #[tokio::test]
    async fn concurrent_proxy_session_changes_have_exactly_one_winner() {
        let (_dir, store, p) = fixture().await;
        let revision = fury_shared::proxy_session::revision(&fury_shared::proxy_list::parse_line(&p.url()).unwrap());
        let (a,b) = tokio::join!(store.replace_proxy_session(&p.id,&revision,"NEXTID01"),store.replace_proxy_session(&p.id,&revision,"NEXTID02"));
        assert_eq!([a.unwrap().is_some(),b.unwrap().is_some()].iter().filter(|v|**v).count(),1);
        assert_eq!(store.proxies().await.unwrap().len(),1);
        store.close_for_tests().await;
        _dir.close().await;
    }

    #[tokio::test]
    async fn invalid_session_change_preserves_route_and_observation() {
        let (_dir, store, p) = fixture().await;
        let revision = fury_shared::proxy_session::revision(&fury_shared::proxy_list::parse_line(&p.url()).unwrap());
        store.save_local_value(&format!("proxy_check:{}",p.id),Some(&serde_json::json!({"ok":true}))).await.unwrap();
        assert!(store.replace_proxy_session(&p.id,&revision,"BAD-ID").await.unwrap().is_none());
        assert_eq!(store.proxy(&p.id).await.unwrap().unwrap().username,p.username);
        assert!(store.local_value(&format!("proxy_check:{}",p.id)).await.unwrap().is_some());
        store.close_for_tests().await;
        _dir.close().await;
    }
}

#[cfg(test)]
mod profile_metadata_tests {
    use super::*;
    use fury_shared::profile_metadata::{Snapshot, Changes, Edit};
    async fn fixture() -> (crate::tmp::TempDir, Store, String) {
        let dir = crate::tmp::TempDir::new("profile-metadata");
        let store = Store::open_for_tests(&dir.join("fury.db")).await.unwrap();
        let p: Profile = serde_json::from_value(serde_json::json!({"id":"","project_id":null,"name":"Fixture","notes":"kept note","tags":["kept"],"status":"new","persona_id":"persona","fp_seed":99,"timezone":"Etc/UTC","languages":["en"],"start_urls":["https://example.test/"]})).unwrap();
        let id = store.upsert_profile(&p).await.unwrap();
        (dir,store,id)
    }
    fn snapshot() -> Snapshot { Snapshot { notes:"kept note".into(), tags:vec!["kept".into()], status:"new".into() } }
    fn stage(value:&str) -> Changes { Changes {status:Some(value.into()),..Default::default()} }
    #[tokio::test]
    async fn metadata_patch_preserves_browser_identity_and_guards_undo() {
        let (_dir,store,id)=fixture().await;
        let before=store.profile(&id).await.unwrap().unwrap();
        let next=store.patch_profile_metadata(&id,&Edit{expected:snapshot(),changes:stage("ready")}).await.unwrap().unwrap();
        let after=store.profile(&id).await.unwrap().unwrap();
        let mut a=serde_json::to_value(before).unwrap();let mut b=serde_json::to_value(after).unwrap();
        a.as_object_mut().unwrap().remove("status");b.as_object_mut().unwrap().remove("status");assert_eq!(a,b);
        assert!(store.patch_profile_metadata(&id,&Edit{expected:snapshot(),changes:stage("banned")}).await.unwrap().is_none());
        assert_eq!(store.patch_profile_metadata(&id,&Edit{expected:next,changes:stage("new")}).await.unwrap().unwrap(),snapshot());
        store.pool.close().await;
        _dir.close().await;
    }
    #[tokio::test]
    async fn concurrent_metadata_edits_have_one_winner() {
        let (_dir,store,id)=fixture().await;
        let a=Edit{expected:snapshot(),changes:stage("ready")};let b=Edit{expected:snapshot(),changes:stage("working")};
        let (a,b)=tokio::join!(store.patch_profile_metadata(&id,&a),store.patch_profile_metadata(&id,&b));
        assert_eq!([a.unwrap().is_some(),b.unwrap().is_some()].iter().filter(|v|**v).count(),1);
        store.pool.close().await;
        _dir.close().await;
    }
    #[tokio::test]
    async fn metadata_errors_do_not_change_data_or_resurrect_deleted_profiles() {
        let (_dir,store,id)=fixture().await;
        assert!(store.patch_profile_metadata(&id,&Edit{expected:snapshot(),changes:stage(&"x".repeat(81))}).await.is_err());
        assert_eq!(store.profile(&id).await.unwrap().unwrap().status,"new");
        store.delete_profile(&id).await.unwrap();
        assert!(store.patch_profile_metadata(&id,&Edit{expected:snapshot(),changes:stage("ready")}).await.unwrap().is_none());
        assert!(store.profiles(None).await.unwrap().is_empty());
        store.pool.close().await;
        _dir.close().await;
    }
}

#[cfg(test)]
mod proxy_pool_tests {
    use super::*;

    pub(super) async fn fixture(tag: &str) -> (crate::tmp::TempDir, Store, String, String) {
        let dir = crate::tmp::TempDir::new(tag);
        let store = Store::open_for_tests(&dir.join("fury.db")).await.unwrap();
        let project_id = store.default_project().await.unwrap();
        let proxy_id = store
            .upsert_proxy(&Proxy {
                id: String::new(),
                name: "pool endpoint".into(),
                kind: "http".into(),
                host: "proxy.example".into(),
                port: 3128,
                username: None,
                password: None,
                last_country: None,
                last_ip: None,
                last_timezone: None,
                last_location: None,
                rotate_url: None,
                checker_url: None,
            })
            .await
            .unwrap();
        (dir, store, project_id, proxy_id)
    }

    pub(super) fn profile(project_id: &str, name: &str) -> Profile {
        Profile {
            id: String::new(),
            project_id: Some(project_id.to_owned()),
            project_name: None,
            name: name.to_owned(),
            notes: String::new(),
            tags: Vec::new(),
            status: String::new(),
            blocklists: Vec::new(),
            inline_lists: Vec::new(),
            persona_id: "macos-15-m-series-1728x1117".into(),
            fp_seed: 0,
            allow_no_proxy: false,
            proxy: None,
            proxy_id: None,
            proxy_pool_id: None,
            proxy_pool_name: None,
            timezone: None,
            languages: None,
            overrides: Default::default(),
            start_urls: Vec::new(),
            last_opened_at: None,
        }
    }

    fn member(proxy_id: &str) -> ProxyPoolMemberInput {
        ProxyPoolMemberInput {
            proxy_id: proxy_id.to_owned(),
            resource_kind: "fixed".into(),
        }
    }

    #[tokio::test]
    async fn pool_members_profile_bindings_and_leases_have_durable_tables() {
        let dir = crate::tmp::TempDir::new("proxy-pool-schema");
        let store = Store::open_for_tests(&dir.join("fury.db")).await.unwrap();
        let names: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type='table' AND name IN \
             ('proxy_pools','proxy_pool_members','profile_proxy_pools','proxy_leases')",
        )
        .fetch_all(&store.pool)
        .await
        .unwrap();
        assert_eq!(names.len(), 4, "pool assignment and active leases must survive restart");
        let old_index: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_master WHERE type='index' AND name='one_active_proxy_lease_per_proxy'",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        let scoped_index: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_master WHERE type='index' AND name='one_active_proxy_lease_per_pool_proxy'",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(old_index, 0, "the previous global lease constraint remains");
        assert_eq!(scoped_index, 1, "pool-only exclusivity index is missing");
        store.pool.close().await;
    }

    #[tokio::test]
    async fn profile_pool_binding_round_trips_and_conflicts_with_manual_proxy_atomically() {
        let (_dir, store, project, proxy_id) = fixture("proxy-pool-binding").await;
        let pool_id = store
            .save_proxy_pool(None, "Residential US", &[member(&proxy_id)])
            .await
            .unwrap();
        let mut profile = profile(&project, "warm account");
        profile.proxy_pool_id = Some(pool_id.clone());
        profile.id = store.upsert_profile(&profile).await.unwrap();
        let read = store.profile(&profile.id).await.unwrap().unwrap();
        assert_eq!(read.proxy_pool_id.as_deref(), Some(pool_id.as_str()));
        assert!(read.proxy_id.is_none());

        profile.proxy_id = Some(proxy_id);
        let error = store.upsert_profile(&profile).await.unwrap_err();
        assert!(error.to_string().contains("pool.manualProxyBound"));
        let after = store.profile(&profile.id).await.unwrap().unwrap();
        assert_eq!(after.proxy_pool_id.as_deref(), Some(pool_id.as_str()));
        assert!(after.proxy_id.is_none(), "the failed edit partially wrote a proxy");
        assert!(store.delete_proxy_pool(&pool_id).await.is_err(), "a bound pool was deleted");
        profile.proxy_pool_id = None;
        assert_eq!(store.upsert_profile(&profile).await.unwrap(), profile.id);
        assert!(store.delete_proxy_pool(&pool_id).await.unwrap());
        store.close_for_tests().await;
        _dir.close().await;
    }

    #[tokio::test]
    async fn pool_leases_are_atomic_inside_a_pool_and_released_for_reuse() {
        let (_dir, store, project, proxy_id) = fixture("proxy-pool-exclusive").await;
        let pool_id = store
            .save_proxy_pool(None, "Shared pool", &[member(&proxy_id)])
            .await
            .unwrap();
        let mut first = profile(&project, "first");
        first.proxy_pool_id = Some(pool_id.clone());
        first.id = store.upsert_profile(&first).await.unwrap();
        let mut second = profile(&project, "second");
        second.proxy_pool_id = Some(pool_id.clone());
        second.id = store.upsert_profile(&second).await.unwrap();

        let (a, b) = tokio::join!(
            store.lease_proxy_for_profile(&pool_id, &first.id),
            store.lease_proxy_for_profile(&pool_id, &second.id),
        );
        let a = a.unwrap();
        let b = b.unwrap();
        assert_ne!(a.is_some(), b.is_some(), "two profiles reserved one pool member");
        let lease = a.or(b).unwrap();
        assert_eq!(lease.proxy_id, proxy_id);
        assert!(store.release_proxy_lease(&lease.id).await.unwrap());
        let retry = if lease.profile_id.as_deref() == Some(&first.id) { &second.id } else { &first.id };
        assert!(store.lease_proxy_for_profile(&pool_id, retry).await.unwrap().is_some());
        store.close_for_tests().await;
        _dir.close().await;
    }

    #[tokio::test]
    async fn pool_exclusivity_is_pool_scoped_and_recovery_requires_confirmation() {
        let (_dir, store, project, proxy_id) = fixture("proxy-pool-recovery").await;
        let first_pool = store
            .save_proxy_pool(None, "pool A", &[member(&proxy_id)])
            .await
            .unwrap();
        let second_pool = store
            .save_proxy_pool(None, "pool B", &[member(&proxy_id)])
            .await
            .unwrap();
        let mut first = profile(&project, "first");
        first.proxy_pool_id = Some(first_pool.clone());
        first.id = store.upsert_profile(&first).await.unwrap();
        let mut second = profile(&project, "second");
        second.proxy_pool_id = Some(second_pool.clone());
        second.id = store.upsert_profile(&second).await.unwrap();

        let lease_a = store.lease_proxy_for_profile(&first_pool, &first.id).await.unwrap().unwrap();
        let lease_b = store.lease_proxy_for_profile(&second_pool, &second.id).await.unwrap().unwrap();
        assert!(store.activate_proxy_lease(&lease_a.id, 1001).await.unwrap());
        assert!(store.activate_proxy_lease(&lease_b.id, 1002).await.unwrap());
        assert_eq!(store.mark_proxy_leases_for_recovery().await.unwrap(), 2);
        assert!(!store.release_proxy_lease(&lease_a.id).await.unwrap());
        assert!(store.release_recovered_proxy_lease(&lease_a.id, false).await.is_err());
        assert!(store.release_recovered_proxy_lease(&lease_a.id, true).await.unwrap());
        assert!(store.release_recovered_proxy_lease(&lease_b.id, true).await.unwrap());
        store.close_for_tests().await;
        _dir.close().await;
    }

    #[tokio::test]
    async fn purging_a_trashed_profile_cannot_release_a_recovery_lease() {
        let (dir, store, project, proxy_id) = fixture("proxy-pool-purge-recovery").await;
        let pool_id = store.save_proxy_pool(None, "Retained endpoint", &[member(&proxy_id)]).await.unwrap();
        let mut target = profile(&project, "possibly open");
        target.proxy_pool_id = Some(pool_id.clone());
        target.id = store.upsert_profile(&target).await.unwrap();
        let mut other = profile(&project, "waiting profile");
        other.id = "other-profile".into();
        other.proxy_pool_id = Some(pool_id.clone());
        store.upsert_profile(&other).await.unwrap();
        let lease = store.lease_proxy_for_profile(&pool_id, &target.id).await.unwrap().unwrap();
        assert!(store.activate_proxy_lease(&lease.id, 1234).await.unwrap());
        assert!(store.mark_proxy_lease_for_recovery(&lease.id, Some(1234)).await.unwrap());
        store.delete_profile(&target.id).await.unwrap();
        let profile_dir = dir.join("browser-profile");
        std::fs::create_dir_all(&profile_dir).unwrap();
        std::fs::write(profile_dir.join("marker"), b"keep until closure is confirmed").unwrap();

        let error = store.purge_profile(&target.id, &profile_dir).await.unwrap_err();
        assert!(error.to_string().contains("pool.leaseActive"));
        assert!(profile_dir.join("marker").exists(), "an unconfirmed browser profile was removed");
        assert!(store.lease_proxy_for_profile(&pool_id, "other-profile").await.unwrap().is_none());
        assert!(store.release_recovered_proxy_lease(&lease.id, true).await.unwrap());
        store.purge_profile(&target.id, &profile_dir).await.unwrap();
        assert!(!profile_dir.exists());
        store.close_for_tests().await;
        dir.close().await;
    }

    #[tokio::test]
    async fn existing_manual_proxy_sharing_is_not_leased_or_changed() {
        let (_dir, store, project, proxy_id) = fixture("proxy-pool-manual-sharing").await;
        let mut first = profile(&project, "first");
        first.proxy_id = Some(proxy_id.clone());
        let first_id = store.upsert_profile(&first).await.unwrap();
        let mut second = profile(&project, "second");
        second.proxy_id = Some(proxy_id.clone());
        let second_id = store.upsert_profile(&second).await.unwrap();
        let refs = store.proxy_references(&proxy_id).await.unwrap();
        assert_eq!(refs.len(), 2);
        assert!(store.lease_proxy_for_profile("no-pool", &first_id).await.is_err());
        assert!(store.lease_proxy_for_profile("no-pool", &second_id).await.is_err());
        assert_eq!(store.profiles(Some(&project)).await.unwrap().iter().filter(|p| p.proxy_id.as_deref() == Some(proxy_id.as_str())).count(), 2);
        store.close_for_tests().await;
        _dir.close().await;
    }

    #[tokio::test]
    async fn a_pool_with_a_trashed_profile_remains_visible_as_bound() {
        let (_dir, store, project, proxy_id) = fixture("proxy-pool-trashed-binding").await;
        let pool_id = store.save_proxy_pool(None, "Retained pool", &[member(&proxy_id)]).await.unwrap();
        let mut profile = profile(&project, "trashed profile");
        profile.proxy_pool_id = Some(pool_id.clone());
        let profile_id = store.upsert_profile(&profile).await.unwrap();
        store.delete_profile(&profile_id).await.unwrap();
        let pools = store.proxy_pools().await.unwrap();
        assert_eq!(pools[0].profile_count, 1);
        assert_eq!(pools[0].trashed_profile_count, 1);
        assert!(store.delete_proxy_pool(&pool_id).await.is_err());
        assert!(store.save_proxy_pool(Some("missing-pool"), "wrong recreation", &[member(&proxy_id)]).await.is_err());
        assert!(store.proxy_pools().await.unwrap().iter().all(|pool| pool.id != "missing-pool"));
        store.close_for_tests().await;
        _dir.close().await;
    }
}
