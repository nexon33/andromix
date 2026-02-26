use andromix_api::client::LlmProvider;
use andromix_api::stream::StreamEvent;
use andromix_core::types::*;
use andromix_inference::load_nanbeige;
use andromix_inference::custom_quantized::{PROFILE_ENABLED, reset_profile, print_profile};
use andromix_inference::pin_to_performance_cores;
use std::sync::atomic::Ordering;
use std::time::Instant;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Accept thread count as first arg, default 8
    let threads: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(4);

    // Pin global rayon pool threads to Performance cores (2-7) to prevent
    // Android scheduler from migrating them across big.LITTLE clusters,
    // which thrashes per-core L2 caches.
    let _ = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .start_handler(|_| pin_to_performance_cores())
        .build_global();
    std::env::set_var("RAYON_NUM_THREADS", &threads.to_string());

    tracing_subscriber::fmt()
        .with_env_filter("info")
        .init();

    println!("Starting Speed Benchmark for Nanbeige4.1-3B Q4_0 (Snapdragon 8 Elite)");
    println!("Rayon threads: {threads}");

    let max_tokens = 100;
    let (client, _model) = load_nanbeige(max_tokens, 0.7, 0.9, 1, 8192).await?;

    let system = vec![SystemPrompt::new("You are a helpful assistant.")];
    let messages = vec![Message {
        role: Role::User,
        content: vec![ContentBlock::Text {
            text: "Write a short poem about rust programming.".to_string(),
        }],
    }];

    // Enable profiling for decode phase only (skip prefill noise)
    reset_profile();
    PROFILE_ENABLED.store(false, Ordering::Relaxed);

    println!("Generating...");
    let mut rx = client.stream_message(&system, &messages, &[]).await?;

    let start = Instant::now();
    let mut tokens = 0;
    let mut first_token_time = None;

    while let Some(event) = rx.recv().await {
        match event {
            StreamEvent::TextDelta(_text) => {
                if first_token_time.is_none() {
                    first_token_time = Some(start.elapsed());
                    println!("TTFT: {:?}", first_token_time.unwrap());
                    // NOW enable profiling — only measures decode tokens
                    reset_profile();
                    PROFILE_ENABLED.store(true, Ordering::Relaxed);
                }
                tokens += 1;
            }
            StreamEvent::MessageComplete { .. } => break,
            StreamEvent::Error(e) => {
                eprintln!("Error: {}", e);
                break;
            }
            _ => {}
        }
    }

    PROFILE_ENABLED.store(false, Ordering::Relaxed);

    let elapsed = start.elapsed();
    println!("\nTotal: {:?}, Tokens: {}", elapsed, tokens);
    if tokens > 0 {
        println!("Speed: {:.2} tokens/sec", tokens as f64 / elapsed.as_secs_f64());
    }
    println!();
    print_profile();

    Ok(())
}
