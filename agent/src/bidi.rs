// SPDX-License-Identifier: AGPL-3.0-or-later
//! Native WebDriver BiDi. It never advertises a Gecko socket as CDP.
use anyhow::{ensure, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;
type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
pub fn is_endpoint(ws: &str) -> bool {
    ws.ends_with("/session")
}
pub struct Client {
    socket: Option<Socket>,
    next: u64,
    owned: bool,
    pub browser_version: Option<String>,
}
impl Client {
    pub async fn connect(ws: &str) -> Result<Self> {
        let parsed = reqwest::Url::parse(ws)?;
        ensure!(
            parsed.scheme() == "ws"
                && parsed.host_str() == Some("127.0.0.1")
                && parsed.port().is_some()
                && parsed.path() == "/session"
                && parsed.query().is_none(),
            "core.protocolUnsupported"
        );
        let (socket, _) = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            tokio_tungstenite::connect_async(ws),
        )
        .await??;
        let mut client = Self {
            socket: Some(socket),
            next: 1,
            owned: false,
            browser_version: None,
        };
        let session = client
            .call(
                "session.new",
                json!({"capabilities":{"alwaysMatch":{"acceptInsecureCerts":false}}}),
            )
            .await?;
        client.browser_version = session["capabilities"]["browserVersion"]
            .as_str()
            .map(str::to_owned);
        client.owned = true;
        Ok(client)
    }
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next;
        self.next += 1;
        let socket = self.socket.as_mut().context("core.protocolUnsupported")?;
        let action = async {
            socket
                .send(Message::Text(
                    json!({"id":id,"method":method,"params":params}).to_string(),
                ))
                .await?;
            while let Some(message) = socket.next().await {
                if let Message::Text(text) = message? {
                    ensure!(text.len() <= 16 * 1024 * 1024, "wf.valueLimit");
                    let value: Value = serde_json::from_str(&text)?;
                    if value["id"] != id {
                        continue;
                    }
                    // Never echo upstream messages: a failure can contain text
                    // entered into a password or an authenticated page address.
                    ensure!(value["type"] == "success", "core.browserOperationFailed");
                    return Ok(value["result"].clone());
                }
            }
            anyhow::bail!("core.browserClosed")
        };
        tokio::time::timeout(std::time::Duration::from_secs(25), action)
            .await
            .context("core.browserTimeout")?
    }
    pub async fn context(&mut self) -> Result<String> {
        let tree = self.call("browsingContext.getTree", json!({})).await?;
        tree["contexts"]
            .as_array()
            .and_then(|items| items.first())
            .and_then(|c| c["context"].as_str())
            .map(str::to_owned)
            .context("core.browserClosed")
    }
    pub async fn eval(&mut self, context: &str, expression: &str) -> Result<Value> {
        self.evaluate(context, expression, true).await
    }
    pub async fn evaluate(
        &mut self,
        context: &str,
        expression: &str,
        isolated: bool,
    ) -> Result<Value> {
        let mut target = json!({"context":context});
        if isolated {
            target["sandbox"] = json!("fury");
        }
        let answer=self.call("script.evaluate",json!({"expression":expression,"target":target,"awaitPromise":true,"resultOwnership":"none"})).await?;
        ensure!(answer["type"] == "success", "core.browserOperationFailed");
        decode(&answer["result"], 0)
    }
    pub async fn navigate(&mut self, context: &str, url: &str) -> Result<Value> {
        self.call(
            "browsingContext.navigate",
            json!({"context":context,"url":url,"wait":"complete"}),
        )
        .await
    }
    pub async fn actions(&mut self, context: &str, actions: Value) -> Result<Value> {
        self.call(
            "input.performActions",
            json!({"context":context,"actions":actions}),
        )
        .await
    }
    pub async fn detach(mut self) {
        if self.owned {
            let _ = self.call("session.end", json!({})).await;
            self.owned = false;
        }
        if let Some(mut socket) = self.socket.take() {
            let _ = socket.close(None).await;
        }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }
        if let Some(mut socket) = self.socket.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let id = self.next;
                handle.spawn(async move {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), async {
                        socket
                            .send(Message::Text(
                                json!({"id":id,"method":"session.end","params":{}}).to_string(),
                            ))
                            .await?;
                        while let Some(message) = socket.next().await {
                            if let Message::Text(text) = message? {
                                if serde_json::from_str::<Value>(&text)
                                    .ok()
                                    .is_some_and(|v| v["id"] == id)
                                {
                                    break;
                                }
                            }
                        }
                        socket.close(None).await
                    })
                    .await;
                });
            }
        }
    }
}
fn decode(value: &Value, depth: usize) -> Result<Value> {
    ensure!(depth <= 16, "wf.valueLimit");
    Ok(match value["type"].as_str().unwrap_or("") {
        "null" | "undefined" => Value::Null,
        "string" | "boolean" | "number" => value["value"].clone(),
        "array" => Value::Array(
            value["value"]
                .as_array()
                .context("core.browserOperationFailed")?
                .iter()
                .map(|v| decode(v, depth + 1))
                .collect::<Result<_>>()?,
        ),
        "object" => {
            let mut object = serde_json::Map::new();
            for pair in value["value"]
                .as_array()
                .context("core.browserOperationFailed")?
            {
                let key = pair[0].as_str().context("core.browserOperationFailed")?;
                object.insert(key.into(), decode(&pair[1], depth + 1)?);
            }
            Value::Object(object)
        }
        _ => anyhow::bail!("core.browserOperationFailed"),
    })
}
pub async fn close(ws: &str) -> Result<()> {
    let mut client = Client::connect(ws).await?;
    let result = client.call("browser.close", json!({})).await;
    client.owned = false;
    result.map(|_| ())
}
pub async fn export(ws: &str) -> Result<Vec<Value>> {
    let mut client = Client::connect(ws).await?;
    let result = client.call("storage.getCookies", json!({})).await;
    client.detach().await;
    Ok(result?["cookies"]
        .as_array()
        .context("core.browserOperationFailed")?
        .iter()
        .map(|cookie| {
            let mut out = cookie.clone();
            out["value"] = cookie["value"]["value"].clone();
            if let Some(expiry) = cookie.get("expiry") {
                out["expires"] = expiry.clone();
            }
            if let Some(same) = cookie["sameSite"].as_str() {
                match same {
                    "lax" => out["sameSite"] = json!("Lax"),
                    "strict" => out["sameSite"] = json!("Strict"),
                    "none" => out["sameSite"] = json!("None"),
                    _ => {
                        out.as_object_mut().unwrap().remove("sameSite");
                    }
                }
            }
            out
        })
        .collect())
}
pub async fn import(ws: &str, cookies: &[Value]) -> Result<crate::cookies::Imported> {
    let prepared = crate::cookies::prepare(cookies)?;
    ensure!(!prepared.is_empty(), "wf.input");
    let mut client = Client::connect(ws).await?;
    let result=async{
        for cookie in &prepared{
            let url=cookie["url"].as_str().and_then(|u|reqwest::Url::parse(u).ok());
            let domain=cookie["domain"].as_str().or_else(||url.as_ref().and_then(|u|u.host_str())).context("wf.input")?;
            let mut out=json!({"name":cookie["name"],"value":{"type":"string","value":cookie["value"]},"domain":domain,
                "path":cookie["path"].as_str().unwrap_or("/"),"secure":cookie["secure"].as_bool().unwrap_or(false),"httpOnly":cookie["httpOnly"].as_bool().unwrap_or(false)});
            if let Some(expiry)=cookie["expires"].as_f64().filter(|n|*n>0.0){out["expiry"]=json!(expiry as u64);}
            if let Some(same)=cookie["sameSite"].as_str(){out["sameSite"]=json!(same.to_ascii_lowercase());}
            client.call("storage.setCookie",json!({"cookie":out})).await?;
        }
        Ok(crate::cookies::Imported{accepted:prepared.len(),skipped:cookies.len()-prepared.len(),session_only:prepared.iter().filter(|c|c.get("expires").is_none()).count()})
    }.await;
    client.detach().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_values_preserve_types_without_evaluating_strings() {
        let input = json!({"type":"object","value":[["x",{"type":"array","value":[{"type":"string","value":"{{text}}"},{"type":"number","value":7},{"type":"null"}]}],["yes",{"type":"boolean","value":true}]]});
        assert_eq!(
            decode(&input, 0).unwrap(),
            json!({"x":["{{text}}",7,null],"yes":true})
        );
        assert!(decode(&json!({"type":"node"}), 0).is_err());
    }

    #[tokio::test]
    async fn default_samesite_roundtrip_does_not_invent_an_insecure_none_cookie() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/session", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut imported = None;
            for _ in 0..2 {
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    let method = request["method"].as_str().unwrap();
                    let result = match method {
                        "session.new" => json!({"capabilities":{"browserVersion":"159.0-beta.43"}}),
                        "storage.getCookies" => {
                            json!({"cookies":[{"name":"account","value":{"type":"string","value":"fixture"},"domain":"check.invalid","secure":false,"sameSite":"default","path":"/"}]})
                        }
                        "storage.setCookie" => {
                            imported = Some(request["params"]["cookie"].clone());
                            json!({})
                        }
                        _ => json!({}),
                    };
                    socket
                        .send(Message::Text(
                            json!({"type":"success","id":request["id"],"result":result})
                                .to_string(),
                        ))
                        .await
                        .unwrap();
                    if method == "session.end" {
                        break;
                    }
                }
            }
            imported.unwrap()
        });
        let cookies = export(&endpoint).await.unwrap();
        assert!(cookies[0].get("sameSite").is_none());
        assert_eq!(import(&endpoint, &cookies).await.unwrap().accepted, 1);
        let cookie = server.await.unwrap();
        assert_eq!(cookie["secure"], false);
        assert!(cookie.get("sameSite").is_none());
        assert_eq!(cookie["value"]["value"], "fixture");
    }
}
