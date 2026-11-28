// SPDX-License-Identifier: AGPL-3.0-or-later
use super::{error, Store};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::net::IpAddr;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub revision: String,
    pub dns_url: String,
    pub dns_expected: Vec<String>,
    pub ipv6_url: String,
    pub ipv6_expected: Vec<String>,
    pub stun_urls: Vec<String>,
    pub allow_http: bool,
}
pub(super) fn endpoint(raw: &str, allow_http: bool) -> Result<()> {
    ensure!(
        raw.len() <= 2048 && !raw.chars().any(char::is_control),
        "hc.endpoint"
    );
    let url = reqwest::Url::parse(&raw.replace("{nonce}", "fury-health-nonce"))
        .map_err(|_| error("hc.endpoint"))?;
    ensure!(
        matches!(url.scheme(), "https" | "http")
            && (url.scheme() == "https" || allow_http)
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.port().is_none_or(|p| p > 0),
        "hc.endpoint"
    );
    Ok(())
}
impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.revision.is_empty() || uuid::Uuid::parse_str(&self.revision).is_ok(),
            "hc.settingsInvalid"
        );
        for url in [&self.dns_url, &self.ipv6_url]
            .into_iter()
            .filter(|s| !s.is_empty())
        {
            endpoint(url, self.allow_http)?;
        }
        if !self.dns_url.is_empty() {
            let url = reqwest::Url::parse(&self.dns_url.replace("{nonce}", "fury-health-nonce"))?;
            let other = reqwest::Url::parse(&self.dns_url.replace("{nonce}", "fury-health-other"))?;
            ensure!(url.host_str() != other.host_str(), "hc.dnsNonce");
        }
        ensure!(
            self.dns_expected.len() <= 16
                && self.ipv6_expected.len() <= 16
                && self.stun_urls.len() <= 4,
            "hc.settingsLimit"
        );
        for ip in &self.dns_expected {
            ensure!(ip.parse::<IpAddr>().is_ok(), "hc.expectedIp");
        }
        for ip in &self.ipv6_expected {
            ensure!(ip.parse::<std::net::Ipv6Addr>().is_ok(), "hc.expectedIp");
        }
        for server in &self.stun_urls {
            ensure!(
                server.len() <= 253 && !server.chars().any(|c| c.is_control() || c.is_whitespace()),
                "hc.stun"
            );
            let address = server
                .strip_prefix("stun:")
                .or_else(|| server.strip_prefix("stuns:"))
                .ok_or_else(|| error("hc.stun"))?;
            let url =
                reqwest::Url::parse(&format!("http://{address}")).map_err(|_| error("hc.stun"))?;
            ensure!(
                url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
                    && url.path() == "/"
                    && url.port_or_known_default().is_some_and(|p| p > 0),
                "hc.stun"
            );
        }
        Ok(())
    }
}
pub async fn settings(store: &Store) -> Result<Settings> {
    let config = store
        .local_value("health_settings")
        .await?
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| error("hc.settingsInvalid"))?
        .unwrap_or_default();
    Settings::validate(&config).map_err(|_| error("hc.settingsInvalid"))?;
    Ok(config)
}
pub async fn save_settings(store: &Store, value: Value) -> Result<Value> {
    let mut config: Settings = serde_json::from_value(value).map_err(|_| error("hc.invalid"))?;
    config.validate().map_err(|_| error("hc.settingsInvalid"))?;
    if config.revision != settings(store).await?.revision {
        return Err(error("hc.settingsChanged"));
    }
    config.revision = uuid::Uuid::now_v7().to_string();
    let value = serde_json::to_value(config)?;
    store
        .save_local_value("health_settings", Some(&value))
        .await?;
    Ok(value)
}
