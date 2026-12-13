// SPDX-License-Identifier: AGPL-3.0-or-later
//! Run-owned, single-claim Cookie transport on the existing profile relay.
//! No web message entrypoint, external server, retry or local-network bypass.
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use uuid::Uuid;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const WORKER: &str = include_str!("gecko-bridge/worker.js");

fn error() -> anyhow::Error {
    crate::ipc::Coded {
        code: "ck.outcomeUnknown",
        message: "ck.outcomeUnknown".into(),
    }
    .into()
}

struct Slot {
    id: Uuid,
    request: Option<Value>,
    response: Option<oneshot::Sender<Value>>,
}
pub(crate) struct Bridge {
    token: String,
    slot: Mutex<Option<Slot>>,
}
impl Bridge {
    pub(crate) fn new() -> Arc<Self> {
        use rand::RngCore;
        let mut bytes = [0; 32];
        rand::thread_rng().fill_bytes(&mut bytes);
        Arc::new(Self {
            token: bytes.iter().map(|b| format!("{b:02x}")).collect(),
            slot: Mutex::new(None),
        })
    }
    fn endpoint(&self) -> String {
        format!("http://fury.invalid/{}/gecko-cookies", self.token)
    }

    /// Exact secret route only. Ordinary unknown paths remain upstream traffic.
    pub(crate) fn matches(&self, target: &str, head: &str) -> bool {
        let endpoint = self.endpoint();
        target == endpoint
            || (target == format!("/{}/gecko-cookies", self.token)
                && head
                    .lines()
                    .skip(1)
                    .filter_map(|line| line.split_once(':'))
                    .filter(|(key, _)| key.eq_ignore_ascii_case("host"))
                    .map(|(_, value)| value.trim())
                    .collect::<Vec<_>>()
                    == ["fury.invalid"])
    }
    /// An internal credential is never forwarded, even to the wrong run/host.
    pub(crate) fn carries_capability(head: &str) -> bool {
        head.lines()
            .skip(1)
            .filter_map(|line| line.split_once(':'))
            .any(|(key, _)| key.eq_ignore_ascii_case("x-fury-cookie-bridge"))
    }
    pub(crate) async fn handle(
        &self,
        socket: &mut TcpStream,
        method: &str,
        target: &str,
        head: &str,
        mut body: Vec<u8>,
    ) -> Result<()> {
        let headers: Vec<_> = head
            .lines()
            .skip(1)
            .filter_map(|line| line.split_once(':'))
            .collect();
        let header = |name: &str| {
            headers
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.trim())
                .collect::<Vec<_>>()
        };
        let origins = header("origin");
        let authorized = self.matches(target, head)
            && header("host") == ["fury.invalid"]
            && header("x-fury-cookie-bridge") == [self.token.as_str()]
            && origins.len() <= 1
            && origins.iter().all(|origin| {
                reqwest::Url::parse(origin).is_ok_and(|url| {
                    url.scheme() == "moz-extension"
                        && url.host_str().is_some()
                        && url.username().is_empty()
                        && url.password().is_none()
                        && url.port().is_none()
                        && matches!(url.path(), "" | "/")
                        && url.query().is_none()
                        && url.fragment().is_none()
                })
            })
            && header("transfer-encoding").is_empty();
        let mut status = "400 Bad Request";
        let mut output = Value::Null;
        if !authorized {
            status = "404 Not Found";
        } else if method == "GET"
            && body.is_empty()
            && (header("content-length").is_empty() || header("content-length") == ["0"])
        {
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((id, request)) = slot
                .as_mut()
                .and_then(|slot| slot.request.take().map(|request| (slot.id, request)))
            {
                status = "200 OK";
                output = json!({"id":id,"request":request});
            } else {
                status = "204 No Content";
            }
        } else if method == "POST" && header("content-type") == ["application/json"] {
            let lengths = header("content-length");
            let length = if lengths.len() == 1 && lengths[0].bytes().all(|b| b.is_ascii_digit()) {
                lengths[0].parse::<usize>().ok()
            } else {
                None
            };
            if let Some(length) =
                length.filter(|length| *length > 0 && *length <= MAX_BYTES && body.len() <= *length)
            {
                let read = async {
                    let mut chunk = [0; 16384];
                    while body.len() < length {
                        let remaining = (length - body.len()).min(chunk.len());
                        let count = socket.read(&mut chunk[..remaining]).await?;
                        if count == 0 {
                            return Err(error());
                        }
                        body.extend_from_slice(&chunk[..count]);
                    }
                    Ok::<_, anyhow::Error>(())
                };
                if tokio::time::timeout(std::time::Duration::from_secs(5), read)
                    .await
                    .is_ok_and(|r| r.is_ok())
                {
                    if let Ok(reply) = serde_json::from_slice::<Value>(&body) {
                        let id = reply["id"].as_str().and_then(|id| Uuid::parse_str(id).ok());
                        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(slot) = slot
                            .as_mut()
                            .filter(|slot| Some(slot.id) == id && slot.request.is_none())
                        {
                            if reply
                                .as_object()
                                .is_some_and(|o| o.len() == 2 && o.contains_key("result"))
                            {
                                if let Some(sender) = slot.response.take() {
                                    let _ = sender.send(reply["result"].clone());
                                    status = "204 No Content";
                                }
                            }
                        }
                    }
                }
            }
        }
        let bytes = if status == "200 OK" {
            serde_json::to_vec(&output)?
        } else {
            Vec::new()
        };
        let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", bytes.len());
        socket.write_all(response.as_bytes()).await?;
        socket.write_all(&bytes).await?;
        Ok(())
    }

    fn begin(self: &Arc<Self>, request: Value) -> Result<(Claim, oneshot::Receiver<Value>)> {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(slot.is_none(), error());
        let id = Uuid::now_v7();
        let (sender, receiver) = oneshot::channel();
        *slot = Some(Slot {
            id,
            request: Some(request),
            response: Some(sender),
        });
        Ok((
            Claim {
                bridge: self.clone(),
                id,
            },
            receiver,
        ))
    }
}
struct Claim {
    bridge: Arc<Bridge>,
    id: Uuid,
}
impl Drop for Claim {
    fn drop(&mut self) {
        let mut slot = self.bridge.slot.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|slot| slot.id == self.id) {
            *slot = None;
        }
    }
}

