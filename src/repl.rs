use crate::agent::Agent;
use crate::cli::Cli;
use crate::tui::AgentUpdate;
use crate::UltraIntegration;
use andromix_api::client::{ClaudeClient as AnthropicClient, GeminiClient, LlmProvider};
use andromix_inference::load_nanbeige;
use andromix_tools::registry::ToolRegistry;
use andromix_tui::colors;

use std::io::{self, Write};
use tokio::sync::mpsc;

pub async fn start_repl(
    cli: &Cli,
    ultra_integration: Option<UltraIntegration>,
) -> anyhow::Result<()> {
    println!(
        "\x1b[1;36mAndromix Ultra\x1b[0m v{} - AI Coding Assistant",
        env!("CARGO_PKG_VERSION")
    );

    if ultra_integration.is_some() {
        println!("🚀 Ultra Integration System: Active");
    } else {
        println!("⚠️  Ultra Integration System: Unavailable (running in basic mode)");
    }

    println!("Type your message and press Enter. /quit to exit.\n");

    // Create a real agent with session management
    let auth = andromix_core::auth::Auth::load()?;

    // Resolve model aliases to canonical names first
    let resolved_model_str: String = match cli.model.as_str() {
        "auto" | "gemini" => "gemini-2.0-flash".to_string(),
        "claude" => "claude-3-7-sonnet-latest".to_string(),
        "opus" | "opus-4.6" | "opus-4.6-ext" | "opus-ext" => "claude-3-opus-latest".to_string(),
        "local" => "local".to_string(),
        m => m.to_string(),
    };

    let client: Box<dyn LlmProvider> = if resolved_model_str == "local" {
        // Nanbeige4.1-3B via native Candle (now with progress visualization)
        colors::println_colored(
            "🧠 Local: Nanbeige4.1-3B (Native Candle)",
            colors::INFO_COLOR,
        );
        let (client, _model) = andromix_inference::load_nanbeige(cli.max_tokens, 0.7, 0.9, cli.batch_size, cli.context_size).await?;
        Box::new(client)
    } else if resolved_model_str.starts_with("claude-") {
        Box::new(AnthropicClient::new(
            auth.clone(),
            resolved_model_str.clone(),
            cli.max_tokens,
        ))
    } else if resolved_model_str.starts_with("gemini-") {
        Box::new(GeminiClient::new(
            auth.clone(),
            resolved_model_str.clone(),
            cli.max_tokens,
        ))
    } else {
        // Unknown model — attempt Gemini as fallback
        Box::new(GeminiClient::new(
            auth.clone(),
            resolved_model_str.clone(),
            cli.max_tokens,
        ))
    };

    let tool_registry = ToolRegistry::new();

    // Set up human-in-the-loop approval callback
    let approval_callback = Box::new(|name: &str, input: &serde_json::Value| {
        println!(
            "\n⚠️  APPROVAL REQUIRED: Tool '{}' wants to execute a potentially destructive action.",
            name
        );
        println!(
            "Input: {}",
            serde_json::to_string_pretty(input).unwrap_or_default()
        );
        print!("Allow? (y/N): ");
        io::stdout().flush().ok();

        let mut response = String::new();
        if io::stdin().read_line(&mut response).is_ok() {
            let r = response.trim().to_lowercase();
            r == "y" || r == "yes"
        } else {
            false
        }
    });

    let tools = std::sync::Arc::new(tool_registry.with_approval(approval_callback));
    let system_prompt = get_system_prompt(&resolved_model_str);

    // Initialize Shared Infrastructure for swarm coordination
    let db_path = dirs::home_dir().unwrap().join(".andromix/task_board.db");
    let shared_bus = std::sync::Arc::new(andromix_core::shared_bus::SharedBus::new());
    let task_board = std::sync::Arc::new(
        andromix_core::task_board::TaskBoard::with_bus(
            db_path.to_str().unwrap(),
            Some(shared_bus.clone()),
        )
        .expect("Failed to init TaskBoard"),
    );

    let mut agent = Agent::new(
        client,
        tools.clone(),
        system_prompt,
        task_board.clone(),
        shared_bus.clone(),
    );

    // Set up Gemini-powered context summarizer for dense chunking
    if let Ok(auth_for_summarizer) = andromix_core::auth::Auth::load() {
        if auth_for_summarizer.google_oauth.is_some()
            || auth_for_summarizer.gemini_api_key.is_some()
        {
            let summarizer = std::sync::Arc::new(GeminiClient::new(
                auth_for_summarizer,
                "gemini-3.1-flash".to_string(), // Use fast model for background summarization
                2048,
            ));
            agent.set_summarizer(summarizer);
        }
    }

    agent.spawn_bus_listener(resolved_model_str.clone(), None);

    // Set up fallback provider for automatic failover on rate limits
    // Gemini primary → Local fallback; Local primary → Gemini fallback
    let fallback_auth = andromix_core::auth::Auth::load().ok();
    if let Some(fb_auth) = fallback_auth {
        let (fallback, fallback_name): (Option<Box<dyn LlmProvider>>, &str) = if resolved_model_str
            .starts_with("gemini-")
        {
            // Primary is Gemini → fallback to fast local (Native)
            let local_fallback: Option<Box<dyn LlmProvider>> = {
                let (c, _m) = load_nanbeige(cli.max_tokens, 0.7, 0.9, cli.batch_size, cli.context_size).await?;
                Some(Box::new(c))
            };
            (local_fallback, "Local/Nanbeige")
        } else if resolved_model_str == "local" {
            // Primary is Local Nanbeige → fallback to Gemini
            (
                Some(Box::new(GeminiClient::new(
                    fb_auth.clone(),
                    "gemini-2.0-flash".to_string(),
                    cli.max_tokens,
                ))),
                "Gemini 2.0 Flash",
            )
        } else if resolved_model_str.starts_with("claude-") {
            // Primary is Claude (limit reached) → fallback to Gemini
            (
                Some(Box::new(GeminiClient::new(
                    fb_auth.clone(),
                    "gemini-2.0-flash".to_string(),
                    cli.max_tokens,
                ))),
                "Gemini 2.0 Flash",
            )
        } else {
            (None, "")
        };
        if let Some(fb) = fallback {
            colors::println_colored(
                &format!("🔄 Fallback provider: {}", fallback_name),
                colors::INFO_COLOR,
            );
            agent.set_fallback(fb);
        }
    }

    // Initialize session management with current directory
    let current_dir = std::env::current_dir()?;
    if let Err(e) = agent.init_session_management(Some(current_dir.to_str().unwrap_or("."))) {
        colors::eprintln_colored(
            &format!("⚠️ Session management init failed: {}", e),
            colors::WARNING_COLOR,
        );
    }

    // Initialize Streaming Server for browser monitoring
    let (streaming_server, mut streaming_rx) = crate::streaming_server::StreamingServer::new();
    let server_arc = std::sync::Arc::new(streaming_server);
    let _ = server_arc.start(8080).await;

    // Relay updates to streaming server
    let server_relay = server_arc.clone();
    tokio::spawn(async move {
        while let Ok(update) = streaming_rx.recv().await {
            server_relay.broadcast(update);
        }
    });

    let mut message = String::new();
    loop {
        message.clear();
        print!("> ");
        io::stdout().flush()?;
        io::stdin().read_line(&mut message)?;

        if message.trim().starts_with("/quit") || message.trim().starts_with("/exit") {
            break;
        }

        if message.trim().starts_with("/stats") {
            if let Some(ref _integration) = ultra_integration {
                println!("📊 Ultra System Stats:");
                println!("   Status: Active");
                continue;
            }
        }

        if message.trim().starts_with("/store ") {
            if let Some(ref integration) = ultra_integration {
                let code = message.trim_start_matches("/store ").trim();
                match integration
                    .store_context(code.to_string(), None, None)
                    .await
                {
                    Ok(id) => println!("✅ Stored context: {}", id),
                    Err(e) => println!("❌ Failed to store: {}", e),
                }
                continue;
            }
        }

        if message.trim().starts_with("/search ") {
            if let Some(ref _integration) = ultra_integration {
                let query = message.trim_start_matches("/search ").trim();
                // Simplify for now - method signature needs fixing
                println!("🔍 Search: {}", query);
                println!("   Search functionality coming soon...");
                continue;
            }
        }

        if message.trim().starts_with("/voice") {
            let duration = message
                .trim_start_matches("/voice")
                .trim()
                .parse::<u32>()
                .unwrap_or(5);
            match andromix_core::audio::record_audio(duration) {
                Ok((b64, mime)) => {
                    let audio_msg = andromix_core::types::Message {
                        role: andromix_core::types::Role::User,
                        content: vec![
                            andromix_core::types::ContentBlock::Text {
                                text: "Voice input:".to_string(),
                            },
                            andromix_core::types::ContentBlock::Audio {
                                source: andromix_core::types::AudioSource {
                                    source_type: "base64".to_string(),
                                    media_type: mime,
                                    data: b64,
                                },
                            },
                        ],
                    };

                    let (update_tx, mut update_rx) = mpsc::unbounded_channel::<AgentUpdate>();
                    let server_for_voice = server_arc.clone();
                    let render_handle = tokio::spawn(async move {
                        render_repl_updates(&mut update_rx, Some(server_for_voice)).await;
                    });

                    if let Err(e) = agent
                        .process_custom_message(audio_msg, Some(update_tx), true)
                        .await
                    {
                        colors::eprintln_colored(&format!("Error: {}", e), colors::ERROR_COLOR);
                    }
                    let _ = render_handle.await;
                }
                Err(e) => {
                    colors::eprintln_colored(
                        &format!("Failed to record audio: {}", e),
                        colors::ERROR_COLOR,
                    );
                }
            }
            continue;
        }

        if message.trim().starts_with("/selfplay") {
            let (update_tx, mut update_rx) = mpsc::unbounded_channel::<AgentUpdate>();
            let server_for_selfplay = server_arc.clone();
            let render_handle = tokio::spawn(async move {
                render_repl_updates(&mut update_rx, Some(server_for_selfplay)).await;
            });

            // Create a coordinator for self-play
            let coordinator_client = match crate::agent::create_client(
                auth.clone(),
                "gemini-2.0-flash",
                1024,
                1,
                cli.context_size,
            )
            .await
            {
                Ok(c) => c,
                Err(e) => {
                    let _ = update_tx.send(AgentUpdate::Error(format!(
                        "Failed to create coordinator client: {}",
                        e
                    )));
                    let _ = render_handle.await;
                    continue;
                }
            };

            let self_agent = Agent::new(
                coordinator_client,
                tools.clone(),
                "You are a self-play coordinator.".to_string(),
                task_board.clone(),
                shared_bus.clone(),
            );
            let mut coordinator = crate::agent::CoordinatorAgent::new(
                self_agent,
                task_board.clone(),
                shared_bus.clone(),
            );

            // Add specialists
            let local_client = crate::agent::create_client(
                auth.clone(),
                "local",
                cli.max_tokens,
                cli.batch_size,
                cli.context_size,
            )
            .await?;
            let local_specialist = Agent::new(
                local_client,
                tools.clone(),
                "You are a local research specialist.".to_string(),
                task_board.clone(),
                shared_bus.clone(),
            );
            coordinator.add_specialist("local".to_string(), local_specialist);

            let self_play = crate::self_play::SelfPlayManager::new(coordinator);
            if let Err(e) = self_play.start_session(update_tx).await {
                colors::eprintln_colored(&format!("Self-play failed: {}", e), colors::ERROR_COLOR);
            }
            let _ = render_handle.await;
            continue;
        }

        // Process the message through the agent with channel-based rendering
        let (update_tx, mut update_rx) = mpsc::unbounded_channel::<AgentUpdate>();
        let server_for_render = server_arc.clone();
        let render_handle = tokio::spawn(async move {
            render_repl_updates(&mut update_rx, Some(server_for_render)).await;
        });
        match agent.process_message(&message, Some(update_tx), true).await {
            Ok(()) => {}
            Err(e) => {
                colors::eprintln_colored(&format!("Error: {}", e), colors::ERROR_COLOR);
            }
        }
        // Wait for renderer to drain all events
        let _ = render_handle.await;
    }

    // Finalize session before exiting
    if let Err(e) = agent.finalize_session() {
        colors::eprintln_colored(
            &format!("⚠️ Session finalization failed: {}", e),
            colors::WARNING_COLOR,
        );
    }

    println!("Goodbye!");
    Ok(())
}

