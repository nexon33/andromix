# Andromix Development Plan

## What Andromix Is

A Rust-native AI coding agent running on Android (Termux) on a Samsung Galaxy S24 Ultra. One binary, no Electron, no browser, no desktop required. It talks to Claude Opus via Anthropic API and Gemini via Google AI, executes tools locally, streams responses in real-time, and logs everything as structured training data.

The long-term vision: a self-improving autonomous coding agent that runs on mobile hardware, coordinates multiple AI models, and generates the training data needed to fine-tune its own behavior.

---

## Current State (v0.1.0)

### Working ✅
- Agentic loop with tool execution (Read, Write, Edit, Bash, Grep, Tree, Glob, CodeQuality, EnhancedInput, MultiClipboard, SessionControl, Git, Speak)
- Streaming responses via SSE with word-boundary token buffering
- Parallel tool execution via `join_all`
- mpsc channel-based render pipeline (single writer to stdout)
- Bracketed paste mode (deterministic paste detection via `Event::Paste`)
- JSONL event logging with batched writes (every 16 events or on significant events)
- Session directories with structured data, auto-save via `spawn_blocking`
- memory.md persistence across sessions
- Self-healing tool_use/tool_result validation with synthetic result injection
- Clean build, zero warnings, zero `unreachable!()` calls
- Claude + Gemini dual-model support with auto-routing
- Google OAuth token management with proactive refresh
- Exponential backoff for 429/529 (up to 4 attempts with jitter)
- 400 error auto-recovery (conversation repair + trim to last clean state)
- `/retry` command — drops messages back to last clean exchange
- Protocol-aware conversation compaction with rolling summary accumulation
- Prompt caching via `anthropic-beta: prompt-caching-2024-07-31`
- UTF-8 safe input handling (dual cursor_pos/cursor_byte_pos tracking, safe_slice)
- Terminal state guard (bracketed paste + raw mode restored on all exit paths)
- Cost tracking per session ($15/M input, $75/M output for Opus 4)
- CoordinatorAgent with parallel specialist delegation
- Agent Teams with task queue, messaging, and recursion depth limits
- Git-based session management (pre-session snapshots, auto-commit on finalize)
- Multi-line input mode (Ctrl+M toggle, Ctrl+Enter to submit)
- Large paste placeholder with collapse/expand (Ctrl+E) and remove (Ctrl+R)
- Paste debouncing (100ms window)
- Input history (up/down arrows, last 100 entries)

### Known Bugs (Priority Order)

#### P0 — Fixed ✅
1. ~~**User interruption during tool cycle**~~ — Mitigated: REPL blocks on `process_message`, so user can't type during tool execution. Protocol validation + synthetic injection handles any corruption.
2. ~~**Context window bloat**~~ — Fixed: Protocol-aware compaction triggers at 80k estimated tokens, targets 50k. Rolling summary preserves earlier context across compaction cycles.
3. ~~**No retry/backoff for 429/529**~~ — Fixed: Exponential backoff in `client.rs:277-293`.
4. ~~**`unreachable!()` panics**~~ — Fixed: Zero instances remain in codebase.
5. ~~**Raw mode leak on error**~~ — Fixed: `read_input()` restores terminal state via cleanup block on all exit paths.
6. ~~**UTF-8 boundary panic**~~ — Fixed: `safe_slice`, `char_to_byte_pos` with nearest-scan optimization.

#### P1 — Active Issues
7. ~~**Streaming text concatenation**~~ — Fixed: thinking blocks now detected via `in_thinking_block` flag in stream processor, thinking deltas suppressed from display.
   - **Where:** `client.rs` stream processing, `content_block_start`/`content_block_delta`
   - **Fix:** Detect `thinking` block type, suppress `text_delta` when `in_thinking_block` is true

8. ~~**Junk file artifact**~~ — Fixed: Deleted `crates/andromix-tui/src/input.rs:643:8`.

9. ~~**Mutex unwrap in inter_session.rs**~~ — Fixed: All 10 `lock().unwrap()` replaced with `lock().unwrap_or_else(|e| e.into_inner())`.

