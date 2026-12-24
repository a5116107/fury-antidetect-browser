// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Wire types for the server REST API and the agent local API.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::rbac::{OrgRole, Perm};

// ---------------------------------------------------------------------------
// Projects & profiles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub color: Option<String>,
    pub profile_count: i64,
    /// What the requesting user may do here. Resolved server-side; the client
    /// must not compute this itself.
    pub permissions: Vec<Perm>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileSummary {
    pub id: Uuid,
    pub project_id: Uuid,
    /// So the flat list can say where a profile is filed without a second
    /// request per row.
    #[serde(default)]
    pub project_name: String,
    pub name: String,
    pub tags: Vec<String>,
    pub persona_id: String,
    pub proxy: Option<ProxySummary>,
    pub current_version: i32,
    pub lock: Option<LockInfo>,
    pub permissions: Vec<Perm>,
    /// How many people currently hold this profile through a share.
    ///
    /// Carried in the listing rather than fetched per row: it is drawn as a
    /// mark on every line, and two hundred profiles would otherwise be two
    /// hundred requests to draw one icon.
    #[serde(default)]
    pub shared_with: i64,
    /// Size of the profile's current version on the server, encrypted and
    /// compressed: what a colleague downloads to open it. None when nothing
    /// has been uploaded yet, or from a server older than 0.2.21.
    #[serde(default)]
    pub bundle_bytes: Option<i64>,
    /// The operator's own note on the profile. Carried in the listing because
    /// the editor opens from a row, and an editor that opens on an empty notes
    /// box and saves it wrote the emptiness back — which is what happened until
    /// 12.09.2026, to notes and to start URLs alike.
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub start_urls: Vec<String>,
    /// The account's own stage — "warming", "banned", whatever the operator
    /// calls it. Empty when none. Not the lock, which is `lock` above.
    #[serde(default)]
    pub status: String,
    /// Carried for the same reason as `notes`: the editor opens from this row.
    /// Until 0.2.0 it did not, and every edit of a team profile sent back an
    /// empty timezone and an empty language list, which the server reads as
    /// "follow the exit" -- a language pinned by hand was undone by the next
    /// save of anything.
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub overrides: crate::overrides::MachineOverrides,
    /// When the profile was last launched by anyone, RFC 3339 UTC. `None` when
    /// it never was. Until 0.2.2 the listing did not carry it and the desktop
    /// said "never" on every team profile, however often it had been opened.
    #[serde(default)]
    pub last_opened_at: Option<String>,
}

/// Proxy as shown to a user *without* `reveal_secrets`: enough to tell profiles
/// apart, nothing that could be reused elsewhere.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxySummary {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    /// Masked host, e.g. "res-\*\*\*.provider.net:8000".
    pub display: String,
    pub country: Option<String>,
    pub detected_kind: Option<String>,
    pub last_checked_at: Option<String>,
    /// How many other profiles share this exact proxy. Shown in the UI because
    /// several accounts behind one IP is a classic farm signal.
    pub shared_with_profiles: i64,
    /// Who added it, by email. `None` when nobody is recorded: a proxy older
    /// than the column, and older than the audit entry 0021 fills it from.
    #[serde(default)]
    pub added_by: Option<String>,
    /// Whether the caller may change or delete it, by the server's own rule
    /// (`rbac_guard::may_change_proxy`). The form used to find out only at
    /// Save, after every field had been typed in again (tester, 20.10.2026).
    /// `None` from a server before 0.4.7, which does not say.
    #[serde(default)]
    pub may_change: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockInfo {
    pub user_id: Uuid,
    pub user_email: String,
    pub machine_name: String,
    pub acquired_at: String,
    pub expires_at: String,
}

