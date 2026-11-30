// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;

pub(crate) struct Resolver {
    client: reqwest::Client,
    url: reqwest::Url,
    _relay: crate::relay::Loopback,
}
impl Resolver {
    pub(super) async fn new(upstream: Upstream, url: &str, ca: Option<&str>) -> Result<Self> {
        let url = reqwest::Url::parse(url)?;
        ensure!(
            url.scheme() == "https"
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
                && url.as_str().len() <= 4096,
            "deviceNetwork.dnsInvalid"
        );
        let (proxy, guard) = crate::relay::loopback(upstream).await?;
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .proxy(reqwest::Proxy::all(proxy)?)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10));
        if let Some(pem) = ca {
            ensure!(pem.len() <= 65536, "deviceNetwork.dnsInvalid");
            builder = builder.add_root_certificate(reqwest::Certificate::from_pem(pem.as_bytes())?);
        }
        Ok(Self {
            client: builder.build()?,
            url,
            _relay: guard,
        })
    }
    pub(super) async fn query(&self, query: Vec<u8>) -> Result<Vec<u8>> {
        let question = question(&query, false)?;
        let mut response = self
            .client
            .post(self.url.clone())
            .header("Content-Type", "application/dns-message")
            .header("Accept", "application/dns-message")
            .body(query.clone())
            .send()
            .await?;
        ensure!(
            response.status().is_success()
                && response
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.split(';').next().unwrap_or("").trim() == "application/dns-message"),
            "deviceNetwork.dnsReply"
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(bytes.len() + chunk.len() <= 4096, "deviceNetwork.dnsReply");
            bytes.extend_from_slice(&chunk);
        }
        ensure!(
            bytes.get(..2) == query.get(..2) && self::question(&bytes, true)? == question,
            "deviceNetwork.dnsReply"
        );
        Ok(bytes)
    }
}

pub(super) fn question(data: &[u8], reply: bool) -> Result<Vec<u8>> {
    ensure!(
        (17..=4096).contains(&data.len())
            && (data[2] & 0x80 != 0) == reply
            && data[2] & 0x78 == 0
            && data[4..6] == [0, 1],
        "deviceNetwork.dnsInvalid"
    );
    let mut cursor = 12;
    loop {
        let size = *data
            .get(cursor)
            .ok_or_else(|| anyhow::anyhow!("deviceNetwork.dnsInvalid"))? as usize;
        ensure!(
            size <= 63 && cursor + size + 1 <= data.len() && cursor - 12 <= 255,
            "deviceNetwork.dnsInvalid"
        );
        cursor += size + 1;
        if size == 0 {
            break;
        }
    }
    ensure!(
        cursor + 4 <= data.len() && data[cursor + 2..cursor + 4] == [0, 1],
        "deviceNetwork.dnsInvalid"
    );
    Ok(data[12..cursor + 4].to_vec())
}
