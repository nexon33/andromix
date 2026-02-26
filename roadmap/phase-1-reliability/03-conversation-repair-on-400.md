# 03 — Conversation History Repair on 400 Errors

**Priority:** 🔴 P0

## What
When the API returns a 400 error indicating malformed conversation, automatically trim the history back to the last clean state instead of failing permanently.

## Why
Even with input queuing and synthetic results, edge cases can still produce malformed conversations. The agent needs self-healing.

## Where
- `src/agent.rs` — API call error handling
- `crates/andromix-api/src/client.rs` — error response parsing

## How
1. Parse 400 error body for `tool_use`/`tool_result` mismatch indicators
2. Walk conversation history backwards to find the last clean exchange (user message followed by assistant message with no pending tool_use)
3. Truncate history to that point
4. Log the repair action
5. Retry the API call with the repaired history

```rust
fn repair_conversation(&mut self) -> bool {
    // Walk backwards through messages
    // Find last assistant message with no tool_use blocks
    // OR find last assistant message where all tool_use have matching tool_result
    // Truncate everything after that point
    // Return true if repair was possible
}
```

## Acceptance
- [ ] 400 errors trigger automatic repair, not session death
- [ ] Repair preserves as much conversation as possible
- [ ] Repaired conversation produces successful API call
- [ ] Repair events logged to events.jsonl

## Effort
**M** (2-3 hours)

## Depends on
- 02 (synthetic injection should be tried first, repair is the fallback)
