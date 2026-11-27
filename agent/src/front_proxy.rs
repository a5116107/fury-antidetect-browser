// SPDX-License-Identifier: AGPL-3.0-or-later

//! This machine's first hop, never a property sent with a shared profile.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use crate::relay::{Credentials, Upstream};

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
        let endpoint_changed = self.kind != change.kind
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
            kind: change.kind,
            host,
            port: change.port,
            username,
            password,
        };
        config.validate()?;
        Ok(config)
    }

    pub fn upstream(&self) -> Result<Option<Upstream>> {
        if !self.enabled {
            return Ok(None);
        }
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
        serde_json::json!({
            "enabled": self.enabled, "kind": self.kind, "host": self.host,
            "port": self.port, "username": self.username, "has_password": !self.password.is_empty(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
