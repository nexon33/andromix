/// CRITICAL: Conversation Compaction to Prevent Token Burn
///
/// Problem: 1M → 4M → 9M → 20M token explosion
/// Solution: Sliding window + content summarization
use andromix_core::types::{ContentBlock, Message, Role, ToolResultContent};
use std::collections::HashSet;

pub struct ConversationCompactor {
    /// Maximum tokens to keep in conversation
    max_tokens: usize,
    /// How many recent messages to always preserve
    preserve_recent: usize,
    /// Minimum tokens to trigger compaction
    compaction_threshold: usize,
}

#[derive(Debug)]
pub struct CompactionStrategy {
    /// Total tokens before compaction
    tokens_before: usize,
    /// Total tokens after compaction
    tokens_after: usize,
    /// Number of messages removed
    messages_removed: usize,
    /// Number of tool results summarized
    tool_results_summarized: usize,
    /// Summary of what was compacted
    _compaction_summary: String,
}

impl ConversationCompactor {
    pub fn new() -> Self {
        Self {
            max_tokens: 50_000,           // 50K token sliding window
            preserve_recent: 10,          // Always keep last 10 messages
            compaction_threshold: 40_000, // Compact when over 40K
        }
    }

    /// Compact conversation to prevent token explosion
    pub fn compact_conversation(&self, messages: &[Message]) -> (Vec<Message>, CompactionStrategy) {
        let initial_tokens = self.estimate_total_tokens(messages);

        if initial_tokens < self.compaction_threshold {
            return (
                messages.to_vec(),
                CompactionStrategy {
                    tokens_before: initial_tokens,
                    tokens_after: initial_tokens,
                    messages_removed: 0,
                    tool_results_summarized: 0,
                    _compaction_summary: "No compaction needed".to_string(),
                },
            );
        }

        tracing::warn!(
            "🔥 Token burn detected: {} tokens, starting compaction",
            initial_tokens
        );

        // Strategy 1: Summarize large tool results first
        let (step1_messages, tool_summaries) = self.summarize_large_tool_results(messages);
        let step1_tokens = self.estimate_total_tokens(&step1_messages);

        tracing::info!("After tool result summarization: {} tokens", step1_tokens);

        // Strategy 2: Sliding window if still too large
        let (final_messages, window_summary) = if step1_tokens > self.max_tokens {
            self.apply_sliding_window(&step1_messages)
        } else {
            (step1_messages, "No sliding window applied".to_string())
        };

        let final_tokens = self.estimate_total_tokens(&final_messages);

        let strategy = CompactionStrategy {
            tokens_before: initial_tokens,
            tokens_after: final_tokens,
            messages_removed: messages.len() - final_messages.len(),
            tool_results_summarized: tool_summaries,
            _compaction_summary: format!(
                "Tool summarization: {}, Window: {}",
                tool_summaries, window_summary
            ),
        };

        tracing::info!(
            "🎯 Compaction complete: {} → {} tokens ({:.1}% reduction)",
            initial_tokens,
            final_tokens,
            (1.0 - final_tokens as f64 / initial_tokens as f64) * 100.0
        );

        (final_messages, strategy)
    }

    /// Summarize large tool results (file reads, command outputs)
    fn summarize_large_tool_results(&self, messages: &[Message]) -> (Vec<Message>, usize) {
        let mut result = Vec::new();
        let mut summaries_created = 0;

        // Keep recent messages untouched
        let preserve_from = messages.len().saturating_sub(self.preserve_recent);

        for (i, message) in messages.iter().enumerate() {
            if i >= preserve_from {
                // Always preserve recent messages
                result.push(message.clone());
                continue;
            }

            if matches!(message.role, Role::User) {
                // Check for large tool results to summarize
                let mut new_content = Vec::new();

                for content in &message.content {
                    match content {
                        ContentBlock::ToolResult {
                            tool_use_id,
                            name,
                            content: tool_content,
                            is_error,
                        } => {
                            let total_size: usize = tool_content
                                .iter()
                                .map(|c| c.text.as_ref().map(|t| t.len()).unwrap_or(0))
                                .sum();

                            if total_size > 2000 {
                                // Summarize large results
                                let summary =
                                    self.create_tool_result_summary(tool_content, total_size);
                                new_content.push(ContentBlock::ToolResult {
                                    tool_use_id: tool_use_id.clone(),
                                    name: name.clone(),
                                    content: vec![ToolResultContent::text(summary)],
                                    is_error: *is_error,
                                });
                                summaries_created += 1;
                            } else {
                                new_content.push(content.clone());
                            }
                        }
                        _ => new_content.push(content.clone()),
                    }
                }

                result.push(Message {
                    role: message.role,
                    content: new_content,
                });
            } else {
                result.push(message.clone());
            }
        }

        (result, summaries_created)
    }

