use crate::stream::StreamEvent;
use andromix_core::error::AndromixError;
use andromix_core::types::*;
use async_trait::async_trait;
use futures::StreamExt;
use reqwest::Client;
use tokio::sync::mpsc;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub enum ProviderConfig {
    Anthropic {
        model: String,
        max_tokens: u32,
    },
    Gemini {
        model: String,
        max_tokens: u32,
    },
    Local {
        model: String,
        base_url: String,
        max_tokens: u32,
    },
}

pub enum LlmClient {
    Anthropic(AnthropicClient),
    Gemini(GeminiClient),
    Local(LocalClient),
}

impl LlmClient {
    pub fn new(config: ProviderConfig, auth: andromix_core::auth::Auth) -> Self {
        match config {
            ProviderConfig::Anthropic { model, max_tokens } => {
                LlmClient::Anthropic(AnthropicClient::new(auth, model, max_tokens))
            }
            ProviderConfig::Gemini { model, max_tokens } => {
                LlmClient::Gemini(GeminiClient::new(auth, model, max_tokens))
            }
            ProviderConfig::Local {
                model,
                base_url,
                max_tokens,
            } => LlmClient::Local(LocalClient::new(auth, model, base_url, max_tokens)),
        }
    }
}

#[async_trait]
impl LlmProvider for LlmClient {
    fn model(&self) -> &str {
        match self {
            LlmClient::Anthropic(c) => c.model(),
            LlmClient::Gemini(c) => c.model(),
            LlmClient::Local(c) => c.model(),
        }
    }

    async fn stream_message(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError> {
        match self {
            LlmClient::Anthropic(c) => c.stream_message(system, messages, tools).await,
            LlmClient::Gemini(c) => c.stream_message(system, messages, tools).await,
            LlmClient::Local(c) => c.stream_message(system, messages, tools).await,
        }
    }

    fn tokenize(&self, _text: &str) -> Result<Vec<u32>, AndromixError> {
        match self {
            LlmClient::Anthropic(_) => Ok(vec![]),
            LlmClient::Gemini(_) => Ok(vec![]),
            LlmClient::Local(_) => Ok(vec![]),
        }
    }
}

const ANTHROPIC_BASE: &str = "https://api.anthropic.com/v1";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const GEMINI_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";

/// Trait for LLM providers
#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Get the model name
    fn model(&self) -> &str;

