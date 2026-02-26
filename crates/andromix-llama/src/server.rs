use crate::config::LlamaConfig;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::process::{Child, Command};
use tracing::{info, warn, error};

pub struct LlamaServerManager {
    config: LlamaConfig,
    process: Option<Child>,
    ready: Arc<AtomicBool>,
}

impl LlamaServerManager {
    pub fn new(config: LlamaConfig) -> Self {
        Self {
            config,
            process: None,
            ready: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn port(&self) -> u16 {
        self.config.port
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.config.port)
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Relaxed)
    }

    /// Start the llama-server subprocess.
    pub async fn start(&mut self) -> Result<(), String> {
        if self.process.is_some() {
            return Ok(());
        }

        let binary = &self.config.server_binary;
        if !binary.exists() {
            return Err(format!("llama-server not found at: {}", binary.display()));
        }

        let args = self.config.to_server_args();
        // Print to stderr for immediate visibility (bypasses log level filtering)
        eprintln!(
            "[andromix-llama] Starting: {} {}",
            binary.display(),
            args.join(" ")
        );
        info!(
            "Starting llama-server: {} {}",
            binary.display(),
            args.join(" ")
        );

        let child = Command::new(binary)
            .args(&args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("Failed to spawn llama-server: {}", e))?;

        info!("llama-server started with PID {}", child.id().unwrap_or(0));
        self.process = Some(child);
        self.ready.store(false, Ordering::Relaxed);

        Ok(())
    }

    /// Poll /health until the server reports ready.
    /// Timeout after `timeout_secs` seconds.
    pub async fn wait_ready(&self, timeout_secs: u64) -> Result<(), String> {
        let url = format!("{}/health", self.base_url());
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(2))
            .build()
            .map_err(|e| e.to_string())?;

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);

        loop {
            if tokio::time::Instant::now() > deadline {
                return Err(format!(
                    "llama-server did not become ready within {}s",
                    timeout_secs
                ));
            }

            match client.get(&url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    self.ready.store(true, Ordering::Relaxed);
                    info!("llama-server is ready on port {}", self.config.port);
                    return Ok(());
                }
                Ok(resp) => {
                    // 503 = still loading model
                    let status = resp.status();
                    if status.as_u16() != 503 {
                        warn!("llama-server health check returned {}", status);
                    }
                }
                Err(_) => {
                    // Connection refused = server not up yet
                }
            }

            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }

    /// Stop the server gracefully.
    pub async fn stop(&mut self) {
        if let Some(ref mut child) = self.process {
            info!("Stopping llama-server...");

            // Try SIGTERM first via kill()
            if let Err(e) = child.kill().await {
                warn!("Failed to kill llama-server: {}", e);
            } else {
                let _ = child.wait().await;
                info!("llama-server stopped");
            }
        }
        self.process = None;
        self.ready.store(false, Ordering::Relaxed);
    }

    /// Check if the subprocess is still running.
    pub fn is_running(&mut self) -> bool {
        if let Some(ref mut child) = self.process {
            match child.try_wait() {
                Ok(Some(_status)) => {
                    // Process exited
                    self.ready.store(false, Ordering::Relaxed);
                    false
                }
                Ok(None) => true,  // Still running
                Err(e) => {
                    error!("Error checking llama-server status: {}", e);
                    false
                }
            }
        } else {
            false
        }
    }

    /// Restart the server (stop + start + wait_ready).
    pub async fn restart(&mut self) -> Result<(), String> {
        self.stop().await;
        self.start().await?;
        self.wait_ready(60).await
    }
}

impl Drop for LlamaServerManager {
    fn drop(&mut self) {
        if let Some(ref mut child) = self.process {
            // Best-effort synchronous kill on drop.
            // kill_on_drop(true) on the Child should handle this,
            // but we log it for visibility.
            let pid = child.id().unwrap_or(0);
            if pid > 0 {
                info!("Dropping LlamaServerManager, killing PID {}", pid);
                // kill_on_drop handles the actual kill
            }
        }
    }
}
