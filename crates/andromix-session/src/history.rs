use andromix_api::client::LlmProvider;
use andromix_api::stream::StreamEvent;
use andromix_core::types::{ContentBlock, Message, Role};
use anyhow::Result;
use std::sync::Arc;

/// A self-contained, relocatable semantic block of context.
#[derive(Debug, Clone)]
pub struct DenseChunk {
    pub id: String,
    pub original_message: Message,
    pub dense_summary: String,
    pub metadata: ChunkMetadata,
}

#[derive(Debug, Clone, Default)]
pub struct ChunkMetadata {
    pub tokens: usize,
    pub importance: f32, // 0.0-1.0
    pub tags: Vec<String>,
    pub redundant_with: Vec<String>, // IDs of other chunks this overlaps with
}

/// A concatenatable context store that supports rapid reconstruction and deduplication.
pub struct DenseContextStore {
    chunks: Vec<DenseChunk>,
    max_tokens: usize,
    summarizer: Option<Arc<dyn LlmProvider>>,
}

impl DenseContextStore {
    pub fn new(max_tokens: usize, summarizer: Option<Arc<dyn LlmProvider>>) -> Self {
        Self {
            chunks: Vec::new(),
            max_tokens,
            summarizer,
        }
    }

    /// Preprocess a new response into a dense chunk.
    pub async fn add_message(&mut self, message: Message) -> Result<()> {
        let id = uuid::Uuid::new_v4().to_string();

        // Rapid reconstruction: summarize the message in a single chunk
        let dense_summary = if let Some(ref s) = self.summarizer {
            self.generate_dense_summary(s, &message).await?
        } else {
            // Fallback: simple truncation if no summarizer available
            let raw = message
                .content
                .iter()
                .filter_map(|c| c.text())
                .collect::<Vec<_>>()
                .join("\n");
            if raw.len() > 500 {
                let end = raw
                    .char_indices()
                    .take_while(|(i, _)| *i < 497)
                    .last()
                    .map(|(i, c)| i + c.len_utf8())
                    .unwrap_or(0);
                format!("{}...", &raw[..end])
            } else {
                raw
            }
        };

        let chunk = DenseChunk {
            id,
            original_message: message,
            dense_summary,
            metadata: ChunkMetadata::default(), // Further analysis could populate this
        };

        self.chunks.push(chunk);
        self.enforce_token_limit();
        Ok(())
    }

    async fn generate_dense_summary(
        &self,
        provider: &Arc<dyn LlmProvider>,
        message: &Message,
    ) -> Result<String> {
        let text = message
            .content
            .iter()
            .filter_map(|c| c.text())
            .collect::<Vec<_>>()
            .join("\n");
        let system = vec![andromix_core::types::SystemPrompt::new("Summarize the following turn into a single, high-density, concatenatable context chunk. Preserve all technical facts, file paths, and results while removing conversational filler.")];
        let messages = vec![Message {
            role: Role::User,
            content: vec![ContentBlock::Text {
                text: format!("Turn content:\n{}", text),
            }],
        }];

        let mut rx = provider
            .stream_message(&system, &messages, &[])
            .await
            .map_err(|e| anyhow::anyhow!("Preprocessing failed: {}", e))?;

        let mut summary = String::new();
        while let Some(event) = rx.recv().await {
            if let StreamEvent::TextDelta(delta) = event {
                summary.push_str(&delta);
            }
        }
        Ok(summary)
    }

    /// Concatenate chunks to reconstruct a rapid-load prompt context.
    pub fn assemble_context(&self) -> Vec<Message> {
        if self.chunks.is_empty() {
            return vec![];
        }

        let mut concatenated_dense = String::new();
        concatenated_dense.push_str("--- PREPROCESSED CONTEXT BLOCKS ---\n");

        for chunk in &self.chunks {
            concatenated_dense
                .push_str(&format!("[Chunk {}]: {}\n", chunk.id, chunk.dense_summary));
        }

        vec![Message {
            role: Role::User,
            content: vec![ContentBlock::Text {
                text: concatenated_dense,
            }],
        }]
    }

    /// Split large existing chunks or drop redundant ones.
    pub async fn deduplicate(&mut self) -> Result<()> {
        if self.chunks.len() < 2 || self.summarizer.is_none() {
            return Ok(());
        }

        // This would use Gemini to analyze all dense_summaries and identify overlap
        // For now, we'll just keep it as a stub for the "remove redundant info" requirement
        Ok(())
    }

    fn enforce_token_limit(&mut self) {
        // Simple chunk-based pruning if we exceed max_tokens (approximate)
        while self.chunks.len() > 20 {
            // Heuristic: keep last 20 dense chunks
            self.chunks.remove(0);
        }
    }

    /// Sync chunks from another store.
    pub fn sync_from(&mut self, other: &DenseContextStore) {
        self.chunks = other.chunks.clone();
    }
}

/// Manages conversation history with basic context window awareness
pub struct ConversationHistory {
    messages: Vec<Message>,
    max_messages: usize,
}

impl ConversationHistory {
    pub fn new(max_messages: usize) -> Self {
        Self {
            messages: Vec::new(),
            max_messages,
        }
    }

    pub fn push(&mut self, message: Message) {
        self.messages.push(message);

        // Simple pruning: keep system-relevant messages
        if self.messages.len() > self.max_messages {
            // Remove oldest messages, keeping at least the first user message
            let remove_count = self.messages.len() - self.max_messages;
            self.messages.drain(1..=remove_count);
        }
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    pub fn clear(&mut self) {
        self.messages.clear();
    }

    pub fn len(&self) -> usize {
        self.messages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Replace the entire history (for session restore)
    pub fn set_messages(&mut self, messages: Vec<Message>) {
        self.messages = messages;
    }
}
