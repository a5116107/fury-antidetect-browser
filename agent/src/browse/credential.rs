// SPDX-License-Identifier: AGPL-3.0-or-later
//! Native-only, one-shot password writes. No ordinary form or MCP authority.
use super::Page;
use crate::store::Credential;
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(30);
const MAX_GRANTS: usize = 20;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub id: String,
    #[serde(default)]
    pub tab_id: String,
    #[serde(default)]
    pub expected_run_id: String,
    pub command: Command,
    #[serde(default)]
    pub team_credential: Option<TeamCredential>,
}

/// Team material is supplied only by the desktop's authenticated local IPC
/// bridge. A prepare carries metadata only; the password is added only after
/// the server's lease- and session-bound token has been consumed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TeamCredential {
    pub id: String,
    pub revision: String,
    pub site: String,
    #[serde(default)]
    pub password: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Command {
    Tabs {},
    Prepare {
        credential_id: String,
    },
    Use {
        grant_id: String,
        request_id: String,
        confirmed: bool,
    },
    Revoke {
        grant_id: String,
    },
}

impl Request {
    pub fn parse(params: &Value) -> Result<Self> {
        let r: Self = serde_json::from_value(params.clone())
            .map_err(|_| anyhow::anyhow!("cred.fillArguments"))?;
        ensure!(!r.id.trim().is_empty() && r.id.len() <= 256, "cred.fillArguments");
        if matches!(&r.command, Command::Tabs {}) {
            ensure!(r.tab_id.is_empty() && r.expected_run_id.is_empty()
                && r.team_credential.is_none(), "cred.fillArguments");
            return Ok(r);
        }
        ensure!(uuid::Uuid::parse_str(&r.expected_run_id).is_ok(), "cred.fillArguments");
        super::tabs::validate_id(&r.tab_id)?;
        match &r.command {
            Command::Tabs {} => unreachable!("tab listing returned above"),
            Command::Prepare { credential_id } => ensure!(
                !credential_id.trim().is_empty() && credential_id.len() <= 256,
                "cred.fillArguments"
            ),
            Command::Use {
                grant_id,
                request_id,
                confirmed,
            } => {
                ensure!(
                    uuid::Uuid::parse_str(grant_id).is_ok()
                        && uuid::Uuid::parse_str(request_id).is_ok(),
                    "cred.fillArguments"
                );
                ensure!(*confirmed, "cred.fillConsent");
            }
            Command::Revoke { grant_id } => ensure!(
                uuid::Uuid::parse_str(grant_id).is_ok(),
                "cred.fillArguments"
            ),
        }
        if let Some(team) = &r.team_credential {
            ensure!(
                !team.id.trim().is_empty()
                    && team.id.len() <= 256
                    && uuid::Uuid::parse_str(&team.revision).is_ok()
                    && !team.site.trim().is_empty()
                    && team.site.len() <= 8192,
                "cred.fillArguments"
            );
            match &r.command {
                Command::Prepare { credential_id } => {
                    ensure!(team.id == *credential_id && team.password.is_none(), "cred.fillArguments");
                    source_origin(&team.site)?;
                }
                Command::Use { .. } => {
                    let password = team.password.as_deref().ok_or_else(|| anyhow::anyhow!("cred.fillPassword"))?;
                    ensure!(valid_password(password), "cred.fillPassword");
                    source_origin(&team.site)?;
                }
                Command::Revoke { .. } => {
                    ensure!(team.password.is_none(), "cred.fillArguments");
                    source_origin(&team.site)?;
                }
                Command::Tabs {} => unreachable!("tab listing returned above"),
            }
        }
        Ok(r)
    }

    pub(crate) fn is_team_request(&self) -> bool {
        self.team_credential.is_some()
    }
}

// No plaintext, field value or browser exception is retained in these records.
#[derive(Clone)]
struct Grant {
    tab: String,
    credential: String,
    fingerprint: [u8; 32],
    team_revision: Option<String>,
    origin: String,
    expires: Instant,
    revoked: Arc<AtomicBool>,
    receipt: Arc<Mutex<Option<(String, Value)>>>,
}