10. ~~**delete_selection O(n) recount**~~ — Fixed: Replaced `buffer.chars().count()` with arithmetic `end_char - start_char`.

11. ~~**Unused variable in format_paste_placeholder**~~ — Fixed: Moved `status` inside the `if self.placeholder_expanded` branch.

#### P2 — Polish
12. ~~**Token estimation roughness**~~ ✅ — Upgraded to ~3.5 chars/token for text, ~3 for JSON, image=1600, system prompt + tool defs overhead.
13. ~~**History remove(0) is O(n)**~~ — Fixed: Replaced `Vec` with `VecDeque` for O(1) history rotation.

---

## Architecture Roadmap

### Phase 1: Reliability ✅ COMPLETE
**Goal:** Make it impossible to corrupt a session.

- [x] Synthetic tool_result injection on orphaned tool_use — `validate_tool_protocol()` in agent.rs:991
- [x] Conversation history repair on 400 errors — auto-repair + trim_to_last_clean_state in agent.rs:470-506
- [x] `/retry` command — drops to last clean exchange, agent.rs:813-834
- [x] Exponential backoff with jitter for 429/529 — client.rs:277-293, up to 4 attempts
- [x] Replace all `unreachable!()` — zero instances remain
- [x] Terminal state guard — `read_input()` cleanup block restores raw mode on all paths, input.rs:197-199
- [x] UTF-8 safe buffer operations — `safe_slice()`, `char_to_byte_pos()` with scan optimization
- [x] User input queuing — de facto solved by blocking REPL architecture (agent.process_message is awaited)

### Phase 2: Context Management ✅ COMPLETE
**Goal:** Sustain long sessions without degradation.

- [x] Prompt caching — `anthropic-beta: prompt-caching-2024-07-31` header, SystemPrompt.with_cache()
- [x] Token estimation per message — `estimate_message_tokens()` / `estimate_conversation_tokens()`
- [x] Sliding window conversation management — protocol-aware compaction at 80k tokens, targets 50k, preserves tool pairs
- [x] Rolling compaction summary — accumulates across cycles, capped at 3k chars, earliest+latest preservation
- [x] Session save/load — SessionStore::save/load in persistence.rs, auto-save via spawn_blocking
- [x] Session resume UX — `/resume <session-id>` command wired to `restore_session()`
- [x] Smarter token estimation — ~3.5 chars/token for text, ~3 for JSON, image=1600, per-message overhead, system prompt + tool definition accounting

### Phase 3: Dual-Model Routing ✅ COMPLETE
**Goal:** Use the right model for the right task.

- [x] Google OAuth with proactive refresh — auth.rs, auto-refresh before requests
- [x] GeminiClient implementation — full streaming with tool support, client.rs:313-510
- [x] CoordinatorAgent routing logic — JSON-based delegation, specialist parallelism
- [x] Parallel model calls — `join_all(specialist_futures)` in route_and_process
- [x] Cost tracking per session — `cost_summary()` with per-model rates
- [x] Per-model cost tracking — `model_input_tokens`/`model_output_tokens` maps, `/cost` shows breakdown
- [x] Gemini retry/backoff — 4 attempts, exponential backoff for 429/503, 401 token refresh
- [x] Fallback chain — On Claude 429/529/RateLimited/Overloaded, auto-fallback to Gemini (and vice versa). Agent.set_fallback() + repl.rs auto-wiring. Token attribution tracks active model per turn.

### Phase 4: Training Data Pipeline ✅ COMPLETE
**Goal:** Every session generates fine-tuning-ready data.

- [x] Event logging with timestamps — EventLogger with JSONL, batched writes
- [x] Tool execution traces — ToolStart/ToolDone events with input, result, is_error
- [x] Session metadata — SessionRecorder with turn count, total tokens
- [x] Files touched tracking — agent.files_touched updated on Write/Edit
- [x] Git-aware sessions — pre-session snapshots, auto-commit on finalize
- [x] Full request/response pair logging — `api_pairs.jsonl` in session dir, logs model/system/messages/response/stop_reason/tokens per turn
- [x] Export pipeline — `export_training_data()` in summary.rs: JSONL → filtered/cleaned → training format with `/export` REPL command
- [x] Annotation tool — `annotate_session()` + `/annotate` REPL command: mark sessions good/bad/mixed with notes
- [x] Session cost tracking in metadata — `set_cost()` injects per-model cost breakdown into meta.json on finalize

