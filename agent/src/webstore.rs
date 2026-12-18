// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Chrome Web Store CRX and Mozilla Add-ons XPI downloads through the target
//! profile's original relay. Both use bounded responses and keep one route.
//!
//! The update endpoint hands out the current package for any id. What matters
//! here is not the URL but the route: the download goes **through the proxy
//! of the profile it is being installed into**, so Google sees the exit that
//! profile always shows it, and never the operator's own address beside an
//! extension id that says what the operator is up to. That was the objection
//! in `install_core.rs` to fetching anything automatically, and the decision
//! recorded in docs/12 (B, 12.09.2026) is this compromise: fetch, but only
//! along the profile's own path. A profile with no proxy fetches directly,
//! because directly *is* its path.
//!
//! What comes back is checked, not trusted: `ext::parse` recovers the signing
//! key and derives the id from it, and the caller refuses a package whose key
//! does not derive the id that was asked for. The endpoint is Google's, over
//! TLS, but the check costs nothing and is what "installed by id" means.
//! AMO binds its public metadata to the original archive's ID/version/hash/size;
//! Firefox's permanent installer remains responsible for signature verification.

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;

/// A package larger than this is not an extension somebody would put in a
/// profile; it is a mistake or a redirect to somewhere else.
const MAX_BYTES: usize = 128 * 1024 * 1024;

/// The same request Chromium makes when it installs from the store.
pub fn crx_url(id: &str) -> String {
    format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion={}&acceptformat=crx3&x=id%3D{id}%26uc",
        crate::CHROME_FULL_VERSION
    )
}

/// Download the package for `id`, through `proxy_url` when there is one.
pub async fn fetch(
    id: &str,
    proxy_url: Option<&str>,
    front: Option<crate::relay::Upstream>,
) -> Result<Vec<u8>> {
    if !fury_shared::extensions::is_id(id) {
        bail!("{id:?} is not an extension id");
    }
    let client = StoreClient::new(proxy_url, front, false).await?;
    let bytes = client.get(&crx_url(id), MAX_BYTES).await?;
    if bytes.len() < 16 || &bytes[..4] != b"Cr24" {
        bail!("the Web Store did not return a CRX for {id}");
    }
    Ok(bytes)
}

/// A single route and relay cover metadata, download and every redirect.
struct StoreClient {
    client: reqwest::Client,
    upstream: Option<crate::relay::Upstream>,
    _relay: Option<crate::relay::Loopback>,
}

impl StoreClient {
    async fn new(
        proxy_url: Option<&str>,
        front: Option<crate::relay::Upstream>,
        amo: bool,
    ) -> Result<Self> {
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(300))
            .user_agent(format!(
                "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{} Safari/537.36",
                crate::CHROME_FULL_VERSION
            ));
        if amo {
            builder = builder.redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 || !amo_endpoint(attempt.url()) {
                    attempt.error("ext.xpiStoreInvalid")
                } else {
                    attempt.follow()
                }
            }));
        }
        // The original relay preserves remote DNS and passwords containing URL
        // characters. Keep its guard until all requests on this route finish.
        let upstream = match proxy_url {
            Some(proxy) => Some(crate::parse_upstream(proxy)?.with_front(front)?),
            None => front,
        };
        let mut relay = None;
        if let Some(upstream) = &upstream {
            let (address, guard) = crate::relay::loopback(upstream.clone()).await?;
            relay = Some(guard);
            builder = builder
                .proxy(reqwest::Proxy::all(&address).context("the profile's proxy address")?);
        }
        Ok(Self {
            client: builder.build()?,
            upstream,
            _relay: relay,
        })
    }

    async fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>> {
        let response = match self.client.get(url).send().await {
            Ok(response) => response,
            Err(error) => {
                if let Some(upstream) = &self.upstream {
                    if let Some(why) = crate::relay::explain(upstream.clone(), url).await {
                        bail!("the profile's proxy: {why}");
                    }
                }
                return Err(error).context("reaching the extension store");
            }
        };
        ensure!(
            response.status().is_success(),
            "the extension store answered {}",
            response.status()
        );
        bounded_body(response, max_bytes).await
    }
}

