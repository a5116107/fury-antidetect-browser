// SPDX-License-Identifier: AGPL-3.0-or-later
//! Top-level browser tabs and run-local selection; no browser lifecycle owner.
use super::{normalise, timed, Page, Transport};
use crate::cookies::Cdp;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, time::Duration};

const MAX_RECEIPTS: usize = 200;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub id: String,
    pub expected_run_id: Option<String>,
    pub command: Command,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Command {
    List {},
    Open { url: String, request_id: String },
    Select { tab_id: String },
    Close { tab_id: String, confirmed: bool },
}

impl Request {
    pub fn validate(&self, actual_run: &str) -> Result<()> {
        ensure!(!self.id.trim().is_empty(), "page.invalidRequest");
        ensure!(
            self.expected_run_id
                .as_deref()
                .is_none_or(|id| id == actual_run),
            "page.runChanged"
        );
        ensure!(
            matches!(self.command, Command::List { .. }) || self.expected_run_id.is_some(),
            "page.runRequired"
        );
        match &self.command {
            Command::Open { url, request_id } => {
                ensure!(
                    url.len() <= 8192 && uuid::Uuid::parse_str(request_id).is_ok(),
                    "page.invalidRequest"
                );
                normalise(url)?;
            }
            Command::Select { tab_id } | Command::Close { tab_id, .. } => validate_id(tab_id)?,
            Command::List { .. } => {}
        }
        if let Command::Close { confirmed, .. } = self.command {
            ensure!(confirmed, "page.confirmClose");
        }
        Ok(())
    }
}

pub(crate) fn validate_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.len() <= 256
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.:".contains(&c)),
        "page.invalidTarget"
    );
    Ok(())
}

#[derive(Clone, Default)]
pub(crate) struct State {
    pub selected: Option<String>,
    pub(super) uploads: super::upload::Grants,
    pub(super) console: super::console::Grants,
    pub(super) har: super::har::Grants,
    credentials: super::credential::Grants,
    bidi: Option<crate::bidi::Client>,
    receipts: BTreeMap<String, (String, Value)>,
}

impl State {
    async fn client(&mut self, ws: &str) -> Result<Client> {
        if crate::bidi::is_endpoint(ws) {
            if self.bidi.is_none() {
                self.bidi = Some(crate::bidi::Client::connect(ws).await?);
            }
            return Ok(Client::Bidi(self.bidi.as_ref().unwrap().clone()));
        }
        Client::connect(ws).await
    }
    pub(super) async fn page(
        &mut self,
        ws: &str,
        wanted: Option<&str>,
        sites_only: bool,
    ) -> Result<Page> {
        self.client(ws).await?.into_page(wanted, sites_only).await
    }

    pub(crate) async fn console(&mut self, ws: &str, request: &super::console::Request) -> Result<Value> {
        let mut page = self.page(ws, Some(&request.tab_id), true).await?;
        let result = self.console.dispatch(&mut page, request).await;
        page.detach().await;
        result
    }

    pub(crate) async fn har(&mut self, ws: &str, request: &super::har::Request) -> Result<Value> {
        let mut page = self.page(ws, Some(&request.tab_id), true).await?;
        let result = self.har.dispatch(&mut page, request).await;
        page.detach().await;
        result
    }

    pub(crate) async fn fill_credential(&mut self, ws: &str, request: &super::credential::Request, store: &crate::store::Store) -> Result<Value> {
        if matches!(&request.command, super::credential::Command::Tabs {}) {
            let tabs = self.client(ws).await?.list(true).await?;
            return Ok(json!({"selected_tab":self.selected,"tabs":tabs}));
        }
        if let Some(receipt) = self.credentials.metadata(request)? {
            if let super::credential::Command::Revoke { grant_id } = &request.command {
                // Revocation succeeds even when the tab closed. In that case
                // the document/30s timer owns the remaining isolated references.
                if let Ok(mut page) = self.page(ws, Some(&request.tab_id), true).await {
                    let id = json!(grant_id);
                    let _ = page.eval(&format!("(() => {{const g=globalThis.__furyCredentialTarget;if(g?.id==={id})g.dispose();return true;}})()")).await;
                    page.detach().await;
                }
            }
            return Ok(receipt);
        }
        let credential = if request.is_team_request() {
            None
        } else {
            store
                .credential_snapshot(&request.id, self.credentials.credential_id(request))
                .await?
        };
        let mut page = self.page(ws, Some(&request.tab_id), true).await?;
        let result = self.credentials.dispatch(&mut page, request, credential).await;
        page.detach().await;
        result
    }

