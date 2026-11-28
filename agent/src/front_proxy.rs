// SPDX-License-Identifier: AGPL-3.0-or-later

//! This machine's first hop, never a property sent with a shared profile.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use crate::relay::{Credentials, Upstream};

fn follow_error(code: &'static str) -> anyhow::Error {
    crate::ipc::Coded { code, message: code.into() }.into()
}

/// Only normalized, credential-free candidates cross the IPC boundary.
pub fn system_settings() -> serde_json::Value {
    #[cfg(windows)]
    {
        match fury_platform::system_proxy::read() {
            Ok(settings) => system_candidates(settings.enabled, &settings.server, settings.has_pac),
            Err(_) => serde_json::json!({ "status": "unavailable", "candidates": [], "has_pac": false }),
        }
    }
    #[cfg(not(windows))]
    serde_json::json!({ "status": "unsupported", "candidates": [], "has_pac": false })
}

#[cfg_attr(not(windows), allow(dead_code))]
fn system_candidates(enabled: bool, raw: &str, has_pac: bool) -> serde_json::Value {
    use serde_json::json;
    if !enabled {
        return json!({ "status": if has_pac { "pac" } else { "off" }, "candidates": [], "has_pac": has_pac });
    }
    if raw.len() > 8192 || raw.chars().any(char::is_control) {
        return json!({ "status": "invalid", "candidates": [], "has_pac": has_pac });
    }
    let mut candidates = Vec::new();
    let mut skipped = false;
    for entry in raw.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let (purpose, address) = match entry.split_once('=') {
            Some((purpose, address)) => (purpose.trim().to_ascii_lowercase(), address.trim()),
            None => (String::new(), entry),
        };
        // WinINET's `socks=` does not assert SOCKS5. An explicit scheme does.
        if !matches!(purpose.as_str(), "" | "http" | "https" | "socks")
            || (purpose == "socks" && !address.to_ascii_lowercase().starts_with("socks5"))
        {
            skipped = true;
            continue;
        }
        let Ok(parsed) = fury_shared::proxy_list::parse_line(address) else {
            skipped = true;
            continue;
        };
        if !matches!(parsed.scheme.as_str(), "http" | "socks5")
            || parsed.username.is_some() || parsed.password.is_some() || parsed.rotate_url.is_some()
        {
            skipped = true;
            continue;
        }
        let config = Config { kind: parsed.scheme, host: parsed.host, port: parsed.port, ..Default::default() };
        if config.validate().is_err() {
            skipped = true;
            continue;
        }
        let candidate = json!({ "kind": config.kind, "host": config.host, "port": config.port });
        if !candidates.contains(&candidate) { candidates.push(candidate); }
    }
    json!({ "status": if candidates.is_empty() { if has_pac { "pac" } else { "invalid" } } else { "ready" },
        "candidates": candidates, "has_pac": has_pac, "some_skipped": skipped })
}

