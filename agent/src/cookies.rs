// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Cookie import and export through the running engine: Chromium CDP or Gecko BiDi.
//!
//! # Why not the SQLite file
//!
//! The obvious implementation is to open `Default/Cookies` and read it. It does
//! not work, and the way it fails is expensive.
//!
//! Since schema v24 a cookie's plaintext is `SHA256(host_key) || value`,
//! encrypted under a key from the OS: the "Chromium Safe Storage" keychain item
//! on macOS, DPAPI or an app-bound key on Windows. The Windows app-bound key
//! ("v20") can only be unwrapped by a COM call into an elevation service running
//! as SYSTEM, so on Windows there is no general way to read a cookie value
//! outside the browser at all.
//!
//! Writing is worse than reading. `LoadCookiesForDomains`
//! (net/extras/sqlite/sqlite_persistent_cookie_store.cc:916-935) does not skip a
//! row it cannot decrypt — it runs `DELETE FROM cookies WHERE host_key = ?` for
//! **every host in that eTLD+1 group**, "for data consistency". A single
//! malformed row costs the whole site's session.
//!
//! # So: CDP, on the browser endpoint
//!
//! `Storage.getCookies` and `Storage.setCookies` are registered on the browser
//! target (browser_devtools_agent_host.cc), which is the endpoint
//! `devtools_endpoint()` already returns, and they cover every cookie in the
//! profile rather than one tab's. The browser does its own encryption on the way
//! in and its own decryption on the way out, so nothing here needs a key and
//! nothing here can corrupt the jar.
//!
//! The format is CDP's own `Network.Cookie` / `Network.CookieParam` JSON. One
//! format, both directions, and it is the wire format of the thing doing the
//! writing — any other choice would need a translation table between Fury's idea
//! of a cookie and Chromium's, which is a second source of truth for one fact.
//! Gecko translates this existing portable format at its native BiDi boundary;
//! it never edits Firefox's SQLite jar or treats a BiDi socket as CDP.

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

pub mod manage;
pub(crate) mod gecko_bridge;
pub(crate) mod http_cache;

/// A CDP connection, alive for one exchange.
///
/// Deliberately not pooled or kept: a socket held open across a launch would
/// outlive the browser it points at, and the failure would land later as a
/// timeout with nothing pointing back here.
pub struct Cdp {
    socket: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    next_id: u64,
    scope: String,
}

/// Preserve the one retryable read condition without retaining upstream text.
#[derive(Debug, thiserror::Error)]
pub enum CdpError {
    #[error("core.browserOperationFailed")]
    ContextChanged,
    #[error("core.browserOperationFailed")]
    Failed,
}

impl Cdp {
    pub async fn connect(ws_endpoint: &str) -> anyhow::Result<Self> {
        // Loopback only, and worth stating: the endpoint comes from
        // DevToolsActivePort in our own profile directory, not from anything a
        // page said. Anyone who can reach this port can read every cookie, which
        // is why `Perm::ExportCookies` gates CDP in the first place.
        let address = reqwest::Url::parse(ws_endpoint)?;
        anyhow::ensure!(address.scheme() == "ws"
            && matches!(address.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
            && address.username().is_empty() && address.password().is_none()
            && address.fragment().is_none(), "CDP endpoint is not an uncredentialed loopback WebSocket");
        let (socket, _) = tokio_tungstenite::connect_async(ws_endpoint).await?;
        Ok(Self { socket, next_id: 1, scope: format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(ws_endpoint.as_bytes())) })
    }

