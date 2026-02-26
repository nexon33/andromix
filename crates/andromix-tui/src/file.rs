use std::path::{Path, PathBuf};
use std::fs::{File, metadata};
use std::io::{BufRead, BufReader, Read};
use anyhow::{Result, Context};
use serde::Serialize;

/// File processing capabilities for large text files and documents
pub struct FileProcessor {
    max_size_bytes: u64,
    chunk_size: usize,
}

impl FileProcessor {
    pub fn new() -> Self {
        Self {
            max_size_bytes: 50 * 1024 * 1024, // 50MB max
            chunk_size: 8192, // 8KB chunks
        }
    }

    /// Process a file and prepare it for analysis
    pub async fn process_file(&self, file_path: &Path) -> Result<ProcessedFile> {
        if !file_path.exists() {
            anyhow::bail!("File does not exist: {}", file_path.display());
        }

        let file_metadata = metadata(file_path)
            .context("Failed to read file metadata")?;

        if file_metadata.len() > self.max_size_bytes {
            anyhow::bail!(
                "File too large: {:.1}MB (max: {:.1}MB)", 
                file_metadata.len() as f64 / 1024.0 / 1024.0,
                self.max_size_bytes as f64 / 1024.0 / 1024.0
            );
        }

        let file_info = FileInfo {
            path: file_path.to_path_buf(),
            size_bytes: file_metadata.len(),
            file_type: self.detect_file_type(file_path),
            encoding: self.detect_encoding(file_path)?,
        };

        // Process based on file type
        let content = match file_info.file_type {
            FileType::Text => self.process_text_file(file_path).await?,
            FileType::Binary => self.process_binary_file(file_path).await?,
            FileType::Archive => self.process_archive_file(file_path).await?,
            FileType::Code => self.process_code_file(file_path).await?,
        };

        Ok(ProcessedFile {
            info: file_info,
            content,
            line_count: self.count_lines(file_path)?,
        })
    }

    /// Read and process a large text file with chunking support
    async fn process_text_file(&self, file_path: &Path) -> Result<FileContent> {
        let file = File::open(file_path)
            .context("Failed to open file")?;
        
        let file_size = file.metadata()?.len();
        
        if file_size > 1024 * 1024 { // 1MB+
            // Large file - process in chunks
            self.process_large_text_file(file_path).await
        } else {
            // Small file - read entirely
            let mut content = String::new();
            let mut reader = BufReader::new(file);
            reader.read_to_string(&mut content)
                .context("Failed to read file content")?;
            
            Ok(FileContent::Text {
                content,
                is_chunked: false,
                chunks: vec![],
                summary: None,
            })
        }
    }

    async fn process_large_text_file(&self, file_path: &Path) -> Result<FileContent> {
        let file = File::open(file_path)?;
        let reader = BufReader::new(file);
        
        let mut chunks = Vec::new();
        let mut current_chunk = String::new();
        let mut current_size = 0;
        let mut total_lines = 0;
        
        for line in reader.lines() {
            let line = line?;
            total_lines += 1;
            
            // Add line to current chunk
            current_chunk.push_str(&line);
            current_chunk.push('\n');
            current_size += line.len() + 1;
            
            // If chunk is large enough, store it
            if current_size >= self.chunk_size {
                let line_count = current_chunk.lines().count();
                chunks.push(TextChunk {
                    index: chunks.len(),
                    content: current_chunk.clone(),
                    line_start: total_lines - line_count,
                    line_end: total_lines,
                    size_bytes: current_size,
                });
                
                current_chunk.clear();
                current_size = 0;
            }
        }
        
        // Add remaining content as final chunk
        if !current_chunk.is_empty() {
            let line_count = current_chunk.lines().count();
            chunks.push(TextChunk {
                index: chunks.len(),
                content: current_chunk,
                line_start: total_lines - line_count,
                line_end: total_lines,
                size_bytes: current_size,
            });
        }

        // Generate summary for large files
        let summary = self.generate_file_summary(file_path, &chunks).await?;
        
        Ok(FileContent::Text {
            content: format!("[Large file with {} chunks, {} total lines]", chunks.len(), total_lines),
            is_chunked: true,
            chunks,
            summary: Some(summary),
        })
    }

    async fn process_code_file(&self, file_path: &Path) -> Result<FileContent> {
        let mut content = String::new();
        let file = File::open(file_path)?;
        let mut reader = BufReader::new(file);
        reader.read_to_string(&mut content)?;

        // Extract code metadata
        let language = self.detect_programming_language(file_path);
        let stats = self.analyze_code_stats(&content, &language);

        Ok(FileContent::Code {
            content,
            language,
            stats,
        })
    }

    async fn process_binary_file(&self, file_path: &Path) -> Result<FileContent> {
        let file_size = metadata(file_path)?.len();
        
        Ok(FileContent::Binary {
            size_bytes: file_size,
            description: format!("Binary file: {}", file_path.display()),
            hex_preview: self.generate_hex_preview(file_path)?,
        })
    }

