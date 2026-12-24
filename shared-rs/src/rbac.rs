// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Permission model.
//!
//! Permissions are a bitmask stored in `project_grants.permissions` and
//! `profile_grants.permissions`. The original ten bits are documented in
//! `server/migrations/0001_init.sql`; later capabilities append stable bits.
//! An existing numeric grant is never expanded when this enum grows.
//!
//! The organisation role sets a *ceiling*. The grant sets the actual set.
//! Effective permissions = role ceiling ∩ grant.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrgRole {
    Owner,
    Admin,
    Manager,
    Member,
}

/// A single capability. Values are stable — never renumber.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Perm {
    /// See the project and its profiles.
    View = 1,
    /// Launch a profile.
    Launch = 2,
    /// Rename, retag, edit notes and start options.
    EditProfile = 4,
    /// Change persona, seed, fingerprint overrides.
    EditFingerprint = 8,
    /// Attach or detach a proxy.
    EditProxy = 16,
    /// See passwords, TOTP secrets and proxy credentials in the clear.
    RevealSecrets = 32,
    /// Export cookies or the whole bundle. Also gates CDP access, because
    /// anyone with CDP can read every cookie anyway.
    ExportCookies = 64,
    CreateProfile = 128,
    DeleteProfile = 256,
    /// Grant access to others, and force-unlock a stuck profile.
    ManageAccess = 512,
    /// Read retained site activity and cookie metadata, not cookie values.
    ReadSiteActivity = 1024,
    /// Import, edit or delete cookies and explicitly scoped site data.
    /// Does not permit exporting cookie values or obtaining raw CDP access.
    ManageSiteData = 2048,
    /// Manage project-local business groups and their shared manual order.
    /// Does not grant access to profiles or permission to move them.
    ManageGroups = 4096,
    /// Permanently erase a shared profile's browser data and rotate its identity.
    /// This is separate from site-data editing and is never inferred from an
    /// older numeric grant.
    ResetProfile = 8192,
}

impl Perm {
    pub const ALL: [Perm; 14] = [
        Perm::View,
        Perm::Launch,
        Perm::EditProfile,
        Perm::EditFingerprint,
        Perm::EditProxy,
        Perm::RevealSecrets,
        Perm::ExportCookies,
        Perm::CreateProfile,
        Perm::DeleteProfile,
        Perm::ManageAccess,
        Perm::ReadSiteActivity,
        Perm::ManageSiteData,
        Perm::ManageGroups,
        Perm::ResetProfile,
    ];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PermSet(pub i64);

impl PermSet {
    pub const NONE: PermSet = PermSet(0);

    /// Everything. Only ever produced from an owner/admin role ceiling.
    pub fn all() -> Self {
        PermSet(Perm::ALL.iter().fold(0, |acc, p| acc | *p as i64))
    }

    /// The set every anti-detect team hands its operators: open the profile,
    /// work in the logged-in account, take nothing home.
    pub fn operator() -> Self {
        Self::from_iter([Perm::View, Perm::Launch])
    }

    /// A profile owner who manages their own accounts end to end.
    pub fn full_profile_work() -> Self {
        Self::from_iter([
            Perm::View,
            Perm::Launch,
            Perm::EditProfile,
            Perm::EditFingerprint,
            Perm::EditProxy,
            Perm::RevealSecrets,
            Perm::ExportCookies,
            Perm::CreateProfile,
            Perm::ResetProfile,
        ])
    }

    pub fn has(self, p: Perm) -> bool {
        self.0 & (p as i64) != 0
    }

    pub fn with(self, p: Perm) -> Self {
        PermSet(self.0 | p as i64)
    }

    pub fn without(self, p: Perm) -> Self {
        PermSet(self.0 & !(p as i64))
    }

    pub fn intersect(self, other: PermSet) -> Self {
        PermSet(self.0 & other.0)
    }

    pub fn to_vec(self) -> Vec<Perm> {
        Perm::ALL.iter().copied().filter(|p| self.has(*p)).collect()
    }
}

impl FromIterator<Perm> for PermSet {
    fn from_iter<I: IntoIterator<Item = Perm>>(perms: I) -> Self {
        PermSet(perms.into_iter().fold(0, |acc, p| acc | p as i64))
    }
}

/// The maximum a role can ever hold, regardless of what a grant says.
///
/// The one hard rule: a plain `Member` can never be handed `ManageAccess`.
/// Otherwise a manager could quietly delegate access control downwards and
/// the org owner would lose the ability to reason about who can reach what.
pub fn role_ceiling(role: OrgRole) -> PermSet {
    match role {
        OrgRole::Owner | OrgRole::Admin | OrgRole::Manager => PermSet::all(),
        OrgRole::Member => PermSet::all().without(Perm::ManageAccess),
    }
}

/// Owners and admins reach every project in the org without an explicit grant.
pub fn has_implicit_project_access(role: OrgRole) -> bool {
    matches!(role, OrgRole::Owner | OrgRole::Admin)
}

/// Effective permissions for a user on a project.
///
/// `grant` is `None` when no explicit grant row exists.
pub fn effective(role: OrgRole, grant: Option<PermSet>) -> PermSet {
    if has_implicit_project_access(role) {
        return PermSet::all();
    }
    match grant {
        Some(g) => g.intersect(role_ceiling(role)),
        None => PermSet::NONE,
    }
}

/// Hardening the agent must apply when launching for this permission set.
///
/// This is the technical half of the "operator without secrets" model: the UI
/// hiding a button is not a control, these flags are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchRestrictions {
    /// Refuse to hand out the CDP WebSocket endpoint over the local API.
    pub deny_cdp: bool,
    /// Pass `--fury-lock-devtools` to the core.
    pub lock_devtools: bool,
    /// Block chrome://settings/passwords, bookmark export, profile export.
    pub lock_data_export: bool,
    /// Wipe the unpacked user-data-dir on exit instead of keeping a local cache.
    pub wipe_on_exit: bool,
    /// Fetch credentials via one-shot autofill tokens rather than handing the
    /// encrypted blob to the client.
    pub autofill_only: bool,
}

