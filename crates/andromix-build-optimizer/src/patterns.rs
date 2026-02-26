/// Known compiler diagnostic patterns for FHE/NTT kernels.
/// Each pattern maps to an optimization category and a suggested fix template.
use regex::Regex;

#[derive(Debug, Clone)]
pub enum OptCategory {
    Vectorization,
    RegisterSpill,
    Alignment,
    Aliasing,
    InlineFailure,
    ModularArithmetic,
    LoopUnroll,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct KnownPattern {
    pub regex: &'static str,
    pub category: OptCategory,
    /// Brief hint passed to the LLM as context
    pub hint: &'static str,
    /// Typical speedup when fixed (for prioritization)
    pub expected_speedup: f32,
}

/// Curated patterns extracted from LLVM/Rust compiler remarks for FHE workloads.
pub static PATTERNS: &[KnownPattern] = &[
    KnownPattern {
        regex: r"loop not vectorized.*cannot prove.*reorder|cannot prove.*alias",
        category: OptCategory::Aliasing,
        hint: "Split input/output buffers or add #[target_feature] restrict hint. Barrett reduction is branchless and NEON-friendly.",
        expected_speedup: 2.8,
    },
    KnownPattern {
        regex: r"register spill",
        category: OptCategory::RegisterSpill,
        hint: "Reduce live variables in inner loop. Consider splitting butterfly into separate phases.",
        expected_speedup: 1.4,
    },
    KnownPattern {
        regex: r"remark.*not vectorized.*alignment",
        category: OptCategory::Alignment,
        hint: "Use #[repr(align(16))] on polynomial buffers. Align to NEON/SVE2 vector width.",
        expected_speedup: 1.6,
    },
    KnownPattern {
        regex: r"failed to inline",
        category: OptCategory::InlineFailure,
        hint: "Add #[inline(always)] to butterfly function. Ensure it's small enough (<64 IR nodes).",
        expected_speedup: 1.3,
    },
    KnownPattern {
        regex: r"loop not vectorized.*reduction",
        category: OptCategory::ModularArithmetic,
        hint: "Montgomery form eliminates expensive division. Use precomputed Barrett constant for branchless reduction.",
        expected_speedup: 3.2,
    },
    KnownPattern {
        regex: r"unrolled.*times|unroll.*factor",
        category: OptCategory::LoopUnroll,
        hint: "Verify unroll factor matches vector width. For NEON: 4x u64. For SVE2: variable, use vl-aware unroll.",
        expected_speedup: 1.2,
    },
    KnownPattern {
        regex: r"vectorized.*width.*2|SLP.*partial",
        category: OptCategory::Vectorization,
        hint: "Only 2-wide NEON used. Restructure to 4-wide (4x u64 = 256-bit). Consider interleaving two butterflies.",
        expected_speedup: 2.0,
    },
    KnownPattern {
        regex: r"remark.*prefetch",
        category: OptCategory::Unknown,
        hint: "Compiler not auto-prefetching. Add __builtin_prefetch or use manual prefetch instructions for polynomial arrays.",
        expected_speedup: 1.5,
    },
    KnownPattern {
        regex: r"SVE.*loop.*vectorized",
        category: OptCategory::Vectorization,
        hint: "SVE2 utilized. Ensure VL-agnostic code for portability across Snapdragon 8 Elite slices.",
        expected_speedup: 1.1,
    },
    KnownPattern {
        regex: r"remark.*not vectorized.*cost-model",
        category: OptCategory::Vectorization,
        hint: "Vectorizer thinks scalar is faster. Check for high-cost instructions in modular reduction. Use faster Barrett/Montgomery logic.",
        expected_speedup: 1.8,
    },
];

/// Match build output against known patterns, return sorted by expected speedup.
pub fn match_patterns(build_output: &str) -> Vec<(&'static KnownPattern, Vec<String>)> {
    let mut results = Vec::new();
    for pat in PATTERNS {
        let re = match Regex::new(pat.regex) {
            Ok(r) => r,
            Err(_) => continue,
        };
        let hits: Vec<String> = build_output
            .lines()
            .filter(|line| re.is_match(line))
            .map(|l| l.to_string())
            .collect();
        if !hits.is_empty() {
            results.push((pat, hits));
        }
    }
    // Sort by expected speedup descending — tackle highest-impact issues first
    results.sort_by(|a, b| {
        b.0.expected_speedup
            .partial_cmp(&a.0.expected_speedup)
            .unwrap()
    });
    results
}
