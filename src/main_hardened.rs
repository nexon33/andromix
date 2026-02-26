mod agent;
mod cli;
mod repl;
mod startup_improvements;
mod session_validation;

use andromix_api::client::AnthropicClient;
use andromix_core::auth::Auth;
use andromix_core::config::Config;
use andromix_core::paths::paths;
use andromix_session::persistence::SessionStore;
use andromix_tools::registry::ToolRegistry;
use clap::Parser;
use startup_improvements::SystemPromptBuilder;
use session_validation::restore_session_safely;
use std::time::Instant;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let startup_time = Instant::now();
    
    // Initialize tracing with error handling
    if let Err(e) = init_tracing() {
        eprintln!("Warning: Could not initialize logging: {}", e);
    }

    let cli = cli::Cli::parse();
    let p = paths();

    // Handle subcommands first
    if let Some(command) = &cli.command {
        return handle_subcommands(command, &p).await;
    }

    // Print environment info
    if cli.info {
        print_environment_info(&p);
        return Ok(());
    }

    // Ensure directories exist with better error handling
    if let Err(e) = p.ensure_dirs() {
        eprintln!("❌ Failed to create required directories: {}", e);
        eprintln!("💡 Check permissions for: {}", p.home.display());
        std::process::exit(1);
    }

    // Load config with fallback
    let config = Config::load();

    // Load authentication with improved error messaging
    let auth = load_authentication(&cli, &config)?;

    // Set working directory safely
    if let Some(ref cwd) = cli.cwd {
        if let Err(e) = std::env::set_current_dir(cwd) {
            eprintln!("❌ Cannot change to directory {}: {}", cwd.display(), e);
            std::process::exit(1);
        }
    }

    // Build components with validation
    let model = cli.model;
    let max_tokens = cli.max_tokens;
    
    println!("🤖 Starting Andromix {} ({})", env!("CARGO_PKG_VERSION"), model);
    
    // Create system prompt builder with caching
    let mut prompt_builder = SystemPromptBuilder::new();
    let system_prompt = prompt_builder.build(&model, &auth).await;
    
    // Initialize client and tools  
    let client = AnthropicClient::new(auth, model.clone(), max_tokens);
    let tools = ToolRegistry::default_registry();
    let mut agent_instance = agent::Agent::new(client, tools, system_prompt);

    // Handle session restoration with validation
    let session_restored = handle_session_restoration(&cli, &mut agent_instance).await?;

    let startup_duration = startup_time.elapsed();
    if startup_duration.as_millis() > 1000 {
        println!("⚡ Startup completed in {:.1}s", startup_duration.as_secs_f32());
    }

    // Non-interactive mode
    if let Some(prompt) = cli.prompt {
        return run_single_prompt(&mut agent_instance, &prompt).await;
    }

    // Interactive REPL with session info
    if session_restored {
        println!("💬 Session restored. Type your message or /help for commands.");
    } else {
        println!("💬 New session started. Type your message or /help for commands.");
    }
    
    repl::run_repl(agent_instance).await
}

/// Initialize tracing with fallback options
fn init_tracing() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
        )
        .with_writer(std::io::stderr)
        .try_init()
        .map_err(|e| anyhow::anyhow!("Tracing initialization failed: {}", e))
}

/// Handle CLI subcommands with error recovery
async fn handle_subcommands(
    command: &cli::Commands,
    paths: &andromix_core::paths::Paths
) -> anyhow::Result<()> {
    match command {
        cli::Commands::Auth { action } => {
            // Ensure directories exist for auth operations
            if let Err(e) = paths.ensure_dirs() {
                eprintln!("Warning: Could not create config directories: {}", e);
            }
            
            match action {
                cli::AuthAction::Login => {
                    println!("🔐 Initiating OAuth login...");
                    match Auth::oauth_login().await {
                        Ok(_) => println!("✅ Login successful!"),
                        Err(e) => {
                            eprintln!("❌ Login failed: {}", e);
                            std::process::exit(1);
                        }
                    }
                }
                cli::AuthAction::Status => {
                    Auth::print_status();
                }
                cli::AuthAction::Logout => {
                    match Auth::logout() {
                        Ok(_) => println!("✅ Logged out successfully"),
                        Err(e) => {
                            eprintln!("❌ Logout failed: {}", e);
                            std::process::exit(1);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Print comprehensive environment information
fn print_environment_info(paths: &andromix_core::paths::Paths) {
    println!("andromix {}", env!("CARGO_PKG_VERSION"));
    println!("Platform: {} ({})", std::env::consts::OS, std::env::consts::ARCH);
    println!("Termux: {}", paths.is_termux());
    println!("Home: {}", paths.home.display());
    println!("Tmp: {}", paths.tmp_dir.display());
    println!("Config: {}", paths.config_dir.display());
    println!("Data: {}", paths.data_dir.display());
    if let Some(prefix) = &paths.prefix {
        println!("Prefix: {}", prefix.display());
    }
    
    // Additional diagnostics
    let cwd = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    println!("Working directory: {}", cwd);
    
    // Check tool availability
    println!("\nTool availability:");
    check_tool_availability("git");
    check_tool_availability("grep");
    check_tool_availability("find");
}

/// Check if external tools are available
fn check_tool_availability(tool: &str) {
    match std::process::Command::new(tool).arg("--version").output() {
        Ok(output) if output.status.success() => {
            println!("  ✅ {} available", tool);
        }
        Ok(_) => println!("  ⚠️  {} found but version check failed", tool),
        Err(_) => println!("  ❌ {} not found", tool),
    }
}

/// Load authentication with improved error handling
fn load_authentication(cli: &cli::Cli, config: &Config) -> anyhow::Result<Auth> {
    // CLI flag > env var > config file > OAuth
    if let Some(api_key) = cli.api_key.clone().or_else(|| config.resolve_api_key()) {
        return Ok(Auth::ApiKey(api_key));
    }
    
    match Auth::load() {
        Ok(auth) => Ok(auth),
        Err(e) => {
            eprintln!("❌ Authentication required but not found: {}", e);
            eprintln!("💡 Run 'andromix auth login' to authenticate with Claude");
            eprintln!("💡 Or set ANTHROPIC_API_KEY environment variable");
            eprintln!("💡 Or use --api-key flag");
            std::process::exit(1);
        }
    }
}

/// Handle session restoration with validation and recovery
async fn handle_session_restoration(
    cli: &cli::Cli,
    agent: &mut agent::Agent
) -> anyhow::Result<bool> {
    if cli.resume {
        match SessionStore::most_recent() {
            Ok(Some(id)) => {
                println!("🔄 Resuming most recent session: {}", id);
                restore_session_safely(agent, &id).await
            }
            Ok(None) => {
                println!("💡 No previous sessions found. Starting fresh.");
                Ok(false)
            }
            Err(e) => {
                eprintln!("⚠️  Could not load recent session: {}. Starting fresh.", e);
                Ok(false)
            }
        }
    } else if let Some(ref session_id) = cli.session {
        println!("🔄 Restoring session: {}", session_id);
        restore_session_safely(agent, session_id).await
    } else {
        Ok(false)
    }
}

/// Run single prompt with error handling
async fn run_single_prompt(
    agent: &mut agent::Agent,
    prompt: &str
) -> anyhow::Result<()> {
    match agent.process_message(prompt).await {
        Ok(_) => Ok(()),
        Err(e) => {
            eprintln!("❌ Error processing message: {}", e);
            std::process::exit(1);
        }
    }
}