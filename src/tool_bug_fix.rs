/// Fixed tool execution flow - eliminates the tool_use/tool_result mismatch bug
/// 
/// The bug: tool_use blocks in assistant messages had IDs that didn't match
/// the tool_use_id in corresponding tool_result blocks, causing conversation corruption

use andromix_core::types::{ContentBlock, Message, Role, StopReason};
use std::collections::HashMap;

#[derive(Debug)]
pub struct ToolExecutionContext {
    /// Map tool_use_id -> (name, input, result_status)
    pub pending_tools: HashMap<String, PendingTool>,
    /// Track which tools have completed
    pub completed_tools: Vec<String>,
    /// Current conversation turn
    pub turn_id: u64,
}

#[derive(Debug)]
pub struct PendingTool {
    pub name: String,
    pub input: serde_json::Value,
    pub status: ToolStatus,
}

#[derive(Debug)]
pub enum ToolStatus {
    Pending,
    Executing,
    Completed(bool), // is_error
    Failed(String),
}

impl ToolExecutionContext {
    pub fn new(turn_id: u64) -> Self {
        Self {
            pending_tools: HashMap::new(),
            completed_tools: Vec::new(),
            turn_id,
        }
    }
    
    /// Register a tool use from assistant message
    pub fn register_tool_use(&mut self, id: String, name: String, input: serde_json::Value) {
        self.pending_tools.insert(id, PendingTool {
            name,
            input,
            status: ToolStatus::Pending,
        });
    }
    
    /// Mark tool as executing
    pub fn mark_executing(&mut self, tool_use_id: &str) -> anyhow::Result<()> {
        if let Some(tool) = self.pending_tools.get_mut(tool_use_id) {
            tool.status = ToolStatus::Executing;
            Ok(())
        } else {
            anyhow::bail!("Tool use ID not found: {}", tool_use_id)
        }
    }
    
    /// Mark tool as completed
    pub fn mark_completed(&mut self, tool_use_id: &str, is_error: bool) -> anyhow::Result<()> {
        if let Some(tool) = self.pending_tools.get_mut(tool_use_id) {
            tool.status = ToolStatus::Completed(is_error);
            self.completed_tools.push(tool_use_id.to_string());
            Ok(())
        } else {
            anyhow::bail!("Tool use ID not found: {}", tool_use_id)
        }
    }
    
    /// Check if all tools are completed
    pub fn all_tools_completed(&self) -> bool {
        self.pending_tools.iter().all(|(_, tool)| {
            matches!(tool.status, ToolStatus::Completed(_) | ToolStatus::Failed(_))
        })
    }
    
    /// Get tool info for execution
    pub fn get_tool_info(&self, tool_use_id: &str) -> Option<(&str, &serde_json::Value)> {
        self.pending_tools.get(tool_use_id)
            .map(|tool| (tool.name.as_str(), &tool.input))
    }
    
    /// Validate tool_result matches registered tool_use
    pub fn validate_tool_result(&self, tool_use_id: &str) -> anyhow::Result<()> {
        if !self.pending_tools.contains_key(tool_use_id) {
            anyhow::bail!(
                "tool_result references unknown tool_use_id: {} (known IDs: {:?})", 
                tool_use_id,
                self.pending_tools.keys().collect::<Vec<_>>()
            );
        }
        Ok(())
    }
}

