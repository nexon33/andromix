//! Multi-tier storage system for ultra-large contexts
//! 
//! Implements a sophisticated storage hierarchy:
//! - Hot tier: In-memory for frequently accessed data
//! - Warm tier: Memory-mapped files for recent data  
//! - Cold tier: Compressed files for older data
//! - Archive tier: Maximum compression for long-term storage

use anyhow::Result;
use dashmap::DashMap;
use memmap2::{Mmap, MmapOptions};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::Mutex;
use zstd::{Decoder, Encoder};

use crate::{ChunkHandle, ContextHandle, MemoryConfig, StorageTier, types::*};

/// Multi-tier storage manager
pub struct MultiTierStorage {
    config: MemoryConfig,
    
    // Hot tier - in-memory cache
    hot_cache: Arc<DashMap<String, Vec<u8>>>,
    hot_usage: AtomicU64,
    
    // Warm tier - memory-mapped files
    warm_mmaps: Arc<DashMap<String, Arc<Mmap>>>,
    warm_usage: AtomicU64,
    
    // Cold tier - compressed files
    cold_storage_path: PathBuf,
    cold_usage: AtomicU64,
    
    // Archive tier - maximum compression
    archive_path: PathBuf,
    
    // Chunk location index
    chunk_index: Arc<DashMap<String, ChunkLocation>>,
    
    // Background compaction
    compaction_handle: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

#[derive(Debug, Clone)]
struct ChunkLocation {
    tier: StorageTier,
    file_path: Option<PathBuf>,
    offset: u64,
    size: usize,
    compressed: bool,
}

/// Storage metrics
#[derive(Debug, Default)]
pub struct StorageMetrics {
    pub hot_tier_bytes: u64,
    pub warm_tier_bytes: u64, 
    pub cold_tier_bytes: u64,
    pub archive_tier_bytes: u64,
    pub total_chunks: usize,
    pub hot_hits: u64,
    pub warm_hits: u64,
    pub cold_hits: u64,
    pub archive_hits: u64,
}

impl MultiTierStorage {
    /// Create new multi-tier storage
    pub async fn new(config: &MemoryConfig) -> Result<Self> {
        let cold_storage_path = config.cold_storage_path.clone();
        let archive_path = cold_storage_path.join("archive");
        
        // Create storage directories
        tokio::fs::create_dir_all(&cold_storage_path).await?;
        tokio::fs::create_dir_all(&archive_path).await?;
        
        let storage = Self {
            config: config.clone(),
            hot_cache: Arc::new(DashMap::new()),
            hot_usage: AtomicU64::new(0),
            warm_mmaps: Arc::new(DashMap::new()),
            warm_usage: AtomicU64::new(0),
            cold_storage_path,
            cold_usage: AtomicU64::new(0),
            archive_path,
            chunk_index: Arc::new(DashMap::new()),
            compaction_handle: Mutex::new(None),
        };
        
        // Start background compaction task
        storage.start_background_compaction().await;
        
        Ok(storage)
    }
    
    /// Store chunks with intelligent tier placement
    pub async fn store_chunks(
        &self,
        context_id: &str,
        chunks: Vec<CompressedChunk>,
    ) -> Result<Vec<ChunkHandle>> {
        let mut handles = Vec::new();
        
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let chunk_id = format!("{}_{:04}", context_id, idx);
            
            // Decide tier based on chunk size and system load
            let tier = self.decide_storage_tier(&chunk).await;
            
            let handle = match tier {
                StorageTier::Hot => self.store_hot(&chunk_id, chunk).await?,
                StorageTier::Warm => self.store_warm(&chunk_id, chunk).await?,
                StorageTier::Cold => self.store_cold(&chunk_id, chunk).await?,
                StorageTier::Archive => self.store_archive(&chunk_id, chunk).await?,
            };
            
            handles.push(handle);
        }
        
        Ok(handles)
    }
    
    /// Retrieve chunk data
    pub async fn retrieve_chunk(&self, chunk_id: &str) -> Result<Vec<u8>> {
        let location = self.chunk_index
            .get(chunk_id)
            .ok_or_else(|| anyhow::anyhow!("Chunk not found: {}", chunk_id))?
            .clone();
        
        match location.tier {
            StorageTier::Hot => self.retrieve_hot(chunk_id).await,
            StorageTier::Warm => self.retrieve_warm(chunk_id, &location).await,
            StorageTier::Cold => self.retrieve_cold(chunk_id, &location).await,
            StorageTier::Archive => self.retrieve_archive(chunk_id, &location).await,
        }
    }
    
