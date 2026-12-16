// SPDX-License-Identifier: AGPL-3.0-or-later
//! Business groups never change project permissions or browser identity.
use serde::{Deserialize, Serialize};

pub const MAX_GROUPS: i64 = 200;
pub const MAX_DEPTH: usize = 5;
const MAX_RANK: i64 = 9_007_199_254_740_991;

pub fn error_code(message: &str) -> Option<&'static str> {
    match message {
        "groups.changed" => Some("groups.changed"),
        "groups.missing" => Some("groups.missing"),
        "groups.scopeMismatch" => Some("groups.scopeMismatch"),
        "groups.invalidName" => Some("groups.invalidName"),
        "groups.invalid" => Some("groups.invalid"),
        "groups.duplicateName" => Some("groups.duplicateName"),
        "groups.limit" => Some("groups.limit"),
        "groups.cycle" => Some("groups.cycle"),
        "groups.depth" => Some("groups.depth"),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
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
        #[serde(default)]
        parent_id: Option<String>,
    },
    Rename {
        id: String,
        name: String,
    },
    Delete {
        id: String,
    },
    MoveGroup {
        id: String,
        parent_id: Option<String>,
    },
    Assign {
        profile_ids: Vec<String>,
        group_id: Option<String>,
    },
    ReorderGroup {
        id: String,
        previous_id: Option<String>,
        next_id: Option<String>,
    },
    ReorderProfiles {
        profile_ids: Vec<String>,
        group_id: Option<String>,
        previous_id: Option<String>,
        next_id: Option<String>,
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
        .filter(|rank| current >= 0 && *rank <= MAX_RANK)
        .ok_or("groups.limit")
}

