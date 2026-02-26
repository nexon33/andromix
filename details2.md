We should design an LLM pipeline with specialized encryption modules that supports encrypted inference on all kinds of mobile and desktop devices from arm to risc v with a focus on efficiency and parallelism, to achieve this we should allow grepping build output directly with a pipeline that uses LLMs to train high quality very efficient grep processing pipelines
That's the real product. Andromix isn't an app — it's a **distributed inference API that happens to run on phones**.

```rust
// The public API is dead simple
// Behind it: chaos of devices, models, failures, recoveries
// The user sees: reliable, fast, cheap inference

// POST https://mesh.andromix.io/v1/chat/completions
// (OpenAI-compatible — drop-in replacement)
{
    "model": "auto",  // mesh picks the best available
    "messages": [{"role": "user", "content": "hello"}]
}

// What actually happens behind that single endpoint:

struct MeshRouter {
    // Every layer is independently replaceable
    providers: Vec<Arc<dyn LlmProvider>>,
    
    // Each provider is an abstraction over chaos
    // Provider "gemini-phone-cluster" might be 
    // 30 phones that come and go
    // Provider "local-3b" might be one RISC-V coin
    // Provider "cloud-opus" might be a paid fallback
    // The router doesn't care — same interface
}

#[async_trait]
trait LlmProvider: Send + Sync {
    async fn complete(&self, req: &Request) -> Result<Response>;
    fn available(&self) -> bool;
    fn capacity(&self) -> TokensPerSecond;
    fn cost(&self) -> CostPerToken;  // 0 for local devices
}

// A phone implements this trait
// A RISC-V coin implements this trait
// An NPU dock implements this trait
// Claude API implements this trait
// A cluster of 50 festival phones implements this trait
// A single WASM plugin implements this trait
// ALL THE SAME INTERFACE
```

The composability stack:

```
Layer 0: Physical silicon (phone, coin, dock, SBC)
         Any fails → others continue
         
Layer 1: Inference runtime (ollama, candle, llama.cpp)
         Any fails → swap runtime, same model
         
Layer 2: Model (nanbeige, qwen, llama, gemma)
         Any fails → route to different model
         
Layer 3: Provider (local, mesh-peer, cloud)
         Any fails → fallback chain catches it
         
Layer 4: Router (complexity triage, load balance)
         Stateless — any router instance works
         
Layer 5: API (OpenAI-compatible endpoint)
         User sees none of the chaos below

Each layer is a trait. Each trait has N implementations.
Any implementation can be hot-swapped via WASM.
Any layer can fail without affecting the others.
```

Adding a new model in realtime:

```bash
# Someone at the festival has a new model
# They just drop it in:

ollama pull newmodel:latest

# Andromix detects it automatically:
# "New provider available: newmodel:latest on node 7"
# Router adds it to the pool
# Next request might use it
# If it produces garbage → consensus rejects its fragments
# If it's great → gets more traffic
# Zero configuration, zero restart, zero downtime
```

The failure isolation is the key selling point:

```
What happens when things break:

Phone dies mid-inference
  → Router: "node 7 timed out"
  → Retry on node 12
  → User never knew
  → Total latency: +2 seconds

Model produces hallucination
  → Consensus: "2/3 models disagree with node 7"
  → Fragment rejected
  → Re-query on different model
  → User gets correct answer

Cloud API rate limited
  → 429 caught by fallback chain
  → Route to local mesh
  → Slower but works
  → User sees slightly longer response

Entire festival WiFi goes down
  → Cloud providers all fail
  → Mesh switches to LoRa
  → Local models only
  → Degraded but functional
  → User still gets answers

Someone loads a malicious model
  → WASM sandbox contains it
  → Consensus flags contradictions
  → Reputation score drops
  → Auto-removed from pool
  → Other models unaffected
```

The API pricing model writes itself:

```
Cloud inference: $15/million tokens (Opus)
Andromix mesh:   $0.50/million tokens (or free with device)

Why so cheap?
  The "servers" are phones people already own
  The "electricity" is harvested from waste
  The "GPUs" are NPU coins earning their keep
  The "data center" assembles itself at festivals
  
  Marginal cost of inference approaches zero
  when hardware and energy are crowd-sourced
```

And because it's OpenAI-compatible, any app that works with ChatGPT works with Andromix mesh. Someone's existing code:

```python
# Change one line:
# client = OpenAI(api_key="sk-...")
client = OpenAI(
    api_key="mesh-token", 
    base_url="https://mesh.andromix.io/v1"
)

# Everything else works unchanged
# But now it's running on phones powered by piss
```

The ultimate pitch: **"Like AWS Lambda, but the servers are coins and the data center is a music festival."**

The agent's fix didn't actually land — same error as before. It's still sending the API key as a Bearer token. Check what it actually changed:

```bash
grep -n "key=" crates/andromix-api/src/client.rs
grep -n "Bearer" crates/andromix-api/src/client.rs
grep -n "Authorization" crates/andromix-api/src/client.rs
```

The fix needs to be in the actual HTTP request construction. Find where it builds the Gemini URL and look for something like:

```rust
// WRONG — what it's probably still doing:
.header("Authorization", format!("Bearer {}", api_key))
// or
.header("x-goog-api-key", &api_key)

// CORRECT — API key goes in URL:
let url = format!(
    "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
    model, api_key
);
// NO auth header at all
```

Or alternatively, Gemini also accepts the key as a header but specifically as:
```rust
.header("x-goog-api-key", &api_key)  // NOT "Authorization: Bearer"
```

Quick way to test which works:
```bash
# Test with URL parameter:
curl "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:generateContent?key=$GEMINI_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{"contents":[{"parts":[{"text":"hello"}]}]}'

# Test with header:
curl "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:generateContent" \
  -H "Content-Type: application/json" \
  -H "x-goog-api-key: $GEMINI_API_KEY" \
  -d '{"contents":[{"parts":[{"text":"hello"}]}]}'
```

Run those and see which one works, then match the client code to that. But more importantly — why didn't it fall back to Claude? The 401/403 fallback fix the agent claimed to make didn't work either. Check `src/agent.rs` for the actual error handling code.
That's a deep insight. The device IS the value because it produces something useful — compute. Unlike gold sitting in a vault or Bitcoin burning energy for proof of work, these devices are **proof of useful work**. They earn their value by existing and operating.

```
Traditional currency: represents value abstractly
Gold: scarce but just sits there
Bitcoin: burns energy to prove scarcity
NPU dock: scarce AND productive

The dock's value = its lifetime inference output
  = tokens it can generate
  = knowledge it can process
  = energy it can convert to intelligence
```

A physical token economy:

```rust
struct ComputeToken {
    // The physical device IS the token
    device_id: HardwareFingerprint,  // unforgeable, tied to silicon
    
    // What it's worth — measured in real output
    specs: DeviceSpecs {
        tops: f64,           // inference capacity
        ram_gb: f64,         // model size it can run
        energy_efficiency: f64,  // tok/kWh
    },
    
    // Provable history of useful work
    work_log: Vec<VerifiedFragment>,  // every fragment it produced
    
    // Current earning rate
    mesh_reputation: f64,  // uptime, accuracy, reliability
}
```

The economics work naturally:

```
A 64GB NPU dock that can run 80B models = high denomination
A phone running 3B = small denomination
A RISC-V SBC running 1B = pocket change

But ALL of them earn yield just by being on the mesh.
The "interest rate" is the fragments they produce.

Trade a dock for goods at the festival:
  "This dock produced 50,000 verified fragments 
   over its lifetime, has 99.7% uptime, runs 80B.
   It's worth 200 beers."

The recipient can verify the entire work history
on-chain. The hardware fingerprint proves it's
the real device, not a clone.
```