    /// Stream a message from the provider
    async fn stream_message(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError>;

    /// Tokenize text (optional, returns empty if not supported)
    fn tokenize(&self, _text: &str) -> Result<Vec<u32>, AndromixError> {
        Ok(vec![])
    }
}

pub struct AnthropicClient {
    http: Client,
    auth: std::sync::Arc<tokio::sync::Mutex<andromix_core::auth::Auth>>,
    model: String,
    max_tokens: u32,
}

impl AnthropicClient {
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
        byte_stream: impl futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>>
            + Send
            + Unpin
            + 'static,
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
                                if let Some(usage) =
                                    data.get("message").and_then(|m| m.get("usage"))
                                {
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
                                    if block_type == Some("tool_use") {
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
                                            if let Some(json_part) = delta["partial_json"].as_str()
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
                                        let stop_reason = StopReason::from_stop_reason(sr);
                                        let _ =
                                            tx.send(StreamEvent::MessageComplete { stop_reason });
                                    }
                                }
                                if let Some(usage) = data.get("usage") {
                                    let _ = tx.send(StreamEvent::Usage {
                                        input_tokens: usage["input_tokens"].as_u64().unwrap_or(0),
                                        output_tokens: usage["output_tokens"].as_u64().unwrap_or(0),
                                    });
                                }
                            }
                            "message_stop" => break,
                            "error" => {
                                let msg =
                                    data["error"]["message"].as_str().unwrap_or("Unknown error");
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
                let input: serde_json::Value = serde_json::from_str(&current_tool_input_json)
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
impl LlmProvider for AnthropicClient {
    fn model(&self) -> &str {
        &self.model
    }

    async fn stream_message(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError> {
        // Proactive refresh: check token expiry soon
        {
            let mut auth = self.auth.lock().await;
            if auth.is_claude_token_expiring_soon() {
                let _ = auth.refresh_oauth().await;
            }
        }

        // Merge consecutive messages with the same role (Anthropic requirement)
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

        // Ensure the first message is 'user' (Anthropic requirement)
        if let Some(first) = merged_messages.first() {
            if first.role != Role::User {
                // Prepend an empty user message if history starts with assistant
                merged_messages.insert(
                    0,
                    Message {
                        role: Role::User,
                        content: vec![ContentBlock::Text {
                            text: "Continuing from previous context...".to_string(),
                        }],
                    },
                );
            }
        }

        let max_attempts = 4;
        let mut last_error = None;

        for attempt in 0..max_attempts {
            let (auth_header_name, auth_header_value, is_oauth) = {
                let auth = self.auth.lock().await;
                let method = auth
                    .get_auth_method(&self.model)
                    .map_err(|e| AndromixError::Api {
                        status: 401,
                        message: e.to_string(),
                    })?;
                let is_oauth = auth.needs_oauth_beta();
                let (name, val) = match method {
                    andromix_core::auth::AuthMethod::ApiKey { header, key } => (header, key),
                    andromix_core::auth::AuthMethod::OAuth { header, token } => {
                        (header, format!("Bearer {}", token))
                    }
                    _ => {
                        return Err(AndromixError::Api {
                            status: 401,
                            message: "Invalid auth method for Claude".to_string(),
                        })
                    }
                };
                (name, val, is_oauth)
            };

            // anthropic-beta header: set once, conditionally include oauth scope
            let beta_header = if is_oauth {
                "oauth-2025-04-20,prompt-caching-2024-07-31"
            } else {
                "prompt-caching-2024-07-31"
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

            let request = self
                .http
                .post(format!("{ANTHROPIC_BASE}/messages"))
                .header(&auth_header_name, &auth_header_value)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("content-type", "application/json")
                .header("anthropic-beta", beta_header);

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
                    AndromixError::RateLimited {
                        retry_after_ms: backoff_ms,
                    }
                } else {
                    AndromixError::Overloaded
                });
                continue;
            }

            if status == 401 && attempt == 0 {
                let mut auth = self.auth.lock().await;
                if auth.refresh_oauth().await.is_ok() {
                    continue;
                }
            }

            if status == 403 {
                return Err(AndromixError::Api { 
                    status, 
                    message: format!("{}\n\nHint: This error often means your Anthropic API key or OAuth token has insufficient permissions.", text)
                });
            }

            return Err(AndromixError::Api {
                status,
                message: text,
            });
        }

        Err(last_error.unwrap_or(AndromixError::Api {
            status: 0,
            message: "All retry attempts exhausted".to_string(),
        }))
    }
}

/// Alias for backward compatibility
pub type ClaudeClient = AnthropicClient;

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

        // Merge consecutive messages with the same role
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