#[derive(Clone, Default)]
pub(crate) struct Grants {
    records: BTreeMap<String, Grant>,
}

fn source(c: &Credential) -> Result<String> {
    ensure!(
        c.password.as_deref().is_some_and(valid_password),
        "cred.fillPassword"
    );
    source_origin(&c.site)
}

fn valid_password(password: &str) -> bool {
    !password.is_empty() && password.len() <= 100_000 && !password.contains(['\r', '\n'])
}

fn source_origin(site: &str) -> Result<String> {
    let normalized = super::normalise(site).map_err(|_| anyhow::anyhow!("cred.fillSite"))?;
    let url = reqwest::Url::parse(&normalized).map_err(|_| anyhow::anyhow!("cred.fillSite"))?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none(),
        "cred.fillSite"
    );
    Ok(url.origin().ascii_serialization())
}

impl Grants {
    /// Replays and revocations need no browser or decrypted credential.
    pub(super) fn metadata(&mut self, r: &Request) -> Result<Option<Value>> {
        let (id, request_id) = match &r.command {
            Command::Tabs {} => return Ok(None),
            Command::Prepare { .. } => {
                ensure!(self.records.len() < MAX_GRANTS, "cred.fillLimit");
                return Ok(None);
            }
            Command::Use {
                grant_id,
                request_id,
                ..
            } => (grant_id, Some(request_id)),
            Command::Revoke { grant_id } => (grant_id, None),
        };
        let g = self
            .records
            .get_mut(id)
            .filter(|g| g.tab == r.tab_id)
            .ok_or_else(|| anyhow::anyhow!("cred.fillMissing"))?;
        ensure!(g.team_revision.is_some() == r.team_credential.is_some(), "cred.fillChanged");
        if let (Some(revision), Some(team)) = (&g.team_revision, &r.team_credential) {
            ensure!(
                g.credential == team.id
                    && revision == &team.revision
                    && source_origin(&team.site).is_ok_and(|origin| origin == g.origin),
                "cred.fillChanged"
            );
        }
        let receipt = g.receipt.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(request_id) = request_id {
            if let Some((original, value)) = receipt.as_ref() {
                ensure!(request_id == original, "cred.fillSpent");
                return Ok(Some(value.clone()));
            }
            ensure!(
                !g.revoked.load(Ordering::Acquire) && Instant::now() < g.expires,
                "cred.fillSpent"
            );
        } else {
            // The original Running state shares this flag even if protocol
            // cleanup is cancelled before the cloned tab state is saved back.
            g.revoked.store(true, Ordering::Release);
            return Ok(Some(json!({"grant_id":id,"status":"revoked"})));
        }
        drop(receipt);
        // A request identifier cannot bind two different grants.
        ensure!(
            !self.records.values().any(|g| g
                .receipt
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|(original, _)| Some(original) == request_id)),
            "cred.fillConflict"
        );
        Ok(None)
    }

    pub(super) fn credential_id<'a>(&'a self, r: &'a Request) -> &'a str {
        match &r.command {
            Command::Prepare { credential_id } => credential_id,
            Command::Use { grant_id, .. } => &self.records[grant_id].credential,
            Command::Tabs {} | Command::Revoke { .. } => unreachable!("metadata-only actions do not load a credential"),
        }
    }

    pub(super) async fn dispatch(
        &mut self,
        page: &mut Page,
        r: &Request,
        c: Option<(Credential, [u8; 32])>,
    ) -> Result<Value> {
        match &r.command {
            Command::Tabs {} => unreachable!("tab listing is handled before credential dispatch"),
            Command::Prepare { .. } => {
                let (credential, fingerprint, team_revision, site) = match &r.team_credential {
                    Some(team) => (
                        team.id.clone(),
                        [0; 32],
                        Some(team.revision.clone()),
                        team.site.clone(),
                    ),
                    None => {
                        let (credential, fingerprint) = c.ok_or_else(|| anyhow::anyhow!("cred.fillChanged"))?;
                        (credential.id.clone(), fingerprint, None, credential.site.clone())
                    }
                };
                let origin = source_origin(&site)?;
                let id = uuid::Uuid::now_v7().to_string();
                let args = json!({"id":id,"origin":origin,"ttl":TTL.as_millis()});
                let script = format!("(() => {{ const args={args}; {TARGET} {PREPARE} }})()");
                let preview = page
                    .eval(&script)
                    .await
                    .map_err(|_| anyhow::anyhow!("cred.fillTarget"))?;
                ensure!(preview["ready"] == true, "cred.fillTarget");
                let expires_at_ms = time::OffsetDateTime::now_utc().unix_timestamp_nanos()
                    / 1_000_000
                    + TTL.as_millis() as i128;
                self.records.insert(
                    id.clone(),
                    Grant {
                        tab: r.tab_id.clone(),
                        credential,
                        fingerprint,
                        team_revision,
                        origin: origin.clone(),
                        expires: Instant::now() + TTL,
                        revoked: Default::default(),
                        receipt: Default::default(),
                    },
                );
                Ok(
                    json!({"grant_id":id,"status":"pending","origin":origin,"frame":"top",
                    "field":preview["field"],"expires_at_ms":expires_at_ms as i64}),
                )
            }
            Command::Use {
                grant_id,
                request_id,
                ..
            } => {
                let g = self
                    .records
                    .get(grant_id)
                    .ok_or_else(|| anyhow::anyhow!("cred.fillMissing"))?;
                // Shared with Running's original state before any protocol await.
                // Dropping this future cannot make the secret write replayable.
                let unknown = json!({"grant_id":grant_id,"status":"result_unknown"});
                *g.receipt.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((request_id.clone(), unknown.clone()));
                let password = match r.team_credential.as_ref() {
                    Some(team) if g.team_revision.as_ref() == Some(&team.revision)
                        && g.credential == team.id
                        && source_origin(&team.site).is_ok_and(|origin| origin == g.origin) => {
                        team.password.as_deref().filter(|password| valid_password(password))
                    }
                    Some(_) => None,
                    None => c.as_ref().and_then(|(c, fingerprint)| {
                        (*fingerprint == g.fingerprint
                            && g.team_revision.is_none()
                            && source(c).is_ok_and(|origin| origin == g.origin))
                            .then_some(c.password.as_deref())
                            .flatten()
                    }),
                };
                let result = if let Some(password) = password {
                    let args = json!({"id":grant_id,"origin":g.origin,"password":password});
                    // Never emulate focus or choose another field for a password.
                    if page.activate().await.is_ok() {
                        let script = format!("(() => {{ const args={args}; {TARGET} {APPLY} }})()");
                        match page.eval(&script).await {
                            Ok(value)
                                if matches!(
                                    value["status"].as_str(),
                                    Some("filled" | "unverified" | "rejected")
                                ) =>
                            {
                                json!({"grant_id":grant_id,"status":value["status"],"code":value["code"]})
                            }
                            _ => unknown,
                        }
                    } else {
                        unknown
                    }
                } else {
                    json!({"grant_id":grant_id,"status":"rejected","code":"cred.fillChanged"})
                };
                *g.receipt.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((request_id.clone(), result.clone()));
                Ok(result)
            }
            Command::Revoke { .. } => unreachable!("revocations finish in metadata"),
        }
    }
}