impl LaunchRestrictions {
    pub fn for_perms(p: PermSet) -> Self {
        let can_export = p.has(Perm::ExportCookies);
        let can_reveal = p.has(Perm::RevealSecrets);
        LaunchRestrictions {
            deny_cdp: !can_export,
            lock_devtools: !can_export,
            lock_data_export: !can_export,
            wipe_on_exit: !can_export,
            autofill_only: !can_reveal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_collection_preserves_empty_duplicate_and_existing_call_semantics() {
        let empty: PermSet = std::iter::empty().collect();
        assert_eq!(empty, PermSet::NONE);
        let collected: PermSet = [Perm::View, Perm::Launch, Perm::View].into_iter().collect();
        assert_eq!(collected, PermSet::operator());
        assert_eq!(PermSet::from_iter([Perm::View, Perm::Launch]), collected);
        assert!(!collected.has(Perm::ManageAccess));
        assert_eq!(serde_json::to_value(collected).unwrap(), serde_json::json!(3));
    }

    #[test]
    fn workspace_rights_do_not_expand_existing_explicit_grants() {
        let old_all = PermSet(1023);
        for role in [OrgRole::Manager, OrgRole::Member] {
            let actual = effective(role, Some(old_all));
            for permission in [Perm::ReadSiteActivity, Perm::ManageSiteData, Perm::ManageGroups, Perm::ResetProfile] {
                assert!(!actual.has(permission), "A legacy grant gained {permission:?}");
            }
        }
        assert_eq!(Perm::ManageAccess as i64, 512);
        assert_eq!(Perm::ReadSiteActivity as i64, 1024);
        assert_eq!(Perm::ManageSiteData as i64, 2048);
        assert_eq!(Perm::ManageGroups as i64, 4096);
        assert_eq!(Perm::ResetProfile as i64, 8192);
        assert_eq!(serde_json::to_value(old_all).unwrap(), serde_json::json!(1023));
        for permission in Perm::ALL {
            let encoded = serde_json::to_value(permission).unwrap();
            assert_eq!(serde_json::from_value::<Perm>(encoded).unwrap(), permission);
        }
    }

    #[test]
    fn narrow_workspace_rights_never_open_cookie_values_or_debugger() {
        let permissions = PermSet::from_iter([
            Perm::View,
            Perm::ReadSiteActivity,
            Perm::ManageSiteData,
            Perm::ManageGroups,
        ]);
        assert!(!permissions.has(Perm::ExportCookies));
        assert!(!permissions.has(Perm::ManageAccess));
        assert!(!permissions.has(Perm::EditProfile));
        assert!(LaunchRestrictions::for_perms(permissions).deny_cdp);
        assert_eq!(effective(OrgRole::Member, Some(permissions)), permissions);
        assert_eq!(effective(OrgRole::Member, None), PermSet::NONE);
    }

    #[test]
    fn operator_cannot_take_data_home() {
        let p = effective(OrgRole::Member, Some(PermSet::operator()));
        assert!(p.has(Perm::Launch));
        assert!(!p.has(Perm::RevealSecrets));
        assert!(!p.has(Perm::ExportCookies));

        let r = LaunchRestrictions::for_perms(p);
        assert!(r.deny_cdp, "CDP access equals full cookie access");
        assert!(r.lock_devtools);
        assert!(r.wipe_on_exit);
        assert!(r.autofill_only);
    }

    #[test]
    fn member_without_grant_sees_nothing() {
        assert_eq!(effective(OrgRole::Member, None), PermSet::NONE);
    }

    #[test]
    fn admin_bypasses_grants() {
        assert_eq!(effective(OrgRole::Admin, None), PermSet::all());
    }

    #[test]
    fn grant_cannot_exceed_role_ceiling() {
        let p = effective(OrgRole::Member, Some(PermSet::all()));
        assert_eq!(p, PermSet::all().intersect(role_ceiling(OrgRole::Member)));
    }
}
