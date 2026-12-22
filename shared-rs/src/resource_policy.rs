// SPDX-License-Identifier: AGPL-3.0-or-later
//! Resource-saving settings, not fingerprint data or a content-security boundary.
use serde::{Deserialize, Serialize};

pub const INVALID: &str = "core.mediaPolicyInvalid";
pub const UNSUPPORTED: &str = "core.mediaPolicyUnsupported";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "serde_json::Value")]
pub struct ResourcePolicy {
    #[serde(default)]
    pub block_images: bool,
    #[serde(default)]
    pub block_video: bool,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
}

impl ResourcePolicy {
    pub fn enabled(&self) -> bool {
        self.block_images || self.block_video
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.allowed_origins.len() > 100
            || self.allowed_origins.iter().any(|value| {
                value.len() > 2048
                    || value.contains('*')
                    || url::Url::parse(value).map_or(true, |url| {
                        !matches!(url.scheme(), "http" | "https")
                            || url.origin().ascii_serialization() != *value
                    })
            })
        {
            Err(INVALID)
        } else {
            Ok(())
        }
    }

    /// The adapter also checks raw config: callers need not have a profile row.
    pub fn from_config(config: &serde_json::Value) -> Result<Self, &'static str> {
        let policy = match config
            .get("resourcePolicy")
            .filter(|value| !value.is_null())
        {
            Some(value) => serde_json::from_value(value.clone()).map_err(|_| INVALID)?,
            None => Self::default(),
        };
        policy.validate()?;
        Ok(policy)
    }
}

impl TryFrom<serde_json::Value> for ResourcePolicy {
    type Error = &'static str;

    fn try_from(value: serde_json::Value) -> Result<Self, Self::Error> {
        // Serde's derived struct visitor also accepts a sequence. Public policy
        // is an object; [] must not silently become the unrestricted default.
        let serde_json::Value::Object(mut fields) = value else {
            return Err(INVALID);
        };
        let block_images = fields
            .remove("block_images")
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| INVALID)?
            .unwrap_or(false);
        let block_video = fields
            .remove("block_video")
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| INVALID)?
            .unwrap_or(false);
        let allowed_origins = fields
            .remove("allowed_origins")
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| INVALID)?
            .unwrap_or_default();
        if !fields.is_empty() {
            return Err(INVALID);
        }
        let policy = Self {
            block_images,
            block_video,
            allowed_origins,
        };
        policy.validate()?;
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn origins_are_exact_canonical_http_origins_without_silent_rewriting() {
        for allowed in [
            "http://example.test",
            "https://example.test",
            "https://example.test:8443",
            "http://127.0.0.1:8123",
            "https://[::1]:8443",
            "https://xn--bcher-kva.test",
        ] {
            let policy = ResourcePolicy {
                allowed_origins: vec![allowed.into()],
                ..Default::default()
            };
            assert_eq!(policy.validate(), Ok(()), "{allowed}");
        }
        for invalid in [
            "",
            "null",
            "https://*.example.test",
            "https://EXAMPLE.test",
            "https://example.test/",
            "https://example.test:443",
            "https://example.test?x",
            "https://example.test#x",
            "https://user:pass@example.test",
            "https://bücher.test",
            "http://127.1",
            "file://host",
            " https://example.test",
            "https://example.test\n",
            "https://example.test\0suffix",
        ] {
            let policy = ResourcePolicy {
                allowed_origins: vec!["https://example.test".into(), invalid.into()],
                ..Default::default()
            };
            assert_eq!(policy.validate(), Err(INVALID), "{invalid:?}");
        }
        let mut policy = ResourcePolicy {
            allowed_origins: vec!["https://example.test".into(); 100],
            ..Default::default()
        };
        assert!(policy.validate().is_ok());
        policy.allowed_origins.push("https://example.test".into());
        assert_eq!(policy.validate(), Err(INVALID));
        policy.allowed_origins = vec!["x".repeat(2049)];
        assert_eq!(policy.validate(), Err(INVALID));
    }

    #[test]
    fn raw_config_is_strict_and_default_is_off() {
        for config in [
            json!({}),
            json!({"resourcePolicy": null}),
            json!({"resourcePolicy": {}}),
        ] {
            assert!(!ResourcePolicy::from_config(&config).unwrap().enabled());
        }
        for value in [
            json!(false),
            json!([]),
            json!({"block_video": "false"}),
            json!({"block_images": null}),
            json!({"allowed_origins": null}),
            json!({"allowed_origins": [7]}),
            json!({"blockVideo": true}),
        ] {
            assert_eq!(
                ResourcePolicy::from_config(&json!({"resourcePolicy": value})),
                Err(INVALID)
            );
        }
        let policy =
            ResourcePolicy::from_config(&json!({"resourcePolicy": {"block_video": true}})).unwrap();
        assert!(policy.enabled());
        assert!(!policy.block_images);
    }
}