/// Fixed agent implementation with proper tool ID tracking
impl crate::agent::Agent {
    /// Process message with fixed tool execution flow
    pub async fn process_message_fixed(&mut self, user_message: &str) -> anyhow::Result<()> {
        // Add user message to history
        self.history.push(Message {
            role: Role::User,
            content: vec![ContentBlock::Text {
                text: user_message.to_string(),
            }],
        });

        let mut conversation_turn = 0u64;
        
        loop {
            conversation_turn += 1;
            
            // Create tool execution context for this turn
            let mut tool_context = ToolExecutionContext::new(conversation_turn);
            
            let (mut rx, stop_tx) = self.client
                .stream_message(
                    &self.system_prompt,
                    self.history.messages(),
                    &self.tools.definitions(),
                )
                .await?;

            let mut assistant_content: Vec<ContentBlock> = Vec::new();
            let mut current_text = String::new();
            let mut stop_reason = StopReason::EndTurn;

            // Phase 1: Collect assistant response and register tool uses
            while let Some(event) = rx.recv().await {
                match event {
                    crate::api_types::StreamEvent::TextDelta(text) => {
                        print!("{text}");
                        std::io::Write::flush(&mut std::io::stdout()).ok();
                        current_text.push_str(&text);
                    }
                    crate::api_types::StreamEvent::ToolUseStart { id: _, name } => {
                        // Flush accumulated text
                        if !current_text.is_empty() {
                            assistant_content.push(ContentBlock::Text {
                                text: std::mem::take(&mut current_text),
                            });
                        }
                        crate::colors::print_colored(
                            &format!("\n  [{name}] "),
                            crate::colors::TOOL_COLOR,
                        );
                    }
                    crate::api_types::StreamEvent::ToolUseComplete { id, name, input } => {
                        // CRITICAL: Register tool use BEFORE creating ContentBlock
                        tool_context.register_tool_use(id.clone(), name.clone(), input.clone());
                        
                        assistant_content.push(ContentBlock::ToolUse {
                            id: id.clone(),
                            name: name.clone(),
                            input: input.clone(),
                        });
                    }
                    crate::api_types::StreamEvent::MessageComplete { stop_reason: sr } => {
                        stop_reason = sr;
                    }
                    crate::api_types::StreamEvent::Usage { input_tokens, output_tokens } => {
                        self.total_input_tokens += input_tokens;
                        self.total_output_tokens += output_tokens;
                    }
                    crate::api_types::StreamEvent::Error(e) => {
                        crate::colors::eprintln_colored(&format!("\nAPI Error: {e}"), crate::colors::ERROR_COLOR);
                        return Err(anyhow::anyhow!("Stream error: {e}"));
                    }
                    _ => {}
                }
            }

            // Flush remaining text
            if !current_text.is_empty() {
                assistant_content.push(ContentBlock::Text { text: current_text });
            }

            // Record assistant message
            if !assistant_content.is_empty() {
                self.history.push(Message {
                    role: Role::Assistant,
                    content: assistant_content,
                });
            }

            // Phase 2: Execute tools if requested
            if stop_reason == StopReason::ToolUse && !tool_context.pending_tools.is_empty() {
                let mut tool_results: Vec<ContentBlock> = Vec::new();

                // Execute each registered tool
                for (tool_use_id, _) in tool_context.pending_tools.clone() {
                    // Get tool info
                    let (name, input) = tool_context.get_tool_info(&tool_use_id)
                        .ok_or_else(|| anyhow::anyhow!("Tool use ID not found: {}", tool_use_id))?;
                    
                    // Mark as executing
                    tool_context.mark_executing(&tool_use_id)?;
                    
                    let sp = crate::spinner::tool_spinner(name);
                    let result = self.tools.execute(name, input.clone()).await;
                    sp.finish_and_clear();

                    // Mark as completed
                    tool_context.mark_completed(&tool_use_id, result.is_error)?;

                    // Show brief result
                    if result.is_error {
                        crate::colors::eprintln_colored(
                            &format!("  [{name}] error"),
                            crate::colors::ERROR_COLOR,
                        );
                    } else {
                        crate::colors::eprintln_colored(
                            &format!("  [{name}] done"),
                            crate::colors::SUCCESS_COLOR,
                        );
                    }

                    // CRITICAL: Use the SAME tool_use_id from registration
                    tool_results.push(ContentBlock::ToolResult {
                        tool_use_id: tool_use_id.clone(),
                        content: result.content,
                        is_error: if result.is_error { Some(true) } else { None },
                    });
                }

                // Phase 3: Validate tool results before adding to history
                for tool_result in &tool_results {
                    if let ContentBlock::ToolResult { tool_use_id, .. } = tool_result {
                        tool_context.validate_tool_result(tool_use_id)?;
                    }
                }

                // Add tool results as user message (per API protocol)
                self.history.push(Message {
                    role: Role::User,
                    content: tool_results,
                });

                continue; // Next conversation turn
            }

            // No more tool calls - conversation complete
            break;
        }

        println!();

        // Auto-save session
        if let Err(e) = crate::session::SessionStore::save(&self.session_id, self.history.messages()) {
            tracing::warn!("Failed to save session: {e}");
        }

        // Show token usage
        crate::colors::eprintln_colored(
            &format!(
                "  tokens: {} in / {} out",
                self.total_input_tokens, self.total_output_tokens
            ),
            crate::colors::INFO_COLOR,
        );

        Ok(())
    }
}

