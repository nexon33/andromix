use super::client::LlmProvider;
use crate::stream::StreamEvent;
use andromix_core::error::AndromixError;
use andromix_core::types::*;
use async_trait::async_trait;
use futures::StreamExt;
use reqwest::Client;
use tokio::sync::mpsc;

/// Rough token estimate: 1 token ≈ 4 bytes of UTF-8 text.
fn estimate_tokens(system: &[SystemPrompt], messages: &[Message]) -> usize {
    let sys_bytes: usize = system.iter().map(|s| s.text.len()).sum();
    let msg_bytes: usize = messages
        .iter()
        .flat_map(|m| m.content.iter())
        .filter_map(|c| c.text())
        .map(|t| t.len())
        .sum();
    (sys_bytes + msg_bytes) / 4
}

/// Snap to the next efficient context window size.
/// Saves KV-cache memory on short queries while fitting large agent sessions.
fn next_context_size(tokens: usize) -> u32 {
    let needed = tokens + 2048; // generation headroom
    match needed {
        0..=4096 => 4096,
        4097..=8192 => 8192,
        8193..=16384 => 16384,
        16385..=32768 => 32768,
        32769..=65536 => 65536,
        _ => 131072, // max for 12 GB device
    }
}

pub struct OllamaClient {
    http: Client,
    model: String,
    max_tokens: u32,
    base_url: String,
}

impl OllamaClient {
    pub fn new(model: String, max_tokens: u32) -> Self {
        Self {
            http: Client::builder()
                .timeout(std::time::Duration::from_secs(300))
                .build()
                .unwrap_or_else(|_| Client::new()),
            model,
            max_tokens,
            base_url: "http://localhost:11434/api/chat".to_string(),
        }
    }
}

#[async_trait]
impl LlmProvider for OllamaClient {
    fn model(&self) -> &str {
        &self.model
    }

    async fn stream_message(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError> {
        let mut ollama_messages: Vec<serde_json::Value> = Vec::new();
        if !system.is_empty() {
            let system_text = system
                .iter()
                .map(|s| s.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            ollama_messages.push(serde_json::json!({ "role": "system", "content": system_text }));
        }

        for msg in messages {
            let role = match msg.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            let mut content = String::new();
            let mut tool_calls = Vec::new();
            let mut tool_results = Vec::new();

            for cb in &msg.content {
                match cb {
                    ContentBlock::Text { text } => content.push_str(text),
                    ContentBlock::ToolUse { id, name, input } => {
                        tool_calls.push(serde_json::json!({
                            "id": id,
                            "type": "function",
                            "function": { "name": name, "arguments": input.to_string() }
                        }));
                    }
                    ContentBlock::ToolResult {
                        tool_use_id,
                        content,
                        ..
                    } => {
                        let text = content
                            .iter()
                            .filter_map(|c| c.text.as_deref())
                            .collect::<Vec<_>>()
                            .join("\n");
                        tool_results.push(serde_json::json!({
                            "role": "tool",
                            "tool_call_id": tool_use_id,
                            "content": text
                        }));
                    }
                    _ => {}
                }
            }

            if !tool_results.is_empty() {
                ollama_messages.extend(tool_results);
            } else {
                let mut m = serde_json::json!({ "role": role, "content": content });
                if !tool_calls.is_empty() {
                    m["tool_calls"] = serde_json::json!(tool_calls);
                }
                ollama_messages.push(m);
            }
        }

        let num_ctx = next_context_size(estimate_tokens(system, messages));

        let mut body = serde_json::json!({
            "model": self.model,
            "messages": ollama_messages,
            "stream": true,
            "options": {
                "num_predict": self.max_tokens,
                "num_ctx": num_ctx,
                "add_bos_token": false,
            }
        });

        if !tools.is_empty() {
            let ollama_tools: Vec<serde_json::Value> = tools.iter().map(|t| {
                serde_json::json!({
                    "type": "function",
                    "function": { "name": t.name, "description": t.description, "parameters": t.input_schema }
                })
            }).collect();
            body["tools"] = serde_json::json!(ollama_tools);
        }

        let response = self
            .http
            .post(&self.base_url)
            .json(&body)
            .send()
            .await
            .map_err(|e| AndromixError::Stream(format!("Ollama connection failed: {}", e)))?;

        if !response.status().is_success() {
            let status = response.status().as_u16();
            let text = response.text().await.unwrap_or_default();
            return Err(AndromixError::Api {
                status,
                message: text,
            });
        }

        let (tx, rx) = mpsc::unbounded_channel();
        let mut byte_stream = response.bytes_stream();

        tokio::spawn(async move {
            while let Some(chunk_result) = byte_stream.next().await {
                if let Ok(chunk) = chunk_result {
                    let lines = String::from_utf8_lossy(&chunk);
                    for line in lines.lines() {
                        if line.is_empty() {
                            continue;
                        }
                        let data: serde_json::Value = match serde_json::from_str(line) {
                            Ok(v) => v,
                            Err(_) => continue,
                        };

                        if let Some(msg) = data.get("message") {
                            if let Some(text) = msg.get("content").and_then(|t| t.as_str()) {
                                if !text.is_empty() {
                                    let _ = tx.send(StreamEvent::TextDelta(text.to_string()));
                                }
                            }
                            if let Some(tool_calls) =
                                msg.get("tool_calls").and_then(|t| t.as_array())
                            {
                                for call in tool_calls {
                                    if let Some(func) = call.get("function") {
                                        let name = func["name"].as_str().unwrap_or("").to_string();
                                        let args_str = func["arguments"].as_str().unwrap_or("{}");
                                        let args: serde_json::Value =
                                            serde_json::from_str(args_str)
                                                .unwrap_or(serde_json::Value::Null);
                                        let id = call["id"]
                                            .as_str()
                                            .map(|s| s.to_string())
                                            .unwrap_or_else(|| {
                                                format!("ollama_{}", uuid::Uuid::new_v4().simple())
                                            });
                                        let _ = tx.send(StreamEvent::ToolUseStart {
                                            id: id.clone(),
                                            name: name.clone(),
                                        });
                                        let _ = tx.send(StreamEvent::ToolUseComplete {
                                            id,
                                            name,
                                            input: args,
                                        });
                                    }
                                }
                            }
                        }

                        if let Some(done) = data.get("done").and_then(|d| d.as_bool()) {
                            if done {
                                let _ = tx.send(StreamEvent::MessageComplete {
                                    stop_reason: StopReason::EndTurn,
                                });
                                break;
                            }
                        }
                        if let Some(usage) = data.get("prompt_eval_count") {
                            let it = usage.as_u64().unwrap_or(0);
                            let ot = data.get("eval_count").and_then(|v| v.as_u64()).unwrap_or(0);
                            let _ = tx.send(StreamEvent::Usage {
                                input_tokens: it,
                                output_tokens: ot,
                            });
                        }
                    }
                }
            }
        });

        Ok(rx)
    }
}
