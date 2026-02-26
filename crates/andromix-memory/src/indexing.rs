//! Token-aware indexing system for ultra-large contexts

use anyhow::Result;
use dashmap::DashMap;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tiktoken_rs::{get_bpe_from_model, CoreBPE};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::{ContextHandle, MemoryConfig};

/// Token-aware indexer for intelligent chunking and retrieval
pub struct TokenAwareIndexer {
    config: MemoryConfig,
    tokenizer: Arc<CoreBPE>,
    index_db: Arc<RwLock<Connection>>,
    chunk_cache: Arc<DashMap<String, ChunkInfo>>,
}

/// Information about a chunk
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkInfo {
    pub id: String,
    pub context_id: String,
    pub start_token: usize,
    pub end_token: usize,
    pub token_count: usize,
    pub content_hash: String,
    pub semantic_tags: Vec<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// Chunking result
pub struct ChunkingResult {
    pub chunks: Vec<TokenChunk>,
    pub total_tokens: usize,
    pub overlap_tokens: usize,
}

/// A token-aware chunk
#[derive(Debug, Clone)]
pub struct TokenChunk {
    pub id: String,
    pub data: Vec<u8>,
    pub start_token: usize,
    pub end_token: usize,
    pub token_count: usize,
    pub content_type: ContentType,
    pub semantic_tags: Vec<String>,
}

/// Content type for better indexing
#[derive(Debug, Clone, PartialEq)]
pub enum ContentType {
    Code(String),    // Language
    Text,
    Json,
    Binary,
    Log,
}

impl TokenAwareIndexer {
    /// Create new token-aware indexer
    pub fn new(config: &MemoryConfig) -> Result<Self> {
        // Initialize GPT-4 tokenizer (cl100k_base encoding)
        let tokenizer = Arc::new(get_bpe_from_model("gpt-4")?);
        
        // Initialize SQLite database for indexing
        let index_db_path = config.cold_storage_path.join("index.db");
        let conn = Connection::open(index_db_path)?;
        
        // Create tables
        conn.execute(
            "CREATE TABLE IF NOT EXISTS contexts (
                id TEXT PRIMARY KEY,
                total_tokens INTEGER,
                chunk_count INTEGER,
                created_at TEXT,
                last_accessed TEXT
            )",
            [],
        )?;
        
        conn.execute(
            "CREATE TABLE IF NOT EXISTS chunks (
                id TEXT PRIMARY KEY,
                context_id TEXT,
                start_token INTEGER,
                end_token INTEGER,
                token_count INTEGER,
                content_hash TEXT,
                semantic_tags TEXT,
                created_at TEXT,
                FOREIGN KEY (context_id) REFERENCES contexts (id)
            )",
            [],
        )?;
        
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_context_id ON chunks (context_id)",
            [],
        )?;
        
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_token_range ON chunks (start_token, end_token)",
            [],
        )?;
        
        Ok(Self {
            config: config.clone(),
            tokenizer,
            index_db: Arc::new(RwLock::new(conn)),
            chunk_cache: Arc::new(DashMap::new()),
        })
    }
    
    /// Chunk data with token-aware boundaries
    pub async fn chunk_data(&self, data: &[u8], max_tokens: usize) -> Result<Vec<TokenChunk>> {
        let content = String::from_utf8_lossy(data);
        let content_type = self.detect_content_type(&content);
        
        // Tokenize the entire content
        let tokens = self.tokenizer.encode_ordinary(&content);
        let total_tokens = tokens.len();
        
        if total_tokens <= max_tokens {
            // Single chunk
            let chunk_id = Uuid::new_v4().to_string();
            return Ok(vec![TokenChunk {
                id: chunk_id,
                data: data.to_vec(),
                start_token: 0,
                end_token: total_tokens,
                token_count: total_tokens,
                content_type,
                semantic_tags: self.extract_semantic_tags(&content),
            }]);
        }
        
        // Multiple chunks with intelligent boundaries
        let mut chunks = Vec::new();
        let overlap_tokens = max_tokens / 10; // 10% overlap
        let mut start_token = 0;
        
        while start_token < total_tokens {
            let end_token = (start_token + max_tokens).min(total_tokens);
            
            // Try to find better boundary (sentence, paragraph, function end)
            let actual_end = if end_token < total_tokens {
                self.find_better_boundary(&content, &tokens, start_token, end_token).await
            } else {
                end_token
            };
            
            // Decode tokens back to text for this chunk
            let chunk_tokens = &tokens[start_token..actual_end];
            let chunk_text = self.tokenizer.decode(chunk_tokens.to_vec())?;
            let chunk_data = chunk_text.as_bytes().to_vec();
            
            let chunk_id = Uuid::new_v4().to_string();
            chunks.push(TokenChunk {
                id: chunk_id,
                data: chunk_data,
                start_token,
                end_token: actual_end,
                token_count: actual_end - start_token,
                content_type: content_type.clone(),
                semantic_tags: self.extract_semantic_tags(&chunk_text),
            });
            
            // Move to next chunk with overlap
            start_token = actual_end.saturating_sub(overlap_tokens);
            if start_token >= actual_end {
                break; // Prevent infinite loop
            }
        }
        
        tracing::info!(
            "Chunked {} tokens into {} chunks (avg {} tokens/chunk)",
            total_tokens,
            chunks.len(),
            total_tokens / chunks.len().max(1)
        );
        
        Ok(chunks)
    }
    
    /// Find better chunk boundaries based on content structure
    async fn find_better_boundary(
        &self,
        content: &str,
        tokens: &[u32],
        start_token: usize,
        proposed_end: usize,
    ) -> usize {
        // Decode the region around the proposed boundary
        let search_start = proposed_end.saturating_sub(200).max(start_token);
        let search_end = (proposed_end + 200).min(tokens.len());
        
        if let Ok(search_region) = self.tokenizer.decode(tokens[search_start..search_end].to_vec()) {
            let relative_pos = proposed_end - search_start;
            
            // Look for natural boundaries in order of preference
            let boundaries = [
                "\n\n",      // Paragraph break
                "\n}",       // Function/block end
                ".\n",       // Sentence end
                "\n",        // Line break
            ];
            
            for boundary in boundaries {
                if let Some(pos) = search_region[..relative_pos].rfind(boundary) {
                    // Convert back to token position
                    let boundary_text = &search_region[..pos + boundary.len()];
                    if let Ok(boundary_tokens) = self.tokenizer.encode_ordinary(boundary_text) {
                        let boundary_token_pos = search_start + boundary_tokens.len();
                        if boundary_token_pos > start_token + 100 { // Minimum chunk size
                            return boundary_token_pos;
                        }
                    }
                }
            }
        }
        
        proposed_end
    }
    
    /// Detect content type from text
    fn detect_content_type(&self, content: &str) -> ContentType {
        // Check for code patterns
        if content.contains("fn main") || content.contains("impl ") {
            ContentType::Code("rust".to_string())
        } else if content.contains("def ") || content.contains("import ") {
            ContentType::Code("python".to_string())
        } else if content.contains("function ") || content.contains("console.log") {
            ContentType::Code("javascript".to_string())
        } else if content.trim_start().starts_with('{') || content.trim_start().starts_with('[') {
            ContentType::Json
        } else if content.lines().any(|line| line.contains("INFO") || line.contains("ERROR")) {
            ContentType::Log
        } else {
            ContentType::Text
        }
    }
    
    /// Extract semantic tags from content
    fn extract_semantic_tags(&self, content: &str) -> Vec<String> {
        let mut tags = Vec::new();
        
        // Extract common patterns
        if content.contains("TODO") || content.contains("FIXME") {
            tags.push("todo".to_string());
        }
        
        if content.contains("test") || content.contains("Test") {
            tags.push("test".to_string());
        }
        
        if content.contains("error") || content.contains("Error") {
            tags.push("error".to_string());
        }
        
        if content.contains("async") || content.contains("await") {
            tags.push("async".to_string());
        }
        
        // Extract function/method names
        for line in content.lines() {
            if let Some(func_name) = self.extract_function_name(line) {
                tags.push(format!("func:{}", func_name));
            }
        }
        
        tags
    }
    
    /// Extract function name from a line
    fn extract_function_name(&self, line: &str) -> Option<String> {
        let trimmed = line.trim();
        
        // Rust function
        if let Some(start) = trimmed.find("fn ") {
            if let Some(name_start) = trimmed[start + 3..].find(|c: char| c.is_alphabetic()) {
                let name_pos = start + 3 + name_start;
                if let Some(name_end) = trimmed[name_pos..].find(|c: char| !c.is_alphanumeric() && c != '_') {
                    return Some(trimmed[name_pos..name_pos + name_end].to_string());
                }
            }
        }
        
        // Python function
        if let Some(start) = trimmed.find("def ") {
            if let Some(name_start) = trimmed[start + 4..].find(|c: char| c.is_alphabetic()) {
                let name_pos = start + 4 + name_start;
                if let Some(name_end) = trimmed[name_pos..].find('(') {
                    return Some(trimmed[name_pos..name_pos + name_end].to_string());
                }
            }
        }
        
        None
    }
    
    /// Estimate token count for data
    pub fn estimate_tokens(&self, data: &[u8]) -> usize {
        if let Ok(content) = String::from_utf8(data.to_vec()) {
            self.tokenizer.encode_ordinary(&content).len()
        } else {
            // For binary data, rough estimate
            data.len() / 4
        }
    }
    
    /// Index a context and its chunks
    pub async fn index_context(&self, handle: &ContextHandle) -> Result<()> {
        let db = self.index_db.write().await;
        
        // Store context metadata
        db.execute(
            "INSERT OR REPLACE INTO contexts (id, total_tokens, chunk_count, created_at, last_accessed) 
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                handle.id,
                handle.total_tokens as i64,
                handle.chunk_handles.len() as i64,
                handle.created_at.to_rfc3339(),
                handle.last_accessed.to_rfc3339()
            ],
        )?;
        
        // Store chunk metadata (would need more info from chunk handles)
        for (idx, chunk_handle) in handle.chunk_handles.iter().enumerate() {
            let chunk_info = ChunkInfo {
                id: chunk_handle.id.clone(),
                context_id: handle.id.clone(),
                start_token: idx * self.config.max_chunk_tokens,  // Approximate
                end_token: (idx + 1) * self.config.max_chunk_tokens,
                token_count: chunk_handle.uncompressed_size / 4,  // Rough estimate
                content_hash: chunk_handle.checksum.clone(),
                semantic_tags: vec![], // Would extract from actual content
                created_at: handle.created_at,
            };
            
            db.execute(
                "INSERT OR REPLACE INTO chunks (id, context_id, start_token, end_token, token_count, content_hash, semantic_tags, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    chunk_info.id,
                    chunk_info.context_id,
                    chunk_info.start_token as i64,
                    chunk_info.end_token as i64,
                    chunk_info.token_count as i64,
                    chunk_info.content_hash,
                    serde_json::to_string(&chunk_info.semantic_tags)?,
                    chunk_info.created_at.to_rfc3339()
                ],
            )?;
            
            self.chunk_cache.insert(chunk_info.id.clone(), chunk_info);
        }
        
        Ok(())
    }
    
    /// Get context handle by ID
    pub async fn get_context_handle(&self, context_id: &str) -> Result<Option<ContextHandle>> {
        let db = self.index_db.read().await;
        
        let mut stmt = db.prepare(
            "SELECT total_tokens, chunk_count, created_at, last_accessed FROM contexts WHERE id = ?1"
        )?;
        
        let mut rows = stmt.query(params![context_id])?;
        
        if let Some(row) = rows.next()? {
            let total_tokens: i64 = row.get(0)?;
            let chunk_count: i64 = row.get(1)?;
            let created_at: String = row.get(2)?;
            let last_accessed: String = row.get(3)?;
            
            // Get chunk handles
            let mut chunk_stmt = db.prepare(
                "SELECT id, content_hash FROM chunks WHERE context_id = ?1 ORDER BY start_token"
            )?;
            
            let chunk_rows = chunk_stmt.query_map(params![context_id], |row| {
                Ok(crate::ChunkHandle {
                    id: row.get(0)?,
                    compressed_size: 0,      // Would need from storage
                    uncompressed_size: 0,    // Would need from storage  
                    tier: crate::StorageTier::Cold,  // Default
                    checksum: row.get(1)?,
                })
            })?;
            
            let mut chunk_handles = Vec::new();
            for chunk_result in chunk_rows {
                chunk_handles.push(chunk_result?);
            }
            
            Ok(Some(ContextHandle {
                id: context_id.to_string(),
                chunk_handles,
                total_tokens: total_tokens as usize,
                created_at: chrono::DateTime::parse_from_rfc3339(&created_at)?.with_timezone(&chrono::Utc),
                last_accessed: chrono::DateTime::parse_from_rfc3339(&last_accessed)?.with_timezone(&chrono::Utc),
            }))
        } else {
            Ok(None)
        }
    }
    
    /// Update last access time for context
    pub async fn update_access_time(&self, context_id: &str) -> Result<()> {
        let db = self.index_db.write().await;
        
        db.execute(
            "UPDATE contexts SET last_accessed = ?1 WHERE id = ?2",
            params![chrono::Utc::now().to_rfc3339(), context_id],
        )?;
        
        Ok(())
    }
    
    /// Get contexts sorted by access pattern
    pub async fn get_contexts_by_access_pattern(&self) -> Result<Vec<ContextHandle>> {
        let db = self.index_db.read().await;
        
        let mut stmt = db.prepare(
            "SELECT id FROM contexts ORDER BY last_accessed DESC"
        )?;
        
        let context_ids = stmt.query_map([], |row| {
            Ok(row.get::<_, String>(0)?)
        })?;
        
        let mut handles = Vec::new();
        for id_result in context_ids {
            let id = id_result?;
            if let Some(handle) = self.get_context_handle(&id).await? {
                handles.push(handle);
            }
        }
        
        Ok(handles)
    }
    
    /// Search chunks by semantic tags
    pub async fn search_by_tags(&self, tags: &[String]) -> Result<Vec<ChunkInfo>> {
        let db = self.index_db.read().await;
        
        // Simple tag search (could be improved with FTS)
        let tag_filter = tags.iter()
            .map(|t| format!("semantic_tags LIKE '%{}%'", t))
            .collect::<Vec<_>>()
            .join(" OR ");
            
        let query = format!(
            "SELECT id, context_id, start_token, end_token, token_count, content_hash, semantic_tags, created_at
             FROM chunks WHERE {}",
            tag_filter
        );
        
        let mut stmt = db.prepare(&query)?;
        let chunk_rows = stmt.query_map([], |row| {
            let semantic_tags_json: String = row.get(6)?;
            let semantic_tags: Vec<String> = serde_json::from_str(&semantic_tags_json)
                .unwrap_or_default();
                
            let created_at_str: String = row.get(7)?;
            let created_at = chrono::DateTime::parse_from_rfc3339(&created_at_str)
                .unwrap_or_default()
                .with_timezone(&chrono::Utc);
            
            Ok(ChunkInfo {
                id: row.get(0)?,
                context_id: row.get(1)?,
                start_token: row.get::<_, i64>(2)? as usize,
                end_token: row.get::<_, i64>(3)? as usize,
                token_count: row.get::<_, i64>(4)? as usize,
                content_hash: row.get(5)?,
                semantic_tags,
                created_at,
            })
        })?;
        
        let mut results = Vec::new();
        for chunk_result in chunk_rows {
            results.push(chunk_result?);
        }
        
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    
    #[tokio::test]
    async fn test_token_chunking() {
        let temp_dir = tempdir().unwrap();
        let config = MemoryConfig {
            cold_storage_path: temp_dir.path().to_path_buf(),
            max_chunk_tokens: 100,
            ..Default::default()
        };
        
        let indexer = TokenAwareIndexer::new(&config).unwrap();
        
        let large_text = "This is a test. ".repeat(200);
        let chunks = indexer.chunk_data(large_text.as_bytes(), 100).await.unwrap();
        
        assert!(!chunks.is_empty());
        assert!(chunks.iter().all(|c| c.token_count <= 100));
        
        // Verify total content is preserved
        let total_content: String = chunks.iter()
            .map(|c| String::from_utf8_lossy(&c.data))
            .collect::<Vec<_>>()
            .join("");
            
        // Should contain most of the original content (with some overlap)
        assert!(total_content.len() >= large_text.len());
    }
    
    #[tokio::test]
    async fn test_semantic_tagging() {
        let temp_dir = tempdir().unwrap();
        let config = MemoryConfig {
            cold_storage_path: temp_dir.path().to_path_buf(),
            ..Default::default()
        };
        
        let indexer = TokenAwareIndexer::new(&config).unwrap();
        
        let rust_code = "fn main() { println!(\"Hello, world!\"); }";
        let tags = indexer.extract_semantic_tags(rust_code);
        
        assert!(tags.contains(&"func:main".to_string()));
        
        let todo_text = "This is a TODO: fix the bug";
        let tags = indexer.extract_semantic_tags(todo_text);
        
        assert!(tags.contains(&"todo".to_string()));
    }
}