const TARGET: &str = r#"
  const describe = e => JSON.stringify([e.id,e.name,e.type,e.getAttribute('autocomplete'),e.getAttribute('aria-label'),e.getAttribute('placeholder'),e.readOnly,e.disabled,e.form?.action,e.form?.method,e.form?.target]);
  const usable = e => {
    if (window !== window.top || !(e instanceof HTMLInputElement) || e.type !== 'password' ||
        /(?:^|\s)(?:new-password|one-time-code|cc-[^\s]+)(?:\s|$)/i.test(e.getAttribute('autocomplete') || '') ||
        !e.isConnected || e.ownerDocument !== document || e.matches(':disabled') || e.readOnly ||
        e.getAttribute('aria-disabled') === 'true' || e.getAttribute('aria-readonly') === 'true' || e.closest('[inert]')) return false;
    const r=e.getBoundingClientRect(),s=getComputedStyle(e),x=r.left+r.width/2,y=r.top+r.height/2;
    return r.width>0 && r.height>0 && x>=0 && y>=0 && x<innerWidth && y<innerHeight &&
      s.visibility==='visible' && s.display!=='none' && Number(s.opacity)>0 && document.elementFromPoint(x,y)===e;
  };
"#;

const PREPARE: &str = r#"
  globalThis.__furyCredentialTarget?.dispose();
  const e=document.activeElement;
  if (location.origin !== args.origin || !usable(e)) return {ready:false};
  const g={id:args.id,origin:location.origin,url:location.href,document,node:e,descriptor:describe(e),
    expires:performance.now()+args.ttl,invalid:false,set:Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set};
  const moved=()=>{if(document.activeElement!==e)g.invalid=true;};
  const navigated=()=>{g.invalid=true;};
  const changed=new MutationObserver(records=>{
    if(!usable(e) || describe(e)!==g.descriptor || records.some(r=>r.target===e || r.target===e.form ||
      Array.from(r.removedNodes).some(n=>n===e || n.contains(e))))g.invalid=true;
  });
  document.addEventListener('focusin',moved,true);document.addEventListener('focusout',moved,true);
  for(const event of ['pagehide','hashchange','popstate'])window.addEventListener(event,navigated,true);
  changed.observe(document,{subtree:true,attributes:true,childList:true});
  const timer=setTimeout(()=>g.dispose(),args.ttl);
  g.dispose=()=>{g.invalid=true;clearTimeout(timer);changed.disconnect();
    document.removeEventListener('focusin',moved,true);document.removeEventListener('focusout',moved,true);
    for(const event of ['pagehide','hashchange','popstate'])window.removeEventListener(event,navigated,true);
    if(globalThis.__furyCredentialTarget===g)delete globalThis.__furyCredentialTarget;};
  globalThis.__furyCredentialTarget=g;
  return {ready:true,field:(e.getAttribute('aria-label') || (e.labels && Array.from(e.labels,l=>l.textContent).join(' ')) || e.name || e.id || 'password').replace(/\s+/g,' ').trim().slice(0,100)};