fn get_system_prompt(model: &str) -> String {
    // Local 3B model gets condensed ~2K-token prompt to save KV-cache
    // Full cloud models get the full instructions.md
    let is_local = model == "local" || model.contains("nanbeige") || model.contains("ollama");
    let instructions = load_instructions_for_model(!is_local);

    format!(
        r#"{instructions}

## Runtime Context
Powered by: {model}"#,
        instructions = instructions,
        model = model,
    )
}

/// Load instructions.md from the workspace root, walking up from cwd to find it.
/// Falls back to a minimal prompt if the file isn't found.
/// Load instructions — full for cloud models, condensed for 3B local.
pub fn load_instructions_for_model(full: bool) -> String {
    let filename = if full {
        "instructions.md"
    } else {
        "instructions_local.md"
    };
    let mut dir = std::env::current_dir().ok();
    while let Some(ref d) = dir {
        let candidate = d.join(filename);
        if candidate.exists() {
            if let Ok(content) = std::fs::read_to_string(&candidate) {
                tracing::info!("📋 Loaded system prompt from {}", candidate.display());
                return content;
            }
        }
        dir = d.parent().map(|p| p.to_path_buf());
    }
    // Fallback to full instructions if condensed not found
    if !full {
        return load_instructions_for_model(true);
    }
    String::from("You are Andromix, an AI coding assistant.")
}

