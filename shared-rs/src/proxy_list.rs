// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! One parser for supplier lists, form pastes and HTTP/SOCKS relay URLs.
//! Parsing never contacts a network and errors never include the supplied line.

use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub struct ParsedProxy {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub rotate_url: Option<String>,
    pub shape: Shape,
}
impl fmt::Debug for ParsedProxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParsedProxy")
            .field("scheme", &self.scheme)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("has_auth", &self.username.is_some())
            .field("shape", &self.shape)
            .finish()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Url,
    HostPort,
    HostPortUserPass,
    AtSign,
    UserPassHostPort,
    HostPortAtUserPass,
}

impl ParsedProxy {
    pub fn url(&self) -> String {
        proxy_url(
            &self.scheme,
            &self.host,
            self.port,
            self.username.as_deref(),
            self.password.as_deref(),
        )
    }
    /// A credential-bearing comparison value: use only inside the process.
    pub fn identity(&self) -> String {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(self.url().as_bytes()))
    }
}

/// Encode fields once; the relay uses the same parser to decode them once.
pub fn proxy_url(
    kind: &str,
    host: &str,
    port: u16,
    username: Option<&str>,
    password: Option<&str>,
) -> String {
    let host = if host.contains(':') {
        format!("[{}]", host.trim_matches(['[', ']']))
    } else {
        host.to_string()
    };
    let auth = username
        .filter(|s| !s.is_empty())
        .map(|u| format!("{}:{}@", encode(u), encode(password.unwrap_or(""))))
        .unwrap_or_default();
    format!("{kind}://{auth}{host}:{port}")
}
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
fn decode(s: &str) -> Result<String, ParseError> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).map_err(|_| err("badCredentials", "Proxy credentials must be UTF-8"))
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub code: &'static str,
    pub message: String,
}
impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for ParseError {}
fn err(code: &'static str, message: &str) -> ParseError {
    ParseError {
        code,
        message: message.into(),
    }
}

pub const MAX_IMPORT_ROWS: usize = 100;
pub const MAX_IMPORT_BYTES: usize = 512 * 1024;
pub const MAX_LINE_BYTES: usize = 4096;

pub type ParsedLine = (usize, Result<ParsedProxy, ParseError>);

pub fn parse_block(text: &str) -> Vec<ParsedLine> {
    text.lines()
        .enumerate()
        .filter_map(|(i, raw)| {
            let line = raw.trim().trim_start_matches('\u{feff}');
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                None
            } else {
                Some((i + 1, parse_line(line)))
            }
        })
        .collect()
}
/// Explicit line protocols outrank the batch protocol. `auto` is resolved by
/// an explicit network action in the agent, never by this pure parser.
pub fn parse_import(
    text: &str,
    protocol: &str,
) -> Result<Vec<ParsedLine>, ParseError> {
    if text.len() > MAX_IMPORT_BYTES {
        return Err(err("tooLarge", "A proxy list must not exceed 512 KiB"));
    }
    let protocol = if protocol == "auto" {
        "auto".into()
    } else {
        normalise_scheme(protocol)?
    };
    let mut rows = parse_block(text);
    let records = rows
        .iter()
        .filter(|(_, p)| !matches!(p,Err(e) if e.code=="header"))
        .count();
    if records > MAX_IMPORT_ROWS || rows.len() > MAX_IMPORT_ROWS + 1 {
        return Err(err(
            "tooMany",
            "Import at most 100 proxy rows at a time (plus one CSV header)",
        ));
    }
    for (_, p) in &mut rows {
        if let Ok(p) = p {
            if p.shape != Shape::Url {
                p.scheme = protocol.clone();
            }
        }
    }
    Ok(rows)
}

