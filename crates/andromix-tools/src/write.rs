use crate::registry::{Tool, ToolExecutionResult};
use async_trait::async_trait;
use serde_json::{json, Value};

pub struct WriteTool;

#[async_trait]
impl Tool for WriteTool {
    fn name(&self) -> &str {
        "Write"
    }

    fn description(&self) -> &str {
        "Write content to a file. Creates parent directories if needed."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["file_path", "content"],
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "Absolute path to the file to write"
                },
                "content": {
                    "type": "string",
                    "description": "The content to write to the file"
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let file_path = match input["file_path"].as_str() {
            Some(p) => andromix_core::paths::paths().resolve(p),
            None => return ToolExecutionResult::error("Missing 'file_path' parameter"),
        };

        let content = match input["content"].as_str() {
            Some(c) => c,
            None => return ToolExecutionResult::error("Missing 'content' parameter"),
        };

        // Ensure parent directory exists
        if let Some(parent) = file_path.parent() {
            if !parent.exists() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    return ToolExecutionResult::error(format!(
                        "Failed to create directory {}: {e}",
                        parent.display()
                    ));
                }
            }
        }

        match std::fs::write(&file_path, content) {
            Ok(()) => {
                let line_count = content.lines().count();
                ToolExecutionResult::text(format!(
                    "Wrote {} lines to {}",
                    line_count,
                    file_path.display()
                ))
            }
            Err(e) => {
                ToolExecutionResult::error(format!("Failed to write {}: {e}", file_path.display()))
            }
        }
    }
}