pub fn load_instructions() -> String {
    load_instructions_for_model(true)
}

fn _load_instructions_inner() -> String {
    // Try current directory first, then walk up
    let mut dir = std::env::current_dir().ok();
    while let Some(ref d) = dir {
        let candidate = d.join("instructions.md");
        if candidate.exists() {
            if let Ok(content) = std::fs::read_to_string(&candidate) {
                tracing::info!("📋 Loaded system prompt from {}", candidate.display());
                return content;
            }
        }
        dir = d.parent().map(|p| p.to_path_buf());
    }

    // Also check the binary's directory (for installed deployments)
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let candidate = exe_dir.join("instructions.md");
            if let Ok(content) = std::fs::read_to_string(&candidate) {
                tracing::info!("📋 Loaded system prompt from {}", candidate.display());
                return content;
            }
        }
    }

    tracing::warn!("⚠️ instructions.md not found — using minimal system prompt");
    "You are Andromix, an AI coding assistant running natively in the terminal. \
     Answer the user's request using the relevant tool(s), if they are available."
        .to_string()
}

/// Drain AgentUpdate events and render them to stdout/stderr.
/// This is the REPL equivalent of the TUI's handle_agent_update loop,
/// ensuring all output goes through a single serialized path.
async fn render_repl_updates(
    rx: &mut mpsc::UnboundedReceiver<AgentUpdate>,
    server: Option<std::sync::Arc<crate::streaming_server::StreamingServer>>,
) {
    while let Some(update) = rx.recv().await {
        // Broadcast to monitoring clients
        if let Some(ref s) = server {
            s.broadcast(update.clone());
        }

        match update {
            AgentUpdate::TextDelta(text) => {
                print!("{}", text);
                io::stdout().flush().ok();
            }
            AgentUpdate::ToolStart { name, .. } => {
                colors::print_colored(&format!("\n  [{name}] "), colors::TOOL_COLOR);
            }
            AgentUpdate::ToolDone { name, is_error, .. } => {
                if is_error {
                    colors::eprintln_colored(&format!("  [{name}] error"), colors::ERROR_COLOR);
                } else {
                    colors::eprintln_colored(&format!("  [{name}] done"), colors::SUCCESS_COLOR);
                }
            }
            AgentUpdate::Error(e) => {
                colors::eprintln_colored(&format!("\nError: {e}"), colors::ERROR_COLOR);
            }
            AgentUpdate::MessageComplete => {
                // Final newline after message
            }
        }
    }
}