"#;

const APPLY: &str = r#"
  const g=globalThis.__furyCredentialTarget;
  const valid=()=>g && g.id===args.id && !g.invalid && g.document===document && g.origin===args.origin &&
    location.origin===args.origin && location.href===g.url && performance.now()<g.expires &&
    document.hasFocus() && document.activeElement===g.node && usable(g.node) && describe(g.node)===g.descriptor;
  if(!valid()){if(g?.id===args.id)g.dispose();return {status:'rejected',code:'cred.fillTarget'};}
  try {
    const e=g.node;
    // Synchronous guard + native setter: no page callback or await between them.
    g.set.call(e,args.password);
    e.dispatchEvent(new Event('input',{bubbles:true,composed:true}));
    if(!valid() || e.value!==args.password)return {status:'unverified'};
    e.dispatchEvent(new Event('change',{bubbles:true}));
    return {status:valid() && e.value===args.password ? 'filled' : 'unverified'};
  }catch(_){return {status:'unverified'};}finally{g.dispose();}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    fn request(command: Value) -> Request {
        Request::parse(&json!({"id":"profile","tab_id":"tab","expected_run_id":uuid::Uuid::now_v7().to_string(),"command":command})).unwrap()
    }
    fn credential(site: &str) -> Credential {
        Credential {
            id: "login".into(),
            profile_id: "profile".into(),
            label: "account".into(),
            site: site.into(),
            username: Some("user".into()),
            password: Some("FIXTURE_SECRET".into()),
            totp: None,
            notes: String::new(),
        }
    }
    #[test]
    fn exact_origins_and_contents_are_bound_without_plaintext_metadata() {
        let c = credential("https://EXAMPLE.invalid:443/path");
        let origin = source(&c).unwrap();
        assert_eq!(origin, "https://example.invalid");
        for password in ["", "line\nfixture", "line\rfixture"] {
            let mut invalid = c.clone();
            invalid.password = Some(password.into());
            assert_eq!(
                source(&invalid).unwrap_err().to_string(),
                "cred.fillPassword"
            );
        }
        for site in [
            "",
            "javascript:alert(1)",
            "file:///tmp/fixture",
            "https://user:password@example.invalid",
            "data:text/plain,x",
        ] {
            assert!(source(&credential(site)).is_err(), "{site}");
        }
    }
    #[test]
    fn strict_native_requests_never_accept_secret_or_implicit_consent() {
        let r = request(json!({"action":"prepare","credential_id":"login"}));
        let mut value = json!({"id":r.id,"tab_id":r.tab_id,"expected_run_id":r.expected_run_id,"command":{"action":"prepare","credential_id":"login"}});
        for (key, data) in [
            ("password", json!("SECRET")),
            ("expected_run_id", json!("old")),
            ("tab_id", json!("../tab")),
        ] {
            let mut invalid = value.clone();
            invalid[key] = data;
            assert!(Request::parse(&invalid).is_err());
        }
        value["command"] = json!({"action":"use","grant_id":uuid::Uuid::now_v7().to_string(),"request_id":uuid::Uuid::now_v7().to_string(),"confirmed":false});
        assert_eq!(
            Request::parse(&value).unwrap_err().to_string(),
            "cred.fillConsent"
        );
        value["command"]["confirmed"] = json!(true);
        assert!(Request::parse(&value).is_ok());
        value["command"]["password"] = json!("SECRET");
        assert!(Request::parse(&value).is_err());
    }
    #[test]
    fn team_prepare_is_metadata_only_and_team_use_requires_the_exact_revision() {
        let profile = uuid::Uuid::now_v7().to_string();
        let credential = uuid::Uuid::now_v7().to_string();
        let revision = uuid::Uuid::now_v7().to_string();
        let run = uuid::Uuid::now_v7().to_string();
        let prepare = json!({
            "id":profile,"tab_id":"tab","expected_run_id":run,
            "command":{"action":"prepare","credential_id":credential},
            "team_credential":{"id":credential,"revision":revision,"site":"https://example.invalid/login"}
        });
        let parsed = Request::parse(&prepare).unwrap();
        assert!(parsed.is_team_request());
        assert!(parsed.team_credential.as_ref().unwrap().password.is_none());

        let mut secret_during_prepare = prepare.clone();
        secret_during_prepare["team_credential"]["password"] = json!("FIXTURE_SECRET");
        assert_eq!(Request::parse(&secret_during_prepare).unwrap_err().to_string(), "cred.fillArguments");

        let grant_id = uuid::Uuid::now_v7().to_string();
        let request_id = uuid::Uuid::now_v7().to_string();
        let use_request = json!({
            "id":profile,"tab_id":"tab","expected_run_id":run,
            "command":{"action":"use","grant_id":grant_id,"request_id":request_id,"confirmed":true},
            "team_credential":{"id":credential,"revision":revision,"site":"https://example.invalid/login","password":"FIXTURE_SECRET"}
        });
        let parsed_use = Request::parse(&use_request).unwrap();
        let mut grants = Grants::default();
        grants.records.insert(grant_id.clone(), Grant {
            tab:"tab".into(), credential:credential.clone(), fingerprint:[0;32],
            team_revision:Some(revision.clone()), origin:"https://example.invalid".into(),
            expires:Instant::now()+TTL, revoked:Default::default(), receipt:Default::default(),
        });
        assert!(grants.metadata(&parsed_use).unwrap().is_none());

        let mut stale_revision = use_request;
        stale_revision["team_credential"]["revision"] = json!(uuid::Uuid::now_v7().to_string());
        assert_eq!(grants.metadata(&Request::parse(&stale_revision).unwrap()).unwrap_err().to_string(), "cred.fillChanged");

        let revoke = json!({
            "id":profile,"tab_id":"tab","expected_run_id":run,
            "command":{"action":"revoke","grant_id":grant_id},
            "team_credential":{"id":credential,"revision":revision,"site":"https://example.invalid/login"}
        });
        assert!(Request::parse(&revoke).unwrap().is_team_request());
        let revoke_result = grants.metadata(&Request::parse(&revoke).unwrap()).unwrap().unwrap();
        assert_eq!(revoke_result["status"], "revoked");
        assert!(grants.records[&grant_id].revoked.load(std::sync::atomic::Ordering::SeqCst));
        let wrong_run = json!({"id":profile,"tab_id":"tab","expected_run_id":"wrong","command":{"action":"prepare","credential_id":credential}});
        assert!(Request::parse(&wrong_run).is_err());
    }
    #[test]
    fn receipts_survive_clones_cancellation_and_reject_cross_target_replay() {
        let id = uuid::Uuid::now_v7().to_string();
        let rid = uuid::Uuid::now_v7().to_string();
        let mut grants = Grants::default();
        grants.records.insert(
            id.clone(),
            Grant {
                tab: "tab".into(),
                credential: "login".into(),
                fingerprint: [0; 32],
                team_revision: None,
                origin: "https://example.invalid".into(),
                expires: Instant::now() + TTL,
                revoked: Default::default(),
                receipt: Default::default(),
            },
        );
        let mut original = grants.clone();
        let r = request(json!({"action":"use","grant_id":id,"request_id":rid,"confirmed":true}));
        assert!(grants.metadata(&r).unwrap().is_none());
        let unknown = json!({"grant_id":id,"status":"result_unknown"});
        *grants.records[&id].receipt.lock().unwrap() = Some((rid.clone(), unknown.clone()));
        assert_eq!(original.metadata(&r).unwrap(), Some(unknown));
        let different = request(
            json!({"action":"use","grant_id":id,"request_id":uuid::Uuid::now_v7().to_string(),"confirmed":true}),
        );
        assert!(original.metadata(&different).is_err());
        let mut other = r;
        other.tab_id = "peer".into();
        assert!(original.metadata(&other).is_err());
        let revoke = request(json!({"action":"revoke","grant_id":id}));
        assert_eq!(
            original.metadata(&revoke).unwrap().unwrap()["status"],
            "revoked"
        );
    }
    #[test]
    fn revocation_survives_cancelled_protocol_cleanup_without_state_writeback() {
        let id = uuid::Uuid::now_v7().to_string();
        let mut original = Grants::default();
        original.records.insert(
            id.clone(),
            Grant {
                tab: "tab".into(),
                credential: "login".into(),
                fingerprint: [0; 32],
                team_revision: None,
                origin: String::new(),
                expires: Instant::now() + TTL,
                revoked: Default::default(),
                receipt: Default::default(),
            },
        );
        let mut operation = original.clone();
        let revoke = request(json!({"action":"revoke","grant_id":id}));
        operation.metadata(&revoke).unwrap();
        drop(operation);
        let use_request = request(
            json!({"action":"use","grant_id":id,"request_id":uuid::Uuid::now_v7().to_string(),"confirmed":true}),
        );
        assert_eq!(
            original.metadata(&use_request).unwrap_err().to_string(),
            "cred.fillSpent"
        );
    }
    #[tokio::test]
    async fn an_unacknowledged_write_or_cancelled_future_cannot_be_replayed() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        for disconnect in [false, true] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("ws://{}/devtools/browser/fixture", listener.local_addr().unwrap());
            let (sent, received) = tokio::sync::oneshot::channel();
            let (release, released) = tokio::sync::oneshot::channel::<()>();
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    let result = match request["method"].as_str().unwrap() {
                        "Target.activateTarget" => json!({}),
                        "Page.getFrameTree" => json!({"frameTree":{"frame":{"id":"fixture"}}}),
                        "Page.createIsolatedWorld" => json!({"executionContextId":1}),
                        "Runtime.evaluate" => {
                            assert!(request["params"]["expression"].as_str().unwrap().contains("FIXTURE_SECRET"));
                            sent.send(()).unwrap();
                            let _ = released.await;
                            if disconnect {
                                socket.close(None).await.unwrap();
                            }
                            return;
                        }
                        _ => panic!("unexpected password protocol operation"),
                    };
                    socket.send(Message::Text(json!({"id":request["id"],"result":result}).to_string())).await.unwrap();
                }
                panic!("the password operation did not reach its write boundary");
            });
            let client = crate::cookies::Cdp::connect(&endpoint).await.unwrap();
            let mut page = Page {
                transport: super::super::Transport::Cdp {client:Box::new(client),session:"fixture".into()},
                target: "fixture".into(),
            };
            let id = uuid::Uuid::now_v7().to_string();
            let rid = uuid::Uuid::now_v7().to_string();
            let c = credential("https://example.invalid");
            let mut original = Grants::default();
            original.records.insert(id.clone(), Grant {
                tab:"tab".into(),credential:c.id.clone(),fingerprint:[0;32],origin:source(&c).unwrap(),
                team_revision:None,
                expires:Instant::now()+TTL,revoked:Default::default(),receipt:Default::default(),
            });
            let mut operation = original.clone();
            let r = request(json!({"action":"use","grant_id":id,"request_id":rid,"confirmed":true}));
            assert!(operation.metadata(&r).unwrap().is_none());
            let mut write = Box::pin(operation.dispatch(&mut page, &r, Some((c, [0;32]))));
            tokio::select! {
                outcome = tokio::time::timeout(Duration::from_secs(5), received) => { outcome.unwrap().unwrap(); },
                result = &mut write => panic!("write returned before the missing acknowledgement: {result:?}"),
            }
            let unknown = json!({"grant_id":id,"status":"result_unknown"});
            assert_eq!(original.metadata(&r).unwrap(), Some(unknown.clone()));
            let _ = release.send(());
            if disconnect {
                assert_eq!(tokio::time::timeout(Duration::from_secs(5), &mut write).await.unwrap().unwrap(), unknown);
            }
            // Simulate dispatch cancellation before cloned state is saved back.
            drop(write);
            drop(operation);
            tokio::time::timeout(Duration::from_secs(5), server).await.unwrap().unwrap();
            assert_eq!(original.metadata(&r).unwrap(), Some(unknown));
            let another = request(json!({"action":"use","grant_id":id,"request_id":uuid::Uuid::now_v7().to_string(),"confirmed":true}));
            assert_eq!(original.metadata(&another).unwrap_err().to_string(), "cred.fillSpent");
        }
    }
    #[test]
    fn expired_revoked_and_full_runs_do_not_reissue_authority() {
        let mut grants = Grants::default();
        for n in 0..MAX_GRANTS {
            let id = uuid::Uuid::now_v7().to_string();
            grants.records.insert(
                id.clone(),
                Grant {
                    tab: "tab".into(),
                    credential: "login".into(),
                    fingerprint: [0; 32],
                    team_revision: None,
                    origin: String::new(),
                    expires: Instant::now() - TTL,
                    revoked: Arc::new(AtomicBool::new(n % 2 == 0)),
                    receipt: Default::default(),
                },
            );
            let r = request(
                json!({"action":"use","grant_id":id,"request_id":uuid::Uuid::now_v7().to_string(),"confirmed":true}),
            );
            assert_eq!(
                grants.metadata(&r).unwrap_err().to_string(),
                "cred.fillSpent"
            );
        }
        assert_eq!(
            grants
                .metadata(&request(
                    json!({"action":"prepare","credential_id":"login"})
                ))
                .unwrap_err()
                .to_string(),
            "cred.fillLimit"
        );
    }
}
