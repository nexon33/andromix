use crate::agent::CoordinatorAgent;
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};
use tui_textarea::{Input, Key, TextArea};

#[derive(Debug, Clone, serde::Serialize)]
pub enum AgentUpdate {
    TextDelta(String),
    ToolStart { name: String, id: String },
    ToolDone {
        name: String,
        id: String,
        input: Option<serde_json::Value>,
        result: Option<String>,
        is_error: bool,
    },
    MessageComplete,
    Error(String),
}

pub struct App<'a> {
    // ... other fields
    agent: Option<Arc<Mutex<CoordinatorAgent>>>,
    tx: Option<mpsc::UnboundedSender<AgentUpdate>>,
    pub textarea: TextArea<'a>,
}

impl<'a> App<'a> {
    // ... other methods
    pub fn new() -> anyhow::Result<Self> {
        Ok(App {
            agent: None,
            tx: None,
            textarea: TextArea::default(),
        })
    }

    pub fn set_agent(&mut self, agent: Arc<Mutex<CoordinatorAgent>>) {
        self.agent = Some(agent);
    }

    pub fn set_sender(&mut self, tx: mpsc::UnboundedSender<AgentUpdate>) {
        self.tx = Some(tx);
    }

    pub async fn run(
        &mut self,
        rx: &mut mpsc::UnboundedReceiver<AgentUpdate>,
    ) -> anyhow::Result<()> {
        // ... TUI logic
        Ok(())
    }

    pub async fn handle_input(&mut self, input: Input) {
        match input {
            Input {
                key: Key::Enter, ..
            } => {
                if let Some(agent) = self.agent.clone() {
                    if let Some(tx) = self.tx.clone() {
                        let input = self.textarea.lines().join("\n");
                        self.textarea = TextArea::default();
                        tokio::spawn(async move {
                            let mut agent = agent.lock().await;
                            if let Err(e) = agent.route_and_process(&input, Some(tx)).await {
                                eprintln!("Error processing message: {}", e);
                            }
                        });
                    }
                }
            }
            _ => {
                self.textarea.input(input);
            }
        }
    }
}
