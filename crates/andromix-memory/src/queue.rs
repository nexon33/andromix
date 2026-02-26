//! Persistent work queue backed by SQLite with FTS5 mining.
//!
//! Architecture — intentionally simple:
//!   - `WorkQueue`   — SQLite-backed store. No LLM dependency. No async magic.
//!                     Insert jobs, claim next ready job, mark done/failed.
//!   - `WorkItem`    — A job: kind + JSON payload + priority + status + result.
//!   - `MineResult`  — A row returned from FTS5 full-text search over results.
//!   - `is_charging` — Reads `termux-battery-status`; background jobs only run
//!                     when the phone is plugged in.
//!
//! The caller (agent loop or background tokio task) drives execution:
//!
//! ```rust
//! let queue = WorkQueue::open("~/.andromix/queue.db")?;
//! while let Some(item) = queue.claim_next(is_charging())? {
//!     let result = run_job(&item).await?;
//!     queue.complete(&item.id, &result)?;
//! }
//! ```
//!
//! Mining accumulated results:
//!
//! ```rust
//! let hits = queue.mine("NTT butterfly aliasing", 20)?;
//! ```

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
use chrono::Utc;
use uuid::Uuid;

// ── Priority ────────────────────────────────────────────────────────────────

/// Job priority. Lower number = higher urgency.
/// `Background` jobs (100) are skipped unless the device is charging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Priority {
    Critical   = 0,
    High       = 25,
    Medium     = 50,
    Low        = 75,
    Background = 100,  // only runs when charging
}

impl Priority {
    pub fn from_str(s: &str) -> Self {
        match s {
            "critical"   => Self::Critical,
            "high"       => Self::High,
            "low"        => Self::Low,
            "background" => Self::Background,
            _            => Self::Medium,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Critical   => "critical",
            Self::High       => "high",
            Self::Medium     => "medium",
            Self::Low        => "low",
            Self::Background => "background",
        }
    }
}

// ── Status ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Pending,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl Status {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Pending   => "pending",
            Self::Running   => "running",
            Self::Done      => "done",
            Self::Failed    => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    fn from_str(s: &str) -> Self {
        match s {
            "running"   => Self::Running,
            "done"      => Self::Done,
            "failed"    => Self::Failed,
            "cancelled" => Self::Cancelled,
            _           => Self::Pending,
        }
    }
}

// ── WorkItem ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkItem {
    pub id: String,
    /// Kind of job: "research", "mine", "optimize", "embed", "summarize", etc.
    pub kind: String,
    /// Arbitrary JSON payload — the LLM prompt, file path, query, etc.
    pub payload: serde_json::Value,
    pub priority: Priority,
    pub status: Status,
    /// Comma-separated tags for filtering
    pub tags: String,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    /// JSON result from the executor
    pub result: Option<String>,
    pub error: Option<String>,
    pub retry_count: u32,
    pub max_retries: u32,
}

impl WorkItem {
    /// Quick text summary for display
    pub fn summary(&self) -> String {
        let payload_preview = self.payload.to_string();
        let preview = &payload_preview[..payload_preview.len().min(80)];
        format!(
            "[{}] {} | {} | {} | {}",
            &self.id[..8],
            self.kind,
            self.priority.as_str(),
            self.status.as_str(),
            preview,
        )
    }
}

// ── MineResult ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MineResult {
    pub id: String,
    pub kind: String,
    pub tags: String,
    /// FTS snippet around the match
    pub snippet: String,
    pub completed_at: Option<i64>,
    /// Full result JSON (can be large — caller decides whether to load it)
    pub result: Option<String>,
}

// ── Battery check ─────────────────────────────────────────────────────────────

/// Returns true when the device is plugged in (charging or full).
/// Uses `termux-battery-status`; returns false if unavailable.
pub fn is_charging() -> bool {
    std::process::Command::new("termux-battery-status")
        .output()
        .ok()
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
        .and_then(|v| {
            v["status"]
                .as_str()
                .map(|s| s == "CHARGING" || s == "FULL")
        })
        .unwrap_or(false)
}

