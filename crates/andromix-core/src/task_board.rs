//! The TaskBoard is the central coordination mechanism for the multi-agent swarm.
// It tracks tasks, their status, dependencies, and assigned models.

use crate::error::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

// --- 1. SQLite Schema ---
/*
... (schema is the same)
*/

// --- 2. Rust Structs & Enums ---

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub description: String,
    pub status: String,
    pub assigned_model: Option<String>,
    pub dependencies: Option<String>,
    pub budget: Option<f64>,
    pub metadata: Option<String>, // JSON metadata for agent-specific info
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Artifact {
    pub id: i64,
    pub task_id: String,
    pub artifact_type: String,
    pub content: String,
    pub description: Option<String>,
    pub timestamp: String,
    pub metadata: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
    Blocked,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskStatus::Pending => "Pending",
            TaskStatus::InProgress => "InProgress",
            TaskStatus::Completed => "Completed",
            TaskStatus::Failed => "Failed",
            TaskStatus::Blocked => "Blocked",
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AgendaNote {
    pub id: i64,
    pub author_model: String,
    pub content: String,
}

use crate::shared_bus::SharedBus;

/// The main struct for interacting with the task board, now using rusqlite.
/// It uses a Mutex for thread-safe access as rusqlite is synchronous.
pub struct TaskBoard {
    conn: Arc<Mutex<Connection>>,
    bus: Option<Arc<SharedBus>>,
}

impl TaskBoard {
    pub fn new(db_path: &str) -> Result<Self> {
        Self::with_bus(db_path, None)
    }

    pub fn with_bus(db_path: &str, bus: Option<Arc<SharedBus>>) -> Result<Self> {
        if let Some(parent) = std::path::Path::new(db_path).parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS tasks (
                  id TEXT PRIMARY KEY NOT NULL,
                  title TEXT NOT NULL,
                  description TEXT NOT NULL,
                  status TEXT NOT NULL DEFAULT 'Pending',
                  assigned_model TEXT,
                  dependencies TEXT,
                  budget REAL,
                  metadata TEXT,
                  created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP NOT NULL,
                  updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP NOT NULL
              );",
            [],
        )?;

        // Migration: Add metadata column if it doesn't exist (it might be missing in older DB files)
        let _ = conn.execute("ALTER TABLE tasks ADD COLUMN metadata TEXT", []);
        let _ = conn.execute("ALTER TABLE artifacts ADD COLUMN metadata TEXT", []);

        conn.execute(
            "CREATE TABLE IF NOT EXISTS agenda_notes (
                  id INTEGER PRIMARY KEY AUTOINCREMENT,
                  timestamp TIMESTAMP DEFAULT CURRENT_TIMESTAMP NOT NULL,
                  author_model TEXT NOT NULL,
                  content TEXT NOT NULL
              );",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS artifacts (
                  id INTEGER PRIMARY KEY AUTOINCREMENT,
                  task_id TEXT NOT NULL,
                  artifact_type TEXT NOT NULL,
                  content TEXT NOT NULL,
                  description TEXT,
                  metadata TEXT,
                  timestamp TIMESTAMP DEFAULT CURRENT_TIMESTAMP NOT NULL,
                  FOREIGN KEY(task_id) REFERENCES tasks(id)
              );",
            [],
        )?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            bus,
        })
    }
    pub async fn create_task(&self, task: Task) -> Result<()> {
        let conn = self.conn.clone();
        let bus = self.bus.clone();
        let task_clone = task.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = conn.lock().unwrap();
            conn.execute(
                "INSERT OR REPLACE INTO tasks (id, title, description, status, assigned_model, dependencies, budget, metadata) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                (&task.id, &task.title, &task.description, &task.status, &task.assigned_model, &task.dependencies, &task.budget, &task.metadata),
            )?;
            Ok(())
        }).await.map_err(|e| anyhow::anyhow!("Join error: {}", e))??;

        if let Some(bus) = bus {
            bus.broadcast(AgentMessage::TaskCreated(task_clone)).await;
        }
        Ok(())
    }

    pub async fn get_task(&self, id: String) -> Result<Option<Task>> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT id, title, description, status, assigned_model, dependencies, budget, metadata FROM tasks WHERE id = ?1")?;
            let mut rows = stmt.query_map([id], |row| {
                Ok(Task {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    description: row.get(2)?,
                    status: row.get(3)?,
                    assigned_model: row.get(4)?,
                    dependencies: row.get(5)?,
                    budget: row.get(6)?,
                    metadata: row.get(7)?,
                })
            })?;

            if let Some(row) = rows.next() {
                Ok(Some(row?))
            } else {
                Ok(None)
            }
        }).await.map_err(|e| anyhow::anyhow!("Join error: {}", e))?
    }

    pub async fn get_pending_tasks(&self) -> Result<Vec<Task>> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT id, title, description, status, assigned_model, dependencies, budget, metadata FROM tasks WHERE status = 'Pending'")?;
            let rows = stmt.query_map([], |row| {
                Ok(Task {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    description: row.get(2)?,
                    status: row.get(3)?,
                    assigned_model: row.get(4)?,
                    dependencies: row.get(5)?,
                    budget: row.get(6)?,
                    metadata: row.get(7)?,
                })
            })?;

            let mut results = Vec::new();
            for row in rows {
                results.push(row?);
            }
            Ok(results)
        }).await.map_err(|e| anyhow::anyhow!("Join error: {}", e))?
    }

    pub async fn get_tasks_by_status(&self, status: TaskStatus) -> Result<Vec<Task>> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT id, title, description, status, assigned_model, dependencies, budget, metadata FROM tasks WHERE status = ?1")?;
            let rows = stmt.query_map([status.as_str()], |row| {
                Ok(Task {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    description: row.get(2)?,
                    status: row.get(3)?,
                    assigned_model: row.get(4)?,
                    dependencies: row.get(5)?,
                    budget: row.get(6)?,
                    metadata: row.get(7)?,
                })
            })?;

            let mut results = Vec::new();
            for row in rows {
                results.push(row?);
            }
            Ok(results)
        }).await.map_err(|e| anyhow::anyhow!("Join error: {}", e))?
    }

    pub async fn get_all_tasks(&self) -> Result<Vec<Task>> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT id, title, description, status, assigned_model, dependencies, budget, metadata FROM tasks")?;
            let rows = stmt.query_map([], |row| {
                Ok(Task {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    description: row.get(2)?,
                    status: row.get(3)?,
                    assigned_model: row.get(4)?,
                    dependencies: row.get(5)?,
                    budget: row.get(6)?,
                    metadata: row.get(7)?,
                })
            })?;

            let mut results = Vec::new();
            for row in rows {
                results.push(row?);
            }
            Ok(results)
        }).await.map_err(|e| anyhow::anyhow!("Join error: {}", e))?
    }

    pub async fn add_artifact(&self, artifact: Artifact) -> Result<()> {
        let conn = self.conn.clone();
        let bus = self.bus.clone();
        let artifact_clone = artifact.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
                  let conn = conn.lock().unwrap();
                  conn.execute(
                      "INSERT INTO artifacts (task_id, artifact_type, content, description, metadata) VALUES (?1, ?2, ?3, ?4, ?5)",
                      (&artifact.task_id, &artifact.artifact_type, &artifact.content, &artifact.description, &artifact.metadata),
                  )?;
                  Ok(())
              }).await.map_err(|e| anyhow::anyhow!("Join error: {}", e))??;

        if let Some(bus) = bus {
            bus.broadcast(AgentMessage::ArtifactProduced {
                task_id: artifact_clone.task_id,
                artifact_path: artifact_clone.content, // Using content as path/identifier for now
                description: artifact_clone.description.unwrap_or_default(),
            })
            .await;
        }
        Ok(())
    }
    pub async fn get_artifacts(&self, task_id: String) -> Result<Vec<Artifact>> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT id, task_id, artifact_type, content, description, timestamp, metadata FROM artifacts WHERE task_id = ?1")?;
            let rows = stmt.query_map([task_id], |row| {
                Ok(Artifact {
                    id: row.get(0)?,
                    task_id: row.get(1)?,
                    artifact_type: row.get(2)?,
                    content: row.get(3)?,
                    description: row.get(4)?,
                    timestamp: row.get(5)?,
                    metadata: row.get(6)?,
                })
            })?;

            let mut results = Vec::new();
            for row in rows {
                results.push(row?);
            }
            Ok(results)
        }).await.map_err(|e| anyhow::anyhow!("Join error: {}", e))?
    }

    pub async fn append_agenda_note(&self, note: AgendaNote) -> Result<()> {
        let conn = self.conn.clone();
        let bus = self.bus.clone();
        let note_clone = note.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = conn.lock().unwrap();
            conn.execute(
                "INSERT INTO agenda_notes (author_model, content) VALUES (?1, ?2)",
                (&note.author_model, &note.content),
            )?;
            Ok(())
        })
        .await
        .map_err(|e| anyhow::anyhow!("Join error: {}", e))??;

        if let Some(bus) = bus {
            bus.broadcast(AgentMessage::Discovery(note_clone)).await;
        }
        Ok(())
    }
    pub async fn get_agenda_notes(&self) -> Result<Vec<AgendaNote>> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT id, author_model, content FROM agenda_notes")?;
            let rows = stmt.query_map([], |row| {
                Ok(AgendaNote {
                    id: row.get(0)?,
                    author_model: row.get(1)?,
                    content: row.get(2)?,
                })
            })?;

            let mut results = Vec::new();
            for row in rows {
                results.push(row?);
            }
            Ok(results)
        })
        .await
        .map_err(|e| anyhow::anyhow!("Join error: {}", e))?
    }

    pub async fn update_task_status(&self, id: String, status: TaskStatus) -> Result<()> {
        let conn = self.conn.clone();
        let bus = self.bus.clone();
        let id_clone = id.clone();
        let status_clone = status.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = conn.lock().unwrap();
            conn.execute(
                "UPDATE tasks SET status = ?1 WHERE id = ?2",
                (status.as_str(), id),
            )?;
            Ok(())
        })
        .await
        .map_err(|e| anyhow::anyhow!("Join error: {}", e))??;

        if let Some(bus) = bus {
            bus.broadcast(AgentMessage::TaskStatusUpdated {
                task_id: id_clone,
                new_status: status_clone,
            })
            .await;
        }
        Ok(())
    }
}

// ... AgentMessage enum remains the same ...
#[derive(Debug, Serialize, Deserialize, Clone)]
pub enum AgentMessage {
    TaskCreated(Task),
    TaskStatusUpdated {
        task_id: String,
        new_status: TaskStatus,
    },
    ArtifactProduced {
        task_id: String,
        artifact_path: String,
        description: String,
    },
    Discovery(AgendaNote),
    AssistanceRequest {
        task_id: String,
        requestor_model: String,
        details: String,
    },
}
