// crates/andromix-session/src/summary.rs
//
// Incremental session summarization for Andromix.
//
// Captures rich analytical output as the agent works — codebase analysis,
// data flow tracing, bug diagnoses, architectural observations. This module
// prevents knowledge loss when sessions hit token limits or corrupt.

use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

// ─── Core Types ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnRecord {
    pub turn_number: u32,
    pub timestamp: u64,
    pub role: String,    // "user", "assistant", "tool_result"
    pub content: String, // raw text content
    pub tool_calls: Vec<ToolCallRecord>,
    pub token_count_estimate: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallRecord {
    pub tool_name: String,   // "Read", "Write", "Edit", "Bash", "Grep"
    pub tool_input: String,  // file path, command, pattern, etc.
    pub tool_output: String, // result (truncated if huge)
    pub success: bool,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnExtract {
    pub turn_number: u32,
    pub timestamp: u64,
    pub action_summary: String,     // what the agent did (1-2 lines)
    pub findings: Vec<String>,      // key observations/discoveries
    pub files_touched: Vec<String>, // files read, written, edited
    pub errors: Vec<String>,        // any errors encountered
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeEntry {
    pub session_id: String,
    pub timestamp: u64,
    pub category: KnowledgeCategory,
    pub subject: String, // e.g. "agent.rs", "tool_use protocol", "input handler"
    pub content: String, // the actual knowledge/observation
    pub confidence: f32, // 0.0-1.0, how certain the agent seemed
    pub source_turns: Vec<u32>, // which turns contributed to this knowledge
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum KnowledgeCategory {
    Architecture,  // how the codebase is structured
    DataFlow,      // how data moves between components
    BugAnalysis,   // diagnosis of a specific bug
    FixApplied,    // a fix that was successfully applied
    Dependency,    // information about deps/versions
    ApiProtocol,   // API behavior, message format, etc.
    Performance,   // perf observations
    ToolBehavior,  // observations about tools/capabilities
    SelfExtension, // agent's attempts to create new tools
}

// ─── Session Annotation ─────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionAnnotation {
    pub quality: SessionQuality,
    pub tags: Vec<String>,
    pub notes: String,
    pub annotated_at: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum SessionQuality {
    /// Excellent session — use for training
    Good,
    /// Session had issues — exclude from training
    Bad,
    /// Mixed quality — needs manual review
    Mixed,
    /// Not yet reviewed
    Unreviewed,
}

impl std::fmt::Display for SessionQuality {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Good => write!(f, "✅ good"),
            Self::Bad => write!(f, "❌ bad"),
            Self::Mixed => write!(f, "⚠️ mixed"),
            Self::Unreviewed => write!(f, "⬜ unreviewed"),
        }
    }
}

// ─── Session Recorder ──────────────────────────────────────────────────────
//
// Append-only recorder that captures every turn as it happens.
// Designed to be crash-safe: each write is a complete JSONL line
// flushed immediately, so partial sessions are still recoverable.

pub struct SessionRecorder {
    session_id: String,
    base_dir: PathBuf,
    raw_log: BufWriter<File>,
    turn_count: u32,
    extracts: Vec<TurnExtract>,
    total_tokens: u64,
    /// Session cost in USD (set before finalize)
    cost_usd: Option<f64>,
    /// Per-model cost breakdown: (model, input_tokens, output_tokens, cost_usd)
    model_costs: Vec<(String, u64, u64, f64)>,
    /// Session quality annotation (set via /annotate command)
    annotation: Option<SessionAnnotation>,
}

impl SessionRecorder {
    pub fn new(session_id: &str) -> io::Result<Self> {
        let base_dir = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".andromix")
            .join("sessions")
            .join(session_id);

        fs::create_dir_all(&base_dir)?;
        fs::create_dir_all(base_dir.join("turns"))?;

        let raw_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(base_dir.join("raw.jsonl"))?;

        Ok(Self {
            session_id: session_id.to_string(),
            base_dir,
            raw_log: BufWriter::new(raw_file),
            turn_count: 0,
            extracts: Vec::new(),
            total_tokens: 0,
            cost_usd: None,
            model_costs: Vec::new(),
            annotation: None,
        })
    }

    /// Record a complete turn (assistant message + tool calls + results).
    /// Appends to raw log immediately and extracts key information.
    pub fn record_turn(&mut self, turn: &TurnRecord) -> io::Result<()> {
        // 1. Append raw record (crash-safe: one complete JSON line)
        let json =
            serde_json::to_string(turn).map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        writeln!(self.raw_log, "{}", json)?;
        self.raw_log.flush()?;

        // 2. Extract key information from this turn
        let extract = self.extract_turn(turn);

        // 3. Save per-turn extract
        let extract_path = self
            .base_dir
            .join("turns")
            .join(format!("{:04}.json", turn.turn_number));
        let extract_json = serde_json::to_string_pretty(&extract)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        fs::write(&extract_path, extract_json)?;

        self.extracts.push(extract);
        self.turn_count += 1;
        self.total_tokens += turn.token_count_estimate as u64;

        // 4. Generate rolling summary every 5 turns
        if self.turn_count % 5 == 0 {
            self.update_summary()?;
        }

        Ok(())
    }

    /// Extract the important bits from a turn without using an LLM.
    /// This is fast, local, and always available.
    fn extract_turn(&self, turn: &TurnRecord) -> TurnExtract {
        let mut findings = Vec::new();
        let mut files_touched = Vec::new();
        let mut errors = Vec::new();

        for tc in &turn.tool_calls {
            // Track files
            match tc.tool_name.as_str() {
                "Read" | "Write" | "Edit" => {
                    files_touched.push(tc.tool_input.clone());
                }
                "Grep" => {
                    // Extract the file/pattern info
                    files_touched.push(format!("grep: {}", tc.tool_input));
                }
                "Bash" => {
                    files_touched.push(format!("bash: {}", truncate(&tc.tool_input, 80)));
                }
                other => {
                    // Unknown/invented tool — this is a self-extension attempt!
                    findings.push(format!(
                        "SELF-EXTENSION: Agent attempted to use non-existent tool '{}'",
                        other
                    ));
                }
            }

            if !tc.success {
                errors.push(format!(
                    "{}: {}",
                    tc.tool_name,
                    truncate(&tc.tool_output, 200)
                ));
            }
        }

        // Extract findings from assistant prose
        // Look for patterns that indicate discoveries/analysis
        for line in turn.content.lines() {
            let trimmed = line.trim();
            // Lines starting with emoji or markers often contain key findings
            if trimmed.starts_with("🎯")
                || trimmed.starts_with("🔧")
                || trimmed.starts_with("💥")
                || trimmed.starts_with("✅")
                || trimmed.starts_with("⚠️")
                || trimmed.starts_with("Found")
                || trimmed.starts_with("The ")
                    && (trimmed.contains("issue")
                        || trimmed.contains("bug")
                        || trimmed.contains("fix")
                        || trimmed.contains("error"))
            {
                findings.push(truncate(trimmed, 200));
            }
        }

        // Build action summary from tool calls
        let action_summary = if turn.tool_calls.is_empty() {
            truncate(&turn.content, 150)
        } else {
            let actions: Vec<String> = turn
                .tool_calls
                .iter()
                .map(|tc| format!("[{}] {}", tc.tool_name, truncate(&tc.tool_input, 60)))
                .collect();
            actions.join(" → ")
        };

        TurnExtract {
            turn_number: turn.turn_number,
            timestamp: turn.timestamp,
            action_summary,
            findings,
            files_touched,
            errors,
        }
    }

    /// Update the rolling session summary.
    /// This builds a markdown summary from all extracts so far.
    fn update_summary(&self) -> io::Result<()> {
        let mut md = String::new();

        md.push_str(&format!("# Session: {}\n\n", self.session_id));
        md.push_str(&format!(
            "**Turns:** {} | **Tokens:** ~{} | **Updated:** {}\n\n",
            self.turn_count,
            self.total_tokens,
            now_iso()
        ));

        // Files touched (deduplicated)
        let mut all_files: Vec<&str> = self
            .extracts
            .iter()
            .flat_map(|e| e.files_touched.iter().map(|s| s.as_str()))
            .collect();
        all_files.sort();
        all_files.dedup();

        if !all_files.is_empty() {
            md.push_str("## Files Touched\n\n");
            for f in &all_files {
                md.push_str(&format!("- {}\n", f));
            }
            md.push('\n');
        }

        // Key findings
        let all_findings: Vec<&str> = self
            .extracts
            .iter()
            .flat_map(|e| e.findings.iter().map(|s| s.as_str()))
            .collect();

        if !all_findings.is_empty() {
            md.push_str("## Key Findings\n\n");
            for f in &all_findings {
                md.push_str(&format!("- {}\n", f));
            }
            md.push('\n');
        }

        // Errors encountered
        let all_errors: Vec<&str> = self
            .extracts
            .iter()
            .flat_map(|e| e.errors.iter().map(|s| s.as_str()))
            .collect();

        if !all_errors.is_empty() {
            md.push_str("## Errors\n\n");
            for e in &all_errors {
                md.push_str(&format!("- {}\n", e));
            }
            md.push('\n');
        }

        // Self-extension attempts
        let extensions: Vec<&str> = all_findings
            .iter()
            .filter(|f| f.starts_with("SELF-EXTENSION"))
            .copied()
            .collect();

        if !extensions.is_empty() {
            md.push_str("## Self-Extension Attempts\n\n");
            for e in &extensions {
                md.push_str(&format!("- {}\n", e));
            }
            md.push('\n');
        }

        // Turn-by-turn timeline
        md.push_str("## Timeline\n\n");
        for extract in &self.extracts {
            md.push_str(&format!(
                "**Turn {}**: {}\n",
                extract.turn_number, extract.action_summary
            ));
            if !extract.findings.is_empty() {
                for f in &extract.findings {
                    md.push_str(&format!("  - {}\n", f));
                }
            }
        }

        fs::write(self.base_dir.join("summary.md"), md)?;
        Ok(())
    }

    /// Extract structured knowledge entries from the session.
    /// Call this at session end or periodically.
    pub fn extract_knowledge(&self) -> Vec<KnowledgeEntry> {
        let mut entries = Vec::new();
        let ts = now_unix();

        // Scan extracts for knowledge-worthy findings
        for extract in &self.extracts {
            for finding in &extract.findings {
                let category = categorize_finding(finding);
                if let Some(cat) = category {
                    entries.push(KnowledgeEntry {
                        session_id: self.session_id.clone(),
                        timestamp: ts,
                        category: cat,
                        subject: extract
                            .files_touched
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "general".to_string()),
                        content: finding.clone(),
                        confidence: 0.7, // default; could be refined
                        source_turns: vec![extract.turn_number],
                    });
                }
            }
        }

        entries
    }

    /// Save knowledge entries to the project-level knowledge base.
    pub fn save_knowledge(&self, entries: &[KnowledgeEntry]) -> io::Result<()> {
        let kb_path = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".andromix")
            .join("knowledge.jsonl");

        let mut file = OpenOptions::new().create(true).append(true).open(kb_path)?;

        for entry in entries {
            let json = serde_json::to_string(entry)
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
            writeln!(file, "{}", json)?;
        }

        Ok(())
    }

    /// Finalize the session. Generates final summary and extracts knowledge.
    pub fn finalize(&mut self) -> io::Result<()> {
        self.update_summary()?;

        let knowledge = self.extract_knowledge();
        if !knowledge.is_empty() {
            self.save_knowledge(&knowledge)?;
        }

        // Write session metadata (including cost and annotation)
        let model_costs_json: Vec<serde_json::Value> = self
            .model_costs
            .iter()
            .map(|(model, input, output, cost)| {
                serde_json::json!({
                    "model": model,
                    "input_tokens": input,
                    "output_tokens": output,
                    "cost_usd": cost,
                })
            })
            .collect();

        let meta = serde_json::json!({
            "session_id": self.session_id,
            "total_turns": self.turn_count,
            "total_tokens_estimate": self.total_tokens,
            "cost_usd": self.cost_usd,
            "model_costs": model_costs_json,
            "annotation": self.annotation,
            "knowledge_entries": knowledge.len(),
            "finalized_at": now_iso(),
        });

        fs::write(
            self.base_dir.join("meta.json"),
            serde_json::to_string_pretty(&meta)
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?,
        )?;

        Ok(())
    }

    pub fn turn_count(&self) -> u32 {
        self.turn_count
    }

    pub fn total_tokens(&self) -> u64 {
        self.total_tokens
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn get_extracts(&self) -> &[TurnExtract] {
        &self.extracts
    }

    /// Set session cost data (called from Agent before finalize)
    pub fn set_cost(&mut self, total_cost: f64, model_costs: Vec<(String, u64, u64, f64)>) {
        self.cost_usd = Some(total_cost);
        self.model_costs = model_costs;
    }

    /// Set session annotation (called from /annotate command)
    pub fn set_annotation(&mut self, annotation: SessionAnnotation) {
        self.annotation = Some(annotation);
    }

    /// Get session base directory (for export pipeline)
    pub fn base_dir(&self) -> &PathBuf {
        &self.base_dir
    }
}

