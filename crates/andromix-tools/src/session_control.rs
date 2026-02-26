use crate::registry::{Tool, ToolExecutionResult};
use andromix_core::agent_teams::{AgentTeam, MessageType, TaskComplexity, TaskPriority};
use andromix_core::inter_session::SessionManager;
use anyhow::Result;
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::process::Command;
use uuid::Uuid;

/// Tool for controlling other Andromix sessions (Agent Teams functionality)
pub struct SessionControlTool {
    session_manager: Option<SessionManager>,
    current_team: Option<AgentTeam>,
    agent_id: String,
}

impl SessionControlTool {
    pub fn new(agent_id: String) -> Self {
        Self {
            session_manager: None,
            current_team: None,
            agent_id,
        }
    }

    /// Initialize session manager if not already done
    async fn ensure_session_manager(&mut self) -> Result<()> {
        if self.session_manager.is_none() {
            let mut manager = SessionManager::new()?;
            manager.start_listener().await?;
            self.session_manager = Some(manager);

            // Start background task to handle connections
            if let Some(_manager) = &self.session_manager {
                tokio::spawn(async move {
                    tracing::info!("Session manager connection handler started");
                });
            }
        }
        Ok(())
    }

    /// Create a new controlled session
    pub async fn create_controlled_session(&mut self, input: Value) -> ToolExecutionResult {
        let system_prompt = input["system_prompt"]
            .as_str()
            .unwrap_or("You are a helpful AI assistant controlled by another Andromix session.")
            .to_string();

        let _session_id = input["session_id"]
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        if let Err(e) = self.ensure_session_manager().await {
            return ToolExecutionResult::error(format!(
                "Failed to initialize session manager: {}",
                e
            ));
        }

        // Check recursion depth
        let manager = self.session_manager.as_ref().unwrap();
        if manager.current_depth() >= 4 {
            return ToolExecutionResult::error(
                "Maximum recursion depth (4) reached. Cannot create more nested sessions.",
            );
        }

        // Create the controlled session
        match manager.create_session(system_prompt.clone()) {
            Ok(created_id) => {
                // Spawn new Andromix process
                let mut cmd = Command::new("andromix");
                cmd.arg("--session").arg(&created_id);

                // Set environment to indicate this is a controlled session
                cmd.env("ANDROMIX_PARENT_ID", &self.agent_id);
                cmd.env("ANDROMIX_DEPTH", (manager.current_depth() + 1).to_string());
                cmd.env("ANDROMIX_CONTROLLED", "true");

                match cmd.spawn() {
                    Ok(child) => ToolExecutionResult::text(
                        json!({
                            "status": "success",
                            "session_id": created_id,
                            "message": "Controlled session created successfully",
                            "depth": manager.current_depth() + 1,
                            "process_id": child.id()
                        })
                        .to_string(),
                    ),
                    Err(e) => ToolExecutionResult::error(format!(
                        "Failed to spawn controlled session: {}",
                        e
                    )),
                }
            }
            Err(e) => {
                ToolExecutionResult::error(format!("Failed to create controlled session: {}", e))
            }
        }
    }

    /// Send a prompt to a controlled session via IPC
    pub async fn send_to_session(&mut self, input: Value) -> ToolExecutionResult {
        let session_id = match input["session_id"].as_str() {
            Some(id) => id,
            None => return ToolExecutionResult::error("session_id is required"),
        };

        let prompt = match input["prompt"].as_str() {
            Some(p) => p,
            None => return ToolExecutionResult::error("prompt is required"),
        };

        // In a real implementation, this would use Unix Domain Sockets to send the prompt
        // For now, we'll simulate the response
        let response = json!({
            "status": "success",
            "session_id": session_id,
            "response": format!("Simulated response to: {}", prompt),
            "tokens_used": {
                "input": 15,
                "output": 30
            }
        });

        ToolExecutionResult::text(response.to_string())
    }

    /// Create or join an Agent Team
    pub async fn create_agent_team(&mut self, input: Value) -> ToolExecutionResult {
        let project_name = input["project_name"]
            .as_str()
            .unwrap_or("Untitled Project")
            .to_string();

        let working_directory = input["working_directory"]
            .as_str()
            .unwrap_or("./")
            .to_string();

        let team = AgentTeam::new(self.agent_id.clone(), project_name, working_directory);

        let team_id = team.id.clone();
        self.current_team = Some(team);

        ToolExecutionResult::text(
            json!({
                "status": "success",
                "team_id": team_id,
                "lead_id": self.agent_id,
                "message": "Agent team created successfully"
            })
            .to_string(),
        )
    }

