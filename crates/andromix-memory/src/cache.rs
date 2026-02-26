//! Hierarchical cache system for ultra-large contexts

use anyhow::Result;
use dashmap::DashMap;
use parking_lot::RwLock;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::MemoryConfig;

/// Multi-level cache with intelligent eviction
pub struct HierarchicalCache {
    config: MemoryConfig,
    
    // L1 Cache - Hot, frequently accessed data
    l1_cache: Arc<DashMap<String, CacheEntry>>,
    l1_usage: AtomicU64,
    l1_capacity: u64,
    
    // L2 Cache - Warm, recently accessed data
    l2_cache: Arc<DashMap<String, CacheEntry>>,
    l2_usage: AtomicU64,
    l2_capacity: u64,
    
    // Access tracking for intelligent promotion/demotion
    access_tracker: Arc<RwLock<AccessTracker>>,
    
    // Cache statistics
    stats: Arc<RwLock<CacheStats>>,
}

/// Cache entry with metadata
#[derive(Clone)]
struct CacheEntry {
    data: Vec<u8>,
    created_at: Instant,
    last_accessed: Instant,
    access_count: AtomicUsize,
    size: usize,
}

/// Access pattern tracking
struct AccessTracker {
    access_history: VecDeque<AccessRecord>,
    key_frequencies: HashMap<String, AccessPattern>,
    max_history_size: usize,
}

/// Access record for pattern analysis
#[derive(Debug, Clone)]
struct AccessRecord {
    key: String,
    timestamp: Instant,
    cache_level: CacheLevel,
}

/// Cache level
#[derive(Debug, Clone, PartialEq)]
enum CacheLevel {
    L1,
    L2,
    Miss,
}

/// Access pattern for a key
#[derive(Debug, Clone)]
struct AccessPattern {
    total_accesses: usize,
    recent_accesses: usize,
    avg_interval: Duration,
    last_access: Instant,
}

/// Cache statistics
#[derive(Debug, Default, Clone)]
pub struct CacheStats {
    pub l1_hits: u64,
    pub l2_hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub promotions: u64,
    pub demotions: u64,
    pub total_requests: u64,
    pub hit_rate: f64,
}

impl HierarchicalCache {
    /// Create new hierarchical cache
    pub fn new(config: &MemoryConfig) -> Result<Self> {
        let l1_capacity = (config.hot_cache_size as u64) / 2;  // 50% for L1
        let l2_capacity = (config.warm_cache_size as u64) / 2; // 50% for L2
        
        Ok(Self {
            config: config.clone(),
            l1_cache: Arc::new(DashMap::new()),
            l1_usage: AtomicU64::new(0),
            l1_capacity,
            l2_cache: Arc::new(DashMap::new()),
            l2_usage: AtomicU64::new(0),
            l2_capacity,
            access_tracker: Arc::new(RwLock::new(AccessTracker {
                access_history: VecDeque::new(),
                key_frequencies: HashMap::new(),
                max_history_size: 10000,
            })),
            stats: Arc::new(RwLock::new(CacheStats::default())),
        })
    }
    
    /// Get data from cache
    pub async fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let start_time = Instant::now();
        
        // Try L1 first
        if let Some(entry) = self.l1_cache.get(key) {
            entry.last_accessed.store(start_time, Ordering::Relaxed);
            entry.access_count.fetch_add(1, Ordering::Relaxed);
            
            self.record_access(key, CacheLevel::L1).await;
            self.update_stats(CacheLevel::L1).await;
            
            return Ok(Some(entry.data.clone()));
        }
        
        // Try L2
        if let Some(entry) = self.l2_cache.get(key) {
            entry.last_accessed.store(start_time, Ordering::Relaxed);
            entry.access_count.fetch_add(1, Ordering::Relaxed);
            
            let data = entry.data.clone();
            
            // Consider promoting to L1 if frequently accessed
            if self.should_promote_to_l1(key, &entry).await {
                self.promote_to_l1(key, entry.value().clone()).await?;
            }
            
            self.record_access(key, CacheLevel::L2).await;
            self.update_stats(CacheLevel::L2).await;
            
            return Ok(Some(data));
        }
        
        // Cache miss
        self.record_access(key, CacheLevel::Miss).await;
        self.update_stats(CacheLevel::Miss).await;
        
