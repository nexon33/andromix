//! Adaptive compression system for ultra-large contexts
//! 
//! Implements intelligent compression strategies based on:
//! - Content type detection (code, text, binary)
//! - Size thresholds and performance targets
//! - Access pattern analysis
//! - CPU/memory trade-offs

use anyhow::Result;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;
use tokio::time::Instant;
use zstd::{Decoder, Encoder};

use crate::storage::CompressedChunk;

/// Content type for adaptive compression
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContentType {
    Text,
    Code(String),    // Language name
    Json,
    Binary,
    Log,
    Unknown,
}

/// Compression strategy
#[derive(Debug, Clone)]
pub struct CompressionStrategy {
    pub algorithm: CompressionAlgorithm,
    pub level: i32,
    pub dictionary: Option<Vec<u8>>,
    pub content_type: ContentType,
}

/// Available compression algorithms
#[derive(Debug, Clone, PartialEq)]
pub enum CompressionAlgorithm {
    Zstd,
    Lz4,      // For speed-critical scenarios
    Deflate,  // For compatibility
    None,     // No compression
}

/// Compression metrics for adaptive tuning
#[derive(Debug, Default, Clone)]
pub struct CompressionMetrics {
    pub total_compressed: usize,
    pub total_uncompressed: usize,
    pub compression_ratio: f64,
    pub avg_compression_time_ms: f64,
    pub avg_decompression_time_ms: f64,
    pub cache_hits: usize,
}

/// Adaptive compressor that learns optimal strategies
pub struct AdaptiveCompressor {
    default_level: i32,
    strategies: Arc<RwLock<HashMap<ContentType, CompressionStrategy>>>,
    metrics: Arc<RwLock<HashMap<ContentType, CompressionMetrics>>>,
    dictionaries: Arc<RwLock<HashMap<ContentType, Vec<u8>>>>,
    learning_enabled: bool,
}

impl AdaptiveCompressor {
    /// Create new adaptive compressor
    pub fn new(default_level: i32) -> Self {
        let mut strategies = HashMap::new();
        
        // Initialize default strategies for different content types
        strategies.insert(
            ContentType::Text,
            CompressionStrategy {
                algorithm: CompressionAlgorithm::Zstd,
                level: 6,
                dictionary: None,
                content_type: ContentType::Text,
            },
        );
        
        strategies.insert(
            ContentType::Code("rust".to_string()),
            CompressionStrategy {
                algorithm: CompressionAlgorithm::Zstd,
                level: 9,  // Higher compression for code
                dictionary: None,
                content_type: ContentType::Code("rust".to_string()),
            },
        );
        
        strategies.insert(
            ContentType::Json,
            CompressionStrategy {
                algorithm: CompressionAlgorithm::Zstd,
                level: 8,  // JSON compresses well
                dictionary: None,
                content_type: ContentType::Json,
            },
        );
        
        strategies.insert(
            ContentType::Binary,
            CompressionStrategy {
                algorithm: CompressionAlgorithm::Lz4,
                level: 1,  // Fast compression for binary
                dictionary: None,
                content_type: ContentType::Binary,
            },
        );
        
        Self {
            default_level,
            strategies: Arc::new(RwLock::new(strategies)),
            metrics: Arc::new(RwLock::new(HashMap::new())),
            dictionaries: Arc::new(RwLock::new(HashMap::new())),
            learning_enabled: true,
        }
    }
    
    /// Compress chunk with adaptive strategy selection
    pub async fn compress_chunk(&self, chunk: Chunk) -> Result<CompressedChunk> {
        let start_time = Instant::now();
        
        // Detect content type
        let content_type = self.detect_content_type(&chunk.data);
        
        // Get or create compression strategy
        let strategy = self.get_strategy_for_content(&content_type);
        
        // Perform compression
        let compressed_data = match strategy.algorithm {
            CompressionAlgorithm::Zstd => {
                self.compress_zstd(&chunk.data, strategy.level, strategy.dictionary.as_ref())?
            }
            CompressionAlgorithm::Lz4 => {
                self.compress_lz4(&chunk.data)?
            }
            CompressionAlgorithm::Deflate => {
                self.compress_deflate(&chunk.data, strategy.level)?
            }
            CompressionAlgorithm::None => chunk.data.clone(),
        };
        
        let compression_time = start_time.elapsed();
        
        // Calculate checksum
        let checksum = self.calculate_checksum(&chunk.data);
        
        // Decide if compression was beneficial
        let use_compressed = compressed_data.len() < chunk.data.len() * 95 / 100; // At least 5% savings
        
        let (final_data, is_compressed) = if use_compressed {
            (compressed_data, true)
        } else {
            (chunk.data.clone(), false)
        };
        
        // Update metrics for learning
        if self.learning_enabled {
            self.update_compression_metrics(
                &content_type,
                chunk.data.len(),
                final_data.len(),
                compression_time,
                is_compressed,
            ).await;
        }
        
        Ok(CompressedChunk {
            data: final_data,
            compressed: is_compressed,
            uncompressed_size: chunk.data.len(),
            checksum,
        })
    }
    
