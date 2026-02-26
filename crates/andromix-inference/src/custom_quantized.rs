use candle_core::{DType, Device, IndexOp, Result, Tensor};
use candle_nn::Module;
use candle_transformers::models::llama::Config;
use candle_transformers::models::quantized_llama::{LayerWeights, ModelWeights};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

// ── Per-component profiling accumulators (atomic, zero overhead when not read) ─

pub static PROFILE_ENABLED: AtomicBool = AtomicBool::new(false);

macro_rules! define_counter {
    ($name:ident) => {
        pub static $name: AtomicU64 = AtomicU64::new(0);
    };
}

define_counter!(T_EMBED);
define_counter!(T_ATTN_NORM);
define_counter!(T_QKV_PROJ);
define_counter!(T_ROTARY);
define_counter!(T_KV_CACHE);
define_counter!(T_ATTENTION); // Full GQA attention: K^T prep, per-head QK^T, softmax, AV, cat
define_counter!(T_ATTN_WO);
define_counter!(T_FFN_NORM);
define_counter!(T_MLP);
define_counter!(T_RESIDUAL);
define_counter!(T_FINAL);
define_counter!(T_CALLS);

pub fn reset_profile() {
    T_EMBED.store(0, Ordering::Relaxed);
    T_ATTN_NORM.store(0, Ordering::Relaxed);
    T_QKV_PROJ.store(0, Ordering::Relaxed);
    T_ROTARY.store(0, Ordering::Relaxed);
    T_KV_CACHE.store(0, Ordering::Relaxed);
    T_ATTENTION.store(0, Ordering::Relaxed);
    T_ATTN_WO.store(0, Ordering::Relaxed);
    T_FFN_NORM.store(0, Ordering::Relaxed);
    T_MLP.store(0, Ordering::Relaxed);
    T_RESIDUAL.store(0, Ordering::Relaxed);
    T_FINAL.store(0, Ordering::Relaxed);
    T_CALLS.store(0, Ordering::Relaxed);
}

