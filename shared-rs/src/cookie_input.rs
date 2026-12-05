// SPDX-License-Identifier: AGPL-3.0-or-later
//! One bounded parser for pasted/file/CSV Cookie input. Never invent expiry.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const MAX_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_ROWS: usize = 10_000;
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub text: String,
    #[serde(default)]
    pub target: String,
}
#[derive(Clone, Serialize)]
pub struct Row {
    pub line: usize,
    pub format: &'static str,
    pub code: Option<&'static str>,
    pub cookie: Option<Value>,
}

pub fn parse(input: &Input) -> Result<Vec<Row>, &'static str> {
    if input.text.len() > MAX_BYTES || input.target.len() > 2048 {
        return Err("ci.tooLarge");
    }
    let mut out = Vec::new();
    let mut rest = input.text.trim_start_matches('\u{feff}');
    let mut line = 1;
    while !rest.is_empty() {
        let leading = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
        line += rest[..leading].bytes().filter(|b| *b == b'\n').count();
        rest = &rest[leading..];
        if rest.is_empty() {
            break;
        }
        if rest.starts_with(['[', '{']) {
            let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
            match stream.next() {
                Some(Ok(value)) => {
                    let used = stream.byte_offset();
                    let values = match value {
                        Value::Array(rows) => rows,
                        Value::Object(mut obj) if obj.contains_key("cookies") => {
                            match obj.remove("cookies") {
                                Some(Value::Array(rows)) => rows,
                                _ => vec![Value::Null],
                            }
                        }
                        other => vec![other],
                    };
                    if values.len().saturating_add(out.len()) > MAX_ROWS {
                        return Err("ci.tooLarge");
                    }
                    for value in values {
                        out.push(Row {
                            line,
                            format: "json",
                            code: (!value.is_object()).then_some("ci.invalid"),
                            cookie: value.is_object().then_some(value),
                        });
                    }
                    line += rest[..used].bytes().filter(|b| *b == b'\n').count();
                    rest = &rest[used..];
                }
                _ => {
                    out.push(Row {
                        line,
                        format: "json",
                        code: Some("ci.invalidJson"),
                        cookie: None,
                    });
                    let used = rest.find('\n').map_or(rest.len(), |v| v + 1);
                    line += 1;
                    rest = &rest[used..];
                }
            }
        } else {
            let end = rest.find('\n').unwrap_or(rest.len());
            let text = rest[..end].trim_end_matches('\r');
            if text.starts_with('#') && !text.starts_with("#HttpOnly_") {
            } else if text.contains('\t') {
                let fields: Vec<_> = text.splitn(7, '\t').collect();
                let cookie = (|| {
                    if fields.len() != 7 {
                        return None;
                    }
                    let domain = fields[0].strip_prefix("#HttpOnly_").unwrap_or(fields[0]);
                    let sub = match fields[1] {
                        "TRUE" => true,
                        "FALSE" => false,
                        _ => return None,
                    };
                    let secure = match fields[3] {
                        "TRUE" => true,
                        "FALSE" => false,
                        _ => return None,
                    };
                    let expires = fields[4].parse::<i64>().ok()?;
                    let host = domain.trim_start_matches('.');
                    let mut value = json!({"domain":if sub{format!(".{host}")}else{host.into()},"hostOnly":!sub,
                        "path":fields[2],"secure":secure,"httpOnly":fields[0].starts_with("#HttpOnly_"),"name":fields[5],"value":fields[6]});
                    if expires == 0 {
                        value["session"] = json!(true);
                    } else {
                        value["expires"] = json!(expires);
                    }
                    Some(value)
                })();
                out.push(Row {
                    line,
                    format: "netscape",
                    code: cookie.is_none().then_some("ci.invalidNetscape"),
                    cookie,
                });
            } else {
                let text = if text
                    .get(..7)
                    .is_some_and(|v| v.eq_ignore_ascii_case("cookie:"))
                {
                    text[7..].trim()
                } else {
                    text
                };
                for item in text.split(';').filter(|s| !s.trim().is_empty()) {
                    let cookie=item.trim().split_once('=').filter(|(name,_)|!name.trim().is_empty()).map(|(name,value)|{
                        let mut cookie=json!({"name":name.trim(),"value":value.trim(),"path":"/","session":true});
                        if !input.target.trim().is_empty(){cookie["url"]=json!(input.target.trim());}cookie
                    });
                    let code = if cookie.is_none() {
                        Some("ci.invalid")
                    } else if input.target.trim().is_empty() {
                        Some("ci.targetRequired")
                    } else {
                        None
                    };
                    if out.len() >= MAX_ROWS {
                        return Err("ci.tooLarge");
                    }
                    out.push(Row {
                        line,
                        format: "header",
                        code,
                        cookie,
                    });
                }
            }
            rest = if end < rest.len() {
                &rest[end + 1..]
            } else {
                ""
            };
            line += 1;
        }
        if out.len() > MAX_ROWS {
            return Err("ci.tooLarge");
        }
    }
    if out.is_empty() {
        return Err("ci.empty");
    }
    Ok(out)
}

