use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use uuid::Uuid;

/// Represents an Agent Team with Lead-Teammate hierarchy
#[derive(Debug, Clone)]
pub struct AgentTeam {
    pub id: String,
    pub lead_id: String,
    pub teammates: Vec<String>,
    pub shared_context: SharedContext,
    pub task_list: Arc<RwLock<SharedTaskList>>,
    pub mailbox: Arc<RwLock<MailboxSystem>>,
    pub created_at: DateTime<Utc>,
}

/// Shared context accessible to all team members
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedContext {
    pub project_name: String,
    pub working_directory: String,
    pub shared_knowledge: HashMap<String, serde_json::Value>,
    pub team_objectives: Vec<String>,
    pub constraints: Vec<String>,
}

/// Shared task list for coordinating work across team members
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedTaskList {
    pub tasks: HashMap<String, TeamTask>,
    pub assignments: HashMap<String, String>, // task_id -> agent_id
    pub completion_order: Vec<String>,
    pub next_task_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamTask {
    pub id: String,
    pub title: String,
    pub description: String,
    pub priority: TaskPriority,
    pub status: TaskStatus,
    pub assigned_to: Option<String>,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub dependencies: Vec<String>,
    pub estimated_complexity: TaskComplexity,
    pub actual_duration: Option<std::time::Duration>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, PartialOrd)]
