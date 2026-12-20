// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Driving the page of an open profile: go to an address, read what is there,
//! click, type, take a picture.
//!
//! This is what an assistant connected over MCP needs to do the thing people
//! actually ask it for -- "open the profiles tagged warm, check the inbox,
//! close them" -- and it is the part competitors sell as an "AI agent" running
//! on their servers. Here it runs on the operator's machine, against a browser
//! started with the debugging port on loopback (`profile.launch` with `cdp`).
//!
//! Same discipline as warm.rs: `Runtime.enable` is never called, and scripts
//! run in an isolated world rather than the page's own, so a page cannot see
//! our functions, our globals or our stack frames. The DOM is shared, which is
//! all reading and clicking need. Clicks are real input events at the
//! element's position, not `element.click()`, which a page can tell apart.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::cookies::Cdp;
pub(crate) mod console;
pub(crate) mod credential;
pub(crate) mod form;
pub(crate) mod har;
pub(crate) mod network;
pub(crate) mod tabs;
pub(crate) mod upload;

/// How much page text one read returns unless asked for more. A long article
/// is hundreds of kilobytes, and the model on the other end pays for each one.
const DEFAULT_TEXT: usize = 8000;
const MAX_TEXT: usize = 100_000;
/// Interactive elements listed per read. A results page can have thousands of
/// links; the first ones in document order are the ones a person would see.
const MAX_ELEMENTS: usize = 200;

/// The elements a person could act on, in document order. One expression for
/// both reading and clicking, so index N means the same element in both.
const ELEMENTS: &str = r#"(() => {
  const sel = 'a[href], button, input:not([type=hidden]), textarea, select, summary, [role=button], [role=link], [role=tab], [role=menuitem], [role=checkbox], [contenteditable=""], [contenteditable=true]';
  return Array.from(document.querySelectorAll(sel)).filter(e => {
    const r = e.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) return false;
    const s = getComputedStyle(e);
    return s.visibility !== 'hidden' && s.display !== 'none';
  });
})()"#;

/// `background`: the profile was started with MCP's background start, so its
/// window is not the active one and the page knows it — document.hasFocus() is
/// false and focus moved away. Clicks and keystrokes arriving at a page that
/// has no focus are not something a person can produce, so for as long as this
/// session is attached Chrome is told to treat the page as focused
/// (Emulation.setFocusEmulationEnabled, upstream's own answer for driving
/// windows that are not in front). It ends with the detach below, and the page
/// sees a focus/blur pair around the action, as it would around somebody
/// switching to the window, doing one thing and switching back.
pub async fn dispatch(
    method: &str,
    ws: &str,
    params: &Value,
    background: bool,
    state: &mut tabs::State,
) -> anyhow::Result<Value> {
    if method == "page.upload" {
        if let Some(value) = state.uploads.metadata(params)? {
            return Ok(value);
        }
    }
    let form_request = (method == "page.form")
        .then(|| form::Request::parse(params))
        .transpose()?;
    let network_request = (method == "page.network")
        .then(|| network::Request::parse(params))
        .transpose()?;
    let mut page = state
        .page(
            ws,
            params.get("tab_id").and_then(Value::as_str),
            method != "page.navigate" || params.get("tab_id").is_some(),
        )
        .await?;
    if background && method != "page.network" && !crate::bidi::is_endpoint(ws) {
        // Not fatal: without it the action still happens, only from a page
        // that thinks it is unfocused.
        if let Err(e) = page
            .call(
                "Emulation.setFocusEmulationEnabled",
                json!({ "enabled": true }),
            )
            .await
        {
            tracing::warn!(
                error = format!("{e:#}"),
                "could not give the background page focus"
            );
        }
    }
    let out = match method {
        "page.navigate" => {
            let url = params
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            page.navigate(url).await
        }
        "page.read" => {
            let max = params
                .get("max_chars")
                .and_then(Value::as_u64)
                .map(|n| (n as usize).min(MAX_TEXT))
                .unwrap_or(DEFAULT_TEXT);
            page.read(max).await
        }
        "page.click" => page.click(element(params)?).await,
        "page.type" => {
            let text = params
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let target = params
                .get("element")
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            let submit = params
                .get("submit")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            page.type_text(target, text, submit).await
        }
        "page.screenshot" => page.screenshot().await,
        "page.form" => form::apply(&mut page, form_request.as_ref().unwrap()).await,
        "page.upload" => state.uploads.dispatch(&mut page, params).await,
        "page.network" => network::read(&mut page, network_request.as_ref().unwrap()).await,
        other => anyhow::bail!("no page method {other:?}"),
    };
    let target = page.target.clone();
    page.detach().await;
    out.map(|mut value| {
        if let Some(object) = value.as_object_mut() {
            object.insert("tab_id".into(), json!(target));
        }
        value
    })
}

