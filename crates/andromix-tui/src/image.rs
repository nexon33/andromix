use std::path::{Path, PathBuf};
use std::process::Command;
use anyhow::{Result, Context};
use serde::{Deserialize, Serialize};
use base64::{engine::general_purpose::STANDARD, Engine as _};

/// Image processing and analysis capabilities
pub struct ImageProcessor {
    temp_dir: PathBuf,
}

impl ImageProcessor {
    pub fn new() -> Result<Self> {
        let temp_dir = andromix_core::paths::paths().tmp_dir.join("images");
        std::fs::create_dir_all(&temp_dir)
            .context("Failed to create image temp directory")?;
        
        Ok(Self { temp_dir })
    }

    /// Process an image file and prepare it for analysis
    pub async fn process_image(&self, image_path: &Path) -> Result<ProcessedImage> {
        // Verify file exists and is readable
        if !image_path.exists() {
            anyhow::bail!("Image file does not exist: {}", image_path.display());
        }

        // Get image metadata
        let metadata = self.get_image_metadata(image_path)?;
        
        // Determine if we need to resize/compress for API
        let processed_path = if self.needs_optimization(&metadata) {
            self.optimize_image(image_path)?
        } else {
            image_path.to_path_buf()
        };

        // Encode to base64
        let base64_data = self.encode_to_base64(&processed_path)?;

        Ok(ProcessedImage {
            original_path: image_path.to_path_buf(),
            processed_path,
            metadata,
            base64_data,
            mime_type: self.get_mime_type(image_path)?,
        })
    }