    /// Decompress chunk
    pub async fn decompress_chunk(&self, chunk: &CompressedChunk) -> Result<Vec<u8>> {
        if !chunk.compressed {
            return Ok(chunk.data.clone());
        }
        
        let start_time = Instant::now();
        
        // Detect original content type (stored in metadata or inferred)
        let content_type = self.detect_content_type(&chunk.data);
        let strategy = self.get_strategy_for_content(&content_type);
        
        // Decompress based on algorithm used
        let decompressed = match strategy.algorithm {
            CompressionAlgorithm::Zstd => {
                self.decompress_zstd(&chunk.data, strategy.dictionary.as_ref())?
            }
            CompressionAlgorithm::Lz4 => {
                self.decompress_lz4(&chunk.data)?
            }
            CompressionAlgorithm::Deflate => {
                self.decompress_deflate(&chunk.data)?
            }
            CompressionAlgorithm::None => chunk.data.clone(),
        };
        
        let decompression_time = start_time.elapsed();
        
        // Verify checksum
        let calculated_checksum = self.calculate_checksum(&decompressed);
        if calculated_checksum != chunk.checksum {
            return Err(anyhow::anyhow!("Checksum mismatch during decompression"));
        }
        
        // Update decompression metrics
        if self.learning_enabled {
            self.update_decompression_metrics(&content_type, decompression_time).await;
        }
        
        Ok(decompressed)
    }
    
    /// Detect content type from data
    fn detect_content_type(&self, data: &[u8]) -> ContentType {
        // Convert to string if possible
        if let Ok(text) = std::str::from_utf8(data) {
            // Check for JSON
            if text.trim_start().starts_with('{') || text.trim_start().starts_with('[') {
                if serde_json::from_str::<serde_json::Value>(text.trim()).is_ok() {
                    return ContentType::Json;
                }
            }
            
            // Check for code patterns
            if text.contains("fn main") || text.contains("impl ") {
                return ContentType::Code("rust".to_string());
            }
            if text.contains("function ") || text.contains("console.log") {
                return ContentType::Code("javascript".to_string());
            }
            if text.contains("def ") || text.contains("import ") {
                return ContentType::Code("python".to_string());
            }
            
            // Check for log patterns
            if text.lines().any(|line| {
                line.contains("INFO") || line.contains("ERROR") || line.contains("DEBUG")
            }) {
                return ContentType::Log;
            }
            
            // Default to text
            ContentType::Text
        } else {
            // Binary data
            ContentType::Binary
        }
    }
    
    /// Get compression strategy for content type
    fn get_strategy_for_content(&self, content_type: &ContentType) -> CompressionStrategy {
        self.strategies
            .read()
            .get(content_type)
            .cloned()
            .unwrap_or(CompressionStrategy {
                algorithm: CompressionAlgorithm::Zstd,
                level: self.default_level,
                dictionary: None,
                content_type: content_type.clone(),
            })
    }
    
    /// Compress using Zstd
    fn compress_zstd(
        &self,
        data: &[u8],
        level: i32,
        dictionary: Option<&Vec<u8>>,
    ) -> Result<Vec<u8>> {
        let mut encoder = if let Some(dict) = dictionary {
            Encoder::with_dictionary(Vec::new(), level, dict)?
        } else {
            Encoder::new(Vec::new(), level)?
        };
        
        encoder.write_all(data)?;
        Ok(encoder.finish()?)
    }
    
    /// Decompress using Zstd
    fn decompress_zstd(
        &self,
        data: &[u8],
        dictionary: Option<&Vec<u8>>,
    ) -> Result<Vec<u8>> {
        let mut decoder = if let Some(dict) = dictionary {
            Decoder::with_dictionary(data, dict)?
        } else {
            Decoder::new(data)?
        };
        
        let mut decompressed = Vec::new();
        decoder.read_to_end(&mut decompressed)?;
        Ok(decompressed)
    }
    
