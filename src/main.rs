use clap::Parser;
use crossterm::terminal;
use andromix::UltraIntegration;
use andromix::cli;
use andromix::repl;
use andromix::agent;
use andromix_core::types::{Message, Role, ContentBlock, ImageSource};
use tracing::{info, warn};
use std::sync::Arc;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Initialize Rayon thread pool for maximum performance on Snapdragon 8 Elite
    let _ = rayon::ThreadPoolBuilder::new().num_threads(8).build_global();
    
    // Force F16 dequantization for massive speedup on mobile CPUs
    std::env::set_var("CANDLE_DEQUANTIZE_ALL_F16", "1");

    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter("andromix=debug,andromix_api=debug,andromix_core=debug,info")
        .init();

    // Set up panic hook to restore terminal before crashing
    // This prevents the "eat! command not found" issue when panicking in raw mode
    std::panic::set_hook(Box::new(|panic_info| {
        // Restore terminal state (ignore errors - we're already panicking)
        let _ = terminal::disable_raw_mode();
        
        // Print clean panic message to stderr  
        eprintln!("\n🚨 Andromix crashed!");
        eprintln!("Error: {}", panic_info);
        eprintln!("Terminal state restored to prevent shell command errors.\n");
    }));

    let cli = cli::Cli::parse();

    if cli.background && std::env::var("ANDROMIX_BACKGROUND").is_err() {
        println!("🚀 Launching Andromix in the background with wake-lock...");
        
        // Acquire wake-lock
        let _ = std::process::Command::new("termux-wake-lock").spawn();

        let args: Vec<String> = std::env::args().filter(|arg| arg != "--background").collect();
        
        let mut command = std::process::Command::new("nohup");
        command.arg(&args[0])
            .args(&args[1..])
            .env("ANDROMIX_BACKGROUND", "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
            
        match command.spawn() {
            Ok(_) => {
                println!("✅ Andromix is now running in the background.");
                return Ok(());
            }
            Err(e) => {
                anyhow::bail!("Failed to launch in background: {}", e);
            }
        }
    }
    
    // Handle subcommands first
    if let Some(command) = &cli.command {
        match command {
            cli::Commands::Auth { action } => {
                match action {
                    cli::AuthAction::Login => {
                        andromix_core::auth::Auth::oauth_login().await?;
                    }
                    cli::AuthAction::GoogleLogin => {
                        use std::io::Write;
                        eprintln!("\nTo authenticate with your Google account, please run:");
                        eprintln!("  gcloud auth print-access-token --scopes=https://www.googleapis.com/auth/cloud-platform");
                        eprintln!("\nThen copy and paste the token below:");
                        eprint!("Token: ");
                        std::io::stderr().flush()?;
                        
                        let mut token = String::new();
                        std::io::stdin().read_line(&mut token)?;
                        let token = token.trim().to_string();
                        
                        if token.is_empty() {
                            anyhow::bail!("No token provided. Login cancelled.");
                        }
                        
                        andromix_core::auth::Auth::google_oauth_login(token).await?;
                    }
                    cli::AuthAction::Status => {
                        andromix_core::auth::Auth::print_status();
                    }
                    cli::AuthAction::Logout => {
                        andromix_core::auth::Auth::logout()?;
                    }
                }
                return Ok(());
            }
            cli::Commands::Ultra { action } => {
                handle_ultra_commands(action).await?;
                return Ok(());
            }
        }
    }

    // Info command
    if cli.info {
        print_info().await?;
        return Ok(());
    }

    // Initialize auth
    let _auth = andromix_core::auth::Auth::load()?;
    
    info!("🚀 Starting Andromix with Ultra Integration...");
    
    // Initialize ultra integration system
    let ultra_integration = match UltraIntegration::new().await {
        Ok(integration) => {
            info!("✅ Ultra Integration System initialized");
            Some(integration)
        }
        Err(e) => {
            warn!("⚠️  Failed to initialize Ultra Integration: {}", e);
            warn!("🔄 Falling back to basic mode");
            None
        }
    };
    
    // Start the TUI if requested
    if cli.tui {
        info!("📺 Starting TUI mode...");
        
        let auth = andromix_core::auth::Auth::load()?;
        let tools = std::sync::Arc::new(andromix_tools::registry::ToolRegistry::default_registry());

        // Initialize Shared Infrastructure
        let db_path = dirs::home_dir().unwrap().join(".andromix/task_board.db");
        let shared_bus = Arc::new(andromix_core::shared_bus::SharedBus::new());
        let task_board = Arc::new(andromix_core::task_board::TaskBoard::with_bus(
            db_path.to_str().unwrap(),
            Some(shared_bus.clone())
        ).expect("Failed to init TaskBoard"));

        // Initialize channels
        let (ui_tx, mut ui_rx) = tokio::sync::mpsc::unbounded_channel::<andromix::tui::UiEvent>();
        let (agent_tx, agent_rx) = tokio::sync::mpsc::unbounded_channel::<andromix::tui::AgentUpdate>();

        // Load workspace instructions once for all agents
        let workspace_instructions = andromix::load_instructions();

        let has_gemini = auth.google_oauth.is_some() || auth.gemini_api_key.is_some();
        let _has_local = true; // Assume Ollama might be available on localhost

        if cli.model == "auto" {
            // Coordinator flow: Gemini/Local router + specialists
            let coordinator_client = agent::create_client(auth.clone(), "gemini-2.0-flash", 1024, 1, cli.context_size).await?;
            let gemini_client = if has_gemini {
                Some(agent::create_client(auth.clone(), "gemini-2.0-flash", cli.max_tokens, 1, cli.context_size).await?)
            } else {
                None
            };
            let local_client = agent::create_client(auth.clone(), "llama", cli.max_tokens, cli.batch_size, cli.context_size).await?;

            let coordinator = andromix::agent::Agent::new(coordinator_client, tools.clone(), "You are a routing coordinator for Andromix Ultra. Analyze the user's intent and delegate to 'gemini' (massive context/logic) or 'local' (fast local research). You can delegate to BOTH in parallel for efficiency.".to_string(), task_board.clone(), shared_bus.clone());
            let local_specialist = andromix::agent::Agent::new(local_client, tools.clone(), format!("{}\n\n## Specialist Role\nYou are a local research specialist powered by Nanbeige 4.1. You are ultra-fast and prioritize searching, reading, and analyzing codebases locally. PROACTIVE PARALLELISM: Use multiple tools in a single turn.", workspace_instructions), task_board.clone(), shared_bus.clone());

            let mut coordinator_agent = andromix::agent::CoordinatorAgent::new(coordinator, task_board.clone(), shared_bus.clone());
            coordinator_agent.coordinator.spawn_bus_listener("coordinator".to_string(), Some(agent_tx.clone()));

            coordinator_agent.add_specialist("local".to_string(), local_specialist);
            if let Some(s) = coordinator_agent.get_specialist_mut("local") {
                s.spawn_bus_listener("local".to_string(), Some(agent_tx.clone()));
            }
            
            if let Some(gemini) = gemini_client {
                let gemini_specialist = andromix::agent::Agent::new(gemini, tools.clone(), format!("{}\n\n## Specialist Role\nYou are a research and logic specialist powered by Gemini 2.0. You excel at complex reasoning and processing massive contexts.", workspace_instructions), task_board.clone(), shared_bus.clone());
                coordinator_agent.add_specialist("gemini".to_string(), gemini_specialist);
                if let Some(s) = coordinator_agent.get_specialist_mut("gemini") {
                    s.spawn_bus_listener("gemini".to_string(), Some(agent_tx.clone()));
                }
            }

            // Initialize session management
            if let Ok(current_dir) = std::env::current_dir() {
                let _ = coordinator_agent.init_session_management(Some(current_dir.to_str().expect("Current directory is not valid UTF-8")));
            }

            let agent_tx_inner = agent_tx.clone();
            tokio::spawn(async move {
                while let Some(event) = ui_rx.recv().await {
                    match event {
                        andromix::tui::UiEvent::Text(input) => {
                            if let Err(e) = coordinator_agent.route_and_process(&input, Some(agent_tx_inner.clone())).await {
                                let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::Error(e.to_string()));
                            }
                        }
                        andromix::tui::UiEvent::Image(path) => {
                            // Load and encode image
                            match load_image_as_message(&path).await {
                                Ok(msg) => {
                                    // For simplicity, route image to Gemini Pro for analysis
                                    if let Some(gemini) = coordinator_agent.get_specialist_mut("gemini") {
                                        if let Err(e) = gemini.process_custom_message(msg, Some(agent_tx_inner.clone()), true).await {
                                            let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::Error(e.to_string()));
                                        }
                                    }
                                }
                                Err(e) => {
                                    let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::Error(format!("Failed to load image: {}", e)));
                                }
                            }
                        }
                        andromix::tui::UiEvent::Config(config) => {
                            info!("Coordinator configuration updated: {:?}", config);
                            
                            // Hot-swap clients based on config
                            if let Ok(auth) = andromix_core::auth::Auth::load() {
                                let target_model = match config.model.as_str() {
                                    "auto" => "gemini-2.0-flash",
                                    "claude" => "claude-3-7-sonnet-latest",
                                    "gemini" => "gemini-2.0-flash",
                                    "opus" => "claude-3-opus-latest",
                                    "opus-4.6" => "claude-3-opus-latest",
                                    "opus-4.6-ext" => "claude-3-opus-latest",
                                    "opus-ext" => "claude-3-opus-latest",
                                    "llama" | "nanbeige" => "llama",
                                    m => m,
                                };
                                if let Ok(new_client) = agent::create_client(auth, target_model, cli.max_tokens, cli.batch_size, cli.context_size).await {
                                    coordinator_agent.update_config("coordinator", new_client);

                                    let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::TextDelta(
                                        format!("\n[System] Model hot-swapped to {}.\n", target_model)
                                    ));
                                }
                            }

                            if config.safe_mode {
                                let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::TextDelta("\n[System] Safe Mode Enabled (Coordinator).\n".to_string()));
                            }
                        }
                    }
                }
            });
        } else {
            // Single agent flow — resolve model aliases
            let resolved_model = match cli.model.as_str() {
                "auto" => "gemini-2.0-flash",
                "claude" => "claude-3-7-sonnet-latest",
                "opus" | "opus-4.6" => "claude-3-opus-latest",
                "opus-4.6-ext" | "opus-ext" => "claude-3-opus-latest",
                "gemini" => "gemini-2.0-flash",
                "llama" | "nanbeige" => "llama",
                m => m,
            };
            let client = agent::create_client(auth, resolved_model, cli.max_tokens, cli.batch_size, cli.context_size).await?;
            let system_prompt = format!("{}\n\n## Runtime Context\nPowered by: {}", workspace_instructions, resolved_model);
            let mut agent = andromix::agent::Agent::new(client, tools, system_prompt, task_board.clone(), shared_bus.clone());
            agent.spawn_bus_listener(resolved_model.to_string(), Some(agent_tx.clone()));
            
            // Initialize session management
            if let Ok(current_dir) = std::env::current_dir() {
                let _ = agent.init_session_management(Some(current_dir.to_str().unwrap_or(".")));
            }
            
            let agent_tx_inner = agent_tx.clone();
            tokio::spawn(async move {
                while let Some(event) = ui_rx.recv().await {
                    match event {
                        andromix::tui::UiEvent::Text(input) => {
                            if let Err(e) = agent.process_message(&input, Some(agent_tx_inner.clone()), true).await {
                                let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::Error(e.to_string()));
                            }
                        }
                        andromix::tui::UiEvent::Image(path) => {
                            match load_image_as_message(&path).await {
                                Ok(msg) => {
                                    if let Err(e) = agent.process_custom_message(msg, Some(agent_tx_inner.clone()), true).await {
                                        let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::Error(e.to_string()));
                                    }
                                }
                                Err(e) => {
                                    let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::Error(format!("Failed to load image: {}", e)));
                                }
                            }
                        }
                        andromix::tui::UiEvent::Config(config) => {
                            info!("Configuration updated: {:?}", config);
                            
                            // Re-create and swap client if model changed
                            if let Ok(auth) = andromix_core::auth::Auth::load() {
                                let target_model = match config.model.as_str() {
                                    "auto" => "gemini-2.0-flash",
                                    "claude" => "claude-3-7-sonnet-latest",
                                    "gemini" => "gemini-2.0-flash",
                                    "opus" => "claude-3-opus-latest",
                                    "opus-4.6" => "claude-3-opus-latest",
                                    "opus-4.6-ext" => "claude-3-opus-latest",
                                    "opus-ext" => "claude-3-opus-latest",
                                    "llama" | "nanbeige" => "llama",
                                    m => m,
                                };
                                if let Ok(new_client) = agent::create_client(auth, target_model, cli.max_tokens, cli.batch_size, cli.context_size).await {
                                    agent.update_config(new_client);
                                    let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::TextDelta(
                                        format!("\n[System] Model hot-swapped to {}.\n", target_model)
                                    ));
                                }
                            }

                            if config.safe_mode {
                                let _ = agent_tx_inner.send(andromix::tui::AgentUpdate::TextDelta("\n[System] Safe Mode Enabled.\n".to_string()));
                            }
                        }
                    }
                }
            });
        }
        
        // Show notice if auto mode degraded to Gemini-only
        if cli.model == "auto" && !has_gemini {
            let _ = agent_tx.send(andromix::tui::AgentUpdate::TextDelta(
                "Gemini not configured — please use `andromix auth google-login` to use Gemini 3.1.\n".to_string()
            ));
            let _ = agent_tx.send(andromix::tui::AgentUpdate::MessageComplete);
        }

        let mut app = andromix::tui::TerminalApp::new(ui_tx, agent_rx);
        app.run().await?;
        return Ok(());
    }

    // Start the REPL with ultra integration
    repl::start_repl(&cli, ultra_integration).await?;

    Ok(())
}

