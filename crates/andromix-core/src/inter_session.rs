use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use uuid::Uuid;

/// Maximum recursion depth for nested sessions (safety limit)
const MAX_RECURSION_DEPTH: usize = 4;

/// Inter-session IPC message protocol
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum IpcMessage {
    /// Request to create a new controlled session
    CreateSession {
        id: String,
        parent_id: String,
        depth: usize,
        system_prompt: String,
    },
    /// Send a prompt to a controlled session
    SendPrompt { session_id: String, prompt: String },
    /// Response from a controlled session
    SessionResponse {
        session_id: String,
        content: String,
        token_usage: TokenUsage,
    },
    /// Terminate a controlled session
    TerminateSession { session_id: String },
    /// Heartbeat/health check
    Heartbeat { session_id: String },
    /// Error response
    Error { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// Guards against dangerous recursion in nested sessions
#[derive(Debug, Clone)]
pub struct RecursionGuard {
    current_depth: usize,
    parent_chain: Vec<String>,
}

impl Default for RecursionGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl RecursionGuard {
    pub fn new() -> Self {
        Self {
            current_depth: 0,
            parent_chain: Vec::new(),
        }
    }

    pub fn with_parent(parent_id: String, parent_depth: usize) -> Self {
        let chain = vec![parent_id];

        Self {
            current_depth: parent_depth + 1,
            parent_chain: chain,
        }
    }

    pub fn can_create_child(&self) -> bool {
        self.current_depth < MAX_RECURSION_DEPTH
    }

    pub fn current_depth(&self) -> usize {
        self.current_depth
    }

    pub fn parent_chain(&self) -> &[String] {
        &self.parent_chain
    }

    /// Check if creating a child would cause a cycle
    pub fn would_create_cycle(&self, proposed_child_id: &str) -> bool {
        self.parent_chain.contains(&proposed_child_id.to_string())
    }
}

/// Manages multiple controlled sessions within a single process
pub struct SessionManager {
    sessions: Arc<Mutex<HashMap<String, ControlledSession>>>,
    socket_path: PathBuf,
    listener: Option<UnixListener>,
    recursion_guard: RecursionGuard,
}

#[derive(Debug)]
struct ControlledSession {
    id: String,
    system_prompt: String,
    status: SessionStatus,
    last_activity: std::time::Instant,
}

#[derive(Debug, Clone, PartialEq)]
enum SessionStatus {
    Active,
    Idle,
    Terminated,
}

impl SessionManager {
    pub fn new() -> Result<Self> {
        let socket_path = crate::paths::paths().tmp_dir.join("andromix-ipc.sock");

        // Clean up old socket if it exists
        if socket_path.exists() {
            std::fs::remove_file(&socket_path)?;
        }

        Ok(Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
            socket_path,
            listener: None,
            recursion_guard: RecursionGuard::new(),
        })
    }

    pub fn with_parent(parent_id: String, parent_depth: usize) -> Result<Self> {
        let socket_path = crate::paths::paths()
            .tmp_dir
            .join(format!("andromix-ipc-{}.sock", Uuid::new_v4()));

        Ok(Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
            socket_path,
            listener: None,
            recursion_guard: RecursionGuard::with_parent(parent_id, parent_depth),
        })
    }

    /// Start the IPC listener
    pub async fn start_listener(&mut self) -> Result<()> {
        let listener =
            UnixListener::bind(&self.socket_path).context("Failed to bind Unix domain socket")?;

        self.listener = Some(listener);
        tracing::info!("IPC listener started at {:?}", self.socket_path);
        Ok(())
    }

    /// Accept and handle incoming IPC connections
    pub async fn handle_connections(&self) -> Result<()> {
        let listener = self
            .listener
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("IPC listener not started"))?;

        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let sessions = Arc::clone(&self.sessions);
                    let guard = self.recursion_guard.clone();

                    tokio::spawn(async move {
                        if let Err(e) = handle_ipc_connection(stream, sessions, guard).await {
                            tracing::error!("IPC connection error: {}", e);
                        }
                    });
                }
                Err(e) => {
                    tracing::error!("Failed to accept IPC connection: {}", e);
                }
            }
        }
    }

    /// Create a new controlled session
    pub fn create_session(&self, system_prompt: String) -> Result<String> {
        if !self.recursion_guard.can_create_child() {
            anyhow::bail!(
                "Maximum recursion depth {} exceeded. Current depth: {}",
                MAX_RECURSION_DEPTH,
                self.recursion_guard.current_depth()
            );
        }

        let session_id = Uuid::new_v4().to_string();

        // Check for potential cycles
        if self.recursion_guard.would_create_cycle(&session_id) {
            anyhow::bail!("Session creation would create a cycle");
        }

        let session = ControlledSession {
            id: session_id.clone(),
            system_prompt,
            status: SessionStatus::Active,
            last_activity: std::time::Instant::now(),
        };

        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.insert(session_id.clone(), session);

        tracing::info!(
            "Created controlled session {} at depth {}",
            session_id,
            self.recursion_guard.current_depth + 1
        );

        Ok(session_id)
    }

    /// Get session info
    pub fn get_session(&self, session_id: &str) -> Option<String> {
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.get(session_id).map(|s| s.system_prompt.clone())
    }

    /// Terminate a controlled session
    pub fn terminate_session(&self, session_id: &str) -> Result<()> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());

        if let Some(session) = sessions.get_mut(session_id) {
            session.status = SessionStatus::Terminated;
            tracing::info!("Terminated session {}", session_id);
            Ok(())
        } else {
            anyhow::bail!("Session {} not found", session_id)
        }
    }

    /// Set session to idle state
    pub fn set_session_idle(&self, session_id: &str) -> Result<()> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());

        if let Some(session) = sessions.get_mut(session_id) {
            session.status = SessionStatus::Idle;
            tracing::info!("Set session {} to idle", session_id);
            Ok(())
        } else {
            anyhow::bail!("Session {} not found", session_id)
        }
    }

    /// Update session activity
    pub fn update_activity(&self, session_id: &str) {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(session) = sessions.get_mut(session_id) {
            session.last_activity = std::time::Instant::now();
        }
    }

    /// Get current recursion depth
    pub fn current_depth(&self) -> usize {
        self.recursion_guard.current_depth()
    }

    /// List active sessions
    pub fn list_active_sessions(&self) -> Vec<String> {
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions
            .values()
            .filter(|s| matches!(s.status, SessionStatus::Active | SessionStatus::Idle))
            .map(|s| s.id.clone())
            .collect()
    }
}

