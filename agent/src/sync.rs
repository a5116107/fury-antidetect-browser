// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Talking to a team server about bundles and locks.
//!
//! # Where the credentials come from
//!
//! The agent has no session of its own. The shell holds the token — in Rust and
//! in the OS keychain, never in the webview — and passes it down with the
//! launch that needs it. That keeps one copy of the credential instead of two
//! stores to keep in step, and it means an agent left running after the shell
//! quits cannot start talking to a server on its own behalf.
//!
//! # Why the heartbeat is here and not in the shell
//!
//! The lock says "this profile is open on my machine", and what makes that true
//! is the browser process, which the agent owns. A shell that quits while a
//! profile is still open would stop renewing a lock that is still deserved, and
//! a colleague would take over a profile whose browser is running — the exact
//! data loss the lock exists to prevent.

use std::time::Duration;

use anyhow::Context as _;

/// What to say when moving a whole profile to or from the server breaks off.
///
/// reqwest's own words, "error sending request for url (.../bundle)", were all
/// a tester's log held when every upload failed, and they point nowhere. The
/// case that produced them, 27.09.2026: the team server behind Cloudflare's
/// proxy, where small requests pass and a transfer of a whole profile does not
/// (100 MB and 100 s on the free plan). docs/14 has the fix.
const TRANSFER_HINT: &str = "moving this profile's data to or from the team server broke off. \
    Small requests reaching the server and this failing usually means something in between \
    limits large transfers -- a proxy such as Cloudflare's (set the record to DNS only), \
    an antivirus, or a very slow link. See docs/14-team-server.md";

/// A refusal that came from Cloudflare rather than from the Fury server says so.
fn refused_by(res: &reqwest::Response) -> &'static str {
    let cf = res
        .headers()
        .get(reqwest::header::SERVER)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("cloudflare"));
    if cf {
        " -- answered by Cloudflare's proxy, not by the Fury server; set the record to DNS only (docs/14)"
    } else {
        ""
    }
}

/// What asking for a profile's bundle came back with.
pub enum Fetched {
    /// The profile has never been uploaded -- shared before anyone opened it.
    Nothing,
    /// The server still holds the version this machine already has.
    Unchanged(i32),
    Bundle {
        bytes: Vec<u8>,
        wrapped: String,
        version: i32,
    },
}

/// The validator a bundle version travels under. Written the same way by the
/// server (api.rs, download_bundle); nothing checks the two against each
/// other, and a drift costs only the saving, never correctness: a mismatch is
/// a full download.
pub fn bundle_etag(version: i32) -> String {
    format!("\"v{version}\"")
}

/// A server the agent may talk to for the duration of one launch.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Server {
    pub url: String,
    pub token: String,
}

pub(crate) struct BundleUpload<'a> {
    pub profile_id: &'a str,
    pub sealed: &'a crate::bundle::Sealed,
    pub base_version: i32,
    pub lock_token: &'a str,
    pub key_generation: Option<i32>,
    pub data_epoch: i64,
    pub action: Option<fury_shared::api::ProfileDataAction>,
}

#[derive(Debug, thiserror::Error)]
pub enum DataAccessError {
    #[error("current profile authority changed")]
    Changed,
    #[error("profile authority was not confirmed")]
    Unavailable,
}