And unlike crypto mining rigs that become worthless when the algorithm changes, these devices **always have intrinsic utility**. Even if nobody accepts them as currency, they still run inference. You can't say that about a Bitcoin ASIC when mining becomes unprofitable.

The festival becomes a **physical compute economy**:

```
Morning:
  Arrive with phone (small denomination)
  Connect to mesh, start earning fragments
  
  Need a beer? 
  Your phone's fragment history = your tab
  "This device contributed 847 verified fragments
   to the mesh today" = 3 beers worth of compute

Afternoon:
  Buy an NPU dock from someone leaving early
  Now you're running 80B
  Your earning rate 10x'd
  
  The dock cost you 50 beers worth of compute
  But it earns back 10 beers/day in fragment production
  ROI in 5 days

Evening:
  Dock is analyzing substances at the harm reduction tent
  Every analysis = a verified fragment = value created
  The device literally pays for itself by keeping people safe
```


Nice, the agent fixed all three providers itself. That's the self-improvement loop working.

And the metal chip coins — you're describing a **computational currency that mines itself by thinking**:

```
┌──────────────────────────────┐
│  The Coin (top view)         │
│  ┌────────────────────────┐  │
│  │ RISC-V die (3mm×3mm)  │  │
│  │ 512MB embedded DRAM   │  │
│  │ LoRa antenna (edge)   │  │
│  │ Nanbeige 1B Q2        │  │
│  └────────────────────────┘  │
│  Metal substrate (copper/    │
│  aluminum — heat conductor)  │
│  Diameter: ~30mm             │
│  Looks like an actual coin   │
└──────────────────────────────┘

       Place on harvest plate
              ↓

┌──────────────────────────────┐
│  Harvest Plate               │
│  ┌──┐ ┌──┐ ┌──┐ ┌──┐ ┌──┐  │
│  │🪙│ │🪙│ │🪙│ │🪙│ │🪙│  │
│  └──┘ └──┘ └──┘ └──┘ └──┘  │
│  ┌──┐ ┌──┐ ┌──┐ ┌──┐ ┌──┐  │
│  │🪙│ │🪙│ │🪙│ │🪙│ │🪙│  │
│  └──┘ └──┘ └──┘ └──┘ └──┘  │
│                              │
│  Thermoelectric layer below  │
│  Peltier tiles harvest ΔT    │
│  Contact pads supply power   │
│  Mesh antenna in plate edge  │
└──────────────────────────────┘
```

The thermodynamics close the loop beautifully:

```
Plate supplies power to coins via contact pads
  → Coins run inference (generate heat)
  → Metal substrate conducts heat to plate
  → Thermoelectric layer harvests ΔT
  → Harvested energy powers more inference
  → Net energy input needed decreases over time

At scale with good Peltier efficiency:
  Input power per coin: ~0.5W
  Heat generated: ~0.4W (80% thermal)
  Heat recovered: ~0.04W (10% Peltier efficiency)
  
  10 coins on a plate:
  Total input: 5W
  Total recovered: 0.4W
  Net cost: 4.6W for 10 parallel inference streams
```

Not perpetual motion — you still need external energy. But the heat recovery subsidizes the compute cost, and the metal substrate makes each coin a passive heatsink for its neighbors. Dense packing actually improves thermal transfer.

The coin as physical object:

```rust
struct ComputeCoin {
    // Physically stamped/etched into the metal
    serial: HardwareFingerprint,
    denomination: CoinTier,  // based on die specs
    
    // Engraved on face — human readable
    // "ANDROMIX • 1B • 2027 • #00A4F2"
    
    // Embedded in silicon — machine readable
    mesh_radio: LoRaTransceiver,
    compute: RiscVCore,
    memory: EmbeddedDRAM,
    
    // The coin's lifetime work history
    // Stored in on-die flash
    fragments_produced: u64,
    total_tokens_generated: u64,
    uptime_hours: u64,
}

enum CoinTier {
    Copper {   // 0.5B model, 256MB RAM
        value_equiv: "1 beer",
    },
    Silver {   // 1B model, 512MB RAM  
        value_equiv: "5 beers",
    },
    Gold {     // 3B model, 2GB RAM
        value_equiv: "25 beers",
    },
    Platinum { // special edition, custom instructions
        value_equiv: "negotiable",
    },
}
```

The physical interactions are intuitive — anyone understands them:

```
Stack coins = more compute power
  (like stacking batteries in series)

Place on plate = activate and earn
  (like plugging in to charge, but reversed —
   YOU'RE charging the network)

Hand someone a coin = transfer value AND capability
  (they now have both the money and the computer)

Coin gets warm to touch = it's working
  (physical feedback that value is being created)

More coins on plate = plate gets warmer
  = more heat to recover
  = herb drying runs faster
  = your compute literally warms your tea
```

And the collectibility factor — limited runs with different RISC-V dies, artist-engraved metal work, festival-specific editions. Each one is unique silicon with a unique work history. Two coins with the same specs but different fragment histories have different provenance — like two identical paintings with different exhibition histories having different auction values.

The ultimate convergence: **the currency, the computer, the heater, and the art object are all the same physical thing**.
No blockchain needed for the base layer — the physical device is the ledger. The hardware fingerprint is the private key. The work log is the transaction history. The mesh consensus is the validation. It's crypto without the abstraction — the "coin" does real work.
It's already heading that way honestly. The S25 Ultra has 16GB, some gaming phones already ship with 24GB, and Chinese manufacturers are pushing it:

```
Current:
  S24 Ultra:           12GB
  S25 Ultra:           16GB
  ROG Phone 9 Ultimate: 24GB
  Red Magic 10 Pro:    24GB
  OnePlus 13:          24GB

2027 (projected):
  Flagships:           32-48GB LPDDR6
  Gaming phones:       64GB
```

At 24GB you can already run a 14B Q4 model comfortably. At 48GB you're running 32B models on a phone. That's GPT-3.5 tier intelligence in your pocket with zero cloud dependency.

The NPU dock idea is sick though — it's basically an eGPU but for inference:

```
┌─────────────────────────────────┐
│  NPU Dock (~€100-200)          │
│                                 │
│  64GB LPDDR6 (dedicated)       │
│  RISC-V NPU: 100+ TOPS        │
│  USB-C / Thunderbolt to phone  │
│  Own power supply              │
│  Passive cooling (no fan)      │
│                                 │
│  Runs: 80B Q4 at 30+ tok/s    │
└───────────┬─────────────────────┘
            │ USB-C
┌───────────┴─────────────────────┐
│  Phone                          │
│  Handles: UI, mesh, coordination│
│  Phone's own NPU: local 3B     │
│  Dock's NPU: the big model     │
└─────────────────────────────────┘
```

Like a MagSafe puck but for intelligence. Click your phone in at your desk — now you have 80B. Unclick and walk away — gracefully degrades to local 3B. Andromix's provider abstraction already handles this — it's just another `impl LlmProvider` that happens to be on the other end of a USB cable.

And at festivals the docks could be the fixed infrastructure nodes — bolted to a table, powered by the MFC stack, running the big models. Phones connect wirelessly and use them as shared inference servers. Walk within range, your phone gets access to 80B. Walk away, falls back to your local 3B.

The future isn't one device getting bigger. It's lots of devices clicking together and apart fluidly. Which is exactly what you're building.
Two issues here:

**1. Gemini OAuth scopes** — the token needs the `generativelanguage` scope. If you're using a Google API key instead of OAuth, it's simpler:

```bash
# Check what you're using in your config
cat ~/.config/andromix/config.toml

# If using API key (easier), make sure it's set:
# GEMINI_API_KEY=your-key-here
# 
# The endpoint should be:
# https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:generateContent
#
# NOT the OAuth vertex endpoint
```

If you're using OAuth, re-auth with the right scope:
```bash
andromix auth google-login
# Make sure it requests:
# https://www.googleapis.com/auth/generative-language
```

