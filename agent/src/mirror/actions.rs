// SPDX-License-Identifier: AGPL-3.0-or-later
//! Previewed window layout and per-member text operations; no automatic submission.
use super::*;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}
pub fn layout_plan(mode: &str, area: Bounds, n: usize) -> Result<Vec<Bounds>> {
    ensure!(
        n > 0
            && n <= MAX_MEMBERS
            && area.left.unsigned_abs() <= 32768
            && area.top.unsigned_abs() <= 32768
            && (360..=16384).contains(&area.width)
            && (260..=16384).contains(&area.height),
        "mir.layoutSpace"
    );
    let columns = match mode {
        "grid" => (n as f64).sqrt().ceil() as usize,
        "columns" => n,
        _ => anyhow::bail!("mir.invalid"),
    };
    let rows = n.div_ceil(columns);
    let width = area
        .width
        .checked_sub((columns as u32 - 1) * 8)
        .ok_or_else(|| anyhow::anyhow!("mir.layoutSpace"))?
        / columns as u32;
    let height = area
        .height
        .checked_sub((rows as u32 - 1) * 8)
        .ok_or_else(|| anyhow::anyhow!("mir.layoutSpace"))?
        / rows as u32;
    ensure!(width >= 360 && height >= 260, "mir.layoutSpace");
    Ok((0..n)
        .map(|i| Bounds {
            left: area.left + (i % columns) as i32 * (width as i32 + 8),
            top: area.top + (i / columns) as i32 * (height as i32 + 8),
            width,
            height,
        })
        .collect())
}
pub fn profile_ids(value: &Value, reconnecting: bool) -> Result<Vec<String>> {
    let ids: Vec<String> =
        serde_json::from_value(value.clone()).map_err(|_| anyhow::anyhow!("mir.invalid"))?;
    ensure!(
        ((if reconnecting { 1 } else { 2 })..=MAX_MEMBERS).contains(&ids.len()),
        "mir.count"
    );
    let mut seen = std::collections::HashSet::new();
    ensure!(
        ids.iter().all(|s| !s.is_empty()
            && s.len() <= 128
            && !s.chars().any(char::is_control)
            && seen.insert(s)),
        "mir.invalid"
    );
    Ok(ids)
}

