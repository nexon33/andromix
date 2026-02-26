use crate::agent::CoordinatorAgent;
use crate::tui::AgentUpdate;
use std::sync::Arc;
use tokio::sync::mpsc;

pub struct SelfPlayManager {
    coordinator: Arc<tokio::sync::Mutex<CoordinatorAgent>>,
}

impl SelfPlayManager {
    pub fn new(coordinator: CoordinatorAgent) -> Self {
        Self {
            coordinator: Arc::new(tokio::sync::Mutex::new(coordinator)),
        }
    }

    pub async fn start_session(
        &self,
        update_tx: mpsc::UnboundedSender<AgentUpdate>,
    ) -> anyhow::Result<()> {
        let _ = update_tx.send(AgentUpdate::TextDelta(
            "🎮 Starting Self-Play Training Session...
"
            .to_string(),
        ));

        // 1. Generate Task
        let generation_prompt = "Generate a challenging but safe coding task to improve our autonomous capabilities. 
                                 Focus on Rust refactoring or adding tests. 
                                 The task must be executable in the current directory and verifiable via tests.";

        let mut coordinator = self.coordinator.lock().await;

        let _ = update_tx.send(AgentUpdate::TextDelta(
            "
[1/3] Generating autonomous task...
"
            .to_string(),
        ));
        coordinator
            .route_and_process(generation_prompt, Some(update_tx.clone()))
            .await?;

        // 2. Execute Task (Coordinator already does this by decomposing and delegating)
        let _ = update_tx.send(AgentUpdate::TextDelta(
            "
[2/3] Executing autonomous task...
"
            .to_string(),
        ));
        // (Execution happens inside route_and_process if it generates tasks)

        // 3. Evaluate Result
        let _ = update_tx.send(AgentUpdate::TextDelta(
            "
[3/3] Evaluating result...
"
            .to_string(),
        ));
        let evaluation_prompt = "Review the changes made in the last task. Did we succeed? 
                                 Run tests and check for regressions. 
                                 Provide a score from 1-10 and suggestions for improvement.";
        coordinator
            .route_and_process(evaluation_prompt, Some(update_tx.clone()))
            .await?;

        let _ = update_tx.send(AgentUpdate::TextDelta(
            "
✅ Self-Play Session Complete. Training data saved to session logs.
"
            .to_string(),
        ));
        let _ = update_tx.send(AgentUpdate::MessageComplete);

        Ok(())
    }
}