    /// Store in hot tier (memory)
    async fn store_hot(&self, chunk_id: &str, chunk: CompressedChunk) -> Result<ChunkHandle> {
        let data_size = chunk.data.len();
        
        // Check if we have space in hot tier
        let current_usage = self.hot_usage.load(Ordering::Relaxed);
        if current_usage + data_size as u64 > self.config.hot_cache_size as u64 {
            // Evict to warm tier
            self.evict_from_hot().await?;
        }
        
        self.hot_cache.insert(chunk_id.to_string(), chunk.data.clone());
        self.hot_usage.fetch_add(data_size as u64, Ordering::Relaxed);
        
        let location = ChunkLocation {
            tier: StorageTier::Hot,
            file_path: None,
            offset: 0,
            size: data_size,
            compressed: chunk.compressed,
        };
        
        self.chunk_index.insert(chunk_id.to_string(), location);
        
        Ok(ChunkHandle {
            id: chunk_id.to_string(),
            compressed_size: if chunk.compressed { data_size } else { 0 },
            uncompressed_size: chunk.uncompressed_size,
            tier: StorageTier::Hot,
            checksum: chunk.checksum,
        })
    }
    
    /// Store in warm tier (memory-mapped)
    async fn store_warm(&self, chunk_id: &str, chunk: CompressedChunk) -> Result<ChunkHandle> {
        let file_path = self.cold_storage_path.join(format!("{}.warm", chunk_id));
        
        // Write data to file
        let mut file = tokio::fs::File::create(&file_path).await?;
        file.write_all(&chunk.data).await?;
        file.sync_all().await?;
        drop(file);
        
        // Memory map the file
        let file = File::open(&file_path)?;
        let mmap = unsafe { MmapOptions::new().map(&file)? };
        let mmap_size = mmap.len();
        
        self.warm_mmaps.insert(chunk_id.to_string(), Arc::new(mmap));
        self.warm_usage.fetch_add(mmap_size as u64, Ordering::Relaxed);
        
        let location = ChunkLocation {
            tier: StorageTier::Warm,
            file_path: Some(file_path),
            offset: 0,
            size: chunk.data.len(),
            compressed: chunk.compressed,
        };
        
        self.chunk_index.insert(chunk_id.to_string(), location);
        
        Ok(ChunkHandle {
            id: chunk_id.to_string(),
            compressed_size: if chunk.compressed { chunk.data.len() } else { 0 },
            uncompressed_size: chunk.uncompressed_size,
            tier: StorageTier::Warm,
            checksum: chunk.checksum,
        })
    }
    
    /// Store in cold tier (compressed files)
    async fn store_cold(&self, chunk_id: &str, chunk: CompressedChunk) -> Result<ChunkHandle> {
        let file_path = self.cold_storage_path.join(format!("{}.cold", chunk_id));
        
        // Apply additional compression if not already compressed
        let final_data = if chunk.compressed {
            chunk.data
        } else {
            self.compress_data(&chunk.data, 6)?  // Medium compression for cold tier
        };
        
        tokio::fs::write(&file_path, &final_data).await?;
        self.cold_usage.fetch_add(final_data.len() as u64, Ordering::Relaxed);
        
        let location = ChunkLocation {
            tier: StorageTier::Cold,
            file_path: Some(file_path),
            offset: 0,
            size: final_data.len(),
            compressed: true,
        };
        
        self.chunk_index.insert(chunk_id.to_string(), location);
        
        Ok(ChunkHandle {
            id: chunk_id.to_string(),
            compressed_size: final_data.len(),
            uncompressed_size: chunk.uncompressed_size,
            tier: StorageTier::Cold,
            checksum: chunk.checksum,
        })
    }
    
    /// Store in archive tier (maximum compression)
    async fn store_archive(&self, chunk_id: &str, chunk: CompressedChunk) -> Result<ChunkHandle> {
        let file_path = self.archive_path.join(format!("{}.archive", chunk_id));
        
        // Apply maximum compression
        let compressed_data = self.compress_data(&chunk.data, 22)?;  // Maximum compression
        
        tokio::fs::write(&file_path, &compressed_data).await?;
        
        let location = ChunkLocation {
            tier: StorageTier::Archive,
            file_path: Some(file_path),
            offset: 0,
            size: compressed_data.len(),
            compressed: true,
        };
        
        self.chunk_index.insert(chunk_id.to_string(), location);
        
        Ok(ChunkHandle {
            id: chunk_id.to_string(),
            compressed_size: compressed_data.len(),
            uncompressed_size: chunk.uncompressed_size,
            tier: StorageTier::Archive,
            checksum: chunk.checksum,
        })
    }
    
    /// Retrieve from hot tier
    async fn retrieve_hot(&self, chunk_id: &str) -> Result<Vec<u8>> {
        self.hot_cache
            .get(chunk_id)
            .map(|entry| entry.value().clone())
            .ok_or_else(|| anyhow::anyhow!("Chunk not in hot cache: {}", chunk_id))
    }
    
