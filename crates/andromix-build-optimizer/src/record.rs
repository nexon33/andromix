use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Architecture target info
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchInfo {
    pub triple: String,          // e.g. "aarch64-linux-android"
    pub isa: String,             // "arm", "riscv", "x86"
    pub extensions: Vec<String>, // ["neon"], ["rvv"], ["avx512f"]
    pub memory_bandwidth_gbs: f32,
}

/// A single build + benchmark cycle
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildRecord {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub target: ArchInfo,
    pub source_hash: String,
    /// Raw cargo build stderr output — the key input to the grep pipeline
    pub compiler_output: String,
    pub binary_size_bytes: u64,
    pub benchmark_ns_per_op: Option<u64>,
    pub optimizations_applied: Vec<String>,
    /// LLM's analysis of the compiler output
    pub llm_analysis: Option<String>,
    /// Did the benchmarks improve vs previous build?
    pub improvement: Option<f32>,
}

/// Training pair for fine-tuning: (compiler output + arch) → (optimization + speedup)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainingPair {
    /// What the compiler said
    pub compiler_output_excerpt: String,
    pub arch: ArchInfo,
    /// What code change was made (unified diff)
    pub patch: String,
    /// Measured speedup (e.g. 2.8 means 2.8x faster)
    pub speedup: f32,
    /// Did correctness tests pass after the change?
    pub correctness: bool,
}

/// Append a training pair to api_pairs.jsonl for later fine-tuning
pub fn log_training_pair(pair: &TrainingPair, path: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let line = serde_json::to_string(pair)?;
    writeln!(file, "{}", line)?;
    Ok(())
}
