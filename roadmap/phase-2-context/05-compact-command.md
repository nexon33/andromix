# 05 — /compact Command

**Priority:** 🔵 P2

## What
Manual slash command to trigger conversation compaction on demand.

## Why
Sometimes the user knows the context is bloated before the automatic threshold kicks in.

## Where
- `src/repl.rs` — command dispatch
- `src/agent.rs` — `compact_history()` (from task 03)

## How
1. Add `/compact` to slash command handler
2. Call `agent.compact_history()` with force=true (ignore threshold)
3. Print summary of what was compacted: "Compacted 45 turns → summary (saved ~120K tokens)"

## Acceptance
- [ ] `/compact` compresses conversation immediately
- [ ] Shows before/after token count
- [ ] Conversation continues working after compaction

## Effort
**S** (30 min)

## Depends on
- 03 (sliding window implementation)
