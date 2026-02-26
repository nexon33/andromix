//! The SharedBus is the communication backbone for the multi-agent swarm.
// It allows agents to broadcast messages to all other participating agents.

use crate::task_board::AgentMessage;
use tokio::sync::broadcast;

const BUS_CAPACITY: usize = 100;

#[derive(Debug)]
pub struct SharedBus {
    tx: broadcast::Sender<AgentMessage>,
}

impl SharedBus {
    pub fn new() -> Self {
        let (tx, _rx) = broadcast::channel(BUS_CAPACITY);
        Self { tx }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AgentMessage> {
        self.tx.subscribe()
    }

    pub async fn broadcast(&self, message: AgentMessage) {
        if self.tx.send(message).is_err() {
            // This can happen if there are no subscribers. It's generally safe to ignore.
            tracing::warn!("Failed to broadcast message: no active subscribers.");
        }
    }
}

impl Default for SharedBus {
    fn default() -> Self {
        Self::new()
    }
}