fn element(params: &Value) -> anyhow::Result<usize> {
    params
        .get("element")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .ok_or_else(|| anyhow::anyhow!("element: the number from read_page is required"))
}

/// Accepts what a person would type in an address bar.
pub fn normalise(url: &str) -> anyhow::Result<String> {
    let url = url.trim();
    if url.is_empty() {
        anyhow::bail!("url is empty");
    }
    // A scheme is letters then a colon not followed by a port number:
    // "javascript:x" has one, "localhost:3000" does not.
    let has_scheme = url.contains("://")
        || url.split_once(':').is_some_and(|(head, rest)| {
            head.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && head
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
                && !rest.starts_with(|c: char| c.is_ascii_digit())
        });
    let full = if has_scheme {
        url.to_string()
    } else {
        format!("https://{url}")
    };
    // chrome:// and file:// reach the browser and the disk rather than a site,
    // and nothing an assistant was asked to do on the web needs either.
    let scheme = full
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    anyhow::ensure!(
        matches!(scheme.as_str(), "http" | "https") || full == "about:blank",
        "page.siteAddressRequired"
    );
    let parsed = reqwest::Url::parse(&full).map_err(|_| anyhow::anyhow!("page.invalidAddress"))?;
    anyhow::ensure!(
        parsed.username().is_empty() && parsed.password().is_none(),
        "page.addressCredentials"
    );
    anyhow::ensure!(
        full == "about:blank" || parsed.host_str().is_some(),
        "page.invalidAddress"
    );
    Ok(full)
}

pub(crate) enum Transport {
    Cdp { client: Box<Cdp>, session: String },
    Bidi { client: crate::bidi::Client },
}
pub(crate) struct Page {
    pub(crate) transport: Transport,
    pub(crate) target: String,
}

impl Page {
    /// Legacy task/warming callers keep their initial-page entry point. MCP
    /// supplies its exact run-local selection through attach_to instead.
    pub(crate) async fn attach(ws: &str) -> anyhow::Result<Self> {
        Self::attach_to(ws, None, false).await
    }

    async fn attach_to(ws: &str, target: Option<&str>, sites_only: bool) -> anyhow::Result<Self> {
        tabs::Client::connect(ws)
            .await?
            .into_page(target, sites_only)
            .await
    }

    async fn activate(&mut self) -> anyhow::Result<()> {
        match &mut self.transport {
            Transport::Cdp { client, .. } => {
                timed(
                    client,
                    None,
                    "Target.activateTarget",
                    json!({"targetId":self.target}),
                )
                .await?;
            }
            Transport::Bidi { client } => {
                client
                    .call("browsingContext.activate", json!({"context":self.target}))
                    .await?;
            }
        }
        Ok(())
    }

