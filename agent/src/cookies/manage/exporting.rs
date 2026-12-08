// SPDX-License-Identifier: AGPL-3.0-or-later
//! Scope-preserving exports through the existing Cookie operation owner.
use super::*;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Scope {
    All,
    Selected { targets: Vec<Target> },
    Site { url: String },
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Json,
    Netscape,
    Header,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Token {
    expires_at: i64,
    version: String,
    signature: String,
}

pub(super) fn site(value: &str) -> Result<(String, String)> {
    check(value.len() <= 2048, "ce.invalidSite")?;
    let url = reqwest::Url::parse(value).map_err(|_| coded("ce.invalidSite"))?;
    check(
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path() == "/",
        "ce.invalidSite",
    )?;
    let host = url
        .host_str()
        .ok_or_else(|| coded("ce.invalidSite"))?
        .to_owned();
    let domain = psl::domain_str(&host);
    check(
        domain.is_some()
            || host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok(),
        "ce.invalidSite",
    )?;
    let root = domain.unwrap_or(&host);
    Ok((host.clone(), format!("{}://{}", url.scheme(), root)))
}
fn chosen<'a>(snapshot: &'a Snapshot, scope: &Scope) -> Result<Vec<&'a Observed>> {
    match scope {
        Scope::All => Ok(snapshot.rows.iter().collect()),
        Scope::Selected { targets } => {
            check(!targets.is_empty() && targets.len() <= 25000, "ce.invalid")?;
            let index = snapshot
                .rows
                .iter()
                .map(|row| (&row.id, row))
                .collect::<std::collections::HashMap<_, _>>();
            let mut seen = HashSet::new();
            let mut rows = Vec::new();
            for target in targets {
                check(seen.insert(&target.id), "ce.invalid")?;
                let row = index.get(&target.id).ok_or_else(|| coded("ck.changed"))?;
                check(row.revision == target.revision, "ck.changed")?;
                rows.push(*row);
            }
            Ok(rows)
        }
        Scope::Site { url } => {
            let (host, partition) = site(url)?;
            Ok(snapshot
                .rows
                .iter()
                .filter(|row| {
                    if let Some(key) = row.raw.get("partitionKey") {
                        return key["topLevelSite"] == partition;
                    }
                    let domain = row.raw["domain"].as_str().unwrap_or("");
                    let bare = domain.trim_start_matches('.');
                    host == bare || (domain.starts_with('.') && host.ends_with(&format!(".{bare}")))
                })
                .collect())
        }
    }
}
/// AdsPower-compatible resource selection. Keep every native field, including
/// partition provenance, and reject unknown scope rather than flattening it.
pub(super) async fn read_urls(
    jar: &mut impl Jar,
    tags: &Tags<'_>,
    input: &[String],
) -> Result<Value> {
    let urls = cookie_urls(input)?;
    let snapshot = read(jar, tags).await?;
    check(snapshot.complete, "ck.partitionUnknown")?;
    let rows = snapshot
        .rows
        .iter()
        .filter(|row| {
            urls.iter().any(|url| {
                let host = url.host_str().unwrap();
                let domain = row.raw["domain"].as_str().unwrap();
                let bare = domain.strip_prefix('.').unwrap_or(domain);
                let domain_matches = host.eq_ignore_ascii_case(bare)
                    || (domain.starts_with('.')
                        && host
                            .to_ascii_lowercase()
                            .ends_with(&format!(".{}", bare.to_ascii_lowercase())));
                let path = row.raw["path"].as_str().unwrap();
                let request_path = url.path();
                let path_matches = request_path == path
                    || (request_path.starts_with(path)
                        && (path.ends_with('/')
                            || request_path.as_bytes().get(path.len()) == Some(&b'/')));
                domain_matches
                    && path_matches
                    && (row.raw["secure"] != true || url.scheme() == "https")
            })
        })
        .collect::<Vec<_>>();
    check(
        rows.iter().all(|row| row.key.is_some()),
        "ck.partitionUnknown",
    )?;
    Ok(json!({"cookies":rows.iter().map(|row|&row.raw).collect::<Vec<_>>()}))
}

