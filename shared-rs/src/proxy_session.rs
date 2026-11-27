// SPDX-License-Identifier: AGPL-3.0-or-later
//! Interpret provider gateway options, never infer an expiry or contact a provider.

use crate::proxy_list::ParsedProxy;
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SessionInfo {
    pub format: &'static str,
    pub requested_country: String,
    /// A digest label, not the provider's session identifier or account name.
    pub label: String,
    pub duration_parameter: Option<String>,
    pub requested_duration: Option<u32>,
    pub provider_options: Vec<(String, String)>,
    pub revision: String,
}

struct Fields<'a> {
    format: &'static str,
    user: &'a str,
    session_start: usize,
    session_end: usize,
    country: &'a str,
}

fn token<'a>(user: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!("-{name}-");
    let mut positions = user.match_indices(&marker);
    let (start, _) = positions.next()?;
    if positions.next().is_some() { return None; }
    user.get(start + marker.len()..)?.split('-').next().filter(|s| !s.is_empty())
}

fn fields(user: &str) -> Option<Fields<'_>> {
    if user.len() > 255 || user.chars().any(char::is_control) { return None; }
    let country = token(user, "region")?;
    if country.len() != 2 || !country.bytes().all(|b| b.is_ascii_alphabetic()) { return None; }
    let (format, marker) = match (user.contains("-sid-"), user.contains("-session-")) {
        (true, false) => ("sid", "-sid-"),
        (false, true) => ("session", "-session-"),
        _ => return None,
    };
    let position = user.find(marker)?;
    let value = token(user, if format == "sid" { "sid" } else { "session" })?;
    if position == 0 || value.len() > 64 || !value.bytes().all(|b| b.is_ascii_alphanumeric()) { return None; }
    let session_start = position + marker.len();
    Some(Fields { format, user, session_start, session_end: session_start + value.len(), country })
}

pub fn describe(proxy: &ParsedProxy) -> Option<SessionInfo> {
    let user = proxy.username.as_deref()?;
    let f = fields(user)?;
    let parameter = if f.format == "sid" { "t" } else { "sessTime" };
    let duration = token(user, parameter).and_then(|s| s.parse::<u32>().ok()).filter(|n| *n > 0 && *n <= 1_000_000);
    let allowed = ["zone", "asn", "sessAuto"];
    let provider_options = allowed.into_iter().filter_map(|name| {
        let value = token(user, name)?;
        let safe = match name {
            "zone" => matches!(value,"custom"|"residential"|"resi"|"mobile"|"datacenter"|"static"),
            "sessAuto" => matches!(value,"0"|"1"),
            "asn" => value.strip_prefix("ASN").or_else(||value.strip_prefix("AS"))
                .is_some_and(|n| !n.is_empty() && n.len()<=10 && n.bytes().all(|b|b.is_ascii_digit())),
            _ => false,
        };
        safe
            .then(|| (name.to_string(), value.to_string()))
    }).collect();
    let digest = format!("{:x}", Sha256::digest(&user.as_bytes()[f.session_start..f.session_end]));
    Some(SessionInfo {
        format: f.format, requested_country: f.country.to_ascii_uppercase(),
        label: format!("SID-{}", &digest[..8]),
        duration_parameter: duration.map(|_| parameter.to_string()), requested_duration: duration,
        provider_options, revision: revision(proxy),
    })
}

pub fn revision(proxy: &ParsedProxy) -> String {
    format!("{:x}", Sha256::digest(proxy.identity().as_bytes()))
}

/// Replace exactly the session fragment; all other credential bytes stay intact.
pub fn replace(proxy: &ParsedProxy, session: &str) -> Option<String> {
    let f = fields(proxy.username.as_deref()?)?;
    if session.is_empty() || session.len() > 64 || !session.bytes().all(|b| b.is_ascii_alphanumeric()) { return None; }
    if f.format == "session" && f.user[f.session_start..f.session_end].bytes().all(|b| b.is_ascii_digit())
        && !session.bytes().all(|b| b.is_ascii_digit()) { return None; }
    Some(format!("{}{}{}", &f.user[..f.session_start], session, &f.user[f.session_end..]))
}

/// A strong second gateway signature inside a password is not silently guessed.
/// Ordinary passwords containing colons remain valid.
pub fn appears_joined(password: &str) -> bool {
    let parts: Vec<_> = password.split(':').collect();
    parts.windows(4).any(|p| {
        let host = p[0].trim_start_matches('/');
        host.contains('.') && !host.chars().any(char::is_whitespace)
            && p[1].parse::<u16>().is_ok_and(|n| n > 0)
            && fields(p[2]).is_some() && !p[3].is_empty()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy_list::parse_line;

    #[test]
    fn gateway_formats_are_explained_without_credentials_or_inferred_expiry() {
        for (line, format, country, duration) in [
            ("HOST:3000:ACCOUNT-region-US-sid-ABCDEFGH-t-5:PASSWORD", "sid", "US", 5),
            ("HOST:10000:ACCOUNT-zone-custom-region-SG-asn-ASN123-session-12345678-sessTime-10-sessAuto-1:PASSWORD", "session", "SG", 10),
        ] {
            let info = describe(&parse_line(line).unwrap()).unwrap();
            assert_eq!(info.format, format); assert_eq!(info.requested_country, country);
            assert_eq!(info.requested_duration, Some(duration));
            let safe = serde_json::to_string(&info).unwrap();
            for secret in ["ACCOUNT", "PASSWORD", "ABCDEFGH", "12345678"] { assert!(!safe.contains(secret)); }
            assert!(!safe.contains("expires") && !safe.contains("minutes"));
        }
    }

    #[test]
    fn replacement_changes_only_the_session_fragment() {
        let p = parse_line("HOST:10000:ACCOUNT-zone-custom-region-SG-asn-ASN123-session-12345678-sessTime-10-sessAuto-1:PASSWORD").unwrap();
        assert_eq!(replace(&p, "87654321").unwrap(), "ACCOUNT-zone-custom-region-SG-asn-ASN123-session-87654321-sessTime-10-sessAuto-1");
        assert!(replace(&p, "LETTERS").is_none());
        let p = parse_line("HOST:3000:ACCOUNT-region-US-sid-ABCDEFGH-t-5:PASSWORD").unwrap();
        assert_eq!(replace(&p, "NEWSERIAL").unwrap(), "ACCOUNT-region-US-sid-NEWSERIAL-t-5");
        assert!(replace(&p, "BAD-ID").is_none());
    }

    #[test]
    fn unsupported_or_ambiguous_credentials_do_not_get_a_session_claim() {
        for user in ["ACCOUNT", "ACCOUNT-sid-ABC", "ACCOUNT-region-USA-sid-ABC", "ACCOUNT-region-US-sid-A-sid-B", "ACCOUNT-region-US-sid-A-session-B"] {
            let p = parse_line(&format!("HOST:80:{user}:PASSWORD")).unwrap();
            assert!(describe(&p).is_none());
        }
        let p = parse_line("HOST:80:ACCOUNT-region-US-sid-ABC-t-unknown:PASSWORD").unwrap();
        assert_eq!(describe(&p).unwrap().requested_duration, None);
    }
}