### Phase 5: Mobile-Native Capabilities 🔴 ~20%
**Goal:** Use the phone's hardware, not just its network connection.

- [x] Clipboard bridge — MultiClipboard tool in tools/multi_clipboard.rs
- [x] Image handling infrastructure — ImageSource, ToolResultContent::image(), base64 encoding
- [x] **Voice input** — `termux-microphone-record` → base64 → agent
- [x] **Voice output** — `termux-tts-speak` for responses
- [x] **Camera** — `termux-camera-photo` as a tool (photograph whiteboards, errors on screens)
- [x] **Screenshot** — `screencap` → base64 → vision model for self-correcting rendering
- [ ] **Gemini Nano** — on-device inference via AICore for intent classification, local embeddings
- [x] **Notification** — `termux-notification` fires on turn completion (non-blocking spawn)

### Phase 6: Polyglot Migration (Week 8-12)
**Goal:** Andromix becomes the largest Polyglot codebase.

- [ ] Port andromix-core/types.rs → types.poly
- [ ] Port andromix-tools/definitions.rs → definitions.poly
- [ ] Port andromix-tools/executor.rs → executor.poly
- [ ] Port andromix-tools/registry.rs → registry.poly
- [ ] Port andromix-tui/colors.rs → colors.poly
- [ ] Port andromix-session → session.poly
- [ ] Wire tree-sitter Polyglot grammar into the agent's code understanding
- [ ] Agent reads Rust source, proposes Polyglot equivalent, validates compilation
- [ ] Track language feature gaps discovered during porting
- [ ] Maintain Rust FFI boundary for async IO and OS-level calls until Polyglot supports them

### Phase 7: Autonomous Operation 🟡 ~30%
**Goal:** The agent can work unsupervised.

- [x] Agent Teams task queue — create_task, get_next_task, complete_task in agent_teams.rs
- [x] Git-based checkpointing — pre-session snapshots, auto-commit on finalize
- [x] Session management — SessionManager with recursion depth limits (max 4)
- [ ] Rollback on failure — revert to last known good state
- [ ] Confidence scoring — agent assesses its own output quality
- [ ] Human-in-the-loop mode — pause and ask for approval on destructive operations
- [ ] Background execution — agent works while phone is locked
- [ ] Notification integration — `termux-notification` when tasks complete or need input
- [ ] Watchdog — detect and recover from stuck states

### Phase 8: Distributed & Experimental (Week 14+)
**Goal:** Things nobody else is doing.

- [ ] **Live terminal streaming** — WebSocket server, browser-based observer view
- [ ] **Optical data transfer** — QR code flashing for air-gapped AI communication
- [ ] **RF tomography** — WiFi HaLow mesh network analysis (if bird stations happen)
- [ ] **Multi-device coordination** — multiple phones running agents, coordinating via mesh
- [ ] **Self-play training** — agent generates tasks, attempts them, evaluates results
- [ ] **Polyglot compiler integration** — Andromix as the IDE for the Polyglot language
- [ ] **Mobile sovereign compute** — biogas-powered edge inference (the van)

---

## Polyglot Migration Strategy

Andromix is both a product and a testbed. The long-term goal is to port as much of the codebase as possible from Rust to Polyglot syntax, making Andromix the largest real-world Polyglot application and the primary dogfooding vehicle for the language.

### Approach
- **Incremental migration** — port one module at a time, keeping Rust as the compilation target via Polyglot's transpiler/compiler backend
- **Start with leaf crates** — modules with few dependencies are easiest to port first
- **Keep the Rust FFI boundary clean** — anything that needs direct `tokio`, `serde`, or OS-level calls stays in Rust until Polyglot has native equivalents
- **Use Andromix to port Andromix** — the agent reads its own Rust source, generates Polyglot equivalents, and validates them