impl Server {
    /// Closed-state queue authority is not a substitute for a launch lease.
    /// Contents are opaque to the server; only one successful claim carries
    /// the separately encrypted Cookie payload.
    pub async fn pending_cookies(
        &self, profile_id: &str, request: Option<&fury_shared::cookie_pending::Request>,
    ) -> Result<fury_shared::cookie_pending::Context, &'static str> {
        let id=uuid::Uuid::parse_str(profile_id).map_err(|_|"ck.accessChanged")?;
        let client=reqwest::Client::builder().connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::none())
            .build().map_err(|_|"ck.accessUnavailable")?;
        let url=format!("{}/v1/profiles/{id}/pending-cookies",self.url.trim_end_matches('/'));
        let req=if let Some(request)=request {client.post(&url).json(request)}else{client.get(&url)};
        let mut response=req.bearer_auth(&self.token).send().await.map_err(|_|"ck.accessUnavailable")?;
        let status=response.status();
        if status.as_u16()==404 {
            // An old server and a revoked/missing profile are both 404 here.
            // Discover only authenticated capability metadata, never infer a
            // grant or expose server features to anonymous callers.
            let capability=async {
                let mut reply=client.get(format!("{}/v1/me",self.url.trim_end_matches('/'))).bearer_auth(&self.token)
                    .send().await.map_err(|_|"ck.accessUnavailable")?;
                if reply.status().as_u16()==401 {return Err("ck.accessChanged");}
                if !reply.status().is_success(){return Err("ck.accessUnavailable");}
                let mut bytes=Vec::new();
                while let Some(chunk)=reply.chunk().await.map_err(|_|"ck.accessUnavailable")? {
                    if bytes.len()+chunk.len()>8192{return Err("ck.accessUnavailable");}
                    bytes.extend_from_slice(&chunk);
                }
                let me:serde_json::Value=serde_json::from_slice(&bytes).map_err(|_|"ck.accessUnavailable")?;
                Ok(me.get("cookie_pending").and_then(|v|v.as_u64())==Some(1))
            };
            return Err(match tokio::time::timeout(Duration::from_secs(5),capability).await {
                Ok(Ok(true))=>"ck.accessChanged",Ok(Ok(false))=>"cp.serverUpgrade",Ok(Err(code))=>code,Err(_)=>"ck.accessUnavailable",
            });
        }
        if matches!(status.as_u16(),401|403) {return Err("ck.accessChanged");}
        let limit=if status.is_success(){46*1024*1024}else{8192};
        let mut body=Vec::new();
        while let Some(chunk)=response.chunk().await.map_err(|_|"ck.accessUnavailable")? {
            if body.len()+chunk.len()>limit {return Err("ck.accessUnavailable");}
            body.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            let value:serde_json::Value=serde_json::from_slice(&body).unwrap_or_default();
            return Err(match value["message"].as_str().unwrap_or("") {
                "cp.exists"=>"cp.exists","cp.changed"=>"cp.changed","cp.invalidated"=>"cp.invalidated",
                "cp.needsReview"=>"cp.needsReview","cp.closeFirst"=>"cp.closeFirst",
                "ck.partitionUnknown"=>"ck.partitionUnknown","ck.accessChanged"=>"ck.accessChanged",
                _=>"ck.accessUnavailable",
            });
        }
        let ctx:fury_shared::cookie_pending::Context=serde_json::from_slice(&body).map_err(|_|"ck.accessUnavailable")?;
        if ctx.profile_id!=id || ctx.binding.len()!=64 || ctx.key_generation<0 {return Err("ck.accessUnavailable");}
        Ok(ctx)
    }

    /// Bounded and non-redirecting: an old/unavailable server grants nothing,
    /// and credentials never follow a redirected authority check.
    pub async fn require_data_access(
        &self, profile_id: &str, lock_token: &str, action: fury_shared::api::ProfileDataAction,
    ) -> Result<fury_shared::api::ProfileDataAccessResponse, DataAccessError> {
        use fury_shared::api::{ProfileDataAccessRequest, ProfileDataAccessResponse};
        let id = uuid::Uuid::parse_str(profile_id).map_err(|_| DataAccessError::Changed)?;
        let client = reqwest::Client::builder().connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10)).redirect(reqwest::redirect::Policy::none())
            .build().map_err(|_| DataAccessError::Unavailable)?;
        let mut response = client.post(format!("{}/v1/profiles/{id}/data-access", self.url.trim_end_matches('/')))
            .bearer_auth(&self.token).json(&ProfileDataAccessRequest { action, lock_token: lock_token.into() })
            .send().await.map_err(|_| DataAccessError::Unavailable)?;
        if matches!(response.status().as_u16(), 401 | 403 | 404 | 409) { return Err(DataAccessError::Changed); }
        if !response.status().is_success() { return Err(DataAccessError::Unavailable); }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| DataAccessError::Unavailable)? {
            if body.len() + chunk.len() > 4096 { return Err(DataAccessError::Unavailable); }
            body.extend_from_slice(&chunk);
        }
        let granted: ProfileDataAccessResponse = serde_json::from_slice(&body).map_err(|_| DataAccessError::Unavailable)?;
        if granted.profile_id != id || granted.action != action { return Err(DataAccessError::Unavailable); }
        let extension = matches!(action, fury_shared::api::ProfileDataAction::ExtensionsRead | fury_shared::api::ProfileDataAction::ExtensionsManage);
        if (action == fury_shared::api::ProfileDataAction::Launch || extension) && granted.launch_restrictions.is_none() {
            return Err(DataAccessError::Unavailable);
        }
        if extension && granted.extension_context.is_none_or(|context|context.bundle_version<0 || context.key_generation<0) {
            return Err(DataAccessError::Unavailable);
        }
        Ok(granted)
    }

    fn client() -> anyhow::Result<reqwest::Client> {
        Ok(reqwest::Client::builder()
            // Generous: a bundle is tens of megabytes and a loaded box is slow,
            // but not unbounded — a wedged server must surface, not hang a
            // launch forever.
            .timeout(Duration::from_secs(300))
            // But a server that does not answer the connection at all is not a
            // slow server, and five minutes of silence in front of a launch
            // reads as a hang. Fail that in fifteen, saying why.
            .connect_timeout(Duration::from_secs(15))
            .build()?)
    }

    /// Fetch the current bundle, unless this machine already holds it.
    ///
    /// `have` is the version the profile directory here was last pulled at or
    /// pushed as. Sent as `If-None-Match`, and a server that still holds that
    /// version answers 304 with no body. A team profile used to come down
    /// whole on every launch, on the machine that had uploaded it a minute
    /// before -- a tester's profile is tens of megabytes, both ways, every time
    /// (01.10.2026). A server older than this ignores the header and sends the
    /// bundle, which the caller then recognises by its version.
    pub async fn fetch_bundle(&self, profile_id: &str, have: Option<i32>) -> anyhow::Result<Fetched> {
        let mut req = Self::client()?
            .get(format!("{}/v1/profiles/{profile_id}/bundle", self.url))
            .bearer_auth(&self.token);
        if let Some(v) = have {
            req = req.header(reqwest::header::IF_NONE_MATCH, bundle_etag(v));
        }
        let res = req.send().await.context(TRANSFER_HINT)?;

        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(Fetched::Nothing);
        }
        if res.status() == reqwest::StatusCode::NOT_MODIFIED {
            if let Some(v) = have {
                return Ok(Fetched::Unchanged(v));
            }
        }
        if !res.status().is_success() {
            anyhow::bail!("the server refused the bundle ({}){}", res.status(), refused_by(&res));
        }

        let wrapped = header(&res, "x-fury-wrapped-key")
            .ok_or_else(|| anyhow::anyhow!("the server sent a bundle with no key"))?;
        let version: i32 = header(&res, "x-fury-version")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let bytes = res.bytes().await.context(TRANSFER_HINT)?.to_vec();
        Ok(Fetched::Bundle { bytes, wrapped, version })
    }

    /// Push a new version, refusing to clobber someone else's.
    ///
    /// The lock token goes with it. The session says who this is; the lock says
    /// this machine is the one running the browser, and only that machine may
    /// write what the browser produced.
    pub async fn push_bundle(&self, upload: BundleUpload<'_>) -> anyhow::Result<i32> {
        let BundleUpload { profile_id, sealed, base_version, lock_token, key_generation, data_epoch, action } = upload;
        let mut req = Self::client()?
            .post(format!("{}/v1/profiles/{profile_id}/bundle", self.url))
            .bearer_auth(&self.token)
            .header("x-fury-sha256", &sealed.sha256)
            .header("x-fury-wrapped-key", &sealed.wrapped_key)
            .header("x-fury-base-version", base_version.to_string())
            .header("x-fury-data-epoch", data_epoch.to_string())
            .header("x-fury-lock-token", lock_token);
        // Which organisation key the bundle's key came from. A server whose
        // key was replaced while this browser ran refuses the bundle with 409,
        // which leaves the work here as an unsent session -- better than a
        // version on the server nobody holding the new key can open.
        if let Some(g) = key_generation {
            req = req.header("x-fury-key-generation", g.to_string());
        }
        if let Some(action) = action {
            anyhow::ensure!(action == fury_shared::api::ProfileDataAction::ExtensionsManage, "invalid bundle action");
            req = req.header("x-fury-data-action", "extensions_manage");
        }
        let res = req
            .body(sealed.bytes.clone())
            .send()
            .await
            .context(TRANSFER_HINT)?;

        if res.status() == reqwest::StatusCode::CONFLICT {
            // Said in full rather than as "conflict". The operator's next
            // question is always what happened to their work, and the answer is
            // that it is still on this machine.
            let body: serde_json::Value = res.json().await.unwrap_or_default();
            anyhow::bail!(
                "{} — your work is still here, on this machine, and nothing was overwritten",
                body.get("message").and_then(|v| v.as_str()).unwrap_or("someone uploaded first")
            );
        }
        if !res.status().is_success() {
            anyhow::bail!("the upload was refused ({}){}", res.status(), refused_by(&res));
        }
        let body: serde_json::Value = res.json().await?;
        Ok(body.get("version").and_then(|v| v.as_i64()).unwrap_or(0) as i32)
    }

    /// Give the lock back, now rather than in ninety seconds.
    ///
    /// Stopping the heartbeat is enough for correctness — the lock lapses on
    /// its own — and it is not enough for the person looking at the screen.
    /// Closing the browser from its own window left the row saying "in use
    /// here" and a colleague's saying "In use — MacBook Air" for up to a minute
    /// and a half after the window was gone, which reads as the application
    /// having lost track rather than as a lock timing out. Reported as exactly
    /// that: "I closed the browser and it still hangs there as if it were
    /// open."
    ///
    /// The shell's own Close button has always released it here; only the
    /// close-by-hand path did not, and the whole argument for the reaper is
    /// that those two paths should be one.
    pub async fn release_lock(&self, profile_id: &str, lock_token: &str) -> anyhow::Result<()> {
        let res = Self::client()?
            .post(format!("{}/v1/profiles/{profile_id}/unlock", self.url))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "lock_token": lock_token }))
            .send()
            .await?;
        if !res.status().is_success() {
            anyhow::bail!("the server refused to release the lock ({})", res.status());
        }
        Ok(())
    }

    async fn beat(&self, profile_id: &str, lock_token: &str) -> anyhow::Result<Beat> {
        let res = Self::client()?
            .post(format!("{}/v1/profiles/{profile_id}/lock/heartbeat", self.url))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "lock_token": lock_token }))
            .send()
            .await?;
        if res.status() == reqwest::StatusCode::CONFLICT {
            return Ok(Beat::Lost);
        }
        if !res.status().is_success() {
            anyhow::bail!("heartbeat refused ({})", res.status());
        }
        Ok(Beat::Held)
    }
}

