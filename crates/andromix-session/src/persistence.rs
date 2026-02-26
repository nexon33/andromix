use andromix_core::paths::paths;
use andromix_core::types::Message;
use chrono::Utc;
use std::io::Write;
use std::path::PathBuf;

pub struct SessionStore;

impl SessionStore {
    /// Save conversation to a JSONL file
    pub fn save(session_id: &str, messages: &[Message]) -> anyhow::Result<PathBuf> {
        let dir = sessions_dir();
        std::fs::create_dir_all(&dir)?;

        let path = dir.join(format!("{session_id}.jsonl"));
        let file = std::fs::File::create(&path)?;
        let mut writer = std::io::BufWriter::new(file);

        for msg in messages {
            serde_json::to_writer(&mut writer, msg)?;
            writer.write_all(b"\n")?;
        }

        Ok(path)
    }

    /// Load conversation from a JSONL file
    pub fn load(session_id: &str) -> anyhow::Result<Vec<Message>> {
        let path = sessions_dir().join(format!("{session_id}.jsonl"));
        let content = std::fs::read_to_string(&path)?;

        content
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_str(line).map_err(Into::into))
            .collect()
    }

    /// List all saved sessions (newest first)
    pub fn list() -> anyhow::Result<Vec<SessionInfo>> {
        let dir = sessions_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }

        let mut sessions = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str() {
                if name.ends_with(".jsonl") {
                    let id = name.trim_end_matches(".jsonl").to_string();
                    let modified = entry
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .map(|t| {
                            chrono::DateTime::<Utc>::from(t)
                                .format("%Y-%m-%d %H:%M")
                                .to_string()
                        })
                        .unwrap_or_default();
                    sessions.push(SessionInfo { id, modified });
                }
            }
        }

        sessions.sort_by(|a, b| b.modified.cmp(&a.modified));
        Ok(sessions)
    }

    /// Get the most recent session ID
    pub fn most_recent() -> anyhow::Result<Option<String>> {
        let sessions = Self::list()?;
        Ok(sessions.first().map(|s| s.id.clone()))
    }

    /// Generate a new session ID
    pub fn new_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }
}

pub struct SessionInfo {
    pub id: String,
    pub modified: String,
}

fn sessions_dir() -> PathBuf {
    paths().data_dir.join("sessions")
}