### Migration Order (least dependencies → most)
1. **andromix-core/types.rs** — data structures, enums, serialization. Pure types, minimal logic. Perfect first candidate.
2. **andromix-tools/definitions.rs** — tool schemas as JSON. Almost declarative, trivial to port.
3. **andromix-tools/executor.rs** — tool execution logic. Straightforward imperative code.
4. **andromix-tools/registry.rs** — tool routing. Simple match dispatch.
5. **andromix-tui/colors.rs** — theme constants and print functions.
6. **andromix-session/** — session persistence logic.
7. **andromix-memory/** — context management.
8. **andromix-tui/input.rs** — input handler. More complex, depends on crossterm.
9. **andromix-agent/agent.rs** — agentic loop. Core logic, port last.
10. **andromix-api/client.rs** — HTTP/SSE streaming. Heaviest Rust dependencies, port when Polyglot has async IO.

### What This Proves
- Polyglot can express real async systems code, not just toy examples
- The tree-sitter parsers in andromix-polyglot get battle-tested on a real codebase
- Every ported module becomes a test case for the compiler
- If Andromix can build itself in Polyglot, the language is production-ready

### Polyglot Language Features Needed
Track which features are blocking migration:
- [ ] Enum types with associated data (for Content, Role, StreamEvent)
- [ ] Async/await syntax
- [ ] Pattern matching / match expressions
- [ ] Trait/interface system (for tool execution)
- [ ] String interpolation
- [ ] Error handling (Result type or equivalent)
- [ ] FFI to Rust crates (for gradual migration)
- [ ] Module system with public/private visibility
- [ ] Struct methods and impl blocks
- [ ] Closures / anonymous functions
- [ ] Generic types

Each missing feature discovered during porting feeds back into the Polyglot compiler roadmap. Andromix drives the language, the language reshapes Andromix.

---

## Technical Decisions

### Why Rust (For Now)
- Single binary, no runtime dependencies
- Cross-compiles to aarch64-linux-android trivially
- Memory safety without GC (critical on constrained mobile hardware)
- Async ecosystem (tokio) handles concurrent streams, tool execution, and input
- Fast enough for real-time terminal rendering
- **Serves as the compilation target for Polyglot** — ported modules compile through Polyglot → Rust → binary

### Why Termux
- Full Linux userspace on Android without root
- Access to cargo, git, gcc, python — real development tools
- `termux-api` bridges into Android hardware (camera, microphone, clipboard, notifications)
- Persistent filesystem across sessions
- SSH access for remote development

### Why Not Just Use Claude Code
- Claude Code doesn't run on Android
- Can't coordinate multiple models
- No access to phone hardware (camera, microphone, NPU)
- No training data generation
- No customization of agent behavior
- Can't run unsupervised
- **Can't dogfood the Polyglot language** — Andromix is the compiler's first real customer

### Conversation Protocol
- Every `tool_use` block MUST have a matching `tool_result` in the immediately following user message
- Tool results are grouped in a single user message, not sent individually
- User interruptions during tool execution are queued and flushed after the cycle completes
- On unrecoverable conversation corruption, trim to last clean state rather than nuking history

---

## Metrics

| Metric | Current | Target |
|--------|---------|--------|
| Build status | ✅ Clean, 0 warnings | Maintained |
| Source lines | ~3,200 core (agent+input+client+registry+types) | — |
| Tools | 12 (Read, Write, Edit, Bash, Grep, Glob, Git, Tree, CodeQuality, EnhancedInput, MultiClipboard, SessionControl) | 15+ |
| Models | Claude Opus 4 + Gemini (with coordinator routing) | + Gemini Nano on-device |
| Session survival | Survives 400 errors, auto-repairs protocol | Survives any input |
| Compaction | Protocol-aware at 80k tokens with rolling summary | Context-free compaction via embedding similarity |
| Retry/backoff | 4 attempts, exponential, 429/529/401 | Add Gemini retry |
| Training data | JSONL event logs per session | + raw API pairs, export pipeline |
| Voice input | Not implemented | < 2s spoken command to action |
| Crate count | 8 workspace members | Stable until Polyglot migration |

---

## Crate Structure (Actual)

```
andromix/
├── src/
│   ├── main.rs              # Entry point, CLI parsing
│   ├── lib.rs               # Library root, re-exports
│   ├── cli.rs               # Clap CLI definitions
│   ├── repl.rs              # REPL loop, mpsc channel consumer, system prompt loading
│   ├── agent.rs             # Agentic loop (1410 lines), conversation management,
│   │                        #   WordBuffer, EventLogger, CoordinatorAgent,
│   │                        #   compaction, protocol validation, teams
│   ├── tui.rs               # AgentUpdate enum, TUI rendering with ratatui
│   ├── ultra_integration.rs # Context storage bridge
│   └── self_improvement.rs  # Self-improvement pipeline
├── crates/
│   ├── andromix-api/         # API clients
│   │   └── src/
│   │       ├── client.rs     # AnthropicClient + GeminiClient, SSE streaming,
│   │       │                 #   retry/backoff, OAuth refresh (510 lines)
│   │       └── stream.rs     # StreamEvent types
│   ├── andromix-core/        # Shared types, config, paths
│   │   └── src/
│   │       ├── types.rs      # Message, ContentBlock, Role, ToolDefinition (144 lines)
│   │       ├── config.rs     # API keys, model selection
│   │       ├── paths.rs      # Termux-aware path resolution
│   │       ├── auth.rs       # OAuth token management
│   │       ├── error.rs      # AndromixError (Api, RateLimited, Overloaded, Stream)
│   │       ├── agent_teams.rs     # AgentTeam, task queue, messaging
│   │       ├── inter_session.rs   # SessionManager for multi-agent coordination
│   │       ├── hardware_acceleration.rs  # NPU pipeline stubs
│   │       ├── code_mode.rs       # Code analysis orchestration
│   │       ├── mcp_integration.rs # MCP server registry
│   │       └── polyglot_runtime.rs # Language runtime stubs
│   ├── andromix-tools/       # Tool definitions and execution
│   │   └── src/
│   │       ├── registry.rs        # ToolRegistry: definitions + dispatch (184 lines)
│   │       ├── bash.rs            # Bash tool executor
│   │       ├── read.rs            # Read tool
│   │       ├── write.rs           # Write tool
│   │       ├── edit.rs            # Edit tool (find & replace)
│   │       ├── grep_tool.rs       # Grep tool (ripgrep internals)
│   │       ├── glob_tool.rs       # Glob file finder
│   │       ├── git.rs             # Git tool
│   │       ├── tree.rs            # Directory tree tool
│   │       ├── code_quality.rs    # Code analysis tool
│   │       ├── enhanced_input.rs  # File/camera/screenshot tool
│   │       ├── multi_clipboard.rs # Clipboard management tool
│   │       ├── session_control.rs # Agent Teams control tool
│   │       ├── redaction.rs       # PII redaction
│   │       ├── security_architecture.rs # Security layers
│   │       └── zk_redaction.rs    # ZK proof-based redaction
│   ├── andromix-tui/         # Terminal UI
│   │   └── src/
│   │       ├── input.rs      # InputHandler (926 lines): cursor mgmt, paste,
│   │       │                 #   placeholder system, UTF-8 safe operations
│   │       ├── colors.rs     # Theme constants and print helpers
│   │       ├── markdown.rs   # Markdown rendering for terminal
│   │       ├── file.rs       # File content display
│   │       ├── image.rs      # Image handling
│   │       ├── spinner.rs    # Loading spinner
│   │       └── lib.rs        # Re-exports
│   ├── andromix-session/     # Session persistence
│   │   └── src/
│   │       ├── persistence.rs    # SessionStore (save/load JSONL)
│   │       ├── history.rs        # ConversationHistory with max_messages
│   │       ├── continuation.rs   # ContinuationManager + context
│   │       ├── git.rs            # GitManager (snapshots, auto-commit)
│   │       ├── summary.rs        # Session summarization
│   │       └── lib.rs
│   ├── andromix-macros/      # Proc macros (placeholder)
│   ├── andromix-memory/      # Agent memory / context management
│   └── andromix-polyglot/    # Polyglot language integration (WIP)
├── roadmap/                  # 51 task files across 8 phase directories
├── instructions.md           # System prompt (~18KB, loaded at runtime)
├── memory.md                 # Cross-session agent memory (~65KB)
└── sessions/                 # JSONL training data per session
```

---

## The Compounding Loop

```
Use Andromix → Generate session data → Identify bugs → Fix bugs with Andromix
     ↑                                                         |
     ├─────────────────────────────────────────────────────────┘
     |
     └→ Port module to Polyglot → Discover missing language features → 
        Improve Polyglot compiler → Port next module → ...
```

Every session makes the next session better. The agent debugs itself, the training data trains the next version, the reliability improvements mean longer sessions which means more data, and every ported module stress-tests the Polyglot compiler. Andromix builds Andromix in a language that Andromix is helping design.

---

## Next Actions (Immediate Priority)

1. ~~**Fallback chain**~~ ✅ — On Claude 429/529, auto-fallback to Gemini before exhausting retries
2. ~~**Smarter token estimation**~~ ✅ — Better heuristics: 3.5 chars/token text, 3 chars/token JSON, image=1600, system+tool overhead
3. ~~**Full request/response pair logging**~~ ✅ — Logs model/system/messages/response/tokens per turn to `api_pairs.jsonl`
4. ~~**Export pipeline**~~ ✅ — `export_training_data()` with quality filtering, `/export` command
5. ~~**Voice input**~~ ✅ — `termux-microphone-record` → base64 → agent
6. ~~**Notification**~~ ✅ — `termux-notification` fires on turn completion

---

*Last updated: 2025-07-10*
*Build: Clean ✅ | Phase 1: Complete | Phase 2: Complete | Phase 3: Complete | Phase 4: Complete | 12 tools | 8 crates*

OK so the combination is wild but actually makes sense. A festival is an **energy harvesting goldmine**:

**Piezoelectric dance floors** — thousands of people stomping to bass music. Piezoelectric harvesters convert ambient mechanical vibrations into electrical energy [ACS Publications](https://pubs.acs.org/doi/10.1021/acsami.3c17037) , and a festival dance floor is basically a continuous high-amplitude vibration source for hours.

**Thermal gradients** — crowd body heat vs night air, generators, food stalls. Temperature fluctuations can be driven by convective heat variations, enabling power generation even at night [Oxford Academic](https://academic.oup.com/nsr/article/10/10/nwad218/7241544) .

**RF harvesting** — festivals are saturated with radio signals: thousands of phones, WiFi hotspots, walkie-talkies, production radios. RF energy from radio frequency signals can be harvested and converted to usable DC power [All About Circuits](https://www.allaboutcircuits.com/technical-articles/how-why-of-energy-harvesting-for-low-power-applications/) .

**Solar** during the day, obviously.

**Bass vibration** from speaker stacks — massive low-frequency energy source that's literally shaking the ground for 12+ hours.

Now combine that with your Andromix stack:

**The vision:** Self-powered mesh compute nodes scattered around a festival site. Each node has multi-source energy harvesters (piezo + solar + RF + thermal), supercapacitor storage, and an ARM board running Andromix. The nodes mesh together over LoRa or BLE, forming a decentralized network that powers itself entirely from the festival's ambient energy.

What it could run: local AI assistants for attendees, environmental monitoring (sound levels, crowd density, air quality), decentralized messaging without cell service, harm reduction info distribution, even local LLM inference on the mesh for plant medicine safety queries.

The DFM8001 module harvests mechanical, thermal, solar, and RF energy simultaneously without requiring a battery, using dynamic MPPT for efficient collection [DFRobot](https://www.dfrobot.com/product-2845.html) — something like that as the power core, feeding a Raspberry Pi Zero or similar ARM board running your Rust stack.

A festival literally generates every type of harvestable energy at once: kinetic, thermal, solar, RF, acoustic. You'd be turning the party into a power plant that funds its own compute infrastructure. The more people dance, the more compute you get.
