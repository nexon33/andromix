use andromix_tui::{file::FileProcessor, image::ImageProcessor, input::InputHandler};
use std::path::Path;

/// Demo showing enhanced input capabilities
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    println!("🚀 Andromix Enhanced Input Demo");
    println!("=====================================");

    // Demo 1: Enhanced Input Handler
    println!("\n📝 Demo 1: Enhanced Input Handler");
    println!("Try pasting large text or entering a file path:");

    let mut input_handler = InputHandler::new();
    match input_handler.read_input("Enter text or file path > ") {
        Ok(result) => {
            println!("Result: {:?}", result);
        }
        Err(e) => {
            println!("Input error: {}", e);
        }
    }

    // Demo 2: File Processing
    println!("\n📁 Demo 2: File Processing");

    // Create a test file
    let test_file_path = "/tmp/test_large_file.txt";
    let large_content = "This is a test file.\n".repeat(1000);
    tokio::fs::write(test_file_path, &large_content).await?;

    let file_processor = FileProcessor::new();
    match file_processor.process_file(Path::new(test_file_path)).await {
        Ok(processed) => {
            println!("Successfully processed file:");
            println!("{}", andromix_tui::file::format_file_info(&processed));

            match &processed.content {
                andromix_tui::file::FileContent::Text {
                    is_chunked, chunks, ..
                } => {
                    if *is_chunked {
                        println!("File was split into {} chunks", chunks.len());
                    }
                }
                _ => {}
            }
        }
        Err(e) => {
            println!("File processing error: {}", e);
        }
    }

    // Demo 3: Image Processing (if available)
    println!("\n🖼️  Demo 3: Image Processing");

    let image_processor = ImageProcessor::new()?;

    // Try to list cameras
    println!("Available cameras:");
    match image_processor.list_cameras() {
        Ok(cameras) => {
            if cameras.is_empty() {
                println!("  No cameras detected (install termux-api package)");
            } else {
                for camera in cameras {
                    println!("  Camera {}: {} facing", camera.id, camera.facing);
                }
            }
        }
        Err(e) => {
            println!("  Camera detection failed: {}", e);
            println!("  Install termux-api package for camera support");
        }
    }

    // Demo 4: File Path Detection
    println!("\n🔍 Demo 4: File Path Detection");

    let test_paths = vec![
        "/etc/hosts",
        "./test.txt",
        "image.jpg",
        "data.json",
        "script.rs",
        "not a path just text",
    ];

    for path in test_paths {
        if let Some(info) = andromix_tui::input::detect_file_path(path) {
            println!(
                "  '{}' → File path detected: {:?} type",
                path, info.estimated_type
            );
        } else {
            println!("  '{}' → Regular text", path);
        }
    }

    // Cleanup
    let _ = tokio::fs::remove_file(test_file_path).await;

    println!("\n✅ Demo complete!");
    println!("\nThese enhanced features are now integrated into Andromix:");
    println!("  • Large text file pasting and processing");
    println!("  • Image analysis and camera support");
    println!("  • Multi-line input with paste detection");
    println!("  • Automatic file path recognition");
    println!("  • Support for various file types and formats");

    Ok(())
}
