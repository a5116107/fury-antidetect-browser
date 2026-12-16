// SPDX-License-Identifier: AGPL-3.0-or-later
//! Stateless import previews and bounded, read-back-verified writes.
use super::*;
use fury_shared::cookie_input::{Input, Row};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Token {
    expires_at: i64,
    signature: String,
    jar_version: String,
    chromium: bool,
    updates: Vec<usize>,
    capacity_ok: bool,
    #[serde(default)]
    native_gecko: bool,
}
struct Item {
    line: usize,
    format: &'static str,
    cookie: Option<Value>,
    key: Option<Key>,
    code: Option<&'static str>,
    duplicate: Option<usize>,
}

fn input_draft(mut raw: Value, chromium: bool) -> Result<Value> {
    let object = raw.as_object_mut().ok_or_else(|| coded("ck.invalid"))?;
    // Cookie-Editor metadata is not a container mapping. Never flatten a
    // non-default store ID into this jar.
    if let Some(store) = object.remove("storeId") {
        check(
            store == "0" || store == "firefox-default",
            "ck.partitionUnknown",
        )?;
    }
    object.remove("id");
    if let Some(url) = object.remove("url") {
        let url = reqwest::Url::parse(url.as_str().ok_or_else(|| coded("ck.invalidDomain"))?)
            .map_err(|_| coded("ck.invalidDomain"))?;
        check(
            matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none(),
            "ck.invalidDomain",
        )?;
        let host = url.host_str().ok_or_else(|| coded("ck.invalidDomain"))?;
        if let Some(domain) = object.get("domain").and_then(Value::as_str) {
            let domain = domain.trim_start_matches('.');
            check(
                host == domain
                    || (object.get("hostOnly") == Some(&json!(false))
                        && host.ends_with(&format!(".{domain}"))),
                "ck.invalidDomain",
            )?;
        } else {
            object.insert("domain".into(), json!(host));
        }
    }
    if object.get("hostOnly") == Some(&json!(false)) {
        if let Some(domain) = object.get("domain").and_then(Value::as_str) {
            if !domain.starts_with('.') {
                object.insert("domain".into(), json!(format!(".{domain}")));
            }
        }
    }
    if chromium { draft(&raw) } else { gecko_draft(&raw) }
}
fn items(input: &Input, chromium: bool) -> Result<Vec<Item>> {
    normalize(fury_shared::cookie_input::parse(input).map_err(coded)?, chromium)
}

fn normalize(parsed: Vec<Row>, chromium: bool) -> Result<Vec<Item>> {
    let mut out = Vec::<Item>::with_capacity(parsed.len());
    for row in parsed {
        let mut item = Item {
            code: row.code,
            line: row.line,
            format: row.format,
            cookie: None,
            key: None,
            duplicate: None,
        };
        if item.code.is_none() {
            match input_draft(row.cookie.ok_or_else(|| coded("ci.invalid"))?, chromium) {
                Ok(cookie) => {
                    item.key = Some(
                        Key::from(&cookie, chromium).ok_or_else(|| coded("ck.partitionUnknown"))?,
                    );
                    item.cookie = Some(cookie);
                }
                Err(error) => {
                    item.code = Some(
                        match error.downcast_ref::<crate::ipc::Coded>().map(|e| e.code) {
                            Some("ck.invalidExpiry") => "ck.invalidExpiry",
                            Some("ck.invalidDomain") => "ck.invalidDomain",
                            Some("ck.partitionUnknown") => "ck.partitionUnknown",
                            _ => "ci.invalid",
                        },
                    );
                }
            }
        }
        out.push(item);
    }
    let mut last = HashMap::new();
    let mut superseded = Vec::new();
    for (i, item) in out.iter().enumerate() {
        if let Some(key) = &item.key {
            if let Some(earlier) = last.insert(key, i) {
                superseded.push((earlier, i + 1));
            }
        }
    }
    for (earlier, later) in superseded {
        out[earlier].duplicate = Some(later);
    }
    Ok(out)
}
fn signature(input: &Input, tags: &Tags<'_>, token: &Token) -> Result<String> {
    let mut binding = json!([
            2,
            token.expires_at,
            token.jar_version,
            token.chromium,
            token.updates,
            token.capacity_ok,
            input
        ]);
    // Existing Chromium previews retain their signed contract. Native Gecko
    // explicitly binds the new provenance-aware capability.
    if token.native_gecko { binding.as_array_mut().unwrap().push(json!(true)); }
    tags.tag("import-preview", &binding)
}
fn verify(token: &Token, input: &Input, tags: &Tags<'_>) -> Result<()> {
    check(
        token.updates.len() <= fury_shared::cookie_input::MAX_ROWS
            && token.jar_version.len() == 64
            && token.signature.len() == 64,
        "ci.invalid",
    )?;
    check(
        token.expires_at >= now() as i64 && token.expires_at <= now() as i64 + 600,
        "ci.expired",
    )?;
    let expected = signature(input, tags, token)?;
    check(matching_tag(&expected, &token.signature), "ci.changed")
}

