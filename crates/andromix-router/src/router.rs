use andromix_api::{ClaudeClient as AnthropicClient, GeminiClient, LlmProvider};
use andromix_core::types::{
    ContentBlock, Message, ModelResponse, Prompt, Role, StopReason, SystemPrompt,
};
use andromix_inference::{custom_quantized::TransparentCache, LocalModel};
use anyhow::Result;
use std::collections::HashMap;
use std::sync::Mutex;

use crate::types::Model;

pub struct CacheManager {
    pool: Mutex<HashMap<u64, TransparentCache>>,
}

impl CacheManager {
    pub fn new() -> Self {
        Self {
            pool: Mutex::new(HashMap::new()),
        }
    }

    pub fn get(&self, hash: u64) -> Option<TransparentCache> {
        let pool = self.pool.lock().unwrap();
        pool.get(&hash).cloned()
    }

    pub fn insert(&self, hash: u64, cache: TransparentCache) {
        let mut pool = self.pool.lock().unwrap();
        pool.insert(hash, cache);
    }

    pub fn hash_tokens(tokens: &[u32]) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        tokens.hash(&mut hasher);
        hasher.finish()
    }
}

pub struct Router {
    anthropic_client: AnthropicClient,
    gemini_client: Option<GeminiClient>,
    local_model: Option<LocalModel>,
    cache_manager: CacheManager,
}

impl Router {
    pub fn new(
        anthropic_client: AnthropicClient,
        gemini_client: Option<GeminiClient>,
        local_model: Option<LocalModel>,
    ) -> Self {
        Self {
            anthropic_client,
            gemini_client,
            local_model,
            cache_manager: CacheManager::new(),
        }
    }

    fn hash_messages(&self, system: &[SystemPrompt], messages: &[Message]) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();

