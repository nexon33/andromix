//! Streaming access for ultra-large contexts
//! 
//! Provides efficient streaming read/write access to massive contexts
//! with intelligent prefetching and caching.

use anyhow::Result;
use futures::stream::{Stream, StreamExt};
use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::sync::{mpsc, Mutex};

use crate::{
    storage::{MultiTierStorage, CompressedChunk},
    cache::HierarchicalCache,
    compression::AdaptiveCompressor,
    ContextHandle,
};

/// Streaming context reader with intelligent prefetching
pub struct ContextStream {
    handle: ContextHandle,
    current_chunk_idx: usize,
    storage: Arc<MultiTierStorage>,
    cache: Arc<HierarchicalCache>,
    compressor: Arc<AdaptiveCompressor>,
    prefetch_distance: usize,
    
    // Prefetch queue
    prefetch_queue: Arc<Mutex<VecDeque<Vec<u8>>>>,
    prefetch_handle: Option<tokio::task::JoinHandle<()>>,
    
    // For async iteration
    chunk_receiver: Option<mpsc::Receiver<Result<Vec<u8>>>>,
    chunk_sender: Option<mpsc::Sender<Result<Vec<u8>>>>,
}

impl ContextStream {
    /// Create new context stream
    pub async fn new(
        handle: ContextHandle,
        storage: Arc<MultiTierStorage>,
        cache: Arc<HierarchicalCache>,
        compressor: Arc<AdaptiveCompressor>,
        prefetch_distance: usize,
    ) -> Result<Self> {
        let prefetch_queue = Arc::new(Mutex::new(VecDeque::new()));
        
        // Start prefetching first few chunks
        let prefetch_handle = Self::start_prefetching(
            handle.clone(),
            Arc::clone(&storage),
            Arc::clone(&cache),
            Arc::clone(&compressor),
            Arc::clone(&prefetch_queue),
            prefetch_distance,
        ).await;
        
        let (chunk_sender, chunk_receiver) = mpsc::channel(prefetch_distance * 2);
        
        Ok(Self {
            handle,
            current_chunk_idx: 0,
            storage,
            cache,
            compressor,
            prefetch_distance,
            prefetch_queue,
            prefetch_handle: Some(prefetch_handle),
            chunk_receiver: Some(chunk_receiver),
            chunk_sender: Some(chunk_sender),
        })
    }
    
