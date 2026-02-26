use crate::registry::{Tool, ToolExecutionResult};
use andromix_core::types::ToolResultContent;
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Screenshot tool — finds recent screenshots from Android storage and
/// encodes them as base64 images for vision analysis.
///
/// Requires `termux-setup-storage` to have been run once (grants ~/storage/ symlinks).
/// Screenshots are typically at:
///   ~/storage/pictures/Screenshots/
///   ~/storage/dcim/Screenshots/
pub struct ScreenshotTool;

impl ScreenshotTool {
    pub fn new() -> Self {
        Self
    }

    /// Known screenshot directories, in priority order.
    fn screenshot_dirs() -> Vec<PathBuf> {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        vec![
            // dcim/Screenshots is the primary location on most Android devices
            PathBuf::from(format!("{}/storage/dcim/Screenshots", home)),
            PathBuf::from(format!("{}/storage/pictures/Screenshots", home)),
            PathBuf::from(format!("{}/storage/shared/DCIM/Screenshots", home)),
            PathBuf::from(format!("{}/storage/shared/Pictures/Screenshots", home)),
            PathBuf::from("/storage/emulated/0/DCIM/Screenshots"),
            PathBuf::from("/storage/emulated/0/Pictures/Screenshots"),
        ]
    }

    /// Find N most recent screenshots across all known directories.
    fn find_recent(count: usize) -> Vec<PathBuf> {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();

        for dir in Self::screenshot_dirs() {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_lowercase())
                        .unwrap_or_default();
                    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                        if let Ok(meta) = entry.metadata() {
                            if let Ok(modified) = meta.modified() {
                                files.push((modified, path));
                            }
                        }
                    }
                }
            }
        }

        // Sort newest first
        files.sort_by(|a, b| b.0.cmp(&a.0));
        files.into_iter().take(count).map(|(_, p)| p).collect()
    }

    fn encode_image(path: &Path) -> anyhow::Result<(String, String)> {
        let data = std::fs::read(path)?;
        let mime = match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .as_deref()
        {
            Some("jpg") | Some("jpeg") => "image/jpeg",
            Some("webp") => "image/webp",
            _ => "image/png",
        };
        Ok((STANDARD.encode(&data), mime.to_string()))
    }

    fn storage_available() -> bool {
        Self::screenshot_dirs().iter().any(|d| d.exists())
    }
}

#[async_trait]
impl Tool for ScreenshotTool {
    fn name(&self) -> &str {
        "Screenshot"
    }

    fn description(&self) -> &str {
        "Read recent Android screenshots for vision analysis. \
         Finds the N most recent screenshots from ~/storage/pictures/Screenshots/ \
         and returns them as base64-encoded images.\n\
         Requires termux-setup-storage to have been run once to grant storage access.\n\
         Operations: recent (get last N screenshots), read (load specific path), check (verify storage access)."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "operation": {
                    "type": "string",
                    "enum": ["recent", "read", "check"],
                    "description": "recent=get last N screenshots, read=load specific file, check=verify storage access"
                },
                "count": {
                    "type": "integer",
                    "description": "Number of recent screenshots to retrieve (default: 3, max: 10)"
                },
                "path": {
                    "type": "string",
                    "description": "Explicit path to an image file (for 'read' operation)"
                },
                "text_only": {
                    "type": "boolean",
                    "description": "Return only file paths/metadata, not base64 data (for listing without vision)"
                }
            },
            "required": ["operation"]
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let op = input["operation"].as_str().unwrap_or("recent");

        match op {
            // ── check ──────────────────────────────────────────────────────
            "check" => {
                let dirs = Self::screenshot_dirs();
                let mut lines = vec!["📂 Screenshot directory status:".to_string()];
                for dir in &dirs {
                    let exists = dir.exists();
                    let count = if exists {
                        std::fs::read_dir(dir).map(|e| e.count()).unwrap_or(0)
                    } else {
                        0
                    };
                    lines.push(format!(
                        "  {} {} ({} files)",
                        if exists { "✅" } else { "❌" },
                        dir.display(),
                        count
                    ));
                }
                if !Self::storage_available() {
                    lines.push(String::new());
                    lines.push("⚠️  No screenshot directories found.".to_string());
                    lines.push("   Run this once in Termux to grant storage access:".to_string());
                    lines.push("   termux-setup-storage".to_string());
                }
                ToolExecutionResult::text(lines.join("\n"))
            }

            // ── recent ─────────────────────────────────────────────────────
            "recent" => {
                if !Self::storage_available() {
                    return ToolExecutionResult::text(
                        "⚠️ Storage not accessible. Run `termux-setup-storage` in Termux once to grant access, then try again."
                    );
                }

                let count = input["count"].as_u64().unwrap_or(3).min(10) as usize;
                let text_only = input["text_only"].as_bool().unwrap_or(false);
                let paths = Self::find_recent(count);

                if paths.is_empty() {
                    return ToolExecutionResult::text(
                        "📷 No screenshots found in storage directories.",
                    );
                }

                if text_only {
                    let lines: Vec<String> =
                        paths.iter().map(|p| p.display().to_string()).collect();
                    return ToolExecutionResult::text(format!(
                        "📷 {} recent screenshots:\n{}",
                        paths.len(),
                        lines.join("\n")
                    ));
                }

                // Return as image content blocks
                let mut content: Vec<ToolResultContent> = vec![ToolResultContent::text(format!(
                    "📷 {} recent screenshot(s):",
                    paths.len()
                ))];

                for path in &paths {
                    match Self::encode_image(path) {
                        Ok((b64, mime)) => {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("screenshot");
                            // Add filename label
                            content.push(ToolResultContent::text(format!("📸 {}", name)));
                            // Add image
                            content.push(ToolResultContent::image(mime, b64));
                        }
                        Err(e) => {
                            content.push(ToolResultContent::text(format!(
                                "❌ Failed to load {}: {}",
                                path.display(),
                                e
                            )));
                        }
                    }
                }

                ToolExecutionResult {
                    content,
                    is_error: false,
                }
            }

            // ── read ───────────────────────────────────────────────────────
            "read" => {
                let path_str = match input["path"].as_str() {
                    Some(p) => p,
                    None => {
                        return ToolExecutionResult::error("'path' required for read operation")
                    }
                };

                // Expand ~ if present
                let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
                let path = PathBuf::from(path_str.replacen("~", &home, 1));

                if !path.exists() {
                    return ToolExecutionResult::error(format!(
                        "File not found: {}",
                        path.display()
                    ));
                }

                match Self::encode_image(&path) {
                    Ok((b64, mime)) => {
                        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("image");
                        ToolExecutionResult {
                            content: vec![
                                ToolResultContent::text(format!("📸 {}", name)),
                                ToolResultContent::image(mime, b64),
                            ],
                            is_error: false,
                        }
                    }
                    Err(e) => ToolExecutionResult::error(format!("Failed to load image: {e}")),
                }
            }

            _ => ToolExecutionResult::error(format!("Unknown operation: {op}")),
        }
    }
}

impl Default for ScreenshotTool {
    fn default() -> Self {
        Self::new()
    }
}