type Registry = std::collections::HashMap<String, std::sync::Weak<Bridge>>;
static REGISTRY: std::sync::LazyLock<Mutex<Registry>> =
    std::sync::LazyLock::new(|| Mutex::new(Registry::new()));
pub(crate) struct Registration {
    ws: String,
    bridge: Arc<Bridge>,
}
pub(crate) fn register(ws: &str, bridge: Arc<Bridge>) -> Registration {
    REGISTRY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(ws.into(), Arc::downgrade(&bridge));
    Registration {
        ws: ws.into(),
        bridge,
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        let mut entries = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        if entries
            .get(&self.ws)
            .and_then(std::sync::Weak::upgrade)
            .is_some_and(|b| Arc::ptr_eq(&b, &self.bridge))
        {
            entries.remove(&self.ws);
        }
        self.bridge
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
    }
}
pub(crate) fn available(ws: &str) -> bool {
    get(ws).is_some()
}
fn get(ws: &str) -> Option<Arc<Bridge>> {
    REGISTRY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(ws)
        .and_then(std::sync::Weak::upgrade)
}

/// Only current managed runs reach the full native source. Original raw BiDi
/// consumers keep their explicit incomplete scope instead of inventing one.
pub(crate) async fn export(ws: &str) -> Result<Vec<Value>> {
    let answer = exchange(ws, json!({"action":"list"})).await?;
    let cookies = answer["cookies"].as_array().ok_or_else(error)?.clone();
    ensure!(cookies.len() <= 25000, error());
    Ok(cookies)
}
pub(crate) async fn write(ws: &str, cookies: &[Value]) -> Result<()> {
    ensure!(!cookies.is_empty() && cookies.len() <= 100, error());
    let request = json!({"action":"write","cookies":cookies});
    ensure!(serde_json::to_vec(&request)?.len() <= MAX_BYTES, error());
    exchange(ws, request).await.map(|_| ())
}
async fn exchange(ws: &str, request: Value) -> Result<Value> {
    let bridge = get(ws).ok_or_else(error)?;
    // Outer Cookie cancellation may stop awaiting, but it must not abandon an
    // installed privileged extension. This bounded owner completes cleanup.
    let ws = ws.to_owned();
    tokio::spawn(async move { exchange_owned(&ws, bridge, request).await })
        .await
        .map_err(|_| error())?
}
async fn exchange_owned(ws: &str, bridge: Arc<Bridge>, request: Value) -> Result<Value> {
    let (_claim, response) = bridge.begin(request)?;
    let mut client = crate::bidi::Client::connect(ws).await?;
    let result = async {
        let parent = crate::paths::data_dir()
            .join("support")
            .join("gecko-cookies");
        std::fs::create_dir_all(&parent)?;
        let package = crate::tmp::TempDir::create(parent.join(Uuid::now_v7().to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&*package, std::fs::Permissions::from_mode(0o700))?;
        }
        let id = format!("{}@fury.invalid", Uuid::now_v7());
        let manifest = json!({"manifest_version":2,"name":"Fury managed Cookie bridge","version":"1.0",
            "browser_specific_settings":{"gecko":{"id":id}},"permissions":["cookies","<all_urls>"],
            "background":{"scripts":["config.js","worker.js"],"persistent":true}});
        let config = format!(
            "const FURY_COOKIE_BRIDGE={};",
            json!({"url":bridge.endpoint(),"token":bridge.token})
        );
        for (name, bytes) in [
            ("manifest.json", serde_json::to_vec(&manifest)?),
            ("config.js", config.into_bytes()),
            ("worker.js", WORKER.as_bytes().to_vec()),
        ] {
            std::fs::write(package.join(name), &bytes)?;
            ensure!(std::fs::read(package.join(name))? == bytes, error());
        }
        let contexts = client.call("browser.getUserContexts", json!({})).await?;
        let contexts = contexts["userContexts"].as_array().ok_or_else(error)?;
        ensure!(contexts.len() <= 100, error());
        let mut tabs = Vec::new();
        let mut installed = false;
        let work = async {
            for context in contexts {
                let created = client.call("browsingContext.create", json!({"type":"tab","background":true,"userContext":context["userContext"]})).await?;
                tabs.push(created["context"].as_str().ok_or_else(error)?.to_owned());
            }
            // A lost reply may already have installed this fresh owned ID.
            installed = true;
            let installed_id = client.call("webExtension.install", json!({"extensionData":{"type":"path","path":package.to_string_lossy()}})).await?;
            ensure!(installed_id["extension"] == id, error());
            let answer = tokio::time::timeout(std::time::Duration::from_secs(15), response).await.map_err(|_|error())?.map_err(|_|error())?;
            ensure!(answer["ok"] == true, error());
            Ok::<_, anyhow::Error>(answer)
        }.await;
        let mut clean = true;
        if installed {
            clean &= client
                .call("webExtension.uninstall", json!({"extension":id}))
                .await
                .is_ok();
        }
        for tab in tabs {
            clean &= client
                .call("browsingContext.close", json!({"context":tab}))
                .await
                .is_ok();
        }
        ensure!(clean, error());
        work
    };
    let result = result.await;
    client.detach().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    async fn request(
        port: u16,
        bridge: &Bridge,
        method: &str,
        extra: &str,
        body: &[u8],
    ) -> (u16, Vec<u8>) {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let head = format!(
            "{method} {} HTTP/1.1\r\nHost: fury.invalid\r\nX-Fury-Cookie-Bridge: {}\r\n{extra}\r\n",
            bridge.endpoint(),
            bridge.token
        );
        socket.write_all(head.as_bytes()).await.unwrap();
        socket.write_all(body).await.unwrap();
        socket.shutdown().await.unwrap();
        let mut out = Vec::new();
        socket.read_to_end(&mut out).await.unwrap();
        let end = out.windows(4).position(|b| b == b"\r\n\r\n").unwrap() + 4;
        (
            std::str::from_utf8(&out[..end])
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse()
                .unwrap(),
            out[end..].to_vec(),
        )
    }
    #[tokio::test]
    async fn once_claim_exact_receipt_and_cancel_never_replay_payload() {
        let bridge = Bridge::new();
        let (port, relay) = crate::relay::Relay::new(crate::relay::Upstream::Direct)
            .cookie_bridge(Some(bridge.clone()))
            .serve(0)
            .await
            .unwrap();
        let result = async {
            let (claim, reply) = bridge.begin(json!({"action":"list"})).unwrap();
            assert_eq!(
                request(
                    port,
                    &bridge,
                    "GET",
                    "Origin: https://untrusted.invalid\r\n",
                    b""
                )
                .await
                .0,
                404
            );
            let (status, body) = request(port, &bridge, "GET", "", b"").await;
            assert_eq!(status, 200);
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap()["request"]["action"],
                "list"
            );
            assert_eq!(request(port, &bridge, "GET", "", b"").await.0, 204);
            let bytes =
                serde_json::to_vec(&json!({"id":claim.id,"result":{"ok":true,"cookies":[]}}))
                    .unwrap();
            let headers=format!("Content-Type: application/json\r\nContent-Length: {}\r\nOrigin: moz-extension://fixture\r\n",bytes.len());
            let wrong =
                serde_json::to_vec(&json!({"id":Uuid::now_v7(),"result":{"ok":true,"cookies":[]}}))
                    .unwrap();
            let wrong_headers = format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                wrong.len()
            );
            assert_eq!(
                request(port, &bridge, "POST", &wrong_headers, &wrong)
                    .await
                    .0,
                400
            );
            assert_eq!(
                request(port, &bridge, "POST", &headers, &bytes).await.0,
                204
            );
            assert_eq!(reply.await.unwrap()["ok"], true);
            assert_eq!(
                request(port, &bridge, "POST", &headers, &bytes).await.0,
                400
            );
            drop(claim);
            let (claim, reply) = bridge.begin(json!({"action":"list"})).unwrap();
            drop(claim);
            assert!(reply.await.is_err());
            assert_eq!(request(port, &bridge, "GET", "", b"").await.0, 204);
        };
        tokio::time::timeout(std::time::Duration::from_secs(8), result)
            .await
            .unwrap();
        relay.abort();
        let _ = relay.await;
    }
    #[tokio::test]
    async fn framing_limits_and_registration_lifetime_fail_closed() {
        let bridge = Bridge::new();
        let registration = register("fixture", bridge.clone());
        assert!(available("fixture"));
        let (claim, reply) = bridge.begin(json!({"action":"list"})).unwrap();
        assert!(bridge.begin(json!({"action":"list"})).is_err());
        let (port, relay) = crate::relay::Relay::new(crate::relay::Upstream::Direct)
            .cookie_bridge(Some(bridge.clone()))
            .serve(0)
            .await
            .unwrap();
        for headers in [
            "Transfer-Encoding: chunked\r\nContent-Length: 2\r\n",
            "Content-Length: 2\r\nContent-Length: 2\r\n",
            "Content-Length: 16777217\r\n",
            "Content-Length: +2\r\n",
            "Content-Length: 1\r\n",
            "Content-Length: 3\r\n",
        ] {
            assert_ne!(
                request(
                    port,
                    &bridge,
                    "POST",
                    &format!("Content-Type: application/json\r\n{headers}"),
                    b"{}"
                )
                .await
                .0,
                204
            );
        }
        for extra in [
            "Host: evil.invalid\r\n",
            "Content-Length: 0\r\nContent-Length: 0\r\n",
            "Origin: moz-extension://fixture/path\r\n",
            "Origin: moz-extension://fixture@evil.invalid\r\n",
            "Origin: moz-extension://fixture\r\nOrigin: moz-extension://fixture\r\n",
            "Origin: moz-extension://fixture?query\r\n",
        ] {
            assert_ne!(request(port, &bridge, "GET", extra, b"").await.0, 200);
        }
        assert!(bridge
            .slot
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .request
            .is_some());
        drop(registration);
        assert!(!available("fixture"));
        assert!(reply.await.is_err());
        drop(claim);
        relay.abort();
        let _ = relay.await;
    }
    #[test]
    fn random_capability_is_separate_from_start_page_and_not_a_web_entry() {
        let first = Bridge::new();
        let second = Bridge::new();
        assert_ne!(first.token, second.token);
        assert!(!first.matches(&second.endpoint(), "Host: fury.invalid\r\n"));
        assert!(!first.matches(
            &first.endpoint().replace("fury.invalid", "evil.invalid"),
            "Host: evil.invalid\r\n"
        ));
        assert!(!WORKER.contains("onMessage"));
        assert!(!WORKER.contains("eval("));
    }

    #[tokio::test]
    async fn foreign_capability_never_forwards_and_registration_replacement_is_owned() {
        let first = Bridge::new();
        let second = Bridge::new();
        let old = register("fixture-replaced", first.clone());
        let current = register("fixture-replaced", second.clone());
        drop(old);
        assert!(Arc::ptr_eq(&get("fixture-replaced").unwrap(), &second));
        let (_claim, reply) = second.begin(json!({"action":"list"})).unwrap();
        let (port, relay) = crate::relay::Relay::new(crate::relay::Upstream::Direct)
            .cookie_bridge(Some(second.clone()))
            .serve(0)
            .await
            .unwrap();
        assert_eq!(request(port, &first, "GET", "", b"").await.0, 404);
        assert!(second
            .slot
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .request
            .is_some());
        drop(current);
        assert!(!available("fixture-replaced"));
        assert!(reply.await.is_err());
        relay.abort();
        let _ = relay.await;
    }
}