pub fn print_profile() {
    let calls = T_CALLS.load(Ordering::Relaxed);
    if calls == 0 { return; }
    let us = |c: &AtomicU64| c.load(Ordering::Relaxed) as f64 / 1000.0;
    let per = |c: &AtomicU64| c.load(Ordering::Relaxed) as f64 / 1000.0 / calls as f64;
    println!("┌─── Forward Profile ({calls} calls) ───────────────────────┐");
    println!("│ embed:      {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_EMBED), per(&T_EMBED));
    println!("│ attn_norm:  {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_ATTN_NORM), per(&T_ATTN_NORM));
    println!("│ qkv_proj:   {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_QKV_PROJ), per(&T_QKV_PROJ));
    println!("│ rotary:     {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_ROTARY), per(&T_ROTARY));
    println!("│ kv_cache:   {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_KV_CACHE), per(&T_KV_CACHE));
    println!("│ attention:  {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_ATTENTION), per(&T_ATTENTION));
    println!("│ attn_wo:    {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_ATTN_WO), per(&T_ATTN_WO));
    println!("│ ffn_norm:   {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_FFN_NORM), per(&T_FFN_NORM));
    println!("│ mlp:        {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_MLP), per(&T_MLP));
    println!("│ residual:   {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_RESIDUAL), per(&T_RESIDUAL));
    println!("│ final:      {:>8.1} ms total, {:>6.1} ms/tok │", us(&T_FINAL), per(&T_FINAL));
    let total = [&T_EMBED, &T_ATTN_NORM, &T_QKV_PROJ, &T_ROTARY, &T_KV_CACHE,
        &T_ATTENTION, &T_ATTN_WO,
        &T_FFN_NORM, &T_MLP, &T_RESIDUAL, &T_FINAL]
        .iter().map(|c| c.load(Ordering::Relaxed)).sum::<u64>() as f64 / 1000.0;
    println!("│ TOTAL:      {:>8.1} ms total, {:>6.1} ms/tok │", total, total / calls as f64);
    println!("└────────────────────────────────────────────────┘");
}

macro_rules! timed {
    ($counter:expr, $body:expr) => {{
        if PROFILE_ENABLED.load(Ordering::Relaxed) {
            let _t = Instant::now();
            let _r = $body;
            $counter.fetch_add(_t.elapsed().as_micros() as u64, Ordering::Relaxed);
            _r
        } else {
            $body
        }
    }};
}

/// A transparent, fully accessible KV Cache for modular prefix caching.
/// Optimized for mobile by storing in F16 to save bandwidth and memory.
#[derive(Debug, Clone)]
pub struct TransparentCache {
    pub kvs: Vec<Option<(Tensor, Tensor)>>,
}

impl TransparentCache {
    pub fn new(num_layers: usize) -> Self {
        Self {
            kvs: vec![None; num_layers],
        }
    }

    /// Concatenate multiple caches along the sequence dimension (dim 2).
    /// Maintains F16 precision for memory efficiency.
    pub fn concat(caches: &[&Self]) -> Result<Self> {
        if caches.is_empty() {
            return Ok(Self::new(32));
        }

        let num_layers = caches[0].kvs.len();
        let mut new_kvs = Vec::with_capacity(num_layers);

        for layer_idx in 0..num_layers {
            let mut ks = Vec::with_capacity(caches.len());
            let mut vs = Vec::with_capacity(caches.len());

            for cache in caches {
                if let Some((k, v)) = &cache.kvs[layer_idx] {
                    ks.push(k.clone());
                    vs.push(v.clone());
                }
            }

            if ks.is_empty() {
                new_kvs.push(None);
            } else {
                let k_cat = Tensor::cat(&ks, 2)?;
                let v_cat = Tensor::cat(&vs, 2)?;
                new_kvs.push(Some((k_cat, v_cat)));
            }
        }

        Ok(Self { kvs: new_kvs })
    }

    pub fn seq_len(&self) -> usize {
        if let Some((k, _)) = self.kvs.iter().flatten().next() {
            return k.dim(2).unwrap_or(0);
        }
        0
    }
}

/// A custom Llama implementation that uses TransparentCache instead of the black-box candle Cache.
#[derive(Clone)]
pub struct CustomLlama {
    pub weights: ModelWeights,
    pub config: Config,
    cos: Tensor,
    sin: Tensor,
    masks: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<(usize, usize), Tensor>>>,
}

impl CustomLlama {
    pub fn new(mut weights: ModelWeights, config: Config) -> Result<Self> {
        let device = &Device::Cpu;
        
        // Ensure all non-quantized weights are F32 for stability on CPU backend
        let embeddings = weights.tok_embeddings.embeddings().to_dtype(DType::F32)?;
        weights.tok_embeddings = candle_nn::Embedding::new(embeddings, weights.tok_embeddings.embeddings().dim(1)?);
        
        weights.norm.to_dtype(DType::F32)?;
        
        for layer in weights.layers.iter_mut() {
            layer.attention_norm.to_dtype(DType::F32)?;
            layer.ffn_norm.to_dtype(DType::F32)?;
        }

        let head_dim = config.hidden_size / config.num_attention_heads;
        let (cos, sin) = Self::precompute_freqs_cis(head_dim, 70_000_000.0, device)?;

        Ok(Self {
            weights,
            config,
            cos,
            sin,
            masks: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        })
    }

    fn precompute_freqs_cis(
        head_dim: usize,
        freq_base: f32,
        device: &Device,
    ) -> Result<(Tensor, Tensor)> {
        let theta: Vec<_> = (0..head_dim)
            .step_by(2)
            .map(|i| 1f32 / freq_base.powf(i as f32 / head_dim as f32))
            .collect();
        let theta = Tensor::new(theta.as_slice(), device)?;
        let max_seq_len = 131072;
        let idx_theta = Tensor::arange(0, max_seq_len as u32, device)?
            .to_dtype(DType::F32)?
            .reshape((max_seq_len, 1))?
            .matmul(
                &theta
                    .reshape((1, theta.elem_count()))?
                    .to_dtype(DType::F32)?,
            )?;
        let cos = idx_theta.cos()?;
        let sin = idx_theta.sin()?;
        Ok((cos, sin))
    }

    /// Custom forward pass that manages KV tensors manually in TransparentCache.
    pub fn forward(
        &self,
        x: &Tensor,
        index_pos: usize,
        cache: &mut TransparentCache,
    ) -> Result<Tensor> {
        let (_b_sz, seq_len) = x.dims2()?;
        let device = x.device();
        let total_seq_len = index_pos + seq_len;

        let mask = if seq_len == 1 {
            None
        } else {
            Some(self.get_mask(seq_len, total_seq_len, device)?)
        };

        let mut layer_in = timed!(T_EMBED, self.weights.tok_embeddings.forward(x)?);

        for (i, layer) in self.weights.layers.iter().enumerate() {
            let x = layer_in;
            let residual = &x;

            let x = timed!(T_ATTN_NORM, self.rms_norm(&x, &layer.attention_norm)?);

            let attn = forward_attn(
                layer,
                &x,
                mask.as_ref(),
                index_pos,
                i,
                cache,
                &self.cos,
                &self.sin,
            )?;

            let x = timed!(T_RESIDUAL, (attn + residual)?);

            let residual = &x;
            let x = timed!(T_FFN_NORM, self.rms_norm(&x, &layer.ffn_norm)?);
            let x = timed!(T_MLP, layer.mlp_or_moe.forward(&x)?);
            let x = timed!(T_RESIDUAL, (x + residual)?);
            layer_in = x;
        }

        let x = timed!(T_FINAL, {
            let x = self.rms_norm(&layer_in, &self.weights.norm)?;
            let x = x.i((.., seq_len - 1, ..))?;
            self.weights.output.forward(&x)?
        });
        T_CALLS.fetch_add(1, Ordering::Relaxed);
        Ok(x)
    }

    fn rms_norm(&self, x: &Tensor, norm: &crate::model::RmsNorm) -> Result<Tensor> {
        let sqr = x.sqr()?;
        // Average across the hidden dimension (last dimension)
        let mean = sqr.mean_keepdim(2)?;
        let norm_x = x.broadcast_div(&(mean + norm.eps())?.sqrt()?)?;
        norm_x.broadcast_mul(norm.weight())
    }

    fn get_mask(&self, seq_len: usize, total_seq_len: usize, device: &Device) -> Result<Tensor> {
        let mut masks = self.masks.lock().unwrap();
        if let Some(mask) = masks.get(&(seq_len, total_seq_len)) {
            Ok(mask.clone())
        } else {
            // Mask is [seq_len, total_seq_len]
            // For a specific token at 'i' (within seq_len), it can see tokens up to 'index_pos + i'
            let index_pos = total_seq_len - seq_len;
            let mask_vec: Vec<u8> = (0..seq_len)
                .flat_map(|i| {
                    (0..total_seq_len).map(move |j| u8::from(j > index_pos + i))
                })
                .collect();
            let mask = Tensor::from_slice(&mask_vec, (seq_len, total_seq_len), device)?;
            masks.insert((seq_len, total_seq_len), mask.clone());
            Ok(mask)
        }
    }
}


fn forward_attn(
    layer: &LayerWeights,
    x: &Tensor,
    mask: Option<&Tensor>,
    index_pos: usize,
    block_idx: usize,
    cache: &mut TransparentCache,
    cos: &Tensor,
    sin: &Tensor,
) -> Result<Tensor> {
    let (b_sz, seq_len, n_embd) = x.dims3()?;

    let (q, k, v) = timed!(T_QKV_PROJ, {
        let q = layer.attention_wq.forward(x)?;
        let k = layer.attention_wk.forward(x)?;
        let v = layer.attention_wv.forward(x)?;
        // Include reshape+transpose+contiguous in the QKV timer
        let q = q.reshape((b_sz, seq_len, layer.n_head, layer.head_dim))?
            .transpose(1, 2)?.contiguous()?;
        let k = k.reshape((b_sz, seq_len, layer.n_kv_head, layer.head_dim))?
            .transpose(1, 2)?.contiguous()?;
        let v = v.reshape((b_sz, seq_len, layer.n_kv_head, layer.head_dim))?
            .transpose(1, 2)?.contiguous()?;
        (q, k, v)
    });

    let (q, k) = timed!(T_ROTARY, {
        let cos_s = cos.narrow(0, index_pos, seq_len)?;
        let sin_s = sin.narrow(0, index_pos, seq_len)?;
        let q = candle_nn::rotary_emb::rope_i(&q, &cos_s, &sin_s)?;
        let k = candle_nn::rotary_emb::rope_i(&k, &cos_s, &sin_s)?;
        (q, k)
    });

    let (k_full, v_full) = timed!(T_KV_CACHE, {
        if let Some((k_cache, v_cache)) = &cache.kvs[block_idx] {
            if index_pos == 0 {
                (k, v)
            } else {
                let k_new = Tensor::cat(&[k_cache, &k], 2)?;
                let v_new = Tensor::cat(&[v_cache, &v], 2)?;
                (k_new, v_new)
            }
        } else {
            (k, v)
        }
    });

    timed!(T_KV_CACHE, cache.kvs[block_idx] = Some((k_full.clone(), v_full.clone())));

    let n_rep = layer.n_head / layer.n_kv_head;
    let inv_scale = 1.0f32 / (layer.head_dim as f32).sqrt();

    let y = if seq_len == 1 {
        // ── Fused decode attention: bypass candle matmul for tiny per-head ops ──
        // For seq_len=1, QK^T is a dot product of 128 elements per KV position,
        // and AV is a weighted sum. Direct f32 slice ops eliminate 640 tensor
        // dispatch round-trips per token (20 heads × 32 layers).
        timed!(T_ATTENTION, {
            let q = q.contiguous()?;
            let k_full = k_full.contiguous()?;
            let v_full = v_full.contiguous()?;
            // Access tensor storage directly — avoid 8+ MB of Vec copies per token
            let (q_storage, q_layout) = q.storage_and_layout();
            let (k_storage, k_layout) = k_full.storage_and_layout();
            let (v_storage, v_layout) = v_full.storage_and_layout();
            let q_data = match &*q_storage {
                candle_core::Storage::Cpu(s) => s.as_slice::<f32>()?,
                _ => candle_core::bail!("expected cpu storage"),
            };
            let k_data = match &*k_storage {
                candle_core::Storage::Cpu(s) => s.as_slice::<f32>()?,
                _ => candle_core::bail!("expected cpu storage"),
            };
            let v_data = match &*v_storage {
                candle_core::Storage::Cpu(s) => s.as_slice::<f32>()?,
                _ => candle_core::bail!("expected cpu storage"),
            };
            // Offset into the storage (contiguous tensors start at offset 0, but be safe)
            let q_data = &q_data[q_layout.start_offset()..];
            let k_data = &k_data[k_layout.start_offset()..];
            let v_data = &v_data[v_layout.start_offset()..];
            let seq_k = k_full.dim(2)?;
            let hd = layer.head_dim;

            let mut output = vec![0.0f32; layer.n_head * hd];

            for h in 0..layer.n_head {
                let kv_h = h / n_rep;
                let q_off = h * hd;
                let k_base = kv_h * seq_k * hd;
                let v_base = kv_h * seq_k * hd;

                // QK^T: dot product of q[h] with each k[kv_h][pos] → scores[seq_k]
                let mut scores = vec![0.0f32; seq_k];
                let q_slice = &q_data[q_off..q_off + hd];
                for pos in 0..seq_k {
                    let k_off = k_base + pos * hd;
                    let k_slice = &k_data[k_off..k_off + hd];
                    let mut dot = 0.0f32;
                    // NEON-accelerated dot product for 128 f32 values
                    #[cfg(target_arch = "aarch64")]
                    unsafe {
                        use core::arch::aarch64::*;
                        let mut acc0 = vdupq_n_f32(0.0);
                        let mut acc1 = vdupq_n_f32(0.0);
                        let mut acc2 = vdupq_n_f32(0.0);
                        let mut acc3 = vdupq_n_f32(0.0);
                        let mut i = 0;
                        while i + 16 <= hd {
                            acc0 = vfmaq_f32(acc0,
                                vld1q_f32(q_slice.as_ptr().add(i)),
                                vld1q_f32(k_slice.as_ptr().add(i)));
                            acc1 = vfmaq_f32(acc1,
                                vld1q_f32(q_slice.as_ptr().add(i + 4)),
                                vld1q_f32(k_slice.as_ptr().add(i + 4)));
                            acc2 = vfmaq_f32(acc2,
                                vld1q_f32(q_slice.as_ptr().add(i + 8)),
                                vld1q_f32(k_slice.as_ptr().add(i + 8)));
                            acc3 = vfmaq_f32(acc3,
                                vld1q_f32(q_slice.as_ptr().add(i + 12)),
                                vld1q_f32(k_slice.as_ptr().add(i + 12)));
                            i += 16;
                        }
                        dot = vaddvq_f32(vaddq_f32(vaddq_f32(acc0, acc1), vaddq_f32(acc2, acc3)));
                    }
                    #[cfg(not(target_arch = "aarch64"))]
                    {
                        for i in 0..hd {
                            dot += q_slice[i] * k_slice[i];
                        }
                    }
                    scores[pos] = dot * inv_scale;
                }

                // Softmax (no mask needed for decode — single query sees all KV positions)
                let max_score = scores.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
                let mut sum = 0.0f32;
                for s in scores.iter_mut() {
                    *s = (*s - max_score).exp();
                    sum += *s;
                }
                let inv_sum = 1.0 / sum;
                for s in scores.iter_mut() {
                    *s *= inv_sum;
                }

                // AV: weighted sum of V vectors
                let out_off = h * hd;
                let out_slice = &mut output[out_off..out_off + hd];
                for pos in 0..seq_k {
                    let w = scores[pos];
                    if w < 1e-8 { continue; } // Skip negligible weights
                    let v_off = v_base + pos * hd;
                    let v_slice = &v_data[v_off..v_off + hd];
                    #[cfg(target_arch = "aarch64")]
                    unsafe {
                        use core::arch::aarch64::*;
                        let wv = vdupq_n_f32(w);
                        let mut i = 0;
                        while i + 16 <= hd {
                            let o0 = vld1q_f32(out_slice.as_ptr().add(i));
                            let o1 = vld1q_f32(out_slice.as_ptr().add(i + 4));
                            let o2 = vld1q_f32(out_slice.as_ptr().add(i + 8));
                            let o3 = vld1q_f32(out_slice.as_ptr().add(i + 12));
                            vst1q_f32(out_slice.as_mut_ptr().add(i),
                                vfmaq_f32(o0, vld1q_f32(v_slice.as_ptr().add(i)), wv));
                            vst1q_f32(out_slice.as_mut_ptr().add(i + 4),
                                vfmaq_f32(o1, vld1q_f32(v_slice.as_ptr().add(i + 4)), wv));
                            vst1q_f32(out_slice.as_mut_ptr().add(i + 8),
                                vfmaq_f32(o2, vld1q_f32(v_slice.as_ptr().add(i + 8)), wv));
                            vst1q_f32(out_slice.as_mut_ptr().add(i + 12),
                                vfmaq_f32(o3, vld1q_f32(v_slice.as_ptr().add(i + 12)), wv));
                            i += 16;
                        }
                    }
                    #[cfg(not(target_arch = "aarch64"))]
                    {
                        for i in 0..hd {
                            out_slice[i] += w * v_slice[i];
                        }
                    }
                }
            }

            // Pack back into tensor: (1, n_head, 1, hd) → transpose → (1, 1, n_head*hd)
            Tensor::from_vec(output, (1, layer.n_head, 1, hd), q.device())?
        })
    } else {
        // ── Prefill path: use candle matmul for seq_len > 1 ──
        let q = (&q * inv_scale as f64)?;

        timed!(T_ATTENTION, {
            let k_heads_t: Vec<Tensor> = (0..layer.n_kv_head)
                .map(|kv_h| k_full.narrow(1, kv_h, 1).and_then(|t| t.t()))
                .collect::<Result<_>>()?;
            let v_heads: Vec<Tensor> = (0..layer.n_kv_head)
                .map(|kv_h| v_full.narrow(1, kv_h, 1).and_then(|t| t.contiguous()))
                .collect::<Result<_>>()?;

            let neg_inf_cached = if mask.is_some() {
                Some(layer.neg_inf.to_dtype(DType::F32)?)
            } else {
                None
            };

            let mut head_outputs = Vec::with_capacity(layer.n_head);
            for h in 0..layer.n_head {
                let kv_h = h / n_rep;
                let q_h = q.narrow(1, h, 1)?;
                let att = q_h.matmul(&k_heads_t[kv_h])?;
                let att = match mask {
                    None => att,
                    Some(mask) => {
                        let mask = mask.broadcast_as(att.shape())?;
                        masked_fill(&att, &mask, neg_inf_cached.as_ref().unwrap())?
                    }
                };
                let att = candle_nn::ops::softmax_last_dim(&att)?;
                let out = att.matmul(&v_heads[kv_h])?;
                head_outputs.push(out);
            }
            Tensor::cat(&head_outputs, 1)?
        })
    };

    let y = y.transpose(1, 2)?.reshape(&[b_sz, seq_len, n_embd])?;
    timed!(T_ATTN_WO, layer.attention_wo.forward(&y))
}

fn repeat_kv(x: Tensor, n_rep: usize) -> Result<Tensor> {
    if n_rep == 1 {
        Ok(x)
    } else {
        let (b_sz, n_kv_head, seq_len, head_dim) = x.dims4()?;
        let x = x
            .unsqueeze(2)?
            .expand((b_sz, n_kv_head, n_rep, seq_len, head_dim))?
            .reshape((b_sz, n_kv_head * n_rep, seq_len, head_dim))?;
        Ok(x)
    }
}

fn masked_fill(on_false: &Tensor, mask: &Tensor, on_true: &Tensor) -> Result<Tensor> {
    let shape = mask.shape();
    let m = mask.where_cond(&on_true.broadcast_as(shape.dims())?, on_false)?;
    Ok(m)
}