/// The lock lives 90 seconds; renewed every 30.
///
/// Three chances before it lapses. One would mean a single dropped packet hands
/// the profile to whoever asks next while its browser is still running, and a
/// laptop that sleeps for a moment is not a laptop that abandoned the profile.
const BEAT_EVERY: Duration = Duration::from_secs(30);

/// Keep a lock alive until the returned handle is aborted.
/// What the server said to one renewal.
enum Beat {
    Held,
    /// 409: the lock is not ours any more -- it lapsed, or someone took the
    /// profile over. No later renewal can bring it back.
    Lost,
}

/// Renew a profile's lock until the handle is aborted.
///
/// Started when the launch starts, not when the browser does. A lock is taken
/// by the shell for ninety seconds before it calls the agent, and a team launch
/// can outlast that: a tester's launch spent fifteen seconds on an exit that did
/// not answer and two minutes pulling a 6 MB bundle through Cloudflare,
/// 27.09.2026. The renewals began after all of that, found the lock already
/// lapsed, and the close then could not upload -- "this profile is not locked
/// by you" -- so the session, saved passwords included, never reached the
/// server.
pub fn keep_alive(
    server: Server,
    profile_id: String,
    lock_token: String,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(BEAT_EVERY).await;
            match server.beat(&profile_id, &lock_token).await {
                Ok(Beat::Held) => {}
                Ok(Beat::Lost) => {
                    // Said once, then stopped. It used to be retried every
                    // thirty seconds for as long as the browser ran: 1,098
                    // identical lines in one afternoon's log, each true and
                    // none of them useful after the first.
                    tracing::warn!(
                        profile = %profile_id,
                        "this machine no longer holds the profile's lock (it lapsed, or it \
                         was taken over). The browser keeps running; closing it will keep \
                         the session here rather than upload it"
                    );
                    return;
                }
                Err(e) => {
                    // Logged and retried rather than fatal: a request that
                    // failed is not a lock that is gone, and killing a running
                    // browser because one request failed is not an answer.
                    tracing::warn!(profile = %profile_id, error = %e, "heartbeat failed");
                }
            }
        }
    })
}

