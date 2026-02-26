//! Ultra-Large Context Integration Layer - Simple Implementation
//!
//! Integrates memory management and polyglot support for seamless ultra-large context handling.

use andromix_memory::{
    SimpleContextEntry, SimpleMemoryConfig, SimpleMemoryManager, SimpleMemoryStats,
};
use andromix_polyglot::SupportedLanguage;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::info;
use uuid::Uuid;

/// Simple ultra integration system
pub struct UltraIntegration {
    memory_manager: Arc<SimpleMemoryManager>,
    context_metadata: Arc<RwLock<HashMap<Uuid, ContextMetadata>>>,
}

/// Enhanced context metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextMetadata {
    pub language: SupportedLanguage,
    pub execution_count: usize,
    pub file_path: Option<String>,
    pub compressed_size: Option<usize>,
    pub last_access: chrono::DateTime<chrono::Utc>,
}

impl UltraIntegration {
    /// Initialize ultra integration
    pub async fn new() -> Result<Self> {
        let config = SimpleMemoryConfig::default();
        let memory_manager = Arc::new(SimpleMemoryManager::with_config(config).await?);

        info!("🚀 Ultra integration initialized");

        Ok(Self {
            memory_manager,
            context_metadata: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    /// Store large context with intelligent processing
    pub async fn store_context(
        &self,
        content: String,
        language: Option<SupportedLanguage>,
        file_path: Option<String>,
    ) -> Result<Uuid> {
        // Detect language if not provided
        let detected_language = match language {
            Some(lang) => lang,
            None => {
                if let Some(ref path) = file_path {
                    if let Some(ext) = std::path::Path::new(path)
                        .extension()
                        .and_then(|e| e.to_str())
                    {
                        SupportedLanguage::from_extension(ext).unwrap_or(SupportedLanguage::Rust)
                    } else {
                        SupportedLanguage::Rust
                    }
                } else {
                    SupportedLanguage::Rust
                }
            }
        };

        // Store context in memory manager
        let context_id = self
            .memory_manager
            .store_context(
                content.clone(),
                Some(detected_language.extension().to_string()),
            )
            .await?;

        // Store metadata
        let metadata = ContextMetadata {
            language: detected_language.clone(),
            execution_count: 0,
            file_path: file_path.clone(),
            compressed_size: None,
            last_access: chrono::Utc::now(),
        };

        {
            let mut meta_lock = self.context_metadata.write().await;
            meta_lock.insert(context_id, metadata);
        }

        info!(
            "✅ Stored context {} with language {:?}",
            context_id, detected_language
        );
        Ok(context_id)
    }

    /// Retrieve context with metadata
    pub async fn retrieve_context(
        &self,
        context_id: &Uuid,
    ) -> Result<Option<(SimpleContextEntry, ContextMetadata)>> {
        let context = self.memory_manager.retrieve_context(context_id).await?;

        if let Some(ctx) = context {
            // Update metadata last access
            let mut meta_lock = self.context_metadata.write().await;
            if let Some(metadata) = meta_lock.get_mut(context_id) {
                metadata.last_access = chrono::Utc::now();
                return Ok(Some((ctx, metadata.clone())));
            }
        }

        Ok(None)
    }

    /// Search contexts with smart filtering
    pub async fn search_contexts(
        &self,
        query: &str,
        language_filter: Option<SupportedLanguage>,
        limit: usize,
    ) -> Result<Vec<(SimpleContextEntry, ContextMetadata)>> {
        let contexts = self
            .memory_manager
            .search_contexts(query, limit * 2)
            .await?;
        let mut results = Vec::new();

        let meta_lock = self.context_metadata.read().await;

        for context in contexts {
            if results.len() >= limit {
                break;
            }

            if let Some(metadata) = meta_lock.get(&context.id) {
                // Apply language filter if specified
                if let Some(ref lang_filter) = language_filter {
                    if &metadata.language != lang_filter {
                        continue;
                    }
                }

                results.push((context, metadata.clone()));
            }
        }

        Ok(results)
    }

    /// Get comprehensive system statistics
    pub async fn get_comprehensive_stats(&self) -> Result<UltraStats> {
        let memory_stats = self.memory_manager.get_stats().await;
        let meta_lock = self.context_metadata.read().await;

        let mut language_distribution = HashMap::new();
        let mut total_execution_count = 0;

        for metadata in meta_lock.values() {
            *language_distribution
                .entry(metadata.language.clone())
                .or_insert(0) += 1;
            total_execution_count += metadata.execution_count;
        }

        Ok(UltraStats {
            memory_stats,
            language_distribution,
            total_execution_count,
            metadata_entries: meta_lock.len(),
        })
    }

    /// Cleanup old/unused contexts
    pub async fn cleanup_old_contexts(&self, days_threshold: u64) -> Result<usize> {
        let threshold = chrono::Utc::now() - chrono::Duration::days(days_threshold as i64);
        let mut removed_count = 0;

        let mut meta_lock = self.context_metadata.write().await;
        let mut to_remove = Vec::new();

        for (id, metadata) in meta_lock.iter() {
            if metadata.last_access < threshold && metadata.execution_count == 0 {
                to_remove.push(*id);
            }
        }

        for id in to_remove {
            meta_lock.remove(&id);
            removed_count += 1;
        }

        info!("🧹 Cleaned up {} old contexts", removed_count);
        Ok(removed_count)
    }

    /// Get memory manager for direct access
    pub fn memory_manager(&self) -> &Arc<SimpleMemoryManager> {
        &self.memory_manager
    }
}

/// Comprehensive system statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UltraStats {
    pub memory_stats: SimpleMemoryStats,
    pub language_distribution: HashMap<SupportedLanguage, usize>,
    pub total_execution_count: usize,
    pub metadata_entries: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_ultra_integration_basic() {
        let integration = UltraIntegration::new().await.unwrap();

        let content = "fn main() { println!(\"Hello, world!\"); }".to_string();
        let context_id = integration
            .store_context(
                content.clone(),
                Some(SupportedLanguage::Rust),
                Some("test.rs".to_string()),
            )
            .await
            .unwrap();

        let (retrieved_context, metadata) = integration
            .retrieve_context(&context_id)
            .await
            .unwrap()
            .unwrap();

        assert_eq!(retrieved_context.content, content);
        assert_eq!(metadata.language, SupportedLanguage::Rust);
        assert_eq!(metadata.file_path, Some("test.rs".to_string()));

        let stats = integration.get_comprehensive_stats().await.unwrap();
        assert_eq!(stats.metadata_entries, 1);
        assert!(stats
            .language_distribution
            .contains_key(&SupportedLanguage::Rust));
    }

    #[tokio::test]
    async fn test_ultra_search_with_language_filter() {
        let integration = UltraIntegration::new().await.unwrap();

        // Store contexts in different languages
        integration
            .store_context(
                "fn test() {}".to_string(),
                Some(SupportedLanguage::Rust),
                None,
            )
            .await
            .unwrap();

        integration
            .store_context(
                "def test(): pass".to_string(),
                Some(SupportedLanguage::Python),
                None,
            )
            .await
            .unwrap();

        // Search with Rust filter
        let rust_results = integration
            .search_contexts("test", Some(SupportedLanguage::Rust), 10)
            .await
            .unwrap();

        assert_eq!(rust_results.len(), 1);
        assert_eq!(rust_results[0].1.language, SupportedLanguage::Rust);

        // Search without filter
        let all_results = integration.search_contexts("test", None, 10).await.unwrap();

        assert_eq!(all_results.len(), 2);
    }
}
