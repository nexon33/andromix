use crate::server::LlamaServerManager;
use andromix_api::stream::StreamEvent;
use andromix_core::types::{ContentBlock, Message, Role, StopReason, SystemPrompt, ToolDefinition};
use andromix_core::error::AndromixError;
use async_trait::async_trait;
use futures::StreamExt;
use tokio::sync::{mpsc, Mutex};
use std::sync::Arc;
use tracing::{warn, error};

pub struct LlamaServerClient {
    http: reqwest::Client,
    base_url: String,
    model_name: String,
    max_tokens: u32,
    server: Arc<Mutex<LlamaServerManager>>,
}

impl LlamaServerClient {
    pub fn new(server: LlamaServerManager, max_tokens: u32) -> Self {
        let base_url = server.base_url();
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(300))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            base_url,
            model_name: "nanbeige-3b-local".to_string(),
            max_tokens,
            server: Arc::new(Mutex::new(server)),
        }
    }

    /// Ensure the server is running, restart if needed.
    async fn ensure_server(&self) -> Result<(), AndromixError> {
        let mut server = self.server.lock().await;
        if !server.is_running() {
            warn!("llama-server not running, restarting...");
            server.restart().await.map_err(|e| AndromixError::Config(e))?;
        }
        Ok(())
    }
}

#[async_trait]
impl andromix_api::client::LlmProvider for LlamaServerClient {
    fn model(&self) -> &str {
        &self.model_name
    }

