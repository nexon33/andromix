# Andromix - Claude Code Project Context

## What This Is
Andromix is a native Rust AI coding assistant for Termux/Android. ~10MB binary, zero Node.js dependency.
It reuses Claude Code's OAuth tokens and provides REPL + TUI modes.

## Workspace Structure (DO NOT REDISCOVER)
```
andromix/
├── Cargo.toml              # Workspace root
├── instructions.md         # System prompt loaded at runtime (THE critical file)
├── src/
│   ├── main.rs             # Entry point: CLI parsing, TUI vs REPL branching
│   ├── lib.rs              # Re-exports all modules
│   ├── agent.rs            # Agent + CoordinatorAgent (agentic loop, tool execution)
│   ├── tui.rs              # Ratatui TUI (TerminalApp, nano-style keybindings)
│   ├── repl.rs             # REPL mode + load_instructions() + get_system_prompt()
│   ├── cli.rs              # Clap CLI definition
│   ├── ultra_integration.rs # Ultra-large context memory bridge
│   └── self_improvement.rs # Improvement tracking
├── crates/
│   ├── andromix-core/      # Types, Auth (OAuth+Google), Paths (Termux-safe), AgentTeams
│   ├── andromix-api/       # LlmProvider trait, AnthropicClient, GeminiClient, SSE streaming
│   ├── andromix-tools/     # ToolRegistry + tools: bash, read, write, edit, glob, grep, git, tree
│   ├── andromix-tui/       # Colors, markdown rendering, spinner, input handler, image/file processing
│   ├── andromix-session/   # ConversationHistory, SessionStore (JSONL), GitManager, ContinuationManager
│   ├── andromix-memory/    # SimpleMemoryManager (SQLite, zstd, blake3)
│   ├── andromix-polyglot/  # Multi-language parsing (tree-sitter), .poly format
│   └── andromix-macros/    # Proc macros: js!{}, py!{}, #[poly_bridge]
```

## Build
```bash
cargo build --release          # Optimized binary at target/release/andromix
cargo run --release             # Run directly
cargo run --release -- --tui    # TUI mode
```

## Key Architecture Decisions
- `instructions.md` is loaded from disk by `repl::load_instructions()` and injected as system prompt
- Agent loop in `agent.rs`: max 50 turns, max 10 consecutive tool calls, auto-compact at 40K tokens
- TUI uses ratatui + tui-textarea + crossterm, nano-style keybindings (Ctrl+X, Ctrl+O, Ctrl+K, Ctrl+U)
- Auth reuses Claude Code OAuth tokens from `~/.claude/` with fallback to ANTHROPIC_API_KEY
- All temp files use Termux-safe paths (never /tmp)
- Release profile: opt-level="s", LTO, strip, codegen-units=1, panic=abort

## Models
- `auto`: CoordinatorAgent routes between claude-sonnet-4-6 and gemini-2.5-pro
- `claude`: claude-sonnet-4-6
- `gemini`: gemini-2.5-pro
- `opus`: claude-opus-4-6
- `opus-4.6-ext`: claude-opus-4-6

## Common Tasks
- Fix a TUI bug: edit `src/tui.rs`
- Fix REPL behavior: edit `src/repl.rs`
- Add a tool: create in `crates/andromix-tools/src/`, register in `registry.rs`
- Fix streaming: edit `crates/andromix-api/src/client.rs` or `stream.rs`
- Fix auth: edit `crates/andromix-core/src/auth.rs`
- Change system prompt behavior: edit `instructions.md` (loaded at runtime, no rebuild needed)
