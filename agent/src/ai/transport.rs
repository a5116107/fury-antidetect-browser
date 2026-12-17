// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bounded Chat Completions SSE reader. It never follows a redirect or retries.

use super::{error, Connection, Stop};
use serde_json::{json, Value};

const FRAME_LIMIT: usize = 65_536;
const RESPONSE_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Completion {
    pub text: String,
    pub call: Option<Call>,
    pub finish: String,
}

#[derive(Clone)]
pub(super) struct Call {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Default)]
struct Decoder {
    completion: Completion,
    call_id: String,
    name: String,
    arguments: String,
    done: bool,
}

impl Decoder {
    fn frame(&mut self, frame: &[u8]) -> anyhow::Result<()> {
        let text = std::str::from_utf8(frame).map_err(|_| error("ai.protocol"))?;
        let data = text
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(|value| value.strip_prefix(' ').unwrap_or(value))
            .collect::<Vec<_>>()
            .join("\n");
        if data.is_empty() {
            return Ok(());
        }
        anyhow::ensure!(!self.done, error("ai.protocol"));
        if data == "[DONE]" {
            anyhow::ensure!(!self.completion.finish.is_empty(), error("ai.protocol"));
            self.done = true;
            return Ok(());
        }
        let value: Value = serde_json::from_str(&data).map_err(|_| error("ai.protocol"))?;
        let choices = value["choices"]
            .as_array()
            .ok_or_else(|| error("ai.protocol"))?;
        // A final usage-only frame has no choices.
        if choices.is_empty() {
            return Ok(());
        }
        anyhow::ensure!(
            choices.len() == 1 && choices[0]["index"] == 0,
            error("ai.protocol")
        );
        anyhow::ensure!(self.completion.finish.is_empty(), error("ai.protocol"));
        let delta = &choices[0]["delta"];
        if let Some(content) = delta.get("content").filter(|v| !v.is_null()) {
            self.completion
                .text
                .push_str(content.as_str().ok_or_else(|| error("ai.protocol"))?);
            anyhow::ensure!(
                self.completion.text.len() <= FRAME_LIMIT,
                error("ai.outputLimit")
            );
        }
        if let Some(calls) = delta.get("tool_calls") {
            let calls = calls.as_array().ok_or_else(|| error("ai.protocol"))?;
            anyhow::ensure!(
                calls.len() == 1 && calls[0]["index"] == 0,
                error("ai.toolLimit")
            );
            let call = &calls[0];
            for (field, target, limit) in [
                (call.get("id"), &mut self.call_id, 128),
                (
                    call.get("function").and_then(|v| v.get("name")),
                    &mut self.name,
                    128,
                ),
                (
                    call.get("function").and_then(|v| v.get("arguments")),
                    &mut self.arguments,
                    32_768,
                ),
            ] {
                if let Some(field) = field {
                    target.push_str(field.as_str().ok_or_else(|| error("ai.protocol"))?);
                    anyhow::ensure!(target.len() <= limit, error("ai.outputLimit"));
                }
            }
        }
        if let Some(finish) = choices[0].get("finish_reason").filter(|v| !v.is_null()) {
            let finish = finish.as_str().ok_or_else(|| error("ai.protocol"))?;
            anyhow::ensure!(
                matches!(finish, "stop" | "length" | "tool_calls" | "content_filter"),
                error("ai.protocol")
            );
            self.completion.finish = finish.into();
        }
        Ok(())
    }

    fn finish(mut self) -> anyhow::Result<Completion> {
        anyhow::ensure!(self.done, error("ai.disconnected"));
        if self.completion.finish == "tool_calls" {
            anyhow::ensure!(
                !self.call_id.is_empty() && !self.name.is_empty(),
                error("ai.protocol")
            );
            let arguments: Value =
                serde_json::from_str(&self.arguments).map_err(|_| error("ai.protocol"))?;
            anyhow::ensure!(arguments.is_object(), error("ai.protocol"));
            self.completion.call = Some(Call {
                id: self.call_id,
                name: self.name,
                arguments,
            });
        } else {
            anyhow::ensure!(
                self.call_id.is_empty() && self.name.is_empty() && self.arguments.is_empty(),
                error("ai.protocol")
            );
        }
        Ok(self.completion)
    }
}