    async fn process_archive_file(&self, file_path: &Path) -> Result<FileContent> {
        // Try to list archive contents
        let contents = self.list_archive_contents(file_path)?;
        
        Ok(FileContent::Archive {
            contents,
            description: format!("Archive file: {}", file_path.display()),
        })
    }

    fn detect_file_type(&self, file_path: &Path) -> FileType {
        let extension = file_path.extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();

        match extension.as_str() {
            "txt" | "md" | "rst" | "log" | "csv" | "tsv" => FileType::Text,
            "rs" | "py" | "js" | "ts" | "go" | "c" | "cpp" | "h" | "hpp" | 
            "java" | "kt" | "rb" | "php" | "swift" | "scala" | "hs" | "ml" => FileType::Code,
            "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" => FileType::Archive,
            _ => {
                // Check if it's likely text by reading a small sample
                if self.is_likely_text_file(file_path) {
                    FileType::Text
                } else {
                    FileType::Binary
                }
            }
        }
    }

    fn is_likely_text_file(&self, file_path: &Path) -> bool {
        if let Ok(mut file) = File::open(file_path) {
            let mut buffer = [0; 512];
            if let Ok(bytes_read) = file.read(&mut buffer) {
                // Check if most bytes are printable ASCII or UTF-8
                let text_bytes = buffer[..bytes_read].iter()
                    .filter(|&&b| b.is_ascii_graphic() || b.is_ascii_whitespace())
                    .count();
                
                text_bytes > bytes_read * 3 / 4 // 75% text threshold
            } else {
                false
            }
        } else {
            false
        }
    }

    fn detect_encoding(&self, file_path: &Path) -> Result<String> {
        // Simple encoding detection - could be enhanced with proper detection
        let mut file = File::open(file_path)?;
        let mut buffer = [0; 1024];
        let bytes_read = file.read(&mut buffer)?;
        
        // Check for BOM
        if bytes_read >= 3 && buffer[0] == 0xEF && buffer[1] == 0xBB && buffer[2] == 0xBF {
            return Ok("UTF-8 (with BOM)".to_string());
        }
        
        // Check if valid UTF-8
        if std::str::from_utf8(&buffer[..bytes_read]).is_ok() {
            Ok("UTF-8".to_string())
        } else {
            Ok("ASCII/Binary".to_string())
        }
    }

    fn count_lines(&self, file_path: &Path) -> Result<usize> {
        let file = File::open(file_path)?;
        let reader = BufReader::new(file);
        Ok(reader.lines().count())
    }

    async fn generate_file_summary(&self, file_path: &Path, chunks: &[TextChunk]) -> Result<FileSummary> {
        let file_name = file_path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();
        
        // Basic summary - could be enhanced with AI analysis
        let total_size = chunks.iter().map(|c| c.size_bytes).sum::<usize>();
        let total_lines = chunks.last().map(|c| c.line_end).unwrap_or(0);
        
        Ok(FileSummary {
            file_name,
            total_chunks: chunks.len(),
            total_lines,
            total_size_bytes: total_size,
            description: format!("Large text file with {} chunks", chunks.len()),
            key_sections: self.identify_key_sections(chunks),
        })
    }

    fn identify_key_sections(&self, chunks: &[TextChunk]) -> Vec<String> {
        // Simple heuristic to identify potentially interesting sections
        let mut sections = Vec::new();
        
        for (i, chunk) in chunks.iter().enumerate() {
            // Look for headers, function definitions, etc.
            let lines: Vec<&str> = chunk.content.lines().collect();
            for (line_idx, line) in lines.iter().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with('#') || 
                   trimmed.starts_with("def ") ||
                   trimmed.starts_with("fn ") ||
                   trimmed.starts_with("class ") ||
                   trimmed.contains("ERROR") ||
                   trimmed.contains("WARN") {
                    sections.push(format!("Chunk {}, Line {}: {}", i, line_idx + 1, trimmed));
                    if sections.len() >= 10 { // Limit to 10 sections
                        break;
                    }
                }
            }
        }
        
