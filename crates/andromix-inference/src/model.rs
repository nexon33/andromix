use anyhow::Result;
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::llama::{Config, Llama, LlamaConfig, LlamaEosToks};
use candle_transformers::models::quantized_llama::ModelWeights;
use std::sync::{Arc, Mutex};

/// Build Nanbeige4.1-3B config from published HuggingFace config.json.
///
/// Architecture: LlamaForCausalLM
/// hidden_size: 2560 | intermediate_size: 10496 | vocab_size: 166144
/// layers: 32 | heads: 20 | kv_heads: 4 (GQA) | rope_theta: 70e6
/// context: 131072 tokens (clamped to configurable size for mobile memory safety)
pub fn nanbeige_config(context_size: usize) -> Config {
    LlamaConfig {
        hidden_size: 2560,
        intermediate_size: 10496,
        vocab_size: 166144,
        num_hidden_layers: 32,
        num_attention_heads: 20,
        num_key_value_heads: Some(4),
        rms_norm_eps: 1e-5,
        rope_theta: 70_000_000.0,
        max_position_embeddings: context_size, // Configurable: 131k context = 80GB cache. 4k = 2.5GB cache.
        bos_token_id: Some(166100),
        eos_token_id: Some(LlamaEosToks::Single(166101)),
        rope_scaling: None,
        tie_word_embeddings: Some(false),
    }
    .into_config(false)
}

use crate::custom_quantized::{CustomLlama, TransparentCache};
pub use candle_transformers::quantized_nn::RmsNorm;

pub enum NanbeigeModelInner {
    Standard(Llama),
    Quantized(Mutex<ModelWeights>),
    Modular(Arc<CustomLlama>),
}

impl Clone for NanbeigeModelInner {
    fn clone(&self) -> Self {
        match self {
            Self::Standard(llama) => Self::Standard(llama.clone()),
            Self::Quantized(model) => {
                let model = model.lock().unwrap();
                Self::Quantized(Mutex::new(model.clone()))
            }
            Self::Modular(model) => Self::Modular(model.clone()),
        }
    }
}

/// Stateless model — weights only, no embedded KV cache.
///
/// The KV cache is owned *per inference stream* in the scheduler,
/// enabling true continuous batching: multiple streams decode
/// concurrently with separate caches, sharing the same weight tensors.
#[derive(Clone)]
pub struct NanbeigeModel {
    inner: NanbeigeModelInner,
    config: Config,
    pub device: Device,
    pub dtype: DType,
}

impl NanbeigeModel {
    pub fn load(vb: VarBuilder, config: Config) -> Result<Self> {
        let device = vb.device().clone();
        let dtype = vb.dtype();
        let llama = Llama::load(vb, &config)?;
        Ok(Self {
            inner: NanbeigeModelInner::Standard(llama),
            config,
            device,
            dtype,
        })
    }

    pub fn load_quantized(model_weights: ModelWeights, config: Config) -> Result<Self> {
        let device = Device::Cpu;
        let dtype = DType::F32; // Not really applicable for quantized but kept for compat
        Ok(Self {
            inner: NanbeigeModelInner::Quantized(Mutex::new(model_weights)),
            config,
            device,
            dtype,
        })
    }

    pub fn load_modular(weights: ModelWeights, config: Config) -> Result<Self> {
        let device = Device::Cpu;
        let dtype = DType::F16;
        Ok(Self {
            inner: NanbeigeModelInner::Modular(Arc::new(CustomLlama::new(
                weights,
                config.clone(),
            )?)),
            config,
            device,
            dtype,
        })
    }

    /// Allocate a fresh KV cache for one inference stream.
    pub fn new_cache(&self) -> Result<TransparentCache> {
        Ok(TransparentCache::new(self.config.num_hidden_layers))
    }

    /// Prefill phase — processes the full prompt in one forward pass.
    pub fn prefill(
        &self,
        tokens: &[u32],
        cache: &mut TransparentCache,
        pos: usize,
    ) -> Result<Tensor> {
        match &self.inner {
            NanbeigeModelInner::Standard(llama) => {
                let input = Tensor::new(tokens, &self.device)?.unsqueeze(0)?;
                let mut dummy_cache = candle_transformers::models::llama::Cache::new(
                    true,
                    self.dtype,
                    &self.config,
                    &self.device,
                )?;
                Ok(llama.forward(&input, pos, &mut dummy_cache)?)
            }
            NanbeigeModelInner::Modular(model) => {
                let input = Tensor::new(tokens, &self.device)?.unsqueeze(0)?;
                Ok(model.forward(&input, pos, cache)?)
            }
            NanbeigeModelInner::Quantized(model) => {
                let input = Tensor::new(tokens, &self.device)?.unsqueeze(0)?;
                let mut model = model
                    .lock()
                    .map_err(|e| anyhow::anyhow!("Mutex lock failed: {}", e))?;
                Ok(model.forward(&input, pos)?)
            }
        }
    }

    /// Thread-safe prefill for parallel cache building.
    pub fn prefill_pure(
        &self,
        tokens: &[u32],
        cache: &mut TransparentCache,
        pos: usize,
    ) -> Result<()> {
        match &self.inner {
            NanbeigeModelInner::Modular(model) => {
                let input = Tensor::new(tokens, &self.device)?.unsqueeze(0)?;
                let _logits = model.forward(&input, pos, cache)?;
                Ok(())
            }
            _ => anyhow::bail!("prefill_pure only supported for Modular model"),
        }
    }

    /// Decode step — one token at a time for an active stream.
    pub fn decode_step(
        &self,
        token: u32,
        pos: usize,
        cache: &mut TransparentCache,
    ) -> Result<Tensor> {
        match &self.inner {
            NanbeigeModelInner::Standard(llama) => {
                let input = Tensor::new(&[token], &self.device)?.unsqueeze(0)?;
                let mut dummy_cache = candle_transformers::models::llama::Cache::new(
                    true,
                    self.dtype,
                    &self.config,
                    &self.device,
                )?;
                Ok(llama.forward(&input, pos, &mut dummy_cache)?)
            }
            NanbeigeModelInner::Modular(model) => {
                let input = Tensor::new(&[token], &self.device)?.unsqueeze(0)?;
                Ok(model.forward(&input, pos, cache)?)
            }
            NanbeigeModelInner::Quantized(model) => {
                let input = Tensor::new(&[token], &self.device)?.unsqueeze(0)?;
                let mut model = model
                    .lock()
                    .map_err(|e| anyhow::anyhow!("Mutex lock failed: {}", e))?;
                Ok(model.forward(&input, pos)?)
            }
        }
    }

    pub fn eos_token(&self) -> u32 {
        match self.config.eos_token_id {
            Some(LlamaEosToks::Single(id)) => id,
            _ => 166101,
        }
    }
}