    /// Retrieve from warm tier
    async fn retrieve_warm(&self, chunk_id: &str, location: &ChunkLocation) -> Result<Vec<u8>> {
        if let Some(mmap) = self.warm_mmaps.get(chunk_id) {
            Ok(mmap.as_ref().to_vec())
        } else {
            // File not memory-mapped, read directly
            let file_path = location.file_path.as_ref()
                .ok_or_else(|| anyhow::anyhow!("No file path for warm chunk"))?;
            let data = tokio::fs::read(file_path).await?;
            
            // Try to memory map for future access
            if let Ok(file) = File::open(file_path) {
                if let Ok(mmap) = unsafe { MmapOptions::new().map(&file) } {
                    self.warm_mmaps.insert(chunk_id.to_string(), Arc::new(mmap));
                }
            }
            
            Ok(data)
        }
    }
    
    /// Retrieve from cold tier
    async fn retrieve_cold(&self, _chunk_id: &str, location: &ChunkLocation) -> Result<Vec<u8>> {
        let file_path = location.file_path.as_ref()
            .ok_or_else(|| anyhow::anyhow!("No file path for cold chunk"))?;
            
        let compressed_data = tokio::fs::read(file_path).await?;
        
        if location.compressed {
            self.decompress_data(&compressed_data)
        } else {
            Ok(compressed_data)
        }
    }
    
    /// Retrieve from archive tier
    async fn retrieve_archive(&self, _chunk_id: &str, location: &ChunkLocation) -> Result<Vec<u8>> {
        let file_path = location.file_path.as_ref()
            .ok_or_else(|| anyhow::anyhow!("No file path for archive chunk"))?;
            
        let compressed_data = tokio::fs::read(file_path).await?;
        self.decompress_data(&compressed_data)
    }
    
    /// Decide which tier to store a chunk in
    async fn decide_storage_tier(&self, chunk: &CompressedChunk) -> StorageTier {
        let hot_usage = self.hot_usage.load(Ordering::Relaxed);
        let warm_usage = self.warm_usage.load(Ordering::Relaxed);
        
        // Small chunks go to hot tier if there's space
        if chunk.data.len() < 64 * 1024 && 
           hot_usage + (chunk.data.len() as u64) < self.config.hot_cache_size as u64 {
            return StorageTier::Hot;
        }
        
        // Medium chunks go to warm tier if there's space
        if chunk.data.len() < 1024 * 1024 && 
           warm_usage + (chunk.data.len() as u64) < self.config.warm_cache_size as u64 {
            return StorageTier::Warm;
        }
        
        // Large chunks go directly to cold tier
        StorageTier::Cold
    }
    
    /// Evict data from hot tier to make space
    async fn evict_from_hot(&self) -> Result<()> {
        // Simple LRU-like eviction - remove some entries
        // In a real implementation, this would be more sophisticated
        let entries_to_remove: Vec<_> = self.hot_cache.iter()
            .take(self.hot_cache.len() / 4)  // Remove 25% of entries
            .map(|entry| entry.key().clone())
            .collect();
            
        for key in entries_to_remove {
            if let Some((_, data)) = self.hot_cache.remove(&key) {
                self.hot_usage.fetch_sub(data.len() as u64, Ordering::Relaxed);
                
                // Move to warm tier
                // Implementation would create CompressedChunk and store in warm tier
                tracing::debug!("Evicted chunk from hot to warm: {}", key);
            }
        }
        
        Ok(())
    }
    
    /// Compress data using zstd
    fn compress_data(&self, data: &[u8], level: i32) -> Result<Vec<u8>> {
        let mut encoder = Encoder::new(Vec::new(), level)?;
        encoder.write_all(data)?;
        Ok(encoder.finish()?)
    }
    
    /// Decompress data using zstd
    fn decompress_data(&self, data: &[u8]) -> Result<Vec<u8>> {
        let mut decoder = Decoder::new(data)?;
        let mut decompressed = Vec::new();
        decoder.read_to_end(&mut decompressed)?;
        Ok(decompressed)
    }
    
    /// Start background compaction task
    async fn start_background_compaction(&self) {
        let hot_cache = Arc::clone(&self.hot_cache);
        let warm_mmaps = Arc::clone(&self.warm_mmaps);
        let chunk_index = Arc::clone(&self.chunk_index);
        
        let handle = tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(300)); // 5 minutes
            