    pub(crate) async fn detach(self) {
        match self.transport {
            Transport::Bidi { client } => client.detach().await,
            Transport::Cdp {
                mut client,
                session,
            } => {
                let _ = timed(
                    &mut client,
                    None,
                    "Target.detachFromTarget",
                    json!({"sessionId":session}),
                )
                .await;
            }
        }
    }
    pub(crate) async fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        match &mut self.transport {
            Transport::Cdp { client, session } => {
                timed(client, Some(session), method, params).await
            }
            Transport::Bidi { .. } => anyhow::bail!("core.protocolUnsupported"),
        }
    }

    /// A script's value, run in a world of its own. A fresh world per call:
    /// one made earlier dies with the document it was made for.
    pub(crate) async fn eval(&mut self, expression: &str) -> anyhow::Result<Value> {
        if let Transport::Bidi { client } = &mut self.transport {
            return client.eval(&self.target, expression).await;
        }
        let context = self.isolated_context().await?;
        let r = self
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "contextId": context,
                    "returnByValue": true,
                    "awaitPromise": true,
                }),
            )
            .await?;
        if let Some(e) = r.get("exceptionDetails") {
            let text = e
                .pointer("/exception/description")
                .or_else(|| e.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("the script failed");
            anyhow::bail!("{text}");
        }
        Ok(r.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }

    pub(super) async fn isolated_context(&mut self) -> anyhow::Result<i64> {
        let tree = self.call("Page.getFrameTree", json!({})).await?;
        let frame = tree
            .pointer("/frameTree/frame/id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("the tab has no main frame"))?
            .to_string();
        let world = self
            .call(
                "Page.createIsolatedWorld",
                json!({ "frameId": frame, "worldName": "fury", "grantUniveralAccess": false }),
            )
            .await?;
        world
            .get("executionContextId")
            .and_then(Value::as_i64)
            .ok_or_else(|| anyhow::anyhow!("the page refused a script context"))
    }

    async fn where_am_i(&mut self) -> Value {
        self.eval("({ url: location.href, title: document.title })")
            .await
            .unwrap_or_else(|_| json!({}))
    }

    pub(crate) async fn navigate(&mut self, url: &str) -> anyhow::Result<Value> {
        let url = normalise(url)?;
        if let Transport::Bidi { client } = &mut self.transport {
            client.navigate(&self.target, &url).await?;
            return Ok(self.where_am_i().await);
        }
        let r = self.call("Page.navigate", json!({ "url": url })).await?;
        if let Some(e) = r.get("errorText").and_then(Value::as_str) {
            // net::ERR_PROXY_CONNECTION_FAILED and friends: the proxy, not the
            // site, and the assistant should say so rather than retry.
            anyhow::bail!("could not open {url}: {e}");
        }
        self.settle(Duration::from_secs(20)).await;
        Ok(self.where_am_i().await)
    }

    /// Until the document says it has loaded, or the time is up. A page that
    /// keeps a connection open never reaches "complete", and is still usable.
    async fn settle(&mut self, within: Duration) {
        let start = Instant::now();
        // The old document can still answer "complete" for a moment.
        tokio::time::sleep(Duration::from_millis(300)).await;
        while start.elapsed() < within {
            if let Ok(Value::String(s)) = self.eval("document.readyState").await {
                if s == "complete" {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn read(&mut self, max_chars: usize) -> anyhow::Result<Value> {
        form::read(self, max_chars).await
    }

    /// Where element N is, after bringing it into view.
    async fn locate(&mut self, n: usize) -> anyhow::Result<(f64, f64)> {
        let script = format!(
            r#"(() => {{
  const e = {ELEMENTS}[{n}];
  if (!e) return null;
  e.scrollIntoView({{ block: 'center', inline: 'center' }});
  const r = e.getBoundingClientRect();
  return {{ x: r.left + r.width / 2, y: r.top + r.height / 2 }};
}})()"#
        );
        let at = self.eval(&script).await?;
        match (at.get("x").and_then(Value::as_f64), at.get("y").and_then(Value::as_f64)) {
            (Some(x), Some(y)) => Ok((x, y)),
            _ => anyhow::bail!(
                "there is no element {n} on the page now; read_page again, the page may have changed"
            ),
        }
    }

    pub(crate) async fn click_at(&mut self, x: f64, y: f64) -> anyhow::Result<()> {
        if let Transport::Bidi { client } = &mut self.transport {
            client.actions(&self.target,json!([{"type":"pointer","id":"fury-mouse","parameters":{"pointerType":"mouse"},"actions":[
                {"type":"pointerMove","x":x.round(),"y":y.round(),"duration":0,"origin":"viewport"},
                {"type":"pointerDown","button":0},{"type":"pointerUp","button":0}]}])).await?;
            return Ok(());
        }
        self.call(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": x, "y": y }),
        )
        .await?;
        for kind in ["mousePressed", "mouseReleased"] {
            self.call(
                "Input.dispatchMouseEvent",
                json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 }),
            )
            .await?;
        }
        Ok(())
    }

    async fn click(&mut self, n: usize) -> anyhow::Result<Value> {
        let (x, y) = self.locate(n).await?;
        self.click_at(x, y).await?;
        // A click that navigates needs the new page to exist before the next
        // read; one that does not costs a short wait.
        self.settle(Duration::from_secs(10)).await;
        Ok(self.where_am_i().await)
    }

    pub(crate) async fn type_text(
        &mut self,
        target: Option<usize>,
        text: &str,
        submit: bool,
    ) -> anyhow::Result<Value> {
        if let Some(n) = target {
            // A native pointer acknowledgement is not proof that focus moved
            // (notably in background/virtual-screen windows). Bind the node
            // before the click; never type into a previous or replacement field.
            let token = json!(uuid::Uuid::now_v7().to_string());
            let capture = format!(
                r#"(() => {{const node={ELEMENTS}[{n}];if(!node)return false;globalThis.__furyTypingTarget={{token:{token},node,document}};return true;}})()"#
            );
            anyhow::ensure!(self.eval(&capture).await? == true, "page.inputNotFocused");
            let (x, y) = self.locate(n).await?;
            self.click_at(x, y).await?;
            let focus = format!(
                r#"(() => {{const saved=globalThis.__furyTypingTarget;delete globalThis.__furyTypingTarget;
              if(!saved || saved.token!=={token} || saved.document!==document || saved.node!=={ELEMENTS}[{n}] || !saved.node.isConnected)return false;
              const e=saved.node;if(e.matches(':disabled') || e.readOnly || e.closest('[inert]') || !(e.tagName==='INPUT' && e.type!=='file' || e.tagName==='TEXTAREA' || e.isContentEditable))return false;
              e.focus({{preventScroll:true}});return document.activeElement===e;}})()"#
            );
            anyhow::ensure!(self.eval(&focus).await? == true, "page.inputNotFocused");
        }
        if let Transport::Bidi { client } = &mut self.transport {
            let mut keys = Vec::new();
            for ch in text.chars() {
                keys.push(json!({"type":"keyDown","value":ch.to_string()}));
                keys.push(json!({"type":"keyUp","value":ch.to_string()}));
            }
            if submit {
                keys.push(json!({"type":"keyDown","value":"\u{e007}"}));
                keys.push(json!({"type":"keyUp","value":"\u{e007}"}));
            }
            if !keys.is_empty() {
                client
                    .actions(
                        &self.target,
                        json!([{"type":"key","id":"fury-keyboard","actions":keys}]),
                    )
                    .await?;
            }
            return Ok(self.where_am_i().await);
        }
        if !text.is_empty() {
            self.call("Input.insertText", json!({ "text": text }))
                .await?;
        }
        if submit {
            for kind in ["keyDown", "keyUp"] {
                self.call(
                    "Input.dispatchKeyEvent",
                    json!({
                        "type": kind, "key": "Enter", "code": "Enter",
                        "windowsVirtualKeyCode": 13, "nativeVirtualKeyCode": 13,
                        "text": if kind == "keyDown" { "\r" } else { "" },
                    }),
                )
                .await?;
            }
            self.settle(Duration::from_secs(15)).await;
        }
        Ok(self.where_am_i().await)
    }

    pub(crate) async fn scroll(&mut self, x: f64, y: f64, dy: f64) -> anyhow::Result<()> {
        match &mut self.transport {
            Transport::Bidi { client } => {
                client.actions(&self.target,json!([{"type":"wheel","id":"fury-wheel","actions":[{"type":"scroll","x":x as i64,"y":y as i64,"deltaX":0,"deltaY":dy as i64,"duration":0,"origin":"viewport"}]}])).await?;
            }
            Transport::Cdp { client, session } => {
                timed(
                    client,
                    Some(session),
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseWheel","x":x,"y":y,"deltaX":0,"deltaY":dy}),
                )
                .await?;
            }
        }
        Ok(())
    }
    pub(crate) async fn cookie_count(&mut self) -> usize {
        let response = match &mut self.transport {
            Transport::Bidi { client } => client.call("storage.getCookies", json!({})).await,
            Transport::Cdp { client, .. } => {
                timed(client, None, "Storage.getCookies", json!({})).await
            }
        };
        response
            .ok()
            .and_then(|v| v["cookies"].as_array().map(Vec::len))
            .unwrap_or(0)
    }
    pub(crate) async fn select_all(&mut self) -> anyhow::Result<()> {
        if let Transport::Bidi { client } = &mut self.transport {
            let modifier = if cfg!(target_os = "macos") {
                "\u{e03d}"
            } else {
                "\u{e009}"
            };
            client.actions(&self.target,json!([{"type":"key","id":"fury-keyboard","actions":[{"type":"keyDown","value":modifier},{"type":"keyDown","value":"a"},{"type":"keyUp","value":"a"},{"type":"keyUp","value":modifier}]}])).await?;
        } else {
            for kind in ["keyDown", "keyUp"] {
                self.call("Input.dispatchKeyEvent",json!({"type":kind,"key":"a","code":"KeyA","windowsVirtualKeyCode":65,"modifiers":if cfg!(target_os="macos"){4}else{2}})).await?;
            }
        }
        Ok(())
    }
    pub(crate) async fn screenshot(&mut self) -> anyhow::Result<Value> {
        if let Transport::Bidi { client } = &mut self.transport {
            client
                .call("browsingContext.activate", json!({"context":self.target}))
                .await?;
            let response=client.call("browsingContext.captureScreenshot",json!({"context":self.target,"format":{"type":"image/jpeg","quality":0.7},"origin":"viewport"})).await?;
            let data = response["data"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("wf.imageMissing"))?
                .to_string();
            let mut out = self.where_am_i().await;
            out["image"] = json!({"mime":"image/jpeg","data":data});
            return Ok(out);
        }
        // Bringing the tab forward first: a background tab paints nothing.
        // In a background start this switches the tab and nothing more: patch
        // 0305 keeps the window itself where it is (BrowserView::Activate).
        if let Transport::Cdp { client, .. } = &mut self.transport {
            let _ = timed(
                client,
                None,
                "Target.activateTarget",
                json!({"targetId":self.target}),
            )
            .await;
        }
        let r = self
            .call(
                "Page.captureScreenshot",
                json!({ "format": "jpeg", "quality": 70 }),
            )
            .await?;
        let data = r
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("the browser returned no picture"))?;
        let mut out = self.where_am_i().await;
        out["image"] = json!({ "mime": "image/jpeg", "data": data });
        Ok(out)
    }
}