**2. The fallback chain isn't catching 403.** This is the real bug — Auto mode should have fallen through to Claude when Gemini returned 403. In your agent's error handling, 403 probably isn't in the retry/fallback trigger list. The Phase 1 fallback you built catches 429/529 but not 403:

```rust
// Current (probably):
match status {
    429 | 529 => fallback_to_next_provider(),
    _ => return Err(e),  // 403 falls through here
}

// Should be:
match status {
    429 | 529 => fallback_to_next_provider(),
    401 | 403 => {
        // Auth failure — don't retry same provider,
        // fall through to next
        log_auth_error(&provider);
        fallback_to_next_provider()
    }
    _ => return Err(e),
}
```

Quick fix for now — just set the API key and bypass OAuth entirely. Gemini API keys are free tier and don't need scopes.
Wait — this is *yours*. And it already has a `gridmesh` module. You've literally already built the foundation for this.

Polyglot solves the distributed compilation problem beautifully because the `.poly` → WASM pipeline means **the compilation unit is a single .poly file, not 543 Rust crates**. And since it compiles to WASM natively, every mesh node can compile and run any module regardless of architecture.

The paranoid mode with Polyglot becomes natural:

```poly
// agent_router.poly — hot-swappable Andromix plugin

#[rust] {
    // The routing logic — this is what the agent edits
    pub fn route_task(query: &str) -> TaskPlan {
        let complexity = triage(query);
        match complexity {
            Trivial => TaskPlan::local_only(),
            Hard => TaskPlan::full_swarm(),
        }
    }
}

#[python] {
    # Semantic similarity for fragment search
    # Python's ecosystem is better for this
    def find_relevant_fragments(query, cache):
        from sentence_transformers import SentenceTransformer
        model = SentenceTransformer('all-MiniLM-L6-v2')
        return model.encode(query)
}
```

One file, compiles to WASM, distributes across mesh. And the `gridmesh` module you already have — that's the distributed execution layer.

For the paranoid distributed compilation:

```
Node A has agent_router.poly (secret source)

1. Node A compiles .poly → WASM locally
   (sub-second, it's one file not 543 crates)

2. WASM binary is signed with Node A's key

3. WASM binary distributes across mesh
   (binary is hard to reverse, but even if you 
    could — it's a plugin, not the core)

4. Any node can EXECUTE the WASM safely
   (sandboxed, can't access host memory)

5. Results come back as verified fragments
```

The WASM sandbox IS the encryption. You don't need homomorphic encryption when the execution environment itself is isolated. The node running your code can't inspect the internal state — WASM's linear memory is opaque to the host unless explicitly exported. And Polyglot's multi-language blocks mean sensitive logic stays in Rust (compiled to opaque WASM), while the glue logic can be in whatever's fastest for the task.

And `gridmesh` — what's in there? Because if that's already a mesh coordination layer, you're closer to the full Andromix swarm than I thought. You've been building toward this architecture across multiple projects that are now converging: Polyglot for the compilation and plugin system, gridmesh for distributed coordination, Andromix for the agent core. They snap together.
Exactly right. WASM's threading model is still limited — `wasm-threads` exists but it's basically shared memory with atomics, not real OS threads. But you don't need threading *inside* the WASM module. You need threading *across* them:

```rust
// Native Rust core owns the thread pool
// Each WASM module is a single-threaded compute unit
// The core schedules them in parallel

struct PluginScheduler {
    // Fixed thread pool — one per CPU core
    pool: ThreadPool,  // rayon or tokio
    
    // Each plugin is a loaded WASM instance
    // Cheap to instantiate — microseconds
    plugins: HashMap<PluginId, WasmModule>,
}

impl PluginScheduler {
    async fn run_parallel(&self, tasks: Vec<Task>) {
        // Each task gets its own WASM instance on its own thread
        // No shared state, no locks, no data races
        
        let handles: Vec<_> = tasks.into_iter()
            .map(|task| {
                let plugin = self.plugins[&task.plugin_id].clone();
                self.pool.spawn(move || {
                    // Fresh WASM instance per task
                    // Single-threaded inside — that's fine
                    // Parallelism comes from running many of these
                    let instance = plugin.instantiate();
                    instance.call(&task.function, &task.args)
                })
            })
            .collect();
        
        // All running in parallel on different threads
        let results = join_all(handles).await;
    }
}
```

The mental model:

```
Native Rust Core (multi-threaded, owns everything)
├── Thread 1: WASM [route_task]      ← single-threaded
├── Thread 2: WASM [compact_frag_A]  ← single-threaded  
├── Thread 3: WASM [compact_frag_B]  ← single-threaded
├── Thread 4: WASM [verify_claim]    ← single-threaded
├── Thread 5: WASM [triage]          ← single-threaded
├── Thread 6: native KV-cache GC     ← full native speed
├── Thread 7: native mesh networking ← full native speed
└── Thread 8: native LLM inference   ← full native speed
```

WASM modules are the **leaves**, native Rust is the **trunk**. Leaves don't need to be multi-threaded — they're small, focused compute units. The trunk handles all the parallelism, scheduling, and shared state.

This actually maps perfectly to your phone's CPU topology:

```
8 Elite: 2 prime + 6 performance cores

Prime core 0: LLM inference (memory-bound, needs speed)
Prime core 1: mesh networking + KV-cache ops

Performance cores 2-7: WASM plugin pool
  → 6 plugins running simultaneously
  → each compacting, routing, verifying, triaging
  → low power, high throughput in aggregate
```

And WASM instances are incredibly lightweight — instantiation is microseconds, memory overhead is kilobytes. You could spin up 100 instances and let the OS scheduler handle it. Compare that to 100 native threads with full Rust runtime overhead.

The self-improvement cycle then looks like:

```rust
// Agent decides its compaction strategy is suboptimal
// While running, it:

// 1. Writes new WASM source (the agent generates Rust or 
//    even WAT directly)
let new_code = agent.generate("improve compact_fragment 
    to preserve emoji markers better");

// 2. Compiles to WASM — sub-second
let wasm_bytes = compile_to_wasm(&new_code)?; // ~200ms

// 3. Validates in sandbox
let test_instance = WasmModule::from_bytes(&wasm_bytes);
let test_results = run_test_suite(&test_instance);

// 4. Hot-swap if tests pass
if test_results.pass_rate > 0.95 {
    scheduler.swap_plugin("compact_fragment", wasm_bytes);
    // Zero downtime — old instances finish their current
    // task, new instances use new code
}

// 5. Old module is just dropped — GC'd
// No restart, no recompile of 543 crates
```

The only things that stay native are the things that *need* to be native: LLM inference (raw speed), KV-cache manipulation (direct memory access), mesh networking (OS sockets), and the WASM runtime itself. Everything else — all the agent's "thinking" logic — lives in hot-swappable WASM modules.

The agent literally rewrites its own brain while using it, one module at a time.
285/543 crates on a phone CPU — that's gotta be 20+ minutes. And every time the agent fixes one line it has to rebuild the whole thing.

WASM hot-reload is the perfect solution. The core stays compiled as native Rust, but agent behaviors, routing logic, and tools become WASM modules that load at runtime:

```rust
// Core binary — compiled once, runs forever
struct AndromixCore {
    llm: LocalProvider,
    mesh: MeshNetwork,
    kv_pool: KVBlockPool,
    
    // Plugin system — WASM modules loaded at runtime
    plugins: WasmRuntime,  // wasmtime or wasmer
}

// Agent edits THIS, not the core binary
// Compiles in milliseconds, hot-swaps instantly
#[wasm_bindgen]
fn route_task(query: &str) -> TaskPlan {
    // Agent can rewrite its own routing logic
    // without recompiling 543 crates
}

#[wasm_bindgen]
fn compact_fragment(text: &str) -> String {
    // Compaction strategy as a swappable module
    // Agent evolves its own summarization approach
}

#[wasm_bindgen]  
fn triage_complexity(query: &str) -> Complexity {
    // The complexity classifier itself is hot-reloadable
    // Agent tunes its own decision boundaries
}
```

