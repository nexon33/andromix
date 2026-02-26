use crate::tui::AgentUpdate;
use futures_util::SinkExt;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio_tungstenite::accept_async;

pub struct StreamingServer {
    tx: broadcast::Sender<AgentUpdate>,
}

impl StreamingServer {
    pub fn new() -> (Self, broadcast::Receiver<AgentUpdate>) {
        let (tx, rx) = broadcast::channel(100);
        (Self { tx }, rx)
    }

    pub async fn start(&self, port: u16) -> anyhow::Result<()> {
        let addr = format!("127.0.0.1:{}", port);
        let listener = TcpListener::bind(&addr).await?;
        println!("📡 Streaming server listening on ws://{}", addr);

        let tx = self.tx.clone();

        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let tx = tx.clone();
                tokio::spawn(async move {
                    if let Ok(mut ws_stream) = accept_async(stream).await {
                        let mut rx = tx.subscribe();
                        while let Ok(update) = rx.recv().await {
                            if let Ok(json) = serde_json::to_string(&update) {
                                if ws_stream
                                    .send(tokio_tungstenite::tungstenite::Message::Text(
                                        json.into(),
                                    ))
                                    .await
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        }
                    }
                });
            }
        });

        Ok(())
    }

    pub fn broadcast(&self, update: AgentUpdate) {
        let _ = self.tx.send(update);
    }
}