        Ok(None)
    }
    
    /// Put data into cache
    pub async fn put(&self, key: &str, data: &[u8]) -> Result<()> {
        let entry = CacheEntry {
            data: data.to_vec(),
            created_at: Instant::now(),
            last_accessed: Instant::now(),
            access_count: AtomicUsize::new(1),
            size: data.len(),
        };
        
        // Decide which cache level based on size and access patterns
        if data.len() <= 64 * 1024 {  // Small data goes to L1
            self.put_l1(key, entry).await?;
        } else {
            self.put_l2(key, entry).await?;
        }
        
        Ok(())
    }
    
    /// Put data directly into L1 cache
    async fn put_l1(&self, key: &str, entry: CacheEntry) -> Result<()> {
        let entry_size = entry.size as u64;
        
        // Ensure we have space
        while self.l1_usage.load(Ordering::Relaxed) + entry_size > self.l1_capacity {
            self.evict_l1().await?;
        }
        
        self.l1_cache.insert(key.to_string(), entry);
        self.l1_usage.fetch_add(entry_size, Ordering::Relaxed);
        
        tracing::trace!("Added to L1 cache: {} ({} bytes)", key, entry_size);
        
        Ok(())
    }
    
    /// Put data directly into L2 cache
    async fn put_l2(&self, key: &str, entry: CacheEntry) -> Result<()> {
        let entry_size = entry.size as u64;
        
        // Ensure we have space
        while self.l2_usage.load(Ordering::Relaxed) + entry_size > self.l2_capacity {
            self.evict_l2().await?;
        }
        
        self.l2_cache.insert(key.to_string(), entry);
        self.l2_usage.fetch_add(entry_size, Ordering::Relaxed);
        
        tracing::trace!("Added to L2 cache: {} ({} bytes)", key, entry_size);
        
        Ok(())
    }
    
    /// Evict least recently used item from L1
    async fn evict_l1(&self) -> Result<()> {
        let mut oldest_key = None;
        let mut oldest_time = Instant::now();
        
        // Find least recently used
        for entry in self.l1_cache.iter() {
            let last_accessed = entry.last_accessed.load(Ordering::Relaxed);
            if last_accessed < oldest_time {
                oldest_time = last_accessed;
                oldest_key = Some(entry.key().clone());
            }
        }
        
        if let Some(key) = oldest_key {
            if let Some((_, entry)) = self.l1_cache.remove(&key) {
                self.l1_usage.fetch_sub(entry.size as u64, Ordering::Relaxed);
                
                // Consider demoting to L2 instead of evicting completely
                if entry.access_count.load(Ordering::Relaxed) > 1 {
                    self.put_l2(&key, entry).await?;
                    self.stats.write().demotions += 1;
                    tracing::trace!("Demoted from L1 to L2: {}", key);
                } else {
                    self.stats.write().evictions += 1;
                    tracing::trace!("Evicted from L1: {}", key);
                }
            }
        }
        
        Ok(())
    }
    
    /// Evict least recently used item from L2
    async fn evict_l2(&self) -> Result<()> {
        let mut oldest_key = None;
        let mut oldest_time = Instant::now();
        
        // Find least recently used
        for entry in self.l2_cache.iter() {
            let last_accessed = entry.last_accessed.load(Ordering::Relaxed);
            if last_accessed < oldest_time {
                oldest_time = last_accessed;
                oldest_key = Some(entry.key().clone());
            }
        }
        
        if let Some(key) = oldest_key {
            if let Some((_, entry)) = self.l2_cache.remove(&key) {
                self.l2_usage.fetch_sub(entry.size as u64, Ordering::Relaxed);
                self.stats.write().evictions += 1;
                tracing::trace!("Evicted from L2: {}", key);
            }
        }
        
        Ok(())
    }
    
    /// Promote item from L2 to L1
    async fn promote_to_l1(&self, key: &str, entry: CacheEntry) -> Result<()> {
        // Remove from L2
        if let Some((_, old_entry)) = self.l2_cache.remove(key) {
            self.l2_usage.fetch_sub(old_entry.size as u64, Ordering::Relaxed);
        }
        
        // Add to L1
        self.put_l1(key, entry).await?;
        
        self.stats.write().promotions += 1;
        tracing::trace!("Promoted to L1: {}", key);
        
        Ok(())
    }
    
    /// Check if item should be promoted to L1
    async fn should_promote_to_l1(&self, key: &str, entry: &CacheEntry) -> bool {
        let access_count = entry.access_count.load(Ordering::Relaxed);
        let time_since_created = entry.created_at.elapsed();
        
        // Promote if:
        // 1. Accessed multiple times recently
        // 2. Small enough for L1
        // 3. High access frequency
        
        access_count >= 3 && 
        entry.size <= 64 * 1024 &&
        time_since_created.as_secs() < 3600 && // Within last hour
        self.get_access_frequency(key).await > 0.1 // More than 0.1 accesses per second
    }
    
    /// Get access frequency for a key
    async fn get_access_frequency(&self, key: &str) -> f64 {
        let tracker = self.access_tracker.read();
        
        if let Some(pattern) = tracker.key_frequencies.get(key) {
            let time_window = pattern.last_access.elapsed().as_secs_f64();
            if time_window > 0.0 {
                pattern.recent_accesses as f64 / time_window
            } else {
                0.0
            }
        } else {
            0.0
        }
    }
    
    /// Record access for pattern analysis
    async fn record_access(&self, key: &str, cache_level: CacheLevel) {
        let mut tracker = self.access_tracker.write();
        let now = Instant::now();
        
        // Add to access history
        tracker.access_history.push_back(AccessRecord {
            key: key.to_string(),
            timestamp: now,
            cache_level,
        });
        
        // Limit history size
        while tracker.access_history.len() > tracker.max_history_size {
            tracker.access_history.pop_front();
        }
        
        // Update key frequency pattern
        let pattern = tracker.key_frequencies
            .entry(key.to_string())
            .or_insert(AccessPattern {
                total_accesses: 0,
                recent_accesses: 0,
                avg_interval: Duration::from_secs(3600),
                last_access: now,
            });
        
        pattern.total_accesses += 1;
        
        // Count recent accesses (within last 5 minutes)
        pattern.recent_accesses = tracker.access_history
            .iter()
            .rev()
            .take_while(|record| record.timestamp.elapsed().as_secs() < 300)
            .filter(|record| record.key == key)
            .count();
        
        // Update average interval
        let interval = now.duration_since(pattern.last_access);
        pattern.avg_interval = Duration::from_nanos(
            ((pattern.avg_interval.as_nanos() + interval.as_nanos()) / 2) as u64
        );
        
        pattern.last_access = now;
    }
    
    /// Update cache statistics
    async fn update_stats(&self, cache_level: CacheLevel) {
        let mut stats = self.stats.write();
        stats.total_requests += 1;
        
        match cache_level {
            CacheLevel::L1 => stats.l1_hits += 1,
            CacheLevel::L2 => stats.l2_hits += 1,
            CacheLevel::Miss => stats.misses += 1,
        }
        
        // Update hit rate
        let total_hits = stats.l1_hits + stats.l2_hits;
        if stats.total_requests > 0 {
            stats.hit_rate = total_hits as f64 / stats.total_requests as f64;
        }
    }
    
    /// Remove item from cache
    pub async fn remove(&self, key: &str) -> Result<bool> {
        let mut removed = false;
        
        if let Some((_, entry)) = self.l1_cache.remove(key) {
            self.l1_usage.fetch_sub(entry.size as u64, Ordering::Relaxed);
            removed = true;
        }
        
        if let Some((_, entry)) = self.l2_cache.remove(key) {
            self.l2_usage.fetch_sub(entry.size as u64, Ordering::Relaxed);
            removed = true;
        }
        
        Ok(removed)
    }
    
    /// Clear all caches
    pub async fn clear(&self) -> Result<()> {
        self.l1_cache.clear();
        self.l1_usage.store(0, Ordering::Relaxed);
        
        self.l2_cache.clear();
        self.l2_usage.store(0, Ordering::Relaxed);
        
        self.access_tracker.write().access_history.clear();
        self.access_tracker.write().key_frequencies.clear();
        
        tracing::info!("Cleared all cache levels");
        
        Ok(())
    }
    
    /// Get cache metrics
    pub fn get_metrics(&self) -> CacheStats {
        let mut stats = self.stats.read().clone();
        
        // Add current usage info
        stats.l1_hits = self.l1_cache.len() as u64;
        stats.l2_hits = self.l2_cache.len() as u64;
        
        stats
    }
    
    /// Get cache usage information
    pub fn get_usage_info(&self) -> CacheUsageInfo {
        CacheUsageInfo {
            l1_entries: self.l1_cache.len(),
            l1_usage_bytes: self.l1_usage.load(Ordering::Relaxed),
            l1_capacity_bytes: self.l1_capacity,
            l1_utilization: self.l1_usage.load(Ordering::Relaxed) as f64 / self.l1_capacity as f64,
            
            l2_entries: self.l2_cache.len(),
            l2_usage_bytes: self.l2_usage.load(Ordering::Relaxed),
            l2_capacity_bytes: self.l2_capacity,
            l2_utilization: self.l2_usage.load(Ordering::Relaxed) as f64 / self.l2_capacity as f64,
        }
    }
    
    /// Optimize cache based on access patterns
    pub async fn optimize(&self) -> Result<OptimizationReport> {
        let mut report = OptimizationReport::default();
        let tracker = self.access_tracker.read();
        
        // Analyze access patterns and optimize cache levels
        let mut candidates_for_promotion = Vec::new();
        let mut candidates_for_demotion = Vec::new();
        
        // Check L2 items for promotion candidates
        for entry in self.l2_cache.iter() {
            let key = entry.key();
            if let Some(pattern) = tracker.key_frequencies.get(key) {
                if pattern.recent_accesses > 5 && pattern.avg_interval.as_secs() < 60 {
                    candidates_for_promotion.push((key.clone(), entry.value().clone()));
                }
            }
        }
        
        // Check L1 items for demotion candidates
        for entry in self.l1_cache.iter() {
            let key = entry.key();
            let last_accessed = entry.last_accessed.load(Ordering::Relaxed);
            
            if last_accessed.elapsed().as_secs() > 3600 {  // Not accessed in last hour
                candidates_for_demotion.push((key.clone(), entry.value().clone()));
            }
        }
        
        drop(tracker); // Release read lock
        
        // Apply optimizations
        for (key, entry) in candidates_for_promotion {
            if self.should_promote_to_l1(&key, &entry).await {
                self.promote_to_l1(&key, entry).await?;
                report.promotions += 1;
            }
        }
        
        for (key, entry) in candidates_for_demotion {
            // Move from L1 to L2
            if let Some((_, _)) = self.l1_cache.remove(&key) {
                self.l1_usage.fetch_sub(entry.size as u64, Ordering::Relaxed);
                self.put_l2(&key, entry).await?;
                report.demotions += 1;
            }
        }
        
        tracing::info!(
            "Cache optimization complete: {} promotions, {} demotions",
            report.promotions,
            report.demotions
        );
        
        Ok(report)
    }
    
    /// Shutdown cache system
    pub async fn shutdown(&self) -> Result<()> {
        self.clear().await?;
        tracing::info!("Hierarchical cache shutdown complete");
        Ok(())
    }
}

