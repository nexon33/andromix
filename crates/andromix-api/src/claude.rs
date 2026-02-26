use andromix_core::error::AndromixError;
use andromix_core::types::*;
use crate::stream::StreamEvent;
use futures::StreamExt;
use reqwest::Client;
use tokio::sync::mpsc;
use async_trait::async_trait;
use super::client::LlmProvider;

const ANTHROPIC_BASE: &str = "https://api.anthropic.com/v1";
const ANTHROPIC_VERSION: &str = "2023-06-01";

pub struct ClaudeClient {
    http: Client,
    auth: std::sync::Arc<tokio::sync::Mutex<andromix_core::auth::Auth>>,
    model: String,
    max_tokens: u32,
}

impl ClaudeClient {
    pub fn new(auth: andromix_core::auth::Auth, model: String, max_tokens: u32) -> Self {
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .pool_idle_timeout(std::time::Duration::from_secs(600))
            .pool_max_idle_per_host(4)
            .tcp_keepalive(std::time::Duration::from_secs(30))
            .http2_keep_alive_interval(std::time::Duration::from_secs(15))
            .http2_keep_alive_timeout(std::time::Duration::from_secs(10))
            .http2_adaptive_window(true)
            .build()
            .unwrap_or_else(|_| Client::new()); // Fallback to default client

        Self {
            http,
            auth: std::sync::Arc::new(tokio::sync::Mutex::new(auth)),
            model,
            max_tokens,
        }
    }