            loop {
                interval.tick().await;
                
                // Compact and cleanup old entries
                // Implementation would analyze access patterns and move data between tiers
                tracing::debug!("Running background compaction");
                
                // Example: Remove unused warm mappings
                let unused_keys: Vec<_> = warm_mmaps.iter()
                    .filter(|entry| Arc::strong_count(entry.value()) == 1)
                    .map(|entry| entry.key().clone())
                    .collect();
                    
                for key in unused_keys {
                    warm_mmaps.remove(&key);
                    tracing::debug!("Removed unused warm mapping: {}", key);
                }
            }
        });
        
        *self.compaction_handle.lock().await = Some(handle);
    }
    
    /// Recompress context with higher compression level
    pub async fn recompress_context(
        &self,
        context_handle: &ContextHandle,
        new_compression_level: i32,
    ) -> Result<RecompressionResult> {
        let mut bytes_saved = 0;
        
        for chunk_handle in &context_handle.chunk_handles {
            if let Some(location) = self.chunk_index.get(&chunk_handle.id) {
                if location.tier == StorageTier::Cold || location.tier == StorageTier::Archive {
                    // Retrieve, recompress, and store back
                    let data = self.retrieve_chunk(&chunk_handle.id).await?;
                    let old_size = location.size;
                    
                    let new_compressed = self.compress_data(&data, new_compression_level)?;
                    
                    if new_compressed.len() < old_size {
                        // Store recompressed version
                        let file_path = location.file_path.as_ref().unwrap();
                        tokio::fs::write(file_path, &new_compressed).await?;
                        
                        bytes_saved += old_size - new_compressed.len();
                        
                        // Update index
                        self.chunk_index.alter(&chunk_handle.id, |_, mut loc| {
                            loc.size = new_compressed.len();
                            loc
                        });
                    }
                }
            }
        }
        
        Ok(RecompressionResult { bytes_saved })
    }
    
    /// Archive context to maximum compression
    pub async fn archive_context(&self, context_handle: &ContextHandle) -> Result<()> {
        for chunk_handle in &context_handle.chunk_handles {
            if let Some(mut location) = self.chunk_index.get_mut(&chunk_handle.id) {
                if location.tier != StorageTier::Archive {
                    // Move to archive tier
                    let data = self.retrieve_chunk(&chunk_handle.id).await?;
                    
                    let compressed_chunk = CompressedChunk {
                        data,
                        compressed: false,
                        uncompressed_size: chunk_handle.uncompressed_size,
                        checksum: chunk_handle.checksum.clone(),
                    };
                    
                    let _new_handle = self.store_archive(&chunk_handle.id, compressed_chunk).await?;
                    
                    // Remove from old tier
                    if let Some(old_path) = &location.file_path {
                        let _ = tokio::fs::remove_file(old_path).await;
                    }
                    
                    location.tier = StorageTier::Archive;
                }
            }
        }
        
        Ok(())
    }
    
    /// Cleanup and defragment storage
    pub async fn cleanup_and_defragment(&self) -> Result<CleanupResult> {
        let mut bytes_freed = 0;
        
        // Remove orphaned files
        let mut entries = tokio::fs::read_dir(&self.cold_storage_path).await?;
        while let Some(entry) = entries.next_entry().await? {
            let file_name = entry.file_name();
            let file_name_str = file_name.to_string_lossy();
            
            // Extract chunk ID from filename
            if let Some(chunk_id) = file_name_str.split('.').next() {
                if !self.chunk_index.contains_key(chunk_id) {
                    // Orphaned file
                    let file_size = entry.metadata().await?.len();
                    tokio::fs::remove_file(entry.path()).await?;
                    bytes_freed += file_size as usize;
                    
                    tracing::debug!("Removed orphaned file: {:?}", entry.path());
                }
            }
        }
        
        Ok(CleanupResult { bytes_freed })
    }
    
    /// Get storage metrics
    pub async fn get_metrics(&self) -> StorageMetrics {
        StorageMetrics {
            hot_tier_bytes: self.hot_usage.load(Ordering::Relaxed),
            warm_tier_bytes: self.warm_usage.load(Ordering::Relaxed),
            cold_tier_bytes: self.cold_usage.load(Ordering::Relaxed),
            archive_tier_bytes: 0, // Would need to calculate
            total_chunks: self.chunk_index.len(),
            hot_hits: 0,   // Would need to track
            warm_hits: 0,  // Would need to track
            cold_hits: 0,  // Would need to track
            archive_hits: 0, // Would need to track
        }
    }
    
    /// Shutdown storage system
    pub async fn shutdown(&self) -> Result<()> {
        // Stop background task
        if let Some(handle) = self.compaction_handle.lock().await.take() {
            handle.abort();
        }
        
        // Clear caches
        self.hot_cache.clear();
        self.warm_mmaps.clear();
        
        tracing::info!("Multi-tier storage shutdown complete");
        Ok(())
    }
}

/// Compressed chunk data
pub struct CompressedChunk {
    pub data: Vec<u8>,
    pub compressed: bool,
    pub uncompressed_size: usize,
    pub checksum: String,
}

/// Result of recompression operation
pub struct RecompressionResult {
    pub bytes_saved: usize,
}

/// Result of cleanup operation  
pub struct CleanupResult {
    pub bytes_freed: usize,
}