        sections
    }

    fn detect_programming_language(&self, file_path: &Path) -> String {
        file_path.extension()
            .and_then(|s| s.to_str())
            .map(|ext| match ext.to_lowercase().as_str() {
                "rs" => "Rust",
                "py" => "Python",
                "js" => "JavaScript",
                "ts" => "TypeScript",
                "go" => "Go",
                "c" => "C",
                "cpp" | "cc" | "cxx" => "C++",
                "h" | "hpp" => "C/C++ Header",
                "java" => "Java",
                "kt" => "Kotlin",
                _ => "Unknown",
            })
            .unwrap_or("Unknown")
            .to_string()
    }

    fn analyze_code_stats(&self, content: &str, language: &str) -> CodeStats {
        let lines: Vec<&str> = content.lines().collect();
        let total_lines = lines.len();
        let blank_lines = lines.iter().filter(|line| line.trim().is_empty()).count();
        
        // Simple comment detection based on language
        let comment_patterns = match language {
            "Rust" | "C" | "C++" | "Java" | "JavaScript" | "TypeScript" => vec!["//", "/*"],
            "Python" => vec!["#"],
            _ => vec!["//", "#"],
        };
        
        let comment_lines = lines.iter()
            .filter(|line| {
                let trimmed = line.trim();
                comment_patterns.iter().any(|pattern| trimmed.starts_with(pattern))
            })
            .count();

        CodeStats {
            total_lines,
            blank_lines,
            comment_lines,
            code_lines: total_lines - blank_lines - comment_lines,
        }
    }

    fn generate_hex_preview(&self, file_path: &Path) -> Result<String> {
        let mut file = File::open(file_path)?;
        let mut buffer = [0; 256]; // First 256 bytes
        let bytes_read = file.read(&mut buffer)?;
        
        let mut hex_output = String::new();
        for (i, byte) in buffer[..bytes_read].iter().enumerate() {
            if i % 16 == 0 {
                hex_output.push_str(&format!("{:08x}: ", i));
            }
            hex_output.push_str(&format!("{:02x} ", byte));
            if i % 16 == 15 {
                hex_output.push('\n');
            }
        }
        
        Ok(hex_output)
    }

    fn list_archive_contents(&self, file_path: &Path) -> Result<Vec<String>> {
        // Try to list archive contents using common tools
        let extension = file_path.extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();

        let cmd_result = match extension.as_str() {
            "zip" => std::process::Command::new("unzip")
                .arg("-l")
                .arg(file_path)
                .output(),
            "tar" | "gz" => std::process::Command::new("tar")
                .arg("-tf")
                .arg(file_path)
                .output(),
            _ => return Ok(vec!["[Archive contents unavailable]".to_string()]),
        };

        match cmd_result {
            Ok(output) if output.status.success() => {
                let contents = String::from_utf8_lossy(&output.stdout);
                Ok(contents.lines().map(|s| s.to_string()).collect())
            }
            _ => Ok(vec!["[Could not read archive contents]".to_string()]),
        }
    }
}

impl Default for FileProcessor {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
pub struct ProcessedFile {
    pub info: FileInfo,
    pub content: FileContent,
    pub line_count: usize,
}

#[derive(Debug, Clone)]
pub struct FileInfo {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub file_type: FileType,
    pub encoding: String,
}

#[derive(Debug, Clone)]
pub enum FileContent {
    Text {
        content: String,
        is_chunked: bool,
        chunks: Vec<TextChunk>,
        summary: Option<FileSummary>,
    },
    Code {
        content: String,
        language: String,
        stats: CodeStats,
    },
    Binary {
        size_bytes: u64,
        description: String,
        hex_preview: String,
    },
    Archive {
        contents: Vec<String>,
        description: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct TextChunk {
    pub index: usize,
    pub content: String,
    pub line_start: usize,
    pub line_end: usize,
    pub size_bytes: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileSummary {
    pub file_name: String,
    pub total_chunks: usize,
    pub total_lines: usize,
    pub total_size_bytes: usize,
    pub description: String,
    pub key_sections: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CodeStats {
    pub total_lines: usize,
    pub blank_lines: usize,
    pub comment_lines: usize,
    pub code_lines: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FileType {
    Text,
    Code,
    Binary,
    Archive,
}

/// Helper function to format file info for display
pub fn format_file_info(file: &ProcessedFile) -> String {
    match &file.content {
        FileContent::Text { is_chunked, chunks, .. } => {
            if *is_chunked {
                format!(
                    "📄 File: {} ({} chunks, {} lines, {:.1}KB)",
                    file.info.path.file_name().and_then(|s| s.to_str()).unwrap_or("unknown"),
                    chunks.len(),
                    file.line_count,
                    file.info.size_bytes as f64 / 1024.0
                )
            } else {
                format!(
                    "📄 File: {} ({} lines, {:.1}KB)",
                    file.info.path.file_name().and_then(|s| s.to_str()).unwrap_or("unknown"),
                    file.line_count,
                    file.info.size_bytes as f64 / 1024.0
                )
            }
        }
        FileContent::Code { language, stats, .. } => {
            format!(
                "💻 Code: {} ({}, {} lines, {:.1}KB)",
                file.info.path.file_name().and_then(|s| s.to_str()).unwrap_or("unknown"),
                language,
                stats.total_lines,
                file.info.size_bytes as f64 / 1024.0
            )
        }
        FileContent::Binary { .. } => {
            format!(
                "🔧 Binary: {} ({:.1}KB)",
                file.info.path.file_name().and_then(|s| s.to_str()).unwrap_or("unknown"),
                file.info.size_bytes as f64 / 1024.0
            )
        }
        FileContent::Archive { contents, .. } => {
            format!(
                "📦 Archive: {} ({} files, {:.1}KB)",
                file.info.path.file_name().and_then(|s| s.to_str()).unwrap_or("unknown"),
                contents.len(),
                file.info.size_bytes as f64 / 1024.0
            )
        }
    }
}