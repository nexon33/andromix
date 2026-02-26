use crate::registry::{Tool, ToolExecutionResult};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

/// Tree tool for visualizing directory structure
pub struct TreeTool;

impl TreeTool {
    pub fn new() -> Self {
        Self
    }

    /// Generate tree representation of a directory
    fn generate_tree(
        &self,
        path: &Path,
        max_depth: Option<usize>,
        show_hidden: bool,
        dirs_only: bool,
        max_files: Option<usize>,
    ) -> anyhow::Result<String> {
        let mut output = Vec::new();
        let mut file_count = 0;
        let max_files = max_files.unwrap_or(500); // Default limit to prevent overwhelming output

        // Add the root directory
        output.push(format!("{}", path.display()));

        let mut queue = VecDeque::new();
        queue.push_back((path.to_path_buf(), 0, String::new()));

        while let Some((current_path, depth, prefix)) = queue.pop_front() {
            if let Some(max_depth) = max_depth {
                if depth >= max_depth {
                    continue;
                }
            }

            if file_count >= max_files {
                output.push(format!(
                    "{}... (output truncated after {} items)",
                    prefix, max_files
                ));
                break;
            }

            let Ok(entries) = fs::read_dir(&current_path) else {
                continue;
            };

            let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();

            entries.sort_by(|a, b| {
                let a_is_dir = a.path().is_dir();
                let b_is_dir = b.path().is_dir();

                // Directories first, then files
                match (a_is_dir, b_is_dir) {
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    _ => a.file_name().cmp(&b.file_name()),
                }
            });

            let visible_entries: Vec<_> = entries
                .into_iter()
                .filter(|entry| {
                    let name = entry.file_name();
                    let name_str = name.to_string_lossy();

                    // Skip hidden files unless requested
                    if !show_hidden
                        && name_str.starts_with('.')
                        && name_str != "."
                        && name_str != ".."
                    {
                        return false;
                    }

                    // Skip files if dirs_only is true
                    if dirs_only && !entry.path().is_dir() {
                        return false;
                    }

                    true
                })
                .collect();

            for (i, entry) in visible_entries.iter().enumerate() {
                let is_last = i == visible_entries.len() - 1;
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                let is_dir = entry.path().is_dir();

                let connector = if is_last { "└── " } else { "├── " };
                let next_prefix = if is_last {
                    format!("{}    ", prefix)
                } else {
                    format!("{}│   ", prefix)
                };

                let display_name = if is_dir {
                    format!("{}/", name_str)
                } else {
                    name_str.to_string()
                };

                output.push(format!("{}{}{}", prefix, connector, display_name));
                file_count += 1;

                if file_count >= max_files {
                    break;
                }

                // Add directory to queue for recursive processing
                if is_dir {
                    queue.push_back((entry.path(), depth + 1, next_prefix));
                }
            }
        }

        Ok(output.join("\n"))
    }

    /// Get directory statistics
    fn get_stats(&self, path: &Path, show_hidden: bool) -> anyhow::Result<(usize, usize, u64)> {
        let mut dir_count = 0;
        let mut file_count = 0;
        let mut total_size = 0u64;

        fn traverse(
            path: &Path,
            show_hidden: bool,
            dir_count: &mut usize,
            file_count: &mut usize,
            total_size: &mut u64,
        ) -> anyhow::Result<()> {
            let entries = fs::read_dir(path)?;

            for entry in entries {
                let entry = entry?;
                let name = entry.file_name();
                let name_str = name.to_string_lossy();

                // Skip hidden files unless requested
                if !show_hidden && name_str.starts_with('.') && name_str != "." && name_str != ".."
                {
                    continue;
                }

                let path = entry.path();
                if path.is_dir() {
                    *dir_count += 1;
                    // Recursively traverse subdirectories
                    if let Err(_) = traverse(&path, show_hidden, dir_count, file_count, total_size)
                    {
                        // Skip directories we can't read
                        continue;
                    }
                } else {
                    *file_count += 1;
                    if let Ok(metadata) = entry.metadata() {
                        *total_size += metadata.len();
                    }
                }
            }

            Ok(())
        }

        traverse(
            path,
            show_hidden,
            &mut dir_count,
            &mut file_count,
            &mut total_size,
        )?;
        Ok((dir_count, file_count, total_size))
    }

    /// Format file size in human readable format
    fn format_size(&self, size: u64) -> String {
        const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
        const THRESHOLD: u64 = 1024;

        if size == 0 {
            return "0 B".to_string();
        }

        let mut size = size as f64;
        let mut unit_index = 0;

        while size >= THRESHOLD as f64 && unit_index < UNITS.len() - 1 {
            size /= THRESHOLD as f64;
            unit_index += 1;
        }

        if unit_index == 0 {
            format!("{} {}", size as u64, UNITS[unit_index])
        } else {
            format!("{:.1} {}", size, UNITS[unit_index])
        }
    }
}

