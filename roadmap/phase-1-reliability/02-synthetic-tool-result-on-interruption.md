# 02 — Synthetic tool_result on Interruption

**Priority:** 🔴 P0 — Conversation killer

## What
When the user force-interrupts a tool cycle (Ctrl+C or equivalent), inject synthetic `tool_result` blocks with `is_error: true` for all pending `tool_use` IDs before allowing the next user message.

## Why
If the tool cycle is interrupted, orphaned `tool_use` blocks without `tool_result` poison all subsequent API calls. The API returns 400 forever.

## Where
- `src/agent.rs` — tool execution loop, conversation history management

## How
1. Collect all `tool_use` IDs from the assistant's last response before executing
2. Track which tools have completed (have matching `tool_result`)
3. On interruption signal (tokio::select with a cancellation token), generate synthetic results:

```rust
// For each pending tool_use_id without a result
let synthetic = Content::ToolResult {
    tool_use_id: pending_id.clone(),
    content: "Interrupted by user".to_string(),
    is_error: true,
};
// Append all synthetics as a user message before the actual user input
```

## Acceptance
- [ ] Ctrl+C during tool execution doesn't corrupt conversation
- [ ] Synthetic tool_results appear in conversation history with `is_error: true`
- [ ] Next user message processes normally after interruption
- [ ] Logged in events.jsonl as interruption events

## Effort
**M** (2-3 hours)

## Depends on
- 01 (input queuing provides the interruption detection infrastructure)
