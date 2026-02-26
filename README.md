# Andromix

> **AI coding assistant for Termux** - native Rust alternative to Claude Code

Andromix is a Rust-based terminal AI assistant that solves Claude Code's compatibility issues on Android/Termux by:

- ✅ **Zero `/tmp` dependency** - uses Termux-safe temp directories
- ✅ **Embedded ripgrep** - no external binary needed (ARM64-native)
- ✅ **Pure Rust TLS** - no OpenSSL linking issues
- ✅ **Reuses Claude Code auth** - no separate login required
- ✅ **~10MB binary** vs ~120MB for Node.js Claude Code

## Authentication

Andromix automatically uses your existing Claude Code authentication:

### Option 1: Use Claude Code OAuth (Recommended)
```bash
# If you're already logged into Claude Code, just run:
./andromix

# Your existing subscription and rate limits apply
```

### Option 2: Use API Key (Pay-as-you-go)
```bash
# Override with direct API key if needed:
ANTHROPIC_API_KEY=sk-ant-api03-... ./andromix
```

## Installation

```bash
# Build from source on Termux
cd ~/andromix
chmod +x build.sh
./build.sh --release

# Install globally
cp target/release/andromix $PREFIX/bin/andromix
```

## Usage

```bash
# Interactive mode
andromix

# One-shot prompt
andromix -p "analyze this rust code"

# Resume last session
andromix --resume

# Show environment info
andromix --info
```

## Features

- **9 Tools**: Bash, Read, Write, Edit, Glob, Grep, Tree, CodeQuality, Git, SessionControl
- **Streaming responses** with real-time token output
- **Session persistence** - save/resume conversations
- **Termux-optimized** paths and environment handling
- **Tool execution feedback** with progress spinners
- **Agent Teams** - multi-agent coordination and task management

## Commands in REPL

- `/quit` - Exit
- `/clear` - Clear conversation history
- `/info` - Show environment info
- `/sessions` - List saved sessions
- `/help` - Show help

## Architecture

Built as a Cargo workspace with 5 crates:

- `andromix-core` - Termux path resolution, auth, types
- `andromix-api` - Anthropic API client with SSE streaming
- `andromix-tools` - Tool registry + all 7 tools
- `andromix-tui` - Terminal UI with markdown rendering
- `andromix-session` - Conversation persistence (JSONL)

## Why Rust?

Claude Code (Node.js) fails on Termux because:
1. Missing `arm64-android` ripgrep binary
2. `/tmp` permission denied on Android
3. OpenSSL linking issues
4. ~120MB runtime footprint

Andromix compiles to a single ARM64 binary with embedded ripgrep internals and Termux-aware path handling.

## Build Requirements

- Rust 1.75+ (install via `pkg install rust`)
- No additional dependencies (all pure Rust)