fn safe_metadata(item: &Item) -> Value {
    // Only normalized, validated records have a metadata projection. An invalid
    // field can itself contain an object with Cookie values; never echo it.
    let Some(raw) = item.cookie.as_ref() else {
        return json!({});
    };
    let mut meta = json!({});
    for field in [
        "name",
        "domain",
        "path",
        "secure",
        "httpOnly",
        "sameSite",
        "expires",
        "session",
        "partitionKey",
        "partition",
        "hostOnly",
    ] {
        if let Some(value) = raw.get(field) {
            meta[field] = value.clone();
        }
    }
    meta
}

fn observed_keys(snapshot: &Snapshot) -> HashSet<&Key> {
    snapshot.rows.iter().filter_map(|row| row.key.as_ref()).collect()
}

fn capacity(snapshot: &Snapshot, chosen: &[&Item], existing: &HashSet<&Key>) -> bool {
    fn bucket(key: &Key) -> String {
        let host = key.domain.trim_start_matches('.');
        psl::domain_str(host).unwrap_or(host).to_string()
    }
    let new_keys = chosen
        .iter()
        .map(|item| item.key.as_ref().unwrap())
        .filter(|key| !existing.contains(*key));
    let room = 3000usize.saturating_sub(snapshot.rows.len());
    if new_keys.clone().take(room + 1).count() > room {
        return false;
    }
    let mut counts = HashMap::<String, usize>::new();
    for row in &snapshot.rows {
        if let Some(key) = &row.key {
            *counts.entry(bucket(key)).or_default() += 1;
        }
    }
    let before = counts.clone();
    for key in new_keys {
        *counts.entry(bucket(key)).or_default() += 1;
    }
    counts
        .iter()
        .all(|(key, value)| *value <= before.get(key).copied().unwrap_or(0).max(150))
}
fn issue_token(
    input: &Input,
    all: &[Item],
    snapshot: &Snapshot,
    tags: &Tags<'_>,
) -> Result<Token> {
    let index = observed_keys(snapshot);
    let updates = all
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            item.key
                .as_ref()
                .is_some_and(|key| index.contains(key))
        })
        .map(|(i, _)| i + 1)
        .collect();
    let chosen = all
        .iter()
        .filter(|item| item.code.is_none() && item.duplicate.is_none())
        .collect::<Vec<_>>();
    let mut token = Token {
        expires_at: now() as i64 + 600,
        signature: String::new(),
        jar_version: snapshot_version(snapshot, tags)?,
        chromium: snapshot.chromium,
        updates,
        capacity_ok: capacity(snapshot, &chosen, &index),
        native_gecko: !snapshot.chromium && snapshot.complete,
    };
    token.signature = signature(input, tags, &token)?;
    Ok(token)
}

fn signed_page_token(
    input: &Input,
    tags: &Tags<'_>,
    token: Token,
    chromium: bool,
    native_available: bool,
) -> Result<Token> {
    verify(&token, input, tags)?;
    check(
        token.chromium == chromium && (!token.native_gecko || native_available),
        "ci.changed",
    )?;
    Ok(token)
}

fn validate_page(offset: usize, limit: usize, total: usize) -> Result<()> {
    check((1..=100).contains(&limit) && offset <= total, "ci.invalid")
}

