// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Where this installation points, and what it calls itself.
//!
//! Fury is self-hosted, so there is no address to hard-code: the first thing a
//! new installation needs is somewhere to connect to. That makes the server URL
//! a first-class setting rather than a build-time constant, and the app has to
//! be usable before one exists.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// See `Settings::own_public_key`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OwnPublicKey {
    pub server: String,
    pub email: String,
    /// base64, as sent to the server at enrolment.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerationOrg {
    pub server: String,
    pub org_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    /// Base URL of the Fury server, without a trailing slash. `None` until the
    /// operator has been asked.
    pub server_url: Option<String>,

    /// Stable identifier for this installation.
    ///
    /// The server uses it to recognise a returning machine, which is what lets
    /// an agent reclaim a lock it already holds after a crash instead of
    /// waiting out the timeout.
    pub machine_id: String,

    /// The address that signed in last, so unlocking after a restart asks for a
    /// password rather than for both. Not a credential — the token is in the
    /// keychain and the key it protects is not stored anywhere.
    #[serde(default)]
    pub last_email: Option<String>,

    /// The last server this installation was pointed at, kept after it stops
    /// being pointed at one.
    ///
    /// `server_url` is the live connection and goes to None the moment somebody
    /// chooses to work locally. This one does not, and that is the whole point:
    /// a session lasts twelve hours, so a machine left overnight comes back to
    /// a sign-in screen, and one press of "work without an account" underneath
    /// it forgot the address as well. What was left was the first-run screen,
    /// asking for a server, from somebody who had one — with the token and the
    /// organisation key still sitting in the keychain, unreachable because
    /// nothing remembered which server they belonged to.
    ///
    /// Not a credential: an address, beside the address that signed in.
    #[serde(default)]
    pub last_server: Option<String>,

    /// This installation's own public key, as generated or opened here, with
    /// the server and address it belongs to: what the verification code on the
    /// "waiting to be let in" screen is computed from (crypto::verify_code).
    /// Kept here rather than asked of the server, because the point of the
    /// code is to check what the server lists. Not a secret.
    #[serde(default)]
    pub own_public_key: Option<OwnPublicKey>,

    /// Where the one number below lived before it was kept per server. Read
    /// from an old file, moved into `ork_generations` by `load`, written as 0.
    #[serde(default)]
    pub ork_generation: i32,

    /// Highest accepted generation per JSON [server, organization] identity.
    /// Bare server keys are legacy watermarks retained as a conservative
    /// fallback: an old file does not prove which organizations used them.
    #[serde(default)]
    pub ork_generations: std::collections::BTreeMap<String, i32>,
    #[serde(default)]
    pub generation_org: Option<GenerationOrg>,

    /// Whether the organisation key is remembered between launches.
    ///
    /// On by default. Off means the password is asked for on every start,
    /// which is a real choice for a shared machine and a bad default for a
    /// tool somebody opens ten times a day.
    #[serde(default = "yes")]
    pub remember_org_key: bool,

    /// An account recovery that has started on this machine and not finished:
    /// the server, the address, and the attempt's handle. Kept so that a
    /// 24-hour wait is not restarted by closing the app. Not the code: without
    /// it the handle opens nothing (docs/25).
    #[serde(default)]
    pub pending_recovery: Option<PendingRecovery>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingRecovery {
    pub server: String,
    pub email: String,
    pub request: String,
    pub secret: String,
}

fn yes() -> bool {
    true
}