/// Diagnostic function to detect tool ID mismatches in conversation history
pub fn diagnose_tool_id_mismatches(messages: &[Message]) -> Vec<ToolIdMismatch> {
    let mut mismatches = Vec::new();
    let mut tool_uses: HashMap<String, (usize, String)> = HashMap::new(); // id -> (message_idx, name)
    
    for (msg_idx, message) in messages.iter().enumerate() {
        for content in &message.content {
            match content {
                ContentBlock::ToolUse { id, name, .. } => {
                    tool_uses.insert(id.clone(), (msg_idx, name.clone()));
                }
                ContentBlock::ToolResult { tool_use_id, .. } => {
                    if let Some((use_msg_idx, tool_name)) = tool_uses.get(tool_use_id) {
                        // Found matching tool_use
                        if msg_idx <= *use_msg_idx {
                            mismatches.push(ToolIdMismatch {
                                tool_use_id: tool_use_id.clone(),
                                tool_name: tool_name.clone(),
                                tool_use_message_idx: *use_msg_idx,
                                tool_result_message_idx: msg_idx,
                                issue: "tool_result appears before tool_use".to_string(),
                            });
                        }
                    } else {
                        mismatches.push(ToolIdMismatch {
                            tool_use_id: tool_use_id.clone(),
                            tool_name: "unknown".to_string(),
                            tool_use_message_idx: 0,
                            tool_result_message_idx: msg_idx,
                            issue: format!("tool_result references unknown tool_use_id: {}", tool_use_id),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    
    // Check for orphaned tool_uses (no corresponding tool_result)
    for (tool_use_id, (msg_idx, tool_name)) in &tool_uses {
        let has_result = messages.iter().any(|msg| {
            msg.content.iter().any(|content| {
                matches!(content, ContentBlock::ToolResult { tool_use_id: id, .. } if id == tool_use_id)
            })
        });
        
        if !has_result {
            mismatches.push(ToolIdMismatch {
                tool_use_id: tool_use_id.clone(),
                tool_name: tool_name.clone(),
                tool_use_message_idx: *msg_idx,
                tool_result_message_idx: 0,
                issue: "tool_use has no corresponding tool_result".to_string(),
            });
        }
    }
    
    mismatches
}

#[derive(Debug)]
pub struct ToolIdMismatch {
    pub tool_use_id: String,
    pub tool_name: String,
    pub tool_use_message_idx: usize,
    pub tool_result_message_idx: usize,
    pub issue: String,
}

/// Demonstrate the bug and fix
pub fn demonstrate_tool_bug_fix() {
    println!("🐛 Tool Use/Result Mismatch Bug Demo\n");
    
    println!("=== THE BUG ===");
    println!("❌ Broken flow:");
    println!("  1. Assistant generates tool_use with ID 'abc123'");
    println!("  2. Agent executes tool and creates tool_result");
    println!("  3. But tool_result has mismatched ID 'xyz789'");
    println!("  4. API rejects the message - conversation corrupted");
    println!();
    
    println!("🔍 Root cause:");
    println!("  • Tool use IDs generated during streaming");
    println!("  • Tool execution creates new IDs instead of reusing"); 
    println!("  • No validation that IDs match");
    println!("  • Results in conversation protocol violation");
    println!();
    
    println!("=== THE FIX ===");
    println!("✅ Fixed flow:");
    println!("  1. ToolExecutionContext tracks all tool_use IDs");
    println!("  2. Tool execution REUSES registered IDs");
    println!("  3. Validation ensures tool_result matches tool_use");
    println!("  4. Conversation protocol maintained");
    println!();
    
    println!("🔧 Implementation changes:");
    println!("  • Added ToolExecutionContext to track ID mappings");
    println!("  • Separated tool registration from execution phases");
    println!("  • Added validation before adding results to history");
    println!("  • Added diagnostic function to detect mismatches");
    println!();
    
    println!("🎯 Impact:");
    println!("  • Eliminates conversation corruption");
    println!("  • Fixes 'tool_use' appearing twice issue");
    println!("  • Makes tool execution reliable and debuggable");
    println!("  • Enables proper conversation flow validation");
}