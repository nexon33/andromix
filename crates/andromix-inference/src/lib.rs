use andromix_api::client::LlmProvider;
use andromix_api::stream::StreamEvent;
use andromix_core::error::AndromixError;
use andromix_core::types::*;
use async_trait::async_trait;
use crossbeam::queue::SegQueue;
use std::sync::Arc;
use tokio::sync::mpsc;
use std::time::Instant;

pub mod custom_quantized;
pub mod encryption;
mod model;
mod scheduler;
pub mod tee;

pub use custom_quantized::TransparentCache;
pub use model::NanbeigeModel;
pub use scheduler::{InferenceScheduler, Request};
pub use candle_core::quantized::k_quants::pin_to_performance_cores;

const MODEL_ID: &str = "mradermacher/Nanbeige4.1-3B-i1-GGUF";
const GGUF_FILE: &str = "Nanbeige4.1-3B.i1-Q4_0.gguf";
const TOKENIZER_REPO: &str = "Nanbeige/Nanbeige4.1-3B";

// ── Loader ────────────────────────────────────────────────────────────────────

/// Download weights from HuggingFace (cached after first run), load into
/// candle, spawn the inference loop on a dedicated blocking thread.
///
/// Returns a `NanbeigeClient` whose enqueue path is fully lock-free —
/// callers never wait on the inference thread.
pub async fn load_nanbeige(
    max_tokens: u32,
    temperature: f64,
    top_p: f64,
    max_batch: usize,
    context_size: usize,
) -> anyhow::Result<(NanbeigeClient, Arc<NanbeigeModel>)> {
    use candle_core::quantized::gguf_file;
    use candle_transformers::models::quantized_llama::ModelWeights;
    use hf_hub::api::tokio::Api;
    use indicatif::{MultiProgress, ProgressBar, ProgressStyle};

    tracing::info!("🧠 Loading Q4 weights from HuggingFace {}...", MODEL_ID);
    let api = Api::new()?;
    let model_repo = api.model(MODEL_ID.to_string());
    let tokenizer_repo = api.model(TOKENIZER_REPO.to_string());

    let multi = MultiProgress::new();
    let sty = ProgressStyle::with_template(
        "[{elapsed_precise}] {bar:40.cyan/blue} {pos:>7}/{len:7} {msg} ({speed})",
    )?
    .progress_chars("##-");

    let mut paths = Vec::new();

    // 1. Get tokenizer
    let pb = multi.add(ProgressBar::new(0));
    pb.set_style(sty.clone());
    pb.set_message("Downloading tokenizer.json");
    let path = tokenizer_repo.get("tokenizer.json").await?;
    pb.finish_with_message("✅ Loaded tokenizer.json");
    paths.push(path);

    // 2. Get GGUF
    let pb = multi.add(ProgressBar::new(0));
    pb.set_style(sty.clone());
    pb.set_message(format!("Downloading {}", GGUF_FILE));
    let path = model_repo.get(GGUF_FILE).await?;
    pb.finish_with_message(format!("✅ Loaded {}", GGUF_FILE));
    paths.push(path);

    let tokenizer_path = paths[0].clone();
    let model_path = paths[1].clone();

    tracing::info!("📦 Weights cached. Building quantized model...");
    let build_pb = multi.add(ProgressBar::new_spinner());
    build_pb.set_message("Building model tensors...");
    build_pb.enable_steady_tick(std::time::Duration::from_millis(100));

    let file = std::fs::File::open(&model_path)?;
    let mmap = unsafe { memmap2::MmapOptions::new().map(&file)? };

    // Advise kernel: willneed (preload into page cache) + huge pages for TLB miss reduction
    #[cfg(unix)]
    unsafe {
        // MADV_WILLNEED = preload all 1.7GB weights into page cache at startup
        libc::madvise(mmap.as_ptr() as *mut _, mmap.len(), libc::MADV_WILLNEED);
        // MADV_HUGEPAGE = 14 on Linux/Android — transparent huge pages reduce TLB misses
        libc::madvise(mmap.as_ptr() as *mut _, mmap.len(), 14);
    }

    let mut cursor = std::io::Cursor::new(&mmap);
    let content = gguf_file::Content::read(&mut cursor)?;
    let model_weights = ModelWeights::from_gguf(content, &mut cursor, &candle_core::Device::Cpu)?;

    let config = model::nanbeige_config(context_size);
    let nanbeige = Arc::new(model::NanbeigeModel::load_modular(model_weights, config)?);

    build_pb.finish_with_message("✅ Q4 Model tensors built");
    tracing::info!("✅ Nanbeige4.1-3B Q4 loaded — {max_batch} decode streams, T={temperature}");

    let tokenizer = tokenizers::Tokenizer::from_file(&tokenizer_path)
        .map_err(|e| anyhow::anyhow!("tokenizer: {e}"))?;

    let mut sched = InferenceScheduler::new(
        Arc::clone(&nanbeige),
        tokenizer.clone(),
        max_batch,
        temperature,
        top_p,
        42,
    );

    // Lock-free queue handle — enqueue never blocks
    let queue = sched.queue_handle();

    // Inference loop runs on a dedicated OS thread.
    // It is NOT async — it runs tight CPU loops that would block the tokio executor.
    // Pin to Performance cores to keep weight data hot in L2 cache.
    std::thread::Builder::new()
        .name("nanbeige-inference".into())
        .spawn(move || {
            candle_core::quantized::k_quants::pin_to_performance_cores();
            sched.run_loop();
        })?;

    Ok((NanbeigeClient::new(
        Arc::clone(&nanbeige),
        MODEL_ID.to_string(),
        max_tokens,
        temperature,
        top_p,
        context_size,
        queue,
        tokenizer,
    ), nanbeige))
}

