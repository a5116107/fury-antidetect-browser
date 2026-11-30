// SPDX-License-Identifier: AGPL-3.0-or-later
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Creating,
    Stopped,
    Starting,
    Running,
    Stopping,
    NeedsRecovery,
    Error,
}
impl State {
    pub fn active(&self) -> bool {
        matches!(
            self,
            Self::Creating | Self::Starting | Self::Running | Self::Stopping
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub node: crate::device_host::Config,
    pub ram_mib: u32,
    pub cores: u8,
    pub width: u16,
    pub height: u16,
    pub density: u16,
    pub proxy_id: Option<String>,
    pub pool_id: Option<String>,
    pub dns_url: String,
    #[serde(default)]
    pub dns_ca_pem: Option<String>,
    pub state: State,
    pub generation: String,
    pub revision: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_error: Option<String>,
}
impl Device {
    pub fn validate(&self) -> Result<()> {
        uuid::Uuid::parse_str(&self.id).map_err(|_| anyhow::anyhow!("device.invalid"))?;
        self.node.validate()?;
        ensure!(
            !self.name.trim().is_empty()
                && self.name.chars().count() <= 80
                && !self.name.chars().any(char::is_control),
            "device.invalid"
        );
        ensure!(
            [2048, 3072, 4096].contains(&self.ram_mib)
                && (1..=4).contains(&self.cores)
                && [(720, 1280, 320), (1080, 1920, 420), (1280, 720, 320)].contains(&(
                    self.width,
                    self.height,
                    self.density
                )),
            "device.invalid"
        );
        ensure!(
            self.proxy_id
                .as_deref()
                .filter(|id| !id.is_empty())
                .is_some()
                ^ self
                    .pool_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .is_some(),
            "device.proxyRequired"
        );
        for id in self.proxy_id.iter().chain(self.pool_id.iter()) {
            uuid::Uuid::parse_str(id).map_err(|_| anyhow::anyhow!("device.invalid"))?;
        }
        let dns =
            reqwest::Url::parse(&self.dns_url).map_err(|_| anyhow::anyhow!("device.dnsInvalid"))?;
        ensure!(
            dns.scheme() == "https"
                && dns.host_str().is_some()
                && dns.username().is_empty()
                && dns.password().is_none()
                && dns.fragment().is_none()
                && dns.as_str().len() <= 4096,
            "device.dnsInvalid"
        );
        if let Some(pem) = &self.dns_ca_pem {
            ensure!(
                pem.len() <= 65536 && reqwest::Certificate::from_pem(pem.as_bytes()).is_ok(),
                "device.dnsInvalid"
            );
        }
        Ok(())
    }
    pub fn begin(&mut self, generation: String) -> Result<()> {
        ensure!(
            matches!(self.state, State::Stopped | State::Error),
            "device.recoveryRequired"
        );
        self.state = State::Starting;
        self.generation = generation;
        self.last_error = None;
        self.changed();
        Ok(())
    }
    pub fn mark(&mut self, generation: &str, state: State, error: Option<String>) -> bool {
        if self.generation != generation {
            return false;
        }
        self.state = state;
        self.last_error = error;
        self.changed();
        true
    }
    pub fn recover_after_restart(&mut self) {
        if self.state.active() {
            self.state = State::NeedsRecovery;
            self.last_error = Some("device.interrupted".into());
            self.changed();
        }
    }
    pub fn changed(&mut self) {
        self.revision = uuid::Uuid::now_v7().to_string();
        self.updated_at = time::OffsetDateTime::now_utc().unix_timestamp();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Launch {
    pub id: String,
    pub generation: String,
    pub sdk_root: String,
    pub data_root: String,
    pub ram_mib: u32,
    pub cores: u8,
    pub width: u16,
    pub height: u16,
    pub density: u16,
    pub mode: Mode,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Prepare,
    Run,
    Recover,
    Delete,
}
impl Launch {
    pub fn validate(&self) -> Result<()> {
        uuid::Uuid::parse_str(&self.id).map_err(|_| anyhow::anyhow!("device.invalid"))?;
        uuid::Uuid::parse_str(&self.generation).map_err(|_| anyhow::anyhow!("device.invalid"))?;
        for path in [&self.sdk_root, &self.data_root] {
            ensure!(
                path.starts_with('/')
                    && path.len() <= 4096
                    && !path.chars().any(char::is_control)
                    && !path.split('/').any(|p| p == ".."),
                "device.invalid"
            );
        }
        ensure!(
            [2048, 3072, 4096].contains(&self.ram_mib)
                && (1..=4).contains(&self.cores)
                && [(720, 1280, 320), (1080, 1920, 420), (1280, 720, 320)].contains(&(
                    self.width,
                    self.height,
                    self.density
                )),
            "device.invalid"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Status,
    Screenshot,
    Tap {
        x: u16,
        y: u16,
    },
    Swipe {
        x1: u16,
        y1: u16,
        x2: u16,
        y2: u16,
        duration: u16,
    },
    Key {
        key: Key,
    },
    Rotate {
        landscape: bool,
    },
    Text {
        text: String,
    },
    InstallBegin {
        size: u64,
        sha256: String,
    },
    InstallChunk {
        data: String,
    },
    InstallFinish,
    InstallCancel,
    Stop,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Back,
    Home,
    Recent,
    Enter,
    Delete,
    Power,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn device() -> Device {
        Device {
            id: uuid::Uuid::now_v7().to_string(),
            name: "Device".into(),
            node: Default::default(),
            ram_mib: 3072,
            cores: 2,
            width: 720,
            height: 1280,
            density: 320,
            proxy_id: Some(uuid::Uuid::now_v7().to_string()),
            pool_id: None,
            dns_url: "https://dns.invalid/query".into(),
            dns_ca_pem: None,
            state: State::Stopped,
            generation: String::new(),
            revision: String::new(),
            created_at: 0,
            updated_at: 0,
            last_error: None,
        }
    }
    #[test]
    fn rejects_implicit_routes_bad_resources_and_dns() {
        let mut d = device();
        assert!(d.validate().is_ok());
        d.proxy_id = None;
        assert!(d.validate().is_err());
        d.proxy_id = Some(uuid::Uuid::now_v7().to_string());
        d.pool_id = d.proxy_id.clone();
        assert!(d.validate().is_err());
        d.pool_id = None;
        d.dns_url = "http://dns.invalid".into();
        assert!(d.validate().is_err());
        d.dns_url = "https://dns.invalid".into();
        d.ram_mib = 65536;
        assert!(d.validate().is_err());
    }
    #[test]
    fn restart_and_generation_fences_preserve_real_state() {
        let mut d = device();
        d.begin("first".into()).unwrap();
        d.recover_after_restart();
        assert_eq!(d.state, State::NeedsRecovery);
        assert!(d.begin("second".into()).is_err());
        assert!(d.mark("first", State::Stopped, None));
        d.begin("second".into()).unwrap();
        assert!(!d.mark("first", State::Error, None));
        assert_eq!(d.state, State::Starting);
        assert!(d.mark("second", State::Running, None));
    }
    #[test]
    fn actions_never_accept_arbitrary_commands() {
        assert!(serde_json::from_value::<Action>(
            serde_json::json!({"action":"shell","command":"id"})
        )
        .is_err());
        assert!(serde_json::from_value::<Action>(
            serde_json::json!({"action":"key","key":"back","command":"id"})
        )
        .is_err());
    }
}