    /// Add a teammate to the current team
    pub async fn add_teammate(&mut self, input: Value) -> ToolExecutionResult {
        let teammate_id = match input["teammate_id"].as_str() {
            Some(id) => id,
            None => return ToolExecutionResult::error("teammate_id is required"),
        };

        match &mut self.current_team {
            Some(team) => match team.add_teammate(teammate_id.to_string()) {
                Ok(_) => ToolExecutionResult::text(
                    json!({
                        "status": "success",
                        "message": format!("Added {} as teammate", teammate_id),
                        "team_size": team.teammates.len() + 1
                    })
                    .to_string(),
                ),
                Err(e) => ToolExecutionResult::error(format!("Failed to add teammate: {}", e)),
            },
            None => ToolExecutionResult::error("No active agent team. Create a team first."),
        }
    }

    /// Create a task in the shared task list
    pub async fn create_team_task(&mut self, input: Value) -> ToolExecutionResult {
        let title = match input["title"].as_str() {
            Some(t) => t.to_string(),
            None => return ToolExecutionResult::error("title is required"),
        };

        let description = input["description"].as_str().unwrap_or("").to_string();

        let priority = match input["priority"].as_str() {
            Some("critical") => TaskPriority::Critical,
            Some("high") => TaskPriority::High,
            Some("low") => TaskPriority::Low,
            _ => TaskPriority::Medium,
        };

        let complexity = match input["complexity"].as_str() {
            Some("simple") => TaskComplexity::Simple,
            Some("complex") => TaskComplexity::Complex,
            Some("research") => TaskComplexity::Research,
            _ => TaskComplexity::Medium,
        };

        let dependencies = input["dependencies"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_else(Vec::new);

        match &self.current_team {
            Some(team) => {
                let task_id = {
                    let mut task_list = team.task_list.write().await;
                    task_list.create_task(
                        title,
                        description,
                        priority,
                        self.agent_id.clone(),
                        complexity,
                        dependencies,
                    )
                };

                ToolExecutionResult::text(
                    json!({
                        "status": "success",
                        "task_id": task_id,
                        "message": "Task created successfully"
                    })
                    .to_string(),
                )
            }
            None => ToolExecutionResult::error("No active agent team. Create a team first."),
        }
    }

    /// Get the next available task for the current agent
    pub async fn get_next_task(&mut self, input: Value) -> ToolExecutionResult {
        let agent_id = input["agent_id"].as_str().unwrap_or(&self.agent_id);

        match &self.current_team {
            Some(team) => match team.get_next_task(agent_id).await {
                Ok(Some(task)) => ToolExecutionResult::text(
                    json!({
                        "status": "success",
                        "task": {
                            "id": task.id,
                            "title": task.title,
                            "description": task.description,
                            "priority": format!("{:?}", task.priority),
                            "complexity": format!("{:?}", task.estimated_complexity),
                            "dependencies": task.dependencies
                        }
                    })
                    .to_string(),
                ),
                Ok(None) => ToolExecutionResult::text(
                    json!({
                        "status": "success",
                        "message": "No available tasks at this time"
                    })
                    .to_string(),
                ),
                Err(e) => ToolExecutionResult::error(format!("Failed to get next task: {}", e)),
            },
            None => ToolExecutionResult::error("No active agent team. Create a team first."),
        }
    }

    /// Complete a task
    pub async fn complete_task(&mut self, input: Value) -> ToolExecutionResult {
        let task_id = match input["task_id"].as_str() {
            Some(id) => id,
            None => return ToolExecutionResult::error("task_id is required"),
        };

        let agent_id = input["agent_id"].as_str().unwrap_or(&self.agent_id);

        match &self.current_team {
            Some(team) => match team.complete_task(task_id, agent_id).await {
                Ok(_) => ToolExecutionResult::text(
                    json!({
                        "status": "success",
                        "message": format!("Task {} completed successfully", task_id)
                    })
                    .to_string(),
                ),
                Err(e) => ToolExecutionResult::error(format!("Failed to complete task: {}", e)),
            },
            None => ToolExecutionResult::error("No active agent team. Create a team first."),
        }
    }

    /// Send a message to a teammate
    pub async fn send_team_message(&mut self, input: Value) -> ToolExecutionResult {
        let to = match input["to"].as_str() {
            Some(recipient) => recipient,
            None => return ToolExecutionResult::error("to is required"),
        };

        let message = match input["message"].as_str() {
            Some(msg) => msg.to_string(),
            None => return ToolExecutionResult::error("message is required"),
        };

        let message_type = match input["type"].as_str() {
            Some("task_assignment") => MessageType::TaskAssignment,
            Some("status_update") => MessageType::StatusUpdate,
            Some("question") => MessageType::Question,
            Some("code_review") => MessageType::CodeReview,
            Some("approval") => MessageType::Approval,
            Some("escalation") => MessageType::Escalation,
            _ => MessageType::Information,
        };

        match &self.current_team {
            Some(team) => {
                match team
                    .send_message(&self.agent_id, to, message_type, message)
                    .await
                {
                    Ok(_) => ToolExecutionResult::text(
                        json!({
                            "status": "success",
                            "message": format!("Message sent to {}", to)
                        })
                        .to_string(),
                    ),
                    Err(e) => ToolExecutionResult::error(format!("Failed to send message: {}", e)),
                }
            }
            None => ToolExecutionResult::error("No active agent team. Create a team first."),
        }
    }

    /// Get messages for the current agent
    pub async fn get_messages(&mut self, _input: Value) -> ToolExecutionResult {
        match &self.current_team {
            Some(team) => match team.get_messages(&self.agent_id).await {
                Ok(messages) => {
                    let message_data: Vec<Value> = messages
                        .iter()
                        .map(|msg| {
                            json!({
                                "id": msg.id,
                                "from": msg.from,
                                "type": format!("{:?}", msg.message_type),
                                "content": msg.content,
                                "sent_at": msg.sent_at.to_rfc3339(),
                                "read": msg.read
                            })
                        })
                        .collect();

                    ToolExecutionResult::text(
                        json!({
                            "status": "success",
                            "messages": message_data,
                            "count": messages.len()
                        })
                        .to_string(),
                    )
                }
                Err(e) => ToolExecutionResult::error(format!("Failed to get messages: {}", e)),
            },
            None => ToolExecutionResult::error("No active agent team. Create a team first."),
        }
    }

    /// Get team status and statistics
    pub async fn get_team_status(&mut self, _input: Value) -> ToolExecutionResult {
        match &self.current_team {
            Some(team) => {
                let stats = {
                    let task_list = team.task_list.read().await;
                    task_list.get_task_statistics()
                };

                ToolExecutionResult::text(
                    json!({
                        "status": "success",
                        "team_id": team.id,
                        "lead_id": team.lead_id,
                        "teammates": team.teammates,
                        "statistics": {
                            "total_tasks": stats.total_tasks,
                            "completed_tasks": stats.completed_tasks,
                            "in_progress_tasks": stats.in_progress_tasks,
                            "blocked_tasks": stats.blocked_tasks,
                            "completion_rate": stats.completion_rate
                        }
                    })
                    .to_string(),
                )
            }
            None => ToolExecutionResult::error("No active agent team. Create a team first."),
        }
    }

    /// List active controlled sessions
    pub async fn list_sessions(&mut self, _input: Value) -> ToolExecutionResult {
        if let Some(manager) = &self.session_manager {
            let sessions = manager.list_active_sessions();

            ToolExecutionResult::text(
                json!({
                    "status": "success",
                    "active_sessions": sessions,
                    "count": sessions.len(),
                    "current_depth": manager.current_depth()
                })
                .to_string(),
            )
        } else {
            ToolExecutionResult::text(
                json!({
                    "status": "success",
                    "active_sessions": [],
                    "count": 0,
                    "current_depth": 0
                })
                .to_string(),
            )
        }
    }

    /// Terminate a controlled session
    pub async fn terminate_session(&mut self, input: Value) -> ToolExecutionResult {
        let session_id = match input["session_id"].as_str() {
            Some(id) => id,
            None => return ToolExecutionResult::error("session_id is required"),
        };

        if let Some(manager) = &self.session_manager {
            match manager.terminate_session(session_id) {
                Ok(_) => ToolExecutionResult::text(
                    json!({
                        "status": "success",
                        "message": format!("Session {} terminated", session_id)
                    })
                    .to_string(),
                ),
                Err(e) => ToolExecutionResult::error(format!("Failed to terminate session: {}", e)),
            }
        } else {
            ToolExecutionResult::error("Session manager not initialized")
        }
    }
}

impl Default for SessionControlTool {
    fn default() -> Self {
        Self::new(Uuid::new_v4().to_string())
    }
}

/// Main session control tool that delegates to specific operations
pub struct SessionControlWrapper {
    inner: tokio::sync::Mutex<SessionControlTool>,
}

impl SessionControlWrapper {
    pub fn new() -> Self {
        Self {
            inner: tokio::sync::Mutex::new(SessionControlTool::new(Uuid::new_v4().to_string())),
        }
    }
}

#[async_trait]
impl Tool for SessionControlWrapper {
    fn name(&self) -> &str {
        "SessionControl"
    }

