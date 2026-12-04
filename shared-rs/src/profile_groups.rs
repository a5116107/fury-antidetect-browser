// SPDX-License-Identifier: AGPL-3.0-or-later
//! Business groups never change project permissions or browser identity.
use serde::{Deserialize, Serialize};

pub const MAX_GROUPS: i64 = 200;

pub fn error_code(message: &str) -> Option<&'static str> {
    match message {
        "groups.changed" => Some("groups.changed"),
        "groups.missing" => Some("groups.missing"),
        "groups.scopeMismatch" => Some("groups.scopeMismatch"),
        "groups.invalidName" => Some("groups.invalidName"),
        "groups.invalid" => Some("groups.invalid"),
        "groups.duplicateName" => Some("groups.duplicateName"),
        "groups.limit" => Some("groups.limit"),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub rank: i64,
    pub revision: i64,
    pub created_at: String,
    pub profile_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    pub profile_id: String,
    pub group_id: Option<String>,
    pub rank: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub revision: i64,
    pub groups: Vec<Group>,
    pub members: Vec<Membership>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub expected_revision: i64,
    pub change: Change,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Create {
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Delete {
        id: String,
    },
    Assign {
        profile_ids: Vec<String>,
        group_id: Option<String>,
    },
}

pub fn name(value: &str) -> Result<(String, String), &'static str> {
    if value.chars().any(char::is_control) {
        return Err("groups.invalidName");
    }
    let name = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.len() > 80 {
        return Err("groups.invalidName");
    }
    let key = name.to_lowercase();
    if key.len() > 240 {
        return Err("groups.invalidName");
    }
    Ok((name, key))
}

pub fn next_rank(current: i64) -> Result<i64, &'static str> {
    current
        .checked_add(1024)
        .filter(|rank| current >= 0 && *rank <= 9_007_199_254_740_991)
        .ok_or("groups.limit")
}

impl Edit {
    pub fn validate(&self) -> Result<(), &'static str> {
        let id = |s: &str| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        if self.expected_revision < 0 {
            return Err("groups.changed");
        }
        match &self.change {
            Change::Create { name: value } => {
                name(value)?;
            }
            Change::Rename {
                id: key,
                name: value,
            } => {
                if !id(key) {
                    return Err("groups.invalid");
                }
                name(value)?;
            }
            Change::Delete { id: key } if !id(key) => return Err("groups.invalid"),
            Change::Assign {
                profile_ids,
                group_id,
            } => {
                let mut seen = std::collections::HashSet::new();
                if profile_ids.is_empty()
                    || profile_ids.len() > 1000
                    || !profile_ids.iter().all(|key| id(key) && seen.insert(key))
                    || group_id.as_deref().is_some_and(|key| !id(key))
                {
                    return Err("groups.invalid");
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_ids_and_limits_have_one_transport_independent_contract() {
        assert_eq!(
            name("  US   运营 ").unwrap(),
            ("US 运营".into(), "us 运营".into())
        );
        for value in ["", "  ", "team\nname", &"测".repeat(27)] {
            assert!(name(value).is_err());
        }
        assert_eq!(next_rank(i64::MAX), Err("groups.limit"));
        assert!(serde_json::from_value::<Edit>(serde_json::json!({"expected_revision":0,"change":{"action":"delete","id":"one","project_id":"foreign"}})).is_err());
        let duplicate = Edit {
            expected_revision: 0,
            change: Change::Assign {
                profile_ids: vec!["one".into(), "one".into()],
                group_id: None,
            },
        };
        assert_eq!(duplicate.validate(), Err("groups.invalid"));
    }
}