/// Cache usage information
#[derive(Debug)]
pub struct CacheUsageInfo {
    pub l1_entries: usize,
    pub l1_usage_bytes: u64,
    pub l1_capacity_bytes: u64,
    pub l1_utilization: f64,
    
    pub l2_entries: usize,
    pub l2_usage_bytes: u64,
    pub l2_capacity_bytes: u64,
    pub l2_utilization: f64,
}

/// Cache optimization report
#[derive(Debug, Default)]
pub struct OptimizationReport {
    pub promotions: usize,
    pub demotions: usize,
    pub evictions: usize,
}

// Add atomic support for Instant (simplified)
impl CacheEntry {
    fn last_accessed(&self) -> std::sync::atomic::AtomicU64 {
        // This is a simplified approach - in reality you'd use a different atomic type
        std::sync::atomic::AtomicU64::new(
            self.last_accessed.elapsed().as_secs()
        )
    }
}

// Fix atomic Instant issue with a different approach
use std::sync::atomic::AtomicU64;

impl CacheEntry {
    fn update_last_accessed(&self) {
        // In a real implementation, you'd use AtomicU64 to store timestamp
        // For now, this is a placeholder
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    
    #[tokio::test]
    async fn test_hierarchical_cache() {
        let temp_dir = tempdir().unwrap();
        let config = MemoryConfig {
            hot_cache_size: 1024 * 1024,    // 1MB
            warm_cache_size: 4 * 1024 * 1024, // 4MB
            cold_storage_path: temp_dir.path().to_path_buf(),
            ..Default::default()
        };
        
        let cache = HierarchicalCache::new(&config).unwrap();
        
        // Test put and get
        let test_data = b"Hello, cache world!";
        cache.put("test_key", test_data).await.unwrap();
        
        let retrieved = cache.get("test_key").await.unwrap();
        assert_eq!(retrieved, Some(test_data.to_vec()));
        
        // Test cache miss
        let missing = cache.get("nonexistent_key").await.unwrap();
        assert_eq!(missing, None);
        
        // Check usage info
        let usage = cache.get_usage_info();
        assert!(usage.l1_entries > 0 || usage.l2_entries > 0);
    }
    
    #[tokio::test]
    async fn test_cache_eviction() {
        let temp_dir = tempdir().unwrap();
        let config = MemoryConfig {
            hot_cache_size: 100,  // Very small cache
            warm_cache_size: 200,
            cold_storage_path: temp_dir.path().to_path_buf(),
            ..Default::default()
        };
        
        let cache = HierarchicalCache::new(&config).unwrap();
        
        // Fill cache beyond capacity
        for i in 0..10 {
            let key = format!("key_{}", i);
            let data = vec![42u8; 50]; // 50 bytes each
            cache.put(&key, &data).await.unwrap();
        }
        
        // Some entries should have been evicted
        let usage = cache.get_usage_info();
        assert!(usage.l1_entries + usage.l2_entries < 10);
    }
}

// Fix the Instant atomic issue
use std::sync::atomic::AtomicU64;

// Remove the conflicting CacheEntry methods and use a different approach
impl CacheEntry {
    fn new(data: Vec<u8>) -> Self {
        let now = Instant::now();
        Self {
            data,
            created_at: now,
            last_accessed: now,
            access_count: AtomicUsize::new(1),
            size: data.len(),
        }
    }
}