// ─── Helpers ───────────────────────────────────────────────────────────────

fn truncate(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..s.floor_char_boundary(max_len)])
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn now_iso() -> String {
    // Simple timestamp without pulling in chrono
    let secs = now_unix();
    format!("{}", secs) // Replace with proper formatting if chrono is available
}

fn categorize_finding(finding: &str) -> Option<KnowledgeCategory> {
    let lower = finding.to_lowercase();

    if lower.contains("self-extension") || lower.contains("non-existent tool") {
        Some(KnowledgeCategory::SelfExtension)
    } else if lower.contains("architecture")
        || lower.contains("structure")
        || lower.contains("module")
        || lower.contains("crate")
    {
        Some(KnowledgeCategory::Architecture)
    } else if lower.contains("data flow")
        || lower.contains("passes")
        || lower.contains("from") && lower.contains("to")
    {
        Some(KnowledgeCategory::DataFlow)
    } else if lower.contains("bug")
        || lower.contains("panic")
        || lower.contains("crash")
        || lower.contains("issue")
    {
        Some(KnowledgeCategory::BugAnalysis)
    } else if lower.contains("fixed") || lower.contains("fix ") || lower.contains("resolved") {
        Some(KnowledgeCategory::FixApplied)
    } else if lower.contains("version") || lower.contains("dependency") || lower.contains("cargo") {
        Some(KnowledgeCategory::Dependency)
    } else if lower.contains("api") || lower.contains("protocol") || lower.contains("message") {
        Some(KnowledgeCategory::ApiProtocol)
    } else if lower.contains("slow") || lower.contains("token") || lower.contains("performance") {
        Some(KnowledgeCategory::Performance)
    } else {
        None // Not knowledge-worthy enough to categorize
    }
}

