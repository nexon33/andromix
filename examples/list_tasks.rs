use andromix_core::task_board::TaskBoard;
use anyhow::Result;

#[tokio::main]
async fn main() -> Result<()> {
    let db_path = "/data/data/com.termux/files/home/.andromix/task_board.db";
    let board = TaskBoard::new(db_path)?;

    println!("📋 Current Tasks in TaskBoard:");
    // We don't have a direct list_tasks method in TaskBoard yet,
    // but we can query by ID if we know them, or add a list_tasks method.
    // Let's check task-01 which was created in the other test.
    if let Some(task) = board.get_task("task-01".to_string()).await? {
        println!("Task ID: {}", task.id);
        println!("Title: {}", task.title);
        println!("Status: {}", task.status);

        let artifacts = board.get_artifacts("task-01".to_string()).await?;
        println!("Artifacts ({}):", artifacts.len());
        for art in artifacts {
            println!(
                "  - [{}] {}: {}",
                art.artifact_type,
                art.content,
                art.description.unwrap_or_default()
            );
        }
    } else {
        println!("Task 'task-01' not found.");
    }

    Ok(())
}