    fn spawn_stream_processor(
        &self,
        byte_stream: impl futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send + Unpin + 'static,
        tx: mpsc::UnboundedSender<StreamEvent>,
    ) {
        use eventsource_stream::Eventsource;

        tokio::spawn(async move {
            let mut stream = byte_stream.eventsource();

            let mut current_tool_id = String::new();
            let mut current_tool_name = String::new();
            let mut current_tool_input_json = String::new();
            let mut received_any_content = false;
            let mut in_thinking_block = false;

            while let Some(event_result) = stream.next().await {
                match event_result {
                    Ok(event) => {
                        if event.data == "[DONE]" {
                            break;
                        }

                        let data: serde_json::Value = match serde_json::from_str(&event.data) {
                            Ok(v) => v,
                            Err(_) => continue,
                        };

                        match event.event.as_str() {
                            "message_start" => {
                                received_any_content = true;
                                if let Some(usage) = data.get("message").and_then(|m| m.get("usage")) {
                                    let input = usage["input_tokens"].as_u64().unwrap_or(0);
                                    let _ = tx.send(StreamEvent::Usage {
                                        input_tokens: input,
                                        output_tokens: 0,
                                    });
                                }
                            }
                            "content_block_start" => {
                                if let Some(block) = data.get("content_block") {
                                    let block_type = block.get("type").and_then(|t| t.as_str());
                                    in_thinking_block = block_type == Some("thinking");
                                    if block_type == Some("tool_use")
                                    {
                                        current_tool_id =
                                            block["id"].as_str().unwrap_or("").to_string();
                                        current_tool_name =
                                            block["name"].as_str().unwrap_or("").to_string();
                                        current_tool_input_json.clear();
                                        let _ = tx.send(StreamEvent::ToolUseStart {
                                            id: current_tool_id.clone(),
                                            name: current_tool_name.clone(),
                                        });
                                    }
                                }
                            }
                            "content_block_delta" => {
                                if let Some(delta) = data.get("delta") {
                                    match delta.get("type").and_then(|t| t.as_str()) {
                                        Some("text_delta") => {
                                            if !in_thinking_block {
                                                if let Some(text) = delta["text"].as_str() {
                                                    let _ = tx.send(StreamEvent::TextDelta(
                                                        text.to_string(),
                                                    ));
                                                }
                                            }
                                        }
                                        Some("thinking_delta") => {
                                            // Suppress thinking content from display
                                        }
                                        Some("input_json_delta") => {
                                            if let Some(json_part) =
                                                delta["partial_json"].as_str()
                                            {
                                                current_tool_input_json.push_str(json_part);
                                                let _ = tx.send(StreamEvent::ToolInputDelta(
                                                    json_part.to_string(),
                                                ));
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            "content_block_stop" => {
                                in_thinking_block = false;
                                if !current_tool_id.is_empty() {
                                    let input: serde_json::Value =
                                        serde_json::from_str(&current_tool_input_json)
                                            .unwrap_or(serde_json::Value::Null);
                                    let _ = tx.send(StreamEvent::ToolUseComplete {
                                        id: std::mem::take(&mut current_tool_id),
                                        name: std::mem::take(&mut current_tool_name),
                                        input,
                                    });
                                    current_tool_input_json.clear();
                                }
                            }
                            "message_delta" => {
                                if let Some(delta) = data.get("delta") {
                                    if let Some(sr) = delta["stop_reason"].as_str() {
                                        let stop_reason = StopReason::from_str(sr);
                                        let _ = tx.send(StreamEvent::MessageComplete {
                                            stop_reason,
                                        });
                                    }
                                }
                                if let Some(usage) = data.get("usage") {
                                    let _ = tx.send(StreamEvent::Usage {
                                        input_tokens: usage["input_tokens"].as_u64().unwrap_or(0),
                                        output_tokens: usage["output_tokens"]
                                            .as_u64()
                                            .unwrap_or(0),
                                    });
                                }
                            }
                            "message_stop" => break,
                            "error" => {
                                let msg = data["error"]["message"]
                                    .as_str()
                                    .unwrap_or("Unknown error");
                                let _ = tx.send(StreamEvent::Error(msg.to_string()));
                                break;
                            }
                            _ => {} // ping, etc.
                        }
                    }
                    Err(e) => {
                        // Connection dropped mid-stream — report gracefully
                        let error_msg = if !received_any_content {
                            format!("Connection failed before receiving data: {}", e)
                        } else {
                            format!("Stream interrupted: {}", e)
                        };
                        let _ = tx.send(StreamEvent::Error(error_msg));
                        break;
                    }
                }
            }
            
            // If a tool block was in progress when the stream ended, complete it
            // with whatever input we accumulated (prevents orphaned ToolUseStart)
            if !current_tool_id.is_empty() {
                let input: serde_json::Value =
                    serde_json::from_str(&current_tool_input_json)
                        .unwrap_or(serde_json::Value::Null);
                let _ = tx.send(StreamEvent::ToolUseComplete {
                    id: std::mem::take(&mut current_tool_id),
                    name: std::mem::take(&mut current_tool_name),
                    input,
                });
                current_tool_input_json.clear();
            }
        });
    }
}

#[async_trait]
impl LlmProvider for ClaudeClient {
    fn model(&self) -> &str {
        &self.model
    }

    async fn stream_message(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError> {
        // 1. Proactive refresh: check token expiry soon
        {
            let mut auth = self.auth.lock().await;
            if auth.is_claude_token_expiring_soon() {
                let _ = auth.refresh_oauth().await;
            }
        }

        // 2. Merge consecutive messages with the same role (Anthropic requirement)
        let mut merged_messages: Vec<Message> = Vec::new();
        for msg in messages {
            if let Some(last) = merged_messages.last_mut() {
                if last.role == msg.role {
                    last.content.extend(msg.content.clone());
                    continue;
                }
            }
            merged_messages.push(msg.clone());
        }

        // 3. Ensure the first message is 'user' (Anthropic requirement)
        if let Some(first) = merged_messages.first() {
            if first.role != Role::User {
                // Prepend an empty user message if history starts with assistant
                merged_messages.insert(0, Message {
                    role: Role::User,
                    content: vec![ContentBlock::Text { text: "Continuing from previous context...".to_string() }],
                });
            }
        }

        let max_attempts = 4;
        let mut last_error = None;

        for attempt in 0..max_attempts {
            let (header_name, header_value, is_oauth) = {
                let auth = self.auth.lock().await;
                let (name, val) = auth.headers_for_model(&self.model)
                    .map_err(|e| AndromixError::Api { status: 401, message: e.to_string() })?;
                (name, val, auth.needs_oauth_beta())
            };

            let mut body = serde_json::json!({
                "model": &self.model,
                "max_tokens": self.max_tokens,
                "stream": true,
                "system": system,
                "messages": merged_messages,
                "thinking": { "type": "adaptive" },
            });

            if !tools.is_empty() {
                body["tools"] = serde_json::to_value(tools)
                    .map_err(|e| AndromixError::Stream(e.to_string()))?;
            }

            let mut request = self
                .http
                .post(format!("{ANTHROPIC_BASE}/messages"))
                .header(&header_name, &header_value)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("content-type", "application/json")
                .header("anthropic-beta", "prompt-caching-2024-07-31");

            if is_oauth {
                request = request.header("anthropic-beta", "oauth-2025-04-20,prompt-caching-2024-07-31");
            }

            let response = request.json(&body).send().await?;
            let status = response.status().as_u16();

            if response.status().is_success() {
                let (tx, rx) = mpsc::unbounded_channel();
                let byte_stream = response.bytes_stream();
                self.spawn_stream_processor(byte_stream, tx);
                return Ok(rx);
            }

            let text = response.text().await.unwrap_or_default();

            if (status == 429 || status == 529) && attempt < max_attempts - 1 {
                let backoff_ms = match status {
                    429 => 1000 * (1 << attempt.min(3)),
                    529 => 2000 * (1 << attempt.min(3)),
                    _ => 1000,
                };
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                last_error = Some(if status == 429 {
                    AndromixError::RateLimited { retry_after_ms: backoff_ms }
                } else {
                    AndromixError::Overloaded
                });
                continue;
            }

            if status == 401 && attempt == 0 {
                let mut auth = self.auth.lock().await;
                if auth.refresh_oauth().await.is_ok() { continue; }
            }

            if status == 403 {
                return Err(AndromixError::Api { 
                    status, 
                    message: format!("{}\n\nHint: This error often means your Anthropic API key or OAuth token has insufficient permissions.", text)
                });
            }

            return Err(AndromixError::Api { status, message: text });
        }

        Err(last_error.unwrap_or(AndromixError::Api {
            status: 0,
            message: "All retry attempts exhausted".to_string(),
        }))
    }
}