        for s in system {
            s.text.hash(&mut hasher);
        }
        for m in messages {
            m.role.hash(&mut hasher);
            for cb in &m.content {
                if let ContentBlock::Text { text } = cb {
                    text.hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    }

    pub async fn route(&self, model: &Model, prompt: &Prompt) -> Result<ModelResponse> {
        use andromix_api::stream::StreamEvent;

        match model {
            Model::Claude => {
                let mut rx = self
                    .anthropic_client
                    .stream_message(&prompt.system, &prompt.messages, &prompt.tools)
                    .await?;
                let mut assistant_content = Vec::new();
                let mut current_text = String::new();
                let mut stop_reason = StopReason::EndTurn;

                while let Some(event) = rx.recv().await {
                    match event {
                        StreamEvent::TextDelta(text) => {
                            current_text.push_str(&text);
                        }
                        StreamEvent::ToolUseStart { .. } => {
                            if !current_text.is_empty() {
                                assistant_content.push(ContentBlock::Text {
                                    text: std::mem::take(&mut current_text),
                                });
                            }
                        }
                        StreamEvent::ToolUseComplete { id, name, input } => {
                            assistant_content.push(ContentBlock::ToolUse { id, name, input });
                        }
                        StreamEvent::MessageComplete { stop_reason: sr } => {
                            stop_reason = sr;
                        }
                        _ => {}
                    }
                }

                if !current_text.is_empty() {
                    assistant_content.push(ContentBlock::Text { text: current_text });
                }

                Ok(ModelResponse {
                    message: Message {
                        role: Role::Assistant,
                        content: assistant_content,
                    },
                    stop_reason,
                    usage: None,
                })
            }
            Model::Nanbeige3B => {
                if let Some(local_model) = &self.local_model {
                    // 1. Incremental Prefix Caching Loop
                    let mut best_cache = None;
                    let mut cached_count = 0;

                    for i in (1..=prompt.messages.len()).rev() {
                        let prefix_msgs = &prompt.messages[..i];
                        let hash = self.hash_messages(&prompt.system, prefix_msgs);
                        if let Some(cache) = self.cache_manager.get(hash) {
                            tracing::info!("🚀 Found cached prefix with {} messages!", i);
                            best_cache = Some(cache);
                            cached_count = i;
                            break;
                        }
                    }

                    // 2. Build remaining cache incrementally if needed
                    for i in cached_count..prompt.messages.len() {
                        let msg = &prompt.messages[i];
                        let role = match msg.role {
                            Role::User => "user",
                            Role::Assistant => "assistant",
                        };
                        let mut msg_text = format!("<|im_start|>{}\n", role);
                        for block in &msg.content {
                            if let ContentBlock::Text { text } = block {
                                msg_text.push_str(text);
                            }
                        }
                        msg_text.push_str("<|im_end|>\n");

                        let tokens = local_model.tokenize(&msg_text)?;
                        tracing::info!(
                            "🧠 Pre-filling message {}/{} ({} tokens)...",
                            i + 1,
                            prompt.messages.len(),
                            tokens.len()
                        );

                        match local_model
                            .prefill_chunk_modular(tokens, best_cache.clone())
                            .await
                        {
                            Ok(new_cache) => {
                                best_cache = Some(new_cache.clone());
                                let hash =
                                    self.hash_messages(&prompt.system, &prompt.messages[..=i]);
                                self.cache_manager.insert(hash, new_cache);
                            }
                            Err(e) => {
                                tracing::error!("❌ Incremental pre-fill failed: {}", e);
                                break;
                            }
                        }
                    }

                    // 3. Start the actual streaming request with the best possible prefix cache
                    let mut rx = local_model
                        .stream_message_modular(
                            &prompt.system,
                            &prompt.messages,
                            &prompt.tools,
                            best_cache,
                        )
                        .await?;

                    let mut assistant_content = Vec::new();
                    let mut current_text = String::new();
                    let mut stop_reason = StopReason::EndTurn;

                    while let Some(event) = rx.recv().await {
                        match event {
                            StreamEvent::TextDelta(text) => {
                                current_text.push_str(&text);
                            }
                            StreamEvent::ToolUseComplete { id, name, input } => {
                                if !current_text.is_empty() {
                                    assistant_content.push(ContentBlock::Text {
                                        text: std::mem::take(&mut current_text),
                                    });
                                }
                                assistant_content.push(ContentBlock::ToolUse { id, name, input });
                            }
                            StreamEvent::MessageComplete { stop_reason: sr } => {
                                stop_reason = sr;
                            }
                            _ => {}
                        }
                    }

                    if !current_text.is_empty() {
                        assistant_content.push(ContentBlock::Text { text: current_text });
                    }

                    Ok(ModelResponse {
                        message: Message {
                            role: Role::Assistant,
                            content: assistant_content,
                        },
                        stop_reason,
                        usage: None,
                    })
                } else {
                    Err(anyhow::anyhow!("Local model not configured"))
                }
            }
            Model::Gemini => {
                if let Some(gemini) = &self.gemini_client {
                    let mut rx = gemini
                        .stream_message(&prompt.system, &prompt.messages, &prompt.tools)
                        .await?;
                    let mut assistant_content = Vec::new();
                    let mut current_text = String::new();
                    let mut stop_reason = StopReason::EndTurn;

                    while let Some(event) = rx.recv().await {
                        match event {
                            StreamEvent::TextDelta(text) => {
                                current_text.push_str(&text);
                            }
                            StreamEvent::ToolUseComplete { id, name, input } => {
                                if !current_text.is_empty() {
                                    assistant_content.push(ContentBlock::Text {
                                        text: std::mem::take(&mut current_text),
                                    });
                                }
                                assistant_content.push(ContentBlock::ToolUse { id, name, input });
                            }
                            StreamEvent::MessageComplete { stop_reason: sr } => {
                                stop_reason = sr;
                            }
                            _ => {}
                        }
                    }

                    if !current_text.is_empty() {
                        assistant_content.push(ContentBlock::Text { text: current_text });
                    }

                    Ok(ModelResponse {
                        message: Message {
                            role: Role::Assistant,
                            content: assistant_content,
                        },
                        stop_reason,
                        usage: None,
                    })
                } else {
                    Err(anyhow::anyhow!("Gemini model not configured"))
                }
            }
        }
    }

    /// Intelligent Map-Reduce: Chunk messages, summarize with Gemini, synthesize results.
    async fn summarize_messages(&self, messages: &[Message]) -> Result<Vec<Message>> {
        let gemini = self
            .gemini_client
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Gemini required for summarization"))?;

        let mut all_text = String::new();
        for m in messages {
            for cb in &m.content {
                if let ContentBlock::Text { text } = cb {
                    all_text.push_str(text);
                    all_text.push('\n');
                }
            }
        }

        // 1. Chunking (approx 6000 tokens per chunk)
        let chunks = self.chunk_text(&all_text, 6000);
        tracing::info!(
            "📦 Split into {} chunks for parallel summarization",
            chunks.len()
        );

        // 2. Map: Parallel summarization
        let mut summary_futures = Vec::new();
        for chunk in chunks {
            summary_futures.push(self.summarize_chunk(gemini, chunk));
        }

        let chunk_summaries = futures::future::try_join_all(summary_futures).await?;

        // 3. Reduce: Final synthesis
        let combined_summaries = chunk_summaries.join("\n\n");
        let final_summary = self.summarize_chunk(gemini, format!("Synthesize these individual chunk summaries into one cohesive contextually rich summary that preserves all key facts and architectural details for a local model to use:\n\n{}", combined_summaries)).await?;

        Ok(vec![Message {
            role: Role::User,
            content: vec![ContentBlock::Text { 
                text: format!("Here is a compressed summary of the preceding massive context ({} chunks reduced via Gemini):\n\n{}", chunk_summaries.len(), final_summary) 
            }],
        }])
    }

    async fn summarize_chunk(&self, gemini: &GeminiClient, text: String) -> Result<String> {
        use andromix_api::stream::StreamEvent;

        let system = vec![andromix_core::types::SystemPrompt::new("You are a high-compression summarization engine. Extract all key technical details, file paths, and logic while reducing word count by 80%.")];
        let messages = vec![Message {
            role: Role::User,
            content: vec![ContentBlock::Text { text }],
        }];

        let mut rx = gemini
            .stream_message(&system, &messages, &[])
            .await
            .map_err(|e| anyhow::anyhow!("Gemini summarization failed: {}", e))?;

        let mut summary = String::new();
        while let Some(event) = rx.recv().await {
            if let StreamEvent::TextDelta(delta) = event {
                summary.push_str(&delta);
            }
        }
        Ok(summary)
    }

    fn chunk_text(&self, text: &str, tokens_per_chunk: usize) -> Vec<String> {
        // Naive but safe character-based approximation (4 chars per token)
        let chars_per_chunk = tokens_per_chunk * 4;
        let mut chunks = Vec::new();
        let mut start = 0;
        let text_chars: Vec<char> = text.chars().collect();

        while start < text_chars.len() {
            let end = (start + chars_per_chunk).min(text_chars.len());
            chunks.push(text_chars[start..end].iter().collect());
            start = end;
        }
        chunks
    }
}
