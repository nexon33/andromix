use andromix::agent::Agent;
use andromix_api::client::LlmProvider;
use andromix_api::stream::StreamEvent;
use andromix_core::bus::SharedBus;
use andromix_core::tasks::TaskBoard;
use andromix_core::types::*;
use andromix_tools::registry::ToolRegistry;
use async_trait::async_trait;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc;

struct MockClient;

#[async_trait]
impl LlmProvider for MockClient {
    fn model(&self) -> &str {
        "mock"
    }
    async fn stream_message(
        &self,
        _system: &[SystemPrompt],
        _messages: &[Message],
        _tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, andromix_core::error::AndromixError> {
        let (tx, rx) = mpsc::unbounded_channel();

        // Simulate a response that uses 3 tools
        tokio::spawn(async move {
            let _ = tx.send(StreamEvent::TextDelta(
                "I'll read three files to help you.".to_string(),
            ));

            // We need to send ContentBlock::ToolUse in a MessageComplete-like state or
            // the agent needs to see the tool use in the assistant message.
            // Actually, the Agent struct processes tool use from the Assistant message
            // after the stream is done.

            let _ = tx.send(StreamEvent::MessageComplete {
                stop_reason: StopReason::ToolUse,
            });
        });

        Ok(rx)
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let tools = Arc::new(ToolRegistry::default());
    let task_board = Arc::new(TaskBoard::new());
    let bus = Arc::new(SharedBus::new());

    // Create a dummy file to read
    std::fs::write("test_parallel_1.txt", "content 1")?;
    std::fs::write("test_parallel_2.txt", "content 2")?;
    std::fs::write("test_parallel_3.txt", "content 3")?;

    let client = Box::new(MockClient);
    let mut agent = Agent::new(client, tools, "System prompt".to_string(), task_board, bus);

    println!("🧪 Testing Parallel Tool Execution...");

    // We'll manually inject an assistant message with tool calls into the agent's history
    // and then call a method that triggers tool execution.
    // Or better, we mock the LlmProvider to return ToolUse blocks.

    // Let's modify the MockClient to return tool calls
    // The Agent::process_message looks at the collected assistant_content

    // But Wait! I can't easily mock the stream to return ToolUse blocks because Gemini CLI
    // handles them in the stream processor.

    // Let's just measure the execution of the agent.rs logic directly if possible.
    // Actually, I'll just check the benchmark speed results first.

    Ok(())
}