    /// Compress using LZ4 (placeholder - would need lz4 crate)
    fn compress_lz4(&self, data: &[u8]) -> Result<Vec<u8>> {
        // For now, use zstd with fast settings
        self.compress_zstd(data, 1, None)
    }
    
    /// Decompress using LZ4 (placeholder)
    fn decompress_lz4(&self, data: &[u8]) -> Result<Vec<u8>> {
        // For now, use zstd
        self.decompress_zstd(data, None)
    }
    
    /// Compress using Deflate (placeholder - would need flate2 crate)
    fn compress_deflate(&self, data: &[u8], _level: i32) -> Result<Vec<u8>> {
        // For now, use zstd
        self.compress_zstd(data, 6, None)
    }
    
    /// Decompress using Deflate (placeholder)
    fn decompress_deflate(&self, data: &[u8]) -> Result<Vec<u8>> {
        // For now, use zstd
        self.decompress_zstd(data, None)
    }
    
    /// Calculate Blake3 checksum
    fn calculate_checksum(&self, data: &[u8]) -> String {
        let hash = blake3::hash(data);
        hex::encode(hash.as_bytes())
    }
    
    /// Update compression metrics for learning
    async fn update_compression_metrics(
        &self,
        content_type: &ContentType,
        uncompressed_size: usize,
        compressed_size: usize,
        compression_time: tokio::time::Duration,
        was_compressed: bool,
    ) {
        let mut metrics = self.metrics.write();
        let entry = metrics.entry(content_type.clone()).or_default();
        
        entry.total_compressed += if was_compressed { compressed_size } else { uncompressed_size };
        entry.total_uncompressed += uncompressed_size;
        
        if entry.total_uncompressed > 0 {
            entry.compression_ratio = entry.total_compressed as f64 / entry.total_uncompressed as f64;
        }
        
        // Update running average
        let new_time_ms = compression_time.as_millis() as f64;
        entry.avg_compression_time_ms = 
            (entry.avg_compression_time_ms + new_time_ms) / 2.0;
    }
    
    /// Update decompression metrics
    async fn update_decompression_metrics(
        &self,
        content_type: &ContentType,
        decompression_time: tokio::time::Duration,
    ) {
        let mut metrics = self.metrics.write();
        let entry = metrics.entry(content_type.clone()).or_default();
        
        let new_time_ms = decompression_time.as_millis() as f64;
        entry.avg_decompression_time_ms = 
            (entry.avg_decompression_time_ms + new_time_ms) / 2.0;
    }
    
    /// Learn and update compression strategies based on performance
    pub async fn optimize_strategies(&self) -> Result<OptimizationReport> {
        let metrics = self.metrics.read();
        let mut strategies = self.strategies.write();
        let mut report = OptimizationReport::default();
        
        for (content_type, metric) in metrics.iter() {
            let current_strategy = strategies.get(content_type);
            
            // Analyze performance
            if metric.compression_ratio > 0.95 {
                // Poor compression, maybe switch to faster algorithm
                if let Some(strategy) = strategies.get_mut(content_type) {
                    if strategy.algorithm == CompressionAlgorithm::Zstd && strategy.level > 3 {
                        strategy.level = 3;  // Use faster compression
                        report.strategies_updated += 1;
                        
                        tracing::info!(
                            "Optimized compression for {:?}: reduced level to {} (poor ratio: {:.3})",
                            content_type, strategy.level, metric.compression_ratio
                        );
                    }
                }
            } else if metric.compression_ratio < 0.5 && metric.avg_compression_time_ms < 100.0 {
                // Good compression and fast, maybe increase level
                if let Some(strategy) = strategies.get_mut(content_type) {
                    if strategy.algorithm == CompressionAlgorithm::Zstd && strategy.level < 15 {
                        strategy.level += 1;
                        report.strategies_updated += 1;
                        
                        tracing::info!(
                            "Optimized compression for {:?}: increased level to {} (good ratio: {:.3})",
                            content_type, strategy.level, metric.compression_ratio
                        );
                    }
                }
            }
        }
        
        Ok(report)
    }
    
