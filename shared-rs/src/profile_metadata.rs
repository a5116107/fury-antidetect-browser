// SPDX-License-Identifier: AGPL-3.0-or-later
//! A partial edit of operator annotations, never browser identity or secrets.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub status: String,
    pub tags: Vec<String>,
    pub notes: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Changes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub expected: Snapshot,
    pub changes: Changes,
}

impl Snapshot {
    pub fn apply(&self, changes: &Changes) -> Result<Self, &'static str> {
        if changes.status.is_none() && changes.tags.is_none() && changes.notes.is_none() {
            return Err("Choose at least one annotation to change");
        }
        let mut next = self.clone();
        if let Some(status) = &changes.status {
            if status.trim().len() > 80 || status.chars().any(char::is_control) {
                return Err("A stage must fit in 80 UTF-8 bytes and contain no control characters");
            }
            next.status = status.trim().to_owned();
        }
        if let Some(notes) = &changes.notes {
            if notes.len() > 8192 || notes.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
                return Err("Notes must fit in 8192 UTF-8 bytes and contain no unsupported control characters");
            }
            next.notes.clone_from(notes);
        }
        if let Some(tags) = &changes.tags {
            if tags.len() > 50 {
                return Err("Use at most 50 tags");
            }
            let mut unique = Vec::new();
            for tag in tags {
                let tag = tag.trim();
                if tag.is_empty() || tag.len() > 80 || tag.chars().any(char::is_control) {
                    return Err("Each tag needs 1 to 80 UTF-8 bytes without control characters");
                }
                if !unique.iter().any(|t| t == tag) { unique.push(tag.to_owned()); }
            }
            next.tags = unique;
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn before() -> Snapshot { Snapshot { status: "new".into(), tags: vec!["kept".into()], notes: "Original\nnotes".into() } }

    #[test]
    fn a_partial_change_preserves_untouched_annotations() {
        let next = before().apply(&Changes { status: Some(" ready ".into()), ..Default::default() }).unwrap();
        assert_eq!(next.status, "ready"); assert_eq!(next.notes, before().notes); assert_eq!(next.tags, before().tags);
    }
    #[test]
    fn explicit_empty_clears_but_absent_keeps_the_value() {
        let next = before().apply(&Changes { tags: Some(vec![]), notes: Some(String::new()), ..Default::default() }).unwrap();
        assert!(next.tags.is_empty() && next.notes.is_empty()); assert_eq!(next.status, "new");
    }
    #[test]
    fn tags_normalize_without_collapsing_distinct_case_sensitive_tags() {
        let next = before().apply(&Changes { tags: Some(vec!["A".into(), " A ".into(), "a".into()]), ..Default::default() }).unwrap();
        assert_eq!(next.tags, ["A", "a"]);
    }
    #[test]
    fn limits_and_unknown_identity_fields_are_rejected() {
        assert!(before().apply(&Changes::default()).is_err());
        assert!(before().apply(&Changes { status: Some("界".repeat(27)), ..Default::default() }).is_err());
        assert!(before().apply(&Changes { tags: Some(vec!["x".into(); 51]), ..Default::default() }).is_err());
        assert!(before().apply(&Changes { notes: Some("x\0y".into()), ..Default::default() }).is_err());
        assert!(before().apply(&Changes { notes: Some("x".repeat(8193)), ..Default::default() }).is_err());
        assert!(serde_json::from_value::<Changes>(serde_json::json!({"status":"ready","proxy_id":"OTHER"})).is_err());
        assert!(serde_json::from_value::<Snapshot>(serde_json::json!({"status":"new"})).is_err());
    }
    #[test]
    fn annotation_undo_uses_the_same_complete_expected_snapshot() {
        let first = before();
        let after = first.apply(&Changes { status: Some("ready".into()), ..Default::default() }).unwrap();
        let restored = after.apply(&Changes { status: Some(first.status.clone()), tags: Some(first.tags.clone()), notes: Some(first.notes.clone()) }).unwrap();
        assert_eq!(restored, first); assert_ne!(after, first);
    }
}