        for attempt in 0..max_attempts {
            let auth_method = {
                let auth = self.auth.lock().await;
                auth.get_auth_method(&self.model)
                    .map_err(|e| AndromixError::Api {
                        status: 401,
                        message: e.to_string(),
                    })?
            };

            let contents: Vec<serde_json::Value> = merged_messages.iter().map(|m| {
                let role = match m.role {
                    Role::User => "user",
                    Role::Assistant => "model",
                };
                let parts: Vec<serde_json::Value> = m.content.iter().map(|cb| {
                    match cb {
                        ContentBlock::Text { text } => serde_json::json!({ "text": text }),
                        ContentBlock::Image { source } => serde_json::json!({
                            "inline_data": {
                                "mime_type": source.media_type,
                                "data": source.data
                            }
                        }),
                        ContentBlock::Audio { source } => serde_json::json!({
                            "inline_data": {
                                "mime_type": source.media_type,
                                "data": source.data
                            }
                        }),
                        ContentBlock::ToolUse { id: _, name, input } => serde_json::json!({
                            "functionCall": {
                                "name": name,
                                "args": input
                            }
                        }),
                        ContentBlock::ToolResult { tool_use_id: _, name, content, is_error } => {
                            let mut parts = Vec::new();
                            for c in content {
                                if let Some(text) = &c.text {
                                    parts.push(serde_json::json!({ "text": text }));
                                }
                                if let Some(source) = &c.source {
                                    parts.push(serde_json::json!({
                                        "inline_data": {
                                            "mime_type": source.media_type,
                                            "data": source.data
                                        }
                                    }));
                                }
                                if let Some(audio) = &c.audio {
                                    parts.push(serde_json::json!({
                                        "inline_data": {
                                            "mime_type": audio.media_type,
                                            "data": audio.data
                                        }
                                    }));
                                }
                            }
                            
                            let response_obj = if is_error.unwrap_or(false) {
                                // For errors, we usually just want the text
                                let text = content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n");
                                serde_json::json!({ "error": text })
                            } else {
                                // Gemini expects functionResponse to have a single 'response' object
                                // If it's multimodal, we might need a different approach or just stick to text for now
                                // but let's try to pass the first text or just a generic success if no text.
                                let text = content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n");
                                serde_json::json!({ "result": text })
                            };

                            serde_json::json!({
                                "functionResponse": {
                                    "name": name.clone().unwrap_or_else(|| "unknown".to_string()),
                                    "response": response_obj
                                }
                            })
                        },
                    }
                }).collect();
                serde_json::json!({ "role": role, "parts": parts })
            }).collect();

            let gemini_tools = if !tools.is_empty() {
                let function_declarations: Vec<serde_json::Value> = tools
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.input_schema
                        })
                    })
                    .collect();
                Some(serde_json::json!([{ "functionDeclarations": function_declarations }]))
            } else {
                None
            };

            let system_instruction = if !system.is_empty() {
                let parts: Vec<serde_json::Value> = system
                    .iter()
                    .map(|s| serde_json::json!({ "text": s.text }))
                    .collect();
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

            if let Some(si) = system_instruction {
                body["system_instruction"] = si;
            }
            if let Some(t) = gemini_tools {
                body["tools"] = t;
            }

            // DEBUG: Inspect the payload being sent to Gemini (Compact)
            println!(
                "\nDEBUG: Gemini Payload: {}\n",
                serde_json::to_string(&body).unwrap_or_default()
            );
            tracing::debug!(
                "Gemini Request Body: {}",
                serde_json::to_string(&body).unwrap_or_default()
            );

            let (_, request) = match auth_method {
                andromix_core::auth::AuthMethod::GoogleApiKey { key } => {
                    let url = format!(
                        "{GEMINI_BASE}/models/{}:streamGenerateContent?alt=sse&key={}",
                        self.model, key
                    );
                    (url.clone(), self.http.post(url))
                }
                andromix_core::auth::AuthMethod::OAuth { header, token } => {
                    let url = format!(
                        "{GEMINI_BASE}/models/{}:streamGenerateContent?alt=sse",
                        self.model
                    );
                    let req = self
                        .http
                        .post(&url)
                        .header(header, format!("Bearer {}", token));
                    (url, req)
                }
                _ => {
                    let url = format!(
                        "{GEMINI_BASE}/models/{}:streamGenerateContent?alt=sse",
                        self.model
                    );
                    (url.clone(), self.http.post(url))
                }
            };

            let response = request
                .header("content-type", "application/json")
                .json(&body)
                .send()
                .await?;

            let status = response.status().as_u16();
            tracing::debug!("Gemini Response Status: {}", status);

            if response.status().is_success() {
                let (tx, rx) = mpsc::unbounded_channel();
                let byte_stream = response.bytes_stream();

                tokio::spawn(async move {
                    use eventsource_stream::Eventsource;
                    let mut stream = byte_stream.eventsource();
                    let mut has_function_calls = false;
                    let mut captured_stop_reason: Option<StopReason> = None;
                    let mut error_sent = false;

                    while let Some(event_result) = stream.next().await {
                        match event_result {
                            Ok(event) => {
                                let data: serde_json::Value =
                                    match serde_json::from_str(&event.data) {
                                        Ok(v) => v,
                                        Err(_) => continue,
                                    };

                                if let Some(error) = data.get("error") {
                                    let msg =
                                        error["message"].as_str().unwrap_or("Unknown Gemini error");
                                    let code = error["code"].as_u64().unwrap_or(0);
                                    let status = error["status"].as_str().unwrap_or("UNKNOWN");
                                    let _ = tx.send(StreamEvent::Error(format!(
                                        "Gemini API Error ({} - {}): {}",
                                        code, status, msg
                                    )));
                                    error_sent = true;
                                    break;
                                }

                                if let Some(candidates) =
                                    data.get("candidates").and_then(|c| c.as_array())
                                {
                                    for candidate in candidates {
                                        if let Some(content) = candidate.get("content") {
                                            if let Some(parts) =
                                                content.get("parts").and_then(|p| p.as_array())
                                            {
                                                for part in parts {
                                                    if let Some(text) =
                                                        part.get("text").and_then(|t| t.as_str())
                                                    {
                                                        let _ = tx.send(StreamEvent::TextDelta(
                                                            text.to_string(),
                                                        ));
                                                    }
                                                    if let Some(call) = part.get("functionCall") {
                                                        has_function_calls = true;
                                                        let name = call["name"]
                                                            .as_str()
                                                            .unwrap_or("")
                                                            .to_string();
                                                        let args = call["args"].clone();
                                                        let id = format!(
                                                            "call_{}",
                                                            uuid::Uuid::new_v4().simple()
                                                        );
                                                        let _ =
                                                            tx.send(StreamEvent::ToolUseStart {
                                                                id: id.clone(),
                                                                name: name.clone(),
                                                            });
                                                        let _ =
                                                            tx.send(StreamEvent::ToolUseComplete {
                                                                id,
                                                                name,
                                                                input: args,
                                                            });
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(finish_reason) =
                                            candidate.get("finishReason").and_then(|f| f.as_str())
                                        {
                                            let sr = if has_function_calls {
                                                StopReason::ToolUse
                                            } else {
                                                match finish_reason {
                                                    "STOP" => StopReason::EndTurn,
                                                    "MAX_TOKENS" => StopReason::MaxTokens,
                                                    "SAFETY" => {
                                                        let _ = tx.send(StreamEvent::Error(
                                                            "Response blocked by safety filters"
                                                                .to_string(),
                                                        ));
                                                        error_sent = true;
                                                        StopReason::EndTurn
                                                    }
                                                    "RECITATION" => {
                                                        let _ = tx.send(StreamEvent::Error("Response blocked due to recitation (copyright)".to_string()));
                                                        error_sent = true;
                                                        StopReason::EndTurn
                                                    }
                                                    _ => StopReason::EndTurn,
                                                }
                                            };
                                            captured_stop_reason = Some(sr);
                                            if error_sent {
                                                break;
                                            }
                                        }
                                    }
                                }

                                if let Some(usage) = data.get("usageMetadata") {
                                    let it = usage
                                        .get("promptTokenCount")
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or(0);
                                    let ot = usage
                                        .get("candidatesTokenCount")
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or(0);
                                    let _ = tx.send(StreamEvent::Usage {
                                        input_tokens: it,
                                        output_tokens: ot,
                                    });
                                }
                            }
                            Err(e) => {
                                let _ = tx.send(StreamEvent::Error(format!("Stream error: {}", e)));
                                error_sent = true;
                                break;
                            }
                        }
                    }

                    if !error_sent {
                        let sr = captured_stop_reason.unwrap_or({
                            if has_function_calls {
                                StopReason::ToolUse
                            } else {
                                StopReason::EndTurn
                            }
                        });
                        let _ = tx.send(StreamEvent::MessageComplete { stop_reason: sr });
                    }
                });
                return Ok(rx);
            }

            let text = response.text().await.unwrap_or_default();
            tracing::error!("Gemini Error Response ({}): {}", status, text);

            if (status == 429 || status == 503) && attempt < max_attempts - 1 {
                let backoff_ms = 1000 * (1 << attempt.min(3));
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                last_error = Some(AndromixError::Api {
                    status,
                    message: text,
                });
                continue;
            }

            if status == 401 && attempt == 0 {
                let mut auth = self.auth.lock().await;
                if auth.refresh_oauth().await.is_ok() {
                    continue;
                }
            }

            if status == 403 {
                return Err(AndromixError::Api { 
                    status, 
                    message: format!("{}\n\nHint: This error often means your Google OAuth token has insufficient scopes. Try logging in again with `andromix auth google-login` to use the correct scopes.", text)
                });
            }

            return Err(AndromixError::Api {
                status,
                message: text,
            });
        }

        Err(last_error.unwrap_or(AndromixError::Api {
            status: 0,
            message: "All Gemini retry attempts exhausted".to_string(),
        }))
    }
}

pub struct LocalClient {
    http: Client,
    model: String,
    base_url: String,
    max_tokens: u32,
}

impl LocalClient {
    pub fn new(
        _auth: andromix_core::auth::Auth,
        model: String,
        base_url: String,
        max_tokens: u32,
    ) -> Self {
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(600))
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            http,
            model,
            base_url,
            max_tokens,
        }
    }
}