    /// Start background prefetching
    async fn start_prefetching(
        handle: ContextHandle,
        storage: Arc<MultiTierStorage>,
        cache: Arc<HierarchicalCache>,
        compressor: Arc<AdaptiveCompressor>,
        prefetch_queue: Arc<Mutex<VecDeque<Vec<u8>>>>,
        prefetch_distance: usize,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut prefetched_up_to = 0;
            
            loop {
                // Check how much we need to prefetch
                let queue_size = prefetch_queue.lock().await.len();
                
                if queue_size < prefetch_distance && prefetched_up_to < handle.chunk_handles.len() {
                    // Prefetch next chunk
                    if let Some(chunk_handle) = handle.chunk_handles.get(prefetched_up_to) {
                        match Self::fetch_chunk(
                            &chunk_handle.id,
                            &storage,
                            &cache,
                            &compressor,
                        ).await {
                            Ok(data) => {
                                prefetch_queue.lock().await.push_back(data);
                                prefetched_up_to += 1;
                                
                                tracing::trace!("Prefetched chunk {} of {}", 
                                              prefetched_up_to, handle.chunk_handles.len());
                            }
                            Err(e) => {
                                tracing::warn!("Failed to prefetch chunk {}: {}", chunk_handle.id, e);
                                break;
                            }
                        }
                    }
                } else {
                    // Wait before checking again
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                
                // Exit if we've prefetched everything
                if prefetched_up_to >= handle.chunk_handles.len() {
                    break;
                }
            }
            
            tracing::debug!("Prefetching complete");
        })
    }
    
    /// Fetch a single chunk
    async fn fetch_chunk(
        chunk_id: &str,
        storage: &MultiTierStorage,
        cache: &HierarchicalCache,
        compressor: &AdaptiveCompressor,
    ) -> Result<Vec<u8>> {
        // Try cache first
        if let Some(cached_data) = cache.get(chunk_id).await? {
            return Ok(cached_data);
        }
        
        // Fetch from storage
        let compressed_data = storage.retrieve_chunk(chunk_id).await?;
        
        // Decompress if needed (assuming storage returns CompressedChunk info somehow)
        // For now, assume we need to decompress
        let decompressed = compressor.decompress_chunk(&CompressedChunk {
            data: compressed_data.clone(),
            compressed: true,
            uncompressed_size: compressed_data.len() * 3, // Estimate
            checksum: blake3::hash(&compressed_data).to_hex().as_str().to_string(),
        }).await?;
        
        // Cache the result
        cache.put(chunk_id, &decompressed).await?;
        
        Ok(decompressed)
    }
    
    /// Get the next chunk
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>> {
        if self.current_chunk_idx >= self.handle.chunk_handles.len() {
            return Ok(None);
        }
        
        // Try to get from prefetch queue first
        let chunk_data = if let Some(data) = self.prefetch_queue.lock().await.pop_front() {
            data
        } else {
            // Fallback to direct fetch
            let chunk_handle = &self.handle.chunk_handles[self.current_chunk_idx];
            Self::fetch_chunk(
                &chunk_handle.id,
                &self.storage,
                &self.cache,
                &self.compressor,
            ).await?
        };
        
        self.current_chunk_idx += 1;
        
        Ok(Some(chunk_data))
    }
    
    /// Seek to a specific token position
    pub async fn seek_to_token(&mut self, target_token: usize) -> Result<()> {
        // Find which chunk contains this token
        let mut cumulative_tokens = 0;
        
        for (idx, chunk_handle) in self.handle.chunk_handles.iter().enumerate() {
            // Estimate tokens per chunk
            let chunk_tokens = chunk_handle.uncompressed_size / 4; // Rough estimate
            
            if cumulative_tokens + chunk_tokens > target_token {
                // Found the chunk
                self.current_chunk_idx = idx;
                
                // Clear prefetch queue and restart
                self.prefetch_queue.lock().await.clear();
                
                if let Some(handle) = self.prefetch_handle.take() {
                    handle.abort();
                }
                
                self.prefetch_handle = Some(Self::start_prefetching(
                    self.handle.clone(),
                    Arc::clone(&self.storage),
                    Arc::clone(&self.cache),
                    Arc::clone(&self.compressor),
                    Arc::clone(&self.prefetch_queue),
                    self.prefetch_distance,
                ).await);
                
                return Ok(());
            }
            
            cumulative_tokens += chunk_tokens;
        }
        
        Err(anyhow::anyhow!("Token position {} beyond context", target_token))
    }
    
    /// Get current position info
    pub fn current_position(&self) -> StreamPosition {
        StreamPosition {
            chunk_index: self.current_chunk_idx,
            total_chunks: self.handle.chunk_handles.len(),
            estimated_token_position: self.current_chunk_idx * 8192, // Rough estimate
            total_tokens: self.handle.total_tokens,
        }
    }
    
    /// Read a specific range of chunks
    pub async fn read_range(&mut self, start_chunk: usize, end_chunk: usize) -> Result<Vec<u8>> {
        if start_chunk >= self.handle.chunk_handles.len() || end_chunk > self.handle.chunk_handles.len() {
            return Err(anyhow::anyhow!("Chunk range out of bounds"));
        }
        
        let mut result = Vec::new();
        
        for idx in start_chunk..end_chunk {
            let chunk_handle = &self.handle.chunk_handles[idx];
            let chunk_data = Self::fetch_chunk(
                &chunk_handle.id,
                &self.storage,
                &self.cache,
                &self.compressor,
            ).await?;
            
            result.extend(chunk_data);
        }
        
        Ok(result)
    }
    
    /// Get streaming statistics
    pub async fn get_stats(&self) -> StreamStats {
        let queue_size = self.prefetch_queue.lock().await.len();
        
        StreamStats {
            current_chunk: self.current_chunk_idx,
            total_chunks: self.handle.chunk_handles.len(),
            prefetch_queue_size: queue_size,
            prefetch_distance: self.prefetch_distance,
            completion_percentage: if self.handle.chunk_handles.is_empty() {
                100.0
            } else {
                (self.current_chunk_idx as f64 / self.handle.chunk_handles.len() as f64) * 100.0
            },
        }
    }
    
    /// Create async iterator
    pub fn into_async_iter(mut self) -> ContextStreamIterator {
        let (sender, receiver) = mpsc::channel(self.prefetch_distance);
        
        // Spawn task to feed the iterator
        let handle = tokio::spawn(async move {
            while let Ok(Some(chunk)) = self.next_chunk().await {
                if sender.send(Ok(chunk)).await.is_err() {
                    break; // Receiver dropped
                }
            }
        });
        
        ContextStreamIterator {
            receiver,
            _handle: handle,
        }
    }
}

