// crates/andromix-session/src/git.rs
//
// Git integration for Andromix sessions.
// Provides automatic commit checkpoints and file recovery capabilities.

use std::io;
use std::path::PathBuf;
use std::process::Command;

pub struct GitManager {
    repo_root: PathBuf,
    auto_commit: bool,
}

impl GitManager {
    pub fn new(repo_root: impl Into<PathBuf>) -> Self {
        Self {
            repo_root: repo_root.into(),
            auto_commit: true,
        }
    }

    /// Initialize git repo if it doesn't exist, ensure .gitignore is sane.
    pub fn ensure_repo(&self) -> io::Result<GitStatus> {
        let git_dir = self.repo_root.join(".git");

        if !git_dir.exists() {
            // Init new repo
            self.run_git(&["init"])?;
            self.write_gitignore()?;
            self.run_git(&["add", ".gitignore"])?;
            self.run_git(&["commit", "-m", "Initial commit with .gitignore"])?;

            return Ok(GitStatus::Initialized);
        }

        Ok(GitStatus::Ready)
    }

    /// Take a snapshot before the agent starts working.
    pub fn pre_session_snapshot(&self, session_id: &str) -> io::Result<Option<String>> {
        // Check if there are uncommitted changes
        let status = self.run_git(&["status", "--porcelain"])?;

        if !status.trim().is_empty() {
            // There are uncommitted changes — commit them as a checkpoint
            self.run_git(&["add", "-A"])?;
            let msg = format!("checkpoint: pre-session {}", &session_id[..8]);
            self.run_git(&["commit", "-m", &msg])?;

            let hash = self.run_git(&["rev-parse", "--short", "HEAD"])?;
            Ok(Some(hash.trim().to_string()))
        } else {
            Ok(None)
        }
    }

    /// Auto-commit after agent completes work.
    pub fn auto_commit_session(
        &self,
        session_id: &str,
        summary: &SessionCommitInfo,
    ) -> io::Result<CommitResult> {
        if !self.auto_commit {
            return Ok(CommitResult::Skipped("auto-commit disabled".into()));
        }

        // Check what changed
        let status = self.run_git(&["status", "--porcelain"])?;
        if status.trim().is_empty() {
            return Ok(CommitResult::NothingToCommit);
        }

        // Stage everything
        self.run_git(&["add", "-A"])?;

        // Generate commit message
        let message = self.build_commit_message(session_id, summary);

        // Commit
        self.run_git(&["commit", "-m", &message])?;

        let hash = self.run_git(&["rev-parse", "--short", "HEAD"])?;
        let diff_stat = self.run_git(&["diff", "--stat", "HEAD~1..HEAD"])?;

        Ok(CommitResult::Committed {
            hash: hash.trim().to_string(),
            message,
            diff_summary: diff_stat.trim().to_string(),
        })
    }

    /// Recover from agent destruction — show what was deleted and offer restore.
    pub fn show_damage_report(&self) -> io::Result<String> {
        let diff = self.run_git(&["diff", "--stat"])?;
        let deleted = self.run_git(&["diff", "--name-only", "--diff-filter=D"])?;

        let mut report = String::new();
        if !deleted.trim().is_empty() {
            report.push_str("⚠️  DELETED FILES:\n");
            for file in deleted.lines() {
                report.push_str(&format!("  - {}\n", file));
            }
            report.push_str("\nRecover with: git checkout -- <file>\n");
            report.push_str("Recover all:  git checkout -- .\n\n");
        }
        if !diff.trim().is_empty() {
            report.push_str("📊 CHANGES:\n");
            report.push_str(&diff);
        }
        Ok(report)
    }

    /// Take a snapshot before a task starts.
    pub fn pre_task_checkpoint(&self, task_id: &str) -> io::Result<String> {
        self.run_git(&["add", "-A"])?;
        let msg = format!("checkpoint: before task {}", task_id);
        // Use --allow-empty in case no changes were made since last checkpoint
        self.run_git(&["commit", "--allow-empty", "-m", &msg])?;
        let hash = self.run_git(&["rev-parse", "HEAD"])?;
        Ok(hash.trim().to_string())
    }

    /// Rollback to a specific commit hash.
    pub fn rollback_to(&self, hash: &str) -> io::Result<()> {
        self.run_git(&["reset", "--hard", hash])?;
        self.run_git(&["clean", "-fd"])?;
        Ok(())
    }

