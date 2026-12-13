// SPDX-License-Identifier: AGPL-3.0-or-later
//! Opaque team handoff for the existing desktop Cookie import lifecycle.
use crate::overrides::MachineOverrides;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const MAX_CIPHER_BYTES: usize = 16 * 1024 * 1024;

/// Shared by the server's current profile and the Agent's actual launch spec.
/// Annotation/group/proxy changes do not masquerade as a new fingerprint.
pub fn binding(
    seed: u64,
    persona: &str,
    overrides: &MachineOverrides,
    timezone: Option<&str>,
    languages: Option<&[String]>,
) -> String {
    let languages = languages.filter(|v| !v.is_empty());
    let bytes = serde_json::to_vec(&(seed, persona, overrides, timezone, languages))
        .expect("profile fingerprint contains serializable fields");
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub version: Uuid,
    pub created_at: i64,
    pub binding: String,
    pub key_generation: i32,
    pub state: String,
    /// A durable claim may have dispatched writes; false proves no queue batch
    /// was sent. This is not a claim that browser execution already happened.
    pub claimed: bool,
    pub count: usize,
    pub wrapped_dek: String,
    pub summary: String,
    /// Only returned by the single successful claim, never by inspection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<String>,
    pub reason: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub profile_id: Uuid,
    pub org_id: Uuid,
    pub identity_revision: i64,
    pub binding: String,
    pub key_generation: i32,
    pub chromium: bool,
    pub open: bool,
    pub pending: Option<Record>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Stage {
        previous_version: Option<Uuid>,
        expected_revision: i64,
        binding: String,
        key_generation: i32,
        version: Uuid,
        count: usize,
        wrapped_dek: String,
        summary: String,
        payload: String,
    },
    Cancel {
        version: Uuid,
    },
    Claim {
        version: Uuid,
        lock_token: String,
        binding: String,
        key_generation: i32,
    },
    Check {
        version: Uuid,
        lock_token: String,
    },
    Finish {
        version: Uuid,
        lock_token: String,
        state: String,
        summary: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_context_normalizes_automatic_languages_and_changes_on_identity() {
        let empty = Vec::new();
        let overrides = MachineOverrides::default();
        let value = binding(1, "persona", &overrides, None, None);
        assert_eq!(value, binding(1, "persona", &overrides, None, Some(&empty)));
        assert_ne!(value, binding(2, "persona", &overrides, None, None));
        assert_ne!(
            value,
            binding(1, "persona", &overrides, Some("Etc/UTC"), None)
        );
        assert_ne!(value, binding(1, "other", &overrides, None, None));
    }

    #[test]
    fn closed_state_protocol_is_strict_and_does_not_accept_a_lease_as_authority() {
        assert!(serde_json::from_value::<Request>(serde_json::json!({
            "action":"cancel","version":Uuid::now_v7(),"cookies":[]
        }))
        .is_err());
        assert!(serde_json::from_value::<Request>(serde_json::json!({
            "action":"authorize","lock_token":"anything"
        }))
        .is_err());
    }
}
