//! Demonstration of the Ultra Integration System

use andromix::ultra_integration::{IntegrationConfig, UltraIntegration};
use andromix_polyglot::SupportedLanguage;
use anyhow::Result;

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize logging
    tracing_subscriber::fmt().with_env_filter("info").init();

    println!("🚀 Ultra Integration System Demo");

    // Create integration system
    let config = IntegrationConfig {
        enable_analysis: true,
        enable_execution: false, // Keep disabled for safety in demo
        ..Default::default()
    };

    let integration = UltraIntegration::with_config(config).await?;
    println!("✅ Integration system initialized");

    // Store some code examples
    let rust_code = r#"
fn fibonacci(n: u32) -> u32 {
    match n {
        0 => 0,
        1 => 1,
        _ => fibonacci(n - 1) + fibonacci(n - 2),
    }
}

fn main() {
    println!("Fibonacci(10) = {}", fibonacci(10));
}
"#;

    let python_code = r#"
def fibonacci(n):
    if n <= 1:
        return n
    return fibonacci(n-1) + fibonacci(n-2)

def main():
    print(f"Fibonacci(10) = {fibonacci(10)}")

if __name__ == "__main__":
    main()
"#;

    let js_code = r#"
function fibonacci(n) {
    if (n <= 1) return n;
    return fibonacci(n - 1) + fibonacci(n - 2);
}

function main() {
    console.log(`Fibonacci(10) = ${fibonacci(10)}`);
}

main();
"#;

    // Store the contexts
    println!("\n📝 Storing code contexts...");

    let rust_id = integration
        .store_code_context(
            rust_code,
            Some(SupportedLanguage::Rust),
            Some("fibonacci.rs".to_string()),
        )
        .await?;
    println!("✅ Stored Rust context: {}", rust_id);

    let python_id = integration
        .store_code_context(
            python_code,
            Some(SupportedLanguage::Python),
            Some("fibonacci.py".to_string()),
        )
        .await?;
    println!("✅ Stored Python context: {}", python_id);

    let js_id = integration
        .store_code_context(
            js_code,
            Some(SupportedLanguage::JavaScript),
            Some("fibonacci.js".to_string()),
        )
        .await?;
    println!("✅ Stored JavaScript context: {}", js_id);

    // Demonstrate retrieval
    println!("\n🔍 Retrieving contexts...");

    if let Some((context, metadata)) = integration.retrieve_code_context(&rust_id).await? {
        println!("📖 Retrieved Rust context:");
        println!("   Language: {:?}", metadata.language);
        println!("   Tokens: {}", context.tokens);
        if let Some(analysis) = &metadata.analysis {
            println!("   Functions: {}", analysis.functions.len());
            println!("   Classes: {}", analysis.classes.len());
            println!("   Complexity: {:.1}", analysis.complexity_score);
        }
    }

    // Demonstrate search
    println!("\n🔍 Search functionality...");

    let search_results = integration.search_contexts("fibonacci", None, 5).await?;
    println!(
        "Found {} contexts matching 'fibonacci':",
        search_results.len()
    );

    for (context, metadata) in search_results {
        println!(
            "   {} ({:?}): {} tokens",
            context.id, metadata.language, context.tokens
        );
    }

    // Language-specific search
    let rust_results = integration
        .search_contexts("fn", Some(SupportedLanguage::Rust), 5)
        .await?;
    println!("\nFound {} Rust contexts with 'fn':", rust_results.len());

    for (context, metadata) in rust_results {
        println!(
            "   {}: {:.50}...",
            context.id,
            context.content.replace('\n', " ")
        );
    }

    // System statistics
    println!("\n📊 System Statistics:");
    let stats = integration.get_system_stats().await;
    println!("   Total contexts: {}", stats.total_contexts);
    println!("   Total executions: {}", stats.total_executions);
    println!("   Available languages: {:?}", stats.available_languages);

    println!("\n🎯 Language distribution:");
    for (lang, count) in &stats.language_distribution {
        println!("   {:?}: {}", lang, count);
    }

    println!("\n💾 Memory statistics:");
    println!("   Cache entries: {}", stats.memory_stats.cache_entries);
    println!("   Disk entries: {}", stats.memory_stats.disk_entries);
    println!("   Total entries: {}", stats.memory_stats.total_entries);

    println!("\n🎉 Demo completed successfully!");
    Ok(())
}
