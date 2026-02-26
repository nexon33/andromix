use crate::registry::{Tool, ToolExecutionResult};
use andromix_core::types::ToolResultContent;
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::process::Command;

pub struct CameraTool;

impl CameraTool {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl Tool for CameraTool {
    fn name(&self) -> &str {
        "Camera"
    }

    fn description(&self) -> &str {
        "Take a photo using the device camera. Returns the image as a base64-encoded string for vision analysis.

         Parameters:

         - camera_id: 0 (back) or 1 (front)

         - description: Optional context about what to photograph."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "camera_id": {
                    "type": "integer",
                    "default": 0,
                    "description": "Camera ID to use (usually 0 for back, 1 for front)"
                },
                "description": {
                    "type": "string",
                    "description": "Brief description of what you are trying to capture"
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let camera_id = input["camera_id"].as_i64().unwrap_or(0);
        let photo_path = "/tmp/andromix_photo.jpg";

        let mut cmd = Command::new("termux-camera-photo");
        cmd.arg("-c").arg(camera_id.to_string()).arg(photo_path);

        match cmd.output() {
            Ok(output) if output.status.success() => {
                match std::fs::read(photo_path) {
                    Ok(data) => {
                        let b64 = STANDARD.encode(&data);
                        // Clean up
                        let _ = std::fs::remove_file(photo_path);

                        ToolExecutionResult {
                            content: vec![
                                ToolResultContent::text(format!(
                                    "📸 Photo captured using camera {}",
                                    camera_id
                                )),
                                ToolResultContent::image("image/jpeg", b64),
                            ],
                            is_error: false,
                        }
                    }
                    Err(e) => {
                        ToolExecutionResult::error(format!("Failed to read captured photo: {}", e))
                    }
                }
            }
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                ToolExecutionResult::error(format!("termux-camera-photo failed: {}", stderr))
            }
            Err(e) => {
                ToolExecutionResult::error(format!("Failed to execute termux-camera-photo: {}", e))
            }
        }
    }
}