/// Test the draft without saving it. A checker HTTP error is not a failed hop.
pub async fn test(config: &Config) -> Result<serde_json::Value> {
    use serde_json::json;
    use std::time::{Duration, Instant};
    let route = config.route(Upstream::Direct)?;
    ensure!(config.enabled, "Enable the front proxy before testing it");
    let started = Instant::now();
    let limited = |status: u16, code: &str| json!({ "ok": false, "proxy_ok": true,
        "checker_status": status, "error_code": code, "ip": null, "country": null });
    let operation = async {
        let via = crate::relay::via(route, Duration::from_secs(6)).await?;
        let checker = crate::geoip::checker(None);
        let mut answer = via.client().get(&checker.endpoint).send().await?;
        if let Some(code) = via.observation().code {
            return Ok::<_, anyhow::Error>(json!({ "ok": false, "proxy_ok": false,
                "error_code": if matches!(code, "socksAuth" | "socksNoLogin") { "authenticationFailed" } else { "connectionFailed" },
                "ip": null, "country": null }));
        }
        let status = answer.status().as_u16();
        if !answer.status().is_success() { return Ok::<_, anyhow::Error>(limited(status, "checkerLimited")); }
        if answer.content_length().is_some_and(|len| len > 64 * 1024) {
            return Ok(limited(status, "responseTooLarge"));
        }
        let mut body = Vec::new();
        loop {
            match answer.chunk().await {
                Ok(Some(chunk)) if body.len() + chunk.len() <= 64 * 1024 => body.extend_from_slice(&chunk),
                Ok(Some(_)) => return Ok(limited(status, "responseTooLarge")),
                Ok(None) => break,
                Err(_) => return Ok(limited(status, "responseInterrupted")),
            }
        }
        match crate::geoip::exit_ip(status, &String::from_utf8_lossy(&body)) {
            Ok((data, ip)) => {
                let country = data.get("country").and_then(|v| v.as_str())
                    .filter(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_alphabetic()));
                Ok(json!({ "ok": true, "proxy_ok": true, "checker_status": status, "ip": ip, "country": country }))
            }
            Err(_) => Ok(limited(status, "noIp")),
        }
    };
    let mut result = match tokio::time::timeout(Duration::from_secs(6), operation).await {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => {
            // The client's own deadline can fire just before the enclosing one.
            // Both are a timeout, not an unrelated listener failure.
            let timed_out = error.downcast_ref::<reqwest::Error>().is_some_and(|e| e.is_timeout());
            json!({ "ok": false, "proxy_ok": false, "error_code": if timed_out { "timedOut" } else { "connectionFailed" }, "ip": null, "country": null })
        }
        Err(_) => json!({ "ok": false, "proxy_ok": false, "error_code": "timedOut", "ip": null, "country": null }),
    };
    result["ms"] = json!(started.elapsed().as_millis() as u64);
    Ok(result)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    pub follow_system: bool,
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            follow_system: false,
            kind: "http".into(),
            host: "127.0.0.1".into(),
            port: 10808,
            username: String::new(),
            password: String::new(),
        }
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrontProxy")
            .field("enabled", &self.enabled)
            .field("follow_system", &self.follow_system)
            .field("kind", &self.kind)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("credentials", &self.has_credentials())
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub enabled: bool,
    #[serde(default)]
    pub follow_system: bool,
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    #[serde(default)]
    pub clear_auth: bool,
}

impl Config {
    pub fn has_credentials(&self) -> bool {
        !self.username.is_empty() || !self.password.is_empty()
    }

