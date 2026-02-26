use crate::registry::{Tool, ToolExecutionResult};
use async_trait::async_trait;
use grep_regex::RegexMatcher;
use grep_searcher::sinks::UTF8;
use grep_searcher::Searcher;
use ignore::WalkBuilder;
use serde_json::{json, Value};
use std::path::PathBuf;

pub struct GrepTool;

#[async_trait]
impl Tool for GrepTool {
    fn name(&self) -> &str {
        "Grep"
    }

    fn description(&self) -> &str {
        "Search file contents using regex patterns. Built on ripgrep internals."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["pattern"],
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "Regex pattern to search for"
                },
                "path": {
                    "type": "string",
                    "description": "Directory or file to search in"
                },
                "glob": {
                    "type": "string",
                    "description": "File glob filter (e.g. '*.rs')"
                },
                "output_mode": {
                    "type": "string",
                    "enum": ["content", "files_with_matches", "count"],
                    "description": "Output mode (default: files_with_matches)"
                },
                "-i": {
                    "type": "boolean",
                    "description": "Case insensitive search"
                },
                "head_limit": {
                    "type": "number",
                    "description": "Maximum number of results"
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let pattern = match input["pattern"].as_str() {
            Some(p) => p.to_string(),
            None => return ToolExecutionResult::error("Missing 'pattern' parameter"),
        };

        let path = input["path"]
            .as_str()
            .map(|p| andromix_core::paths::paths().resolve(p))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());

        let glob_filter = input["glob"].as_str().map(|s| s.to_string());
        let output_mode = input["output_mode"]
            .as_str()
            .unwrap_or("files_with_matches")
            .to_string();
        let case_insensitive = input["-i"].as_bool().unwrap_or(false);
        let head_limit = input["head_limit"].as_u64().unwrap_or(500) as usize;

        let result = tokio::task::spawn_blocking(move || {
            search_files(
                &pattern,
                &path,
                glob_filter.as_deref(),
                &output_mode,
                head_limit,
                case_insensitive,
            )
        })
        .await;

        match result {
            Ok(Ok(output)) => {
                if output.is_empty() {
                    ToolExecutionResult::text("No matches found")
                } else {
                    ToolExecutionResult::text(output)
                }
            }
            Ok(Err(e)) => ToolExecutionResult::error(e),
            Err(e) => ToolExecutionResult::error(format!("Search task failed: {e}")),
        }
    }
}

fn search_files(
    pattern: &str,
    path: &PathBuf,
    glob_filter: Option<&str>,
    output_mode: &str,
    max_results: usize,
    case_insensitive: bool,
) -> Result<String, String> {
    let matcher = if case_insensitive {
        RegexMatcher::new_line_matcher(&format!("(?i){pattern}"))
    } else {
        RegexMatcher::new_line_matcher(pattern)
    }
    .map_err(|e| format!("Invalid regex: {e}"))?;

    let mut walker = WalkBuilder::new(path);
    walker.hidden(false).git_ignore(true).git_global(true);

    let mut results = Vec::new();
    let mut count = 0;

    for entry in walker.build() {
        if count >= max_results {
            break;
        }

        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };

        if !entry.file_type().map_or(false, |ft| ft.is_file()) {
            continue;
        }

        let file_path = entry.path();

        // Apply glob filter if specified
        if let Some(glob) = glob_filter {
            let file_name = file_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let glob_matcher = match globset::Glob::new(glob) {
                Ok(g) => g.compile_matcher(),
                Err(_) => continue,
            };
            if !glob_matcher.is_match(file_name) && !glob_matcher.is_match(file_path) {
                continue;
            }
        }

        match output_mode {
            "files_with_matches" => {
                let mut found = false;
                let _ = Searcher::new().search_path(
                    &matcher,
                    file_path,
                    UTF8(|_line_num, _line| {
                        found = true;
                        Ok(false)
                    }),
                );
                if found {
                    results.push(file_path.display().to_string());
                    count += 1;
                }
            }
            "content" => {
                let mut file_matches = Vec::new();
                let _ = Searcher::new().search_path(
                    &matcher,
                    file_path,
                    UTF8(|line_num, line| {
                        file_matches.push(format!("{line_num}: {}", line.trim_end()));
                        count += 1;
                        Ok(count < max_results)
                    }),
                );
                if !file_matches.is_empty() {
                    results.push(format!(
                        "{}:\n{}",
                        file_path.display(),
                        file_matches.join("\n")
                    ));
                }
            }
            "count" => {
                let mut file_count = 0usize;
                let _ = Searcher::new().search_path(
                    &matcher,
                    file_path,
                    UTF8(|_line_num, _line| {
                        file_count += 1;
                        Ok(true)
                    }),
                );
                if file_count > 0 {
                    results.push(format!("{}: {file_count}", file_path.display()));
                    count += 1;
                }
            }
            _ => {}
        }
    }

    Ok(results.join("\n"))
}