    /// Check if the project compiles.
    pub fn check_build(&self) -> bool {
        let output = Command::new("cargo")
            .arg("check")
            .current_dir(&self.repo_root)
            .output();

        match output {
            Ok(out) => out.status.success(),
            Err(_) => false,
        }
    }

    /// Check if tests pass.
    pub fn check_tests(&self) -> bool {
        let output = Command::new("cargo")
            .arg("test")
            .arg("--lib") // Run only lib tests for speed
            .current_dir(&self.repo_root)
            .output();

        match output {
            Ok(out) => out.status.success(),
            Err(_) => false,
        }
    }

    /// Check for linting errors.
    pub fn check_lints(&self) -> bool {
        let output = Command::new("cargo")
            .arg("clippy")
            .arg("--")
            .arg("-D")
            .arg("warnings")
            .current_dir(&self.repo_root)
            .output();

        match output {
            Ok(out) => out.status.success(),
            Err(_) => false,
        }
    }

    fn run_git(&self, args: &[&str]) -> io::Result<String> {
        let output = Command::new("git")
            .args(args)
            .current_dir(&self.repo_root)
            .output()?;

        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).to_string())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            Err(io::Error::new(io::ErrorKind::Other, stderr))
        }
    }

    fn write_gitignore(&self) -> io::Result<()> {
        let gitignore = GITIGNORE_TEMPLATE;
        std::fs::write(self.repo_root.join(".gitignore"), gitignore)
    }

    fn build_commit_message(&self, session_id: &str, info: &SessionCommitInfo) -> String {
        let mut msg = String::new();

        // Subject line
        if info.files_modified.is_empty() {
            msg.push_str(&format!(
                "andromix: session {}",
                &session_id[..8.min(session_id.len())]
            ));
        } else if info.files_modified.len() == 1 {
            msg.push_str(&format!("fix: {}", info.files_modified[0]));
        } else {
            msg.push_str(&format!(
                "andromix: {} files across {} turns",
                info.files_modified.len(),
                info.turn_count,
            ));
        }

        // Body
        msg.push_str("\n\n");
        msg.push_str(&format!("Session: {}\n", session_id));
        msg.push_str(&format!("Turns: {}\n", info.turn_count));
        msg.push_str(&format!("Tokens: ~{}\n", info.total_tokens));

        if !info.summary.is_empty() {
            msg.push_str(&format!("\n{}\n", info.summary));
        }

        msg
    }
}

#[derive(Debug)]
pub enum GitStatus {
    Initialized,
    Ready,
}

#[derive(Debug)]
pub enum CommitResult {
    Committed {
        hash: String,
        message: String,
        diff_summary: String,
    },
    NothingToCommit,
    Skipped(String),
}

impl CommitResult {
    pub fn display(&self) -> String {
        match self {
            CommitResult::Committed {
                hash,
                message,
                diff_summary,
            } => {
                let mut s = format!(
                    "✅ Committed: {} — {}",
                    hash,
                    message.lines().next().unwrap_or("")
                );
                if !diff_summary.is_empty() {
                    s.push_str(&format!("\n{}", diff_summary));
                }
                s
            }
            CommitResult::NothingToCommit => "📋 Nothing to commit (working tree clean)".into(),
            CommitResult::Skipped(reason) => format!("⏭️  Commit skipped: {}", reason),
        }
    }
}

pub struct SessionCommitInfo {
    pub turn_count: u32,
    pub total_tokens: u64,
    pub files_modified: Vec<String>,
    pub summary: String,
}

const GITIGNORE_TEMPLATE: &str = r#"# ─── Build Artifacts ─────────────────────────────
/target/
**/target/

# ─── Cargo ───────────────────────────────────────
Cargo.lock

# ─── IDE / Editor ────────────────────────────────
.idea/
.vscode/
*.swp
*.swo
*~

# ─── OS ──────────────────────────────────────────
.DS_Store
Thumbs.db
*.tmp
*.bak

# ─── Andromix Session Data ───────────────────────
# Raw logs can be huge — keep summaries, ignore raw
.andromix/sessions/*/raw.jsonl
.andromix/sessions/*/turns/

# ─── Secrets & Keys ─────────────────────────────
.env
*.key
*.pem
*.p12
api_key*
*secret*
*token*

# ─── Debug / Temp ────────────────────────────────
*.log
core
core.*
debug_*
test_*
temp_*
"#;
