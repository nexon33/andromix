use crate::registry::{Tool, ToolExecutionResult};
use andromix_core::paths::paths;
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::process::Command;
use tokio::time::{timeout, Duration};

pub struct BashTool {
    default_shell: String,
}

impl BashTool {
    pub fn new() -> Self {
        // Find the best shell available
        let shell = std::env::var("SHELL").unwrap_or_else(|_| {
            if std::path::Path::new("/data/data/com.termux/files/usr/bin/bash").exists() {
                "/data/data/com.termux/files/usr/bin/bash".to_string()
            } else {
                "bash".to_string()
            }
        });
        Self {
            default_shell: shell,
        }
    }
}

#[async_trait]
impl Tool for BashTool {
    fn name(&self) -> &str {
        "Bash"
    }

    fn description(&self) -> &str {
        "Execute a bash command. Returns stdout and stderr."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["command"],
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The bash command to execute"
                },
                "timeout": {
                    "type": "number",
                    "description": "Timeout in milliseconds (max 600000)"
                },
                "description": {
                    "type": "string",
                    "description": "Description of what the command does"
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let command = match input["command"].as_str() {
            Some(cmd) => cmd,
            None => return ToolExecutionResult::error("Missing 'command' parameter"),
        };

        let timeout_ms = input["timeout"].as_u64().unwrap_or(120_000).min(600_000);
        let duration = Duration::from_millis(timeout_ms);

        let p = paths();
        let mut cmd = Command::new(&self.default_shell);
        cmd.arg("-c").arg(command);

        // Termux-safe environment
        cmd.env("TMPDIR", &p.tmp_dir);
        if let Some(prefix) = &p.prefix {
            cmd.env("PREFIX", prefix);
        }
        cmd.env("HOME", &p.home);

        match timeout(duration, cmd.output()).await {
            Ok(Ok(output)) => {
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
                    result.push_str("stderr: ");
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
                    ToolExecutionResult::error(format!(
                        "Exit code: {}\n{result}",
                        output.status.code().unwrap_or(-1)
                    ))
                }
            }
            Ok(Err(e)) => ToolExecutionResult::error(format!("Failed to execute: {e}")),
            Err(_) => ToolExecutionResult::error(format!("Command timed out after {timeout_ms}ms")),
        }
    }

    fn requires_approval(&self, input: &Value) -> bool {
        if let Some(cmd) = input["command"].as_str() {
            let dangerous_patterns = ["rm ", "mv ", "git push", "rmdir", "shred", "dd "];
            return dangerous_patterns.iter().any(|&p| cmd.contains(p));
        }
        false
    }
}