#[async_trait]
impl LlmProvider for LocalClient {
    fn model(&self) -> &str {
        &self.model
    }

    async fn stream_message(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        _tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError> {
        let (tx, rx) = mpsc::unbounded_channel();
        let system_prompt = system
            .iter()
            .map(|s| s.text.clone())
            .collect::<Vec<_>>()
            .join("\n");

        let mut conversation = if !system_prompt.is_empty() {
            format!("<|system|>\n{}<|end|>\n", system_prompt)
        } else {
            String::new()
        };

        for message in messages {
            let role = match message.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            let content = message
                .content
                .iter()
                .filter_map(|c| c.text())
                .collect::<Vec<_>>()
                .join(" ");
            conversation.push_str(&format!("<|{}|>\n{}<|end|>\n", role, content));
        }
        conversation.push_str("<|assistant|>\n");

        // Ollama /api/generate format
        let body = serde_json::json!({
            "model": &self.model,
            "prompt": conversation,
            "stream": true,
            "options": { "num_predict": self.max_tokens },
        });

        let url = format!("{}/api/generate", self.base_url);
        let response = self
            .http
            .post(&url)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status().as_u16();
            let text = response.text().await.unwrap_or_default();
            return Err(AndromixError::Api {
                status,
                message: text,
            });
        }

        let byte_stream = response.bytes_stream();
        tokio::spawn(async move {
            use futures::StreamExt;
            let mut stream = byte_stream;
            let mut buf = String::new();
            while let Some(chunk) = stream.next().await {
                if let Ok(bytes) = chunk {
                    buf.push_str(&String::from_utf8_lossy(&bytes));
                    // Ollama streams newline-delimited JSON (not SSE)
                    while let Some(newline_pos) = buf.find('\n') {
                        let line = buf[..newline_pos].trim().to_string();
                        buf.drain(..=newline_pos);
                        if line.is_empty() {
                            continue;
                        }
                        if let Ok(data) = serde_json::from_str::<serde_json::Value>(&line) {
                            if let Some(response_text) = data["response"].as_str() {
                                if !response_text.is_empty() {
                                    let _ =
                                        tx.send(StreamEvent::TextDelta(response_text.to_string()));
                                }
                            }
                            if data["done"].as_bool().unwrap_or(false) {
                                let _ = tx.send(StreamEvent::MessageComplete {
                                    stop_reason: StopReason::EndTurn,
                                });
                                return;
                            }
                        }
                    }
                }
            }
            let _ = tx.send(StreamEvent::MessageComplete {
                stop_reason: StopReason::EndTurn,
            });
        });

        Ok(rx)
    }
}
