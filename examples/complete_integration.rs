use andromix::agent::{Agent, CoordinatorAgent};
use andromix_api::client::{GeminiClient, LlmProvider};
use andromix_core::shared_bus::SharedBus;
use andromix_core::task_board::TaskBoard;
use andromix_tools::registry::ToolRegistry;
use std::sync::Arc;
use tokio::sync::mpsc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    println!("🚀 Starting Complete Integration Test: NTT Kernel Swarm Optimization");
    println!("------------------------------------------------------------------");

    let auth = andromix_core::auth::Auth::load()?;
    let tools = Arc::new(ToolRegistry::default_registry());

    // Infrastructure
    let db_path = "/data/data/com.termux/files/home/.andromix/task_board_test.db";
    let _ = std::fs::remove_file(db_path); // Start fresh
    let shared_bus = Arc::new(SharedBus::new());
    let task_board = Arc::new(TaskBoard::with_bus(db_path, Some(shared_bus.clone()))?);

    // 1. Setup Specialists
    let coordinator_client: Box<dyn LlmProvider> = Box::new(GeminiClient::new(
        auth.clone(),
        "gemini-2.0-flash".into(),
        4096,
    ));
    let local_client: Box<dyn LlmProvider> = Box::new(GeminiClient::new(
        auth.clone(),
        "gemini-2.0-flash".into(),
        4096,
    )); // Simulation using Gemini for test speed
    let gemini_client: Box<dyn LlmProvider> = Box::new(GeminiClient::new(
        auth.clone(),
        "gemini-2.0-flash".into(),
        4096,
    ));

    let coordinator = Agent::new(
        coordinator_client,
        tools.clone(),
        "You are the swarm coordinator.".into(),
        task_board.clone(),
        shared_bus.clone(),
    );
    let local_specialist = Agent::new(
        local_client,
        tools.clone(),
        "You are the local research specialist (Nanbeige Sim).".into(),
        task_board.clone(),
        shared_bus.clone(),
    );
    let gemini_specialist = Agent::new(
        gemini_client,
        tools.clone(),
        "You are the logic specialist (Gemini Pro).".into(),
        task_board.clone(),
        shared_bus.clone(),
    );

    let mut swarm = CoordinatorAgent::new(coordinator, task_board.clone(), shared_bus.clone());
    swarm.add_specialist("local".into(), local_specialist);
    swarm.add_specialist("gemini".into(), gemini_specialist);

    // 2. Complex Request
    let request = "I need to optimize the NTT (Number Theoretic Transform) kernel for our FHE library. \
                   First, search for the latest Qualcomm Snapdragon 8 Elite NPU optimization techniques for NTT. \
                   Then, analyze the current build output of our NTT kernel using the build optimizer to identify aliasing issues. \
                   Finally, suggest a BF16-optimized implementation that uses the SPU permutation key for IP protection.";

    println!("📥 User Request: {}", request);

    // 3. Process with UI feedback simulation
    let (tx, mut rx) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        while let Some(update) = rx.recv().await {
            match update {
                andromix::tui::AgentUpdate::TextDelta(t) => print!("{}", t),
                andromix::tui::AgentUpdate::ToolStart { name, .. } => {
                    println!("\n🛠️  Tool Started: {}", name)
                }
                andromix::tui::AgentUpdate::ToolDone { name, is_error, .. } => {
                    println!("✅ Tool Finished: {} (Error: {})", name, is_error)
                }
                _ => {}
            }
        }
    });

    println!("\n🧠 Swarm thinking...\n");
    swarm.route_and_process(request, Some(tx)).await?;

    println!("\n------------------------------------------------------------------");
    println!("✅ Swarm integration test completed successfully.");

    // Verify TaskBoard entries
    let tasks = task_board.get_pending_tasks().await?; // Should be empty if all completed
    let completed = task_board
        .get_tasks_by_status(andromix_core::task_board::TaskStatus::Completed)
        .await?;

    println!("📊 Final Swarm Stats:");
    println!("   - Tasks Created: {}", completed.len() + tasks.len());
    println!("   - Tasks Completed: {}", completed.len());

    Ok(())
}
