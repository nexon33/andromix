use andromix_core::error::AndromixError;
use andromix_core::types::*;
use crate::stream::StreamEvent;
use futures::StreamExt;
use reqwest::Client;
use tokio::sync::mpsc;
use async_trait::async_trait;
use super::client::LlmProvider;

const GEMINI_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";

pub struct GeminiClient {
    http: Client,
    auth: std::sync::Arc<tokio::sync::Mutex<andromix_core::auth::Auth>>,
    model: String,
    max_tokens: u32,
}

impl GeminiClient {
    pub fn new(auth: andromix_core::auth::Auth, model: String, max_tokens: u32) -> Self {
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            http,
            auth: std::sync::Arc::new(tokio::sync::Mutex::new(auth)),
            model,
            max_tokens,
        }
    }
}

#[async_trait]
impl LlmProvider for GeminiClient {
    fn model(&self) -> &str {
        &self.model
    }

    async fn stream_message(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError> {
        let max_attempts: u32 = 4;
        let mut last_error = None;

        for attempt in 0..max_attempts {
            let (header_name, header_value) = {
                let auth = self.auth.lock().await;
                auth.headers_for_model(&self.model)
                    .map_err(|e| AndromixError::Api { status: 401, message: e.to_string() })?
            };

            let contents: Vec<serde_json::Value> = messages.iter().map(|m| {
                let role = match m.role {
                    Role::User => "user",
                    Role::Assistant => "model",
                };
                let parts: Vec<serde_json::Value> = m.content.iter().filter_map(|cb| {
                    match cb {
                        ContentBlock::Text { text } => Some(serde_json::json!({ "text": text })),
                        ContentBlock::Image { source } => Some(serde_json::json!({
                            "inline_data": {
                                "mime_type": source.media_type,
                                "data": source.data
                            }
                        })),
                        ContentBlock::ToolUse { id: _, name, input } => Some(serde_json::json!({
                            "functionCall": {
                                "name": name,
                                "args": input
                            }
                        })),
                        ContentBlock::ToolResult { tool_use_id: _, name, content, .. } => {
                            let text = content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n");
                            Some(serde_json::json!({
                                "functionResponse": {
                                    "name": name.clone().unwrap_or_else(|| "unknown".to_string()),
                                    "response": { "result": text }
                                }
                            }))
                        },
                    }
                }).collect();
                serde_json::json!({ "role": role, "parts": parts })
            }).collect();

            let gemini_tools = if !tools.is_empty() {
                let function_declarations: Vec<serde_json::Value> = tools.iter().map(|t| {
                    serde_json::json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.input_schema
                    })
                }).collect();
                Some(serde_json::json!([{ "functionDeclarations": function_declarations }]))
            } else {
                None
            };

            let system_instruction = if !system.is_empty() {
                let parts: Vec<serde_json::Value> = system.iter().map(|s| {
                    serde_json::json!({ "text": s.text })
                }).collect();
                Some(serde_json::json!({ "parts": parts }))
            } else {
                None
            };

            let mut body = serde_json::json!({
                "contents": contents,
                "generationConfig": {
                    "maxOutputTokens": self.max_tokens,
                }
            });

            if let Some(si) = system_instruction { body["system_instruction"] = si; }
            if let Some(t) = gemini_tools { body["tools"] = t; }

            let url = format!("{GEMINI_BASE}/models/{}:streamGenerateContent?alt=sse", self.model);
            let response = self.http.post(&url)
                .header(&header_name, &header_value)
                .header("content-type", "application/json")
                .json(&body)
                .send()
                .await?;

            let status = response.status().as_u16();

            if response.status().is_success() {
                let (tx, rx) = mpsc::unbounded_channel();
                let byte_stream = response.bytes_stream();
            
                tokio::spawn(async move {
                    use eventsource_stream::Eventsource;
                    let mut stream = byte_stream.eventsource();
                    let mut has_function_calls = false;
                    let mut message_complete_sent = false;

                    while let Some(event_result) = stream.next().await {
                        match event_result {
                            Ok(event) => {
                                let data: serde_json::Value = match serde_json::from_str(&event.data) {
                                    Ok(v) => v,
                                    Err(_) => continue,
                                };

                                if let Some(candidates) = data.get("candidates").and_then(|c| c.as_array()) {
                                    for candidate in candidates {
                                        if let Some(content) = candidate.get("content") {
                                            if let Some(parts) = content.get("parts").and_then(|p| p.as_array()) {
                                                for part in parts {
                                                    if let Some(text) = part.get("text").and_then(|t| t.as_str()) {
                                                        let _ = tx.send(StreamEvent::TextDelta(text.to_string()));
                                                    }
                                                    if let Some(call) = part.get("functionCall") {
                                                        has_function_calls = true;
                                                        let name = call["name"].as_str().unwrap_or("").to_string();
                                                        let args = call["args"].clone();
                                                        let id = format!("call_{}", uuid::Uuid::new_v4().simple());
                                                        let _ = tx.send(StreamEvent::ToolUseStart { id: id.clone(), name: name.clone() });
                                                        let _ = tx.send(StreamEvent::ToolUseComplete { id, name, input: args });
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(finish_reason) = candidate.get("finishReason").and_then(|f| f.as_str()) {
                                            let sr = if has_function_calls { StopReason::ToolUse } else {
                                                match finish_reason {
                                                    "STOP" => StopReason::EndTurn,
                                                    "MAX_TOKENS" => StopReason::MaxTokens,
                                                    _ => StopReason::EndTurn,
                                                }
                                            };
                                            let _ = tx.send(StreamEvent::MessageComplete { stop_reason: sr });
                                            message_complete_sent = true;
                                        }
                                    }
                                }

                                if let Some(usage) = data.get("usageMetadata") {
                                    let it = usage.get("promptTokenCount").and_then(|v| v.as_u64()).unwrap_or(0);
                                    let ot = usage.get("candidatesTokenCount").and_then(|v| v.as_u64()).unwrap_or(0);
                                    let _ = tx.send(StreamEvent::Usage { input_tokens: it, output_tokens: ot });
                                }
                            }
                            Err(e) => {
                                let _ = tx.send(StreamEvent::Error(format!("Stream error: {}", e)));
                                message_complete_sent = true; // Prevent sending another MessageComplete
                                break;
                            }
                        }
                    }
                    
                    if !message_complete_sent {
                        let sr = if has_function_calls { StopReason::ToolUse } else { StopReason::EndTurn };
                        let _ = tx.send(StreamEvent::MessageComplete { stop_reason: sr });
                    }
                });
                return Ok(rx);
            }

            let text = response.text().await.unwrap_or_default();
            if (status == 429 || status == 503) && attempt < max_attempts - 1 {
                let backoff_ms = 1000 * (1 << attempt.min(3));
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                last_error = Some(AndromixError::Api { status, message: text });
                continue;
            }

            if status == 401 && attempt == 0 {
                let mut auth = self.auth.lock().await;
                if auth.refresh_oauth().await.is_ok() { continue; }
            }

            if status == 403 {
                return Err(AndromixError::Api { 
                    status, 
                    message: format!("{}\n\nHint: This error often means your Google OAuth token has insufficient scopes. Try logging in again with `andromix auth google-login` to use the correct scopes.", text)
                });
            }

            return Err(AndromixError::Api { status, message: text });
        }

        Err(last_error.unwrap_or(AndromixError::Api {
            status: 0,
            message: "All Gemini retry attempts exhausted".to_string(),
        }))
    }
}