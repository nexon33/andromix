/// Diagnostic tool to debug the exact tool_use/tool_result ID mismatch
use andromix_core::types::{ContentBlock, Message};

pub fn diagnose_conversation_protocol(messages: &[Message]) {
    println!("🔍 Conversation Protocol Diagnostic\n");

    let mut tool_uses = std::collections::HashMap::new(); // id -> (msg_idx, name)
    let mut tool_results = std::collections::HashMap::new(); // tool_use_id -> msg_idx

    for (msg_idx, message) in messages.iter().enumerate() {
        println!("Message {}: {:?}", msg_idx, message.role);

        for (content_idx, content) in message.content.iter().enumerate() {
            match content {
                ContentBlock::ToolUse { id, name, .. } => {
                    println!("  [{}] tool_use: id='{}', name='{}'", content_idx, id, name);

                    if tool_uses.contains_key(id) {
                        println!("    ❌ DUPLICATE tool_use id: {}", id);
                    }
                    tool_uses.insert(id.clone(), (msg_idx, name.clone()));
                }
                ContentBlock::ToolResult {
                    tool_use_id,
                    content,
                    is_error,
                    ..
                } => {
                    println!(
                        "  [{}] tool_result: tool_use_id='{}', content_len={}, is_error={:?}",
                        content_idx,
                        tool_use_id,
                        content.len(),
                        is_error
                    );

                    if let Some((use_msg_idx, tool_name)) = tool_uses.get(tool_use_id) {
                        println!(
                            "    ✅ Matches tool_use in message {} ({})",
                            use_msg_idx, tool_name
                        );

                        // Check if tool_result comes AFTER tool_use
                        if msg_idx <= *use_msg_idx {
                            println!("    ❌ PROTOCOL ERROR: tool_result (msg {}) before tool_use (msg {})", 
                                   msg_idx, use_msg_idx);
                        }

                        // Check if tool_result is in User message (required by protocol)
                        if !matches!(message.role, andromix_core::types::Role::User) {
                            println!("    ❌ PROTOCOL ERROR: tool_result must be in User message, found in {:?}", 
                                   message.role);
                        }
                    } else {
                        println!("    ❌ NO MATCHING tool_use found for id: {}", tool_use_id);
                        println!(
                            "    Available tool_use ids: {:?}",
                            tool_uses.keys().collect::<Vec<_>>()
                        );
                    }

                    if tool_results.contains_key(tool_use_id) {
                        println!("    ❌ DUPLICATE tool_result for id: {}", tool_use_id);
                    }
                    tool_results.insert(tool_use_id.clone(), msg_idx);
                }
                ContentBlock::Text { text } => {
                    let preview = if text.len() > 50 {
                        format!("{}...", &text[0..50])
                    } else {
                        text.clone()
                    };
                    println!("  [{}] text: '{}'", content_idx, preview);
                }
                _ => {
                    println!("  [{}] other content block", content_idx);
                }
            }
        }
        println!();
    }

    // Summary
    println!("📊 Summary:");
    println!("  tool_use blocks: {}", tool_uses.len());
    println!("  tool_result blocks: {}", tool_results.len());

    // Find orphaned tool_uses (no corresponding result)
    let orphaned_uses: Vec<_> = tool_uses
        .keys()
        .filter(|id| !tool_results.contains_key(*id))
        .collect();

    if !orphaned_uses.is_empty() {
        println!(
            "  ❌ Orphaned tool_use blocks (no result): {:?}",
            orphaned_uses
        );
    }

    // Find orphaned tool_results (no corresponding use)
    let orphaned_results: Vec<_> = tool_results
        .keys()
        .filter(|id| !tool_uses.contains_key(*id))
        .collect();

    if !orphaned_results.is_empty() {
        println!(
            "  ❌ Orphaned tool_result blocks (no use): {:?}",
            orphaned_results
        );
    }

    if orphaned_uses.is_empty() && orphaned_results.is_empty() {
        println!("  ✅ All tool_use/tool_result pairs match");
    }
}

/// Quick test to reproduce the error
pub fn create_broken_conversation_example() {
    println!("🧪 Creating example that reproduces the error...\n");

    use andromix_core::types::{Role, ToolResultContent};

    // This will trigger "unexpected tool_use_id found in tool_result blocks"
    let broken_messages = vec![
        Message {
            role: Role::Assistant,
            content: vec![
                ContentBlock::Text {
                    text: "I'll read that file.".to_string(),
                },
                ContentBlock::ToolUse {
                    id: "call_abc123".to_string(),
                    name: "Read".to_string(),
                    input: serde_json::json!({"file_path": "/tmp/test.txt"}),
                },
            ],
        },
        Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult {
                tool_use_id: "call_DIFFERENT_ID".to_string(), // ❌ WRONG ID
                name: Some("Read".to_string()),
                content: vec![ToolResultContent::text("File content here")],
                is_error: None,
            }],
        },
    ];

    diagnose_conversation_protocol(&broken_messages);
}

pub fn main() {
    println!("🔧 Tool Use/Result ID Mismatch Debugger\n");

    println!("This diagnostic helps debug the error:");
    println!("\"unexpected `tool_use_id` found in `tool_result` blocks\"\n");

    create_broken_conversation_example();

    println!("\n💡 Common causes:");
    println!("1. tool_use_id doesn't match any tool_use.id");
    println!("2. tool_result appears before corresponding tool_use");
    println!("3. tool_result in wrong message role (must be User)");
    println!("4. Duplicate tool_use_id in tool_result blocks");
    println!("5. Corrupted conversation history");

    println!("\n🔧 To fix:");
    println!("1. Ensure exact ID matching: tool_result.tool_use_id == tool_use.id");
    println!("2. tool_result must be in User message after Assistant tool_use");
    println!("3. Each tool_use_id should appear exactly once in tool_result");
    println!("4. Validate conversation before sending to API");
}