fn clean(value: &str) -> bool {
    !value
        .chars()
        .any(|c| matches!(c, '\t' | '\r' | '\n' | '\0'))
}
fn text_reason(rows: &[&Observed], scope: &Scope, format: Format) -> Option<&'static str> {
    if format == Format::Json {
        return None;
    }
    let bad = if format == Format::Header {
        "ce.lossyHeader"
    } else {
        "ce.lossyNetscape"
    };
    let target = match scope {
        Scope::Site { url } => site(url).ok().map(|v| v.0),
        _ => None,
    };
    let mut names = HashSet::new();
    for row in rows {
        let c = &row.raw;
        if c.get("partitionKey").is_some()
            || c.get("partition").is_some()
            || c.get("sameSite").is_some()
            || c.get("priority").is_some_and(|v| v != "Medium")
            || c["sameParty"] == true
            || c.get("sourceScheme").is_some_and(|v| v != "Unset")
            || c.get("sourcePort").is_some_and(|v| v.as_i64() != Some(-1))
            || ["name", "value", "domain", "path"]
                .iter()
                .any(|k| !c[k].as_str().is_some_and(clean))
            || (!session(c)
                && !c["expires"].as_f64().is_some_and(|v| {
                    v.is_finite() && v > 0.0 && v < i64::MAX as f64 && v.fract() == 0.0
                }))
        {
            return Some(bad);
        }
        if format == Format::Header
            && (target.as_deref() != c["domain"].as_str()
                || c["path"] != "/"
                || !session(c)
                || c["secure"] == true
                || c["httpOnly"] == true
                || c["value"].as_str().is_some_and(|v| v.contains(';'))
                || !names.insert(c["name"].as_str()))
        {
            return Some(bad);
        }
    }
    if format == Format::Header && target.is_none() {
        return Some(bad);
    }
    None
}
fn formats(snapshot: &Snapshot, rows: &[&Observed], scope: &Scope) -> Value {
    let unknown = !snapshot.complete || rows.iter().any(|row| row.key.is_none());
    let mut result = json!({});
    for (name, format) in [
        ("json", Format::Json),
        ("netscape", Format::Netscape),
        ("header", Format::Header),
    ] {
        let reason = if unknown {
            Some("ck.partitionUnknown")
        } else {
            text_reason(rows, scope, format)
        };
        result[name] = json!({"allowed":reason.is_none(),"reason":reason});
    }
    result
}
fn signature(tags: &Tags<'_>, scope: &Scope, format: Format, token: &Token) -> Result<String> {
    tags.tag(
        "export-preview",
        &json!([
            1,
            tags.context,
            scope,
            format,
            token.expires_at,
            token.version
        ]),
    )
}
fn body(rows: &[&Observed], format: Format) -> Result<String> {
    if format == Format::Json {
        return Ok(serde_json::to_string_pretty(
            &rows.iter().map(|row| &row.raw).collect::<Vec<_>>(),
        )? + "\n");
    }
    if format == Format::Header {
        return Ok(format!(
            "Cookie: {}\n",
            rows.iter()
                .map(|row| format!(
                    "{}={}",
                    row.raw["name"].as_str().unwrap(),
                    row.raw["value"].as_str().unwrap()
                ))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    let mut out = String::from("# Netscape HTTP Cookie File\n");
    for row in rows {
        let c = &row.raw;
        let domain = c["domain"].as_str().unwrap();
        out.push_str(&format!(
            "{}{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            if c["httpOnly"] == true {
                "#HttpOnly_"
            } else {
                ""
            },
            domain,
            if domain.starts_with('.') {
                "TRUE"
            } else {
                "FALSE"
            },
            c["path"].as_str().unwrap(),
            if c["secure"] == true { "TRUE" } else { "FALSE" },
            if session(c) {
                0
            } else {
                c["expires"].as_f64().unwrap() as i64
            },
            c["name"].as_str().unwrap(),
            c["value"].as_str().unwrap()
        ));
    }
    Ok(out)
}
pub(super) async fn run<J, A, F>(
    jar: &mut J,
    tags: &Tags<'_>,
    request: Request,
    mut authorize: A,
) -> Result<Value>
where
    J: Jar,
    A: FnMut() -> F,
    F: Future<Output = Result<()>> + Send,
{
    let (scope, format, token, ack) = match request {
        Request::ExportPreview { scope, format } => (scope, format, None, false),
        Request::ExportRead {
            scope,
            format,
            token,
            ack,
        } => (scope, format, Some(token), ack),
        _ => return Err(coded("ce.invalid")),
    };
    let snapshot = read(jar, tags).await?;
    let rows = chosen(&snapshot, &scope)?;
    let supported = formats(&snapshot, &rows, &scope);
    let version = snapshot_version(&snapshot, tags)?;
    if let Some(token) = token {
        check(ack, "ce.confirmRequired")?;
        check(
            token.expires_at >= now() as i64 && token.expires_at <= now() as i64 + 600,
            "ce.expired",
        )?;
        check(
            token.version == version
                && matching_tag(&signature(tags, &scope, format, &token)?, &token.signature),
            "ce.changed",
        )?;
        let name = match format {
            Format::Json => "json",
            Format::Netscape => "netscape",
            Format::Header => "header",
        };
        check(supported[name]["allowed"] == true, "ce.lossy")?;
        check(!rows.is_empty(), "ce.empty")?;
        authorize().await?;
        return Ok(
            json!({"text":body(&rows,format)?,"count":rows.len(),"format":format,"complete":snapshot.complete}),
        );
    }
    let mut token = Token {
        expires_at: now() as i64 + 600,
        version,
        signature: String::new(),
    };
    token.signature = signature(tags, &scope, format, &token)?;
    let mut domains = BTreeMap::<&str, usize>::new();
    for row in &rows {
        *domains
            .entry(row.raw["domain"].as_str().unwrap())
            .or_default() += 1;
    }
    let (shared, third_party) = if let Scope::Site { url } = &scope {
        let (host, _) = site(url)?;
        (
            rows.iter()
                .filter(|r| {
                    r.raw["domain"]
                        .as_str()
                        .is_some_and(|d| d.starts_with('.') && d.trim_start_matches('.') != host)
                })
                .count(),
            rows.iter()
                .filter(|r| {
                    r.raw.get("partitionKey").is_some()
                        && r.raw["domain"].as_str().is_some_and(|d| {
                            let d = d.trim_start_matches('.');
                            host != d && !host.ends_with(&format!(".{d}"))
                        })
                })
                .count(),
        )
    } else {
        (0, 0)
    };
    Ok(
        json!({"token":token,"count":rows.len(),"complete":snapshot.complete,"formats":supported,"shared":shared,"third_party":third_party,"domains":domains.into_iter().take(20).map(|(domain,count)|json!({"domain":domain,"count":count})).collect::<Vec<_>>()}),
    )
}