    /// Create intelligent summary of tool result content
    fn create_tool_result_summary(
        &self,
        content: &[ToolResultContent],
        original_size: usize,
    ) -> String {
        let mut summary = format!("[SUMMARIZED: {} chars → ~200 chars]\n", original_size);

        // Analyze content type and create appropriate summary
        let full_text: String = content
            .iter()
            .filter_map(|c| c.text.as_ref())
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        if full_text.lines().count() > 50 {
            // Large file or command output
            let all_lines: Vec<_> = full_text.lines().collect();
            let first_lines = &all_lines[..5.min(all_lines.len())];
            let last_lines = &all_lines[all_lines.len().saturating_sub(5)..];

            summary.push_str(&format!(
                "Content preview:\n{}\n... ({} lines omitted) ...\n{}",
                first_lines.join("\n"),
                full_text.lines().count().saturating_sub(10),
                last_lines.join("\n")
            ));
        } else if full_text.len() > 2000 {
            // Long single content
            let preview_end = full_text
                .char_indices()
                .take_while(|(i, _)| *i < 500)
                .last()
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            let preview = &full_text[..preview_end];

            let suffix_start = full_text
                .char_indices()
                .rev()
                .take_while(|(i, _)| full_text.len() - *i <= 200)
                .last()
                .map(|(i, _)| i)
                .unwrap_or(full_text.len());
            let suffix = &full_text[suffix_start..];

            summary.push_str(&format!(
                "Content preview:\n{}...\n[{} chars omitted]\n...{}",
                preview,
                full_text
                    .len()
                    .saturating_sub(preview_end + (full_text.len() - suffix_start)),
                suffix
            ));
        } else {
            // Shouldn't happen, but fallback
            let end = full_text
                .char_indices()
                .take_while(|(i, _)| *i < 200)
                .last()
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            summary.push_str(&full_text[..end]);
        }

        summary
    }