    async fn stream_message(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError> {
        self.ensure_server().await?;

        let (tx, rx) = mpsc::unbounded_channel();

        // Build OpenAI-compatible messages array
        let mut oai_messages = Vec::new();

        // System prompt
        let system_text: String = system.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n");
        if !system_text.is_empty() {
            oai_messages.push(serde_json::json!({
                "role": "system",
                "content": system_text,
            }));
        }

        // Conversation messages
        for msg in messages {
            let role = match msg.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };

            // Check if this message has tool use/results
            let mut has_tool_content = false;
            for block in &msg.content {
                match block {
                    ContentBlock::ToolResult { tool_use_id, content, .. } => {
                        has_tool_content = true;
                        let text = content.iter()
                            .filter_map(|c| c.text.as_deref())
                            .collect::<Vec<_>>()
                            .join("\n");
                        oai_messages.push(serde_json::json!({
                            "role": "tool",
                            "tool_call_id": tool_use_id,
                            "content": text,
                        }));
                    }
                    ContentBlock::ToolUse { id, name, input } => {
                        has_tool_content = true;
                        // Tool use calls are part of assistant messages
                        oai_messages.push(serde_json::json!({
                            "role": "assistant",
                            "tool_calls": [{
                                "id": id,
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": input.to_string(),
                                }
                            }]
                        }));
                    }
                    _ => {}
                }
            }

            if !has_tool_content {
                let text = msg.content.iter()
                    .filter_map(|c| match c {
                        ContentBlock::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if !text.is_empty() {
                    oai_messages.push(serde_json::json!({
                        "role": role,
                        "content": text,
                    }));
                }
            }
        }

        // Build request body
        let mut body = serde_json::json!({
            "model": &self.model_name,
            "messages": oai_messages,
            "stream": true,
            "max_tokens": self.max_tokens,
            "temperature": 0.7,
        });

        // Add tools if any
        if !tools.is_empty() {
            let oai_tools: Vec<serde_json::Value> = tools.iter().map(|t| {
                serde_json::json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.input_schema,
                    }
                })
            }).collect();
            body["tools"] = serde_json::Value::Array(oai_tools);
        }

        let url = format!("{}/v1/chat/completions", self.base_url);
        let response = self.http
            .post(&url)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status().as_u16();
            let text = response.text().await.unwrap_or_default();
            return Err(AndromixError::Api { status, message: text });
        }

        // Spawn SSE stream processor
        let byte_stream = response.bytes_stream();
        tokio::spawn(async move {
            let mut stream = byte_stream;
            let mut buf = String::new();
            // Track tool calls being assembled across deltas
            let mut pending_tool_id = String::new();
            let mut pending_tool_name = String::new();
            let mut pending_tool_args = String::new();
            let mut tool_started = false;

            while let Some(chunk) = stream.next().await {
                let bytes = match chunk {
                    Ok(b) => b,
                    Err(e) => {
                        error!("Stream error: {}", e);
                        let _ = tx.send(StreamEvent::Error(e.to_string()));
                        return;
                    }
                };

                buf.push_str(&String::from_utf8_lossy(&bytes));

                // Process SSE lines
                while let Some(newline_pos) = buf.find('\n') {
                    let line = buf[..newline_pos].trim().to_string();
                    buf.drain(..=newline_pos);

                    if line.is_empty() || line.starts_with(':') {
                        continue;
                    }

                    // SSE format: "data: {...}" or "data: [DONE]"
                    let data = if let Some(stripped) = line.strip_prefix("data: ") {
                        stripped.trim()
                    } else {
                        continue;
                    };

                    if data == "[DONE]" {
                        // Finalize any pending tool call
                        if tool_started {
                            if let Ok(input) = serde_json::from_str::<serde_json::Value>(&pending_tool_args) {
                                let _ = tx.send(StreamEvent::ToolUseComplete {
                                    id: pending_tool_id.clone(),
                                    name: pending_tool_name.clone(),
                                    input,
                                });
                            }
                        }
                        let _ = tx.send(StreamEvent::MessageComplete {
                            stop_reason: if tool_started { StopReason::ToolUse } else { StopReason::EndTurn },
                        });
                        return;
                    }

                    let parsed: serde_json::Value = match serde_json::from_str(data) {
                        Ok(v) => v,
                        Err(_) => continue,
                    };

                    if let Some(choices) = parsed["choices"].as_array() {
                        for choice in choices {
                            let delta = &choice["delta"];
                            let finish_reason = choice["finish_reason"].as_str();

                            // Text content
                            if let Some(content) = delta["content"].as_str() {
                                if !content.is_empty() {
                                    let _ = tx.send(StreamEvent::TextDelta(content.to_string()));
                                }
                            }

                            // Tool calls
                            if let Some(tool_calls) = delta["tool_calls"].as_array() {
                                for tc in tool_calls {
                                    if let Some(id) = tc["id"].as_str() {
                                        // New tool call starting
                                        if tool_started {
                                            // Finalize previous
                                            if let Ok(input) = serde_json::from_str::<serde_json::Value>(&pending_tool_args) {
                                                let _ = tx.send(StreamEvent::ToolUseComplete {
                                                    id: pending_tool_id.clone(),
                                                    name: pending_tool_name.clone(),
                                                    input,
                                                });
                                            }
                                        }
                                        pending_tool_id = id.to_string();
                                        pending_tool_name = tc["function"]["name"]
                                            .as_str().unwrap_or("").to_string();
                                        pending_tool_args.clear();
                                        tool_started = true;
                                        let _ = tx.send(StreamEvent::ToolUseStart {
                                            id: pending_tool_id.clone(),
                                            name: pending_tool_name.clone(),
                                        });
                                    }

                                    // Argument deltas
                                    if let Some(args) = tc["function"]["arguments"].as_str() {
                                        pending_tool_args.push_str(args);
                                        let _ = tx.send(StreamEvent::ToolInputDelta(args.to_string()));
                                    }
                                }
                            }

                            // Finish reason
                            if let Some(reason) = finish_reason {
                                // Finalize any pending tool call
                                if tool_started {
                                    if let Ok(input) = serde_json::from_str::<serde_json::Value>(&pending_tool_args) {
                                        let _ = tx.send(StreamEvent::ToolUseComplete {
                                            id: pending_tool_id.clone(),
                                            name: pending_tool_name.clone(),
                                            input,
                                        });
                                    }
                                    tool_started = false;
                                }

                                let stop = match reason {
                                    "stop" => StopReason::EndTurn,
                                    "tool_calls" => StopReason::ToolUse,
                                    "length" => StopReason::MaxTokens,
                                    _ => StopReason::EndTurn,
                                };
                                let _ = tx.send(StreamEvent::MessageComplete { stop_reason: stop });
                            }
                        }
                    }

                    // Usage info
                    if let Some(usage) = parsed.get("usage") {
                        let input = usage["prompt_tokens"].as_u64().unwrap_or(0);
                        let output = usage["completion_tokens"].as_u64().unwrap_or(0);
                        if input > 0 || output > 0 {
                            let _ = tx.send(StreamEvent::Usage {
                                input_tokens: input,
                                output_tokens: output,
                            });
                        }
                    }
                }
            }

            // Stream ended without [DONE]
            let _ = tx.send(StreamEvent::MessageComplete {
                stop_reason: StopReason::EndTurn,
            });
        });

        Ok(rx)
    }
}
