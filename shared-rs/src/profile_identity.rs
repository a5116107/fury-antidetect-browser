// SPDX-License-Identifier: AGPL-3.0-or-later
//! Versioned identity changes; data reset requires its own confirmation.
use crate::{
    overrides::MachineOverrides,
    persona::{seed, ProfileContext},
    Persona,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub seed: String,
    pub persona_id: String,
    pub overrides: MachineOverrides,
    pub settings: Value,
    pub revision: i64,
}

pub fn supports_replace(snapshot: &Snapshot) -> bool {
    !snapshot
        .overrides
        .core_version
        .as_deref()
        .is_some_and(|pin| pin.starts_with("camoufox-"))
}

impl Snapshot {
    pub fn version(&self) -> String {
        let bytes = serde_json::to_vec(self).expect("identity snapshot is JSON");
        format!("{:x}", Sha256::digest(bytes))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Copy,
    Replace,
    Reset,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyOptions {
    pub name: String,
    pub proxy: bool,
    pub locale: bool,
    pub start_urls: bool,
    pub annotations: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepare {
    pub request_id: String,
    pub mode: Mode,
    pub copy: Option<CopyOptions>,
}
impl Prepare {
    pub fn validate(&self) -> Result<(), &'static str> {
        uuid::Uuid::parse_str(&self.request_id).map_err(|_| "identity.invalid")?;
        match (&self.mode, &self.copy) {
            (Mode::Copy, Some(copy))
                if !copy.name.trim().is_empty()
                    && copy.name.len() <= 160
                    && !copy.name.chars().any(char::is_control) =>
            {
                Ok(())
            }
            (Mode::Replace | Mode::Reset, None) => Ok(()),
            _ => Err("identity.invalid"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirm {
    pub operation_id: String,
    pub expected_version: String,
    pub ack: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResetConfirm {
    pub operation_id: String,
    pub expected_version: String,
    pub data_version: String,
    pub ack: bool,
    pub erase_data: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResetRequest {
    Preview { request_id: String },
    Confirm { confirmation: ResetConfirm },
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResetPhase {
    Prepared,
    Erasing,
    Applied,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResetData {
    pub version: String,
    pub files: u64,
    pub bytes: u64,
    pub pending_cookies: bool,
    pub phase: ResetPhase,
    pub owner: String,
}

impl ResetData {
    pub fn require_owner(&self, actor: &str) -> Result<(), &'static str> {
        if actor == "native" || actor == self.owner {
            Ok(())
        } else {
            Err("identity.ownerChanged")
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Field {
    pub key: String,
    pub before: Value,
    pub after: Value,
    pub changed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub operation_id: String,
    pub profile_id: String,
    pub expected_version: String,
    pub mode: Mode,
    pub copy: Option<CopyOptions>,
    pub created_at: i64,
    pub expires_at: i64,
    pub before: Snapshot,
    pub next_seed: String,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub operation_id: String,
    pub profile_id: String,
    pub target_id: String,
    pub mode: Mode,
    pub version: String,
    pub seed: String,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub plan: Plan,
    pub result: Option<Receipt>,
    pub after: Option<Snapshot>,
    pub restored: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<ResetData>,
}

impl Record {
    pub fn confirm(
        &self,
        request: &Confirm,
        current: &Snapshot,
        now: i64,
    ) -> Result<(), &'static str> {
        if self.plan.mode == Mode::Reset {
            return Err("identity.resetConfirmationRequired");
        }
        if !request.ack {
            return Err("identity.confirmRequired");
        }
        if request.operation_id != self.plan.operation_id
            || request.expected_version != self.plan.expected_version
        {
            return Err("identity.changed");
        }
        if self.plan.mode == Mode::Replace && !supports_replace(&self.plan.before) {
            return Err("identity.engineUnsupported");
        }
        if self.result.is_some() {
            return Ok(());
        }
        if now > self.plan.expires_at {
            return Err("identity.expired");
        }
        if current.version() != self.plan.expected_version {
            return Err("identity.changed");
        }
        Ok(())
    }

    pub fn restore(&self, request: &Confirm, current: &Snapshot) -> Result<(), &'static str> {
        if !request.ack {
            return Err("identity.confirmRequired");
        }
        if !supports_replace(&self.plan.before) {
            return Err("identity.engineUnsupported");
        }
        if request.operation_id != self.plan.operation_id
            || self.plan.mode != Mode::Replace
            || self.result.is_none()
        {
            return Err("identity.invalid");
        }
        let after = self.after.as_ref().ok_or("identity.invalid")?;
        if request.expected_version != after.version() {
            return Err("identity.changed");
        }
        if self.restored {
            return Ok(());
        }
        if current.version() != after.version() {
            return Err("identity.changed");
        }
        Ok(())
    }
}

pub fn prepare(
    request: Prepare,
    profile: &str,
    before: Snapshot,
    catalogue: &[Persona],
    now: i64,
) -> Result<Record, &'static str> {
    use rand::RngCore;
    request.validate()?;
    if request.mode == Mode::Replace && !supports_replace(&before) {
        return Err("identity.engineUnsupported");
    }
    let base = catalogue
        .iter()
        .find(|p| p.id == before.persona_id)
        .ok_or("identity.personaMissing")?;
    let persona = before
        .overrides
        .apply(base, catalogue)
        .map_err(|_| "identity.invalid")?;
    let original = seed::from_hex(&before.seed).ok_or("identity.invalid")?;
    let mut next = original;
    while next == original || next == 0 {
        next = rand::rngs::OsRng.next_u64() & i64::MAX as u64;
    }
    let languages = before
        .settings
        .get("languages")
        .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
        .unwrap_or_else(|| vec!["en-US".into(), "en".into()]);
    let mut context = ProfileContext {
        timezone: before.settings["timezone"].as_str().unwrap_or("UTC").into(),
        ui_locale: crate::locale::ui_locale_for(languages.first().map(String::as_str)),
        languages,
        geolocation: None,
        // The comparison holds the runtime version fixed; a pin is preserved,
        // and the actual installed runtime is verified independently at launch.
        chrome_major: 158,
        chrome_full_version: "158.0.0.0".into(),
    };
    before.overrides.apply_context(&mut context);
    let derive = |value| {
        let mut cfg = persona.derive_core_config(value, &context);
        before.overrides.apply_config(&mut cfg);
        cfg
    };
    let a = derive(original);
    let b = derive(next);
    let gecko = before
        .overrides
        .core_version
        .as_deref()
        .is_some_and(|pin| pin.starts_with("camoufox-"));
    let mut keys = vec![
        ("noise.canvasSeed", "/noise/canvasSeed"),
        ("device", "/navigator"),
        ("screen", "/screen"),
        ("locale", "/locale"),
    ];
    // The managed Gecko adapter intentionally omits audio/client-rect noise.
    if !gecko {
        keys.extend([
            ("noise.audioSeed", "/noise/audioSeed"),
            ("noise.deviceIdSalt", "/noise/deviceIdSalt"),
            ("gpu", "/gpu"),
        ]);
    }
    let mut fields: Vec<Field> = keys
        .into_iter()
        .map(|(key, path)| {
            let left = a.pointer(path).cloned().unwrap_or(Value::Null);
            let right = b.pointer(path).cloned().unwrap_or(Value::Null);
            Field {
                key: key.into(),
                changed: left != right,
                before: left,
                after: right,
            }
        })
        .collect();
    if gecko {
        fields.retain(|field| !field.key.starts_with("noise."));
        fields.insert(
            0,
            Field {
                key: "native_randomization".into(),
                before: json!("original-profile"),
                after: json!("new-profile"),
                changed: true,
            },
        );
    }
    fields.push(Field {
        key: "core".into(),
        before: json!(before.overrides.core_version),
        after: json!(before.overrides.core_version),
        changed: false,
    });
    let plan = Plan {
        operation_id: request.request_id,
        profile_id: profile.into(),
        expected_version: before.version(),
        mode: request.mode,
        copy: request.copy,
        created_at: now,
        expires_at: now + 1800,
        before,
        next_seed: seed::to_hex(next),
        fields,
    };
    Ok(Record {
        plan,
        result: None,
        after: None,
        restored: false,
        reset: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gecko_native_randomization_is_not_a_restorable_fury_seed() {
        let mut snapshot = Snapshot {
            seed: "1234567890abcdef".into(),
            persona_id: "p".into(),
            overrides: MachineOverrides::default(),
            settings: json!({}),
            revision: 0,
        };
        snapshot.overrides.core_version = Some("camoufox-159.0-beta.43".into());
        let request = Prepare {
            request_id: uuid::Uuid::now_v7().to_string(),
            mode: Mode::Replace,
            copy: None,
        };
        assert_eq!(
            prepare(request, "fixture", snapshot, &[], 0).unwrap_err(),
            "identity.engineUnsupported"
        );
    }

    #[test]
    fn requests_are_strict_and_versions_fence_even_an_aba() {
        assert!(serde_json::from_value::<Prepare>(
            json!({"request_id":"x","mode":"replace","copy":null,"seed":"1"})
        )
        .is_err());
        let a = Snapshot {
            seed: "1234567890abcdef".into(),
            persona_id: "p".into(),
            overrides: MachineOverrides::default(),
            settings: json!({"name":"A"}),
            revision: 0,
        };
        let mut b = a.clone();
        b.revision += 2;
        assert_ne!(a.version(), b.version());
        let request = Prepare {
            request_id: uuid::Uuid::now_v7().to_string(),
            mode: Mode::Copy,
            copy: None,
        };
        assert!(request.validate().is_err());
    }
}
