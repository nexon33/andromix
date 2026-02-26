use crate::registry::{Tool, ToolExecutionResult};
use async_trait::async_trait;
use globset::Glob;
use serde_json::{json, Value};
use walkdir::WalkDir;

pub struct GlobTool;

#[async_trait]
impl Tool for GlobTool {
    fn name(&self) -> &str {
        "Glob"
    }

    fn description(&self) -> &str {
        "Find files matching a glob pattern. Returns matching file paths."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["pattern"],
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "Glob pattern to match (e.g. '**/*.rs', 'src/**/*.ts')"
                },
                "path": {
                    "type": "string",
                    "description": "Directory to search in (default: current directory)"
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let pattern = match input["pattern"].as_str() {
            Some(p) => p,
            None => return ToolExecutionResult::error("Missing 'pattern' parameter"),
        };

        let base_path = input["path"]
            .as_str()
            .map(|p| andromix_core::paths::paths().resolve(p))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());

        let glob = match Glob::new(pattern) {
            Ok(g) => g.compile_matcher(),
            Err(e) => return ToolExecutionResult::error(format!("Invalid glob pattern: {e}")),
        };

        let pattern_str = pattern.to_string();
        let result = tokio::task::spawn_blocking(move || {
            let mut matches = Vec::new();
            let walker = WalkDir::new(&base_path).follow_links(true).into_iter();

            for entry in walker.filter_map(|e| e.ok()) {
                if matches.len() >= 500 {
                    break;
                }

                let path = entry.path();
                // Try matching against relative path from base
                let rel = path.strip_prefix(&base_path).unwrap_or(path);

                if glob.is_match(rel) || glob.is_match(path) {
                    if entry.file_type().is_file() {
                        matches.push(path.display().to_string());
                    }
                }
            }

            matches.sort();
            matches
        })
        .await;

        match result {
            Ok(matches) => {
                if matches.is_empty() {
                    ToolExecutionResult::text(format!("No files matching '{pattern_str}'"))
                } else {
                    ToolExecutionResult::text(matches.join("\n"))
                }
            }
            Err(e) => ToolExecutionResult::error(format!("Glob search failed: {e}")),
        }
    }
}
