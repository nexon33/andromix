use crate::patterns::{KnownPattern, OptCategory, PATTERNS};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// A multi-stage pipeline for analyzing compiler diagnostics.
pub struct GrepPipeline {
    stages: Vec<PipelineStage>,
}

pub enum PipelineStage {
    /// Stage 1: Match raw compiler lines against curated regex patterns.
    PatternMatch,
    /// Stage 2: Extract structured data (function names, cycle counts, register names).
    StructuredExtraction,
    /// Stage 3: Categorize and prioritize findings.
    Prioritization,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AnalysisReport {
    pub findings: Vec<AnalysisFinding>,
    pub summary: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AnalysisFinding {
    pub category: String,
    pub hint: String,
    pub matches: Vec<String>,
    pub priority: f32, // Based on expected speedup
    pub context: Option<FindingContext>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FindingContext {
    pub function_name: Option<String>,
    pub hot_loop: bool,
    pub register_pressure: Option<String>,
}

impl GrepPipeline {
    pub fn new() -> Self {
        Self {
            stages: vec![
                PipelineStage::PatternMatch,
                PipelineStage::StructuredExtraction,
                PipelineStage::Prioritization,
            ],
        }
    }

    /// Process raw compiler output through all stages.
    pub fn analyze(&self, compiler_output: &str) -> AnalysisReport {
        let mut findings = Vec::new();

        // 1. Pattern Matching
        for pat in PATTERNS {
            if let Ok(re) = Regex::new(pat.regex) {
                let matches: Vec<String> = compiler_output
                    .lines()
                    .filter(|l| re.is_match(l))
                    .map(|l| l.to_string())
                    .collect();

                if !matches.is_empty() {
                    // 2. Structured Extraction (Heuristics)
                    let context = self.extract_context(&matches);

                    findings.push(AnalysisFinding {
                        category: format!("{:?}", pat.category),
                        hint: pat.hint.to_string(),
                        matches,
                        priority: pat.expected_speedup,
                        context: Some(context),
                    });
                }
            }
        }

        // 3. Prioritization
        findings.sort_by(|a, b| b.priority.partial_cmp(&a.priority).unwrap());

        let summary = format!(
            "Analyzed {} lines. Found {} unique optimization opportunities.",
            compiler_output.lines().count(),
            findings.len()
        );

        AnalysisReport { findings, summary }
    }

    fn extract_context(&self, matches: &[String]) -> FindingContext {
        let mut function_name = None;
        let mut hot_loop = false;
        let mut register_pressure = None;

        // Simple heuristics to extract function names from LLVM/Rust diagnostics
        // Pattern e.g.: "note: in function 'ntt_butterfly'"
        let func_re = Regex::new(r"function\s+'([^']+)'").unwrap();
        let cycle_re = Regex::new(r"([0-9]+)\s+cycles").unwrap();
        let reg_re = Regex::new(r"([0-9]+)\s+registers").unwrap();

        for m in matches {
            if let Some(cap) = func_re.captures(m) {
                function_name = Some(cap[1].to_string());
            }
            if m.to_lowercase().contains("hot") || m.contains("inner loop") {
                hot_loop = true;
            }
            if let Some(cap) = cycle_re.captures(m) {
                register_pressure = Some(format!("Estimated {} cycles", &cap[1]));
            } else if let Some(cap) = reg_re.captures(m) {
                register_pressure = Some(format!("Using {} registers", &cap[1]));
            }
        }

        FindingContext {
            function_name,
            hot_loop,
            register_pressure,
        }
    }
}