// ── Client ─────────────────────────────────────────────────────────────────────

/// Thin async handle. `stream_message` just tokenises and enqueues — returns
/// immediately. The inference loop drives the `tx` end of the channel.
pub struct NanbeigeClient {
    pub model: Arc<NanbeigeModel>,
    model_id: String,
    max_tokens: u32,
    temperature: f64,
    top_p: f64,
    context_size: usize,
    /// Lock-free MPMC queue — push never blocks inference loop
    queue: Arc<SegQueue<Request>>,
    tokenizer: tokenizers::Tokenizer,
}

pub type LocalModel = NanbeigeClient;

impl NanbeigeClient {
    pub fn new(
        model: Arc<NanbeigeModel>,
        model_id: String,
        max_tokens: u32,
        temperature: f64,
        top_p: f64,
        context_size: usize,
        queue: Arc<SegQueue<Request>>,
        tokenizer: tokenizers::Tokenizer,
    ) -> Self {
        Self {
            model,
            model_id,
            max_tokens,
            temperature,
            top_p,
            context_size,
            queue,
            tokenizer,
        }
    }

    pub fn tokenizer(&self) -> &tokenizers::Tokenizer {
        &self.tokenizer
    }

    /// ChatML prompt format (matches Nanbeige4.1 tokenizer_config.json template).
    fn build_prompt(system: &[SystemPrompt], messages: &[Message]) -> String {
        let mut prompt = String::with_capacity(4096);

        let sys_text: String = system
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        if !sys_text.is_empty() {
            prompt.push_str(&format!("<|im_start|>system\n{}<|im_end|>\n", sys_text));
        }

        for msg in messages {
            let role = match msg.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            prompt.push_str(&format!("<|im_start|>{}\n", role));
            for block in &msg.content {
                if let ContentBlock::Text { text } = block {
                    prompt.push_str(text);
                }
            }
            prompt.push_str("<|im_end|>\n");
        }

        // Force assistant header to trigger completion
        prompt.push_str("<|im_start|>assistant\n");
        prompt
    }

    pub fn tokenize(&self, text: &str) -> Result<Vec<u32>, AndromixError> {
        self.tokenizer
            .encode(text, true)
            .map(|enc| enc.get_ids().to_vec())
            .map_err(|e| AndromixError::Config(e.to_string()))
    }