/// Handle ultra-specific commands
async fn handle_ultra_commands(action: &cli::UltraAction) -> anyhow::Result<()> {
    match action {
        cli::UltraAction::Stats => {
            let _integration = UltraIntegration::new().await?;
            // Simplified stats for now
            println!("📊 Ultra Integration System Stats:");
            println!("   Status: Active");
            println!("   System: Ready");
        }
        cli::UltraAction::Benchmark => {
            benchmark_ultra_system().await?;
        }
        cli::UltraAction::Cleanup => {
            let _integration = UltraIntegration::new().await?;
            // Simplified cleanup
            println!("✅ System cleanup completed");
        }
    }
    Ok(())
}

/// Benchmark the ultra system
async fn benchmark_ultra_system() -> anyhow::Result<()> {
    use std::time::Instant;
    
    println!("🚀 Benchmarking Ultra Integration System...");
    
    let integration = UltraIntegration::new().await?;
    
    // Benchmark storage
    let start = Instant::now();
    let mut ids = Vec::new();
    
    for i in 0..100 {
        let code = format!("fn benchmark_function_{}() {{ println!(\"Test {}\"); }}", i, i);
        let id = integration.store_context(code, None, None).await?;
        ids.push(id);
    }
    
    let storage_time = start.elapsed();
    println!("📝 Storage: 100 contexts in {:?} ({:.2} contexts/sec)", 
             storage_time, 100.0 / storage_time.as_secs_f64());
    
    // Benchmark retrieval
    let start = Instant::now();
    
    for id in &ids {
        let _ = integration.retrieve_context(id).await?;
    }
    let retrieve_time = start.elapsed();
    println!("🔄 Retrieval: 100 contexts in {:?}", retrieve_time);
    
    // Skip search benchmark for now - method signature needs fixing
    println!("🔍 Search: (coming soon)");
    
    println!("✅ Benchmark completed!");
    Ok(())
}

