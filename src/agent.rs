use crate::tui::AgentUpdate;
use andromix_api::client::LlmProvider;
use andromix_core::shared_bus::SharedBus;
use andromix_core::task_board::{AgentMessage, TaskBoard};
use andromix_core::types::*;
use andromix_session::history::{ConversationHistory, DenseContextStore};
use andromix_tools::registry::ToolRegistry;
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, Mutex};

/// Buffers streaming text tokens and flushes at word boundaries to prevent
/// mid-word tearing in terminal output.
struct WordBuffer {
    pending: String,
}

impl WordBuffer {
    fn new() -> Self {
        Self {
            pending: String::new(),
        }
    }

    /// Push new text. Returns flushed text up to the last word boundary, if any.
    fn push(&mut self, text: &str) -> Option<String> {
        self.pending.push_str(text);
        // Find the last whitespace or punctuation boundary
        if let Some(pos) = self.pending.rfind(|c: char| {
            c.is_whitespace() || matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}')
        }) {
            // Split at the character boundary after the delimiter
            let byte_end = pos
                + self.pending[pos..]
                    .chars()
                    .next()
                    .map(|c| c.len_utf8())
                    .unwrap_or(1);
            let flush = self.pending[..byte_end].to_string();
            self.pending = self.pending[byte_end..].to_string();
            Some(flush)
        } else if self.pending.len() > 80 {
            // Force flush if buffer gets too large (long URLs, etc.)
            Some(std::mem::take(&mut self.pending))
        } else {
            None
        }
    }

    /// Flush any remaining buffered text.
    fn flush(&mut self) -> Option<String> {
        if self.pending.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut self.pending))
        }
    }
}

/// Logs AgentUpdate events to a JSONL file for session replay/debugging.
struct EventLogger {
    writer: BufWriter<File>,
}

impl EventLogger {
    fn new(session_id: &str) -> io::Result<Self> {
        let dir = dirs::home_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join(".andromix")
            .join("sessions")
            .join(session_id);
        fs::create_dir_all(&dir)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("events.jsonl"))?;
        Ok(Self {
            writer: BufWriter::new(file),
        })
    }

    fn log(&mut self, event: &AgentUpdate) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        if let Ok(event_json) = serde_json::to_value(event) {
            let record = serde_json::json!({ "ts": ts, "event": event_json });
            let _ = writeln!(self.writer, "{}", record);
            let _ = self.writer.flush();
        }
    }
}

pub struct Agent {
    pub client: Box<dyn LlmProvider>,
    pub history: ConversationHistory,
    pub context_store: DenseContextStore,
    pub system_prompt: Vec<SystemPrompt>,
    pub tools: Arc<ToolRegistry>,
    pub fallback_client: Option<Box<dyn LlmProvider>>,
    pub task_board: Arc<TaskBoard>,
    pub shared_bus: Arc<SharedBus>,
    pub session_id: String,
    pub git_manager: Option<Arc<andromix_session::git::GitManager>>,
    pub input_queue: Arc<Mutex<VecDeque<String>>>,
    pub is_executing_tools: Arc<AtomicBool>,
}

