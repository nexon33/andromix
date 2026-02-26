use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "andromix",
    version,
    about = "AI coding assistant for Termux - native Rust alternative to Claude Code"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Message to send (non-interactive mode)
    #[arg(short = 'p', long = "prompt")]
    pub prompt: Option<String>,

    /// Model to use
    #[arg(short, long, default_value = "auto")]
    pub model: String,

    /// Maximum tokens in response
    #[arg(long, default_value = "16384")]
    pub max_tokens: u32,

    /// Number of concurrent decode streams for local inference
    #[arg(long, default_value = "4")]
    pub batch_size: usize,

    /// Maximum context size for local inference (tokens)
    #[arg(long, default_value = "131072")]
    pub context_size: usize,

    /// API key (overrides Claude Code OAuth if provided)
    #[arg(long, env = "ANTHROPIC_API_KEY", hide_env_values = true)]
    pub api_key: Option<String>,

    /// Working directory
    #[arg(short = 'd', long)]
    pub cwd: Option<String>,

    /// Resume the most recent session
    #[arg(long)]
    pub resume: bool,

    /// Resume a specific session by ID
    #[arg(long)]
    pub session: Option<String>,

    /// Print version and environment info
    #[arg(long)]
    pub info: bool,

    /// Use basic line input instead of enhanced input
    #[arg(long)]
    pub basic_input: bool,

    /// Use legacy agent (disable optimizations)
    #[arg(long)]
    pub legacy: bool,

    /// Quiet mode (minimal output)
    #[arg(long, short)]
    pub quiet: bool,

    /// Start in TUI mode (Experimental)
    #[arg(long)]
    pub tui: bool,

    /// Run in the background (detach from terminal)
    #[arg(long)]
    pub background: bool,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Authentication management
    Auth {
        #[command(subcommand)]
        action: AuthAction,
    },
    /// Ultra Integration System commands
    Ultra {
        #[command(subcommand)]
        action: UltraAction,
    },
}

#[derive(Subcommand, Debug)]
pub enum AuthAction {
    /// Login with your Anthropic/Claude account via OAuth
    Login,
    /// Login with your Google account (Gemini) via access token
    GoogleLogin,
    /// Show current authentication status
    Status,
    /// Remove stored credentials
    Logout,
}

#[derive(Subcommand, Debug)]
pub enum UltraAction {
    /// Show system statistics
    Stats,
    /// Run system benchmarks
    Benchmark,
    /// Clean up old data and optimize storage
    Cleanup,
}
