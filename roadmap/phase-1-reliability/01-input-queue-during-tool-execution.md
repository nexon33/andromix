# 01 — Queue User Input During Tool Execution

**Priority:** 🔴 P0 — Conversation killer

## What
Prevent user messages from being appended to conversation history while tools are executing. Buffer them and flush after the tool cycle completes.

## Why
Sending a user message mid-tool-cycle creates a conversation where `tool_use` blocks lack matching `tool_result`, causing API 400 errors for the rest of the session.

## Where
- `src/agent.rs` — `Agent::process_message()`, tool execution loop
- `src/repl.rs` — `start_repl()`, input submission path

## How
1. Add `is_executing_tools: Arc<AtomicBool>` to the agent or shared state
2. Set `true` before tool execution loop, `false` after
3. In the REPL input handler, check this flag — if true, push to a `VecDeque<String>` instead of sending
4. After tool cycle completes, drain the queue and process each buffered message

```rust
// In agent state
pub input_queue: Arc<Mutex<VecDeque<String>>>,
pub is_executing_tools: Arc<AtomicBool>,

// Before tool loop
self.is_executing_tools.store(true, Ordering::SeqCst);

// After tool loop
self.is_executing_tools.store(false, Ordering::SeqCst);
let queued: Vec<String> = self.input_queue.lock().unwrap().drain(..).collect();
for msg in queued {
    self.process_message(msg).await?;
}
```

## Acceptance
- [ ] User can type during tool execution without corrupting conversation
- [ ] Queued messages are processed in order after tools complete
- [ ] No 400 errors from mismatched tool_use/tool_result
- [ ] `cargo build --release` clean, zero warnings

## Effort
**M** (2-3 hours)

## Depends on
Nothing — standalone fix