impl Settings {
    /// Loads settings, or produces fresh ones with a new machine id.
    ///
    /// A corrupt file is replaced rather than fatal: the only thing that would
    /// be lost is the machine id, and refusing to start over a malformed
    /// preferences file would strand the operator with no way back in.
    pub fn load(dir: &PathBuf) -> Self {
        let path = Self::path(dir);
        match std::fs::read_to_string(&path).ok().and_then(|raw| {
            serde_json::from_str::<Settings>(&raw)
                .inspect_err(|e| eprintln!("settings: ignoring unreadable {path:?}: {e}"))
                .ok()
        }) {
            Some(mut s) => {
                if s.machine_id.is_empty() {
                    s.machine_id = new_machine_id();
                }
                s.adopt_legacy_generation();
                s
            }
            None => Settings {
                last_email: None,
                last_server: None,
                own_public_key: None,
                ork_generation: 0,
                ork_generations: Default::default(),
                generation_org: None,
                remember_org_key: true,
                pending_recovery: None,
                server_url: None,
                machine_id: new_machine_id(),
            },
        }
    }

    pub fn save(&self, dir: &PathBuf) -> anyhow::Result<()> {
        std::fs::create_dir_all(dir)?;
        let json = serde_json::to_string_pretty(self)?;
        // Write-then-rename: a power cut mid-write would otherwise leave a
        // truncated file, and the recovery above would silently mint a new
        // machine id — which the server would read as a different computer.
        let tmp = Self::path(dir).with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(tmp, Self::path(dir))?;
        Ok(())
    }

    fn path(dir: &PathBuf) -> PathBuf {
        dir.join("settings.json")
    }

    /// The single number an older version kept belongs to the server that
    /// version was last pointed at: the only one it can have come from that
    /// this file still names.
    fn adopt_legacy_generation(&mut self) {
        if self.ork_generation > 0 {
            if let Some(server) = self.server_url.clone().or_else(|| self.last_server.clone()) {
                let seen = self.ork_generations.entry(server).or_insert(0);
                *seen = (*seen).max(self.ork_generation);
            }
        }
        self.ork_generation = 0;
    }

    fn generation_key(server: &str, org_id: &str) -> String {
        serde_json::to_string(&(server, org_id)).expect("string tuple serializes")
    }

    pub fn seen_generation_for(&self, org_id: &str) -> i32 {
        self.server_url.as_ref().and_then(|server| self.ork_generations
            .get(&Self::generation_key(server, org_id)).or_else(|| self.ork_generations.get(server)))
            .copied().unwrap_or(0)
    }

    pub fn seen_generation(&self) -> i32 {
        if let Some(scope) = self.generation_org.as_ref().filter(|scope| Some(&scope.server) == self.server_url.as_ref()) {
            self.seen_generation_for(&scope.org_id)
        } else {
            self.server_url.as_ref().and_then(|server| self.ork_generations.get(server)).copied().unwrap_or(0)
        }
    }

    /// Bind only an identity resolved by the authenticated server transport.
    /// Moving to a different org never resets another org's watermark.
    pub fn bind_generation_org(&mut self, server: &str, org_id: &str) -> bool {
        let scope = GenerationOrg {server: server.to_string(), org_id: org_id.to_string()};
        let changed = self.generation_org.as_ref() != Some(&scope);
        self.generation_org = Some(scope);
        changed
    }

    /// Record a generation this machine opened a key of. Never lowers it.
    /// True when the number moved, which is when the file needs saving.
    pub fn accept_generation(&mut self, generation: i32) -> bool {
        let baseline = self.seen_generation();
        let Some(scope) = self.generation_org.as_ref().filter(|scope| Some(&scope.server) == self.server_url.as_ref()) else { return false };
        let seen = self.ork_generations.entry(Self::generation_key(&scope.server, &scope.org_id)).or_insert(baseline);
        if generation > *seen {
            *seen = generation;
            true
        } else {
            false
        }
    }

    /// Only for a brand-new org whose first keypair was made locally by
    /// signup/owner invitation. Never resets an already known org, or assigns
    /// a previous server-wide watermark to a newly created identity.
    pub fn start_generation(&mut self, server: &str, org_id: &str) {
        let seen = self.ork_generations.entry(Self::generation_key(server, org_id)).or_insert(0);
        *seen = (*seen).max(1);
        self.generation_org = Some(GenerationOrg {server: server.to_string(), org_id: org_id.to_string()});
    }

}

