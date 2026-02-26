# 03 — Sliding Window Conversation Management

**Priority:** 🟡 P1

## What
When conversation token count exceeds a threshold, compress older turns into a summary while keeping recent turns verbatim.

## Why
27+ messages with tool results make API calls slow and expensive. Eventually hits the context limit.

## Where
- `src/agent.rs` — before API call, conversation history preparation
- New function `compact_history()` in agent.rs

## How
1. Set threshold at ~80% of context window (e.g., 160K of 200K)
2. When total exceeds threshold, identify turns older than the last N (e.g., N=10)
3. Summarize old turns: extract key decisions, files modified, errors encountered
4. Replace old turns with a single system-injected summary message
5. Keep the sliding window of recent turns intact

```rust
fn compact_history(&mut self) {
    let total = self.estimate_total_tokens();
    if total < COMPACTION_THRESHOLD { return; }
    
    let keep_recent = 10; // turns to keep verbatim
    let old_turns = &self.messages[..self.messages.len() - keep_recent * 2];
    
    let summary = self.summarize_turns(old_turns);
    // Replace old turns with summary
    let mut new_messages = vec![Message::system_summary(summary)];
    new_messages.extend_from_slice(&self.messages[self.messages.len() - keep_recent * 2..]);
    self.messages = new_messages;
}
```

## Acceptance
- [ ] Sessions with 50+ turns don't degrade in latency
- [ ] Summary preserves key context (files discussed, decisions made)
- [ ] API input_tokens stays within budget after compaction
- [ ] No conversation corruption from compaction

## Effort
**L** (4-6 hours)

## Depends on
- 02 (token counting triggers compaction)