/// `on_text` sees the full accumulated text, never individual byte fragments.
/// Projection at the Hub withholds any partial suffix of the secret.
pub(super) async fn complete<F, Fut>(
    connection: &Connection,
    body: Value,
    stop: &Stop,
    on_text: F,
) -> anyhow::Result<Completion>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(connection.timeout_secs))
        .build()
        .map_err(|_| error("ai.transport"))?;
    let url = format!("{}chat/completions", connection.base_url);
    let mut request = client
        .post(url)
        .json(&body)
        .header("Accept", "text/event-stream");
    if !connection.key.is_empty() {
        request = request.bearer_auth(&connection.key);
    }
    let mut response = tokio::select! {
        biased;
        _ = stop.wait() => return Err(error("ai.cancelled")),
        result = request.send() => result.map_err(network_error)?,
    };
    if response.status().as_u16() == 429 {
        let retry = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(60)
            .clamp(1, 3600);
        return Err(super::RateLimit(retry).into());
    }
    anyhow::ensure!(
        response.status().is_success(),
        error(match response.status().as_u16() {
            401 | 403 => "ai.authentication",
            300..=399 => "ai.redirect",
            _ => "ai.http",
        })
    );
    anyhow::ensure!(
        response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v
                .split(';')
                .next()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("text/event-stream"))),
        error("ai.protocol")
    );
    let mut decoder = Decoder::default();
    let mut line = Vec::new();
    let mut frame = Vec::new();
    let mut received = 0;
    loop {
        let chunk = tokio::select! {
            biased;
            _ = stop.wait() => return Err(error("ai.cancelled")),
            chunk = response.chunk() => chunk.map_err(network_error)?,
        };
        let Some(chunk) = chunk else {
            break;
        };
        received += chunk.len();
        anyhow::ensure!(received <= RESPONSE_LIMIT, error("ai.outputLimit"));
        for byte in chunk {
            if byte == b'\n' {
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if line.is_empty() {
                    decoder.frame(&frame)?;
                    frame.clear();
                    on_text(decoder.completion.text.clone()).await?;
                } else {
                    frame.extend_from_slice(&line);
                    frame.push(b'\n');
                    line.clear();
                }
            } else {
                line.push(byte);
            }
            anyhow::ensure!(
                line.len() + frame.len() <= FRAME_LIMIT,
                error("ai.outputLimit")
            );
        }
        if decoder.done {
            return decoder.finish();
        }
    }
    // SSE requires a blank line dispatch; an incomplete final frame is unknown.
    decoder.finish()
}

fn network_error(problem: reqwest::Error) -> anyhow::Error {
    error(if problem.is_timeout() {
        "ai.timeout"
    } else {
        "ai.disconnected"
    })
}

pub(super) fn request(
    connection: &Connection,
    messages: &[Value],
    tools: Vec<Value>,
    tokens: u32,
) -> Value {
    let mut body =
        json!({"model":connection.model,"messages":messages,"stream":true,"max_tokens":tokens});
    if !tools.is_empty() {
        body["tools"] = json!(tools);
        body["parallel_tool_calls"] = json!(false);
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_frames_and_split_tool_arguments_require_done() {
        let mut decoder = Decoder::default();
        decoder.frame(b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hello\"},\"finish_reason\":\"stop\"}]}\n").unwrap();
        assert!(decoder.finish().is_err());
        let mut decoder = Decoder::default();
        for value in [
            json!({"tool_calls":[{"index":0,"id":"call_1","function":{"name":"fury_status","arguments":"{"}}]}),
            json!({"tool_calls":[{"index":0,"function":{"arguments":"}"}}]}),
        ] {
            decoder
                .frame(
                    format!("data: {}\n", json!({"choices":[{"index":0,"delta":value}]}))
                        .as_bytes(),
                )
                .unwrap();
        }
        decoder.frame(b"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n").unwrap();
        decoder.frame(b"data: [DONE]\n").unwrap();
        let result = decoder.finish().unwrap();
        let call = result.call.unwrap();
        assert_eq!(call.id, "call_1");
        assert_eq!(call.arguments, json!({}));
    }

    #[test]
    fn parallel_or_incomplete_tools_never_dispatch() {
        let mut decoder = Decoder::default();
        assert!(decoder.frame(format!("data: {}", json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0},{"index":1}]}}]})).as_bytes()).is_err());
        let mut decoder = Decoder::default();
        decoder.frame(format!("data: {}", json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"one","function":{"name":"fury_status","arguments":"{"}}]},"finish_reason":"length"}]})).as_bytes()).unwrap();
        decoder.frame(b"data: [DONE]").unwrap();
        assert!(decoder.finish().is_err());
    }
}
