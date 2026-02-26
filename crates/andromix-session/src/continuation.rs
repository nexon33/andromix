// crates/andromix-session/src/continuation.rs
//
// Session Continuation Manager for Andromix.
//
// Handles intelligent session transitions when approaching token/turn limits.
// Extracts task state, creates handoff instructions, and manages clean transitions.

use crate::summary::{KnowledgeCategory, KnowledgeEntry, SessionRecorder, TurnExtract};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContinuationContext {
    pub original_session_id: String,
    pub continuation_sequence: u32,
    pub task_summary: String,
    pub current_objective: String,
    pub completed_steps: Vec<String>,
    pub next_actions: Vec<String>,
    pub key_files: Vec<FileContext>,
    pub known_issues: Vec<String>,
    pub tools_used: HashMap<String, u32>,
    pub estimated_progress: f32, // 0.0 - 1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileContext {
    pub path: String,
    pub role: FileRole,
    pub status: FileStatus,
    pub key_insights: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FileRole {
    MainTarget,    // The primary file being worked on
    Dependency,    // Files that the main target depends on
    Config,        // Configuration files affecting the work
    Test,          // Test files related to the work
    Documentation, // Docs being updated/referenced
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FileStatus {
    Analyzing,   // Currently being analyzed
    InProgress,  // Actively being modified
    Completed,   // Work on this file is done
    Blocked,     // Can't proceed due to dependencies
    NeedsReview, // Needs human review before continuing
}

pub struct ContinuationManager {
    turn_threshold: u32,
    token_threshold: u64,
    progress_analyzer: ProgressAnalyzer,
}

impl ContinuationManager {
    pub fn new() -> Self {
        Self {
            turn_threshold: 35,      // Start planning continuation at 35 turns
            token_threshold: 45_000, // Start planning at 45k tokens
            progress_analyzer: ProgressAnalyzer::new(),
        }
    }

    /// Check if session should start planning continuation
    pub fn should_plan_continuation(&self, recorder: &SessionRecorder) -> bool {
        recorder.turn_count() >= self.turn_threshold
            || recorder.total_tokens() >= self.token_threshold
    }

    /// Extract continuation context from session state
    pub fn extract_continuation_context(
        &self,
        recorder: &SessionRecorder,
        user_request: &str,
    ) -> anyhow::Result<ContinuationContext> {
        let extracts = recorder.get_extracts(); // We'll need to add this method
        let knowledge = recorder.extract_knowledge();

        let analysis = self.progress_analyzer.analyze_session_progress(
            recorder.session_id(),
            &extracts,
            &knowledge,
            user_request,
        )?;

        Ok(ContinuationContext {
            original_session_id: recorder.session_id().to_string(),
            continuation_sequence: analysis.continuation_sequence,
            task_summary: analysis.task_summary,
            current_objective: analysis.current_objective,
            completed_steps: analysis.completed_steps,
            next_actions: analysis.next_actions,
            key_files: analysis.key_files,
            known_issues: analysis.known_issues,
            tools_used: analysis.tools_used,
            estimated_progress: analysis.estimated_progress,
        })
    }

    /// Generate handoff instructions for the next session
    pub fn generate_handoff_instructions(&self, context: &ContinuationContext) -> String {
        let mut instructions = String::new();

        instructions.push_str(&format!(
            "# 🔄 Session Continuation #{}\n\n",
            context.continuation_sequence + 1
        ));

        instructions.push_str(&format!(
            "**Original Session:** {}\n",
            &context.original_session_id[..8.min(context.original_session_id.len())]
        ));

        instructions.push_str(&format!(
            "**Progress:** {:.0}% complete\n\n",
            context.estimated_progress * 100.0
        ));

        instructions.push_str("## 🎯 Current Objective\n\n");
        instructions.push_str(&context.current_objective);
        instructions.push_str("\n\n");

        if !context.completed_steps.is_empty() {
            instructions.push_str("## ✅ Completed Steps\n\n");
            for step in &context.completed_steps {
                instructions.push_str(&format!("- {}\n", step));
            }
            instructions.push_str("\n");
        }

        if !context.next_actions.is_empty() {
            instructions.push_str("## 🔧 Next Actions\n\n");
            for (i, action) in context.next_actions.iter().enumerate() {
                instructions.push_str(&format!("{}. {}\n", i + 1, action));
            }
            instructions.push_str("\n");
        }

        if !context.key_files.is_empty() {
            instructions.push_str("## 📁 Key Files\n\n");
            for file in &context.key_files {
                let status_emoji = match file.status {
                    FileStatus::Analyzing => "🔍",
                    FileStatus::InProgress => "🔧",
                    FileStatus::Completed => "✅",
                    FileStatus::Blocked => "🚫",
                    FileStatus::NeedsReview => "👀",
                };

                let role_description = match file.role {
                    FileRole::MainTarget => "Main target",
                    FileRole::Dependency => "Dependency",
                    FileRole::Config => "Config",
                    FileRole::Test => "Test",
                    FileRole::Documentation => "Documentation",
                };

                instructions.push_str(&format!(
                    "- {} **{}** ({} - {:?})\n",
                    status_emoji, file.path, role_description, file.status
                ));

                if !file.key_insights.is_empty() {
                    for insight in &file.key_insights {
                        instructions.push_str(&format!("  - {}\n", insight));
                    }
                }
            }
            instructions.push_str("\n");
        }

        if !context.known_issues.is_empty() {
            instructions.push_str("## ⚠️ Known Issues\n\n");
            for issue in &context.known_issues {
                instructions.push_str(&format!("- {}\n", issue));
            }
            instructions.push_str("\n");
        }

        instructions.push_str("## 🛠️ Tools Used\n\n");
        for (tool, count) in &context.tools_used {
            instructions.push_str(&format!("- {}: {} times\n", tool, count));
        }

        instructions.push_str("\n---\n\n");
        instructions.push_str("**Instructions for continuation:** Start by reviewing the key files and current objective. ");
        instructions.push_str("Focus on the next actions listed above. ");
        instructions.push_str("If you encounter issues, refer to the known issues section.\n");

        instructions
    }
}

// Internal progress analysis
struct ProgressAnalyzer {
    continuations_dir: std::path::PathBuf,
}

#[derive(Debug)]
struct ProgressAnalysis {
    continuation_sequence: u32,
    task_summary: String,
    current_objective: String,
    completed_steps: Vec<String>,
    next_actions: Vec<String>,
    key_files: Vec<FileContext>,
    known_issues: Vec<String>,
    tools_used: HashMap<String, u32>,
    estimated_progress: f32,
}

impl ProgressAnalyzer {
    fn new() -> Self {
        let continuations_dir = dirs::home_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join(".andromix")
            .join("continuations");
        Self { continuations_dir }
    }

    /// Load the highest continuation sequence number for a session by scanning
    /// saved continuation files.
    fn load_continuation_sequence(&self, session_id: &str) -> u32 {
        let mut max_seq = 0u32;
        if let Ok(entries) = std::fs::read_dir(&self.continuations_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                // Files are named: {session_id}.json or {session_id}_seq{N}.json
                if name_str.starts_with(session_id) && name_str.ends_with(".json") {
                    if let Ok(content) = std::fs::read_to_string(entry.path()) {
                        if let Ok(ctx) = serde_json::from_str::<ContinuationContext>(&content) {
                            max_seq = max_seq.max(ctx.continuation_sequence);
                        }
                    }
                }
            }
        }
        max_seq
    }

    fn analyze_session_progress(
        &self,
        session_id: &str,
        extracts: &[TurnExtract],
        knowledge: &[KnowledgeEntry],
        original_request: &str,
    ) -> anyhow::Result<ProgressAnalysis> {
        let mut tools_used = HashMap::new();
        let mut files_encountered = HashMap::new();
        let mut completed_steps = Vec::new();
        let mut known_issues = Vec::new();

        // Analyze turn extracts
        for extract in extracts {
            // Count tool usage
            for file in &extract.files_touched {
                *files_encountered.entry(file.clone()).or_insert(0) += 1;

                // Extract tool name from file strings like "bash: cargo build"
                if let Some(tool) = file.split(':').next() {
                    *tools_used.entry(tool.to_string()).or_insert(0) += 1;
                }
            }

            // Extract completed steps from findings
            for finding in &extract.findings {
                if finding.contains("✅")
                    || finding.contains("Fixed")
                    || finding.contains("Completed")
                {
                    completed_steps.push(finding.clone());
                }
            }

            // Extract known issues from errors
            for error in &extract.errors {
                known_issues.push(format!("Error: {}", error));
            }
        }

        // Analyze knowledge entries
        let mut key_files = Vec::new();
        for entry in knowledge {
            match entry.category {
                KnowledgeCategory::Architecture | KnowledgeCategory::BugAnalysis => {
                    // Key files are those mentioned in important knowledge entries
                    if files_encountered.contains_key(&entry.subject) {
                        let role = match entry.category {
                            KnowledgeCategory::Architecture => FileRole::Dependency,
                            KnowledgeCategory::BugAnalysis => FileRole::MainTarget,
                            _ => FileRole::Dependency,
                        };

                        key_files.push(FileContext {
                            path: entry.subject.clone(),
                            role,
                            status: FileStatus::InProgress, // Default assumption
                            key_insights: vec![entry.content.clone()],
                        });
                    }
                }
                _ => {}
            }
        }

        // Generate current objective and next actions based on recent activity
        let current_objective = self.infer_current_objective(extracts, original_request);
        let next_actions = self.suggest_next_actions(extracts, &known_issues);

        // Estimate progress (very rough heuristic)
        let progress = self.estimate_progress(&completed_steps, &known_issues, extracts.len());

        // Load previous continuation sequence and increment
        let prev_seq = self.load_continuation_sequence(session_id);

        Ok(ProgressAnalysis {
            continuation_sequence: prev_seq + 1,
            task_summary: format!("Working on: {}", original_request),
            current_objective,
            completed_steps,
            next_actions,
            key_files,
            known_issues,
            tools_used,
            estimated_progress: progress,
        })
    }

    fn infer_current_objective(&self, extracts: &[TurnExtract], original_request: &str) -> String {
        // Look at the most recent actions to infer what we're currently doing
        if let Some(latest) = extracts.last() {
            if !latest.findings.is_empty() {
                return format!(
                    "Continue working based on recent finding: {}",
                    latest.findings[0]
                );
            }
            if !latest.files_touched.is_empty() {
                return format!("Continue working with: {}", latest.files_touched[0]);
            }
        }

        format!("Continue working on: {}", original_request)
    }

    fn suggest_next_actions(
        &self,
        extracts: &[TurnExtract],
        known_issues: &[String],
    ) -> Vec<String> {
        let mut actions = Vec::new();

        // If there are known issues, prioritize fixing them
        if !known_issues.is_empty() {
            actions.push("Address the known issues listed above".to_string());
        }

        // Look at recent activity patterns
        if let Some(latest) = extracts.last() {
            if !latest.errors.is_empty() {
                actions.push("Debug and fix the recent errors".to_string());
            }
        }

        // Generic fallback actions
        if actions.is_empty() {
            actions.push("Continue with the next logical step in the task".to_string());
            actions.push("Review the key files for any remaining work".to_string());
        }

        actions
    }

    fn estimate_progress(
        &self,
        completed_steps: &[String],
        known_issues: &[String],
        turn_count: usize,
    ) -> f32 {
        // Very rough heuristic:
        // - Completed steps increase progress
        // - Known issues decrease progress
        // - More turns generally means more progress (diminishing returns)

        let completion_score = completed_steps.len() as f32 * 0.2;
        let issue_penalty = known_issues.len() as f32 * 0.1;
        let turn_progress = (turn_count as f32 / 50.0).min(1.0) * 0.3;

        (completion_score + turn_progress - issue_penalty)
            .max(0.0)
            .min(1.0)
    }
}

impl Default for ContinuationManager {
    fn default() -> Self {
        Self::new()
    }
}
