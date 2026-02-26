use crate::registry::{Tool, ToolExecutionResult};
use async_trait::async_trait;
use serde_json::{json, Value};

pub struct EditTool;

#[async_trait]
impl Tool for EditTool {
    fn name(&self) -> &str {
        "Edit"
    }

    fn description(&self) -> &str {
        "Edit a file by replacing an exact string match with new content."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["file_path", "old_string", "new_string"],
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "Absolute path to the file to edit"
                },
                "old_string": {
                    "type": "string",
                    "description": "The exact text to find and replace"
                },
                "new_string": {
                    "type": "string",
                    "description": "The replacement text"
                },
                "replace_all": {
                    "type": "boolean",
                    "description": "Replace all occurrences (default: false)"
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let file_path = match input["file_path"].as_str() {
            Some(p) => andromix_core::paths::paths().resolve(p),
            None => return ToolExecutionResult::error("Missing 'file_path' parameter"),
        };

        let old_string = match input["old_string"].as_str() {
            Some(s) => s,
            None => return ToolExecutionResult::error("Missing 'old_string' parameter"),
        };

        let new_string = match input["new_string"].as_str() {
            Some(s) => s,
            None => return ToolExecutionResult::error("Missing 'new_string' parameter"),
        };

        let replace_all = input["replace_all"].as_bool().unwrap_or(false);

        let content = match std::fs::read_to_string(&file_path) {
            Ok(c) => c,
            Err(e) => {
                return ToolExecutionResult::error(format!(
                    "Error reading {}: {e}",
                    file_path.display()
                ))
            }
        };

        let count = content.matches(old_string).count();
        if count == 0 {
            return ToolExecutionResult::error(format!(
                "old_string not found in {}",
                file_path.display()
            ));
        }

        if count > 1 && !replace_all {
            return ToolExecutionResult::error(format!(
                "old_string found {count} times in {}. Use replace_all: true to replace all, or provide more context to make it unique.",
                file_path.display()
            ));
        }

        let new_content = if replace_all {
            content.replace(old_string, new_string)
        } else {
            content.replacen(old_string, new_string, 1)
        };

        match std::fs::write(&file_path, &new_content) {
            Ok(()) => {
                let replaced = if replace_all { count } else { 1 };
                ToolExecutionResult::text(format!(
                    "Replaced {replaced} occurrence(s) in {}",
                    file_path.display()
                ))
            }
            Err(e) => {
                ToolExecutionResult::error(format!("Failed to write {}: {e}", file_path.display()))
            }
        }
    }
}