fn new_machine_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// What this machine is called in the profile lock column.
///
/// The browser build could only offer `navigator.platform`, so every Mac in an
/// organisation showed up as "MacIntel" — useless for the one question the
/// column answers, which is *whose* machine is holding the profile. Here the
/// real device name is available.
pub fn machine_name() -> String {
    let name = whoami::devicename();
    if name.trim().is_empty() {
        "unknown machine".to_string()
    } else {
        name
    }
}

/// Normalises a server URL as typed by a human.
///
/// Accepts `fury.example.com`, `https://fury.example.com/`, and
/// `http://127.0.0.1:8901`. Rejects anything that is not http(s), because a
/// typo'd scheme would otherwise surface much later as an opaque transport
/// error.
pub fn normalise_server_url(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Enter the address of your Fury server.".into());
    }

    // Split the scheme off *before* touching trailing slashes. Stripping them
    // first turns "https://" into "https:", which no longer looks like it has a
    // scheme and so gets another one prepended — "https://https:", an address
    // that would be saved happily and fail much later.
    let (scheme, rest) = match trimmed.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        // Default to https. Someone self-hosting on plain http has to say so,
        // rather than having credentials sent in the clear because they left
        // the scheme off.
        None => ("https".to_string(), trimmed),
    };

    if scheme != "http" && scheme != "https" {
        return Err("The address must start with http:// or https://".into());
    }

    let host = rest.trim_end_matches('/');
    if host.is_empty() {
        return Err("That address has no host.".into());
    }
    Ok(format!("{scheme}://{host}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_host_becomes_https() {
        assert_eq!(
            normalise_server_url("fury.example.com").unwrap(),
            "https://fury.example.com"
        );
    }

    #[test]
    fn plain_http_must_be_spelled_out() {
        // Not rejected — self-hosting on a LAN is legitimate — but it cannot
        // happen by omission.
        assert_eq!(
            normalise_server_url("http://127.0.0.1:8901").unwrap(),
            "http://127.0.0.1:8901"
        );
    }

    #[test]
    fn trailing_slashes_do_not_produce_double_slashes_later() {
        assert_eq!(
            normalise_server_url("  https://fury.example.com/  ").unwrap(),
            "https://fury.example.com"
        );
    }

    #[test]
    fn other_schemes_are_refused() {
        assert!(normalise_server_url("ftp://fury.example.com").is_err());
        assert!(normalise_server_url("file:///etc/passwd").is_err());
        assert!(normalise_server_url("").is_err());
        assert!(normalise_server_url("   ").is_err());
    }

    #[test]
    fn a_scheme_with_no_host_is_refused() {
        // Regression: stripping trailing slashes before splitting the scheme
        // turned this into "https://https:" and accepted it.
        assert!(normalise_server_url("https://").is_err());
        assert!(normalise_server_url("http://").is_err());
        assert!(normalise_server_url("https:///").is_err());
    }

    #[test]
    fn the_scheme_is_normalised_but_the_host_is_not() {
        // Hostnames are case-insensitive in DNS but a path would not be, and
        // the server URL is used as the keychain account name — changing its
        // case would orphan a stored token.
        assert_eq!(
            normalise_server_url("HTTPS://Fury.Example.com").unwrap(),
            "https://Fury.Example.com"
        );
    }

    fn pointed_at(server: &str) -> Settings {
        let mut s = Settings { server_url: Some(server.into()), ..Default::default() };
        s.bind_generation_org(server, "org-a");
        s
    }

    #[test]
    fn a_generation_seen_on_one_server_says_nothing_about_another() {
        // The report of 10.11.2026: a key rotated on the old server, then a
        // new server whose organisation is at generation 1.
        let mut s = pointed_at("https://old.example");
        assert!(s.accept_generation(2));
        s.server_url = Some("https://new.example".into());
        assert_eq!(s.seen_generation(), 0);
        s.bind_generation_org("https://new.example", "org-a");
        assert!(s.accept_generation(1));
        // And going back, the old server's number is still there.
        s.server_url = Some("https://old.example".into());
        s.bind_generation_org("https://old.example", "org-a");
        assert_eq!(s.seen_generation(), 2);
    }

    #[test]
    fn a_generation_never_goes_back_by_being_accepted() {
        let mut s = pointed_at("https://a.example");
        assert!(s.accept_generation(3));
        assert!(!s.accept_generation(2));
        assert_eq!(s.seen_generation(), 3);
    }

    #[test]
    fn organizations_on_one_server_keep_independent_monotonic_watermarks() {
        let mut s = pointed_at("https://a.example");
        s.accept_generation(4);
        assert_eq!(s.seen_generation_for("org-b"), 0);
        s.bind_generation_org("https://a.example", "org-b");
        s.accept_generation(1);
        assert_eq!(s.seen_generation(), 1);
        s.bind_generation_org("https://a.example", "org-a");
        assert_eq!(s.seen_generation(), 4, "A new member of the same org never resets its watermark");
        assert!(!s.accept_generation(1));
        let reread: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(reread.seen_generation_for("org-b"), 1);
        assert_eq!(reread.seen_generation_for("org-a"), 4);
    }

    #[test]
    fn ambiguous_legacy_watermarks_are_never_assigned_or_lowered_by_account_switches() {
        let mut s: Settings = serde_json::from_str(r#"{"server_url":"https://a.example","machine_id":"m","last_email":"A@example.test","ork_generations":{"https://a.example":4,"https://unknown.example":8}}"#).unwrap();
        s.adopt_legacy_generation();
        assert_eq!(s.seen_generation_for("org-b"),4,"Unknown orgs keep the legacy rollback guard");
        s.bind_generation_org("https://a.example","org-b");
        assert_eq!(s.ork_generations["https://a.example"],4,"Another account never consumes the old watermark");
        assert!(!s.accept_generation(2));
        assert_eq!(s.seen_generation(),4,"An unscoped legacy guard is never lowered by runtime observation");
        s.last_email=Some("b@example.test".into());
        s.adopt_legacy_generation();
        s.bind_generation_org("https://a.example","org-a");
        assert_eq!(s.ork_generations["https://a.example"],4);
        assert_eq!(s.seen_generation(),4);
        assert_eq!(s.seen_generation_for("org-b"),4);
        s.bind_generation_org("https://unknown.example","foreign-org");
        assert_eq!(s.ork_generations["https://unknown.example"],8,"Missing legacy owner remains unresolved, never assigned to a later account");
    }

    #[test]
    fn locally_created_org_does_not_inherit_or_erase_a_legacy_server_guard() {
        let mut s: Settings = serde_json::from_str(r#"{"server_url":"https://a.example","machine_id":"m","last_email":"a@example.test","ork_generation":4}"#).unwrap();
        s.adopt_legacy_generation();
        s.start_generation("https://a.example","new-org");
        assert_eq!(s.seen_generation(),1);
        s.bind_generation_org("https://a.example","new-org");
        assert_eq!(s.seen_generation(),1);
        assert_eq!(s.seen_generation_for("old-unknown-org"),4);
        s.accept_generation(3);
        s.start_generation("https://a.example","new-org");
        assert_eq!(s.seen_generation(),3,"A local enrollment cannot reset the same org either");
    }

    #[test]
    fn the_number_an_older_version_kept_goes_to_its_server() {
        let mut s: Settings = serde_json::from_str(
            r#"{"server_url":null,"machine_id":"m","last_server":"https://a.example","ork_generation":3}"#,
        )
        .unwrap();
        s.adopt_legacy_generation();
        assert_eq!(s.ork_generation, 0);
        s.server_url = Some("https://a.example".into());
        assert_eq!(s.seen_generation(), 3);
        s.server_url = Some("https://b.example".into());
        assert_eq!(s.seen_generation(), 0);
    }

    #[test]
    fn a_machine_always_has_a_name() {
        assert!(!machine_name().trim().is_empty());
    }
}