    pub fn validate(&self) -> Result<()> {
        if self.follow_system && self.has_credentials() { return Err(follow_error("fp.follow.clearAuthRequired")); }
        ensure!(
            matches!(self.kind.as_str(), "http" | "socks5"),
            "Front proxy protocol must be HTTP or SOCKS5"
        );
        ensure!(
            self.port > 0,
            "Front proxy port must be between 1 and 65535"
        );
        ensure!(
            !self.host.is_empty()
                && self.host.len() <= 253
                && !self
                    .host
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control() || "/\\@?#".contains(c)),
            "Enter only the front proxy hostname or IP, without a URL or credentials"
        );
        let host = self.host.trim_start_matches('[').trim_end_matches(']');
        let authority = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        let url = reqwest::Url::parse(&format!("http://{authority}:{}", self.port))
            .map_err(|_| anyhow::anyhow!("Invalid front proxy hostname or IP"))?;
        ensure!(
            url.host_str().is_some() && url.port_or_known_default() == Some(self.port),
            "Invalid front proxy address"
        );
        ensure!(
            !self
                .username
                .chars()
                .chain(self.password.chars())
                .any(char::is_control),
            "Front proxy credentials must not contain control characters"
        );
        ensure!(
            self.username.len() <= 255 && self.password.len() <= 255,
            "Front proxy credentials exceed 255 bytes"
        );
        ensure!(
            self.password.is_empty() || !self.username.is_empty(),
            "A front proxy password requires a username"
        );
        Ok(())
    }

    pub fn updated(&self, change: Update) -> Result<Self> {
        let host = change
            .host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        let endpoint_changed = self.follow_system != change.follow_system || self.kind != change.kind
            || !self.host.eq_ignore_ascii_case(&host)
            || self.port != change.port;
        ensure!(
            !endpoint_changed
                || !self.has_credentials()
                || change.clear_auth
                || (change.username.is_some() && change.password.is_some()),
            "A new front proxy endpoint requires new credentials or Clear saved authentication"
        );
        let (username, password) = if change.clear_auth {
            (String::new(), String::new())
        } else {
            (
                change.username.unwrap_or_else(|| self.username.clone()),
                change.password.unwrap_or_else(|| self.password.clone()),
            )
        };
        let config = Self {
            enabled: change.enabled,
            follow_system: change.follow_system,
            kind: change.kind,
            host,
            port: change.port,
            username,
            password,
        };
        config.validate()?;
        Ok(config)
    }

    /// Resolve once at the operation boundary. The returned value never reads
    /// system settings again, so retries and running relays keep their route.
    pub fn resolved(&self) -> Result<Self> {
        if !self.follow_system || !self.enabled {
            let mut pinned = self.clone();
            pinned.follow_system = false;
            pinned.validate()?;
            return Ok(pinned);
        }
        self.resolved_from(&system_settings())
    }

    fn resolved_from(&self, system: &serde_json::Value) -> Result<Self> {
        self.validate()?;
        let mut pinned = self.clone();
        pinned.follow_system = false;
        if !self.enabled || !self.follow_system { return Ok(pinned); }
        if system["has_pac"].as_bool().unwrap_or(true) { return Err(follow_error("fp.follow.pac")); }
        let status = system["status"].as_str().unwrap_or("unavailable");
        if status != "ready" { return Err(follow_error(match status {
            "off" => "fp.follow.off", "unsupported" => "fp.follow.unsupported",
            "invalid" => "fp.follow.invalid", _ => "fp.follow.unavailable",
        })); }
        if system["some_skipped"].as_bool().unwrap_or(false) { return Err(follow_error("fp.follow.ambiguous")); }
        let candidates = system["candidates"].as_array().ok_or_else(|| follow_error("fp.follow.invalid"))?;
        if candidates.len() != 1 { return Err(follow_error("fp.follow.ambiguous")); }
        let candidate = &candidates[0];
        pinned.kind = candidate["kind"].as_str().unwrap_or("").into();
        pinned.host = candidate["host"].as_str().unwrap_or("").into();
        pinned.port = candidate["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0);
        pinned.username.clear();
        pinned.password.clear();
        pinned.validate()?;
        Ok(pinned)
    }

    pub fn upstream(&self) -> Result<Option<Upstream>> {
        if !self.enabled {
            return Ok(None);
        }
        if self.follow_system { return self.resolved()?.upstream(); }
        self.validate()?;
        let auth = self.has_credentials().then(|| Credentials {
            username: self.username.clone(),
            password: self.password.clone(),
        });
        Ok(Some(match self.kind.as_str() {
            "http" => Upstream::Http {
                host: self.host.clone(),
                port: self.port,
                auth,
                tls: false,
            },
            "socks5" => Upstream::Socks5 {
                host: self.host.clone(),
                port: self.port,
                auth,
            },
            _ => unreachable!("validated protocol"),
        }))
    }

    pub fn route(&self, exit: Upstream) -> Result<Upstream> {
        exit.with_front(self.upstream()?)
    }

    pub fn view(&self) -> serde_json::Value {
        let mut view = serde_json::json!({
            "enabled": self.enabled, "kind": self.kind, "host": self.host,
            "port": self.port, "username": self.username, "has_password": !self.password.is_empty(),
            "follow_system": self.follow_system,
        });
        if self.follow_system {
            let system = system_settings();
            view["system"] = system.clone();
            match self.resolved_from(&system) {
                Ok(pinned) if self.enabled => {
                    view["effective"] = serde_json::json!({ "kind": pinned.kind, "host": pinned.host, "port": pinned.port });
                }
                Err(error) => { view["system_error"] = serde_json::json!(error.to_string()); }
                _ => {},
            }
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_system_pins_a_single_endpoint_and_blocks_ambiguous_or_disabled_routes() {
        let following = Config { enabled: true, follow_system: true, ..Default::default() };
        let first = following.resolved_from(&system_candidates(true, "127.0.0.1:10808", false)).unwrap();
        let second = following.resolved_from(&system_candidates(true, "socks5://127.0.0.1:10809", false)).unwrap();
        assert!(!first.follow_system && !second.follow_system);
        assert_eq!((first.kind.as_str(), first.port), ("http", 10808));
        assert_eq!((second.kind.as_str(), second.port), ("socks5", 10809));
        assert_eq!(first.port, 10808, "An existing snapshot stays pinned");
        assert!(!first.has_credentials());
        assert_eq!(following.resolved_from(&system_candidates(true, "http=127.0.0.1:10808;https=127.0.0.1:10808", false)).unwrap().port, 10808);
        for system in [
            system_candidates(false, "127.0.0.1:10808", false),
            system_candidates(true, "127.0.0.1:10808", true),
            system_candidates(true, "http=127.0.0.1:10808;https=127.0.0.1:10809", false),
            system_candidates(true, "http=127.0.0.1:10808;socks=127.0.0.1:10809", false),
            system_candidates(true, "user:secret@127.0.0.1:10808", false),
            serde_json::json!({"status":"unavailable", "has_pac":false}),
        ] {
            let error = following.resolved_from(&system).unwrap_err().to_string();
            assert!(error.starts_with("fp.follow."));
            assert!(!error.contains("secret"));
        }
        let old: Config = serde_json::from_value(serde_json::json!({"enabled":true,"host":"localhost","port":10808})).unwrap();
        assert!(!old.follow_system);
        assert!(old.resolved_from(&serde_json::Value::Null).is_ok());
        assert!(Config { username: "private-user".into(), ..following }.validate().is_err());
    }

    #[tokio::test]
    async fn followed_snapshots_keep_running_relays_on_the_original_entry() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        struct Endpoint { port: u16, task: tokio::task::JoinHandle<()> }
        impl Drop for Endpoint { fn drop(&mut self) { self.task.abort(); } }
        async fn endpoint(ip: &'static str) -> Endpoint {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let task = tokio::spawn(async move {
                loop {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    for connect in [true, false] {
                        let mut header = Vec::new();
                        while !header.ends_with(b"\r\n\r\n") {
                            assert!(header.len() < 8192);
                            header.push(stream.read_u8().await.unwrap());
                        }
                        let header = String::from_utf8(header).unwrap();
                        assert!(!header.to_ascii_lowercase().contains("proxy-authorization"));
                        if connect {
                            assert!(header.starts_with("CONNECT target.invalid:80 "));
                            stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await.unwrap();
                        } else {
                            assert!(header.starts_with("GET /"));
                            let body = format!("{{\"ip\":\"{ip}\"}}");
                            stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
                            stream.shutdown().await.unwrap();
                            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), tokio::io::copy(&mut stream, &mut tokio::io::sink())).await;
                        }
                    }
                }
            });
            Endpoint { port, task }
        }
        let first = endpoint("198.51.100.1").await;
        let second = endpoint("198.51.100.2").await;
        let following = Config { enabled: true, follow_system: true, ..Default::default() };
        let old = following.resolved_from(&system_candidates(true, &format!("127.0.0.1:{}", first.port), false)).unwrap();
        let new = following.resolved_from(&system_candidates(true, &format!("127.0.0.1:{}", second.port), false)).unwrap();
        assert_ne!(crate::proxy_import::front_signature(&old), crate::proxy_import::front_signature(&new));
        for (snapshot, expected) in [(&old,"198.51.100.1"),(&new,"198.51.100.2"),(&old,"198.51.100.1")] {
            let via = crate::relay::via(snapshot.route(Upstream::Direct).unwrap(), std::time::Duration::from_secs(2)).await.unwrap();
            let response: serde_json::Value = via.client().get("http://target.invalid/").send().await.unwrap().json().await.unwrap();
            assert_eq!(response["ip"], expected);
        }
        assert!(following.resolved_from(&system_candidates(false, "", false)).is_err());
    }

    #[test]
    fn system_proxy_discovery_handles_fixed_per_destination_and_ipv6() {
        let single = system_candidates(true, "127.0.0.1:10809", false);
        assert_eq!(single["status"], "ready");
        assert_eq!(single["candidates"][0], serde_json::json!({"kind":"http","host":"127.0.0.1","port":10809}));
        let duplicated = system_candidates(true, "http=127.0.0.1:10809;https=127.0.0.1:10809", false);
        assert_eq!(duplicated["candidates"].as_array().unwrap().len(), 1);
        let multiple = system_candidates(true, "http=127.0.0.1:8080; https=[::1]:8081;socks=socks5://localhost:1080", true);
        assert_eq!(multiple["candidates"].as_array().unwrap().len(), 3);
        assert_eq!(multiple["candidates"][1]["kind"], "http", "HTTPS purpose is not a TLS-to-proxy scheme");
        assert_eq!(multiple["candidates"][2]["kind"], "socks5");
        assert_eq!(multiple["has_pac"], true);
    }

    #[test]
    fn system_proxy_discovery_never_uses_disabled_stale_values_or_pac() {
        let off = system_candidates(false, "stale.example:8080", false);
        assert_eq!(off["status"], "off");
        assert_eq!(off["candidates"], serde_json::json!([]));
        assert_eq!(system_candidates(false, "stale.example:8080", true)["status"], "pac");
        assert_eq!(system_candidates(true, "", true)["status"], "pac");
    }

    #[test]
    fn system_proxy_discovery_rejects_secrets_ambiguity_and_bad_input() {
        for raw in ["http://USER:SECRET@host:80", "socks=host:1080", "socks4://host:1080", "https://host:443",
            "host:0", "host:65536", "host:80\r\nSECRET", "ftp=host:21", "http=host:80/PATH_SECRET"] {
            let result = system_candidates(true, raw, false);
            assert_eq!(result["status"], "invalid", "rejected system setting must not be guessed");
            assert!(!result.to_string().contains("SECRET"));
        }
        assert_eq!(system_candidates(true, &"a".repeat(8193), false)["status"], "invalid");
        let mixed = system_candidates(true, "http=localhost:80;socks=host:1080", false);
        assert_eq!(mixed["status"], "ready");
        assert_eq!(mixed["some_skipped"], true);
    }

    #[test]
    fn front_proxy_validation_and_redaction() {
        let c = Config {
            enabled: true,
            username: "FRONT_USER_SECRET".into(),
            password: "FRONT_PASSWORD_SECRET".into(),
            ..Default::default()
        };
        c.validate().unwrap();
        assert!(!format!("{c:?}").contains("SECRET"));
        assert!(!c.view().to_string().contains("FRONT_PASSWORD_SECRET"));
        for host in [
            "",
            "http://localhost",
            "host/path",
            "user@host",
            "host\r\nX: y",
            "host name",
        ] {
            assert!(
                Config {
                    host: host.into(),
                    ..c.clone()
                }
                .validate()
                .is_err(),
                "{host:?}"
            );
        }
        for host in ["127.0.0.1", "localhost", "proxy.example", "::1"] {
            Config {
                host: host.into(),
                ..c.clone()
            }
            .validate()
            .unwrap();
        }
        assert!(Config {
            port: 0,
            ..c.clone()
        }
        .validate()
        .is_err());
        assert!(Config {
            kind: "direct".into(),
            ..c
        }
        .validate()
        .is_err());
    }

    #[test]
    fn front_proxy_password_is_preserved_only_for_the_same_endpoint() {
        let c = Config {
            username: "user".into(),
            password: "secret".into(),
            ..Default::default()
        };
        let change = |host: &str, clear_auth| Update {
            enabled: true,
            follow_system: false,
            kind: "http".into(),
            host: host.into(),
            port: 10808,
            username: None,
            password: None,
            clear_auth,
        };
        assert_eq!(
            c.updated(change("127.0.0.1", false)).unwrap().password,
            "secret"
        );
        assert!(c.updated(change("other.example", false)).is_err());
        assert!(!c
            .updated(change("other.example", true))
            .unwrap()
            .has_credentials());
    }
}