fn header(res: &reqwest::Response, name: &str) -> Option<String> {
    res.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pending_404_checks_authenticated_capability_without_redirect_or_local_fallback() {
        use tokio::io::{AsyncReadExt,AsyncWriteExt};
        for (status,body,expected) in [
            (200,r#"{"cookie_pending":1}"#,"ck.accessChanged"),
            (200,r#"{"server_version":"older"}"#,"cp.serverUpgrade"),
            (401,"{}","ck.accessChanged"),(302,"{}","ck.accessUnavailable"),
        ] {
            let id=uuid::Uuid::now_v7();
            let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address=listener.local_addr().unwrap();
            let task=tokio::spawn(async move{
                for (path,code,text) in [(format!("/v1/profiles/{id}/pending-cookies"),404,"{}"),("/v1/me".into(),status,body)] {
                    let (mut stream,_)=listener.accept().await.unwrap();
                    let mut bytes=Vec::new();let mut buffer=[0;1024];
                    while !bytes.windows(4).any(|v|v==b"\r\n\r\n") {
                        let n=stream.read(&mut buffer).await.unwrap();assert!(n>0);bytes.extend_from_slice(&buffer[..n]);
                    }
                    let request=String::from_utf8(bytes).unwrap();
                    assert!(request.starts_with(&format!("GET {path} HTTP/1.1\r\n")));
                    assert!(request.to_ascii_lowercase().contains("authorization: bearer fixture-session"));
                    let response=format!("HTTP/1.1 {code} Fixture\r\nContent-Length: {}\r\nConnection: close\r\nLocation: http://{address}/redirect\r\n\r\n{text}",text.len());
                    stream.write_all(response.as_bytes()).await.unwrap();
                }
                if status==302 {assert!(tokio::time::timeout(Duration::from_millis(200),listener.accept()).await.is_err());}
            });
            let server=Server{url:format!("http://{address}"),token:"fixture-session".into()};
            assert_eq!(server.pending_cookies(&id.to_string(),None).await.err(),Some(expected));
            task.await.unwrap();
        }
    }

    #[tokio::test]
    async fn data_authority_correlates_identity_and_never_follows_redirects() {
        use fury_shared::api::ProfileDataAction;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let id = uuid::Uuid::now_v7();
        let export = ProfileDataAction::CookiesExport;
        let launch = ProfileDataAction::Launch;
        let restrictions = fury_shared::rbac::LaunchRestrictions::for_perms(fury_shared::rbac::PermSet::operator());
        let export_cases = [
            (200, serde_json::json!({"profile_id":id,"action":"cookies_export"}).to_string(), "allowed"),
            (200, serde_json::json!({"profile_id":uuid::Uuid::now_v7(),"action":"cookies_export"}).to_string(), "unavailable"),
            (200, serde_json::json!({"profile_id":id,"action":"cookies_import"}).to_string(), "unavailable"),
            (200, "<html>not an authority response</html>".into(), "unavailable"),
            (200, "x".repeat(4097), "unavailable"),
            (403, "fixture-denied".into(), "changed"),
            (409, "fixture-lock-lost".into(), "changed"),
            (503, "fixture-unavailable".into(), "unavailable"),
            (302, String::new(), "unavailable"),
        ];
        let launch_cases = [
            (200, serde_json::json!({"profile_id":id,"action":"launch","launch_restrictions":restrictions}).to_string(), "allowed"),
            (200, serde_json::json!({"profile_id":id,"action":"launch"}).to_string(), "unavailable"),
            (200, serde_json::json!({"profile_id":id,"action":"launch","launch_restrictions":{"deny_cdp":false}}).to_string(), "unavailable"),
            (200, serde_json::json!({"profile_id":id,"action":"focus","launch_restrictions":restrictions}).to_string(), "unavailable"),
            (200, serde_json::json!({"profile_id":uuid::Uuid::now_v7(),"action":"launch","launch_restrictions":restrictions}).to_string(), "unavailable"),
            (401, "fixture-revoked".into(), "changed"),
            (404, "fixture-old-or-missing".into(), "changed"),
            (422, "fixture-old-protocol".into(), "unavailable"),
            (302, String::new(), "unavailable"),
        ];
        let extension_cases = [ProfileDataAction::ExtensionsRead,ProfileDataAction::ExtensionsManage].into_iter().flat_map(|action| {
            let valid = serde_json::json!({"profile_id":id,"action":action,"launch_restrictions":restrictions,
                "extension_context":{"bundle_version":3,"key_generation":2}});
            let mut cases=vec![(action,(200,valid.to_string(),"allowed"))];
            for field in ["extension_context","launch_restrictions"] {
                let mut missing=valid.clone();missing.as_object_mut().unwrap().remove(field);
                cases.push((action,(200,missing.to_string(),"unavailable")));
            }
            for field in ["bundle_version","key_generation"] {
                let mut bad=valid.clone();bad["extension_context"][field]=serde_json::json!(-1);
                cases.push((action,(200,bad.to_string(),"unavailable")));
            }
            let mut different=valid.clone();different["action"]=serde_json::json!("launch");
            cases.push((action,(200,different.to_string(),"unavailable")));
            cases.push((action,(302,String::new(),"unavailable")));
            cases
        });
        for (action, (status, body, expected)) in export_cases.into_iter().map(|case| (export, case))
            .chain(launch_cases.into_iter().map(|case| (launch, case))).chain(extension_cases) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let task = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0u8;1024];
                while !request.windows(4).any(|v|v==b"\r\n\r\n") {
                    let n=stream.read(&mut buffer).await.unwrap();assert!(n>0);request.extend_from_slice(&buffer[..n]);
                }
                let text=String::from_utf8_lossy(&request);
                assert!(text.starts_with(&format!("POST /v1/profiles/{id}/data-access HTTP/1.1\r\n")));
                assert!(!text.lines().next().unwrap().contains("fixture-lock"), "Never put the lock secret in a URL");
                let head_end=request.windows(4).position(|v|v==b"\r\n\r\n").unwrap()+4;
                let length=text.lines().find_map(|line|line.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v|v.trim().parse::<usize>().ok())).unwrap();
                while request.len()<head_end+length {
                    let n=stream.read(&mut buffer).await.unwrap();assert!(n>0);request.extend_from_slice(&buffer[..n]);
                }
                let posted:serde_json::Value=serde_json::from_slice(&request[head_end..head_end+length]).unwrap();
                assert_eq!(posted["action"],serde_json::to_value(action).unwrap());
                assert_eq!(posted["lock_token"],"fixture-lock");
                let reply=format!("HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nLocation: http://{address}/redirect-target\r\nConnection: close\r\n\r\n{body}",body.len());
                stream.write_all(reply.as_bytes()).await.unwrap();
                if status == 302 {
                    drop(stream);
                    assert!(tokio::time::timeout(Duration::from_millis(200),listener.accept()).await.is_err(), "Authority requests must not follow a redirect");
                }
            });
            let server=Server{url:format!("http://{address}"),token:"fixture-session".into()};
            let result=server.require_data_access(&id.to_string(),"fixture-lock",action).await;
            match expected {
                "allowed"=>assert!(result.is_ok()),
                "changed"=>assert!(matches!(result,Err(DataAccessError::Changed))),
                _=>assert!(matches!(result,Err(DataAccessError::Unavailable))),
            }
            task.await.unwrap();
        }
    }

    #[test]
    fn the_heartbeat_leaves_room_for_failures() {
        // 90-second lock, renewed every 30: three attempts before it lapses.
        // At 45 a single dropped request would already be half the budget.
        assert!(BEAT_EVERY.as_secs() * 3 <= 90);
    }

    #[test]
    fn a_server_needs_both_halves() {
        let parsed: Result<Server, _> =
            serde_json::from_value(serde_json::json!({ "url": "https://x" }));
        // A token-less server would send anonymous requests and be reported to
        // the operator as an expired session.
        assert!(parsed.is_err());
    }
}
