# 02 — Token Counting Per Message

**Priority:** 🟡 P1

## What
Track approximate token count for each message in conversation history.

## Why
Need to know when to trigger compaction. Can't manage context window without knowing how full it is.

## Where
- `crates/andromix-core/src/types.rs` — add `token_count` field to Message
- `src/agent.rs` — populate token count from API response usage stats

## How
1. Add `estimated_tokens: Option<usize>` to Message struct
2. After each API response, store the reported `input_tokens` delta
3. For user messages, estimate with `text.len() / 4` (rough approximation)
4. For assistant messages, use reported `output_tokens` from API response
5. Track cumulative total

```rust
pub struct Message {
    pub role: Role,
    pub content: Vec<Content>,
    pub estimated_tokens: Option<usize>,
}

// Running total
let total_tokens: usize = self.messages.iter()
    .filter_map(|m| m.estimated_tokens)
    .sum();
```

## Acceptance
- [ ] Each message has an estimated token count after creation
- [ ] Running total is tracked and logged
- [ ] Total roughly matches API-reported input_tokens

## Effort
**S** (1 hour)

## Depends on
Nothing