impl Drop for ContextStream {
    fn drop(&mut self) {
        if let Some(handle) = self.prefetch_handle.take() {
            handle.abort();
        }
    }
}

/// Stream position information
#[derive(Debug, Clone)]
pub struct StreamPosition {
    pub chunk_index: usize,
    pub total_chunks: usize,
    pub estimated_token_position: usize,
    pub total_tokens: usize,
}

/// Stream statistics
#[derive(Debug)]
pub struct StreamStats {
    pub current_chunk: usize,
    pub total_chunks: usize,
    pub prefetch_queue_size: usize,
    pub prefetch_distance: usize,
    pub completion_percentage: f64,
}

/// Async iterator for context stream
pub struct ContextStreamIterator {
    receiver: mpsc::Receiver<Result<Vec<u8>>>,
    _handle: tokio::task::JoinHandle<()>,
}

impl Stream for ContextStreamIterator {
    type Item = Result<Vec<u8>>;
    
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.receiver.poll_recv(cx)
    }
}

/// Streaming writer for building ultra-large contexts
pub struct ContextStreamWriter {
    context_id: String,
    storage: Arc<MultiTierStorage>,
    compressor: Arc<AdaptiveCompressor>,
    current_chunk: Vec<u8>,
    chunk_size_limit: usize,
    chunks_written: usize,
    total_bytes_written: usize,
}

impl ContextStreamWriter {
    /// Create new streaming writer
    pub fn new(
        context_id: String,
        storage: Arc<MultiTierStorage>,
        compressor: Arc<AdaptiveCompressor>,
        chunk_size_limit: usize,
    ) -> Self {
        Self {
            context_id,
            storage,
            compressor,
            current_chunk: Vec::new(),
            chunk_size_limit,
            chunks_written: 0,
            total_bytes_written: 0,
        }
    }
    
    /// Write data to the stream
    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        let mut remaining = data;
        
        while !remaining.is_empty() {
            let space_left = self.chunk_size_limit - self.current_chunk.len();
            let to_write = remaining.len().min(space_left);
            
            self.current_chunk.extend_from_slice(&remaining[..to_write]);
            remaining = &remaining[to_write..];
            
            // Flush chunk if full
            if self.current_chunk.len() >= self.chunk_size_limit {
                self.flush_chunk().await?;
            }
        }
        