    /// Apply sliding window while preserving tool_use/tool_result pairs
    fn apply_sliding_window(&self, messages: &[Message]) -> (Vec<Message>, String) {
        let mut result = Vec::new();
        let mut current_tokens = 0;
        let mut pending_tool_uses = HashSet::new();

        // Start from most recent and work backwards
        for message in messages.iter().rev() {
            let msg_tokens = self.estimate_message_tokens(message);

            // Check if we can add this message
            if current_tokens + msg_tokens > self.max_tokens && !result.is_empty() {
                // Check if this message has critical tool protocol content
                let has_pending_tool_use = matches!(message.role, Role::Assistant) && 
                    message.content.iter().any(|c| {
                        matches!(c, ContentBlock::ToolUse { id, .. } if pending_tool_uses.contains(id))
                    });

                let has_pending_tool_result = matches!(message.role, Role::User) &&
                    message.content.iter().any(|c| {
                        matches!(c, ContentBlock::ToolResult { tool_use_id, .. } if pending_tool_uses.contains(tool_use_id))
                    });

                if has_pending_tool_use || has_pending_tool_result {
                    // Must include to maintain protocol
                    result.insert(0, message.clone());
                    current_tokens += msg_tokens;
                } else {
                    // Safe to truncate
                    break;
                }
            } else {
                result.insert(0, message.clone());
                current_tokens += msg_tokens;
            }

            // Track tool_uses that need results
            match message.role {
                Role::Assistant => {
                    for content in &message.content {
                        match content {
                            ContentBlock::ToolUse { id, .. } => {
                                pending_tool_uses.insert(id.clone());
                            }
                            _ => {}
                        }
                    }
                }
                Role::User => {
                    for content in &message.content {
                        match content {
                            ContentBlock::ToolResult { tool_use_id, .. } => {
                                pending_tool_uses.remove(tool_use_id);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        let removed_count = messages.len() - result.len();
        let summary = if removed_count > 0 {
            format!(
                "Removed {} older messages via sliding window",
                removed_count
            )
        } else {
            "Sliding window preserved all messages".to_string()
        };

        (result, summary)
    }

    /// Estimate token count for a message
    fn estimate_message_tokens(&self, message: &Message) -> usize {
        // Rough estimate: ~4 chars per token
        let char_count: usize = message
            .content
            .iter()
            .map(|content| {
                match content {
                    ContentBlock::Text { text } => text.len(),
                    ContentBlock::Image { .. } => 1600 * 4, // Estimate 1600 tokens for image
                    ContentBlock::Audio { .. } => 3000 * 4, // Estimate 3000 tokens for audio (rough)
                    ContentBlock::ToolUse { input, .. } => {
                        serde_json::to_string(input).unwrap_or_default().len() + 50
                    }
                    ContentBlock::ToolResult { content, .. } => content
                        .iter()
                        .map(|c| c.text.as_ref().map(|t| t.len()).unwrap_or(0))
                        .sum(),
                }
            })
            .sum();

        char_count / 4 // Rough chars-to-tokens conversion
    }

    /// Estimate total tokens in conversation
    fn estimate_total_tokens(&self, messages: &[Message]) -> usize {
        messages
            .iter()
            .map(|m| self.estimate_message_tokens(m))
            .sum()
    }
}

/// Integration with Agent
impl crate::agent::Agent {
    /// Apply conversation compaction before API call
    pub fn compact_conversation_if_needed(&mut self) -> anyhow::Result<()> {
        let compactor = ConversationCompactor::new();
        let messages = self.history.messages();
        let (compacted_messages, strategy) = compactor.compact_conversation(messages);

        if strategy.messages_removed > 0 || strategy.tool_results_summarized > 0 {
            tracing::info!("🔧 Applied conversation compaction:");
            tracing::info!(
                "  Tokens: {} → {} ({:.1}% reduction)",
                strategy.tokens_before,
                strategy.tokens_after,
                (1.0 - strategy.tokens_after as f64 / strategy.tokens_before as f64) * 100.0
            );
            tracing::info!("  Messages removed: {}", strategy.messages_removed);
            tracing::info!(
                "  Tool results summarized: {}",
                strategy.tool_results_summarized
            );

            // Post-compaction validation: ensure no orphaned tool_results
            let mut tool_use_ids = std::collections::HashSet::new();
            for msg in &compacted_messages {
                for content in &msg.content {
                    if let ContentBlock::ToolUse { id, .. } = content {
                        tool_use_ids.insert(id.clone());
                    }
                }
            }

            // Filter out User messages that consist entirely of orphaned tool_results
            let validated: Vec<Message> = compacted_messages.into_iter().filter(|msg| {
                let dominated_by_orphans = !msg.content.is_empty() && msg.content.iter().all(|c| {
                    matches!(c, ContentBlock::ToolResult { tool_use_id, .. } if !tool_use_ids.contains(tool_use_id))
                });
                if dominated_by_orphans {
                    tracing::warn!("Compaction dropped orphaned tool_result message");
                }
                !dominated_by_orphans
            }).collect();

            // Update conversation history
            self.history.clear();
            for message in validated {
                self.history.push(message);
            }

            // Optionally notify user
            if strategy.tokens_before > 100_000 {
                println!(
                    "💡 Conversation compacted to prevent token burn ({} → {} tokens)",
                    strategy.tokens_before, strategy.tokens_after
                );
            }
        }

        Ok(())
    }
}
