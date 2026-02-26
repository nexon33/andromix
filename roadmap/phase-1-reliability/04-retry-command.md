# 04 — /retry Command

**Priority:** 🟡 P1

## What
Add a `/retry` slash command that drops the last N messages back to the last successful exchange, then re-sends the last user message.

## Why
Manual recovery when automatic repair isn't enough. Better than restarting the session.

## Where
- `src/repl.rs` — command dispatch
- `src/agent.rs` — conversation history manipulation

## How
1. Parse `/retry` (drop last exchange) and `/retry N` (drop last N exchanges)
2. An "exchange" = one user message + one assistant response + any tool cycles
3. Find the boundary, truncate, re-send the last user message

```rust
// In REPL command handler
"/retry" => {
    let n = args.parse::<usize>().unwrap_or(1);
    agent.drop_last_exchanges(n);
    agent.resend_last_user_message().await?;
}
```

## Acceptance
- [ ] `/retry` drops last exchange and re-sends
- [ ] `/retry 3` drops last 3 exchanges
- [ ] Works after 400 errors
- [ ] Doesn't panic on empty history

## Effort
**S** (1-2 hours)

## Depends on
- 03 (uses the same history manipulation primitives)
