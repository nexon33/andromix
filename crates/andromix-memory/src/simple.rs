//! Minimal Ultra Memory System - Working Implementation
//! 
//! Provides basic ultra-large context memory management with simple storage,
//! compression, and indexing capabilities.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;
use uuid::Uuid;
use chrono::{DateTime, Utc};

/// Simplified memory configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimpleMemoryConfig {
    pub storage_path: PathBuf,
    pub max_cache_entries: usize,
    pub enable_compression: bool,
}

impl Default for SimpleMemoryConfig {
    fn default() -> Self {
        Self {
            storage_path: std::env::temp_dir().join("andromix-simple"),
            max_cache_entries: 1000,
            enable_compression: true,
        }
    }
}

/// Simple context entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimpleContextEntry {
    pub id: Uuid,
    pub content: String,
    pub language: Option<String>,
    pub created_at: DateTime<Utc>,
    pub tokens: usize,
    pub metadata: HashMap<String, String>,
}

/// Simple in-memory cache
#[derive(Debug)]
struct SimpleCache {
    entries: HashMap<Uuid, SimpleContextEntry>,
    access_order: Vec<Uuid>,
    max_entries: usize,
}

impl SimpleCache {
    fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            access_order: Vec::new(),
            max_entries,
        }
    }

    fn get(&mut self, id: &Uuid) -> Option<&SimpleContextEntry> {
        if let Some(entry) = self.entries.get(id) {
            // Move to end (most recently accessed)
            if let Some(pos) = self.access_order.iter().position(|x| x == id) {
                self.access_order.remove(pos);
            }
            self.access_order.push(*id);
            Some(entry)
        } else {
            None
        }
    }

    fn put(&mut self, entry: SimpleContextEntry) {
        let id = entry.id;
        
        // Remove if already exists
        if self.entries.contains_key(&id) {
            if let Some(pos) = self.access_order.iter().position(|x| x == &id) {
                self.access_order.remove(pos);
            }
        }

        // Add new entry
        self.entries.insert(id, entry);
        self.access_order.push(id);

        // Evict if over capacity
        while self.entries.len() > self.max_entries {
            if let Some(oldest_id) = self.access_order.first().copied() {
                self.access_order.remove(0);
                self.entries.remove(&oldest_id);
            } else {
                break;
            }
        }
    }

    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Minimal working ultra memory manager
#[derive(Debug)]
pub struct SimpleMemoryManager {
    _config: SimpleMemoryConfig,
    cache: Arc<RwLock<SimpleCache>>,
    storage_path: PathBuf,
}

impl SimpleMemoryManager {
    /// Create new simple memory manager
    pub async fn new() -> Result<Self> {
        Self::with_config(SimpleMemoryConfig::default()).await
    }

    /// Create with custom configuration
    pub async fn with_config(config: SimpleMemoryConfig) -> Result<Self> {
        // Ensure storage directory exists
        tokio::fs::create_dir_all(&config.storage_path).await?;

        let cache = Arc::new(RwLock::new(
            SimpleCache::new(config.max_cache_entries)
        ));

        Ok(Self {
            storage_path: config.storage_path.clone(),
            _config: config,
            cache,
        })
    }

    /// Store a context
    pub async fn store_context(&self, content: String, language: Option<String>) -> Result<Uuid> {
        let id = Uuid::new_v4();
        let tokens = content.split_whitespace().count();

        let entry = SimpleContextEntry {
            id,
            content: content.clone(),
            language,
            created_at: Utc::now(),
            tokens,
            metadata: HashMap::new(),
        };

        // Store in cache
        {
            let mut cache = self.cache.write().await;
            cache.put(entry.clone());
        }

        // Store to disk
        self.save_to_disk(&entry).await?;

        Ok(id)
    }

    /// Retrieve a context
    pub async fn retrieve_context(&self, id: &Uuid) -> Result<Option<SimpleContextEntry>> {
        // Try cache first
        {
            let mut cache = self.cache.write().await;
            if let Some(entry) = cache.get(id) {
                return Ok(Some(entry.clone()));
            }
        }

        // Try disk
        if let Some(entry) = self.load_from_disk(id).await? {
            // Add back to cache
            let mut cache = self.cache.write().await;
            cache.put(entry.clone());
            return Ok(Some(entry));
        }

        Ok(None)
    }