// ─── Post-hoc Session Annotation ────────────────────────────────────────────
//
// Annotate existing sessions by updating their meta.json.
// Used via /annotate command in the REPL.

/// Annotate an existing session's meta.json with quality rating and notes
pub fn annotate_session(
    session_id: &str,
    quality: SessionQuality,
    tags: Vec<String>,
    notes: String,
) -> io::Result<()> {
    let meta_path = sessions_base_dir().join(session_id).join("meta.json");

    let mut meta: serde_json::Value = if meta_path.exists() {
        let content = fs::read_to_string(&meta_path)?;
        serde_json::from_str(&content).unwrap_or_else(|_| serde_json::json!({}))
    } else {
        serde_json::json!({ "session_id": session_id })
    };

    let annotation = SessionAnnotation {
        quality,
        tags,
        notes,
        annotated_at: now_unix(),
    };

    meta["annotation"] =
        serde_json::to_value(&annotation).map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;

    fs::create_dir_all(meta_path.parent().unwrap())?;
    fs::write(
        &meta_path,
        serde_json::to_string_pretty(&meta).map_err(|e| io::Error::new(io::ErrorKind::Other, e))?,
    )?;

    Ok(())
}

/// List sessions with their annotations
pub fn list_annotated_sessions() -> io::Result<Vec<(String, Option<SessionAnnotation>, Option<f64>)>>
{
    let base = sessions_base_dir();
    if !base.exists() {
        return Ok(Vec::new());
    }

    let mut results = Vec::new();
    for entry in fs::read_dir(&base)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let session_id = entry.file_name().to_string_lossy().to_string();
        let meta_path = entry.path().join("meta.json");

        let (annotation, cost) = if meta_path.exists() {
            let content = fs::read_to_string(&meta_path).unwrap_or_default();
            let meta: serde_json::Value = serde_json::from_str(&content).unwrap_or_default();
            let ann = meta
                .get("annotation")
                .and_then(|v| serde_json::from_value::<SessionAnnotation>(v.clone()).ok());
            let cost = meta.get("cost_usd").and_then(|v| v.as_f64());
            (ann, cost)
        } else {
            (None, None)
        };

        results.push((session_id, annotation, cost));
    }

    results.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(results)
}

