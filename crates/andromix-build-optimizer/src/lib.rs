//! LLM-driven build output analysis and optimization pipeline.
//!
//! Pipeline:
//!   cargo build 2>&1 → GrepPipeline → LLM analysis → code patch → benchmark → log
//!
//! Designed for FHE/NTT kernel optimization across ARM NEON, RISC-V RVV, x86 AVX-512.

pub mod grep;
pub mod optimizer;
pub mod patterns;
pub mod record;

pub use optimizer::BuildOptimizer;
pub use record::{BuildRecord, TrainingPair};