    /// One command, one reply.
    ///
    /// CDP interleaves events with replies on the same socket, so this skips
    /// anything without our id rather than taking the next frame — reading the
    /// next frame is how a client ends up returning a `Network.requestWillBeSent`
    /// where a cookie list was expected.
    pub async fn call(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> anyhow::Result<serde_json::Value> {
        self.call_in(None, method, params).await
    }

    /// The same, inside a page session obtained from `Target.attachToTarget`
    /// with `flatten: true`. Browser-level commands take `None`.
    pub async fn call_in(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: serde_json::Value,
    ) -> anyhow::Result<serde_json::Value> {
        let id = self.next_id;
        self.next_id += 1;
        let mut request = serde_json::json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            request["sessionId"] = serde_json::json!(s);
        }
        self.socket.send(Message::Text(request.to_string())).await?;

        loop {
            let value = self.receive().await?;
            if value.get("id").and_then(|v| v.as_u64()) != Some(id) {
                continue;
            }
            if let Some(error) = value.get("error") {
                // Browser validation errors may quote Cookie values or page
                // input. Match BiDi: never send that payload to UI or IPC logs.
                let context_changed = method == "Runtime.evaluate"
                    && error["code"].as_i64() == Some(-32000)
                    && error["message"].as_str().is_some_and(|message|
                        message.starts_with("Execution context was destroyed")
                            || message.starts_with("Cannot find context with specified id"));
                return Err(if context_changed { CdpError::ContextChanged } else { CdpError::Failed }.into());
            }
            return Ok(value.get("result").cloned().unwrap_or(serde_json::Value::Null));
        }
    }

