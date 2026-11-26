// SPDX-License-Identifier: AGPL-3.0-or-later

//! This machine's first hop, never a property sent with a shared profile.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use crate::relay::{Credentials, Upstream};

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