/// Returns battery percentage (0-100), or None.
pub fn battery_level() -> Option<u8> {
    std::process::Command::new("termux-battery-status")
        .output()
        .ok()
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
        .and_then(|v| v["percentage"].as_u64())
        .map(|p| p as u8)
}

// ── WorkQueue ─────────────────────────────────────────────────────────────────

pub struct WorkQueue {
    conn: Connection,
}

impl WorkQueue {
    /// Open (or create) the queue database at `path`.
    pub fn open(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        // Create parent dirs if needed
        if let Some(parent) = path.as_ref().parent() {
            std::fs::create_dir_all(parent)?;
        }

        let conn = Connection::open(path)?;

        // WAL mode for concurrent reads without blocking writes
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;

        conn.execute_batch("
            CREATE TABLE IF NOT EXISTS work_queue (
                id            TEXT PRIMARY KEY,
                kind          TEXT NOT NULL,
                payload       TEXT NOT NULL,
                priority      INTEGER NOT NULL DEFAULT 50,
                status        TEXT NOT NULL DEFAULT 'pending',
                tags          TEXT NOT NULL DEFAULT '',
                created_at    INTEGER NOT NULL,
                started_at    INTEGER,
                completed_at  INTEGER,
                result        TEXT,
                error         TEXT,
                retry_count   INTEGER NOT NULL DEFAULT 0,
                max_retries   INTEGER NOT NULL DEFAULT 3
            );

            CREATE INDEX IF NOT EXISTS idx_queue_status_priority
                ON work_queue(status, priority, created_at);

            CREATE INDEX IF NOT EXISTS idx_queue_tags
                ON work_queue(tags);

            -- FTS5 over payload + result + tags for mining
            CREATE VIRTUAL TABLE IF NOT EXISTS queue_fts USING fts5(
                id       UNINDEXED,
                kind,
                payload,
                result,
                tags,
                content  = 'work_queue',
                content_rowid = 'rowid'
            );

            -- Keep FTS in sync
            CREATE TRIGGER IF NOT EXISTS queue_fts_insert
                AFTER INSERT ON work_queue BEGIN
                    INSERT INTO queue_fts(rowid, id, kind, payload, result, tags)
                    VALUES (new.rowid, new.id, new.kind, new.payload,
                            COALESCE(new.result,''), new.tags);
                END;

            CREATE TRIGGER IF NOT EXISTS queue_fts_update
                AFTER UPDATE ON work_queue BEGIN
                    INSERT INTO queue_fts(queue_fts, rowid, id, kind, payload, result, tags)
                    VALUES ('delete', old.rowid, old.id, old.kind, old.payload,
                            COALESCE(old.result,''), old.tags);
                    INSERT INTO queue_fts(rowid, id, kind, payload, result, tags)
                    VALUES (new.rowid, new.id, new.kind, new.payload,
                            COALESCE(new.result,''), new.tags);
                END;

            CREATE TRIGGER IF NOT EXISTS queue_fts_delete
                BEFORE DELETE ON work_queue BEGIN
                    INSERT INTO queue_fts(queue_fts, rowid, id, kind, payload, result, tags)
                    VALUES ('delete', old.rowid, old.id, old.kind, old.payload,
                            COALESCE(old.result,''), old.tags);
                END;
        ")?;

        Ok(Self { conn })
    }

    /// Open queue at the default location: `~/.andromix/queue.db`
    pub fn open_default() -> anyhow::Result<Self> {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        Self::open(format!("{}/.andromix/queue.db", home))
    }

    // ── Enqueue ─────────────────────────────────────────────────────────────

    pub fn enqueue(
        &self,
        kind: impl Into<String>,
        payload: serde_json::Value,
        priority: Priority,
        tags: impl Into<String>,
        max_retries: u32,
    ) -> anyhow::Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO work_queue (id, kind, payload, priority, status, tags, created_at, max_retries)
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7)",
            params![
                id,
                kind.into(),
                payload.to_string(),
                priority as u8,
                tags.into(),
                now,
                max_retries,
            ],
        )?;
        Ok(id)
    }

    // ── Claim next ready job ────────────────────────────────────────────────

    /// Claim and return the next pending job.
    /// If `charging` is false, background-priority (100) jobs are skipped.
    pub fn claim_next(&self, charging: bool) -> anyhow::Result<Option<WorkItem>> {
        let max_priority: u8 = if charging { 100 } else { 75 };

        let result = self.conn.query_row(
            "SELECT id, kind, payload, priority, status, tags,
                    created_at, started_at, completed_at,
                    result, error, retry_count, max_retries
             FROM work_queue
             WHERE status = 'pending' AND priority <= ?1
             ORDER BY priority ASC, created_at ASC
             LIMIT 1",
            params![max_priority],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, u8>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                    row.get::<_, Option<i64>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, u32>(11)?,
                    row.get::<_, u32>(12)?,
                ))
            },
        );

        match result {
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok((id, kind, payload_str, prio, _status, tags,
                created_at, started_at, completed_at,
                result, error, retry_count, max_retries)) =>
            {
                let now = Utc::now().timestamp();
                self.conn.execute(
                    "UPDATE work_queue SET status='running', started_at=?1 WHERE id=?2",
                    params![now, id],
                )?;

                let payload = serde_json::from_str(&payload_str)
                    .unwrap_or(serde_json::Value::String(payload_str));

                let priority = match prio {
                    0  => Priority::Critical,
                    25 => Priority::High,
                    75 => Priority::Low,
                    100 => Priority::Background,
                    _  => Priority::Medium,
                };

                Ok(Some(WorkItem {
                    id,
                    kind,
                    payload,
                    priority,
                    status: Status::Running,
                    tags,
                    created_at,
                    started_at,
                    completed_at,
                    result,
                    error,
                    retry_count,
                    max_retries,
                }))
            }
        }
    }

    // ── Complete / fail ─────────────────────────────────────────────────────

    pub fn complete(&self, id: &str, result: &str) -> anyhow::Result<()> {
        let now = Utc::now().timestamp();
        self.conn.execute(
            "UPDATE work_queue SET status='done', completed_at=?1, result=?2 WHERE id=?3",
            params![now, result, id],
        )?;
        Ok(())
    }

    pub fn fail(&self, id: &str, error: &str, retry: bool) -> anyhow::Result<()> {
        let now = Utc::now().timestamp();
        if retry {
            // Increment retry counter; if under max_retries, reset to pending
            self.conn.execute(
                "UPDATE work_queue
                 SET retry_count = retry_count + 1,
                     status = CASE WHEN retry_count + 1 >= max_retries THEN 'failed' ELSE 'pending' END,
                     error = ?1,
                     completed_at = CASE WHEN retry_count + 1 >= max_retries THEN ?2 ELSE NULL END
                 WHERE id = ?3",
                params![error, now, id],
            )?;
        } else {
            self.conn.execute(
                "UPDATE work_queue SET status='failed', error=?1, completed_at=?2 WHERE id=?3",
                params![error, now, id],
            )?;
        }
        Ok(())
    }

    pub fn cancel(&self, id: &str) -> anyhow::Result<()> {
        self.conn.execute(
            "UPDATE work_queue SET status='cancelled' WHERE id=?1 AND status='pending'",
            params![id],
        )?;
        Ok(())
    }

    // ── Query / list ─────────────────────────────────────────────────────────

    pub fn list(
        &self,
        status_filter: Option<&str>,
        kind_filter: Option<&str>,
        limit: usize,
    ) -> anyhow::Result<Vec<WorkItem>> {
        let mut sql = String::from(
            "SELECT id, kind, payload, priority, status, tags,
                    created_at, started_at, completed_at,
                    result, error, retry_count, max_retries
             FROM work_queue WHERE 1=1"
        );
        let mut params_vec: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        let mut idx = 1usize;

        if let Some(s) = status_filter {
            sql.push_str(&format!(" AND status=?{}", idx));
            params_vec.push(Box::new(s.to_string()));
            idx += 1;
        }
        if let Some(k) = kind_filter {
            sql.push_str(&format!(" AND kind=?{}", idx));
            params_vec.push(Box::new(k.to_string()));
            idx += 1;
        }
        sql.push_str(&format!(" ORDER BY priority ASC, created_at DESC LIMIT {}", limit));
        let _ = idx; // suppress warning

        let mut stmt = self.conn.prepare(&sql)?;
        let params_refs: Vec<&dyn rusqlite::ToSql> = params_vec.iter().map(|b| b.as_ref()).collect();

        let items = stmt.query_map(params_refs.as_slice(), Self::row_to_item)?
            .filter_map(|r| r.ok())
            .collect();

        Ok(items)
    }

    // ── Stats ─────────────────────────────────────────────────────────────────

    pub fn stats(&self) -> anyhow::Result<QueueStats> {
        let pending = self.count_by_status("pending")?;
        let running = self.count_by_status("running")?;
        let done    = self.count_by_status("done")?;
        let failed  = self.count_by_status("failed")?;
        Ok(QueueStats { pending, running, done, failed })
    }

    fn count_by_status(&self, status: &str) -> anyhow::Result<u64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM work_queue WHERE status=?1",
            params![status],
            |r| r.get(0),
        )?)
    }

    // ── Mining ────────────────────────────────────────────────────────────────

    /// Full-text search over payload + result + tags of completed jobs.
    /// Returns up to `limit` results, sorted by FTS relevance (bm25).
    pub fn mine(&self, query: &str, limit: usize) -> anyhow::Result<Vec<MineResult>> {
        let mut stmt = self.conn.prepare(
            "SELECT wq.id, wq.kind, wq.tags,
                    snippet(queue_fts, 3, '>>>', '<<<', '...', 20) AS snip,
                    wq.completed_at,
                    wq.result
             FROM queue_fts
             JOIN work_queue wq ON wq.id = queue_fts.id
             WHERE queue_fts MATCH ?1
               AND wq.status = 'done'
             ORDER BY bm25(queue_fts) ASC
             LIMIT ?2"
        )?;

        let results = stmt.query_map(params![query, limit as i64], |row| {
            Ok(MineResult {
                id:           row.get(0)?,
                kind:         row.get(1)?,
                tags:         row.get(2)?,
                snippet:      row.get(3)?,
                completed_at: row.get(4)?,
                result:       row.get(5)?,
            })
        })?
        .filter_map(|r| r.ok())
        .collect();

        Ok(results)
    }

    // ── Helpers ───────────────────────────────────────────────────────────────

    fn row_to_item(row: &rusqlite::Row) -> rusqlite::Result<WorkItem> {
        let prio: u8 = row.get(3)?;
        let priority = match prio {
            0  => Priority::Critical,
            25 => Priority::High,
            75 => Priority::Low,
            100 => Priority::Background,
            _  => Priority::Medium,
        };
        let payload_str: String = row.get(2)?;
        let payload = serde_json::from_str(&payload_str)
            .unwrap_or(serde_json::Value::String(payload_str));
        let status_str: String = row.get(4)?;

        Ok(WorkItem {
            id:           row.get(0)?,
            kind:         row.get(1)?,
            payload,
            priority,
            status:       Status::from_str(&status_str),
            tags:         row.get(5)?,
            created_at:   row.get(6)?,
            started_at:   row.get(7)?,
            completed_at: row.get(8)?,
            result:       row.get(9)?,
            error:        row.get(10)?,
            retry_count:  row.get(11)?,
            max_retries:  row.get(12)?,
        })
    }
}

// ── QueueStats ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueStats {
    pub pending: u64,
    pub running: u64,
    pub done:    u64,
    pub failed:  u64,
}

impl std::fmt::Display for QueueStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "pending:{} running:{} done:{} failed:{}",
            self.pending, self.running, self.done, self.failed
        )
    }
}