    pub async fn stream_message_modular(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        _tools: &[ToolDefinition],
        prefix_cache: Option<TransparentCache>,
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError> {
        let prompt = Self::build_prompt(system, messages);
        let mut prompt_tokens = self.tokenize(&prompt)?;

        // If we have a prefix cache, skip the tokens that are already in it
        if let Some(ref prefix) = prefix_cache {
            let prefix_len = prefix.seq_len();
            if prompt_tokens.len() > prefix_len {
                prompt_tokens = prompt_tokens[prefix_len..].to_vec();
            } else {
                // Entire prompt is already cached? Just send an empty prefill or handle it
                prompt_tokens = Vec::new();
            }
        }

        let (tx, rx) = mpsc::unbounded_channel();

        // Lock-free push — never blocks on inference thread
        self.queue.push(Request {
            prompt_tokens,
            tx,
            max_tokens: self.max_tokens,
            temperature: Some(self.temperature),
            top_p: Some(self.top_p),
            prefix_cache,
            export_cache: None,
        });

        Ok(rx)
    }

    /// Pre-fill a chunk of tokens and return its mathematical KV state.
    /// This does NOT generate text; it only computes the cache for future reuse.
    pub async fn prefill_chunk_modular(
        &self, 
        tokens: Vec<u32>, 
        prefix: Option<TransparentCache>
    ) -> Result<TransparentCache, AndromixError> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let cache_sink = Arc::new(std::sync::Mutex::new(None));
        
        self.queue.push(Request {
            prompt_tokens: tokens,
            tx,
            max_tokens: 0, 
            temperature: None,
            top_p: None,
            prefix_cache: prefix,
            export_cache: Some(Arc::clone(&cache_sink)),
        });

        while let Some(event) = rx.recv().await {
            match event {
                StreamEvent::CacheExport(_value) => {
                    let mut lock = cache_sink.lock().unwrap();
                    if let Some(cache) = lock.take() {
                        return Ok(cache);
                    }
                },
                StreamEvent::Error(e) => return Err(AndromixError::Stream(e)),
                _ => {}
            }
        }
        
        Err(AndromixError::Config("Cache export failed to return data".into()))
    }

    pub async fn prefill_chunk(&self, tokens: Vec<u32>) -> Result<TransparentCache, AndromixError> {
        self.prefill_chunk_modular(tokens, None).await
    }

    /// Parallel pre-fill of multiple token chunks.
    /// This is the \"Holy Grail\" for Snapdragon 8 Elite, lighting up all 8 cores.
    pub async fn prefill_parallel(
        &self, 
        chunks: Vec<Vec<u32>>, 
        model: Arc<NanbeigeModel>,
        progress_tx: Option<mpsc::UnboundedSender<StreamEvent>>
    ) -> Result<TransparentCache, AndromixError> {
        let mut handles: Vec<tokio::task::JoinHandle<Result<TransparentCache, AndromixError>>> = Vec::new();

        for (_i, chunk) in chunks.into_iter().enumerate() {
            let model = model.clone();
            let tx = progress_tx.clone();
            let handle = tokio::task::spawn_blocking(move || {
                let total = chunk.len();
                let mut cache = model.new_cache().map_err(|e| AndromixError::Config(e.to_string()))?;
                
                // Chunk the prefill inside the thread for token-level progress
                const INNER_CHUNK_SIZE: usize = 128;
                let mut processed = 0;
                
                while processed < total {
                    let end = (processed + INNER_CHUNK_SIZE).min(total);
                    let sub_chunk = &chunk[processed..end];
                    
                    model.prefill_pure(sub_chunk, &mut cache, processed).map_err(|e| AndromixError::Config(e.to_string()))?;
                    
                    processed = end;
                    if let Some(ref tx) = tx {
                        let _ = tx.send(StreamEvent::PrefillProgress { current: processed, total });
                    }
                }
                
                Ok(cache)
            });
            handles.push(handle);
        }

        let mut results = Vec::new();
        for handle in handles {
            let cache = handle.await.map_err(|e| AndromixError::Config(e.to_string()))??;
            results.push(cache);
        }

        // Stitch the results together sequentially
        let refs: Vec<&TransparentCache> = results.iter().collect();
        TransparentCache::concat(&refs).map_err(|e| AndromixError::Config(e.to_string()))
    }
}

#[async_trait]
impl LlmProvider for NanbeigeClient {
    async fn stream_message(
        &self,
        system: &[SystemPrompt],
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<mpsc::UnboundedReceiver<StreamEvent>, AndromixError> {
        self.stream_message_modular(system, messages, tools, None).await
    }

    fn model(&self) -> &str {
        &self.model_id
    }
}

pub struct ParallelCacheBuilder {
    model: Arc<NanbeigeModel>,
    client: Arc<NanbeigeClient>,
}

impl ParallelCacheBuilder {
    pub fn new(model: Arc<NanbeigeModel>, client: Arc<NanbeigeClient>) -> Self {
        Self { model, client }
    }

    /// Build a master context cache from semantic chunks (e.g. individual messages).
    pub async fn build_from_chunks(&self, chunks: Vec<Vec<u32>>, progress_tx: Option<mpsc::UnboundedSender<StreamEvent>>) -> Result<TransparentCache, AndromixError> {
        self.client.prefill_parallel(chunks, self.model.clone(), progress_tx).await
    }
}