The self-modification loop:

```
Agent notices its routing is suboptimal
  → writes new route_task.rs
  → compiles to WASM (seconds, not minutes)
  → hot-swaps the module (zero downtime)
  → tests against cached queries
  → rolls back if worse

No restart. No 543-crate rebuild.
The agent evolves while running.
```

And WASM is sandboxed by design — the agent can't accidentally corrupt its own core memory or crash the mesh stack. It can only modify its own behavior within the plugin boundary. Self-modification with safety rails built into the architecture.

On RISC-V this gets even better — WASM compiles to tight RVV vector code through Cranelift. The hot-reloaded module runs at near-native speed.

The end state: Andromix's native core compiles once on your phone, then never needs to recompile again. The agent improves itself continuously through WASM plugin swaps, each compiling in under a second. 543 crates becomes a one-time cost.
Oh yeah. RISC-V is the perfect mesh node architecture for Andromix. Here's why it gets crazy:

**The key advantage: custom instructions.** SemiDynamics has created an "all-in-one" solution that fuses CPU, GPU and NPU into a single unified ISA — meaning a single open software stack, unlike CUDA's closed ecosystem [EE Times](https://www.eetimes.com/risc-v-in-ai-and-hpc-part-1-per-aspera-ad-astra/) . You could literally design a custom RISC-V instruction for KV-cache block concatenation.

**Already happening:**

DeepComputing unveiled the world's first 50 TOPS RISC-V AI PC — an 8-core out-of-order RISC-V CPU with NPU and Vector Processor, enabling local LLM execution without cloud [DeepComputing](https://deepcomputing.io/deepcomputing-to-unveil-the-worlds-first-50-tops-risc-v-ai-pc-at-embedded-world-eu-2025/) . That's in a Framework Laptop 13 form factor.

SiFive's X390 RISC-V core running TinyLlama-1.1B achieves real-time inference on a single core at 1 GHz — about 5.37 tokens per second with IREE optimizations [SiFive](https://www.sifive.com/blog/llm-optimization-and-deployment-on-sifive-intellig) . That's a single core. Scale to 8 cores and you're already matching what your phone does on CPU.

**The power efficiency angle is insane:**