/// Explicit user-input conversion for existing CSV clients, not browser reads.
pub fn complete(input: &Input) -> Result<Vec<Value>, &'static str> {
    let rows = parse(input)?;
    if let Some(code) = rows.iter().find_map(|r| r.code) {
        return Err(code);
    }
    Ok(rows.into_iter().map(|r| r.cookie.unwrap()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(text: &str, target: &str) -> Input {
        Input {
            text: text.into(),
            target: target.into(),
        }
    }
    #[test]
    fn formats_preserve_attributes_lines_and_never_invent_session_expiry() {
        let rows=parse(&input("\u{feff}# Netscape HTTP Cookie File\n#HttpOnly_.example.test\tTRUE\t/\tTRUE\t0\tsid\tSECRET\nCookie: a=1; b=two=parts\n[{\"name\":\"json\",\"domain\":\"host.test\",\"expirationDate\":10}]\n{\"cookies\":[{\"name\":\"wrapped\"}]}\n","https://www.example.test/")).unwrap();
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].line, 2);
        let c = rows[0].cookie.as_ref().unwrap();
        assert_eq!(c["httpOnly"], true);
        assert_eq!(c["session"], true);
        assert!(c.get("expires").is_none());
        assert_eq!(rows[2].cookie.as_ref().unwrap()["value"], "two=parts");
        assert_eq!(
            rows[1].cookie.as_ref().unwrap()["url"],
            "https://www.example.test/"
        );
        assert!(rows[1].cookie.as_ref().unwrap().get("httpOnly").is_none());
        assert_eq!(rows[3].cookie.as_ref().unwrap()["expirationDate"], 10);
        assert_eq!(rows[4].cookie.as_ref().unwrap()["name"], "wrapped");
    }
    #[test]
    fn broken_input_isolated_missing_target_explicit_and_limits_are_strict() {
        let rows=parse(&input("bad\n[broken SECRET]\nCookie: good=SECRET\n.example.test\tWRONG\t/\tFALSE\t0\tx\tSECRET","")).unwrap();
        assert_eq!(
            rows.iter().map(|r| r.code).collect::<Vec<_>>(),
            vec![
                Some("ci.invalid"),
                Some("ci.invalidJson"),
                Some("ci.targetRequired"),
                Some("ci.invalidNetscape")
            ]
        );
        assert!(
            !format!("{:?}", rows.iter().map(|r| r.code).collect::<Vec<_>>()).contains("SECRET")
        );
        assert_eq!(
            parse(&input(&"x=1\n".repeat(MAX_ROWS + 1), "https://a.test")).err(),
            Some("ci.tooLarge")
        );
        assert_eq!(
            parse(&input(&"s".repeat(MAX_BYTES + 1), "")).err(),
            Some("ci.tooLarge")
        );
    }
    #[test]
    fn csv_entry_uses_the_same_formats_and_never_drops_invalid_rows() {
        let cookies = complete(&input(
            "Cookie: a=one=two\n.example.test\tTRUE\t/\tFALSE\t0\tsid\tSECRET",
            "https://www.example.test/",
        ))
        .unwrap();
        assert_eq!(cookies.len(), 2);
        assert_eq!(cookies[0]["url"], "https://www.example.test/");
        assert_eq!(cookies[0]["value"], "one=two");
        assert_eq!(cookies[1]["domain"], ".example.test");
        assert!(cookies.iter().all(|cookie| cookie.get("expires").is_none()));
        assert_eq!(
            complete(&input("Cookie: good=SECRET\nbroken", "https://a.test")).err(),
            Some("ci.invalid")
        );
        assert_eq!(
            complete(&input("Cookie: missing=SECRET", "")).err(),
            Some("ci.targetRequired")
        );
    }
}