/// A CDP call that gives up rather than hangs; see warm.rs for the call that
/// taught this.
async fn timed(
    cdp: &mut Cdp,
    session: Option<&str>,
    method: &str,
    params: Value,
) -> anyhow::Result<Value> {
    match tokio::time::timeout(
        Duration::from_secs(20),
        cdp.call_in(session, method, params),
    )
    .await
    {
        Ok(r) => r,
        Err(_) => anyhow::bail!("{method} timed out"),
    }
}

#[cfg(test)]
mod tests {
    use super::normalise;

    #[test]
    fn addresses_are_taken_as_a_person_types_them() {
        assert_eq!(normalise("example.com").unwrap(), "https://example.com");
        assert_eq!(normalise(" http://a.b/c ").unwrap(), "http://a.b/c");
        assert_eq!(normalise("about:blank").unwrap(), "about:blank");
        assert_eq!(
            normalise("localhost:3000/x").unwrap(),
            "https://localhost:3000/x"
        );
    }

    #[test]
    fn the_disk_and_the_browser_itself_are_not_sites() {
        assert!(normalise("file:///etc/passwd").is_err());
        assert!(normalise("chrome://settings").is_err());
        assert!(normalise("javascript:alert(1)").is_err());
        assert!(normalise("").is_err());
    }

    #[test]
    fn page_addresses_exclude_privileged_about_pages_and_embedded_credentials() {
        for address in [
            "about:config",
            "about:debugging",
            "about:addons",
            "http://user:PAGE_SECRET@127.0.0.1/",
            "https://",
        ] {
            let error = normalise(address)
                .expect_err("Only sites and about:blank belong to page automation");
            assert!(!error.to_string().contains("PAGE_SECRET"));
        }
    }
}