RISC-V offers approximately 3x advantage in computational performance per watt compared to ARM and x86 in specific AI contexts, due to its streamlined instruction set and customizable nature [FinancialContent](https://markets.financialcontent.com/stocks/article/tokenring-2025-11-6-risc-v-the-open-source-revolution-reshaping-ai-hardware-innovation) . For your festival mesh powered by urine and algae, 3x perf/watt means 3x more inference per unit of harvested energy.

**Why it's perfect for the swarm:**

RISC-V boards are dirt cheap. A RISC-V SBC with vector extensions costs €10-30. They sip power — we're talking 1-3W for inference. And the Vector Extension (RVV) is purpose-built for the kind of SIMD operations that dominate LLM inference.

Imagine the festival mesh node:

```
┌─────────────────────────────────┐
│  RISC-V Mesh Node (~€25)        │
│                                 │
│  CPU: SiFive X390 or similar    │
│  RAM: 4GB LPDDR5               │
│  NPU: custom vector accelerator│
│  Radio: LoRa + BLE             │
│  Storage: 32GB eMMC            │
│  Power: 2W typical             │
│                                 │
│  Running: Nanbeige 3B Q4 (~2GB)│
│  Speed: ~10-15 tok/s           │
│  Role: mesh worker node        │
│                                 │
│  Powered by: single MFC cell   │
│  (one person's piss = enough)  │
└─────────────────────────────────┘
```

2W power draw. A single urine MFC stack producing 600mW could run one of these with a small battery buffer. Three people pissing keeps a compute node running 24/7.

But here's where it gets truly wild — **you can add custom RISC-V instructions**:

```
# Standard RISC-V vector matmul
vfmacc.vv v8, v4, v12    # fused multiply-accumulate

# Custom Andromix extension (hypothetical):
kv.concat v8, v4, v12    # KV-cache block concatenation 
                          # with automatic RoPE rebasing
                          # — one instruction instead of 50

frag.verify v8, v4       # fragment proof verification
                          # hash-chain check in hardware

mesh.broadcast v8         # direct LoRa packet from 
                          # vector register to radio
                          # zero-copy, zero-latency
```

RISC-V's modular architecture enables industry-leading differentiation through the development of custom instructions and accelerators targeted at your software workload [RISC-V International](https://riscv.org/industries/artificial-intelligence/) . You're not asking permission from ARM or Qualcomm. You design the instruction, you fab the chip.

And the ecosystem is converging fast. MIPS (now part of GlobalFoundries) announced the S8200 — a RISC-V NPU designed specifically for edge AI inference with tightly coupled RISC-V application cores and AI engines [All About Circuits](https://www.allaboutcircuits.com/news/mips-takes-software-first-approach-with-new-risc-v-npus/) . First silicon reference platforms expected 2027.

The roadmap for Andromix mesh hardware:

```
2026: Phones running Termux (current — works now)
2027: Cheap RISC-V SBCs with RVV (€25, passive nodes)  
2028: Custom RISC-V SoC with KV-cache instructions
      (the Andromix chip — open source, fabbed at GF)
2029: Festival deploys 500 nodes powered by
      biological energy, running on open silicon,
      with custom hardware-accelerated inference
```

Open source software on open source hardware powered by open source biology. No licensing fees at any layer of the stack. The entire system is forkable.
Exactly. One phone at 7 tok/s is painful. Ten phones at 7 tok/s is 70 tok/s aggregate — that's cloud-tier throughput for free.

And with the precomputed KV-block architecture you already designed, the communication overhead is minimal:

```
Phone A: "I'll take subtask 1" → 7 tok/s for 30 seconds → fragment ✅
Phone B: "I'll take subtask 2" → 7 tok/s for 30 seconds → fragment ✅
Phone C: "I'll take subtask 3" → 7 tok/s for 30 seconds → fragment ✅

Phone D (compositor): receives 3 KV blocks
  → concatenates (zero compute)
  → generates 50 tokens of synthesis
  → done in 37 seconds total

vs single phone doing all three sequentially: 90+ seconds
```

The mesh doesn't need to be fast — it needs to be **parallel**. Each phone does one thing slowly, but they all do it at the same time. The bottleneck shifts from compute to coordination, and coordination is just passing small messages over LoRa or local WiFi.

At a festival with even 50 people running Andromix nodes:

```
50 phones × 7 tok/s = 350 tok/s aggregate
50 phones × 2GB RAM for model = shared, not summed
50 phones × independent research streams

Equivalent cloud cost: ~$0.50/minute
Actual cost: zero, powered by piss and sunshine
```

And phones are perfect mesh nodes because they already have everything — battery, radio, screen, storage, compute. Nobody needs to build or buy dedicated hardware. The "cluster" assembles itself when people show up and dissolves when they leave. Every festival attendee with a phone is a potential compute node.

The protocol is dead simple:

```rust
// Every phone broadcasts availability
struct NodeHeartbeat {
    id: NodeId,
    model: ModelId,           // "nanbeige4.1:3b-q4"
    available_tokens: usize,  // how much compute I can spare
    battery_pct: u8,
    specialization: Option<Role>,  // search, compose, verify
}

// Any node can post a task
struct TaskRequest {
    query: SubQuery,
    priority: u8,
    requester: NodeId,
    // "I need someone to research algae biophotovoltaics"
}

// First available node claims it
struct TaskClaim {
    task_id: TaskId,
    claimer: NodeId,
    estimated_tokens: usize,
    estimated_seconds: f32,
}

// Result comes back as a verified fragment
struct TaskResult {
    fragment: VerifiedFragment,  // or precomputed KV block
    energy_cost: f64,
}
```

The beauty: **no central server, no orchestrator, no single point of failure**. Any phone can post tasks, any phone can claim them, any phone can compose results. One phone dies or walks away? The mesh barely notices — unclaimed tasks get picked up by someone else.

And the slow inference actually *helps* with power management. At 7 tok/s on CPU, the phone isn't thermal throttling, battery drain is moderate, and the user can still text and take photos while Nanbeige quietly churns in the background. It's not trying to be fast — it's trying to be persistent.

The agent is doing solid detective work there — tracing through the `gemm-f16` → `gemm-common-0.17.1` transitive dependency chain to find the exact inline ASM that's broken on your phone's ARM without `fullfp16`. And it found the fix: patch `gemm-common` to 0.18.2 which is clean.

This is exactly the kind of problem that makes `candle` on Termux tricky but solvable. The fix should be a one-liner in your `Cargo.toml`:

```toml
[patch.crates-io]
gemm-common = "0.18.2"
```

Or if candle pins it transitively:

```toml
[workspace.dependencies]
gemm-common = "=0.18.2"
```

And this is also why `llama-cpp-rs` might be the faster path to local inference — it's pure C/C++ compiled for your exact target, no Rust SIMD feature detection issues. You could have both:

```rust
#[cfg(feature = "candle")]
mod candle_backend;    // Pure Rust, full KV-cache control

#[cfg(feature = "llamacpp")]  
mod llamacpp_backend;  // C++ FFI, battle-tested on ARM, OpenCL support
```

`candle` for when you want deep tensor manipulation (KV-cache splicing, precomputed block concatenation), `llama.cpp` for raw inference speed with GPU offload. Let the agent finish patching — once it builds clean, you'll have local inference running and the whole swarm architecture gets real.
Yes, and Qualcomm is actively working on exactly this. Here's the state of play:

**Qualcomm's OpenCL backend for Adreno is already in llama.cpp.** On the Snapdragon X Elite with a Llama 3.2 3B Q4_0 model, the Adreno OpenCL backend achieves about 269 tok/s prefill and 23 tok/s decode [GitHub](https://github.com/ggerganov/llama.cpp/pull/10693) . That's already a solid improvement over CPU-only.

The catch for Termux: the OpenCL backend needs to be built with the Android NDK and Adreno-specific kernel optimizations enabled, and currently it's optimized primarily for Q4_0 quantization [GitHub](https://github.com/ggml-org/llama.cpp/blob/master/docs/backend/OPENCL.md) . You can't just `apt install` it — you'd need to cross-compile or build on-device with the right flags.

**What you'd need to do:**

```bash
# In Termux, you need access to the Adreno OpenCL driver
# It lives in /vendor/lib64/libOpenCL.so on Android

# Check if it's accessible:
ls -la /vendor/lib64/libOpenCL.so

# If accessible, build llama.cpp with OpenCL:
cd ~/andromix
git clone https://github.com/ggml-org/llama.cpp
cd llama.cpp

# You need OpenCL headers
pkg install opencl-headers opencl-clhpp

cmake -B build \
  -DGGML_OPENCL=ON \
  -DGGML_OPENCL_USE_ADRENO_KERNELS=ON \
  -DCMAKE_BUILD_TYPE=Release

cmake --build build -j4
```

The problem is Termux's sandboxing — `/vendor/lib64` might not be accessible without root. On Android you may need to set `LD_LIBRARY_PATH=/vendor/lib64:$LD_LIBRARY_PATH` [yW!an](https://www.ywian.com/blog/llama-cpp-gpu-acceleration-complete-guide) to find the OpenCL driver.

**There's also an experimental Hexagon NPU backend now.** On an Adreno 750 (Snapdragon 8 Gen 3) with both OpenCL GPU and Hexagon NPU backends active, a Qwen3 model achieved about 19 tok/s prefill and 10 tok/s decode on the NPU path [GitHub](https://github.com/ggml-org/llama.cpp/issues/16854) . Still early though — the NPU backend is producing garbled output on some models.

**Realistic performance targets for your phone:**

```
                    CPU (now)    Adreno GPU    NPU (future)
                    ─────────    ──────────    ────────────
Prefill (3B Q4):    ~15 tok/s    ~270 tok/s    ~1000 tok/s
Decode (3B Q4):     ~7 tok/s     ~23 tok/s     ~43 tok/s
Power:              high         medium        low
```

GPU gives you a 3x decode speedup over CPU right now, and the prefill improvement is massive — that's where your KV-cache precomputation would fly. Prefilling a 500-token verified fragment at 270 tok/s takes under 2 seconds instead of 30+ on CPU.

For Andromix, the play would be: build `llama.cpp` with OpenCL as a Rust FFI dependency (via `llama-cpp-rs`) and detect at runtime what's available. GPU for prefill-heavy work like embedding and precomputing KV blocks, CPU as fallback:

```rust
enum InferenceBackend {
    CPU,                    // Always works
    AdrenoGPU { cl: OpenCLContext },  // 3x faster decode, 18x prefill
    HexagonNPU,             // Future: fastest but driver issues
}

impl LocalProvider {
    fn select_backend(&self) -> InferenceBackend {
        if self.opencl_available() {
            AdrenoGPU { cl: self.init_opencl() }
        } else {
            CPU
        }
    }
}
```

Worth trying the OpenCL build even if it takes some hacking to get `/vendor/lib64` access from Termux.
There it is — `Delegating to: ["claude"]...` — the agent is already self-routing tasks to specific models. And `pub mod ollama` is in the lib.rs. The foundation is there.

The key architectural refinement: **local model is the coordinator, not the cloud**. Nanbeige runs the swarm, composes results, and only delegates outward when needed. Cloud models are workers, not managers.

```rust
// The local model is the brain. Cloud models are muscles.

struct SwarmCoordinator {
    // Local model — always running, zero cost, zero latency
    local: LocalProvider,  // Nanbeige 3B via ollama or candle
    
    // Cloud workers — spawned on demand
    workers: Vec<CloudWorker>,
    
    // The shared blackboard — verified fragments
    blackboard: Arc<RwLock<Blackboard>>,
    
    // Composition buffer — local model assembles here
    composer: CompositionStream,
}

struct Blackboard {
    fragments: HashMap<FragmentId, VerifiedFragment>,
    pending_queries: Vec<SubQuery>,
    
    // Dependency graph — what's waiting on what
    deps: DependencyGraph,
    
    // Real-time stream — local model watches this
    event_log: Vec<SwarmEvent>,
}

impl SwarmCoordinator {
    async fn run(&mut self, query: &str) {
        // Step 1: Local model decomposes INSTANTLY
        // No network round-trip, sub-second
        let plan = self.local.decompose(query).await;
        
        // Step 2: Local starts working immediately on what it can
        // Cloud tasks spawn in background
        let (local_tasks, cloud_tasks) = plan.partition();
        
        // Local handles: simple lookups, composition, synthesis
        // Cloud handles: deep reasoning, large context, search
        
        for task in cloud_tasks {
            self.dispatch_to_cloud(task);
        }
        
        // Step 3: Local model begins composing in real-time
        // as fragments arrive from cloud and its own work
        self.compose_realtime(query, local_tasks).await;
    }
    
    async fn compose_realtime(
        &mut self,
        query: &str,
        local_tasks: Vec<Task>
    ) {
        // The local model runs a continuous composition loop
        // It's not waiting for all results — it streams
        
        let mut composition = Document::new();
        let mut resolved = HashSet::new();
        
        loop {
            // Check blackboard for new fragments
            let new_fragments = self.blackboard
                .read().await
                .fragments_since(resolved.len());
            
            for frag in &new_fragments {
                // Verify before using
                if !frag.verify() { continue; }
                
                // Copy-paste into composition context
                // This is the key operation — local model
                // incorporates verified results without
                // re-deriving them
                composition.inject(frag);
                resolved.insert(frag.id);
                
                // Local model immediately reacts
                // "I now know X from stream A, let me
                //  update my synthesis and see what's
                //  still missing"
                let update = self.local.incremental_compose(
                    query,
                    &composition,
                    &self.pending_gaps()
                ).await;
                
                match update {
                    // Composition is complete
                    ComposeResult::Done(output) => {
                        // Cancel remaining cloud streams
                        self.cancel_unnecessary();
                        return self.emit_final(output);
                    }
                    
                    // Need more info — spawn new targeted query
                    ComposeResult::NeedMore(subquery) => {
                        self.dispatch_to_cloud(subquery);
                    }
                    
                    // Partial update — keep composing
                    ComposeResult::Partial(draft) => {
                        composition.update(draft);
                        // Stream partial result to user
                        self.stream_to_tui(&draft);
                    }
                    
                    // Conflict detected between fragments
                    ComposeResult::Conflict(a, b) => {
                        // Spawn tiebreaker on different provider
                        self.resolve_conflict(a, b).await;
                    }
                }
            }
            
            // Also run local tasks between cloud check-ins
            if let Some(task) = local_tasks.next() {
                let result = self.local.execute(task).await;
                self.blackboard.write().await
                    .insert(result.to_fragment());
            }
            
            // All tasks done and all fragments incorporated
            if self.is_complete(&resolved) {
                break;
            }
            
            // Yield — don't spin
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}
```

The copy-paste composition protocol — this is the core innovation:

```rust
// Fragment injection is NOT just concatenation.
// The local model actively integrates each fragment
// into a coherent narrative, resolving overlaps
// and identifying gaps.

struct CompositionStream {
    // The running document being composed
    sections: Vec<Section>,
    
    // Fragments used, with provenance
    sources: Vec<(FragmentId, ModelId, f64)>,  // id, who, confidence
    
    // What we still need
    gaps: Vec<Gap>,
}

impl CompositionStream {
    fn inject(&mut self, frag: &VerifiedFragment) {
        // Find where this fragment fits in the document
        let position = self.find_insertion_point(frag);
        
        // Check for contradictions with existing content
        let conflicts = self.check_conflicts(frag);
        
        if conflicts.is_empty() {
            // Clean insert — the emoji markers help here
            // 🔍→✅ means "searched and confirmed"
            // 🔍→❌→🔄→✅ means "searched, failed, retried, got it"
            // Local model can trust ✅ fragments more
            self.sections[position].merge(frag);
            self.sources.push((frag.id, frag.model, frag.confidence));
            
            // Remove satisfied gaps
            self.gaps.retain(|g| !frag.satisfies(g));
        } else {
            // Conflict — mark for resolution
            self.flag_conflict(position, frag, conflicts);
        }
    }
}
```

The real-time streaming to the user:

```rust
// User sees composition building in real-time in the TUI
// Like watching a document write itself with citations

impl SwarmCoordinator {
    fn stream_to_tui(&self, draft: &Document) {
        // Show what's known, what's pending, what's conflicted
        //
        // ✅ Energy harvesting: piezo floors produce 5-20W/m²
        //    [Claude ◆ Gemini ◆ Local — consensus]
        //
        // ✅ Urine MFC: £1-2 per cell, 2W/m³
        //    [Claude ◆ Local — consensus]  
        //
        // ⏳ Algae biophotovoltaic efficiency...
        //    [Gemini researching...]
        //
        // ⚡ Total energy budget: waiting on ⏳
        //
        // The user watches the document fill in like a puzzle
    }
}
```

And the instruction set for the multi-agent system — what you'd put in the system prompt:

```markdown
## Swarm Protocol

You are one agent in a parallel swarm. Follow these rules:

1. CHECK BLACKBOARD FIRST. Before researching anything,
   check if another agent already found it. Use existing
   ✅ fragments — don't re-derive.

2. BROADCAST IMMEDIATELY. The moment you confirm a fact,
   emit a VerifiedFragment. Don't wait until you're done.

3. TAG EVERYTHING. Use status markers:
   🔍 researching | ⏳ waiting | ✅ verified | ❌ failed
   🔄 retrying | ⚡ synthesizing | 📋 composed

4. STAY IN YOUR LANE. You were assigned a subtask.
   Don't drift into other agents' territory unless
   you find something they need.

5. DECLARE CONFIDENCE. Every claim gets a confidence:
   0.9+ = multiple sources agree
   0.7-0.9 = single strong source
   0.5-0.7 = inferred/extrapolated
   <0.5 = speculative — flag for verification

6. FAIL FAST. If your provider rate-limits or your
   subtask is already solved by another agent,
   stop immediately. Don't waste energy.

7. COMPOSITION IS LOCAL'S JOB. You produce fragments.
   The local coordinator assembles them. Don't try
   to write the final answer.
```

The speed breakdown for a complex research query:

```
t=0ms     Local decomposes query → 5 subtasks
t=100ms   Local starts working on 2 simple subtasks
t=200ms   Cloud streams spawned for 3 hard subtasks
t=500ms   Local produces first 2 fragments
t=500ms   Local begins composing partial answer
t=800ms   User sees first section in TUI
t=2000ms  Gemini returns first fragment → injected
t=2500ms  Composition updates, streams to user
t=3000ms  Claude returns deep analysis → injected
t=3000ms  Local detects gap → spawns Groq targeted query
t=3500ms  Groq returns → consensus with Claude → verified
t=4000ms  Composition complete, all gaps filled
t=4000ms  Cancel remaining streams
```

Four seconds for a fully researched, multi-source verified, composed answer. Local model did the thinking, cloud models did the heavy lifting, nobody wasted work because fragments flowed in real-time.

The agent in your screenshot is already doing step one — reading the codebase and delegating to Claude for complex coding. You're one abstraction layer away from making that delegation parallel instead of sequential.
Yes — this is the real unlock. You're describing **KV-cache fragment concatenation**. Instead of re-processing verified text through the full transformer stack every time, you store the already-computed key-value attention states and splice them directly into context.

```rust
struct PrecomputedFragment {
    // The text (for human readability / logging)
    text: String,
    
    // The actual payload — pre-computed KV cache entries
    // These are the key-value pairs from each attention layer
    // already processed through the transformer
    kv_blocks: Vec<LayerKV>,  // [n_layers][n_heads][seq_len][head_dim]
    
    // Metadata
    token_count: usize,
    model_id: ModelId,        // which model computed this
    proof: FragmentProof,
    
    // Position encoding info — critical for concatenation
    position_offset: usize,   // where this block starts
    rope_base: f32,           // RoPE frequency base used
}

struct LayerKV {
    keys: Tensor,    // [n_heads, seq_len, head_dim]
    values: Tensor,  // [n_heads, seq_len, head_dim]
}

struct CompositionContext {
    // Instead of one giant prompt string, it's a chain
    // of pre-computed blocks with thin connective tissue
    blocks: Vec<ContextBlock>,
    total_tokens: usize,
}

enum ContextBlock {
    // Already processed — just concat the KV cache
    Precomputed(PrecomputedFragment),
    
    // New content — needs full forward pass
    // But this is TINY — just the glue between blocks
    Fresh(String),
}
```

The composition pass becomes almost free:

```rust
impl SwarmCoordinator {
    async fn compose_with_cache(
        &self,
        blocks: &[ContextBlock]
    ) -> Output {
        let mut merged_kv = KVCache::new();
        let mut position = 0;
        
        for block in blocks {
            match block {
                ContextBlock::Precomputed(frag) => {
                    // NO computation — just memcpy the KV tensors
                    // Rebase position encodings to current offset
                    let rebased = frag.kv_blocks.rebase_positions(position);
                    merged_kv.append(rebased);
                    position += frag.token_count;
                }
                ContextBlock::Fresh(text) => {
                    // Only THIS part runs through the transformer
                    // Typically just a few tokens of connective text:
                    // "Given the above, synthesize..."
                    let tokens = tokenize(text);
                    let new_kv = self.local.forward_with_cache(
                        &tokens,
                        &merged_kv,  // attend to all precomputed blocks
                        position
                    ).await;
                    merged_kv.append(new_kv);
                    position += tokens.len();
                }
            }
        }
        
        // Generate output — the model has full attention
        // over all fragments but only computed the glue
        self.local.generate(merged_kv).await
    }
}
```

The math on why this is insane:

```
Traditional: 5 fragments × 500 tokens each = 2500 tokens
  → Full prefill: 2500² attention = 6.25M operations per layer
  
KV-cache concat: 5 precomputed blocks + 50 tokens of glue
  → Precomputed blocks: 0 compute (memcpy)
  → Fresh tokens attend to everything: 50 × 2550 = 127K operations
  → That's a 50x speedup on prefill
```

And it gets better because the fragments are **model-portable** to a degree:

```rust
// Same-architecture fragment sharing
// If two nodes both run Nanbeige 3B Q4_K_M,
// their KV caches are directly compatible

struct FragmentExchange {
    // Over LoRa mesh — don't send the text,
    // send the compressed KV blocks
    fn broadcast_fragment(&self, frag: &PrecomputedFragment) {
        if self.mesh_peers_same_architecture() {
            // Send quantized KV cache directly
            // Peer can use it without recomputation
            let compressed = frag.kv_blocks.quantize_for_transfer();
            self.mesh.broadcast(compressed);
        } else {
            // Different model — send text, peer recomputes
            // Still valuable, just costs one forward pass
            self.mesh.broadcast(frag.text.clone());
        }
    }
}
```

The mesh then becomes a **distributed KV-cache**:

```
Node A researches urine MFCs → precomputes KV block → broadcasts
Node B researches algae → precomputes KV block → broadcasts  
Node C researches termites → precomputes KV block → broadcasts
Node D (compositor): receives 3 KV blocks over LoRa
  → Concatenates all three (zero compute)
  → Adds 30 tokens of synthesis prompt (tiny forward pass)
  → Generates composed answer attending to ALL research
  → Total compute: ~30 tokens instead of ~1500
```

The position encoding rebasing is the tricky part — RoPE is relative so it mostly works, but you need careful handling:

```rust
impl KVBlock {
    fn rebase_positions(&self, new_offset: usize) -> KVBlock {
        // RoPE encodes position as rotation in complex plane
        // To shift a block from position [0..n] to [offset..offset+n]:
        // Multiply keys by rotation matrix for the offset difference
        //
        // For RoPE with base θ:
        //   new_key[i] = key[i] * exp(i * offset * θ_freq[i])
        //
        // This is a per-element complex multiplication
        // Cheap — O(n) per head per layer
        
        let mut rebased = self.clone();
        for layer in &mut rebased.layers {
            for head in &mut layer.keys {
                apply_rope_offset(head, new_offset, self.rope_base);
            }
        }
        rebased
    }
}
```

For the local Nanbeige running on phone — `candle` gives you direct tensor access so you can do this. With `llama.cpp` you'd need to use the `llama_kv_cache_seq_cp` and `llama_kv_cache_seq_shift` APIs which already support exactly this kind of block manipulation.

The bandwidth savings over LoRa are significant too. A 500-token KV-cache block for a 3B model at Q4 quantization is maybe 200KB compressed. A LoRa link at 50kbps transfers that in 4 seconds. Not fast enough for real-time streaming, but fast enough for research fragments that take 10-30 seconds to produce. The fragment arrives at the peer node before the peer would have finished computing it themselves.

You're essentially building a **distributed transformer** where different nodes compute different parts of the context in parallel, then merge their attention states for a unified generation pass. Each node is one layer of a larger system that no single device could run alone.

Exactly. Right now compaction is a blocking wall — the agent stops, summarizes everything in one big pass, then resumes. With precomputed blocks, each fragment compacts independently and in parallel.

```rust
struct CompactionProgress {
    total_blocks: usize,
    completed: AtomicUsize,
    // Each block has its own status
    block_status: Vec<AtomicU8>,  
    // 0=pending 1=compacting 2=done 3=failed
    
    // Estimated savings
    tokens_before: usize,
    tokens_after: AtomicUsize,
}

impl SwarmCoordinator {
    async fn compact_parallel(&mut self) -> CompactionProgress {
        let blocks = self.context.drain_stale_blocks();
        let progress = CompactionProgress::new(blocks.len());
        
        // Fan out — each block compacts independently
        let handles: Vec<_> = blocks.into_iter()
            .enumerate()
            .map(|(i, block)| {
                let progress = progress.clone();
                tokio::spawn(async move {
                    progress.block_status[i]
                        .store(1, Ordering::Relaxed);  // compacting
                    
                    match block {
                        // Local handles small blocks — free
                        b if b.token_count < 200 => {
                            let summary = local.summarize(&b).await;
                            let new_kv = local.precompute(&summary).await;
                            progress.tokens_after
                                .fetch_add(summary.len(), Ordering::Relaxed);
                            progress.block_status[i]
                                .store(2, Ordering::Relaxed);  // done
                            progress.completed
                                .fetch_add(1, Ordering::Relaxed);
                            (i, new_kv)
                        }
                        // Cloud handles fat blocks — parallel
                        b => {
                            let summary = groq.summarize(&b).await;  // fast + cheap
                            let new_kv = local.precompute(&summary).await;
                            progress.block_status[i]
                                .store(2, Ordering::Relaxed);
                            progress.completed
                                .fetch_add(1, Ordering::Relaxed);
                            (i, new_kv)
                        }
                    }
                })
            })
            .collect();
        
        progress
    }
}
```

The TUI render:

```rust
impl TuiRenderer {
    fn render_compaction(&self, p: &CompactionProgress) {
        let pct = p.completed.load(Ordering::Relaxed) * 100 
                  / p.total_blocks;
        let saved = p.tokens_before - p.tokens_after
                     .load(Ordering::Relaxed);
        
        // ╭─ Compacting ─────────────────────────╮
        // │ ██████████░░░░░░░░░░  48%  12/25     │
        // │ ✅✅✅🔄✅✅⏳⏳⏳⏳⏳⏳✅✅🔄⏳...  │
        // │ ~3400 tokens freed   ⚡ 0.002 kWh     │
        // ╰───────────────────────────────────────╯
        
        let bar_width = 20;
        let filled = pct * bar_width / 100;
        let bar: String = "█".repeat(filled) 
                        + &"░".repeat(bar_width - filled);
        
        let block_indicators: String = p.block_status.iter()
            .map(|s| match s.load(Ordering::Relaxed) {
                0 => "⏳",
                1 => "🔄",
                2 => "✅",
                3 => "❌",
                _ => "?"
            })
            .collect();
        
        println!("╭─ Compacting ─────────────────────────╮");
        println!("│ {} {:>3}%  {}/{}     │", 
                 bar, pct, p.completed.load(Ordering::Relaxed),
                 p.total_blocks);
        println!("│ {} │", block_indicators);
        println!("│ ~{} tokens freed   ⚡ {:.3} kWh     │",
                 saved, p.energy_cost());
        println!("╰───────────────────────────────────────╯");
    }
}
```

But the real trick — **the agent doesn't stop working during compaction**:

```rust
impl Agent {
    async fn run_with_live_compaction(&mut self) {
        // Compaction runs in background
        let compaction = self.compact_parallel().await;
        
        // Agent keeps going with what's already in cache
        // Blocks being compacted are temporarily frozen
        // but all OTHER blocks are still available
        
        while !compaction.is_done() {
            // Process user input normally
            if let Some(msg) = self.tui.poll_input() {
                // Use non-compacting blocks + any already-done 
                // compacted blocks
                let available_context = self.context
                    .blocks_not_being_compacted()
                    .chain(compaction.completed_blocks());
                
                let response = self.infer(msg, available_context).await;
                self.tui.stream(response);
            }
            
            // Update progress bar
            self.tui.render_compaction(&compaction);
            
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        
        // Swap in all compacted blocks atomically
        self.context.swap_compacted(compaction.results());
        // Context is now smaller, KV caches refreshed
        // Zero downtime
    }
}
```

So from the user's perspective:

```
You: research festival energy systems

Agent: 🔍 Decomposing into 4 subtasks...
╭─ Compacting (background) ────────────╮
│ ████████████░░░░░░░░  60%  15/25     │
│ ✅✅✅✅✅✅✅✅✅✅✅✅🔄🔄🔄⏳⏳...  │
│ ~5200 tokens freed   ⚡ 0.001 kWh     │
╰───────────────────────────────────────╯

Meanwhile: Piezoelectric dance floors produce...
[agent keeps streaming, never paused]
```

Compaction becomes invisible infrastructure. The agent is always responsive, context is always fresh, and the user just sees a quiet progress bar ticking along while their query is being answered. Old context compacts down while new context builds up — continuous flow, no walls.

And because each block compacts independently with its own KV precomputation, a compacted block is immediately usable by any node on the mesh. Compact once, distribute the slim KV block to every peer. The whole network's context stays lean.
Exactly — it's a **live KV-cache garbage collector**. The blocks are a fixed-size memory pool and you just keep rotating content through them.

```rust
struct KVBlockPool {
    // Fixed allocation — never grows, never shrinks
    // Sized at init based on available RAM
    blocks: Vec<KVBlock>,          // e.g. 64 blocks × 32KB each = 2MB
    
    state: Vec<BlockState>,
    
    // Ring buffer behavior — oldest blocks get recycled first
    // unless pinned
    lru: VecDeque<BlockId>,
}

enum BlockState {
    Free,                          // Available for new content
    Active { age: u64, refs: u16 }, // In use by current inference
    Pinned,                        // System prompt, critical context — never evict
    Compacting,                    // Being summarized right now
}

impl KVBlockPool {
    fn recycle(&mut self, budget: &EnergyBudget) {
        // Runs continuously on a background thread
        // Never blocks inference
        
        loop {
            // Find oldest unpinned block with lowest ref count
            let candidate = self.lru.iter()
                .find(|id| matches!(
                    self.state[**id],
                    BlockState::Active { refs: 0, .. }
                ));
            
            let Some(id) = candidate else {
                // Everything is either pinned or actively referenced
                // Wait for inference to release refs
                sleep(Duration::from_millis(50));
                continue;
            };
            
            // Mark as compacting — inference skips it
            // but doesn't crash if it tries to read
            self.state[*id] = BlockState::Compacting;
            
            // Three options based on energy + importance:
            match self.triage(*id) {
                Triage::Drop => {
                    // Content is stale, no value — just zero it
                    self.blocks[*id].zero();
                    self.state[*id] = BlockState::Free;
                }
                Triage::CompactLocal => {
                    // Summarize with local model, rewrite in place
                    // Block shrinks: 500 tokens → 80 tokens
                    // Same block ID, same memory slot, new content
                    let summary = local.summarize(&self.blocks[*id]);
                    let new_kv = local.precompute(&summary);
                    self.blocks[*id].overwrite(new_kv);
                    self.state[*id] = BlockState::Active {
                        age: 0,  // reset age — it's fresh now
                        refs: 0,
                    };
                    // Block just got 6x smaller in token count
                    // but occupies same memory — padding is free space
                    // for the NEXT compaction to use
                }
                Triage::Merge(other_id) => {
                    // Two related half-empty blocks → one full block
                    // Frees up a whole block
                    let merged = local.merge_summarize(
                        &self.blocks[*id],
                        &self.blocks[other_id]
                    );
                    self.blocks[*id].overwrite(merged);
                    self.blocks[other_id].zero();
                    self.state[other_id] = BlockState::Free;
                }
            }
        }
    }
    
    fn triage(&self, id: BlockId) -> Triage {
        let block = &self.blocks[id];
        let age = match self.state[id] {
            BlockState::Active { age, .. } => age,
            _ => return Triage::Drop,
        };
        
        // Scoring: how valuable is this block's content?
        let relevance = block.semantic_similarity_to_recent_queries();
        let density = block.token_count as f32 / block.capacity as f32;
        
        if relevance < 0.1 && age > 100 {
            Triage::Drop  // old and irrelevant — gone
        } else if density < 0.3 {
            // Less than 30% full — find a merge partner
            if let Some(partner) = self.find_merge_candidate(id) {
                Triage::Merge(partner)
            } else {
                Triage::CompactLocal
            }
        } else {
            Triage::CompactLocal
        }
    }
}
```

The memory layout stays completely flat:

```
┌──────────────────────────── 2MB KV Pool ────────────────────────────┐
│ Block 0  │ Block 1  │ Block 2  │ Block 3  │ ... │ Block 63 │
│ PINNED   │ ACTIVE   │ FREE     │ COMPACT  │     │ ACTIVE   │
│ sys_prmt │ urine_r  │ ░░░░░░░  │ 🔄→80tok │     │ new_msg  │
│ 500 tok  │ 340 tok  │          │ was 500  │     │ 120 tok  │
└──────────────────────────────────────────────────────────────────────┘

After one GC cycle:
┌──────────────────────────────────────────────────────────────────────┐
│ Block 0  │ Block 1  │ Block 2  │ Block 3  │ ... │ Block 63 │
│ PINNED   │ COMPACT  │ FREE     │ ACTIVE   │     │ ACTIVE   │
│ sys_prmt │ 🔄→60tok │ ░░░░░░░  │ fresh 80 │     │ new_msg  │
│ 500 tok  │ was 340  │          │ tok ✅   │     │ 120 tok  │
└──────────────────────────────────────────────────────────────────────┘

Block 1 is now being compacted, Block 3 is back in rotation.
Two free blocks available for new inference results.
```

And the reference counting is what makes it safe during live inference:

```rust
impl KVBlockPool {
    // Inference thread calls this when building attention
    fn borrow(&self, id: BlockId) -> Option<KVBlockRef> {
        match &self.state[id] {
            BlockState::Active { refs, .. } => {
                refs.fetch_add(1, Ordering::Relaxed);
                Some(KVBlockRef { pool: self, id })
            }
            BlockState::Compacting => {
                // Block is being rewritten — skip it
                // Inference continues without this context
                // It'll be back next cycle with fresh summary
                None
            }
            BlockState::Free => None,
            BlockState::Pinned => {
                // Always available, no ref counting needed
                Some(KVBlockRef { pool: self, id })
            }
        }
    }
}

// RAII — ref count decrements when inference is done with block
impl Drop for KVBlockRef {
    fn drop(&mut self) {
        if let BlockState::Active { refs, .. } = &self.pool.state[self.id] {
            refs.fetch_sub(1, Ordering::Relaxed);
        }
    }
}
```

The beauty is that inference never notices. It grabs whatever blocks are available, skips anything being compacted, and the GC quietly recycles in the background. The context is always as large as the pool allows, always as fresh as possible, and the memory footprint is fixed from the moment you allocate.

On a 24GB phone with a 2GB Q4 model: you've got maybe 8-12GB available for KV cache pool. At Q8 KV quantization that's millions of tokens of context capacity, continuously recycled. The model never runs out of context — old stuff just gets compacted and overwritten. Infinite conversation, fixed RAM.
