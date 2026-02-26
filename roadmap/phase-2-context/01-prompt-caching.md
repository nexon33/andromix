# 01 — Prompt Caching

**Priority:** 🟡 P1

## What
Enable Anthropic's prompt caching to avoid re-sending the unchanged system prompt and early conversation on every API call.

## Why
System prompt + instructions.md is ~10K tokens sent every single call. Caching avoids re-processing this prefix, reducing latency and cost.

## Where
- `crates/andromix-api/src/client.rs` — request construction
- `crates/andromix-core/src/types.rs` — add cache_control field to system prompt

## How
1. Add `anthropic-beta: prompt-caching-2024-07-31` header to API requests
2. Add `cache_control: { type: "ephemeral" }` to the system prompt block
3. Optionally add cache breakpoints at conversation turn boundaries

```rust
// In request headers
headers.insert("anthropic-beta", "prompt-caching-2024-07-31".parse()?);

// In system prompt
json!({
    "type": "text",
    "text": system_prompt,
    "cache_control": { "type": "ephemeral" }
})
```

## Acceptance
- [ ] API responses include `cache_creation_input_tokens` or `cache_read_input_tokens`
- [ ] Second+ messages in a session show cache hits in logs
- [ ] No functional change to conversation behavior

## Effort
**S** (1 hour)

## Depends on
Nothing