async fn bounded_body(mut response: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>> {
    ensure!(
        response
            .content_length()
            .is_none_or(|len| len <= max_bytes as u64),
        "ext.xpiStoreTooBig"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .context("downloading the extension")?
    {
        ensure!(chunk.len() <= max_bytes - bytes.len(), "ext.xpiStoreTooBig");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn official_origin(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("addons.mozilla.org")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
}

fn amo_endpoint(url: &reqwest::Url) -> bool {
    official_origin(url)
        && (url.path().starts_with("/api/v5/addons/addon/")
            || ((url.path().starts_with("/firefox/downloads/file/")
                || url.path().starts_with("/user-media/addons/"))
                && url.path().ends_with(".xpi")))
}

/// Do not pass operator-supplied URLs to the network client. Recover a single
/// slug/native ID and construct the fixed API endpoint using encoded segments.
pub fn amo_id(input: &str) -> Result<String> {
    let input = input.trim();
    let id = if input.contains("://") {
        let url = reqwest::Url::parse(input).context("ext.xpiStoreInvalid")?;
        ensure!(official_origin(&url), "ext.xpiStoreInvalid");
        let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
        match parts.as_slice() {
            ["firefox", "addon", id] | [_, "firefox", "addon", id] => (*id).to_owned(),
            _ => bail!("ext.xpiStoreInvalid"),
        }
    } else {
        input.to_owned()
    };
    ensure!(
        !id.is_empty()
            && id.len() <= 255
            && (crate::ext::gecko::valid_id(&id)
                || id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))),
        "ext.xpiStoreInvalid"
    );
    Ok(id)
}

struct AmoFile {
    guid: String,
    version: String,
    sha256: String,
    size: u64,
    download: String,
    source: String,
}

impl AmoFile {
    fn parse(value: &Value, requested: &str) -> Result<Self> {
        let text = |pointer| {
            value
                .pointer(pointer)
                .and_then(Value::as_str)
                .context("ext.xpiStoreInvalid")
        };
        ensure!(
            text("/type")? == "extension"
                && text("/status")? == "public"
                && value["is_disabled"] != true
                && value
                    .pointer("/current_version/compatibility/firefox")
                    .is_some_and(Value::is_object)
                && text("/current_version/file/status")? == "public",
            "ext.xpiStoreInvalid"
        );
        let guid = text("/guid")?.to_owned();
        let slug = text("/slug")?;
        ensure!(
            crate::ext::gecko::valid_id(&guid)
                && amo_id(slug)? == slug
                && (requested == slug
                    || requested == guid
                    || value["id"]
                        .as_u64()
                        .is_some_and(|id| requested == id.to_string())),
            "ext.xpiStoreInvalid"
        );
        let download = text("/current_version/file/url")?.to_owned();
        let url = reqwest::Url::parse(&download).context("ext.xpiStoreInvalid")?;
        ensure!(
            official_origin(&url)
                && url.path().starts_with("/firefox/downloads/file/")
                && url.path().ends_with(".xpi")
                && url.query().is_none()
                && url.fragment().is_none(),
            "ext.xpiStoreInvalid"
        );
        let hash = text("/current_version/file/hash")?
            .strip_prefix("sha256:")
            .context("ext.xpiStoreInvalid")?;
        ensure!(
            hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()),
            "ext.xpiStoreInvalid"
        );
        let size = value
            .pointer("/current_version/file/size")
            .and_then(Value::as_u64)
            .context("ext.xpiStoreInvalid")?;
        ensure!(size > 0 && size <= MAX_BYTES as u64, "ext.xpiStoreTooBig");
        Ok(Self {
            guid,
            version: text("/current_version/version")?.to_owned(),
            sha256: hash.to_ascii_lowercase(),
            size,
            download,
            source: format!("https://addons.mozilla.org/firefox/addon/{slug}/"),
        })
    }

    fn check(&self, package: &crate::ext::gecko::Package) -> Result<()> {
        ensure!(
            package.id == self.guid
                && package.version == self.version
                && package.sha256 == self.sha256
                && package.bytes.len() as u64 == self.size,
            "ext.xpiStoreIntegrity"
        );
        Ok(())
    }
}

/// The returned immutable bytes are reviewed once, then handed to the existing
/// permanent native installer. Confirmation never triggers a second download.
pub async fn fetch_amo(
    input: &str,
    proxy_url: Option<&str>,
    front: Option<crate::relay::Upstream>,
) -> Result<(crate::ext::gecko::Package, String)> {
    let id = amo_id(input)?;
    let client = StoreClient::new(proxy_url, front, true).await?;
    let mut endpoint = reqwest::Url::parse("https://addons.mozilla.org/api/v5/addons/addon/")?;
    endpoint
        .path_segments_mut()
        .expect("fixed HTTPS URL")
        .pop_if_empty()
        .push(&id)
        .push("");
    let metadata = client.get(endpoint.as_str(), 2 * 1024 * 1024).await?;
    let file = AmoFile::parse(
        &serde_json::from_slice(&metadata).context("ext.xpiStoreInvalid")?,
        &id,
    )?;
    let bytes = client.get(&file.download, MAX_BYTES).await?;
    let package = crate::ext::gecko::Package::parse(bytes)?;
    file.check(&package)?;
    Ok((package, file.source))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata() -> Value {
        serde_json::json!({"id":42,"slug":"fixture","guid":"fixture@fury.invalid","type":"extension","status":"public",
            "current_version":{"version":"1.0","compatibility":{"firefox":{"min":"115.0","max":"*"}},
                "file":{"status":"public","size":3,"hash":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                    "url":"https://addons.mozilla.org/firefox/downloads/file/42/fixture-1.0.xpi"}}})
    }

    #[test]
    fn amo_input_constructs_only_official_encoded_paths() {
        for input in [
            "fixture",
            " fixture ",
            "https://addons.mozilla.org/firefox/addon/fixture/",
            "https://addons.mozilla.org/zh-CN/firefox/addon/fixture/?utm_source=fixture#reviews",
        ] {
            assert_eq!(amo_id(input).unwrap(), "fixture");
        }
        for input in [
            "fixture@fury.invalid",
            "{cf350cc8-3874-4ea9-b6b9-99bcbebc16c7}",
            "42",
        ] {
            assert_eq!(amo_id(input).unwrap(), input);
        }
        for input in [
            "",
            "../fixture",
            "fixture/else",
            "file:///fixture",
            "https://127.0.0.1/firefox/addon/fixture/",
            "https://addons.mozilla.org.evil.invalid/firefox/addon/fixture/",
            "http://addons.mozilla.org/firefox/addon/fixture/",
            "https://user@addons.mozilla.org/firefox/addon/fixture/",
            "https://addons.mozilla.org:8443/firefox/addon/fixture/",
            "https://addons.mozilla.org/firefox/addon/%2e%2e%2ffixture/",
            "https://addons.mozilla.org/api/v5/addons/addon/fixture/",
        ] {
            assert!(amo_id(input).is_err(), "{input}");
        }
        for input in [
            "https://addons.mozilla.org/firefox/downloads/file/42/fixture.xpi",
            "https://addons.mozilla.org/user-media/addons/42/fixture.xpi",
        ] {
            assert!(amo_endpoint(&reqwest::Url::parse(input).unwrap()));
        }
        for input in [
            "https://evil.invalid/fixture.xpi",
            "http://addons.mozilla.org/user-media/addons/42/fixture.xpi",
            "https://addons.mozilla.org/firefox/downloads/file/42/fixture.html",
            "https://addons.mozilla.org/else/fixture.xpi",
        ] {
            assert!(!amo_endpoint(&reqwest::Url::parse(input).unwrap()));
        }
    }

    #[test]
    fn amo_public_firefox_metadata_binds_requested_addon_and_file() {
        let value = metadata();
        for id in ["fixture", "fixture@fury.invalid", "42"] {
            let file = AmoFile::parse(&value, id).unwrap();
            assert_eq!(
                file.source,
                "https://addons.mozilla.org/firefox/addon/fixture/"
            );
        }
        assert!(AmoFile::parse(&value, "another-addon").is_err());
        for (pointer, replacement) in [
            ("/type", serde_json::json!("theme")),
            ("/status", serde_json::json!("disabled")),
            ("/current_version/compatibility/firefox", Value::Null),
            (
                "/current_version/file/status",
                serde_json::json!("disabled"),
            ),
            (
                "/current_version/file/hash",
                serde_json::json!("md5:fixture"),
            ),
            (
                "/current_version/file/url",
                serde_json::json!("https://127.0.0.1/fixture.xpi"),
            ),
            (
                "/current_version/file/size",
                serde_json::json!(MAX_BYTES + 1),
            ),
            ("/current_version/file/size", serde_json::json!(0)),
            ("/guid", serde_json::json!("../unsafe")),
            ("/slug", serde_json::json!("../unsafe")),
        ] {
            let mut invalid = value.clone();
            *invalid.pointer_mut(pointer).unwrap() = replacement;
            assert!(AmoFile::parse(&invalid, "fixture").is_err(), "{pointer}");
        }
        let mut disabled = value;
        disabled["is_disabled"] = true.into();
        assert!(AmoFile::parse(&disabled, "fixture").is_err());
    }

    #[test]
    fn amo_manifest_id_version_hash_and_size_must_all_match() {
        let mut file = AmoFile::parse(&metadata(), "fixture").unwrap();
        let package = crate::ext::gecko::Package {
            id: file.guid.clone(),
            name: "Fixture".into(),
            version: file.version.clone(),
            sha256: file.sha256.clone(),
            bytes: b"abc".to_vec(),
            licence: None,
            permissions: Default::default(),
            optional_permissions: Default::default(),
            content_scripts: Default::default(),
            data_collection_required: Default::default(),
            data_collection_optional: Default::default(),
        };
        file.check(&package).unwrap();
        file.size += 1;
        assert!(file.check(&package).is_err());
        file.size -= 1;
        file.sha256.push('0');
        assert!(file.check(&package).is_err());
        file.sha256.pop();
        file.guid.push('x');
        assert!(file.check(&package).is_err());
        file.guid.pop();
        file.version.push('x');
        assert!(file.check(&package).is_err());
    }

    #[tokio::test]
    async fn bounded_download_rejects_advertised_and_chunked_overflow() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for (response, success) in [
            ("HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nXPI!", true),
            ("HTTP/1.1 200 OK\r\nContent-Length: 99999999\r\nConnection: close\r\n\r\n", false),
            ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\nXPI!\r\n1\r\n!\r\n0\r\n\r\n", false),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") && header.len() < 8192 {
                    let mut byte = [0];
                    socket.read_exact(&mut byte).await.unwrap();
                    header.push(byte[0]);
                }
                assert!(header.ends_with(b"\r\n\r\n"));
                let _ = socket.write_all(response.as_bytes()).await;
            });
            let client = StoreClient::new(None, None, false).await.unwrap();
            let result = client.get(&format!("http://{address}/fixture"), 4).await;
            assert_eq!(result.is_ok(), success, "{result:?}");
            if let Ok(bytes) = result { assert_eq!(bytes, b"XPI!"); }
            server.await.unwrap();
        }
    }

    #[test]
    fn the_url_carries_the_id_and_our_version() {
        let u = super::crx_url("ddkjiahejlhfcafbddmgiahcphecmpfh");
        assert!(u.contains("x=id%3Dddkjiahejlhfcafbddmgiahcphecmpfh%26uc"));
        assert!(u.contains(&format!("prodversion={}", crate::CHROME_FULL_VERSION)));
        assert!(u.starts_with("https://clients2.google.com/"));
    }

    /// A login with characters a URL gives a meaning to reaches the proxy as it
    /// was typed. Until 0.5.0 it never left this process.
    #[tokio::test]
    async fn a_password_with_url_characters_reaches_the_proxy_as_typed() {
        assert_proxy_password(false).await;
        assert_proxy_password(true).await;
    }

    async fn assert_proxy_password(amo: bool) {
        use base64::Engine as _;
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = tokio::spawn(async move {
            let (mut c, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = c.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                head.extend_from_slice(&buf[..n]);
            }
            c.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n")
                .await
                .ok();
            String::from_utf8_lossy(&head).to_string()
        });

        let proxy = format!("http://user:p#a/b?c@127.0.0.1:{port}");
        let err = if amo {
            fetch_amo("fixture", Some(&proxy), None).await.unwrap_err()
        } else {
            fetch(&"a".repeat(32), Some(&proxy), None)
                .await
                .unwrap_err()
        };
        let head = seen.await.unwrap();
        let line = head
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("proxy-authorization"))
            .unwrap_or_else(|| panic!("no login sent: {head}"));
        let sent = base64::engine::general_purpose::STANDARD
            .decode(line.rsplit(' ').next().unwrap().trim())
            .unwrap();
        assert_eq!(String::from_utf8(sent).unwrap(), "user:p#a/b?c");
        assert!(!format!("{err:#}").contains("invalid port"), "{err:#}");
    }
}
