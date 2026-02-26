use crate::registry::{Tool, ToolExecutionResult};
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::process::Command;

pub struct GitTool;

#[async_trait]
impl Tool for GitTool {
    fn name(&self) -> &str {
        "Git"
    }

    fn description(&self) -> &str {
        "Execute git commands. Supports: status, diff, log, add, commit, branch."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["command"],
            "properties": {
                "command": {
                    "type": "string",
                    "description": "Git subcommand and arguments (e.g. 'status', 'diff HEAD', 'log --oneline -10')"
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let git_command = match input["command"].as_str() {
            Some(cmd) => cmd,
            None => return ToolExecutionResult::error("Missing 'command' parameter"),
        };

        // Safety: block destructive commands unless they look intentional
        let lower = git_command.to_lowercase();
        if lower.contains("push --force") || lower.contains("push -f") {
            return ToolExecutionResult::error(
                "Force push blocked for safety. Use Bash tool directly if this is intentional.",
            );
        }
        if lower.contains("reset --hard") {
            return ToolExecutionResult::error(
                "Hard reset blocked for safety. Use Bash tool directly if this is intentional.",
            );
        }

        let p = andromix_core::paths::paths();
        let mut cmd = Command::new("git");

        // Split the command string into args
        let args: Vec<&str> = git_command.split_whitespace().collect();
        cmd.args(&args);

        cmd.env("TMPDIR", &p.tmp_dir);
        if let Some(prefix) = &p.prefix {
            cmd.env("PREFIX", prefix);
        }

        match cmd.output().await {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);

                let mut result = String::new();
                if !stdout.is_empty() {
                    result.push_str(&stdout);
                }
                if !stderr.is_empty() {
                    if !result.is_empty() {
                        result.push('\n');
                    }
                    result.push_str(&stderr);
                }

                if result.len() > 30_000 {
                    result.truncate(30_000);
                    result.push_str("\n... (output truncated)");
                }

                if result.is_empty() {
                    result = "(no output)".to_string();
                }

                if output.status.success() {
                    ToolExecutionResult::text(result)
                } else {
                    ToolExecutionResult::error(result)
                }
            }
            Err(e) => ToolExecutionResult::error(format!("Failed to execute git: {e}")),
        }
    }
}
