// SPDX-License-Identifier: AGPL-3.0-or-later
//! Strict input translation only; persistence stays in the native profile service.
use crate::store::{CredentialPatch, ProfileRelations, Proxy};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct Input {
    pub user_id: Option<String>,
    name: Option<String>,
    project_id: Option<String>,
    group_id: Option<String>,
    domain_name: Option<String>,
    username: Option<String>,
    password: Option<String>,
    email: Option<String>,
    #[serde(alias = "emailPassword")]
    email_password: Option<String>,
    #[serde(alias = "twofa")]
    fakey: Option<String>,
    user_proxy_config: Option<ProxyInput>,
    fingerprint_config: Option<FingerprintInput>,
    engine: Option<String>,
    chromium_runtime: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FingerprintInput {
    screen_resolution: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Port {
    Text(String),
    Number(u16),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProxyInput {
    proxy_soft: Option<String>,
    proxy_type: Option<String>,
    proxy_host: Option<String>,
    proxy_port: Option<Port>,
    proxy_user: Option<String>,
    proxy_password: Option<String>,
}
impl ProxyInput {
    fn no_proxy(&self) -> bool {
        self.proxy_soft.as_deref() == Some("no_proxy")
    }
    fn prepared(&self) -> Result<Option<Proxy>> {
        ensure!(
            self.proxy_soft
                .as_deref()
                .is_none_or(|s| matches!(s, "other" | "no_proxy")),
            "api.compatibilityInvalid"
        );
        if self.no_proxy() {
            ensure!(
                self.proxy_type.is_none()
                    && self.proxy_host.is_none()
                    && self.proxy_port.is_none()
                    && self.proxy_user.is_none()
                    && self.proxy_password.is_none(),
                "api.compatibilityInvalid"
            );
            return Ok(None);
        }
        let kind = self.proxy_type.as_deref().unwrap_or("http");
        ensure!(
            matches!(kind, "http" | "https" | "socks5"),
            "api.compatibilityInvalid"
        );
        let port = match &self.proxy_port {
            Some(Port::Number(port)) => *port,
            Some(Port::Text(port)) => port
                .parse::<u16>()
                .map_err(|_| anyhow::anyhow!("api.compatibilityInvalid"))?,
            None => anyhow::bail!("api.compatibilityInvalid"),
        };
        let host = self.proxy_host.as_deref().unwrap_or("").trim();
        ensure!(
            port > 0 && !host.is_empty() && host.len() <= 253,
            "api.compatibilityInvalid"
        );
        ensure!(
            self.proxy_password.as_deref().is_none_or(str::is_empty)
                || self.proxy_user.as_deref().is_some_and(|s| !s.is_empty()),
            "api.compatibilityInvalid"
        );
        let label = format!("{host}:{port}");
        let proxy = Proxy {
            id: String::new(),
            name: if label.len() <= 200 {
                label
            } else {
                format!("API proxy ({port})")
            },
            kind: kind.into(),
            host: host.into(),
            port,
            username: self.proxy_user.clone(),
            password: self.proxy_password.clone(),
            last_country: None,
            last_ip: None,
            last_timezone: None,
            last_location: None,
            rotate_url: None,
            checker_url: None,
        };
        fury_shared::proxy_list::parse_line(&proxy.url())
            .map_err(|_| anyhow::anyhow!("api.compatibilityInvalid"))?;
        Ok(Some(proxy))
    }
}

fn no_nulls(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Object(fields) => fields.values().all(no_nulls),
        _ => true,
    }
}
impl Input {
    pub fn parse(body: Value, create: bool) -> Result<Self> {
        ensure!(no_nulls(&body), "api.compatibilityInvalid");
        let input: Self = serde_json::from_value(body)
            .map_err(|_| anyhow::anyhow!("api.compatibilityInvalid"))?;
        ensure!(
            input.name.as_ref().is_none_or(|s| s.len() <= 200
                && !s.chars().any(char::is_control)
                && (create || !s.trim().is_empty())),
            "api.compatibilityInvalid"
        );
        for text in [&input.domain_name, &input.username, &input.email]
            .into_iter()
            .flatten()
        {
            ensure!(
                text.len() <= 2048 && !text.chars().any(char::is_control),
                "api.compatibilityInvalid"
            );
        }
        for text in [&input.password, &input.email_password, &input.fakey]
            .into_iter()
            .flatten()
        {
            ensure!(text.len() <= 16_384, "api.compatibilityInvalid");
        }
        if create {
            ensure!(input.user_id.is_none(), "api.createIdNotAllowed");
            ensure!(
                input.project_id.as_deref().is_none_or(super::valid_path_id)
                    && input
                        .group_id
                        .as_deref()
                        .is_none_or(|id| id.is_empty() || id == "0" || super::valid_path_id(id)),
                "api.compatibilityInvalid"
            );
            ensure!(
                input
                    .engine
                    .as_deref()
                    .is_none_or(|s| matches!(s, "chromium" | "firefox")),
                "api.compatibilityRuntimeUnsupported"
            );
            ensure!(
                input
                    .chromium_runtime
                    .as_deref()
                    .is_none_or(|s| s == "fury")
                    && !(input.chromium_runtime.is_some()
                        && input.engine.as_deref() == Some("firefox")),
                "api.compatibilityRuntimeUnsupported"
            );
            if let Some(screen) = input
                .fingerprint_config
                .as_ref()
                .and_then(|p| p.screen_resolution.as_deref())
            {
                let (w, h) = screen
                    .split_once('_')
                    .ok_or_else(|| anyhow::anyhow!("api.compatibilityInvalid"))?;
                ensure!(
                    w.parse::<u32>().is_ok_and(|n| n > 0) && h.parse::<u32>().is_ok_and(|n| n > 0),
                    "api.compatibilityInvalid"
                );
            }
        } else {
            ensure!(
                input.user_id.as_deref().is_some_and(super::valid_path_id),
                "api.profileIdRequired"
            );
            ensure!(
                input.project_id.is_none()
                    && input.group_id.is_none()
                    && input.engine.is_none()
                    && input.chromium_runtime.is_none()
                    && input.fingerprint_config.is_none(),
                "api.compatibilityInvalid"
            );
            ensure!(
                input.name.is_some()
                    || input.has_credentials()
                    || input.user_proxy_config.is_some(),
                "api.compatibilityInvalid"
            );
        }
        if let Some(proxy) = &input.user_proxy_config {
            proxy.prepared()?;
        }
        Ok(input)
    }
    fn has_credentials(&self) -> bool {
        self.domain_name.is_some()
            || self.username.is_some()
            || self.password.is_some()
            || self.email.is_some()
            || self.email_password.is_some()
            || self.fakey.is_some()
    }
    pub fn private_digest(&self) -> bool {
        self.has_credentials()
            || self
                .user_proxy_config
                .as_ref()
                .is_some_and(|p| p.proxy_user.is_some() || p.proxy_password.is_some())
    }
    pub fn scopes(&self) -> Vec<&'static str> {
        let mut required = vec!["profiles:write"];
        if self.has_credentials() {
            required.push("credentials:write");
        }
        if self.user_proxy_config.is_some() {
            required.push("proxies:write");
        }
        if self
            .group_id
            .as_deref()
            .is_some_and(|s| !s.is_empty() && s != "0")
        {
            required.push("profile-groups:write");
        }
        required
    }
    pub fn profile(&self) -> Result<Value> {
        let persona = fury_shared::catalogue::pick_weighted_on(
            rand::random(),
            fury_shared::catalogue::host_os(),
        );
        let mut overrides = fury_shared::overrides::MachineOverrides::default();
        if self.engine.as_deref() == Some("firefox") {
            overrides.core_version = Some(crate::gecko::ID.into());
        }
        if let Some(screen) = self
            .fingerprint_config
            .as_ref()
            .and_then(|f| f.screen_resolution.as_deref())
        {
            let (w, h) = screen
                .split_once('_')
                .ok_or_else(|| anyhow::anyhow!("api.compatibilityInvalid"))?;
            overrides.screen = Some(fury_shared::overrides::ScreenOverride {
                width: w.parse()?,
                height: h.parse()?,
                device_pixel_ratio: persona.screen.device_pixel_ratio,
            });
        }
        Ok(
            json!({"id":"","project_id":self.project_id,"name":self.name.as_deref().unwrap_or("").trim(),
            "notes":"","tags":[],"status":"","persona_id":persona.id,"fp_seed":0,
            "timezone":null,"languages":null,"blocklists":[],"start_urls":[],"last_opened_at":null,
            "overrides":overrides,"allow_no_proxy":self.user_proxy_config.as_ref().is_some_and(ProxyInput::no_proxy)}),
        )
    }
    pub fn patch_profile(&self, profile: &mut Value) {
        if let Some(name) = &self.name {
            profile["name"] = json!(name.trim());
        }
        if self
            .user_proxy_config
            .as_ref()
            .is_some_and(ProxyInput::no_proxy)
        {
            for field in ["proxy", "proxy_id", "proxy_pool_id"] {
                profile[field] = Value::Null;
            }
            profile["allow_no_proxy"] = json!(true);
        }
    }
    pub fn relations(&self) -> Result<ProfileRelations> {
        Ok(ProfileRelations {
            proxy: self
                .user_proxy_config
                .as_ref()
                .map(ProxyInput::prepared)
                .transpose()?
                .flatten(),
            group_id: self
                .group_id
                .clone()
                .filter(|id| !id.is_empty() && id != "0"),
            account: CredentialPatch {
                site: self.domain_name.clone(),
                username: self.username.clone(),
                password: self.password.clone(),
                totp: self.fakey.clone(),
            },
            email: CredentialPatch {
                username: self.email.clone(),
                password: self.email_password.clone(),
                ..Default::default()
            },
        })
    }
}
