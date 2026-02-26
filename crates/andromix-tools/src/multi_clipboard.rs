use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::process::Command;
use std::sync::{Arc, Mutex};

use crate::registry::{Tool, ToolExecutionResult};

/// Multi-clipboard tool with system clipboard integration (Termux)
pub struct MultiClipboardTool {
    clipboards: Arc<Mutex<VecDeque<ClipboardEntry>>>,
    max_entries: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ClipboardEntry {
    id: usize,
    content: String,
    timestamp: std::time::SystemTime,
    preview: String,
    source: ClipboardSource,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum ClipboardSource {
    Manual, // stored via tool call
    System, // captured from system clipboard
}

#[derive(Debug, Deserialize)]
struct MultiClipboardInput {
    operation: String,
    content: Option<String>,
    index: Option<usize>,
    id: Option<usize>,
    limit: Option<usize>,
}

impl MultiClipboardTool {
    pub fn new() -> Self {
        Self {
            clipboards: Arc::new(Mutex::new(VecDeque::new())),
            max_entries: 50,
        }
    }

    #[allow(dead_code)]
    pub fn with_max_entries(mut self, max_entries: usize) -> Self {
        self.max_entries = max_entries;
        self
    }

    fn create_preview(content: &str) -> String {
        let content = content.trim();
        let lines: Vec<&str> = content.lines().collect();

        if lines.len() == 1 {
            if content.len() > 80 {
                format!("{}...", content.chars().take(77).collect::<String>())
            } else {
                content.to_string()
            }
        } else if lines.len() <= 3 {
            lines.join(" | ")
        } else {
            format!(
                "{} | ... | {} ({} lines)",
                lines[0].trim(),
                lines[lines.len() - 1].trim(),
                lines.len()
            )
        }
    }

    fn format_entry_display(entry: &ClipboardEntry) -> String {
        let age = entry
            .timestamp
            .elapsed()
            .map(|d| {
                let secs = d.as_secs();
                if secs < 60 {
                    format!("{}s ago", secs)
                } else if secs < 3600 {
                    format!("{}m ago", secs / 60)
                } else if secs < 86400 {
                    format!("{}h ago", secs / 3600)
                } else {
                    format!("{}d ago", secs / 86400)
                }
            })
            .unwrap_or_else(|_| "unknown".to_string());

        let size = entry.content.len();
        let size_display = if size < 1024 {
            format!("{} chars", size)
        } else if size < 1024 * 1024 {
            format!("{:.1}K", size as f64 / 1024.0)
        } else {
            format!("{:.1}M", size as f64 / (1024.0 * 1024.0))
        };

        let source_icon = match entry.source {
            ClipboardSource::Manual => "📝",
            ClipboardSource::System => "📱",
        };

        format!(
            "[{}] {} {} | {} | {}",
            entry.id, source_icon, entry.preview, size_display, age
        )
    }

    /// Read from system clipboard via termux-clipboard-get
    fn system_clipboard_get() -> Result<String, String> {
        let output = Command::new("termux-clipboard-get")
            .output()
            .map_err(|e| format!("Failed to run termux-clipboard-get: {}", e))?;

        if !output.status.success() {
            return Err(format!(
                "termux-clipboard-get failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    /// Write to system clipboard via termux-clipboard-set
    fn system_clipboard_set(content: &str) -> Result<(), String> {
        use std::io::Write;
        let mut child = Command::new("termux-clipboard-set")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to run termux-clipboard-set: {}", e))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(content.as_bytes())
                .map_err(|e| format!("Failed to write to termux-clipboard-set: {}", e))?;
        }

        let status = child
            .wait()
            .map_err(|e| format!("Failed to wait for termux-clipboard-set: {}", e))?;

        if !status.success() {
            return Err("termux-clipboard-set exited with non-zero status".to_string());
        }

        Ok(())
    }
}

#[async_trait]
impl Tool for MultiClipboardTool {
    fn name(&self) -> &str {
        "MultiClipboard"
    }

    fn description(&self) -> &str {
        "Manage multiple clipboard entries. Store, list, retrieve, and delete clipboard contents with indexing and history. \
         Operations: store (save text), list (show all), get/paste (retrieve), delete, clear, stats, \
         sys_get (read system clipboard), sys_set (write to system clipboard), sys_sync (import system clipboard)."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "operation": {
                    "type": "string",
                    "enum": ["store", "list", "get", "paste", "delete", "clear", "stats", "sys_get", "sys_set", "sys_sync"],
                    "description": "The clipboard operation to perform"
                },
                "content": {
                    "type": "string",
                    "description": "Content to store in clipboard (for 'store' and 'sys_set' operations)"
                },
                "index": {
                    "type": "integer",
                    "description": "0-based index of clipboard entry (for 'get', 'paste', 'delete' operations)"
                },
                "id": {
                    "type": "integer",
                    "description": "ID of clipboard entry (alternative to index, for 'get', 'paste', 'delete' operations)"
                },
                "limit": {
                    "type": "integer",
                    "description": "Maximum number of entries to list (for 'list' operation, default: 10)"
                }
            },
            "required": ["operation"]
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let input: MultiClipboardInput = match serde_json::from_value(input) {
            Ok(input) => input,
            Err(e) => return ToolExecutionResult::error(format!("Invalid input: {}", e)),
        };

        match input.operation.as_str() {
            // ── System clipboard operations ──
            "sys_get" => match Self::system_clipboard_get() {
                Ok(content) => {
                    if content.is_empty() {
                        ToolExecutionResult::text("📋 System clipboard is empty")
                    } else {
                        let lines = content.lines().count();
                        let chars = content.len();
                        ToolExecutionResult::text(format!(
                            "📱 System clipboard ({} chars, {} lines):\n\n{}",
                            chars, lines, content
                        ))
                    }
                }
                Err(e) => {
                    ToolExecutionResult::error(format!("📋 System clipboard read failed: {}", e))
                }
            },

            "sys_set" => {
                let content = match input.content {
                    Some(content) => content,
                    None => {
                        return ToolExecutionResult::error(
                            "Content is required for sys_set operation",
                        )
                    }
                };
                match Self::system_clipboard_set(&content) {
                    Ok(()) => ToolExecutionResult::text(format!(
                        "📱 Written {} chars to system clipboard",
                        content.len()
                    )),
                    Err(e) => ToolExecutionResult::error(format!(
                        "📋 System clipboard write failed: {}",
                        e
                    )),
                }
            }

            "sys_sync" => {
                // Import system clipboard into multi-clipboard history
                match Self::system_clipboard_get() {
                    Ok(content) if !content.is_empty() => {
                        let mut clipboards = match self.clipboards.lock() {
                            Ok(guard) => guard,
                            Err(e) => {
                                return ToolExecutionResult::error(format!("Lock failed: {}", e))
                            }
                        };

                        // Check for duplicates (don't re-import same content)
                        if clipboards.iter().any(|e| e.content == content) {
                            return ToolExecutionResult::text(
                                "📋 System clipboard content already in history",
                            );
                        }

                        let id = clipboards.len();
                        let preview = Self::create_preview(&content);
                        clipboards.push_back(ClipboardEntry {
                            id,
                            content: content.clone(),
                            timestamp: std::time::SystemTime::now(),
                            preview,
                            source: ClipboardSource::System,
                        });
                        while clipboards.len() > self.max_entries {
                            clipboards.pop_front();
                        }

                        ToolExecutionResult::text(format!(
                            "📱→📋 Imported system clipboard as entry [{}] ({} chars)",
                            id,
                            content.len()
                        ))
                    }
                    Ok(_) => {
                        ToolExecutionResult::text("📋 System clipboard is empty, nothing to sync")
                    }
                    Err(e) => ToolExecutionResult::error(format!(
                        "📋 System clipboard sync failed: {}",
                        e
                    )),
                }
            }

            // ── Internal multi-clipboard operations ──
            "store" => {
                let content = match input.content {
                    Some(content) => content,
                    None => {
                        return ToolExecutionResult::error(
                            "Content is required for store operation",
                        )
                    }
                };

                let mut clipboards = match self.clipboards.lock() {
                    Ok(guard) => guard,
                    Err(e) => return ToolExecutionResult::error(format!("Lock failed: {}", e)),
                };

                let id = clipboards.len();
                let preview = Self::create_preview(&content);
                let entry = ClipboardEntry {
                    id,
                    content: content.clone(),
                    timestamp: std::time::SystemTime::now(),
                    preview,
                    source: ClipboardSource::Manual,
                };

                clipboards.push_back(entry);
                while clipboards.len() > self.max_entries {
                    clipboards.pop_front();
                }

                // Also push to system clipboard
                let _ = Self::system_clipboard_set(&content);

                let chars = content.len();
                let lines = content.lines().count();
                ToolExecutionResult::text(format!(
                    "📋 Stored clipboard entry [{}]: {} chars, {} lines (+ synced to system clipboard)", 
                    id, chars, lines
                ))
            }

            "list" => {
                let clipboards = match self.clipboards.lock() {
                    Ok(guard) => guard,
                    Err(e) => return ToolExecutionResult::error(format!("Lock failed: {}", e)),
                };

                let sys_status = match Self::system_clipboard_get() {
                    Ok(content) if !content.is_empty() => {
                        format!("Available ({} chars, sync with 'sys_sync')", content.len())
                    }
                    Ok(_) => "Empty".to_string(),
                    Err(_) => "Unavailable".to_string(),
                };

                if clipboards.is_empty() {
                    return ToolExecutionResult::text(format!(
                        "📋 Multi-clipboard is empty\n📱 System clipboard: {}",
                        sys_status
                    ));
                }

                let limit = input.limit.unwrap_or(10).min(clipboards.len());
                let entries: Vec<String> = clipboards
                    .iter()
                    .rev()
                    .take(limit)
                    .map(Self::format_entry_display)
                    .collect();

                let total = clipboards.len();
                let shown = entries.len();

                let mut output = format!("📋 Multi-clipboard ({} entries", total);
                if shown < total {
                    output.push_str(&format!(", showing most recent {})", shown));
                } else {
                    output.push(')');
                }
                output.push_str(&format!("\n📱 System clipboard: {}\n\n", sys_status));
                output.push_str(&entries.join("\n"));

                if shown < total {
                    output.push_str(&format!("\n\n... and {} older entries", total - shown));
                }

                ToolExecutionResult::text(output)
            }

            "get" | "paste" => {
                let clipboards = match self.clipboards.lock() {
                    Ok(guard) => guard,
                    Err(e) => return ToolExecutionResult::error(format!("Lock failed: {}", e)),
                };

                if clipboards.is_empty() {
                    return ToolExecutionResult::text("📋 Multi-clipboard is empty");
                }

                let entry = if let Some(id) = input.id {
                    clipboards.iter().find(|e| e.id == id)
                } else if let Some(index) = input.index {
                    if index < clipboards.len() {
                        clipboards.get(index)
                    } else {
                        return ToolExecutionResult::error(format!(
                            "Index {} out of range (0-{})",
                            index,
                            clipboards.len() - 1
                        ));
                    }
                } else {
                    clipboards.back()
                };

                match entry {
                    Some(entry) => {
                        let op_name = if input.operation == "paste" {
                            "Pasted"
                        } else {
                            "Retrieved"
                        };

                        // If pasting, also copy to system clipboard
                        if input.operation == "paste" {
                            let _ = Self::system_clipboard_set(&entry.content);
                        }

                        ToolExecutionResult::text(format!(
                            "📋 {} clipboard entry [{}]:\n\n{}",
                            op_name, entry.id, entry.content
                        ))
                    }
                    None => {
                        if input.id.is_some() {
                            ToolExecutionResult::error(format!(
                                "No clipboard entry found with ID {}",
                                input.id.unwrap()
                            ))
                        } else {
                            ToolExecutionResult::error("No clipboard entries available")
                        }
                    }
                }
            }

            "delete" => {
                let mut clipboards = match self.clipboards.lock() {
                    Ok(guard) => guard,
                    Err(e) => return ToolExecutionResult::error(format!("Lock failed: {}", e)),
                };

                if clipboards.is_empty() {
                    return ToolExecutionResult::text("📋 Multi-clipboard is empty");
                }

                let removed = if let Some(id) = input.id {
                    if let Some(pos) = clipboards.iter().position(|e| e.id == id) {
                        let entry = clipboards.remove(pos).unwrap();
                        Some((entry.id, entry.preview))
                    } else {
                        return ToolExecutionResult::error(format!(
                            "No clipboard entry found with ID {}",
                            id
                        ));
                    }
                } else if let Some(index) = input.index {
                    if index < clipboards.len() {
                        let entry = clipboards.remove(index).unwrap();
                        Some((entry.id, entry.preview))
                    } else {
                        return ToolExecutionResult::error(format!(
                            "Index {} out of range (0-{})",
                            index,
                            clipboards.len() - 1
                        ));
                    }
                } else {
                    return ToolExecutionResult::error(
                        "Either 'id' or 'index' must be specified for delete operation",
                    );
                };

                match removed {
                    Some((id, preview)) => ToolExecutionResult::text(format!(
                        "📋 Deleted clipboard entry [{}]: {}",
                        id, preview
                    )),
                    None => ToolExecutionResult::error("Failed to delete entry"),
                }
            }

            "clear" => {
                let mut clipboards = match self.clipboards.lock() {
                    Ok(guard) => guard,
                    Err(e) => return ToolExecutionResult::error(format!("Lock failed: {}", e)),
                };
                let count = clipboards.len();
                clipboards.clear();
                ToolExecutionResult::text(format!("📋 Cleared {} clipboard entries", count))
            }

            "stats" => {
                let clipboards = match self.clipboards.lock() {
                    Ok(guard) => guard,
                    Err(e) => return ToolExecutionResult::error(format!("Lock failed: {}", e)),
                };

                let count = clipboards.len();

                // Also check system clipboard status
                let sys_status = match Self::system_clipboard_get() {
                    Ok(content) => format!("{} chars", content.len()),
                    Err(_) => "unavailable".to_string(),
                };

                if count == 0 {
                    ToolExecutionResult::text(format!(
                        "📋 Multi-clipboard is empty\n📱 System clipboard: {}",
                        sys_status
                    ))
                } else {
                    let total_size: usize = clipboards.iter().map(|e| e.content.len()).sum();
                    let avg_size = total_size / count;
                    let manual = clipboards
                        .iter()
                        .filter(|e| matches!(e.source, ClipboardSource::Manual))
                        .count();
                    let system = clipboards
                        .iter()
                        .filter(|e| matches!(e.source, ClipboardSource::System))
                        .count();

                    let size_display = if total_size < 1024 {
                        format!("{} chars", total_size)
                    } else if total_size < 1024 * 1024 {
                        format!("{:.1}K", total_size as f64 / 1024.0)
                    } else {
                        format!("{:.1}M", total_size as f64 / (1024.0 * 1024.0))
                    };

                    ToolExecutionResult::text(format!(
                        "📋 Multi-clipboard stats:\n• {} entries (max: {})\n• {} manual, {} from system\n• Total size: {}\n• Average size: {} chars\n📱 System clipboard: {}",
                        count, self.max_entries, manual, system, size_display, avg_size, sys_status
                    ))
                }
            }

            _ => ToolExecutionResult::error(format!("Unknown operation: {}", input.operation)),
        }
    }
}

impl Default for MultiClipboardTool {
    fn default() -> Self {
        Self::new()
    }
}
