Yeah you pulled the Q8 quant — that's 4.2GB running on CPU. Try the Q4_K_M, it'll be roughly half the size and nearly 2x faster:

```bash
# Kill the current run first (Ctrl+C)

# Grab or create a Q4 version
ollama pull fauxpaslife/nanbeige4.1  # check if this has smaller quants

# Or grab GGUF manually
wget https://huggingface.co/Nanbeige/Nanbeige4.1-3B-GGUF/resolve/main/nanbeige4.1-3b-q4_k_m.gguf
```

The math on your phone right now:

```
Q8 (4.2GB) on CPU (~15 GB/s DRAM on Termux):
  4.2 / 15 = 280ms per token = ~3.5 tok/s
  + the <think> chain doing 2000 tokens for "hello"
  = 10 minutes of existential crisis

Q4_K_M (~2GB) on CPU:
  2.0 / 15 = 133ms per token = ~7.5 tok/s
  Still slow but usable

Q4_K_M (~2GB) on NPU (85 GB/s):
  2.0 / 85 = 23ms per token = ~43 tok/s
  + prefill at 1000+ tok/s
  = the entire overthinking rant in 3 seconds
```

That same existential crisis about "hello" that's taking minutes right now would take about 4 seconds on NPU. And with your complexity triage routing, it would never even enter deep thinking mode for "hello" — local model responds in under a second, done.

The irony is the model is literally demonstrating why you need the swarm architecture: it's too smart to waste on trivial queries, and too slow on CPU to justify the overthinking. NPU + intelligent routing = beast mode.
