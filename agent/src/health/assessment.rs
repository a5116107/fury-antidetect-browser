// SPDX-License-Identifier: AGPL-3.0-or-later
use super::{check, Check, Settings, Snapshot};
use serde_json::Value;
use std::net::IpAddr;

fn ip(value: &Value) -> Option<IpAddr> {
    ["ip", "query", "origin"]
        .iter()
        .find_map(|key| value[*key].as_str()?.trim().parse().ok())
}
fn ips(value: &Value) -> Vec<IpAddr> {
    value
        .as_array()
        .filter(|list| list.len() <= 16)
        .map(|list| {
            list.iter()
                .filter_map(|v| v.as_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}
fn observed(value: &Value) -> bool {
    value["status"] == "observed"
}
fn same_value(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

pub(super) fn canonical_zone(zone: &str) -> &str {
    match zone {
        "UTC" | "Etc/UTC" | "Etc/GMT" => "UTC",
        _ => zone,
    }
}

/// Classify only actual evidence. Absence, incomplete baselines and HTTP errors
/// never become a passing leak check. Provider bodies are not retained.
pub(super) fn classify(
    snapshot: &Snapshot,
    config: &Settings,
    nonce: &str,
    dump: &Value,
    version: &str,
) -> Vec<Check> {
    let mut out = Vec::new();
    let major = version
        .rsplit('/')
        .next()
        .and_then(|v| v.split('.').next())
        .and_then(|n| n.parse::<u32>().ok());
    let expected_major=snapshot.expected["engine_major"].as_u64().map(|n|n as u32).or_else(||snapshot.expected["clientHints"]["fullVersion"].as_str()
        .and_then(fury_shared::overrides::browser_version)).unwrap_or(crate::CHROME_MAJOR);
    out.push(check(
        "core",
        if major.is_none() {
            "unknown"
        } else if major == Some(expected_major) {
            "pass"
        } else {
            "warn"
        },
        if major.is_none() {
            "noEvidence"
        } else if major == Some(expected_major) {
            "coreMatches"
        } else {
            "coreMismatch"
        },
        "browser",
        vec![version.into()],
    ));

    let fields = [
        "userAgent",
        "platform",
        "languages",
        "hardwareConcurrency",
        "deviceMemory",
        "maxTouchPoints",
    ];
    let mut differences = Vec::new();
    let mut read = 0;
    let mut required = 0;
    for field in fields {
        let actual = &dump["navigator"][field];
        let expected = &snapshot.expected["navigator"][field];
        if expected.is_null() {
            continue;
        }
        required += 1;
        if !actual.is_null()
            && !actual
                .as_str()
                .is_some_and(|s| s.starts_with('<') || s.starts_with("__error"))
        {
            read += 1;
            let equal = if field == "languages" && actual.is_string() && expected.is_array() {
                actual.as_str()
                    == Some(
                        expected
                            .as_array()
                            .unwrap()
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(",")
                            .as_str(),
                    )
            } else {
                same_value(actual, expected)
            };
            if !equal {
                differences.push(field.to_string());
            }
        }
    }
    for field in ["width", "height", "colorDepth", "devicePixelRatio"] {
        let actual = &dump["screen"][field];
        let expected = &snapshot.expected["screen"][field];
        if expected.is_null() {
            continue;
        } // Intentional real-monitor mode has no pinned dimensions.
        required += 1;
        if !actual.is_null() {
            read += 1;
            if !same_value(actual, expected) {
                differences.push(format!("screen.{field}"));
            }
        }
    }
    out.push(check(
        "identity",
        if !differences.is_empty() {
            "warn"
        } else if read == required && required >= 6 {
            "pass"
        } else {
            "unknown"
        },
        if !differences.is_empty() {
            "identityMismatch"
        } else if read == required && required >= 6 {
            "identityMatches"
        } else {
            "noEvidence"
        },
        "browser",
        differences,
    ));

    let contexts = &dump["crossContext"];
    let names: Vec<String> = contexts["contextsProbed"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let count = contexts["disagreementCount"].as_u64();
    let incomplete = dump
        .pointer("/__capture/incomplete")
        .and_then(Value::as_array)
        .is_some_and(|a| {
            a.iter().filter_map(Value::as_str).any(|name| {
                matches!(
                    name,
                    "worker" | "sharedWorker" | "serviceWorker" | "audioWorklet"
                ) || name.starts_with("iframe:")
            })
        });
    out.push(check(
        "contexts",
        if count.is_some_and(|n| n > 0) {
            "warn"
        } else if names.len() >= 3 && count == Some(0) && !incomplete {
            "pass"
        } else {
            "unknown"
        },
        if count.is_some_and(|n| n > 0) {
            "contextMismatch"
        } else if names.len() >= 3 && count == Some(0) && !incomplete {
            "contextMatches"
        } else {
            "contextIncomplete"
        },
        "browser",
        names,
    ));

    let network = &dump["network"];
    let exit = &network["exit"];
    let exit_ip = observed(exit).then(|| ip(&exit["body"])).flatten();
    out.push(check(
        "exit",
        if exit_ip.is_some() { "pass" } else { "unknown" },
        if exit_ip.is_some() {
            "exitObserved"
        } else if exit["http_status"] == 429 {
            "checkerLimited"
        } else {
            "checkerUnavailable"
        },
        "browser",
        exit_ip.map(|v| vec![v.to_string()]).unwrap_or_default(),
    ));
    let timezone = dump["locale"]["timezone"]
        .as_str()
        .filter(|zone| zone.parse::<chrono_tz::Tz>().is_ok());
    let expected_zone = snapshot.expected["locale"]["timezone"].as_str();
    let exit_zone = exit["body"]["timezone"]
        .as_str()
        .filter(|s| s.parse::<chrono_tz::Tz>().is_ok());
    let same_zone = |a: &str, b: &str| canonical_zone(a) == canonical_zone(b);
    let mismatch = timezone
        .zip(expected_zone)
        .is_some_and(|(a, b)| !same_zone(a, b))
        || timezone
            .zip(exit_zone)
            .is_some_and(|(a, b)| !same_zone(a, b));
    out.push(check(
        "location",
        if mismatch {
            "warn"
        } else if timezone.is_some() && exit_zone.is_some() && exit_ip.is_some() {
            "pass"
        } else {
            "unknown"
        },
        if mismatch {
            "timezoneMismatch"
        } else if timezone.is_some() && exit_zone.is_some() && exit_ip.is_some() {
            "locationMatches"
        } else {
            "locationIncomplete"
        },
        "browser",
        [timezone, exit_zone]
            .into_iter()
            .flatten()
            .map(str::to_string)
            .collect(),
    ));

    let dns = &network["dns"];
    let resolvers = ips(&dns["body"]["resolvers"]);
    let dns_baseline: Vec<IpAddr> = config
        .dns_expected
        .iter()
        .filter_map(|s| s.parse().ok())
        .collect();
    let dns_list_valid = dns["body"]["resolvers"].as_array().is_some_and(|list| {
        list.len() <= 16
            && list
                .iter()
                .all(|v| v.as_str().is_some_and(|s| s.parse::<IpAddr>().is_ok()))
    });
    let dns_proven = observed(dns)
        && dns["body"]["request_id"] == nonce
        && !resolvers.is_empty()
        && dns_list_valid;
    let dns_bad = dns_proven
        && !dns_baseline.is_empty()
        && resolvers.iter().any(|ip| !dns_baseline.contains(ip));
    out.push(check(
        "dns",
        if dns_bad {
            "warn"
        } else if dns_proven && !dns_baseline.is_empty() {
            "pass"
        } else {
            "unknown"
        },
        if config.dns_url.is_empty() {
            "notConfigured"
        } else if !dns_proven {
            "dnsUnverified"
        } else if dns_baseline.is_empty() {
            "baselineMissing"
        } else if dns_bad {
            "dnsUnexpected"
        } else {
            "dnsMatches"
        },
        "dns_service",
        if dns_proven {
            resolvers.iter().map(ToString::to_string).collect()
        } else {
            vec![]
        },
    ));

    let rtc = &dump["webrtc"];
    let addresses = ips(&rtc["addresses"]);
    let local_addresses: Vec<_> = addresses
        .iter()
        .copied()
        .filter(|address| match address {
            IpAddr::V4(a) => {
                !a.is_unspecified() && !a.is_loopback() && (a.is_private() || a.is_link_local())
            }
            IpAddr::V6(a) => a.is_unique_local() || a.is_unicast_link_local(),
        })
        .collect();
    let local_exposed =
        !config.stun_urls.is_empty() && rtc["completed"] == true && !local_addresses.is_empty();
    let public: Vec<_> = addresses
        .iter()
        .copied()
        .filter(|address| match address {
            IpAddr::V4(a) => {
                !a.is_private() && !a.is_loopback() && !a.is_unspecified() && !a.is_link_local()
            }
            IpAddr::V6(a) => {
                !a.is_loopback()
                    && !a.is_unspecified()
                    && !a.is_unique_local()
                    && !a.is_unicast_link_local()
            }
        })
        .collect();
    let rtc_proven = !config.stun_urls.is_empty()
        && rtc["completed"] == true
        && !public.is_empty()
        && exit_ip.is_some();
    let rtc_bad = rtc_proven
        && public.iter().any(|address| {
            Some(*address) != exit_ip
                && !config
                    .ipv6_expected
                    .iter()
                    .any(|v| v.parse::<IpAddr>().ok() == Some(*address))
        });
    out.push(check(
        "webrtc",
        if rtc_bad || local_exposed {
            "warn"
        } else if rtc_proven {
            "pass"
        } else {
            "unknown"
        },
        if config.stun_urls.is_empty() {
            "notConfigured"
        } else if local_exposed {
            "webrtcLocalAddress"
        } else if !rtc_proven {
            "webrtcIncomplete"
        } else if rtc_bad {
            "webrtcUnexpected"
        } else {
            "webrtcMatches"
        },
        "browser",
        public
            .iter()
            .chain(local_addresses.iter())
            .map(ToString::to_string)
            .collect(),
    ));

    let ipv6 = &network["ipv6"];
    let v6 = observed(ipv6)
        .then(|| ip(&ipv6["body"]))
        .flatten()
        .filter(IpAddr::is_ipv6);
    let known_v6: Vec<IpAddr> = config
        .ipv6_expected
        .iter()
        .filter_map(|v| v.parse().ok())
        .chain(exit_ip.filter(IpAddr::is_ipv6))
        .collect();
    let v6_bad = v6.is_some_and(|v| !known_v6.is_empty() && !known_v6.contains(&v));
    out.push(check(
        "ipv6",
        if v6_bad {
            "warn"
        } else if v6.is_some() && !known_v6.is_empty() {
            "pass"
        } else {
            "unknown"
        },
        if config.ipv6_url.is_empty() {
            "notConfigured"
        } else if v6.is_none() {
            "ipv6Incomplete"
        } else if known_v6.is_empty() {
            "baselineMissing"
        } else if v6_bad {
            "ipv6Unexpected"
        } else {
            "ipv6Matches"
        },
        "browser",
        v6.map(|v| vec![v.to_string()]).unwrap_or_default(),
    ));
    out
}