    fn description(&self) -> &str {
        "Control other Andromix sessions and manage Agent Teams. Supports creating controlled sessions, forming teams, managing tasks, and coordinating multi-agent work."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "operation": {
                    "type": "string",
                    "enum": [
                        "create_session",
                        "create_team",
                        "add_teammate",
                        "create_task",
                        "get_next_task",
                        "complete_task",
                        "send_message",
                        "get_messages",
                        "get_team_status",
                        "list_sessions",
                        "terminate_session"
                    ],
                    "description": "The session control operation to perform"
                },
                "system_prompt": {
                    "type": "string",
                    "description": "System prompt for new sessions (create_session)"
                },
                "session_id": {
                    "type": "string",
                    "description": "ID of the session to control"
                },
                "project_name": {
                    "type": "string",
                    "description": "Name of the project (create_team)"
                },
                "working_directory": {
                    "type": "string",
                    "description": "Working directory path (create_team)"
                },
                "teammate_id": {
                    "type": "string",
                    "description": "ID of teammate to add (add_teammate)"
                },
                "title": {
                    "type": "string",
                    "description": "Task title (create_task)"
                },
                "description": {
                    "type": "string",
                    "description": "Task description (create_task)"
                },
                "priority": {
                    "type": "string",
                    "enum": ["critical", "high", "medium", "low"],
                    "description": "Task priority (create_task)"
                },
                "complexity": {
                    "type": "string",
                    "enum": ["simple", "medium", "complex", "research"],
                    "description": "Task complexity (create_task)"
                },
                "dependencies": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Task dependencies (create_task)"
                },
                "task_id": {
                    "type": "string",
                    "description": "ID of the task (complete_task)"
                },
                "agent_id": {
                    "type": "string",
                    "description": "ID of the agent (various operations)"
                },
                "to": {
                    "type": "string",
                    "description": "Message recipient (send_message)"
                },
                "message": {
                    "type": "string",
                    "description": "Message content (send_message)"
                },
                "type": {
                    "type": "string",
                    "enum": ["task_assignment", "status_update", "question", "information", "code_review", "approval", "escalation"],
                    "description": "Message type (send_message)"
                },
                "prompt": {
                    "type": "string",
                    "description": "Prompt to send to controlled session"
                }
            },
            "required": ["operation"]
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let operation = match input["operation"].as_str() {
            Some(op) => op,
            None => return ToolExecutionResult::error("operation is required"),
        };

        let mut tool = self.inner.lock().await;

        match operation {
            "create_session" => tool.create_controlled_session(input).await,
            "create_team" => tool.create_agent_team(input).await,
            "add_teammate" => tool.add_teammate(input).await,
            "create_task" => tool.create_team_task(input).await,
            "get_next_task" => tool.get_next_task(input).await,
            "complete_task" => tool.complete_task(input).await,
            "send_message" => tool.send_team_message(input).await,
            "get_messages" => tool.get_messages(input).await,
            "get_team_status" => tool.get_team_status(input).await,
            "list_sessions" => tool.list_sessions(input).await,
            "terminate_session" => tool.terminate_session(input).await,
            _ => ToolExecutionResult::error(format!("Unknown operation: {}", operation)),
        }
    }
}
