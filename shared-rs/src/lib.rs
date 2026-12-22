// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Types shared between `fury-server` and `fury-agent`.
//!
//! Everything here is transport-agnostic: no axum, no sqlx, no reqwest. Both
//! sides depend on this crate so the wire format cannot drift.

pub mod totp;
pub mod api;
pub mod capture;
pub mod domains;
pub mod extensions;
pub mod catalogue;
pub mod cookie_input;
pub mod cookie_pending;
pub mod fingerprint;
pub mod fonts;
pub mod keys;
pub mod recovery;
pub mod locale;
pub mod overrides;
pub mod resource_policy;
pub mod persona;
pub mod proxy_list;
pub mod proxy_session;
pub mod profile_metadata;
pub mod profile_startup;
pub mod profile_identity;
pub mod profile_groups;
pub mod rbac;

pub use fingerprint::FingerprintConfig;
pub use persona::{Persona, ProfileContext};
pub use rbac::{effective, LaunchRestrictions, OrgRole, Perm, PermSet};

/// Local display preferences shared by the snapshot writer, recovery and WebView.
pub fn backup_preference_key(key: &str) -> bool {
    static KEYS: std::sync::LazyLock<Vec<&str>> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../shared/backup-preferences.json"))
            .expect("embedded backup preference names")
    });
    KEYS.contains(&key)
}

/// Bumped when the fingerprint config schema changes in a way the core must
/// know about. The core refuses to start on an unknown version rather than
/// silently ignoring fields it does not understand.
pub const FINGERPRINT_SCHEMA_VERSION: u32 = 1;
