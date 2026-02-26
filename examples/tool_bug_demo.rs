use andromix::tool_bug_fix::{demonstrate_tool_bug_fix, diagnose_tool_id_mismatches};

fn main() {
    println!("🔧 Critical Bug Fix: Tool Use/Result ID Mismatch\n");

    demonstrate_tool_bug_fix();

    println!("\n=== Example of the Bug in Action ===");

    // Create example broken conversation to show the diagnostic
    use andromix_core::types::{ContentBlock, Message, Role, ToolResultContent};

    let broken_messages = vec![
        Message {
            role: Role::Assistant,
            content: vec![
                ContentBlock::Text {
                    text: "I'll help you with that.".to_string(),
                },
                ContentBlock::ToolUse {
                    id: "tool_abc123".to_string(),
                    name: "Read".to_string(),
                    input: serde_json::json!({"file_path": "/tmp/test.txt"}),
                },
            ],
        },
        Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult {
                tool_use_id: "tool_xyz789".to_string(), // WRONG ID!
                content: vec![ToolResultContent::text("File contents here")],
                is_error: None,
            }],
        },
    ];

    let mismatches = diagnose_tool_id_mismatches(&broken_messages);

    println!("🚨 Detected Tool ID Mismatches:");
    for mismatch in &mismatches {
        println!("  • {}", mismatch.issue);
        println!(
            "    Tool: {} ({})",
            mismatch.tool_name, mismatch.tool_use_id
        );
        println!(
            "    Use: msg[{}], Result: msg[{}]",
            mismatch.tool_use_message_idx, mismatch.tool_result_message_idx
        );
        println!();
    }

    println!("💡 This is exactly what was breaking the conversation flow!");
    println!("   The API expects tool_result.tool_use_id to match tool_use.id exactly.");
    println!();

    println!("🔧 The fix ensures:");
    println!("  ✅ IDs are registered during streaming");
    println!("  ✅ Same IDs reused for tool results");
    println!("  ✅ Validation prevents mismatches");
    println!("  ✅ Diagnostic tools help debug issues");
    println!();

    println!("🎯 Result: Reliable, debuggable tool execution!");
}
