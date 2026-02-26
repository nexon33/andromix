use andromix_api::stream::StreamEvent;
use andromix_core::types::*;
use andromix_inference::{load_nanbeige, TransparentCache};
use std::io::{self, Write};
use std::time::Instant;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter("andromix_inference=debug,info")
        .init();

    println!("🚀 Starting Modular KV Cache (Prefix Caching) Benchmark...");

    let max_tokens = 50;
    let context_size = 8192;
    let (client, _model) = load_nanbeige(max_tokens, 0.7, 0.9, 4, context_size).await?;

    // Large prefix to simulate a massive document or system prompt
    let prefix_text = "SYSTEM: You are an expert AI research assistant. 
        The following is a massive technical documentation block that defines the system architecture. 
        It contains detailed information about data flow, security protocols, and hardware acceleration. 
        [Simulated 4000 tokens of documentation content...] ".repeat(2);

    let prefix_tokens = client.tokenize(&prefix_text)?;
    println!("📦 Prefix length: {} tokens", prefix_tokens.len());

    // ── Run 1: Cold Start (Standard pre-fill) ───────────────────────────────
    println!(
        "
🐢 RUN 1: Cold Start (Full processing)..."
    );
    let system = vec![SystemPrompt::new(&prefix_text)];
    let messages = vec![Message {
        role: Role::User,
        content: vec![ContentBlock::Text {
            text: "Summarize the core security protocol in 2 sentences.".to_string(),
        }],
    }];

    let mut rx_cold = client
        .stream_message_modular(&system, &messages, &[], None)
        .await?;

    let mut start_cold = Instant::now();
    let mut first_token_cold = None;
    while let Some(event) = rx_cold.recv().await {
        match event {
            StreamEvent::PrefillStart => {
                start_cold = Instant::now();
            }
            StreamEvent::TextDelta(t) => {
                if first_token_cold.is_none() {
                    first_token_cold = Some(start_cold.elapsed());
                    print!("Assistant: ");
                }
                print!("{}", t);
                io::stdout().flush()?;
            }
            _ => {}
        }
    }
    println!("\n");
    let total_cold = start_cold.elapsed();
    println!(
        "⏱️  TTFT (Cold): {:?}",
        first_token_cold.unwrap_or_default()
    );
    println!("⏱️  Total Time (Cold): {:?}", total_cold);

    // ── Pre-fill the Prefix for Cache ──────────────────────────────────────
    println!(
        "
🧠 Pre-filling prefix into mathematical KV state..."
    );
    let prefill_start = Instant::now();
    let cached_state = client.prefill_chunk(prefix_tokens).await?;
    println!("✅ Cache generated in {:?}", prefill_start.elapsed());

    // ── Run 2: Modular Hit (Zero-shot reassembly) ──────────────────────────
    println!(
        "
🚀 RUN 2: Modular Hit (Using cached state)..."
    );
    // We pass an empty system prompt string because the prefix is already in the cache
    let system_empty = vec![SystemPrompt::new("")];
    let mut rx_hit = client
        .stream_message_modular(&system_empty, &messages, &[], Some(cached_state))
        .await?;

    let mut start_hit = Instant::now();
    let mut first_token_hit = None;
    while let Some(event) = rx_hit.recv().await {
        match event {
            StreamEvent::PrefillStart => {
                start_hit = Instant::now();
            }
            StreamEvent::TextDelta(t) => {
                if first_token_hit.is_none() {
                    first_token_hit = Some(start_hit.elapsed());
                    print!("Assistant: ");
                }
                print!("{}", t);
                io::stdout().flush()?;
            }
            _ => {}
        }
    }
    println!("\n");
    let total_hit = start_hit.elapsed();
    println!("⏱️  TTFT (Hit): {:?}", first_token_hit.unwrap_or_default());
    println!("⏱️  Total Time (Hit): {:?}", total_hit);

    // ── Comparison ──────────────────────────────────────────────────────────
    println!(
        "
📊 BENCHMARK RESULTS:"
    );
    if let (Some(c), Some(h)) = (first_token_cold, first_token_hit) {
        let improvement = (c.as_secs_f64() / h.as_secs_f64() - 1.0) * 100.0;
        println!("🚀 TTFT Improvement: {:.1}% faster", improvement);
    }

    Ok(())
}