/// Handle a single IPC connection
async fn handle_ipc_connection(
    mut stream: UnixStream,
    sessions: Arc<Mutex<HashMap<String, ControlledSession>>>,
    guard: RecursionGuard,
) -> Result<()> {
    let mut buffer = vec![0u8; 4096];

    loop {
        match stream.read(&mut buffer).await {
            Ok(0) => {
                // Connection closed
                break;
            }
            Ok(n) => {
                let data = &buffer[..n];

                // Try to parse the message
                match serde_json::from_slice::<IpcMessage>(data) {
                    Ok(message) => {
                        let response = handle_ipc_message(message, &sessions, &guard).await;

                        let response_data = serde_json::to_vec(&response)?;
                        stream.write_all(&response_data).await?;
                    }
                    Err(e) => {
                        let error_response = IpcMessage::Error {
                            message: format!("Failed to parse message: {}", e),
                        };
                        let response_data = serde_json::to_vec(&error_response)?;
                        stream.write_all(&response_data).await?;
                    }
                }
            }
            Err(e) => {
                tracing::error!("Error reading from IPC stream: {}", e);
                break;
            }
        }
    }

    Ok(())
}

/// Handle individual IPC messages
async fn handle_ipc_message(
    message: IpcMessage,
    sessions: &Arc<Mutex<HashMap<String, ControlledSession>>>,
    guard: &RecursionGuard,
) -> IpcMessage {
    match message {
        IpcMessage::CreateSession {
            id,
            parent_id: _,
            depth: _,
            system_prompt,
        } => {
            if !guard.can_create_child() {
                return IpcMessage::Error {
                    message: format!("Maximum recursion depth {} exceeded", MAX_RECURSION_DEPTH),
                };
            }

            let session = ControlledSession {
                id: id.clone(),
                system_prompt,
                status: SessionStatus::Active,
                last_activity: std::time::Instant::now(),
            };

            let mut sessions_map = sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions_map.insert(id.clone(), session);

            IpcMessage::SessionResponse {
                session_id: id,
                content: "Session created successfully".to_string(),
                token_usage: TokenUsage {
                    input_tokens: 0,
                    output_tokens: 0,
                },
            }
        }

        IpcMessage::SendPrompt {
            session_id,
            prompt: _,
        } => {
            // Update activity
            let mut sessions_map = sessions.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(session) = sessions_map.get_mut(&session_id) {
                session.last_activity = std::time::Instant::now();
            }

            // In a real implementation, this would forward to the actual agent
            // For now, return a placeholder response
            IpcMessage::SessionResponse {
                session_id,
                content: "Response from controlled session".to_string(),
                token_usage: TokenUsage {
                    input_tokens: 10,
                    output_tokens: 20,
                },
            }
        }

        IpcMessage::TerminateSession { session_id } => {
            let mut sessions_map = sessions.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(session) = sessions_map.get_mut(&session_id) {
                session.status = SessionStatus::Terminated;
            }

            IpcMessage::SessionResponse {
                session_id,
                content: "Session terminated".to_string(),
                token_usage: TokenUsage {
                    input_tokens: 0,
                    output_tokens: 0,
                },
            }
        }

        IpcMessage::Heartbeat { session_id } => {
            let sessions_map = sessions.lock().unwrap_or_else(|e| e.into_inner());
            let exists = sessions_map.contains_key(&session_id);

            if exists {
                IpcMessage::SessionResponse {
                    session_id,
                    content: "Alive".to_string(),
                    token_usage: TokenUsage {
                        input_tokens: 0,
                        output_tokens: 0,
                    },
                }
            } else {
                IpcMessage::Error {
                    message: "Session not found".to_string(),
                }
            }
        }

        _ => IpcMessage::Error {
            message: "Unsupported message type".to_string(),
        },
    }
}

impl Drop for SessionManager {
    fn drop(&mut self) {
        // Clean up socket file
        if self.socket_path.exists() {
            let _ = std::fs::remove_file(&self.socket_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_recursion_guard() {
        let guard = RecursionGuard::new();
        assert_eq!(guard.current_depth(), 0);
        assert!(guard.can_create_child());

        let child_guard = RecursionGuard::with_parent("parent".to_string(), 3);
        assert_eq!(child_guard.current_depth(), 4);
        assert!(!child_guard.can_create_child()); // At max depth

        let deep_guard = RecursionGuard::with_parent("parent".to_string(), 10);
        assert!(!deep_guard.can_create_child()); // Beyond max depth
    }

    #[tokio::test]
    async fn test_session_manager_creation() {
        let manager = SessionManager::new().expect("Failed to create session manager");
        assert_eq!(manager.current_depth(), 0);
        assert_eq!(manager.list_active_sessions().len(), 0);

        let session_id = manager
            .create_session("Test system prompt".to_string())
            .expect("Failed to create session");
        assert!(manager.get_session(&session_id).is_some());
        assert_eq!(manager.list_active_sessions().len(), 1);
    }
}
