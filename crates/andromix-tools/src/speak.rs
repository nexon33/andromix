use crate::registry::{Tool, ToolExecutionResult};
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::process::Command;

#[derive(Debug)]
pub struct SpeakTool;

impl SpeakTool {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl Tool for SpeakTool {
    fn name(&self) -> &str {
        "Speak"
    }

    fn description(&self) -> &str {
        "Synthesizes and speaks text using the device's TTS engine."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "text": {
                    "type": "string",
                    "description": "The text to be spoken."
                }
            },
            "required": ["text"]
        })
    }

    async fn execute(&self, parameters: Value) -> ToolExecutionResult {
        let text = match parameters.get("text").and_then(|v| v.as_str()) {
            Some(text) => text,
            None => return ToolExecutionResult::error("Missing required parameter: text"),
        };

        let mut command = Command::new("termux-tts-speak");
        command.arg(text);

        match command.status().await {
            Ok(status) => {
                if status.success() {
                    ToolExecutionResult::text("Text spoken successfully.")
                } else {
                    ToolExecutionResult::error("Failed to speak text: command failed.")
                }
            }
            Err(e) => {
                ToolExecutionResult::error(format!("Failed to execute termux-tts-speak: {}", e))
            }
        }
    }
}