impl Edit {
    pub fn validate(&self) -> Result<(), &'static str> {
        let id = |s: &str| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        if self.expected_revision < 0 {
            return Err("groups.changed");
        }
        match &self.change {
            Change::Create {
                name: value,
                parent_id,
            } => {
                name(value)?;
                if parent_id.as_deref().is_some_and(|key| !id(key)) {
                    return Err("groups.invalid");
                }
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
            Change::MoveGroup { id: key, parent_id } => {
                if !id(key) || parent_id.as_deref().is_some_and(|key| !id(key)) {
                    return Err("groups.invalid");
                }
            }
            Change::Assign {
                profile_ids,
                group_id,
            }
            | Change::ReorderProfiles {
                profile_ids,
                group_id,
                ..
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
            Change::ReorderGroup { id: key, .. } if !id(key) => return Err("groups.invalid"),
            _ => {}
        }
        if let Change::ReorderGroup {
            previous_id,
            next_id,
            ..
        }
        | Change::ReorderProfiles {
            previous_id,
            next_id,
            ..
        } = &self.change
        {
            if previous_id.as_deref().is_some_and(|key| !id(key))
                || next_id.as_deref().is_some_and(|key| !id(key))
                || (previous_id.is_some() && previous_id == next_id)
            {
                return Err("groups.invalid");
            }
        }
        Ok(())
    }
}

/// A proposed edge is checked against the complete locked scope, including the
/// moved subtree's height. Names, memberships and permissions are not inputs.
pub fn validate_parent(
    groups: &[Group],
    moving: Option<&str>,
    parent: Option<&str>,
) -> Result<(), &'static str> {
    let mut parents: std::collections::HashMap<&str, Option<&str>> = groups
        .iter()
        .map(|group| (group.id.as_str(), group.parent_id.as_deref()))
        .collect();
    if parents.len() != groups.len() || moving.is_some_and(|id| !parents.contains_key(id)) {
        return Err("groups.missing");
    }
    if parent.is_some_and(|id| !parents.contains_key(id)) {
        return Err("groups.scopeMismatch");
    }
    let new_id = moving.unwrap_or("~new-group");
    parents.insert(new_id, parent);
    for id in parents.keys() {
        let mut seen = std::collections::HashSet::new();
        let mut current = Some(*id);
        while let Some(key) = current {
            if !seen.insert(key) {
                return Err("groups.cycle");
            }
            if seen.len() > MAX_DEPTH {
                return Err("groups.depth");
            }
            current = *parents.get(key).ok_or("groups.scopeMismatch")?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranked {
    pub id: String,
    pub rank: i64,
}

/// The neighbours must bound one gap in the complete, current sequence after
/// removing the moving block. Hidden/filtered neighbours never guess a slot.
/// Normally only the moved block changes rank; a dense gap renumbers a bounded
/// surrounding window, expanding only when that window has no free integers.
pub fn rank_plan(
    mut items: Vec<Ranked>,
    moving: &[String],
    previous: Option<&str>,
    next: Option<&str>,
) -> Result<Vec<Ranked>, &'static str> {
    let mut known = std::collections::HashMap::new();
    if items.len() > 50000
        || moving.is_empty()
        || moving.len() > 1000
        || items.iter().any(|row| {
            row.rank < 0 || row.rank > MAX_RANK || known.insert(row.id.clone(), row.rank).is_some()
        })
    {
        return Err("groups.invalid");
    }
    let selected: std::collections::HashSet<_> = moving.iter().collect();
    if selected.len() != moving.len()
        || moving.iter().any(|id| !known.contains_key(id))
        || previous.is_some_and(|id| selected.iter().any(|key| key.as_str() == id))
        || next.is_some_and(|id| selected.iter().any(|key| key.as_str() == id))
    {
        return Err("groups.changed");
    }
    items.sort_by(|a, b| a.rank.cmp(&b.rank).then(a.id.cmp(&b.id)));
    let original: Vec<_> = items.iter().map(|row| row.id.clone()).collect();
    items.retain(|row| !selected.contains(&row.id));
    let at = match previous {
        None => 0,
        Some(id) => {
            items
                .iter()
                .position(|row| row.id == id)
                .ok_or("groups.changed")?
                + 1
        }
    };
    if items.get(at).map(|row| row.id.as_str()) != next {
        return Err("groups.changed");
    }
    items.splice(
        at..at,
        moving.iter().map(|id| Ranked {
            id: id.clone(),
            rank: known[id],
        }),
    );
    if original.iter().eq(items.iter().map(|row| &row.id)) {
        return Ok(Vec::new());
    }
    let mut start = at;
    let mut end = at + moving.len();
    loop {
        let left = if start == 0 { 0 } else { items[start - 1].rank };
        let count = (end - start + 1) as i64;
        let right = items.get(end).map(|row| row.rank).unwrap_or_else(|| {
            left.saturating_add(count.saturating_mul(1024))
                .min(MAX_RANK)
        });
        let step = (right - left) / count;
        if step > 0 {
            for (offset, row) in items[start..end].iter_mut().enumerate() {
                row.rank = left + (offset as i64 + 1) * step;
            }
            return Ok(items
                .into_iter()
                .filter(|row| known[&row.id] != row.rank)
                .collect());
        }
        if start == 0 && end == items.len() {
            return Err("groups.limit");
        }
        let grow = (end - start).max(32);
        start = start.saturating_sub(grow);
        end = end.saturating_add(grow).min(items.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tree_edges_check_the_whole_subtree_and_legacy_payloads_stay_top_level() {
        let mut groups = Vec::new();
        for i in 0..5 {
            let parent = if i == 0 {
                None
            } else {
                Some((i - 1).to_string())
            };
            validate_parent(&groups, None, parent.as_deref()).unwrap();
            groups.push(Group {
                id: i.to_string(),
                parent_id: parent,
                name: i.to_string(),
                rank: 1024,
                revision: 0,
                created_at: String::new(),
                profile_count: 0,
            });
        }
        assert_eq!(
            validate_parent(&groups, None, Some("4")),
            Err("groups.depth")
        );
        assert_eq!(
            validate_parent(&groups, Some("0"), Some("4")),
            Err("groups.cycle")
        );
        assert_eq!(
            validate_parent(&groups, Some("0"), Some("foreign")),
            Err("groups.scopeMismatch")
        );
        groups.push(Group {
            id: "sibling".into(),
            parent_id: None,
            name: "S".into(),
            rank: 2048,
            revision: 0,
            created_at: String::new(),
            profile_count: 0,
        });
        assert_eq!(
            validate_parent(&groups, Some("0"), Some("sibling")),
            Err("groups.depth"),
            "A shallow moved root can have a deep subtree"
        );
        validate_parent(&groups, Some("3"), Some("sibling")).unwrap();
        let old: Edit = serde_json::from_value(
            serde_json::json!({"expected_revision":0,"change":{"action":"create","name":"Legacy"}}),
        )
        .unwrap();
        assert!(matches!(
            old.change,
            Change::Create {
                parent_id: None,
                ..
            }
        ));
        old.validate().unwrap();
    }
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

    #[test]
    fn neighbour_ranks_are_sparse_scoped_and_reject_hidden_or_stale_gaps() {
        let rows: Vec<_> = (0..10000)
            .map(|i| Ranked {
                id: format!("p{i}"),
                rank: (i + 1) * 1024,
            })
            .collect();
        let plan = rank_plan(rows.clone(), &["p9000".into()], Some("p1"), Some("p2")).unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].id, "p9000");
        assert!(plan[0].rank > 2048 && plan[0].rank < 3072);
        for (a, b) in [
            (Some("p1"), Some("p4")),
            (None, Some("p1")),
            (Some("p1"), None),
        ] {
            assert!(rank_plan(rows.clone(), &["p9000".into()], a, b).is_err());
        }
        assert!(rank_plan(rows.clone(), &["foreign".into()], None, Some("p0")).is_err());
        assert!(rank_plan(rows.clone(), &["p1".into()], Some("p1"), Some("p2")).is_err());
        assert!(rank_plan(rows, &["p1".into()], Some("p0"), Some("p2"))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn dense_and_duplicate_ranks_rebalance_only_the_needed_window() {
        let mut rows: Vec<_> = (0..200)
            .map(|i| Ranked {
                id: format!("{i:03}"),
                rank: i,
            })
            .collect();
        rows[70].rank = rows[69].rank;
        for _ in 0..100 {
            let moving = rows.last().unwrap().id.clone();
            let plan = rank_plan(rows.clone(), std::slice::from_ref(&moving), None, Some(&rows[0].id)).unwrap();
            for change in plan {
                rows.iter_mut()
                    .find(|row| row.id == change.id)
                    .unwrap()
                    .rank = change.rank;
            }
            rows.sort_by(|a, b| a.rank.cmp(&b.rank).then(a.id.cmp(&b.id)));
            assert_eq!(rows[0].id, moving);
            assert!(rows.iter().all(|row| row.rank >= 0 && row.rank <= MAX_RANK));
        }
        assert_eq!(rows.len(), 200);
    }
}