// ---------------------------------------------------------------------------
// Locking
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcquireLockRequest {
    pub machine_id: String,
    pub machine_name: String,
    /// Explicit proof that the caller understands the destructive-reset data
    /// epoch. Kept optional on the wire at epoch zero for older clients.
    #[serde(default)]
    pub data_epoch_supported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcquireLockResponse {
    /// New servers fence an existing queue under the same identity lock as
    /// this grant. Older servers and ordinary operator launches have none.
    #[serde(default)]
    pub has_pending_cookies: bool,
    /// Opaque token. Required to upload a bundle, which is what prevents a
    /// force-unlocked holder from overwriting newer state.
    pub lock_token: String,
    pub expires_at: String,
    /// How the agent must harden this launch. Computed server-side from the
    /// caller's permissions — these flags are the technical half of "an
    /// operator cannot take the data home", so they are never trusted from the
    /// client.
    pub restrictions: crate::rbac::LaunchRestrictions,
    /// Everything needed to actually start the browser.
    ///
    /// Folded into the lock rather than a separate `GET /launch-spec`, for two
    /// reasons. One round trip instead of two, and — the real one — every
    /// handout of proxy ciphertext is then bound to a lock, and therefore
    /// already written to the audit log as `profile.launch`. A separate
    /// endpoint would be a way to collect the organisation's proxy credentials
    /// without ever appearing to open anything.
    pub spec: LaunchSpec,
}

/// What the agent needs to run one profile, and nothing else.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchSpec {
    pub profile_id: Uuid,
    pub name: String,
    pub persona_id: String,
    /// Sixteen lowercase hex characters — see `persona::seed` for why this is
    /// pinned rather than left to each side's own integer type.
    pub fp_seed: String,
    /// Monotonic server-side data generation. A changed value means every
    /// machine must erase its old browser directory before opening it.
    #[serde(default)]
    pub data_epoch: i64,
    /// `None` means "follow the exit" — the profile has `auto_timezone` set and
    /// the agent resolves the zone from the address the proxy actually leaves
    /// through.
    ///
    /// It has to be expressible. Before this was an `Option` the server refused
    /// to launch a profile with no timezone, so the shell always sent a string,
    /// so the agent's follow-the-exit branch was unreachable for every team
    /// profile — the feature existed and only local profiles could use it. The
    /// `auto_timezone` and `auto_locale` columns have been in the schema since
    /// the first migration and nothing had ever read them.
    pub timezone: Option<String>,
    /// `None` means "follow the exit", as above.
    ///
    /// Not an empty `Vec`: an empty list is a profile that sends no
    /// Accept-Language at all, which is a value no browser produces, and the
    /// two must not collapse into the same wire form.
    pub languages: Option<Vec<String>>,
    /// Machine fields pinned by hand; applied over the persona by the agent.
    /// Defaulted so an agent talking to a server from before 0.2.0 reads a
    /// spec with none.
    #[serde(default)]
    pub overrides: crate::overrides::MachineOverrides,
    pub start_urls: Vec<String>,
    pub proxy: SealedProxy,
    /// The organisation's domain lists this caller's grant applies to the
    /// launch — as text, parsed by the agent with its own blocklist code.
    /// Empty for owners and admins, who have no grant.
    #[serde(default)]
    pub domain_lists: Vec<DomainListText>,
    /// The key this profile's cookies are encrypted with, wrapped under the
    /// profile key, hex. `None` until the organisation key has been rotated
    /// once: until then the cookie key is derived from the profile key, and
    /// a rotation is what writes it down so it can outlive the old profile
    /// key (migration 0020).
    #[serde(default)]
    pub wrapped_cookie_key: Option<String>,
    /// The organisation key generation at the moment the lock was taken.
    /// The shell checks the key it holds against it and hands it to the
    /// agent, which sends it back with the bundle; a bundle sealed under a
    /// generation that has since been replaced is refused rather than stored
    /// unopenable. `None` from a server older than that check.
    #[serde(default)]
    pub key_generation: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomainListText {
    pub name: String,
    pub body: String,
}

/// A proxy as the server holds it: addressable, and unreadable.
///
/// The credentials travel encrypted and are opened by the desktop shell, which
/// holds the organisation key. The server never had them and the agent never
/// needs the key that opens them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealedProxy {
    pub id: Uuid,
    /// http | https | socks5 | wireguard. For wireguard, host and port are the
    /// config's Endpoint and the whole .conf is the sealed `password`.
    pub kind: String,
    pub host: String,
    pub port: u16,
    /// `{username, password}` as JSON, sealed under a per-proxy data key.
    #[serde(with = "hex_bytes")]
    pub credentials_enc: Vec<u8>,
    /// That data key, wrapped under the organisation key.
    #[serde(with = "hex_bytes")]
    pub wrapped_dek: Vec<u8>,
}