// ─── Export Pipeline ────────────────────────────────────────────────────────
//
// Converts raw api_pairs.jsonl → filtered/cleaned training data.
// Output format: one JSON object per line with {messages, model, metadata}.
// Filters out bad-annotated sessions, error-only turns, etc.

/// Export training data from all sessions (or filtered by quality)
pub fn export_training_data(
    output_path: &std::path::Path,
    filter: Option<SessionQuality>,
) -> io::Result<ExportStats> {
    let base = sessions_base_dir();
    if !base.exists() {
        return Ok(ExportStats::default());
    }

    let mut stats = ExportStats::default();
    let mut output = BufWriter::new(File::create(output_path)?);

    for entry in fs::read_dir(&base)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }

        let session_dir = entry.path();
        let session_id = entry.file_name().to_string_lossy().to_string();

        // Check annotation filter
        let meta_path = session_dir.join("meta.json");
        let (annotation, session_cost) = if meta_path.exists() {
            let content = fs::read_to_string(&meta_path).unwrap_or_default();
            let meta: serde_json::Value = serde_json::from_str(&content).unwrap_or_default();
            let ann = meta
                .get("annotation")
                .and_then(|v| serde_json::from_value::<SessionAnnotation>(v.clone()).ok());
            let cost = meta.get("cost_usd").and_then(|v| v.as_f64());
            (ann, cost)
        } else {
            (None, None)
        };

        // Apply filter: skip bad sessions, only include matching quality
        if let Some(ref filter_quality) = filter {
            let session_quality = annotation
                .as_ref()
                .map(|a| a.quality)
                .unwrap_or(SessionQuality::Unreviewed);
            if session_quality != *filter_quality {
                stats.sessions_skipped += 1;
                continue;
            }
        } else {
            // Default: skip explicitly bad sessions
            if annotation.as_ref().map(|a| a.quality) == Some(SessionQuality::Bad) {
                stats.sessions_skipped += 1;
                continue;
            }
        }

        // Read api_pairs.jsonl
        let api_pairs_path = session_dir.join("api_pairs.jsonl");
        if !api_pairs_path.exists() {
            stats.sessions_skipped += 1;
            continue;
        }

        let content = fs::read_to_string(&api_pairs_path)?;
        stats.sessions_exported += 1;
        if let Some(cost) = session_cost {
            stats.total_cost += cost;
        }

        for line in content.lines() {
            if line.trim().is_empty() {
                continue;
            }

            let pair: serde_json::Value = match serde_json::from_str(line) {
                Ok(v) => v,
                Err(_) => {
                    stats.pairs_skipped += 1;
                    continue;
                }
            };

            // Skip pairs where the response is only errors
            let response = pair.get("response");
            let stop_reason = pair
                .get("stop_reason")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if stop_reason == "Error" || stop_reason.contains("error") {
                stats.pairs_skipped += 1;
                continue;
            }

            // Convert to training format:
            // { "messages": [...], "model": "...", "session_id": "...", "metadata": {...} }
            let training_record = serde_json::json!({
                "messages": pair.get("messages"),
                "system": pair.get("system"),
                "response": response,
                "model": pair.get("model"),
                "session_id": session_id,
                "metadata": {
                    "stop_reason": stop_reason,
                    "input_tokens": pair.get("input_tokens"),
                    "output_tokens": pair.get("output_tokens"),
                    "annotation": annotation.as_ref().map(|a| format!("{}", a.quality)),
                    "session_cost": session_cost,
                    "timestamp": pair.get("ts"),
                }
            });

            writeln!(output, "{}", training_record)?;
            stats.pairs_exported += 1;
        }
    }

    output.flush()?;
    Ok(stats)
}

#[derive(Debug, Default)]
pub struct ExportStats {
    pub sessions_exported: usize,
    pub sessions_skipped: usize,
    pub pairs_exported: usize,
    pub pairs_skipped: usize,
    pub total_cost: f64,
}

impl std::fmt::Display for ExportStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "📦 Export: {} sessions ({} skipped), {} pairs ({} skipped), ${:.2} total cost",
            self.sessions_exported,
            self.sessions_skipped,
            self.pairs_exported,
            self.pairs_skipped,
            self.total_cost
        )
    }
}

fn sessions_base_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".andromix")
        .join("sessions")
}