    /// Take a screenshot using Termux API
    pub async fn take_screenshot(&self) -> Result<ProcessedImage> {
        if !self.is_termux_api_available() {
            anyhow::bail!("termux-api package not installed. Install with: pkg install termux-api");
        }

        let screenshot_path = self.temp_dir.join(format!(
            "screenshot_{}.png", 
            chrono::Utc::now().timestamp_millis()
        ));

        // Use termux-camera-photo command
        let output = Command::new("termux-camera-photo")
            .arg("-c")
            .arg("0") // Use camera 0 (back camera)
            .arg(screenshot_path.to_str().unwrap())
            .output()
            .context("Failed to take screenshot with termux-camera-photo")?;

        if !output.status.success() {
            anyhow::bail!(
                "Screenshot failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        // Wait a moment for the file to be written
        tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

        self.process_image(&screenshot_path).await
    }

    /// Take a photo using device camera
    pub async fn take_photo(&self, camera_id: Option<u8>) -> Result<ProcessedImage> {
        if !self.is_termux_api_available() {
            anyhow::bail!("termux-api package not installed. Install with: pkg install termux-api");
        }

        let photo_path = self.temp_dir.join(format!(
            "photo_{}.jpg", 
            chrono::Utc::now().timestamp_millis()
        ));

        let camera_id = camera_id.unwrap_or(0);

        // Use termux-camera-photo command
        let output = Command::new("termux-camera-photo")
            .arg("-c")
            .arg(camera_id.to_string().as_str())
            .arg(photo_path.to_str().unwrap())
            .output()
            .context("Failed to take photo with termux-camera-photo")?;

        if !output.status.success() {
            anyhow::bail!(
                "Photo capture failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        // Wait a moment for the file to be written
        tokio::time::sleep(tokio::time::Duration::from_millis(1000)).await;

        self.process_image(&photo_path).await
    }

    /// List available cameras
    pub fn list_cameras(&self) -> Result<Vec<CameraInfo>> {
        if !self.is_termux_api_available() {
            anyhow::bail!("termux-api package not installed");
        }

        let output = Command::new("termux-camera-info")
            .output()
            .context("Failed to get camera info")?;

        if !output.status.success() {
            anyhow::bail!(
                "Camera info failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        let output_str = String::from_utf8(output.stdout)
            .context("Invalid UTF-8 in camera info output")?;

        self.parse_camera_info(&output_str)
    }

    fn get_image_metadata(&self, image_path: &Path) -> Result<ImageMetadata> {
        // Try to use identify command from ImageMagick if available
        if let Ok(output) = Command::new("identify")
            .arg("-format")
            .arg("%w %h %m %b")
            .arg(image_path)
            .output() 
        {
            if output.status.success() {
                let info = String::from_utf8_lossy(&output.stdout);
                let parts: Vec<&str> = info.trim().split_whitespace().collect();
                
                if parts.len() >= 4 {
                    return Ok(ImageMetadata {
                        width: parts[0].parse().unwrap_or(0),
                        height: parts[1].parse().unwrap_or(0),
                        format: parts[2].to_string(),
                        size_bytes: self.parse_size(parts[3]).unwrap_or(0),
                    });
                }
            }
        }

        // Fallback to basic file info
        let file_size = std::fs::metadata(image_path)
            .map(|m| m.len())
            .unwrap_or(0);

        Ok(ImageMetadata {
            width: 0,
            height: 0,
            format: image_path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string(),
            size_bytes: file_size,
        })
    }

    fn needs_optimization(&self, metadata: &ImageMetadata) -> bool {
        // Optimize if larger than 1MB or dimensions > 2048px
        metadata.size_bytes > 1_048_576 || 
        metadata.width > 2048 || 
        metadata.height > 2048
    }

    fn optimize_image(&self, image_path: &Path) -> Result<PathBuf> {
        let optimized_path = self.temp_dir.join(format!(
            "opt_{}",
            image_path.file_name().unwrap().to_string_lossy()
        ));

        // Try using ImageMagick convert
        let output = Command::new("convert")
            .arg(image_path)
            .arg("-resize")
            .arg("2048x2048>") // Only resize if larger
            .arg("-quality")
            .arg("85")
            .arg(&optimized_path)
            .output();

        match output {
            Ok(output) if output.status.success() => Ok(optimized_path),
            _ => {
                // Fallback: just copy the original
                std::fs::copy(image_path, &optimized_path)?;
                Ok(optimized_path)
            }
        }
    }

    fn encode_to_base64(&self, image_path: &Path) -> Result<String> {
        let image_data = std::fs::read(image_path)
            .context("Failed to read image file")?;
        Ok(STANDARD.encode(image_data))
    }

    fn get_mime_type(&self, image_path: &Path) -> Result<String> {
        let extension = image_path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();

        let mime_type = match extension.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            "svg" => "image/svg+xml",
            _ => "application/octet-stream",
        };

        Ok(mime_type.to_string())
    }

    fn is_termux_api_available(&self) -> bool {
        Command::new("termux-camera-info")
            .arg("--help")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    fn parse_size(&self, size_str: &str) -> Result<u64> {
        // Parse sizes like "1.2MB", "512KB", etc.
        let size_str = size_str.to_uppercase();
        
        if let Some(pos) = size_str.find("KB") {
            let num: f64 = size_str[..pos].parse()?;
            Ok((num * 1024.0) as u64)
        } else if let Some(pos) = size_str.find("MB") {
            let num: f64 = size_str[..pos].parse()?;
            Ok((num * 1024.0 * 1024.0) as u64)
        } else if let Some(pos) = size_str.find("GB") {
            let num: f64 = size_str[..pos].parse()?;
            Ok((num * 1024.0 * 1024.0 * 1024.0) as u64)
        } else if let Some(pos) = size_str.find("B") {
            let num: u64 = size_str[..pos].parse()?;
            Ok(num)
        } else {
            size_str.parse().context("Failed to parse size")
        }
    }

    fn parse_camera_info(&self, info: &str) -> Result<Vec<CameraInfo>> {
        // Parse the JSON output from termux-camera-info
        match serde_json::from_str::<Vec<CameraInfo>>(info) {
            Ok(cameras) => Ok(cameras),
            Err(_) => {
                // Fallback parsing if JSON fails
                Ok(vec![CameraInfo {
                    id: 0,
                    facing: "back".to_string(),
                    jpeg_output_sizes: vec![],
                    focal_lengths: vec![],
                }])
            }
        }
    }
}

impl Default for ImageProcessor {
    fn default() -> Self {
        Self::new().unwrap()
    }
}

#[derive(Debug, Clone)]
pub struct ProcessedImage {
    pub original_path: PathBuf,
    pub processed_path: PathBuf,
    pub metadata: ImageMetadata,
    pub base64_data: String,
    pub mime_type: String,
}

#[derive(Debug, Clone)]
pub struct ImageMetadata {
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub size_bytes: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CameraInfo {
    pub id: u32,
    pub facing: String,
    pub jpeg_output_sizes: Vec<ImageSize>,
    pub focal_lengths: Vec<f32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ImageSize {
    pub width: u32,
    pub height: u32,
}

/// Helper function to check if a file path appears to be an image
pub fn is_image_file(path: &Path) -> bool {
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        matches!(ext.to_lowercase().as_str(), 
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg"
        )
    } else {
        false
    }
}

/// Helper function to display image info
pub fn format_image_info(image: &ProcessedImage) -> String {
    format!(
        "📷 Image: {} ({}x{}, {}, {:.1}KB)",
        image.original_path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown"),
        image.metadata.width,
        image.metadata.height,
        image.metadata.format,
        image.metadata.size_bytes as f64 / 1024.0
    )
}