    fn creation(&self, id: &str, url: &str) -> Result<Option<Value>> {
        if let Some((fingerprint, result)) = self.receipts.get(id) {
            ensure!(*fingerprint == hex(url), "page.requestConflict");
            return Ok(Some(result.clone()));
        }
        // Eviction would turn an old retry into another real browser tab.
        ensure!(self.receipts.len() < MAX_RECEIPTS, "page.receiptLimit");
        Ok(None)
    }

    pub async fn execute(&mut self, ws: &str, command: &Command) -> Result<Value> {
        let url = match command {
            Command::Open { url, .. } => Some(normalise(url)?),
            _ => None,
        };
        if let Command::Open { request_id, .. } = command {
            if let Some(result) = self.creation(request_id, url.as_deref().unwrap())? {
                return Ok(result);
            }
        }
        let mut client = self.client(ws).await?;
        let result: Result<Value> = async {
            let tabs = client.list(true).await?;
            match command {
                Command::List { .. } => Ok(json!({"selected_tab":self.selected,"selection_missing":self.selected.as_ref().is_some_and(|id|!tabs.iter().any(|tab|tab.id==*id)),"tabs":tabs})),
                Command::Select { tab_id } => {
                    require_target(&tabs, Some(tab_id))?;
                    client.activate(tab_id).await?;
                    self.selected = Some(tab_id.clone());
                    Ok(json!({"selected_tab":tab_id}))
                }
                Command::Close { tab_id, confirmed } => {
                    ensure!(*confirmed, "page.confirmClose");
                    require_target(&tabs, Some(tab_id))?;
                    ensure!(tabs.len() > 1, "page.keepLastTab");
                    client.close(tab_id).await?;
                    tokio::time::timeout(Duration::from_secs(5), async {
                        loop {
                            if !client.list(true).await?.iter().any(|tab|tab.id==*tab_id) {return Ok::<_,anyhow::Error>(());}
                            tokio::time::sleep(Duration::from_millis(40)).await;
                        }
                    }).await.context("core.browserTimeout")??;
                    let mut selection_ready = true;
                    if self.selected.as_deref() == Some(tab_id) {
                        let next = tabs.iter().find(|tab| tab.id != *tab_id).unwrap().id.clone();
                        if client.activate(&next).await.is_ok() { self.selected = Some(next); }
                        else { selection_ready = false; }
                    }
                    Ok(json!({"closed":tab_id,"selected_tab":self.selected,"selection_ready":selection_ready}))
                }
                Command::Open { .. } => { ensure!(tabs.len() < 200, "page.tabLimit"); Ok(Value::Null) },
            }
        }.await;
        if let Command::Open { request_id, .. } = command {
            if let Err(error) = result {
                client.detach().await;
                return Err(error);
            }
            // The tab is created before navigation. Once that side effect exists,
            // return/cache its identity even if loading or activation fails.
            let pending = json!({"opened":null,"load_state":"creation_unconfirmed","note":"Read the current tab list and review it; this request will not issue another creation."});
            self.receipts.insert(
                request_id.clone(),
                (hex(url.as_deref().unwrap()), pending.clone()),
            );
            let target = match client.open().await {
                Ok(id) => id,
                Err(_) => {
                    client.detach().await;
                    return Ok(pending);
                }
            };
            self.selected = Some(target.clone());
            let (load_state, active) = match client.into_page(Some(&target), true).await {
                Ok(mut page) => {
                    let loaded = page.navigate(url.as_deref().unwrap()).await.is_ok();
                    let active = page.activate().await.is_ok();
                    page.detach().await;
                    (if loaded { "ready" } else { "load_failed" }, active)
                }
                Err(_) => ("not_ready", false),
            };
            let out = json!({"opened":target,"selected_tab":target,"load_state":load_state,"activated":active});
            self.receipts.insert(
                request_id.clone(),
                (hex(url.as_deref().unwrap()), out.clone()),
            );
            return Ok(out);
        }
        client.detach().await;
        result
    }
}

