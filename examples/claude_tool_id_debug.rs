use andromix_core::types::{ContentBlock, Message, Role};

/// Diagnostic specifically for Claude API tool_use_id format issues
pub fn diagnose_claude_tool_ids() {
    println!("🔍 Claude Tool ID Format Diagnostic");
    println!("Looking for issues with toolu_* format IDs\n");

    // Example that would cause the exact error you're seeing
    let problematic_conversation = vec![
        Message {
            role: Role::Assistant,
            content: vec![
                ContentBlock::Text {
                    text: "I'll help you with that.".to_string(),
                },
                ContentBlock::ToolUse {
                    id: "toolu_01PMy123456789abcdef".to_string(), // Claude's format
                    name: "Read".to_string(),
                    input: serde_json::json!({"file_path": "/tmp/test.txt"}),
                },
            ],
        },
        // The problem is usually here - in the tool_result response
        Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult {
                // Common issues:
                tool_use_id: "toolu_01PMy123456789abcdef".to_string(), // ✅ This should work
                // tool_use_id: "toolu_DIFFERENT_ID".to_string(),      // ❌ Wrong ID
                // tool_use_id: "call_abc123".to_string(),             // ❌ Wrong format
                // tool_use_id: "".to_string(),                        // ❌ Empty
                content: vec![andromix_core::types::ToolResultContent::text(
                    "File contents",
                )],
                is_error: None,
            }],
        },
    ];

    println!("✅ Correct conversation structure:");
    for (i, msg) in problematic_conversation.iter().enumerate() {
        println!("Message {}: {:?}", i, msg.role);
        for content in &msg.content {
            match content {
                ContentBlock::ToolUse { id, name, .. } => {
                    println!("  tool_use: id='{}' name='{}'", id, name);

                    // Validate Claude's ID format
                    if id.starts_with("toolu_") {
                        println!("    ✅ Valid Claude tool_use ID format");
                    } else {
                        println!("    ❌ Invalid format - should start with 'toolu_'");
                    }
                }
                ContentBlock::ToolResult { tool_use_id, .. } => {
                    println!("  tool_result: tool_use_id='{}'", tool_use_id);

                    if tool_use_id.starts_with("toolu_") {
                        println!("    ✅ Valid Claude tool_use_id format");
                    } else {
                        println!("    ❌ Invalid format - should start with 'toolu_'");
                    }
                }
                ContentBlock::Text { text } => {
                    let preview = if text.len() > 30 {
                        format!("{}...", &text[0..30])
                    } else {
                        text.clone()
                    };
                    println!("  text: '{}'", preview);
                }
            }
        }
        println!();
    }

    println!("🚨 Common causes of 'unexpected tool_use_id' error:");
    println!("1. **ID Mismatch**: tool_result.tool_use_id ≠ tool_use.id");
    println!("2. **Session Corruption**: Old IDs mixed with new conversation");
    println!("3. **Manual ID Generation**: Creating IDs instead of using Claude's");
    println!("4. **String Truncation**: IDs being cut off during processing");
    println!("5. **Encoding Issues**: Unicode or escaping problems");

    println!("\n🔧 Debug steps:");
    println!("1. Add logging to capture exact IDs from Claude");
    println!("2. Validate ID preservation through the pipeline");
    println!("3. Check session loading/saving for ID corruption");
    println!("4. Ensure no string manipulation on the IDs");

    println!("\n💡 The fix:");
    println!("- Never generate your own tool_use IDs");
    println!("- Always use exactly what Claude provides");
    println!("- Validate ID format before sending to API");
    println!("- Clear corrupted session files if needed");
}

pub fn main() {
    diagnose_claude_tool_ids();

    println!("\n🎯 Your specific error suggests:");
    println!("The conversation has a tool_result block with tool_use_id='toolu_01PMy...'");
    println!("but there's no matching tool_use block with id='toolu_01PMy...'");
    println!();
    println!("This usually means:");
    println!("• Session file corruption (old IDs persisting)");
    println!("• Tool execution creating wrong IDs");
    println!("• Conversation history desync");

    println!("\n🚀 Quick fixes to try:");
    println!("1. Clear ~/.andromix/sessions/ to reset conversation history");
    println!("2. Add ID logging in agent.rs tool execution");
    println!("3. Validate conversation before API calls");
}
