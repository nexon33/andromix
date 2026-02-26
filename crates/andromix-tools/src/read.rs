use crate::registry::{Tool, ToolExecutionResult};
use async_trait::async_trait;
use serde_json::{json, Value};

pub struct ReadTool;

#[async_trait]
impl Tool for ReadTool {
    fn name(&self) -> &str {
        "Read"
    }

    fn description(&self) -> &str {
        "Read a file from the filesystem. Returns contents with line numbers."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["file_path"],
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "Absolute path to the file to read"
                },
                "offset": {
                    "type": "number",
                    "description": "Line number to start reading from (1-based)"
                },
                "limit": {
                    "type": "number",
                    "description": "Maximum number of lines to read"
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let file_path = match input["file_path"].as_str() {
            Some(p) => andromix_core::paths::paths().resolve(p),
            None => return ToolExecutionResult::error("Missing 'file_path' parameter"),
        };

        let offset = input["offset"].as_u64().unwrap_or(1u64).max(1u64) as usize;
        let limit = input["limit"].as_u64().unwrap_or(2000) as usize;

        let content = match std::fs::read_to_string(&file_path) {
            Ok(c) => c,
            Err(e) => {
                return ToolExecutionResult::error(format!(
                    "Error reading {}: {e}",
                    file_path.display()
                ))
            }
        };

        let lines: Vec<&str> = content.lines().collect();
        let start = (offset - 1).min(lines.len());
        let end = (start + limit).min(lines.len());

        let mut result = String::new();
        for (i, line) in lines[start..end].iter().enumerate() {
            let line_num = start + i + 1;
            // Truncate very long lines
            let display_line = if line.len() > 2000 {
                let end = line
                    .char_indices()
                    .take_while(|(i, _)| *i < 2000)
                    .last()
                    .map(|(i, c)| i + c.len_utf8())
                    .unwrap_or(0);
                &line[..end]
            } else {
                line
            };
            result.push_str(&format!("{line_num:>6}\t{display_line}\n"));
        }

        if result.is_empty() {
            result = "(empty file)".to_string();
        }

        ToolExecutionResult::text(result)
    }
}