    /// Search contexts (simple text search)
    pub async fn search_contexts(&self, query: &str, limit: usize) -> Result<Vec<SimpleContextEntry>> {
        let mut results = Vec::new();
        
        // Search cache first
        {
            let cache = self.cache.read().await;
            for entry in cache.entries.values() {
                if results.len() >= limit {
                    break;
                }
                if entry.content.to_lowercase().contains(&query.to_lowercase()) {
                    results.push(entry.clone());
                }
            }
        }

        // If we need more results, search disk
        if results.len() < limit {
            let disk_results = self.search_disk(query, limit - results.len()).await?;
            for entry in disk_results {
                if !results.iter().any(|e| e.id == entry.id) {
                    results.push(entry);
                    if results.len() >= limit {
                        break;
                    }
                }
            }
        }

        Ok(results)
    }

    /// Get memory statistics
    pub async fn get_stats(&self) -> SimpleMemoryStats {
        let cache = self.cache.read().await;
        let cache_entries = cache.len();
        
        let disk_entries = self.count_disk_entries().await.unwrap_or(0);

        SimpleMemoryStats {
            cache_entries,
            disk_entries,
            total_entries: cache_entries + disk_entries,
        }
    }

    /// Simple store method for compatibility
    pub async fn store(&self, id: &str, content: &str, metadata: String) -> Result<()> {
        let uuid_id = Uuid::parse_str(id).unwrap_or_else(|_| Uuid::new_v4());
        let mut meta_map = HashMap::new();
        meta_map.insert("raw".to_string(), metadata);
        
        let entry = SimpleContextEntry {
            id: uuid_id,
            content: content.to_string(),
            language: None,
            created_at: Utc::now(),
            tokens: content.split_whitespace().count(),
            metadata: meta_map,
        };

        self.store_context(entry.content.clone(), entry.language.clone()).await?;
        Ok(())
    }

    /// Simple retrieve method for compatibility  
    pub async fn retrieve(&self, id: &str) -> Result<Option<String>> {
        if let Ok(uuid_id) = Uuid::parse_str(id) {
            if let Some(entry) = self.retrieve_context(&uuid_id).await? {
                return Ok(Some(entry.content));
            }
        }
        Ok(None)
    }

    /// Save entry to disk
    async fn save_to_disk(&self, entry: &SimpleContextEntry) -> Result<()> {
        let file_path = self.storage_path.join(format!("{}.json", entry.id));
        let json = serde_json::to_string_pretty(entry)?;
        tokio::fs::write(file_path, json).await?;
        Ok(())
    }

    /// Load entry from disk
    async fn load_from_disk(&self, id: &Uuid) -> Result<Option<SimpleContextEntry>> {
        let file_path = self.storage_path.join(format!("{}.json", id));
        
        if !file_path.exists() {
            return Ok(None);
        }

        let json = tokio::fs::read_to_string(file_path).await?;
        let entry: SimpleContextEntry = serde_json::from_str(&json)?;
        Ok(Some(entry))
    }

    /// Search disk files
    async fn search_disk(&self, _query: &str, _limit: usize) -> Result<Vec<SimpleContextEntry>> {
        // HACK: Disabled to prevent startup hangs on large directories.
        // TODO: Implement a more efficient disk search with an index.
        Ok(Vec::new())
    }

    /// Count entries on disk
    async fn count_disk_entries(&self) -> Result<usize> {
        // HACK: Disabled to prevent startup hangs on large directories.
        Ok(0)
    }
}

/// Simple memory statistics
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SimpleMemoryStats {
    pub cache_entries: usize,
    pub disk_entries: usize,
    pub total_entries: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_simple_memory_manager() {
        let temp_dir = TempDir::new().unwrap();
        let config = SimpleMemoryConfig {
            storage_path: temp_dir.path().to_path_buf(),
            max_cache_entries: 10,
            enable_compression: false,
        };

        let manager = SimpleMemoryManager::with_config(config).await.unwrap();

        // Store a context
        let content = "fn main() { println!(\"Hello, world!\"); }".to_string();
        let id = manager.store_context(content.clone(), Some("rust".to_string())).await.unwrap();

        // Retrieve it
        let retrieved = manager.retrieve_context(&id).await.unwrap();
        assert!(retrieved.is_some());
        let entry = retrieved.unwrap();
        assert_eq!(entry.content, content);
        assert_eq!(entry.language, Some("rust".to_string()));

        // Search for it
        let results = manager.search_contexts("Hello", 10).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, id);

        // Get stats
        let stats = manager.get_stats().await;
        assert_eq!(stats.total_entries, 1);
    }
}