impl Default for TreeTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for TreeTool {
    fn name(&self) -> &str {
        "Tree"
    }

    fn description(&self) -> &str {
        "Display directory tree structure with customizable options. Useful for understanding project layout and file organization."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Directory path to visualize (default: current directory)",
                    "default": "."
                },
                "max_depth": {
                    "type": "integer",
                    "description": "Maximum depth to traverse (default: unlimited)",
                    "minimum": 1
                },
                "show_hidden": {
                    "type": "boolean",
                    "description": "Show hidden files and directories (default: false)",
                    "default": false
                },
                "dirs_only": {
                    "type": "boolean",
                    "description": "Show only directories (default: false)",
                    "default": false
                },
                "show_stats": {
                    "type": "boolean",
                    "description": "Show directory statistics (default: true)",
                    "default": true
                },
                "max_files": {
                    "type": "integer",
                    "description": "Maximum number of items to display (default: 500)",
                    "default": 500,
                    "minimum": 1,
                    "maximum": 2000
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let path_str = input.get("path").and_then(|v| v.as_str()).unwrap_or(".");

        let path = PathBuf::from(path_str);

        if !path.exists() {
            return ToolExecutionResult::error(format!("Path '{}' does not exist", path_str));
        }

        if !path.is_dir() {
            return ToolExecutionResult::error(format!("Path '{}' is not a directory", path_str));
        }

        let max_depth = input
            .get("max_depth")
            .and_then(|v| v.as_u64())
            .map(|d| d as usize);

        let show_hidden = input
            .get("show_hidden")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let dirs_only = input
            .get("dirs_only")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let show_stats = input
            .get("show_stats")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        let max_files = input
            .get("max_files")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);

        // Generate the tree
        let tree_result = self.generate_tree(&path, max_depth, show_hidden, dirs_only, max_files);

        match tree_result {
            Ok(tree) => {
                let mut output = tree;

                // Add statistics if requested
                if show_stats {
                    match self.get_stats(&path, show_hidden) {
                        Ok((dir_count, file_count, total_size)) => {
                            let size_str = self.format_size(total_size);
                            let stats = format!(
                                "\n\n{} directories, {} files, {} total",
                                dir_count, file_count, size_str
                            );
                            output.push_str(&stats);
                        }
                        Err(e) => {
                            output.push_str(&format!("\n\nError computing statistics: {}", e));
                        }
                    }
                }

                ToolExecutionResult::text(output)
            }
            Err(e) => ToolExecutionResult::error(format!("Failed to generate tree: {}", e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_tree_basic() {
        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path();

        // Create test structure
        fs::create_dir(root.join("dir1")).unwrap();
        fs::create_dir(root.join("dir2")).unwrap();
        fs::write(root.join("file1.txt"), "content1").unwrap();
        fs::write(root.join("dir1/file2.txt"), "content2").unwrap();

        let tool = TreeTool::new();
        let input = json!({
            "path": root.to_str().unwrap(),
            "show_stats": false
        });

        let result = tool.execute(input).await;
        assert!(matches!(result, ToolExecutionResult::Text(_)));

        if let ToolExecutionResult::Text(output) = result {
            assert!(output.contains("dir1/"));
            assert!(output.contains("dir2/"));
            assert!(output.contains("file1.txt"));
        }
    }

    #[tokio::test]
    async fn test_tree_dirs_only() {
        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path();

        // Create test structure
        fs::create_dir(root.join("dir1")).unwrap();
        fs::write(root.join("file1.txt"), "content1").unwrap();

        let tool = TreeTool::new();
        let input = json!({
            "path": root.to_str().unwrap(),
            "dirs_only": true,
            "show_stats": false
        });

        let result = tool.execute(input).await;
        if let ToolExecutionResult::Text(output) = result {
            assert!(output.contains("dir1/"));
            assert!(!output.contains("file1.txt"));
        }
    }

    #[tokio::test]
    async fn test_tree_max_depth() {
        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path();

        // Create nested structure
        fs::create_dir_all(root.join("dir1/dir2/dir3")).unwrap();
        fs::write(root.join("dir1/dir2/dir3/file.txt"), "content").unwrap();

        let tool = TreeTool::new();
        let input = json!({
            "path": root.to_str().unwrap(),
            "max_depth": 2,
            "show_stats": false
        });

        let result = tool.execute(input).await;
        if let ToolExecutionResult::Text(output) = result {
            assert!(output.contains("dir1/"));
            assert!(output.contains("dir2/"));
            assert!(!output.contains("dir3/"));
        }
    }
}