        self.total_bytes_written += data.len();
        Ok(())
    }
    
    /// Flush current chunk to storage
    async fn flush_chunk(&mut self) -> Result<()> {
        if self.current_chunk.is_empty() {
            return Ok(());
        }
        
        let chunk_id = format!("{}_{:06}", self.context_id, self.chunks_written);
        
        // Compress chunk
        let compressed = self.compressor.compress_chunk(crate::compression::Chunk {
            data: std::mem::take(&mut self.current_chunk),
            metadata: None,
        }).await?;
        
        // Store chunk
        let _handle = self.storage.store_chunks(&self.context_id, vec![compressed]).await?;
        
        self.chunks_written += 1;
        
        tracing::trace!("Flushed chunk {} ({} bytes)", chunk_id, self.current_chunk.len());
        
        Ok(())
    }
    
    /// Write a complete line
    pub async fn write_line(&mut self, line: &str) -> Result<()> {
        self.write(line.as_bytes()).await?;
        self.write(b"\n").await
    }
    
    /// Finish writing and return context handle
    pub async fn finish(mut self) -> Result<ContextHandle> {
        // Flush any remaining data
        if !self.current_chunk.is_empty() {
            self.flush_chunk().await?;
        }
        
        // Create context handle (simplified)
        let handle = ContextHandle {
            id: self.context_id,
            chunk_handles: vec![], // Would be populated by storage
            total_tokens: self.total_bytes_written / 4, // Rough estimate
            created_at: chrono::Utc::now(),
            last_accessed: chrono::Utc::now(),
        };
        
        tracing::info!(
            "Finished streaming write: {} chunks, {} bytes total",
            self.chunks_written,
            self.total_bytes_written
        );
        
        Ok(handle)
    }
    
    /// Get writer statistics
    pub fn get_stats(&self) -> WriteStats {
        WriteStats {
            chunks_written: self.chunks_written,
            total_bytes_written: self.total_bytes_written,
            current_chunk_size: self.current_chunk.len(),
            chunk_size_limit: self.chunk_size_limit,
        }
    }
}

/// Writer statistics
#[derive(Debug)]
pub struct WriteStats {
    pub chunks_written: usize,
    pub total_bytes_written: usize,
    pub current_chunk_size: usize,
    pub chunk_size_limit: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryConfig;
    use tempfile::tempdir;
    
    #[tokio::test]
    async fn test_streaming_read() {
        let temp_dir = tempdir().unwrap();
        let config = MemoryConfig {
            cold_storage_path: temp_dir.path().to_path_buf(),
            ..Default::default()
        };
        
        let storage = Arc::new(MultiTierStorage::new(&config).await.unwrap());
        let cache = Arc::new(HierarchicalCache::new(&config).unwrap());
        let compressor = Arc::new(AdaptiveCompressor::new(6));
        
        // Create a mock context handle
        let handle = ContextHandle {
            id: "test_context".to_string(),
            chunk_handles: vec![], // Would need real chunks
            total_tokens: 1000,
            created_at: chrono::Utc::now(),
            last_accessed: chrono::Utc::now(),
        };
        
        let stream = ContextStream::new(handle, storage, cache, compressor, 2).await.unwrap();
        let stats = stream.get_stats().await;
        
        assert_eq!(stats.prefetch_distance, 2);
        assert_eq!(stats.current_chunk, 0);
    }
    
    #[tokio::test]
    async fn test_streaming_write() {
        let temp_dir = tempdir().unwrap();
        let config = MemoryConfig {
            cold_storage_path: temp_dir.path().to_path_buf(),
            ..Default::default()
        };
        
        let storage = Arc::new(MultiTierStorage::new(&config).await.unwrap());
        let compressor = Arc::new(AdaptiveCompressor::new(6));
        
        let mut writer = ContextStreamWriter::new(
            "test_write".to_string(),
            storage,
            compressor,
            1024,
        );
        
        // Write some data
        writer.write(b"Hello, world!").await.unwrap();
        writer.write_line("This is a test").await.unwrap();
        
        let stats = writer.get_stats();
        assert!(stats.total_bytes_written > 0);
        assert!(stats.current_chunk_size > 0);
    }
}