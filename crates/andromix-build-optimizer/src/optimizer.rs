use crate::grep::{AnalysisReport, GrepPipeline};
use crate::record::{log_training_pair, ArchInfo, BuildRecord, TrainingPair};
use andromix_api::client::LlmProvider;
use andromix_core::types::{ContentBlock, Message, Role, SystemPrompt, ToolDefinition};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use tokio::process::Command;
use tracing::{info, warn};

/// The main optimization driver.
pub struct BuildOptimizer {
    llm: Box<dyn LlmProvider>,
    arch: ArchInfo,
    training_log: String,
    pipeline: GrepPipeline,
}

impl BuildOptimizer {
    pub fn new(llm: Box<dyn LlmProvider>, arch: ArchInfo, training_log: impl Into<String>) -> Self {
        Self {
            llm,
            arch,
            training_log: training_log.into(),
            pipeline: GrepPipeline::new(),
        }
    }

    /// Run one full optimization cycle:
    ///   1. Capture build output
    ///   2. Grep for known patterns (multi-stage pipeline)
    ///   3. LLM analysis of unknowns
    ///   4. Return analysis for the caller to act on
    pub async fn analyze_build(&self, build_cmd: &str) -> Result<BuildAnalysis> {
        info!("🔨 Running build: {}", build_cmd);
        let output = Command::new("sh")
            .arg("-c")
            .arg(build_cmd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await?;

        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let combined = format!("{}\n{}", stdout, stderr);

        // Stage 1-3: Multi-stage pipeline analysis
        let report = self.pipeline.analyze(&combined);

        info!("📊 Pipeline Summary: {}", report.summary);
        for f in &report.findings {
            info!(
                "  • [{}] Priority: {} — Function: {:?}",
                f.category,
                f.priority,
                f.context.as_ref().and_then(|c| c.function_name.clone())
            );
        }

        // Stage 4: LLM analysis for top findings
        let findings_json =
            serde_json::to_string_pretty(&report.findings[..report.findings.len().min(3)])?;

        let llm_prompt = format!(
            "You are an expert in FHE (Fully Homomorphic Encryption) kernel optimization for {}.\n\
             The following is the Rust compiler output analysis from building an NTT kernel:\n\n\
             ```json\n{}\n```\n\n\
             Compiler Summary: {}\n\n\
             Identify the top 1-2 highest-impact optimizations based on these findings. For each:\n\
             1. Exact code change needed (be specific, targeting the identified functions/loops)\n\
             2. Why this enables vectorization or reduces cycles\n\
             3. Expected speedup estimate\n\
             Be concise. Focus on NTT/polynomial arithmetic correctness.",
            self.arch.triple, findings_json, report.summary,
        );

        let messages = vec![Message {
            role: Role::User,
            content: vec![ContentBlock::Text { text: llm_prompt }],
        }];
        let system = vec![SystemPrompt::new("You are a compiler optimization expert specializing in FHE/NTT on mobile ARM hardware.")];
        let tools: Vec<ToolDefinition> = vec![];

        let mut rx = self.llm.stream_message(&system, &messages, &tools).await?;
        let mut llm_analysis = String::new();

        use andromix_api::stream::StreamEvent;
        while let Some(event) = rx.recv().await {
            match event {
                StreamEvent::TextDelta(t) => llm_analysis.push_str(&t),
                StreamEvent::MessageComplete { .. } => break,
                _ => {}
            }
        }

        Ok(BuildAnalysis {
            compiler_output: combined,
            report,
            llm_analysis,
            success: output.status.success(),
        })
    }

    /// After applying a patch and benchmarking, log the training pair.
    pub fn record_improvement(
        &self,
        analysis: &BuildAnalysis,
        patch: String,
        speedup: f32,
        correctness: bool,
    ) -> Result<()> {
        // Only log improvements — don't pollute training data with regressions
        if !correctness || speedup < 1.05 {
            warn!(
                "⏭ Skipping training log: speedup={:.2}x correctness={}",
                speedup, correctness
            );
            return Ok(());
        }

        let pair = TrainingPair {
            compiler_output_excerpt: analysis.compiler_output
                [..analysis.compiler_output.len().min(2000)]
                .to_string(),
            arch: self.arch.clone(),
            patch,
            speedup,
            correctness,
        };
        log_training_pair(&pair, &self.training_log)?;
        info!(
            "✅ Logged training pair: {:.2}x speedup on {}",
            speedup, self.arch.triple
        );
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct BuildAnalysis {
    pub compiler_output: String,
    pub report: AnalysisReport,
    pub llm_analysis: String,
    pub success: bool,
}
