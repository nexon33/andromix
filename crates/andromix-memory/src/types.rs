//! Basic memory types that can be shared

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// A basic memory entry that works with the simple manager
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub id: String,
    pub content: String,
    pub metadata: serde_json::Value,
    pub embedding: Vec<f32>,
    pub timestamp: SystemTime,
}

/// A basic memory query
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryQuery {
    pub text: String,
    pub limit: Option<usize>,
    pub filters: std::collections::HashMap<String, String>,
}