pub enum TaskPriority {
    Critical,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum TaskStatus {
    Pending,
    InProgress,
    Blocked,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum TaskComplexity {
    Simple,   // 1-5 minutes
    Medium,   // 5-30 minutes
    Complex,  // 30+ minutes
    Research, // Unknown duration
}

/// Inter-agent mailbox system for asynchronous communication
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailboxSystem {
    pub messages: HashMap<String, Vec<TeamMessage>>, // recipient_id -> messages
    pub broadcasts: Vec<BroadcastMessage>,
    pub next_message_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamMessage {
    pub id: String,
    pub from: String,
    pub to: String,
    pub message_type: MessageType,
    pub content: String,
    pub metadata: HashMap<String, serde_json::Value>,
    pub sent_at: DateTime<Utc>,
    pub read: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BroadcastMessage {
    pub id: String,
    pub from: String,
    pub content: String,
    pub sent_at: DateTime<Utc>,
    pub read_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MessageType {
    TaskAssignment,
    StatusUpdate,
    Question,
    Information,
    CodeReview,
    Approval,
    Escalation,
}

/// Programmatic Tool Calling (PTC) for efficient multi-agent coordination
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PTCOrchestrator {
    pub team_id: String,
    pub coordination_patterns: HashMap<String, CoordinationPattern>,
    pub token_savings: TokenSavingsTracker,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoordinationPattern {
    pub pattern_id: String,
    pub trigger_conditions: Vec<String>,
    pub tool_sequence: Vec<PTCToolCall>,
    pub efficiency_gain: f64, // Expected % token reduction
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PTCToolCall {
    pub tool_name: String,
    pub parameters: serde_json::Value,
    pub target_agent: Option<String>, // None for local execution
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenSavingsTracker {
    pub total_tokens_saved: u64,
    pub efficiency_gain_percentage: f64,
    pub pattern_usage: HashMap<String, u64>,
}

impl AgentTeam {
    pub fn new(lead_id: String, project_name: String, working_directory: String) -> Self {
        let team_id = Uuid::new_v4().to_string();

        let shared_context = SharedContext {
            project_name,
            working_directory,
            shared_knowledge: HashMap::new(),
            team_objectives: Vec::new(),
            constraints: Vec::new(),
        };

        let task_list = Arc::new(RwLock::new(SharedTaskList {
            tasks: HashMap::new(),
            assignments: HashMap::new(),
            completion_order: Vec::new(),
            next_task_id: 1,
        }));

        let mailbox = Arc::new(RwLock::new(MailboxSystem {
            messages: HashMap::new(),
            broadcasts: Vec::new(),
            next_message_id: 1,
        }));

        Self {
            id: team_id,
            lead_id,
            teammates: Vec::new(),
            shared_context,
            task_list,
            mailbox,
            created_at: Utc::now(),
        }
    }

    pub fn add_teammate(&mut self, agent_id: String) -> Result<()> {
        if self.teammates.contains(&agent_id) {
            anyhow::bail!("Agent {} is already a teammate", agent_id);
        }

        if agent_id == self.lead_id {
            anyhow::bail!("Lead agent cannot be added as teammate");
        }

        self.teammates.push(agent_id);
        Ok(())
    }

    pub fn remove_teammate(&mut self, agent_id: &str) -> Result<()> {
        if agent_id == self.lead_id {
            anyhow::bail!("Cannot remove lead agent");
        }

        if let Some(pos) = self.teammates.iter().position(|x| x == agent_id) {
            self.teammates.remove(pos);
            Ok(())
        } else {
            anyhow::bail!("Agent {} is not a teammate", agent_id);
        }
    }

    pub fn is_member(&self, agent_id: &str) -> bool {
        agent_id == self.lead_id || self.teammates.contains(&agent_id.to_string())
    }

    pub fn is_lead(&self, agent_id: &str) -> bool {
        agent_id == self.lead_id
    }

    /// Get next available task for an agent
    pub async fn get_next_task(&self, agent_id: &str) -> Result<Option<TeamTask>> {
        if !self.is_member(agent_id) {
            anyhow::bail!("Agent {} is not a team member", agent_id);
        }

        let task_list = self.task_list.read().await;

        // Look for unassigned tasks that this agent can work on
        let available_tasks: Vec<_> = task_list
            .tasks
            .values()
            .filter(|task| {
                task.status == TaskStatus::Pending
                    && task.assigned_to.is_none()
                    && self.can_work_on_task(task, &task_list)
            })
            .collect();

        // Priority-based selection
        let selected_task = available_tasks.into_iter().max_by(|a, b| {
            a.priority
                .partial_cmp(&b.priority)
                .expect("Priority comparison should not fail")
        });

        Ok(selected_task.cloned())
    }

    /// Check if an agent can work on a task (dependencies satisfied)
    fn can_work_on_task(&self, task: &TeamTask, task_list: &SharedTaskList) -> bool {
        task.dependencies.iter().all(|dep_id| {
            task_list
                .tasks
                .get(dep_id)
                .map(|dep| dep.status == TaskStatus::Completed)
                .unwrap_or(false)
        })
    }

    /// Assign a task to an agent
    pub async fn assign_task(&self, task_id: &str, agent_id: &str) -> Result<()> {
        if !self.is_member(agent_id) {
            anyhow::bail!("Agent {} is not a team member", agent_id);
        }

        let mut task_list = self.task_list.write().await;

        if let Some(task) = task_list.tasks.get_mut(task_id) {
            if task.status != TaskStatus::Pending {
                anyhow::bail!("Task {} is not available for assignment", task_id);
            }

            task.assigned_to = Some(agent_id.to_string());
            task.status = TaskStatus::InProgress;
            task.updated_at = Utc::now();

            task_list
                .assignments
                .insert(task_id.to_string(), agent_id.to_string());
            Ok(())
        } else {
            anyhow::bail!("Task {} not found", task_id);
        }
    }

    /// Complete a task
    pub async fn complete_task(&self, task_id: &str, agent_id: &str) -> Result<()> {
        let mut task_list = self.task_list.write().await;

        if let Some(task) = task_list.tasks.get_mut(task_id) {
            // Verify agent is assigned to this task
            if task.assigned_to.as_ref() != Some(&agent_id.to_string()) {
                anyhow::bail!("Task {} is not assigned to agent {}", task_id, agent_id);
            }

            task.status = TaskStatus::Completed;
            task.updated_at = Utc::now();
            task_list.completion_order.push(task_id.to_string());

            Ok(())
        } else {
            anyhow::bail!("Task {} not found", task_id);
        }
    }

    /// Send a message between team members
    pub async fn send_message(
        &self,
        from: &str,
        to: &str,
        message_type: MessageType,
        content: String,
    ) -> Result<()> {
        if !self.is_member(from) || !self.is_member(to) {
            anyhow::bail!("Both sender and recipient must be team members");
        }

        let mut mailbox = self.mailbox.write().await;

        let message = TeamMessage {
            id: mailbox.next_message_id.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            message_type,
            content,
            metadata: HashMap::new(),
            sent_at: Utc::now(),
            read: false,
        };

        mailbox.next_message_id += 1;

        mailbox
            .messages
            .entry(to.to_string())
            .or_insert_with(Vec::new)
            .push(message);

        Ok(())
    }

    /// Broadcast a message to all team members
    pub async fn broadcast_message(&self, from: &str, content: String) -> Result<()> {
        if !self.is_member(from) {
            anyhow::bail!("Sender must be a team member");
        }

        let mut mailbox = self.mailbox.write().await;

        let broadcast = BroadcastMessage {
            id: mailbox.next_message_id.to_string(),
            from: from.to_string(),
            content,
            sent_at: Utc::now(),
            read_by: Vec::new(),
        };

        mailbox.next_message_id += 1;
        mailbox.broadcasts.push(broadcast);

        Ok(())
    }

    /// Get unread messages for an agent
    pub async fn get_messages(&self, agent_id: &str) -> Result<Vec<TeamMessage>> {
        if !self.is_member(agent_id) {
            anyhow::bail!("Agent {} is not a team member", agent_id);
        }

        let mailbox = self.mailbox.read().await;

        Ok(mailbox.messages.get(agent_id).cloned().unwrap_or_default())
    }
}

impl SharedTaskList {
    pub fn create_task(
        &mut self,
        title: String,
        description: String,
        priority: TaskPriority,
        created_by: String,
        complexity: TaskComplexity,
        dependencies: Vec<String>,
    ) -> String {
        let task_id = self.next_task_id.to_string();
        self.next_task_id += 1;

        let task = TeamTask {
            id: task_id.clone(),
            title,
            description,
            priority,
            status: TaskStatus::Pending,
            assigned_to: None,
            created_by,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            dependencies,
            estimated_complexity: complexity,
            actual_duration: None,
        };

        self.tasks.insert(task_id.clone(), task);
        task_id
    }

    pub fn get_task_statistics(&self) -> TaskStatistics {
        let total_tasks = self.tasks.len();
        let completed_tasks = self
            .tasks
            .values()
            .filter(|t| t.status == TaskStatus::Completed)
            .count();

        let in_progress_tasks = self
            .tasks
            .values()
            .filter(|t| t.status == TaskStatus::InProgress)
            .count();

        let blocked_tasks = self
            .tasks
            .values()
            .filter(|t| t.status == TaskStatus::Blocked)
            .count();

        TaskStatistics {
            total_tasks,
            completed_tasks,
            in_progress_tasks,
            blocked_tasks,
            completion_rate: if total_tasks > 0 {
                (completed_tasks as f64 / total_tasks as f64) * 100.0
            } else {
                0.0
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct TaskStatistics {
    pub total_tasks: usize,
    pub completed_tasks: usize,
    pub in_progress_tasks: usize,
    pub blocked_tasks: usize,
    pub completion_rate: f64,
}

impl PTCOrchestrator {
    pub fn new(team_id: String) -> Self {
        Self {
            team_id,
            coordination_patterns: HashMap::new(),
            token_savings: TokenSavingsTracker {
                total_tokens_saved: 0,
                efficiency_gain_percentage: 0.0,
                pattern_usage: HashMap::new(),
            },
        }
    }

    /// Add a coordination pattern for automated tool orchestration
    pub fn add_pattern(&mut self, pattern: CoordinationPattern) {
        self.coordination_patterns
            .insert(pattern.pattern_id.clone(), pattern);
    }

    /// Execute a coordination pattern
    pub async fn execute_pattern(
        &mut self,
        pattern_id: &str,
        context: &HashMap<String, serde_json::Value>,
    ) -> Result<Vec<serde_json::Value>> {
        let pattern = self
            .coordination_patterns
            .get(pattern_id)
            .ok_or_else(|| anyhow::anyhow!("Pattern {} not found", pattern_id))?
            .clone();

        // Check trigger conditions
        for condition in &pattern.trigger_conditions {
            if !self.evaluate_condition(condition, context) {
                anyhow::bail!("Trigger condition '{}' not met", condition);
            }
        }

        let mut results = Vec::new();

        // Execute tool sequence
        for tool_call in &pattern.tool_sequence {
            let result = self.execute_tool_call(tool_call).await?;
            results.push(result);
        }

        // Track usage
        *self
            .token_savings
            .pattern_usage
            .entry(pattern_id.to_string())
            .or_insert(0) += 1;

        // Estimate token savings (simplified calculation)
        let estimated_savings = (pattern.tool_sequence.len() as u64) * 50; // Rough estimate
        self.token_savings.total_tokens_saved += estimated_savings;

        Ok(results)
    }

    fn evaluate_condition(
        &self,
        condition: &str,
        context: &HashMap<String, serde_json::Value>,
    ) -> bool {
        // Simplified condition evaluation
        // In a real implementation, this would use a more sophisticated expression evaluator
        context.contains_key(condition)
    }

    async fn execute_tool_call(&self, tool_call: &PTCToolCall) -> Result<serde_json::Value> {
        // Simplified tool execution - in reality this would interface with the actual tool system
        Ok(serde_json::json!({
            "tool": tool_call.tool_name,
            "result": "success",
            "timestamp": Utc::now().to_rfc3339()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_agent_team_creation() {
        let team = AgentTeam::new(
            "lead-001".to_string(),
            "Test Project".to_string(),
            "/tmp/test".to_string(),
        );

        assert_eq!(team.lead_id, "lead-001");
        assert!(team.teammates.is_empty());
        assert!(team.is_member("lead-001"));
        assert!(!team.is_member("teammate-001"));
    }

    #[tokio::test]
    async fn test_teammate_management() {
        let mut team = AgentTeam::new(
            "lead-001".to_string(),
            "Test Project".to_string(),
            "/tmp/test".to_string(),
        );

        // Add teammate
        team.add_teammate("teammate-001".to_string())
            .expect("Failed to add teammate");
        assert!(team.is_member("teammate-001"));
        assert!(!team.is_lead("teammate-001"));

        // Remove teammate
        team.remove_teammate("teammate-001")
            .expect("Failed to remove teammate");
        assert!(!team.is_member("teammate-001"));
    }

    #[tokio::test]
    async fn test_task_management() {
        let team = AgentTeam::new(
            "lead-001".to_string(),
            "Test Project".to_string(),
            "/tmp/test".to_string(),
        );

        // Create a task
        {
            let mut task_list = team.task_list.write().await;
            let task_id = task_list.create_task(
                "Test Task".to_string(),
                "A test task".to_string(),
                TaskPriority::Medium,
                "lead-001".to_string(),
                TaskComplexity::Simple,
                Vec::new(),
            );

            assert_eq!(task_id, "1");
            assert_eq!(task_list.tasks.len(), 1);
        }

        // Get next task
        let task = team
            .get_next_task("lead-001")
            .await
            .expect("Failed to get next task");
        assert!(task.is_some());
        assert_eq!(task.expect("Task should not be None").title, "Test Task");
    }

    #[tokio::test]
    async fn test_messaging() {
        let mut team = AgentTeam::new(
            "lead-001".to_string(),
            "Test Project".to_string(),
            "/tmp/test".to_string(),
        );

        team.add_teammate("teammate-001".to_string())
            .expect("Failed to add teammate");

        // Send message
        team.send_message(
            "lead-001",
            "teammate-001",
            MessageType::TaskAssignment,
            "Please work on this task".to_string(),
        )
        .await
        .expect("Failed to send message");

        // Get messages
        let messages = team
            .get_messages("teammate-001")
            .await
            .expect("Failed to get messages");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].content, "Please work on this task");
    }
}