fn preview(all: &[Item], token: Token, offset: usize, limit: usize) -> Value {
    let chromium = token.chromium;
    let complete = chromium || token.native_gecko;
    let capacity_ok = token.capacity_ok;
    let updates: HashSet<_> = token.updates.iter().copied().collect();
    let mut counts = BTreeMap::<&str, usize>::new();
    let mut selected = Vec::new();
    let mut rows = Vec::new();
    for (i, item) in all.iter().enumerate() {
        let state = if item.code == Some("ci.targetRequired") {
            "needs_target"
        } else if item.code == Some("ck.partitionUnknown") || (!complete && item.code.is_none()) {
            "unsupported"
        } else if item.code.is_some() {
            "invalid"
        } else if item.duplicate.is_some() {
            "duplicate"
        } else {
            "ready"
        };
        *counts.entry(state).or_default() += 1;
        if state == "ready" {
            selected.push(i + 1);
        }
        if (offset..offset + limit).contains(&i) {
            rows.push(json!({"index":i+1,"line":item.line,"format":item.format,"state":state,"code":item.code,
                "superseded_by":item.duplicate,"cookie":safe_metadata(item),"effect":if updates.contains(&(i+1)){"update"}else{"add"}}));
        }
    }
    json!({"token":token,"total":all.len(),"counts":counts,"rows":rows,"ready":selected,
        "capacity_ok":capacity_ok,"engine":if chromium{"chromium"}else{"gecko"},"offset":offset,"next_offset":if offset+rows.len()<all.len(){Some(offset+rows.len())}else{None}})
}

fn choose<'a>(all: &'a [Item], selected: &[usize]) -> Result<Vec<&'a Item>> {
    check(!selected.is_empty() && selected.len() <= fury_shared::cookie_input::MAX_ROWS, "ci.invalid")?;
    let mut seen = HashSet::new();
    selected.iter().map(|index| {
        check(seen.insert(*index), "ci.invalid")?;
        let item = all.get(index.checked_sub(1).ok_or_else(|| coded("ci.invalid"))?)
            .ok_or_else(|| coded("ci.invalid"))?;
        check(item.code.is_none() && item.duplicate.is_none(), "ci.changed")?;
        Ok(item)
    }).collect()
}

/// Offline planning uses the same parser, validation and signed preview. The
/// empty snapshot is explicitly NOT an observation of the profile's Cookie jar.
/// The caller admits only qualified engines; native availability and the actual
/// source identities are rechecked by normal managed import at startup.
pub(crate) fn deferred_preview(input: &Input, scope: &str, vault: &crate::vault::Vault,
    chromium: bool, token: Option<Token>, offset: usize, limit: usize) -> Result<Value> {
    let tags = Tags { vault, profile: scope, context: scope };
    let all = items(input, chromium)?;
    validate_page(offset, limit, all.len())?;
    let token = match token {
        Some(token) => signed_page_token(input, &tags, token, chromium, true)?,
        None => issue_token(input, &all, &Snapshot { rows: vec![], complete: true, chromium }, &tags)?,
    };
    let mut result = preview(&all, token, offset, limit);
    result["delivery"] = json!("next_start");
    result["capacity_checked"] = json!(false);
    for row in result["rows"].as_array_mut().unwrap() { row["effect"] = json!("upsert"); }
    Ok(result)
}

/// Retain only the confirmed, normalized selection, never the original pasted
/// input or invalid fields. Metadata is projected by the existing redactor.
pub(crate) fn deferred_prepare(input: &Input, token: &Token, selected: &[usize],
    scope: &str, vault: &crate::vault::Vault, chromium: bool) -> Result<(Vec<Value>, Vec<Value>)> {
    let tags = Tags { vault, profile: scope, context: scope };
    verify(token, input, &tags)?;
    check(token.chromium == chromium && token.native_gecko == !chromium, "ci.changed")?;
    let empty = Snapshot { rows: vec![], complete: true, chromium };
    check(token.jar_version == snapshot_version(&empty, &tags)?, "ci.changed")?;
    let all = items(input, chromium)?;
    let chosen = choose(&all, selected)?;
    check(capacity(&empty, &chosen, &HashSet::new()), "ci.capacity")?;
    let rows = chosen.iter().zip(selected).map(|(item, index)| json!({
        "index":index,"line":item.line,"format":item.format,"cookie":safe_metadata(item)
    })).collect();
    let cookies: Vec<_> = chosen.iter().map(|item| item.cookie.as_ref().unwrap().clone()).collect();
    check(serde_json::to_vec(&cookies)?.len() <= fury_shared::cookie_input::MAX_BYTES, "ci.tooLarge")?;
    Ok((cookies, rows))
}

