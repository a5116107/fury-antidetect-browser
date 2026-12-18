// SPDX-License-Identifier: AGPL-3.0-or-later
//! Fixed local health anchor; no raw probe or version-dependent surface data.
use super::{check, Check, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const FIELDS: [&str; 10] = [
    "navigator.platform",
    "navigator.languages",
    "navigator.hardwareConcurrency",
    "navigator.deviceMemory",
    "navigator.maxTouchPoints",
    "screen.width",
    "screen.height",
    "screen.colorDepth",
    "screen.devicePixelRatio",
    "locale.timezone",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Baseline {
    schema: u8,
    scope: String,
    generation: String,
    config: String,
    engine: String,
    browser_version: String,
    recorded_at: u64,
    report_id: String,
    fields: BTreeMap<String, String>,
}

fn digest(value: &[u8]) -> String {
    format!("{:x}", Sha256::digest(value))
}

pub(super) fn generation(key: &str, seed: u64) -> String {
    digest(format!("fury-health-generation-v1\0{key}\0{seed:016x}").as_bytes())
}

fn normalized(field: &str, value: &Value) -> Option<Value> {
    let text = |value: &Value| {
        value
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 128
                    && !s.starts_with('<')
                    && !s.starts_with("__error")
                    && !s.chars().any(char::is_control)
            })
            .map(str::to_owned)
    };
    if field == "navigator.languages" {
        let values: Vec<Value> = if let Some(value) = value.as_str() {
            value.split(',').map(|s| json!(s)).collect()
        } else {
            value.as_array()?.clone()
        };
        if values.is_empty() || values.len() > 32 {
            return None;
        }
        return Some(json!(values
            .iter()
            .map(text)
            .collect::<Option<Vec<_>>>()?));
    }
    if field == "locale.timezone" {
        let zone = text(value)?;
        zone.parse::<chrono_tz::Tz>().ok()?;
        return Some(json!(super::assessment::canonical_zone(&zone)));
    }
    if field == "navigator.platform" {
        return text(value).map(Value::String);
    }
    let number = value.as_f64()?;
    if !number.is_finite()
        || !(0.0..=10_000_000.0).contains(&number)
        || (field != "screen.devicePixelRatio" && number.fract() != 0.0)
        || (field == "screen.devicePixelRatio" && number <= 0.0)
    {
        return None;
    }
    // JSON 1 and 1.0 are the same observed numeric value.
    Some(Value::String(number.to_string()))
}

fn fields(snapshot: &Snapshot, dump: &Value) -> Option<(String, BTreeMap<String, String>)> {
    let mut expected = BTreeMap::new();
    let mut actual = BTreeMap::new();
    for field in FIELDS {
        let (group, name) = field.split_once('.').unwrap();
        let required = &snapshot.expected[group][name];
        if required.is_null() {
            continue;
        }
        let observed = normalized(field, &dump[group][name])?;
        let configured = normalized(field, required)?;
        let hash = |value: Value| digest(format!("{}\0{field}\0{value}", snapshot.key).as_bytes());
        expected.insert(field.to_owned(), hash(configured));
        actual.insert(field.to_owned(), hash(observed));
    }
    if expected.len() < 4 {
        return None;
    }
    Some((
        digest(serde_json::to_string(&expected).ok()?.as_bytes()),
        actual,
    ))
}

/// Return a separate observation, retaining the fixed anchor through anomalies.
pub(super) fn assess(
    snapshot: &Snapshot,
    dump: Option<&Value>,
    version: &str,
    time: u64,
    report_id: &str,
    identity_matches: bool,
    anchor: &mut Option<Baseline>,
) -> Check {
    let result = |verdict, code, facts| check("fingerprint", verdict, code, "local", facts);
    if anchor
        .as_ref()
        .is_some_and(|base| base.scope != snapshot.key)
    {
        *anchor = None;
        return result("unknown", "fingerprintUnavailable", vec![]);
    }
    if anchor.as_ref().is_some_and(|base| {
        base.schema != 1
            || base.fields.len() < 4
            || base.fields.len() > FIELDS.len()
            || base.fields.iter().any(|(field, hash)| {
                !FIELDS.contains(&field.as_str())
                    || hash.len() != 64
                    || !hash.bytes().all(|c| c.is_ascii_hexdigit())
            })
    }) {
        return result("unknown", "fingerprintUnavailable", vec![]);
    }
    let Some((config, actual)) = dump.and_then(|value| fields(snapshot, value)) else {
        return result("unknown", "fingerprintIncomplete", vec![]);
    };
    let identity_matches = identity_matches
        && !version.is_empty()
        && config == digest(serde_json::to_string(&actual).unwrap().as_bytes());
    let engine = snapshot.engine;
    let replace = match anchor.as_ref() {
        None => Some("fingerprintFirst"),
        Some(base) if base.generation != snapshot.generation => Some("fingerprintReset"),
        Some(base) if base.engine != engine => Some("fingerprintEngineChanged"),
        _ => None,
    };
    if let Some(code) = replace {
        if identity_matches {
            *anchor = Some(Baseline {
                schema: 1,
                scope: snapshot.key.clone(),
                generation: snapshot.generation.clone(),
                config,
                engine: engine.into(),
                browser_version: version.into(),
                recorded_at: time,
                report_id: report_id.into(),
                fields: actual,
            });
        }
        return result(
            "unknown",
            if identity_matches {
                code
            } else {
                "fingerprintIncomplete"
            },
            vec![],
        );
    }
    let base = anchor.as_ref().unwrap();
    let changed = FIELDS
        .into_iter()
        .filter(|field| base.fields.get(*field) != actual.get(*field))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if config != base.config {
        return result("unknown", "fingerprintConfigChanged", changed);
    }
    if !changed.is_empty() {
        return result("warn", "fingerprintChanged", changed);
    }
    if !identity_matches {
        return result("unknown", "fingerprintIncomplete", vec![]);
    }
    if version != base.browser_version {
        return result("unknown", "fingerprintVersionChanged", vec![]);
    }
    result("pass", "fingerprintMatches", vec![])
}