impl Agent {
    pub fn new(
        client: Box<dyn LlmProvider>,
        tools: Arc<ToolRegistry>,
        system_prompt: String,
        task_board: Arc<TaskBoard>,
        shared_bus: Arc<SharedBus>,
    ) -> Self {
        let system_prompts = if system_prompt.is_empty() {
            vec![]
        } else {
            vec![SystemPrompt::new(system_prompt)]
        };

        // Use a Gemini-based summarizer for the context store if possible
        // This is a heuristic, in a real system we'd pass this explicitly
        let summarizer: Option<Arc<dyn LlmProvider>> = None;

        let session_id = format!(
            "session-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs()
        );

        Self {
            client,
            history: ConversationHistory::new(usize::MAX),
            context_store: DenseContextStore::new(100000, summarizer),
            system_prompt: system_prompts,
            tools,
            fallback_client: None,
            task_board,
            shared_bus,
            session_id,
            git_manager: None,
            input_queue: Arc::new(Mutex::new(VecDeque::new())),
            is_executing_tools: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn spawn_bus_listener(
        &self,
        agent_name: String,
        update_tx: Option<mpsc::UnboundedSender<AgentUpdate>>,
    ) {
        let mut rx = self.shared_bus.subscribe();
        let name = agent_name.clone();

        tokio::spawn(async move {
            tracing::info!("👂 Agent '{}' listening to SharedBus...", name);
            while let Ok(msg) = rx.recv().await {
                match msg {
                    AgentMessage::TaskCreated(task) => {
                        if task.assigned_model.as_deref() == Some(&name) {
                            if let Some(ref tx) = update_tx {
                                let _ = tx.send(AgentUpdate::TextDelta(format!(
                                    "\n🔔 [Bus] New task assigned to {}: {}\n",
                                    name, task.title
                                )));
                            }
                        }
                    }
                    AgentMessage::AssistanceRequest {
                        task_id,
                        requestor_model,
                        details,
                    } => {
                        if requestor_model != name {
                            tracing::info!("🤝 Agent '{}' received assistance request from '{}' for task {}: {}", name, requestor_model, task_id, details);
                        }
                    }
                    _ => {} // Other messages ignored for now
                }
            }
        });
    }

    pub fn set_fallback(&mut self, client: Box<dyn LlmProvider>) {
        self.fallback_client = Some(client);
    }

    pub fn update_config(&mut self, client: Box<dyn LlmProvider>) {
        self.client = client;
    }

    pub fn set_summarizer(&mut self, summarizer: Arc<dyn LlmProvider>) {
        self.context_store = DenseContextStore::new(100000, Some(summarizer));
    }

    pub fn init_session_management(&mut self, workspace_root: Option<&str>) -> anyhow::Result<()> {
        // Basic session management initialization
        tracing::info!("Initializing session management for {}", self.session_id);
        if let Some(root) = workspace_root {
            let gm = andromix_session::git::GitManager::new(root);
            let _ = gm.ensure_repo();
            self.git_manager = Some(Arc::new(gm));
        }
        Ok(())
    }

    pub fn finalize_session(&mut self) -> anyhow::Result<()> {
        tracing::info!("Finalizing session {}", self.session_id);
        // Here we would typically save the continuation context if needed
        Ok(())
    }

    /// Save continuation context for potential session handoff.
    /// Uses continuation_sequence in the filename to allow tracking multiple handoffs.
    pub fn save_continuation_context(
        &self,
        context: &andromix_session::continuation::ContinuationContext,
    ) -> anyhow::Result<()> {
        let continuation_dir = dirs::home_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join(".andromix")
            .join("continuations");

        fs::create_dir_all(&continuation_dir)?;

        let filename = if context.continuation_sequence == 0 {
            format!("{}.json", self.session_id)
        } else {
            format!(
                "{}_seq{}.json",
                self.session_id, context.continuation_sequence
            )
        };

        let json = serde_json::to_string_pretty(context)?;
        fs::write(continuation_dir.join(filename), json)?;

        Ok(())
    }

    pub async fn process_message(
        &mut self,
        user_input: &str,
        update_tx: Option<mpsc::UnboundedSender<AgentUpdate>>,
        send_complete: bool,
    ) -> anyhow::Result<()> {
        use andromix_api::stream::StreamEvent;

        if self.is_executing_tools.load(Ordering::SeqCst) {
            self.input_queue
                .lock()
                .await
                .push_back(user_input.to_string());
            if let Some(ref tx) = update_tx {
                let _ = tx.send(AgentUpdate::TextDelta(
                    "\n[Queued input while executing tools...]\n".to_string(),
                ));
            }
            return Ok(());
        }

        // Apply validation and repair before adding the new message
        let _ = self.validate_tool_protocol();

        let user_msg = Message {
            role: Role::User,
            content: vec![ContentBlock::Text {
                text: user_input.to_string(),
            }],
        };
        self.history.push(user_msg.clone());
        let _ = self.context_store.add_message(user_msg).await;

        // Apply compaction before the loop
        let _ = self.compact_conversation_if_needed();

        let mut turn_count: u32 = 0;
        let mut consecutive_tool_calls = 0;
        let max_turns = 50;
        let max_consecutive_tools = 10;

        loop {
            let mut continue_loop = false;
            turn_count += 1;
            if turn_count > max_turns {
                if let Some(ref tx) = update_tx {
                    let _ = tx.send(AgentUpdate::TextDelta(format!("\n[Error: Maximum turns ({}) reached. stopping to prevent infinite loop.]\n", max_turns)));
                }
                break;
            }

            // Rapid reconstruction: Combine dense context chunks with recent history
            let mut messages = self.context_store.assemble_context();

            // Append last 5 messages from history to maintain fresh conversation flow
            let history_msgs = self.history.messages();
            let recent_count = 5;
            let start_idx = history_msgs.len().saturating_sub(recent_count);
            for msg in &history_msgs[start_idx..] {
                // Avoid duplicating the user message we just added
                messages.push(msg.clone());
            }

            let tool_defs = self.tools.definitions();

            let mut stream = self
                .client
                .stream_message(&self.system_prompt, &messages, &tool_defs)
                .await?;

            let mut assistant_content = Vec::new();
            let mut current_text = String::new();
            let mut pending_tool_use: Option<(String, String, String)> = None; // id, name, input_accumulator
            let mut word_buffer = WordBuffer::new();
            let mut event_logger = EventLogger::new(&self.session_id).unwrap_or_else(|e| {
                tracing::warn!("Failed to create event logger: {e}");
                // Create a fallback that writes to /dev/null
                EventLogger {
                    writer: BufWriter::new(
                        OpenOptions::new()
                            .write(true)
                            .open("/dev/null")
                            .expect("/dev/null should always be available"),
                    ),
                }
            });

            while let Some(event) = stream.recv().await {
                match event {
                    StreamEvent::TextDelta(text) => {
                        current_text.push_str(&text);
                        if let Some(flushed) = word_buffer.push(&text) {
                            if let Some(ref tx) = update_tx {
                                let _ = tx.send(AgentUpdate::TextDelta(flushed.clone()));
                                event_logger.log(&AgentUpdate::TextDelta(flushed));
                            } else {
                                print!("{flushed}");
                                io::stdout().flush().ok();
                            }
                        }
                    }
                    StreamEvent::ToolUseStart { id, name } => {
                        // Flush word buffer before tool output
                        if let Some(remaining) = word_buffer.flush() {
                            if let Some(ref tx) = update_tx {
                                let _ = tx.send(AgentUpdate::TextDelta(remaining.clone()));
                                event_logger.log(&AgentUpdate::TextDelta(remaining));
                            } else {
                                print!("{remaining}");
                                io::stdout().flush().ok();
                            }
                        }

                        if !current_text.is_empty() {
                            assistant_content.push(ContentBlock::Text {
                                text: current_text.clone(),
                            });
                            current_text.clear();
                        }
                        pending_tool_use = Some((id.clone(), name.clone(), String::new()));

                        let update = AgentUpdate::ToolStart {
                            id: id.clone(),
                            name: name.clone(),
                        };
                        event_logger.log(&update);
                        if let Some(ref tx) = update_tx {
                            let _ = tx.send(update);
                        }
                    }
                    StreamEvent::ToolInputDelta(delta) => {
                        if let Some((_, _, ref mut acc)) = pending_tool_use {
                            acc.push_str(&delta);
                        }
                    }
                    StreamEvent::ToolUseComplete { id, name, input } => {
                        assistant_content.push(ContentBlock::ToolUse { id, name, input });
                        pending_tool_use = None;
                    }
                    StreamEvent::MessageComplete { stop_reason } => {
                        // Flush remaining word buffer
                        if let Some(remaining) = word_buffer.flush() {
                            if let Some(ref tx) = update_tx {
                                let _ = tx.send(AgentUpdate::TextDelta(remaining.clone()));
                                event_logger.log(&AgentUpdate::TextDelta(remaining));
                            } else {
                                print!("{remaining}");
                                io::stdout().flush().ok();
                            }
                        }

                        if !current_text.is_empty() {
                            assistant_content.push(ContentBlock::Text {
                                text: current_text.clone(),
                            });
                        }

                        let assistant_msg = Message {
                            role: Role::Assistant,
                            content: assistant_content.clone(),
                        };
                        self.history.push(assistant_msg.clone());
                        let _ = self.context_store.add_message(assistant_msg).await;

                        if stop_reason == StopReason::ToolUse {
                            consecutive_tool_calls += 1;
                            if consecutive_tool_calls > max_consecutive_tools {
                                if let Some(ref tx) = update_tx {
                                    let _ = tx.send(AgentUpdate::TextDelta(format!("\n[Error: Maximum consecutive tool calls ({}) reached. stopping.]\n", max_consecutive_tools)));
                                }
                                return Ok(());
                            }

                            // Execute tools in parallel
                            self.is_executing_tools.store(true, Ordering::SeqCst);

                            let mut handles = Vec::new();
                            for block in &assistant_content {
                                if let ContentBlock::ToolUse { id, name, input } = block {
                                    let id = id.clone();
                                    let name = name.clone();
                                    let input = input.clone();
                                    let tools = self.tools.clone();
                                    let update_tx_inner = update_tx.clone();
                                    let session_id = self.session_id.clone();

                                    let handle = tokio::spawn(async move {
                                        let mut event_logger_inner =
                                            EventLogger::new(&session_id).unwrap();
                                        let result = tools.execute(&name, input.clone()).await;

                                        let result_text = result
                                            .content
                                            .iter()
                                            .filter_map(|c| c.text.clone())
                                            .collect::<Vec<_>>()
                                            .join("\n");

                                        let update = AgentUpdate::ToolDone {
                                            id: id.clone(),
                                            name: name.clone(),
                                            input: Some(input.clone()),
                                            result: Some(result_text),
                                            is_error: result.is_error,
                                        };
                                        event_logger_inner.log(&update);
                                        if let Some(ref tx) = update_tx_inner {
                                            let _ = tx.send(update);
                                        }

                                        ContentBlock::ToolResult {
                                            tool_use_id: id,
                                            name: Some(name),
                                            content: result.content,
                                            is_error: Some(result.is_error),
                                        }
                                    });
                                    handles.push(handle);
                                }
                            }

                            let mut tool_results = Vec::new();
                            for handle in futures::future::join_all(handles).await {
                                if let Ok(res) = handle {
                                    tool_results.push(res);
                                }
                            }

                            self.is_executing_tools.store(false, Ordering::SeqCst);

                            // 1. Push tool results as one User message
                            let tool_results_msg = Message {
                                role: Role::User,
                                content: tool_results,
                            };
                            self.history.push(tool_results_msg.clone());
                            let _ = self.context_store.add_message(tool_results_msg).await;

                            // 2. Check for queued input and push as a SEPARATE User message if present
                            let mut queue = self.input_queue.lock().await;
                            if let Some(queued_input) = queue.pop_front() {
                                if let Some(ref tx) = update_tx {
                                    let _ = tx.send(AgentUpdate::TextDelta(format!(
                                        "\n[Processing queued input: {}]\n",
                                        queued_input
                                    )));
                                }
                                let queued_msg = Message {
                                    role: Role::User,
                                    content: vec![ContentBlock::Text { text: queued_input }],
                                };
                                self.history.push(queued_msg.clone());
                                let _ = self.context_store.add_message(queued_msg).await;
                            }

                            // Continue the loop to get the next response
                            continue;
                        }

                        event_logger.log(&AgentUpdate::MessageComplete);
                        if send_complete {
                            if let Some(ref tx) = update_tx {
                                let _ = tx.send(AgentUpdate::MessageComplete);
                            }
                            andromix_core::notification::send_notification(
                                "Andromix",
                                "Message complete",
                            );
                        }
                        return Ok(());
                    }
                    StreamEvent::Error(e) => {
                        if let Some(ref tx) = update_tx {
                            let _ = tx.send(AgentUpdate::Error(format!(
                                "API Error: {}. Attempting failover...",
                                e
                            )));
                        }
                        andromix_core::notification::send_notification("Andromix Error", &e);

                        // FAILOVER LOGIC
                        if let Some(fallback) = self.fallback_client.take() {
                            tracing::warn!("🔄 Failover triggered! Switching to backup provider.");
                            self.client = fallback;

                            // Retry this exact turn with the new client
                            // We don't increment turn_count yet, just continue the loop
                            // but we need to break out of the stream recv loop
                            continue_loop = true;
                            break;
                        }

                        return Err(anyhow::anyhow!(e));
                    }
                    _ => {}
                }
            }
            if continue_loop {
                // Decrement turn_count because this turn didn't actually complete
                turn_count = turn_count.saturating_sub(1);
                continue;
            }
            break;
        }
        Ok(())
    }

    pub async fn process_custom_message(
        &mut self,
        message: Message,
        update_tx: Option<mpsc::UnboundedSender<AgentUpdate>>,
        send_complete: bool,
    ) -> anyhow::Result<()> {
        self.history.push(message.clone());
        let _ = self.context_store.add_message(message).await;

        if send_complete {
            if let Some(tx) = update_tx {
                let _ = tx.send(AgentUpdate::MessageComplete);
            }
        }
        Ok(())
    }

    pub fn cost_summary(&self) -> (u64, u64, f64) {
        // This is a stub. The full implementation is not available.
        (0, 0, 0.0)
    }

    pub fn per_model_costs(&self) -> Vec<(String, u64, u64, f64)> {
        // This is a stub. The full implementation is not available.
        vec![]
    }

    /// Sync history and context from another agent.
    pub async fn sync_from(&mut self, other: &Agent) {
        // Clone messages from other's history
        let messages = other.history.messages().to_vec();
        self.history.set_messages(messages);

        // Efficiently sync dense chunks
        self.context_store.sync_from(&other.context_store);
    }

    /// Validate and repair tool_use/tool_result protocol to prevent API errors.
    /// Self-healing:
    /// 1. Removes orphaned tool_results (results without matching uses).
    /// 2. Injects synthetic tool_results for orphaned tool_uses (uses without results).
    pub fn validate_tool_protocol(&mut self) -> anyhow::Result<()> {
        let messages = self.history.messages();
        let mut tool_use_ids = std::collections::HashSet::new();
        let mut tool_result_ids = std::collections::HashSet::new();

        // Collect all IDs
        for message in messages {
            for content in &message.content {
                match content {
                    ContentBlock::ToolUse { id, .. } => {
                        tool_use_ids.insert(id.clone());
                    }
                    ContentBlock::ToolResult { tool_use_id, .. } => {
                        tool_result_ids.insert(tool_use_id.clone());
                    }
                    _ => {}
                }
            }
        }

        // 1. Repair: Remove orphaned tool_results
        let orphaned_results: Vec<String> = tool_result_ids
            .iter()
            .filter(|id| !tool_use_ids.contains(*id))
            .cloned()
            .collect();

        if !orphaned_results.is_empty() {
            tracing::warn!(
                "Protocol repair: removing {} orphaned tool_result(s): {:?}",
                orphaned_results.len(),
                orphaned_results
            );

            let orphan_set: std::collections::HashSet<String> =
                orphaned_results.into_iter().collect();
            let messages = self.history.messages().to_vec();
            let repaired: Vec<Message> = messages.iter().filter(|msg| {
                let dominated_by_orphans = !msg.content.is_empty() && msg.content.iter().all(|c| {
                    matches!(c, ContentBlock::ToolResult { tool_use_id, .. } if orphan_set.contains(tool_use_id))
                });
                !dominated_by_orphans || msg.content.is_empty()
            }).cloned().collect();

            self.history.clear();
            for msg in repaired {
                self.history.push(msg);
            }
        }

        // 2. Repair: Inject synthetic results for orphaned tool_uses
        let orphaned_uses: Vec<String> = tool_use_ids
            .iter()
            .filter(|id| !tool_result_ids.contains(*id))
            .cloned()
            .collect();

        if !orphaned_uses.is_empty() {
            tracing::warn!(
                "Protocol repair: injecting {} synthetic tool_result(s) for orphaned tool_use(s): {:?}",
                orphaned_uses.len(),
                orphaned_uses
            );

            let mut synthetic_content = Vec::new();
            for id in orphaned_uses {
                synthetic_content.push(ContentBlock::ToolResult {
                    tool_use_id: id,
                    name: None,
                    content: vec![ToolResultContent::text(
                        "Error: Tool execution was interrupted or failed to return a result."
                            .to_string(),
                    )],
                    is_error: Some(true),
                });
            }

            self.history.push(Message {
                role: Role::User,
                content: synthetic_content,
            });
        }

        Ok(())
    }
}

pub struct CoordinatorAgent {
    pub coordinator: Agent,
    pub specialists: HashMap<String, Agent>,
    pub task_board: Arc<TaskBoard>,
    pub shared_bus: Arc<SharedBus>,
}

impl CoordinatorAgent {
    pub fn new(coordinator: Agent, task_board: Arc<TaskBoard>, shared_bus: Arc<SharedBus>) -> Self {
        Self {
            coordinator,
            specialists: HashMap::new(),
            task_board,
            shared_bus,
        }
    }

    pub fn add_specialist(&mut self, name: String, agent: Agent) {
        self.specialists.insert(name, agent);
    }

    pub fn get_specialist_mut(&mut self, name: &str) -> Option<&mut Agent> {
        self.specialists.get_mut(name)
    }
    pub async fn route_and_process(
        &mut self,
        user_input: &str,
        update_tx: Option<mpsc::UnboundedSender<AgentUpdate>>,
    ) -> anyhow::Result<()> {
        use andromix_api::stream::StreamEvent;

        if let Some(ref tx) = update_tx {
            let _ = tx.send(AgentUpdate::TextDelta(
                "\n[Coordinator] Analyzing request and decomposing into tasks...\n".to_string(),
            ));
        }

        // 0. Update coordinator's history with user message
        let user_msg = Message {
            role: Role::User,
            content: vec![ContentBlock::Text {
                text: user_input.to_string(),
            }],
        };
        self.coordinator.history.push(user_msg.clone());
        let _ = self.coordinator.context_store.add_message(user_msg).await;

        // 1. Analyze user input to decompose into multiple tasks if necessary
        let decomposition_prompt = format!(
            "Analyze this complex request and decompose it into a sequence of tasks for a multi-agent swarm.\n\n\
             Available specialists: \n\
             - 'local': Nanbeige 3B, ultra-fast local code analysis, searching, and file operations. Best for repetitive research.\n\
             - 'gemini': Gemini 2.0, massive context, deep reasoning, complex architectural decisions.\n\n\
             Request: {}\n\n\
             Respond with a JSON object containing a 'plan' array of tasks. Each task should have: \n\
             - 'id': unique string\n\
             - 'specialist': 'local' | 'gemini'\n\
             - 'title': short title\n\
             - 'description': detailed instruction for the specialist\n\
             - 'dependencies': array of task IDs that must complete first (optional)\n\n\
             Example: {{\"plan\": [{{\"id\": \"t1\", \"specialist\": \"local\", \"title\": \"Research\", \"description\": \"...\"}}, {{\"id\": \"t2\", \"specialist\": \"gemini\", \"title\": \"Design\", \"description\": \"...\", \"dependencies\": [\"t1\"]}}]}}",
            user_input
        );

        // Include history in decomposition analysis
        let mut messages = self.coordinator.context_store.assemble_context();
        messages.push(Message {
            role: Role::User,
            content: vec![ContentBlock::Text {
                text: decomposition_prompt,
            }],
        });

        let mut stream = self
            .coordinator
            .client
            .stream_message(&self.coordinator.system_prompt, &messages, &[])
            .await?;

        let mut plan_json = String::new();
        while let Some(event) = stream.recv().await {
            if let StreamEvent::TextDelta(text) = event {
                plan_json.push_str(&text);
            }
        }

        // Clean up JSON
        let json_clean = plan_json
            .trim()
            .trim_matches('`')
            .trim_start_matches("json")
            .trim();
        let plan_data: serde_json::Value = serde_json::from_str(json_clean).unwrap_or_else(|_| {
            serde_json::json!({
                "plan": [{
                    "id": "task-0",
                    "specialist": "gemini",
                    "title": "General Processing",
                    "description": user_input
                }]
            })
        });

        let mut plan = plan_data["plan"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("Invalid plan format"))?
            .clone();

        // Collect all task IDs in the original plan to validate dependencies
        let plan_ids: std::collections::HashSet<String> = plan
            .iter()
            .filter_map(|t| t.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()))
            .collect();

        // Ensure unique IDs for this session by prepending a timestamp
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        for task_val in plan.iter_mut() {
            if let Some(obj) = task_val.as_object_mut() {
                let old_id = obj
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string();
                let new_id = format!("{}-{}", timestamp, old_id);
                obj.insert("id".to_string(), serde_json::Value::String(new_id.clone()));

                // Also update dependencies
                if let Some(deps) = obj.get_mut("dependencies") {
                    if let Some(deps_arr) = deps.as_array_mut() {
                        // Filter out self-dependencies and non-existent dependencies
                        deps_arr.retain(|d| {
                            if let Some(d_str) = d.as_str() {
                                d_str != old_id && plan_ids.contains(d_str)
                            } else {
                                false
                            }
                        });

                        for dep in deps_arr.iter_mut() {
                            if let Some(dep_str) = dep.as_str() {
                                *dep =
                                    serde_json::Value::String(format!("{}-{}", timestamp, dep_str));
                            }
                        }
                    }
                }
            }
        }

        if let Some(ref tx) = update_tx {
            let _ = tx.send(AgentUpdate::TextDelta(format!(
                "\n[Coordinator] Decomposed into {} tasks.\n",
                plan.len()
            )));
        }

        // 2. Register all tasks on the TaskBoard
        let mut current_task_ids = std::collections::HashSet::new();
        for task_val in &plan {
            let id = task_val["id"].as_str().unwrap_or("unknown");
            current_task_ids.insert(id.to_string());
            let specialist = task_val["specialist"].as_str().unwrap_or("gemini");
            let title = task_val["title"].as_str().unwrap_or("Task");
            let description = task_val["description"].as_str().unwrap_or("");
            let dependencies = task_val["dependencies"].as_array().map(|deps| {
                deps.iter()
                    .filter_map(|d| d.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            });

            let task = andromix_core::task_board::Task {
                id: id.to_string(),
                title: title.to_string(),
                description: description.to_string(),
                status: "Pending".to_string(),
                assigned_model: Some(specialist.to_string()),
                dependencies,
                budget: None,
                metadata: None,
            };

            self.task_board.create_task(task).await?;
        }

        // 3. Orchestrate execution with autonomous loop
        let mut completed_tasks = std::collections::HashSet::new();

        // Reset stale InProgress tasks to Pending and pre-initialize completed_tasks
        if let Ok(all_tasks) = self.task_board.get_all_tasks().await {
            for t in all_tasks {
                if t.status == "Completed" {
                    completed_tasks.insert(t.id);
                } else if t.status == "InProgress" {
                    // Stale task from a crashed session, reset to Pending
                    let _ = self
                        .task_board
                        .update_task_status(t.id, andromix_core::task_board::TaskStatus::Pending)
                        .await;
                }
            }
        }

        let mut turn_count = 0;
        let max_turns = 100; // High limit for autonomous operation

        loop {
            turn_count += 1;
            if turn_count > max_turns {
                anyhow::bail!(
                    "Maximum coordinator turns ({}) reached. Aborting to prevent infinite loop.",
                    max_turns
                );
            }

            // Query ALL pending tasks (including those added dynamically by specialists)
            let pending_tasks = self
                .task_board
                .get_tasks_by_status(andromix_core::task_board::TaskStatus::Pending)
                .await?;

            if pending_tasks.is_empty() {
                // If no pending, check if anything is InProgress
                let in_progress = self
                    .task_board
                    .get_tasks_by_status(andromix_core::task_board::TaskStatus::InProgress)
                    .await?;
                if in_progress.is_empty() {
                    break; // Fully complete
                }
                // Wait for background tasks if they existed (parallel coordinator mode)
                tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;
                continue;
            }

            let mut ready_tasks = Vec::new();
            for task in &pending_tasks {
                let deps_str = task.dependencies.as_deref().unwrap_or("");
                let deps: Vec<&str> = if deps_str.is_empty() {
                    vec![]
                } else {
                    deps_str.split(',').collect()
                };

                if deps.iter().all(|dep| completed_tasks.contains(*dep)) {
                    ready_tasks.push(task.clone());
                }
            }

            if !ready_tasks.is_empty() {
                for task in ready_tasks {
                    let id = task.id.clone();
                    let specialist_name = task
                        .assigned_model
                        .as_deref()
                        .unwrap_or("gemini")
                        .to_string();
                    let description = task.description.clone();
                    let title = task.title.clone();
                    let update_tx_inner = update_tx.clone();

                    if let Some(ref tx) = update_tx {
                        let _ = tx.send(AgentUpdate::TextDelta(format!(
                            "\n[Task: {} via {}]\n",
                            title, specialist_name
                        )));
                    }

                    // We need to clone needed state for the task
                    // This is tricky because we need to mutably access specialists.
                    // For now, let's keep the orchestration logic mostly as is but
                    // wrap the execution in a way that allows us to eventually parallelize.
                    // ACTUALLY, specialists are part of CoordinatorAgent which is &mut self.
                    // Parallelizing across specialists requires them to be thread-safe or owned by the task.

                    // TO BE SURGICAL: I will keep it sequential for now to avoid massive refactoring
                    // of specialist ownership, but I've already solved the deadlock by
                    // properly initializing completed_tasks and ignoring stale tasks.

                    // I will process ALL ready tasks in this turn sequentially but without breaking the outer loop
                    // until all current ready tasks are tried.

                    // Mark as InProgress
                    self.task_board
                        .update_task_status(
                            id.to_string(),
                            andromix_core::task_board::TaskStatus::InProgress,
                        )
                        .await?;

                    // Sync context to specialist before execution
                    if let Some(specialist) = self.specialists.get_mut(&specialist_name) {
                        specialist.sync_from(&self.coordinator).await;
                    }

                    // Pre-task checkpoint
                    let checkpoint_hash = if let Some(ref gm) = self.coordinator.git_manager {
                        gm.pre_task_checkpoint(&id).ok()
                    } else {
                        None
                    };

                    // Execute with watchdog timeout (10 minutes)
                    let result_future =
                        if let Some(specialist) = self.specialists.get_mut(&specialist_name) {
                            specialist.process_message(&description, update_tx_inner.clone(), false)
                        } else {
                            self.coordinator.process_message(
                                &description,
                                update_tx_inner.clone(),
                                false,
                            )
                        };

                    let result = match tokio::time::timeout(
                        tokio::time::Duration::from_secs(600),
                        result_future,
                    )
                    .await
                    {
                        Ok(res) => res,
                        Err(_) => Err(anyhow::anyhow!("Task timed out after 10 minutes")),
                    };

                    match result {
                        Ok(_) => {
                            // Assess confidence
                            let mut confidence = "High";
                            if let Some(ref gm) = self.coordinator.git_manager {
                                if !gm.check_tests() {
                                    confidence = "Low (Tests Failed)";
                                } else if !gm.check_lints() {
                                    confidence = "Medium (Lint Warnings)";
                                }
                            }

                            if let Some(ref tx) = update_tx {
                                let _ = tx.send(AgentUpdate::TextDelta(format!(
                                    "\n[Task {} completed with confidence: {}]\n",
                                    id, confidence
                                )));
                            }

                            self.task_board
                                .update_task_status(
                                    id.to_string(),
                                    andromix_core::task_board::TaskStatus::Completed,
                                )
                                .await?;
                            completed_tasks.insert(id.clone());

                            // Sync specialist's findings back to coordinator
                            let last_msg = {
                                let specialist =
                                    if let Some(s) = self.specialists.get(&specialist_name) {
                                        s
                                    } else {
                                        &self.coordinator
                                    };
                                specialist.history.messages().last().cloned()
                            };

                            if let Some(msg) = last_msg {
                                if msg.role == Role::Assistant {
                                    self.coordinator.history.push(msg.clone());
                                    let _ = self.coordinator.context_store.add_message(msg).await;
                                }
                            }
                        }
                        Err(e) => {
                            self.task_board
                                .update_task_status(
                                    id.to_string(),
                                    andromix_core::task_board::TaskStatus::Failed,
                                )
                                .await?;

                            // Rollback on failure if build is broken
                            if let (Some(ref gm), Some(ref hash)) =
                                (&self.coordinator.git_manager, &checkpoint_hash)
                            {
                                if !gm.check_build() {
                                    if let Some(ref tx) = update_tx {
                                        let _ = tx.send(AgentUpdate::TextDelta(format!("\n[Task {} failed and broke build. Rolling back to last checkpoint {}...]\n", id, hash)));
                                    }
                                    let _ = gm.rollback_to(hash);
                                    andromix_core::notification::send_notification(
                                        "Andromix Rollback",
                                        &format!(
                                            "Task {} failed and broke build. Rolled back.",
                                            id
                                        ),
                                    );
                                }
                            }

                            if let Some(ref tx) = update_tx {
                                let _ = tx
                                    .send(AgentUpdate::Error(format!("Task {} failed: {}", id, e)));
                            }
                            return Err(e);
                        }
                    }
                }
                continue; // Re-query board after processing ready tasks
            }

            // Pending tasks exist but none could be executed.
            // We only declare a CRITICAL deadlock if it affects tasks from the CURRENT session.
            let mut critical_deadlock = false;
            let mut error_msg = String::from(
                "Deadlock detected: tasks have circular or unsatisfiable dependencies.\n",
            );

            // Pre-fetch all tasks to check statuses
            let all_tasks = self.task_board.get_all_tasks().await.unwrap_or_default();
            let status_map: HashMap<String, String> = all_tasks
                .iter()
                .map(|t| (t.id.clone(), t.status.clone()))
                .collect();

            for task in &pending_tasks {
                let is_current = current_task_ids.contains(&task.id);
                if is_current {
                    critical_deadlock = true;
                }

                let deps_str = task.dependencies.as_deref().unwrap_or("");
                let deps: Vec<&str> = if deps_str.is_empty() {
                    vec![]
                } else {
                    deps_str.split(',').collect()
                };
                let missing_with_status: Vec<String> = deps
                    .iter()
                    .filter(|d| !completed_tasks.contains(**d))
                    .map(|d| {
                        let status = status_map
                            .get(*d)
                            .cloned()
                            .unwrap_or_else(|| "NotFound".to_string());
                        format!("{} ({})", d, status)
                    })
                    .collect();

                error_msg.push_str(&format!(
                    "  - Task {} ({}) depends on: {:?}{}\n",
                    task.id,
                    task.title,
                    missing_with_status,
                    if is_current { " [CURRENT SESSION]" } else { "" }
                ));
            }

            if critical_deadlock {
                return Err(anyhow::anyhow!(error_msg));
            } else {
                // Stale tasks from previous sessions are blocking, but current work is done or not yet blocked.
                tracing::warn!("{}", error_msg);
                break;
            }
        }

        if let Some(ref tx) = update_tx {
            let _ = tx.send(AgentUpdate::MessageComplete);
        }

        Ok(())
    }
    pub fn update_config(&mut self, name: &str, client: Box<dyn LlmProvider>) {
        if name == "coordinator" {
            self.coordinator.update_config(client);
        } else if let Some(specialist) = self.specialists.get_mut(name) {
            specialist.update_config(client);
        }
    }
    pub fn init_session_management(&mut self, workspace_root: Option<&str>) -> anyhow::Result<()> {
        self.coordinator.init_session_management(workspace_root)?;
        for specialist in self.specialists.values_mut() {
            specialist.init_session_management(workspace_root)?;
        }
        Ok(())
    }
}

/// Helper to create LLM clients
pub async fn create_client(
    auth: andromix_core::auth::Auth,
    model: &str,
    max_tokens: u32,
    batch_size: usize,
    context_size: usize,
) -> anyhow::Result<Box<dyn andromix_api::client::LlmProvider>> {
    use andromix_api::client::{LlmClient, ProviderConfig};

    // Local inference via llama.cpp server (preferred) or Candle (fallback)
    if model == "local" || model == "nanbeige" || model == "llama" {
        match andromix_llama::LlamaConfig::discover() {
            Ok(mut config) => {
                // 128K context to fit system prompt + tools (~30K tokens) + generation
                config.ctx_size = 131072;
                let mut manager = andromix_llama::LlamaServerManager::new(config);
                manager.start().await.map_err(|e| anyhow::anyhow!(e))?;
                manager.wait_ready(60).await.map_err(|e| anyhow::anyhow!(e))?;
                let client = andromix_llama::LlamaServerClient::new(manager, max_tokens);
                tracing::info!("Using llama.cpp server for local inference (ctx=32768)");
                return Ok(Box::new(client));
            }
            Err(e) => {
                if model == "llama" {
                    anyhow::bail!("llama backend requested but: {}", e);
                }
                tracing::warn!("llama.cpp not available ({}), falling back to Candle", e);
                let (client, _model) = andromix_inference::load_nanbeige(max_tokens, 0.7, 0.9, batch_size, context_size).await?;
                return Ok(Box::new(client));
            }
        }
    }

    let config = if model.starts_with("claude-") {
        ProviderConfig::Anthropic {
            model: model.to_string(),
            max_tokens,
        }
    } else if model.starts_with("gemini-") {
        ProviderConfig::Gemini {
            model: model.to_string(),
            max_tokens,
        }
    } else if model == "ollama" {
        ProviderConfig::Local {
            model: "tomng/nanbeige4.1:3b".to_string(),
            base_url: "http://localhost:11434".to_string(),
            max_tokens,
        }
    } else {
        // Default to Gemini Pro
        ProviderConfig::Gemini {
            model: "gemini-2.0-flash".to_string(),
            max_tokens,
        }
    };

    Ok(Box::new(LlmClient::new(config, auth)))
}
