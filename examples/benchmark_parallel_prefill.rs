use andromix_inference::load_nanbeige;
use andromix_api::stream::StreamEvent;
use std::time::Instant;
use std::sync::Arc;
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use tokio::sync::mpsc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Initialize Rayon thread pool for maximum performance on Snapdragon 8 Elite
    let _ = rayon::ThreadPoolBuilder::new().num_threads(8).build_global();
    std::env::set_var("RAYON_NUM_THREADS", "8");
    
    tracing_subscriber::fmt()
        .with_env_filter("andromix_inference=info")
        .init();

    println!("🔥 Snapdragon 8 Elite: Sequential Prefill Optimization Benchmark");
    println!("----------------------------------------------------------------------");

    let max_tokens = 0; // Prefill only
    let context_size = 32768;
    // We get both the client and the shared model weights
    let (client, _model) = load_nanbeige(max_tokens, 0.7, 0.9, 4, context_size).await?;
    let client = Arc::new(client);
    
    let text_chunk = "The quick brown fox jumps over the lazy dog. ".repeat(100); // ~1000 tokens
    let tokens = client.tokenize(&text_chunk)?;
    let chunk_size = tokens.len();
    let num_chunks = 8;
    let all_chunks = vec![tokens.clone(); num_chunks];
    
    println!("📦 Total workload: {} chunks x {} tokens = {} tokens", num_chunks, chunk_size, num_chunks * chunk_size);
    
    let multi = MultiProgress::new();
    let sty = ProgressStyle::with_template("[{elapsed_precise}] {bar:40.cyan/blue} {pos:>7}/{len:7} {msg}")?
        .progress_chars("##-");

    println!("\n🚀 Starting Sequential Prefill (Maximizing 8 cores for single stream)...");
    let start_seq = Instant::now();
    let pb_seq = multi.add(ProgressBar::new((num_chunks * chunk_size) as u64));
    pb_seq.set_style(sty.clone());
    pb_seq.set_message("Sequential Prefilling...");

    for chunk in &all_chunks {
        let (tx, mut rx) = mpsc::unbounded_channel::<StreamEvent>();
        
        // We use the client's modular streaming which uses the scheduler queue
        let mut rx = client.stream_message_modular(&[], &[andromix_core::types::Message {
            role: andromix_core::types::Role::User,
            content: vec![andromix_core::types::ContentBlock::Text { text: client.tokenizer().decode(&chunk, false).unwrap() }],
        }], &[], None).await?;
        
        let mut last_processed = 0;
        while let Some(event) = rx.recv().await {
            match event {
                StreamEvent::PrefillProgress { current, total: _ } => {
                    pb_seq.inc((current - last_processed) as u64);
                    last_processed = current;
                }
                StreamEvent::MessageComplete { .. } => break,
                StreamEvent::Error(e) => anyhow::bail!(e),
                _ => {}
            }
        }
    }
    pb_seq.finish_with_message("✅ Sequential Complete");
    let elapsed_seq = start_seq.elapsed();
    
    println!("\n🏁 Benchmark Results:");
    println!("⏱️  Total Time: {:?}", elapsed_seq);
    let total_tokens = num_chunks * chunk_size;
    println!("🚀 Speed: {:.2} tokens/sec", total_tokens as f64 / elapsed_seq.as_secs_f64());

    Ok(())
}