pub(super) async fn run<J, A, F>(
    jar: &mut J,
    tags: &Tags<'_>,
    request: Request,
    mut checkpoint: A,
) -> Result<Value>
where
    J: Jar,
    A: FnMut(bool) -> F,
    F: Future<Output = Result<()>> + Send,
{
    let (input, token, selected, offset, limit) = match request {
        Request::ImportPreview {
            input,
            token,
            offset,
            limit,
        } => (input, token, None, offset, limit),
        Request::ImportApply {
            input,
            token,
            selected,
        } => (input, Some(token), Some(selected), 0, 100),
        _ => return Err(coded("ci.invalid")),
    };
    let chromium = jar.chromium();
    let first_page = selected.is_none() && token.is_none();
    let (input, parsed) = tokio::task::spawn_blocking(move || {
        let rows = fury_shared::cookie_input::parse(&input).map_err(coded)?;
        Ok::<_, anyhow::Error>((input, rows))
    })
    .await
    .map_err(|_| coded("ci.invalid"))??;
    if selected.is_none() {
        validate_page(offset, limit, parsed.len())?;
    }
    let normalized = tokio::task::spawn_blocking(move || normalize(parsed, chromium));
    // Reject structural/size errors before touching the browser. The first
    // live observation can then run alongside independent row normalization.
    let (all, initial) = tokio::join!(normalized, async {
        if first_page {
            read(jar, tags).await.map(Some)
        } else {
            Ok(None)
        }
    });
    let all = all.map_err(|_| coded("ci.invalid"))??;
    let Some(selected) = selected else {
        // Pagination projects the signed observation, not today's Cookie jar.
        // The caller still authorizes the active workspace before and after it.
        let token = match token {
            Some(token) => signed_page_token(&input, tags, token, chromium, jar.complete())?,
            None => issue_token(&input, &all, &initial?.ok_or_else(|| coded("ci.invalid"))?, tags)?,
        };
        return Ok(preview(&all, token, offset, limit));
    };
    let token = token.ok_or_else(|| coded("ci.invalid"))?;
    verify(&token, &input, tags)?;
    let snapshot = read(jar, tags).await?;
    let mut expected = snapshot_version(&snapshot, tags)?;
    check(
        token.chromium == snapshot.chromium
            && token.native_gecko == (!snapshot.chromium && snapshot.complete)
            && token.jar_version == expected,
        "ci.changed",
    )?;
    check(jar.complete() && snapshot.complete, "ck.partitionUnknown")?;
    let chosen = choose(&all, &selected)?;
    check(capacity(&snapshot, &chosen, &observed_keys(&snapshot)), "ci.capacity")?;
    let mut results = Vec::<Value>::new();
    let mut stopped: Option<&str> = None;
    for (batch_index, batch) in chosen.chunks(25).enumerate() {
        let base = batch_index * 25;
        if stopped.is_none() {
            if let Err(error) = checkpoint(false).await {
                stopped = Some(
                    if error
                        .downcast_ref::<crate::ipc::Coded>()
                        .is_some_and(|e| e.code == "ck.cancelled")
                    {
                        "cancelled"
                    } else {
                        "access_changed"
                    },
                );
            }
        }
        if stopped.is_some() {
            for i in 0..batch.len() {
                results.push(json!({"index":selected[base+i],"state":"not_run"}));
            }
            continue;
        }
        let before = match read(jar, tags).await {
            Ok(value) => value,
            Err(_) => {
                stopped = Some("needs_review");
                for i in 0..batch.len() {
                    results.push(json!({"index":selected[base+i],"state":"not_run"}));
                }
                continue;
            }
        };
        if snapshot_version(&before, tags)? != expected {
            stopped = Some("changed");
            for i in 0..batch.len() {
                results.push(json!({"index":selected[base+i],"state":"not_run"}));
            }
            continue;
        }
        if let Err(error) = checkpoint(true).await {
            stopped = Some(
                if error
                    .downcast_ref::<crate::ipc::Coded>()
                    .is_some_and(|e| e.code == "ck.cancelled")
                {
                    "cancelled"
                } else {
                    "access_changed"
                },
            );
            for i in 0..batch.len() {
                results.push(json!({"index":selected[base+i],"state":"not_run"}));
            }
            continue;
        }
        let cookies: Vec<_> = batch
            .iter()
            .map(|item| item.cookie.as_ref().unwrap().clone())
            .collect();
        let wrote = jar.write_batch(&cookies).await;
        let after = read(jar, tags).await;
        match after {
            Ok(after) => {
                let index: HashMap<_, _> = after
                    .rows
                    .iter()
                    .filter_map(|row| {
                        row.key
                            .as_ref()
                            .map(|key| (key, row))
                    })
                    .collect();
                for (i, item) in batch.iter().enumerate() {
                    let key = item.key.as_ref().unwrap();
                    let found = index.get(key);
                    let applied =
                        found.is_some_and(|row| matches_draft(row, item.cookie.as_ref().unwrap()));
                    let unchanged = match (before.find(key), found) {
                        (None, None) => true,
                        (Some(old), Some(new)) => old.revision == new.revision,
                        _ => false,
                    };
                    let state = if applied {
                        "applied"
                    } else if wrote.is_err() && unchanged {
                        "not_applied"
                    } else {
                        "needs_review"
                    };
                    if !applied {
                        stopped = Some("needs_review");
                    }
                    results.push(json!({"index":selected[base+i],"state":state}));
                }
                let touched: HashSet<_> = batch
                    .iter()
                    .map(|item| item.key.as_ref().unwrap())
                    .collect();
                let revisions: HashMap<_, _> = after
                    .rows
                    .iter()
                    .map(|row| (&row.id, &row.revision))
                    .collect();
                if before
                    .rows
                    .iter()
                    .filter(|row| {
                        row.key.as_ref().is_none_or(|key| {
                            !touched.contains(key)
                        })
                    })
                    .any(|old| revisions.get(&old.id).copied() != Some(&old.revision))
                {
                    stopped = Some("peers_changed");
                }
                expected = snapshot_version(&after, tags)?;
            }
            Err(_) => {
                stopped = Some("needs_review");
                for i in 0..batch.len() {
                    results.push(json!({"index":selected[base+i],"state":"needs_review"}));
                }
            }
        }
        tokio::task::yield_now().await;
    }
    // Counts describe the final observed set, not a row that was verified in
    // an earlier batch and subsequently evicted or rewritten.
    if results.iter().any(|row| row["state"] == "applied") {
        let current = read(jar, tags).await;
        let index = current.as_ref().ok().map(|snapshot| {
            snapshot
                .rows
                .iter()
                .filter_map(|row| {
                    row.key
                        .as_ref()
                        .map(|key| (key, row))
                })
                .collect::<HashMap<_, _>>()
        });
        for row in &mut results {
            if row["state"] != "applied" {
                continue;
            }
            let item = &all[row["index"].as_u64().unwrap() as usize - 1];
            let key = item.key.as_ref().unwrap();
            if !index
                .as_ref()
                .and_then(|rows| rows.get(key))
                .is_some_and(|found| matches_draft(found, item.cookie.as_ref().unwrap()))
            {
                row["state"] = json!("needs_review");
                stopped = Some("peers_changed");
            }
        }
    }
    let applied = results.iter().filter(|r| r["state"] == "applied").count();
    let not_run = results.iter().filter(|r| r["state"] == "not_run").count();
    Ok(
        json!({"state":if stopped.is_none(){"applied"}else{"needs_review"},"reason":stopped,"applied":applied,"not_run":not_run,
        "failed":results.len()-applied-not_run,"results":results}),
    )
}