/// The plaintext behind `credentials_enc`. Exists on the client only.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyCredentials {
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum LockConflict {
    Held { holder: LockInfo },
}

// ---------------------------------------------------------------------------
// Bundles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleUploadRequest {
    pub lock_token: String,
    /// Version this upload is based on. Rejected if it is not the current one.
    pub base_version: i32,
    pub kind: String,
    pub size_bytes: i64,
    #[serde(with = "hex_bytes")]
    pub sha256: Vec<u8>,
    #[serde(with = "hex_bytes")]
    pub wrapped_dek: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleUploadResponse {
    pub bundle_id: Uuid,
    pub version: i32,
    /// Presigned PUT. The server never proxies bundle bytes.
    pub upload_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleDownloadResponse {
    pub version: i32,
    /// Snapshot first, then deltas in order.
    pub chain: Vec<BundlePart>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundlePart {
    pub version: i32,
    pub kind: String,
    pub download_url: String,
    #[serde(with = "hex_bytes")]
    pub sha256: Vec<u8>,
    #[serde(with = "hex_bytes")]
    pub wrapped_dek: Vec<u8>,
}

// ---------------------------------------------------------------------------
// Agent local API
// ---------------------------------------------------------------------------

/// Current-authority check, never carrying Cookie values or raw endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileDataAction {
    Launch,
    Focus,
    SiteActivity,
    CookiesExport,
    CookiesImport,
    CookiesMetadata,
    SiteData,
    ExtensionsRead,
    ExtensionsManage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionContext {
    pub bundle_version: i32,
    pub key_generation: i32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileDataAccessRequest {
    pub action: ProfileDataAction,
    pub lock_token: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileDataAccessResponse {
    pub profile_id: Uuid,
    pub action: ProfileDataAction,
    /// Present for launch and extension actions, from the current grant/lease.
    /// Older services omit it; agents must never infer an unrestricted launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_restrictions: Option<crate::rbac::LaunchRestrictions>,
    /// Required for extension actions: binds review to the server's session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_context: Option<ExtensionContext>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartProfileResponse {
    pub pid: u32,
    /// Present only when the caller holds `export_cookies`. Anyone with CDP can
    /// read every cookie, so it is gated by the same permission.
    pub ws_endpoint: Option<String>,
    pub proxy_port: u16,
    pub effective_ip: Option<String>,
    pub timezone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProfileState {
    Stopped,
    Starting,
    Running { pid: u32, since: String },
    Syncing { progress: f32 },
    Failed { reason: String },
}

// ---------------------------------------------------------------------------
// Membership
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberSummary {
    pub user_id: Uuid,
    pub email: String,
    pub role: OrgRole,
    pub joined_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrantRequest {
    pub user_id: Uuid,
    pub permissions: Vec<Perm>,
    pub expires_at: Option<String>,
    /// Organisation domain lists to apply to this person's launches in the
    /// project. Absent keeps what the grant already carries.
    #[serde(default)]
    pub domain_lists: Option<Vec<Uuid>>,
    /// One of the organisation's own roles (server 0017). Absent keeps the
    /// link the grant already has; `null` unlinks it, so the boxes sent in
    /// `permissions` stand on their own; an id links it, and `permissions` is
    /// then ignored in favour of the role's.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub access_role: Option<Option<Uuid>>,
}

/// Tells an absent field from an explicit `null`: absent is the outer `None`
/// (from `#[serde(default)]`), `null` arrives here and becomes `Some(None)`.
fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

// ---------------------------------------------------------------------------

mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        unhex(&s).ok_or_else(|| serde::de::Error::custom("invalid hex"))
    }

    fn hex(v: &[u8]) -> String {
        v.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn unhex(s: &str) -> Option<Vec<u8>> {
        if !s.is_ascii() || !s.len().is_multiple_of(2) {
            return None;
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{BundlePart, BundleUploadRequest, GrantRequest, SealedProxy};

    fn rejects_invalid_hex<T: serde::de::DeserializeOwned>(fixture: serde_json::Value, field: &str) {
        for invalid in ["\u{1f4a5}", "00\u{1f4a5}", "aéa", "éé", "f", "0g", "\0\0"] {
            let mut value = fixture.clone();
            value[field] = serde_json::json!(invalid);
            let error = serde_json::from_value::<T>(value).err().expect("Invalid hex returns a decoding error");
            assert!(error.to_string().contains("invalid hex"), "{field}: {error}");
        }
    }

    #[test]
    fn public_hex_fields_reject_invalid_unicode_without_panicking() {
        let proxy = serde_json::json!({"id":"aaaaaaaa-0000-0000-0000-000000000001",
            "kind":"http","host":"fixture.invalid","port":8080,"credentials_enc":"00","wrapped_dek":"01"});
        for field in ["credentials_enc", "wrapped_dek"] {
            rejects_invalid_hex::<SealedProxy>(proxy.clone(), field);
        }
        let upload = serde_json::json!({"lock_token":"fixture","base_version":1,"kind":"snapshot",
            "size_bytes":1,"sha256":"00","wrapped_dek":"01"});
        let part = serde_json::json!({"version":1,"kind":"snapshot","download_url":"https://fixture.invalid/bundle",
            "sha256":"00","wrapped_dek":"01"});
        for field in ["sha256", "wrapped_dek"] {
            rejects_invalid_hex::<BundleUploadRequest>(upload.clone(), field);
            rejects_invalid_hex::<BundlePart>(part.clone(), field);
        }
    }

    #[test]
    fn public_hex_fields_preserve_all_bytes_empty_values_and_ascii_case() {
        let part = BundlePart { version: 1, kind: "snapshot".into(), download_url: "https://fixture.invalid/bundle".into(),
            sha256: (0..=255).collect(), wrapped_dek: Vec::new() };
        let mut encoded = serde_json::to_value(&part).unwrap();
        assert_eq!(encoded["wrapped_dek"], "");
        let lower = encoded["sha256"].as_str().unwrap().to_string();
        encoded["sha256"] = serde_json::json!(lower.to_uppercase());
        let decoded: BundlePart = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.sha256, part.sha256);
        assert!(decoded.wrapped_dek.is_empty());
        assert_eq!(serde_json::to_value(decoded).unwrap()["sha256"], lower);
    }

    fn parse(extra: &str) -> GrantRequest {
        serde_json::from_str(&format!(
            r#"{{"user_id":"aaaaaaaa-0000-0000-0000-000000000001","permissions":["view"],"expires_at":null{extra}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn absent_null_and_an_id_are_three_different_answers() {
        // Absent keeps the link: attaching a domain list must not unlink a role.
        assert_eq!(parse("").access_role, None);
        assert_eq!(parse(r#","access_role":null"#).access_role, Some(None));
        let id = uuid::Uuid::parse_str("eeeeeeee-0000-0000-0000-000000000001").unwrap();
        assert_eq!(parse(r#","access_role":"eeeeeeee-0000-0000-0000-000000000001""#).access_role, Some(Some(id)));
    }
}