impl Hub {
    fn check_revision(&self, revision: u64) -> Result<()> {
        ensure!(
            revision == self.revision.load(Ordering::SeqCst),
            "mir.changed"
        );
        Ok(())
    }
    pub async fn layout(&self, params: &Value) -> Result<Value> {
        let _control = self.control.lock().await;
        let revision = request_revision(params)?;
        self.check_revision(revision)?;
        let area: Bounds = serde_json::from_value(params["area"].clone())
            .map_err(|_| anyhow::anyhow!("mir.layoutSpace"))?;
        let targets = self.targets().await;
        let plans = layout_plan(params["mode"].as_str().unwrap_or(""), area, targets.len())?;
        if params["apply"].as_bool() != Some(true) {
            return Ok(
                json!({"revision":revision,"items":targets.iter().zip(&plans).map(|((id,_,_),bounds)|json!({"profile_id":id,"bounds":bounds})).collect::<Vec<_>>()}),
            );
        }
        let epoch = self.epoch.load(Ordering::SeqCst);
        let mut results = Vec::new();
        for ((id, _, target), bounds) in targets.iter().zip(plans) {
            if epoch != self.epoch.load(Ordering::SeqCst) || self.check_revision(revision).is_err()
            {
                results.push(json!({"profile_id":id,"ok":false,"code":"mir.changed"}));
                continue;
            }
            let operation = async {
                let window = self
                    .call(
                        id,
                        None,
                        "Browser.getWindowForTarget",
                        json!({"targetId":target}),
                    )
                    .await?;
                let window_id = window["windowId"]
                    .as_i64()
                    .ok_or_else(|| anyhow::anyhow!("mir.actionFailed"))?;
                self.call(
                    id,
                    None,
                    "Browser.setWindowBounds",
                    json!({"windowId":window_id,"bounds":{"windowState":"normal"}}),
                )
                .await?;
                self.call(
                    id,
                    None,
                    "Browser.setWindowBounds",
                    json!({"windowId":window_id,"bounds":bounds}),
                )
                .await?;
                let actual = self
                    .call(
                        id,
                        None,
                        "Browser.getWindowBounds",
                        json!({"windowId":window_id}),
                    )
                    .await?;
                let b = &actual["bounds"];
                let read: Bounds = serde_json::from_value(json!({"left":b["left"],"top":b["top"],"width":b["width"],"height":b["height"]}))
                    .map_err(|_| anyhow::anyhow!("mir.actionFailed"))?;
                ensure!(
                    read.left == bounds.left
                        && read.top == bounds.top
                        && read.width == bounds.width
                        && read.height == bounds.height,
                    "mir.layoutAdjusted"
                );
                Ok::<_, anyhow::Error>(read)
            };
            let result = tokio::time::timeout(Duration::from_secs(5), operation).await;
            results.push(match result {
                Ok(Ok(actual)) => json!({"profile_id":id,"ok":true,"bounds":actual}),
                _ => json!({"profile_id":id,"ok":false,"code":"mir.layoutAdjusted"}),
            });
        }
        Ok(json!({"results":results}))
    }
    async fn targets(&self) -> Vec<(String, String, String)> {
        let members = self.members.lock().await;
        let mut result: Vec<_> = members
            .values()
            .filter(|m| m.ready())
            .filter_map(|m| {
                Some((
                    m.profile_id.clone(),
                    m.session()?.to_owned(),
                    m.target.clone(),
                ))
            })
            .collect();
        result.sort_by(|a, b| a.0.cmp(&b.0));
        result
    }
    async fn editable(&self, id: &str, sid: &str, selector: &str) -> Result<u64> {
        let doc = self
            .call(id, Some(sid), "DOM.getDocument", json!({"depth":0}))
            .await?;
        let nodes = self
            .call(
                id,
                Some(sid),
                "DOM.querySelectorAll",
                json!({"nodeId":doc.pointer("/root/nodeId"),"selector":selector}),
            )
            .await?;
        let nodes = nodes["nodeIds"]
            .as_array()
            .filter(|a| a.len() == 1)
            .ok_or_else(|| anyhow::anyhow!("mir.fieldMissing"))?;
        let node = nodes[0]
            .as_u64()
            .ok_or_else(|| anyhow::anyhow!("mir.fieldMissing"))?;
        let desc = self
            .call(id, Some(sid), "DOM.describeNode", json!({"nodeId":node}))
            .await?;
        let name = desc
            .pointer("/node/nodeName")
            .and_then(Value::as_str)
            .unwrap_or("");
        let attrs: HashMap<String, String> = desc
            .pointer("/node/attributes")
            .and_then(Value::as_array)
            .map(|a| {
                a.as_chunks::<2>().0.iter()
                    .filter_map(|pair| Some((pair[0].as_str()?.into(), pair[1].as_str()?.into())))
                    .collect()
            })
            .unwrap_or_default();
        let input_type = attrs
            .get("type")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or("text".into());
        ensure!(
            !attrs.contains_key("disabled")
                && !attrs.contains_key("readonly")
                && (name == "TEXTAREA"
                    || (name == "INPUT"
                        && matches!(
                            input_type.as_str(),
                            "text" | "email" | "url" | "search" | "tel" | "password"
                        ))),
            "mir.fieldMissing"
        );
        let shape = self
            .call(id, Some(sid), "DOM.getBoxModel", json!({"nodeId":node}))
            .await
            .map_err(|_| anyhow::anyhow!("mir.fieldMissing"))?;
        ensure!(
            shape
                .pointer("/model/width")
                .and_then(Value::as_f64)
                .is_some_and(|n| n > 0.)
                && shape
                    .pointer("/model/height")
                    .and_then(Value::as_f64)
                    .is_some_and(|n| n > 0.),
            "mir.fieldMissing"
        );
        Ok(node)
    }
    pub async fn distribute(&self, params: &Value) -> Result<Value> {
        use sha2::{Digest, Sha256};
        let _control = self.control.lock().await;
        let selector = params["selector"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
            .ok_or_else(|| anyhow::anyhow!("mir.invalid"))?;
        #[derive(serde::Deserialize, serde::Serialize)]
        #[serde(deny_unknown_fields)]
        struct Item {
            profile_id: String,
            text: String,
        }
        let items: Vec<Item> = serde_json::from_value(params["items"].clone())
            .map_err(|_| anyhow::anyhow!("mir.invalid"))?;
        let mut ids = std::collections::HashSet::new();
        ensure!(
            !items.is_empty()
                && items.len() <= MAX_MEMBERS
                && items.iter().all(|i| ids.insert(&i.profile_id)
                    && !i.text.is_empty()
                    && i.text.len() <= 4096
                    && !i
                        .text
                        .chars()
                        .any(|c| c.is_control() && c != '\n' && c != '\t')),
            "mir.invalid"
        );
        let apply = params["apply"].as_bool() == Some(true);
        let digest = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(
                &json!({"selector":selector,"items":items,"revision":params["revision"]})
            )?)
        );
        let request = params["request_id"].as_str().unwrap_or("");
        if apply {
            ensure!(uuid::Uuid::parse_str(request).is_ok(), "mir.invalid");
            let mut receipts = self.receipts.lock().await;
            receipts.retain(|r| r.at.elapsed() < Duration::from_secs(300));
            if let Some(r) = receipts.iter().find(|r| r.id == request) {
                ensure!(r.digest == digest, "mir.changed");
                return Ok(r.result.clone());
            }
        }
        let revision = request_revision(params)?;
        self.check_revision(revision)?;
        ensure!(self.paused.load(Ordering::SeqCst), "mir.pauseFirst");
        let targets = self.targets().await;
        let epoch = self.epoch.load(Ordering::SeqCst);
        let mut results = Vec::new();
        for item in items {
            let mut sent = false;
            let target = targets.iter().find(|(id, _, _)| id == &item.profile_id);
            let result = if epoch != self.epoch.load(Ordering::SeqCst)
                || self.check_revision(revision).is_err()
            {
                Err(anyhow::anyhow!("mir.changed"))
            } else if let Some((id, sid, _)) = target {
                let op = async {
                    let node = self.editable(id, sid, selector).await?;
                    if apply {
                        self.check_revision(revision)?;
                        ensure!(epoch == self.epoch.load(Ordering::SeqCst), "mir.changed");
                        let object = self
                            .call(id, Some(sid), "DOM.resolveNode", json!({"nodeId":node}))
                            .await?;
                        let object_id = object
                            .pointer("/object/objectId")
                            .and_then(Value::as_str)
                            .ok_or_else(|| anyhow::anyhow!("mir.fieldMissing"))?;
                        let focused=self.call(id,Some(sid),"Runtime.callFunctionOn",json!({"objectId":object_id,"functionDeclaration":"function(){if(this.disabled||this.readOnly||!this.isConnected||!this.getClientRects().length)return false;this.focus();this.select();return true;}","returnByValue":true})).await?;
                        ensure!(
                            focused.pointer("/result/value").and_then(Value::as_bool) == Some(true),
                            "mir.fieldMissing"
                        );
                        sent = true;
                        self.call(id, Some(sid), "Input.insertText", json!({"text":item.text}))
                            .await?;
                        // Drop the remote handle; no typed value ever enters a receipt.
                        let _ = self
                            .call(
                                id,
                                Some(sid),
                                "Runtime.releaseObject",
                                json!({"objectId":object_id}),
                            )
                            .await;
                    }
                    Ok::<_, anyhow::Error>(())
                };
                tokio::time::timeout(Duration::from_secs(5), op)
                    .await
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("mir.timeout")))
            } else {
                Err(anyhow::anyhow!("mir.connection"))
            };
            let code = result.as_ref().err().map(|error| {
                if sent {
                    "mir.review"
                } else {
                    error_code(error)
                }
            });
            results.push(json!({"profile_id":item.profile_id,"ok":result.is_ok(),"code":code}));
        }
        let result = json!({"revision":revision,"results":results});
        if apply {
            let mut receipts = self.receipts.lock().await;
            if receipts.len() >= 16 {
                receipts.pop_front();
            }
            receipts.push_back(Receipt {
                id: request.into(),
                digest,
                result: result.clone(),
                at: Instant::now(),
            });
        }
        Ok(result)
    }
}
