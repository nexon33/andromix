/// CRITICAL FIX: Conversation History Management for Tool Use Protocol
/// 
/// Problem: Context truncation breaks tool_use/tool_result pairing
/// Solution: Protocol-aware message pruning

use andromix_core::types::{Message, ContentBlock, Role};
use std::collections::HashSet;

pub struct ProtocolAwareHistoryManager {
    max_context_length: usize,
    safety_buffer: usize,
}

impl ProtocolAwareHistoryManager {
    pub fn new(max_context_length: usize) -> Self {
        Self {
            max_context_length,
            safety_buffer: 1000, // Reserve space for response
        }
    }
    
    /// Truncate messages while preserving tool_use/tool_result protocol
    pub fn truncate_preserving_protocol(&self, messages: &[Message]) -> Vec<Message> {
        let mut result = Vec::new();
        let mut current_length = 0;
        let target_length = self.max_context_length - self.safety_buffer;
        
        // CRITICAL: Always keep the most recent tool_use blocks
        let mut pending_tool_uses = HashSet::new();
        
        // Pass 1: Identify tool_uses that need their results preserved
        for message in messages.iter().rev() {
            match message.role {
                Role::Assistant => {
                    for content in &message.content {
                        if let ContentBlock::ToolUse { id, .. } = content {
                            pending_tool_uses.insert(id.clone());
                        }
                    }
                }
                Role::User => {
                    // Remove tool_uses that have results
                    for content in &message.content {
                        if let ContentBlock::ToolResult { tool_use_id, .. } = content {
                            pending_tool_uses.remove(tool_use_id);
                        }
                    }
                }
            }
        }
        
        // Pass 2: Build truncated history, ensuring protocol compliance
        for message in messages.iter().rev() {
            let msg_length = self.estimate_message_length(message);
            
            // Check if adding this message would exceed limits
            if current_length + msg_length > target_length && !result.is_empty() {
                // CRITICAL: Check if truncating here would break protocol
                if self.would_break_protocol(message, &pending_tool_uses) {
                    // Must include this message to maintain protocol
                    tracing::warn!("Including message that exceeds context to maintain tool protocol");
                    result.insert(0, message.clone());
                    current_length += msg_length;
                    
                    // Update pending tool uses
                    self.update_pending_tool_uses(message, &mut pending_tool_uses);
                } else {
                    // Safe to truncate here
                    break;
                }
            } else {
                result.insert(0, message.clone());
                current_length += msg_length;
                
                // Update pending tool uses
                self.update_pending_tool_uses(message, &mut pending_tool_uses);
            }
        }
        
        // Pass 3: Final protocol validation
        if let Err(e) = self.validate_protocol(&result) {
            tracing::error!("Protocol validation failed after truncation: {}", e);
            tracing::error!("Falling back to aggressive truncation");
            
            // Emergency fallback: Remove orphaned tool_results
            return self.remove_orphaned_tool_results(&result);
        }
        
        result
    }
    
    /// Check if truncating at this message would break tool protocol
    fn would_break_protocol(&self, message: &Message, pending_tool_uses: &HashSet<String>) -> bool {
        match message.role {
            Role::Assistant => {
                // Check if this message has tool_uses that still need results
                message.content.iter().any(|content| {
                    matches!(content, ContentBlock::ToolUse { id, .. } if pending_tool_uses.contains(id))
                })
            }
            Role::User => {
                // Check if this message has tool_results for pending tool_uses
                message.content.iter().any(|content| {
                    matches!(content, ContentBlock::ToolResult { tool_use_id, .. } if pending_tool_uses.contains(tool_use_id))
                })
            }
        }
    }
    
    /// Update pending tool uses based on message content
    fn update_pending_tool_uses(&self, message: &Message, pending_tool_uses: &mut HashSet<String>) {
        match message.role {
            Role::Assistant => {
                for content in &message.content {
                    if let ContentBlock::ToolUse { id, .. } = content {
                        pending_tool_uses.insert(id.clone());
                    }
                }
            }
            Role::User => {
                for content in &message.content {
                    if let ContentBlock::ToolResult { tool_use_id, .. } = content {
                        pending_tool_uses.remove(tool_use_id);
                    }
                }
            }
        }
    }
    
    /// Validate that all tool_results have matching tool_uses
    fn validate_protocol(&self, messages: &[Message]) -> anyhow::Result<()> {
        let mut tool_uses = HashSet::new();
        
        for message in messages {
            match message.role {
                Role::Assistant => {
                    for content in &message.content {
                        if let ContentBlock::ToolUse { id, .. } = content {
                            tool_uses.insert(id.clone());
                        }
                    }
                }
                Role::User => {
                    for content in &message.content {
                        if let ContentBlock::ToolResult { tool_use_id, .. } = content {
                            if !tool_uses.contains(tool_use_id) {
                                anyhow::bail!(
                                    "Orphaned tool_result with tool_use_id: {} (available: {:?})",
                                    tool_use_id,
                                    tool_uses
                                );
                            }
                        }
                    }
                }
            }
        }
        
        Ok(())
    }
    
    /// Emergency fallback: Remove orphaned tool_results
    fn remove_orphaned_tool_results(&self, messages: &[Message]) -> Vec<Message> {
        let mut tool_uses = HashSet::new();
        let mut result = Vec::new();
        
        for message in messages {
            match message.role {
                Role::Assistant => {
                    // Add all tool_uses
                    for content in &message.content {
                        if let ContentBlock::ToolUse { id, .. } = content {
                            tool_uses.insert(id.clone());
                        }
                    }
                    result.push(message.clone());
                }
                Role::User => {
                    // Filter out orphaned tool_results
                    let filtered_content: Vec<_> = message.content.iter()
                        .filter(|content| {
                            match content {
                                ContentBlock::ToolResult { tool_use_id, .. } => {
                                    if tool_uses.contains(tool_use_id) {
                                        true // Keep valid tool_results
                                    } else {
                                        tracing::warn!("Removing orphaned tool_result: {}", tool_use_id);
                                        false // Remove orphaned ones
                                    }
                                }
                                _ => true // Keep non-tool content
                            }
                        })
                        .cloned()
                        .collect();
                    
                    // Only add message if it has content after filtering
                    if !filtered_content.is_empty() {
                        result.push(Message {
                            role: message.role,
                            content: filtered_content,
                        });
                    }
                }
            }
        }
        
        result
    }
    
    /// Rough estimate of message length for context management
    fn estimate_message_length(&self, message: &Message) -> usize {
        message.content.iter().map(|content| {
            match content {
                ContentBlock::Text { text } => text.len(),
                ContentBlock::ToolUse { input, .. } => {
                    serde_json::to_string(input).unwrap_or_default().len() + 100
                }
                ContentBlock::ToolResult { content, .. } => {
                    content.iter().map(|c| c.text.as_ref().map(|t| t.len()).unwrap_or(0)).sum::<usize>()
                }
            }
        }).sum()
    }
}

/// Integration point for Agent
impl crate::agent::Agent {
    /// Replace the current history truncation with protocol-aware version
    fn truncate_history_safely(&mut self, max_length: usize) {
        let manager = ProtocolAwareHistoryManager::new(max_length);
        let messages = self.history.messages();
        let truncated = manager.truncate_preserving_protocol(messages);
        
        if truncated.len() != messages.len() {
            tracing::info!(
                "Truncated conversation: {} -> {} messages (protocol-safe)",
                messages.len(),
                truncated.len()
            );
        }
        
        // Update history with truncated version
        self.history.clear();
        for message in truncated {
            self.history.push(message);
        }
    }
}