    /// Train compression dictionaries for specific content types
    pub async fn train_dictionaries(&self, training_data: Vec<(ContentType, Vec<u8>)>) -> Result<()> {
        let mut dictionaries = self.dictionaries.write();
        let mut strategies = self.strategies.write();
        
        // Group training data by content type
        let mut grouped_data: HashMap<ContentType, Vec<Vec<u8>>> = HashMap::new();
        for (content_type, data) in training_data {
            grouped_data.entry(content_type).or_default().push(data);
        }
        
        // Train dictionary for each content type with sufficient data
        for (content_type, data_samples) in grouped_data {
            if data_samples.len() >= 10 && data_samples.iter().map(|d| d.len()).sum::<usize>() >= 100_000 {
                // Combine samples for training
                let combined_data: Vec<u8> = data_samples.into_iter().flatten().collect();
                
                // Train Zstd dictionary (placeholder - would use zstd::dict::train)
                let dictionary = self.train_zstd_dictionary(&combined_data)?;
                
                // Store dictionary
                dictionaries.insert(content_type.clone(), dictionary.clone());
                
                // Update strategy to use dictionary
                if let Some(strategy) = strategies.get_mut(&content_type) {
                    strategy.dictionary = Some(dictionary);
                }
                
                tracing::info!(
                    "Trained compression dictionary for {:?} ({} bytes)",
                    content_type,
                    combined_data.len()
                );
            }
        }
        
        Ok(())
    }
    
    /// Train Zstd dictionary (simplified implementation)
    fn train_zstd_dictionary(&self, data: &[u8]) -> Result<Vec<u8>> {
        // This is a placeholder - real implementation would use zstd::dict::train
        // For now, just return a subset of the data as a simple dictionary
        let dict_size = (data.len() / 100).min(64 * 1024).max(1024); // 1% of data, 1KB-64KB
        Ok(data[..dict_size].to_vec())
    }
    
    /// Get compression metrics
    pub fn get_metrics(&self) -> HashMap<ContentType, CompressionMetrics> {
        self.metrics.read().clone()
    }
    
    /// Reset learning data
    pub fn reset_learning_data(&self) {
        self.metrics.write().clear();
        tracing::info!("Reset compression learning data");
    }
}

/// Input chunk for compression
pub struct Chunk {
    pub data: Vec<u8>,
    pub metadata: Option<ChunkMetadata>,
}

/// Chunk metadata for better compression decisions
#[derive(Debug, Clone)]
pub struct ChunkMetadata {
    pub content_type: Option<ContentType>,
    pub source_language: Option<String>,
    pub access_frequency: u32,
    pub last_modified: chrono::DateTime<chrono::Utc>,
}

/// Optimization report
#[derive(Debug, Default)]
pub struct OptimizationReport {
    pub strategies_updated: usize,
    pub dictionaries_trained: usize,
    pub performance_improvement: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[tokio::test]
    async fn test_adaptive_compression() {
        let compressor = AdaptiveCompressor::new(6);
        
        // Test text compression
        let text_data = "Hello world! ".repeat(1000);
        let text_chunk = Chunk {
            data: text_data.as_bytes().to_vec(),
            metadata: None,
        };
        
        let compressed = compressor.compress_chunk(text_chunk).await.unwrap();
        assert!(compressed.compressed);
        assert!(compressed.data.len() < text_data.len());
        
        // Test decompression
        let decompressed = compressor.decompress_chunk(&compressed).await.unwrap();
        assert_eq!(decompressed, text_data.as_bytes());
    }
    
    #[tokio::test]
    async fn test_content_type_detection() {
        let compressor = AdaptiveCompressor::new(6);
        
        // JSON detection
        let json_data = r#"{"name": "test", "value": 42}"#;
        let content_type = compressor.detect_content_type(json_data.as_bytes());
        assert_eq!(content_type, ContentType::Json);
        
        // Rust code detection  
        let rust_data = "fn main() { println!(\"Hello, world!\"); }";
        let content_type = compressor.detect_content_type(rust_data.as_bytes());
        assert_eq!(content_type, ContentType::Code("rust".to_string()));
    }
    
    #[tokio::test]
    async fn test_optimization() {
        let compressor = AdaptiveCompressor::new(6);
        
        // Simulate some compression operations
        for i in 0..100 {
            let data = format!("Test data iteration {}", i).repeat(100);
            let chunk = Chunk {
                data: data.as_bytes().to_vec(),
                metadata: None,
            };
            
            let _compressed = compressor.compress_chunk(chunk).await.unwrap();
        }
        
        // Run optimization
        let report = compressor.optimize_strategies().await.unwrap();
        println!("Optimization report: {:?}", report);
    }
}

// Add missing dependency
use hex;