pub fn parse_line(raw: &str) -> Result<ParsedProxy, ParseError> {
    if raw.len() > MAX_LINE_BYTES {
        return Err(err(
            "lineTooLong",
            "A proxy line must not exceed 4096 bytes",
        ));
    }
    if raw.chars().any(|c| c.is_control() && c != '\t') {
        return Err(err(
            "control",
            "Proxy fields must not contain control characters",
        ));
    }
    let mut line = raw.trim().trim_start_matches('\u{feff}');
    let mut rotate = None;
    if line.ends_with(']') {
        if let Some(start) = line.rfind("[http") {
            let url = &line[start + 1..line.len() - 1];
            validate_http_url(url)?;
            rotate = Some(url.to_string());
            line = line[..start].trim_end();
        }
    }
    let mut p = parse_core(line)?;
    if p.password.as_deref().is_some_and(crate::proxy_session::appears_joined) {
        return Err(err("joinedRecords", "Two proxy records appear joined on this line. Put each record on its own line and review the credential boundary"));
    }
    p.host = p.host.trim_end_matches('.').to_ascii_lowercase();
    validate_host(&p.host)?;
    if p.username.as_deref() == Some("") || p.password.is_some() && p.username.is_none() {
        return Err(err("emptyUsername", "A proxy password requires a username"));
    }
    for s in [p.username.as_deref(), p.password.as_deref()]
        .into_iter()
        .flatten()
    {
        if s.len() > 255 || s.chars().any(char::is_control) {
            return Err(err(
                "badCredentials",
                "Credentials must have at most 255 bytes and no control characters",
            ));
        }
    }
    p.rotate_url = rotate;
    Ok(p)
}
fn parsed(
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
    shape: Shape,
) -> ParsedProxy {
    ParsedProxy {
        scheme: "http".into(),
        host,
        port,
        username,
        password,
        rotate_url: None,
        shape,
    }
}
fn parse_core(line: &str) -> Result<ParsedProxy, ParseError> {
    if line.is_empty() {
        return Err(err("empty", "Empty proxy line"));
    }
    // Spreadsheet credentials can themselves contain @, : or ://. Recognize
    // the address/port columns before interpreting those credential bytes as
    // URI syntax, without stealing commas from an otherwise valid URI.
    if line.contains(',') {
        let fields = csv_fields(line)?;
        if fields.len() >= 2
            && validate_host(fields[0].trim_matches(['[', ']'])).is_ok()
            && parse_port(&fields[1]).is_ok()
        {
            return columns(&fields);
        }
    }
    if let Some((scheme, rest)) = line.split_once("://") {
        let scheme = normalise_scheme(scheme)?;
        let mut p = if host_auth(rest).is_none() && rest.contains('@') {
            let (auth, address) = rest.rsplit_once('@').unwrap();
            let (user, pass) = auth
                .split_once(':')
                .ok_or_else(|| err("badCredentials", "URI credentials must be user:password"))?;
            let (host, port) = host_port(address)?;
            parsed(
                host,
                port,
                Some(user.into()),
                Some(pass.into()),
                Shape::AtSign,
            )
        } else {
            parse_address(rest)?
        };
        // Only URI userinfo is percent decoded; colon/CSV supplier fields are
        // literal so a password containing %40 is not silently changed.
        if p.shape == Shape::AtSign {
            p.username = p.username.map(|s| decode(&s)).transpose()?;
            p.password = p.password.map(|s| decode(&s)).transpose()?;
        }
        p.scheme = scheme;
        p.shape = Shape::Url;
        return Ok(p);
    }
    if let Some((head, tail)) = line.split_once([' ', '\t', ':', ',', ';', '|']) {
        if let Ok(scheme) = normalise_scheme(head) {
            let mut p = parse_core(tail.trim())?;
            p.scheme = scheme;
            p.shape = Shape::Url;
            return Ok(p);
        }
    }
    // Try literal colon/@ fields before spreadsheet separators: a password may
    // contain a space, semicolon, comma or pipe in an otherwise valid line.
    if let Ok(p) = parse_address(line) {
        return Ok(p);
    }
    if line.contains(',') && !line.contains("://") && !line.contains('@') {
        let fields = csv_fields(line)?;
        if fields.first().is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "host" | "ip" | "address" | "server" | "proxy" | "type" | "protocol"
            )
        }) {
            return Err(err("header", "CSV header row"));
        }
        return columns(&fields);
    }
    if !line.contains('@') && line.contains([' ', '\t', ';', '|']) {
        let fields: Vec<String> = line
            .split([' ', '\t', ';', '|'])
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if fields.len() == 3 {
            let (host, port) = host_port(&fields[0])?;
            return Ok(parsed(
                host,
                port,
                Some(fields[1].clone()),
                Some(fields[2].clone()),
                Shape::HostPortUserPass,
            ));
        }
        return columns(&fields);
    }
    parse_address(line)
}
fn columns(fields: &[String]) -> Result<ParsedProxy, ParseError> {
    if !matches!(fields.len(), 2 | 4) {
        return Err(err(
            "csv-fields",
            "Use host,port or host,port,user,password",
        ));
    }
    let host = fields[0].trim_matches(['[', ']']).to_string();
    validate_host(&host)?;
    Ok(parsed(
        host,
        parse_port(&fields[1])?,
        fields.get(2).cloned(),
        fields.get(3).cloned(),
        if fields.len() == 2 {
            Shape::HostPort
        } else {
            Shape::HostPortUserPass
        },
    ))
}
fn csv_fields(line: &str) -> Result<Vec<String>, ParseError> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                fields.push(field.trim().to_string());
                field.clear();
            }
            _ => field.push(c),
        }
    }
    if quoted {
        return Err(err("csv-fields", "Close the quoted CSV field"));
    }
    fields.push(field.trim().to_string());
    Ok(fields)
}
fn parse_address(line: &str) -> Result<ParsedProxy, ParseError> {
    // Supplier syntax with @ inside the password, including bracketed IPv6.
    if let Some((host, port, user, pass)) = host_auth(line) {
        validate_host(&host)?;
        // Both host:port:user:pass and user:pass:host:port are valid addresses.
        if looks_like_host(&user) && pass.parse::<u16>().is_ok_and(|n| n > 0) {
            return Err(err(
                "ambiguous",
                "Ambiguous fields; use scheme://user:password@host:port",
            ));
        }
        return Ok(parsed(
            host,
            port,
            Some(user),
            Some(pass),
            Shape::HostPortUserPass,
        ));
    }
    if let Some((front, back)) = line.rsplit_once('@') {
        let before = host_port(front).ok().filter(|(h, _)| looks_like_host(h));
        let after = host_port(back).ok();
        if before.is_some() && after.is_some() {
            return Err(err(
                "ambiguous",
                "Ambiguous @ fields; add a protocol and an unambiguous URI",
            ));
        }
        if let Some((host, port)) = after {
            let (user, pass) = front.split_once(':').ok_or_else(|| {
                err(
                    "badCredentials",
                    "Credentials before @ must be user:password",
                )
            })?;
            return Ok(parsed(
                host,
                port,
                Some(user.into()),
                Some(pass.into()),
                Shape::AtSign,
            ));
        }
        if let (Some((host, port)), Some((user, pass))) = (before, back.split_once(':')) {
            return Ok(parsed(
                host,
                port,
                Some(user.into()),
                Some(pass.into()),
                Shape::HostPortAtUserPass,
            ));
        }
        return Err(err(
            "badCredentials",
            "Use user:password@host:port or host:port@user:password",
        ));
    }
    if let Ok((host, port)) = host_port(line) {
        return Ok(parsed(host, port, None, None, Shape::HostPort));
    }
    let fields: Vec<&str> = line.split(':').collect();
    if fields.len() == 4 {
        if let Ok(port) = parse_port(fields[3]) {
            if looks_like_host(fields[2]) && parse_port(fields[1]).is_err() {
                return Ok(parsed(
                    fields[2].into(),
                    port,
                    Some(fields[0].into()),
                    Some(fields[1].into()),
                    Shape::UserPassHostPort,
                ));
            }
            return Err(err("reversed", "Ambiguous user:pass:host:port; use host:port:user:pass or scheme://user:pass@host:port"));
        }
    }
    Err(err(
        "wrongFieldCount",
        "Expected host:port, host:port:user:pass or scheme://user:pass@host:port",
    ))
}
fn host_auth(line: &str) -> Option<(String, u16, String, String)> {
    let (host, rest) = if let Some(inner) = line.strip_prefix('[') {
        let (h, r) = inner.split_once(']')?;
        (h, r.strip_prefix(':')?)
    } else {
        line.split_once(':')?
    };
    let mut parts = rest.splitn(3, ':');
    let port = parse_port(parts.next()?).ok()?;
    let user = parts.next()?;
    let pass = parts.next()?;
    if user.contains('@') {
        return None;
    }
    Some((host.into(), port, user.into(), pass.into()))
}
fn host_port(line: &str) -> Result<(String, u16), ParseError> {
    let (h, p) = if let Some(inner) = line.strip_prefix('[') {
        let (h, r) = inner
            .split_once(']')
            .ok_or_else(|| err("unclosedBracket", "An IPv6 address needs closing brackets"))?;
        (
            h,
            r.strip_prefix(':')
                .ok_or_else(|| err("noPortV6", "An IPv6 proxy needs a port"))?,
        )
    } else {
        if line.matches(':').count() != 1 {
            return Err(err(
                "unclosedBracket",
                "Bracket IPv6 literals as [address]:port",
            ));
        }
        line.rsplit_once(':')
            .ok_or_else(|| err("noPort", "The proxy port is missing"))?
    };
    validate_host(h)?;
    Ok((h.into(), parse_port(p)?))
}
fn looks_like_host(s: &str) -> bool {
    s.eq_ignore_ascii_case("localhost") || s.contains('.') && validate_host(s).is_ok()
}
fn validate_host(s: &str) -> Result<(), ParseError> {
    let s = s.trim_end_matches('.');
    let valid = if s.contains(':') {
        s.parse::<std::net::Ipv6Addr>().is_ok()
    } else {
        !s.is_empty()
            && s.len() <= 253
            && s.split('.').all(|l| {
                !l.is_empty()
                    && l.len() <= 63
                    && l.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
    };
    if valid {
        Ok(())
    } else {
        Err(err(
            "badHost",
            "Use a hostname or IP address without paths or control characters",
        ))
    }
}
fn parse_port(s: &str) -> Result<u16, ParseError> {
    s.trim()
        .parse::<u16>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| {
            err(
                "notAPort",
                "The port must be an integer between 1 and 65535",
            )
        })
}
fn normalise_scheme(s: &str) -> Result<String, ParseError> {
    match s.to_ascii_lowercase().as_str() {
        "http" => Ok("http".into()),
        "https" => Ok("https".into()),
        "socks5" | "socks5h" => Ok("socks5".into()),
        "socks4" | "socks4a" => Err(err(
            "socks4",
            "Use socks5 with remote DNS instead of socks4",
        )),
        _ => Err(err(
            "badScheme",
            "Supported proxy protocols: http, https, socks5",
        )),
    }
}
pub fn validate_http_url(s: &str) -> Result<(), ParseError> {
    if s.len() > 2048 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(err("badUrl", "Use an HTTP(S) URL of at most 2048 bytes"));
    }
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .ok_or_else(|| err("badUrl", "Use an HTTP(S) URL"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err(err(
            "badUrl",
            "URL userinfo is not accepted; use the provider's HTTP(S) link",
        ));
    }
    if authority.starts_with('[') || authority.contains(':') {
        host_port(authority)?;
    } else {
        validate_host(authority)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_provider_records_are_not_silently_saved_as_a_password() {
        let joined = "gateway.example:3000:ACCOUNT-region-US-sid-SERIAL-t-5:PASSWORDsecond.example:10000:ACCOUNT-zone-custom-region-SG-session-SERIAL-sessTime-10:PASSWORD";
        let error = parse_line(joined).expect_err("two gateway records need separate lines");
        assert_eq!(error.code, "joinedRecords");
        assert!(!error.to_string().contains("ACCOUNT") && !error.to_string().contains("PASSWORD"));
        assert!(parse_line("gateway.example:3000:ACCOUNT-region-US-sid-SERIAL-t-5:PASS:WITH:COLONS").is_ok());
    }

    #[test]
    fn import_options_limits_rotation_and_normalized_identity() {
        let rows=parse_import("# note\nhost.example:80:u:p[https://rotate.example/api?token=SECRET]\nsocks5h://u:p@HOST.EXAMPLE:80\nhttp://a.b:80@c.d:90", "auto").unwrap();
        let p = rows[0].1.as_ref().unwrap();
        assert_eq!(p.scheme, "auto");
        assert_eq!(
            p.rotate_url.as_deref(),
            Some("https://rotate.example/api?token=SECRET")
        );
        assert!(!format!("{p:?}").contains("SECRET"));
        assert_eq!(rows[1].1.as_ref().unwrap().scheme, "socks5");
        assert_eq!(rows[2].1.as_ref().unwrap().username.as_deref(), Some("a.b"));
        assert!(parse_import(&"host:80\n".repeat(101), "auto").is_err());
        assert!(parse_import(&format!("host,port\n{}", "host:80\n".repeat(100)), "auto").is_ok());
        assert!(parse_import(&" ".repeat(MAX_IMPORT_BYTES + 1), "auto").is_err());
        assert!(parse_line(&"x".repeat(MAX_LINE_BYTES + 1)).is_err());
        let a = parse_line("socks5h://u:p%40ss@HOST.EXAMPLE.:80").unwrap();
        let b = parse_line("socks5://host.example:80:u:p@ss").unwrap();
        assert_eq!(a.identity(), b.identity());
        assert_eq!(parse_line(&a.url()).unwrap().password, a.password);
        assert_ne!(
            a.identity(),
            parse_line("socks5://other:p@host.example:80")
                .unwrap()
                .identity()
        );
        for url in [
            "file:///secret",
            "https://u:SECRET@host/path",
            "https://host/\r\nX:y",
        ] {
            assert!(validate_http_url(url).is_err());
        }
    }

    #[test]
    fn mixed_formats_are_safe_and_credentials_decode_without_changing_plus() {
        for line in [
            "socks5://user:p%40ss%3A%2B%25@[2001:db8::1]:1080",
            "SOCKS5 [2001:db8::1]:1080:user:p@ss:+%",
        ] {
            let p = parse_line(line).unwrap();
            assert_eq!(p.host, "2001:db8::1");
            assert_eq!(p.scheme, "socks5");
            assert_eq!(p.password.as_deref(), Some("p@ss:+%"));
        }
        let p = parse_line("proxy.example,1080,\"user\",\"pass,word\"").unwrap();
        assert_eq!(p.password.as_deref(), Some("pass,word"));
        for password in ["p@ss", "a:b", "https://credential.example", "p@ss,word"] {
            let p = parse_line(&format!("proxy.example,1080,user,\"{password}\"")).unwrap();
            assert_eq!(p.password.as_deref(), Some(password));
        }
    }

    #[test]
    fn invalid_inputs_and_ambiguous_addresses_never_echo_credentials() {
        for line in [
            "SECRET",
            "SECRET:bad-port",
            "http://SECRET@host:80",
            "http://user:SECRET@host:80/path",
            "http://user:SECRET@host:80?x=1",
            "http://user:SECRET@host:80#fragment",
            "socks5://user:SECRET@host name:80",
            "http://user:SECRET@host:80\u{0000}",
            "proxy.example:1080:other.example:8080",
        ] {
            let e = parse_line(line).expect_err("invalid input accepted");
            assert!(!e.to_string().contains("SECRET"));
        }
    }

    fn ok(line: &str) -> ParsedProxy {
        parse_line(line).unwrap_or_else(|e| panic!("{line:?} should parse: {e}"))
    }

    #[test]
    fn the_type_as_a_word_in_front_is_the_scheme() {
        for line in [
            "socks5 1.2.3.4:1080:user:pass",
            "socks5:1.2.3.4:1080:user:pass",
            "SOCKS5\t1.2.3.4 1080 user pass",
        ] {
            let p = ok(line);
            assert_eq!(
                (
                    p.scheme.as_str(),
                    p.host.as_str(),
                    p.port,
                    p.username.as_deref(),
                    p.password.as_deref(),
                    p.shape
                ),
                (
                    "socks5",
                    "1.2.3.4",
                    1080,
                    Some("user"),
                    Some("pass"),
                    Shape::Url
                ),
                "{line}"
            );
        }
        let p = ok("http 1.2.3.4:8080");
        assert_eq!(
            (p.scheme.as_str(), p.host.as_str(), p.port),
            ("http", "1.2.3.4", 8080)
        );
    }

    #[test]
    fn an_at_sign_in_the_password_of_the_supplier_shape() {
        let p = ok("proxy.example.com:8000:user-zone-res:p@ss");
        assert_eq!(
            (
                p.host.as_str(),
                p.port,
                p.username.as_deref(),
                p.password.as_deref(),
                p.shape
            ),
            (
                "proxy.example.com",
                8000,
                Some("user-zone-res"),
                Some("p@ss"),
                Shape::HostPortUserPass
            )
        );
        // The @ forms are untouched.
        assert_eq!(ok("user:pass@1.2.3.4:8080").shape, Shape::AtSign);
        assert_eq!(
            ok("1.2.3.4:8080@user:pass").shape,
            Shape::HostPortAtUserPass
        );
    }

    #[test]
    fn a_host_never_has_a_space_in_it() {
        // Neither reading is left, so it is refused rather than half-read.
        assert!(parse_line("bad host:1080").is_err());
    }

    #[test]
    fn a_csv_row_is_the_colon_form_with_commas() {
        // What a supplier's .csv export actually contains. Before this, the only
        // way in was to open it and replace every comma by hand.
        let p = parse_line("203.0.113.7,8080").unwrap();
        assert_eq!(
            (p.host.as_str(), p.port, p.scheme.as_str()),
            ("203.0.113.7", 8080, "http")
        );

        let p = parse_line("203.0.113.7,8080,user278406,secret").unwrap();
        assert_eq!(p.username.as_deref(), Some("user278406"));
        assert_eq!(p.password.as_deref(), Some("secret"));

        // Spaces after the commas are what a spreadsheet writes.
        let p = parse_line("203.0.113.7, 8080, u, p").unwrap();
        assert_eq!((p.port, p.username.as_deref()), (8080, Some("u")));

        // A header row is named rather than counted, because exports order
        // their columns differently and some have no header at all.
        assert_eq!(
            parse_line("host,port,username,password").unwrap_err().code,
            "header"
        );
        assert_eq!(parse_line("IP,Port").unwrap_err().code, "header");

        // Three fields is not a shape anybody sends, and guessing which one is
        // missing would put a password in a username.
        assert_eq!(
            parse_line("203.0.113.7,8080,user").unwrap_err().code,
            "csv-fields"
        );
    }

    #[test]
    fn a_comma_does_not_capture_the_shapes_that_own_it() {
        // A password may contain a comma, and the colon form is where that is
        // expressible. The CSV branch must not touch these.
        let p = parse_line("203.0.113.7:8080:user:pa,ss").unwrap();
        assert_eq!(p.password.as_deref(), Some("pa,ss"));

        let p = parse_line("socks5://user:pa,ss@203.0.113.7:1080").unwrap();
        assert_eq!(
            (p.scheme.as_str(), p.password.as_deref()),
            ("socks5", Some("pa,ss"))
        );
    }

    #[test]
    fn the_shapes_suppliers_actually_send() {
        let p = ok("1.2.3.4:8080");
        assert_eq!(
            (p.scheme.as_str(), p.host.as_str(), p.port),
            ("http", "1.2.3.4", 8080)
        );
        assert_eq!(p.username, None);
        assert_eq!(p.shape, Shape::HostPort);

        let p = ok("1.2.3.4:8080:bob:s3cret");
        assert_eq!(p.port, 8080);
        assert_eq!(p.username.as_deref(), Some("bob"));
        assert_eq!(p.password.as_deref(), Some("s3cret"));
        assert_eq!(p.shape, Shape::HostPortUserPass);

        let p = ok("bob:s3cret@1.2.3.4:8080");
        assert_eq!(p.username.as_deref(), Some("bob"));
        assert_eq!(p.shape, Shape::AtSign);

        let p = ok("socks5://bob:s3cret@gw.example.com:1080");
        assert_eq!(p.scheme, "socks5");
        assert_eq!(p.host, "gw.example.com");
        assert_eq!(p.shape, Shape::Url);

        // socks5h is the same thing to the relay, and saying so here keeps the
        // model from implying a choice that does not exist.
        assert_eq!(ok("socks5h://h:1080").scheme, "socks5");
    }

    #[test]
    fn a_password_may_contain_colons_and_a_username_may_not() {
        // The split has to be on the FIRST colon. Splitting on the last moves
        // part of the password into the username, and the proxy then rejects
        // every request with credentials that look almost right.
        let p = ok("http://bob:a:b:c@1.2.3.4:8080");
        assert_eq!(p.username.as_deref(), Some("bob"));
        assert_eq!(p.password.as_deref(), Some("a:b:c"));
    }

    #[test]
    fn a_reversed_line_is_read_only_when_it_has_no_other_reading() {
        // user:pass:host:port. Field 2 is not a port, so host:port:user:pass is
        // impossible, and field 3 is an address: one reading, taken and shown.
        let p = ok("bob:s3cret:1.2.3.4:8080");
        assert_eq!((p.host.as_str(), p.port), ("1.2.3.4", 8080));
        assert_eq!(
            (p.username.as_deref(), p.password.as_deref()),
            (Some("bob"), Some("s3cret"))
        );
        assert_eq!(p.shape, Shape::UserPassHostPort);
        assert_eq!(
            ok("c8734fb39d93614be1b0:pw:gate.example.net:10000").host,
            "gate.example.net"
        );

        // Field 3 is no address: refused, rather than a host called "alice".
        let e = parse_line("bob:s3cret:alice:8080").unwrap_err();
        assert!(e.to_string().contains("user:pass:host:port"), "{e}");

        // Both readings possible: host:port:user:pass, as before.
        let p = ok("1.2.3.4:8080:bob:9000");
        assert_eq!(
            (p.host.as_str(), p.port, p.shape),
            ("1.2.3.4", 8080, Shape::HostPortUserPass)
        );
    }

    #[test]
    fn the_other_shapes_suppliers_hand_out() {
        let want = |l: &str, shape: Shape| {
            let p = ok(l);
            assert_eq!((p.host.as_str(), p.port), ("148.251.5.30", 10000), "{l}");
            assert_eq!(
                (p.username.as_deref(), p.password.as_deref()),
                (Some("u1"), Some("p:w")),
                "{l}"
            );
            assert_eq!(p.shape, shape, "{l}");
            p
        };
        assert_eq!(
            want("socks5://148.251.5.30:10000:u1:p:w", Shape::Url).scheme,
            "socks5"
        );
        want("148.251.5.30:10000@u1:p:w", Shape::HostPortAtUserPass);
        let want_plain = |l: &str| {
            let p = ok(l);
            assert_eq!(
                (
                    p.host.as_str(),
                    p.port,
                    p.username.as_deref(),
                    p.password.as_deref()
                ),
                ("148.251.5.30", 10000, Some("u1"), Some("pw")),
                "{l}"
            );
        };
        want_plain("148.251.5.30:10000 u1 pw");
        want_plain("148.251.5.30 10000 u1 pw");
        want_plain("148.251.5.30\t10000\tu1\tpw");
        want_plain("148.251.5.30:10000;u1;pw");
        want_plain("148.251.5.30:10000|u1|pw");
        // A space inside a password, in a shape that parses as it is, is kept.
        assert_eq!(
            ok("148.251.5.30:10000:u1:p w").password.as_deref(),
            Some("p w")
        );
    }

    #[test]
    fn ipv6_needs_its_brackets() {
        let p = ok("[2001:db8::1]:1080");
        assert_eq!(p.host, "2001:db8::1");
        assert_eq!(p.port, 1080);

        let p = ok("socks5://u:p@[2001:db8::1]:1080");
        assert_eq!(p.host, "2001:db8::1");
        assert_eq!(p.username.as_deref(), Some("u"));

        // Unbracketed, it is a pile of colons with no reading a machine can be
        // sure of. Refusing is the only honest answer.
        assert!(parse_line("2001:db8::1:1080").is_err());
    }

    #[test]
    fn an_unsupported_scheme_is_an_error_not_a_downgrade() {
        let e = parse_line("socks4://1.2.3.4:1080").unwrap_err();
        assert!(e.to_string().contains("socks5"), "{e}");
        assert!(parse_line("ftp://1.2.3.4:21").is_err());
    }

    #[test]
    fn one_bad_line_does_not_take_the_block_with_it() {
        let block = "\
# supplier: acme, batch 3
1.2.3.4:8080:bob:pw

nonsense
socks5://u:p@5.6.7.8:1080
9.9.9.9:0
";
        let rows = parse_block(block);
        assert_eq!(
            rows.len(),
            4,
            "comments and blanks are skipped, nothing else"
        );
        // Line numbers are the ones in the box the operator pasted into.
        assert_eq!(rows[0].0, 2);
        assert!(rows[0].1.is_ok());
        assert_eq!(rows[1].0, 4);
        assert!(rows[1].1.is_err());
        assert_eq!(rows[2].0, 5);
        assert!(rows[2].1.is_ok());
        // Port 0 parses as a number and is still not a port.
        assert_eq!(rows[3].0, 6);
        assert!(rows[3].1.is_err());
    }

    #[test]
    fn what_comes_out_is_what_the_relay_takes_in() {
        // The whole point of the round trip: whatever shape went in, the URL
        // this produces has to be one the agent can actually dial. If these
        // two ever disagree, a bulk import saves proxies that fail at launch.
        for line in [
            "1.2.3.4:8080",
            "1.2.3.4:8080:bob:s3cret",
            "bob:s3cret@1.2.3.4:8080",
            "socks5://bob:s3cret@gw.example.com:1080",
            "https://1.2.3.4:3128",
            "[2001:db8::1]:1080",
        ] {
            let p = ok(line);
            let url = p.url();
            let reparsed = parse_line(&url)
                .unwrap_or_else(|e| panic!("{line:?} produced {url:?}, which does not parse: {e}"));
            assert_eq!(reparsed.host, p.host, "{line}");
            assert_eq!(reparsed.port, p.port, "{line}");
            assert_eq!(reparsed.scheme, p.scheme, "{line}");
            assert_eq!(reparsed.username, p.username, "{line}");
            assert_eq!(reparsed.password, p.password, "{line}");
        }
    }
}