fn hex(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

#[derive(Debug, Clone, Serialize)]
struct Tab {
    id: String,
    url: String,
    title: String,
}

fn display_url(value: &str) -> String {
    if value == "about:blank" {
        return value.into();
    }
    let Ok(mut parsed) = reqwest::Url::parse(value) else {
        return String::new();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return String::new();
    }
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    parsed.set_query(None);
    parsed.set_fragment(None);
    parsed.to_string().chars().take(2048).collect()
}

fn visible_url(value: &str) -> bool {
    value == "about:blank"
        || reqwest::Url::parse(value).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
}

fn require_target(tabs: &[Tab], wanted: Option<&str>) -> Result<String> {
    match wanted {
        Some(id) => {
            validate_id(id)?;
            tabs.iter()
                .find(|tab| tab.id == id)
                .map(|tab| tab.id.clone())
                .context("page.tabMissing")
        }
        None => tabs
            .first()
            .map(|tab| tab.id.clone())
            .context("page.noTabs"),
    }
}

pub(super) enum Client {
    Cdp(Box<Cdp>),
    Bidi(crate::bidi::Client),
}

impl Client {
    pub async fn connect(ws: &str) -> Result<Self> {
        if crate::bidi::is_endpoint(ws) {
            return Ok(Self::Bidi(crate::bidi::Client::connect(ws).await?));
        }
        Ok(Self::Cdp(Box::new(
            tokio::time::timeout(Duration::from_secs(5), Cdp::connect(ws))
                .await
                .context("core.browserTimeout")?
                .map_err(|_| anyhow::anyhow!("core.browserOperationFailed"))?,
        )))
    }
    async fn list(&mut self, sites_only: bool) -> Result<Vec<Tab>> {
        let (data, field, gecko) = match self {
            Self::Cdp(client) => (
                timed(client, None, "Target.getTargets", json!({})).await?,
                "targetInfos",
                false,
            ),
            Self::Bidi(client) => (
                client
                    .call("browsingContext.getTree", json!({"maxDepth":0}))
                    .await?,
                "contexts",
                true,
            ),
        };
        let entries = data[field]
            .as_array()
            .context("core.browserOperationFailed")?;
        let mut tabs = Vec::new();
        for item in entries {
            let url = item["url"].as_str().unwrap_or_default();
            if sites_only && !visible_url(url)
                || !gecko && (item["type"] != "page" || url.starts_with("devtools://"))
                || gecko && item.get("parent").is_some_and(|p| !p.is_null())
            {
                continue;
            }
            let id = item[if gecko { "context" } else { "targetId" }]
                .as_str()
                .context("core.browserOperationFailed")?;
            validate_id(id)?;
            tabs.push(Tab {
                id: id.into(),
                url: display_url(url),
                title: item["title"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(256)
                    .collect(),
            });
        }
        ensure!(!sites_only || tabs.len() <= 200, "page.tabLimit");
        Ok(tabs)
    }
    async fn open(&mut self) -> Result<String> {
        let (data, field) = match self {
            Self::Cdp(client) => (
                timed(
                    client,
                    None,
                    "Target.createTarget",
                    json!({"url":"about:blank","background":true}),
                )
                .await?,
                "targetId",
            ),
            Self::Bidi(client) => (
                client
                    .call(
                        "browsingContext.create",
                        json!({"type":"tab","background":true}),
                    )
                    .await?,
                "context",
            ),
        };
        let id = data[field]
            .as_str()
            .context("core.browserOperationFailed")?;
        validate_id(id)?;
        Ok(id.into())
    }
    async fn activate(&mut self, id: &str) -> Result<()> {
        match self {
            Self::Cdp(client) => {
                timed(
                    client,
                    None,
                    "Target.activateTarget",
                    json!({"targetId":id}),
                )
                .await?;
            }
            Self::Bidi(client) => {
                client
                    .call("browsingContext.activate", json!({"context":id}))
                    .await?;
            }
        }
        Ok(())
    }
    async fn close(&mut self, id: &str) -> Result<()> {
        match self {
            Self::Cdp(client) => {
                let out = timed(client, None, "Target.closeTarget", json!({"targetId":id})).await?;
                ensure!(out["success"] == true, "page.tabMissing");
            }
            Self::Bidi(client) => {
                client
                    .call(
                        "browsingContext.close",
                        json!({"context":id,"promptUnload":true}),
                    )
                    .await?;
            }
        }
        Ok(())
    }
    pub async fn into_page(mut self, wanted: Option<&str>, sites_only: bool) -> Result<Page> {
        let target = require_target(&self.list(sites_only).await?, wanted)?;
        let transport = match self {
            Self::Bidi(client) => Transport::Bidi { client },
            Self::Cdp(mut client) => {
                let answer = timed(
                    &mut client,
                    None,
                    "Target.attachToTarget",
                    json!({"targetId":target,"flatten":true}),
                )
                .await?;
                let session = answer["sessionId"]
                    .as_str()
                    .context("core.browserOperationFailed")?
                    .to_string();
                Transport::Cdp { client, session }
            }
        };
        Ok(Page { transport, target })
    }
    async fn detach(self) {
        if let Self::Bidi(client) = self {
            client.detach().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_explicit_targets_never_fall_back_and_addresses_drop_url_secrets() {
        let tabs = vec![Tab {
            id: "first".into(),
            url: "https://example.com/".into(),
            title: "A".into(),
        }];
        assert_eq!(require_target(&tabs, None).unwrap(), "first");
        assert!(require_target(&tabs, Some("closed")).is_err());
        assert_eq!(
            display_url("https://user:URL_SECRET@example.com/path?token=QUERY_SECRET#HASH_SECRET"),
            "https://example.com/path"
        );
        assert_eq!(display_url("file:///PRIVATE"), "");
        assert!(!visible_url("about:config"));
    }
    #[test]
    fn tab_requests_are_strict_generation_bound_and_receipts_never_evict() {
        let list = Request {
            id: "p".into(),
            expected_run_id: None,
            command: Command::List {},
        };
        list.validate("r").unwrap();
        let close = Request {
            id: "p".into(),
            expected_run_id: Some("r".into()),
            command: Command::Close {
                tab_id: "t".into(),
                confirmed: false,
            },
        };
        assert!(close.validate("r").is_err());
        assert!(close.validate("new-run").is_err());
        assert!(serde_json::from_value::<Request>(
            json!({"id":"p","command":{"action":"list","url":"unexpected"}})
        )
        .is_err());
        let mut state = State::default();
        for i in 0..MAX_RECEIPTS {
            state
                .receipts
                .insert(i.to_string(), (hex("about:blank"), json!({"opened":i})));
        }
        assert_eq!(
            state.creation("0", "about:blank").unwrap(),
            Some(json!({"opened":0}))
        );
        assert!(state.creation("0", "https://example.com").is_err());
        assert!(state.creation("new", "about:blank").is_err());
    }

    #[tokio::test]
    async fn a_lost_create_ack_is_retained_and_never_repeated() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!(
            "ws://{}/devtools/browser/fixture",
            listener.local_addr().unwrap()
        );
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(Ok(Message::Text(text))) = ws.next().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                match request["method"].as_str().unwrap() {
                    "Target.getTargets"=>ws.send(Message::Text(json!({"id":request["id"],"result":{"targetInfos":[{"type":"page","targetId":"original","url":"about:blank"}]}}).to_string())).await.unwrap(),
                    "Target.createTarget"=>{ws.close(None).await.unwrap();return 1;}
                    _=>panic!("Unexpected native command"),
                }
            }
            0
        });
        let mut state = State::default();
        let command = Command::Open {
            url: "about:blank".into(),
            request_id: uuid::Uuid::now_v7().to_string(),
        };
        let first = state.execute(&endpoint, &command).await.unwrap();
        assert_eq!(first["load_state"], "creation_unconfirmed");
        assert_eq!(state.execute(&endpoint, &command).await.unwrap(), first);
        assert_eq!(
            server.await.unwrap(),
            1,
            "Only one actual create attempt even when its acknowledgement is lost"
        );
    }
}
