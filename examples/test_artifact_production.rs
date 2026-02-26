use andromix_core::task_board::{Artifact, Task, TaskBoard};
use anyhow::Result;

#[tokio::main]
async fn main() -> Result<()> {
    let db_path = "/data/data/com.termux/files/home/.andromix/task_board.db";
    let board = TaskBoard::new(db_path)?;

    println!("🚀 Production Test: Creating Phase 5 Artifact...");

    // 1. Create the task if it doesn't exist
    let task = Task {
        id: "task-01".to_string(),
        title: "Snapdragon 8 Elite Optimization".to_string(),
        description: "Implement native acceleration for ASUS ROG Phone 10".to_string(),
        status: "InProgress".to_string(),
        assigned_model: Some("Nanbeige 4.1-3B".to_string()),
        dependencies: None,
        budget: None,
        metadata: None,
    };

    // ignore if already exists for this test
    let _ = board.create_task(task).await;

    // 2. Add the artifact
    let artifact = Artifact {
        id: 0,                          // Auto-incremented
        task_id: "task-01".to_string(), // Referencing the first task
        artifact_type: "Roadmap".to_string(),
        content: "andromix/roadmap/phase-5-mobile-native/08-snapdragon-8-elite-acceleration.md"
            .to_string(),
        description: Some(
            "Snapdragon 8 Elite Acceleration Blueprint with Keyed Inference".to_string(),
        ),
        timestamp: String::new(), // Set by DB
        metadata: Some(r#"{"status": "finalized", "encryption": "keyed"}"#.to_string()),
    };

    board.add_artifact(artifact).await?;

    println!("✅ Artifact recorded in TaskBoard. Workforce Agent alignment confirmed.");

    Ok(())
}