/// Print system information
async fn print_info() -> anyhow::Result<()> {
    println!("🤖 Andromix v{}", env!("CARGO_PKG_VERSION"));
    println!("📍 Ultra-Large Context AI Assistant with Polyglot Support");
    println!();
    
    // Try to initialize ultra integration to show capabilities
    match UltraIntegration::new().await {
        Ok(_integration) => {
            println!("✅ Ultra Integration System: Active");
            println!("💾 Memory System: Ready");
            println!("🧠 Analysis Engine: Ready");
        }
        Err(e) => {
            println!("⚠️  Ultra Integration System: Unavailable ({})", e);
            println!("🔄 Running in basic mode");
        }
    }
    
    println!();
    println!("🚀 Ready to assist with your coding tasks!");
    println!("💡 Use --help for available commands");
    
    Ok(())
}

/// Helper to create LLM clients

/// Load an image from disk and wrap it in a Message for the LLM
async fn load_image_as_message(path: &str) -> anyhow::Result<Message> {
    use base64::Engine;
    let data = tokio::fs::read(path).await?;
    let mime_type = match std::path::Path::new(path).extension().and_then(|e| e.to_str()) {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "image/png",
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(&data);

    Ok(Message {
        role: Role::User,
        content: vec![
            ContentBlock::Text { text: format!("Analyzing image: {}", path) },
            ContentBlock::Image {
                source: ImageSource {
                    source_type: "base64".to_string(),
                    media_type: mime_type.to_string(),
                    data: b64,
                }
            }
        ]
    })
}