    async fn receive(&mut self) -> anyhow::Result<serde_json::Value> {
        while let Some(frame) = self.socket.next().await {
            match frame? {
                Message::Text(text) => {
                    return serde_json::from_str(&text).map_err(|_| anyhow::anyhow!("core.browserOperationFailed"));
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        anyhow::bail!("core.browserClosed")
    }

    pub(crate) async fn event_until(
        &mut self,
        deadline: tokio::time::Instant,
    ) -> anyhow::Result<Option<serde_json::Value>> {
        match tokio::time::timeout_at(deadline, self.receive()).await {
            Ok(result) => result.map(Some),
            Err(_) => Ok(None),
        }
    }
}

/// Every cookie in the profile, in CDP's `Network.Cookie` shape.
pub async fn export(ws_endpoint: &str) -> anyhow::Result<Vec<serde_json::Value>> {
    if crate::bidi::is_endpoint(ws_endpoint){return crate::bidi::export(ws_endpoint).await;}
    let mut cdp = Cdp::connect(ws_endpoint).await?;
    // No browserContextId: the default context is the profile's own jar, which
    // is the one that was loaded from disk and the one that gets written back.
    let result = cdp.call("Storage.getCookies", serde_json::json!({})).await?;
    Ok(result
        .get("cookies")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default())
}

/// Add cookies to the profile.
///
/// Additive, not replacing. Clearing first would make a failed import
/// destructive, and the case that matters — seeding a fresh profile — has
/// nothing to clear.
pub async fn import(ws_endpoint: &str, cookies: &[serde_json::Value]) -> anyhow::Result<Imported> {
    if crate::bidi::is_endpoint(ws_endpoint){return crate::bidi::import(ws_endpoint,cookies).await;}
    let prepared = prepare_chromium(cookies)?;
    if prepared.is_empty() {
        anyhow::bail!("nothing to import: no line carried both a name and a domain");
    }
    let accepted = prepared.len();
    let session_only = prepared.iter().filter(|cookie|cookie.get("expires").is_none()).count();
    let skipped = cookies.len().saturating_sub(accepted);
    let mut cdp = Cdp::connect(ws_endpoint).await?;
    cdp.call("Storage.setCookies", serde_json::json!({ "cookies": prepared })).await?;
    Ok(Imported { accepted, session_only, skipped })
}

fn prepare_chromium(cookies: &[serde_json::Value]) -> anyhow::Result<Vec<serde_json::Value>> {
    // BiDi partition descriptors and byte values are not CDP CookieParams.
    // Reject the whole input before connecting rather than dropping identity
    // fields into an unpartitioned cookie or interpreting base64 as its value.
    anyhow::ensure!(cookies.iter().all(|cookie| cookie.get("partition").is_none()
        && cookie.get("partitionKeyOpaque").and_then(|v|v.as_bool()) != Some(true)
        && cookie.get("value").is_none_or(|value|value.is_string())), "core.protocolUnsupported");
    prepare(cookies)
}

/// What an import did, in enough detail to explain a number that looks wrong.
pub struct Imported {
    pub accepted: usize,
    /// Of those, how many have no expiry. Restart persistence depends on the
    /// engine's session-restoration behavior, not an invented expiry.
    pub session_only: usize,
    /// Entries that carried no name, or neither a domain nor a url.
    pub skipped: usize,
}

/// Turn what people actually have into what `Storage.setCookies` accepts.
///
/// The three shapes in circulation are CDP's own, Puppeteer's `page.cookies()`
/// (the same field names — it is CDP underneath), and the array the cookie-editor
/// extensions emit, which differs in exactly two places: `expirationDate`
/// instead of `expires`, and `hostOnly`/`session` booleans Chromium infers for
/// itself.
///
/// Fields Chromium does not know are dropped rather than passed through:
/// `setCookies` rejects the whole batch on an unknown key, so forwarding one
/// would turn a working export from another tool into a total failure.
pub(crate) fn prepare(cookies: &[serde_json::Value]) -> anyhow::Result<Vec<serde_json::Value>> {
    const KNOWN: &[&str] = &[
        "name", "value", "url", "domain", "path", "secure", "httpOnly", "sameSite", "expires",
        "priority", "sameParty", "sourceScheme", "sourcePort", "partitionKey", "partition",
    ];

    let mut out = Vec::with_capacity(cookies.len());
    for raw in cookies {
        let Some(object) = raw.as_object() else { continue };

        let name = object.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let domain = object.get("domain").and_then(|v| v.as_str()).unwrap_or("");
        let has_url = object.get("url").and_then(|v| v.as_str()).is_some_and(|u| !u.is_empty());
        // A cookie with no name, or with neither a domain nor a url, has nowhere
        // to go. Skipped rather than refused: a hand-edited file with one bad
        // line should still import the other four hundred.
        if name.is_empty() || (domain.is_empty() && !has_url) {
            continue;
        }

        let mut cookie = serde_json::Map::new();
        for (key, value) in object {
            if KNOWN.contains(&key.as_str()) {
                cookie.insert(key.clone(), value.clone());
            }
        }

        // Cookie-editor's field name. Seconds since the epoch either way, but
        // often a float, and CDP wants a number — so it passes through as one.
        if !cookie.contains_key("expires") {
            if let Some(expiry) = object
                .get("expirationDate")
                .or_else(|| object.get("expiry"))
                .and_then(|v| v.as_f64())
            {
                cookie.insert("expires".into(), serde_json::json!(expiry));
            }
        }

        // A session cookie is one with no expiry, which is how CDP already reads
        // an absent field — so `session: true` needs nothing but removing, and
        // it is not in KNOWN.
        if object.get("session").and_then(|v|v.as_bool()) == Some(true)
            || cookie.get("expires").and_then(|v|v.as_f64()) == Some(-1.0) {
            cookie.remove("expires");
        }

        // sameSite arrives lowercase from several exporters and CDP wants
        // "Strict" | "Lax" | "None". A value it does not recognise fails the
        // whole batch, so an unrecognisable one is dropped instead.
        if let Some(same_site) = cookie.get("sameSite").and_then(|v| v.as_str()) {
            let normalised = match same_site.to_ascii_lowercase().as_str() {
                "strict" => Some("Strict"),
                "lax" => Some("Lax"),
                "none" | "no_restriction" => Some("None"),
                // Cookie-editor writes this for "not set", which is not a value.
                _ => None,
            };
            match normalised {
                Some(v) => {
                    cookie.insert("sameSite".into(), serde_json::json!(v));
                }
                None => {
                    cookie.remove("sameSite");
                }
            }
        }

        out.push(serde_json::Value::Object(cookie));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cookie_editor_export_becomes_something_cdp_accepts() {
        // The shape those extensions actually emit, unknown fields and all.
        let input = serde_json::json!([{
            "name": "sid",
            "value": "abc",
            "domain": ".example.com",
            "path": "/",
            "secure": true,
            "httpOnly": true,
            "sameSite": "no_restriction",
            "expirationDate": 1893456000.5,
            "hostOnly": false,
            "session": false,
            "storeId": "0",
            "id": 1
        }]);
        let out = prepare(input.as_array().unwrap()).unwrap();
        assert_eq!(out.len(), 1);
        let c = &out[0];
        assert_eq!(c["name"], "sid");
        assert_eq!(c["sameSite"], "None");
        assert_eq!(c["expires"], 1893456000.5);
        // Anything CDP does not know fails the WHOLE batch, so passing one
        // through would turn a working export from another tool into a total
        // failure rather than a partial one.
        for unknown in ["hostOnly", "session", "storeId", "id", "expirationDate"] {
            assert!(c.get(unknown).is_none(), "{unknown} should have been dropped");
        }
    }

    #[test]
    fn a_cdp_export_survives_a_round_trip_unchanged() {
        // Export then import must be the identity, or moving a profile between
        // machines quietly loses fields.
        let input = serde_json::json!([{
            "name": "sid", "value": "abc", "domain": ".example.com", "path": "/",
            "expires": 1893456000.0, "size": 12, "httpOnly": true, "secure": true,
            "session": false, "sameSite": "Lax", "priority": "Medium",
            "sameParty": false, "sourceScheme": "Secure", "sourcePort": 443
        }]);
        let out = prepare(input.as_array().unwrap()).unwrap();
        let c = &out[0];
        assert_eq!(c["sameSite"], "Lax");
        assert_eq!(c["sourcePort"], 443);
        assert_eq!(c["priority"], "Medium");
        // `size` is a read-only field CDP reports and refuses to be given.
        assert!(c.get("size").is_none());
    }

    #[test]
    fn a_line_with_nowhere_to_go_is_skipped_and_the_rest_import() {
        let input = serde_json::json!([
            { "name": "", "value": "x", "domain": "example.com" },
            { "name": "orphan", "value": "x" },
            { "name": "good", "value": "x", "domain": "example.com" },
            { "name": "by-url", "value": "x", "url": "https://example.com/" },
            "not an object",
        ]);
        let out = prepare(input.as_array().unwrap()).unwrap();
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0]["name"], "good");
        assert_eq!(out[1]["name"], "by-url");
    }

    #[tokio::test]
    async fn chromium_rejects_native_gecko_partitions_before_connecting() {
        let rows = serde_json::json!([{"name":"fixture","value":"keep","domain":"example.test",
            "partition":{"type":"storageKey","userContext":"other-context"}}]);
        let error = import("ws://127.0.0.1:0/fixture", rows.as_array().unwrap()).await.err().unwrap();
        assert_eq!(error.to_string(), "core.protocolUnsupported");
    }

    #[test]
    fn native_expiry_alias_keeps_persistence_without_inventing_it() {
        let rows = serde_json::json!([{"name":"fixture","value":"keep","domain":"example.test","expiry":1893456000}]);
        let prepared = prepare(rows.as_array().unwrap()).unwrap();
        assert_eq!(prepared[0]["expires"].as_f64(), Some(1893456000.0));
        assert!(prepared[0].get("expiry").is_none());
        let sessions = serde_json::json!([
            {"name":"explicit","value":"keep","domain":"example.test","session":true,"expiry":1893456000},
            {"name":"cdp","value":"keep","domain":"example.test","expires":-1}
        ]);
        assert!(prepare(sessions.as_array().unwrap()).unwrap().iter().all(|cookie|cookie.get("expires").is_none()));
    }

    #[tokio::test]
    async fn cdp_errors_do_not_echo_browser_messages_or_cookie_values() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/devtools/browser/fixture", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let Message::Text(request) = socket.next().await.unwrap().unwrap() else {
                panic!("expected a protocol request");
            };
            let request: serde_json::Value = serde_json::from_str(&request).unwrap();
            socket.send(Message::Text(serde_json::json!({
                "id": request["id"],
                "error": {"code": -32602, "message": "COOKIE_SECRET invalid cookie", "data": "COOKIE_SECRET"}
            }).to_string())).await.unwrap();
        });
        let mut client = Cdp::connect(&endpoint).await.unwrap();
        let error = client.call("Storage.setCookies", serde_json::json!({"cookies":[]})).await.unwrap_err();
        assert!(!format!("{error:#}").contains("COOKIE_SECRET"));
        assert_eq!(error.to_string(), "core.browserOperationFailed");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn cdp_network_reader_preserves_existing_large_command_responses() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/devtools/browser/fixture", listener.local_addr().unwrap());
        let size = 17 * 1024 * 1024;
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let Message::Text(request) = socket.next().await.unwrap().unwrap() else { panic!("expected command") };
            let request: serde_json::Value = serde_json::from_str(&request).unwrap();
            let encoded = serde_json::json!({
                "id":request["id"],"result":{"data":"A".repeat(size)}
            }).to_string();
            use tokio_tungstenite::tungstenite::protocol::frame::{Frame, coding::{Data,OpCode}};
            let middle = encoded.len()/2;
            socket.send(Message::Frame(Frame::message(encoded.as_bytes()[..middle].to_vec(),OpCode::Data(Data::Text),false))).await.unwrap();
            socket.send(Message::Frame(Frame::message(encoded.as_bytes()[middle..].to_vec(),OpCode::Data(Data::Continue),true))).await.unwrap();
        });
        let mut client = Cdp::connect(&endpoint).await.unwrap();
        let result = client.call("Page.captureScreenshot",serde_json::json!({})).await.unwrap();
        assert_eq!(result["data"].as_str().unwrap().len(),size,"Metadata sampling must not shrink unrelated CDP screenshot/Cookie response limits");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn cdp_refuses_an_endpoint_that_is_not_loopback() {
        // The endpoint comes from our own profile directory, so this can only
        // fire if something upstream started taking it from elsewhere — which
        // is exactly when handing over every cookie would matter.
        assert!(Cdp::connect("ws://evil.example.com:9222/devtools/browser/x")
            .await
            .is_err());
        assert!(Cdp::connect("wss://127.0.0.1.evil.com:9222/x").await.is_err());
        for endpoint in ["ws://[::2]:9222/x", "ws://[::1].evil.invalid:9222/x",
            "ws://127.0.0.1:9222@evil.invalid/x", "ws://user:PRIVATE@[::1]:9222/x",
            "ws://[::1]:9222/x#PRIVATE", "http://[::1]:9222/x"] {
            assert!(Cdp::connect(endpoint).await.is_err());
        }
    }

    #[tokio::test]
    async fn cdp_reads_the_actual_ipv6_loopback_browser() {
        let listener = tokio::net::TcpListener::bind("[::1]:0").await.unwrap();
        let endpoint = format!("ws://{}/devtools/browser/fixture", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let Message::Text(request) = socket.next().await.unwrap().unwrap() else {panic!("missing browser request")};
            let request: serde_json::Value = serde_json::from_str(&request).unwrap();
            assert_eq!(request["method"], "Browser.getVersion");
            socket.send(Message::text(serde_json::json!({"id":request["id"],"result":{"product":"fixture"}}).to_string())).await.unwrap();
        });
        let mut client = Cdp::connect(&endpoint).await.unwrap();
        assert_eq!(client.call("Browser.getVersion", serde_json::json!({})).await.unwrap()["product"], "fixture");
        server.await.unwrap();
    }
}
