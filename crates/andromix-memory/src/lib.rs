//! Ultra-Large Context Memory Management System
//! 
//! This module provides a high-performance, scalable memory management system
//! designed to handle massive contexts (millions of tokens) efficiently.

pub mod simple;
pub mod types;
pub mod queue;

// Re-export the working simple implementation
pub use simple::*;
pub use types::*;

// Keep the advanced modules for future development
#[cfg(feature = "advanced")]
pub mod storage;
#[cfg(feature = "advanced")]
pub mod compression;  
#[cfg(feature = "advanced")]
pub mod indexing;
#[cfg(feature = "advanced")]
pub mod streaming;
#[cfg(feature = "advanced")]  
pub mod cache;
#[cfg(feature = "advanced")]
pub mod remaining;

#[cfg(feature = "advanced")]
pub use storage::*;
#[cfg(feature = "advanced")]
pub use compression::*;
#[cfg(feature = "advanced")]
pub use indexing::*;
#[cfg(feature = "advanced")]
pub use streaming::*;
#[cfg(feature = "advanced")]
pub use cache::*;
#[cfg(feature = "advanced")]
pub use remaining::*;
#[cfg(feature = "advanced")]
pub use types::*;

// Type aliases for compatibility
pub type UltraMemoryManager = SimpleMemoryManager;
pub type MemoryConfig = SimpleMemoryConfig;
pub type ContextEntry = SimpleContextEntry;

use anyhow::Result;

/// Create the default memory manager instance
pub async fn create_memory_manager() -> Result<UltraMemoryManager> {
    UltraMemoryManager::new().await
}

/// Create a memory manager with custom configuration
pub async fn create_memory_manager_with_config(config: MemoryConfig) -> Result<UltraMemoryManager> {
    UltraMemoryManager::with_config(config).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_memory_manager_creation() {
        let manager = create_memory_manager().await;
        assert!(manager.is_ok());
    }

    #[tokio::test]
    async fn test_store_and_retrieve() {
        let manager = create_memory_manager().await.unwrap();
        
        let content = "This is a test context".to_string();
        let id = manager.store_context(content.clone(), Some("text".to_string())).await.unwrap();
        
        let retrieved = manager.retrieve_context(&id).await.unwrap();
        assert!(retrieved.is_some());
        assert_eq!(retrieved.unwrap().content, content);
    }
}